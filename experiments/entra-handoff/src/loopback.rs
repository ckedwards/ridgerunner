//! A one-shot HTTP listener on the loopback address, which catches the browser's redirect back
//! from the sign-in.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// What the redirect carried: the query's pairs, and the address it came from.
pub struct Hit {
    pub query: Vec<(String, String)>,
    pub peer: SocketAddr,
}

impl Hit {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

pub struct Listener {
    pub port: u16,
    /// Whether `[::1]` is listened on too, for a redirect to `localhost`.
    pub ipv6: bool,
    hits: mpsc::Receiver<Hit>,
}

impl Listener {
    /// Listens on `127.0.0.1:port` (0 for any free port), and on `[::1]` at the same port when
    /// `ipv6` asks, as a browser may resolve `localhost` to either.
    pub fn bind(port: u16, ipv6: bool) -> std::io::Result<Listener> {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = v4.local_addr()?.port();
        let v6 = if ipv6 {
            TcpListener::bind((Ipv6Addr::LOCALHOST, port)).ok()
        } else {
            None
        };
        let (tx, hits) = mpsc::channel();
        let ipv6 = v6.is_some();
        for listener in std::iter::once(v4).chain(v6) {
            let tx = tx.clone();
            thread::spawn(move || serve(listener, tx));
        }
        Ok(Listener { port, ipv6, hits })
    }

    /// The first request that carries `code` or `error`, or none by `timeout`.
    pub fn wait(&self, timeout: Duration) -> Option<Hit> {
        self.hits.recv_timeout(timeout).ok()
    }
}

fn serve(listener: TcpListener, tx: mpsc::Sender<Hit>) {
    for stream in listener.incoming().flatten() {
        let Ok(peer) = stream.peer_addr() else {
            continue;
        };
        match handle(stream) {
            Some(query) => {
                if tx.send(Hit { query, peer }).is_err() {
                    return;
                }
            }
            None => continue,
        }
    }
}

/// Answers one request. Returns its query when it is the redirect.
fn handle(mut stream: TcpStream) -> Option<Vec<(String, String)>> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).ok()?;
    // Drain the headers, so the browser isn't reset mid-send.
    let mut line = String::new();
    let mut total = 0;
    while reader.read_line(&mut line).ok()? > 2 && total < 16 * 1024 {
        total += line.len();
        line.clear();
    }

    let mut parts = request_line.split_whitespace();
    let (method, target) = (parts.next()?, parts.next()?);
    let query: Vec<(String, String)> = url::Url::parse(&format!("http://loopback{target}"))
        .ok()?
        .query_pairs()
        .into_owned()
        .collect();
    let is_redirect = method == "GET" && query.iter().any(|(k, _)| k == "code" || k == "error");

    let (status, body) = if is_redirect {
        let error = query
            .iter()
            .find(|(k, _)| k == "error_description" || k == "error")
            .map(|(_, v)| v.as_str());
        let body = match error {
            None => {
                "<h1>Ridgerunner got the sign-in.</h1><p>You can close this tab.</p>".to_owned()
            }
            Some(e) => format!(
                "<h1>The sign-in came back with an error.</h1><pre>{}</pre>",
                escape(e)
            ),
        };
        ("200 OK", body)
    } else {
        ("404 Not Found", "Not the redirect.".to_owned())
    };
    let page = format!(
        "<!DOCTYPE html><meta charset=utf-8><title>Ridgerunner</title>\
         <body style=\"font-family: system-ui; margin: 3em\">{body}</body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    is_redirect.then_some(query)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
