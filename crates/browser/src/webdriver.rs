//! The agent's pages: Ladybird's own WebDriver, unmodified, as the third
//! spike found it works with the embedding.
//!
//! A WebDriver holds one session at a time, as the standard has it for an
//! endpoint, so each agent's page has a WebDriver of its own.
//!
//! WebDriver starts a browser for each session: the install's `ladybird` is
//! the shim (`engine/host/shim.cpp`), which connects to the app's socket and
//! runs the host on it. The app makes the session's one view, which WebDriver
//! sees as its window, so the page is drawn in a tab and driven by WebDriver.
//! Each session's host has WebDriver's temporary profile: no sign-ins.
//!
//! Everything here blocks: call it off the main thread.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

/// W3C WebDriver's key for an element reference.
const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";
/// The most console entries kept for a session between reads.
const CONSOLE_KEPT: usize = 500;

/// One WebDriver process, for one session. Dropping it ends the process, and
/// with it the session's host.
pub struct WebDriver {
    port: u16,
    socket: PathBuf,
    child: Child,
    /// Tells the thread taking hosts to stop.
    ended: Arc<AtomicBool>,
}

impl Drop for WebDriver {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
        // Wakes the thread waiting for a host, so it sees it's ended.
        let _ = UnixStream::connect(&self.socket);
        let _ = std::fs::remove_file(&self.socket);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl WebDriver {
    /// Starts WebDriver from the install. The host its session starts is
    /// handed to `accepted`.
    pub fn start(accepted: impl Fn(UnixStream) + Send + 'static) -> Result<Self, String> {
        let install = crate::install_dir().ok_or(
            "Ladybird isn't installed: run crates/browser/engine/ladybird/build.py, \
             or point LADYBIRD_DIR at an install",
        )?;
        let driver = crate::program(&install, "ladybird-driver");
        if !driver.exists() {
            return Err(format!(
                "{} has no WebDriver: build the install again",
                install.display()
            ));
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let socket = runtime.join(format!(
            "ridgerunner-webdriver-{}-{}.sock",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&socket);
        let listener =
            UnixListener::bind(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
        let port = free_port()?;
        let mut command = std::process::Command::new(&driver);
        command
            .arg(format!("--port={port}"))
            .env("RIDGE_BROWSER_SOCKET", &socket)
            .stdout(std::process::Stdio::null());
        // SAFETY: prctl only, between fork and exec: WebDriver ends with the
        // app.
        #[cfg(target_os = "linux")]
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = command
            .spawn()
            .map_err(|e| format!("can't start {}: {e}", driver.display()))?;
        let ended = Arc::new(AtomicBool::new(false));
        // Made now, so a failure below still ends the process.
        let this = Self {
            port,
            socket,
            child,
            ended: ended.clone(),
        };
        std::thread::Builder::new()
            .name("webdriver-hosts".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    if ended.load(Ordering::SeqCst) {
                        break;
                    }
                    accepted(stream);
                }
            })
            .map_err(|e| e.to_string())?;
        // WebDriver listens once it has started.
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Ok(this);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("WebDriver didn't start listening".into())
    }

    /// Its session, its host handed to `accepted` while this waits; it
    /// returns once the app has made the session's view. WebDriver refuses a
    /// second while the first lasts.
    pub fn session(&self) -> Result<Session, String> {
        let made = http(
            self.port,
            "POST",
            "/session",
            Some(&json!({"capabilities": {"alwaysMatch": {"webSocketUrl": true}}})),
        )?;
        let id = made["sessionId"]
            .as_str()
            .ok_or("WebDriver gave no session")?
            .to_string();
        let console = Arc::new(Mutex::new(Vec::new()));
        if let Some(url) = made["capabilities"]["webSocketUrl"].as_str() {
            let (url, console) = (url.to_string(), console.clone());
            std::thread::Builder::new()
                .name("webdriver-console".into())
                .spawn(move || listen_console(&url, &console))
                .map_err(|e| e.to_string())?;
        }
        Ok(Session {
            port: self.port,
            id,
            console,
        })
    }
}

/// A WebDriver session: one page, in a host of its own.
pub struct Session {
    port: u16,
    id: String,
    console: Arc<Mutex<Vec<String>>>,
}

impl Session {
    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        http(
            self.port,
            method,
            &format!("/session/{}{path}", self.id),
            body,
        )
    }

    /// Loads `url`, and waits for it.
    pub fn open(&self, url: &str) -> Result<(), String> {
        self.call("POST", "/url", Some(&json!({"url": url})))
            .map(|_| ())
    }

    /// Runs `script` as a function's body in the page, and gives what it
    /// returns.
    pub fn run(&self, script: &str) -> Result<Value, String> {
        self.call(
            "POST",
            "/execute/sync",
            Some(&json!({"script": script, "args": []})),
        )
    }

    /// The element `selector` finds first.
    pub fn find(&self, selector: &str) -> Result<String, String> {
        let found = self.call(
            "POST",
            "/element",
            Some(&json!({"using": "css selector", "value": selector})),
        )?;
        found[ELEMENT]
            .as_str()
            .map(String::from)
            .ok_or_else(|| format!("nothing matches {selector}"))
    }

    pub fn text(&self, element: &str) -> Result<String, String> {
        let text = self.call("GET", &format!("/element/{element}/text"), None)?;
        Ok(text.as_str().unwrap_or_default().to_string())
    }

    pub fn click(&self, element: &str) -> Result<(), String> {
        self.call(
            "POST",
            &format!("/element/{element}/click"),
            Some(&json!({})),
        )
        .map(|_| ())
    }

    /// Types `text`; `\u{E007}` is Enter.
    pub fn type_text(&self, element: &str, text: &str) -> Result<(), String> {
        self.call(
            "POST",
            &format!("/element/{element}/value"),
            Some(&json!({"text": text})),
        )
        .map(|_| ())
    }

    /// The page as a PNG, in base64.
    pub fn screenshot(&self) -> Result<String, String> {
        let png = self.call("GET", "/screenshot", None)?;
        png.as_str()
            .map(String::from)
            .ok_or_else(|| "WebDriver gave no screenshot".into())
    }

    /// What the page logged since the last time this was asked.
    pub fn take_console(&self) -> Vec<String> {
        std::mem::take(&mut *self.console.lock().unwrap())
    }

    /// Ends the session, and WebDriver ends its host.
    pub fn close(&self) {
        let _ = self.call("DELETE", "", None);
    }
}

fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}

