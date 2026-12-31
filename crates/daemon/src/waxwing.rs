//! Waxwing sessions: `ridged` runs a `waxwing serve` for each, over pipes, and
//! is its host.
//!
//! - **The key** comes in the app's `WaxwingOpen` and goes to `waxwing` in its
//!   start line, on the pipe: never in an environment, a file or a log. Once
//!   written, `ridged` keeps no copy, so after `ridged` restarts a session
//!   waits for the app to open it again.
//! - **While no app is attached** the session goes on, and its view is kept:
//!   the transcript, the state and the reply streaming now. An app that
//!   attaches gets that as an `opened` event, then each change.
//! - **As its host,** `ridged` approves by policy (every call, for now),
//!   runs each command in a terminal of the run, kept as a command of the
//!   Commands tab is, and has no problems or view to give yet.
//!
//! `ridged` speaks Waxwing's messages (`waxwing-wire`, serde alone) and
//! nothing more of it: no network code, TLS or C comes with it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use proto::Event;
use waxwing_wire::{
    Decision, Entry, HostAnswer, HostRequest, Input, Output, Review, Start, State, wipe,
};

use crate::{Server, Started, builds, end_elsewhere, end_sessions, start_pty};

/// How long `waxwing` has to end once its input closes, before it's killed.
const GRACE: Duration = Duration::from_secs(3);

/// Why an app no longer shows a session: another opened it.
const TAKEN: &str = "Another Ridgerunner opened this session and shows it now. Send \
                     something here, or come back to this run, to show it here again.";

/// The most of what `waxwing` says on stderr that's kept, for why it ended.
const STDERR_KEPT: usize = 8 * 1024;

/// One session's `waxwing`, while it runs.
pub struct Agent {
    name: String,
    /// The run agent's conversation it is: an open for another one ends it.
    conversation: String,
    owner: String,
    pid: u32,
    /// Lines for its stdin, written in order by a thread of their own, as a
    /// write can block. Taken to close its input, which ends it.
    input: Mutex<Option<Sender<String>>>,
    view: Mutex<View>,
    /// Its requests being answered, by ID, with the terminal a command runs
    /// in once it's started. Withdrawn ones are taken out, unanswered.
    requests: Mutex<HashMap<u64, Option<String>>>,
    /// Ended on purpose, so its end isn't an error.
    stopping: AtomicBool,
    exited: (Mutex<bool>, Condvar),
}

/// What an app that attaches is told: the session as it stands.
#[derive(Default)]
struct View {
    /// The `opened` event, kept up to date: its entries and its state.
    opened: Option<waxwing_wire::Event>,
    /// The last request's usage, for the context shown, with the session's
    /// cost so far.
    usage: Option<waxwing_wire::Event>,
    /// The pieces of the reply streaming now, until it's saved.
    streaming: Vec<waxwing_wire::Event>,
    attached: Option<(u64, Sender<Event>)>,
}

impl View {
    /// The transcript's entries and state, once it's open.
    fn transcript(&mut self) -> Option<(&mut Vec<Entry>, &mut State)> {
        match &mut self.opened {
            Some(waxwing_wire::Event::Opened { entries, state, .. }) => Some((entries, state)),
            _ => None,
        }
    }

    /// Takes in an event, as the transcript it keeps.
    fn apply(&mut self, event: &waxwing_wire::Event) {
        use waxwing_wire::Event as E;
        match event {
            E::Opened { .. } => {
                self.opened = Some(event.clone());
                self.streaming.clear();
            }
            E::State { state: new } => {
                if let Some((_, state)) = self.transcript() {
                    *state = *new;
                }
            }
            E::Entry { entry } => {
                if let Some((entries, _)) = self.transcript() {
                    upsert(entries, entry.clone());
                }
                let id = &entry.id;
                (self.streaming).retain(|e| !matches!(e, E::Delta { entry, .. } if entry == id));
            }
            E::Hide { id } => {
                if let Some((entries, _)) = self.transcript() {
                    entries.retain(|e| e.id != *id);
                }
            }
            E::Delta { .. } => self.streaming.push(event.clone()),
            E::Usage { session_cost, .. } => {
                self.usage = Some(event.clone());
                if let Some(E::Opened { cost, .. }) = &mut self.opened {
                    *cost = *session_cost;
                }
            }
            E::TurnEnded { .. } => self.streaming.clear(),
            E::Accepted { .. } | E::Notice { .. } | E::Error { .. } => {}
        }
    }

    /// The events that tell an app the session as it stands.
    fn snapshot(&self) -> impl Iterator<Item = &waxwing_wire::Event> {
        (self.opened.iter())
            .chain(self.usage.iter())
            .chain(self.streaming.iter())
    }
}

/// Puts `entry` in place of the one with its ID, or after the rest.
fn upsert(entries: &mut Vec<Entry>, entry: Entry) {
    match entries.iter_mut().find(|e| e.id == entry.id) {
        Some(old) => *old = entry,
        None => entries.push(entry),
    }
}

fn json(event: &waxwing_wire::Event) -> String {
    serde_json::to_string(event).unwrap_or_default()
}

