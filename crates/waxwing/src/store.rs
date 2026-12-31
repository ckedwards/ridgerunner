//! The session store: an append-only log for each session, one JSON record a
//! line, written and synced before the loop takes its next step.
//!
//! The first line is a header ([`Header`]); every other line is a [`Record`],
//! numbered. The conversation is what the records make when replayed in
//! order: an append pushes a message (the library's own message type, as
//! JSON), the others change one found by its ID. Nothing is ever rewritten
//! or removed, so every message stays for the user: compaction hides the old
//! ones from the model and adds its summary, message by message.
//!
//! The format is a seam later work relies on: undo keeps the conversation
//! and tells the model what was undone with a note; a review saves its question and answer as messages; `ridged`
//! reads nothing here, and learns of the log through waxwing's events.
//!
//! A crash can leave a last line half written. Opening the log drops it, and
//! the step that wrote it runs again.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use oi_kit_provider_types::conversation::Conversation;
use oi_kit_provider_types::conversation::message::{Message, MessageContent};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The format's version, in the header.
pub const VERSION: u32 = 1;

/// The log's first line.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Header {
    pub waxwing: u32,
    pub session: String,
    /// The worktree the session works in.
    pub dir: PathBuf,
    /// When it was made, in seconds since 1970.
    pub created: i64,
}

/// A change to the conversation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Record {
    /// A message pushed onto the conversation. A message whose ID is the
    /// last one's continues it, as a streamed reply's pieces do.
    Append { message: Box<Message> },
    /// Who sees message `id`: the user, the model, both or neither.
    Visibility { id: String, user: bool, agent: bool },
    /// A note an operation of the loop keeps on message `id`.
    Note {
        id: String,
        operation: String,
        key: String,
        value: Value,
    },
    /// Fields merged into tool call `call`'s metadata, as the mark that a
    /// command has started.
    ToolMeta { call: String, patch: Value },
    /// The context size the model last reported, in tokens.
    Context { tokens: i64 },
    /// One request's tokens and cost, so the session's cost is known on
    /// opening it again.
    Usage { usage: waxwing_wire::Usage },
    /// The whole conversation, replaced: only when a change can't be told
    /// message by message.
    Replace { messages: Vec<Message> },
}

/// A line of the log after the header.
#[derive(Serialize, Deserialize)]
struct Line {
    seq: u64,
    /// Milliseconds since 1970.
    at: i64,
    #[serde(flatten)]
    record: Record,
}

/// The conversation as the records make it.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub conversation: Conversation,
    pub context: Option<i64>,
    /// What the session's requests have cost, in US dollars, of those with
    /// prices.
    pub cost: f64,
}

impl State {
    /// Applies a record. Returns the IDs of the messages it changed.
    pub fn apply(&mut self, record: &Record) -> Vec<String> {
        match record {
            Record::Append { message } => {
                let before = self.conversation.len();
                self.conversation.push((**message).clone());
                // A message with no content and only metadata (where the reply
                // stopped, which model answered) changes the message before it.
                let changed = if self.conversation.len() > before {
                    self.conversation.last()
                } else {
                    message
                        .id
                        .as_deref()
                        .and_then(|id| self.find(id))
                        .or(self.conversation.last())
                };
                changed.and_then(|m| m.id.clone()).into_iter().collect()
            }
            Record::Visibility { id, user, agent } => {
                self.each_with_id(id, |m| {
                    m.metadata.user_visible = *user;
                    m.metadata.agent_visible = *agent;
                });
                vec![id.clone()]
            }
            Record::Note {
                id,
                operation,
                key,
                value,
            } => {
                self.each_with_id(id, |m| {
                    m.metadata.set_operation_note(operation, key, value.clone())
                });
                vec![id.clone()]
            }
            Record::ToolMeta { call, patch } => {
                let mut changed = Vec::new();
                for m in self.conversation.messages_mut() {
                    for c in &mut m.content {
                        if let MessageContent::ToolRequest(r) = c
                            && r.id == *call
                        {
                            merge(
                                r.tool_meta
                                    .get_or_insert_with(|| Value::Object(Default::default())),
                                patch,
                            );
                            changed.extend(m.id.clone());
                        }
                    }
                }
                changed
            }
            Record::Context { tokens } => {
                self.context = Some(*tokens);
                Vec::new()
            }
            Record::Usage { usage } => {
                self.cost += usage.cost.unwrap_or_default();
                Vec::new()
            }
            Record::Replace { messages } => {
                self.conversation = Conversation::new_unvalidated(messages.clone());
                messages.iter().filter_map(|m| m.id.clone()).collect()
            }
        }
    }

