//! The helper as the browser starts it: it reads the extension's messages on
//! stdin and answers on stdout, while a local socket lets a command (standing
//! in for the app) ask the extension for a handoff. It lives as long as the
//! extension keeps its port open; the log records when that ends.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::cookie::now_ms;
use crate::{framing, handoff, ladybird};

/// Where each running helper puts its socket, `<pid>.sock`: a private folder
/// in the user's runtime (Linux) or temporary (macOS, per user) folder.
pub fn socket_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    base.join("ridgerunner-cookie-host")
}

/// The pane's profile: `RIDGERUNNER_PANE_PROFILE` if the browser was started
/// with it (for tests and `scripts/dev.sh`'s profile), else the app's.
pub fn pane_profile() -> Result<PathBuf, String> {
    match std::env::var_os("RIDGERUNNER_PANE_PROFILE") {
        Some(p) => Ok(PathBuf::from(p)),
        None => ladybird::default_profile().ok_or_else(|| "no home folder".into()),
    }
}

/// The helper's log: names, counts and times, never a cookie's value.
pub fn log_path() -> PathBuf {
    if let Some(p) = std::env::var_os("RIDGERUNNER_COOKIE_HOST_LOG") {
        return PathBuf::from(p);
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") {
        return home.join("Library/Logs/Ridgerunner/cookie-host.log");
    }
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"))
        .join("ridgerunner/cookie-host.log")
}

pub struct Log(Option<std::fs::File>);

impl Log {
    pub fn open() -> Self {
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

    pub fn line(&mut self, text: &str) {
        let line = format!(
            "{} [{}] {text}\n",
            crate::cookie::format_ms_seconds(now_ms()),
            std::process::id()
        );
        // stderr reaches the browser's own log (Chrome's when started from a
        // terminal; Firefox's browser console).
        eprint!("cookie-host: {line}");
        if let Some(f) = &mut self.0 {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

enum Event {
    Browser(Value),
    BrowserClosed(Option<String>),
    Socket(Value, UnixStream),
    Tick,
}

/// Serves the browser until it closes the port. `caller` is what the
/// browser passed: Chrome the extension's origin, Firefox the manifest's
/// path and the extension's ID.
pub fn run(caller: &[String]) -> i32 {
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
                    Ok(None) => {
                        let _ = tx.send(Event::BrowserClosed(None));
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(Event::BrowserClosed(Some(e.to_string())));
                        return;
                    }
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

    let mut host = Host {
        out: std::io::stdout(),
        browser: "unknown".into(),
        started,
        last_message: Instant::now(),
        asks: HashMap::new(),
        next_id: 1,
        heartbeat: false,
        socket: socket.clone(),
    };
    let code = loop {
        let Ok(event) = rx.recv() else { break 0 };
        match event {
            Event::Browser(m) => {
                host.last_message = Instant::now();
                if let Some(secs) = host.browser_message(&m, &mut log) {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        loop {
                            std::thread::sleep(Duration::from_secs(secs));
                            if tx.send(Event::Tick).is_err() {
                                return;
                            }
                        }
                    });
                }
            }
            Event::BrowserClosed(error) => {
                log.line(&format!(
                    "the browser closed the port after {} s ({} s after its last message){}",
                    started.elapsed().as_secs(),
                    host.last_message.elapsed().as_secs(),
                    error.map(|e| format!(": {e}")).unwrap_or_default()
                ));
                break 0;
            }
            Event::Socket(m, stream) => host.socket_message(&m, stream, &mut log),
            Event::Tick => {
                if host.heartbeat {
                    host.send(&json!({"type": "ping"}), &mut log);
                }
            }
        }
    };
    if let Some(path) = socket {
        let _ = std::fs::remove_file(path);
    }
    code
}

fn listen(tx: mpsc::Sender<Event>) -> Result<PathBuf, String> {
    let dir = socket_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let path = dir.join(format!("{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                if let Ok(Some(m)) = framing::read(&mut stream) {
                    let _ = stream.set_read_timeout(None);
                    let _ = tx.send(Event::Socket(m, stream));
                }
            });
        }
    });
    Ok(path)
}

struct Host {
    out: std::io::Stdout,
    browser: String,
    started: Instant,
    last_message: Instant,
    /// Handoffs a command asked for, by ID, with the connection to answer.
    asks: HashMap<u64, UnixStream>,
    next_id: u64,
    heartbeat: bool,
    socket: Option<PathBuf>,
}

impl Host {
    fn send(&mut self, m: &Value, log: &mut Log) {
        if let Err(e) = framing::write(&mut self.out.lock(), m) {
            log.line(&format!("writing to the browser: {e}"));
        }
    }