impl Agent {
    /// Whether `open` is answered by showing this session as it runs: it's
    /// the conversation asked for, and not to be started again, or it can't
    /// be yet, as a turn runs or waits on an approval.
    fn shows(&self, open: &proto::WaxwingOpen) -> bool {
        if self.conversation != open.conversation {
            return false;
        }
        let state = match &self.view.lock().unwrap().opened {
            Some(waxwing_wire::Event::Opened { state, .. }) => Some(*state),
            _ => None,
        };
        !open.restart || !matches!(state, Some(State::Idle | State::Interrupted))
    }

    /// Shows the session to a client: as it stands, then each change. Under
    /// the view's lock, so nothing is lost or sent twice. Only one app is
    /// shown it: one it was shown to before is told it ended, with why, so
    /// it doesn't wait on a turn whose events go elsewhere. That app takes
    /// it back when it opens it again.
    fn attach(&self, client: u64, tx: &Sender<Event>) {
        let mut view = self.view.lock().unwrap();
        for event in view.snapshot() {
            let _ = tx.send(Event::Waxwing {
                session: self.name.clone(),
                conversation: self.conversation.clone(),
                event: json(event),
            });
        }
        if let Some((before, told)) = view.attached.replace((client, tx.clone()))
            && before != client
        {
            let _ = told.send(Event::WaxwingEnded {
                session: self.name.clone(),
                conversation: self.conversation.clone(),
                error: Some(TAKEN.into()),
            });
        }
    }

    fn tell(&self, event: Event) {
        if let Some((_, tx)) = &self.view.lock().unwrap().attached {
            let _ = tx.send(event);
        }
    }

    fn send(&self, input: &Input) -> bool {
        let line = serde_json::to_string(input).unwrap_or_default();
        match &*self.input.lock().unwrap() {
            Some(to) => to.send(line).is_ok(),
            None => false,
        }
    }

    /// Ends it: its input closes, which cancels what it's doing and ends
    /// it, and it's killed if it hasn't ended in [`GRACE`]. Returns once
    /// it has.
    fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.input.lock().unwrap().take();
        let (lock, ended) = &self.exited;
        let exited = lock.lock().unwrap();
        let (exited, timeout) = ended
            .wait_timeout_while(exited, GRACE, |exited| !*exited)
            .unwrap();
        if timeout.timed_out() && !*exited {
            // SAFETY: kill(2) on its own child, not reaped yet: the reader
            // reaps it only after it has exited, and marks it so.
            unsafe { libc::kill(self.pid as libc::pid_t, libc::SIGKILL) };
            drop(ended.wait_while(exited, |exited| !*exited));
        }
    }

    /// The terminals of the commands it's running, for the caller to end
    /// as it ends. Its requests are taken with them, so a command whose
    /// terminal is still starting finds its request gone and ends its own.
    fn terminals(&self) -> Vec<String> {
        let mut requests = self.requests.lock().unwrap();
        requests.drain().filter_map(|(_, t)| t).collect()
    }
}

/// The run's prefix, `<workspace>#<run>`, from a session name in it.
fn run_prefix(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(run, _)| run)
}

/// The `waxwing` of build `build`, beside this `ridged`, where the app puts
/// it.
fn program(build: &str) -> Result<PathBuf, String> {
    if build.is_empty() || build.len() > 64 || !build.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("\"{build}\" isn't a build of waxwing"));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = (exe.parent())
        .unwrap_or(Path::new("/"))
        .join(format!("waxwing-{build}"));
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("waxwing-{build} isn't on this host"))
    }
}

/// `WaxwingOpen`: attaches to the session if it runs, else starts it,
/// unless it's only to attach.
pub fn open(server: &Arc<Server>, client: u64, tx: &Sender<Event>, open: Box<proto::WaxwingOpen>) {
    if attach(server, client, tx, &open) {
        return;
    }
    if open.attach_only {
        let _ = tx.send(Event::WaxwingEnded {
            session: open.session,
            conversation: open.conversation,
            error: None,
        });
        return;
    }
    let (server, tx) = (server.clone(), tx.clone());
    std::thread::spawn(move || match program(&open.build) {
        Ok(program) => start(&server, client, &tx, *open, &program),
        Err(error) => {
            let _ = tx.send(Event::WaxwingEnded {
                session: open.session.clone(),
                conversation: open.conversation.clone(),
                error: Some(error),
            });
        }
    });
}

/// Shows client `client` the session `name` if it runs, in conversation
/// `conversation`.
fn attach(server: &Server, client: u64, tx: &Sender<Event>, open: &proto::WaxwingOpen) -> bool {
    let agent = server.waxwing.lock().unwrap().get(&open.session).cloned();
    match agent {
        Some(agent) if agent.shows(open) => {
            agent.attach(client, tx);
            true
        }
        _ => false,
    }
}

