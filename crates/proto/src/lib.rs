//! The messages between the app and `ridged`, and how they are framed on a
//! byte stream: a u32 little-endian length, then the message in postcard.
//!
//! The app always runs a `ridged` it carries, so there is no versioning: the
//! `Hello` only checks that the build `ridged` names is one of the app's.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use std::time::Instant;

/// From the app to `ridged`.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Request {
    Hello,
    /// Answered by `Event::Pong` with the same `sent`, for round trips and
    /// to notice a link that has stalled.
    Ping {
        sent: u64,
    },
    /// The folder at `path`, for picking a workspace's: `~` at its start is
    /// the user's home there.
    ListDir {
        path: String,
    },
    /// The containers running here, in docker and podman, for picking one
    /// as a workspace's host.
    Containers,
    GitStatus {
        path: String,
    },
    /// Watch a folder and everything under it that git doesn't ignore, or
    /// with `all`, everything; changes arrive as `Event::Changed`. A folder
    /// is watched once per connection: asked again, nothing changes. The
    /// watch lasts until `Unwatch`, the connection's end or the folder's.
    Watch {
        path: String,
        all: bool,
    },
    /// Stop watching the folder at `path`, as nothing needs it watched.
    Unwatch {
        path: String,
    },
    /// Follow these files, by their full paths, wherever they are, in place
    /// of those asked for before; none ends it. Changes to them arrive as
    /// `Event::FilesChanged`, once for each new one as soon as it's
    /// followed. A file, or its folder, that isn't there is followed too,
    /// for when it is.
    FollowFiles {
        paths: Vec<String>,
    },
    /// Start a terminal session, or attach to the one of that name: its
    /// recent output is replayed, then it goes on.
    PtyOpen {
        session: String,
        /// Where it starts: the first of these folders there is, else `/`.
        /// A shell's run may have moved to a worktree removed since.
        cwd: Vec<String>,
        /// A command line for the user's login shell to run, or `None` for
        /// the shell itself. Through the shell, a program gets the PATH and
        /// environment a login gives, as when typed.
        command: Option<String>,
        /// Set in the session's environment, before the login shell's own.
        env: Vec<(String, String)>,
        term: String,
        cols: u16,
        rows: u16,
        /// Only attach: if there's no session of that name, start none and
        /// answer `PtyMissing`. A restored run attaches this way, and starts
        /// its sessions again when first shown. One that another build's
        /// server still holds is answered with `PtyElsewhere` instead.
        attach_only: bool,
        /// The app that starts it, by the id in its state file: only that
        /// app is shown it from another build's server, or ends it there.
        owner: String,
        /// Starts it here in place of another build's server: the session
        /// of that name is ended there first.
        take_over: bool,
        /// A command of the Commands tab: `ridged` keeps its output as text
        /// and how it ended, with the run's last ended ones.
        record: Option<Record>,
    },
    PtyInput {
        session: String,
        bytes: Vec<u8>,
    },
    PtyResize {
        session: String,
        cols: u16,
        rows: u16,
    },
    /// Ends a session and everything it started, without waiting for it,
    /// here or in another build's server.
    PtyClose {
        session: String,
        owner: String,
    },
    /// Ends sessions as `PtyClose` does, and answers with
    /// [`Event::SessionsEnded`] once all they started has exited: before
    /// their worktree is removed, so nothing of theirs writes into it as it
    /// goes.
    EndSessions {
        sessions: Vec<String>,
        /// The app that started them, as in `PtyOpen`.
        owner: String,
        id: u64,
    },
    /// Ends every session, as `EndSessions` does, whichever app started it
    /// and whether or not one is attached, and then the server: from
    /// `ridged stop`, which hears it's done as the connection closes.
    Stop,
    /// What is at `path`, for adding it as a workspace; `~` at its start is
    /// the user's home there.
    Probe {
        path: String,
    },
    /// Which of the agents the app can start are installed here: found by
    /// the user's login shell, which starts them.
    Agents,
    /// Builds and starts the devcontainer of the folder at `path`, a checkout
    /// or a worktree, or finds the one running: through the `devcontainer`
    /// CLI, with the main repository's git directory mounted at its own path.
    DevcontainerUp {
        path: String,
        /// Forward this host's SSH agent into it, if it has one.
        ssh_agent: bool,
        /// Share this host's `gh` sign-in with it, for `gh` and for git over
        /// HTTPS to GitHub.
        gh: bool,
        /// Give it the Claude Code sign-in shared by the containers on this
        /// host, in a volume of their own.
        claude: bool,
    },
    /// A mode's changes in the checkout or worktree at `path`. `ridged` keeps
    /// its tree, for [`Request::Children`].
    Changes {
        path: String,
        mode: Mode,
        /// The branch Branch mode compares with, when the run's pull request
        /// names one: in a stack, the branch below.
        base: Option<String>,
    },
    /// A folder's entries in the tree of the last [`Request::Changes`] for
    /// `path`: `""` is the top.
    Children {
        path: String,
        folder: String,
    },
    /// One file's diff, in the mode of the last [`Request::Changes`].
    FileDiff {
        path: String,
        file: String,
    },
    /// A file's contents, for viewing.
    /// The pull request for the branch checked out in `path`, through `gh`.
    PullRequest {
        path: String,
    },
    /// An agent's tool, from `ridged mcp` in its session: for the app
    /// attached to the session, which drives the browser and sees the run.
    ToolCall {
        session: String,
        tool: String,
        /// The tool's arguments, as JSON.
        arguments: String,
    },
    /// The app's answer to [`Event::ToolCall`] `call`.
    ToolAnswer {
        call: u64,
        result: Result<Vec<ToolContent>, String>,
    },
    /// Write a file over the one the app read, unless it changed since: its
    /// bytes must still have digest `base`.
    WriteFile {
        path: String,
        text: String,
        base: u64,
    },
    ReadFile {
        path: String,
    },
    /// Make a file that isn't there yet, with `text` in it, and the folders
    /// on its way that aren't: refused if there's one, unless `replace`,
    /// when it's written over, as Save As's Replace asks.
    CreateFile {
        path: String,
        text: String,
        replace: bool,
    },
    /// A file's bytes, to show it as an image or a PDF: none if they still
    /// have digest `unless`, the one the app already shows.
    ReadBytes {
        path: String,
        unless: Option<u64>,
    },
    /// Whether `ReadFile` would read the file at `path`, or `ReadBytes`
    /// unless `text`: asked before an agent's file opens, so it hears of one
    /// that can't be shown.
    CanShow {
        path: String,
        text: bool,
    },
    /// Whether `path`, a full path or one from `~`, names a file: a path in
    /// a terminal's text, to open.
    FindFile {
        path: String,
    },
    /// The folder the program in front in a session's terminal is in: a
    /// relative path in its text is from there.
    SessionCwd {
        session: String,
    },
    /// Where a shell is beside its run, in `path`: whether it was left
    /// behind in another worktree when the run moved.
    ShellWorktree {
        session: String,
        path: String,
    },
    /// How many uncommitted changes the checkout or worktree at `path` has,
    /// untracked files among them.
    Dirty {
        path: String,
    },
    /// Removes the worktree at `path`, changes and all; its branch stays.
    WorktreeRemove {
        path: String,
    },
    /// Removes a run's container, ending everything in it.
    ContainerRemove {
        engine: String,
        id: String,
    },
    /// The local branches of the repository holding `path`, most recently
    /// committed first, and the one checked out there; its remotes'
    /// branches; and its worktrees.
    Branches {
        path: String,
    },
    /// Fetches every remote of the repository holding `path`, pruning
    /// branches gone from them, so a new run can start on one.
    Fetch {
        path: String,
    },
    /// A new worktree for the repository holding `path`, beside it in
    /// `<repo>.worktrees/`, locked: on a new branch `branch` from `base`; or,
    /// with no `base`, on the branch `branch` that exists, a local one or a
    /// remote's such as `origin/fix`, which gets a local branch tracking it.
    /// With `latest`, a `base` that's the default branch is the remote's copy
    /// of it, fetched first.
    WorktreeAdd {
        path: String,
        branch: String,
        base: Option<String>,
        latest: bool,
    },
    /// How the default branch of the checkout at `path`, a lookout's, stands
    /// beside the remote's, fetched first; with `forward`, once
    /// fast-forwarded to it, if that's all it takes.
    KeepCurrent {
        path: String,
        forward: bool,
    },
    /// A name for a new branch of the repository at `path`, that none has, for
    /// the work in `prompt`: `agent`, a command, is asked for one, and
    /// `fallback` is used when it has none.
    BranchName {
        path: String,
        agent: Option<String>,
        prompt: String,
        fallback: String,
    },
    /// What's changed in the lookout's checkout at `path`, where nothing is
    /// to be.
    Strays {
        path: String,
    },
    /// Moves those changes, uncommitted, to a new worktree: on the new branch
    /// `branch`, or, when it's not `new`, on `branch`, checked out there now.
    /// The checkout is then clean and on its default branch.
    StraysMove {
        path: String,
        branch: String,
        new: bool,
    },
    /// Puts the checkout at `path` back on its default branch, its changes
    /// first discarded if `discard` is their [`Strays::tree`].
    StraysPutBack {
        path: String,
        discard: Option<String>,
    },
    /// Whether `branch`, of the repository holding `path`, is merged, so
    /// deleting it loses nothing.
    BranchState {
        path: String,
        branch: String,
    },
    /// Deletes the local `branch` of the repository holding `path`: only if
    /// it's merged, unless `force`.
    BranchDelete {
        path: String,
        branch: String,
        force: bool,
    },
    /// From `ridged hook`, which an agent's hooks run: what the agent in
    /// that session is doing now.
    AgentState {
        session: String,
        /// The process that ran the hook: `ridged hook`'s parent, as the
        /// hook's command `exec`s it. Only the session's own process, its
        /// agent, counts, or the one Claude Code continued its conversation
        /// in: an agent it starts inherits `RIDGE_SESSION` too.
        from: u32,
        /// None when the hook only names the conversation, as Copilot's
        /// `sessionStart` does.
        state: Option<AgentState>,
        /// What it's doing, in a line, when the hook says.
        doing: Option<String>,
        /// The agent's conversation, as its hook input names it, for
        /// resuming it after a restart.
        conversation: Option<String>,
        /// Where Claude Code keeps that conversation, as its hook input
        /// names it: the file that says which session it continued in.
        transcript: Option<String>,
    },
    /// From `ridged hook cwd`: the agent in that session changed its folder
    /// to `cwd`, in its main conversation.
    AgentCwd {
        session: String,
        /// As [`Request::AgentState`]'s.
        from: u32,
        cwd: String,
    },
    /// Whether the agent of `session` is a workspace's lookout, and if so
    /// how it stands: sent before the session opens and as it's locked and
    /// unlocked, and kept until the server ends. While it's locked, its
    /// hooks and Waxwing's review refuse what would write in its checkout.
    Lookout {
        session: String,
        lookout: Option<Lookout>,
    },
    /// From `ridged hook` and `ridged mcp`, in a session: how its lookout
    /// stands, answered by [`Event::Lookout`].
    LookoutOf {
        session: String,
    },
    /// The `gh stack` stack holding the branch checked out in `path`.
    Stack {
        path: String,
    },
    /// Sets the upstreams of the branch checked out in `path` and of its
    /// stack's to their own on `origin`, for those pushed there, where they
    /// have none or the trunk's. Answered only if it fails, by
    /// `Event::Error`.
    TrackPushed {
        path: String,
    },
    /// Moves the worktree at `path` along its stack, through `gh stack`.
    StackMove {
        path: String,
        to: StackMove,
    },
    /// Whether `gh` and `gh stack` are ready on this host, for the
    /// repository holding `path`.
    GhStatus {
        path: String,
    },
    /// The pull requests of `branches`, of the repository holding `path`.
    StackPullRequests {
        path: String,
        branches: Vec<String>,
    },
    /// Whether pull request `number`, of `branch` in the repository holding
    /// `path`, is in a stack on GitHub. Read only: nothing changes here.
    RemoteStack {
        path: String,
        branch: String,
        number: u64,
    },
    /// What a worktree's commands are made from: its `.ridgerunner.yaml`,
    /// the project files commands are found in, and its remotes.
    ProjectFiles {
        path: String,
    },
    /// A run's commands, running and ended, as `ridged` keeps them.
    CommandHistory {
        run: String,
    },
    /// An ended command's output, its last `MAX_OUTPUT` bytes.
    CommandOutput {
        path: String,
    },
    /// Whether `port` is free here, or with `next`, the first free one from it.
    FreePort {
        port: u16,
        next: bool,
    },
    /// What Sync stack would do in the worktree at `path`, from what was
    /// last fetched, touching nothing: `branches` from the bottom, each going
    /// into the one below, the bottom into `trunk`'s remote branch.
    SyncState {
        path: String,
        trunk: String,
        branches: Vec<String>,
    },
    /// The model the agent `agent` (`claude`, `copilot`) has in conversation
    /// `conversation`: its last reply's, else its settings'.
    AgentModel {
        agent: String,
        conversation: String,
    },
    /// The failing checks of the pull request of the branch checked out at
    /// `path`, with the last lines of their logs, for Fix CI.
    FailedChecks {
        path: String,
    },
    /// How many review threads of the pull request at `url` aren't
    /// resolved, asked in the worktree at `path`, for Address review
    /// comments.
    ReviewThreads {
        path: String,
        url: String,
    },
    /// What GitHub allows for pull request `number`'s auto-merge, in the
    /// repository holding `path`. Read only.
    MergeOptions {
        path: String,
        number: u64,
    },
    /// Turns GitHub's auto-merge on or off for pull request `number`, in the
    /// repository holding `path`, or merges it now, as the user asked.
    AutoMerge {
        path: String,
        number: u64,
        to: AutoMerge,
    },
    /// Starts Waxwing's session `session`, or attaches to it if it runs:
    /// the app gets its state as `Event::Waxwing` with an `opened` event,
    /// then each change. Sent with the key each time, as `ridged` keeps it
    /// only while the session's `waxwing` runs: after `ridged` restarts, a
    /// session waits for the app to send it again.
    WaxwingOpen(Box<WaxwingOpen>),
    /// Something for a running Waxwing session to do: the one in
    /// conversation `conversation`, as `WaxwingOpen` named it.
    WaxwingInput {
        session: String,
        conversation: String,
        input: WaxwingInput,
    },
}