    /// The message with `id`.
    pub fn find(&self, id: &str) -> Option<&Message> {
        self.conversation
            .messages()
            .iter()
            .find(|m| m.id.as_deref() == Some(id))
    }

    fn each_with_id(&mut self, id: &str, mut f: impl FnMut(&mut Message)) {
        for m in self
            .conversation
            .messages_mut()
            .iter_mut()
            .filter(|m| m.id.as_deref() == Some(id))
        {
            f(m)
        }
    }
}

/// Merges `patch`'s fields into `into`, objects field by field.
fn merge(into: &mut Value, patch: &Value) {
    match (into, patch) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (into, patch) => *into = patch.clone(),
    }
}

/// The records that take `before` to `after`, message by message: the
/// visibility of each message that's in both and changed, then each new
/// message, appended. Compaction gives a whole new conversation; it keeps
/// every message in order and adds its own at the end, so it's always told
/// this way. Anything else is one [`Record::Replace`].
pub fn diff(before: &Conversation, after: &Conversation) -> Vec<Record> {
    let old = before.messages();
    let new = after.messages();
    let kept = old.len() <= new.len()
        && old.iter().zip(new).all(|(a, b)| {
            a.id.is_some() && a.id == b.id && a.content == b.content && a.role == b.role
        });
    if !kept {
        return vec![Record::Replace {
            messages: new.clone(),
        }];
    }
    let mut records = Vec::new();
    for (a, b) in old.iter().zip(new) {
        if a.metadata != b.metadata {
            if (a.metadata.user_visible, a.metadata.agent_visible)
                != (b.metadata.user_visible, b.metadata.agent_visible)
            {
                records.push(Record::Visibility {
                    id: b.id.clone().unwrap_or_default(),
                    user: b.metadata.user_visible,
                    agent: b.metadata.agent_visible,
                });
            }
            let mut a = a.metadata.clone();
            a.user_visible = b.metadata.user_visible;
            a.agent_visible = b.metadata.agent_visible;
            if a != b.metadata {
                // Something besides visibility changed: say it whole.
                return vec![Record::Replace {
                    messages: new.clone(),
                }];
            }
        }
    }
    records.extend(new[old.len()..].iter().map(|m| Record::Append {
        message: Box::new(m.clone()),
    }));
    records
}

/// A session's log, open.
pub struct Store {
    path: PathBuf,
    header: Header,
    inner: Mutex<Inner>,
}

struct Inner {
    file: Locked,
    seq: u64,
    state: State,
}

/// The log's file, locked, and unlocked when it's dropped.
///
/// Closing the file isn't enough: the lock lasts until every copy of its
/// descriptor is closed, and a process another thread is starting holds one
/// from its fork until its exec. Opening the session again in that moment
/// would find it still locked.
struct Locked(File);

impl Locked {
    fn new(file: File) -> Result<Locked, TryLockError> {
        file.try_lock()?;
        Ok(Locked(file))
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // Failing that, closing the file unlocks it, if later.
        let _ = self.0.unlock();
    }
}

/// Where a session's log is kept when nothing says: the user's state folder,
/// `$XDG_STATE_HOME/waxwing/sessions/<id>.jsonl`, else
/// `~/.local/state/waxwing/sessions/<id>.jsonl`.
pub fn default_path(session: &str) -> Result<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .ok_or_else(|| anyhow!("no home folder to keep the session in"))?;
    Ok(base
        .join("waxwing/sessions")
        .join(format!("{session}.jsonl")))
}