/// Starts session `open.session` with `program`, unless it's started
/// meanwhile: then attaches to it. Off the client's thread: it asks other
/// builds' servers to end it there first, which can take a while.
pub(crate) fn start(
    server: &Arc<Server>,
    client: u64,
    tx: &Sender<Event>,
    open: proto::WaxwingOpen,
    program: &Path,
) {
    // A session another build's server runs, after an update, ends there:
    // two can't write one log, and Waxwing refuses a second.
    end_elsewhere(server, &open.owner, &open.session);
    let mut agents = server.waxwing.lock().unwrap();
    match agents.get(&open.session) {
        Some(agent) if agent.shows(&open) => {
            agent.attach(client, tx);
            return;
        }
        // The run's agent before this one, still running, or this one to
        // start again: it ends first.
        Some(_) => {
            let old: Vec<_> = agents.remove(&open.session).into_iter().collect();
            drop(agents);
            // Started again, it's the same conversation to the app, which
            // isn't told it ended.
            for agent in old.iter().filter(|a| a.conversation == open.conversation) {
                agent.view.lock().unwrap().attached = None;
            }
            let terminals = stop(old);
            end_sessions(server, &terminals);
            agents = server.waxwing.lock().unwrap();
            // Started meanwhile, by another open of this conversation.
            if let Some(agent) = agents.get(&open.session)
                && agent.conversation == open.conversation
            {
                agent.attach(client, tx);
                return;
            }
        }
        None => {}
    }
    match spawn(server, &open, program, Some((client, tx.clone()))) {
        Ok(agent) => {
            agents.insert(open.session.clone(), agent);
        }
        Err(error) => {
            let _ = tx.send(Event::WaxwingEnded {
                session: open.session.clone(),
                conversation: open.conversation.clone(),
                error: Some(error),
            });
        }
    }
}

fn spawn(
    server: &Arc<Server>,
    open: &proto::WaxwingOpen,
    program: &Path,
    attach: Option<(u64, Sender<Event>)>,
) -> Result<Arc<Agent>, String> {
    let mut child = Command::new(program)
        .arg("serve")
        .current_dir("/")
        .env_remove("RIDGE_SESSION")
        .env_remove("RIDGED")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("can't start {}: {e}", program.display()))?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    // The start line is the only one with the key, and it's wiped once
    // written.
    let mut line = serde_json::to_string(&Input::Start(Box::new(Start {
        session: open.conversation.clone(),
        dir: PathBuf::from(&open.dir),
        log: None,
        key: open.key.clone(),
        model: open.model.clone(),
        effort: open.effort,
        compact_at: open.compact_at,
        base_url: open.base_url.clone(),
    })))
    .unwrap_or_default();
    line.push('\n');
    let written = stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush());
    wipe(&mut line);
    if let Err(e) = written {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("waxwing didn't take its start: {e}"));
    }

    let (input, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for mut line in lines {
            line.push('\n');
            if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                break;
            }
        }
        // Dropped: its input closes.
    });
    let said = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 4096];
        let mut stderr = stderr;
        while let Ok(n) = stderr.read(&mut buffer) {
            if n == 0 {
                break;
            }
            kept.extend_from_slice(&buffer[..n]);
            let excess = kept.len().saturating_sub(STDERR_KEPT);
            kept.drain(..excess);
        }
        String::from_utf8_lossy(&kept).trim().to_string()
    });

    let agent = Arc::new(Agent {
        name: open.session.clone(),
        conversation: open.conversation.clone(),
        owner: open.owner.clone(),
        pid: child.id(),
        input: Mutex::new(Some(input)),
        view: Mutex::new(View {
            attached: attach,
            ..View::default()
        }),
        requests: Mutex::default(),
        stopping: AtomicBool::new(false),
        exited: (Mutex::new(false), Condvar::new()),
    });

    let (server, running) = (server.clone(), agent.clone());
    std::thread::spawn(move || {
        let agent = running;
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str::<Output>(&line) {
                Ok(output) => heard(&server, &agent, output),
                Err(e) => eprintln!("ridged: waxwing {}: unreadable line: {e}", agent.name),
            }
        }
        let status = child.wait();
        let said = said.join().unwrap_or_default();
        {
            let mut agents = server.waxwing.lock().unwrap();
            if agents
                .get(&agent.name)
                .is_some_and(|a| Arc::ptr_eq(a, &agent))
            {
                agents.remove(&agent.name);
            }
        }
        let terminals = agent.terminals();
        if !terminals.is_empty() {
            end_sessions(&server, &terminals);
        }
        let error = match status {
            _ if agent.stopping.load(Ordering::Relaxed) => None,
            Ok(status) if status.success() => None,
            Ok(status) if said.is_empty() => Some(format!("waxwing ended: {status}")),
            Ok(_) => Some(said),
            Err(e) => Some(e.to_string()),
        };
        {
            let (lock, ended) = &agent.exited;
            *lock.lock().unwrap() = true;
            ended.notify_all();
        }
        agent.tell(Event::WaxwingEnded {
            session: agent.name.clone(),
            conversation: agent.conversation.clone(),
            error,
        });
    });
    Ok(agent)
}