/// What [`Request::WaxwingOpen`] starts a session with.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct WaxwingOpen {
    /// The run's session name, as for its terminals: `<workspace>#<run>…`.
    pub session: String,
    /// The run agent's conversation, a UUID: Waxwing's ID for the session,
    /// which names its log. A run's number, and so its session name, is
    /// used again by a later run; this isn't.
    pub conversation: String,
    /// The worktree.
    pub dir: String,
    /// The app that starts it, as in `PtyOpen`.
    pub owner: String,
    /// The build of `waxwing` to run: the app puts `waxwing-<build>` beside
    /// `ridged`, as it does `ridged`.
    pub build: String,
    /// The provider's key. Never written down, and never in an
    /// environment: it reaches `waxwing` over a pipe.
    pub key: waxwing_wire::Secret,
    pub model: Option<String>,
    pub effort: Option<waxwing_wire::Effort>,
    pub compact_at: Option<u64>,
    /// The provider's address, for a proxy, from Waxwing's config.
    pub base_url: Option<String>,
    /// Only shows the session if it runs, as after the app restarts: one
    /// that doesn't is answered `WaxwingEnded` with no error, and starts
    /// when its run is shown. The key is empty then.
    pub attach_only: bool,
    /// Starts it again with this message's key and choices if it runs this
    /// conversation and no turn is running or waiting, as after the user
    /// changed Waxwing's settings: `waxwing` reopens the conversation from
    /// its log. Otherwise as without it.
    pub restart: bool,
}

