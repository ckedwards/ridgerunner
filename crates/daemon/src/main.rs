//! `ridged`, the daemon: files, git status, a watcher and terminal
//! sessions, for one user on one host or in one container.
//!
//! - `ridged connect` is what the app runs over `ssh` or `docker exec`: it
//!   passes its stdin and stdout through to the server's socket, starting the
//!   server first if none is running. A dropped link ends only this process.
//! - `ridged serve` is the server: it outlives connections, so terminal
//!   sessions do too, and a client that connects again attaches to them.
//!
//! - `ridged hook <state>` is what an agent's hooks run, in a session: it
//!   tells the server the agent's state, from the session named in
//!   `RIDGE_SESSION`. It never fails the hook. The server takes it only from
//!   the session's own agent, or the session Claude Code continued its
//!   conversation in, as in [`Session::hears`].
//! - `ridged mcp` is the agent's browser tools, an MCP server over stdio that
//!   relays each call to the app attached to its session (`mcp.rs`).
//! - `ridged stop` ends the server of its own build, if one is running, with
//!   its sessions and all they started, and returns once they're gone:
//!   `scripts/dev.sh` runs it when the dev app exits.
//!
//! Each build runs a server of its own, on a socket named by its build id, so
//! the app's copy always talks to a server of the same build. Servers of
//! different builds speak to each other only through `builds.rs`.

mod builds;
mod changes;
mod commands;
mod follow;
mod mcp;
mod pull;
mod record;
mod strays;
mod sync;
mod tree;
mod upstream;
mod waxwing;

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use proto::{
    AgentState, Container, Entry, Event, GitEntry, Kind, Listing, Place, Request, RunningContainer,
    read_frame, write_frame,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::{Read, Write},
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    time::{Duration, Instant},
};

/// How much of a session's output is kept, to replay to a client that
/// attaches.
const REPLAY_BYTES: usize = 1024 * 1024;

/// How long a server waits with no client and no session before it exits.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// How often a session shown from another build's server is looked at again.
const ELSEWHERE_EVERY: Duration = Duration::from_secs(1);

/// How often instead while the user types into it, so what they type
/// echoes at once, as the program's answer to a key takes a moment.
const TYPING_EVERY: Duration = Duration::from_millis(10);

/// For how long after they last typed.
const TYPING_FOR: Duration = Duration::from_secs(2);

fn main() {
    let build = proto::build_id(&own_executable().expect("read own executable"));
    match std::env::args().nth(1).as_deref() {
        Some("serve") => serve(&build),
        Some("connect") | None => connect(&build),
        Some("build") => println!("{build}"),
        Some("hook") => hook(&build, std::env::args().nth(2).as_deref().unwrap_or("")),
        Some("mcp") => mcp::serve(&build),
        Some("stop") => stop(&build),
        Some("steps") => sync::steps(std::env::args().nth(2).as_deref().unwrap_or("claude")),
        Some(other) => {
            eprintln!(
                "ridged: unknown command {other}; use connect, serve, stop, hook, mcp, steps or build"
            );
            std::process::exit(2);
        }
    }
}

/// Where the server's socket and log live: `/tmp/ridgerunner-<uid>`, not
/// `XDG_RUNTIME_DIR`, which logind deletes when the user's last session on
/// the host ends, taking the socket of a server that outlives it. Refused
/// unless it is ours and private.
/// This program's bytes, which name its build. On Linux through
/// `/proc/self/exe`, which reads even after the file is replaced.
fn own_executable() -> std::io::Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    return std::fs::read("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    return std::fs::read(std::env::current_exe()?);
}

fn runtime_dir() -> PathBuf {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let uid = unsafe { libc::getuid() };
    let dir = PathBuf::from(format!("/tmp/ridgerunner-{uid}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() && m.uid() == uid && m.permissions().mode() & 0o077 == 0 => dir,
        _ => {
            eprintln!("ridged: {} isn't a private folder of ours", dir.display());
            std::process::exit(1);
        }
    }
}

fn socket_path(build: &str) -> PathBuf {
    runtime_dir().join(format!("ridged-{build}.sock"))
}

// ---------------------------------------------------------------------------
// connect
// ---------------------------------------------------------------------------

fn connect(build: &str) {
    let socket = socket_path(build);
    let stream = UnixStream::connect(&socket).or_else(|_| {
        start_server(build);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => return Ok(stream),
                Err(e) if Instant::now() > deadline => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let stream = match stream {
        Ok(stream) => stream,
        Err(e) => {
            eprintln!(
                "ridged: can't reach the server at {}: {e}",
                socket.display()
            );
            std::process::exit(1);
        }
    };
    let mut to_server = stream.try_clone().expect("clone socket");
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if to_server.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        // The app went away: so does this connection, and the server
        // detaches its sessions.
        let _ = to_server.shutdown(std::net::Shutdown::Both);
    });
    let mut from_server = stream;
    let mut stdout = std::io::stdout().lock();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match from_server.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if stdout
                    .write_all(&buffer[..n])
                    .and_then(|_| stdout.flush())
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}

/// How long `ridged stop` waits for the server to go: longer than ending the
/// sessions takes, with what shrugs off SIGTERM.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Ends this build's server and its sessions, if it's running.
fn stop(build: &str) {
    let Ok(mut stream) = UnixStream::connect(socket_path(build)) else {
        return;
    };
    let stopped = stream
        .set_read_timeout(Some(STOP_TIMEOUT))
        .and_then(|_| write_frame(&mut stream, &Request::Stop))
        // It closes as the server exits.
        .and_then(|_| std::io::copy(&mut stream, &mut std::io::sink()));
    if let Err(e) = stopped {
        eprintln!("ridged: the server of build {build} didn't stop: {e}");
        std::process::exit(1);
    }
}

/// Reports an agent's state for its session. Quiet whatever happens, and
/// always a success, so a hook never gets in the agent's way.
fn hook(build: &str, word: &str) {
    let uid = unsafe { libc::getuid() };
    let socket = PathBuf::from(format!("/tmp/ridgerunner-{uid}/ridged-{build}.sock"));
    report(&socket, word);
}

/// [`hook`], to the server at `socket`.
fn report(socket: &Path, word: &str) {
    // The hook's input, read in full so the agent never blocks writing it.
    let mut input = String::new();
    let _ = std::io::stdin().lock().read_to_string(&mut input);
    let Ok(session) = std::env::var("RIDGE_SESSION") else {
        return;
    };
    // The agent that ran the hook, as the hook's command `exec`s this.
    let from = unsafe { libc::getppid() } as u32;
    if let Some(mut request) = hook_request(word, &input, session, from) {
        // Copilot's input doesn't say where it keeps the conversation.
        if let Request::AgentState {
            conversation: Some(id),
            transcript: transcript @ None,
            ..
        } = &mut request
        {
            *transcript = record::copilot(id).map(|p| p.to_string_lossy().into_owned());
        }
        send_to_server(socket, &request);
    }
}

/// What a hook reports, from its word and its input; nothing if it says
/// nothing to the app.
fn hook_request(word: &str, input: &str, session: String, from: u32) -> Option<Request> {
    if word == "cwd" {
        let cwd = new_cwd(input)?;
        return Some(Request::AgentCwd { session, from, cwd });
    }
    // `start` only names the conversation, as Copilot's `sessionStart`
    // does; `notify` is Copilot's notification, which may be nothing to us.
    let state = match word {
        "tool" => Some(tool_state(input)),
        "start" => None,
        "notify" => Some(notification_state(input)?),
        word => Some(AgentState::from_word(word)?),
    };
    let conversation = conversation(input);
    if state.is_none() && conversation.is_none() {
        return None;
    }
    Some(Request::AgentState {
        session,
        from,
        state,
        conversation,
        transcript: transcript(input),
    })
}

/// One request to the server, from a hook; nothing if it's gone.
fn send_to_server(socket: &Path, request: &Request) {
    if let Ok(mut stream) = UnixStream::connect(socket) {
        let _ = write_frame(&mut stream, request);
    }
}

/// The folder Claude Code's `CwdChanged` hook input moves to, as `new_cwd`.
fn new_cwd(input: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(input).ok()?;
    let cwd = v.get("new_cwd")?.as_str()?;
    (!cwd.is_empty()).then(|| cwd.to_string())
}

/// The conversation a hook's input names, as `"session_id":"…"`, or as
/// Copilot's camel case `"sessionId":"…"`: it changes with `/clear`, so each
/// hook reports the one in use.
fn conversation(input: &str) -> Option<String> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let (_, rest) = (compact.split_once(r#""session_id":""#))
        .or_else(|| compact.split_once(r#""sessionId":""#))?;
    let id: String = rest.chars().take_while(|c| *c != '"').collect();
    let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    valid.then_some(id)
}

/// Where Claude Code keeps the conversation, as its hook input names it in
/// `transcript_path`.
fn transcript(input: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(input).ok()?;
    let path = v.get("transcript_path")?.as_str()?;
    (!path.is_empty()).then(|| path.to_string())
}

/// The session Claude Code continued the conversation in, from the
/// `continued-in` record it ends the conversation's transcript with when
/// it moves the session to the background; the last such, if it was
/// moved more than once. Only the transcript's end is read, as the record
/// is written last, and a transcript grows to megabytes.
fn continued_in(transcript: &Path) -> Option<String> {
    use std::io::{Seek, SeekFrom};
    const END: u64 = 64 * 1024;
    let mut file = std::fs::File::open(transcript).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(END)))
        .ok()?;
    let mut end = Vec::new();
    file.take(END).read_to_end(&mut end).ok()?;
    let end = String::from_utf8_lossy(&end);
    end.lines().rev().find_map(|line| {
        if !line.contains(r#""continued-in""#) {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if v.get("type")?.as_str()? != "continued-in" {
            return None;
        }
        let id = v.get("continuedInSessionId")?.as_str()?;
        let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        valid.then(|| id.to_string())
    })
}

/// A tool about to run means work, except the tools that wait on the user:
/// a question for them, or a plan to approve. Read from Claude Code's
/// PreToolUse input, which names the tool as `"tool_name":"…"`, or Copilot's
/// preToolUse, as `"toolName":"…"`.
fn tool_state(input: &str) -> AgentState {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let claude = ["AskUserQuestion", "ExitPlanMode"]
        .iter()
        .any(|tool| compact.contains(&format!(r#""tool_name":"{tool}""#)));
    let copilot = compact.contains(r#""toolName":"ask_user""#);
    let waits = claude || copilot;
    if waits {
        AgentState::NeedsYou
    } else {
        AgentState::Working
    }
}

/// Copilot's notification hook: a permission prompt or a question means the
/// agent needs you; the rest, such as a shell finishing, say nothing of its
/// state. Its input names the kind as `"notification_type":"…"`.
fn notification_state(input: &str) -> Option<AgentState> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    ["permission_prompt", "elicitation_dialog"]
        .iter()
        .any(|kind| compact.contains(&format!(r#""notification_type":"{kind}""#)))
        .then_some(AgentState::NeedsYou)
}

/// Starts `ridged serve` in a session of its own, so it outlives this
/// process, the SSH connection and the `docker exec` that started it.
fn start_server(build: &str) {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(runtime_dir().join(format!("ridged-{build}.log")))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    #[cfg(target_os = "linux")]
    let exe = std::env::current_exe().unwrap_or_else(|_| "/proc/self/exe".into());
    #[cfg(not(target_os = "linux"))]
    let exe = std::env::current_exe().expect("find own executable");
    let mut command = Command::new(exe);
    command
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    // SAFETY: setsid only, between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if let Err(e) = command.spawn() {
        eprintln!("ridged: can't start the server: {e}");
    }
}

// ---------------------------------------------------------------------------
// serve
// ---------------------------------------------------------------------------

struct Server {
    build: String,
    /// Where its sockets are, and other builds' servers'.
    dir: PathBuf,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    next_client: AtomicU64,
    /// The clients connected now.
    clients: Mutex<HashSet<u64>>,
    /// When it last had a client or a session.
    busy: Mutex<Instant>,
    /// Sessions each client is shown from another build's server, until
    /// taken over or closed.
    elsewhere: Mutex<HashMap<(u64, String), Follow>>,
    next_follow: AtomicU64,
    /// Browser calls waiting on the app, by number: where each answer goes.
    calls: Mutex<HashMap<u64, Sender<Event>>>,
    next_call: AtomicU64,
    /// Waxwing's sessions running, by name.
    waxwing: Mutex<HashMap<String, Arc<waxwing::Agent>>>,
}

impl Server {
    fn new(build: &str, dir: PathBuf) -> Self {
        Self {
            build: build.into(),
            dir,
            sessions: Mutex::default(),
            next_client: AtomicU64::new(1),
            clients: Mutex::default(),
            busy: Mutex::new(Instant::now()),
            elsewhere: Mutex::default(),
            next_follow: AtomicU64::new(1),
            calls: Mutex::default(),
            next_call: AtomicU64::new(1),
            waxwing: Mutex::default(),
        }
    }

    /// How long it has had no client and no session, as of `now`.
    fn idle_for(&self, now: Instant) -> Duration {
        let busy = !self.clients.lock().unwrap().is_empty()
            || !self.sessions.lock().unwrap().is_empty()
            || waxwing::any(self);
        let mut since = self.busy.lock().unwrap();
        if busy {
            *since = now;
        }
        now.saturating_duration_since(*since)
    }
}

struct Session {
    /// What's typed into it, for a thread of its own to write, in order:
    /// writing blocks while the program isn't reading and the terminal's
    /// input buffer is full, and only that thread may wait on it.
    input: Sender<Vec<u8>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    /// Its shell's, or the program's it became: the terminal's foreground
    /// process while the shell is at its prompt.
    pid: Option<u32>,
    /// What the shell left in its session when it exited, such as a job
    /// started with `&`, found before the shell was reaped; None while it
    /// runs. Once reaped, its pid may be another process's. Held while the
    /// session is ended, so the shell isn't reaped meanwhile.
    left: Mutex<Option<Vec<(libc::pid_t, u64)>>>,
    state: Mutex<SessionState>,
}

impl Session {
    /// Whether a hook run by process `from` speaks for this session's
    /// agent: only when `from` is the session's own process, the agent the
    /// session's command `exec`s into. Everything the agent starts inherits
    /// `RIDGE_SESSION`, another agent among them, as when a tool command, a
    /// script or a test starts one, or the user does in a shell tab; and
    /// Copilot's hooks file is global, so every Copilot runs the app's hooks.
    /// Their reports aren't this agent's. Not a parent further up: the
    /// agent's tool commands may be its direct children, and so may an agent
    /// one of them `exec`s, whose hooks would then pass. Nor once the agent
    /// has exited, though the session lasts while what it left holds the
    /// terminal: it's reaped, and its pid may be another process's.
    fn reported_by(&self, from: u32) -> bool {
        self.pid == Some(from) && self.left.lock().unwrap().is_none()
    }

    /// Whether a report from process `from`, naming `conversation`, is
    /// heard: from the session's own agent, as in [`Session::reported_by`],
    /// or from the session Claude Code continued the agent's conversation
    /// in when it moved it to the background. That one runs in Claude
    /// Code's daemon, not under the agent, so it's found by its
    /// conversation: the first time it's heard from, its conversation is
    /// the one the agent's transcript says it continued in. From then on
    /// it's known by its process, as the agent is, and its conversation is
    /// the run's. Never the session's other agents, such as the spare
    /// Claude Code starts beside it: their conversations are their own.
    ///
    /// A report naming a conversation that went on in another isn't heard,
    /// even from the agent: it speaks for what's been left behind, such as
    /// the `claude` that's left showing Claude Code's list of background
    /// sessions.
    fn hears(&self, state: &mut SessionState, from: u32, conversation: Option<&str>) -> bool {
        if conversation.is_some_and(|c| state.superseded.contains(c)) {
            return false;
        }
        if self.reported_by(from) {
            return true;
        }
        if self.left.lock().unwrap().is_some() {
            return false;
        }
        if state.continued == Some(from) {
            return true;
        }
        let (Some(id), Some(transcript)) = (conversation, &state.transcript) else {
            return false;
        };
        if continued_in(Path::new(transcript)).as_deref() != Some(id) {
            return false;
        }
        if let Some(old) = state.conversation.take() {
            state.superseded.insert(old);
        }
        state.continued = Some(from);
        true
    }

    /// Whether a report from process `from` with no conversation, such as
    /// a change of folder, is heard: from the agent, or the session it was
    /// continued in, once heard.
    fn hears_process(&self, from: u32) -> bool {
        if self.reported_by(from) {
            return true;
        }
        // The state's lock is taken before `left`'s, as in `hears`.
        let mut state = self.state.lock().unwrap();
        self.hears(&mut state, from, None)
    }
}

#[derive(Default)]
struct SessionState {
    replay: VecDeque<u8>,
    /// How many bytes of output it has had, the replay's last among them.
    total: u64,
    /// The app that started it, by the id in its state file.
    owner: String,
    /// The agent's last reported state, and when it entered it.
    agent: Option<(AgentState, Instant)>,
    /// The agent's conversation, as last reported.
    conversation: Option<String>,
    /// Where the agent keeps that conversation, as last reported.
    transcript: Option<String>,
    /// How long that was when a hook last reported: what's written since is
    /// news, as [`watch_record`] reads it.
    mark: u64,
    /// How many times a hook has reported a state.
    reports: u64,
    /// When it was last typed into, while [`watch_record`] looks.
    watched: Option<Instant>,
    /// The process of the session Claude Code continued the agent's
    /// conversation in, once heard: as [`Session::hears`].
    continued: Option<u32>,
    /// Conversations that went on in another, as [`Session::hears`].
    superseded: HashSet<String>,
    /// The client the output goes to, if one is attached.
    attached: Option<(u64, Sender<Event>)>,
    /// The folder it started in, for the repository its agent works in.
    cwd: String,
    /// A command of the Commands tab, its output kept as it comes.
    keeper: Option<commands::Keeper>,
    /// A command Waxwing runs: its output as plain text so far, and where
    /// it goes when the command ends.
    capture: Option<(commands::Plain, commands::Ends, Captured)>,
    /// Stopped from the app.
    stopped: bool,
}

impl SessionState {
    /// Makes `state` the agent's, if there is one, and tells the app that's
    /// attached, with the conversation.
    fn report(&mut self, session: String, state: Option<AgentState>) {
        if let Some(state) = state {
            state.report(&mut self.agent, Instant::now());
        }
        if let Some((_, tx)) = &self.attached {
            let _ = tx.send(Event::AgentState {
                session,
                state,
                conversation: self.conversation.clone(),
            });
        }
    }
}

/// How long after the last typing the agent's record is read: an agent
/// writes a stop at once, or once the tool it was running has ended.
const RECORD_LOOKS: [Duration; 3] = [
    Duration::from_millis(300),
    Duration::from_secs(1),
    Duration::from_secs(3),
];

/// After typing into an agent's terminal while it works or needs the user,
/// reads what its own record says since a hook last reported, for what the
/// hooks leave out: a turn is stopped, or a permission allowed, only by a
/// key there. A few looks after the typing, then none until there's more, so
/// it costs nothing while nobody types.
fn watch_record(session: Arc<Session>, name: String) {
    let waits = |s: &SessionState| {
        s.transcript.is_some()
            && matches!(
                s.agent,
                Some((AgentState::Working | AgentState::NeedsYou, _))
            )
    };
    {
        let mut s = session.state.lock().unwrap();
        if !waits(&s) {
            return;
        }
        // One already looking begins again from this typing.
        if s.watched.replace(Instant::now()).is_some() {
            return;
        }
    }
    std::thread::spawn(move || {
        let mut typed = None;
        let mut looks = RECORD_LOOKS.iter();
        loop {
            let due = {
                let mut s = session.state.lock().unwrap();
                if s.watched != typed {
                    typed = s.watched;
                    looks = RECORD_LOOKS.iter();
                }
                match (typed, looks.next()) {
                    (Some(at), Some(after)) if waits(&s) => at + *after,
                    _ => {
                        s.watched = None;
                        return;
                    }
                }
            };
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let (record, mark, reports) = {
                let s = session.state.lock().unwrap();
                if s.watched != typed {
                    continue;
                }
                (s.transcript.clone(), s.mark, s.reports)
            };
            let said = record.and_then(|r| record::said_since(Path::new(&r), mark));
            let mut s = session.state.lock().unwrap();
            // A hook that reported meanwhile knows better.
            if s.reports != reports {
                continue;
            }
            let state = match (said, s.agent) {
                (Some(record::Said::Stopped), _) => AgentState::Done,
                (Some(record::Said::Answered), Some((AgentState::NeedsYou, _))) => {
                    AgentState::Working
                }
                _ => continue,
            };
            s.report(name.clone(), Some(state));
        }
    });
}

/// A server's sockets: the one the app's links connect to, and the control
/// socket, which it can do without.
type Listeners = (UnixListener, std::io::Result<UnixListener>);

/// Listens on the sockets of build `build` in `dir`, in place of any left by
/// a server that's gone; `None` if one is running.
///
/// One server at a time does this, with the folder locked: of two that both
/// found none running, the second would take the first's sockets away, and no
/// link would reach the sessions in the first again.
fn listen(dir: &Path, build: &str) -> std::io::Result<Option<Listeners>> {
    // Unlocked when closed, at the end or if this server dies.
    let folder = std::fs::File::open(dir)?;
    folder.lock()?;
    let socket = dir.join(format!("ridged-{build}.sock"));
    if UnixStream::connect(&socket).is_ok() {
        return Ok(None);
    }
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    let control = builds::socket(dir, build);
    let _ = std::fs::remove_file(&control);
    Ok(Some((listener, UnixListener::bind(&control))))
}

fn serve(build: &str) {
    let dir = runtime_dir();
    let socket = socket_path(build);
    let (listener, control_listener) = match listen(&dir, build) {
        Ok(Some(listeners)) => listeners,
        Ok(None) => return, // Another server of this build is running.
        Err(e) => {
            eprintln!("ridged: can't listen on {}: {e}", socket.display());
            std::process::exit(1);
        }
    };
    eprintln!(
        "ridged {build}: serving on {} (pid {})",
        socket.display(),
        std::process::id()
    );
    let server = Arc::new(Server::new(build, dir));
    let control = builds::socket(&server.dir, build);
    match control_listener {
        Ok(listener) => {
            let server = server.clone();
            std::thread::spawn(move || answer_builds(&server, listener));
        }
        Err(e) => eprintln!("ridged: can't listen on {}: {e}", control.display()),
    }
    // Once nothing needs it: no app of a later build connects to it.
    {
        let server = server.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(30));
                if server.idle_for(Instant::now()) >= IDLE {
                    let _ = std::fs::remove_file(&socket);
                    let _ = std::fs::remove_file(&control);
                    eprintln!("ridged {}: idle, exiting", server.build);
                    std::process::exit(0);
                }
            }
        });
    }
    for stream in listener.incoming().flatten() {
        let server = server.clone();
        std::thread::spawn(move || client(&server, stream));
    }
}

/// One connection, until it closes.
///
/// Its requests are read and handled here one at a time, and the app's
/// pings among them: a Pong late by 3 s gets the link replaced. So nothing
/// that can take a while runs here, only what's instant: anything that
/// walks folders, runs a program, waits on a lock held across I/O or can
/// block on a write goes to a thread of its own.
fn client(server: &Arc<Server>, stream: UnixStream) {
    let id = server.next_client.fetch_add(1, Ordering::Relaxed);
    server.clients.lock().unwrap().insert(id);
    let (tx, rx) = mpsc::channel::<Event>();
    let mut writer = stream.try_clone().expect("clone socket");
    let writing = std::thread::spawn(move || {
        for event in rx {
            if write_frame(&mut writer, &event).is_err() {
                break;
            }
        }
    });
    let mut reader = std::io::BufReader::new(stream);
    let watchers: Watchers = Arc::new(Mutex::new(Some(Watches::default())));
    let looks = Looks::default();
    let running = Running::default();
    while let Ok(Some(request)) = read_frame::<Request>(&mut reader) {
        handle(server, id, &tx, &watchers, &looks, &running, request);
    }
    // Its watches end now, out of the lock, and those still being set up
    // when they're ready.
    let ended = watchers.lock().unwrap().take();
    drop(ended);
    // Gone: its sessions go on, detached.
    waxwing::detach(server, id);
    for session in server.sessions.lock().unwrap().values() {
        let mut state = session.state.lock().unwrap();
        if state
            .attached
            .as_ref()
            .is_some_and(|(client, _)| *client == id)
        {
            state.attached = None;
        }
    }
    server
        .elsewhere
        .lock()
        .unwrap()
        .retain(|(client, _), _| *client != id);
    server.clients.lock().unwrap().remove(&id);
    drop(tx);
    let _ = writing.join();
}

/// The changes view's last look at each folder, for one client. Shared, so
/// a diff runs git with a look of its own, not under the lock.
type Looks = Arc<Mutex<HashMap<String, Arc<changes::Look>>>>;

/// A client's reads being answered, by what they ask, each with whether
/// it was asked again meanwhile: see [`coalesced`].
type Running = Arc<Mutex<HashMap<String, bool>>>;

/// Runs `answer` on a thread of its own, unless the same read (`key`) is
/// being answered for this client already: then once more when that one
/// ends, however often it was asked meanwhile, so the last asking still
/// gets an answer from after it.
///
/// The app asks these again on each change heard, and again on each new
/// link. Asked faster than git answers, a thread a request piled up: in a
/// day, thousands waiting, each holding its git's pipes and `/dev/null`
/// while it waited to start, until `ridged` had no files left to open.
fn coalesced(running: &Running, key: String, answer: impl Fn() + Send + 'static) {
    {
        let mut running = running.lock().unwrap();
        if let Some(again) = running.get_mut(&key) {
            *again = true;
            return;
        }
        running.insert(key.clone(), false);
    }
    // Out of the table if the answer panics, so the read is run when next
    // asked rather than taken as running for good.
    struct Unwinding(Option<(Running, String)>);
    impl Drop for Unwinding {
        fn drop(&mut self) {
            if let Some((running, key)) = self.0.take()
                && let Ok(mut running) = running.lock()
            {
                running.remove(&key);
            }
        }
    }
    let mut unwinding = Unwinding(Some((running.clone(), key)));
    std::thread::spawn(move || {
        loop {
            answer();
            let (running, key) = unwinding.0.as_ref().unwrap();
            let mut running = running.lock().unwrap();
            let done = match running.get_mut(key) {
                Some(again) if *again => {
                    *again = false;
                    false
                }
                // Out under the same lock as the look at `again`, so a
                // read asked meanwhile is never lost.
                _ => {
                    running.remove(key);
                    true
                }
            };
            drop(running);
            if done {
                unwinding.0.take();
                break;
            }
        }
    });
}

/// A client's watches, kept while it's connected; `None` once it has gone,
/// so a watch that's ready only then is dropped rather than kept.
type Watchers = Arc<Mutex<Option<Watches>>>;

#[derive(Default)]
struct Watches {
    /// The folders watched, by path.
    folders: HashMap<String, Watched>,
    /// Follows the files asked for on their own, while there are any.
    follower: Option<follow::Follower>,
}

/// A folder's watch, for one client.
struct Watched {
    /// Which watch it is: one being set up, or ending, finds its own, and
    /// not one asked for since.
    id: u64,
    /// Once set up.
    watcher: Option<Arc<Mutex<notify::RecommendedWatcher>>>,
}

static NEXT_WATCH: AtomicU64 = AtomicU64::new(1);

/// Ends a client's watch `id` of `path`, unless another has replaced it.
fn end_watch(watchers: &Watchers, path: &str, id: u64) {
    let ended = {
        let mut watchers = watchers.lock().unwrap();
        let folders = watchers.as_mut().map(|w| &mut w.folders);
        folders
            .filter(|w| w.get(path).is_some_and(|w| w.id == id))
            .and_then(|w| w.remove(path))
    };
    drop(ended); // Out of the lock, as its threads end.
}

fn handle(
    server: &Arc<Server>,
    client: u64,
    tx: &Sender<Event>,
    watchers: &Watchers,
    looks: &Looks,
    running: &Running,
    request: Request,
) {
    let send = |event: Event| {
        let _ = tx.send(event);
    };
    match request {
        Request::Hello => send(Event::Hello {
            build: server.build.clone(),
            server_pid: std::process::id(),
        }),
        Request::Ping { sent } => send(Event::Pong { sent }),
        Request::ListDir { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = list_dir(&path);
                let _ = tx.send(Event::DirListing { path, result });
            });
        }
        Request::Containers => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = running_containers();
                let _ = tx.send(Event::Containers { result });
            });
        }
        Request::GitStatus { path } => {
            // git can take a while: pings and terminal input go on meanwhile.
            let tx = tx.clone();
            coalesced(running, format!("status {path}"), move || {
                let _ = tx.send(git_status(&path));
            });
        }
        // Walking a big worktree takes seconds, and more on macOS.
        Request::Watch { path, all } => {
            let id = NEXT_WATCH.fetch_add(1, Ordering::Relaxed);
            {
                let mut watches = watchers.lock().unwrap();
                let Some(Watches { folders, .. }) = watches.as_mut() else {
                    return;
                };
                // Watched already, or being set up: one is enough.
                if folders.contains_key(&path) {
                    return;
                }
                let watcher = None;
                folders.insert(path.clone(), Watched { id, watcher });
            }
            let (tx, watchers) = (tx.clone(), watchers.clone());
            std::thread::spawn(move || {
                let ended = {
                    let (watchers, path) = (watchers.clone(), path.clone());
                    move || end_watch(&watchers, &path, id)
                };
                // As when its worktree was removed while the app was away.
                if !Path::new(&path).is_dir() {
                    ended();
                    let _ = tx.send(Event::Removed { root: path });
                    return;
                }
                match watch(&path, all, tx.clone(), ended) {
                    Ok(watcher) => {
                        // Kept only if still wanted: not unwatched, nor
                        // its folder or client gone, meanwhile.
                        let unwanted = {
                            let mut watches = watchers.lock().unwrap();
                            let mine = (watches.as_mut())
                                .and_then(|w| w.folders.get_mut(&path))
                                .filter(|w| w.id == id);
                            match mine {
                                Some(mine) => mine.watcher.replace(watcher),
                                None => Some(watcher),
                            }
                        };
                        drop(unwanted);
                    }
                    Err(e) => {
                        end_watch(&watchers, &path, id);
                        let _ = tx.send(if Path::new(&path).is_dir() {
                            Event::Error {
                                message: format!("can't watch {path}: {e}"),
                            }
                        } else {
                            Event::Removed { root: path }
                        });
                    }
                }
            });
        }
        Request::Unwatch { path } => {
            let mut watches = watchers.lock().unwrap();
            let ended = watches.as_mut().map(|w| w.folders.remove(&path));
            drop(watches);
            drop(ended); // Out of the lock, as its threads end.
        }
        // Set up on the follower's own thread.
        Request::FollowFiles { paths } => {
            let mut watches = watchers.lock().unwrap();
            let Some(Watches { follower, .. }) = watches.as_mut() else {
                return;
            };
            if paths.is_empty() {
                *follower = None;
            } else {
                follower
                    .get_or_insert_with(|| follow::Follower::new(tx.clone()))
                    .follow(paths);
            }
        }
        Request::PtyOpen {
            session,
            cwd,
            command,
            env,
            term,
            cols,
            rows,
            attach_only,
            owner,
            take_over,
            record,
        } => {
            let open = Open {
                session,
                cwd,
                command,
                env,
                term,
                size: (cols, rows),
                attach_only,
                owner,
                record,
            };
            let here = server.sessions.lock().unwrap().contains_key(&open.session);
            if take_over && !here {
                // Ended there first, so its agent never runs twice; which
                // takes a moment, and pings go on meanwhile.
                (server.elsewhere.lock().unwrap()).remove(&(client, open.session.clone()));
                let (server, tx) = (server.clone(), tx.clone());
                std::thread::spawn(move || {
                    end_elsewhere(&server, &open.owner, &open.session);
                    if let Err(e) = pty_open(&server, client, &tx, open) {
                        let _ = tx.send(Event::Error {
                            message: format!("can't start the terminal: {e}"),
                        });
                    }
                });
            } else if let Err(e) = pty_open(server, client, tx, open) {
                send(Event::Error {
                    message: format!("can't start the terminal: {e}"),
                });
            }
        }
        Request::PtyInput { session, bytes } => {
            let s = server.sessions.lock().unwrap().get(&session).cloned();
            if let Some(s) = s {
                let _ = s.input.send(bytes);
                watch_record(s, session);
            } else {
                poke_elsewhere(server, client, session, Poke::Input(bytes));
            }
        }
        Request::PtyResize {
            session,
            cols,
            rows,
        } => {
            if let Some(s) = server.sessions.lock().unwrap().get(&session).cloned() {
                let _ = s.master.lock().unwrap().resize(size(cols, rows));
            } else {
                poke_elsewhere(server, client, session, Poke::Resize(cols, rows));
            }
        }
        Request::SessionCwd { session } => {
            let cwd = (server.sessions.lock().unwrap().get(&session).cloned())
                .and_then(|s| foreground_cwd(&**s.master.lock().unwrap()));
            send(Event::SessionCwd { session, cwd });
        }
        Request::ShellWorktree { session, path } => {
            let Some(s) = server.sessions.lock().unwrap().get(&session).cloned() else {
                send(Event::ShellWorktree {
                    session,
                    path,
                    worktrees: None,
                });
                return;
            };
            let started = s.state.lock().unwrap().cwd.clone();
            let cwd = prompt_cwd(&**s.master.lock().unwrap(), s.pid);
            let tx = tx.clone();
            std::thread::spawn(move || {
                let worktrees = cwd.and_then(|cwd| shell_worktrees(&path, &started, &cwd));
                let _ = tx.send(Event::ShellWorktree {
                    session,
                    path,
                    worktrees,
                });
            });
        }
        // Ending takes up to a few seconds, as what it started is given
        // time to exit. Ended in another build's server too, where a run's
        // sessions stay after an update until restarted.
        Request::PtyClose { session, owner } => {
            (server.elsewhere.lock().unwrap()).remove(&(client, session.clone()));
            // A Waxwing session is taken out now, in order, so an open that
            // follows, as when the run switches agents, starts afresh, and
            // isn't ended by this.
            let agents = waxwing::take(server, std::slice::from_ref(&session));
            let server = server.clone();
            std::thread::spawn(move || {
                if agents.is_empty() {
                    end_sessions(&server, std::slice::from_ref(&session));
                } else {
                    end_sessions(&server, &waxwing::stop(agents));
                }
                end_elsewhere(&server, &owner, &session);
            });
        }
        Request::EndSessions {
            sessions,
            owner,
            id,
        } => {
            {
                let mut elsewhere = server.elsewhere.lock().unwrap();
                for session in &sessions {
                    elsewhere.remove(&(client, session.clone()));
                }
            }
            let (server, tx) = (server.clone(), tx.clone());
            std::thread::spawn(move || {
                end_sessions(&server, &sessions);
                for session in &sessions {
                    end_elsewhere(&server, &owner, session);
                }
                let _ = tx.send(Event::SessionsEnded { id });
            });
        }
        Request::Stop => {
            let server = server.clone();
            std::thread::spawn(move || stop_server(&server));
        }
        Request::WaxwingOpen(open) => waxwing::open(server, client, tx, open),
        Request::WaxwingInput {
            session,
            conversation,
            input,
        } => waxwing::input(server, tx, session, conversation, input),
        Request::ProjectFiles { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = commands::project_files(&path);
                let _ = tx.send(Event::ProjectFiles { path, result });
            });
        }
        Request::CommandHistory { run } => {
            let live = |s: &str| server.sessions.lock().unwrap().contains_key(s);
            let entries = commands::history(&run, live);
            send(Event::CommandHistory { run, entries });
        }
        Request::CommandOutput { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = commands::read_output(&path);
                let _ = tx.send(Event::CommandOutput { path, result });
            });
        }
        Request::SyncState {
            path,
            trunk,
            branches,
        } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = sync::sync_state(&path, &trunk, &branches);
                let _ = tx.send(Event::SyncState { path, result });
            });
        }
        Request::AgentModel {
            agent,
            conversation,
        } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let model = sync::agent_model(&agent, &conversation);
                let _ = tx.send(Event::AgentModel {
                    agent,
                    conversation,
                    model,
                });
            });
        }
        Request::FailedChecks { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = pull::failed_checks(&path);
                let _ = tx.send(Event::FailedChecks { path, result });
            });
        }
        Request::ReviewThreads { path, url } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = pull::review_threads(&path, &url);
                let _ = tx.send(Event::ReviewThreads { path, url, result });
            });
        }
        Request::FreePort { port, next } => {
            let result = commands::free_port(port, next);
            send(Event::FreePort { port, next, result });
        }
        Request::Agents => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Event::Agents {
                    installed: installed_agents(),
                });
            });
        }
        Request::Probe { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = probe(&path);
                let _ = tx.send(Event::Probed { path, result });
            });
        }
        Request::DevcontainerUp {
            path,
            ssh_agent,
            gh,
            claude,
        } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = devcontainer_up(&path, ssh_agent, gh, claude);
                let _ = tx.send(Event::DevcontainerUp { path, result });
            });
        }
        Request::Changes { path, mode, base } => {
            let (tx, looks) = (tx.clone(), looks.clone());
            let key = format!("changes {path}\0{mode:?}\0{base:?}");
            coalesced(running, key, move || {
                // The tree is kept even when the comparison fails, so Files
                // still lists every file.
                let (result, look) = changes::look(&path, mode, base.as_deref());
                match look {
                    Some(look) => looks.lock().unwrap().insert(path.clone(), Arc::new(look)),
                    None => looks.lock().unwrap().remove(&path),
                };
                let path = path.clone();
                let _ = tx.send(Event::Changes { path, mode, result });
            });
        }
        Request::Children { path, folder } => {
            let result = match looks.lock().unwrap().get(&path) {
                Some(look) => look.children(&folder),
                None => Err(format!("{path} hasn't been looked at")),
            };
            send(Event::Children {
                path,
                folder,
                result,
            });
        }
        Request::FileDiff { path, file } => {
            let (tx, looks) = (tx.clone(), looks.clone());
            coalesced(running, format!("diff {path}\0{file}"), move || {
                // git runs outside the lock, which `Children` takes inline.
                let look = looks.lock().unwrap().get(&path).cloned();
                let result = match look {
                    Some(look) => look.diff(&path, &file),
                    None => Err(format!("{path} hasn't been looked at")),
                };
                let (path, file) = (path.clone(), file.clone());
                let _ = tx.send(Event::FileDiff { path, file, result });
            });
        }
        Request::PullRequest { path } => {
            let tx = tx.clone();
            coalesced(running, format!("pull request {path}"), move || {
                let result = pull_request(&path);
                let path = path.clone();
                let _ = tx.send(Event::PullRequest { path, result });
            });
        }
        Request::CreateFile {
            path,
            text,
            replace,
        } => {
            let result = changes::create_file(&path, &text, replace);
            let _ = tx.send(Event::FileCreated { path, result });
        }
        Request::WriteFile { path, text, base } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = changes::write_file(&path, &text, base);
                let _ = tx.send(Event::FileWritten { path, result });
            });
        }
        Request::ReadFile { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = changes::read_file(&path);
                let _ = tx.send(Event::FileRead { path, result });
            });
        }
        Request::ReadBytes { path, unless } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = changes::read_bytes(&path, unless);
                let _ = tx.send(Event::FileBytes {
                    path,
                    unless,
                    result,
                });
            });
        }
        Request::CanShow { path, text } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = changes::can_show(&path, text);
                let _ = tx.send(Event::CanShow { path, text, result });
            });
        }
        // A stat can hang on a network mount.
        Request::FindFile { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let found = full_path(&path)
                    .ok()
                    .filter(|full| std::path::Path::new(full).is_file());
                let _ = tx.send(Event::FileFound { found, path });
            });
        }
        Request::Dirty { path } => {
            let tx = tx.clone();
            coalesced(running, format!("dirty {path}"), move || {
                let result = git(&path, &["status", "--porcelain"]).map(|out| out.lines().count());
                let path = path.clone();
                let _ = tx.send(Event::Dirty { path, result });
            });
        }
        Request::StillRunning { path, sessions } => {
            let (server, tx) = (server.clone(), tx.clone());
            std::thread::spawn(move || {
                let commands = still_running(&server, &path, &sessions);
                let _ = tx.send(Event::StillRunning { path, commands });
            });
        }
        Request::WorktreeRemove { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = worktree_remove(&path);
                let _ = tx.send(Event::WorktreeRemoved { path, result });
            });
        }
        Request::ContainerRemove { engine, id } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = match Command::new(&engine).args(["rm", "-f", &id]).output() {
                    Ok(o) if o.status.success() => Ok(()),
                    Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                    Err(e) => Err(format!("can't run {engine}: {e}")),
                };
                let _ = tx.send(Event::ContainerRemoved { id, result });
            });
        }
        Request::Branches { path } => {
            let tx = tx.clone();
            coalesced(running, format!("branches {path}"), move || {
                let _ = tx.send(branches(&path));
            });
        }
        Request::Fetch { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = fetch(&path);
                let _ = tx.send(Event::Fetched { path, result });
            });
        }
        Request::BranchState { path, branch } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = branch_state(&path, &branch);
                let _ = tx.send(Event::BranchState {
                    path,
                    branch,
                    result,
                });
            });
        }
        Request::BranchDelete {
            path,
            branch,
            force,
        } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = branch_delete(&path, &branch, force);
                let _ = tx.send(Event::BranchDeleted {
                    path,
                    branch,
                    result,
                });
            });
        }
        Request::WorktreeAdd { path, branch, base } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = match &base {
                    Some(base) => worktree_add(&path, &branch, base),
                    None => worktree_on(&path, &branch),
                };
                let _ = tx.send(Event::WorktreeAdded {
                    path,
                    branch,
                    result,
                });
            });
        }
        Request::ToolCall {
            session,
            tool,
            arguments,
        } => {
            let app = (server.sessions.lock().unwrap().get(&session).cloned())
                .and_then(|s| s.state.lock().unwrap().attached.clone());
            let Some((_, app)) = app else {
                let text = "Ridgerunner isn't showing this run: open the app to use these tools.";
                return send(Event::ToolAnswer {
                    result: Err(text.into()),
                });
            };
            let call = server.next_call.fetch_add(1, Ordering::Relaxed);
            server.calls.lock().unwrap().insert(call, tx.clone());
            let event = Event::ToolCall {
                session,
                call,
                tool,
                arguments,
            };
            if app.send(event).is_err() {
                server.calls.lock().unwrap().remove(&call);
                send(Event::ToolAnswer {
                    result: Err("Ridgerunner went away".into()),
                });
            }
        }
        Request::ToolAnswer { call, result } => {
            if let Some(waiting) = server.calls.lock().unwrap().remove(&call) {
                let _ = waiting.send(Event::ToolAnswer { result });
            }
        }
        Request::AgentState {
            session,
            from,
            state,
            conversation,
            transcript,
        } => {
            let found = server.sessions.lock().unwrap().get(&session).cloned();
            if let Some(found) = found {
                let mut s = found.state.lock().unwrap();
                if !found.hears(&mut s, from, conversation.as_deref()) {
                    return;
                }
                if transcript.is_some() {
                    s.transcript = transcript;
                }
                s.mark = (s.transcript.as_deref()).map_or(0, |t| record::length(Path::new(t)));
                s.reports += 1;
                if conversation.is_some() {
                    s.conversation = conversation;
                }
                s.report(session, state);
            }
        }
        Request::AgentCwd { session, from, cwd } => {
            let found = server.sessions.lock().unwrap().get(&session).cloned();
            let Some(s) = found.filter(|s| s.hears_process(from)) else {
                return;
            };
            let (started, attached) = {
                let s = s.state.lock().unwrap();
                (s.cwd.clone(), s.attached.as_ref().map(|(_, tx)| tx.clone()))
            };
            let Some(tx) = attached else { return };
            std::thread::spawn(move || {
                if let Some((worktree, branch)) = moved_worktree(&started, &cwd) {
                    let related = (branch.as_deref()).is_some_and(|b| in_line(&started, b));
                    let _ = tx.send(Event::AgentMoved {
                        session,
                        worktree,
                        branch,
                        related,
                    });
                }
            });
        }
        Request::Stack { path } => {
            let tx = tx.clone();
            coalesced(running, format!("stack {path}"), move || {
                let stack = stack(&path);
                let path = path.clone();
                let _ = tx.send(Event::Stack { path, stack });
            });
        }
        Request::TrackPushed { path } => {
            let tx = tx.clone();
            coalesced(running, format!("track {path}"), move || {
                if let Err(e) = upstream::track_pushed(&path) {
                    let message = format!("{path}: couldn't set an upstream: {e}");
                    let _ = tx.send(Event::Error { message });
                }
            });
        }
        Request::StackMove { path, to } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = stack_move(&path, &to);
                let _ = tx.send(Event::StackMoved { path, result });
            });
        }
        Request::GhStatus { path } => {
            let tx = tx.clone();
            coalesced(running, format!("gh {path}"), move || {
                let status = gh_status(&path);
                let path = path.clone();
                let _ = tx.send(Event::GhStatus { path, status });
            });
        }
        Request::StackPullRequests { path, branches } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = stack_pull_requests(&path, &branches);
                let _ = tx.send(Event::StackPullRequests { path, result });
            });
        }
        Request::RemoteStack {
            path,
            branch,
            number,
        } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = remote_stack(&path, &branch, number);
                let _ = tx.send(Event::RemoteStack {
                    path,
                    branch,
                    result,
                });
            });
        }
        Request::MergeOptions { path, number } => {
            let tx = tx.clone();
            coalesced(running, format!("merge options {path}"), move || {
                let result = merge_options(&path, number);
                let path = path.clone();
                let _ = tx.send(Event::MergeOptions {
                    path,
                    number,
                    result,
                });
            });
        }
        Request::AutoMerge { path, number, to } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = auto_merge(&path, number, &to);
                let _ = tx.send(Event::AutoMerged {
                    path,
                    number,
                    result,
                });
            });
        }
    }
}