/// A line from `waxwing`.
fn heard(server: &Arc<Server>, agent: &Arc<Agent>, output: Output) {
    match output {
        Output::Event { event } => {
            let mut view = agent.view.lock().unwrap();
            view.apply(&event);
            if let Some((_, tx)) = &view.attached {
                let _ = tx.send(Event::Waxwing {
                    session: agent.name.clone(),
                    conversation: agent.conversation.clone(),
                    event: json(&event),
                });
            }
        }
        Output::Request { id, request } => {
            agent.requests.lock().unwrap().insert(id, None);
            let (server, agent) = (server.clone(), agent.clone());
            std::thread::spawn(move || {
                let answer = answer(&server, &agent, id, request);
                // Unless it was withdrawn meanwhile.
                if agent.requests.lock().unwrap().remove(&id).is_some() {
                    agent.send(&Input::Answer { id, answer });
                }
            });
        }
        Output::Withdraw { id } => {
            if let Some(Some(terminal)) = agent.requests.lock().unwrap().remove(&id) {
                let server = server.clone();
                std::thread::spawn(move || end_sessions(&server, &[terminal]));
            }
        }
    }
}

/// The host's answer to a request.
fn answer(server: &Arc<Server>, agent: &Agent, id: u64, request: HostRequest) -> HostAnswer {
    match request {
        // By policy: every call, until review comes.
        HostRequest::Review { .. } => HostAnswer::Review {
            review: Review::Allow,
        },
        HostRequest::Run { call, command, dir } => run(server, agent, id, &call, command, &dir),
        HostRequest::Problems { .. } => HostAnswer::Problems { text: None },
        HostRequest::Viewing => HostAnswer::Viewing { viewing: None },
    }
}

/// Runs a command in a terminal of the run, kept as a command of the
/// Commands tab is, and answers with its output once it ends.
fn run(
    server: &Arc<Server>,
    agent: &Agent,
    id: u64,
    call: &str,
    command: String,
    dir: &Path,
) -> HostAnswer {
    let call: String = (call.chars())
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let prefix = run_prefix(&agent.name);
    let terminal = format!("{prefix}/cmd-{call}");
    let (to, done) = mpsc::channel();
    let attached = agent.view.lock().unwrap().attached.clone();
    let started = start_pty(
        server,
        attached,
        Started {
            name: terminal.clone(),
            cwd: vec![dir.to_string_lossy().into_owned()],
            line: Some(command.clone()),
            env: Vec::new(),
            term: "xterm-256color".into(),
            size: (120, 40),
            owner: agent.owner.clone(),
            record: Some(proto::Record {
                run: prefix.into(),
                key: format!("waxwing-{call}"),
                name: "Waxwing".into(),
                line: command,
                port: None,
            }),
            capture: Some(to),
        },
    );
    if let Err(e) = started {
        return HostAnswer::Failed {
            message: format!("the terminal didn't start: {e}"),
        };
    }
    {
        let mut requests = agent.requests.lock().unwrap();
        match requests.get_mut(&id) {
            Some(slot) => *slot = Some(terminal.clone()),
            // Withdrawn, or waxwing ended, while it started.
            None => {
                drop(requests);
                end_sessions(server, std::slice::from_ref(&terminal));
            }
        }
    }
    agent.tell(Event::WaxwingCommand {
        session: agent.name.clone(),
        conversation: agent.conversation.clone(),
        call,
        terminal,
    });
    match done.recv() {
        Ok((code, output)) => HostAnswer::Ran {
            output,
            status: code.map(|c| c as i32),
        },
        Err(_) => HostAnswer::Failed {
            message: "the terminal ended without a result".into(),
        },
    }
}

/// `WaxwingInput`: passed on to the session's `waxwing`, if it's in that
/// conversation.
pub fn input(
    server: &Server,
    tx: &Sender<Event>,
    session: String,
    conversation: String,
    input: proto::WaxwingInput,
) {
    let agent = (server.waxwing.lock().unwrap().get(&session).cloned())
        .filter(|agent| agent.conversation == conversation);
    let input = match input {
        proto::WaxwingInput::Prompt { request, text } => Input::Prompt { request, text },
        proto::WaxwingInput::Resume => Input::Resume,
        proto::WaxwingInput::Cancel => Input::Cancel,
        proto::WaxwingInput::Approve {
            call,
            allow,
            reason,
        } => Input::Approve {
            call,
            decision: match allow {
                true => Decision::Allow,
                false => Decision::Deny { reason },
            },
        },
    };
    if !agent.is_some_and(|agent| agent.send(&input)) {
        let _ = tx.send(Event::WaxwingEnded {
            session,
            conversation,
            error: Some("Waxwing isn't running for this run: open it again".into()),
        });
    }
}

/// A client has gone: the sessions it was shown go on, detached.
pub fn detach(server: &Server, client: u64) {
    for agent in server.waxwing.lock().unwrap().values() {
        let mut view = agent.view.lock().unwrap();
        if view.attached.as_ref().is_some_and(|(c, _)| *c == client) {
            view.attached = None;
        }
    }
}

/// Ends the sessions named, returning once their `waxwing`s have, with the
/// terminals of the commands they were running, for the caller to end.
pub fn end(server: &Server, names: &[String]) -> Vec<String> {
    stop(take(server, names))
}