/// What the app asks of a running Waxwing session.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum WaxwingInput {
    /// A prompt, with an ID of the app's: one sent twice is taken once.
    Prompt { request: String, text: String },
    /// Carries on a turn cut short when `waxwing` stopped.
    Resume,
    /// Stops the turn, or ends one waiting on an approval.
    Cancel,
    /// Answers the approval tool call `call` waits on.
    Approve {
        call: String,
        allow: bool,
        reason: Option<String>,
    },
}

/// A failing check, as [`Request::FailedChecks`] found it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    pub name: String,
    /// Its workflow, for a GitHub Actions job: `CI`.
    pub workflow: String,
    /// Its page.
    pub link: String,
    /// The last lines of its failed steps' logs, without their timestamps;
    /// empty for a check that isn't an Actions job, or whose log didn't read.
    pub log: String,
}

/// The lines of a failing job's log [`Request::FailedChecks`] keeps.
pub const LOG_LINES: usize = 200;

/// What [`Request::SyncState`] found.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncState {
    /// What the bottom branch goes into, as compared: `origin/main`.
    pub trunk: String,
    /// Branches that don't hold the tip of the one they go into.
    pub behind: Vec<String>,
    /// Branches whose remote branch isn't where they are, or that have none.
    pub unpushed: Vec<String>,
    /// Branches a trial merge onto the one below conflicts for, with the
    /// files: a hint, as a rebase applies one commit at a time.
    pub conflicts: Vec<(String, Vec<String>)>,
}

/// A command started in a run's Commands tab, for `ridged` to keep.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The run's sessions' prefix, `<workspace>#<run>`: its commands are
    /// kept together.
    pub run: String,
    /// The command's key in its list, for its last attempt.
    pub key: String,
    pub name: String,
    pub line: String,
    /// The port it was given as `$PORT`.
    pub port: Option<u16>,
}