/// The top of the worktree `cwd` is in, when it's a worktree of the same
/// repository as `started`: an agent moving into another worktree, or back.
/// With the branch checked out there, none when its HEAD is detached, for
/// the app to follow only onto the run's own branches. Elsewhere, or outside
/// git, none.
fn moved_worktree(started: &str, cwd: &str) -> Option<(String, Option<String>)> {
    let (_, repo) = worktree_of(started)?;
    let (top, common) = worktree_of(cwd)?;
    if common != repo {
        return None;
    }
    let branch = git(&top, &["symbolic-ref", "--short", "-q", "HEAD"]).ok();
    Some((top, branch))
}

/// Whether `branch` is on one line of history with the commit checked out
/// in the worktree at `started`: one holds the other, as the branches of a
/// stack do. Both need commits of their own, off the trunk, or a branch
/// just made from the trunk, and the trunk itself, would be in line with
/// everything. An unrelated fix, made from the trunk beside it, isn't.
fn in_line(started: &str, branch: &str) -> bool {
    let Some(trunk) = changes::base_branch(started, None) else {
        return false;
    };
    let holds =
        |old: &str, new: &str| git(started, &["merge-base", "--is-ancestor", old, new]).is_ok();
    let trunks = [
        format!("refs/heads/{trunk}"),
        format!("refs/remotes/origin/{trunk}"),
    ];
    let on_trunk = |rev: &str| trunks.iter().any(|t| holds(rev, t));
    let branch = format!("refs/heads/{branch}");
    !on_trunk("HEAD") && !on_trunk(&branch) && (holds(&branch, "HEAD") || holds("HEAD", &branch))
}

/// The top of the worktree `path` is in, and its repository's git
/// directory, which its worktrees share.
fn worktree_of(path: &str) -> Option<(String, String)> {
    let out = git(
        path,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )
    .ok()?;
    let mut lines = out.lines().map(str::to_string);
    Some((lines.next()?, lines.next()?))
}

/// The worktrees of a shell in `cwd`, started in `started`, beside its
/// run's in `run`: none when `cwd` isn't in the run's repository.
///
/// A folder removed since, as Linux's `/proc` names one, with " (deleted)"
/// after it, or as macOS does, as it was, is given as it was, for the app to
/// place by the worktrees it knows.
fn shell_worktrees(run: &str, started: &str, cwd: &str) -> Option<proto::ShellWorktrees> {
    let (run, repo) = worktree_of(run)?;
    let gone = |path: &str| !Path::new(path).exists();
    // macOS gives a removed folder's path as it was, with nothing after it
    let removed = Some(cwd.strip_suffix(" (deleted)").unwrap_or(cwd)).filter(|cwd| gone(cwd));
    let now = match removed {
        Some(cwd) => cwd.to_string(),
        None => {
            let (now, common) = worktree_of(cwd)?;
            if common != repo {
                return None;
            }
            now
        }
    };
    let started = match gone(started) {
        true => Some(started.to_string()),
        false => worktree_of(started)
            .filter(|(_, common)| *common == repo)
            .map(|(top, _)| top),
    };
    Some(proto::ShellWorktrees {
        run,
        started,
        now,
        removed: removed.is_some(),
    })
}

/// The stack in `gh stack`'s file, `gh-stack` in the repository's git
/// directory, holding the branch checked out in `path`.
fn stack(path: &str) -> Option<proto::Stack> {
    let branch = git(path, &["symbolic-ref", "--short", "-q", "HEAD"]).ok()?;
    let (trunk, branches) = find_stack(&stack_file(path)?, &branch)?;
    // Branches gone here, as after a merge and a prune, are left out.
    let branches: Vec<String> = branches
        .into_iter()
        .filter(|b| *b == branch || git(path, &["rev-parse", "--verify", "-q", b]).is_ok())
        .collect();
    let at = branches.iter().position(|b| *b == branch)?;
    let below = if at == 0 { &trunk } else { &branches[at - 1] };
    let needs_rebase = git(path, &["rev-parse", "--verify", "-q", below]).is_ok()
        && git(path, &["merge-base", "--is-ancestor", below, "HEAD"]).is_err();
    Some(proto::Stack {
        trunk,
        branches,
        at,
        needs_rebase,
        can_move: has_gh_stack(),
    })
}

