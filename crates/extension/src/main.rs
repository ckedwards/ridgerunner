//! `ridgerunner-extension-host`: the Ridgerunner extension's native messaging
//! host, which the browser starts when the extension connects. It relays
//! between the extension (stdin and stdout) and the app (a socket of its own,
//! as `extension::link` says), and lives while the extension keeps its port
//! open. It writes nothing but its log: names, counts and times, never a
//! cookie's value.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use extension::{framing, install, link};
use serde_json::{Value, json};

fn main() {
    // The browser passes the caller: Chrome the extension's origin, Firefox
    // the manifest's path and the extension's ID.
    let caller: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&caller));
}

fn log_path() -> PathBuf {
    if let Some(p) = std::env::var_os("RIDGERUNNER_EXTENSION_LOG") {
        return p.into();
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") {
        return home.join("Library/Logs/Ridgerunner/extension-host.log");
    }
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"))
        .join("ridgerunner/extension-host.log")
}

struct Log(Option<std::fs::File>);

impl Log {
    fn open() -> Self {
        let path = log_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Log(std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok())
    }

    fn line(&mut self, text: &str) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!("{secs} [{}] {text}\n", std::process::id());
        // stderr reaches the browser's own log.
        eprint!("ridgerunner-extension-host: {line}");
        if let Some(f) = &mut self.0 {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

enum Event {
    Browser(Value),
    BrowserClosed(Option<String>),
    Status(UnixStream),
    Ask(u64, Value, UnixStream),
    Control(u64, Value),
    AskClosed(u64),
    /// An ask from a program the helper doesn't answer, for the log.
    Refused(String),
}

fn run(caller: &[String]) -> i32 {
    let mut log = Log::open();
    let started = Instant::now();
    log.line(&format!("started by {}", caller.join(" ")));

    let (tx, rx) = mpsc::channel::<Event>();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin().lock();
            loop {
                match framing::read(&mut stdin) {
                    Ok(Some(m)) => {
                        if tx.send(Event::Browser(m)).is_err() {
                            return;
                        }
                    }
                    Ok(None) => return drop(tx.send(Event::BrowserClosed(None))),
                    Err(e) => return drop(tx.send(Event::BrowserClosed(Some(e.to_string())))),
                }
            }
        });
    }
    let socket = match listen(tx.clone()) {
        Ok(path) => Some(path),
        Err(e) => {
            log.line(&format!("no socket: {e}"));
            None
        }
    };

    let out = std::io::stdout();
    let send = |m: &Value, log: &mut Log| {
        if let Err(e) = framing::write(&mut out.lock(), m) {
            log.line(&format!("writing to the browser: {e}"));
        }
    };
    let mut browser = String::new();
    let mut asks: HashMap<u64, UnixStream> = HashMap::new();
    while let Ok(event) = rx.recv() {
        match event {
            Event::Browser(m) => match m["type"].as_str().unwrap_or("") {
                "hello" => {
                    browser = m["browser"].as_str().unwrap_or("").to_string();
                    log.line(&format!(
                        "hello from {browser} {} (extension {})",
                        m["browser_version"].as_str().unwrap_or(""),
                        m["version"].as_str().unwrap_or("?")
                    ));
                    send(
                        &json!({"type": "hello", "pid": std::process::id()}),
                        &mut log,
                    );
                }
                kind @ ("progress" | "cookies" | "failed") => {
                    let Some(id) = m["id"].as_u64() else { continue };
                    let answer = match kind {
                        "progress" => json!({"type": m["stage"]}),
                        "cookies" => {
                            log.line(&format!(
                                "handoff {id}: {} cookies",
                                m["cookies"].as_array().map_or(0, Vec::len)
                            ));
                            json!({"type": "cookies", "cookies": m["cookies"]})
                        }
                        _ => {
                            log.line(&format!(
                                "handoff {id} failed ({}): {}",
                                m["reason"].as_str().unwrap_or("?"),
                                m["error"].as_str().unwrap_or("?")
                            ));
                            json!({"type": "failed", "reason": m["reason"], "error": m["error"]})
                        }
                    };
                    let last = kind != "progress";
                    if let Some(stream) = asks.get_mut(&id) {
                        let _ = framing::write(stream, &answer);
                    }
                    if last {
                        asks.remove(&id);
                    }
                }
                "log" => log.line(&format!("extension: {}", m["text"].as_str().unwrap_or(""))),
                other => log.line(&format!("an unknown message from the browser: {other:?}")),
            },
            Event::BrowserClosed(error) => {
                log.line(&format!(
                    "the browser closed the port after {} s{}",
                    started.elapsed().as_secs(),
                    error.map(|e| format!(": {e}")).unwrap_or_default()
                ));
                break;
            }
            Event::Status(mut stream) => {
                let _ = framing::write(
                    &mut stream,
                    &json!({
                        "pid": std::process::id(),
                        "browser": browser,
                        "up_secs": started.elapsed().as_secs(),
                    }),
                );
            }
            Event::Ask(id, m, stream) => {
                log.line(&format!("handoff {id} asked for {}", m["sites"]));
                asks.insert(id, stream);
                send(
                    &json!({"type": "handoff", "id": id, "url": m["url"], "check": m["check"], "sites": m["sites"]}),
                    &mut log,
                );
            }
            Event::Control(id, m) => match m["type"].as_str() {
                Some("show") => send(&json!({"type": "show", "id": id}), &mut log),
                Some("cancel") if asks.remove(&id).is_some() => {
                    send(&json!({"type": "cancel", "id": id}), &mut log)
                }
                _ => {}
            },
            Event::AskClosed(id) => {
                if asks.remove(&id).is_some() {
                    send(&json!({"type": "cancel", "id": id}), &mut log);
                }
            }
            Event::Refused(why) => log.line(&format!("refused an ask: {why}")),
        }
    }
    // The browser closed the port: what's still asked can't be answered.
    for (_, mut stream) in asks {
        let _ = framing::write(
            &mut stream,
            &json!({"type": "failed", "reason": "gone", "error": "the browser closed its link to Ridgerunner"}),
        );
    }
    if let Some(path) = socket {
        let _ = std::fs::remove_file(path);
    }
    0
}