/// A command as `ridged` keeps it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    pub session: String,
    pub key: String,
    pub name: String,
    pub line: String,
    pub port: Option<u16>,
    /// Seconds since the epoch.
    pub started: u64,
    /// When it ended, unless running: `ridged` ended without seeing it end.
    pub ended: Option<u64>,
    /// Its exit code, if it ended with one.
    pub code: Option<u32>,
    /// Stopped from the app, rather than ending of itself.
    pub stopped: bool,
    /// Its session is still there.
    pub running: bool,
    /// Its output, as plain text, on the host.
    pub output: String,
}

/// How much of an ended command's output is read back.
pub const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

/// A run's kept commands: those that ended, the newest.
pub const KEPT_COMMANDS: usize = 20;

/// What [`Request::ProjectFiles`] found.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFiles {
    /// `.ridgerunner.yaml` at the worktree's top.
    pub config: Option<String>,
    /// The files commands are found in, at the top and a folder down, by
    /// their path from the top; lockfiles with no text, as only their being
    /// there matters.
    pub files: Vec<(String, String)>,
    /// The remotes' URLs.
    pub remotes: Vec<String>,
    /// The repository's main checkout, which its worktrees share: what a
    /// user's file's `match: path:` names.
    pub checkout: Option<String>,
}

/// The way a pull request merges on GitHub.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeMethod {
    Squash,
    Rebase,
    /// A merge commit.
    Merge,
}

impl MergeMethod {
    /// GitHub's GraphQL name for it, as `autoMergeRequest` gives it.
    pub fn graphql(self) -> &'static str {
        match self {
            Self::Squash => "SQUASH",
            Self::Rebase => "REBASE",
            Self::Merge => "MERGE",
        }
    }

    pub fn from_graphql(word: &str) -> Option<Self> {
        [Self::Squash, Self::Rebase, Self::Merge]
            .into_iter()
            .find(|m| m.graphql() == word)
    }

    /// The name a ruleset's `allowed_merge_methods` and `gh pr merge`'s
    /// flag give it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Squash => "squash",
            Self::Rebase => "rebase",
            Self::Merge => "merge",
        }
    }

    /// How the user is told it: "by squash".
    pub fn said(self) -> &'static str {
        match self {
            Self::Squash => "squash",
            Self::Rebase => "rebase",
            Self::Merge => "merge commit",
        }
    }
}

/// What GitHub allows for a pull request's auto-merge: what
/// [`Request::MergeOptions`] found.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MergeOptions {
    /// The repository allows auto-merge.
    pub allowed: bool,
    /// The user can merge into the repository: write access or more.
    pub can_merge: bool,
    /// The method to merge by: of those the repository and the rulesets on
    /// the base branch allow, squash, then rebase, then a merge commit. None
    /// when none is.
    pub method: Option<MergeMethod>,
    /// The base branch merges through a merge queue.
    pub merge_queue: bool,
}

/// What [`Request::AutoMerge`] does.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum AutoMerge {
    /// Turns auto-merge on, by this method. Never merges: a pull request
    /// that could merge as it is answers [`AutoMerged::Ready`] instead.
    On(MergeMethod),
    Off,
    /// Merges it now, as it was at `head`, once the user said so.
    MergeNow {
        method: MergeMethod,
        head: String,
    },
}

/// What a [`Request::AutoMerge`] did.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum AutoMerged {
    Done,
    /// Nothing changed: the pull request can merge as it is, so there's
    /// nothing for auto-merge to wait for, and turning it on would merge it
    /// now. At commit `head`; `unstable` when checks that aren't required
    /// failed.
    Ready {
        head: String,
        unstable: bool,
    },
}

/// `gh` on a host, for a repository: what [`Request::GhStatus`] found.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct GhStatus {
    pub installed: bool,
    pub signed_in: bool,
    /// The `gh stack` extension.
    pub stack: bool,
    /// The repository has a remote on GitHub, so `gh` matters to it.
    pub on_github: bool,
}

/// Where [`Request::StackMove`] goes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum StackMove {
    /// A branch of the stack: `gh stack checkout`.
    To(String),
    /// A new branch of that name on top: `gh stack add`.
    Add(String),
    /// A new stack, for a branch in none: the branch checked out at the
    /// bottom, unless it's the trunk, and a new branch of that name on top:
    /// `gh stack init`. Its trunk is `base` if given and there, else the
    /// branch Branch mode compares with.
    Start { base: Option<String>, name: String },
    /// The stack on GitHub holding the branch checked out, made elsewhere and
    /// not yet tracked here: its other branches fetched and the stack
    /// recorded, the worktree left on its branch: `gh stack checkout
    /// <branch>`.
    Pull,
}

/// A shell's worktrees and its run's, by their tops, all of one repository.
/// A folder removed since, which git can no longer place, is given as it
/// was.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ShellWorktrees {
    /// The run's: the one its `path` is in.
    pub run: String,
    /// The one the shell started in, if of the run's repository, or the
    /// folder it started in, if that's been removed.
    pub started: Option<String>,
    /// The one the shell is in now, or its folder, if that's been removed.
    pub now: String,
    /// The shell's folder has been removed, as with its worktree.
    pub removed: bool,
}

/// Whether `path`, changed in a repository's git directory, is a remote's
/// branch here, or a folder of them: a push or a fetch moved one.
pub fn is_remote_ref(path: &str) -> bool {
    path.contains("/refs/remotes/") || path.ends_with("/refs/remotes")
}

/// A branch's stack, as `gh stack` keeps it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    /// The branch the bottom one goes into.
    pub trunk: String,
    /// From the bottom, as GitHub counts them.
    pub branches: Vec<String>,
    /// The branch checked out, in `branches`.
    pub at: usize,
    /// The branch checked out doesn't hold the tip of the one below.
    pub needs_rebase: bool,
    /// `gh stack` is on the host, to move along the stack with.
    pub can_move: bool,
}

impl Stack {
    /// The branch the checked-out one goes into: the one below, or the
    /// trunk at the bottom.
    pub fn below(&self) -> &str {
        match self.at {
            0 => &self.trunk,
            at => &self.branches[at - 1],
        }
    }