/// `gh stack`'s file for the repository holding `path`, if it has one.
fn stack_file(path: &str) -> Option<String> {
    let common = git(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    std::fs::read_to_string(Path::new(&common).join("gh-stack")).ok()
}

/// The trunk and branches, from the bottom, of the stack in `gh stack`'s
/// file that holds `branch`.
fn find_stack(file: &str, branch: &str) -> Option<(String, Vec<String>)> {
    let v: serde_json::Value = serde_json::from_str(file).ok()?;
    v.get("stacks")?.as_array()?.iter().find_map(|stack| {
        let names: Vec<String> = stack
            .get("branches")?
            .as_array()?
            .iter()
            .filter_map(|b| Some(b.get("branch")?.as_str()?.to_string()))
            .collect();
        if !names.iter().any(|n| n == branch) {
            return None;
        }
        let trunk = stack.get("trunk")?.get("branch")?.as_str()?.to_string();
        Some((trunk, names))
    })
}

/// Whether `gh stack` is installed here, as last asked: by the first stack
/// looked at, then by each [`gh_status`], so installing it is seen.
static HAS_GH_STACK: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

fn has_gh_stack() -> bool {
    let known = *HAS_GH_STACK.lock().unwrap();
    known.unwrap_or_else(ask_gh_stack)
}

fn ask_gh_stack() -> bool {
    let has = gh_succeeds(&["stack", "--version"], None);
    *HAS_GH_STACK.lock().unwrap() = Some(has);
    has
}

/// `gh` with `args` exits 0, in `path` if given.
fn gh_succeeds(args: &[&str], path: Option<&str>) -> bool {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let mut command = in_login_shell("gh", &args);
    if let Some(path) = path {
        command.current_dir(path);
    }
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Whether `gh` and `gh stack` are ready here, and whether the repository
/// holding `path` is on GitHub, which is when they matter.
fn gh_status(path: &str) -> proto::GhStatus {
    let installed = gh_succeeds(&["--version"], None);
    let remotes = git(path, &["remote", "-v"]).unwrap_or_default();
    proto::GhStatus {
        installed,
        signed_in: installed && gh_succeeds(&["auth", "status"], Some(path)),
        stack: installed && ask_gh_stack(),
        on_github: remotes.contains("github.com"),
    }
}

/// The pull request of each of `branches`, asked at once.
fn stack_pull_requests(
    path: &str,
    branches: &[String],
) -> Result<Vec<(String, Option<proto::PullRequest>)>, String> {
    let asked: Vec<_> = branches
        .iter()
        .map(|branch| {
            let (path, branch) = (path.to_string(), branch.clone());
            std::thread::spawn(move || {
                let pr = pull_request_of(&path, Some(&branch));
                (branch, pr)
            })
        })
        .collect();
    asked
        .into_iter()
        .map(|t| {
            let (branch, pr) = t.join().map_err(|_| "a lookup failed".to_string())?;
            Ok((branch, pr?))
        })
        .collect()
}

/// Moves the worktree at `path` along its stack with `gh stack`: a checkout,
/// a new branch on top, or a new stack. Never a rebase.
fn stack_move(path: &str, to: &proto::StackMove) -> Result<(), String> {
    let mut quiet_git = false;
    let args = match to {
        proto::StackMove::To(branch) => vec!["stack".into(), "checkout".into(), branch.clone()],
        proto::StackMove::Add(name) => vec!["stack".into(), "add".into(), name.clone()],
        proto::StackMove::Start { base, name } => {
            let trunk = changes::base_branch(path, base.as_deref())
                .ok_or("no trunk: no origin/HEAD, main or master")?;
            let branch = git(path, &["symbolic-ref", "--short", "-q", "HEAD"])
                .map_err(|_| "no branch checked out".to_string())?;
            start_args(&trunk, &branch, name)
        }
        proto::StackMove::Pull => {
            if !has_gh_stack() {
                return Err("gh stack isn't installed".into());
            }
            let branch = git(path, &["symbolic-ref", "--short", "-q", "HEAD"])
                .map_err(|_| "no branch checked out".to_string())?;
            quiet_git = true;
            pull_args(stack_file(path).as_deref(), &branch)?
        }
    };
    let mut command = in_login_shell("gh", &args);
    command.current_dir(path);
    if quiet_git {
        // It fetches: never asking for a password, which nobody could type.
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSH_COMMAND", ssh_without_prompts(path));
    }
    let output = command.output().map_err(|e| format!("gh: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim();
        Err(if error.is_empty() {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        } else {
            error.to_string()
        })
    }
}

/// `gh stack checkout`'s arguments to bring `branch`'s stack from GitHub,
/// given `gh stack`'s file as it is here. Refused where `gh stack` would
/// move the worktree off `branch`: a branch it tracks already, as the trunk
/// of a stack, which it reads as that stack's bottom branch, and a branch
/// named by digits alone, which it reads as a stack's or a pull request's
/// number. A branch of a stack tracked here has its stack already.
fn pull_args(file: Option<&str>, branch: &str) -> Result<Vec<String>, String> {
    if !branch.is_empty() && branch.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!(
            "gh stack would read {branch} as a number: run `gh stack checkout <pr-number>`"
        ));
    }
    if file.is_some_and(|f| tracks(f, branch)) {
        return Err(format!("{branch} is in a stack tracked here already"));
    }
    Ok(["stack", "checkout", branch].map(String::from).into())
}

/// Whether `gh stack`'s file names `branch`, as a stack's branch or trunk.
fn tracks(file: &str, branch: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(file) else {
        return false;
    };
    let stacks = v.get("stacks").and_then(|s| s.as_array());
    stacks.into_iter().flatten().any(|stack| {
        let named =
            |b: &serde_json::Value| b.get("branch").and_then(|b| b.as_str()) == Some(branch);
        stack.get("trunk").is_some_and(named)
            || (stack.get("branches").and_then(|b| b.as_array()))
                .is_some_and(|bs| bs.iter().any(named))
    })
}

/// The stack on GitHub holding pull request `number`, of `branch`: its
/// branches from the bottom. Through `gh api`, which only reads.
fn remote_stack(path: &str, branch: &str, number: u64) -> Result<Option<Vec<String>>, String> {
    let endpoint = format!("repos/{{owner}}/{{repo}}/stacks?pull_request={number}");
    let output = in_login_shell("gh", &["api".into(), endpoint])
        .current_dir(path)
        .output()
        .map_err(|e| format!("gh: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        // Stacked pull requests aren't turned on for the repository.
        if error.contains("HTTP 404") {
            return Ok(None);
        }
        return Err(error.trim().to_string());
    }
    parse_remote_stack(&String::from_utf8_lossy(&output.stdout), branch)
}

/// The branches, from the bottom, of the stack in the Stacks API's answer
/// that holds `branch` and has a pull request still to merge, as
/// `gh stack checkout` takes only those.
fn parse_remote_stack(json: &str, branch: &str) -> Result<Option<Vec<String>>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let stacks = v.as_array().ok_or("not a list of stacks")?;
    Ok(stacks.iter().find_map(|stack| {
        let pulls = stack.get("pull_requests")?.as_array()?;
        let head = |p: &serde_json::Value| p["head"]["ref"].as_str().map(String::from);
        let branches: Vec<String> = pulls.iter().filter_map(head).collect();
        let open = pulls.iter().any(|p| p["merged_at"].as_str().is_none());
        (open && branches.iter().any(|b| b == branch)).then_some(branches)
    }))
}

/// `gh stack init`'s arguments for a stack going into `trunk`, from the
/// branch checked out, and `name` on top. The trunk itself isn't adopted:
/// on it, the stack is `name` alone.
fn start_args(trunk: &str, branch: &str, name: &str) -> Vec<String> {
    let mut args: Vec<String> = ["stack", "init", "--base", trunk].map(String::from).into();
    if branch != trunk {
        args.push(branch.to_string());
    }
    args.push(name.to_string());
    args
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The folder of a terminal's foreground process: the shell at its prompt,
/// or the program it's running, Claude Code among them.
fn foreground_cwd(master: &dyn MasterPty) -> Option<String> {
    process_cwd(master.process_group_leader()?)
}

/// The folder of a terminal's shell while it's at its prompt: when it's
/// the foreground process, so what's typed goes to it. None while it runs a
/// program.
fn prompt_cwd(master: &dyn MasterPty, shell: Option<u32>) -> Option<String> {
    let pid = master.process_group_leader()?;
    if Some(pid as u32) != shell {
        return None;
    }
    process_cwd(pid)
}

/// A process's current folder, from `/proc`.
#[cfg(target_os = "linux")]
fn process_cwd(pid: libc::pid_t) -> Option<String> {
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    Some(cwd.to_string_lossy().into_owned())
}

/// A process's current folder, from the kernel's vnode info for it.
#[cfg(target_os = "macos")]
fn process_cwd(pid: libc::pid_t) -> Option<String> {
    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_vnodepathinfo of the size given.
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if got != size {
        return None;
    }
    // SAFETY: proc_pidinfo filled all of it.
    let info = unsafe { info.assume_init() };
    vnode_path(&info.pvi_cdir)
}

/// The path in the kernel's info for a folder or file.
#[cfg(target_os = "macos")]
fn vnode_path(info: &libc::vnode_info_path) -> Option<String> {
    // libc spells MAXPATHLEN's path as 32 rows of 32 for its array limits.
    let path = info.vip_path.as_flattened();
    // SAFETY: c_char and u8 are the same size.
    let path: &[u8] = unsafe { std::slice::from_raw_parts(path.as_ptr().cast(), path.len()) };
    let path = std::ffi::CStr::from_bytes_until_nul(path).ok()?;
    let path = path.to_str().ok()?;
    (!path.is_empty()).then(|| path.to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn process_cwd(_pid: libc::pid_t) -> Option<String> {
    None
}

/// The first of `folders` there is, else `/`.
fn start_folder(folders: &[String]) -> String {
    (folders.iter())
        .find(|f| Path::new(f).is_dir())
        .map_or_else(|| "/".into(), String::clone)
}

/// What a `PtyOpen` asks for.
struct Open {
    session: String,
    cwd: Vec<String>,
    command: Option<String>,
    env: Vec<(String, String)>,
    term: String,
    size: (u16, u16),
    attach_only: bool,
    owner: String,
    /// A command of the Commands tab, whose output and end are kept.
    record: Option<proto::Record>,
}

fn pty_open(
    server: &Arc<Server>,
    client: u64,
    tx: &Sender<Event>,
    open: Open,
) -> Result<(), Box<dyn std::error::Error>> {
    let Open {
        session: name,
        cwd,
        command: line,
        env,
        term,
        size: (cols, rows),
        attach_only,
        owner,
        record,
    } = open;
    let name = name.as_str();
    // Attach to it if it exists: its replay first, under the lock, so no
    // output is lost or sent twice.
    if let Some(session) = server.sessions.lock().unwrap().get(name).cloned() {
        {
            let mut state = session.state.lock().unwrap();
            let _ = tx.send(Event::PtyOpened {
                session: name.into(),
                attached: true,
                replay: state.replay.iter().copied().collect(),
                agent: state
                    .agent
                    .map(|(agent, at)| (agent, at.elapsed().as_secs())),
                conversation: state.conversation.clone(),
            });
            state.attached = Some((client, tx.clone()));
        }
        session.master.lock().unwrap().resize(size(cols, rows))?;
        return Ok(());
    }
    if attach_only {
        // Missing, unless another build's server still has it, as after an
        // update: shown from there until taken over.
        let key = (client, name.to_string());
        let (to, pokes) = mpsc::channel();
        // At the app's size, if it takes one.
        let _ = to.send(Poke::Resize(cols, rows));
        let id = server.next_follow.fetch_add(1, Ordering::Relaxed);
        server
            .elsewhere
            .lock()
            .unwrap()
            .insert(key, Follow { id, to });
        let (server, tx, name) = (server.clone(), tx.clone(), name.to_string());
        std::thread::spawn(move || {
            follow_elsewhere(&server, client, &tx, &name, &owner, (id, pokes));
        });
        return Ok(());
    }

    // Started here: no longer shown from another build's server.
    (server.elsewhere.lock().unwrap()).remove(&(client, name.to_string()));
    start_pty(
        server,
        Some((client, tx.clone())),
        Started {
            name: name.into(),
            cwd,
            line: line.map(|line| format!("exec {line}")),
            env,
            term,
            size: (cols, rows),
            owner,
            record,
            capture: None,
        },
    )?;
    Ok(())
}

/// A terminal session to start, as [`start_pty`] does.
struct Started {
    name: String,
    cwd: Vec<String>,
    /// What the login shell runs with `-c`, as given; none for the shell.
    line: Option<String>,
    env: Vec<(String, String)>,
    term: String,
    size: (u16, u16),
    owner: String,
    record: Option<proto::Record>,
    /// Where its output goes as plain text, with its exit code, once it
    /// ends: for a command the agent runs, whose result it waits for.
    capture: Option<Captured>,
}

/// Where a command's output goes, as plain text, with its exit code, once
/// it ends.
type Captured = mpsc::Sender<(Option<u32>, String)>;

/// The most of a captured command's output kept, from its start and its
/// end: more than Waxwing gives its model of it.
const CAPTURED_BYTES: usize = 256 * 1024;

/// Starts a terminal session, attached to `attach` if given: a client and
/// where its events go. Without one, as for a command Waxwing runs while no
/// app is attached, it runs detached until an app attaches.
fn start_pty(
    server: &Arc<Server>,
    attach: Option<(u64, Sender<Event>)>,
    started: Started,
) -> Result<Arc<Session>, Box<dyn std::error::Error>> {
    let Started {
        name,
        cwd,
        line,
        env,
        term,
        size: (cols, rows),
        owner,
        record,
        capture,
    } = started;
    let name = name.as_str();
    let tell = |event: Event| {
        if let Some((_, tx)) = &attach {
            let _ = tx.send(event);
        }
    };
    let pty = native_pty_system().openpty(size(cols, rows))?;
    // The user's login shell, for the environment a login gives, running
    // the command if there is one.
    let mut command = CommandBuilder::new(user_shell());
    for (name, value) in env {
        command.env(name, value);
    }
    command.arg("-l");
    if let Some(line) = line {
        command.arg("-c");
        command.arg(line);
    }
    command.env("TERM", &term);
    // For the agent's hooks: which session this is, and how to report.
    command.env("RIDGE_SESSION", name);
    if let Ok(exe) = std::env::current_exe() {
        command.env("RIDGED", exe);
    }
    command.env("COLORTERM", "truecolor");
    let cwd = start_folder(&cwd);
    command.cwd(&cwd);
    let mut child = pty.slave.spawn_command(command)?;
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader()?;
    let mut writer = pty.master.take_writer()?;
    let (input, typed) = mpsc::channel::<Vec<u8>>();
    // Until the session is gone and its sender with it, or the terminal is.
    std::thread::spawn(move || {
        for bytes in typed {
            if writer.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let keeper = record.and_then(|record| match commands::Keeper::start(&record, name) {
        Ok(keeper) => Some(keeper),
        Err(e) => {
            tell(Event::Error {
                message: format!("can't keep the output of {}: {e}", record.name),
            });
            None
        }
    });
    let session = Arc::new(Session {
        input,
        pid: child.process_id(),
        left: Mutex::new(None),
        master: Mutex::new(pty.master),
        state: Mutex::new(SessionState {
            replay: VecDeque::new(),
            total: 0,
            owner,
            agent: None,
            conversation: None,
            transcript: None,
            mark: 0,
            reports: 0,
            watched: None,
            continued: None,
            superseded: HashSet::new(),
            attached: attach.clone(),
            cwd,
            keeper,
            capture: capture.map(|to| {
                let ends = commands::Ends::new(CAPTURED_BYTES);
                (commands::Plain::default(), ends, to)
            }),
            stopped: false,
        }),
    });
    server
        .sessions
        .lock()
        .unwrap()
        .insert(name.into(), session.clone());
    tell(Event::PtyOpened {
        session: name.into(),
        attached: false,
        replay: Vec::new(),
        agent: None,
        conversation: None,
    });

    // The shell is reaped as soon as it exits, though a job it left may
    // hold the terminal, and the session, open for days.
    let waiter = {
        let session = session.clone();
        std::thread::spawn(move || {
            if let Some(pid) = child.process_id()
                && wait_exited(pid)
            {
                *session.left.lock().unwrap() = Some(tree::in_session(pid as libc::pid_t));
            }
            child.wait().ok().map(|status| status.exit_code())
        })
    };

    let (server, running) = (server.clone(), session.clone());
    let name = name.to_string();
    std::thread::spawn(move || {
        let session = running;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut state = session.state.lock().unwrap();
                    state.replay.extend(&buffer[..n]);
                    state.total += n as u64;
                    let excess = state.replay.len().saturating_sub(REPLAY_BYTES);
                    state.replay.drain(..excess);
                    if let Some(keeper) = &mut state.keeper {
                        keeper.output(&buffer[..n]);
                    }
                    if let Some((plain, text, _)) = &mut state.capture {
                        text.push(&plain.feed(&buffer[..n]));
                    }
                    if let Some((_, tx)) = &state.attached {
                        let _ = tx.send(Event::PtyOutput {
                            session: name.clone(),
                            bytes: buffer[..n].to_vec(),
                        });
                    }
                }
            }
        }
        // The session ends at EOF, when the last process holding the
        // terminal lets it go, with its shell's exit code.
        let code = waiter.join().ok().flatten();
        // Only this one: a closed session's name may name a new one by now.
        {
            let mut sessions = server.sessions.lock().unwrap();
            if sessions
                .get(&name)
                .is_some_and(|s| Arc::ptr_eq(s, &session))
            {
                sessions.remove(&name);
            }
        }
        // Kept before the app hears, so it reads it ended.
        let (keeper, stopped, capture) = {
            let mut state = session.state.lock().unwrap();
            (state.keeper.take(), state.stopped, state.capture.take())
        };
        if let Some((mut plain, mut text, to)) = capture {
            text.push(&plain.finish());
            let _ = to.send((code, text.take()));
        }
        if let Some(keeper) = keeper {
            let live = |s: &str| server.sessions.lock().unwrap().contains_key(s);
            keeper.end(code, stopped, live);
        }
        if let Some((_, tx)) = &session.state.lock().unwrap().attached {
            let _ = tx.send(Event::PtyExit {
                session: name.clone(),
                code,
            });
        }
    });
    Ok(session)
}

/// Ends the sessions named and everything they started, as in [`tree::end`],
/// returning once all of it has exited. They're gone from the table at once,
/// and no one is told of their exit, so a session opened next under the same
/// name, as when the agent is switched, is a new one rather than the one
/// dying.
fn end_sessions(server: &Server, names: &[String]) {
    // Waxwing's sessions of those names first, and the terminals of the
    // commands they were running with the rest.
    let terminals = waxwing::end(server, names);
    let names: Vec<&String> = names.iter().chain(&terminals).collect();
    let ended: Vec<Arc<Session>> = {
        let mut sessions = server.sessions.lock().unwrap();
        (names.into_iter())
            .filter_map(|name| sessions.remove(name))
            .inspect(|s| {
                let mut state = s.state.lock().unwrap();
                state.stopped = true;
                // A command's session names are its own, and the app hears
                // it end, to show it stopped.
                if state.keeper.is_none() {
                    state.attached = None;
                }
            })
            .collect()
    };
    end_all(&ended);
}

/// The commands still running in the worktree at `path` that removing it
/// would end, once the sessions named have ended with all they started.
fn still_running(server: &Server, path: &str, names: &[String]) -> Vec<String> {
    let Ok(folder) = std::fs::canonicalize(path) else {
        return Vec::new();
    };
    let (agents, terminals) = waxwing::running(server, names);
    let sessions: Vec<Arc<Session>> = {
        let sessions = server.sessions.lock().unwrap();
        (names.iter().chain(&terminals))
            .filter_map(|name| sessions.get(name).cloned())
            .collect()
    };
    let mut leaders: Vec<libc::pid_t> = agents.iter().map(|pid| *pid as libc::pid_t).collect();
    let mut left = Vec::new();
    for s in &sessions {
        match s.left.lock().unwrap().as_deref() {
            None => leaders.extend(s.pid.map(|pid| pid as libc::pid_t)),
            Some(processes) => left.extend_from_slice(processes),
        }
    }
    strays::still_running(&folder, &leaders, &left)
}

/// Ends every session and everything they started, then the server. Its
/// sockets go first, so nothing new connects to a server that's going.
fn stop_server(server: &Server) -> ! {
    let _ = std::fs::remove_file(server.dir.join(format!("ridged-{}.sock", server.build)));
    let _ = std::fs::remove_file(builds::socket(&server.dir, &server.build));
    let mut names: Vec<String> = server.sessions.lock().unwrap().keys().cloned().collect();
    names.extend(server.waxwing.lock().unwrap().keys().cloned());
    end_sessions(server, &names);
    eprintln!("ridged {}: stopped", server.build);
    std::process::exit(0);
}

/// Ends `sessions` and everything they started, as in [`tree::end`]: from
/// each one's shell while it runs, else from what it left in its session.
fn end_all(sessions: &[Arc<Session>]) {
    // Held throughout, so no shell is reaped meanwhile: its pid stays its own.
    let shells: Vec<_> = (sessions.iter())
        .map(|s| (s.pid, s.left.lock().unwrap()))
        .collect();
    let (mut leaders, mut left) = (Vec::new(), Vec::new());
    for (pid, shell) in &shells {
        match shell.as_deref() {
            None => leaders.extend(pid.map(|pid| pid as libc::pid_t)),
            Some(processes) => left.extend_from_slice(processes),
        }
    }
    tree::end(&leaders, &left, tree::GRACE);
}

/// Waits for a child to exit, without reaping it, so its pid can't name
/// another process yet. False if it can't be waited for so.
fn wait_exited(pid: u32) -> bool {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    loop {
        // SAFETY: info is a siginfo_t for waitid to fill.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                info.as_mut_ptr(),
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if result == 0 {
            return true;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

// ---------------------------------------------------------------------------
// other builds' servers (builds.rs)
// ---------------------------------------------------------------------------

/// Answers servers of other builds, one ask a connection.
fn answer_builds(server: &Arc<Server>, listener: UnixListener) {
    for stream in listener.incoming().flatten() {
        let server = server.clone();
        std::thread::spawn(move || {
            let Some((ask, input)) = builds::read_ask(&stream) else {
                return;
            };
            let (answer, output) = match ask {
                builds::Ask::Look {
                    owner,
                    session,
                    from,
                } => look(&server, &owner, &session, from),
                builds::Ask::End { owner, session } => (end(&server, &owner, &session), Vec::new()),
                builds::Ask::Write { owner, session, .. } => {
                    (write(&server, &owner, &session, input), Vec::new())
                }
                builds::Ask::Resize {
                    owner,
                    session,
                    cols,
                    rows,
                } => (resize(&server, &owner, &session, cols, rows), Vec::new()),
            };
            let _ = builds::write_answer(&stream, answer, &output);
        });
    }
}

/// The session `name` of app `owner`, unless an app is attached to it: a
/// session of another app, or one in use, isn't to be shown or ended.
fn detached(server: &Server, owner: &str, name: &str) -> Result<Arc<Session>, builds::Status> {
    let session = server.sessions.lock().unwrap().get(name).cloned();
    let session = session.ok_or(builds::Status::Missing)?;
    let state = session.state.lock().unwrap();
    if owner.is_empty() || state.owner != owner {
        return Err(builds::Status::Missing);
    }
    if state.attached.is_some() {
        return Err(builds::Status::Attached);
    }
    drop(state);
    Ok(session)
}

/// How a session is, with its output since byte `from`, or all it keeps if
/// it no longer has that.
fn look(server: &Server, owner: &str, name: &str, from: u64) -> (builds::Answer, Vec<u8>) {
    let session = match detached(server, owner, name) {
        Ok(session) => session,
        Err(status) => return (builds::Answer::status(status), Vec::new()),
    };
    let state = session.state.lock().unwrap();
    let start = state.total - state.replay.len() as u64;
    let (reset, skip) = match from.checked_sub(start) {
        Some(skip) if from <= state.total => (false, skip as usize),
        _ => (true, 0),
    };
    let output: Vec<u8> = state.replay.iter().skip(skip).copied().collect();
    let answer = builds::Answer {
        status: builds::Status::Detached.word().into(),
        agent: state.agent.map(|(agent, _)| agent.word().into()),
        to: state.total,
        reset,
        bytes: 0,
        input: true,
    };
    (answer, output)
}

/// Types into a session no app is attached to, as its own app would.
fn write(server: &Server, owner: &str, name: &str, input: Vec<u8>) -> builds::Answer {
    match detached(server, owner, name) {
        Ok(session) => {
            let _ = session.input.send(input);
            watch_record(session, name.into());
            builds::Answer::status(builds::Status::Detached)
        }
        Err(status) => builds::Answer::status(status),
    }
}

/// Resizes a session no app is attached to.
fn resize(server: &Server, owner: &str, name: &str, cols: u16, rows: u16) -> builds::Answer {
    match detached(server, owner, name) {
        Ok(session) => {
            let _ = session.master.lock().unwrap().resize(size(cols, rows));
            builds::Answer::status(builds::Status::Detached)
        }
        Err(status) => builds::Answer::status(status),
    }
}

/// Ends a session no app is attached to and everything it started, as
/// `PtyClose` does, and returns once they've exited, so a new one in its
/// place, as its agent resumed, never runs beside it.
fn end(server: &Server, owner: &str, name: &str) -> builds::Answer {
    if let Some(status) = waxwing::end_detached(server, owner, name) {
        return builds::Answer::status(status);
    }
    let session = match detached(server, owner, name) {
        Ok(session) => session,
        Err(status) => return builds::Answer::status(status),
    };
    {
        let mut sessions = server.sessions.lock().unwrap();
        if sessions.get(name).is_some_and(|s| Arc::ptr_eq(s, &session)) {
            sessions.remove(name);
        }
    }
    end_all(&[session]);
    builds::Answer::status(builds::Status::Ended)
}

/// Ends session `name` of app `owner` in every other build's server that
/// has it.
fn end_elsewhere(server: &Server, owner: &str, name: &str) {
    if owner.is_empty() {
        return;
    }
    for socket in builds::others(&server.dir, &server.build) {
        let ask = builds::Ask::End {
            owner: owner.into(),
            session: name.into(),
        };
        let _ = builds::ask(&socket, &ask);
    }
}

/// A session a client is shown from another build's server: what the
/// client does to it goes to the thread that follows it.
struct Follow {
    /// Which thread: the session may be followed again, by a new one.
    id: u64,
    to: Sender<Poke>,
}

/// What a client does to a session shown from another build's server.
enum Poke {
    Input(Vec<u8>),
    Resize(u16, u16),
}

/// Passes on what a client does to a session it's shown from another
/// build's server; dropped if it isn't shown one.
fn poke_elsewhere(server: &Server, client: u64, name: String, poke: Poke) {
    if let Some(follow) = server.elsewhere.lock().unwrap().get(&(client, name)) {
        let _ = follow.to.send(poke);
    }
}

/// What a client did to a session shown from another build's server, not
/// yet passed on.
#[derive(Default)]
struct Pokes {
    input: Vec<u8>,
    size: Option<(u16, u16)>,
}

impl Pokes {
    fn add(&mut self, poke: Poke) {
        match poke {
            Poke::Input(bytes) => self.input.extend_from_slice(&bytes),
            Poke::Resize(cols, rows) => self.size = Some((cols, rows)),
        }
    }

    fn is_empty(&self) -> bool {
        self.input.is_empty() && self.size.is_none()
    }

    /// Passes them on to the server at `socket`, in order, as one ask
    /// answered before the next goes. Whatever it does with them, they're
    /// gone: input typed into a session that's gone isn't kept to run
    /// later by surprise.
    fn send(&mut self, socket: &Path, owner: &str, name: &str) {
        if let Some((cols, rows)) = self.size.take() {
            let ask = builds::Ask::Resize {
                owner: owner.into(),
                session: name.into(),
                cols,
                rows,
            };
            let _ = builds::ask(socket, &ask);
        }
        for chunk in std::mem::take(&mut self.input).chunks(builds::MAX_INPUT) {
            let sent = builds::write(socket, owner, name, chunk);
            if sent.is_none_or(|a| builds::Status::of(&a) != builds::Status::Detached) {
                break;
            }
        }
    }
}

/// Shows a client session `name` from another build's server, as it goes
/// on there: `PtyElsewhere` while it does, then `PtyMissing` once no other
/// server has it, or at once if none did. Until the client takes it over,
/// closes it or goes.
///
/// What the client types into it and its sizes, from `pokes`, go to that
/// server if it takes them, as one of this build or later does; else
/// they're dropped, and it stays read only. After each, it looks again at
/// once, and often while the user types, so what they type echoes as in a
/// session of its own.
fn follow_elsewhere(
    server: &Server,
    client: u64,
    tx: &Sender<Event>,
    name: &str,
    owner: &str,
    (id, pokes): (u64, mpsc::Receiver<Poke>),
) {
    let key = (client, name.to_string());
    // Where it was last seen, how far its output was read there, and
    // whether that server takes input.
    let mut seen: Option<(PathBuf, u64, bool)> = None;
    let mut agent = None;
    let mut pending = Pokes::default();
    let mut typed: Option<Instant> = None;
    loop {
        match &seen {
            Some((socket, _, true)) => pending.send(socket, owner, name),
            _ => pending.input.clear(),
        }
        let found = (!owner.is_empty())
            .then(|| builds::others(&server.dir, &server.build))
            .into_iter()
            .flatten()
            .find_map(|socket| {
                let from = match &seen {
                    Some((at, from, _)) if *at == socket => *from,
                    // Anything past its end, for all it keeps.
                    _ => u64::MAX,
                };
                let ask = builds::Ask::Look {
                    owner: owner.into(),
                    session: name.into(),
                    from,
                };
                let (answer, output) = builds::ask(&socket, &ask)?;
                (builds::Status::of(&answer) == builds::Status::Detached)
                    .then_some((socket, answer, output))
            });
        // Sent under the lock, so nothing goes out once it's taken over.
        let mut elsewhere = server.elsewhere.lock().unwrap();
        if !elsewhere.get(&key).is_some_and(|f| f.id == id) {
            return;
        }
        let Some((socket, answer, output)) = found else {
            elsewhere.remove(&key);
            let _ = tx.send(Event::PtyMissing {
                session: name.into(),
            });
            return;
        };
        let now = answer.agent.as_deref().and_then(AgentState::from_word);
        let input = answer.input;
        let changed = seen.as_ref().is_none_or(|s| s.2 != input) || now != agent;
        if changed || answer.reset || !output.is_empty() {
            let _ = tx.send(Event::PtyElsewhere {
                session: name.into(),
                agent: now,
                bytes: output,
                reset: answer.reset,
                input,
            });
        }
        drop(elsewhere);
        (seen, agent) = (Some((socket, answer.to, input)), now);
        // Passed on at once, now that it's known to take them.
        if input && !pending.is_empty() {
            continue;
        }
        let typing = typed.is_some_and(|at| at.elapsed() < TYPING_FOR);
        let wait = if typing {
            TYPING_EVERY
        } else {
            ELSEWHERE_EVERY
        };
        match pokes.recv_timeout(wait) {
            Ok(poke) => {
                for poke in std::iter::once(poke).chain(pokes.try_iter()) {
                    if input && matches!(poke, Poke::Input(_)) {
                        typed = Some(Instant::now());
                    }
                    pending.add(poke);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // No longer shown: taken over, closed, or the client gone.
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The user's shell: `SHELL`, else the password database's, as `docker exec`
/// sets no `SHELL`; else `/bin/sh`.
fn user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(passwd_shell)
        .filter(|s| Path::new(s).exists())
        .unwrap_or_else(|| "/bin/sh".into())
}

/// A program run by the user's login shell, so it is found on the PATH a
/// login gives: the `devcontainer` CLI usually lives under a Node install.
fn in_login_shell(program: &str, args: &[String]) -> Command {
    let mut command = Command::new(user_shell());
    command
        .args(["-l", "-c", r#"exec "$0" "$@""#, program])
        .args(args)
        .stdin(Stdio::null());
    command
}

/// The user's shell from the password database.
fn passwd_shell() -> Option<String> {
    // SAFETY: getpwuid's result is read before any other call could reuse it.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr((*entry).pw_shell)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// The pull request for the branch checked out in `path`, through `gh` in
/// the login shell, where its sign-in is.
fn pull_request(path: &str) -> Result<Option<proto::PullRequest>, String> {
    pull_request_of(path, None)
}

/// The pull request of `branch`, or of the branch checked out in `path`.
fn pull_request_of(path: &str, branch: Option<&str>) -> Result<Option<proto::PullRequest>, String> {
    let fields = "number,title,url,state,isDraft,reviewDecision,statusCheckRollup,baseRefName,\
                  autoMergeRequest";
    let mut args: Vec<String> = vec!["pr".into(), "view".into()];
    args.extend(branch.map(String::from));
    args.extend(["--json".into(), fields.into()]);
    let output = in_login_shell("gh", &args)
        .current_dir(path)
        .output()
        .map_err(|e| format!("gh: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        // No pull request, or nowhere on GitHub to look for one.
        if error.contains("no pull requests found")
            || error.contains("none of the git remotes configured")
        {
            return Ok(None);
        }
        return Err(error.trim().to_string());
    }
    parse_pull_request(&String::from_utf8_lossy(&output.stdout)).map(Some)
}

/// `gh pr view --json`'s answer, with its checks counted as
/// [`pull::count_checks`] does.
fn parse_pull_request(json: &str) -> Result<proto::PullRequest, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    let checks = pull::count_checks(&v["statusCheckRollup"]);
    Ok(proto::PullRequest {
        number: v["number"].as_u64().ok_or("no number")?,
        title: text("title"),
        url: text("url"),
        state: text("state"),
        draft: v["isDraft"].as_bool().unwrap_or(false),
        review: Some(text("reviewDecision")).filter(|r| !r.is_empty()),
        checks: (checks.passed, checks.failed.len() as u32, checks.running),
        cancelled: checks.cancelled,
        failed: (checks.failed.into_iter().map(|c| c.name)).find(|n| !n.is_empty()),
        base: text("baseRefName"),
        auto_merge: auto_merge_method(&v["autoMergeRequest"]),
    })
}

/// The method of a pull request's `autoMergeRequest`, as `gh` gives it:
/// null while auto-merge is off. One of an unknown method is still on, and
/// shown as a squash, GitHub's commonest.
fn auto_merge_method(request: &serde_json::Value) -> Option<proto::MergeMethod> {
    if !request.is_object() {
        return None;
    }
    let method = request["mergeMethod"].as_str().unwrap_or_default();
    Some(proto::MergeMethod::from_graphql(method).unwrap_or(proto::MergeMethod::Squash))
}

/// What the repository holding `path` allows for pull request `number`'s
/// auto-merge: its settings and the user's access, through GraphQL, and the
/// rules on the pull request's base branch, through REST. Read only.
fn merge_options(path: &str, number: u64) -> Result<proto::MergeOptions, String> {
    let query = "query($owner: String!, $name: String!, $number: Int!) {
        repository(owner: $owner, name: $name) {
          autoMergeAllowed squashMergeAllowed rebaseMergeAllowed mergeCommitAllowed
          viewerPermission
          pullRequest(number: $number) { baseRefName isMergeQueueEnabled }
        }
      }";
    let args = [
        "api",
        "graphql",
        "-F",
        "owner={owner}",
        "-F",
        "name={repo}",
        "-F",
        &format!("number={number}"),
        "-f",
        &format!("query={query}"),
    ];
    let repo = gh_output(path, &args)?;
    let v: serde_json::Value = serde_json::from_str(&repo).map_err(|e| e.to_string())?;
    let base = v["data"]["repository"]["pullRequest"]["baseRefName"]
        .as_str()
        .ok_or("no such pull request")?;
    let endpoint = format!("repos/{{owner}}/{{repo}}/rules/branches/{base}");
    let rules = match gh_output(path, &["api", &endpoint]) {
        Ok(rules) => rules,
        // No rules there, or none the user may see: the settings decide.
        Err(e) if e.contains("HTTP 404") => "[]".into(),
        Err(e) => return Err(e),
    };
    parse_merge_options(&repo, &rules)
}

/// [`merge_options`] from its two answers.
fn parse_merge_options(repo: &str, rules: &str) -> Result<proto::MergeOptions, String> {
    let v: serde_json::Value = serde_json::from_str(repo).map_err(|e| e.to_string())?;
    let repo = &v["data"]["repository"];
    let flag = |key: &str| repo[key].as_bool().unwrap_or(false);
    let rules: serde_json::Value = serde_json::from_str(rules).map_err(|e| e.to_string())?;
    let rules = rules.as_array().ok_or("rules aren't a list")?;
    let allowed = [
        (proto::MergeMethod::Squash, flag("squashMergeAllowed")),
        (proto::MergeMethod::Rebase, flag("rebaseMergeAllowed")),
        (proto::MergeMethod::Merge, flag("mergeCommitAllowed")),
    ];
    Ok(proto::MergeOptions {
        allowed: flag("autoMergeAllowed"),
        can_merge: matches!(
            repo["viewerPermission"].as_str(),
            Some("WRITE" | "MAINTAIN" | "ADMIN")
        ),
        method: choose_method(allowed, rules),
        merge_queue: repo["pullRequest"]["isMergeQueueEnabled"]
            .as_bool()
            .unwrap_or(false),
    })
}

/// The method to merge by: the first, in the order given, squash, rebase,
/// merge commit, that the repository allows and that every rule on the base
/// branch allows. A ruleset's pull request rule may name the methods it
/// allows, and one asking for a linear history allows no merge commit.
fn choose_method(
    allowed: [(proto::MergeMethod, bool); 3],
    rules: &[serde_json::Value],
) -> Option<proto::MergeMethod> {
    let ruled_out = |method: proto::MergeMethod| {
        rules.iter().any(|rule| match rule["type"].as_str() {
            Some("required_linear_history") => method == proto::MergeMethod::Merge,
            Some("pull_request") => (rule["parameters"]["allowed_merge_methods"].as_array())
                .is_some_and(|methods| !methods.iter().any(|m| m == method.word())),
            _ => false,
        })
    };
    (allowed.into_iter())
        .find(|&(method, on)| on && !ruled_out(method))
        .map(|(method, _)| method)
}

/// Turns pull request `number`'s auto-merge on or off, or merges it, in the
/// repository holding `path`.
///
/// `gh pr merge --auto` merges at once, rather than turning auto-merge on,
/// when the pull request can merge as it is: its merge state is clean,
/// unstable (checks that aren't required failed) or has hooks. So turning
/// it on asks for that state first and answers [`proto::AutoMerged::Ready`]
/// rather than merging, and then asks GitHub itself to turn auto-merge on,
/// which refuses a pull request in those states rather than merging it, so
/// checks that finish in between can't merge it either. Merging is only
/// ever [`proto::AutoMerge::MergeNow`], of the commit the user saw.
fn auto_merge(path: &str, number: u64, to: &proto::AutoMerge) -> Result<proto::AutoMerged, String> {
    let number = number.to_string();
    match to {
        proto::AutoMerge::Off => {
            gh_output(path, &["pr", "merge", &number, "--disable-auto"])?;
        }
        proto::AutoMerge::MergeNow { method, head } => {
            let flag = format!("--{}", method.word());
            let args = ["pr", "merge", &number, &flag, "--match-head-commit", head];
            gh_output(path, &args)?;
        }
        proto::AutoMerge::On(method) => {
            let fields = "id,state,isDraft,mergeStateStatus,headRefOid,autoMergeRequest";
            let json = gh_output(path, &["pr", "view", &number, "--json", fields])?;
            let v: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
            if auto_merge_method(&v["autoMergeRequest"]).is_some() {
                return Ok(proto::AutoMerged::Done);
            }
            if text("state") != "OPEN" {
                return Err("it isn't open any more".into());
            }
            if v["isDraft"].as_bool() == Some(true) {
                return Err("it's a draft".into());
            }
            let ready = |state: &str| {
                mergeable_now(state).map(|unstable| proto::AutoMerged::Ready {
                    head: text("headRefOid"),
                    unstable,
                })
            };
            if let Some(ready) = ready(&text("mergeStateStatus")) {
                return Ok(ready);
            }
            let query = "mutation($id: ID!, $method: PullRequestMergeMethod!) {
                enablePullRequestAutoMerge(input: {pullRequestId: $id, mergeMethod: $method}) {
                  clientMutationId
                }
              }";
            let args = [
                "api",
                "graphql",
                "-f",
                &format!("id={}", text("id")),
                "-f",
                &format!("method={}", method.graphql()),
                "-f",
                &format!("query={query}"),
            ];
            if let Err(e) = gh_output(path, &args) {
                return refused_as_mergeable(&e).and_then(ready).ok_or(e);
            }
        }
    }
    Ok(proto::AutoMerged::Done)
}

/// Whether a pull request in merge state `state` can merge as it is, the
/// states `gh pr merge --auto` merges at once in; if it can, whether checks
/// that aren't required failed.
fn mergeable_now(state: &str) -> Option<bool> {
    match state {
        "CLEAN" | "HAS_HOOKS" => Some(false),
        "UNSTABLE" => Some(true),
        _ => None,
    }
}

/// The merge state GitHub gave for refusing to turn auto-merge on, when it
/// was because the pull request can merge as it is: "Pull request is in
/// clean status".
fn refused_as_mergeable(error: &str) -> Option<&'static str> {
    let error = error.to_ascii_lowercase();
    [
        ("clean status", "CLEAN"),
        ("unstable status", "UNSTABLE"),
        ("has_hooks status", "HAS_HOOKS"),
        ("has hooks status", "HAS_HOOKS"),
    ]
    .into_iter()
    .find(|(said, _)| error.contains(said))
    .map(|(_, state)| state)
}

/// What `gh` with `args` printed, in `path`, or what went wrong, in a few
/// words.
fn gh_output(path: &str, args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let output = in_login_shell("gh", &args)
        .current_dir(path)
        .output()
        .map_err(|e| format!("gh: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let error = match error.trim() {
        "" => String::from_utf8_lossy(&output.stdout).into_owned(),
        e => e.to_string(),
    };
    Err(short_gh_error(&error))
}

/// `gh`'s complaint in a few words: its first line, without the GraphQL
/// prefix or a failure mark before it, or the mutation's name or a link to
/// the docs in brackets after it.
fn short_gh_error(error: &str) -> String {
    let line = error.lines().map(str::trim).find(|l| !l.is_empty());
    let mut line = line.unwrap_or("gh failed").to_string();
    for prefix in ["X ", "✗ ", "GraphQL: "] {
        if let Some(rest) = line.strip_prefix(prefix) {
            line = rest.to_string();
        }
    }
    if line.ends_with(')')
        && let Some(open) = line.rfind(" (")
        && !line[open + 2..line.len() - 1].contains(' ')
    {
        line.truncate(open);
    }
    line.trim_end_matches('.').to_string()
}

/// The folder at `path`, for picking a workspace's: a symlink to a folder
/// counts as one, so it can be opened.
fn list_dir(path: &str) -> Result<Listing, String> {
    let resolved = std::fs::canonicalize(full_path(path)?).map_err(|e| format!("{path}: {e}"))?;
    let read = std::fs::read_dir(&resolved).map_err(|e| format!("{path}: {e}"))?;
    let mut entries: Vec<Entry> = read
        .flatten()
        .map(|entry| {
            let kind = match entry.file_type().ok() {
                Some(t) if t.is_symlink() && entry.path().is_dir() => Kind::Dir,
                Some(t) if t.is_symlink() => Kind::Symlink,
                Some(t) if t.is_dir() => Kind::Dir,
                Some(t) if t.is_file() => Kind::File,
                _ => Kind::Other,
            };
            Entry {
                name: entry.file_name().to_string_lossy().into_owned(),
                kind,
                size: entry.metadata().map(|m| m.len()).unwrap_or(0),
            }
        })
        .collect();
    entries.sort_by(|a, b| (a.kind != Kind::Dir, &a.name).cmp(&(b.kind != Kind::Dir, &b.name)));
    Ok(Listing {
        path: resolved.to_string_lossy().into_owned(),
        entries,
    })
}

/// The containers running here, in each of docker and podman that is
/// installed.
fn running_containers() -> Result<Vec<RunningContainer>, String> {
    let mut found = Vec::new();
    let mut installed = false;
    for engine in ["docker", "podman"] {
        let args = ["ps", "--format", "{{.Names}}\t{{.Image}}"].map(String::from);
        let Ok(output) = in_login_shell(engine, &args).output() else {
            continue;
        };
        // The login shell's exec fails with 127 when the engine isn't there.
        if output.status.code() == Some(127) {
            continue;
        }
        installed = true;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!("{engine} ps: {error}"));
        }
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let (name, image) = line.split_once('\t').unwrap_or((line, ""));
            found.push(RunningContainer {
                engine: engine.into(),
                name: name.into(),
                image: image.into(),
            });
        }
    }
    if !installed {
        return Err("Neither docker nor podman is installed here.".into());
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// `path` with a `~` at its start made the user's home; it must be absolute.
fn full_path(path: &str) -> Result<String, String> {
    let expanded = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = std::env::var("HOME").map_err(|_| "no home folder here".to_string())?;
            format!("{home}{rest}")
        }
        _ => path.to_string(),
    };
    if !expanded.starts_with('/') {
        return Err(format!("{path} isn't a full path"));
    }
    Ok(expanded)
}

/// What is at a path that may become a workspace.
/// The agents the app can start.
const AGENTS: [&str; 2] = ["claude", "copilot"];

/// Which of [`AGENTS`] the user's login shell finds, as it's what starts
/// them: its profile may put them on the path, as mise's shims are.
fn installed_agents() -> Vec<String> {
    let script = AGENTS.map(|a| format!("command -v {a}")).join("; ");
    let output = Command::new(user_shell())
        .args(["-l", "-c", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(out) => found_agents(&String::from_utf8_lossy(&out.stdout)),
        Err(_) => Vec::new(),
    }
}

/// The agents `command -v` printed a path for, whatever else a login
/// printed around them.
fn found_agents(output: &str) -> Vec<String> {
    AGENTS
        .into_iter()
        .filter(|agent| {
            output
                .lines()
                .map(str::trim)
                .any(|line| line.starts_with('/') && line.rsplit('/').next() == Some(*agent))
        })
        .map(String::from)
        .collect()
}

fn probe(path: &str) -> Result<Place, String> {
    let expanded = full_path(path)?;
    let resolved = std::fs::canonicalize(&expanded).map_err(|e| format!("{path}: {e}"))?;
    if !resolved.is_dir() {
        return Err(format!("{path} isn't a folder"));
    }
    let resolved = resolved.to_string_lossy().into_owned();
    let git = git(&resolved, &["rev-parse", "--show-toplevel"]).is_ok();
    let devcontainer = Path::new(&resolved)
        .join(".devcontainer/devcontainer.json")
        .is_file()
        || Path::new(&resolved).join(".devcontainer.json").is_file();
    Ok(Place {
        path: resolved,
        git,
        devcontainer,
    })
}

/// Where a forwarded SSH agent's socket appears inside a container.
const AGENT_SOCKET: &str = "/tmp/ridgerunner-ssh-agent.sock";
/// The volume holding the Claude Code config the containers share, and where
/// it is mounted in each.
const CLAUDE_VOLUME: &str = "ridgerunner-claude";
const CLAUDE_CONFIG: &str = "/var/lib/ridgerunner/claude";

/// Builds and starts the devcontainer of a checkout or worktree, or finds the
/// one running, as the devcontainer spike settled: the CLI with no lockfile,
/// so it writes nothing into the folder; the main repository's git directory
/// mounted at its own path, so the worktree's `.git` file resolves; and no
/// root user under rootful Docker, which would break the shared `.git`.
fn devcontainer_up(
    path: &str,
    ssh_agent: bool,
    gh: bool,
    claude: bool,
) -> Result<Container, String> {
    let engine = ["docker", "podman"]
        .into_iter()
        .find(|engine| {
            in_login_shell("sh", &["-c".into(), format!("command -v {engine}")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        })
        .ok_or("Neither docker nor podman is installed here.")?;
    let mut args: Vec<String> = ["up", "--no-lockfile", "--workspace-folder", path]
        .iter()
        .map(|s| s.to_string())
        .collect();
    args.extend(["--docker-path".into(), engine.into()]);
    if let Ok(common) = git(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    ) {
        args.extend([
            "--mount".into(),
            format!("type=bind,source={common},target={common}"),
        ]);
    }
    // The CLI doesn't copy the host's git config: the identity goes in as
    // environment, for git's commits there.
    let mut env = Vec::new();
    for (key, names) in [
        ("user.name", ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"]),
        ("user.email", ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"]),
    ] {
        if let Ok(value) = git(path, &["config", key]) {
            env.extend(names.map(|name| (name.to_string(), value.clone())));
        }
    }
    let mut notes = Vec::new();
    // The agent's socket, mounted: the CLI has no option for it. Mounts are
    // fixed when a container is made, so one made without stays without.
    let socket = std::env::var("SSH_AUTH_SOCK")
        .ok()
        .filter(|s| Path::new(s).exists());
    match (ssh_agent, socket) {
        (true, Some(socket)) => {
            args.extend([
                "--mount".into(),
                format!("type=bind,source={socket},target={AGENT_SOCKET}"),
            ]);
            env.push(("SSH_AUTH_SOCK".into(), AGENT_SOCKET.into()));
        }
        (true, None) => notes.push("No SSH agent here to forward.".into()),
        (false, _) => {}
    }
    if gh {
        match in_login_shell("gh", &["auth".into(), "token".into()])
            .stderr(Stdio::null())
            .output()
        {
            Ok(o) if o.status.success() => {
                let token = String::from_utf8_lossy(&o.stdout).trim().to_string();
                env.push(("GH_TOKEN".into(), token));
                // Git over HTTPS to GitHub, with the token, without gh
                // installed inside.
                env.extend(git_config_env(&[(
                    "credential.https://github.com.helper",
                    "!f() { echo username=x-access-token; echo \"password=$GH_TOKEN\"; }; f",
                )]));
            }
            _ => notes.push("gh isn't signed in here, so there's no sign-in to share.".into()),
        }
    }
    // Claude Code's config, sign-in among it, in one volume every run's
    // container mounts, as Anthropic's reference devcontainer keeps it: one
    // sign-in for them all, and the app never handles it.
    if claude {
        args.extend([
            "--mount".into(),
            format!("type=volume,source={CLAUDE_VOLUME},target={CLAUDE_CONFIG}"),
        ]);
        env.push(("CLAUDE_CONFIG_DIR".into(), CLAUDE_CONFIG.into()));
    }
    let output = in_login_shell("devcontainer", &args)
        .output()
        .map_err(|e| format!("can't run the devcontainer CLI: {e}"))?;
    // It logs to stderr, and prints its result as JSON on stdout's last line.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let result: serde_json::Value = stdout
        .lines()
        .last()
        .and_then(|line| serde_json::from_str(line).ok())
        .ok_or_else(|| {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail: Vec<&str> = stderr.lines().rev().take(6).collect();
            if stderr.contains("devcontainer: not found") || stderr.contains("command not found") {
                "The devcontainer CLI isn't installed here (npm install -g @devcontainers/cli)."
                    .to_string()
            } else {
                format!(
                    "devcontainer up failed: {}",
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n")
                )
            }
        })?;
    let field = |name: &str| result[name].as_str().map(str::to_string);
    if field("outcome").as_deref() != Some("success") {
        return Err(format!(
            "devcontainer up failed: {}",
            field("message").unwrap_or_else(|| "no reason given".into())
        ));
    }
    let (Some(id), Some(folder)) = (field("containerId"), field("remoteWorkspaceFolder")) else {
        return Err("devcontainer up gave no container".into());
    };
    let user = field("remoteUser").unwrap_or_else(|| "root".into());
    if user == "root" && engine == "docker" && !rootless_docker() {
        let _ = Command::new("docker").args(["rm", "-f", &id]).output();
        return Err(
            "This devcontainer runs as root under rootful Docker, which would write \
                    root-owned files into the repository's .git and break git for every \
                    worktree. Give it a non-root remoteUser, or use rootless Podman."
                .into(),
        );
    }
    if claude {
        // A new volume is root's: give it to the user, once. Containers whose
        // user has another uid would take it in turn.
        let script = format!(
            "[ \"$(stat -c %u {CLAUDE_CONFIG})\" = \"$(id -u {user})\" ] || chown -R {user}: {CLAUDE_CONFIG}"
        );
        let chown = Command::new(engine)
            .args(["exec", "-u", "root", &id, "sh", "-c", &script])
            .output()
            .map_err(|e| format!("can't run {engine}: {e}"))?;
        if !chown.status.success() {
            notes.push(format!(
                "Claude Code's shared config isn't {user}'s: {}",
                String::from_utf8_lossy(&chown.stderr).trim()
            ));
        }
    }
    Ok(Container {
        engine: engine.into(),
        id,
        user,
        folder,
        env,
        notes,
    })
}

/// Git config as environment, which git reads as if from a config file.
fn git_config_env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), pairs.len().to_string())];
    for (i, (key, value)) in pairs.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{i}"), key.to_string()));
        env.push((format!("GIT_CONFIG_VALUE_{i}"), value.to_string()));
    }
    env
}

fn rootless_docker() -> bool {
    Command::new("docker")
        .args(["info", "-f", "{{json .SecurityOptions}}"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("rootless"))
}

/// How long a worktree's folder is tried again for, once git has let go of
/// it and couldn't delete it all.
const REMOVING: Duration = Duration::from_secs(10);

/// Removes a worktree the app made, changes and all, from its repository:
/// unlocked first, as the app locks them. Its branch stays. What still runs
/// in it, as a build that outlived the run's sessions does, is ended first,
/// as in [`strays`], since it would go on writing into the folder.
fn worktree_remove(path: &str) -> Result<(), String> {
    let common = git(
        path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let in_repo = |args: &[&str]| {
        let output = git_command()
            .arg("--git-dir")
            .arg(&common)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("can't run git: {e}"))?;
        match output.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
        }
    };
    let listed = || {
        let output = git_command()
            .arg("--git-dir")
            .arg(&common)
            .args(["worktree", "list", "--porcelain"])
            .stdin(Stdio::null())
            .output();
        let text = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        (parse_worktrees(&text.unwrap_or_default()).iter())
            .filter_map(|w| std::fs::canonicalize(&w.path).ok())
            .collect::<Vec<_>>()
    };
    let before = listed();
    if let Ok(folder) = std::fs::canonicalize(path) {
        strays::end_in(&folder, tree::GRACE);
    }
    let _ = in_repo(&["worktree", "unlock", path]);
    let Err(e) = in_repo(&["worktree", "remove", "--force", path]) else {
        return Ok(());
    };
    // Something that wrote into it as git deleted it leaves it not empty.
    // git has let go of the worktree by then, so what's left is a folder,
    // removed once whatever wrote there has ended too.
    let Some(folder) = leftover(path, &before, &listed()) else {
        return Err(e);
    };
    let until = Instant::now() + REMOVING;
    loop {
        strays::end_in(&folder, tree::GRACE);
        let Err(e) = std::fs::remove_dir_all(&folder) else {
            return Ok(());
        };
        if !folder.exists() {
            return Ok(());
        }
        // Another user's files, as a container's root leaves, stay so.
        let denied = e.kind() == std::io::ErrorKind::PermissionDenied;
        if denied || Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut e = format!("{e}; still in it after trying again: {}", left_in(&folder));
    let running = strays::commands_in(&folder);
    if !running.is_empty() {
        e.push_str(&format!("; still running in it: {}", first_few(&running)));
    }
    Err(e)
}

/// The first few of `names`, and how many more there are.
fn first_few(names: &[String]) -> String {
    const SHOWN: usize = 3;
    let shown = names[..names.len().min(SHOWN)].join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The folder of the worktree at `path` if git has let go of it, listed
/// `before` its removal but not `after`, and it's in a worktrees folder:
/// `<checkout>.worktrees/`, beside the repository's checkout or one of its
/// worktrees, where new worktrees are made. Nothing elsewhere, which may be
/// anyone's, and nothing git never had as a worktree.
fn leftover(path: &str, before: &[PathBuf], after: &[PathBuf]) -> Option<PathBuf> {
    let folder = std::fs::canonicalize(path).ok()?;
    if !before.contains(&folder) || after.contains(&folder) {
        return None;
    }
    let worktrees = folder.parent()?;
    let checkout = worktrees
        .file_name()?
        .to_str()?
        .strip_suffix(".worktrees")?;
    if checkout.is_empty() {
        return None;
    }
    after
        .contains(&worktrees.with_file_name(checkout))
        .then_some(folder)
}

/// What's in `folder`, for saying why it couldn't be removed: its first few
/// files, by their paths inside it, and how many more, counted up to a
/// point, as a build's output can hold a great many.
fn left_in(folder: &Path) -> String {
    const SHOWN: usize = 3;
    const COUNTED: usize = 10_000;
    let mut files = Vec::new();
    let mut more = 0;
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if more >= COUNTED {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(path);
            } else if files.len() < SHOWN {
                let inside = path.strip_prefix(folder).unwrap_or(&path);
                files.push(inside.to_string_lossy().into_owned());
            } else {
                more += 1;
            }
        }
    }
    match (files.len(), more) {
        (0, _) => "empty folders".into(),
        (_, 0) => files.join(", "),
        (_, more) if more >= COUNTED => format!("{} and many more", files.join(", ")),
        (_, more) => format!("{} and {more} more", files.join(", ")),
    }
}

/// Runs git in `path`, for its output, or what it said on failing.
/// `git`, taking none of the locks it takes only when it can: a read such
/// as `git status` or `git diff` otherwise refreshes the index under
/// `index.lock`, and the watcher, hearing that, asks again, a loop that ran
/// git several times a second in a folder where nothing changed.
pub(crate) fn git_command() -> Command {
    let mut command = Command::new("git");
    command.env("GIT_OPTIONAL_LOCKS", "0");
    command
}

/// A lock file git makes and removes inside a git directory, as around
/// writing the index or a ref: its own change follows, so the lock is
/// noise. A working file such as `Cargo.lock` isn't one.
fn git_lock(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "lock")
        && path.components().any(|c| c.as_os_str() == ".git")
}

/// An event that changed something: made, written, removed or renamed. Not
/// a file opened or read: inotify reports those too, and git reading a
/// folder to look at it would otherwise be heard as a change to it.
fn is_change(kind: &notify::EventKind) -> bool {
    use notify::event::{AccessKind, AccessMode, EventKind};
    match kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) => false,
        _ => true,
    }
}

fn git(path: &str, args: &[&str]) -> Result<String, String> {
    let output = git_command()
        .arg("-C")
        .arg(path)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

fn branches(path: &str) -> Event {
    let refs = |prefix: &str| {
        git(
            path,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)",
                prefix,
            ],
        )
    };
    let current = git(path, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .filter(|b| !b.is_empty());
    match refs("refs/heads") {
        Ok(text) => Event::Branches {
            path: path.into(),
            current,
            branches: text.lines().map(str::to_string).collect(),
            remote: (refs("refs/remotes").unwrap_or_default().lines())
                // `origin/HEAD` names a branch listed already.
                .filter(|b| !b.ends_with("/HEAD") && b.contains('/'))
                .map(str::to_string)
                .collect(),
            worktrees: git(path, &["worktree", "list", "--porcelain"])
                .map(|out| parse_worktrees(&out))
                .unwrap_or_default(),
            error: None,
        },
        Err(e) => Event::Branches {
            path: path.into(),
            current: None,
            branches: Vec::new(),
            remote: Vec::new(),
            worktrees: Vec::new(),
            error: Some(e),
        },
    }
}

/// `git worktree list --porcelain`'s worktrees, the main checkout first,
/// leaving out a bare repository's and those whose folder is gone.
fn parse_worktrees(text: &str) -> Vec<proto::Worktree> {
    let mut list = Vec::new();
    for (i, record) in text.split("\n\n").enumerate() {
        let (mut path, mut branch, mut gone) = (None, None, false);
        for line in record.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                path = Some(p.to_string());
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "bare" || line.starts_with("prunable") {
                gone = true;
            }
        }
        if let (Some(path), false) = (path, gone) {
            list.push(proto::Worktree {
                path,
                branch,
                main: i == 0,
            });
        }
    }
    list
}

/// Fetches every remote, pruning branches gone from them. Never asks for a
/// password, which nobody could type: a fetch that would, or that takes
/// over a minute, fails.
fn fetch(path: &str) -> Result<(), String> {
    let mut child = git_command()
        .arg("-C")
        .arg(path)
        .args(["fetch", "--all", "--prune", "--quiet"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", ssh_without_prompts(path))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run git: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut error = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    use std::io::Read;
                    let _ = stderr.read_to_string(&mut error);
                }
                return match status.success() {
                    true => Ok(()),
                    false => Err(error.trim().to_string()),
                };
            }
            Ok(None) if started.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git fetch took over a minute, and was stopped".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// The ssh git fetches with: the user's own, as `GIT_SSH_COMMAND` or
/// `core.sshCommand` name it, else `ssh`, told never to ask for anything.
fn ssh_without_prompts(path: &str) -> String {
    let own = std::env::var("GIT_SSH_COMMAND")
        .ok()
        .or_else(|| git(path, &["config", "--get", "core.sshCommand"]).ok())
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| "ssh".into());
    format!("{own} -o BatchMode=yes")
}

/// Whether `branch` is merged: its tip is in a copy of the trunk, local or
/// the remote's; or its pull request was merged on GitHub at that tip, as a
/// squash merge leaves it, its commits in no branch. One in the trunk that
/// nothing was ever committed to ([`never_committed`]) had nothing of its own
/// to merge, and says so.
fn branch_state(path: &str, branch: &str) -> Result<proto::BranchMerge, String> {
    let tip = git(
        path,
        &[
            "rev-parse",
            "--verify",
            "-q",
            &format!("refs/heads/{branch}^{{commit}}"),
        ],
    )
    .map_err(|_| format!("there's no local branch {branch}"))?;
    let trunk = changes::base_branch(path, None);
    let copies: Vec<String> = trunk
        .iter()
        .flat_map(|t| [t.clone(), format!("origin/{t}")])
        .filter(|c| c != branch)
        .filter(|c| {
            git(
                path,
                &["rev-parse", "--verify", "-q", &format!("{c}^{{commit}}")],
            )
            .is_ok()
        })
        .collect();
    let state = |merge| proto::BranchMerge {
        merge,
        tip: tip.clone(),
    };
    for copy in &copies {
        if git(path, &["merge-base", "--is-ancestor", &tip, copy]).is_ok() {
            if never_committed(path, branch, &tip, trunk.as_deref()) {
                return Ok(state(proto::Merge::NoCommits));
            }
            return Ok(state(proto::Merge::Into(copy.clone())));
        }
    }
    if let Some(number) = merged_pull_request(path, branch, &tip) {
        return Ok(state(proto::Merge::Into(format!("pull request #{number}"))));
    }
    let ahead = (copies.iter())
        .filter_map(|c| git(path, &["rev-list", "--count", &format!("{c}..{tip}")]).ok())
        .filter_map(|n| n.parse().ok())
        .min()
        .unwrap_or(0);
    Ok(state(proto::Merge::Ahead(ahead)))
}

/// Whether nothing was ever committed to `branch`, as `start_run` or `git
/// worktree add -b` leaves one: its reflog goes back to its making, and it
/// has been at `tip` all along, not moved by a commit, a fast-forward or a
/// reset. Nor does it track a remote's branch other than the `trunk`, whose
/// commits it was made at. Without a reflog to go back to its making, as
/// when it expired or `core.logAllRefUpdates` is off, it can't be told, and
/// isn't.
fn never_committed(path: &str, branch: &str, tip: &str, trunk: Option<&str>) -> bool {
    let reflog = git(
        path,
        &[
            "reflog",
            "show",
            "--format=%H %gs",
            &format!("refs/heads/{branch}"),
        ],
    );
    let Ok(reflog) = reflog else {
        return false;
    };
    let entries: Vec<(&str, &str)> = reflog.lines().filter_map(|l| l.split_once(' ')).collect();
    // Newest first: the oldest is its making.
    let made =
        (entries.last()).is_some_and(|(_, subject)| subject.starts_with("branch: Created from"));
    let stayed = entries.iter().all(|(commit, _)| *commit == tip);
    let config = |key: &str| {
        git(
            path,
            &["config", "--get", &format!("branch.{branch}.{key}")],
        )
        .ok()
    };
    let own = match (config("remote"), config("merge")) {
        (Some(remote), Some(merge)) if remote != "." => {
            trunk.is_some_and(|t| merge.strip_prefix("refs/heads/") == Some(t))
        }
        _ => true,
    };
    made && stayed && own
}

/// The number of `branch`'s pull request, if it was merged on GitHub with
/// the branch at `tip`: nothing was committed to it after.
fn merged_pull_request(path: &str, branch: &str, tip: &str) -> Option<u64> {
    let args: Vec<String> = ["pr", "view", branch, "--json", "number,state,headRefOid"]
        .map(String::from)
        .into();
    let output = in_login_shell("gh", &args)
        .current_dir(path)
        .output()
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    (v["state"] == "MERGED" && v["headRefOid"] == tip)
        .then(|| v["number"].as_u64())
        .flatten()
}

/// Deletes the local `branch`: only when [`branch_state`] finds it merged,
/// unless `force`. Answers with the commit it was at, or `None` when there
/// was no such branch to delete, as when it was deleted outside the app.
fn branch_delete(path: &str, branch: &str, force: bool) -> Result<Option<String>, String> {
    let exists = git(
        path,
        &[
            "rev-parse",
            "--verify",
            "-q",
            &format!("refs/heads/{branch}"),
        ],
    );
    if exists.is_err() {
        return Ok(None);
    }
    let state = branch_state(path, branch)?;
    if let proto::Merge::Ahead(ahead) = state.merge
        && !force
    {
        return Err(format!(
            "{branch} isn't merged: {ahead} of its commits are in no copy of the trunk",
        ));
    }
    git(path, &["branch", "-D", "--", branch])?;
    Ok(Some(state.tip))
}

/// `<repo>.worktrees/<branch>`, with the branch's slashes as dashes, made
/// with `--lock` so git in another worktree's container never prunes it.
/// With `--no-track`, or git makes a `base` on a remote its upstream: a pull
/// would then bring in the trunk, and a push could go to it. It gets its own
/// once it's pushed, from [`upstream::track_pushed`].
fn worktree_add(path: &str, branch: &str, base: &str) -> Result<String, String> {
    let repo = git(path, &["rev-parse", "--show-toplevel"])?;
    let folder = format!("{repo}.worktrees/{}", worktree_folder(branch));
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--lock",
            "--no-track",
            "-b",
            branch,
            &folder,
            base,
        ],
    )?;
    Ok(folder)
}

/// A worktree on `branch`, which exists: a local branch, or a remote's,
/// such as `origin/fix`, which gets a local branch `fix` tracking it.
fn worktree_on(path: &str, branch: &str) -> Result<String, String> {
    let repo = git(path, &["rev-parse", "--show-toplevel"])?;
    let exists = |r: &str| {
        git(
            &repo,
            &["rev-parse", "--verify", "-q", &format!("{r}^{{commit}}")],
        )
        .is_ok()
    };
    if exists(&format!("refs/heads/{branch}")) {
        let folder = format!("{repo}.worktrees/{}", worktree_folder(branch));
        git(&repo, &["worktree", "add", "--lock", &folder, branch])?;
        return Ok(folder);
    }
    if !exists(&format!("refs/remotes/{branch}")) {
        return Err(format!(
            "there's no branch {branch} here, nor on a remote as fetched"
        ));
    }
    let remotes = git(&repo, &["remote"])?;
    let local = local_name(branch, remotes.lines())
        .ok_or_else(|| format!("{branch} isn't on a remote of this repository"))?;
    let folder = format!("{repo}.worktrees/{}", worktree_folder(local));
    git(
        &repo,
        &[
            "worktree", "add", "--lock", "--track", "-b", local, &folder, branch,
        ],
    )?;
    Ok(folder)
}

/// The local name of a remote's branch, such as `fix/a` for `origin/fix/a`:
/// past the longest remote's name it starts with.
fn local_name<'a>(branch: &'a str, remotes: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    remotes
        .filter_map(|r| branch.strip_prefix(r)?.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .min_by_key(|rest| rest.len())
}

/// A branch's name as one folder name.
fn worktree_folder(branch: &str) -> String {
    branch
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            c => c,
        })
        .collect()
}

fn git_status(path: &str) -> Event {
    let started = Instant::now();
    let output = git_command()
        .args(["-C", path, "status", "--porcelain=v2", "-z", "--branch"])
        .stdin(Stdio::null())
        .output();
    let micros = started.elapsed().as_micros() as u64;
    let output = match output {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            return Event::GitStatus {
                path: path.into(),
                branch: None,
                entries: Vec::new(),
                error: Some(String::from_utf8_lossy(&output.stderr).trim().to_string()),
                micros,
            };
        }
        Err(e) => {
            return Event::GitStatus {
                path: path.into(),
                branch: None,
                entries: Vec::new(),
                error: Some(format!("can't run git: {e}")),
                micros,
            };
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut records = text.split('\0');
    let (mut branch, mut entries) = (None, Vec::new());
    while let Some(record) = records.next() {
        let mut entry = |fields: usize| {
            let parts: Vec<&str> = record.splitn(fields, ' ').collect();
            if parts.len() == fields {
                entries.push(GitEntry {
                    status: parts[1].replace('.', " "),
                    path: parts[fields - 1].to_string(),
                });
            }
        };
        match record.as_bytes().first() {
            Some(b'#') => {
                if let Some(head) = record.strip_prefix("# branch.head ") {
                    branch = Some(head.to_string());
                }
            }
            Some(b'1') => entry(9),
            Some(b'2') => {
                entry(10);
                records.next(); // The path it was renamed or copied from.
            }
            Some(b'u') => entry(11),
            Some(b'?') => entries.push(GitEntry {
                status: "??".into(),
                path: record[2..].to_string(),
            }),
            _ => {}
        }
    }
    Event::GitStatus {
        path: path.into(),
        branch,
        entries,
        error: None,
        micros,
    }
}

/// Watches `path`: every folder under it that git doesn't ignore, each
/// without recursion, and what of git moves its changes ([`git_dirs`]) so
/// commits, staging and the branch below show. Folders made later are added
/// as they appear.
/// With `all`, the whole tree, recursively, for comparison. Changes go out
/// in batches gathered over 50 ms.
///
/// Folders are added together, through `paths_mut`: macOS's FSEvents stops
/// and starts its stream, with every path so far, for each `watch` call,
/// so thousands of folders added one at a time took seconds. The watch
/// lasts as long as the watcher returned, which only its caller keeps.
///
/// A folder that isn't there isn't watched. Once `path` is no longer a
/// folder, removed or moved away, `Event::Removed` says so, and `ended` is
/// called, for the caller to drop the watcher: it's watching nothing.
fn watch(
    path: &str,
    all: bool,
    tx: Sender<Event>,
    ended: impl FnOnce() + Send + 'static,
) -> notify::Result<Arc<Mutex<notify::RecommendedWatcher>>> {
    use notify::{RecursiveMode, Watcher};
    let started = Instant::now();
    let root = PathBuf::from(path);
    let missing = || notify::Error::path_not_found().add_path(root.clone());
    if !root.is_dir() {
        return Err(missing());
    }
    let (events_tx, events) = mpsc::channel::<notify::Result<notify::Event>>();
    let watcher = Arc::new(Mutex::new(notify::recommended_watcher(events_tx)?));
    let dirs = if all {
        watcher
            .lock()
            .unwrap()
            .watch(&root, RecursiveMode::Recursive)?;
        count_dirs(&root)
    } else {
        let dirs = unignored_dirs(&root, vec![root.clone()]);
        let git = git_dirs(&root);
        let mut w = watcher.lock().unwrap();
        let mut adding = w.paths_mut();
        // One that's gone meanwhile, or a branch folder not made yet, is
        // left out.
        for dir in &dirs {
            let _ = adding.add(dir, RecursiveMode::NonRecursive);
        }
        for (dir, mode) in git {
            let _ = adding.add(&dir, mode);
        }
        adding.commit()?;
        dirs.len()
    };
    // Removed while being walked, before its own watch was in place: no
    // event will say so.
    if !root.is_dir() {
        return Err(missing());
    }
    let _ = tx.send(Event::Watching {
        path: path.into(),
        dirs,
        micros: started.elapsed().as_micros() as u64,
    });

    // Not kept alive by its own thread: dropped, it stops sending, and the
    // thread ends.
    let adding = Arc::downgrade(&watcher);
    std::thread::spawn(move || {
        while let Ok(first) = events.recv() {
            let mut paths = Vec::new();
            let mut made = Vec::new();
            let mut take = |event: notify::Result<notify::Event>| {
                let Some(event) = event.ok().filter(|e| is_change(&e.kind)) else {
                    return;
                };
                {
                    let created = matches!(event.kind, notify::EventKind::Create(_));
                    for path in event.paths.into_iter().filter(|p| !git_lock(p)) {
                        if created && !all && path.is_dir() {
                            made.push(path.clone());
                        }
                        let path = path.to_string_lossy().into_owned();
                        if !paths.contains(&path) {
                            paths.push(path);
                        }
                    }
                }
            };
            take(first);
            let deadline = Instant::now() + Duration::from_millis(50);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match events.recv_timeout(left) {
                    Ok(event) => take(event),
                    Err(_) => break,
                }
            }
            if !made.is_empty() {
                let dirs = unignored_dirs(&root, made);
                let Some(watcher) = adding.upgrade() else {
                    break;
                };
                let mut w = watcher.lock().unwrap();
                let mut adding = w.paths_mut();
                for dir in &dirs {
                    let _ = adding.add(dir, RecursiveMode::NonRecursive);
                }
                let _ = adding.commit();
            }
            let gone = !root.is_dir();
            let root = root.to_string_lossy().into_owned();
            if !paths.is_empty()
                && tx
                    .send(Event::Changed {
                        root: root.clone(),
                        paths,
                    })
                    .is_err()
            {
                break;
            }
            // Its own folder removed, as with its worktree, or moved away:
            // what's there now, if anything is, isn't what was watched.
            if gone {
                ended();
                let _ = tx.send(Event::Removed { root });
                break;
            }
        }
    });
    Ok(watcher)
}

/// The folders under `start` (included) that git doesn't ignore, a level at
/// a time, so an ignored folder is never walked into. `.git` is left out.
fn unignored_dirs(root: &Path, start: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut level = ignored_filter(root, start);
    while !level.is_empty() {
        let mut next = Vec::new();
        for dir in &level {
            if let Ok(read) = std::fs::read_dir(dir) {
                for entry in read.flatten() {
                    if entry.file_type().is_ok_and(|t| t.is_dir()) && entry.file_name() != ".git" {
                        next.push(entry.path());
                    }
                }
            }
        }
        found.append(&mut level);
        level = ignored_filter(root, next);
    }
    found
}

/// `dirs` without those git ignores: one `git check-ignore` for them all.
/// Outside a repository nothing is ignored.
fn ignored_filter(root: &Path, dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    if dirs.is_empty() {
        return dirs;
    }
    let child = git_command()
        .arg("-C")
        .arg(root)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return dirs;
    };
    let mut input = Vec::new();
    for dir in &dirs {
        input.extend_from_slice(dir.as_os_str().as_encoded_bytes());
        input.push(b'/');
        input.push(0);
    }
    let mut stdin = child.stdin.take().unwrap();
    let writing = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output();
    let _ = writing.join();
    let Ok(output) = output else {
        return dirs;
    };
    // Exit 1: none ignored; 128: not a repository.
    if output.status.code() != Some(0) {
        return dirs;
    }
    let ignored: std::collections::HashSet<&[u8]> = output
        .stdout
        .split(|b| *b == 0)
        .map(|p| p.strip_suffix(b"/").unwrap_or(p))
        .collect();
    dirs.into_iter()
        .filter(|d| !ignored.contains(d.as_os_str().as_encoded_bytes()))
        .collect()
}