/// One WebDriver command over HTTP/1.1: its `value`, or its error's message.
fn http(port: u16, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let mut stream =
        TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("WebDriver: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .map_err(|e| format!("WebDriver: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    reader
        .read_line(&mut status)
        .map_err(|e| format!("WebDriver: {e}"))?;
    let code: u16 = status
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| format!("WebDriver answered {status:?}"))?;
    let (mut length, mut chunked) = (None, false);
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| format!("WebDriver: {e}"))?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse::<usize>().ok(),
                "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
                _ => {}
            }
        }
    }
    let bytes = read_body(&mut reader, length, chunked).map_err(|e| format!("WebDriver: {e}"))?;
    let answer: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("WebDriver's answer isn't JSON: {e}"))?;
    let value = answer["value"].clone();
    if code >= 400 {
        let message = value["message"].as_str().unwrap_or_default();
        let error = value["error"].as_str().unwrap_or("error");
        return Err(if message.is_empty() {
            error.to_string()
        } else {
            format!("{error}: {message}")
        });
    }
    Ok(value)
}

fn read_body(
    reader: &mut impl BufRead,
    length: Option<usize>,
    chunked: bool,
) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::new();
    if chunked {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size)?;
            let size = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16)
                .unwrap_or(0);
            if size == 0 {
                break;
            }
            let start = body.len();
            body.resize(start + size, 0);
            reader.read_exact(&mut body[start..])?;
            let mut end = String::new();
            reader.read_line(&mut end)?;
        }
    } else if let Some(length) = length {
        body.resize(length, 0);
        reader.read_exact(&mut body)?;
    } else {
        reader.read_to_end(&mut body)?;
    }
    Ok(body)
}