/// Whether the helper answers the program at the other end of `stream`: only
/// the Ridgerunner app that placed it, by its executable (`install::allow`).
fn answers(stream: &UnixStream) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let Some(app) = install::allowed(&me) else {
        return Err("the browser's helper names no Ridgerunner to answer: turn the handoff off and on again".into());
    };
    if extension::peer::runs(stream, &app) {
        return Ok(());
    }
    Err(format!(
        "the browser's helper answers only {}: if that's Ridgerunner, restart it after an update",
        app.display()
    ))
}

fn listen(tx: mpsc::Sender<Event>) -> Result<PathBuf, String> {
    let dir = link::socket_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let path = dir.join(format!("{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let next = Arc::new(AtomicU64::new(1));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (tx, next) = (tx.clone(), next.clone());
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let Ok(Some(m)) = framing::read(&mut stream) else {
                    return;
                };
                let _ = stream.set_read_timeout(None);
                match m["type"].as_str() {
                    Some("status") => drop(tx.send(Event::Status(stream))),
                    Some("ask") => {
                        if let Err(e) = answers(&stream) {
                            let _ = framing::write(
                                &mut stream,
                                &json!({"type": "failed", "reason": "other", "error": e}),
                            );
                            let _ = tx.send(Event::Refused(e));
                            return;
                        }
                        let id = next.fetch_add(1, Ordering::Relaxed);
                        let Ok(writer) = stream.try_clone() else {
                            return;
                        };
                        if tx.send(Event::Ask(id, m, writer)).is_err() {
                            return;
                        }
                        // What the app says next about it, until it closes.
                        while let Ok(Some(m)) = framing::read(&mut stream) {
                            let cancel = m["type"] == "cancel";
                            if tx.send(Event::Control(id, m)).is_err() || cancel {
                                return;
                            }
                        }
                        let _ = tx.send(Event::AskClosed(id));
                    }
                    _ => {}
                }
            });
        }
    });
    Ok(path)
}