/// What of git to watch for a checkout or worktree at `root`: its own git
/// directory (`HEAD`, the index); and the repository's, shared by every
/// worktree, for `packed-refs` and the branches, its own and the remote's,
/// which another worktree's commits or a fetch move. In a stack the branch
/// below is often another worktree's, and Branch mode compares with it.
fn git_dirs(root: &Path) -> Vec<(PathBuf, notify::RecursiveMode)> {
    use notify::RecursiveMode::{NonRecursive, Recursive};
    let output = git_command()
        .arg("-C")
        .arg(root)
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ])
        .stderr(Stdio::null())
        .output();
    let Some(output) = output.ok().filter(|o| o.status.success()) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines().map(PathBuf::from);
    let (Some(own), Some(common)) = (lines.next(), lines.next()) else {
        return Vec::new();
    };
    let mut dirs = vec![(own.clone(), NonRecursive)];
    if common != own {
        dirs.push((common.clone(), NonRecursive));
    }
    // For the remote's folder below, not there until the first push or fetch.
    dirs.push((common.join("refs"), NonRecursive));
    dirs.push((common.join("refs/heads"), Recursive));
    dirs.push((common.join("refs/remotes"), Recursive));
    dirs
}

fn count_dirs(root: &Path) -> usize {
    let mut count = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        count += 1;
        if let Ok(read) = std::fs::read_dir(&dir) {
            for entry in read.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(entry.path());
                }
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The temporary folder as git and the kernel name it: on macOS it's
    /// under a symlink, `/var` to `/private/var`.
    fn temp_dir() -> PathBuf {
        std::fs::canonicalize(std::env::temp_dir()).unwrap()
    }

    /// `/tmp`, as the kernel names a process's folder there: `/private/tmp`
    /// on macOS.
    fn tmp() -> String {
        std::fs::canonicalize("/tmp")
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn a_terminals_folder_is_its_programs() {
        let pty = native_pty_system().openpty(size(80, 24)).unwrap();
        let mut command = CommandBuilder::new("sh");
        command.args(["-c", "cd /tmp && exec sleep 5"]);
        let mut child = pty.slave.spawn_command(command).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut cwd = None;
        while Instant::now() < deadline && cwd != Some(tmp()) {
            std::thread::sleep(Duration::from_millis(20));
            cwd = foreground_cwd(&*pty.master);
        }
        let _ = child.kill();
        assert_eq!(cwd, Some(tmp()));
    }

    /// The folder `prompt_cwd` gives for a terminal running `script`, once
    /// the process in front is at `/tmp` and is the shell itself or, when
    /// `shell_in_front` is false, a program it started in a group of its own.
    /// Waiting for that, not for an answer, keeps it from reading the shell
    /// in front between its `cd` and starting the program.
    fn prompt_cwd_of(script: &str, shell_in_front: bool) -> Option<String> {
        let pty = native_pty_system().openpty(size(80, 24)).unwrap();
        let mut command = CommandBuilder::new("sh");
        command.args(["-c", script]);
        let mut child = pty.slave.spawn_command(command).unwrap();
        let pid = child.process_id();
        let deadline = Instant::now() + Duration::from_secs(5);
        let ready = || {
            let leader = pty.master.process_group_leader();
            let shell = leader.is_some_and(|l| Some(l as u32) == pid);
            shell == shell_in_front && foreground_cwd(&*pty.master) == Some(tmp())
        };
        let mut in_front = ready();
        while !in_front && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            in_front = ready();
        }
        let cwd = prompt_cwd(&*pty.master, pid);
        let _ = child.kill();
        assert!(
            in_front,
            "{script:?} never had what it runs in front at /tmp"
        );
        cwd
    }

    #[test]
    fn a_shell_is_at_its_prompt_while_it_is_in_front() {
        // The shell itself in front, as at its prompt.
        assert_eq!(prompt_cwd_of("cd /tmp && exec sleep 5", true), Some(tmp()));
        // A program it started in front, in a group of its own, as a shell
        // with job control runs one.
        assert_eq!(prompt_cwd_of("cd /tmp; set -m; sleep 5", false), None);
    }

    #[test]
    fn a_terminal_starts_in_the_first_folder_there_is() {
        let gone = "/nonexistent-ridged-folder".to_string();
        assert_eq!(start_folder(&[gone.clone(), "/tmp".into()]), "/tmp");
        assert_eq!(start_folder(&["/tmp".into(), "/usr".into()]), "/tmp");
        assert_eq!(start_folder(&[gone]), "/");
    }

    #[test]
    fn worktree_folders_are_one_name() {
        assert_eq!(worktree_folder("feat/cart-total"), "feat-cart-total");
    }

    #[test]
    fn worktrees_are_removed_with_their_changes() {
        let dir = temp_dir().join(format!("ridged-remove-{}", std::process::id()));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let repo_path = repo.to_str().unwrap();
        let identity = [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ];
        git(repo_path, &["init", "-q", "-b", "main"]).unwrap();
        let mut commit = identity.to_vec();
        commit.extend(["commit", "-q", "--allow-empty", "-m", "first"]);
        git(repo_path, &commit).unwrap();
        let folder = worktree_add(repo_path, "feat/x", "main").unwrap();
        std::fs::write(Path::new(&folder).join("new.txt"), "uncommitted").unwrap();
        assert_eq!(
            git(&folder, &["status", "--porcelain"])
                .unwrap()
                .lines()
                .count(),
            1
        );
        worktree_remove(&folder).unwrap();
        assert!(!Path::new(&folder).exists());
        // The branch stays.
        assert!(git(repo_path, &["rev-parse", "--verify", "feat/x"]).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn worktrees_are_added_beside_the_repository() {
        let root = temp_dir().join(format!("ridged-test-{}", std::process::id()));
        let repo = root.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        let repo = repo.to_str().unwrap();
        let run = |args: &[&str]| git(repo, args).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "start",
        ]);
        let place = probe(repo).unwrap();
        assert!(place.git && !place.devcontainer);
        assert!(probe(&format!("{repo}/missing")).is_err());
        let folder = worktree_add(repo, "feat/cart", "main").unwrap();
        assert_eq!(folder, format!("{repo}.worktrees/feat-cart"));
        assert_eq!(
            git(&folder, &["symbolic-ref", "--short", "HEAD"]).unwrap(),
            "feat/cart"
        );
        assert!(
            git(repo, &["worktree", "list", "--porcelain"])
                .unwrap()
                .contains("locked")
        );
        match branches(repo) {
            Event::Branches {
                current, branches, ..
            } => {
                assert_eq!(current.as_deref(), Some("main"));
                assert_eq!(branches.len(), 2);
            }
            _ => unreachable!(),
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_worktree_hears_the_branch_below_move() {
        let root = temp_dir().join(format!("ridged-below-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        let repo = repo.to_str().unwrap();
        let commit = |at: &str| {
            git(
                at,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.com",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "x",
                ],
            )
            .unwrap()
        };
        git(repo, &["init", "-q", "-b", "main"]).unwrap();
        commit(repo);
        git(repo, &["checkout", "-q", "-b", "feat/below"]).unwrap();
        let above = worktree_add(repo, "feat/above", "feat/below").unwrap();

        let (tx, rx) = mpsc::channel();
        let _watcher = watch(&above, false, tx, || {}).unwrap();
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Watching { .. })
        ));
        // The branch below moves in the other checkout, nothing in this one.
        commit(repo);
        let heard =
            std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(2)).ok()).any(|event| {
                match event {
                    Event::Changed { paths, .. } => {
                        paths.iter().any(|p| p.ends_with("refs/heads/feat/below"))
                    }
                    _ => false,
                }
            });
        assert!(heard, "no change heard for refs/heads/feat/below");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn looking_at_a_folder_changes_nothing_in_it() {
        let repo = temp_dir().join(format!("ridged-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(&repo).unwrap();
        let path = repo.to_str().unwrap();
        git(path, &["init", "-q", "-b", "main"]).unwrap();
        std::fs::write(repo.join("cart.txt"), "cart\n").unwrap();
        git(path, &["add", "cart.txt"]).unwrap();
        let commit = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        git(path, &[&commit[..], &["commit", "-q", "-m", "x"]].concat()).unwrap();
        // A newer time and the same text: a status refreshes the index for
        // it, under index.lock, unless told not to.
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        let file = std::fs::File::options()
            .write(true)
            .open(repo.join("cart.txt"))
            .unwrap();
        file.set_modified(later).unwrap();

        let (tx, rx) = mpsc::channel();
        let _watcher = watch(path, false, tx, || {}).unwrap();
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(5)),
            Ok(Event::Watching { .. })
        ));
        // FSEvents can deliver the setup's own changes after the watch has
        // begun: they're let pass until a second goes by with none. The
        // file's time stays ahead of now, so each read would bump its access
        // time, and that mustn't be heard either.
        while rx.recv_timeout(Duration::from_secs(1)).is_ok() {}
        git_status(path);
        let heard: Vec<_> = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(1)).ok())
            .filter_map(|event| match event {
                Event::Changed { paths, .. } => Some(paths),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(heard, Vec::<String>::new(), "a status changed the folder");
        std::fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn git_lock_files_are_noise_but_a_working_lock_file_is_not() {
        let noise = |p: &str| git_lock(Path::new(p));
        assert!(noise("/r/.git/index.lock"));
        assert!(noise("/r/.git/refs/heads/feat/a.lock"));
        assert!(noise("/r/.git/worktrees/a/index.lock"));
        assert!(!noise("/r/.git/index"));
        assert!(!noise("/r/Cargo.lock"));
        assert!(!noise("/r/crates/app/yarn.lock"));
    }

    #[test]
    fn a_new_stack_starts_from_the_branch_unless_it_is_the_trunk() {
        let args = |branch| start_args("main", branch, "top").join(" ");
        assert_eq!(
            args("feat/scroll"),
            "stack init --base main feat/scroll top"
        );
        assert_eq!(args("main"), "stack init --base main top");
    }

    #[test]
    fn a_stack_is_pulled_by_its_branch_unless_gh_stack_would_move_off_it() {
        let file = r#"{"schemaVersion":1,"stacks":[
            {"trunk":{"branch":"develop","head":"x"},"branches":[{"branch":"feat/a"}]}]}"#;
        let args = |file, branch| pull_args(file, branch).map(|a| a.join(" "));
        assert_eq!(
            args(None, "pr-x").as_deref(),
            Ok("stack checkout pr-x"),
            "no file yet"
        );
        assert_eq!(
            args(Some(file), "fix/b").as_deref(),
            Ok("stack checkout fix/b")
        );
        // Tracked already: as a branch it has its stack; as a trunk, gh stack
        // would check out the stack's bottom branch.
        assert!(args(Some(file), "feat/a").unwrap_err().contains("already"));
        assert!(args(Some(file), "develop").unwrap_err().contains("already"));
        // A number is a stack's or a pull request's to gh stack.
        assert!(args(None, "123").unwrap_err().contains("as a number"));
        assert!(args(Some("not json"), "fix/b").is_ok());
    }

    #[test]
    fn a_stack_on_github_is_found_by_its_branch_while_any_is_unmerged() {
        let stack = |merged: &str| {
            format!(
                r#"[{{"number":4,"open":true,"base":{{"ref":"main"}},"pull_requests":[
                {{"number":1,"merged_at":{merged},"head":{{"ref":"api"}}}},
                {{"number":3,"merged_at":null,"head":{{"ref":"ui"}}}}]}}]"#
            )
        };
        assert_eq!(
            parse_remote_stack(&stack("null"), "ui"),
            Ok(Some(vec!["api".into(), "ui".into()]))
        );
        assert_eq!(
            parse_remote_stack(&stack(r#""2026-12-21T01:29:13Z""#), "api"),
            Ok(Some(vec!["api".into(), "ui".into()]))
        );
        assert_eq!(parse_remote_stack(&stack("null"), "other"), Ok(None));
        assert_eq!(parse_remote_stack("[]", "ui"), Ok(None), "in no stack");
        let merged = r#"[{"pull_requests":[{"merged_at":"t","head":{"ref":"ui"}}]}]"#;
        assert_eq!(parse_remote_stack(merged, "ui"), Ok(None), "all merged");
        assert!(parse_remote_stack("{}", "ui").is_err());
    }

    #[test]
    fn a_branch_knows_its_place_in_its_stack() {
        let root = temp_dir().join(format!("ridged-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        let repo = repo.to_str().unwrap();
        let run = |args: &[&str]| git(repo, args).unwrap();
        let commit = |message: &str| {
            run(&[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                message,
            ])
        };
        run(&["init", "-q", "-b", "main"]);
        commit("start");
        for b in ["feat/a", "feat/b", "feat/c"] {
            run(&["checkout", "-q", "-b", b]);
            commit(b);
        }
        // As gh stack writes it, with a second stack beside.
        let file = r#"{"schemaVersion":1,"repository":"","stacks":[
            {"trunk":{"branch":"main","head":"x"},"branches":[{"branch":"other","base":"x"}]},
            {"trunk":{"branch":"main","head":"x"},"branches":[
                {"branch":"feat/a","base":"x"},{"branch":"feat/b","base":"x"},
                {"branch":"feat/c","base":"x"}]}]}"#;
        std::fs::write(format!("{repo}/.git/gh-stack"), file).unwrap();

        run(&["checkout", "-q", "feat/b"]);
        let found = stack(repo).unwrap();
        // "other" has no branch here, so isn't in its own stack's list.
        assert_eq!(found.branches, ["feat/a", "feat/b", "feat/c"]);
        assert_eq!((found.at, found.below()), (1, "feat/a"));
        assert!(!found.needs_rebase && !found.at_top());

        // The branch below moves on: feat/b needs rebasing on it.
        run(&["checkout", "-q", "feat/a"]);
        commit("more on a");
        run(&["checkout", "-q", "feat/b"]);
        assert!(stack(repo).unwrap().needs_rebase);
        // Its bottom branch goes into the trunk.
        run(&["checkout", "-q", "feat/a"]);
        assert_eq!(stack(repo).unwrap().below(), "main");
        // A branch in no stack, and the trunk, have none.
        run(&["checkout", "-q", "main"]);
        assert_eq!(stack(repo), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_branch_in_line_with_the_run_is_its_work() {
        let root = temp_dir().join(format!("ridged-in-line-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        let repo = repo.to_str().unwrap();
        let run = |args: &[&str]| git(repo, args).unwrap();
        let commit = |message: &str| {
            run(&[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                message,
            ])
        };
        run(&["init", "-q", "-b", "main"]);
        commit("root");
        // A stack made with plain git: feat/a, then feat/b on it, then
        // feat/c on that.
        for branch in ["feat/a", "feat/b", "feat/c"] {
            run(&["checkout", "-q", "-b", branch]);
            commit(branch);
        }
        // An unrelated fix from the trunk, and a branch just made from it.
        run(&["checkout", "-q", "-b", "fix/x", "main"]);
        commit("fix");
        run(&["branch", "fresh", "main"]);
        // The run on the middle of the stack.
        run(&["checkout", "-q", "feat/b"]);
        assert!(in_line(repo, "feat/a"), "below");
        assert!(in_line(repo, "feat/c"), "above");
        assert!(!in_line(repo, "fix/x"), "beside");
        assert!(!in_line(repo, "fresh"), "no commits of its own");
        assert!(!in_line(repo, "main"), "the trunk");
        assert!(!in_line(repo, "gone"), "no such branch");
        // A run on the trunk has no line of its own.
        run(&["checkout", "-q", "main"]);
        assert!(!in_line(repo, "feat/a"));
        // The branch below rewritten, feat/b not rebased on it yet: out of
        // line, though its stack still holds it.
        run(&["checkout", "-q", "feat/a"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "--amend",
            "--allow-empty",
            "-m",
            "feat/a again",
        ]);
        run(&["checkout", "-q", "feat/b"]);
        assert!(!in_line(repo, "feat/a"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_agent_moving_worktree_is_heard() {
        let input = r#"{"session_id":"a","hook_event_name":"CwdChanged",
            "old_cwd":"/srv/shop","new_cwd":"/srv/shop.worktrees/feat-b"}"#;
        assert_eq!(
            new_cwd(input).as_deref(),
            Some("/srv/shop.worktrees/feat-b")
        );
        assert_eq!(new_cwd(r#"{"new_cwd":""}"#), None);

        let root = temp_dir().join(format!("ridged-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("shop");
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        let repo = repo.to_str().unwrap();
        git(repo, &["init", "-q", "-b", "main"]).unwrap();
        git(
            repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "x",
            ],
        )
        .unwrap();
        let other = worktree_add(repo, "feat/b", "main").unwrap();
        std::fs::create_dir_all(format!("{other}/src")).unwrap();
        let other = std::fs::canonicalize(&other).unwrap();
        let other = other.to_str().unwrap();
        // Into a folder of another worktree: that worktree's top, with
        // its branch.
        assert_eq!(
            moved_worktree(repo, &format!("{other}/src")),
            Some((other.into(), Some("feat/b".into())))
        );
        // A detached HEAD there: no branch.
        git(other, &["checkout", "-q", "--detach"]).unwrap();
        assert_eq!(moved_worktree(repo, other), Some((other.into(), None)));
        git(other, &["checkout", "-q", "feat/b"]).unwrap();
        // Outside git, or another repository: no move.
        assert_eq!(moved_worktree(repo, elsewhere.to_str().unwrap()), None);
        // A shell started in the checkout, now in the other worktree, with
        // the run in the checkout.
        let repo_top = std::fs::canonicalize(repo).unwrap();
        let repo_top = repo_top.to_str().unwrap();
        assert_eq!(
            shell_worktrees(repo, repo, &format!("{other}/src")),
            Some(proto::ShellWorktrees {
                run: repo_top.into(),
                started: Some(repo_top.into()),
                now: other.into(),
                removed: false,
            })
        );
        // A shell outside the run's repository: nothing to say.
        assert_eq!(
            shell_worktrees(repo, repo, elsewhere.to_str().unwrap()),
            None
        );
        // A shell at its prompt in the other worktree, which is removed
        // under it: its folder as it was, as `/proc` names it.
        let pty = native_pty_system().openpty(size(80, 24)).unwrap();
        let mut command = CommandBuilder::new("sh");
        command.args(["-c", &format!("cd '{other}' && exec sleep 5")]);
        let mut child = pty.slave.spawn_command(command).unwrap();
        let pid = child.process_id();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && prompt_cwd(&*pty.master, pid).as_deref() != Some(other) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_dir_all(other).unwrap();
        let cwd = prompt_cwd(&*pty.master, pid).unwrap();
        let _ = child.kill();
        assert_eq!(
            shell_worktrees(repo, other, &cwd),
            Some(proto::ShellWorktrees {
                run: repo_top.into(),
                started: Some(other.into()),
                now: other.into(),
                removed: true,
            })
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn git_config_goes_in_as_environment() {
        let env = git_config_env(&[("a.b", "1"), ("c.d", "x y")]);
        let get = |name: &str| env.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        assert_eq!(get("GIT_CONFIG_COUNT"), Some("2"));
        assert_eq!(get("GIT_CONFIG_KEY_1"), Some("c.d"));
        assert_eq!(get("GIT_CONFIG_VALUE_1"), Some("x y"));
    }

    #[test]
    fn tools_that_wait_need_you() {
        let ask = r#"{"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}"#;
        assert_eq!(tool_state(ask), AgentState::NeedsYou);
        let bash = r#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#;
        assert_eq!(tool_state(bash), AgentState::Working);
        let copilot_ask = r#"{"toolName": "ask_user", "toolArgs": "{}"}"#;
        assert_eq!(tool_state(copilot_ask), AgentState::NeedsYou);
        let copilot_shell = r#"{"toolName":"bash","toolArgs":"{}"}"#;
        assert_eq!(tool_state(copilot_shell), AgentState::Working);
    }

    /// The ways out of a question, with the word the app's hooks give each
    /// of Claude Code's events and that event's input, cut down. Declined
    /// so the agent carries on, a batch's end is all that's reported: its
    /// input names the question's tool, which as `tool` would need you.
    #[test]
    fn a_question_answered_or_declined_no_longer_needs_you() {
        let state = |word: &str, input: &str| {
            let request = hook_request(word, input, "s".into(), 42);
            let Some(Request::AgentState { state, .. }) = request else {
                panic!("{request:?}")
            };
            state
        };
        let ask = r#"{"session_id":"c","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{"questions":[]}}"#;
        assert_eq!(state("tool", ask), Some(AgentState::NeedsYou));
        let prompt = r#"{"session_id":"c","hook_event_name":"PermissionRequest","tool_name":"AskUserQuestion"}"#;
        assert_eq!(state("needs-you", prompt), Some(AgentState::NeedsYou));
        // Answered: the tool ran.
        let answered = r#"{"session_id":"c","hook_event_name":"PostToolUse","tool_name":"AskUserQuestion","tool_response":{"answers":{}}}"#;
        assert_eq!(state("working", answered), Some(AgentState::Working));
        // Declined with Esc: the turn ends.
        let stopped = r#"{"session_id":"c","hook_event_name":"Interrupt","source":"user","reason":"permission_denied","via":"terminal"}"#;
        assert_eq!(state("done", stopped), Some(AgentState::Done));
        // Declined with "Chat about this": the agent carries on.
        let batch = r#"{"session_id":"c","hook_event_name":"PostToolBatch","tool_calls":[{"tool_name":"AskUserQuestion","tool_input":{"questions":[]},"tool_response":"The user wants to clarify these questions."}]}"#;
        assert_eq!(state("working", batch), Some(AgentState::Working));
        assert_eq!(tool_state(batch), AgentState::NeedsYou);
    }

    #[test]
    fn agents_are_found_by_their_paths() {
        let out = "Welcome!\n/usr/bin/claude\n/home/u/.local/share/mise/shims/copilot\n";
        assert_eq!(found_agents(out), ["claude", "copilot"]);
        assert_eq!(
            found_agents("/usr/bin/claude-desktop\n"),
            Vec::<String>::new()
        );
        assert_eq!(found_agents("claude not found\n"), Vec::<String>::new());
    }

    #[test]
    fn copilot_notifications_that_wait_need_you() {
        let prompt = r#"{"notification_type": "permission_prompt"}"#;
        assert_eq!(notification_state(prompt), Some(AgentState::NeedsYou));
        let question = r#"{"notification_type":"elicitation_dialog"}"#;
        assert_eq!(notification_state(question), Some(AgentState::NeedsYou));
        let shell = r#"{"notification_type":"shell_completed"}"#;
        assert_eq!(notification_state(shell), None);
    }

    #[test]
    fn copilot_hooks_name_their_conversation_in_camel_case() {
        let start = r#"{"sessionId": "9b1c-77", "cwd": "/w", "source": "new"}"#;
        assert_eq!(conversation(start).as_deref(), Some("9b1c-77"));
    }

    #[test]
    fn pull_requests_count_their_checks() {
        let json = r#"{"number":12,"title":"Add it","url":"https://github.com/o/r/pull/12",
            "state":"OPEN","isDraft":false,"reviewDecision":"APPROVED","baseRefName":"main",
            "statusCheckRollup":[
              {"__typename":"CheckRun","name":"a","status":"COMPLETED","conclusion":"SUCCESS"},
              {"__typename":"CheckRun","name":"b","status":"COMPLETED","conclusion":"FAILURE"},
              {"__typename":"CheckRun","name":"c","status":"IN_PROGRESS","conclusion":""},
              {"__typename":"StatusContext","context":"d","state":"SUCCESS"},
              {"__typename":"StatusContext","context":"e","state":"PENDING"}]}"#;
        let pr = parse_pull_request(json).unwrap();
        assert_eq!(pr.number, 12);
        assert_eq!(pr.review.as_deref(), Some("APPROVED"));
        assert_eq!(pr.checks, (2, 1, 2));
        assert_eq!(pr.failed.as_deref(), Some("b"));
        assert_eq!(pr.base, "main");
        let rerun = r#"{"number":242,"title":"","url":"","state":"OPEN","isDraft":false,
            "reviewDecision":"","baseRefName":"main",
            "statusCheckRollup":[
              {"__typename":"CheckRun","workflowName":"Pull request","name":"title",
               "status":"COMPLETED","conclusion":"FAILURE","startedAt":"2026-12-19T22:57:50Z"},
              {"__typename":"CheckRun","workflowName":"CI","name":"check",
               "status":"COMPLETED","conclusion":"SUCCESS","startedAt":"2026-12-19T22:57:51Z"},
              {"__typename":"CheckRun","workflowName":"Pull request","name":"title",
               "status":"COMPLETED","conclusion":"SUCCESS","startedAt":"2026-12-19T22:58:00Z"},
              {"__typename":"CheckRun","workflowName":"CI","name":"title",
               "status":"COMPLETED","conclusion":"FAILURE","startedAt":"2026-12-19T22:57:40Z"}]}"#;
        assert_eq!(parse_pull_request(rerun).unwrap().checks, (2, 1, 0));
        let cancelled = r#"{"number":21,"state":"OPEN","statusCheckRollup":[
              {"__typename":"CheckRun","workflowName":"CI","name":"check",
               "status":"COMPLETED","conclusion":"SUCCESS"},
              {"__typename":"CheckRun","workflowName":"Deploy","name":"preview",
               "status":"COMPLETED","conclusion":"CANCELLED"}]}"#;
        let pr = parse_pull_request(cancelled).unwrap();
        assert_eq!((pr.checks, pr.cancelled, pr.failed), ((1, 0, 0), 1, None));
        let none = r#"{"number":3,"title":"","url":"","state":"OPEN","isDraft":true,
            "reviewDecision":"","statusCheckRollup":[],"baseRefName":"feat/a"}"#;
        let pr = parse_pull_request(none).unwrap();
        assert_eq!((pr.review, pr.checks, pr.draft), (None, (0, 0, 0), true));
    }

    #[test]
    fn pull_requests_say_whether_auto_merge_is_on() {
        let off = r#"{"number":5,"state":"OPEN","autoMergeRequest":null}"#;
        assert_eq!(parse_pull_request(off).unwrap().auto_merge, None);
        let unasked = r#"{"number":5,"state":"OPEN"}"#;
        assert_eq!(parse_pull_request(unasked).unwrap().auto_merge, None);
        let on = r#"{"number":73,"state":"OPEN","autoMergeRequest":{
            "authorEmail":null,"commitBody":"","commitHeadline":"fix(app): it (#73)",
            "enabledAt":"2026-12-23T23:00:51Z","enabledBy":{"login":"someone"},
            "mergeMethod":"REBASE"}}"#;
        let pr = parse_pull_request(on).unwrap();
        assert_eq!(pr.auto_merge, Some(proto::MergeMethod::Rebase));
    }

    fn repo(squash: bool, rebase: bool, merge: bool) -> [(proto::MergeMethod, bool); 3] {
        [
            (proto::MergeMethod::Squash, squash),
            (proto::MergeMethod::Rebase, rebase),
            (proto::MergeMethod::Merge, merge),
        ]
    }

    fn rules(json: &str) -> Vec<serde_json::Value> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_method_is_squash_then_rebase_then_a_merge_commit() {
        use proto::MergeMethod::*;
        assert_eq!(choose_method(repo(true, true, true), &[]), Some(Squash));
        assert_eq!(choose_method(repo(false, true, true), &[]), Some(Rebase));
        assert_eq!(choose_method(repo(false, false, true), &[]), Some(Merge));
        assert_eq!(choose_method(repo(false, false, false), &[]), None);
    }

    #[test]
    fn the_method_is_one_every_rule_on_the_base_allows() {
        use proto::MergeMethod::*;
        let rebase_only = rules(
            r#"[{"type":"deletion"},
                {"type":"pull_request","parameters":{"allowed_merge_methods":["rebase"]}}]"#,
        );
        assert_eq!(
            choose_method(repo(true, true, true), &rebase_only),
            Some(Rebase)
        );
        assert_eq!(choose_method(repo(true, false, true), &rebase_only), None);
        let two = rules(
            r#"[{"type":"pull_request","parameters":{"allowed_merge_methods":["merge","rebase"]}},
                {"type":"pull_request","parameters":{"allowed_merge_methods":["merge"]}}]"#,
        );
        assert_eq!(choose_method(repo(true, true, true), &two), Some(Merge));
        let linear = rules(r#"[{"type":"required_linear_history"}]"#);
        assert_eq!(choose_method(repo(false, false, true), &linear), None);
        assert_eq!(
            choose_method(repo(false, true, true), &linear),
            Some(Rebase)
        );
        let unnamed = rules(r#"[{"type":"pull_request","parameters":{}}]"#);
        assert_eq!(
            choose_method(repo(true, true, true), &unnamed),
            Some(Squash)
        );
    }

    #[test]
    fn merge_options_come_from_the_settings_access_and_rules() {
        let repo = r#"{"data":{"repository":{"autoMergeAllowed":true,
            "squashMergeAllowed":false,"rebaseMergeAllowed":true,"mergeCommitAllowed":true,
            "viewerPermission":"WRITE",
            "pullRequest":{"baseRefName":"master","isMergeQueueEnabled":false}}}}"#;
        let rules = r#"[{"type":"required_linear_history","ruleset_id":1},
            {"type":"pull_request","parameters":{"allowed_merge_methods":["squash","rebase"]}}]"#;
        let options = parse_merge_options(repo, rules).unwrap();
        assert_eq!(
            options,
            proto::MergeOptions {
                allowed: true,
                can_merge: true,
                method: Some(proto::MergeMethod::Rebase),
                merge_queue: false,
            }
        );
        let read_only = r#"{"data":{"repository":{"autoMergeAllowed":false,
            "squashMergeAllowed":true,"viewerPermission":"READ",
            "pullRequest":{"baseRefName":"main","isMergeQueueEnabled":true}}}}"#;
        let options = parse_merge_options(read_only, "[]").unwrap();
        assert!(!options.allowed && !options.can_merge && options.merge_queue);
        assert_eq!(options.method, Some(proto::MergeMethod::Squash));
    }

    #[test]
    fn a_pull_request_that_can_merge_as_it_is_is_ready_rather_than_merged() {
        assert_eq!(mergeable_now("CLEAN"), Some(false));
        assert_eq!(mergeable_now("HAS_HOOKS"), Some(false));
        assert_eq!(mergeable_now("UNSTABLE"), Some(true));
        for waits in ["BLOCKED", "BEHIND", "DIRTY", "DRAFT", "UNKNOWN", ""] {
            assert_eq!(mergeable_now(waits), None);
        }
        let clean = "Pull request Pull request is in clean status";
        assert_eq!(refused_as_mergeable(clean), Some("CLEAN"));
        let unstable = "Pull request is in unstable status";
        assert_eq!(refused_as_mergeable(unstable), Some("UNSTABLE"));
        let other = "Pull request Auto merge is not allowed for this repository";
        assert_eq!(refused_as_mergeable(other), None);
    }

    #[test]
    fn gh_errors_are_said_in_a_few_words() {
        assert_eq!(
            short_gh_error(
                "GraphQL: Pull request Auto merge is not allowed for this repository \
                 (enablePullRequestAutoMerge)\n"
            ),
            "Pull request Auto merge is not allowed for this repository"
        );
        assert_eq!(
            short_gh_error(
                "X Pull request o/r#3 is not mergeable: the base branch policy prohibits \
                 the merge.\nTo have the pull request merged after all the requirements \
                 have been met, add the `--auto` flag.\n"
            ),
            "Pull request o/r#3 is not mergeable: the base branch policy prohibits the merge"
        );
        assert_eq!(
            short_gh_error("\nHTTP 403: Must have admin rights (https://docs.github.com)"),
            "HTTP 403: Must have admin rights"
        );
        assert_eq!(short_gh_error(""), "gh failed");
    }

    #[test]
    fn hooks_name_their_conversation() {
        let input = r#"{"session_id": "3f2a-9c", "hook_event_name": "Stop"}"#;
        assert_eq!(conversation(input).as_deref(), Some("3f2a-9c"));
        assert_eq!(
            conversation(r#"{"session_id":"a b"}"#).as_deref(),
            Some("ab")
        );
        assert_eq!(conversation(r#"{"session_id":"$(x)"}"#), None);
        assert_eq!(conversation("{}"), None);
    }

    #[test]
    fn worktrees_list_the_checkout_first_and_skip_those_gone() {
        let text = "worktree /r\nHEAD 1\nbranch refs/heads/main\n\n\
                    worktree /r.worktrees/a\nHEAD 2\nbranch refs/heads/feat/a\nlocked\n\n\
                    worktree /r.worktrees/b\nHEAD 3\ndetached\n\n\
                    worktree /r.worktrees/c\nHEAD 4\nbranch refs/heads/c\nprunable gitdir file points to non-existent location\n";
        let list = parse_worktrees(text);
        let w = |path: &str, branch: Option<&str>, main| proto::Worktree {
            path: path.into(),
            branch: branch.map(String::from),
            main,
        };
        assert_eq!(
            list,
            [
                w("/r", Some("main"), true),
                w("/r.worktrees/a", Some("feat/a"), false),
                w("/r.worktrees/b", None, false),
            ]
        );
        // A bare repository's own entry isn't a checkout.
        assert_eq!(parse_worktrees("worktree /r.git\nbare\n"), []);
    }

    #[test]
    fn a_remote_branch_is_named_locally_past_its_remote() {
        let remotes = || ["origin", "up/stream"].into_iter();
        assert_eq!(local_name("origin/fix/a", remotes()), Some("fix/a"));
        assert_eq!(local_name("up/stream/b", remotes()), Some("b"));
        assert_eq!(local_name("other/b", remotes()), None);
        assert_eq!(local_name("origin/", remotes()), None);
    }

    /// A repository of its own in the temporary folder, with `main` and a
    /// first commit, removed when dropped.
    pub struct Repo(pub std::path::PathBuf);

    impl Repo {
        pub fn new(name: &str) -> Self {
            let repo = Self::folder(name);
            repo.git(&["init", "-q", "-b", "main"]);
            repo.commit("first");
            repo
        }

        /// One with no checkout and no commits, to push to.
        pub fn bare(name: &str) -> Self {
            let repo = Self::folder(name);
            repo.git(&["init", "-q", "--bare", "-b", "main"]);
            repo
        }

        fn folder(name: &str) -> Self {
            let dir = temp_dir().join(format!(
                "ridged-test-{name}-{}-{:?}",
                std::process::id(),
                Instant::now()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        pub fn path(&self) -> &str {
            self.0.to_str().unwrap()
        }

        pub fn git(&self, args: &[&str]) -> String {
            let mut all = vec![
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ];
            all.extend(args);
            git(self.path(), &all).unwrap()
        }

        pub fn commit(&self, message: &str) {
            self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
            let worktrees = format!("{}.worktrees", self.path());
            let _ = std::fs::remove_dir_all(worktrees);
        }
    }

    #[test]
    fn only_a_merged_branch_is_deleted_unless_forced() {
        let repo = Repo::new("branches");
        repo.git(&["switch", "-q", "-c", "done"]);
        repo.commit("done's work");
        repo.git(&["switch", "-q", "main"]);
        repo.git(&["merge", "-q", "--ff-only", "done"]);
        repo.git(&["switch", "-q", "-c", "open"]);
        repo.commit("open's work");
        repo.commit("more of it");
        repo.git(&["switch", "-q", "main"]);

        let done = branch_state(repo.path(), "done").unwrap();
        assert_eq!(done.merge, proto::Merge::Into("main".into()));
        let open = branch_state(repo.path(), "open").unwrap();
        assert_eq!(open.merge, proto::Merge::Ahead(2));
        assert!(branch_state(repo.path(), "nope").is_err());

        let tip = repo.git(&["rev-parse", "done"]);
        assert_eq!(branch_delete(repo.path(), "done", false), Ok(Some(tip)));
        let refused = branch_delete(repo.path(), "open", false).unwrap_err();
        assert!(
            refused.contains("isn't merged: 2 of its commits"),
            "{refused}"
        );
        assert!(branch_delete(repo.path(), "open", true).is_ok());
        assert_eq!(repo.git(&["branch", "--format=%(refname:short)"]), "main");
    }

    #[test]
    fn a_branch_nothing_was_committed_to_has_no_commits_not_a_merge() {
        let repo = Repo::new("fresh");
        let merge = |branch: &str| branch_state(repo.path(), branch).unwrap().merge;
        // Made as start_run makes one, and as git branch does.
        worktree_add(repo.path(), "run", "main").unwrap();
        repo.git(&["branch", "made"]);
        // Committed to, then merged.
        repo.git(&["switch", "-q", "-c", "landed"]);
        repo.commit("landed's work");
        repo.git(&["switch", "-q", "main"]);
        repo.git(&["merge", "-q", "--ff-only", "landed"]);
        // Committed to, and not merged.
        repo.git(&["switch", "-q", "-c", "open"]);
        repo.commit("open's work");
        repo.git(&["switch", "-q", "main"]);
        assert_eq!(merge("run"), proto::Merge::NoCommits);
        assert_eq!(merge("made"), proto::Merge::NoCommits);
        assert_eq!(merge("landed"), proto::Merge::Into("main".into()));
        assert_eq!(merge("open"), proto::Merge::Ahead(1));
        // Deleting one loses nothing, so it needs no force.
        assert!(branch_delete(repo.path(), "made", false).is_ok());

        // Moved since it was made, by a fast-forward or a commit reset away,
        // it isn't one nothing was committed to.
        repo.git(&["branch", "moved"]);
        repo.git(&["branch", "reset"]);
        repo.commit("more on main");
        repo.git(&["branch", "-f", "moved", "main"]);
        repo.git(&["switch", "-q", "reset"]);
        repo.commit("undone");
        repo.git(&["reset", "-q", "--hard", "HEAD~"]);
        repo.git(&["switch", "-q", "main"]);
        assert_eq!(merge("moved"), proto::Merge::Into("main".into()));
        assert_eq!(merge("reset"), proto::Merge::Into("main".into()));

        // With no reflog to go back to its making, it can't be told.
        repo.git(&["-c", "core.logAllRefUpdates=false", "branch", "unlogged"]);
        assert_eq!(merge("unlogged"), proto::Merge::Into("main".into()));
        // One made at a remote's branch has that branch's commits.
        repo.git(&["branch", "theirs"]);
        repo.git(&["config", "branch.theirs.remote", "origin"]);
        repo.git(&["config", "branch.theirs.merge", "refs/heads/theirs"]);
        assert_eq!(merge("theirs"), proto::Merge::Into("main".into()));
        // But one tracking the remote's trunk is still the user's own.
        repo.git(&["config", "branch.run.remote", "origin"]);
        repo.git(&["config", "branch.run.merge", "refs/heads/main"]);
        assert_eq!(merge("run"), proto::Merge::NoCommits);
    }

    #[test]
    fn a_new_branch_has_no_upstream_until_it_is_pushed() {
        let origin = Repo::bare("no-track-origin");
        let repo = Repo::new("no-track");
        repo.git(&["remote", "add", "origin", origin.path()]);
        repo.git(&["push", "-q", "origin", "main"]);
        // Whatever the user's git would do.
        repo.git(&["config", "branch.autoSetupMerge", "always"]);
        let worktree = worktree_add(repo.path(), "run", "origin/main").unwrap();
        assert!(git(&worktree, &["rev-parse", "--abbrev-ref", "@{upstream}"]).is_err());
        // Asked before it's pushed, as when its watch begins: still an empty
        // branch, not a merged one.
        upstream::track_pushed(&worktree).unwrap();
        let state = branch_state(repo.path(), "run").unwrap();
        assert_eq!(state.merge, proto::Merge::NoCommits);
    }

    #[test]
    fn a_branch_gone_already_counts_as_deleted() {
        let repo = Repo::new("gone");
        repo.git(&["branch", "gone"]);
        repo.git(&["branch", "-d", "gone"]);
        assert_eq!(branch_delete(repo.path(), "gone", false), Ok(None));
        assert_eq!(branch_delete(repo.path(), "gone", true), Ok(None));
        // A tag of that name isn't the branch, and stays.
        repo.git(&["tag", "gone"]);
        assert_eq!(branch_delete(repo.path(), "gone", true), Ok(None));
        assert_eq!(repo.git(&["tag", "--list", "gone"]), "gone");
    }

    #[test]
    fn a_worktree_starts_on_a_branch_that_exists_local_or_remote() {
        let upstream = Repo::new("upstream");
        upstream.git(&["branch", "theirs/fix"]);
        let repo = Repo::new("clone");
        repo.git(&["remote", "add", "origin", upstream.path()]);
        repo.git(&["fetch", "-q", "origin"]);
        repo.git(&["branch", "mine"]);

        let folder = worktree_on(repo.path(), "mine").unwrap();
        assert_eq!(folder, format!("{}.worktrees/mine", repo.path()));
        let folder = worktree_on(repo.path(), "origin/theirs/fix").unwrap();
        assert_eq!(folder, format!("{}.worktrees/theirs-fix", repo.path()));
        assert_eq!(
            git(&folder, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
            Ok("origin/theirs/fix".into())
        );
        assert!(worktree_on(repo.path(), "origin/nope").is_err());

        let Event::Branches {
            remote, worktrees, ..
        } = branches(repo.path())
        else {
            panic!()
        };
        assert!(
            remote.contains(&"origin/theirs/fix".to_string()),
            "{remote:?}"
        );
        let on: Vec<_> = worktrees.iter().map(|w| w.branch.as_deref()).collect();
        assert_eq!(on, [Some("main"), Some("mine"), Some("theirs/fix")]);
        // A branch that's in a worktree can't be deleted under it.
        assert!(branch_delete(repo.path(), "mine", true).is_err());
        worktree_remove(&format!("{}.worktrees/mine", repo.path())).unwrap();
    }

    /// A server of no build, for driving [`client`] in tests, with no other
    /// builds' servers: its folder isn't there.
    fn test_server() -> Arc<Server> {
        let dir = temp_dir().join(format!("ridged-none-{}", std::process::id()));
        Arc::new(Server::new("test", dir))
    }

    /// A folder for servers' sockets, removed when dropped.
    struct Sockets(PathBuf);

    impl Sockets {
        fn new(name: &str) -> Self {
            let dir = temp_dir().join(format!("ridged-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Sockets {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// As when two apps connect to a host at once, or a link is tried again
    /// while the server it started first is still coming up: a second to
    /// listen would take the sockets from the first, whose sessions no link
    /// would reach again.
    #[test]
    fn of_servers_starting_at_once_one_listens() {
        const SERVERS: usize = 4;
        let dir = Sockets::new("listen");
        for round in 0..200 {
            let build = format!("build{round}");
            let together = std::sync::Barrier::new(SERVERS);
            // Kept until all have looked, as a server keeps its own.
            let listening: Vec<Option<Listeners>> = std::thread::scope(|scope| {
                let starting: Vec<_> = (0..SERVERS)
                    .map(|_| {
                        scope.spawn(|| {
                            together.wait();
                            listen(&dir.0, &build).unwrap()
                        })
                    })
                    .collect();
                (starting.into_iter().map(|s| s.join().unwrap())).collect()
            });
            let count = listening.iter().flatten().count();
            assert_eq!(count, 1, "servers listening in round {round}");
        }
    }

    /// A server of build `build` with its sockets in `dir`, answering other
    /// builds' servers there.
    fn server_in(dir: &Path, build: &str) -> Arc<Server> {
        let server = Arc::new(Server::new(build, dir.to_path_buf()));
        let listener = UnixListener::bind(builds::socket(dir, build)).unwrap();
        let answering = server.clone();
        std::thread::spawn(move || answer_builds(&answering, listener));
        server
    }

    fn open(session: &str, command: Option<&str>, owner: &str, how: &str) -> Request {
        Request::PtyOpen {
            session: session.into(),
            cwd: vec!["/".into()],
            command: command.map(str::to_string),
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: how == "attach",
            owner: owner.into(),
            take_over: how == "take over",
            record: None,
        }
    }

    /// The first event `wanted` takes, within ten seconds.
    fn wait_for(events: &mpsc::Receiver<Event>, mut wanted: impl FnMut(&Event) -> bool) -> Event {
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match events.recv_timeout(left) {
                Ok(event) if wanted(&event) => return event,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        panic!("no such event in time");
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "not in time: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn has(bytes: &[u8], text: &str) -> bool {
        String::from_utf8_lossy(bytes).contains(text)
    }

    /// An app of the old build starts session `s`, and quits.
    fn left_by_old_app(old: &Arc<Server>) -> Arc<Session> {
        let (app, events) = connected(old);
        let command = "sh -c 'printf before; exec cat'";
        write_frame(&mut &app, &open("s", Some(command), "me", "start")).unwrap();
        wait_for(
            &events,
            |e| matches!(e, Event::PtyOutput { bytes, .. } if has(bytes, "before")),
        );
        app.shutdown(std::net::Shutdown::Both).unwrap();
        let session = old.sessions.lock().unwrap()["s"].clone();
        until("detached", || {
            session.state.lock().unwrap().attached.is_none()
        });
        session
    }

    /// Exited, though maybe not reaped yet: a session ends once its
    /// processes have exited, and the old server reaps its shell after.
    fn gone(pid: Option<u32>) -> bool {
        !tree::alive(pid.unwrap() as libc::pid_t)
    }

    #[test]
    fn after_an_update_a_session_is_shown_from_the_old_server_until_taken_over() {
        let dir = Sockets::new("update");
        let (old, new) = (server_in(&dir.0, "old"), server_in(&dir.0, "new"));
        let left = left_by_old_app(&old);

        // Another app's: not shown.
        let (other, other_events) = connected(&new);
        write_frame(&mut &other, &open("s", None, "someone-else", "attach")).unwrap();
        wait_for(&other_events, |e| matches!(e, Event::PtyMissing { .. }));

        // The new app attaches: shown from the old server, all it kept,
        // then what comes after.
        let (app, events) = connected(&new);
        write_frame(&mut &app, &open("s", None, "me", "attach")).unwrap();
        let Event::PtyElsewhere { bytes, reset, .. } =
            wait_for(&events, |e| matches!(e, Event::PtyElsewhere { .. }))
        else {
            unreachable!()
        };
        assert!(reset && has(&bytes, "before"), "{bytes:?}");
        left.input.send(b"after\n".to_vec()).unwrap();
        wait_for(&events, |e| {
            matches!(e, Event::PtyElsewhere { bytes, reset: false, .. }
                if has(bytes, "after") && !has(bytes, "before"))
        });

        // Taken over: gone from the old server before it starts here.
        write_frame(&mut &app, &open("s", Some("cat"), "me", "take over")).unwrap();
        wait_for(&events, |e| {
            matches!(
                e,
                Event::PtyOpened {
                    attached: false,
                    ..
                }
            )
        });
        assert!(old.sessions.lock().unwrap().is_empty());
        assert!(gone(left.pid), "the old session's program still runs");
        // And no longer shown from there.
        std::thread::sleep(ELSEWHERE_EVERY * 2);
        assert!(
            !(events.try_iter()).any(|e| matches!(e, Event::PtyElsewhere { .. })),
            "still shown from the old server"
        );
        end_sessions(&new, &["s".into()]);
    }

    #[test]
    fn a_session_in_use_isnt_shown_from_the_old_server() {
        let dir = Sockets::new("in-use");
        let (old, new) = (server_in(&dir.0, "old"), server_in(&dir.0, "new"));
        let (old_app, old_events) = connected(&old);
        write_frame(&mut &old_app, &open("s", Some("cat"), "me", "start")).unwrap();
        wait_for(&old_events, |e| matches!(e, Event::PtyOpened { .. }));
        let (app, events) = connected(&new);
        write_frame(&mut &app, &open("s", None, "me", "attach")).unwrap();
        wait_for(&events, |e| matches!(e, Event::PtyMissing { .. }));
        // Nor is it ended by a close from another build.
        write_frame(
            &mut &app,
            &Request::PtyClose {
                session: "s".into(),
                owner: "me".into(),
            },
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(
            old.sessions.lock().unwrap().contains_key("s"),
            "ended in use"
        );
        end_sessions(&old, &["s".into()]);
    }

    #[test]
    fn closing_a_session_ends_it_in_the_old_server() {
        let dir = Sockets::new("close");
        let (old, new) = (server_in(&dir.0, "old"), server_in(&dir.0, "new"));
        let left = left_by_old_app(&old);
        let (app, events) = connected(&new);
        write_frame(&mut &app, &open("s", None, "me", "attach")).unwrap();
        wait_for(&events, |e| matches!(e, Event::PtyElsewhere { .. }));
        write_frame(
            &mut &app,
            &Request::PtyClose {
                session: "s".into(),
                owner: "me".into(),
            },
        )
        .unwrap();
        until("ended", || {
            old.sessions.lock().unwrap().is_empty() && gone(left.pid)
        });
    }

    #[test]
    fn ending_a_session_for_another_build_ends_what_it_started() {
        let dir = Sockets::new("end-tree");
        let old = server_in(&dir.0, "old");
        let (app, events) = connected(&old);
        // What it started holds the terminal open, and shrugs off a hangup.
        let command =
            "sh -c '(trap \"\" HUP; exec sleep 30) & printf \"started %s.\" $!; exec cat'";
        write_frame(&mut &app, &open("s", Some(command), "me", "start")).unwrap();
        let mut output = Vec::new();
        wait_for(&events, |e| {
            if let Event::PtyOutput { bytes, .. } = e {
                output.extend_from_slice(bytes);
            }
            has(&output, ".")
        });
        let text = String::from_utf8_lossy(&output);
        let started: u32 = (text.split("started ").nth(1))
            .and_then(|rest| rest.split('.').next())
            .and_then(|pid| pid.parse().ok())
            .unwrap_or_else(|| panic!("no pid in {text:?}"));
        app.shutdown(std::net::Shutdown::Both).unwrap();
        let session = old.sessions.lock().unwrap()["s"].clone();
        until("detached", || {
            session.state.lock().unwrap().attached.is_none()
        });
        let begun = Instant::now();
        let ask = builds::Ask::End {
            owner: "me".into(),
            session: "s".into(),
        };
        let (answer, _) = builds::ask(&builds::socket(&dir.0, "old"), &ask).unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Ended);
        assert!(begun.elapsed() < tree::GRACE * 2, "{:?}", begun.elapsed());
        until("all of it gone", || {
            gone(session.pid) && gone(Some(started))
        });
    }

    /// The size of a session's terminal, as columns and rows.
    fn size_of(session: &Session) -> (u16, u16) {
        let size = session.master.lock().unwrap().get_size().unwrap();
        (size.cols, size.rows)
    }

    #[test]
    fn a_session_left_in_the_old_server_takes_input_until_taken_over() {
        let dir = Sockets::new("typing");
        let (old, new) = (server_in(&dir.0, "old"), server_in(&dir.0, "new"));
        let left = left_by_old_app(&old);
        let (mut app, events) = connected(&new);
        let mut opening = open("s", None, "me", "attach");
        if let Request::PtyOpen { cols, rows, .. } = &mut opening {
            (*cols, *rows) = (90, 20);
        }
        write_frame(&mut app, &opening).unwrap();
        let Event::PtyElsewhere { input, .. } =
            wait_for(&events, |e| matches!(e, Event::PtyElsewhere { .. }))
        else {
            unreachable!()
        };
        assert!(input, "a server of this build took no input");
        // At the app's size, as when attached.
        until("sized as the app is", || size_of(&left) == (90, 20));

        // Typed: echoed, and cat's answer, without waiting for the next look.
        let typed = Instant::now();
        let input = Request::PtyInput {
            session: "s".into(),
            bytes: b"typed\n".to_vec(),
        };
        write_frame(&mut app, &input).unwrap();
        let mut output = Vec::new();
        wait_for(&events, |e| {
            if let Event::PtyElsewhere { bytes, .. } = e {
                output.extend_from_slice(bytes);
            }
            String::from_utf8_lossy(&output).matches("typed").count() == 2
        });
        let echoed = typed.elapsed();
        assert!(echoed < ELSEWHERE_EVERY, "echoed after {echoed:?}");

        // Resized.
        let resize = Request::PtyResize {
            session: "s".into(),
            cols: 100,
            rows: 30,
        };
        write_frame(&mut app, &resize).unwrap();
        until("resized", || size_of(&left) == (100, 30));

        // Taken over: ended there, as one that's read only is.
        write_frame(&mut app, &open("s", Some("cat"), "me", "take over")).unwrap();
        wait_for(&events, |e| matches!(e, Event::PtyOpened { .. }));
        assert!(gone(left.pid), "the old session's program still runs");
        end_sessions(&new, &["s".into()]);
    }

    #[test]
    fn input_from_another_build_goes_only_to_a_detached_session_of_its_app() {
        let dir = Sockets::new("write-refused");
        let old = server_in(&dir.0, "old");
        let socket = builds::socket(&dir.0, "old");
        let (old_app, old_events) = connected(&old);
        write_frame(&mut &old_app, &open("s", Some("cat"), "me", "start")).unwrap();
        wait_for(&old_events, |e| matches!(e, Event::PtyOpened { .. }));
        let session = old.sessions.lock().unwrap()["s"].clone();
        let resize = |owner: &str| builds::Ask::Resize {
            owner: owner.into(),
            session: "s".into(),
            cols: 100,
            rows: 30,
        };

        // In use by an app of its own build: refused.
        let answer = builds::write(&socket, "me", "s", b"refused\n").unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Attached);
        let (answer, _) = builds::ask(&socket, &resize("me")).unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Attached);
        // Another app's: as if it weren't there.
        let answer = builds::write(&socket, "someone-else", "s", b"refused\n").unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Missing);
        let (answer, _) = builds::ask(&socket, &resize("someone-else")).unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Missing);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !(old_events.try_iter())
                .any(|e| matches!(e, Event::PtyOutput { bytes, .. } if has(&bytes, "refused"))),
            "typed into a session in use"
        );
        assert_eq!(size_of(&session), (80, 24));

        // Once its app has gone: taken.
        old_app.shutdown(std::net::Shutdown::Both).unwrap();
        until("detached", || {
            session.state.lock().unwrap().attached.is_none()
        });
        let answer = builds::write(&socket, "me", "s", b"taken\n").unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Detached);
        let (answer, _) = builds::ask(&socket, &resize("me")).unwrap();
        assert_eq!(builds::Status::of(&answer), builds::Status::Detached);
        assert_eq!(size_of(&session), (100, 30));
        until("typed", || {
            let mut state = session.state.lock().unwrap();
            has(state.replay.make_contiguous(), "taken")
        });
        end_sessions(&old, &["s".into()]);
    }

    /// The asks a build from before `Write` knew.
    #[derive(serde::Deserialize)]
    #[serde(tag = "ask", rename_all = "snake_case")]
    enum OldAsk {
        Look {},
        End {},
    }

    #[test]
    fn a_session_in_a_server_from_before_input_stays_read_only() {
        let dir = Sockets::new("old-build");
        let new = server_in(&dir.0, "new");
        // A server of a build from before `Write`, with session `s`: it
        // answers a look as such a build does, and closes the connection
        // on any other ask, which it doesn't know.
        let listener = UnixListener::bind(builds::socket(&dir.0, "old")).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let heard = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let mut line = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut line)
                    .unwrap();
                heard.lock().unwrap().push(line.clone());
                if let Ok(OldAsk::Look {}) = serde_json::from_str(line.trim_end()) {
                    let answer = r#"{"status":"detached","to":10,"reset":true,"bytes":10}"#;
                    let _ = (&stream).write_all(format!("{answer}\nold screen").as_bytes());
                }
            }
        });
        let (mut app, events) = connected(&new);
        write_frame(&mut app, &open("s", None, "me", "attach")).unwrap();
        let Event::PtyElsewhere { input, bytes, .. } =
            wait_for(&events, |e| matches!(e, Event::PtyElsewhere { .. }))
        else {
            unreachable!()
        };
        assert!(has(&bytes, "old screen"));
        assert!(!input, "a server from before input took it");
        // Typing and resizing are dropped, never asked of it.
        let input = Request::PtyInput {
            session: "s".into(),
            bytes: b"ls\r".to_vec(),
        };
        write_frame(&mut app, &input).unwrap();
        let resize = Request::PtyResize {
            session: "s".into(),
            cols: 100,
            rows: 30,
        };
        write_frame(&mut app, &resize).unwrap();
        std::thread::sleep(ELSEWHERE_EVERY * 2);
        let asked = asked.lock().unwrap();
        assert!(asked.len() >= 2, "looked at once: {asked:?}");
        assert!(
            asked
                .iter()
                .all(|line| line.starts_with(r#"{"ask":"look""#)),
            "{asked:?}"
        );
    }

    #[test]
    fn a_session_ended_in_the_old_server_goes_missing() {
        let dir = Sockets::new("ends");
        let (old, new) = (server_in(&dir.0, "old"), server_in(&dir.0, "new"));
        let left = left_by_old_app(&old);
        let (app, events) = connected(&new);
        write_frame(&mut &app, &open("s", None, "me", "attach")).unwrap();
        wait_for(&events, |e| matches!(e, Event::PtyElsewhere { .. }));
        // Its program ends there, as an agent quit.
        left.input.send(vec![4]).unwrap();
        wait_for(&events, |e| matches!(e, Event::PtyMissing { .. }));
    }

    #[test]
    fn a_server_is_idle_only_with_no_client_and_no_session() {
        let server = test_server();
        let start = Instant::now();
        assert!(server.idle_for(start + IDLE) >= IDLE);
        server.clients.lock().unwrap().insert(1);
        assert_eq!(server.idle_for(start + IDLE * 2), Duration::ZERO);
        server.clients.lock().unwrap().remove(&1);
        let later = start + IDLE * 2 + Duration::from_secs(5);
        assert_eq!(server.idle_for(later), Duration::from_secs(5));
    }

    /// A client of `server` over a socket pair, as the app is: requests go
    /// out on the stream, and its events come in on the receiver.
    fn connected(server: &Arc<Server>) -> (UnixStream, mpsc::Receiver<Event>) {
        let (app, ridged) = UnixStream::pair().unwrap();
        let server = server.clone();
        std::thread::spawn(move || client(&server, ridged));
        let (tx, rx) = mpsc::channel();
        let mut reader = std::io::BufReader::new(app.try_clone().unwrap());
        std::thread::spawn(move || {
            while let Ok(Some(event)) = read_frame::<Event>(&mut reader) {
                if tx.send(event).is_err() {
                    break;
                }
            }
        });
        (app, rx)
    }

    #[test]
    fn a_ping_is_answered_while_a_watch_is_set_up() {
        // Deep, so walking it takes a `git check-ignore` per level: long
        // beside a ping, even where watches are cheap.
        let repo = Repo::new("deep-watch");
        let root = repo.0.clone();
        let mut deep = root.clone();
        for level in 0..150 {
            deep.push(format!("d{level}"));
        }
        std::fs::create_dir_all(&deep).unwrap();
        let (mut app, events) = connected(&test_server());
        let path = root.to_string_lossy().into_owned();
        write_frame(&mut app, &Request::Watch { path, all: false }).unwrap();
        write_frame(&mut app, &Request::Ping { sent: 7 }).unwrap();
        let mut order = Vec::new();
        while order.len() < 2 {
            match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                Event::Pong { sent: 7 } => order.push("pong"),
                Event::Watching { dirs, .. } => {
                    assert_eq!(dirs, 151);
                    order.push("watching");
                }
                _ => {}
            }
        }
        assert_eq!(order, ["pong", "watching"]);

        // Watched, added in one go: the deepest folder, and one made since.
        let heard = |file: &Path| {
            let wanted = file.to_string_lossy().into_owned();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                std::fs::write(file, "x").unwrap();
                while let Ok(event) = events.recv_timeout(Duration::from_millis(200)) {
                    if let Event::Changed { paths, .. } = event
                        && paths.contains(&wanted)
                    {
                        return true;
                    }
                }
            }
            false
        };
        assert!(heard(&deep.join("file")));
        let made = root.join("made");
        std::fs::create_dir(&made).unwrap();
        assert!(heard(&made.join("file")));
    }

    /// A watched worktree removed says so, for the app to take a run that
    /// had moved there back where it began; so does one asked for once it's
    /// gone, as after a restart.
    #[test]
    fn a_removed_worktree_is_told_of() {
        let repo = Repo::new("removed-watch");
        let worktree = worktree_add(repo.path(), "feat/gone", "main").unwrap();
        let (mut app, events) = connected(&test_server());
        let watch = Request::Watch {
            path: worktree.clone(),
            all: false,
        };
        write_frame(&mut app, &watch).unwrap();
        let until = |wanted: &dyn Fn(&Event) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match events.recv_timeout(left) {
                    Ok(event) if wanted(&event) => return true,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            false
        };
        assert!(until(&|e| matches!(e, Event::Watching { .. })));

        repo.git(&["worktree", "remove", "--force", "--force", &worktree]);
        let removed = |e: &Event| matches!(e, Event::Removed { root } if *root == worktree);
        assert!(until(&removed));

        write_frame(&mut app, &watch).unwrap();
        assert!(until(&removed));
    }

    /// A push made in a shell is heard as a change to the remote's branch,
    /// the repository's first too, when it has no folder for remotes yet; and
    /// setting the upstream for it isn't heard as another.
    #[test]
    fn a_push_is_heard_and_its_branch_tracked_once() {
        let origin = Repo::bare("push-heard-origin");
        let repo = Repo::new("push-heard");
        repo.git(&["remote", "add", "origin", origin.path()]);
        let worktree = worktree_add(repo.path(), "feat/heard", "main").unwrap();
        let (mut app, events) = connected(&test_server());
        for path in [repo.path(), &worktree] {
            let path = path.to_string();
            write_frame(&mut app, &Request::Watch { path, all: false }).unwrap();
        }
        let mut watching = 0;
        while watching < 2 {
            if let Event::Watching { .. } = events.recv_timeout(Duration::from_secs(30)).unwrap() {
                watching += 1;
            }
        }
        // What's heard until a second goes by with nothing, by folder.
        let heard = || {
            let mut heard: Vec<(String, String)> = Vec::new();
            while let Ok(event) = events.recv_timeout(Duration::from_secs(1)) {
                match event {
                    Event::Changed { root, paths } => {
                        heard.extend(paths.into_iter().map(|p| (root.clone(), p)))
                    }
                    Event::Error { message } => panic!("{message}"),
                    _ => {}
                }
            }
            heard
        };
        heard();
        for push in ["first", "second"] {
            git(
                &worktree,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.com",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    push,
                ],
            )
            .unwrap();
            git(&worktree, &["push", "-q", "origin", "feat/heard"]).unwrap();
            let after = heard();
            for root in [repo.path(), &worktree] {
                assert!(
                    (after.iter()).any(|(r, p)| r == root && proto::is_remote_ref(p)),
                    "{root} didn't hear the {push} push: {after:?}"
                );
            }
            // Both runs ask, at once.
            for path in [repo.path(), &worktree] {
                let path = path.to_string();
                write_frame(&mut app, &Request::TrackPushed { path }).unwrap();
            }
            let after = heard();
            assert!(
                !after.iter().any(|(_, p)| proto::is_remote_ref(p)),
                "{after:?}"
            );
            assert_eq!(
                after.iter().any(|(_, p)| p.ends_with("/config")),
                push == "first",
                "{after:?}"
            );
            assert_eq!(
                git(&worktree, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
                Ok("origin/feat/heard".into())
            );
        }
    }

    /// Whether an inotify instance of this process watches the folder at
    /// `path`: each instance's watches are in its fd's `fdinfo`, by inode.
    #[cfg(target_os = "linux")]
    fn inotify_watches(path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let wanted = format!(" ino:{:x} ", std::fs::metadata(path).unwrap().ino());
        std::fs::read_dir("/proc/self/fdinfo")
            .unwrap()
            .flatten()
            .filter_map(|fd| std::fs::read_to_string(fd.path()).ok())
            .flat_map(|info| info.lines().map(String::from).collect::<Vec<_>>())
            .any(|line| line.starts_with("inotify ") && line.contains(&wanted))
    }

    /// A client's watches end when it goes, though nothing in them changes
    /// again. They used to last until the next change: a server whose app
    /// had reconnected now and then held hundreds of watchers, an inotify
    /// instance and two threads each, for folders nobody looked at, until
    /// it had no files left to open and turned new clients away.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_clients_watches_end_when_it_goes() {
        let repo = Repo::new("watch-ends");
        let (mut app, events) = connected(&test_server());
        let path = repo.path().to_string();
        write_frame(&mut app, &Request::Watch { path, all: false }).unwrap();
        watching(&events);
        assert!(inotify_watches(&repo.0), "not watched");

        // As `ridged connect` leaves when the app does.
        app.shutdown(std::net::Shutdown::Both).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while inotify_watches(&repo.0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !inotify_watches(&repo.0),
            "still watched after the client went"
        );
    }

    /// Not a test of its own: `ridged hook`, as an agent's hook runs it, for
    /// [`only_the_sessions_own_agent_reports`] to start as this binary
    /// again. Does nothing unless that test started it.
    #[test]
    fn hook_process() {
        let Ok(socket) = std::env::var("RIDGED_TEST_HOOK_SOCKET") else {
            return;
        };
        let word = std::env::var("RIDGED_TEST_HOOK_WORD").unwrap();
        report(Path::new(&socket), &word);
    }

    /// A session's agent reports through its hooks, run by a shell as both
    /// agents run them; agents it starts have its `RIDGE_SESSION` and run the
    /// same hooks, as every Copilot does the app's, and aren't heard: not
    /// their states, nor the conversation their `start` names.
    #[test]
    fn only_the_sessions_own_agent_reports() {
        let dir = temp_dir().join(format!("ridged-test-hooks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("ridged.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = test_server();
        {
            let server = server.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let server = server.clone();
                    std::thread::spawn(move || client(&server, stream));
                }
            });
        }
        std::fs::write(dir.join("mine.json"), r#"{"session_id":"mine"}"#).unwrap();
        std::fs::write(dir.join("theirs.json"), r#"{"sessionId":"theirs"}"#).unwrap();
        // A hook as Claude Code and Copilot run the app's: a shell that
        // `exec`s `ridged hook`.
        let hook = r#"hook='exec "$HOOK" --exact tests::hook_process -q >/dev/null'"#;
        // An agent the run's agent starts, reporting as its hooks would.
        let nested = format!(
            "{hook}\n\
             RIDGED_TEST_HOOK_WORD=start sh -c \"$hook\" < theirs.json\n\
             RIDGED_TEST_HOOK_WORD=needs-you sh -c \"$hook\" < /dev/null\n\
             RIDGED_TEST_HOOK_WORD=done sh -c \"$hook\" < /dev/null\n"
        );
        std::fs::write(dir.join("nested.sh"), nested).unwrap();
        let agent = format!(
            "{hook}\n\
             RIDGED_TEST_HOOK_WORD=start sh -c \"$hook\" < mine.json\n\
             # One its tool command `exec`s, so its child, and one under a\n\
             # tool command's shell.\n\
             sh nested.sh\n\
             sh -c 'sh nested.sh; :'\n\
             RIDGED_TEST_HOOK_WORD=working sh -c \"$hook\" < /dev/null\n\
             exec sleep 30\n"
        );
        std::fs::write(dir.join("agent.sh"), agent).unwrap();

        let (mut app, events) = connected(&server);
        let folder = dir.to_string_lossy().into_owned();
        let env = vec![
            (
                "HOOK".into(),
                std::env::current_exe().unwrap().to_string_lossy().into(),
            ),
            (
                "RIDGED_TEST_HOOK_SOCKET".into(),
                socket.to_string_lossy().into(),
            ),
        ];
        let open = Request::PtyOpen {
            session: "agent".into(),
            cwd: vec![folder.clone()],
            command: Some("sh agent.sh".into()),
            env,
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: false,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut app, &open).unwrap();
        let mut heard = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        // Until its last report, and a moment more for any late one.
        let mut until = deadline;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(event) = events.recv_timeout(left) else {
                break;
            };
            if let Event::AgentState {
                state,
                conversation,
                ..
            } = event
            {
                if state == Some(AgentState::Working) {
                    until = Instant::now() + Duration::from_secs(1);
                }
                heard.push((state, conversation));
            }
        }
        let mine = Some("mine".to_string());
        assert_eq!(
            heard,
            [
                (None, mine.clone()),
                (Some(AgentState::Working), mine.clone())
            ]
        );
        // An app attaching later is told the same.
        let (mut later, events) = connected(&server);
        let attach = Request::PtyOpen {
            session: "agent".into(),
            cwd: vec![folder],
            command: None,
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: true,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut later, &attach).unwrap();
        loop {
            if let Event::PtyOpened {
                agent,
                conversation,
                ..
            } = events.recv_timeout(Duration::from_secs(10)).unwrap()
            {
                assert_eq!(agent.map(|(state, _)| state), Some(AgentState::Working));
                assert_eq!(conversation, mine);
                break;
            }
        }
        end_sessions(&server, &["agent".into()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Claude Code moves the agent's session to the background: it goes on
    /// in another conversation, in a process of Claude Code's daemon, not
    /// under the agent, and the agent's transcript ends saying which. That
    /// session is heard, and its conversation becomes the run's, as is the
    /// next it's moved to. The spare Claude Code starts beside it isn't, nor
    /// is an agent the continued session starts, nor the agent left behind
    /// speaking for the old conversation.
    #[test]
    fn the_session_its_conversation_continued_in_reports() {
        let dir = temp_dir().join(format!("ridged-test-continued-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("ridged.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = test_server();
        {
            let server = server.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let server = server.clone();
                    std::thread::spawn(move || client(&server, stream));
                }
            });
        }
        // Each conversation's hook input, naming its transcript.
        for id in ["mine", "next", "third", "spare", "theirs"] {
            let transcript = dir.join(format!("{id}.jsonl"));
            std::fs::write(&transcript, "{\"type\":\"user\"}\n").unwrap();
            let input = serde_json::json!({ "session_id": id, "transcript_path": transcript });
            std::fs::write(dir.join(format!("{id}.json")), input.to_string()).unwrap();
        }
        let moved = |from: &str, to: &str| {
            format!(
                r#"printf '%s\n' '{{"type":"continued-in","sessionId":"{from}","continuedInSessionId":"{to}"}}' >> {from}.jsonl"#
            )
        };
        let hook = r#"hook='exec "$HOOK" --exact tests::hook_process -q >/dev/null'"#;
        let report = |word: &str, input: &str| {
            format!("RIDGED_TEST_HOOK_WORD={word} sh -c \"$hook\" < {input}\n")
        };
        // An agent the continued session starts: one of its own, and one
        // resuming the run's conversation.
        let nested = format!(
            "{hook}\n{}{}{}",
            report("start", "theirs.json"),
            report("needs-you", "next.json"),
            report("done", "/dev/null"),
        );
        std::fs::write(dir.join("nested.sh"), nested).unwrap();
        let spare = format!("{hook}\n{}", report("working", "spare.json"));
        std::fs::write(dir.join("spare.sh"), spare).unwrap();
        // Moved to the background again, it goes on in a third.
        let third = format!(
            "{hook}\n{}{}",
            report("working", "third.json"),
            report("done", "third.json")
        );
        std::fs::write(dir.join("third.sh"), third).unwrap();
        let continued = format!(
            "{hook}\n{}sh nested.sh\n{}{}\nsh third.sh\n{}",
            report("working", "next.json"),
            report("done", "next.json"),
            moved("next", "third"),
            report("working", "next.json"),
        );
        std::fs::write(dir.join("continued.sh"), continued).unwrap();
        // The agent, then Claude Code's daemon running the spare and the
        // continued session: not the agent's children in truth, but they
        // aren't the session's own process either way.
        let agent = format!(
            "{hook}\n{}{}\nsh spare.sh\nsh continued.sh\n{}exec sleep 30\n",
            report("start", "mine.json"),
            moved("mine", "next"),
            report("done", "mine.json"),
        );
        std::fs::write(dir.join("agent.sh"), agent).unwrap();

        let (mut app, events) = connected(&server);
        let folder = dir.to_string_lossy().into_owned();
        let env = vec![
            (
                "HOOK".into(),
                std::env::current_exe().unwrap().to_string_lossy().into(),
            ),
            (
                "RIDGED_TEST_HOOK_SOCKET".into(),
                socket.to_string_lossy().into(),
            ),
        ];
        let open = Request::PtyOpen {
            session: "agent".into(),
            cwd: vec![folder.clone()],
            command: Some("sh agent.sh".into()),
            env,
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: false,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut app, &open).unwrap();
        let mut heard = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        // Until a moment passes with no report.
        let mut until = deadline;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(event) = events.recv_timeout(left) else {
                break;
            };
            if let Event::AgentState {
                state,
                conversation,
                ..
            } = event
            {
                until = (Instant::now() + Duration::from_secs(2)).min(deadline);
                heard.push((state, conversation));
            }
        }
        let id = |id: &str| Some(id.to_string());
        assert_eq!(
            heard,
            [
                (None, id("mine")),
                (Some(AgentState::Working), id("next")),
                (Some(AgentState::Done), id("next")),
                (Some(AgentState::Working), id("third")),
                (Some(AgentState::Done), id("third")),
            ]
        );
        // An app attaching later is told the same.
        let (mut later, events) = connected(&server);
        let attach = Request::PtyOpen {
            session: "agent".into(),
            cwd: vec![folder],
            command: None,
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: true,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut later, &attach).unwrap();
        loop {
            if let Event::PtyOpened {
                agent,
                conversation,
                ..
            } = events.recv_timeout(Duration::from_secs(10)).unwrap()
            {
                assert_eq!(agent.map(|(state, _)| state), Some(AgentState::Done));
                assert_eq!(conversation, id("third"));
                break;
            }
        }
        end_sessions(&server, &["agent".into()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_transcript_says_where_its_conversation_continued() {
        let path = temp_dir().join(format!("ridged-test-transcript-{}", std::process::id()));
        let record = |to: &str| {
            format!(r#"{{"type":"continued-in","sessionId":"a","continuedInSessionId":"{to}"}}"#)
        };
        std::fs::write(&path, "{\"type\":\"user\"}\n").unwrap();
        assert_eq!(continued_in(&path), None);
        // The last, after a long transcript, and with records after it.
        let long = format!(
            "{{\"type\":\"user\",\"text\":\"{}\"}}\n",
            "x".repeat(200_000)
        );
        let lines = [
            &long,
            &record("b"),
            "\n",
            &record("c-1"),
            "\n{\"type\":\"x\"}\n",
        ];
        std::fs::write(&path, lines.concat()).unwrap();
        assert_eq!(continued_in(&path).as_deref(), Some("c-1"));
        // Not an id that isn't one, nor a record merely quoted.
        std::fs::write(&path, record("$(x)")).unwrap();
        assert_eq!(continued_in(&path), None);
        let quoted = r#"{"type":"user","text":"\"continued-in\" \"continuedInSessionId\":\"z\""}"#;
        std::fs::write(&path, quoted).unwrap();
        assert_eq!(continued_in(&path), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(continued_in(&path), None);
    }

    #[test]
    fn hooks_say_what_the_agent_is_doing_and_who_ran_them() {
        let request = hook_request("start", r#"{"sessionId":"c-1"}"#, "s".into(), 42);
        let Some(Request::AgentState {
            session,
            from,
            state,
            conversation,
            transcript,
        }) = request
        else {
            panic!("{request:?}")
        };
        assert_eq!((session.as_str(), from), ("s", 42));
        assert_eq!((state, conversation.as_deref()), (None, Some("c-1")));
        assert_eq!(transcript, None);
        // Claude Code's names where it keeps the conversation.
        let input = r#"{"session_id":"c-2","transcript_path":"/h/.claude/projects/-r/c-2.jsonl"}"#;
        let request = hook_request("done", input, "s".into(), 42);
        let Some(Request::AgentState { transcript, .. }) = request else {
            panic!("{request:?}")
        };
        assert_eq!(
            transcript.as_deref(),
            Some("/h/.claude/projects/-r/c-2.jsonl")
        );
        // Nothing to say: no request at all.
        assert!(hook_request("start", "{}", "s".into(), 42).is_none());
        assert!(hook_request("notify", r#"{"notification_type":"x"}"#, "s".into(), 42).is_none());
        let cwd = hook_request("cwd", r#"{"new_cwd":"/r"}"#, "s".into(), 42);
        assert!(
            matches!(cwd, Some(Request::AgentCwd { from: 42, .. })),
            "{cwd:?}"
        );
    }

    /// The user stops a turn with a key, and the agent runs no hook for it,
    /// as Copilot doesn't: its record says so. One from before the last
    /// report says nothing, and nothing is read until there's typing.
    #[test]
    fn a_stop_no_hook_reports_is_read_from_the_agents_record() {
        let record = temp_dir().join(format!("ridged-test-stop-{}", std::process::id()));
        let abort = "{\"type\":\"abort\",\"data\":{\"reason\":\"user_initiated\"}}\n";
        std::fs::write(&record, abort).unwrap();
        let server = test_server();
        let (mut app, events) = connected(&server);
        write_frame(&mut app, &open("agent", Some("cat"), "me", "start")).unwrap();
        let session = loop {
            if let Event::PtyOpened { .. } = events.recv_timeout(Duration::from_secs(10)).unwrap() {
                break server.sessions.lock().unwrap()["agent"].clone();
            }
        };
        let hook = |word: &str| Request::AgentState {
            session: "agent".into(),
            from: session.pid.unwrap(),
            state: AgentState::from_word(word),
            conversation: Some("c".into()),
            transcript: Some(record.to_string_lossy().into()),
        };
        let mut hooks = UnixStream::pair().unwrap();
        {
            let (server, ridged) = (server.clone(), hooks.1.try_clone().unwrap());
            std::thread::spawn(move || client(&server, ridged));
        }
        let key = |app: &mut UnixStream| {
            let input = Request::PtyInput {
                session: "agent".into(),
                bytes: vec![0x1b],
            };
            write_frame(app, &input).unwrap();
        };
        let next = |wait: Duration| {
            let until = Instant::now() + wait;
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                if let Ok(Event::AgentState { state, .. }) = events.recv_timeout(left) {
                    return state;
                }
            }
            None
        };
        let soon = Duration::from_secs(10);
        write_frame(&mut hooks.0, &hook("needs-you")).unwrap();
        assert_eq!(next(soon), Some(AgentState::NeedsYou));
        // An earlier turn's stop: typing changes nothing.
        key(&mut app);
        assert_eq!(next(Duration::from_millis(600)), None);
        let append = |line: &str| {
            use std::io::Write;
            let mut file = (std::fs::OpenOptions::new().append(true).open(&record)).unwrap();
            file.write_all(line.as_bytes()).unwrap();
        };
        // This turn's, written a while after the key.
        append(abort);
        assert_eq!(next(soon), Some(AgentState::Done));
        // The next turn begins, and its prompt is allowed.
        write_frame(&mut hooks.0, &hook("needs-you")).unwrap();
        assert_eq!(next(soon), Some(AgentState::NeedsYou));
        append(
            "{\"type\":\"permission.completed\",\"data\":{\"requestId\":\"a\",\"result\":{\"kind\":\"approved\"}}}\n",
        );
        key(&mut app);
        assert_eq!(next(soon), Some(AgentState::Working));
        end_sessions(&server, &["agent".into()]);
        std::fs::remove_file(&record).unwrap();
    }

    #[test]
    fn typing_reaches_a_terminal_in_order() {
        let server = test_server();
        let (mut app, events) = connected(&server);
        let open = Request::PtyOpen {
            session: "typed".into(),
            cwd: vec!["/".into()],
            command: Some("cat".into()),
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: false,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut app, &open).unwrap();
        for part in ["ri", "dge", "run", "ner\n"] {
            let input = Request::PtyInput {
                session: "typed".into(),
                bytes: part.into(),
            };
            write_frame(&mut app, &input).unwrap();
        }
        let mut output = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if let Ok(Event::PtyOutput { bytes, .. }) = events.recv_timeout(left) {
                output.extend(bytes);
                if output.windows(11).any(|w| w == b"ridgerunner") {
                    break;
                }
            }
        }
        end_sessions(&server, &["typed".into()]);
        let output = String::from_utf8_lossy(&output);
        assert!(output.contains("ridgerunner"), "{output:?}");
    }

    #[test]
    fn a_ping_is_answered_while_a_terminal_isnt_reading() {
        let server = test_server();
        let (mut app, events) = connected(&server);
        let open = Request::PtyOpen {
            session: "stuck".into(),
            cwd: vec!["/".into()],
            command: Some("sleep 30".into()),
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: false,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut app, &open).unwrap();
        // Far more than the terminal's input buffer holds, in lines, with
        // nothing reading them: writing it blocks until the program reads.
        let bytes = b"0123456789abcdef\n".repeat(64 * 1024);
        let input = Request::PtyInput {
            session: "stuck".into(),
            bytes,
        };
        write_frame(&mut app, &input).unwrap();
        write_frame(&mut app, &Request::Ping { sent: 9 }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut ponged = false;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if let Ok(Event::Pong { sent: 9 }) = events.recv_timeout(left) {
                ponged = true;
                break;
            }
        }
        end_sessions(&server, &["stuck".into()]);
        assert!(ponged, "no Pong while the terminal's input was blocked");
    }

    /// Opens a session named `name` in `cwd` running `script` with `sh`,
    /// from a file of its own there.
    fn open_script(app: &mut UnixStream, name: &str, cwd: &Path, script: &str) {
        let file = cwd.join(format!("{name}.sh"));
        std::fs::write(&file, script).unwrap();
        let open = Request::PtyOpen {
            session: name.into(),
            cwd: vec![cwd.to_string_lossy().into_owned()],
            command: Some(format!("sh '{}'", file.display())),
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: false,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(app, &open).unwrap();
    }

    /// Asks for `sessions` to end, and waits for the answer that they have.
    fn end_and_wait(app: &mut UnixStream, events: &mpsc::Receiver<Event>, sessions: &[&str]) {
        let sessions = sessions.iter().map(|s| s.to_string()).collect();
        let end = Request::EndSessions {
            sessions,
            owner: String::new(),
            id: 7,
        };
        write_frame(app, &end).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if let Ok(Event::SessionsEnded { id: 7 }) = events.recv_timeout(left) {
                return;
            }
        }
        panic!("the sessions didn't end");
    }

    /// The pid a script wrote to `file`, once it has.
    fn pid_in(file: &Path) -> libc::pid_t {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            if let Ok(pid) = text.trim().parse() {
                return pid;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no pid in {}", file.display());
    }

    /// A session's background job, a child in a session of its own and an
    /// orphan left in its session all end with it, as they didn't when
    /// only its shell was signaled.
    #[test]
    fn ending_a_session_ends_everything_it_started() {
        let dir = Repo::new("ends-all");
        let (mut app, events) = connected(&test_server());
        let script = r#"
own() {
    if command -v setsid >/dev/null; then setsid "$@"
    else perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' "$@"; fi
}
sleep 60 &
echo $! > background
own sh -c 'echo $$ > own; exec sleep 60' &
(sleep 60 & echo $! > orphan)
wait
"#;
        open_script(&mut app, "ends-all", &dir.0, script);
        let pids: Vec<_> = ["background", "own", "orphan"]
            .map(|file| pid_in(&dir.0.join(file)))
            .into();
        for pid in &pids {
            assert!(tree::alive(*pid), "{pid} isn't running");
        }
        end_and_wait(&mut app, &events, &["ends-all"]);
        for pid in &pids {
            assert!(!tree::alive(*pid), "{pid} is still running");
        }
    }

    /// A worktree that something its run started writes into, as a build
    /// remaking its lock file does, is removed whole once its sessions
    /// have ended, even when the writer shrugs off SIGHUP and SIGTERM.
    #[test]
    fn a_worktree_being_written_to_goes_once_its_sessions_have_ended() {
        let repo = Repo::new("busy-worktree");
        let folder = worktree_add(repo.path(), "busy", "main").unwrap();
        let (mut app, events) = connected(&test_server());
        let script = r#"
trap '' HUP TERM
echo $$ > ../busy.pid
while :; do
    mkdir -p target/release && : > target/release/.cargo-build-lock
    sleep 0.01
done
"#;
        open_script(&mut app, "busy", Path::new(&folder), script);
        let writer = pid_in(&Path::new(&folder).join("../busy.pid"));
        assert!(tree::alive(writer));
        end_and_wait(&mut app, &events, &["busy"]);
        assert!(!tree::alive(writer));
        worktree_remove(&folder).unwrap();
        assert!(!Path::new(&folder).exists());
    }

    /// Something no session has any more, as an agent's background build
    /// whose shell has exited, remakes the folder as fast as it's deleted.
    #[test]
    fn a_worktree_is_removed_while_a_stray_process_writes_into_it() {
        let repo = Repo::new("stray-writer");
        let folder = worktree_add(repo.path(), "stray", "main").unwrap();
        let script = r#"
trap '' HUP TERM
while :; do mkdir -p "$PWD/target/debug"; : > "$PWD/target/debug/.cargo-build-lock"; done
"#;
        let mut writer = Command::new("sh")
            .args(["-c", script])
            .current_dir(&folder)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let lock = Path::new(&folder).join("target/debug/.cargo-build-lock");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !lock.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = worktree_remove(&folder);
        // Time for the writer to put it back, if it's still there.
        std::thread::sleep(Duration::from_millis(200));
        let (alive, there) = (
            tree::alive(writer.id() as libc::pid_t),
            Path::new(&folder).exists(),
        );
        let _ = writer.kill();
        let _ = writer.wait();
        assert_eq!(result, Ok(()));
        assert!(!alive, "the writer is still running");
        assert!(!there, "the folder is there again");
    }

    /// What the close ends with its sessions isn't named, and what has left
    /// them is, by its own name rather than its shell's.
    #[test]
    fn what_outlives_a_runs_sessions_is_named() {
        let repo = Repo::new("still-running");
        let folder = worktree_add(repo.path(), "running", "main").unwrap();
        let server = test_server();
        let (mut app, _events) = connected(&server);
        open_script(
            &mut app,
            "mine",
            Path::new(&folder),
            "sleep 61 & echo $$ > ../mine.pid; wait",
        );
        pid_in(&Path::new(&folder).join("../mine.pid"));
        let mut stray = Command::new("sh")
            .args(["-c", "sleep 62; :"])
            .current_dir(&folder)
            .spawn()
            .unwrap();
        // Until the shells have started what they run.
        let deadline = Instant::now() + Duration::from_secs(10);
        let both = loop {
            let found = still_running(&server, &folder, &[]);
            if found.iter().any(|c| c == "sleep 61") && found.iter().any(|c| c == "sleep 62")
                || Instant::now() > deadline
            {
                break found;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let without_mine = still_running(&server, &folder, &["mine".into()]);
        end_sessions(&server, &["mine".into()]);
        strays::end_in(Path::new(&folder), tree::GRACE);
        let _ = stray.wait();
        assert_eq!(both.len(), 2, "{both:?}");
        assert_eq!(without_mine, ["sleep 62"]);
        assert!(still_running(&server, &folder, &[]).is_empty());
        worktree_remove(&folder).unwrap();
    }

    #[test]
    fn a_long_list_is_cut_to_its_first_few() {
        let names = ["a", "b", "c", "d", "e"].map(String::from);
        assert_eq!(first_few(&names[..2]), "a, b");
        assert_eq!(first_few(&names), "a, b, c and 2 more");
    }

    #[test]
    fn only_a_folder_git_let_go_of_in_a_worktrees_folder_is_left_over() {
        let repo = Repo::new("leftover");
        let listed = || -> Vec<PathBuf> {
            let text = repo.git(&["worktree", "list", "--porcelain"]);
            (parse_worktrees(&text).iter())
                .map(|w| std::fs::canonicalize(&w.path).unwrap())
                .collect()
        };
        let kept = worktree_add(repo.path(), "kept", "main").unwrap();
        let gone = worktree_add(repo.path(), "gone", "main").unwrap();
        // In a worktrees folder of a checkout git doesn't know.
        let elsewhere = format!("{}/elsewhere.worktrees/x", repo.path());
        std::fs::create_dir_all(&elsewhere).unwrap();
        repo.git(&["worktree", "add", "-q", &elsewhere, "-b", "x"]);
        let worktrees = format!("{}.worktrees", repo.path());
        let never = format!("{worktrees}/never");
        std::fs::create_dir_all(&never).unwrap();
        let before = listed();
        for path in [&gone, &elsewhere] {
            let _ = git(repo.path(), &["worktree", "unlock", path]);
            repo.git(&["worktree", "remove", "--force", path]);
            std::fs::create_dir_all(format!("{path}/target")).unwrap();
        }
        let after = listed();

        assert_eq!(leftover(&gone, &before, &after), Some(PathBuf::from(&gone)));
        assert_eq!(leftover(&kept, &before, &after), None);
        assert_eq!(leftover(&elsewhere, &before, &after), None);
        assert_eq!(leftover(&never, &before, &after), None);
        assert_eq!(leftover(&worktrees, &before, &after), None);
        assert_eq!(leftover(repo.path(), &before, &after), None);
    }

    #[test]
    fn what_is_left_in_a_folder_is_named() {
        let repo = Repo::new("left-in");
        let target = repo.0.join("w/target/release");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join(".cargo-build-lock"), "").unwrap();
        assert_eq!(
            left_in(&repo.0.join("w")),
            "target/release/.cargo-build-lock"
        );
        std::fs::create_dir_all(repo.0.join("v/empty")).unwrap();
        assert_eq!(left_in(&repo.0.join("v")), "empty folders");
    }

    /// The files and threads open in this process.
    #[cfg(target_os = "linux")]
    fn open_now() -> (usize, usize) {
        let count = |dir| std::fs::read_dir(dir).unwrap().count();
        (count("/proc/self/fd"), count("/proc/self/task"))
    }

    /// Asked faster than git answers, as the app asks when the watcher
    /// hears changes in a loop, the same request runs once at a time, not
    /// once a request: each waiting run holds a thread, and its git's
    /// pipes and `/dev/null` while it waits to start, until the server
    /// runs out of files.
    #[cfg(target_os = "linux")]
    #[test]
    fn asking_again_and_again_holds_no_more_files() {
        if !alone("asking_again_and_again_holds_no_more_files") {
            return;
        }

        let repo = Repo::new("asked-again");
        std::fs::write(repo.0.join("changed"), "x").unwrap();
        let (mut app, events) = connected(&test_server());
        let path = repo.path().to_string();
        write_frame(&mut app, &Request::Ping { sent: 0 }).unwrap();
        events.recv_timeout(Duration::from_secs(10)).unwrap();
        let (files, threads) = open_now();

        let asked = 300;
        for _ in 0..asked {
            for request in [
                Request::GitStatus { path: path.clone() },
                Request::Stack { path: path.clone() },
                Request::Dirty { path: path.clone() },
            ] {
                write_frame(&mut app, &request).unwrap();
            }
        }
        let (mut most_files, mut most_threads) = (files, threads);
        let mut statuses = Vec::new();
        while let Ok(event) = events.recv_timeout(Duration::from_secs(2)) {
            let (f, t) = open_now();
            (most_files, most_threads) = (most_files.max(f), most_threads.max(t));
            if let Event::GitStatus { entries, error, .. } = event {
                assert_eq!(error, None);
                statuses.push(entries);
            }
        }
        // A few runs at a time: a thread each, and its git's pipes.
        assert!(
            most_threads - threads < 30,
            "{threads} threads, then {most_threads}"
        );
        assert!(
            most_files - files < 30,
            "{files} files open, then {most_files}"
        );
        // Answered, and from after the last asking.
        let last = statuses.last().expect("no status");
        assert!(last.iter().any(|e| e.path == "changed"));
        assert!(statuses.len() < asked / 10, "{} answers", statuses.len());
        // And none left.
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(open_now(), (files, threads));
    }

    /// Runs the test `name` again in a process of its own, so other tests'
    /// files and threads don't count, and says whether this is that one.
    #[cfg(target_os = "linux")]
    fn alone(name: &str) -> bool {
        const ALONE: &str = "RIDGED_TEST_ALONE";
        if std::env::var_os(ALONE).is_some() {
            return true;
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("tests::{name}"), "--nocapture"])
            .env(ALONE, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        let why = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}{why}");
        assert!(said.contains("1 passed"), "{said}");
        false
    }

    /// The files and threads open once they've stopped changing, as when a
    /// watch is set up and the thread that set it up has ended.
    #[cfg(target_os = "linux")]
    fn settled() -> (usize, usize) {
        let mut last = open_now();
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let now = open_now();
            if now == last {
                return now;
            }
            last = now;
        }
    }

    /// Waits for the files and threads open to be `then`: a watcher's
    /// threads end a moment after it's dropped.
    #[cfg(target_os = "linux")]
    fn open_again(then: (usize, usize), what: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while open_now() != then && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(open_now(), then, "files and threads open, {what}");
    }

    /// A watch is set up: waits for its `Watching`.
    #[cfg(target_os = "linux")]
    fn watching(events: &mpsc::Receiver<Event>) {
        loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::Watching { .. } => return,
                Event::Error { message } => panic!("{message}"),
                _ => {}
            }
        }
    }

    /// Everything `ridged` was asked has been handled, as a Pong comes
    /// after.
    #[cfg(target_os = "linux")]
    fn pinged(app: &mut UnixStream, events: &mpsc::Receiver<Event>) {
        write_frame(app, &Request::Ping { sent: 1 }).unwrap();
        while !matches!(
            events.recv_timeout(Duration::from_secs(10)).unwrap(),
            Event::Pong { sent: 1 }
        ) {}
    }

    /// A folder is watched once however often it's asked, until unwatched,
    /// and one that isn't there isn't watched: each watcher holds files
    /// and threads, and `ridged` runs for weeks.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_watch_holds_nothing_once_unwatched() {
        if !alone("a_watch_holds_nothing_once_unwatched") {
            return;
        }
        let repo = Repo::new("unwatched");
        let path = repo.path().to_string();
        let (mut app, events) = connected(&test_server());
        pinged(&mut app, &events);
        let before = settled();

        write_frame(
            &mut app,
            &Request::Watch {
                path: path.clone(),
                all: false,
            },
        )
        .unwrap();
        watching(&events);
        let once = settled();
        assert!(once.0 > before.0, "the watch holds no files");
        // Asked again, as on a new link or by a second view: no new watch.
        for _ in 0..5 {
            write_frame(
                &mut app,
                &Request::Watch {
                    path: path.clone(),
                    all: false,
                },
            )
            .unwrap();
        }
        pinged(&mut app, &events);
        open_again(once, "watched again");
        assert!(events.try_recv().is_err(), "a second watch was set up");

        write_frame(&mut app, &Request::Unwatch { path: path.clone() }).unwrap();
        open_again(before, "unwatched");

        // Unwatched while being set up: dropped once it's ready.
        write_frame(
            &mut app,
            &Request::Watch {
                path: path.clone(),
                all: false,
            },
        )
        .unwrap();
        write_frame(&mut app, &Request::Unwatch { path: path.clone() }).unwrap();
        watching(&events);
        open_again(before, "unwatched while set up");

        // A folder that isn't there: said to be removed, and no watcher.
        let missing = format!("{path}/missing");
        write_frame(
            &mut app,
            &Request::Watch {
                path: missing.clone(),
                all: false,
            },
        )
        .unwrap();
        loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::Removed { root } => {
                    assert_eq!(root, missing);
                    break;
                }
                Event::Watching { .. } => panic!("watching a folder that isn't there"),
                _ => {}
            }
        }
        open_again(before, "watching a folder that isn't there");

        // And watched again once unwatched.
        write_frame(&mut app, &Request::Watch { path, all: false }).unwrap();
        watching(&events);
        open_again(once, "watched again after unwatching");
    }

    /// All a client's files are followed by one watcher, which goes with the
    /// last of them, or with the client.
    #[cfg(target_os = "linux")]
    #[test]
    fn following_files_holds_nothing_once_let_go() {
        if !alone("following_files_holds_nothing_once_let_go") {
            return;
        }
        let repo = Repo::new("followed");
        let path = |name: &str| repo.0.join(name).to_string_lossy().into_owned();
        std::fs::create_dir(repo.0.join("deeper")).unwrap();
        let told = |events: &mpsc::Receiver<Event>, wanted: &str| loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::FilesChanged { paths } if paths.iter().any(|p| p == wanted) => return,
                Event::Error { message } => panic!("{message}"),
                _ => {}
            }
        };
        let (mut app, events) = connected(&test_server());
        pinged(&mut app, &events);
        let before = settled();
        let follow = |app: &mut UnixStream, paths: &[String]| {
            let paths = paths.to_vec();
            write_frame(app, &Request::FollowFiles { paths }).unwrap();
        };
        let (a, b, deeper) = (path("a.md"), path("b.md"), path("deeper/c.md"));
        follow(&mut app, std::slice::from_ref(&a));
        told(&events, &a);
        let once = settled();
        assert!(once.0 > before.0, "following holds no files");
        assert!(inotify_watches(&repo.0));
        follow(&mut app, &[a.clone(), b.clone(), deeper.clone()]);
        told(&events, &deeper);
        assert_eq!(settled(), once, "a watcher for each file");

        // The folder let go with the last file in it.
        follow(&mut app, std::slice::from_ref(&b));
        let deadline = Instant::now() + Duration::from_secs(5);
        while inotify_watches(&repo.0.join("deeper")) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!inotify_watches(&repo.0.join("deeper")), "still watched");
        assert!(inotify_watches(&repo.0));

        follow(&mut app, &[]);
        open_again(before, "none followed");
        follow(&mut app, std::slice::from_ref(&a));
        told(&events, &a);
        assert!(inotify_watches(&repo.0));
        app.shutdown(std::net::Shutdown::Both).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while inotify_watches(&repo.0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!inotify_watches(&repo.0), "followed after the client went");
    }

    /// A watch ends with its folder, as a worktree removed, without being
    /// told.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_watch_ends_with_its_folder() {
        if !alone("a_watch_ends_with_its_folder") {
            return;
        }
        let repo = Repo::new("removed");
        let (mut app, events) = connected(&test_server());
        pinged(&mut app, &events);
        let before = settled();
        for (name, all) in [("tree", false), ("everything", true)] {
            let folder = repo.0.join(name);
            std::fs::create_dir_all(folder.join("deeper")).unwrap();
            let path = folder.to_string_lossy().into_owned();
            write_frame(&mut app, &Request::Watch { path, all }).unwrap();
            watching(&events);
            assert!(open_now().0 > before.0, "the watch holds no files");
            std::fs::remove_dir_all(&folder).unwrap();
            open_again(before, &format!("{name} removed"));
        }

        // Moved away: what was watched isn't there.
        let folder = repo.0.join("moved");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.to_string_lossy().into_owned();
        write_frame(
            &mut app,
            &Request::Watch {
                path: path.clone(),
                all: false,
            },
        )
        .unwrap();
        watching(&events);
        std::fs::rename(&folder, repo.0.join("elsewhere")).unwrap();
        open_again(before, "moved away");

        // Made again there: watched again when asked.
        std::fs::create_dir_all(&folder).unwrap();
        write_frame(&mut app, &Request::Watch { path, all: false }).unwrap();
        watching(&events);
        assert!(open_now().0 > before.0, "not watched again");
    }

    /// A process's state and parent, from `/proc/<pid>/stat`.
    #[cfg(target_os = "linux")]
    fn state_and_parent(pid: u32) -> Option<(char, u32)> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // After the command's name, which may hold spaces and parentheses.
        let mut fields = stat[stat.rfind(')')? + 1..].split_whitespace();
        let state = fields.next()?.chars().next()?;
        let parent = fields.next()?.parse().ok()?;
        Some((state, parent))
    }

    /// The shell is reaped as soon as it exits, and the job it left is
    /// still ended with its session.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_shell_that_exits_is_reaped_while_its_job_holds_the_terminal() {
        let server = test_server();
        let (mut app, events) = connected(&server);
        // The job ignores the hangup the shell's exit sends, and keeps the
        // terminal open, as `sleep 1000 &` at a prompt does.
        let open = Request::PtyOpen {
            session: "left".into(),
            cwd: vec!["/".into()],
            command: Some(r#"sh -c "trap '' HUP; sleep 30 & exit 0""#.into()),
            env: Vec::new(),
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
            attach_only: false,
            owner: String::new(),
            take_over: false,
            record: None,
        };
        write_frame(&mut app, &open).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if let Ok(Event::PtyOpened { .. }) = events.recv_timeout(left) {
                break;
            }
        }
        let shell = (server.sessions.lock().unwrap().get("left"))
            .and_then(|s| s.pid)
            .unwrap();
        let ours = std::process::id();
        let zombie = || state_and_parent(shell) == Some(('Z', ours));
        let wait = |done: &dyn Fn() -> bool, secs| {
            let deadline = Instant::now() + Duration::from_secs(secs);
            while !done() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            done()
        };
        // Exited, reaped or not, after a login shell's profile.
        let exited = wait(&|| zombie() || state_and_parent(shell).is_none(), 10);
        let reaped = wait(&|| !zombie(), 2);
        // The job, still in the shell's session, which pins its pid.
        let job = tree::in_session(shell as libc::pid_t);
        end_sessions(&server, &["left".into()]);
        let ended = job.iter().all(|&(pid, _)| !tree::alive(pid));
        for &(pid, _) in &job {
            if tree::alive(pid) {
                // SAFETY: a signal to the job this test started.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
        assert!(exited, "the shell, {shell}, didn't exit");
        assert!(reaped, "the shell, {shell}, is left a zombie");
        assert!(!job.is_empty(), "the shell left no job");
        assert!(ended, "the job outlived its session");
    }
}