/// Whether a session ID can name a file: letters, digits, `-` and `_`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Store {
    /// Opens the log at `path`, or makes it with `header` if there's none.
    /// A log that's there must be for the same session.
    pub fn open(path: &Path, header: Header) -> Result<Store> {
        if let Some(dir) = path.parent() {
            create_private_dir(dir)?;
        }
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options
            .open(path)
            .with_context(|| format!("opening {}", path.display()))?;
        // One writer: a second waxwing on the same session, as when a new
        // ridged starts one while an old one's still runs, is refused. The
        // lock ends when the store is dropped, after its last write, or when
        // the process ends.
        let mut locked = match Locked::new(file) {
            Ok(locked) => locked,
            Err(TryLockError::WouldBlock) => {
                bail!("session {} is open in another waxwing", header.session)
            }
            Err(TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("locking {}", path.display()));
            }
        };
        let file = &mut locked.0;
        let (found, seq, state, good) = replay(file, path)?;
        let header = match found {
            Some(found) => {
                if found.session != header.session {
                    bail!(
                        "{} is session {}, not {}",
                        path.display(),
                        found.session,
                        header.session
                    );
                }
                found
            }
            None => {
                file.set_len(0)?;
                writeln!(file, "{}", serde_json::to_string(&header)?)?;
                file.sync_data()?;
                header
            }
        };
        if let Some(len) = good {
            // A half-written last line, from a crash: drop it.
            file.set_len(len)?;
            file.seek(SeekFrom::End(0))?;
        }
        Ok(Store {
            path: path.to_path_buf(),
            header,
            inner: Mutex::new(Inner {
                file: locked,
                seq,
                state,
            }),
        })
    }

    /// Reads a saved session's header, without opening it for writing.
    pub fn read_header(path: &Path) -> Result<Header> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut first = String::new();
        BufReader::new(file).read_line(&mut first)?;
        serde_json::from_str(&first).with_context(|| format!("{} has no header", path.display()))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The conversation as it stands.
    pub fn state(&self) -> State {
        self.inner.lock().unwrap().state.clone()
    }

    /// Reads the state without copying it.
    pub fn with_state<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.inner.lock().unwrap().state)
    }

    /// Writes `records`, synced to disk, and applies them. Returns the IDs of
    /// the messages they changed, each once, in order.
    pub fn write(&self, records: Vec<Record>) -> Result<Vec<String>> {
        let records = coalesce(records);
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let mut inner = self.inner.lock().unwrap();
        let at = now_ms();
        let mut text = String::new();
        let mut seq = inner.seq;
        for record in &records {
            seq += 1;
            let line = Line {
                seq,
                at,
                record: record.clone(),
            };
            text.push_str(&serde_json::to_string(&line)?);
            text.push('\n');
        }
        inner.file.0.write_all(text.as_bytes())?;
        inner.file.0.sync_data()?;
        inner.seq = seq;
        let mut changed: Vec<String> = Vec::new();
        for record in &records {
            for id in inner.state.apply(record) {
                if !changed.contains(&id) {
                    changed.push(id);
                }
            }
        }
        Ok(changed)
    }
}

/// Joins a streamed reply's pieces, so the log keeps a message where the
/// stream sent dozens: consecutive appends of one message ID, each with
/// content, become one. Replaying the joined message gives what replaying
/// the pieces would.
fn coalesce(records: Vec<Record>) -> Vec<Record> {
    let mut out: Vec<Record> = Vec::new();
    for record in records {
        if let (Some(Record::Append { message: last }), Record::Append { message }) =
            (out.last_mut(), &record)
            && message.id.is_some()
            && last.id == message.id
            && !message.content.is_empty()
            && !last.content.is_empty()
        {
            let mut joined = Conversation::new_unvalidated([(**last).clone()]);
            joined.push((**message).clone());
            if joined.len() == 1 {
                **last = joined.messages()[0].clone();
                continue;
            }
        }
        out.push(record);
    }
    out
}

/// Reads the log: its header, last sequence number and state, and the
/// length to cut it to if its last line is half written.
fn replay(file: &mut File, path: &Path) -> Result<(Option<Header>, u64, State, Option<u64>)> {
    file.seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::new(&*file);
    let mut header = None;
    let mut state = State::default();
    let mut seq = 0;
    let mut offset = 0u64;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok((header, seq, state, None));
        }
        let complete = line.ends_with('\n');
        let parsed = if header.is_none() {
            serde_json::from_str::<Header>(&line).map(|h| {
                header = Some(h);
            })
        } else {
            serde_json::from_str::<Line>(&line).map(|l| {
                seq = l.seq;
                state.apply(&l.record);
            })
        };
        match parsed {
            Ok(()) if complete => offset += n as u64,
            // A last line cut short, or one that doesn't parse: a write the
            // crash interrupted. Anything after it means the log is damaged.
            _ => {
                let mut rest = String::new();
                if reader.read_line(&mut rest)? > 0 {
                    bail!(
                        "{}: line at byte {offset} doesn't read, and more follows",
                        path.display()
                    );
                }
                if header.is_none() && offset == 0 {
                    return Ok((None, 0, State::default(), Some(0)));
                }
                return Ok((header, seq, state, Some(offset)));
            }
        }
    }
}

