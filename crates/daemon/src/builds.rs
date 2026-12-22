//! What servers of different builds say to each other, on a socket each
//! keeps beside its own: `ridged-<build>.ctl`.
//!
//! After an update, the app's sessions are still in the old build's server,
//! which the new app can't speak to. The new build's server asks the old one
//! how a session is, to show it, and to end it, when the user restarts it.
//!
//! Unlike the app's protocol, which changes freely with each build, these
//! messages stay as they are in every build: a server asks them of one of
//! any other build, older or newer. Fields and asks are only ever added, and
//! a field one side doesn't know is left out.
//!
//! A connection carries one ask, a line of JSON, and its answer: a line of
//! JSON, then the `bytes` bytes of terminal output it announces.

use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

/// What one server asks of another.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// How session `session` of app `owner` is, with its output since byte
    /// `from` of all it has had.
    Look {
        owner: String,
        session: String,
        from: u64,
    },
    /// Ends session `session` of app `owner`, unless an app is attached.
    End { owner: String, session: String },
}

/// The answer, before the output it announces.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Answer {
    /// `detached`, `attached`, `missing` or `ended`; read with [`Status`].
    pub status: String,
    /// The agent's last reported state, as `ridged hook` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// How many bytes of output the session has had: where to look from
    /// next.
    #[serde(default)]
    pub to: u64,
    /// The output that follows is all the session keeps, to draw its
    /// screen from, rather than what came since `from`.
    #[serde(default)]
    pub reset: bool,
    /// How many bytes of output follow.
    #[serde(default)]
    pub bytes: u64,
}

/// An answer's status, read leniently: a word this build doesn't know is
/// `Missing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// There, with no app attached.
    Detached,
    /// There, and an app is attached: not this app's to show or end.
    Attached,
    Missing,
    Ended,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Self::Detached => "detached",
            Self::Attached => "attached",
            Self::Missing => "missing",
            Self::Ended => "ended",
        }
    }

    pub fn of(answer: &Answer) -> Self {
        [Self::Detached, Self::Attached, Self::Ended]
            .into_iter()
            .find(|s| s.word() == answer.status)
            .unwrap_or(Self::Missing)
    }
}

impl Answer {
    pub fn status(status: Status) -> Self {
        Self {
            status: status.word().into(),
            ..Self::default()
        }
    }
}

/// The most output an answer carries: more than a session keeps.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// How long an ask may take, ending a session included.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The control socket of build `build`'s server in `dir`.
pub fn socket(dir: &Path, build: &str) -> PathBuf {
    dir.join(format!("ridged-{build}.ctl"))
}

/// The control sockets in `dir` of servers of builds other than `own`,
/// newest first.
pub fn others(dir: &Path, own: &str) -> Vec<PathBuf> {
    let mine = socket(dir, own);
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| *path != mine)
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("ridged-") && n.ends_with(".ctl"))
        })
        .map(|path| {
            let modified = (std::fs::metadata(&path).and_then(|m| m.modified()))
                .unwrap_or(std::time::UNIX_EPOCH);
            (modified, path)
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.into_iter().map(|(_, path)| path).collect()
}

/// Asks the server at `socket`; `None` if it isn't there or answers
/// nothing that reads.
pub fn ask(socket: &Path, ask: &Ask) -> Option<(Answer, Vec<u8>)> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(TIMEOUT)).ok()?;
    let mut line = serde_json::to_vec(ask).ok()?;
    line.push(b'\n');
    stream.write_all(&line).ok()?;
    let mut reader = BufReader::new(stream);
    let mut header = String::new();
    reader.read_line(&mut header).ok()?;
    let answer: Answer = serde_json::from_str(header.trim_end()).ok()?;
    if answer.bytes > MAX_BYTES {
        return None;
    }
    let mut bytes = vec![0; answer.bytes as usize];
    reader.read_exact(&mut bytes).ok()?;
    Some((answer, bytes))
}

/// The ask on a connection to this server; `None` for one that doesn't
/// read, as from a later build's ask this one doesn't know.
pub fn read_ask(stream: &UnixStream) -> Option<Ask> {
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    let mut line = String::new();
    BufReader::new(stream.take(64 * 1024))
        .read_line(&mut line)
        .ok()?;
    serde_json::from_str(line.trim_end()).ok()
}

/// Answers on a connection to this server, with `output` after.
pub fn write_answer(
    mut stream: &UnixStream,
    mut answer: Answer,
    output: &[u8],
) -> std::io::Result<()> {
    stream.set_write_timeout(Some(TIMEOUT))?;
    answer.bytes = output.len() as u64;
    let mut message = serde_json::to_vec(&answer).map_err(std::io::Error::other)?;
    message.push(b'\n');
    message.extend_from_slice(output);
    stream.write_all(&message)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words on the wire, as every build must keep reading them.
    #[test]
    fn asks_and_answers_keep_their_words() {
        let look = Ask::Look {
            owner: "app".into(),
            session: "~/w#1/agent".into(),
            from: 7,
        };
        assert_eq!(
            serde_json::to_string(&look).unwrap(),
            r#"{"ask":"look","owner":"app","session":"~/w#1/agent","from":7}"#
        );
        let end = Ask::End {
            owner: "app".into(),
            session: "s".into(),
        };
        assert_eq!(
            serde_json::to_string(&end).unwrap(),
            r#"{"ask":"end","owner":"app","session":"s"}"#
        );
        let answer: Answer = serde_json::from_str(
            r#"{"status":"detached","agent":"done","to":12,"reset":true,"bytes":3,"later":1}"#,
        )
        .unwrap();
        assert_eq!(Status::of(&answer), Status::Detached);
        assert_eq!(answer.agent.as_deref(), Some("done"));
        assert_eq!((answer.to, answer.reset, answer.bytes), (12, true, 3));
        // A word a later build added reads as missing.
        let answer: Answer = serde_json::from_str(r#"{"status":"moved"}"#).unwrap();
        assert_eq!(Status::of(&answer), Status::Missing);
    }

    #[test]
    fn only_other_builds_control_sockets_are_found() {
        let dir = std::env::temp_dir().join(format!("ridged-builds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "ridged-old.ctl",
            "ridged-new.ctl",
            "ridged-old.sock",
            "x.ctl",
        ] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        assert_eq!(others(&dir, "new"), [dir.join("ridged-old.ctl")]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
