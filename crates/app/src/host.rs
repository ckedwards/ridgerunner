//! A host: this machine, an SSH host or a container, reached through its
//! `ridged`. Every workspace there shares its link. The link is replaced when
//! it breaks; it's pinged too, and only said to be slow when it goes quiet,
//! unless it stays silent long enough to give up on (see [`crate::status`]).
//! Terminal sessions live in `ridged`, so they attach again as they were.

use crate::link::{Daemon, Delivery, Hop, Link, Sender, Target};
use crate::status::{self, Health, LinkStatus, Quiet, Who};
use crate::waxwing::{self, WaxwingView};
use crate::workspace::AgentKind;
use futures::{StreamExt, channel::mpsc};
use gpui::{App, AppContext, Context, Entity};
use proto::{AgentState, Container, Event, Place, Request};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use term::{Colors, Pty, TerminalView};
use waxwing_wire::Secret;

/// How often the link is pinged. How long without an answer counts as slow,
/// and as gone, is in [`crate::status`].
const PING: Duration = Duration::from_secs(1);

/// What arrives from the threads that connect and read links. Each link has
/// a generation, so a late word from a replaced one is ignored.
enum Message {
    Connected(u64, Link),
    Failed(u64, String),
    Delivery(u64, Delivery),
}

pub enum LinkState {
    Connecting {
        attempt: u32,
        last_error: Option<String>,
    },
    Up {
        link: Link,
        last_pong: Instant,
        rtt: Option<Duration>,
    },
}

/// What a request's answer is handed to, once it arrives.
type Then<T> = Box<dyn FnOnce(T, &mut App)>;

/// What an answer that can be an error is handed to.
type Answer<T> = Then<Result<T, String>>;

/// Who waits on changes moved or discarded.
enum StraysAnswer {
    Moved(Answer<String>),
    PutBack(Answer<()>),
}

/// What's told once something waited on is done.
type Done = Box<dyn FnOnce(&mut App)>;

/// A repository's local branches, newest first, and the one checked out.
pub struct Branches {
    pub current: Option<String>,
    pub list: Vec<String>,
    /// The remotes' branches, as `origin/fix`.
    pub remote: Vec<String>,
    pub worktrees: Vec<proto::Worktree>,
}

/// A terminal session in `ridged`, and the view that shows it.
pub struct Session {
    pty: Arc<SessionPty>,
    pub view: Entity<TerminalView>,
    cwd: Vec<String>,
    command: Option<String>,
    env: Vec<(String, String)>,
    /// The program ended, with its exit code if it had one.
    pub exited: Option<Option<u32>>,
    /// The agent's last reported state, and when it entered it: a repeated
    /// report keeps the time.
    pub agent: Option<(AgentState, Instant)>,
    /// What the agent is doing, in a line, as its hooks last said.
    pub doing: Option<String>,
    /// Only attach to it, starting nothing, until it is woken.
    attach_only: bool,
    /// `ridged` had no such session to attach to: it starts when woken.
    pub asleep: bool,
    /// Still in another build's `ridged`, as after an update: shown from
    /// there until restarted here with [`Host::restart_here`].
    pub elsewhere: Option<Elsewhere>,
    /// Being restarted here: ended in the other build's `ridged` first.
    take_over: bool,
    /// A command of the Commands tab: started once, and only attached to
    /// after, as starting it again would run it again.
    record: Option<proto::Record>,
}

/// A session still in another build's `ridged`, as that one says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elsewhere {
    /// Its agent's state there.
    pub agent: Option<AgentState>,
    /// It takes what's typed into it, and its size, passed on to there; else
    /// it's read only, as in a build from before that could.
    pub input: bool,
}

/// A Waxwing session in `ridged`, and the view that draws it.
pub struct Native {
    pub view: Entity<WaxwingView>,
    /// The worktree.
    dir: String,
    /// The run agent's conversation: Waxwing's ID for the session.
    conversation: String,
    /// Only attach to it, starting nothing, until it is woken.
    attach_only: bool,
    /// `ridged` doesn't run it: it starts when woken.
    pub asleep: bool,
    /// `ridged` has shown it, on this link: what's sent to it goes now.
    opened: bool,
    /// What's sent to it before then, sent once it has opened.
    queued: Vec<proto::WaxwingInput>,
    /// What it starts with, from Waxwing's config here, the key among
    /// them: read once, and kept only in memory, for a start on a new link.
    start: Option<waxwing::Start>,
    /// The config and key are being read.
    reading: bool,
    /// Waxwing's settings changed since it started: before its next prompt
    /// it starts again with them, keeping its conversation.
    restart: bool,
    /// The agent's state, as its events give it, and since when.
    pub agent: Option<(AgentState, Instant)>,
}

/// A Waxwing session ran a command in terminal session `terminal`: for
/// the Commands tab, which shows it.
pub struct CommandStarted {
    pub terminal: String,
}

impl gpui::EventEmitter<CommandStarted> for Host {}

/// A session ended, or wasn't there to attach to: for the Commands tab,
/// which reads how its commands ended from `ridged`.
pub struct SessionEnded {
    pub session: String,
}

impl gpui::EventEmitter<SessionEnded> for Host {}

/// An agent's conversation changed, as its hooks report: a new one, or
/// another after `/clear`.
pub struct ConversationChanged {
    pub session: String,
    pub conversation: String,
}

impl gpui::EventEmitter<ConversationChanged> for Host {}

/// An agent's state changed while the app was attached: to `state`, in the
/// session named.
pub struct AgentChanged {
    pub session: String,
    pub state: AgentState,
}

impl gpui::EventEmitter<AgentChanged> for Host {}

/// The agent in that session moved into another worktree of its
/// repository, at `worktree`, as its hooks report, which has `branch`
/// checked out, none when its HEAD is detached; `related` when that branch
/// is on one line of history with the one the agent started on.
pub struct AgentMoved {
    pub session: String,
    pub worktree: String,
    pub branch: Option<String>,
    pub related: bool,
}

impl gpui::EventEmitter<AgentMoved> for Host {}

/// A folder watched with [`Host::watch`] is gone, as when its worktree was
/// removed; its watchers are dropped.
pub struct FolderRemoved {
    pub path: String,
}

impl gpui::EventEmitter<FolderRemoved> for Host {}

/// An agent's tool, from `ridged mcp` in its session, for the app to
/// run and answer with [`Host::answer_tool`].
pub struct ToolCall {
    pub session: String,
    pub call: u64,
    pub tool: String,
    pub arguments: String,
}

impl gpui::EventEmitter<ToolCall> for Host {}

pub struct Host {
    pub target: Target,
    daemon: Arc<Daemon>,
    /// This app, by the id in its state file: its sessions are its own, and
    /// another app's aren't shown from another build's `ridged`.
    owner: String,
    tx: mpsc::UnboundedSender<Message>,
    generation: u64,
    pub link: LinkState,
    sessions: HashMap<String, Session>,
    /// Waxwing's sessions, by name, as terminals are.
    waxwing: HashMap<String, Native>,
    /// The build of the `waxwing` beside the `ridged` last reached.
    waxwing_build: Option<String>,
    /// Each workspace folder's branch, from `git status`; `None` when
    /// detached or not a repository.
    branches: HashMap<String, Option<String>>,
    /// The `gh stack` stack of each of those folders' branch; `None` for a
    /// branch in no stack.
    stacks: HashMap<String, Option<proto::Stack>>,
    /// The stack on GitHub of a folder's branch that's in none here, as last
    /// asked: the branch, and the stack's branches from the bottom.
    remote_stacks: HashMap<String, (String, Vec<String>)>,
    /// How each lookout here stands, by its agent's session: said again on
    /// each new link.
    lookouts: HashMap<String, proto::Lookout>,
    /// Moves along a stack waiting on their answers, by folder.
    wanted_moves: HashMap<String, Answer<()>>,
    /// New branches' names waiting on their answers, by folder.
    wanted_names: HashMap<String, Answer<String>>,
    /// Changes in a lookout's checkout being moved or discarded, by folder.
    /// Sent once, never again on a new connection.
    wanted_strays: HashMap<String, StraysAnswer>,
    /// Changes to a pull request's auto-merge waiting on their answers, by
    /// folder. Sent once, never again on a new connection.
    wanted_auto_merges: HashMap<String, Answer<proto::AutoMerged>>,
    /// `gh` on this host, for each folder's repository, as last asked.
    gh: HashMap<String, proto::GhStatus>,
    /// Requests waiting on their answers.
    wanted_branches: HashMap<String, Vec<Answer<Branches>>>,
    wanted_probes: HashMap<String, Vec<Answer<Place>>>,
    /// The agents installed here, by command, once `ridged` has said.
    agents: Option<Vec<String>>,
    wanted_worktrees: HashMap<(String, String), Answer<String>>,
    wanted_containers: HashMap<String, Vec<(Request, Answer<Container>)>>,
    wanted_dirty: HashMap<String, Vec<Answer<usize>>>,
    /// Removals asked for, by `worktree:<path>` or `container:<id>`.
    wanted_removals: HashMap<String, Answer<()>>,
    /// Branches being deleted, by repository and name.
    wanted_deletes: HashMap<(String, String), Answer<Option<String>>>,
    /// Sessions being ended, waited on: by the number their request gave.
    wanted_ends: HashMap<u64, Done>,
    next_end: u64,
    /// Stopped for good: its container is gone.
    stopped: bool,
    /// Connected at least once, so a failure since is a reconnect.
    ever_up: bool,
    /// Questions with one answer each, by [`answer_key`], with the request
    /// to ask again on a new link: they're reads, so asking twice is
    /// harmless.
    asked: HashMap<String, (Request, Vec<Then<Event>>)>,
    /// Folders watched, each with who to tell when something in it changes,
    /// by [`Host::listen`]'s id. A folder no one listens to isn't here.
    watched: HashMap<String, Vec<(u64, Listener)>>,
    /// Files followed on their own, the same way ([`Host::follow`]).
    followed: HashMap<String, Vec<(u64, Listener)>>,
    next_listener: u64,
}

/// Told of each batch of changes in a watched folder, or to a file
/// followed.
type Listener = std::rc::Rc<dyn Fn(&mut App)>;

fn tell(listeners: Option<&Vec<(u64, Listener)>>, cx: &mut Context<Host>) {
    for (_, on_change) in listeners.into_iter().flatten() {
        let on_change = on_change.clone();
        cx.defer(move |cx| on_change(cx));
    }
}