    /// Handles one message from the extension; returns a heartbeat interval
    /// if the extension asked for one.
    fn browser_message(&mut self, m: &Value, log: &mut Log) -> Option<u64> {
        let kind = m["type"].as_str().unwrap_or("");
        match kind {
            "hello" => {
                self.browser = m["browser"].as_str().unwrap_or("unknown").to_string();
                let heartbeat = m["heartbeat_secs"].as_u64().filter(|s| *s > 0);
                log.line(&format!(
                    "hello from {} (extension {}{})",
                    self.browser,
                    m["version"].as_str().unwrap_or("?"),
                    heartbeat
                        .map(|s| format!(", heartbeat every {s} s"))
                        .unwrap_or_default()
                ));
                let profile = pane_profile();
                let reply = json!({
                    "type": "hello",
                    "pid": std::process::id(),
                    "pane_profile": profile.as_ref().map(|p| p.display().to_string()).ok(),
                    "socket": self.socket.as_ref().map(|p| p.display().to_string()),
                    "log": log_path().display().to_string(),
                });
                self.send(&reply, log);
                let first = !self.heartbeat;
                self.heartbeat = heartbeat.is_some();
                return heartbeat.filter(|_| first);
            }
            "cookies" => {
                let reply = self.write_cookies(m, log);
                self.send(&reply, log);
                self.answer_ask(m, &reply);
            }
            "failed" => {
                log.line(&format!(
                    "the extension couldn't hand off: {}",
                    m["error"].as_str().unwrap_or("?")
                ));
                let reply = json!({"ok": false, "error": m["error"]});
                self.answer_ask(m, &reply);
            }
            "pong" => {}
            "log" => log.line(&format!("extension: {}", m["text"].as_str().unwrap_or(""))),
            other => log.line(&format!("an unknown message from the browser: {other:?}")),
        }
        None
    }

    fn write_cookies(&mut self, m: &Value, log: &mut Log) -> Value {
        let sites: Vec<String> = m["sites"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(str::to_ascii_lowercase))
            .collect();
        let now = now_ms();
        let mut cookies = Vec::new();
        for c in m["cookies"].as_array().into_iter().flatten() {
            match handoff::from_extension(c, now) {
                Ok(c) => cookies.push(c),
                Err(e) => log.line(&format!("skipped a cookie: {e}")),
            }
        }
        let options = handoff::Options {
            check_closed: true,
            dry_run: m["dry_run"].as_bool().unwrap_or(false),
        };
        let result = pane_profile().and_then(|p| handoff::write(&p, &sites, cookies, &options));
        match result {
            Ok(out) => {
                for note in &out.notes {
                    log.line(&format!("note: {note}"));
                }
                log.line(&format!(
                    "{} {} cookies for {} from {} (store {}): {}; replaced {} of the pane's{}",
                    if options.dry_run {
                        "would write"
                    } else {
                        "wrote"
                    },
                    out.written.len(),
                    sites.join(", "),
                    self.browser,
                    m["store"].as_str().unwrap_or("default"),
                    out.written.join(", "),
                    out.removed,
                    if out.backup_made {
                        format!("; backed up the jar to {}", out.backup.display())
                    } else {
                        String::new()
                    }
                ));
                json!({
                    "type": "written", "id": m["id"], "ok": true, "sites": sites,
                    "dry_run": options.dry_run, "written": out.written,
                    "removed": out.removed, "ignored": out.ignored,
                    "github_accounts": out.github_accounts,
                    "backup": out.backup.display().to_string(),
                    "backup_made": out.backup_made,
                })
            }
            Err(e) => {
                log.line(&format!("couldn't write {}: {e}", sites.join(", ")));
                json!({"type": "written", "id": m["id"], "ok": false, "sites": sites, "error": e})
            }
        }
    }

    fn answer_ask(&mut self, m: &Value, reply: &Value) {
        if let Some(mut stream) = m["id"].as_u64().and_then(|id| self.asks.remove(&id)) {
            let _ = framing::write(&mut stream, reply);
        }
    }

    fn socket_message(&mut self, m: &Value, mut stream: UnixStream, log: &mut Log) {
        match m["type"].as_str().unwrap_or("") {
            "status" => {
                let _ = framing::write(
                    &mut stream,
                    &json!({
                        "pid": std::process::id(),
                        "browser": self.browser,
                        "up_secs": self.started.elapsed().as_secs(),
                        "idle_secs": self.last_message.elapsed().as_secs(),
                        "heartbeat": self.heartbeat,
                    }),
                );
            }
            "ask" => {
                let id = self.next_id;
                self.next_id += 1;
                log.line(&format!(
                    "asked to hand off {} ({})",
                    m["url"].as_str().unwrap_or("?"),
                    m["sites"]
                ));
                self.asks.insert(id, stream);
                let ask = json!({
                    "type": "handoff", "id": id, "url": m["url"], "check": m["check"],
                    "sites": m["sites"], "dry_run": m["dry_run"],
                });
                self.send(&ask, log);
            }
            other => {
                let _ = framing::write(
                    &mut stream,
                    &json!({"ok": false, "error": format!("unknown request {other:?}")}),
                );
            }
        }
    }
}

/// The running helpers, by socket, as a command finds them. A socket nothing
/// answers on is left from a helper that died, and is removed.
pub fn helpers() -> Vec<(PathBuf, Value)> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(socket_dir()) else {
        return found;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "sock"))
        .collect();
    paths.sort();
    for path in paths {
        match request(&path, &json!({"type": "status"}), Duration::from_secs(3)) {
            Ok(status) => found.push((path, status)),
            Err(_) => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    found
}

pub fn request(path: &Path, m: &Value, timeout: Duration) -> Result<Value, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| format!("{}: {e}", path.display()))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    framing::write(&mut stream, m).map_err(|e| e.to_string())?;
    match framing::read(&mut stream) {
        Ok(Some(v)) => Ok(v),
        Ok(None) => Err("the helper closed the connection without answering".into()),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
            Err(format!("no answer within {} s", timeout.as_secs()))
        }
        Err(e) => Err(e.to_string()),
    }
}
