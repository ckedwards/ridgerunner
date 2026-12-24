//! What servers of different builds say to each other, on a socket each
//! keeps beside its own: `ridged-<build>.ctl`.
//!
//! After an update, the app's sessions are still in the old build's server,
//! which the new app can't speak to. The new build's server asks the old one
//! how a session is, to show it; passes on what the user types into it and
//! its new size, if the old one takes them; and ends it, when the user
//! restarts it.
//!
//! Unlike the app's protocol, which changes freely with each build, these
//! messages stay as they are in every build: a server asks them of one of
//! any other build, older or newer. Fields and asks are only ever added, and
//! a field one side doesn't know is left out.
//!
//! A connection carries one ask, a line of JSON, then the `bytes` bytes of
//! input it announces, if any; and its answer: a line of JSON, then the
//! `bytes` bytes of terminal output it announces.
//!
//! A server that doesn't know an ask closes the connection unanswered.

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
    /// Types the `bytes` bytes that follow into session `session` of app
    /// `owner`, unless an app is attached: keys, pastes and mouse reports,
    /// as its own app would send them. Added after `Look` and `End`: a
    /// server that takes it says so in its answers to `Look`.
    Write {
        owner: String,
        session: String,
        bytes: u64,
    },
    /// Resizes session `session` of app `owner`, unless an app is attached.
    /// Added with `Write`.
    Resize {
        owner: String,
        session: String,
        cols: u16,
        rows: u16,
    },
}

impl Ask {
    /// How many bytes of input follow the ask.
    fn bytes(&self) -> u64 {
        match self {
            Self::Write { bytes, .. } => *bytes,
            _ => 0,
        }
    }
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
    /// In an answer to `Look`: the server takes `Write` and `Resize` for the
    /// session. Builds from before them leave it out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub input: bool,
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

/// The most input a `Write` carries: a longer paste goes in several.
pub const MAX_INPUT: usize = 1024 * 1024;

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
/// nothing that reads, as to an ask it doesn't know.
pub fn ask(socket: &Path, ask: &Ask) -> Option<(Answer, Vec<u8>)> {
    ask_with(socket, ask, &[])
}

/// Types `input` into a session, as [`Ask::Write`]; `None` as for [`ask`].
pub fn write(socket: &Path, owner: &str, session: &str, input: &[u8]) -> Option<Answer> {
    let ask = Ask::Write {
        owner: owner.into(),
        session: session.into(),
        bytes: input.len() as u64,
    };
    ask_with(socket, &ask, input).map(|(answer, _)| answer)
}

/// Asks, with the input the ask announces after it.
fn ask_with(socket: &Path, ask: &Ask, input: &[u8]) -> Option<(Answer, Vec<u8>)> {
    debug_assert_eq!(ask.bytes(), input.len() as u64);
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(TIMEOUT)).ok()?;
    let mut message = serde_json::to_vec(ask).ok()?;
    message.push(b'\n');
    message.extend_from_slice(input);
    stream.write_all(&message).ok()?;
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

/// The ask on a connection to this server, with the input it announces;
/// `None` for one that doesn't read, as from a later build's ask this one
/// doesn't know.
pub fn read_ask(stream: &UnixStream) -> Option<(Ask, Vec<u8>)> {
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    (&mut reader).take(64 * 1024).read_line(&mut line).ok()?;
    let ask: Ask = serde_json::from_str(line.trim_end()).ok()?;
    if ask.bytes() > MAX_INPUT as u64 {
        return None;
    }
    let mut input = vec![0; ask.bytes() as usize];
    reader.read_exact(&mut input).ok()?;
    Some((ask, input))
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
        // An answer from before `Write` takes no input.
        assert!(!answer.input);
        let answer: Answer = serde_json::from_str(r#"{"status":"detached","input":true}"#).unwrap();
        assert!(answer.input);
        assert_eq!(
            serde_json::to_string(&Answer::status(Status::Detached)).unwrap(),
            r#"{"status":"detached","to":0,"reset":false,"bytes":0}"#
        );
    }

    #[test]
    fn writes_and_resizes_keep_their_words() {
        let write = Ask::Write {
            owner: "app".into(),
            session: "s".into(),
            bytes: 2,
        };
        assert_eq!(
            serde_json::to_string(&write).unwrap(),
            r#"{"ask":"write","owner":"app","session":"s","bytes":2}"#
        );
        let resize = Ask::Resize {
            owner: "app".into(),
            session: "s".into(),
            cols: 100,
            rows: 30,
        };
        assert_eq!(
            serde_json::to_string(&resize).unwrap(),
            r#"{"ask":"resize","owner":"app","session":"s","cols":100,"rows":30}"#
        );
    }

    /// A socket in a folder of its own, removed after.
    struct Listening(PathBuf, std::os::unix::net::UnixListener);

    impl Listening {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ridged-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let socket = socket(&dir, "old");
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            Self(dir, listener)
        }

        fn socket(&self) -> PathBuf {
            socket(&self.0, "old")
        }
    }

    impl Drop for Listening {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_write_carries_its_input_and_the_next_ask_follows() {
        let listening = Listening::new("builds-write");
        let socket = listening.socket();
        let answering = std::thread::spawn(move || {
            let mut heard = Vec::new();
            for stream in listening.1.incoming().take(2) {
                let stream = stream.unwrap();
                heard.push(read_ask(&stream).unwrap());
                write_answer(&stream, Answer::status(Status::Detached), b"").unwrap();
            }
            heard
        });
        // Over the 64 KiB the ask's line may take.
        let paste: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let answer = write(&socket, "app", "s", &paste).unwrap();
        assert_eq!(Status::of(&answer), Status::Detached);
        let resize = Ask::Resize {
            owner: "app".into(),
            session: "s".into(),
            cols: 100,
            rows: 30,
        };
        ask(&socket, &resize).unwrap();
        let heard = answering.join().unwrap();
        assert_eq!(
            heard[0],
            (
                Ask::Write {
                    owner: "app".into(),
                    session: "s".into(),
                    bytes: paste.len() as u64,
                },
                paste
            )
        );
        assert_eq!(heard[1], (resize, Vec::new()));
    }

    /// The asks a build from before `Write` knew, read as it read them.
    #[derive(Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    #[allow(dead_code)] // only read, to see whether it reads
    enum OldAsk {
        Look {
            owner: String,
            session: String,
            from: u64,
        },
        End {
            owner: String,
            session: String,
        },
    }

    #[test]
    fn a_server_from_before_writes_leaves_them_unanswered() {
        let listening = Listening::new("builds-old");
        let socket = listening.socket();
        std::thread::spawn(move || {
            for stream in listening.1.incoming() {
                let stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new((&stream).take(64 * 1024))
                    .read_line(&mut line)
                    .unwrap();
                if serde_json::from_str::<OldAsk>(line.trim_end()).is_ok() {
                    // As it answered, with no word of input.
                    write_answer(&stream, Answer::status(Status::Detached), b"").unwrap();
                }
            }
        });
        let look = Ask::Look {
            owner: "app".into(),
            session: "s".into(),
            from: 0,
        };
        let (answer, _) = ask(&socket, &look).unwrap();
        assert!(!answer.input, "an old server took input");
        assert_eq!(write(&socket, "app", "s", b"ls\r"), None);
        let resize = Ask::Resize {
            owner: "app".into(),
            session: "s".into(),
            cols: 100,
            rows: 30,
        };
        assert_eq!(ask(&socket, &resize), None);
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