    pub fn at_top(&self) -> bool {
        self.at + 1 == self.branches.len()
    }
}

/// From `ridged` to the app.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Event {
    Hello {
        build: String,
        /// The server's process, which outlives connections.
        server_pid: u32,
    },
    Pong {
        sent: u64,
    },
    /// What `Request::ListDir` found, by the path asked for.
    DirListing {
        path: String,
        result: Result<Listing, String>,
    },
    Containers {
        result: Result<Vec<RunningContainer>, String>,
    },
    GitStatus {
        path: String,
        branch: Option<String>,
        entries: Vec<GitEntry>,
        error: Option<String>,
        /// How long `git status` took on the host.
        micros: u64,
    },
    /// A watch is in place: how many folders it watches, and how long
    /// setting it up took.
    Watching {
        path: String,
        dirs: usize,
        micros: u64,
    },
    /// Paths that changed under a watched folder, gathered over a short
    /// interval.
    Changed {
        /// The folder watched, as asked.
        root: String,
        paths: Vec<String>,
    },
    /// Files followed that changed, were removed or came back, as asked for
    /// in `FollowFiles`, gathered over a short interval.
    FilesChanged {
        paths: Vec<String>,
    },
    /// The folder a watch was asked for is gone: removed since, as when its
    /// worktree is, or not there when asked. Nothing more comes of the
    /// watch.
    Removed {
        /// The folder watched, as asked.
        root: String,
    },
    PtyOpened {
        session: String,
        /// It existed already.
        attached: bool,
        /// Its recent output, to draw its screen again from. A terminal fed
        /// it must not answer the queries in it: they were answered when
        /// first asked, and answers now would reach the program as typing.
        replay: Vec<u8>,
        /// The agent's last reported state, if it runs one that reports,
        /// and how many seconds ago it was reported.
        agent: Option<(AgentState, u64)>,
        /// What it was last doing, in a line.
        doing: Option<String>,
        /// The agent's conversation, as last reported.
        conversation: Option<String>,
    },
    /// No session of that name, for a `PtyOpen` that only attaches; or one
    /// shown from another build's server has ended there.
    PtyMissing {
        session: String,
    },
    /// A session another build's server still holds, after an update, for a
    /// `PtyOpen` that only attaches: the app shows it until it is taken over
    /// (`take_over`). Sent again as it has more output, its agent's state
    /// changes or whether it takes input does.
    PtyElsewhere {
        session: String,
        /// Its agent's last reported state, if it runs one that reports.
        agent: Option<AgentState>,
        /// Output since the last, or all it keeps when `reset`.
        bytes: Vec<u8>,
        reset: bool,
        /// That server takes `PtyInput` and `PtyResize` for it, passed on, as
        /// one of this build or later does; else it's read only.
        input: bool,
    },
    /// What `Request::Agents` found: the commands of those installed, such
    /// as `claude`.
    Agents {
        installed: Vec<String>,
    },
    /// What `Request::Probe` found: the path made absolute, or why not.
    Probed {
        path: String,
        result: Result<Place, String>,
    },
    Branches {
        path: String,
        current: Option<String>,
        branches: Vec<String>,
        /// The remotes' branches, as `origin/fix`, most recently committed
        /// first, without their `HEAD`s.
        remote: Vec<String>,
        worktrees: Vec<Worktree>,
        error: Option<String>,
    },
    /// A [`Request::Fetch`] done, or what git said on failing.
    Fetched {
        path: String,
        result: Result<(), String>,
    },
    BranchName {
        path: String,
        name: String,
    },
    Strays {
        path: String,
        result: Result<Strays, String>,
    },
    /// Moved, to the worktree there.
    StraysMoved {
        path: String,
        result: Result<String, String>,
    },
    StraysPutBack {
        path: String,
        result: Result<(), String>,
    },
    /// A [`Request::KeepCurrent`] done.
    KeptCurrent {
        path: String,
        result: Result<Current, String>,
    },
    BranchState {
        path: String,
        branch: String,
        result: Result<BranchMerge, String>,
    },
    /// A [`Request::BranchDelete`] done, with the commit the branch was
    /// at, to make it again, or `None` for a branch that was gone already;
    /// or refused.
    BranchDeleted {
        path: String,
        branch: String,
        result: Result<Option<String>, String>,
    },
    DevcontainerUp {
        path: String,
        result: Result<Container, String>,
    },
    Dirty {
        path: String,
        result: Result<usize, String>,
    },
    Changes {
        path: String,
        mode: Mode,
        result: Result<ChangeSet, String>,
    },
    Children {
        path: String,
        folder: String,
        result: Result<Vec<TreeEntry>, String>,
    },
    FileDiff {
        path: String,
        file: String,
        result: Result<Vec<DiffLine>, String>,
    },
    FileRead {
        path: String,
        result: Result<FileText, String>,
    },
    /// The answer to a [`Request::ReadBytes`].
    FileBytes {
        path: String,
        unless: Option<u64>,
        result: Result<FileBytes, String>,
    },
    /// Why the file can't be shown, if it can't.
    CanShow {
        path: String,
        text: bool,
        result: Result<(), String>,
    },
    /// The file at `path`, its `~` expanded, if there is one.
    FileFound {
        path: String,
        found: Option<String>,
    },
    /// None where the host can't say, as off Linux.
    SessionCwd {
        session: String,
        cwd: Option<String>,
    },
    /// None unless the shell is at its prompt, in a worktree of the
    /// repository of the run's `path`.
    ShellWorktree {
        session: String,
        path: String,
        worktrees: Option<ShellWorktrees>,
    },
    /// The branch's pull request; none if it has none.
    PullRequest {
        path: String,
        result: Result<Option<PullRequest>, String>,
    },
    /// An agent's tool, for the app to run and answer by `call`.
    ToolCall {
        session: String,
        call: u64,
        tool: String,
        arguments: String,
    },
    /// The answer to a [`Request::ToolCall`], for `ridged mcp`.
    ToolAnswer {
        result: Result<Vec<ToolContent>, String>,
    },
    /// A `WriteFile` done, with the file's new digest, or refused.
    FileWritten {
        path: String,
        result: Result<u64, WriteRefused>,
    },
    /// A [`Request::CreateFile`] done, with the digest of the file made, or
    /// why not.
    FileCreated {
        path: String,
        result: Result<u64, String>,
    },
    /// The sessions of an [`Request::EndSessions`] have ended, and all
    /// they started.
    SessionsEnded {
        id: u64,
    },
    WorktreeRemoved {
        path: String,
        result: Result<(), String>,
    },
    ContainerRemoved {
        id: String,
        result: Result<(), String>,
    },
    /// The worktree made, at `worktree`, or why not.
    WorktreeAdded {
        path: String,
        branch: String,
        result: Result<String, String>,
    },
    /// An agent's hooks reported a new state, or only its conversation.
    AgentState {
        session: String,
        state: Option<AgentState>,
        /// What it's doing, in a line, as last reported.
        doing: Option<String>,
        conversation: Option<String>,
    },
    /// The agent in that session moved into the worktree at `worktree`,
    /// the top of the folder it went to, in the repository it started in,
    /// which has `branch` checked out, none when its HEAD is detached.
    /// `related` when that branch is on one line of history with the one
    /// the agent started on, each with commits off the trunk, as in a
    /// stack.
    AgentMoved {
        session: String,
        worktree: String,
        branch: Option<String>,
        related: bool,
    },
    /// How a session's lookout stands: none when it isn't one.
    Lookout(Option<Lookout>),
    /// What [`Request::Stack`] found: none for a branch in no stack.
    Stack {
        path: String,
        stack: Option<Stack>,
    },
    /// A [`Request::StackMove`] is done, or why not.
    StackMoved {
        path: String,
        result: Result<(), String>,
    },
    GhStatus {
        path: String,
        status: GhStatus,
    },
    /// Each branch asked about, with its pull request, if it has one.
    StackPullRequests {
        path: String,
        result: Result<Vec<(String, Option<PullRequest>)>, String>,
    },
    /// What [`Request::RemoteStack`] found: the stack's branches from the
    /// bottom, or none when the pull request is in no stack on GitHub with
    /// a pull request still to merge.
    RemoteStack {
        path: String,
        branch: String,
        result: Result<Option<Vec<String>>, String>,
    },
    ProjectFiles {
        path: String,
        result: Result<ProjectFiles, String>,
    },
    CommandHistory {
        run: String,
        entries: Vec<CommandEntry>,
    },
    CommandOutput {
        path: String,
        result: Result<String, String>,
    },
    FreePort {
        port: u16,
        next: bool,
        result: Result<u16, String>,
    },
    SyncState {
        path: String,
        result: Result<SyncState, String>,
    },
    AgentModel {
        agent: String,
        conversation: String,
        model: Option<String>,
    },
    FailedChecks {
        path: String,
        result: Result<Vec<FailedCheck>, String>,
    },
    ReviewThreads {
        path: String,
        url: String,
        result: Result<u32, String>,
    },
    MergeOptions {
        path: String,
        number: u64,
        result: Result<MergeOptions, String>,
    },
    /// A [`Request::AutoMerge`] is done, or why not.
    AutoMerged {
        path: String,
        number: u64,
        result: Result<AutoMerged, String>,
    },
    /// One of Waxwing session `session`'s events: a `waxwing_wire::Event`,
    /// as the JSON `waxwing` writes it, since postcard carries neither its
    /// tagged enums nor the tools' JSON inputs. An app that attaches gets an
    /// `opened` event first, with the whole transcript and the state.
    ///
    /// These events name the conversation too: a session name is the run's
    /// agent's whichever conversation it's in, and an old one's last events
    /// can come after the app has opened the next.
    Waxwing {
        session: String,
        conversation: String,
        event: String,
    },
    /// Waxwing session `session` runs a command, tool call `call`, in
    /// terminal session `terminal` of the run, which the app can attach to
    /// as to any terminal. Its output and how it ended are kept as a
    /// command's of the Commands tab are.
    WaxwingCommand {
        session: String,
        conversation: String,
        call: String,
        terminal: String,
    },
    /// Waxwing session `session`'s `waxwing` has ended, or couldn't start:
    /// why, if it didn't end as asked. `WaxwingOpen` starts it again. Also the
    /// answer to an attach-only `WaxwingOpen` for a session that isn't running.
    WaxwingEnded {
        session: String,
        conversation: String,
        error: Option<String>,
    },
    PtyOutput {
        session: String,
        bytes: Vec<u8>,
    },
    PtyExit {
        session: String,
        code: Option<u32>,
    },
    Error {
        message: String,
    },
}

