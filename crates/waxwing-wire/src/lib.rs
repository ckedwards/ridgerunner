//! What `waxwing serve` and the program driving it (`ridged`) say to each
//! other over waxwing's stdin and stdout: one JSON object a line, an
//! [`Input`] in and an [`Output`] out.
//!
//! The first input is [`Input::Start`], the only one that carries the key.
//! Then the driver sends prompts, cancels, steers, the user's answers to
//! approvals, and its answers to waxwing's [`HostRequest`]s; waxwing sends
//! [`Event`]s, its requests of the host, and withdraws a request it no longer
//! wants answered (a command whose turn was cancelled).
//!
//! The transcript a front end draws is a list of [`Entry`]s, found by their
//! IDs. [`Event::Opened`] carries the whole list; after it, [`Event::Entry`]
//! adds or replaces one, [`Event::Hide`] takes one away, and
//! [`Event::Delta`] streams the part of a reply that isn't saved yet.
//!
//! The crate is serde alone, so `ridged` can carry these types without the
//! loop's dependencies. The config file is behind the `config` feature.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(feature = "config")]
pub mod config;

/// A message to waxwing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    /// Opens the session, new or saved. The first message, and the only one
    /// with the key.
    Start(Box<Start>),
    /// Starts a turn. `request` is the sender's ID for it: a prompt whose
    /// request is already in the session isn't taken again, so one sent
    /// twice after a dropped link does no harm.
    Prompt { request: String, text: String },
    /// Carries on a turn that was cut short when waxwing stopped
    /// ([`State::Interrupted`]).
    Resume,
    /// Stops the running turn, or the approval it waits on.
    Cancel,
    /// Words for the agent while its turn runs: they reach it between two
    /// requests to the model.
    Steer { request: String, text: String },
    /// The user's answer to an approval the agent waits on
    /// ([`Block::Approval`]).
    Approve { call: String, decision: Decision },
    /// The driver's answer to [`Output::Request`] `id`.
    Answer { id: u64, answer: HostAnswer },
}

/// What a session starts with.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Start {
    /// The session's ID: a new one starts a session, a saved one opens it.
    pub session: String,
    /// The worktree the agent works in. Its tools refuse paths outside it.
    pub dir: PathBuf,
    /// Where the session's log is kept. By default, in the user's state
    /// folder by the session's ID (`waxwing::store::default_path`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<PathBuf>,
    /// The provider's API key. Kept in memory only.
    pub key: Secret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// The context size, in tokens, at which the conversation is compacted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<u64>,
    /// The provider's address, for a proxy or a test's fake provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

/// The model a question is asked of when the caller names none: with an
/// Anthropic key, the small one, which is cheap and quick enough to wait on.
pub const QUICK_MODEL: &str = "claude-haiku-5-5";

/// The effort a question is asked at when the caller names none.
pub const QUICK_EFFORT: Effort = Effort::Low;

/// One question for the model, asked with no session and no tools: a system
/// prompt and a prompt, and the reply's text is all that comes back. Nothing
/// is saved for it.
///
/// It's one line on the pipe of `waxwing ask --pipe`, which `ridged` writes
/// with the key in it, as it writes a [`Start`]; the line is wiped once read.
/// It has no `Debug`, so the prompt can't be printed by accident.
#[derive(Serialize, Deserialize)]
pub struct Question {
    /// The system prompt. Empty for none.
    pub system: String,
    /// The one message the model is sent.
    pub prompt: String,
    /// The model's ID.
    pub model: String,
    pub effort: Effort,
    /// The provider's API key. Kept in memory only.
    pub key: Secret,
    /// The provider's address, for a proxy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

/// A message from waxwing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Output {
    Event {
        event: Event,
    },
    /// Something only the host can do. Answered with [`Input::Answer`].
    Request {
        id: u64,
        request: HostRequest,
    },
    /// Request `id` is no longer wanted: stop it, and don't answer.
    Withdraw {
        id: u64,
    },
}

/// What happened in the session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// The session as it stands, sent once it's open: every entry the user
    /// sees, in order, and its state.
    Opened {
        session: String,
        dir: PathBuf,
        model: String,
        effort: Effort,
        compact_at: u64,
        entries: Vec<Entry>,
        state: State,
        /// What the session has cost so far, in US dollars.
        cost: f64,
    },
    /// The session's state changed.
    State { state: State },
    /// A prompt was taken, and its turn starts. `duplicate` says it had been
    /// taken before, and nothing was done.
    Accepted {
        request: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        duplicate: bool,
    },
    /// A piece of entry `entry` as the model writes it, not saved yet. The
    /// saved [`Event::Entry`] with the same ID replaces what the pieces made.
    Delta { entry: String, delta: Delta },
    /// An entry saved: new, or a change to one with the same ID.
    Entry { entry: Entry },
    /// Entry `id` is no longer shown, as compaction's request to the model.
    Hide { id: String },
    /// One request to the model: its tokens and what it cost, and what the
    /// session has cost with it.
    Usage { usage: Usage, session_cost: f64 },
    /// A passing note from the loop, not saved, such as compaction starting.
    Notice { text: String },
    /// A turn ended.
    TurnEnded { stop: Stop },
    /// Something the driver sent couldn't be done.
    Error { message: String },
}

/// Where a session stands.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Waiting for a prompt.
    Idle,
    /// A turn is running.
    Running,
    /// The turn waits for the user's answer to an approval.
    Waiting,
    /// A turn was cut short when waxwing stopped, and can be carried on
    /// ([`Input::Resume`]) or left for a new prompt.
    Interrupted,
}

