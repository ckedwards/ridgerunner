//! A host: this machine, an SSH host or a container, reached through its
//! `ridged`. Every workspace there shares its link. The link is pinged, and
//! replaced when it drops or goes quiet; terminal sessions live in `ridged`,
//! so they attach again as they were.

use crate::link::{Daemon, Delivery, Link, Sender, Target};
use futures::{StreamExt, channel::mpsc};
use gpui::{App, AppContext, Context, Entity};
use proto::{AgentState, Container, Event, Place, Request};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use term::{Colors, Pty, TerminalView};

/// How often the link is pinged, and how long without an answer before it
/// is given up as dead and replaced.
const PING: Duration = Duration::from_secs(1);
const DEAD: Duration = Duration::from_secs(3);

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

/// A repository's local branches, newest first, and the one checked out.
pub struct Branches {
    pub current: Option<String>,
    pub list: Vec<String>,
}

/// A terminal session in `ridged`, and the view that shows it.
pub struct Session {
    pty: Arc<SessionPty>,
    pub view: Entity<TerminalView>,
    cwd: String,
    command: Option<String>,
    env: Vec<(String, String)>,
    /// The program ended, with its exit code if it had one.
    pub exited: Option<Option<u32>>,
    /// The agent's last reported state, and when it was reported.
    pub agent: Option<(AgentState, Instant)>,
}

pub struct Host {
    pub target: Target,
    daemon: Arc<Daemon>,
    tx: mpsc::UnboundedSender<Message>,
    generation: u64,
    pub link: LinkState,
    sessions: HashMap<String, Session>,
    /// Each workspace folder's branch, from `git status`; `None` when
    /// detached or not a repository.
    branches: HashMap<String, Option<String>>,
    /// Requests waiting on their answers.
    wanted_branches: HashMap<String, Vec<Then<Result<Branches, String>>>>,
    wanted_probes: HashMap<String, Vec<Then<Result<Place, String>>>>,
    wanted_worktrees: HashMap<(String, String), Then<Result<String, String>>>,
    wanted_containers: HashMap<String, Vec<(Request, Then<Result<Container, String>>)>>,
    wanted_dirty: HashMap<String, Vec<Then<Result<usize, String>>>>,
    /// Removals asked for, by `worktree:<path>` or `container:<id>`.
    wanted_removals: HashMap<String, Then<Result<(), String>>>,
    /// Stopped for good: its container is gone.
    stopped: bool,
}

impl Host {
    pub fn new(target: Target, daemon: Arc<Daemon>, cx: &mut Context<Self>) -> Self {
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
        let mut host = Self {
            target,
            daemon,
            tx,
            generation: 0,
            link: LinkState::Connecting {
                attempt: 0,
                last_error: None,
            },
            sessions: HashMap::new(),
            branches: HashMap::new(),
            wanted_branches: HashMap::new(),
            wanted_probes: HashMap::new(),
            wanted_worktrees: HashMap::new(),
            wanted_containers: HashMap::new(),
            wanted_dirty: HashMap::new(),
            wanted_removals: HashMap::new(),
            stopped: false,
        };
        host.connect(Duration::ZERO);
        host
    }

    /// Starts a terminal session, or attaches to the one of that name if
    /// `ridged` still has it, and returns its view.
    pub fn open_session(
        &mut self,
        name: String,
        cwd: String,
        command: Option<String>,
        env: Vec<(String, String)>,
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
        };
        self.send_open(&name, &session);
        self.sessions.insert(name, session);
        view
    }

    /// Ends a session: its program is stopped.
    pub fn close_session(&mut self, name: &str) {
        if self.sessions.remove(name).is_some() {
            self.send(Request::PtyClose {
                session: name.into(),
            });
        }
    }

    pub fn session(&self, name: &str) -> Option<&Session> {
        self.sessions.get(name)
    }

    /// Asks for a folder's branch; it arrives in [`Host::branch`].
    pub fn watch_branch(&mut self, path: String) {
        self.branches.entry(path.clone()).or_insert(None);
        self.send(Request::GitStatus { path });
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

    /// A new worktree on a new branch from `base`; `then` gets its folder.
    pub fn add_worktree(
        &mut self,
        path: String,
        branch: String,
        base: String,
        then: impl FnOnce(Result<String, String>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.is_up() {
            cx.defer(move |cx| then(Err("not connected".into()), cx));
            return;
        }
        self.send(Request::WorktreeAdd {
            path: path.clone(),
            branch: branch.clone(),
            base,
        });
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

    /// While the link is down: what to say about it.
    pub fn trouble(&self) -> Option<String> {
        match &self.link {
            LinkState::Up { .. } => None,
            LinkState::Connecting {
                attempt,
                last_error: None,
            } if *attempt == 0 => Some(format!("Connecting to {}…", self.target.short())),
            LinkState::Connecting { last_error, .. } => Some(format!(
                "Can't reach {}, trying again: {}",
                self.target.short(),
                last_error.as_deref().unwrap_or("no answer")
            )),
        }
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
            if last_pong.elapsed() > DEAD {
                self.reconnect(format!("no answer for {} s", DEAD.as_secs()), cx);
                cx.notify();
                return;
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
                self.link = LinkState::Up {
                    link,
                    last_pong: Instant::now(),
                    rtt: None,
                };
                for (name, session) in &self.sessions {
                    session.pty.set_sender(Some(sender.clone()));
                    self.send_open(name, session);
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
                for waiting in self.wanted_containers.values() {
                    if let Some((request, _)) = waiting.first() {
                        self.send(request.clone());
                    }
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
                session,
                replay,
                agent,
                ..
            } => {
                // Attached or new, the screen starts over, from the
                // session's recent output if it has any.
                if let Some(session) = self.sessions.get_mut(&session) {
                    session.exited = None;
                    session.agent = agent.map(|(state, secs)| {
                        let at = Instant::now()
                            .checked_sub(Duration::from_secs(secs))
                            .unwrap_or_else(Instant::now);
                        (state, at)
                    });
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
                if let Some(session) = self.sessions.get_mut(&session) {
                    session.exited = Some(code);
                }
            }
            Event::AgentState { session, state } => {
                if let Some(session) = self.sessions.get_mut(&session) {
                    session.agent = Some((state, Instant::now()));
                }
            }
            Event::Branches {
                path,
                current,
                branches,
                error,
            } => {
                for then in self.wanted_branches.remove(&path).unwrap_or_default() {
                    let result = match &error {
                        Some(e) => Err(e.clone()),
                        None => Ok(Branches {
                            current: current.clone(),
                            list: branches.clone(),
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
            Event::ContainerRemoved { id, result } => {
                if let Some(then) = self.wanted_removals.remove(&format!("container:{id}")) {
                    cx.defer(move |cx| then(result, cx));
                }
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
                self.branches.insert(path, branch);
            }
            Event::Error { message } => eprintln!("ridged: {message}"),
            Event::Hello { .. }
            | Event::DirListing { .. }
            | Event::Watching { .. }
            | Event::Changed { .. } => {}
        }
    }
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
