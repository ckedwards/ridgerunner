//! The app's link to the helpers: each helper the browsers start listens on a
//! socket of its own, `<pid>.sock` in a private folder, and the app finds
//! them there. One connection carries one handoff: the app's `ask`, then the
//! helper's word on how it's going, and last the cookies or why there are
//! none. Its messages are framed as native messaging's are.
//!
//! - app → helper: `{"type":"status"}`, answered once; or
//!   `{"type":"ask","url":…,"check":…,"sites":[…]}`, then `{"type":"show"}`
//!   to bring its tab forward, or `{"type":"cancel"}`. Closing the
//!   connection cancels too.
//! - helper → app, for an ask: `{"type":"tab"}` once the extension has opened
//!   a tab for you to sign in, `{"type":"access"}` while it asks you for the
//!   site, and last `{"type":"cookies","cookies":[…]}` or
//!   `{"type":"failed","reason":…,"error":…}`.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::cookie::Cookie;
use crate::framing;

/// Where the helpers put their sockets: a private folder in the user's
/// runtime folder (Linux) or temporary one (macOS's is the user's own).
/// `RIDGERUNNER_EXTENSION_SOCKETS` moves it, for tests.
pub fn socket_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("RIDGERUNNER_EXTENSION_SOCKETS") {
        return dir.into();
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .unwrap_or_else(std::env::temp_dir)
        .join("ridgerunner-extension")
}

/// A running helper: the browser that started it, and how long ago.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub socket: PathBuf,
    pub pid: u32,
    /// As the extension reports it: `Firefox`, `Google Chrome`.
    pub browser: String,
    pub up_secs: u64,
}

/// The helpers running now. A socket nothing answers on was left by a helper
/// that died, and is removed.
pub fn helpers() -> Vec<Helper> {
    let Ok(entries) = std::fs::read_dir(socket_dir()) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "sock"))
        .collect();
    paths.sort();
    let mut found = Vec::new();
    for path in paths {
        match status(&path) {
            Ok(Some(h)) => found.push(h),
            // Up, but its extension hasn't said which browser it's in yet.
            Ok(None) => {}
            Err(_) => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    found
}

fn status(path: &Path) -> Result<Option<Helper>, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    framing::write(&mut stream, &json!({"type": "status"})).map_err(|e| e.to_string())?;
    let v = framing::read(&mut stream)
        .map_err(|e| e.to_string())?
        .ok_or("no answer")?;
    let Some(browser) = v["browser"].as_str().filter(|b| !b.is_empty()) else {
        return Ok(None);
    };
    Ok(Some(Helper {
        socket: path.to_path_buf(),
        pid: v["pid"].as_u64().unwrap_or(0) as u32,
        browser: browser.to_string(),
        up_secs: v["up_secs"].as_u64().unwrap_or(0),
    }))
}

/// What a handoff asks of the extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// The page to open in a tab if the browser isn't signed in.
    pub url: String,
    /// The test page: signed in once fetching it ends on it.
    pub check: String,
    /// The sites whose cookies to send: a host each, with its parent
    /// domain's cookies.
    pub sites: Vec<String>,
}

/// Why a handoff ended without cookies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The tab was closed before the sign-in finished.
    Closed,
    Cancelled,
    /// Access to the site wasn't allowed.
    Access,
    /// The helper or the extension went away.
    Gone,
    Other,
}

/// How a handoff is going.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// A tab is open for you to sign in.
    Tab,
    /// A tab asks you to allow the site.
    Access,
    Cookies(Vec<Cookie>),
    Failed(Reason, String),
}

impl Answer {
    pub fn from_message(v: &Value) -> Answer {
        match v["type"].as_str().unwrap_or("") {
            "tab" => Answer::Tab,
            "access" => Answer::Access,
            "cookies" => Answer::Cookies(
                v["cookies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| Cookie::from_extension(c).ok())
                    .collect(),
            ),
            "failed" => Answer::Failed(
                match v["reason"].as_str() {
                    Some("closed") => Reason::Closed,
                    Some("cancelled") => Reason::Cancelled,
                    Some("access") => Reason::Access,
                    Some("gone") => Reason::Gone,
                    _ => Reason::Other,
                },
                v["error"]
                    .as_str()
                    .unwrap_or("the handoff failed")
                    .to_string(),
            ),
            other => Answer::Failed(Reason::Other, format!("an unknown answer {other:?}")),
        }
    }

    /// Whether it's the last word.
    pub fn is_last(&self) -> bool {
        matches!(self, Answer::Cookies(_) | Answer::Failed(..))
    }
}

/// A handoff under way, on its connection to the helper.
pub struct Asking {
    stream: UnixStream,
}

impl Asking {
    pub fn start(helper: &Path, ask: &Ask) -> Result<Asking, String> {
        let mut stream =
            UnixStream::connect(helper).map_err(|e| format!("{}: {e}", helper.display()))?;
        framing::write(
            &mut stream,
            &json!({"type": "ask", "url": ask.url, "check": ask.check, "sites": ask.sites}),
        )
        .map_err(|e| e.to_string())?;
        Ok(Asking { stream })
    }

    /// The next word on it, waiting as long as the sign-in takes. The end of
    /// the connection is the helper gone.
    pub fn answer(&mut self) -> Answer {
        match framing::read(&mut self.stream) {
            Ok(Some(v)) => Answer::from_message(&v),
            Ok(None) => Answer::Failed(Reason::Gone, "the browser's helper went away".into()),
            Err(e) => Answer::Failed(Reason::Gone, e.to_string()),
        }
    }

    /// A handle to bring its tab forward or cancel it, from another thread.
    pub fn control(&self) -> Result<Control, String> {
        self.stream
            .try_clone()
            .map(Control)
            .map_err(|e| e.to_string())
    }
}

pub struct Control(UnixStream);

impl Control {
    pub fn show(&mut self) {
        let _ = framing::write(&mut self.0, &json!({"type": "show"}));
    }

    pub fn cancel(&mut self) {
        let _ = framing::write(&mut self.0, &json!({"type": "cancel"}));
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_from_their_messages() {
        assert_eq!(Answer::from_message(&json!({"type": "tab"})), Answer::Tab);
        let cookies = Answer::from_message(&json!({"type": "cookies", "cookies": [
            {"name": "a", "value": "1", "domain": "github.com"}, {"name": "broken"}
        ]}));
        match cookies {
            Answer::Cookies(c) => assert_eq!(c.len(), 1, "the broken one is left out"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            Answer::from_message(&json!({"type": "failed", "reason": "closed", "error": "x"})),
            Answer::Failed(Reason::Closed, "x".into())
        );
        assert!(Answer::Failed(Reason::Other, String::new()).is_last());
        assert!(!Answer::Tab.is_last());
    }
}