/// Why a turn ended.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Stop {
    /// The agent finished.
    Done,
    /// The user cancelled it.
    Cancelled,
    /// It waits for an approval; the turn goes on once it's answered.
    Waiting,
    /// It took as many steps as a turn may without the user.
    Limit,
    /// The model's provider failed, or the loop did.
    Error { message: String },
}

/// One message of the transcript.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub role: Role,
    /// When it was made, in seconds since 1970.
    pub at: i64,
    pub blocks: Vec<Block>,
    /// Sent while the turn ran ([`Input::Steer`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steer: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Agent,
}

/// A part of an entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    /// Markdown.
    Text { text: String },
    /// The model's summary of its thinking.
    Thinking { text: String },
    /// A tool call. `files` are the worktree's files it names, relative to
    /// the worktree; `summary` is a line saying what it does.
    ToolCall {
        id: String,
        name: String,
        input: Value,
        summary: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    /// What tool call `id` answered.
    ToolResult {
        id: String,
        error: bool,
        text: String,
    },
    /// The agent waits for the user to allow tool call `call`. Answered with
    /// [`Input::Approve`].
    Approval {
        call: String,
        name: String,
        input: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    /// A note from waxwing, such as compaction starting.
    Notice { text: String },
    /// An error from the model's provider.
    Error { text: String },
}

/// A piece of a reply as it streams.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Delta {
    Text {
        text: String,
    },
    Thinking {
        text: String,
    },
    /// A tool call, whole: the model has finished writing it.
    ToolCall {
        id: String,
        name: String,
        input: Value,
        summary: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
}

/// One request's tokens. `context` is the conversation's size as the model
/// saw it, which is what compaction is measured against.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub context: u64,
    /// In US dollars, from the model's prices; none for a model without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

/// How hard the model thinks.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 5] = [
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::Xhigh,
        Effort::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

impl std::str::FromStr for Effort {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Effort::ALL
            .into_iter()
            .find(|e| e.as_str() == s)
            .ok_or_else(|| format!("no effort \"{s}\": low, medium, high, xhigh or max"))
    }
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The user's answer to an approval.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    Allow,
    /// Refused, with what the model is told.
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

/// A tool call, as the host sees it when asked to review it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Whether it changes anything: an edit or a command.
    pub changes: bool,
}

/// What waxwing asks of the host.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostRequest {
    /// Whether tool call `call` may run. Answered with [`HostAnswer::Review`].
    Review { call: Call },
    /// Run `command` with `sh -c` in `dir`, in a terminal the user can see.
    /// Answered with [`HostAnswer::Ran`].
    Run {
        /// The tool call it's for.
        call: String,
        command: String,
        dir: PathBuf,
    },
    /// The problems a language server or checker sees in a file, after an
    /// edit. Answered with [`HostAnswer::Problems`].
    Problems { path: PathBuf },
    /// What the user is looking at. Answered with [`HostAnswer::Viewing`].
    Viewing,
}

/// The host's answer to a [`HostRequest`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostAnswer {
    Review {
        review: Review,
    },
    /// The command's output, cut to a size the host chooses, and its exit
    /// status: none when a signal ended it.
    Ran {
        output: String,
        status: Option<i32>,
    },
    /// The request couldn't be done.
    Failed {
        message: String,
    },
    Problems {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Viewing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        viewing: Option<Viewing>,
    },
}

/// A host's review of a tool call.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "review", rename_all = "snake_case")]
pub enum Review {
    Allow,
    Deny {
        reason: String,
    },
    /// The user decides: the turn stops with the question saved until
    /// [`Input::Approve`] answers it.
    Ask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
}

/// What the user is looking at.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Viewing {
    /// The file, relative to the worktree, if it's one of its files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The selected lines, from 1, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<(u32, u32)>,
}

/// A key, kept out of `Debug` output and wiped from memory when dropped. It
/// serializes as its text, for the one message that carries it.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Self {
        Secret(text)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Overwrites a string's bytes with zeros, as for a line that held a key.
pub fn wipe(text: &mut String) {
    // SAFETY: zero bytes are valid UTF-8, so the string stays a string.
    unsafe { text.as_mut_vec() }.fill(0);
    text.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_line_each_way() {
        let line = r#"{"type":"prompt","request":"r1","text":"fix it"}"#;
        assert_eq!(
            serde_json::from_str::<Input>(line).unwrap(),
            Input::Prompt {
                request: "r1".into(),
                text: "fix it".into()
            }
        );
        let out = Output::Event {
            event: Event::Delta {
                entry: "m1".into(),
                delta: Delta::Text { text: "Hi".into() },
            },
        };
        assert_eq!(
            serde_json::to_value(&out).unwrap(),
            json!({"type": "event", "event": {"kind": "delta", "entry": "m1", "delta": {"type": "text", "text": "Hi"}}})
        );
    }

    #[test]
    fn the_key_stays_out_of_debug() {
        let start = Start {
            session: "s".into(),
            dir: "/w".into(),
            log: None,
            key: Secret::new("sk-not-a-real-key".into()),
            model: None,
            effort: None,
            compact_at: None,
            base_url: None,
        };
        assert!(!format!("{start:?}").contains("sk-not"));
        let line = serde_json::to_string(&Input::Start(Box::new(start))).unwrap();
        assert!(
            line.contains("sk-not-a-real-key"),
            "the start message carries it"
        );
    }

    #[test]
    fn efforts_by_name() {
        assert_eq!("xhigh".parse::<Effort>().unwrap(), Effort::Xhigh);
        assert!("extreme".parse::<Effort>().is_err());
        assert_eq!(Effort::default(), Effort::Medium);
    }
}