/// Takes the sessions named out of those running, so nothing attaches to
/// them, or ends them, by name again: for [`stop`] to end.
pub fn take(server: &Server, names: &[String]) -> Vec<Arc<Agent>> {
    let mut agents = server.waxwing.lock().unwrap();
    names.iter().filter_map(|n| agents.remove(n)).collect()
}

/// The processes of the sessions named, and the terminals of the commands
/// they're running, which end with them.
pub fn running(server: &Server, names: &[String]) -> (Vec<u32>, Vec<String>) {
    let agents = server.waxwing.lock().unwrap();
    let named: Vec<&Arc<Agent>> = names.iter().filter_map(|n| agents.get(n)).collect();
    let terminals = (named.iter())
        .flat_map(|a| {
            let requests = a.requests.lock().unwrap();
            requests.values().flatten().cloned().collect::<Vec<_>>()
        })
        .collect();
    (named.iter().map(|a| a.pid).collect(), terminals)
}

/// Ends sessions taken out, returning once their `waxwing`s have, with the
/// terminals of the commands they were running, for the caller to end.
pub fn stop(ended: Vec<Arc<Agent>>) -> Vec<String> {
    let terminals = ended.iter().flat_map(|a| a.terminals()).collect();
    let stopping: Vec<_> = (ended.into_iter())
        .map(|agent| std::thread::spawn(move || agent.stop()))
        .collect();
    for stop in stopping {
        let _ = stop.join();
    }
    terminals
}

/// For another build's server: ends session `name` of app `owner` if it
/// runs here and no app is attached; none if it isn't here.
pub fn end_detached(server: &Server, owner: &str, name: &str) -> Option<builds::Status> {
    let agent = server.waxwing.lock().unwrap().get(name).cloned()?;
    if owner.is_empty() || agent.owner != owner {
        return Some(builds::Status::Missing);
    }
    if agent.view.lock().unwrap().attached.is_some() {
        return Some(builds::Status::Attached);
    }
    let terminals = end(server, &[name.to_string()]);
    end_sessions(server, &terminals);
    Some(builds::Status::Ended)
}

/// Whether any session runs, so the server isn't idle.
pub fn any(server: &Server) -> bool {
    !server.waxwing.lock().unwrap().is_empty()
}

#[cfg(test)]
pub(crate) fn entries_of(server: &Server, name: &str) -> usize {
    let Some(agent) = server.waxwing.lock().unwrap().get(name).cloned() else {
        return 0;
    };
    let mut view = agent.view.lock().unwrap();
    view.transcript().map_or(0, |(entries, _)| entries.len())
}