/// What the changes view compares the working tree with.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The index.
    Unstaged,
    /// `HEAD`.
    Uncommitted,
    /// The merge-base with the base branch.
    Branch,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Unstaged, Mode::Uncommitted, Mode::Branch];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Unstaged => "Unstaged",
            Mode::Uncommitted => "Uncommitted",
            Mode::Branch => "Branch",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    /// Renamed from the path given.
    Renamed(String),
}

impl Change {
    pub fn letter(&self) -> &'static str {
        match self {
            Change::Added => "A",
            Change::Modified => "M",
            Change::Deleted => "D",
            Change::Renamed(_) => "R",
        }
    }
}

/// A changed file, with its lines added and removed; none for a binary.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    pub change: Change,
    pub lines: Option<(u32, u32)>,
}

/// A mode's changes: the files, in path order, and what they're against.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    /// "the index", "HEAD", or the base branch.
    pub against: String,
    pub files: Vec<Changed>,
    /// Branch mode only: `HEAD` shares no history with `against`, so
    /// there's nothing to compare it with, and `files` is empty.
    pub unrelated: Option<Unrelated>,
}

/// What Branch mode says when `HEAD` shares no history with its base
/// branch, as when the base was re-created or the branch was made from an
/// orphan.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Unrelated {
    /// The branch checked out; none when `HEAD` is detached.
    pub branch: Option<String>,
    /// The repository is a shallow clone: the history they share may just
    /// not have been fetched.
    pub shallow: bool,
}