/// Follows the session's console over WebDriver BiDi until it ends.
fn listen_console(url: &str, console: &Mutex<Vec<String>>) {
    let Ok(mut socket) = WebSocket::connect(url) else {
        return;
    };
    let subscribe = json!({"id": 1, "method": "session.subscribe",
        "params": {"events": ["log.entryAdded"]}});
    if socket.send(&subscribe.to_string()).is_err() {
        return;
    }
    while let Ok(text) = socket.receive() {
        let Ok(message) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if message["method"] != "log.entryAdded" {
            continue;
        }
        let entry = &message["params"];
        let line = format!(
            "{}: {}",
            entry["level"].as_str().unwrap_or("info"),
            entry["text"].as_str().unwrap_or_default()
        );
        let mut kept = console.lock().unwrap();
        if kept.len() == CONSOLE_KEPT {
            kept.remove(0);
        }
        kept.push(line);
    }
}

/// Just enough of RFC 6455 for text frames on this machine.
struct WebSocket {
    stream: TcpStream,
}

impl WebSocket {
    fn connect(url: &str) -> std::io::Result<Self> {
        let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidInput, url.to_string());
        let rest = url.strip_prefix("ws://").ok_or_else(invalid)?;
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let mut stream = TcpStream::connect(authority)?;
        write!(
            stream,
            "GET /{path} HTTP/1.1\r\nHost: {authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            handshake_key()
        )?;
        // The handshake's answer, read a byte at a time so no frame is lost.
        let mut answer = Vec::new();
        let mut byte = [0u8];
        while !answer.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte)?;
            answer.push(byte[0]);
        }
        if !answer.starts_with(b"HTTP/1.1 101") {
            return Err(invalid());
        }
        Ok(Self { stream })
    }

    fn send(&mut self, text: &str) -> std::io::Result<()> {
        let payload = text.as_bytes();
        let mut frame = vec![0x81];
        match payload.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n if n <= 0xFFFF => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        // A client must mask; any mask will do.
        let mask = [0x52, 0x69, 0x64, 0x67];
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&frame)
    }

    /// The next text message; a close, or the stream ending, is an error.
    fn receive(&mut self) -> std::io::Result<String> {
        let mut message = Vec::new();
        loop {
            let mut head = [0u8; 2];
            self.stream.read_exact(&mut head)?;
            let (fin, opcode) = (head[0] & 0x80 != 0, head[0] & 0x0F);
            let mut length = (head[1] & 0x7F) as u64;
            if length == 126 {
                let mut n = [0u8; 2];
                self.stream.read_exact(&mut n)?;
                length = u16::from_be_bytes(n) as u64;
            } else if length == 127 {
                let mut n = [0u8; 8];
                self.stream.read_exact(&mut n)?;
                length = u64::from_be_bytes(n);
            }
            let mut payload = vec![0u8; length as usize];
            self.stream.read_exact(&mut payload)?;
            match opcode {
                0x8 => return Err(std::io::ErrorKind::ConnectionAborted.into()),
                0x9 | 0xA => continue, // Pings go unanswered: this is local.
                _ => message.extend_from_slice(&payload),
            }
            if fin {
                return Ok(String::from_utf8_lossy(&message).into_owned());
            }
        }
    }
}

/// A handshake's key: 16 random bytes in base64, as RFC 6455 asks.
fn handshake_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut bytes = Vec::with_capacity(16);
    for _ in 0..2 {
        // Each `RandomState` is seeded afresh from the system's randomness.
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(
            (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
                .map_or(0, |d| d.as_nanos()),
        );
        bytes.extend_from_slice(&hasher.finish().to_le_bytes());
    }
    base64(&bytes)
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_keys_are_sixteen_random_bytes() {
        assert_eq!(base64(b"any carnal pleas"), "YW55IGNhcm5hbCBwbGVhcw==");
        assert_eq!(base64(b"ab"), "YWI=");
        let (a, b) = (handshake_key(), handshake_key());
        assert_eq!(a.len(), 24);
        assert_ne!(a, b);
    }

    #[test]
    fn reads_bodies_by_length_and_in_chunks() {
        let mut sized = BufReader::new(&b"{\"value\":1}rest"[..]);
        assert_eq!(
            read_body(&mut sized, Some(11), false).unwrap(),
            b"{\"value\":1}"
        );
        let mut chunks = BufReader::new(&b"4\r\n{\"va\r\n7\r\nlue\":2}\r\n0\r\n\r\n"[..]);
        assert_eq!(
            read_body(&mut chunks, None, true).unwrap(),
            b"{\"value\":2}"
        );
    }
}