#[cfg(test)]
pub(crate) fn state_of(server: &Server, name: &str) -> Option<State> {
    let agent = server.waxwing.lock().unwrap().get(name).cloned()?;
    let view = agent.view.lock().unwrap();
    match &view.opened {
        Some(waxwing_wire::Event::Opened { state, .. }) => Some(*state),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for `waxwing serve`: says how its key came, opens, and
    /// for each prompt runs the prompt's text as a command through its
    /// host, then says what came back. `hold` withdraws a command instead of
    /// waiting for it.
    const FAKE: &str = r#"
import json, os, sys
def out(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
def event(e):
    out({"type": "event", "event": e})
start = json.loads(sys.stdin.readline())
key = start["key"]
leaked = any(key in v for v in os.environ.values()) or any(key in a for a in sys.argv)
event({"kind": "notice", "text": "key %d leaked %s session %s" % (len(key), leaked, start["session"])})
entries = []
event({"kind": "opened", "session": start["session"], "dir": start["dir"], "model": "m",
       "effort": "medium", "compact_at": 1, "entries": entries, "state": "idle", "cost": 0})
n = 0
for line in sys.stdin:
    i = json.loads(line)
    if i["type"] != "prompt":
        continue
    n += 1
    event({"kind": "accepted", "request": i["request"]})
    event({"kind": "state", "state": "running"})
    event({"kind": "delta", "entry": "r%d" % n, "delta": {"type": "text", "text": "running"}})
    out({"type": "request", "id": n, "request": {"kind": "run", "call": "t%d" % n,
         "command": i["text"], "dir": start["dir"]}})
    if i["text"].startswith("hold"):
        out({"type": "withdraw", "id": n})
        answer = {"kind": "withdrawn"}
    else:
        answer = json.loads(sys.stdin.readline())["answer"]
    entry = {"id": "r%d" % n, "role": "agent", "at": 0,
             "blocks": [{"type": "text", "text": json.dumps(answer)}]}
    entries.append(entry)
    event({"kind": "entry", "entry": entry})
    event({"kind": "state", "state": "idle"})
    event({"kind": "turn_ended", "stop": {"reason": "done"}})
"#;

    struct Fake {
        dir: PathBuf,
        server: Arc<Server>,
    }

    impl Fake {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("ridged-waxwing-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("work")).unwrap();
            let program = dir.join("waxwing");
            std::fs::write(&program, format!("#!/usr/bin/env python3\n{FAKE}")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let server = Arc::new(Server::new("test", dir.join("sockets")));
            Fake { dir, server }
        }

        fn open(&self, client: u64) -> mpsc::Receiver<Event> {
            self.open_in(client, "c-1")
        }

        fn open_in(&self, client: u64, conversation: &str) -> mpsc::Receiver<Event> {
            let (tx, rx) = mpsc::channel();
            start(
                &self.server,
                client,
                &tx,
                self.message(conversation, false),
                &self.dir.join("waxwing"),
            );
            rx
        }

        fn message(&self, conversation: &str, attach_only: bool) -> proto::WaxwingOpen {
            proto::WaxwingOpen {
                session: "/w#1/agent".into(),
                conversation: conversation.into(),
                dir: self.dir.join("work").to_string_lossy().into_owned(),
                owner: "me".into(),
                build: "0".into(),
                key: waxwing_wire::Secret::new("not-a-real-key-7e1".into()),
                model: None,
                effort: None,
                compact_at: None,
                base_url: None,
                attach_only,
                restart: false,
            }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let names: Vec<String> = self
                .server
                .waxwing
                .lock()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            end_sessions(&self.server, &names);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Waxwing's events, until one `done` takes, within ten seconds.
    fn until(rx: &mpsc::Receiver<Event>, done: impl Fn(&Event) -> bool) -> Vec<Event> {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(event) => {
                    let stop = done(&event);
                    seen.push(event);
                    if stop {
                        return seen;
                    }
                }
                Err(_) => break,
            }
        }
        panic!("not in time; saw {seen:?}");
    }

    fn waxwing_event(e: &Event) -> Option<waxwing_wire::Event> {
        match e {
            Event::Waxwing { event, .. } => serde_json::from_str(event).ok(),
            _ => None,
        }
    }

    fn ended(e: &Event) -> bool {
        matches!(
            waxwing_event(e),
            Some(waxwing_wire::Event::TurnEnded { .. })
        )
    }

    fn prompt(fake: &Fake, text: &str) {
        let (tx, _) = mpsc::channel();
        let input = proto::WaxwingInput::Prompt {
            request: "r".into(),
            text: text.into(),
        };
        input_to(&fake.server, &tx, input);
    }

    fn input_to(server: &Server, tx: &Sender<Event>, input: proto::WaxwingInput) {
        super::input(server, tx, "/w#1/agent".into(), "c-1".into(), input);
    }

    #[test]
    fn an_attach_only_open_starts_nothing_but_shows_one_running() {
        let fake = Fake::new("attach-only");
        let (tx, rx) = mpsc::channel();
        open(&fake.server, 1, &tx, Box::new(fake.message("c-1", true)));
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::WaxwingEnded {
                session,
                conversation,
                error,
            } => {
                assert_eq!(session, "/w#1/agent");
                assert_eq!(conversation, "c-1");
                assert_eq!(error, None);
            }
            other => panic!("{other:?}"),
        }
        assert!(!any(&fake.server));

        let started = fake.open(1);
        until(&started, |e| {
            matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }))
        });
        let (tx, rx) = mpsc::channel();
        open(&fake.server, 2, &tx, Box::new(fake.message("c-1", true)));
        until(&rx, |e| {
            matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }))
        });
    }

    #[test]
    fn the_key_goes_over_the_pipe_and_a_command_runs_in_a_terminal_of_the_run() {
        let fake = Fake::new("run");
        let rx = fake.open(1);
        let opened = until(&rx, |e| {
            matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }))
        });
        let said = opened.iter().find_map(|e| match waxwing_event(e) {
            Some(waxwing_wire::Event::Notice { text }) => Some(text),
            _ => None,
        });
        assert_eq!(said.unwrap(), "key 18 leaked False session c-1");

        prompt(&fake, "printf 'made %s' here; exit 3");
        let seen = until(&rx, ended);
        let terminal = seen.iter().find_map(|e| match e {
            Event::WaxwingCommand { call, terminal, .. } => Some((call.clone(), terminal.clone())),
            _ => None,
        });
        assert_eq!(terminal, Some(("t1".into(), "/w#1/cmd-t1".into())));
        assert!(
            seen.iter()
                .any(|e| matches!(e, Event::PtyOpened { session, .. } if session == "/w#1/cmd-t1")),
            "the app is shown the terminal"
        );
        let answer = seen.iter().find_map(|e| match waxwing_event(e) {
            Some(waxwing_wire::Event::Entry { entry }) => Some(entry),
            _ => None,
        });
        let waxwing_wire::Block::Text { text } = &answer.unwrap().blocks[0] else {
            panic!()
        };
        let answer: HostAnswer = serde_json::from_str(text).unwrap();
        let HostAnswer::Ran { output, status } = answer else {
            panic!("{answer:?}")
        };
        assert!(output.contains("made here"), "{output:?}");
        assert_eq!(status, Some(3));
        assert_eq!(state_of(&fake.server, "/w#1/agent"), Some(State::Idle));
    }

    #[test]
    fn an_app_that_attaches_gets_the_session_as_it_stands() {
        let fake = Fake::new("attach");
        let rx = fake.open(1);
        prompt(&fake, "true");
        until(&rx, ended);
        detach(&fake.server, 1);
        // A turn with no app attached: the session goes on, and is kept.
        prompt(&fake, "printf second");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while entries_of(&fake.server, "/w#1/agent") < 2 {
            assert!(std::time::Instant::now() < deadline, "the turn never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The first command's terminal may still say it ended: it was the
        // app's to see. Waxwing's events went nowhere.
        assert!(
            !rx.try_iter().any(|e| matches!(e, Event::Waxwing { .. })),
            "nothing of Waxwing's went to the app that left"
        );
        let (tx, again) = mpsc::channel();
        assert!(attach(&fake.server, 2, &tx, &fake.message("c-1", false)));
        assert!(
            !attach(&fake.server, 2, &tx, &fake.message("c-9", false)),
            "another conversation"
        );
        let Some(waxwing_wire::Event::Opened { entries, state, .. }) =
            waxwing_event(&again.recv_timeout(Duration::from_secs(5)).unwrap())
        else {
            panic!("not opened first")
        };
        assert_eq!(state, State::Idle);
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn an_app_cut_off_by_another_is_told_and_hears_no_more() {
        let fake = Fake::new("taken");
        let first = fake.open(1);
        until(&first, |e| {
            matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }))
        });
        let second = fake.open(2);
        let told = until(&first, |e| matches!(e, Event::WaxwingEnded { .. }));
        assert!(matches!(
            told.last(),
            Some(Event::WaxwingEnded { error: Some(why), conversation, .. })
                if why == TAKEN && conversation == "c-1"
        ));
        // The session goes on, shown to the second app alone.
        prompt(&fake, "true");
        until(&second, ended);
        assert!(
            !first.try_iter().any(|e| matches!(e, Event::Waxwing { .. })),
            "nothing more went to the first app"
        );
        // Opened again by the same app, it's told nothing.
        let again = fake.open(2);
        until(&again, |e| {
            matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }))
        });
        assert!(
            !second
                .try_iter()
                .any(|e| matches!(e, Event::WaxwingEnded { .. }))
        );
    }

    #[test]
    fn a_withdrawn_command_ends_and_goes_unanswered() {
        let fake = Fake::new("withdraw");
        let rx = fake.open(1);
        prompt(&fake, "hold; sleep 100");
        let seen = until(&rx, ended);
        let answer = seen.iter().find_map(|e| match waxwing_event(e) {
            Some(waxwing_wire::Event::Entry { entry }) => Some(entry),
            _ => None,
        });
        let waxwing_wire::Block::Text { text } = &answer.unwrap().blocks[0] else {
            panic!()
        };
        assert!(text.contains("withdrawn"));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while fake
            .server
            .sessions
            .lock()
            .unwrap()
            .contains_key("/w#1/cmd-t1")
        {
            assert!(
                std::time::Instant::now() < deadline,
                "the command still runs"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn ending_a_session_ends_its_waxwing_and_input_then_says_so() {
        let fake = Fake::new("end");
        let rx = fake.open(1);
        until(&rx, |e| {
            matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }))
        });
        let pid = fake.server.waxwing.lock().unwrap()["/w#1/agent"].pid;
        end_sessions(&fake.server, &["/w#1/agent".to_string()]);
        assert!(!crate::tree::alive(pid as libc::pid_t));
        assert!(!any(&fake.server));
        let (tx, said) = mpsc::channel();
        input_to(&fake.server, &tx, proto::WaxwingInput::Cancel);
        assert!(matches!(
            said.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::WaxwingEnded { error: Some(_), .. }
        ));
    }

    #[test]
    fn a_new_conversation_ends_the_old_one_and_starts_afresh() {
        let fake = Fake::new("again");
        let opened =
            |e: &Event| matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }));
        let first = fake.open_in(1, "c-1");
        until(&first, opened);
        let second = fake.open_in(1, "c-2");
        let seen = until(&second, opened);
        let Some(waxwing_wire::Event::Opened { session, .. }) = seen
            .iter()
            .filter_map(waxwing_event)
            .find(|e| matches!(e, waxwing_wire::Event::Opened { .. }))
        else {
            panic!("{seen:?}")
        };
        assert_eq!(session, "c-2");
        // Each event says which conversation it's from, so the app can tell
        // the old one's last from the new one's.
        assert!(seen.iter().all(|e| match e {
            Event::Waxwing { conversation, .. } => conversation == "c-2",
            _ => true,
        }));
        let gone = until(&first, |e| matches!(e, Event::WaxwingEnded { .. }));
        assert!(matches!(
            gone.last(),
            Some(Event::WaxwingEnded { error: None, conversation, .. }) if conversation == "c-1"
        ));
        assert_eq!(
            fake.server.waxwing.lock().unwrap()["/w#1/agent"].conversation,
            "c-2"
        );

        // Input for the old conversation doesn't reach the new one.
        let (tx, rx) = mpsc::channel();
        let input = proto::WaxwingInput::Prompt {
            request: "r".into(),
            text: "true".into(),
        };
        super::input(&fake.server, &tx, "/w#1/agent".into(), "c-1".into(), input);
        assert!(matches!(
            rx.try_recv(),
            Ok(Event::WaxwingEnded { error: Some(_), conversation, .. }) if conversation == "c-1"
        ));
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !second.try_iter().any(|e| ended(&e)),
            "the new conversation took no turn"
        );
    }

    #[test]
    fn a_restart_starts_the_conversation_again_with_the_new_key() {
        let fake = Fake::new("restart");
        let opened =
            |e: &Event| matches!(waxwing_event(e), Some(waxwing_wire::Event::Opened { .. }));
        let notice = |seen: &[Event]| {
            seen.iter()
                .filter_map(waxwing_event)
                .find_map(|e| match e {
                    waxwing_wire::Event::Notice { text } => Some(text),
                    _ => None,
                })
                .unwrap_or_default()
        };
        let first = fake.open(1);
        let seen = until(&first, opened);
        assert!(notice(&seen).starts_with("key 18 "), "{seen:?}");
        let old_pid = fake.server.waxwing.lock().unwrap()["/w#1/agent"].pid;

        // Without asking for it, an open shows the session as it runs.
        let (tx, again) = mpsc::channel();
        let mut message = fake.message("c-1", false);
        message.key = waxwing_wire::Secret::new("new-key".into());
        start(
            &fake.server,
            1,
            &tx,
            message.clone(),
            &fake.dir.join("waxwing"),
        );
        until(&again, opened);
        assert_eq!(
            fake.server.waxwing.lock().unwrap()["/w#1/agent"].pid,
            old_pid
        );

        // Asked, it starts again, the same conversation, with the new key.
        message.restart = true;
        let (tx, restarted) = mpsc::channel();
        start(&fake.server, 1, &tx, message, &fake.dir.join("waxwing"));
        let seen = until(&restarted, opened);
        assert!(
            notice(&seen).starts_with("key 7 leaked False session c-1"),
            "{seen:?}"
        );
        assert_ne!(
            fake.server.waxwing.lock().unwrap()["/w#1/agent"].pid,
            old_pid
        );
        // The app isn't told the old one ended: to it, nothing did.
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !(first.try_iter().chain(again.try_iter()))
                .any(|e| matches!(e, Event::WaxwingEnded { .. })),
        );
        // And it takes prompts.
        prompt(&fake, "hold");
        until(&restarted, ended);
    }

    #[test]
    fn a_run_is_its_sessions_prefix() {
        assert_eq!(run_prefix("/srv/api#3/agent"), "/srv/api#3");
    }

    #[test]
    fn only_a_build_beside_ridged_runs() {
        assert!(program("../../bin/sh").is_err());
        assert!(program("").is_err());
        assert!(
            program("0123456789abcdef")
                .unwrap_err()
                .contains("isn't on this host")
        );
    }

    fn entry(id: &str, text: &str) -> Entry {
        Entry {
            id: id.into(),
            role: waxwing_wire::Role::Agent,
            at: 0,
            blocks: vec![waxwing_wire::Block::Text { text: text.into() }],
            steer: false,
        }
    }

    #[test]
    fn the_view_is_the_transcript_as_it_stands() {
        use waxwing_wire::Event as E;
        let mut view = View::default();
        view.apply(&E::Opened {
            session: "s".into(),
            dir: "/w".into(),
            model: "m".into(),
            effort: waxwing_wire::Effort::Medium,
            compact_at: 1,
            entries: vec![entry("a", "one")],
            state: State::Idle,
            cost: 0.01,
        });
        view.apply(&E::State {
            state: State::Running,
        });
        view.apply(&E::Delta {
            entry: "b".into(),
            delta: waxwing_wire::Delta::Text { text: "tw".into() },
        });
        // Mid-reply: the pieces so far go with it.
        assert_eq!(view.snapshot().count(), 2);
        view.apply(&E::Entry {
            entry: entry("b", "two"),
        });
        view.apply(&E::Entry {
            entry: entry("a", "one, changed"),
        });
        view.apply(&E::Hide { id: "x".into() });
        let shown: Vec<_> = view.snapshot().collect();
        assert_eq!(shown.len(), 1, "the reply's pieces go once it's saved");
        let E::Opened { entries, state, .. } = shown[0] else {
            panic!()
        };
        assert_eq!(*state, State::Running);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0], entry("a", "one, changed"));
        view.apply(&E::Hide { id: "a".into() });
        let Some(E::Opened { entries, .. }) = &view.opened else {
            panic!()
        };
        assert_eq!(entries.len(), 1);

        // The session's cost, as the last request's usage gives it.
        let usage = waxwing_wire::Usage {
            input: 1,
            output: 1,
            cache_read: 0,
            cache_write: 0,
            context: 2,
            cost: Some(0.002),
        };
        view.apply(&E::Usage {
            usage,
            session_cost: 0.012,
        });
        let Some(E::Opened { cost, .. }) = &view.opened else {
            panic!()
        };
        assert_eq!(*cost, 0.012);
    }
}