/// An entry of a folder in the tree: every tracked and untracked file, but
/// not deleted ones.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub name: String,
    pub dir: bool,
    pub change: Option<Change>,
    /// Changed files at or below it.
    pub changed: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Header,
    Hunk,
    Context,
    Added,
    Removed,
}

/// A line of a unified diff, with its numbers in the old and new file.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// A devcontainer, up, and how to work in it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Container {
    /// `docker` or `podman`.
    pub engine: String,
    pub id: String,
    /// Who sessions run as: the devcontainer's `remoteUser`.
    pub user: String,
    /// The folder inside, where the checkout or worktree is.
    pub folder: String,
    /// For the sessions inside: the user's git identity, the forwarded SSH
    /// agent's socket and the `gh` token. Secret: never stored.
    pub env: Vec<(String, String)>,
    /// What was asked for and couldn't be done, such as an SSH agent to
    /// forward when this host has none.
    pub notes: Vec<String>,
}

/// A folder that can be a workspace.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Absolute, with symlinks resolved.
    pub path: String,
    /// Inside a git repository, so runs can have worktrees.
    pub git: bool,
    /// In a repository's main checkout, not in a worktree added to it: the
    /// workspace has a lookout there.
    pub main: bool,
    /// Has a devcontainer: `.devcontainer/devcontainer.json` or
    /// `.devcontainer.json`.
    pub devcontainer: bool,
}

/// What an agent's tool gives back: text, or a PNG, in base64.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum ToolContent {
    Text(String),
    Png(String),
}

/// A pull request, as `gh pr view` tells it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    pub draft: bool,
    /// `APPROVED`, `CHANGES_REQUESTED` or `REVIEW_REQUIRED`; none when no
    /// review is asked for.
    pub review: Option<String>,
    /// Its checks: passed, failed, and still running or waiting.
    pub checks: (u32, u32, u32),
    /// Its checks that were cancelled, with no newer run in their place:
    /// in none of `checks`' counts. They didn't fail, but they didn't pass.
    pub cancelled: u32,
    /// The name of a failed check, the first by name.
    pub failed: Option<String>,
    /// The branch it merges into: in a stack, the one below.
    pub base: String,
    /// How it merges while GitHub's auto-merge is on for it, however it was
    /// turned on; none while it's off.
    pub auto_merge: Option<MergeMethod>,
}

/// A worktree of a repository, as `git worktree list` gives it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Worktree {
    pub path: String,
    /// None when detached.
    pub branch: Option<String>,
    /// The repository's own checkout, not a worktree added to it.
    pub main: bool,
}

/// A workspace's lookout: the run in its repository's main checkout, where
/// nothing is written while it's locked.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Lookout {
    /// The checkout's folder.
    pub folder: String,
    pub locked: bool,
}

/// Whether a branch is merged, and if not, what deleting it would lose.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct BranchMerge {
    pub merge: Merge,
    /// The commit it's at.
    pub tip: String,
}

/// Where a branch stands against the trunk.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Merge {
    /// Nothing was ever committed to it: it's still at the commit of the
    /// trunk it was made at, so deleting it loses nothing.
    NoCommits,
    /// Its commits landed, in what as said to the user: `main`,
    /// `origin/main`, or `pull request #12` for one merged on GitHub, as a
    /// squash merge is.
    Into(String),
    /// Not merged, with this many of its commits in no copy of the trunk.
    Ahead(usize),
}

impl Merge {
    /// Deleting the branch loses nothing: it's merged, or had nothing of its
    /// own to merge.
    pub fn safe(&self) -> bool {
        !matches!(self, Merge::Ahead(_))
    }
}

/// A file's text, as read.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FileText {
    pub text: String,
    /// [`digest`] of the file's bytes, which a save names as its base.
    pub digest: u64,
    /// The bytes were UTF-8, so the text is the file exactly and can be
    /// saved; otherwise it was read lossily, for viewing only.
    pub exact: bool,
}

/// A file's bytes, as read to show it as an image.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FileBytes {
    /// [`digest`] of the bytes.
    pub digest: u64,
    /// None when they have the digest the read named: unchanged.
    pub bytes: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum WriteRefused {
    /// The file isn't the one the save is based on any more.
    Changed,
    Failed(String),
}

/// A file's bytes, summed: FNV-1a, to tell whether they changed. App and
/// daemon are the same build, but it must not vary between processes.
pub fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ *b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What an agent is doing, as its hooks report it. Idle, before any report
/// and once a finished run has been looked at, is the app's to decide.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    Working,
    /// Waiting on the user: a permission prompt or a question.
    NeedsYou,
    /// Finished its turn.
    Done,
}

impl AgentState {
    /// The word `ridged hook` takes for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::NeedsYou => "needs-you",
            Self::Done => "done",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Working, Self::NeedsYou, Self::Done]
            .into_iter()
            .find(|s| s.word() == word)
    }

    /// Makes it a session's state, `agent`, as reported at `now`, and says
    /// whether the state changed. The time is when the session entered the
    /// state: a repeated report of the same state keeps it, as an agent
    /// reports working at every tool call.
    pub fn report(self, agent: &mut Option<(Self, Instant)>, now: Instant) -> bool {
        match agent {
            Some((state, _)) if *state == self => false,
            _ => {
                *agent = Some((self, now));
                true
            }
        }
    }
}

/// A folder's entries, folders first, each sorted by name.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Listing {
    /// Absolute, with symlinks resolved.
    pub path: String,
    pub entries: Vec<Entry>,
}

/// A running container, as `ps` lists it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RunningContainer {
    /// `docker` or `podman`.
    pub engine: String,
    pub name: String,
    pub image: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A folder, or a symlink to one.
    Dir,
    File,
    Symlink,
    Other,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct GitEntry {
    /// Git's two status letters, index then worktree, as in
    /// `git status --porcelain`; `??` for untracked.
    pub status: String,
    pub path: String,
}