/// The key a question and its answer share.
fn answer_key(event: &Event) -> Option<String> {
    Some(match event {
        Event::Changes { path, mode, .. } => format!("changes {mode:?} {path}"),
        Event::Children { path, folder, .. } => format!("children {path}\0{folder}"),
        Event::FileDiff { path, file, .. } => format!("diff {path}\0{file}"),
        Event::FileRead { path, .. } => format!("read {path}"),
        Event::FileBytes { path, unless, .. } => format!("bytes {path}\0{unless:?}"),
        Event::CanShow { path, text, .. } => format!("can show {path}\0{text}"),
        Event::FileFound { path, .. } => format!("find {path}"),
        Event::SessionCwd { session, .. } => format!("cwd {session}"),
        Event::ShellWorktree { session, path, .. } => format!("shell worktree {session}\0{path}"),
        Event::FileWritten { path, .. } => format!("write {path}"),
        Event::FileCreated { path, .. } => format!("create {path}"),
        Event::PullRequest { path, .. } => format!("pr {path}"),
        Event::StackPullRequests { path, .. } => format!("stack prs {path}"),
        Event::MergeOptions { path, .. } => format!("merge options {path}"),
        Event::DirListing { path, .. } => format!("ls {path}"),
        Event::Fetched { path, .. } => format!("fetch {path}"),
        Event::KeptCurrent { path, .. } => format!("current {path}"),
        Event::Strays { path, .. } => format!("strays {path}"),
        Event::BranchState { path, branch, .. } => format!("merged {path}\0{branch}"),
        Event::Containers { .. } => "containers".into(),
        Event::ProjectFiles { path, .. } => format!("project {path}"),
        Event::CommandHistory { run, .. } => format!("history {run}"),
        Event::CommandOutput { path, .. } => format!("output {path}"),
        Event::FreePort { port, next, .. } => format!("port {port} {next}"),
        Event::SyncState { path, .. } => format!("sync {path}"),
        Event::AgentModel {
            agent,
            conversation,
            ..
        } => format!("model {agent} {conversation}"),
        Event::FailedChecks { path, .. } => format!("failed checks {path}"),
        Event::ReviewThreads { path, url, .. } => format!("threads {path} {url}"),
        _ => return None,
    })
}

impl Host {
    pub fn new(target: Target, daemon: Arc<Daemon>, owner: String, cx: &mut Context<Self>) -> Self {
        let mut host = Self::unconnected(target, daemon, owner, cx);
        host.connect(Duration::ZERO);
        host
    }