fn create_private_dir(dir: &Path) -> Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(dir)
        .with_context(|| format!("making {}", dir.display()))
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oi_kit_provider_types::conversation::message::Message;

    fn header() -> Header {
        Header {
            waxwing: VERSION,
            session: "s1".into(),
            dir: "/w".into(),
            created: 0,
        }
    }

    fn msg(id: &str, text: &str) -> Message {
        let mut m = Message::assistant().with_text(text);
        m.id = Some(id.into());
        m
    }

    #[test]
    fn written_records_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s1.jsonl");
        {
            let store = Store::open(&path, header()).unwrap();
            store
                .write(vec![
                    Record::Append {
                        message: Box::new(Message::user().with_text("hi").with_id("u1")),
                    },
                    Record::Append {
                        message: Box::new(msg("a1", "Hel")),
                    },
                    Record::Append {
                        message: Box::new(msg("a1", "lo")),
                    },
                    Record::Visibility {
                        id: "u1".into(),
                        user: true,
                        agent: false,
                    },
                ])
                .unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.lines().count(),
            4,
            "header, and the pieces joined:\n{text}"
        );
        let store = Store::open(&path, header()).unwrap();
        let state = store.state();
        let m = state.conversation.messages();
        assert_eq!(m.len(), 2);
        assert_eq!(m[1].as_concat_text(), "Hello");
        assert!(!m[0].metadata.agent_visible);
        assert!(
            Store::open(
                &path,
                Header {
                    session: "other".into(),
                    ..header()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn a_session_has_one_writer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let first = Store::open(&path, header()).unwrap();
        let second = Store::open(&path, header()).err().unwrap();
        assert!(
            second.to_string().contains("open in another waxwing"),
            "{second}"
        );
        drop(first);
        Store::open(&path, header()).unwrap();
    }

    /// A process being started holds a copy of every open file until its
    /// exec, here one that lasts.
    #[test]
    fn a_closed_session_opens_again_while_a_copy_of_its_file_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let first = Store::open(&path, header()).unwrap();
        let _copy = first.inner.lock().unwrap().file.0.try_clone().unwrap();
        drop(first);
        Store::open(&path, header()).unwrap();
    }

    #[test]
    fn a_torn_last_line_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s1.jsonl");
        Store::open(&path, header())
            .unwrap()
            .write(vec![Record::Append {
                message: Box::new(msg("a1", "kept")),
            }])
            .unwrap();
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(br#"{"seq":2,"at":0,"op":"app"#).unwrap();
        drop(f);
        let store = Store::open(&path, header()).unwrap();
        assert_eq!(store.state().conversation.len(), 1);
        store
            .write(vec![Record::Append {
                message: Box::new(msg("a2", "after")),
            }])
            .unwrap();
        drop(store);
        let store = Store::open(&path, header()).unwrap();
        assert_eq!(store.state().conversation.len(), 2);
    }

    #[test]
    fn compaction_is_told_message_by_message() {
        let before = Conversation::new_unvalidated([msg("a", "one"), msg("b", "two")]);
        let mut after = before.clone();
        after.messages_mut()[0].metadata.agent_visible = false;
        after.push(msg("c", "summary"));
        let records = diff(&before, &after);
        assert_eq!(records.len(), 2, "{records:?}");
        assert!(matches!(&records[0], Record::Visibility { id, agent: false, .. } if id == "a"));
        assert!(matches!(&records[1], Record::Append { .. }));

        let reordered = Conversation::new_unvalidated([msg("b", "two"), msg("a", "one")]);
        assert!(matches!(
            diff(&before, &reordered)[..],
            [Record::Replace { .. }]
        ));
    }

    #[test]
    fn a_tool_call_is_marked() {
        let mut state = State::default();
        let call = Message::assistant()
            .with_tool_request(
                "call-1",
                Ok(rmcp::model::CallToolRequestParams::new("shell")),
            )
            .with_id("a1");
        state.apply(&Record::Append {
            message: Box::new(call),
        });
        let changed = state.apply(&Record::ToolMeta {
            call: "call-1".into(),
            patch: serde_json::json!({"waxwing": {"started": true}}),
        });
        assert_eq!(changed, vec!["a1".to_string()]);
        let MessageContent::ToolRequest(r) = &state.conversation.messages()[0].content[0] else {
            panic!()
        };
        assert_eq!(r.tool_meta.as_ref().unwrap()["waxwing"]["started"], true);
    }
}