/// What's changed in a checkout, its untracked files too.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Strays {
    /// Git's name for all its files as they are: the same only while nothing
    /// in them changes.
    pub tree: String,
    /// The files that changed, by their paths in the checkout.
    pub files: Vec<String>,
}

/// How a checkout's default branch stands beside the remote's.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct Current {
    /// The default branch, by its local name; none when that can't be told.
    pub trunk: Option<String>,
    /// The remote has it.
    pub remote: bool,
    /// How many commits were just pulled.
    pub came: u32,
    /// How many commits of the remote's it still doesn't have.
    pub behind: u32,
    /// How many of its commits the remote doesn't have.
    pub ahead: u32,
    /// Why the remote couldn't be fetched.
    pub unfetched: Option<String>,
    /// Why the commits couldn't be pulled, by a fast-forward.
    pub stuck: Option<String>,
    /// The titles of the commits just pulled, or else of those it doesn't
    /// have, newest first: [`TITLES_MOST`] at most.
    pub titles: Vec<String>,
}

/// The most titles [`Current`] has.
pub const TITLES_MOST: usize = 5;

/// The longest line [`plain_line`] keeps, in characters: what's past it
/// wouldn't show.
pub const LINE_MOST: usize = 200;

/// The first line of `text` with something in it, without markdown's marks,
/// for a list: what an agent said or was asked.
pub fn plain_line(text: &str) -> Option<String> {
    let bare = |line: &str| {
        let line = line.trim_start_matches(['#', '>', ' ', '\t']);
        line.replace("**", "").replace('`', "")
    };
    (text.lines().map(bare))
        .find(|line| line.chars().any(char::is_alphanumeric))
        .map(|line| {
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            match line.char_indices().nth(LINE_MOST) {
                Some((at, _)) => format!("{}…", &line[..at]),
                None => line,
            }
        })
}

/// A build's identity: FNV-1a over its executable's bytes. The app names the
/// copy it deploys by it, and each build of `ridged` runs a server of its own.
pub fn build_id(executable: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in executable {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// The largest frame either side accepts.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;

pub fn write_frame<T: Serialize>(writer: &mut impl Write, message: &T) -> io::Result<()> {
    let body = postcard::to_stdvec(message).map_err(io::Error::other)?;
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    writer.write_all(&frame)?;
    writer.flush()
}

/// The next message, or `None` at the end of the stream.
pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<Option<T>> {
    let mut length = [0u8; 4];
    match reader.read_exact(&mut length) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_FRAME {
        return Err(io::Error::other(format!("frame of {length} bytes")));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    postcard::from_bytes(&body)
        .map(Some)
        .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_repeated_state_keeps_when_it_was_entered() {
        let start = Instant::now();
        let later = start + Duration::from_secs(30);
        let mut agent = None;
        assert!(AgentState::Working.report(&mut agent, start));
        assert!(!AgentState::Working.report(&mut agent, later));
        assert_eq!(agent, Some((AgentState::Working, start)));
    }

    #[test]
    fn a_change_of_state_starts_its_time_again() {
        let start = Instant::now();
        let later = start + Duration::from_secs(30);
        let mut agent = None;
        AgentState::Working.report(&mut agent, start);
        assert!(AgentState::Done.report(&mut agent, later));
        assert_eq!(agent, Some((AgentState::Done, later)));
        let again = later + Duration::from_secs(30);
        assert!(AgentState::Working.report(&mut agent, again));
        assert_eq!(agent, Some((AgentState::Working, again)));
    }

    #[test]
    fn waxwing_messages_round_trip() {
        let mut bytes = Vec::new();
        let open = WaxwingOpen {
            session: "w#r".into(),
            conversation: "0b6f3f1e-58a4-4c55-9d2e-6c3b8f0e2a71".into(),
            dir: "/w".into(),
            owner: "me".into(),
            build: "0123456789abcdef".into(),
            key: waxwing_wire::Secret::new("not-a-real-key".into()),
            model: None,
            effort: Some(waxwing_wire::Effort::High),
            compact_at: Some(80_000),
            base_url: None,
            attach_only: false,
            restart: false,
        };
        write_frame(&mut bytes, &Request::WaxwingOpen(Box::new(open))).unwrap();
        let input = WaxwingInput::Approve {
            call: "t1".into(),
            allow: false,
            reason: Some("no".into()),
        };
        write_frame(
            &mut bytes,
            &Request::WaxwingInput {
                session: "w#r".into(),
                conversation: "0b6f3f1e-58a4-4c55-9d2e-6c3b8f0e2a71".into(),
                input: input.clone(),
            },
        )
        .unwrap();
        let mut reader = &bytes[..];
        let Some(Request::WaxwingOpen(open)) = read_frame::<Request>(&mut reader).unwrap() else {
            panic!()
        };
        assert_eq!(open.key.expose(), "not-a-real-key");
        assert_eq!(open.effort, Some(waxwing_wire::Effort::High));
        assert!(!format!("{open:?}").contains("not-a-real-key"));
        let Some(Request::WaxwingInput { input: read, .. }) =
            read_frame::<Request>(&mut reader).unwrap()
        else {
            panic!()
        };
        assert_eq!(read, input);
    }

    #[test]
    fn frames_round_trip() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Request::Ping { sent: 7 }).unwrap();
        write_frame(
            &mut bytes,
            &Request::PtyInput {
                session: "a".into(),
                bytes: vec![1, 2, 3],
            },
        )
        .unwrap();
        let mut reader = &bytes[..];
        assert!(matches!(
            read_frame::<Request>(&mut reader).unwrap(),
            Some(Request::Ping { sent: 7 })
        ));
        assert!(matches!(
            read_frame::<Request>(&mut reader).unwrap(),
            Some(Request::PtyInput { .. })
        ));
        assert!(read_frame::<Request>(&mut reader).unwrap().is_none());
    }
}