    /// A host that hasn't started connecting. Tests use one: connecting
    /// starts a thread, which their deterministic scheduler can't follow.
    pub(crate) fn unconnected(
        target: Target,
        daemon: Arc<Daemon>,
        owner: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let (tx, mut rx) = mpsc::unbounded::<Message>();
        cx.spawn(async move |this, cx| {
            while let Some(message) = rx.next().await {
                if this
                    .update(cx, |host, cx| host.handle(message, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        // The pinger, which also notices a link that has gone quiet.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PING).await;
                if this.update(cx, |host, cx| host.tick(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        Self {
            target,
            daemon,
            tx,
            generation: 0,
            link: LinkState::Connecting {
                attempt: 0,
                last_error: None,
            },
            owner,
            sessions: HashMap::new(),
            waxwing: HashMap::new(),
            waxwing_build: None,
            branches: HashMap::new(),
            stacks: HashMap::new(),
            remote_stacks: HashMap::new(),
            lookouts: HashMap::new(),
            wanted_moves: HashMap::new(),
            wanted_names: HashMap::new(),
            wanted_strays: HashMap::new(),
            wanted_auto_merges: HashMap::new(),
            gh: HashMap::new(),
            wanted_branches: HashMap::new(),
            wanted_probes: HashMap::new(),
            agents: None,
            wanted_worktrees: HashMap::new(),
            wanted_containers: HashMap::new(),
            wanted_dirty: HashMap::new(),
            wanted_removals: HashMap::new(),
            wanted_deletes: HashMap::new(),
            wanted_ends: HashMap::new(),
            next_end: 0,
            stopped: false,
            ever_up: false,
            asked: HashMap::new(),
            watched: HashMap::new(),
            followed: HashMap::new(),
            next_listener: 0,
        }
    }

    /// Says how the lookout stands whose agent is `session`: before the
    /// session opens, so its first call is held to it, and as it's locked
    /// and unlocked. None once its workspace closes.
    pub fn set_lookout(&mut self, session: String, lookout: Option<proto::Lookout>) {
        match &lookout {
            Some(l) if self.lookouts.get(&session) == Some(l) => return,
            Some(l) => self.lookouts.insert(session.clone(), l.clone()),
            None => self.lookouts.remove(&session),
        };
        self.send(Request::Lookout { session, lookout });
    }

    /// Whether the file or folder at `path` is in the checkout of a lookout
    /// that's locked, so the app writes nothing there. One in a run's
    /// worktree isn't, though the worktree may be inside the checkout.
    pub fn is_locked(&self, path: &str) -> bool {
        let locked = (self.lookouts.values())
            .filter(|l| l.locked)
            .map(|l| l.folder.as_str());
        in_locked(path, locked, self.branches.keys().map(String::as_str))
    }

    /// Starts a terminal session, in the first folder of `cwd` there is, or
    /// attaches to the one of that name if `ridged` still has it, and
    /// returns its view.
    // Each is a separate part of the session; a struct of them would serve
    // only this call.
    #[allow(clippy::too_many_arguments)]
    pub fn open_session(
        &mut self,
        name: String,
        cwd: Vec<String>,
        command: Option<String>,
        env: Vec<(String, String)>,
        attach_only: bool,
        record: Option<proto::Record>,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalView> {
        if let Some(session) = self.sessions.get(&name) {
            return session.view.clone();
        }
        let pty = Arc::new(SessionPty::new(name.clone(), self.sender()));
        let view = cx.new(|cx| TerminalView::new(pty.clone(), colors, cx).expect("terminal"));
        let session = Session {
            pty,
            view: view.clone(),
            cwd,
            command,
            env,
            exited: None,
            agent: None,
            doing: None,
            attach_only,
            asleep: false,
            elsewhere: None,
            take_over: false,
            record,
        };
        self.send_open(&name, &session);
        let mut session = session;
        session.attach_only |= session.record.is_some();
        self.sessions.insert(name, session);
        view
    }

    /// Opens Waxwing session `name` in the worktree `dir`, attaching to it
    /// if `ridged` runs it; else starting it, with the key from Waxwing's
    /// config here, unless it's `attach_only`: then it starts once woken.
    pub fn open_waxwing(
        &mut self,
        name: String,
        dir: String,
        conversation: String,
        attach_only: bool,
        cx: &mut Context<Self>,
    ) -> Entity<WaxwingView> {
        if let Some(native) = self.waxwing.get(&name)
            && native.conversation == conversation
        {
            return native.view.clone();
        }
        let host = cx.entity().downgrade();
        let view = cx.new(|cx| WaxwingView::new(name.clone(), host, cx));
        let native = Native {
            view: view.clone(),
            dir,
            conversation,
            attach_only,
            asleep: false,
            opened: false,
            queued: Vec::new(),
            start: None,
            reading: false,
            restart: false,
            agent: None,
        };
        self.waxwing.insert(name.clone(), native);
        self.open_native(&name, cx);
        view
    }

    pub fn waxwing(&self, name: &str) -> Option<&Native> {
        self.waxwing.get(name)
    }

    /// Asks `ridged` to show Waxwing session `name`: only if it runs, or
    /// started, with what Waxwing's config says, read first. On the next
    /// link if there's none.
    fn open_native(&mut self, name: &str, cx: &mut Context<Self>) {
        if !self.is_up() {
            return;
        }
        let Some(build) = self.waxwing_build.clone() else {
            if let Some(native) = self.waxwing.get_mut(name) {
                native.asleep = true;
                let why = "This app carries no Waxwing for this host's system.".to_string();
                native.view.update(cx, |v, cx| v.end(Some(why), cx));
            }
            return;
        };
        let owner = self.owner.clone();
        let Some(native) = self.waxwing.get_mut(name) else {
            return;
        };
        native.opened = false;
        let open = |start: Option<&waxwing::Start>| proto::WaxwingOpen {
            session: name.into(),
            conversation: native.conversation.clone(),
            dir: native.dir.clone(),
            owner,
            build,
            key: (start.map(|s| s.key.clone())).unwrap_or_else(|| Secret::new(String::new())),
            model: start.and_then(|s| s.model.clone()),
            effort: start.and_then(|s| s.effort),
            compact_at: start.and_then(|s| s.compact_at),
            base_url: start.and_then(|s| s.base_url.clone()),
            attach_only: start.is_none(),
            restart: start.is_some() && native.restart,
        };
        let request = match (&native.start, native.attach_only, native.reading) {
            (_, true, _) => open(None),
            (Some(start), false, _) => open(Some(start)),
            (None, false, true) => return,
            (None, false, false) => {
                native.reading = true;
                let name = name.to_string();
                cx.spawn(async move |this, cx| {
                    let read = cx.background_spawn(async { waxwing::start() }).await;
                    let _ = this.update(cx, |host, cx| host.read_start(&name, read, cx));
                })
                .detach();
                return;
            }
        };
        if request.restart {
            native.restart = false;
        }
        self.send(Request::WaxwingOpen(Box::new(request)));
    }

    /// Waxwing's settings changed: each session reads them again, and one
    /// running starts again with them before its next prompt.
    pub fn waxwing_settings_changed(&mut self) {
        for native in self.waxwing.values_mut() {
            native.start = None;
            native.restart = native.opened;
        }
    }

    /// Waxwing's config and key, read for session `name`: it starts, or
    /// says plainly why it can't, and tries again when woken.
    fn read_start(
        &mut self,
        name: &str,
        read: Result<waxwing::Start, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(native) = self.waxwing.get_mut(name) else {
            return;
        };
        native.reading = false;
        match read {
            Ok(start) => {
                native.start = Some(start);
                self.open_native(name, cx);
            }
            Err(why) => {
                native.asleep = true;
                native.queued.clear();
                native.view.update(cx, |v, cx| v.end(Some(why), cx));
            }
        }
    }

    /// Sends Waxwing session `name` the user's input, or keeps it until
    /// the session has opened, starting it if it isn't running.
    pub fn waxwing_input(
        &mut self,
        name: &str,
        input: proto::WaxwingInput,
        cx: &mut Context<Self>,
    ) {
        let up = self.is_up();
        let Some(native) = self.waxwing.get_mut(name) else {
            return;
        };
        // A prompt after the settings changed goes once the session has
        // started again with them; it's resent then, as one not taken is.
        let new_turn = matches!(
            input,
            proto::WaxwingInput::Prompt { .. } | proto::WaxwingInput::Resume
        );
        if native.restart && native.opened && up && new_turn {
            native.opened = false;
            native.queued.push(input);
            self.open_native(name, cx);
            return;
        }
        if native.opened && up {
            let conversation = native.conversation.clone();
            self.send(Request::WaxwingInput {
                session: name.into(),
                conversation,
                input,
            });
            return;
        }
        native.queued.push(input);
        self.wake(name, cx);
    }

    /// Stops a session's program, keeping it until `ridged` says it ended:
    /// a command, whose end the Commands tab shows.
    pub fn stop_session(&mut self, name: &str) {
        if self.sessions.contains_key(name) {
            self.send(Request::PtyClose {
                session: name.into(),
                owner: self.owner.clone(),
            });
        }
    }

    /// Forgets a session that ended.
    pub fn forget_session(&mut self, name: &str) {
        self.sessions.remove(name);
    }

    /// What a worktree's commands are made from.
    pub fn project_files(
        &mut self,
        path: String,
        then: impl FnOnce(Result<proto::ProjectFiles, String>, &mut App) + 'static,
    ) {
        let key = format!("project {path}");
        self.ask(key, Request::ProjectFiles { path }, move |event, cx| {
            if let Event::ProjectFiles { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// A run's commands as `ridged` keeps them, newest first.
    pub fn command_history(
        &mut self,
        run: String,
        then: impl FnOnce(Vec<proto::CommandEntry>, &mut App) + 'static,
    ) {
        let key = format!("history {run}");
        self.ask(key, Request::CommandHistory { run }, move |event, cx| {
            if let Event::CommandHistory { entries, .. } = event {
                then(entries, cx)
            }
        });
    }

    /// An ended command's output.
    pub fn command_output(
        &mut self,
        path: String,
        then: impl FnOnce(Result<String, String>, &mut App) + 'static,
    ) {
        let key = format!("output {path}");
        self.ask(key, Request::CommandOutput { path }, move |event, cx| {
            if let Event::CommandOutput { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// What Sync stack would do in the worktree at `path`, touching nothing.
    pub fn sync_state(
        &mut self,
        path: String,
        trunk: String,
        branches: Vec<String>,
        then: impl FnOnce(Result<proto::SyncState, String>, &mut App) + 'static,
    ) {
        let key = format!("sync {path}");
        let request = Request::SyncState {
            path,
            trunk,
            branches,
        };
        self.ask(key, request, move |event, cx| {
            if let Event::SyncState { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// The failing checks of the pull request at `path`, with their logs'
    /// last lines.
    pub fn failed_checks(
        &mut self,
        path: String,
        then: impl FnOnce(Result<Vec<proto::FailedCheck>, String>, &mut App) + 'static,
    ) {
        let key = format!("failed checks {path}");
        self.ask(key, Request::FailedChecks { path }, move |event, cx| {
            if let Event::FailedChecks { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// How many review threads of the pull request at `url` aren't resolved.
    pub fn review_threads(
        &mut self,
        path: String,
        url: String,
        then: impl FnOnce(Result<u32, String>, &mut App) + 'static,
    ) {
        let key = format!("threads {path} {url}");
        self.ask(
            key,
            Request::ReviewThreads { path, url },
            move |event, cx| {
                if let Event::ReviewThreads { result, .. } = event {
                    then(result, cx)
                }
            },
        );
    }

    /// The model an agent has in a conversation here.
    pub fn agent_model(
        &mut self,
        agent: String,
        conversation: String,
        then: impl FnOnce(Option<String>, &mut App) + 'static,
    ) {
        let key = format!("model {agent} {conversation}");
        let request = Request::AgentModel {
            agent,
            conversation,
        };
        self.ask(key, request, move |event, cx| {
            if let Event::AgentModel { model, .. } = event {
                then(model, cx)
            }
        });
    }

    /// Whether `port` is free on the host, or with `next`, the first free
    /// one from it.
    pub fn free_port(
        &mut self,
        port: u16,
        next: bool,
        then: impl FnOnce(Result<u16, String>, &mut App) + 'static,
    ) {
        let key = format!("port {port} {next}");
        self.ask(key, Request::FreePort { port, next }, move |event, cx| {
            if let Event::FreePort { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// Ends a session: its program is stopped, and everything it started,
    /// here or in another build's `ridged`.
    pub fn close_session(&mut self, name: &str) {
        if self.sessions.remove(name).is_some() || self.waxwing.remove(name).is_some() {
            self.send(Request::PtyClose {
                session: name.into(),
                owner: self.owner.clone(),
            });
        }
    }

    /// Ends sessions as [`Host::close_session`] does, and calls `then`
    /// once everything they started has exited: a few seconds at most,
    /// as `ridged` kills what's left after a grace period. Called at once
    /// when the link is down, and when it drops meanwhile, as there's
    /// nothing more to wait for then.
    pub fn end_sessions(
        &mut self,
        names: &[String],
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let sessions: Vec<String> = (names.iter())
            .filter(|name| {
                self.sessions.remove(*name).is_some() || self.waxwing.remove(*name).is_some()
            })
            .cloned()
            .collect();
        if sessions.is_empty() || !self.is_up() {
            cx.defer(then);
            return;
        }
        self.next_end += 1;
        let id = self.next_end;
        let owner = self.owner.clone();
        self.send(Request::EndSessions {
            sessions,
            owner,
            id,
        });
        self.wanted_ends.insert(id, Box::new(then));
    }

    /// Starts a session still in another build's `ridged` here, ending it
    /// there first: its agent resumes its conversation, a shell starts
    /// afresh.
    pub fn restart_here(&mut self, name: &str) {
        let Some(session) = self.sessions.get_mut(name) else {
            return;
        };
        if session.elsewhere.take().is_none() {
            return;
        }
        session.attach_only = false;
        session.take_over = true;
        let session = &self.sessions[name];
        self.send_open(name, session);
    }

    pub fn session(&self, name: &str) -> Option<&Session> {
        self.sessions.get(name)
    }

    /// Whether a session waits to be woken, `ridged` having none to attach
    /// to.
    pub fn asleep(&self, name: &str) -> bool {
        self.sessions.get(name).is_some_and(|s| s.asleep)
            || self.waxwing.get(name).is_some_and(|n| n.asleep)
    }

    /// Starts a session `ridged` didn't have to attach to.
    pub fn wake(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(native) = self.waxwing.get_mut(name) {
            native.attach_only = false;
            if std::mem::take(&mut native.asleep) {
                self.open_native(name, cx);
            }
            return;
        }
        let Some(session) = self.sessions.get_mut(name) else {
            return;
        };
        session.attach_only = false;
        if std::mem::take(&mut session.asleep) {
            let session = &self.sessions[name];
            self.send_open(name, session);
        }
    }

    /// What a session runs when it starts again, as after `ridged` restarts.
    pub fn set_command(&mut self, name: &str, command: String) {
        if let Some(session) = self.sessions.get_mut(name) {
            session.command = Some(command);
        }
    }

    /// Whether the agent is installed here, once `ridged` has said.
    pub fn has_agent(&self, kind: AgentKind) -> Option<bool> {
        let agents = self.agents.as_ref()?;
        Some(match kind {
            // Carried by the app, beside `ridged`, for each platform it has.
            AgentKind::Waxwing => self.waxwing_build.is_some(),
            _ => agents.iter().any(|c| c == kind.command_name()),
        })
    }

    /// Asks for a folder's branch; it arrives in [`Host::branch`].
    pub fn watch_branch(&mut self, path: String) {
        self.branches.entry(path.clone()).or_insert(None);
        self.send(Request::GitStatus { path: path.clone() });
        self.send(Request::GhStatus { path });
    }

    /// The branches of the repository holding `path`. Asked again on each
    /// new link until answered: a harmless read.
    pub fn list_branches(
        &mut self,
        path: String,
        then: impl FnOnce(Result<Branches, String>, &mut App) + 'static,
    ) {
        self.send(Request::Branches { path: path.clone() });
        self.wanted_branches
            .entry(path)
            .or_default()
            .push(Box::new(then));
    }

    /// What is at `path`, for adding it as a workspace. Asked again on each
    /// new link until answered, as a host just added is still connecting.
    pub fn probe(
        &mut self,
        path: String,
        then: impl FnOnce(Result<Place, String>, &mut App) + 'static,
    ) {
        self.send(Request::Probe { path: path.clone() });
        self.wanted_probes
            .entry(path)
            .or_default()
            .push(Box::new(then));
    }

    /// Fetches the remotes of the repository holding `path`.
    pub fn fetch(
        &mut self,
        path: String,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
    ) {
        let key = format!("fetch {path}");
        self.ask(key, Request::Fetch { path }, move |event, cx| {
            if let Event::Fetched { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// A name for a new branch of the repository at `path`, for the work in
    /// `prompt`: from `agent`, or else `fallback`. One at a time per folder.
    pub fn name_branch(
        &mut self,
        path: String,
        agent: AgentKind,
        prompt: String,
        fallback: String,
        then: impl FnOnce(Result<String, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        self.wanted_names.insert(path.clone(), Box::new(then));
        // Waxwing has no way to be asked one question yet.
        let agent = (agent != AgentKind::Waxwing).then(|| agent.command_name().to_string());
        self.send(Request::BranchName {
            path,
            agent,
            prompt,
            fallback,
        });
    }

    /// How the default branch of a lookout's checkout at `path` stands beside
    /// the remote's, fetched; with `forward`, once what's there is pulled.
    pub fn keep_current(
        &mut self,
        path: String,
        forward: bool,
        then: impl FnOnce(Result<proto::Current, String>, &mut App) + 'static,
    ) {
        let key = format!("current {path}");
        self.ask(
            key,
            Request::KeepCurrent { path, forward },
            move |event, cx| {
                if let Event::KeptCurrent { result, .. } = event {
                    then(result, cx)
                }
            },
        );
    }

    /// Whether `branch` of the repository holding `path` is merged.
    pub fn branch_state(
        &mut self,
        path: String,
        branch: String,
        then: impl FnOnce(Result<proto::BranchMerge, String>, &mut App) + 'static,
    ) {
        let key = format!("merged {path}\0{branch}");
        self.ask(
            key,
            Request::BranchState { path, branch },
            move |event, cx| {
                if let Event::BranchState { result, .. } = event {
                    then(result, cx)
                }
            },
        );
    }

    /// Deletes the local `branch` of the repository holding `path`, only if
    /// it's merged unless `force`; `then` gets the commit it was at, or
    /// `None` if it was gone already.
    pub fn delete_branch(
        &mut self,
        path: String,
        branch: String,
        force: bool,
        then: impl FnOnce(Result<Option<String>, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        self.send(Request::BranchDelete {
            path: path.clone(),
            branch: branch.clone(),
            force,
        });
        self.wanted_deletes.insert((path, branch), Box::new(then));
    }

    /// A new worktree: on a new branch from `base`, or with no `base` on
    /// `branch`, which exists, a local branch or a remote's; with `latest`, the
    /// default branch as a `base` is the remote's, just fetched. `then` gets
    /// its folder.
    pub fn add_worktree(
        &mut self,
        path: String,
        branch: String,
        base: Option<String>,
        latest: bool,
        then: impl FnOnce(Result<String, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        let pull = stack_pull_after(base.as_deref());
        self.send(Request::WorktreeAdd {
            path: path.clone(),
            branch: branch.clone(),
            base,
            latest,
        });
        let host = cx.weak_entity();
        let then = move |result: Result<String, String>, cx: &mut App| {
            // A branch that exists may be in a stack made elsewhere: its
            // other branches come with it, or nothing is said.
            if let (Some(to), Ok(folder)) = (pull, &result) {
                let folder = folder.clone();
                let _ = host.update(cx, |host, cx| {
                    let log = folder.clone();
                    host.move_in_stack(
                        folder,
                        to,
                        move |result, _| {
                            if let Err(e) = result {
                                eprintln!("ridge: {log}: no stack from GitHub: {e}");
                            }
                        },
                        cx,
                    )
                });
            }
            then(result, cx)
        };
        self.wanted_worktrees.insert((path, branch), Box::new(then));
    }

    /// Builds and starts the devcontainer of the folder at `path`, or finds
    /// the one running. It can take minutes the first time. Asked again on
    /// each new link until answered: it only finds the container it made.
    pub fn devcontainer_up(
        &mut self,
        path: String,
        ssh_agent: bool,
        gh: bool,
        claude: bool,
        then: impl FnOnce(Result<Container, String>, &mut App) + 'static,
    ) {
        let request = Request::DevcontainerUp {
            path: path.clone(),
            ssh_agent,
            gh,
            claude,
        };
        if !self.wanted_containers.contains_key(&path) {
            self.send(request.clone());
        }
        (self.wanted_containers.entry(path).or_default()).push((request, Box::new(then)));
    }

    /// Asks a question with one answer, by the key its answer will have.
    fn ask(&mut self, key: String, request: Request, then: impl FnOnce(Event, &mut App) + 'static) {
        let waiting = self.asked.get(&key).is_some_and(|(_, w)| !w.is_empty());
        if !waiting {
            self.send(request.clone());
        }
        let entry = self.asked.entry(key).or_insert((request, Vec::new()));
        entry.1.push(Box::new(then));
    }

    /// Makes a file that isn't there yet, and the folders on its way, or
    /// with `replace` writes over one that is: the answer is the file's
    /// digest.
    pub fn create_file(
        &mut self,
        path: String,
        text: String,
        replace: bool,
        then: impl FnOnce(Result<u64, String>, &mut App) + 'static,
    ) {
        let key = format!("create {path}");
        let request = Request::CreateFile {
            path,
            text,
            replace,
        };
        self.ask(key, request, move |event, cx| {
            if let Event::FileCreated { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// Writes a file over the one with digest `base`. Asked again on a new
    /// connection, which `ridged` answers as saved if it was. One at a time
    /// per file: a second before the answer gets the first's.
    pub fn write_file(
        &mut self,
        path: String,
        text: String,
        base: u64,
        then: impl FnOnce(Result<u64, proto::WriteRefused>, &mut App) + 'static,
    ) {
        let key = format!("write {path}");
        let request = Request::WriteFile { path, text, base };
        self.ask(key, request, move |event, cx| {
            if let Event::FileWritten { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// The pull request for the branch checked out at `path`.
    /// Answers an agent's tool.
    pub fn answer_tool(&self, call: u64, result: Result<Vec<proto::ToolContent>, String>) {
        self.send(Request::ToolAnswer { call, result });
    }

    pub fn pull_request(
        &mut self,
        path: String,
        then: impl FnOnce(Result<Option<proto::PullRequest>, String>, &mut App) + 'static,
    ) {
        let key = format!("pr {path}");
        self.ask(key, Request::PullRequest { path }, move |event, cx| {
            if let Event::PullRequest { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// The pull requests of a stack's `branches`, in the folder at `path`.
    pub fn stack_pull_requests(
        &mut self,
        path: String,
        branches: Vec<String>,
        then: impl FnOnce(Result<Vec<(String, Option<proto::PullRequest>)>, String>, &mut App) + 'static,
    ) {
        let key = format!("stack prs {path}");
        self.ask(
            key,
            Request::StackPullRequests { path, branches },
            move |event, cx| {
                if let Event::StackPullRequests { result, .. } = event {
                    then(result, cx)
                }
            },
        );
    }

    /// What GitHub allows for pull request `number`'s auto-merge, in the
    /// repository holding `path`. Read only. Answered with the number asked
    /// about, which is another's when one was already being asked.
    pub fn merge_options(
        &mut self,
        path: String,
        number: u64,
        then: impl FnOnce(u64, Result<proto::MergeOptions, String>, &mut App) + 'static,
    ) {
        let key = format!("merge options {path}");
        let request = Request::MergeOptions { path, number };
        self.ask(key, request, move |event, cx| {
            if let Event::MergeOptions { number, result, .. } = event {
                then(number, result, cx)
            }
        });
    }

    /// Turns pull request `number`'s auto-merge on or off, or merges it, in
    /// the repository holding `path`. Sent once: one lost with the link is
    /// answered as failed, not sent again. One at a time per folder.
    pub fn auto_merge(
        &mut self,
        path: String,
        number: u64,
        to: proto::AutoMerge,
        then: impl FnOnce(Result<proto::AutoMerged, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        if self.wanted_auto_merges.contains_key(&path) {
            cx.defer(move |cx| then(Err("still busy with the last change".into()), cx));
            return;
        }
        self.send(Request::AutoMerge {
            path: path.clone(),
            number,
            to,
        });
        self.wanted_auto_merges.insert(path, Box::new(then));
    }

    /// Asks whether the branch checked out at `path`, whose pull request is
    /// `number`, is in a stack on GitHub; [`Host::remote_stack`] has the
    /// answer when it comes. Read only.
    pub fn ask_remote_stack(&mut self, path: String, branch: String, number: u64) {
        self.send(Request::RemoteStack {
            path,
            branch,
            number,
        });
    }

    /// The branches, from the bottom, of the stack on GitHub holding the
    /// branch checked out at `path`, as last asked, while that branch is in
    /// no stack here.
    pub fn remote_stack(&self, path: &str) -> Option<&[String]> {
        if self.stack(path).is_some() {
            return None;
        }
        let (branch, branches) = self.remote_stacks.get(path)?;
        (self.branch(path) == Some(branch.as_str())).then_some(branches.as_slice())
    }

    /// Asks again whether `gh` and `gh stack` are ready for the folder at
    /// `path`; [`Host::gh`] has the answer when it comes.
    pub fn ask_gh(&mut self, path: String) {
        self.send(Request::GhStatus { path });
    }

    /// `gh` for the folder at `path`, as last asked.
    pub fn gh(&self, path: &str) -> Option<proto::GhStatus> {
        self.gh.get(path).copied()
    }

    /// A mode's changes in the folder at `path`.
    pub fn changes(
        &mut self,
        path: String,
        mode: proto::Mode,
        base: Option<String>,
        then: impl FnOnce(Result<proto::ChangeSet, String>, &mut App) + 'static,
    ) {
        let key = format!("changes {mode:?} {path}");
        let request = Request::Changes { path, mode, base };
        self.ask(key, request, move |event, cx| {
            if let Event::Changes { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// A folder's entries in the tree of the last look at `path`.
    pub fn children(
        &mut self,
        path: String,
        folder: String,
        then: impl FnOnce(Result<Vec<proto::TreeEntry>, String>, &mut App) + 'static,
    ) {
        let key = format!("children {path}\0{folder}");
        self.ask(key, Request::Children { path, folder }, move |event, cx| {
            if let Event::Children { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// The folder at `path`, which may start with `~`, for picking a
    /// workspace's.
    pub fn list_dir(
        &mut self,
        path: String,
        then: impl FnOnce(Result<proto::Listing, String>, &mut App) + 'static,
    ) {
        let key = format!("ls {path}");
        self.ask(key, Request::ListDir { path }, move |event, cx| {
            if let Event::DirListing { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// The containers running on this host, for picking one as a
    /// workspace's.
    pub fn containers(
        &mut self,
        then: impl FnOnce(Result<Vec<proto::RunningContainer>, String>, &mut App) + 'static,
    ) {
        self.ask(
            "containers".into(),
            Request::Containers,
            move |event, cx| {
                if let Event::Containers { result } = event {
                    then(result, cx)
                }
            },
        );
    }

    /// One file's diff, in the mode last looked at.
    pub fn file_diff(
        &mut self,
        path: String,
        file: String,
        then: impl FnOnce(Result<Vec<proto::DiffLine>, String>, &mut App) + 'static,
    ) {
        let key = format!("diff {path}\0{file}");
        self.ask(key, Request::FileDiff { path, file }, move |event, cx| {
            if let Event::FileDiff { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// A file's contents.
    pub fn read_file(
        &mut self,
        path: String,
        then: impl FnOnce(Result<proto::FileText, String>, &mut App) + 'static,
    ) {
        let key = format!("read {path}");
        self.ask(key, Request::ReadFile { path }, move |event, cx| {
            if let Event::FileRead { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// A file's bytes, to show it as an image: none in the answer if they
    /// still have digest `unless`.
    pub fn read_bytes(
        &mut self,
        path: String,
        unless: Option<u64>,
        then: impl FnOnce(Result<proto::FileBytes, String>, &mut App) + 'static,
    ) {
        let key = format!("bytes {path}\0{unless:?}");
        self.ask(
            key,
            Request::ReadBytes { path, unless },
            move |event, cx| {
                if let Event::FileBytes { result, .. } = event {
                    then(result, cx)
                }
            },
        );
    }

    /// Whether the file at `path` can be read to show it, as text or, unless
    /// `text`, as an image's or a PDF's bytes; or why not.
    pub fn can_show(
        &mut self,
        path: String,
        text: bool,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
    ) {
        let key = format!("can show {path}\0{text}");
        self.ask(key, Request::CanShow { path, text }, move |event, cx| {
            if let Event::CanShow { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// The file at `path`, a full path or one from `~`, with its `~`
    /// expanded, if there is one.
    pub fn find_file(
        &mut self,
        path: String,
        then: impl FnOnce(Option<String>, &mut App) + 'static,
    ) {
        let key = format!("find {path}");
        self.ask(key, Request::FindFile { path }, move |event, cx| {
            if let Event::FileFound { found, .. } = event {
                then(found, cx)
            }
        });
    }

    /// The folder the program in front in `session`'s terminal is in, if
    /// the host can say.
    pub fn session_cwd(
        &mut self,
        session: String,
        then: impl FnOnce(Option<String>, &mut App) + 'static,
    ) {
        let key = format!("cwd {session}");
        self.ask(key, Request::SessionCwd { session }, move |event, cx| {
            if let Event::SessionCwd { cwd, .. } = event {
                then(cwd, cx)
            }
        });
    }

    /// The worktrees of the shell in `session` and of its run in `path`,
    /// while the shell is at its prompt in the run's repository.
    pub fn shell_worktrees(
        &mut self,
        session: String,
        path: String,
        then: impl FnOnce(Option<proto::ShellWorktrees>, &mut App) + 'static,
    ) {
        let key = format!("shell worktree {session}\0{path}");
        let request = Request::ShellWorktree { session, path };
        self.ask(key, request, move |event, cx| {
            if let Event::ShellWorktree { worktrees, .. } = event {
                then(worktrees, cx)
            }
        });
    }

    /// Watches what git doesn't ignore in the folder at `path`, and its git
    /// directory, for as long as the entity of `cx` lasts: `on_change`
    /// hears of each batch of changes.
    pub fn watch<T: 'static>(
        this: &Entity<Self>,
        path: String,
        cx: &mut Context<T>,
        on_change: impl Fn(&mut T, &mut Context<T>) + 'static,
    ) {
        let view = cx.entity().downgrade();
        let id = this.update(cx, |host, _| {
            host.listen(path.clone(), move |cx| {
                let _ = view.update(cx, |v, cx| on_change(v, cx));
            })
        });
        let host = this.downgrade();
        cx.on_release(move |_, cx| {
            let _ = host.update(cx, |host, _| host.unlisten(&path, id));
        })
        .detach();
    }

    /// Tells `on_change` of each batch of changes in the folder at `path`,
    /// watching it if no one was; the id ends it, in [`Host::unlisten`].
    fn listen(&mut self, path: String, on_change: impl Fn(&mut App) + 'static) -> u64 {
        let id = self.next_listener;
        self.next_listener += 1;
        if !self.watched.contains_key(&path) {
            self.send(Request::Watch {
                path: path.clone(),
                all: false,
            });
        }
        let listeners = self.watched.entry(path).or_default();
        listeners.push((id, std::rc::Rc::new(on_change)));
        id
    }

    /// Ends [`Host::listen`]'s `id`, and the folder's watch with the last:
    /// `ridged` keeps a watcher for as long as it's told to, and runs for
    /// weeks, while runs close and worktrees go.
    fn unlisten(&mut self, path: &str, id: u64) {
        let Some(listeners) = self.watched.get_mut(path) else {
            return;
        };
        listeners.retain(|(listener, _)| *listener != id);
        if listeners.is_empty() {
            self.watched.remove(path);
            self.send(Request::Unwatch { path: path.into() });
        }
    }

    /// Follows the file at `path`, wherever it is, for as long as the entity
    /// of `cx` lasts: `on_change` hears when it changes, is removed or comes
    /// back, and once as soon as it's followed, on each link. For a file in
    /// no folder that's watched.
    pub fn follow<T: 'static>(
        this: &Entity<Self>,
        path: String,
        cx: &mut Context<T>,
        on_change: impl Fn(&mut T, &mut Context<T>) + 'static,
    ) {
        let view = cx.entity().downgrade();
        let id = this.update(cx, |host, _| {
            host.listen_to_file(path.clone(), move |cx| {
                let _ = view.update(cx, |v, cx| on_change(v, cx));
            })
        });
        let host = this.downgrade();
        cx.on_release(move |_, cx| {
            let _ = host.update(cx, |host, _| host.unlisten_to_file(&path, id));
        })
        .detach();
    }

    /// Tells `on_change` of changes to the file at `path`; the id ends it,
    /// in [`Host::unlisten_to_file`].
    fn listen_to_file(&mut self, path: String, on_change: impl Fn(&mut App) + 'static) -> u64 {
        let id = self.next_listener;
        self.next_listener += 1;
        let listeners = self.followed.entry(path).or_default();
        listeners.push((id, std::rc::Rc::new(on_change)));
        if listeners.len() == 1 {
            self.send_followed();
        }
        id
    }

    fn unlisten_to_file(&mut self, path: &str, id: u64) {
        let Some(listeners) = self.followed.get_mut(path) else {
            return;
        };
        listeners.retain(|(listener, _)| *listener != id);
        if listeners.is_empty() {
            self.followed.remove(path);
            self.send_followed();
        }
    }

    /// Says which files are followed, all of them each time.
    fn send_followed(&self) {
        let paths = self.followed.keys().cloned().collect();
        self.send(Request::FollowFiles { paths });
    }

    /// How many uncommitted changes the folder at `path` has.
    pub fn dirty(
        &mut self,
        path: String,
        then: impl FnOnce(Result<usize, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        if !self.wanted_dirty.contains_key(&path) {
            self.send(Request::Dirty { path: path.clone() });
        }
        (self.wanted_dirty.entry(path).or_default()).push(Box::new(then));
    }

    /// Removes the worktree at `path`, changes and all.
    pub fn remove_worktree(
        &mut self,
        path: String,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let request = Request::WorktreeRemove { path: path.clone() };
        self.removal(format!("worktree:{path}"), request, then, cx);
    }

    /// Removes a container, ending everything in it.
    pub fn remove_container(
        &mut self,
        container: &Container,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let request = Request::ContainerRemove {
            engine: container.engine.clone(),
            id: container.id.clone(),
        };
        self.removal(format!("container:{}", container.id), request, then, cx);
    }

    fn removal(
        &mut self,
        key: String,
        request: Request,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        self.send(request);
        self.wanted_removals.insert(key, Box::new(then));
    }

    fn tell_watchers(&self, path: &str, cx: &mut Context<Self>) {
        tell(self.watched.get(path), cx);
    }

    /// Stops for good, as for a container that is gone: the link ends, and
    /// it isn't tried again.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.generation += 1;
        self.sessions.clear();
        self.link = LinkState::Connecting {
            attempt: 0,
            last_error: Some("stopped".into()),
        };
    }

    pub fn branch(&self, path: &str) -> Option<&str> {
        self.branches.get(path)?.as_deref()
    }

    /// The stack of the branch checked out in a folder whose branch is
    /// watched ([`Host::watch_branch`]).
    pub fn stack(&self, path: &str) -> Option<&proto::Stack> {
        self.stacks.get(path)?.as_ref()
    }

    /// Moves the worktree at `path` along its stack, through `gh stack`.
    /// One move at a time per folder: another while one runs is refused.
    pub fn move_in_stack(
        &mut self,
        path: String,
        to: proto::StackMove,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        if self.wanted_moves.contains_key(&path) {
            cx.defer(move |cx| then(Err("already moving".into()), cx));
            return;
        }
        self.send(Request::StackMove {
            path: path.clone(),
            to,
        });
        self.wanted_moves.insert(path, Box::new(then));
    }

    /// What's changed in the checkout at `path`, to move or discard it.
    pub fn strays(
        &mut self,
        path: String,
        then: impl FnOnce(Result<proto::Strays, String>, &mut App) + 'static,
    ) {
        let key = format!("strays {path}");
        self.ask(key, Request::Strays { path }, move |event, cx| {
            if let Event::Strays { result, .. } = event {
                then(result, cx)
            }
        });
    }

    /// Moves the changes in the checkout at `path` to a new worktree on
    /// `branch`, a `new` one or the one checked out there. `then` gets its
    /// folder.
    pub fn move_strays(
        &mut self,
        path: String,
        branch: String,
        new: bool,
        then: impl FnOnce(Result<String, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(why) = self.strays_refused(&path) {
            cx.defer(move |cx| then(Err(why), cx));
            return;
        }
        let answer = StraysAnswer::Moved(Box::new(then));
        self.wanted_strays.insert(path.clone(), answer);
        self.send(Request::StraysMove { path, branch, new });
    }

    /// Puts the checkout at `path` back on its default branch, once the
    /// changes `discard` names are gone.
    pub fn put_back(
        &mut self,
        path: String,
        discard: Option<String>,
        then: impl FnOnce(Result<(), String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(why) = self.strays_refused(&path) {
            cx.defer(move |cx| then(Err(why), cx));
            return;
        }
        let answer = StraysAnswer::PutBack(Box::new(then));
        self.wanted_strays.insert(path.clone(), answer);
        self.send(Request::StraysPutBack { path, discard });
    }

    fn strays_refused(&self, path: &str) -> Option<String> {
        match (self.is_up(), self.wanted_strays.contains_key(path)) {
            (false, _) => Some("not connected".into()),
            (_, true) => Some("already under way".into()),
            _ => None,
        }
    }

    pub fn set_colors(&mut self, colors: Colors, cx: &mut Context<Self>) {
        for session in self.sessions.values() {
            session
                .view
                .update(cx, |view, cx| view.set_colors(colors, cx));
        }
    }

    pub fn is_up(&self) -> bool {
        matches!(self.link, LinkState::Up { .. })
    }

    /// How the link is, for the status bar.
    pub fn status(&self) -> LinkStatus {
        let who = match self.target.hops.last() {
            None => Who::ThisMachine,
            Some(Hop::Ssh(host)) => Who::Host(host.clone()),
            Some(Hop::Container { name, .. }) => Who::Container(name.clone()),
        };
        let health = match &self.link {
            LinkState::Up { last_pong, rtt, .. } => match status::quiet(last_pong.elapsed()) {
                Quiet::Answering => Health::Up { rtt: *rtt },
                Quiet::Slow(quiet) => Health::Slow { quiet },
                // Until the next tick replaces it.
                Quiet::GiveUp => Health::Slow {
                    quiet: last_pong.elapsed(),
                },
            },
            LinkState::Connecting {
                last_error: None, ..
            } => Health::Connecting,
            LinkState::Connecting {
                attempt,
                last_error: Some(why),
            } => match self.ever_up {
                true => Health::Reconnecting {
                    why: why.clone(),
                    tries: *attempt,
                },
                false => Health::Unreachable {
                    why: why.clone(),
                    tries: *attempt,
                },
            },
        };
        LinkStatus { who, health }
    }

    /// While the link isn't up and answering: what the status bar says of it.
    pub fn trouble(&self) -> Option<String> {
        let status = self.status();
        status.troubled().then(|| status.label())
    }

    fn sender(&self) -> Option<Sender> {
        match &self.link {
            LinkState::Up { link, .. } => Some(link.sender()),
            LinkState::Connecting { .. } => None,
        }
    }

    fn send(&self, request: Request) {
        if let Some(sender) = self.sender() {
            let _ = sender.send(&request);
        }
    }

    fn send_open(&self, name: &str, session: &Session) {
        let (cols, rows) = session.pty.size();
        self.send(Request::PtyOpen {
            session: name.into(),
            cwd: session.cwd.clone(),
            command: session.command.clone(),
            env: session.env.clone(),
            term: term::TERM.into(),
            cols,
            rows,
            // One in another build's `ridged` only attaches, as after the
            // link is replaced, until restarted here.
            attach_only: session.attach_only || session.elsewhere.is_some(),
            owner: self.owner.clone(),
            take_over: session.take_over,
            record: (session.record.clone())
                .filter(|_| !session.attach_only && session.elsewhere.is_none()),
        });
    }

    /// Starts a connection on a thread of its own, after `delay`.
    fn connect(&mut self, delay: Duration) {
        if self.stopped {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        let (target, daemon, tx) = (self.target.clone(), self.daemon.clone(), self.tx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let reader_tx = tx.clone();
            let result = Link::connect(&target, &daemon, move |delivery| {
                let _ = reader_tx.unbounded_send(Message::Delivery(generation, delivery));
            });
            let _ = tx.unbounded_send(match result {
                Ok(link) => Message::Connected(generation, link),
                Err(e) => Message::Failed(generation, e.to_string()),
            });
        });
    }

    /// The link is gone: try again, backing off to every 5 s.
    fn reconnect(&mut self, why: String, cx: &mut Context<Self>) {
        // A worktree asked of the dropped link may or may not have been
        // made: say so, rather than make it twice.
        for (_, then) in self.wanted_worktrees.drain() {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        for (_, then) in self.wanted_removals.drain() {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        for (_, then) in self.wanted_deletes.drain() {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        for (_, then) in self.wanted_ends.drain() {
            cx.defer(then);
        }
        for (_, then) in self.wanted_moves.drain() {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        for (_, then) in self.wanted_names.drain() {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        for (_, then) in self.wanted_strays.drain() {
            let why = format!("{why}. Look at the checkout before trying again.");
            cx.defer(move |cx| match then {
                StraysAnswer::Moved(then) => then(Err(why), cx),
                StraysAnswer::PutBack(then) => then(Err(why), cx),
            });
        }
        for (_, then) in self.wanted_auto_merges.drain() {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        for then in self.wanted_dirty.drain().flat_map(|(_, t)| t) {
            let why = why.clone();
            cx.defer(move |cx| then(Err(why), cx));
        }
        let attempt = match &self.link {
            LinkState::Connecting { attempt, .. } => attempt + 1,
            LinkState::Up { .. } => 0,
        };
        eprintln!("{:?}: link down: {why}", self.target);
        for session in self.sessions.values() {
            session.pty.set_sender(None);
        }
        self.link = LinkState::Connecting {
            attempt,
            last_error: Some(why),
        };
        let delay = match attempt {
            0 => Duration::ZERO,
            n => Duration::from_millis(500 * 2u64.pow(n.min(4) - 1)).min(Duration::from_secs(5)),
        };
        self.connect(delay);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if let LinkState::Up {
            link, last_pong, ..
        } = &self.link
        {
            // A slow link is only said to be slow: replacing it would send
            // the busy `ridged` every watch and session again. It's replaced
            // when it breaks, or as a last resort after a long silence.
            match status::quiet(last_pong.elapsed()) {
                Quiet::Answering => {}
                // The seconds on the status bar count up.
                Quiet::Slow(_) => cx.notify(),
                Quiet::GiveUp => {
                    let why = format!("no answer for {} s", status::GIVE_UP.as_secs());
                    self.reconnect(why, cx);
                    cx.notify();
                    return;
                }
            }
            let _ = link.sender().send(&Request::Ping { sent: now_micros() });
        }
    }

    fn handle(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Connected(generation, link) if generation == self.generation => {
                eprintln!(
                    "{:?}: connected (hello in {} ms{}), server pid {}",
                    self.target,
                    link.timings.hello.as_millis(),
                    link.timings
                        .deploy
                        .map(|d| format!(", deployed in {} ms", d.as_millis()))
                        .unwrap_or_default(),
                    link.server_pid
                );
                let sender = link.sender();
                self.waxwing_build = link.waxwing.clone();
                self.ever_up = true;
                self.link = LinkState::Up {
                    link,
                    last_pong: Instant::now(),
                    rtt: None,
                };
                // Before the sessions, so an agent that starts is held to it
                // from its first call.
                for (session, lookout) in &self.lookouts {
                    self.send(Request::Lookout {
                        session: session.clone(),
                        lookout: Some(lookout.clone()),
                    });
                }
                for (name, session) in &self.sessions {
                    session.pty.set_sender(Some(sender.clone()));
                    self.send_open(name, session);
                }
                let natives: Vec<String> = self.waxwing.keys().cloned().collect();
                for name in natives {
                    self.open_native(&name, cx);
                }
                for path in self.branches.keys() {
                    self.send(Request::GitStatus { path: path.clone() });
                }
                for path in self.wanted_branches.keys() {
                    self.send(Request::Branches { path: path.clone() });
                }
                for path in self.wanted_probes.keys() {
                    self.send(Request::Probe { path: path.clone() });
                }
                // Asked at each connection, as one may have been installed.
                self.send(Request::Agents);
                for waiting in self.wanted_containers.values() {
                    if let Some((request, _)) = waiting.first() {
                        self.send(request.clone());
                    }
                }
                for (request, waiting) in self.asked.values() {
                    if !waiting.is_empty() {
                        self.send(request.clone());
                    }
                }
                for path in self.watched.keys() {
                    self.send(Request::Watch {
                        path: path.clone(),
                        all: false,
                    });
                }
                // What changed while the link was down isn't known: look again.
                let told: Vec<String> = self.watched.keys().cloned().collect();
                for path in told {
                    self.tell_watchers(&path, cx);
                }
                // `ridged` tells of each of these itself, once followed.
                if !self.followed.is_empty() {
                    self.send_followed();
                }
            }
            Message::Failed(generation, why) if generation == self.generation => {
                self.reconnect(why, cx);
            }
            Message::Delivery(generation, delivery) if generation == self.generation => {
                match delivery {
                    Delivery::Event(event) => self.event(event, cx),
                    Delivery::Closed(why) => self.reconnect(
                        if why.is_empty() {
                            "link closed".into()
                        } else {
                            why
                        },
                        cx,
                    ),
                }
            }
            // From a link already replaced.
            _ => return,
        }
        cx.notify();
    }

    fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Pong { sent } => {
                if let LinkState::Up { last_pong, rtt, .. } = &mut self.link {
                    *last_pong = Instant::now();
                    *rtt = Some(Duration::from_micros(now_micros().saturating_sub(sent)));
                }
            }
            Event::PtyOpened {
                session: name,
                replay,
                agent,
                doing,
                conversation,
                ..
            } => {
                // Attached or new, the screen starts over, from the
                // session's recent output if it has any.
                if let Some(conversation) = conversation {
                    cx.emit(ConversationChanged {
                        session: name.clone(),
                        conversation,
                    });
                }
                if let Some(session) = self.sessions.get_mut(&name) {
                    // Attached, it starts again if `ridged` restarts.
                    session.attach_only = false;
                    session.asleep = false;
                    session.elsewhere = None;
                    session.take_over = false;
                    session.exited = None;
                    session.agent = agent.map(|(state, secs)| {
                        let at = Instant::now()
                            .checked_sub(Duration::from_secs(secs))
                            .unwrap_or_else(Instant::now);
                        (state, at)
                    });
                    session.doing = doing;
                    session.view.update(cx, |view, cx| {
                        view.reset(cx);
                        view.replay(&replay, cx);
                    });
                }
            }
            Event::PtyOutput { session, bytes } => {
                if let Some(session) = self.sessions.get(&session) {
                    session.view.update(cx, |view, cx| view.feed(&bytes, cx));
                }
            }
            Event::PtyExit { session, code } => {
                if let Some(s) = self.sessions.get_mut(&session) {
                    s.exited = Some(code);
                }
                cx.emit(SessionEnded { session });
            }
            Event::PtyMissing { session: name } => {
                let Some(s) = self.sessions.get_mut(&name) else {
                    return;
                };
                // Gone from another build's `ridged`, it starts here at once
                // if its run has been shown; else when it is.
                let shown = s.elsewhere.take().is_some() && !s.attach_only;
                if shown {
                    let s = &self.sessions[&name];
                    self.send_open(&name, s);
                } else {
                    s.asleep = true;
                    if s.record.is_some() {
                        s.exited = Some(None);
                        cx.emit(SessionEnded { session: name });
                    }
                }
            }
            Event::PtyElsewhere {
                session: name,
                agent,
                bytes,
                reset,
                input,
            } => {
                let Some(s) = self.sessions.get_mut(&name) else {
                    return;
                };
                if s.take_over {
                    return;
                }
                let before = s.elsewhere.replace(Elsewhere { agent, input });
                s.asleep = false;
                s.exited = None;
                if s.agent.map(|(state, _)| state) != agent {
                    s.agent = agent.map(|state| (state, Instant::now()));
                    // A change while shown, not what it was found at.
                    if let (Some(_), Some(state)) = (before, agent) {
                        cx.emit(AgentChanged {
                            session: name.clone(),
                            state,
                        });
                    }
                }
                s.view.update(cx, |view, cx| {
                    if reset {
                        view.reset(cx);
                    }
                    view.replay(&bytes, cx);
                });
            }
            Event::ToolCall {
                session,
                call,
                tool,
                arguments,
            } => cx.emit(ToolCall {
                session,
                call,
                tool,
                arguments,
            }),
            // For `ridged mcp`, not the app.
            Event::ToolAnswer { .. } => {}
            Event::AgentState {
                session,
                state,
                doing,
                conversation,
            } => {
                if let Some(conversation) = conversation {
                    cx.emit(ConversationChanged {
                        session: session.clone(),
                        conversation,
                    });
                }
                if let Some(s) = self.sessions.get_mut(&session) {
                    s.doing = doing;
                }
                let Some(state) = state else { return };
                // An agent's turn may have fixed gh, as after Fix with AI:
                // folders where gh had a problem are asked again.
                if state == AgentState::Done {
                    let unready = (self.gh.iter())
                        .filter(|(_, g)| !(g.installed && g.signed_in && g.stack))
                        .map(|(path, _)| path.clone())
                        .collect::<Vec<_>>();
                    for path in unready {
                        self.send(Request::GhStatus { path });
                    }
                }
                if let Some(s) = self.sessions.get_mut(&session)
                    && state.report(&mut s.agent, Instant::now())
                {
                    cx.emit(AgentChanged { session, state });
                }
            }
            Event::Branches {
                path,
                current,
                branches,
                remote,
                worktrees,
                error,
            } => {
                for then in self.wanted_branches.remove(&path).unwrap_or_default() {
                    let result = match &error {
                        Some(e) => Err(e.clone()),
                        None => Ok(Branches {
                            current: current.clone(),
                            list: branches.clone(),
                            remote: remote.clone(),
                            worktrees: worktrees.clone(),
                        }),
                    };
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::DevcontainerUp { path, result } => {
                for (_, then) in self.wanted_containers.remove(&path).unwrap_or_default() {
                    let result = result.clone();
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::Dirty { path, result } => {
                for then in self.wanted_dirty.remove(&path).unwrap_or_default() {
                    let result = result.clone();
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::WorktreeRemoved { path, result } => {
                if let Some(then) = self.wanted_removals.remove(&format!("worktree:{path}")) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::BranchDeleted {
                path,
                branch,
                result,
            } => {
                if let Some(then) = self.wanted_deletes.remove(&(path, branch)) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::SessionsEnded { id } => {
                if let Some(then) = self.wanted_ends.remove(&id) {
                    cx.defer(then);
                }
            }
            Event::ContainerRemoved { id, result } => {
                if let Some(then) = self.wanted_removals.remove(&format!("container:{id}")) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::Agents { installed } => {
                self.agents = Some(installed);
                cx.notify();
            }
            Event::Probed { path, result } => {
                for then in self.wanted_probes.remove(&path).unwrap_or_default() {
                    let result = result.clone();
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::WorktreeAdded {
                path,
                branch,
                result,
            } => {
                if let Some(then) = self.wanted_worktrees.remove(&(path, branch)) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::GitStatus { path, branch, .. } => {
                // Its stack with it, as a checkout changes both.
                self.send(Request::Stack { path: path.clone() });
                self.branches.insert(path, branch);
            }
            Event::Stack { path, stack } => {
                if self.branches.contains_key(&path) {
                    self.stacks.insert(path, stack);
                }
            }
            Event::GhStatus { path, status } => {
                // gh stack may have come or gone: the stack's moves with it.
                if self.gh.get(&path).map(|g| g.stack) != Some(status.stack) {
                    self.send(Request::Stack { path: path.clone() });
                }
                self.gh.insert(path, status);
            }
            Event::StackMoved { path, result } => {
                // Its stack again, in case the file changed before the
                // folder's watch began, as in a worktree just made.
                if self.branches.contains_key(&path) {
                    self.send(Request::Stack { path: path.clone() });
                }
                if let Some(then) = self.wanted_moves.remove(&path) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::BranchName { path, name } => {
                if let Some(then) = self.wanted_names.remove(&path) {
                    cx.defer(move |cx| then(Ok(name), cx));
                }
            }
            Event::StraysMoved { path, result } => {
                if let Some(StraysAnswer::Moved(then)) = self.wanted_strays.remove(&path) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::StraysPutBack { path, result } => {
                if let Some(StraysAnswer::PutBack(then)) = self.wanted_strays.remove(&path) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::AutoMerged { path, result, .. } => {
                if let Some(then) = self.wanted_auto_merges.remove(&path) {
                    cx.defer(move |cx| then(result, cx));
                }
            }
            Event::RemoteStack {
                path,
                branch,
                result,
            } => match result {
                Ok(Some(branches)) => {
                    self.remote_stacks.insert(path, (branch, branches));
                    cx.notify();
                }
                Ok(None) => {
                    self.remote_stacks.remove(&path);
                    cx.notify();
                }
                Err(e) => eprintln!("ridge: {path}: stack on GitHub: {e}"),
            },
            Event::AgentMoved {
                session,
                worktree,
                branch,
                related,
            } => {
                cx.emit(AgentMoved {
                    session,
                    worktree,
                    branch,
                    related,
                });
            }
            Event::Error { message } => eprintln!("ridged: {message}"),
            Event::Hello { .. } => {}
            // Asked by the hooks and `ridged mcp`, never by the app.
            Event::Lookout(_) => {}
            Event::Watching { path, .. } => {
                // One pushed while nothing watched, as with the app closed.
                if self.branches.contains_key(&path) {
                    self.send(Request::TrackPushed { path });
                }
            }
            Event::Changed { root, paths } => {
                // A checkout moves HEAD: the folder's branch is asked again.
                if self.branches.contains_key(&root) {
                    if paths.iter().any(|p| p.ends_with("/HEAD")) {
                        self.send(Request::GitStatus { path: root.clone() });
                    } else if paths
                        .iter()
                        .any(|p| p.ends_with("/gh-stack") || p.contains("/refs/heads/"))
                    {
                        // The stack's file, or a branch below that moved
                        // and may need the branch rebased on it.
                        self.send(Request::Stack { path: root.clone() });
                    }
                    // Pushed, by whoever and whatever ran it.
                    if paths.iter().any(|p| proto::is_remote_ref(p)) {
                        self.send(Request::TrackPushed { path: root.clone() });
                    }
                }
                self.tell_watchers(&root, cx)
            }
            Event::FilesChanged { paths } => {
                for path in &paths {
                    tell(self.followed.get(path), cx);
                }
            }
            Event::Removed { root } => {
                // Watched again from the start if it's ever asked for again.
                self.watched.remove(&root);
                cx.emit(FolderRemoved { path: root });
            }
            event @ (Event::Changes { .. }
            | Event::Children { .. }
            | Event::FileDiff { .. }
            | Event::FileRead { .. }
            | Event::FileBytes { .. }
            | Event::CanShow { .. }
            | Event::FileFound { .. }
            | Event::SessionCwd { .. }
            | Event::ShellWorktree { .. }
            | Event::FileWritten { .. }
            | Event::FileCreated { .. }
            | Event::PullRequest { .. }
            | Event::StackPullRequests { .. }
            | Event::MergeOptions { .. }
            | Event::DirListing { .. }
            | Event::Fetched { .. }
            | Event::KeptCurrent { .. }
            | Event::Strays { .. }
            | Event::BranchState { .. }
            | Event::Containers { .. }
            | Event::ProjectFiles { .. }
            | Event::CommandHistory { .. }
            | Event::CommandOutput { .. }
            | Event::FreePort { .. }
            | Event::SyncState { .. }
            | Event::AgentModel { .. }
            | Event::FailedChecks { .. }
            | Event::ReviewThreads { .. }) => {
                let key = answer_key(&event).unwrap();
                if let Some((_, waiting)) = self.asked.remove(&key) {
                    let mut waiting = waiting.into_iter();
                    let last = waiting.next_back();
                    for then in waiting {
                        let event = event.clone();
                        cx.defer(move |cx| then(event, cx));
                    }
                    if let Some(then) = last {
                        cx.defer(move |cx| then(event, cx));
                    }
                }
            }
            Event::Waxwing {
                session,
                conversation,
                event,
            } => {
                let Ok(event) = serde_json::from_str::<waxwing_wire::Event>(&event) else {
                    return;
                };
                let up = self.is_up();
                // An earlier conversation's last events, as the run's agent
                // switched or a new run took its number, aren't this one's.
                let Some(native) = (self.waxwing.get_mut(&session))
                    .filter(|native| native.conversation == conversation)
                else {
                    return;
                };
                let report = waxwing::reported(&event);
                let opened = matches!(event, waxwing_wire::Event::Opened { .. });
                native.view.update(cx, |v, cx| v.event(event, cx));
                let mut queued = Vec::new();
                if opened {
                    native.opened = true;
                    native.asleep = false;
                    queued = std::mem::take(&mut native.queued);
                    // The view sends its prompts again on opening, itself.
                    queued.retain(|i| !matches!(i, proto::WaxwingInput::Prompt { .. }));
                }
                let changed =
                    report.filter(|state| state.report(&mut native.agent, Instant::now()));
                for input in queued.into_iter().filter(|_| up) {
                    self.send(Request::WaxwingInput {
                        session: session.clone(),
                        conversation: conversation.clone(),
                        input,
                    });
                }
                if let Some(state) = changed {
                    cx.emit(AgentChanged { session, state });
                }
            }
            Event::WaxwingCommand {
                session,
                conversation,
                call,
                terminal,
            } => {
                let native = self.waxwing.get(&session);
                if let Some(native) = native.filter(|n| n.conversation == conversation) {
                    let shown = terminal.clone();
                    native.view.update(cx, |v, cx| v.command(call, shown, cx));
                }
                cx.emit(CommandStarted { terminal });
            }
            Event::WaxwingEnded {
                session,
                conversation,
                error,
            } => {
                let Some(native) = (self.waxwing.get_mut(&session))
                    .filter(|native| native.conversation == conversation)
                else {
                    return;
                };
                // Found not running, or ended: it starts again when woken,
                // as its run is next shown or sent something.
                native.opened = false;
                native.asleep = true;
                native.queued.clear();
                let was = native.agent.take();
                native.view.update(cx, |v, cx| v.end(error, cx));
                if was.is_some_and(|(state, _)| state != AgentState::Done) {
                    cx.emit(AgentChanged {
                        session,
                        state: AgentState::Done,
                    });
                }
            }
        }
    }
}

/// Whether `path` is in one of the folders `locked`, and in none of `runs`
/// further in: the innermost folder it's in decides.
fn in_locked<'a>(
    path: &str,
    locked: impl Iterator<Item = &'a str>,
    runs: impl Iterator<Item = &'a str>,
) -> bool {
    let holds = |folder: &&str| {
        (path.strip_prefix(folder.trim_end_matches('/')))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let innermost = locked.filter(holds).map(str::len).max();
    innermost.is_some_and(|in_it| runs.filter(holds).all(|run| run.len() <= in_it))
}

/// A terminal's way out to its session: whatever link is current. While
/// there is none, input is dropped rather than held, so nothing typed into a
/// dead link runs later by surprise.
struct SessionPty {
    session: String,
    state: Mutex<PtyState>,
}

struct PtyState {
    sender: Option<Sender>,
    cols: u16,
    rows: u16,
}

impl SessionPty {
    fn new(session: String, sender: Option<Sender>) -> Self {
        Self {
            session,
            state: Mutex::new(PtyState {
                sender,
                cols: 80,
                rows: 24,
            }),
        }
    }

    fn set_sender(&self, sender: Option<Sender>) {
        self.state.lock().unwrap().sender = sender;
    }
}

impl Pty for SessionPty {
    fn input(&self, bytes: &[u8]) {
        let state = self.state.lock().unwrap();
        if let Some(sender) = &state.sender {
            let _ = sender.send(&Request::PtyInput {
                session: self.session.clone(),
                bytes: bytes.to_vec(),
            });
        }
    }

    /// Kept for the next attach, and sent now if there is a link.
    fn resize(&self, cols: u16, rows: u16) {
        let mut state = self.state.lock().unwrap();
        state.cols = cols;
        state.rows = rows;
        if let Some(sender) = &state.sender {
            let _ = sender.send(&Request::PtyResize {
                session: self.session.clone(),
                cols,
                rows,
            });
        }
    }

    fn size(&self) -> (u16, u16) {
        let state = self.state.lock().unwrap();
        (state.cols, state.rows)
    }
}

fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64
}

/// What a new worktree asks for once made: on a branch that exists, made
/// with no base, the stack on GitHub holding it, if any; a new branch is in
/// none yet.
fn stack_pull_after(base: Option<&str>) -> Option<proto::StackMove> {
    base.is_none().then_some(proto::StackMove::Pull)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_on_a_branch_that_exists_brings_its_stack() {
        assert_eq!(stack_pull_after(None), Some(proto::StackMove::Pull));
        assert_eq!(stack_pull_after(Some("origin/main")), None);
    }

    #[test]
    fn only_the_lookouts_own_checkout_is_locked() {
        let runs = ["/w/shop", "/w/shop/.trees/feat", "/w/shop.worktrees/fix"];
        let locked = |path| in_locked(path, ["/w/shop"].into_iter(), runs.into_iter());
        assert!(locked("/w/shop"));
        assert!(locked("/w/shop/src/cart.rs"));
        // A run's worktree, beside it or inside it, and a folder whose name
        // only starts the same.
        assert!(!locked("/w/shop.worktrees/fix/src/cart.rs"));
        assert!(!locked("/w/shop/.trees/feat/src/cart.rs"));
        assert!(!locked("/w/shopping/list.md"));
        assert!(!in_locked("/w/shop/a", [].into_iter(), runs.into_iter()));
    }

    use gpui::TestAppContext;
    use term::Rgb;

    fn colors() -> Colors {
        let black = Rgb { r: 0, g: 0, b: 0 };
        Colors {
            foreground: black,
            background: black,
            cursor: black,
            ansi: [black; 16],
            dark: true,
        }
    }

    /// A host that never connects. `Host::new` would try to on a thread of
    /// its own, and its failing would wake the host from that thread, which
    /// the test scheduler reports as nondeterminism.
    fn host(cx: &mut TestAppContext) -> Entity<Host> {
        let target = Target::parse("local").unwrap();
        let daemon = Arc::new(Daemon { builds: Vec::new() });
        cx.new(|cx| Host::unconnected(target, daemon, "me".into(), cx))
    }

    fn open(host: &Entity<Host>, name: &str, cx: &mut TestAppContext) {
        host.update(cx, |h, cx| {
            h.open_session(
                name.into(),
                vec!["/".into()],
                None,
                Vec::new(),
                true,
                None,
                colors(),
                cx,
            );
        });
    }

    fn elsewhere(name: &str, agent: Option<AgentState>) -> Event {
        Event::PtyElsewhere {
            session: name.into(),
            agent,
            bytes: b"screen".to_vec(),
            reset: true,
            input: false,
        }
    }

    #[gpui::test]
    fn a_session_in_another_build_waits_to_be_restarted_here(cx: &mut TestAppContext) {
        let host = host(cx);
        let changes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = changes.clone();
        cx.update(|cx| {
            cx.subscribe(&host, move |_, ev: &AgentChanged, _| {
                heard.borrow_mut().push(ev.state)
            })
            .detach()
        });
        open(&host, "agent", cx);
        host.update(cx, |h, cx| {
            h.event(elsewhere("agent", Some(AgentState::Working)), cx);
            let s = h.session("agent").unwrap();
            let working = Elsewhere {
                agent: Some(AgentState::Working),
                input: false,
            };
            assert_eq!(s.elsewhere, Some(working));
            assert_eq!(s.agent.map(|(a, _)| a), Some(AgentState::Working));
            assert!(!s.asleep);
            // Shown, it doesn't start: it waits to be restarted here.
            h.wake("agent", cx);
            assert!(h.session("agent").unwrap().elsewhere.is_some());
            // Its agent finishing there is heard, as a hook would be.
            h.event(elsewhere("agent", Some(AgentState::Done)), cx);
        });
        cx.run_until_parked();
        assert_eq!(*changes.borrow(), [AgentState::Done]);
        host.update(cx, |h, cx| {
            h.restart_here("agent");
            let s = h.session("agent").unwrap();
            assert!(s.elsewhere.is_none() && s.take_over);
            // One sent before the old server heard is dropped.
            h.event(elsewhere("agent", Some(AgentState::Done)), cx);
            assert!(h.session("agent").unwrap().elsewhere.is_none());
            h.event(
                Event::PtyOpened {
                    session: "agent".into(),
                    attached: false,
                    replay: Vec::new(),
                    agent: None,
                    doing: None,
                    conversation: None,
                },
                cx,
            );
            assert!(!h.session("agent").unwrap().take_over);
        });
    }

    #[gpui::test]
    fn a_session_gone_from_another_build_starts_as_any_lost_one(cx: &mut TestAppContext) {
        let host = host(cx);
        open(&host, "hidden", cx);
        open(&host, "shown", cx);
        host.update(cx, |h, cx| {
            h.event(elsewhere("hidden", None), cx);
            h.event(elsewhere("shown", None), cx);
            h.wake("shown", cx);
            for name in ["hidden", "shown"] {
                h.event(
                    Event::PtyMissing {
                        session: name.into(),
                    },
                    cx,
                );
            }
            // Its run not shown yet: asleep until it is.
            let hidden = h.session("hidden").unwrap();
            assert!(hidden.elsewhere.is_none() && hidden.asleep);
            // Shown: started at once, not left asleep.
            let shown = h.session("shown").unwrap();
            assert!(shown.elsewhere.is_none() && !shown.asleep);
        });
    }

    /// Two tabs on a file share its place among those followed, which goes
    /// with the last of them; each hears of its own file only.
    #[gpui::test]
    fn a_file_is_followed_until_its_last_tab_closes(cx: &mut TestAppContext) {
        let host = host(cx);
        // How often each has heard.
        let tab = |path: &str, cx: &mut TestAppContext| {
            cx.new(|cx| {
                Host::follow(&host, path.into(), cx, |heard: &mut usize, _| *heard += 1);
                0
            })
        };
        let first = tab("/notes/plan.md", cx);
        let second = tab("/notes/plan.md", cx);
        let other = tab("/notes/other.md", cx);
        let change = |paths: &[&str], cx: &mut TestAppContext| {
            let paths = paths.iter().map(|p| p.to_string()).collect();
            host.update(cx, |h, cx| h.event(Event::FilesChanged { paths }, cx));
            cx.run_until_parked();
        };
        change(&["/notes/plan.md"], cx);
        let heard = |tab: &Entity<usize>, cx: &mut TestAppContext| tab.read_with(cx, |n, _| *n);
        assert_eq!((heard(&first, cx), heard(&second, cx)), (1, 1));
        assert_eq!(heard(&other, cx), 0);

        let followed = |cx: &mut TestAppContext| {
            host.read_with(cx, |h, _| {
                let mut paths: Vec<String> = h.followed.keys().cloned().collect();
                paths.sort();
                paths
            })
        };
        cx.update(|_| drop(first));
        cx.run_until_parked();
        assert_eq!(followed(cx), ["/notes/other.md", "/notes/plan.md"]);
        change(&["/notes/plan.md", "/notes/other.md"], cx);
        assert_eq!((heard(&second, cx), heard(&other, cx)), (2, 1));
        cx.update(|_| drop(second));
        cx.run_until_parked();
        assert_eq!(followed(cx), ["/notes/other.md"]);
    }

    /// A Waxwing session's events reach its view, give the run its state,
    /// and its end leaves it to start again when woken.
    #[gpui::test]
    fn a_waxwing_session_is_drawn_and_its_state_reported(cx: &mut TestAppContext) {
        let host = host(cx);
        let name = "/w#1/agent";
        let view = host.update(cx, |h, cx| {
            h.open_waxwing(name.into(), "/w".into(), "c-1".into(), true, cx)
        });
        let waxwing = |event: serde_json::Value| Event::Waxwing {
            session: name.into(),
            conversation: "c-1".into(),
            event: event.to_string(),
        };
        let agent = |cx: &mut TestAppContext| {
            host.read_with(cx, |h, _| h.waxwing(name).unwrap().agent.map(|(a, _)| a))
        };
        host.update(cx, |h, cx| {
            h.event(
                waxwing(serde_json::json!({
                    "kind": "opened", "session": "s", "dir": "/w", "model": "claude-haiku-5-5",
                    "effort": "medium", "compact_at": 1000, "state": "idle", "cost": 0.0,
                    "entries": [{"id": "u1", "role": "user", "at": 0,
                                 "blocks": [{"type": "text", "text": "hi"}]}],
                })),
                cx,
            )
        });
        assert_eq!(agent(cx), None);
        view.read_with(cx, |v, _| assert_eq!(v.transcript.entries.len(), 1));
        host.update(cx, |h, cx| {
            h.event(
                waxwing(serde_json::json!({"kind": "state", "state": "running"})),
                cx,
            );
            h.event(
                Event::WaxwingCommand {
                    session: name.into(),
                    conversation: "c-1".into(),
                    call: "t1".into(),
                    terminal: "/w#1/cmd-t1".into(),
                },
                cx,
            );
        });
        assert_eq!(agent(cx), Some(AgentState::Working));
        host.update(cx, |h, cx| {
            h.event(
                Event::WaxwingEnded {
                    session: name.into(),
                    conversation: "c-1".into(),
                    error: Some("waxwing ended: signal 9".into()),
                },
                cx,
            )
        });
        assert_eq!(agent(cx), None);
        assert!(host.read_with(cx, |h, _| h.asleep(name)));
        view.read_with(cx, |v, _| {
            assert_eq!(v.ended, Some(Some("waxwing ended: signal 9".into())));
            assert!(!v.transcript.busy());
        });
        // Not connected: woken, it waits for the link, and closed, it's gone.
        host.update(cx, |h, cx| {
            h.wake(name, cx);
            assert!(!h.asleep(name));
            h.close_session(name);
            assert!(h.waxwing(name).is_none());
        });
    }

    /// A prompt not taken when the session opens again, as after the link
    /// dropped, goes again with its ID, once; and the view sends what it
    /// was holding for the turn's end without updating the host inside its
    /// own update.
    #[gpui::test]
    fn a_prompt_not_taken_goes_again_with_its_id(cx: &mut TestAppContext) {
        let host = host(cx);
        let name = "/w#1/agent";
        let view = host.update(cx, |h, cx| {
            h.open_waxwing(name.into(), "/w".into(), "c-1".into(), false, cx)
        });
        let event = |event: serde_json::Value| Event::Waxwing {
            session: name.into(),
            conversation: "c-1".into(),
            event: event.to_string(),
        };
        let opened = || {
            event(serde_json::json!({
                "kind": "opened", "session": "c-1", "dir": "/w", "model": "m",
                "effort": "medium", "compact_at": 1000, "state": "idle", "cost": 0.0,
                "entries": [],
            }))
        };
        let prompts = |cx: &mut TestAppContext| {
            host.read_with(cx, |h, _| {
                (h.waxwing(name).unwrap().queued.iter())
                    .filter_map(|i| match i {
                        proto::WaxwingInput::Prompt { request, text } => {
                            Some((request.clone(), text.clone()))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
        };
        view.update(cx, |v, cx| assert!(v.send("fix it", cx)));
        cx.run_until_parked();
        let first = prompts(cx);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].1, "fix it");

        // An earlier conversation's last events, under the same session
        // name, change nothing here.
        host.update(cx, |h, cx| {
            let old = |kind: serde_json::Value| Event::Waxwing {
                session: name.into(),
                conversation: "c-0".into(),
                event: kind.to_string(),
            };
            h.event(
                old(serde_json::json!({"kind": "state", "state": "running"})),
                cx,
            );
            h.event(
                Event::WaxwingEnded {
                    session: name.into(),
                    conversation: "c-0".into(),
                    error: None,
                },
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(prompts(cx), first, "still queued");
        view.read_with(cx, |v, _| {
            assert_eq!(v.ended, None);
            assert_eq!(v.transcript.state, None);
        });

        // Opened: the host drops its own copy, and the view sends it again.
        // With no link here, that waits in the host's queue once more.
        host.update(cx, |h, cx| h.event(opened(), cx));
        cx.run_until_parked();
        assert_eq!(prompts(cx), first, "the same ID, once");
        assert!(view.read_with(cx, |v, _| v.transcript.busy()));

        // Taken: a message held for the turn's end goes when it ends.
        let accepted =
            serde_json::json!({"kind": "accepted", "request": first[0].0, "duplicate": false});
        host.update(cx, |h, cx| {
            h.event(
                event(serde_json::json!({"kind": "state", "state": "running"})),
                cx,
            );
            h.event(event(accepted), cx);
        });
        view.update(cx, |v, cx| v.tell("and then this", cx));
        host.update(cx, |h, cx| {
            h.event(
                event(serde_json::json!({"kind": "state", "state": "idle"})),
                cx,
            );
        });
        cx.run_until_parked();
        let texts: Vec<_> = prompts(cx).into_iter().map(|(_, t)| t).collect();
        assert_eq!(texts, ["fix it", "and then this"]);
    }
}
