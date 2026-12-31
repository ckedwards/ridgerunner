//! Workspaces and runs. A workspace is a host and a folder; a run is an agent
//! working there, with its terminals, in the workspace's checkout as it is or
//! in a worktree of its own.

use crate::changes::{ChangesView, Side};
use crate::file::{FileView, Spot};
use crate::host::{AgentMoved, Host};
use crate::link::{Hop, Target};
use crate::state::{SavedKind, SavedPage, SavedRun, SavedTab, from_epoch, to_epoch};
use crate::tabs::Tabs;
use crate::waxwing::WaxwingView;
use browser::PageView;
use gpui::{App, AppContext, Entity};
use proto::{AgentState, Container, PullRequest, ShellWorktrees};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Instant;
use term::{Colors, TerminalView};

/// The coding agent a run has. Each needs its own way to resume, so a run
/// keeps which it is, and switching ends its conversation: there's no
/// handing one over.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    #[default]
    Claude,
    Copilot,
    /// Ridgerunner's own, drawn by the app: `ridged` runs its sessions.
    Waxwing,
}

impl AgentKind {
    pub const ALL: [AgentKind; 3] = [AgentKind::Claude, AgentKind::Copilot, AgentKind::Waxwing];

    pub fn name(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude Code",
            AgentKind::Copilot => "GitHub Copilot",
            AgentKind::Waxwing => "Waxwing",
        }
    }

    /// The command that starts it: Waxwing's is the app's, beside `ridged`.
    pub fn command_name(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Copilot => "copilot",
            AgentKind::Waxwing => "waxwing",
        }
    }

    /// What it's called in the agent's bar.
    pub fn short(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude",
            AgentKind::Copilot => "Copilot",
            AgentKind::Waxwing => "Waxwing",
        }
    }

    /// The command the agent sidebar runs for this agent, in conversation
    /// `id`, beginning with `prompt` when it's new; none for Waxwing, which
    /// the app draws rather than a terminal.
    pub fn command(self, id: &str, prompt: Option<&str>) -> Option<String> {
        match self {
            AgentKind::Claude => Some(agent_command(id, prompt)),
            AgentKind::Copilot => Some(copilot_command(id, prompt)),
            AgentKind::Waxwing => None,
        }
    }

    /// The agent a separate agent of the run's is, as Fix CI's and Sync
    /// stack's run as a command: its own, but for Waxwing, which has no
    /// command for one yet, so Claude Code takes it.
    pub fn separate(self) -> AgentKind {
        match self {
            AgentKind::Waxwing => AgentKind::Claude,
            kind => kind,
        }
    }
}

/// The command the agent sidebar runs, in the user's login shell: Claude
/// Code, with hooks that report its state to `ridged`, which put
/// `RIDGED` and `RIDGE_SESSION` in the session's environment. The hooks
/// add to the user's own; outside a session they do nothing. Each `exec`s
/// `ridged hook`, so its parent is the agent that ran the hook: `ridged`
/// takes a report only from the session's own agent, not from one it
/// started, which has `RIDGE_SESSION` too.
///
/// The settings also give the agent the session's `RIDGE_SESSION` and
/// `RIDGED`, as `sh` finds them when it starts. Claude Code runs a session
/// it moves to the background in a daemon of its own, which has the
/// environment of whichever `claude` started it, perhaps another run's;
/// the settings go with the session, so its hooks and browser tools still
/// reach this run.
///
/// Starts the agent in conversation `id`: resumed if it has one under that
/// id, as after a restart, else new. Claude Code keeps each conversation in
/// its config folder as `projects/<folder>/<id>.jsonl`, written once the
/// first prompt is sent; `--resume` before then fails, and `--session-id`
/// after it. The choice is made by `sh`, whatever the user's shell.
///
/// A conversation Claude Code moved to the background goes on in another,
/// named by a `continued-in` record at the end of its transcript, and
/// `--resume` doesn't follow it: the command does, to the last of them. If
/// that one is still running in the background, it's stopped first, so it
/// goes on here, in the run's own process.
///
/// The agent itself starts with Claude Code's agent view off
/// ([`AGENT_VIEW_OFF`]), so it can't be moved there again.
///
/// A new conversation begins with `prompt` when there is one, as the agent's
/// `start_run` gives it: after `--`, so a prompt that starts with `-` isn't
/// read as an option. A resume carries on the conversation it began.
pub fn agent_command(id: &str, prompt: Option<&str>) -> String {
    // Each value made safe inside a JSON string: no control characters,
    // and a backslash or quote escaped.
    let env = r#"q() { printf '%s' "$1" | tr -d '\000-\037' | sed 's/[\\"]/\\&/g'; }; s=$(q "$RIDGE_SESSION"); r=$(q "$RIDGED")"#;
    let hooks = hooks();
    let rest = hooks.strip_prefix('{').expect("settings are an object");
    let settings = format!(
        r#"--mcp-config {} --settings "{{\"env\":{{\"RIDGE_SESSION\":\"$s\",\"RIDGED\":\"$r\"}},"{}"#,
        quote(MCP_CONFIG),
        quote(rest)
    );
    // The conversation it continued in, while there's one with a
    // transcript; no further than a few, should a chain ever loop.
    let follow = r#"d="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"; i=0; while [ $i -lt 16 ]; do for f in "$d"/projects/*/"$id".jsonl; do break; done; n=$(tail -c 65536 "$f" 2>/dev/null | grep -F '"type":"continued-in"' | tail -n 1 | sed -n 's/.*"continuedInSessionId":"\([0-9A-Za-z-]*\)".*/\1/p'); [ -n "$n" ] || break; for g in "$d"/projects/*/"$n".jsonl; do break; done; [ -e "$g" ] || break; id=$n; i=$((i + 1)); done"#;
    // Still running in the background, it's stopped, to resume here: with
    // the app's flags, Claude Code won't open it, as it can't carry them
    // there. `claude stop` takes its short id.
    let stop = r#"b=$(claude agents --json 2>/dev/null | tr -d ' \t\n' | grep -o '{[^}]*}' | grep -F '"kind":"background"' | grep -F "\"sessionId\":\"$id\"" | sed -n 's/.*"id":"\([0-9A-Za-z-]*\)".*/\1/p' | head -n 1); if [ -n "$b" ]; then claude stop "$b" >/dev/null 2>&1; fi"#;
    let first = prompt.map_or(String::new(), |p| format!(" -- {}", quote(p)));
    let script = format!(
        r#"{env}; id={id}; {follow}; if [ -e "$f" ]; then {stop}; {AGENT_VIEW_OFF}; exec claude --resume "$id" {settings}; else {AGENT_VIEW_OFF}; exec claude --session-id "$id" {settings}{first}; fi"#
    );
    format!("sh -c {}", quote(&script))
}

/// Turns Claude Code's agent view off for the agent the command starts: ←
/// in an empty prompt, and `/background`, would move the run's agent out of
/// its pane into a background session of Claude Code's own, a process the
/// run's session doesn't hold. Set in the agent's environment, where Claude
/// Code reads it whatever the user's settings say, and only there: the
/// user's own `claude` keeps the view, and so does the `claude agents`
/// before it, which finds a session moved there earlier.
const AGENT_VIEW_OFF: &str = "export CLAUDE_CODE_DISABLE_AGENT_VIEW=1";

/// The command the agent sidebar runs for GitHub Copilot's CLI, as
/// [`agent_command`] does for Claude Code.
///
/// Copilot takes no session id of the caller's choosing for a new session,
/// so `id` is only resumed once Copilot has it: a new run's is one it has
/// never seen, its `sessionStart` hook reports the one it chose, and the
/// app keeps that ([`crate::window`]'s `conversation_changed`). Copilot
/// keeps each session in `session-state/<id>/` of its config folder.
///
/// Copilot reads hooks only from files, so the command writes the app's to
/// `hooks/ridgerunner.json` there before it starts; outside a session they
/// do nothing, as Claude Code's do. The browser tools come from
/// `--additional-mcp-config`, for this session only.
pub fn copilot_command(id: &str, prompt: Option<&str>) -> String {
    let mcp = format!("--additional-mcp-config {}", quote(COPILOT_MCP_CONFIG));
    let first = prompt.map_or(String::new(), |p| format!(" --interactive={}", quote(p)));
    let hooks = quote(&copilot_hooks());
    let script = format!(
        r#"h="${{COPILOT_HOME:-$HOME/.copilot}}"; mkdir -p "$h/hooks" && printf '%s\n' {hooks} > "$h/hooks/ridgerunner.json"; if [ -d "$h/session-state/{id}" ]; then exec copilot --resume={id} {mcp}; else exec copilot {mcp}{first}; fi"#
    );
    format!("sh -c {}", quote(&script))
}

/// Copilot's form of [`MCP_CONFIG`].
const COPILOT_MCP_CONFIG: &str = r#"{"mcpServers":{"ridgerunner":{"type":"local","command":"sh","args":["-c","exec \"${RIDGED:-ridged}\" mcp"],"tools":["*"]}}}"#;

/// Copilot's hooks file, which reports its state to `ridged` as Claude
/// Code's hooks do. It's global, so every Copilot runs it: `ridged` takes
/// only the reports of the session's own Copilot, by the `exec`, as in
/// [`hooks`]. `start` names the session Copilot chose; `notify` is
/// a permission prompt or a question, or nothing to the app. Copilot has no
/// hook for changing folder, so a run doesn't follow it into a worktree.
/// Nor has it one for a turn the user stops, with Esc at a permission
/// prompt or Ctrl+C while it works: it runs no hook then, `agentStop`
/// included, so `ridged` reads that from Copilot's record of the session
/// (`daemon/src/record.rs`).
fn copilot_hooks() -> String {
    let hook = |word: &str| {
        format!(
            r#"[{{"type":"command","bash":"exec \"${{RIDGED:-true}}\" hook {word}","timeoutSec":5}}]"#
        )
    };
    let events = [
        ("sessionStart", hook("start")),
        ("userPromptSubmitted", hook("working")),
        ("preToolUse", hook("tool")),
        ("postToolUse", hook("working")),
        ("postToolUseFailure", hook("working")),
        ("notification", hook("notify")),
        ("agentStop", hook("done")),
    ];
    let hooks: Vec<String> = events
        .iter()
        .map(|(event, entry)| format!(r#""{event}":{entry}"#))
        .collect();
    format!(r#"{{"version":1,"hooks":{{{}}}}}"#, hooks.join(","))
}

/// The agent's browser tools: `ridged mcp`, in its session, which relays
/// each call to the app (`daemon/src/mcp.rs`).
const MCP_CONFIG: &str = r#"{"mcpServers":{"ridgerunner":{"type":"stdio","command":"sh","args":["-c","exec \"${RIDGED:-ridged}\" mcp"]}}}"#;

/// One word for any shell: single quotes, a quote inside as `'\''`.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A new conversation's id.
pub fn new_conversation() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The settings that add the app's hooks, as JSON.
///
/// A question or a permission prompt has three ways out, and each has to
/// report, or the run stays on "needs you". Answered or allowed, the tool
/// runs and `PostToolUse` follows. Declined so the turn ends, as with Esc
/// or "No", Claude Code sends only `Interrupt`. Declined so the agent
/// carries on, as with a question's "Chat about this" or a prompt's "No,
/// and tell Claude what to do differently", it sends none of
/// `PostToolUse`, `PostToolUseFailure`, `PermissionDenied` and
/// `Interrupt`: only `PostToolBatch`, once every tool of the batch has its
/// result and before the model is asked again.
fn hooks() -> String {
    let hook = |word: &str| {
        format!(
            r#"[{{"hooks":[{{"type":"command","command":"exec \"${{RIDGED:-true}}\" hook {word}","timeout":5}}]}}]"#
        )
    };
    let waiting = r#"[{"matcher":"permission_prompt|agent_needs_input|elicitation_dialog","hooks":[{"type":"command","command":"exec \"${RIDGED:-true}\" hook needs-you","timeout":5}]}]"#.to_string();
    let events = [
        ("UserPromptSubmit", hook("working")),
        ("PreToolUse", hook("tool")),
        ("PostToolUse", hook("working")),
        ("PostToolUseFailure", hook("working")),
        ("PostToolBatch", hook("working")),
        ("PermissionRequest", hook("needs-you")),
        ("Notification", waiting),
        ("Stop", hook("done")),
        ("StopFailure", hook("done")),
        ("Interrupt", hook("done")),
        // The main conversation's folder, never a subagent's: the run
        // follows its agent into another worktree.
        ("CwdChanged", hook("cwd")),
    ];
    let hooks: Vec<String> = events
        .iter()
        .map(|(event, entry)| format!(r#""{event}":{entry}"#))
        .collect();
    format!(r#"{{"hooks":{{{}}}}}"#, hooks.join(","))
}

/// How a new run starts: from the new-run dialog, shown, its agent with no
/// prompt; or from the agent's `start_run`, left unshown, its agent given a
/// first prompt.
#[derive(Clone, Default)]
pub struct Start {
    pub prompt: Option<String>,
    /// The branch it starts on, when known before its folder's is: a new
    /// branch's name, which names the run.
    pub branch: Option<String>,
    /// Which agent the run has.
    pub agent: AgentKind,
    /// The run shown before stays shown.
    pub quiet: bool,
}

/// The runs a tab in the title bar speaks for, as its badges show them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attention {
    /// How many need you.
    pub need: usize,
    /// Whether one finished since you last looked.
    pub done: bool,
    /// Whether one is working.
    pub working: bool,
}

impl Attention {
    /// Both together, as the overview's tab shows every workspace.
    pub fn and(self, other: Attention) -> Attention {
        Attention {
            need: self.need + other.need,
            done: self.done || other.done,
            working: self.working || other.working,
        }
    }
}

/// How work goes in a workspace. It's the one place that says what its
/// checkout is for: the hooks, the editor and the strip ask
/// [`Workspace::has_lookout`] and the like, never this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    /// Each line of work in a worktree of its own, and the repository's main
    /// checkout for the lookout, which starts them.
    Worktrees,
    /// In the folder itself, as it can't have worktrees or is one: a folder
    /// that isn't a repository, a container opened as it is, or a worktree
    /// opened as a workspace.
    Folder,
}

/// What the lookout is called.
pub const LOOKOUT: &str = "Lookout";

pub struct Workspace {
    /// Unique while the app runs: answers that arrive later find their
    /// workspace by it, as others may have closed meanwhile.
    pub id: u64,
    pub name: String,
    /// Where the folder is.
    pub host: Entity<Host>,
    pub path: String,
    /// Opened in its devcontainer: each worktree gets a container of its own.
    pub devcontainer: bool,
    /// How work goes in it: none until its host has said what the folder is.
    pub flow: Option<Flow>,
    /// The user unlocked its lookout, so its checkout is written in as any
    /// run's is, until they lock it again.
    pub unlocked: bool,
    pub runs: Vec<Run>,
    pub active_run: usize,
    /// Every run's id, open or waiting on its container, in the order the
    /// run strip shows them, as dragged there: kept in the state file.
    pub order: Vec<u32>,
    /// Saved runs waiting on their containers to come up again.
    pub pending: Vec<Pending>,
    /// The run to show once restored, by id.
    pub want_run: Option<u32>,
    /// Each run's pull request by its folder, with when it was asked for
    /// and the branch it was asked for.
    pub pull_requests: std::collections::HashMap<String, AskedPullRequest>,
}

/// A saved run in a container, waiting on it to come up.
pub struct Pending {
    pub id: u32,
    pub path: String,
    pub credentials: Credentials,
    /// It didn't come up: why.
    pub error: Option<String>,
    /// What was saved of it, to restore it with once up.
    pub saved: SavedRun,
}

/// Where a run's terminals live: the workspace's host and the run's folder,
/// or the run's container and the folder inside it.
#[derive(Clone)]
pub struct Place {
    pub host: Entity<Host>,
    pub cwd: String,
    /// For each session there: the git identity and SSH agent a container
    /// needs.
    pub env: Vec<(String, String)>,
    /// The container, when in one, and what it was given of the host's.
    pub container: Option<(Container, Credentials)>,
}

/// What of the host's a run's new container is given, from the new-run
/// dialog's second page.
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct Credentials {
    /// The host's SSH agent, forwarded, so git pushes with the user's keys.
    pub ssh_agent: bool,
    /// The host's `gh` sign-in, for `gh` and git over HTTPS.
    pub gh: bool,
    /// The Claude Code sign-in shared by the host's containers, rather than
    /// one of its own.
    #[serde(default)]
    pub claude: bool,
}

impl Default for Credentials {
    /// As the design's settings start: the sign-in shared, the SSH agent on,
    /// `gh` off.
    fn default() -> Self {
        Self {
            ssh_agent: true,
            gh: false,
            claude: true,
        }
    }
}

/// The target that reaches a container on the host at `host`: through it,
/// as the devcontainer's user.
pub fn container_target(host: &Target, container: &Container) -> Target {
    let mut target = host.clone();
    target.hops.push(Hop::Container {
        engine: container.engine.clone(),
        name: container.id.clone(),
        user: Some(container.user.clone()),
    });
    target
}

pub struct Run {
    /// Unique within the workspace, and part of its sessions' names.
    pub id: u32,
    /// What the run strip and the overview call it.
    pub name: RunName,
    /// Where it works on the workspace's host: the workspace's folder, or
    /// its worktree.
    pub path: String,
    pub place: Place,
    pub agent: Agent,
    /// Which agent it is.
    pub kind: AgentKind,
    /// The agent's conversation, to resume it by.
    pub conversation: String,
    /// Its files, and what it changed.
    pub changes: Entity<ChangesView>,
    /// Which of its views is shown, chosen in its bar.
    pub view: View,
    /// The tabs on its bench, and the one shown there.
    pub tabs: Tabs,
    /// The pull request view's page, once shown.
    pub pull: Option<PullPage>,
    pub active_tab: usize,
    next_shell: u32,
    /// When the run was last on screen, for "done until you look".
    pub seen: Option<Instant>,
    /// Set to close itself once its pull requests are merged: its worktree
    /// removed and its branches deleted, if all of it is safe to.
    pub close_when_merged: bool,
    /// Why it didn't close when its pull requests merged, until it's next
    /// shown.
    pub stopped: Option<String>,
    /// When its pull requests were last asked about, while it's set to
    /// close when merged.
    pub merge_asked: Option<Instant>,
    /// The agent's sidebar's tab shown.
    pub pane: crate::commands::Pane,
    pub commands: crate::commands::Panel,
}

/// The pull request view's page: GitHub's, in the user's profile.
pub struct PullPage {
    /// Its number, from the same count as the tabs', for the agent it's
    /// handed to to name it by.
    pub number: u32,
    /// The page of the run's pull request it was last sent to.
    pub of: String,
    /// How many times the app sent it somewhere.
    pub sent: u32,
    /// The page, as a tab's.
    pub tab: Tab,
}

impl PullPage {
    /// Goes to `to`, or will when it loads: for the user, unless the caller
    /// says the agent asked.
    pub fn go(&mut self, to: &str, cx: &App) {
        self.sent += 1;
        if let Tab::Page { by_agent, .. } = &mut self.tab {
            *by_agent = false;
        }
        self.tab.go(to, cx);
    }
}

/// One of a run's views, switched by its bar and kept with it across a
/// restart.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    /// The lookout's: the workspace's runs, and a field that starts one.
    Runs,
    /// Its tabs.
    Bench,
    /// Every file, and those open.
    Files,
    /// What it changed.
    #[default]
    Changes,
    /// GitHub's page for its branch's pull request.
    PullRequest,
}

impl View {
    /// A run's, in the bar's order; the lookout's are its own
    /// ([`Workspace::views`]).
    pub const ALL: [View; 4] = [View::Bench, View::Files, View::Changes, View::PullRequest];

    pub fn name(self) -> &'static str {
        match self {
            View::Runs => "Runs",
            View::Bench => "Bench",
            View::Files => "Files",
            View::Changes => "Changes",
            View::PullRequest => "Pull request",
        }
    }

    /// The side of the run's files it shows, if it shows them.
    pub fn side(self) -> Option<Side> {
        match self {
            View::Runs | View::Bench | View::PullRequest => None,
            View::Files => Some(Side::Files),
            View::Changes => Some(Side::Changes),
        }
    }
}

/// A run's name: the branch it started on, kept as its branch changes,
/// unless the user renamed it. Kept in the state file with the run.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct RunName {
    /// The branch it started on, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The name the user gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed: Option<String>,
}

impl RunName {
    /// Takes `branch` as the name the run started with, unless it has one:
    /// a run is named once. Whether it took it.
    pub fn learn(&mut self, branch: Option<&str>) -> bool {
        match (&self.name, branch) {
            (None, Some(branch)) => {
                self.name = Some(branch.to_string());
                true
            }
            _ => false,
        }
    }

    /// Names it as the user typed; an empty name goes back to the name it
    /// started with. A name left as that one isn't given, so it reads as
    /// never renamed.
    pub fn rename(&mut self, new: &str) {
        let new = new.trim();
        self.renamed =
            (!new.is_empty() && Some(new) != self.name.as_deref()).then(|| new.to_string());
    }

    /// The name shown: the user's, else the one it started with.
    pub fn shown(&self) -> Option<&str> {
        self.renamed.as_deref().or(self.name.as_deref())
    }

    /// Whether `wanted` names it, by either name.
    pub fn is(&self, wanted: &str) -> bool {
        self.shown() == Some(wanted) || self.name.as_deref() == Some(wanted)
    }
}

/// A file tab's file on the host, for a run in `worktree`.
pub fn file_path(worktree: &str, path: &str) -> String {
    match path.starts_with('/') {
        true => path.to_string(),
        false => format!("{worktree}/{path}"),
    }
}

/// A scratchpad's title, by its number: Untitled, then Untitled 2.
pub fn untitled(n: u32) -> String {
    match n {
        0 | 1 => "Untitled".into(),
        n => format!("Untitled {n}"),
    }
}

/// The lowest number, from 1, that none of the scratchpads `taken` has.
fn next_untitled(taken: &[u32]) -> u32 {
    (1..).find(|n| !taken.contains(n)).unwrap_or(1)
}

/// The shell a session name is of, `<workspace>#<run>/shell<n>`: the run it
/// was opened in, which stays in its name when its tab moves to another run,
/// and its number there.
fn shell_id(session: &str) -> Option<(u32, u32)> {
    let (run, n) = session.rsplit_once("/shell")?;
    let (_, run) = run.rsplit_once('#')?;
    Some((run.parse().ok()?, n.parse().ok()?))
}

/// The number for the next shell opened in the run `run`, at least `next`:
/// above any of its shells', `shells` being every shell's run and number, as
/// one moved to another run keeps its session, and so its name.
fn next_shell(run: u32, next: u32, shells: impl Iterator<Item = (u32, u32)>) -> u32 {
    shells
        .filter(|(r, _)| *r == run)
        .map(|(_, n)| n + 1)
        .fold(next, u32::max)
}

/// The number a scratchpad `n` has in a run whose scratchpads are `taken`:
/// its own if it's free there, so its title stays, or the lowest free.
fn moved_untitled(n: u32, taken: &[u32]) -> u32 {
    match taken.contains(&n) {
        true => next_untitled(taken),
        false => n,
    }
}

/// The worktree a file tab's file is in, for a run in `worktree`.
fn file_root(worktree: &str, path: &str) -> Option<String> {
    (!path.starts_with('/')).then(|| worktree.to_string())
}

/// A run's state, as its dot shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunState {
    NeedsYou,
    /// Finished, and not looked at since.
    Done,
    Working,
    Idle,
}

impl RunState {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Done => "Done",
            Self::Working => "Working",
            Self::Idle => "Idle",
        }
    }
}

/// A terminal: a session in `ridged` and its view.
/// A run's agent: its session in `ridged`, and what draws it.
pub struct Agent {
    pub session: String,
    pub view: AgentView,
}

/// What draws a run's agent: its terminal, or Waxwing's own view.
#[derive(Clone)]
pub enum AgentView {
    Terminal(Entity<TerminalView>),
    Waxwing(Entity<WaxwingView>),
}

impl AgentView {
    pub fn focus(&self, cx: &App) -> gpui::FocusHandle {
        match self {
            AgentView::Terminal(v) => v.read(cx).focus.clone(),
            AgentView::Waxwing(v) => v.read(cx).focus.clone(),
        }
    }

    /// Gives the agent a message of the app's, such as Fix CI's: typed into
    /// its terminal, or sent to Waxwing, which keeps it until its turn ends.
    pub fn send_message(&self, text: &str, cx: &mut App) {
        match self {
            AgentView::Terminal(v) => v.update(cx, |v, cx| v.send_message(text, cx)),
            AgentView::Waxwing(v) => v.update(cx, |v, cx| v.tell(text, cx)),
        }
    }

    pub fn terminal(&self) -> Option<&Entity<TerminalView>> {
        match self {
            AgentView::Terminal(v) => Some(v),
            AgentView::Waxwing(_) => None,
        }
    }

    pub fn waxwing(&self) -> Option<&Entity<WaxwingView>> {
        match self {
            AgentView::Waxwing(v) => Some(v),
            AgentView::Terminal(_) => None,
        }
    }

    pub fn element(&self) -> gpui::AnyElement {
        use gpui::IntoElement;
        match self {
            AgentView::Terminal(v) => v.clone().into_any_element(),
            AgentView::Waxwing(v) => v.clone().into_any_element(),
        }
    }
}

#[derive(Clone)]
pub struct Terminal {
    pub title: String,
    pub session: String,
    pub view: Entity<TerminalView>,
    /// The name given it, over its title.
    pub name: Option<String>,
    /// For a shell: the worktree it last followed its run to, by its top.
    pub followed: Option<String>,
    /// For a shell: the run's path its left-behind bar was hidden for.
    pub hidden_for: Option<String>,
    /// For a shell: left behind when its run moved, as last asked.
    pub behind: Option<Behind>,
}

/// A shell left behind in its worktree when its run moved to another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Behind {
    /// The top of the worktree the shell is still in.
    pub home: String,
    /// The top of the run's worktree.
    pub run: String,
    /// The run's path when asked: the bar is for that move only.
    pub path: String,
    /// The shell's folder has been removed, as with its worktree.
    pub removed: bool,
}

/// Whether a shell was left behind: it's at its prompt in the worktree it
/// belongs to, the one it started in or last followed the run to, or in a
/// folder of it removed since, and the run, in `path`, is in another. Not
/// once its bar's hidden for `path`, nor when the user took it somewhere
/// else.
fn left_behind(
    worktrees: &ShellWorktrees,
    followed: Option<&str>,
    hidden_for: Option<&str>,
    path: &str,
) -> Option<Behind> {
    let home = followed.or(worktrees.started.as_deref())?;
    let now = worktrees.now.as_str();
    let there = match worktrees.removed {
        // Git can't say which worktree a removed folder was in, so by its
        // path.
        true => now == home || now.starts_with(&format!("{home}/")),
        false => now == home,
    };
    (there && home != worktrees.run && hidden_for != Some(path)).then(|| Behind {
        home: home.into(),
        run: worktrees.run.clone(),
        path: path.into(),
        removed: worktrees.removed,
    })
}

/// Whether a run follows its agent into the worktree at `worktree`: back
/// to where the run began, at `began`, or into one of the workspace's own
/// places, its checkout at `workspace` and the worktrees in
/// `<workspace>.worktrees/` beside it, where the app makes them, when that
/// has one of the run's own branches checked out, `onto_own`
/// ([`own_branch`]). A worktree of the repository anywhere else, as a
/// scratch one in `/tmp`, doesn't move it, nor does one on any other
/// branch, which is another line of work, whatever the agent went there for.
fn follows_into(workspace: &str, began: &str, worktree: &str, onto_own: bool) -> bool {
    let beside = (worktree.strip_prefix(workspace))
        .and_then(|rest| rest.strip_prefix(".worktrees/"))
        .is_some_and(|name| !name.is_empty());
    worktree == began || ((worktree == workspace || beside) && onto_own)
}

/// Whether `branch`, checked out where the agent went, is one of the run's
/// own: one of `ours` ([`own_branches`]), or `related`, on one line of
/// history with the branch the agent started on, as `ridged` finds a
/// stack's branches to be, though made with plain git or not known yet.
/// None, for a detached HEAD, isn't.
fn own_branch(branch: Option<&str>, related: bool, ours: &[&str]) -> bool {
    branch.is_some_and(|b| related || ours.contains(&b))
}

/// The run's own branches, which it follows its agent onto: the one checked
/// out in its worktree, and the others in its stack, here or on GitHub.
/// Only its branch until the stack is known, as just after the app starts,
/// and none before that.
fn own_branches<'a>(branch: Option<&'a str>, stack: Option<&'a [String]>) -> Vec<&'a str> {
    let stack = stack.into_iter().flatten().map(String::as_str);
    branch.into_iter().chain(stack).collect()
}

/// Where a run in `path`, begun in `began`, goes when the folder at
/// `removed` is gone: back where it began, when it had moved there. One
/// that began there stays as it is.
fn way_back<'a>(path: &str, began: &'a str, removed: &str) -> Option<&'a str> {
    (path == removed && began != removed).then_some(began)
}

/// One of the tabs on a run's bench.
#[derive(Clone)]
pub enum Tab {
    Terminal(Terminal),
    /// A file of the run's worktree, by its path in it, or a file outside
    /// it, by its full path, with its view once shown.
    File {
        path: String,
        view: Option<Entity<FileView>>,
        name: Option<String>,
    },
    /// A scratchpad: text in no file until it's saved as one, which makes
    /// it a file tab. Numbered in its run, for its title and the key its
    /// text is kept by across a quit; with its view once shown.
    Scratch {
        n: u32,
        view: Option<Entity<FileView>>,
        name: Option<String>,
    },
    /// A browser page, with its view once shown: a restored page loads when
    /// first shown, and stays loaded, told it's hidden, while another tab is.
    /// Without a view, `kept` is how it's to be when it loads. `popup` if a
    /// page opened it as a pop-up, until it's dropped or the app restarts.
    /// `agents` for one in an agent's profile, rather than the user's.
    /// `by_agent` for one of the user's that the agent opened, to show them,
    /// or that led from one: with their sign-ins, but not an address they
    /// chose, so the agent can't read it until they hand it over
    /// (`withheld`).
    Page {
        url: String,
        agents: Option<AgentsPage>,
        by_agent: bool,
        popup: bool,
        kept: Kept,
        view: Option<Entity<PageView>>,
        name: Option<String>,
    },
}

/// What a page in an agent's own profile has besides: one its agent opened
/// to work in, or that led from one.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentsPage {
    /// The session of the agent whose profile it is.
    pub session: String,
    /// Whether the user has muted or unmuted it: it starts muted.
    pub mute_set: bool,
}

/// How a page tab not loaded is to be when it loads: as the user left it.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    /// The last title of the page at its address, for its tab until it
    /// gives one again; empty if it isn't known.
    pub title: String,
    pub zoom: f64,
    pub scrolled: Option<(f64, f64)>,
    pub forced: Option<(u32, u32)>,
    pub agent: bool,
    pub muted: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            title: String::new(),
            zoom: 1.,
            scrolled: None,
            forced: None,
            agent: false,
            muted: false,
        }
    }
}

impl Kept {
    fn of(view: &PageView) -> Self {
        Self {
            title: view.title().to_string(),
            zoom: view.zoom(),
            scrolled: Some(view.scrolled()).filter(|s| *s != (0., 0.) && view.source().is_none()),
            forced: view.forced_size(),
            agent: view.agent_may_use(),
            muted: view.muted(),
        }
    }

    fn saved(self, url: String) -> SavedPage {
        SavedPage {
            url,
            title: self.title,
            zoom: self.zoom,
            scroll: self.scrolled.map(|(x, y)| [x, y]),
            size: self.forced.map(|(w, h)| [w, h]),
            agent: self.agent,
            muted: self.muted,
            mute_set: false,
            by_agent: false,
        }
    }
}

impl Tab {
    /// A page at `url`, to load when shown: the user's, or an agent's.
    pub fn page(url: String, agents: Option<AgentsPage>) -> Self {
        Tab::Page {
            url,
            // Opened out of sight more often than not, and by no one who'd
            // hear it: its tab shows a speaker when it makes sound.
            kept: Kept {
                agent: agents.is_some(),
                muted: agents.is_some(),
                ..Kept::default()
            },
            agents,
            by_agent: false,
            popup: false,
            view: None,
            name: None,
        }
    }

    /// A page as it was kept, to load when shown or, if the agent may use
    /// it, at the agent's next call.
    fn saved_page(page: SavedPage, agents: Option<AgentsPage>) -> Self {
        Tab::Page {
            kept: Kept {
                title: page.title,
                zoom: page.zoom,
                scrolled: page.scroll.map(|[x, y]| (x, y)),
                forced: page.size.map(|[w, h]| (w, h)),
                agent: page.agent,
                muted: page.muted,
            },
            url: page.url,
            agents,
            by_agent: page.by_agent,
            popup: false,
            view: None,
            name: None,
        }
    }

    /// Makes a page's view, in `engine`, if it has none: as it was left.
    pub fn load(
        &mut self,
        engine: &Entity<browser::Engine>,
        window: &mut gpui::Window,
        cx: &mut App,
    ) -> Option<Entity<PageView>> {
        let Tab::Page {
            url, kept, view, ..
        } = self
        else {
            return None;
        };
        let made = view.get_or_insert_with(|| {
            let (url, kept) = (url.clone(), kept.clone());
            cx.new(|cx| {
                let mut page = PageView::new(engine, url, window, cx);
                page.restore(
                    &kept.title,
                    kept.zoom,
                    kept.scrolled,
                    kept.forced,
                    kept.agent,
                    kept.muted,
                    cx,
                );
                page
            })
        });
        Some(made.clone())
    }

    /// Sends a page to `to`, or has it load there.
    fn go(&mut self, to: &str, cx: &App) {
        match self {
            Tab::Page { view: Some(v), .. } => v.read(cx).load(to),
            Tab::Page { url, kept, .. } if url != to => {
                *url = to.to_string();
                kept.title.clear();
            }
            _ => {}
        }
    }

    /// Drops a page's view, keeping where it was and how the user left it,
    /// for `load` to make again.
    pub fn unload(&mut self, cx: &App) {
        if let Tab::Page {
            url,
            popup,
            kept,
            view,
            ..
        } = self
            && let Some(v) = view.take()
        {
            *url = v.read(cx).page_url().to_string();
            *kept = Kept::of(v.read(cx));
            *popup = false;
        }
    }

    /// The agent whose profile the page is in, if it's in one's.
    pub fn agents(&self) -> Option<&AgentsPage> {
        match self {
            Tab::Page { agents, .. } => agents.as_ref(),
            _ => None,
        }
    }

    /// Whether the agent may use the page, loaded or not.
    pub fn agent_may_use(&self, cx: &App) -> bool {
        match self {
            Tab::Page { view: Some(v), .. } => v.read(cx).agent_may_use(),
            Tab::Page { kept, .. } => kept.agent,
            _ => false,
        }
    }

    /// Whether it's a web page of the user's that the agent opened, and
    /// they haven't handed over: the agent isn't to read it. One of a file
    /// has no sign-ins.
    pub fn withheld(&self, cx: &App) -> bool {
        self.web_by_agent(cx) && !self.agent_may_use(cx)
    }

    /// Whether it's a web page of the user's that the agent opened, handed
    /// over or not.
    pub fn web_by_agent(&self, cx: &App) -> bool {
        matches!(self, Tab::Page { by_agent: true, .. })
            && !(self.page_url(cx)).is_some_and(|url| url.starts_with("file:"))
    }

    /// What's kept of it across a restart, besides its name, for a tab of
    /// the run `run`.
    fn saved(&self, run: u32, cx: &App) -> SavedKind {
        match self {
            Tab::Terminal(t) => match shell_id(&t.session) {
                Some((from, n)) if from != run => SavedKind::MovedShell { run: from, n },
                id => SavedKind::Shell(id.map_or(1, |(_, n)| n)),
            },
            Tab::File { path, .. } => SavedKind::File(path.clone()),
            Tab::Scratch { n, .. } => SavedKind::Scratch(*n),
            Tab::Page {
                url,
                kept,
                agents,
                by_agent,
                view,
                ..
            } => {
                let page = match view {
                    Some(v) => Kept::of(v.read(cx)).saved(v.read(cx).page_url().into()),
                    None => kept.clone().saved(url.clone()),
                };
                match agents {
                    Some(AgentsPage { mute_set, .. }) => SavedKind::Agent(SavedPage {
                        mute_set: *mute_set,
                        ..page
                    }),
                    None => SavedKind::Page(SavedPage {
                        by_agent: *by_agent,
                        ..page
                    }),
                }
            }
        }
    }

    /// A file with edits not saved, or a scratchpad with text.
    pub fn dirty(&self, cx: &App) -> bool {
        matches!(
            self,
            Tab::File { view: Some(v), .. } | Tab::Scratch { view: Some(v), .. }
                if v.read(cx).dirty()
        )
    }

    /// Its view, if it has one.
    pub fn view_id(&self) -> Option<gpui::EntityId> {
        match self {
            Tab::Terminal(t) => Some(t.view.entity_id()),
            Tab::File { view, .. } | Tab::Scratch { view, .. } => {
                view.as_ref().map(Entity::entity_id)
            }
            Tab::Page { view, .. } => view.as_ref().map(Entity::entity_id),
        }
    }

    /// A page's address now; none for a tab that isn't a page.
    pub fn url<'a>(&'a self, cx: &'a App) -> Option<&'a str> {
        match self {
            Tab::Page { view: Some(v), .. } => Some(v.read(cx).url()),
            Tab::Page { url, .. } => Some(url),
            Tab::Terminal(_) | Tab::File { .. } | Tab::Scratch { .. } => None,
        }
    }

    /// A page's address, as [`Tab::url`] has it, but of a source shown, its
    /// page's: a source's own can't be loaded in another tab.
    pub fn page_url<'a>(&'a self, cx: &'a App) -> Option<&'a str> {
        match self {
            Tab::Page { view: Some(v), .. } => Some(v.read(cx).page_url()),
            _ => self.url(cx),
        }
    }

    /// A scratchpad saved as the file at `path`, a path in the run's
    /// worktree or a full one: it's that file's tab now, with the same view
    /// and the name it was given.
    pub fn became_file(&mut self, path: String) {
        if let Tab::Scratch { view, name, .. } = self {
            *self = Tab::File {
                path,
                view: view.take(),
                name: name.take(),
            };
        }
    }

    /// The name given it, if any: it shows in place of the title.
    pub fn name(&self) -> Option<&str> {
        match self {
            Tab::Terminal(Terminal { name, .. })
            | Tab::File { name, .. }
            | Tab::Scratch { name, .. }
            | Tab::Page { name, .. } => name.as_deref(),
        }
    }

    /// A page's sound, for its tab: whether it's muted, and whether it's
    /// playing sound, muted or not. None for a tab that isn't a page. A
    /// page not loaded yet plays nothing, and is muted as it was left.
    pub fn sound(&self, cx: &App) -> Option<(bool, bool)> {
        match self {
            Tab::Page { view: Some(v), .. } => {
                let page = v.read(cx);
                Some((page.muted(), page.audible()))
            }
            Tab::Page { kept, .. } => Some((kept.muted, false)),
            Tab::Terminal(_) | Tab::File { .. } | Tab::Scratch { .. } => None,
        }
    }

    /// A page's sound, as [`Tab::sound`] has it, when its tab shows a
    /// speaker for it.
    pub fn speaker(&self, cx: &App) -> Option<(bool, bool)> {
        let (muted, audible) = self.sound(cx)?;
        self.shows_speaker(muted, audible)
            .then_some((muted, audible))
    }

    /// Whether its tab shows a speaker: while the page plays sound, and
    /// while it's muted, so it can be unmuted. The agent's page starts
    /// muted, so quiet, it shows none until the user has changed its mute.
    fn shows_speaker(&self, muted: bool, audible: bool) -> bool {
        let as_it_started = self.agents().is_some_and(|a| !a.mute_set);
        audible || (muted && !as_it_started)
    }

    /// Mutes or unmutes a page's sound, as the user asks; a page not loaded
    /// yet loads so.
    pub fn set_muted(&mut self, muted: bool, cx: &mut App) {
        if let Tab::Page {
            agents: Some(agents),
            ..
        } = self
        {
            agents.mute_set = true;
        }
        match self {
            Tab::Page { view: Some(v), .. } => v.update(cx, |p, cx| p.set_muted(muted, cx)),
            Tab::Page { kept, .. } => kept.muted = muted,
            Tab::Terminal(_) | Tab::File { .. } | Tab::Scratch { .. } => {}
        }
    }

    /// Names it; an empty name goes back to the title.
    pub fn rename(&mut self, new: &str) {
        let new = new.trim();
        let new = (!new.is_empty()).then(|| new.to_string());
        match self {
            Tab::Terminal(Terminal { name, .. })
            | Tab::File { name, .. }
            | Tab::Scratch { name, .. }
            | Tab::Page { name, .. } => *name = new,
        }
    }

    pub fn title(&self, cx: &App) -> String {
        if let Some(name) = self.name() {
            return name.to_string();
        }
        match self {
            Tab::Terminal(t) => t.title.clone(),
            Tab::File { path, .. } => path.rsplit('/').next().unwrap_or(path).to_string(),
            Tab::Scratch { n, .. } => untitled(*n),
            Tab::Page { view: Some(v), .. } if !v.read(cx).title().is_empty() => {
                page_title(v.read(cx))
            }
            Tab::Page {
                view: None, kept, ..
            } if !kept.title.is_empty() => kept.title.clone(),
            // Where it is now, not where its view began.
            Tab::Page { .. } => {
                let url = self.url(cx).unwrap_or_default();
                let short = url.split("://").nth(1).unwrap_or(url);
                short.trim_end_matches('/').to_string()
            }
        }
    }
}

/// A page's title, saying so when it's the page's source that's shown.
fn page_title(view: &PageView) -> String {
    match view.source() {
        Some(_) => format!("source · {}", view.title()),
        None => view.title().to_string(),
    }
}

/// A folder's pull request as last asked for.
pub struct AskedPullRequest {
    pub at: Instant,
    /// The branch checked out when it was asked for.
    pub branch: Option<String>,
    pub pull_request: Option<PullRequest>,
    /// Asked for and not yet answered.
    pub waiting: bool,
}

/// Whether to ask for a folder's pull request, on `branch`, at `now`: when
/// it was never asked for, or on another branch; else once a minute, or at
/// once when `at_once`, as the chip's panel opens, unless an ask is already
/// waiting for its answer, which comes to both.
pub fn ask_pull_request(
    asked: Option<&AskedPullRequest>,
    branch: Option<&str>,
    at_once: bool,
    now: Instant,
) -> bool {
    let Some(asked) = asked.filter(|a| a.branch.as_deref() == branch) else {
        return true;
    };
    if at_once {
        !asked.waiting
    } else {
        now.duration_since(asked.at) >= std::time::Duration::from_secs(60)
    }
}

/// The branch a folder is on, if it's on one: `git status` gives a detached
/// HEAD a name of its own.
pub fn on_branch(branch: Option<&str>) -> Option<&str> {
    branch.filter(|b| *b != "(detached)")
}

/// Whether it isn't known yet if a folder on `branch` has a pull request:
/// its branch's hasn't been answered, or it's on no branch, as midway through
/// a rebase, which comes back to one.
pub fn pull_request_pending(asked: Option<&AskedPullRequest>, branch: Option<&str>) -> bool {
    on_branch(branch).is_none() || asked.is_none_or(|a| a.branch.as_deref() != branch || a.waiting)
}

impl Workspace {
    /// A workspace with no runs yet.
    pub fn new(host: Entity<Host>, path: String, devcontainer: bool, cx: &mut App) -> Self {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("/")
            .to_string();
        host.update(cx, |host, _| host.watch_branch(path.clone()));
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            name,
            host,
            path,
            devcontainer,
            flow: None,
            unlocked: false,
            runs: Vec::new(),
            active_run: 0,
            order: Vec::new(),
            pending: Vec::new(),
            want_run: None,
            pull_requests: Default::default(),
        }
    }

    /// Its checkout is a lookout's: read, and never written in while it's
    /// locked.
    pub fn has_lookout(&self) -> bool {
        self.flow == Some(Flow::Worktrees)
    }

    /// Its lookout, which is always its first run.
    pub fn lookout(&self) -> Option<&Run> {
        (self.runs.first()).filter(|r| self.has_lookout() && r.path == self.path)
    }

    pub fn is_lookout(&self, id: u32) -> bool {
        self.lookout().is_some_and(|r| r.id == id)
    }

    /// How many runs at the start of its strip stay there: the lookout.
    pub fn pinned(&self) -> usize {
        usize::from(self.lookout().is_some())
    }

    /// The run strip shows with more than one run, and always with a
    /// lookout, which stands beside the runs it starts.
    pub fn strip_shown(&self) -> bool {
        self.runs.len() > 1 || self.lookout().is_some()
    }

    /// How its lookout stands, for the hooks of an agent in its checkout.
    fn stands(&self) -> Option<proto::Lookout> {
        self.has_lookout().then(|| proto::Lookout {
            folder: self.path.clone(),
            locked: !self.unlocked,
        })
    }

    /// Tells its host how the lookout stands, for each agent in its checkout.
    fn tell_lookout(&self, cx: &mut App) {
        let Some(stands) = self.stands() else { return };
        for run in self.runs.iter().filter(|r| r.path == self.path) {
            let (session, stands) = (run.agent.session.clone(), stands.clone());
            (self.host).update(cx, |h, _| h.set_lookout(session, Some(stands)));
        }
    }

    /// Unlocks its lookout, or locks it again: at once for its agent, whose
    /// hooks ask each time.
    pub fn set_unlocked(&mut self, unlocked: bool, cx: &mut App) {
        self.unlocked = unlocked;
        self.tell_lookout(cx);
    }

    /// Learns how work goes in it, from what its host says its folder is.
    /// With a lookout, its first run in the checkout becomes it, or a new
    /// one with the agent `kind`, which starts when it's first shown. The
    /// run shown stays shown. It's always on the workspace's host: a saved
    /// run that was in the checkout's container comes back outside it, with
    /// a new conversation, as its last one is in there.
    pub fn learn_flow(&mut self, flow: Flow, kind: AgentKind, colors: Colors, cx: &mut App) {
        self.flow = Some(flow);
        if !self.has_lookout() {
            return;
        }
        let shown = self.run().map(|r| r.id);
        let boxed: Vec<_> = (self.pending)
            .extract_if(.., |p| p.path == self.path)
            .collect();
        for p in boxed {
            let mut saved = p.saved;
            (saved.container, saved.conversation) = (None, None);
            // Its shells were in there too.
            (saved.tabs)
                .retain(|t| !matches!(t.tab, SavedKind::Shell(_) | SavedKind::MovedShell { .. }));
            let place = self.plain(&self.path);
            self.open_run(p.id, p.path, place, Some(saved), kind, None, colors, cx);
        }
        match self.runs.iter().position(|r| r.path == self.path) {
            Some(at) => {
                let mut run = self.runs.remove(at);
                (run.close_when_merged, run.stopped) = (false, None);
                if matches!(run.view, View::Changes | View::PullRequest) {
                    run.view = View::Runs;
                }
                self.order.retain(|o| *o != run.id);
                self.order.insert(0, run.id);
                self.runs.insert(0, run);
                self.active_run = 0;
            }
            None => {
                let id = self.next_id();
                self.order.retain(|o| *o != id);
                self.order.insert(0, id);
                let (path, place) = (self.path.clone(), self.plain(&self.path));
                let saved = SavedRun::unstarted(id, path.clone(), kind, View::Runs);
                self.open_run(id, path, place, Some(saved), kind, None, colors, cx);
            }
        }
        self.tell_lookout(cx);
        self.settle(shown);
    }

    /// An id for a new run.
    fn next_id(&self) -> u32 {
        (self.runs.iter().map(|r| r.id))
            .chain(self.pending.iter().map(|p| p.id))
            .max()
            .map_or(1, |id| id + 1)
    }

    /// The place for a run in `path` on the workspace's host, with no
    /// container.
    pub fn plain(&self, path: &str) -> Place {
        Place {
            host: self.host.clone(),
            cwd: path.into(),
            env: Vec::new(),
            container: None,
        }
    }

    /// A new run in `path`, the checkout or a worktree, with its terminals
    /// at `place`; it becomes the active run, unless `start` is quiet.
    pub fn add_run(
        &mut self,
        path: String,
        place: Place,
        start: Start,
        colors: Colors,
        cx: &mut App,
    ) {
        let id = self.next_id();
        // A new run goes last, whatever place a closed run of its id had.
        self.order.retain(|o| *o != id);
        let shown = self.run().map(|r| r.id);
        self.open_run(
            id,
            path,
            place,
            None,
            start.agent,
            start.prompt.as_deref(),
            colors,
            cx,
        );
        if let Some(run) = self.runs.iter_mut().find(|r| r.id == id) {
            run.name.learn(start.branch.as_deref());
        }
        self.name_runs(cx);
        if let Some(at) = (shown.filter(|_| start.quiet))
            .and_then(|shown| self.runs.iter().position(|r| r.id == shown))
        {
            self.active_run = at;
        }
    }

    /// A run under the id that names its sessions: a new one, with its agent
    /// and its files shown, or a saved one, with its tabs, attaching to
    /// the sessions `ridged` kept. Those it lost start when the run is shown.
    /// A new run's agent is `kind`, and begins with `prompt`, when given; a
    /// saved one's is the one it had.
    // Each is a separate part of the run; a struct of them would serve only
    // this call.
    #[allow(clippy::too_many_arguments)]
    pub fn open_run(
        &mut self,
        id: u32,
        path: String,
        place: Place,
        saved: Option<SavedRun>,
        kind: AgentKind,
        prompt: Option<&str>,
        colors: Colors,
        cx: &mut App,
    ) {
        let restoring = saved.is_some();
        let kind = saved.as_ref().map_or(kind, |s| s.agent);
        let conversation = (saved.as_ref())
            .and_then(|s| s.conversation.clone())
            .unwrap_or_else(new_conversation);
        if path != self.path {
            self.host
                .update(cx, |host, _| host.watch_branch(path.clone()));
        }
        // Before its agent starts, so its first call is held to it.
        if let Some(stands) = self.stands().filter(|_| path == self.path) {
            let session = agent_session(&self.path, id);
            (self.host).update(cx, |h, _| h.set_lookout(session, Some(stands)));
        }
        let agent = open_agent(
            &place,
            &self.path,
            id,
            kind,
            &conversation,
            prompt,
            restoring,
            colors,
            cx,
        );
        // On the workspace's host, where the folder is, even for a run in a
        // container: git there reaches it as quickly.
        let changes = {
            let (host, path) = (self.host.clone(), path.clone());
            cx.new(|cx| ChangesView::new(host, path, cx))
        };
        if let Some(saved) = &saved {
            let (files, file) = (saved.files.clone(), saved.file.clone());
            let change = saved.change.clone();
            changes.update(cx, |v, cx| v.restore(files, file, change, cx));
        }
        let mut run = Run {
            id,
            name: saved.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
            path,
            place,
            agent,
            kind,
            conversation,
            changes,
            view: View::default(),
            pull: None,
            tabs: Tabs::default(),
            active_tab: 0,
            next_shell: 1,
            seen: None,
            close_when_merged: saved.as_ref().is_some_and(|s| s.close_when_merged),
            stopped: saved.as_ref().and_then(|s| s.stopped.clone()),
            merge_asked: None,
            pane: Default::default(),
            commands: Default::default(),
        };
        match saved {
            Some(SavedRun {
                tabs,
                last_tab,
                active_tab,
                view,
                seen,
                ..
            }) => {
                let numbers: Vec<_> = tabs.iter().map(|t| t.number).collect();
                for SavedTab { tab, name, .. } in tabs {
                    match tab {
                        SavedKind::Shell(n) => {
                            run.open_shell(&self.path, (id, n), true, colors, cx)
                        }
                        SavedKind::MovedShell { run: from, n } => {
                            run.open_shell(&self.path, (from, n), true, colors, cx)
                        }
                        SavedKind::File(path) => run.tabs.push(Tab::File {
                            path,
                            view: None,
                            name: None,
                        }),
                        SavedKind::Scratch(n) => run.tabs.push(Tab::Scratch {
                            n,
                            view: None,
                            name: None,
                        }),
                        SavedKind::Page(page) => run.tabs.push(Tab::saved_page(page, None)),
                        // In a new profile, as its last one went with the app.
                        SavedKind::Agent(page) => {
                            let agents = AgentsPage {
                                session: run.agent.session.clone(),
                                mute_set: page.mute_set,
                            };
                            run.tabs.push(Tab::saved_page(page, Some(agents)))
                        }
                    }
                    if let (Some(name), Some(last)) = (name, run.tabs.last_mut()) {
                        last.rename(&name);
                    }
                }
                run.tabs.restore_numbers(&numbers, last_tab);
                run.active_tab = active_tab.min(run.tabs.len().saturating_sub(1));
                run.view = view;
                run.seen = seen.map(from_epoch);
            }
            None => run.view = View::default(),
        }
        // In the strip's order: runs restored as their containers come up
        // arrive in any order.
        if !self.order.contains(&id) {
            self.order.push(id);
        }
        let at = self
            .runs
            .partition_point(|r| self.rank(r.id) < self.rank(id));
        self.runs.insert(at, run);
        self.active_run = at;
        self.pending.retain(|p| p.id != id);
    }

    /// After restoring a run: show the one that was shown, else the one shown
    /// before it came.
    pub fn settle(&mut self, before: Option<u32>) {
        let shown = self
            .want_run
            .filter(|id| self.runs.iter().any(|r| r.id == *id))
            .or(before);
        if let Some(index) = shown.and_then(|id| self.runs.iter().position(|r| r.id == id)) {
            self.active_run = index;
        }
    }

    pub fn run(&self) -> Option<&Run> {
        self.runs.get(self.active_run)
    }

    /// The run after the one shown, or before it, wrapping around: none
    /// with only one run.
    pub fn neighbor_run(&self, forward: bool) -> Option<usize> {
        neighbor(self.active_run, self.runs.len(), forward)
    }

    /// Points the run with `id` at the worktree at `worktree`, where its
    /// agent went: its files, with none open, as they were the
    /// other worktree's, its branch and pull request. Not while a file it has open has
    /// unsaved edits, which belong to the worktree they were made in: then
    /// it stays, and `false` says so.
    pub fn move_run(&mut self, id: u32, worktree: String, cx: &mut App) -> bool {
        let Some(run) = self.runs.iter_mut().find(|r| r.id == id) else {
            return true;
        };
        if run.path == worktree {
            return true;
        }
        let changes = run.changes.read(cx);
        let edited = changes.file_views().any(|v| v.read(cx).dirty())
            || run.tabs.iter().any(|t| t.dirty(cx));
        if edited {
            return false;
        }
        if worktree != self.path {
            self.host
                .update(cx, |host, _| host.watch_branch(worktree.clone()));
        }
        let view = {
            let (host, path) = (self.host.clone(), worktree.clone());
            cx.new(|cx| ChangesView::new(host, path, cx))
        };
        // The agent's terminal stays where it began, as its conversation
        // is kept by that folder, to resume it in; new shells start here.
        run.changes = view;
        run.path = worktree;
        true
    }

    /// Whether the run with `id` follows its agent where it moved: only
    /// into the workspace's own places, on one of the run's own branches
    /// ([`follows_into`], [`own_branch`]).
    pub fn follows_into(&self, id: u32, moved: &AgentMoved, cx: &App) -> bool {
        let Some(run) = self.runs.iter().find(|r| r.id == id) else {
            return false;
        };
        let host = self.host.read(cx);
        let stack = (host.stack(&run.path).map(|s| s.branches.as_slice()))
            .or_else(|| host.remote_stack(&run.path));
        let ours = own_branches(host.branch(&run.path), stack);
        let onto_own = own_branch(moved.branch.as_deref(), moved.related, &ours);
        follows_into(&self.path, &run.place.cwd, &moved.worktree, onto_own)
    }

    /// Takes each run that had moved to the folder at `removed`, gone now
    /// as with its worktree, back to the worktree it began in, through
    /// [`Workspace::move_run`]. A run that began there stays, and so does
    /// one in a container, which never moves. The runs that stayed for
    /// unsaved edits are returned.
    pub fn folder_removed(&mut self, removed: &str, cx: &mut App) -> Vec<u32> {
        let back: Vec<(u32, String)> = (self.runs.iter())
            .filter(|r| r.place.container.is_none() && r.place.host == self.host)
            .filter_map(|r| Some((r.id, way_back(&r.path, &r.place.cwd, removed)?.to_string())))
            .collect();
        (back.into_iter())
            .filter(|(id, began)| !self.move_run(*id, began.clone(), cx))
            .map(|(id, _)| id)
            .collect()
    }

    pub fn add_shell(&mut self, colors: Colors, cx: &mut App) {
        // Every shell of the workspace, those of runs waiting on their
        // containers too: one of this run's may be in any of them.
        let shells = (self.runs.iter())
            .flat_map(|r| r.tabs.iter())
            .filter_map(|t| match t {
                Tab::Terminal(t) => shell_id(&t.session),
                _ => None,
            })
            .chain(self.pending.iter().flat_map(|p| {
                p.saved.tabs.iter().filter_map(|t| match t.tab {
                    SavedKind::Shell(n) => Some((p.id, n)),
                    SavedKind::MovedShell { run, n } => Some((run, n)),
                    _ => None,
                })
            }));
        let Some(run) = self.runs.get(self.active_run) else {
            return;
        };
        let n = next_shell(run.id, run.next_shell, shells);
        self.runs[self.active_run].add_shell(&self.path, n, colors, cx);
    }

    /// The runs the active run's tab at `index` can move to, by their
    /// places in the strip. A shell
    /// goes only to a run on its own host or in its own container, where its
    /// session is. A file doesn't go where a tab has it open already: its
    /// unsaved edits are kept by its path, so two tabs would share them.
    pub fn tab_can_move_to(&self, index: usize) -> Vec<usize> {
        let Some(from) = self.run() else {
            return Vec::new();
        };
        let Some(tab) = from.tabs.get(index) else {
            return Vec::new();
        };
        let takes = |to: &Run| match tab {
            Tab::Page { .. } | Tab::Scratch { .. } => true,
            Tab::Terminal(_) => to.place.host == from.place.host,
            Tab::File { path, .. } => {
                let full = from.file_path(path);
                !(to.tabs.iter())
                    .any(|t| matches!(t, Tab::File { path, .. } if to.file_path(path) == full))
            }
        };
        (self.runs.iter().enumerate())
            .filter(|(i, to)| *i != self.active_run && takes(to))
            .map(|(i, _)| i)
            .collect()
    }

    /// Moves the active run's tab at `index` to the run `to`, at the end of
    /// its tabs, and shows it there. Its view goes with it, so a page stays
    /// loaded and a file keeps its edits and undo, and a shell's session
    /// goes on. A page the run's agent may use is taken back, as the other
    /// run's agent wasn't given it; it keeps its profile. Whether it moved.
    pub fn move_tab_to_run(&mut self, index: usize, to: u32, cx: &mut App) -> bool {
        let Some(at) = (self.tab_can_move_to(index).into_iter()).find(|i| self.runs[*i].id == to)
        else {
            return false;
        };
        let target = self.host.read(cx).target.to_string();
        let from = &mut self.runs[self.active_run];
        let (from_id, from_path) = (from.id, from.path.clone());
        let mut tab = from.tabs.remove(index);
        if from.active_tab > index || from.active_tab >= from.tabs.len() {
            from.active_tab = from.active_tab.saturating_sub(1);
        }
        let to = &mut self.runs[at];
        match &mut tab {
            // The same file, named from the other run's worktree. Its view
            // goes on following it on disk as it did.
            Tab::File { path, .. } => {
                *path = crate::new_file::tab_path(&to.path, &file_path(&from_path, path));
            }
            Tab::Scratch { n, view, .. } => {
                let old = crate::state::scratch_key(&target, &self.path, from_id, *n);
                let taken: Vec<u32> = to.scratchpads().collect();
                *n = moved_untitled(*n, &taken);
                let new = crate::state::scratch_key(&target, &self.path, to.id, *n);
                match view {
                    Some(view) => view.update(cx, |v, cx| v.move_unsaved(new, cx)),
                    None => crate::state::move_unsaved(&old, &new),
                }
            }
            Tab::Page { kept, view, .. } => {
                kept.agent = false;
                if let Some(view) = view {
                    view.update(cx, |v, cx| v.set_agent_may_use(false, cx));
                }
            }
            Tab::Terminal(_) => {}
        }
        to.tabs.push(tab);
        to.active_tab = to.tabs.len() - 1;
        to.view = View::Bench;
        self.active_run = at;
        true
    }

    /// A run's place in the strip's order, by its id.
    pub fn rank(&self, id: u32) -> usize {
        (self.order.iter().position(|o| *o == id)).unwrap_or(usize::MAX)
    }

    /// Moves the run at `from` to `to`, its shown run staying shown. Runs
    /// waiting on their containers keep their places in the order.
    pub fn reorder_run(&mut self, from: usize, to: usize) {
        if from == to || from >= self.runs.len() || to >= self.runs.len() {
            return;
        }
        let (runs, order) = (&mut self.runs, &mut self.order);
        self.active_run = reorder(runs, order, |r| r.id, self.active_run, from, to);
    }

    /// Moves the active run's tab at `from` to `to`, its shown tab staying
    /// shown.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        if from == to || from >= run.tabs.len() || to >= run.tabs.len() {
            return;
        }
        run.tabs.reorder(from, to);
        run.active_tab = moved(run.active_tab, from, to);
    }

    /// Closes the run's tab at `index`, ending its shell. The shown tab
    /// stays shown, unless it's the one closed.
    pub fn close_tab(&mut self, index: usize, cx: &mut App) {
        self.close_tab_of(self.active_run, index, cx);
    }

    /// [`Self::close_tab`], in the run at `run`.
    pub fn close_tab_of(&mut self, run: usize, index: usize, cx: &mut App) {
        let Some(run) = self.runs.get_mut(run) else {
            return;
        };
        if index >= run.tabs.len() {
            return;
        }
        let tab = run.tabs.remove(index);
        if run.active_tab > index || run.active_tab >= run.tabs.len() {
            run.active_tab = run.active_tab.saturating_sub(1);
        }
        match tab {
            Tab::Terminal(tab) => run
                .place
                .host
                .update(cx, |host, _| host.close_session(&tab.session)),
            Tab::File { view: Some(v), .. } | Tab::Scratch { view: Some(v), .. } => {
                v.update(cx, |v, _| v.forget_unsaved())
            }
            Tab::File {
                path, view: None, ..
            } => {
                let target = self.host.read(cx).target.to_string();
                crate::state::forget_unsaved(&crate::state::unsaved_key(
                    &target,
                    &run.file_path(&path),
                ));
            }
            Tab::Scratch { n, view: None, .. } => {
                let target = self.host.read(cx).target.to_string();
                let key = crate::state::scratch_key(&target, &self.path, run.id, n);
                crate::state::forget_unsaved(&key);
            }
            Tab::Page { .. } => {}
        }
    }

    /// Shows a file of the active run, or a full path outside it, in a tab:
    /// the one open, or a new one at the end; at a line and column, if
    /// given.
    pub fn open_file(
        &mut self,
        file: String,
        at: Option<Spot>,
        engine: &Entity<browser::Engine>,
        window: &mut gpui::Window,
        cx: &mut App,
    ) {
        let host = self.host.clone();
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        let open = run
            .tabs
            .iter()
            .position(|t| matches!(t, Tab::File { path, .. } if *path == file));
        let (root, full) = (run.file_root(&file), run.file_path(&file));
        let engine = engine.clone();
        let made = || cx.new(|cx| FileView::new(host, engine, root, full, window, cx));
        let index = match open {
            Some(index) => {
                // Restored, and not shown since: its view is made now, for
                // the line to go to.
                if let Some(Tab::File {
                    view: view @ None, ..
                }) = run.tabs.get_mut(index)
                {
                    *view = Some(made());
                }
                index
            }
            None => {
                let view = made();
                run.tabs.push(Tab::File {
                    path: file,
                    view: Some(view),
                    name: None,
                });
                run.tabs.len() - 1
            }
        };
        run.active_tab = index;
        run.view = View::Bench;
        if let (Some(spot), Some(Tab::File { view: Some(v), .. })) = (at, run.tabs.get(index)) {
            v.update(cx, |v, cx| v.go_to(spot, cx));
        }
    }

    /// The active run's file tab at `index`, its view made if it hasn't one
    /// yet, as after a restore. None for a tab that isn't a file's.
    pub fn file_view(
        &mut self,
        index: usize,
        engine: &Entity<browser::Engine>,
        window: &mut gpui::Window,
        cx: &mut App,
    ) -> Option<Entity<FileView>> {
        let host = self.host.clone();
        let target = host.read(cx).target.to_string();
        let run = self.runs.get_mut(self.active_run)?;
        let (worktree, run_id) = (run.path.clone(), run.id);
        let engine = engine.clone();
        match run.tabs.get_mut(index)? {
            Tab::File { path, view, .. } => {
                if view.is_none() {
                    let (root, full) = (file_root(&worktree, path), file_path(&worktree, path));
                    *view = Some(cx.new(|cx| FileView::new(host, engine, root, full, window, cx)));
                }
                view.clone()
            }
            Tab::Scratch { n, view, .. } => {
                if view.is_none() {
                    let key = crate::state::scratch_key(&target, &self.path, run_id, *n);
                    *view = Some(cx.new(|cx| FileView::scratch(host, engine, key, window, cx)));
                }
                view.clone()
            }
            _ => None,
        }
    }

    /// A new scratchpad at the end of the active run, shown: numbered with
    /// the lowest number none of its scratchpads has.
    pub fn add_scratch(
        &mut self,
        engine: &Entity<browser::Engine>,
        window: &mut gpui::Window,
        cx: &mut App,
    ) {
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        let taken: Vec<u32> = run.scratchpads().collect();
        run.tabs.push(Tab::Scratch {
            n: next_untitled(&taken),
            view: None,
            name: None,
        });
        run.active_tab = run.tabs.len() - 1;
        run.view = View::Bench;
        let index = run.active_tab;
        self.file_view(index, engine, window, cx);
    }

    /// The file view `view` of the run `run` was saved as the file at
    /// `full`: its tab is named for it, or its place in Files is. One in Files
    /// saved outside the worktree moves to a tab of its own on the bench, as
    /// Files holds only the worktree's.
    pub fn saved_as(&mut self, run: u32, view: &Entity<FileView>, full: &str, cx: &mut App) {
        let Some(run) = self.runs.iter_mut().find(|r| r.id == run) else {
            return;
        };
        let path = crate::new_file::tab_path(&run.path, full);
        for tab in run.tabs.iter_mut() {
            match tab {
                Tab::File {
                    path: p,
                    view: Some(v),
                    ..
                } if v == view => {
                    *p = path;
                    return;
                }
                Tab::Scratch { view: Some(v), .. } if v == view => {
                    tab.became_file(path);
                    return;
                }
                _ => {}
            }
        }
        let inside = (!path.starts_with('/')).then(|| path.clone());
        let moved = run.changes.update(cx, |c, cx| c.saved_as(view, inside, cx));
        if moved == Some(false) {
            run.tabs.push(Tab::File {
                path,
                view: Some(view.clone()),
                name: None,
            });
            run.active_tab = run.tabs.len() - 1;
            run.view = View::Bench;
        }
    }

    /// The pull request of the branch checked out at `path`, as last asked.
    pub fn pull_request(&self, path: &str, cx: &App) -> Option<&PullRequest> {
        let branch = self.host.read(cx).branch(path);
        (self.pull_requests.get(path))
            .filter(|asked| asked.branch.as_deref() == branch)
            .and_then(|asked| asked.pull_request.as_ref())
    }

    /// Whether the run's pull request view shows its page: its branch has a
    /// pull request, or may, and the page it had stays until that's known,
    /// so a checkout or a rebase doesn't empty the view for a moment.
    pub fn shows_pull_page(&self, run: &Run, cx: &App) -> bool {
        let branch = self.host.read(cx).branch(&run.path);
        self.pull_request(&run.path, cx).is_some()
            || run.pull.is_some() && pull_request_pending(self.pull_requests.get(&run.path), branch)
    }

    /// The page of the shown run's pull request, if it has one.
    fn shown_pull_url(&self, cx: &App) -> Option<String> {
        let run = self.run()?;
        Some(self.pull_request(&run.path, cx)?.url.clone())
    }

    /// The active run is on screen: the sessions `ridged` lost start again,
    /// and the shown file tab gets its view.
    pub fn show_active(
        &mut self,
        engine: &Entity<browser::Engine>,
        window: &mut gpui::Window,
        cx: &mut App,
    ) {
        let host = self.host.clone();
        let pull = self.shown_pull_url(cx);
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        let sessions = run.sessions();
        let asleep = (sessions.iter()).any(|s| run.place.host.read(cx).asleep(s));
        if asleep {
            run.place.host.update(cx, |h, cx| {
                for session in &sessions {
                    h.wake(session, cx);
                }
            });
        }
        if run.view == View::PullRequest
            && let Some(url) = pull
        {
            run.pull_page(&url, cx).tab.load(engine, window, cx);
        }
        if run.view != View::Bench {
            return;
        }
        let worktree = run.path.clone();
        let target = host.read(cx).target.to_string();
        let run_id = run.id;
        match run.tabs.get_mut(run.active_tab) {
            Some(Tab::File {
                path,
                view: view @ None,
                ..
            }) => {
                let (root, full) = (file_root(&worktree, path), file_path(&worktree, path));
                let engine = engine.clone();
                *view = Some(cx.new(|cx| FileView::new(host, engine, root, full, window, cx)));
            }
            Some(Tab::Scratch {
                n,
                view: view @ None,
                ..
            }) => {
                let key = crate::state::scratch_key(&target, &self.path, run_id, *n);
                let engine = engine.clone();
                *view = Some(cx.new(|cx| FileView::scratch(host, engine, key, window, cx)));
            }
            Some(tab @ Tab::Page { .. }) => {
                tab.load(engine, window, cx);
            }
            _ => {}
        }
    }

    /// Tells browser pages whether they're on screen, and drops rendered
    /// markdown that isn't; `shown` is whether the workspace is, and `awake`
    /// the pages an agent is using, told they're on screen while it does.
    pub fn hide_pages(&mut self, shown: bool, awake: &HashSet<gpui::EntityId>, cx: &mut App) {
        let active = self.active_run;
        let pull = self.run().is_some_and(|run| self.shows_pull_page(run, cx));
        for (r, run) in self.runs.iter_mut().enumerate() {
            let side = run.view.side();
            let files_on = shown && r == active && side.is_some();
            run.changes.update(cx, |v, cx| {
                if let Some(side) = side {
                    v.show_side(side, cx);
                }
                v.discard_pages(files_on, cx)
            });
            let on = |view| shown && r == active && run.view == view;
            let (bench, pull) = (on(View::Bench), on(View::PullRequest) && pull);
            let tabs = (run.tabs.iter_mut().enumerate())
                .map(|(i, tab)| (tab, bench && i == run.active_tab))
                .chain(run.pull.iter_mut().map(|p| (&mut p.tab, pull)));
            for (tab, on) in tabs {
                let hidden = !on;
                match tab {
                    // A page stays loaded, told whether it's on screen, or
                    // told it is while an agent uses it: a hidden page draws
                    // no frames for a screenshot.
                    Tab::Page { view: Some(v), .. } => {
                        let awake = awake.contains(&v.entity_id());
                        v.update(cx, |v, cx| {
                            v.set_visible(!hidden || awake);
                            v.set_on_screen(!hidden, cx);
                        });
                    }
                    // A markdown file's rendered page is dropped, and made
                    // again from the file when shown.
                    Tab::File { view: Some(v), .. } if hidden => {
                        v.update(cx, |v, cx| v.discard_page(cx));
                    }
                    _ => {}
                }
            }
        }
    }

    /// Each loaded page, the pull request views' among them.
    pub fn pages(&self) -> impl Iterator<Item = &Entity<PageView>> {
        (self.runs.iter())
            .flat_map(Run::all_tabs)
            .filter_map(|tab| match tab {
                Tab::Page { view: Some(v), .. } => Some(v),
                _ => None,
            })
    }

    /// Drops a hidden page to free its memory, keeping its URL; it loads
    /// again when shown.
    pub fn drop_page(&mut self, page: gpui::EntityId, cx: &App) {
        let tab = (self.runs.iter_mut())
            .flat_map(|r| (r.tabs.iter_mut()).chain(r.pull.iter_mut().map(|p| &mut p.tab)))
            .find(|t| t.view_id() == Some(page));
        if let Some(tab) = tab {
            tab.unload(cx);
        }
    }

    /// A blank page tab at the end of the active run, shown.
    pub fn add_page(&mut self, _: &App) {
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        run.tabs.push(Tab::page("about:blank".into(), None));
        run.active_tab = run.tabs.len() - 1;
        run.view = View::Bench;
    }

    /// Shows a page of the user's in the active run: its tab if one has the
    /// URL, else a new one at the end.
    pub fn open_page(&mut self, page: String, cx: &App) {
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        let (index, _) = run.page_tab(page, None, cx);
        run.active_tab = index;
        run.view = View::Bench;
    }

    /// A tab of `run` with unsaved edits: in its view, or kept from before a
    /// quit for a file not shown since.
    pub fn tab_dirty(&self, run: &Run, tab: &Tab, cx: &App) -> bool {
        match tab {
            Tab::File {
                path, view: None, ..
            } => {
                let target = self.host.read(cx).target.to_string();
                let file = run.file_path(path);
                crate::state::has_unsaved(&crate::state::unsaved_key(&target, &file))
            }
            Tab::Scratch { n, view: None, .. } => {
                let target = self.host.read(cx).target.to_string();
                let key = crate::state::scratch_key(&target, &self.path, run.id, *n);
                crate::state::has_unsaved(&key)
            }
            tab => tab.dirty(cx),
        }
    }

    /// How many runs need you, and whether one finished unseen.
    /// What the workspace's tab shows of its runs: how many need you,
    /// whether one finished unseen, and whether one is working.
    pub fn attention(&self, cx: &App) -> Attention {
        let states: Vec<RunState> = self.runs.iter().map(|r| r.state(cx).0).collect();
        Attention {
            need: states.iter().filter(|s| **s == RunState::NeedsYou).count(),
            done: states.contains(&RunState::Done),
            working: states.contains(&RunState::Working),
        }
    }

    pub fn select_tab(&mut self, index: usize) {
        if let Some(run) = self.runs.get_mut(self.active_run)
            && index < run.tabs.len()
        {
            run.active_tab = index;
            run.view = View::Bench;
        }
    }

    /// The views `run` has, in its bar's order: all of them, but for the
    /// lookout's, which begins with its files, and whose branch
    /// has no pull request, and which has no changes until something's
    /// written there after all, or it's unlocked. The one shown stays there.
    pub fn views(&self, run: &Run, cx: &App) -> Vec<View> {
        if !self.is_lookout(run.id) {
            return View::ALL.into();
        }
        let changes = self.unlocked
            || run.view == View::Changes
            || run.changes.read(cx).count().is_some_and(|n| n > 0);
        let mut views = vec![View::Runs, View::Files, View::Bench];
        if changes {
            views.insert(2, View::Changes);
        }
        views
    }

    pub fn select_view(&mut self, view: View) {
        if let Some(run) = self.runs.get_mut(self.active_run) {
            run.view = view;
        }
    }

    /// Names each run not named yet after its folder's branch, once known:
    /// the branch it started on, or for a run saved before runs had names,
    /// the one it's on at its first launch since. Whether any was named.
    pub fn name_runs(&mut self, cx: &App) -> bool {
        let host = self.host.read(cx);
        let mut named = false;
        for run in &mut self.runs {
            named |= run.name.learn(host.branch(&run.path));
        }
        named
    }

    /// What the run strip and the overview call a run: its name, or, before
    /// its branch is known, where it works.
    pub fn run_name(&self, run: &Run) -> String {
        if self.is_lookout(run.id) {
            return LOOKOUT.into();
        }
        match run.name.shown() {
            Some(name) => name.to_string(),
            None if run.path == self.path => "checkout".into(),
            None => "worktree".into(),
        }
    }
}

impl Run {
    /// A file tab's file on the host: a path in the worktree, or a full
    /// path outside it.
    pub fn file_path(&self, path: &str) -> String {
        file_path(&self.path, path)
    }

    /// The worktree a file tab's file is in, watched for its changes: none
    /// for a file outside it.
    fn file_root(&self, path: &str) -> Option<String> {
        file_root(&self.path, path)
    }

    /// Its scratchpads' numbers.
    fn scratchpads(&self) -> impl Iterator<Item = u32> {
        self.tabs.iter().filter_map(|t| match t {
            Tab::Scratch { n, .. } => Some(*n),
            _ => None,
        })
    }

    /// Gives the run another agent, in a new conversation: the one it had
    /// ends, as there's no handing it over. The session keeps its name, so
    /// the run's tools and the app find the new agent as they did the old.
    pub fn switch_agent(&mut self, workspace: &str, kind: AgentKind, colors: Colors, cx: &mut App) {
        let session = self.agent.session.clone();
        (self.place.host).update(cx, |host, _| host.close_session(&session));
        self.kind = kind;
        self.conversation = new_conversation();
        self.agent = open_agent(
            &self.place,
            workspace,
            self.id,
            kind,
            &self.conversation,
            None,
            false,
            colors,
            cx,
        );
    }

    /// Where the run's shell `session` is, from [`Host::shell_worktrees`]
    /// asked with the run's `path`: `true` when its bar changes.
    pub fn shell_answered(
        &mut self,
        session: &str,
        path: &str,
        worktrees: Option<ShellWorktrees>,
    ) -> bool {
        if path != self.path {
            return false;
        }
        let Some(tab) = self.terminal_mut(session) else {
            return false;
        };
        let behind = worktrees.and_then(|w| {
            left_behind(&w, tab.followed.as_deref(), tab.hidden_for.as_deref(), path)
        });
        let changed = tab.behind != behind;
        tab.behind = behind;
        changed
    }

    /// Takes the shell `session`, left behind, to the run's worktree.
    pub fn follow(&mut self, session: &str, cx: &mut App) {
        let path = self.path.clone();
        let Some(tab) = self.terminal_mut(session) else {
            return;
        };
        let Some(behind) = tab.behind.take() else {
            return;
        };
        tab.followed = Some(behind.run);
        let line = format!("cd {}", quote(&path));
        tab.view.update(cx, |v, cx| v.send_message(&line, cx));
    }

    /// Hides the shell `session`'s left-behind bar until the run moves.
    pub fn hide_behind(&mut self, session: &str) {
        let path = self.path.clone();
        if let Some(tab) = self.terminal_mut(session) {
            tab.behind = None;
            tab.hidden_for = Some(path);
        }
    }

    fn terminal_mut(&mut self, session: &str) -> Option<&mut Terminal> {
        self.tabs.iter_mut().find_map(|t| match t {
            Tab::Terminal(t) if t.session == session => Some(t),
            _ => None,
        })
    }

    /// Whether `tab`, one of its shells, shows its left-behind bar: when it
    /// was left behind by the run's last move. Not one moved here from
    /// another run, which is in that run's worktree because it began there.
    pub fn left_behind<'a>(&self, tab: &'a Terminal) -> Option<&'a Behind> {
        let own = shell_id(&tab.session).is_some_and(|(run, _)| run == self.id);
        (tab.behind.as_ref())
            .filter(|b| own && b.path == self.path && self.place.container.is_none())
    }

    /// Its sessions in `ridged`: the agent's, then each shell's.
    pub fn sessions(&self) -> Vec<String> {
        std::iter::once(self.agent.session.clone())
            .chain(self.tabs.iter().filter_map(|t| match t {
                Tab::Terminal(t) => Some(t.session.clone()),
                Tab::File { .. } | Tab::Scratch { .. } | Tab::Page { .. } => None,
            }))
            .collect()
    }

    /// Its sessions still in another build's `ridged`, as after an update.
    pub fn elsewhere(&self, cx: &App) -> Vec<String> {
        let host = self.place.host.read(cx);
        (self.sessions().into_iter())
            .filter(|s| host.session(s).is_some_and(|s| s.elsewhere.is_some()))
            .collect()
    }

    /// Whether any of its sessions still in another build's `ridged` is
    /// read only there, as that build can't take input passed on.
    pub fn read_only_elsewhere(&self, cx: &App) -> bool {
        let host = self.place.host.read(cx);
        (self.sessions().into_iter()).any(|s| {
            host.session(&s)
                .and_then(|s| s.elsewhere)
                .is_some_and(|e| !e.input)
        })
    }

    pub fn has_terminal(&self, session: &str) -> bool {
        (self.tabs.iter()).any(|t| matches!(t, Tab::Terminal(t) if t.session == session))
    }

    fn add_shell(&mut self, workspace: &str, n: u32, colors: Colors, cx: &mut App) {
        self.open_shell(workspace, (self.id, n), false, colors, cx);
        self.active_tab = self.tabs.len() - 1;
        self.view = View::Bench;
    }

    /// Shell `n` of the run `owner`, this one or the one its tab moved here
    /// from, at the end of the tabs: attaching only, for a saved run.
    fn open_shell(
        &mut self,
        workspace: &str,
        (owner, n): (u32, u32),
        attach_only: bool,
        colors: Colors,
        cx: &mut App,
    ) {
        if owner == self.id {
            self.next_shell = self.next_shell.max(n + 1);
        }
        let name = format!("shell{n}");
        // In the run's worktree, where it's gone since it began, or where
        // it began if that worktree's been removed since. A container's
        // folders are its own, so there where it began.
        let cwd = match self.place.container {
            Some(_) => vec![self.place.cwd.clone()],
            None => vec![self.path.clone(), self.place.cwd.clone()],
        };
        let mut tab = open(
            &self.place,
            &cwd,
            workspace,
            owner,
            &name,
            None,
            attach_only,
            colors,
            cx,
        );
        tab.title = if n == 1 {
            "shell".into()
        } else {
            format!("shell {n}")
        };
        self.tabs.push(Tab::Terminal(tab));
    }

    /// Its tabs, and the pull request view's page, which is one but for its
    /// place in the row.
    pub fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().chain(self.pull.iter().map(|p| &p.tab))
    }

    /// The tab, or the pull request view's page, numbered `number`.
    pub fn numbered(&self, number: u32) -> Option<&Tab> {
        match &self.pull {
            Some(p) if p.number == number => Some(&p.tab),
            _ => self.tabs.numbered(number).map(|i| &self.tabs[i]),
        }
    }

    pub fn numbered_mut(&mut self, number: u32) -> Option<&mut Tab> {
        match &mut self.pull {
            Some(p) if p.number == number => Some(&mut p.tab),
            _ => self.tabs.numbered(number).map(|i| &mut self.tabs[i]),
        }
    }

    /// The pull request view's page, for the run's pull request at `url`:
    /// made, or sent there when it was another's, so it follows the run up
    /// and down its stack; else left where the user has it.
    pub fn pull_page(&mut self, url: &str, cx: &App) -> &mut PullPage {
        let number = match &self.pull {
            Some(p) => p.number,
            None => self.tabs.take_number(),
        };
        let page = self.pull.get_or_insert_with(|| PullPage {
            number,
            of: url.to_string(),
            sent: 0,
            tab: Tab::page(url.to_string(), None),
        });
        if page.of != url {
            page.of = url.to_string();
            page.go(url, cx);
        }
        page
    }

    /// The tab of the page at `url` in the profile `agents` names, or the
    /// user's: the one that has it, else a new one at the end. Where it is,
    /// and whether it's new.
    pub fn page_tab(&mut self, url: String, agents: Option<AgentsPage>, cx: &App) -> (usize, bool) {
        let profile = |a: Option<&AgentsPage>| a.map(|a| a.session.clone());
        let wanted = profile(agents.as_ref());
        let open = self.tabs.iter().position(|t| {
            matches!(t, Tab::Page { .. })
                && t.url(cx) == Some(&url)
                && profile(t.agents()) == wanted
        });
        if let Some(index) = open {
            return (index, false);
        }
        self.tabs.push(Tab::page(url, agents));
        (self.tabs.len() - 1, true)
    }

    /// What the state file keeps of it.
    pub fn saved(&self, cx: &App) -> SavedRun {
        let (files, file, change) = self.changes.read(cx).saved();
        SavedRun {
            id: self.id,
            name: self.name.clone(),
            path: self.path.clone(),
            cwd: (self.place.container.is_none() && self.place.cwd != self.path)
                .then(|| self.place.cwd.clone()),
            container: self.place.container.as_ref().map(|(_, c)| *c),
            conversation: Some(self.conversation.clone()),
            agent: self.kind,
            tabs: (self.tabs.iter().enumerate())
                .map(|(i, t)| SavedTab {
                    tab: t.saved(self.id, cx),
                    name: t.name().map(str::to_string),
                    number: Some(self.tabs.number(i)),
                })
                .collect(),
            last_tab: self.tabs.last_number(),
            active_tab: self.active_tab,
            view: self.view,
            files,
            file,
            change,
            seen: self.seen.map(to_epoch),
            close_when_merged: self.close_when_merged,
            stopped: self.stopped.clone(),
        }
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.active_tab)
    }

    /// The run's state, from its agent's hooks, and since when.
    pub fn state(&self, cx: &App) -> (RunState, Option<Instant>) {
        let host = self.place.host.read(cx);
        if let Some(native) = host.waxwing(&self.agent.session) {
            return match native.asleep {
                true => (RunState::Idle, None),
                false => run_state(native.agent, self.seen),
            };
        }
        let Some(session) = host.session(&self.agent.session) else {
            return (RunState::Idle, None);
        };
        if session.exited.is_some() {
            return (RunState::Idle, None);
        }
        run_state(session.agent, self.seen)
    }

    /// What its agent is doing, or did last, in a line, once it has said.
    pub fn doing(&self, cx: &App) -> Option<String> {
        let host = self.place.host.read(cx);
        match &self.agent.view {
            AgentView::Terminal(_) => host.session(&self.agent.session)?.doing.clone(),
            AgentView::Waxwing(view) => view.read(cx).transcript.doing(),
        }
    }
}

/// A run's state from its agent's, and since when, with the run last on
/// screen at `seen`: done until it's looked at after it finished.
fn run_state(
    agent: Option<(AgentState, Instant)>,
    seen: Option<Instant>,
) -> (RunState, Option<Instant>) {
    match agent {
        Some((AgentState::Working, at)) => (RunState::Working, Some(at)),
        Some((AgentState::NeedsYou, at)) => (RunState::NeedsYou, Some(at)),
        Some((AgentState::Done, at)) if seen.is_none_or(|seen| seen < at) => {
            (RunState::Done, Some(at))
        }
        Some((AgentState::Done, at)) => (RunState::Idle, Some(at)),
        None => (RunState::Idle, None),
    }
}

/// The session of the agent of run `run` in the workspace at `workspace`.
fn agent_session(workspace: &str, run: u32) -> String {
    format!("{workspace}#{run}/agent")
}

/// A terminal at a run's place, in the first folder of `cwd` there is,
/// named by workspace folder, run and terminal, so opening the app again
/// attaches to the sessions `ridged` kept.
/// A run's agent, in conversation `conversation`, beginning with `prompt`
/// when new: in a terminal, or Waxwing's own view, whose session `ridged`
/// keeps under the same name, and resumes from its log by it.
#[allow(clippy::too_many_arguments)]
fn open_agent(
    place: &Place,
    workspace: &str,
    run: u32,
    kind: AgentKind,
    conversation: &str,
    prompt: Option<&str>,
    restoring: bool,
    colors: Colors,
    cx: &mut App,
) -> Agent {
    let Some(command) = kind.command(conversation, prompt) else {
        let session = agent_session(workspace, run);
        let view = place.host.update(cx, |host, cx| {
            let (dir, conversation) = (place.cwd.clone(), conversation.to_string());
            host.open_waxwing(session.clone(), dir, conversation, restoring, cx)
        });
        if let Some(prompt) = prompt {
            view.update(cx, |v, cx| v.tell(prompt, cx));
        }
        return Agent {
            session,
            view: AgentView::Waxwing(view),
        };
    };
    let cwd = std::slice::from_ref(&place.cwd);
    let terminal = open(
        place,
        cwd,
        workspace,
        run,
        "agent",
        Some(command),
        restoring,
        colors,
        cx,
    );
    Agent {
        session: terminal.session,
        view: AgentView::Terminal(terminal.view),
    }
}

#[allow(clippy::too_many_arguments)]
fn open(
    place: &Place,
    cwd: &[String],
    workspace: &str,
    run: u32,
    what: &str,
    command: Option<String>,
    attach_only: bool,
    colors: Colors,
    cx: &mut App,
) -> Terminal {
    let session = format!("{workspace}#{run}/{what}");
    let view = place.host.update(cx, |host, cx| {
        host.open_session(
            session.clone(),
            cwd.to_vec(),
            command,
            place.env.clone(),
            attach_only,
            None,
            colors,
            cx,
        )
    });
    Terminal {
        title: what.into(),
        session,
        view,
        name: None,
        followed: None,
        hidden_for: None,
        behind: None,
    }
}

/// Moves the open run at `from` in `runs` to `to`, keeping `order`, every
/// run's id by `id`, in step; returns where the run shown at `shown` is now.
fn reorder<R>(
    runs: &mut Vec<R>,
    order: &mut [u32],
    id: impl Fn(&R) -> u32,
    shown: usize,
    from: usize,
    to: usize,
) -> usize {
    crate::window::move_item(runs, from, to);
    let open: Vec<u32> = runs.iter().map(id).collect();
    reordered(order, &open);
    moved(shown, from, to)
}

/// Puts the open runs, `open`, in `order` in their order now, the places
/// of the others, waiting on their containers, kept.
fn reordered(order: &mut [u32], open: &[u32]) {
    let mut ids = open.iter();
    for o in order.iter_mut().filter(|o| open.contains(o)) {
        if let Some(id) = ids.next() {
            *o = *id;
        }
    }
}

/// Where the run at `index` of `count` in the run strip goes to be brought
/// to its front, and to be moved to its back: None for the end it's at.
pub(crate) fn end_moves(index: usize, count: usize) -> (Option<usize>, Option<usize>) {
    let front = (index > 0 && index < count).then_some(0);
    let back = (index + 1 < count).then(|| count - 1);
    (front, back)
}

/// The item after `current` of `len`, or before it, wrapping around: none
/// when there's no other to go to.
fn neighbor(current: usize, len: usize, forward: bool) -> Option<usize> {
    if len < 2 {
        return None;
    }
    let current = current.min(len - 1);
    Some(if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    })
}

/// Where the item at `index` ends up when the one at `from` moves to `to`.
pub(crate) fn moved(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratchpads_are_untitled_then_numbered_from_the_lowest_free() {
        assert_eq!(untitled(1), "Untitled");
        assert_eq!(untitled(2), "Untitled 2");
        assert_eq!(next_untitled(&[]), 1);
        assert_eq!(next_untitled(&[1, 2]), 3);
        // The first one closed, its number is the next one's.
        assert_eq!(next_untitled(&[2, 3]), 1);
        assert_eq!(next_untitled(&[1, 3]), 2);
    }

    #[test]
    fn a_scratchpad_saved_becomes_its_files_tab_keeping_its_name() {
        let mut tab = Tab::Scratch {
            n: 2,
            view: None,
            name: Some("notes".into()),
        };
        tab.became_file("docs/notes.md".into());
        assert!(matches!(
            &tab,
            Tab::File { path, view: None, name: Some(name) }
                if path == "docs/notes.md" && name == "notes"
        ));
        // A file tab stays as it is.
        tab.became_file("other.md".into());
        assert!(matches!(&tab, Tab::File { path, .. } if path == "docs/notes.md"));
    }

    /// Closing a tab other than the one shown, by its × or a middle click,
    /// leaves that one shown; closing the one shown shows the next, or the
    /// one before when it was last.
    #[gpui::test]
    fn closing_another_tab_keeps_the_one_shown(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let daemon = crate::link::Daemon { builds: Vec::new() };
            let target = Target::parse("local").unwrap();
            let host = cx.new(|cx| Host::unconnected(target, daemon.into(), "me".into(), cx));
            let mut ws = Workspace::new(host, "/r".into(), false, cx);
            let place = ws.plain("/r");
            let colors = crate::theme::Theme::new(crate::theme::Pair::House, true).terminal;
            let kind = AgentKind::default();
            ws.open_run(1, "/r".into(), place, None, kind, None, colors, cx);

            // Of tabs a b c d: the one shown, the one closed, the one shown then.
            for (shown, closed, then) in [
                (2, 0, Some("c")),
                (2, 1, Some("c")),
                (3, 0, Some("d")),
                (1, 3, Some("b")),
                (0, 1, Some("a")),
                (1, 1, Some("c")),
                (0, 0, Some("b")),
                (3, 3, Some("c")),
            ] {
                let page = |url: &str| Tab::page(url.into(), None);
                ws.runs[0].tabs = ["a", "b", "c", "d"].into_iter().map(page).collect();
                ws.runs[0].active_tab = shown;
                ws.close_tab(closed, cx);
                let now = match ws.runs[0].active() {
                    Some(Tab::Page { url, .. }) => Some(url.as_str()),
                    _ => None,
                };
                assert_eq!(now, then, "{closed} closed with {shown} shown");
            }
        });
    }
    use std::time::Duration;

    /// A page in the profile of the agent in `session`.
    fn agents(session: &str) -> Option<AgentsPage> {
        Some(AgentsPage {
            session: session.into(),
            mute_set: false,
        })
    }

    /// A page tab not loaded yet is muted and unmuted as it'll load, and
    /// says it plays nothing; a tab that isn't a page has no sound.
    #[gpui::test]
    fn a_page_not_loaded_yet_is_muted_as_it_will_load(cx: &mut gpui::TestAppContext) {
        let mut tab = Tab::page("about:blank".into(), agents("a"));
        cx.update(|cx| {
            assert_eq!(tab.sound(cx), Some((true, false)));
            tab.set_muted(false, cx);
            assert_eq!(tab.sound(cx), Some((false, false)));
            let file = Tab::File {
                path: "a.rs".into(),
                view: None,
                name: None,
            };
            assert_eq!(file.sound(cx), None);
        });
        let Tab::Page { kept, .. } = &tab else {
            unreachable!()
        };
        assert!(!kept.muted, "kept for when it loads");
    }

    /// The same address is one tab for the user and another for an agent, as
    /// their sign-ins differ; and one moved to another run keeps its profile,
    /// but that run's agent isn't given it.
    #[gpui::test]
    fn an_agents_page_is_apart_from_the_users(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut ws = three_runs(cx);
            let url = || "https://a.b/".to_string();
            let run = &mut ws.runs[0];
            assert_eq!(run.page_tab(url(), None, cx), (0, true));
            assert_eq!(run.page_tab(url(), agents("a"), cx), (1, true));
            assert_eq!(run.page_tab(url(), agents("b"), cx), (2, true));
            assert_eq!(run.page_tab(url(), agents("a"), cx), (1, false));
            assert_eq!(run.page_tab(url(), None, cx), (0, false));
            assert!(!run.tabs[0].agent_may_use(cx));
            assert!(run.tabs[1].agent_may_use(cx));
            assert_eq!(run.tabs[1].title(cx), "a.b");

            assert!(ws.move_tab_to_run(1, 2, cx));
            let moved = ws.runs[1].tabs.last().unwrap();
            assert_eq!(moved.agents(), agents("a").as_ref());
            assert!(!moved.agent_may_use(cx));
        });
    }

    /// A web page the agent opened to show the user has their sign-ins: it's
    /// kept from the agent until they hand it over, after a restart too.
    #[gpui::test]
    fn a_web_page_the_agent_showed_is_withheld_until_handed_over(cx: &mut gpui::TestAppContext) {
        let shown = |url: &str, agent: bool| {
            Tab::saved_page(
                SavedPage {
                    by_agent: true,
                    agent,
                    ..SavedPage::at(url)
                },
                None,
            )
        };
        cx.update(|cx| {
            assert!(shown("https://a.b/", false).withheld(cx));
            assert!(shown("http://localhost:3000/", false).withheld(cx));
            assert!(!shown("https://a.b/", true).withheld(cx), "handed over");
            assert!(!shown("file:///srv/a.html", false).withheld(cx), "a file");
            assert!(!Tab::page("https://a.b/".into(), None).withheld(cx));
            let SavedKind::Page(saved) = shown("https://a.b/", false).saved(1, cx) else {
                unreachable!()
            };
            assert!(saved.by_agent);
        });
    }

    /// A page not loaded yet, as after a restart, shows the title it last
    /// had, the user's and an agent's; one sent elsewhere doesn't.
    #[gpui::test]
    fn a_restored_page_shows_its_last_title(cx: &mut gpui::TestAppContext) {
        let page = SavedPage {
            title: "Page A".into(),
            ..SavedPage::at("https://a.b/c/")
        };
        cx.update(|cx| {
            for of in [None, agents("a")] {
                let tab = Tab::saved_page(page.clone(), of);
                assert_eq!(tab.title(cx), "Page A");
                let json = serde_json::to_string(&tab.saved(1, cx)).unwrap();
                match serde_json::from_str(&json).unwrap() {
                    SavedKind::Page(again) | SavedKind::Agent(again) => assert_eq!(again, page),
                    other => panic!("{other:?}"),
                }
            }
            let untitled = Tab::saved_page(SavedPage::at("https://a.b/c/"), None);
            assert_eq!(untitled.title(cx), "a.b/c");

            let mut tab = Tab::saved_page(page.clone(), None);
            tab.go("https://a.b/c/", cx);
            assert_eq!(tab.title(cx), "Page A");
            tab.go("https://a.b/d", cx);
            assert_eq!(tab.title(cx), "a.b/d");
        });
    }

    /// The agent's page starts muted, which its tab says nothing of while
    /// it's quiet; once the user changes its mute, it's as any page, after
    /// a restart too.
    #[gpui::test]
    fn the_agents_page_shows_its_speaker_for_sound_or_a_mute_the_user_set(
        cx: &mut gpui::TestAppContext,
    ) {
        let restarted = |tab: &Tab, cx: &App| {
            let json = serde_json::to_string(&tab.saved(1, cx)).unwrap();
            match serde_json::from_str(&json).unwrap() {
                SavedKind::Agent(page) => {
                    let mute_set = page.mute_set;
                    let session = "a".into();
                    Tab::saved_page(page, Some(AgentsPage { session, mute_set }))
                }
                other => panic!("{other:?}"),
            }
        };
        cx.update(|cx| {
            let mut tab = Tab::page("about:blank".into(), agents("a"));
            for _ in 0..2 {
                assert_eq!(tab.sound(cx), Some((true, false)), "the menu can unmute");
                assert_eq!(tab.speaker(cx), None);
                assert!(tab.shows_speaker(true, true));
                tab = restarted(&tab, cx);
            }
            tab.set_muted(false, cx);
            assert_eq!(tab.speaker(cx), None);
            assert!(tab.shows_speaker(false, true));
            tab = restarted(&tab, cx);
            tab.set_muted(true, cx);
            for _ in 0..2 {
                assert_eq!(tab.speaker(cx), Some((true, false)));
                tab = restarted(&tab, cx);
            }
        });
    }

    #[gpui::test]
    fn the_users_page_shows_its_speaker_while_it_plays_or_is_muted(cx: &mut gpui::TestAppContext) {
        let mut tab = Tab::page("about:blank".into(), None);
        cx.update(|cx| {
            assert_eq!(tab.speaker(cx), None);
            assert!(tab.shows_speaker(false, true));
            tab.set_muted(true, cx);
            assert_eq!(tab.speaker(cx), Some((true, false)));
            assert!(tab.shows_speaker(true, true));
        });
    }

    #[test]
    fn a_shells_session_says_whose_it_is() {
        assert_eq!(shell_id("/srv/api#3/shell2"), Some((3, 2)));
        // A folder named like one.
        assert_eq!(shell_id("/srv/a#9/shell1/x#12/shell4"), Some((12, 4)));
        assert_eq!(shell_id("/srv/api#3/agent"), None);
    }

    #[test]
    fn a_new_shell_never_takes_a_moved_ones_session() {
        assert_eq!(next_shell(1, 1, [].into_iter()), 1);
        // Run 1's second shell is in run 3 now, and run 1 is just restored.
        let shells = [(1, 2), (3, 7)];
        assert_eq!(next_shell(1, 1, shells.into_iter()), 3);
        assert_eq!(next_shell(3, 8, shells.into_iter()), 8);
        assert_eq!(next_shell(2, 1, shells.into_iter()), 1);
    }

    #[test]
    fn a_scratchpad_moved_keeps_its_number_where_its_free() {
        assert_eq!(moved_untitled(2, &[]), 2);
        assert_eq!(moved_untitled(2, &[1]), 2);
        assert_eq!(moved_untitled(1, &[1, 2]), 3);
    }

    fn a_host(target: &str, cx: &mut App) -> Entity<Host> {
        let target = Target::parse(target).unwrap();
        let daemon = crate::link::Daemon { builds: Vec::new() };
        cx.new(|cx| Host::unconnected(target, daemon.into(), "me".into(), cx))
    }

    /// A workspace in `/r` with runs 1 to 3, each in a worktree, the third
    /// in a container, and the first shown.
    fn three_runs(cx: &mut App) -> Workspace {
        let host = a_host("local", cx);
        let boxed = a_host("docker:web", cx);
        let mut ws = Workspace::new(host.clone(), "/r".into(), false, cx);
        for (id, host) in [(1, &host), (2, &host), (3, &boxed)] {
            let path = format!("/r.worktrees/{id}");
            let place = Place {
                host: host.clone(),
                ..ws.plain(&path)
            };
            let kind = AgentKind::default();
            ws.open_run(id, path, place, None, kind, None, test_colors(), cx);
        }
        ws.active_run = 0;
        ws
    }

    /// Runs 1 and 2 of [`three_runs`], and 3 in the checkout, last.
    fn with_a_checkout_run(cx: &mut App) -> Workspace {
        let mut ws = three_runs(cx);
        ws.runs.pop();
        let kind = AgentKind::default();
        let place = ws.plain("/r");
        ws.open_run(3, "/r".into(), place, None, kind, None, test_colors(), cx);
        ws
    }

    #[gpui::test]
    fn the_run_in_the_checkout_becomes_the_lookout(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut ws = with_a_checkout_run(cx);
            ws.active_run = 1;
            ws.runs[2].close_when_merged = true;
            assert!(ws.lookout().is_none() && ws.pinned() == 0);
            assert!(!ws.host.read(cx).is_locked("/r/src/main.rs"));

            let kind = AgentKind::default();
            ws.learn_flow(Flow::Worktrees, kind, test_colors(), cx);
            // First in the strip, by its name, the run shown staying shown.
            assert_eq!(ws.runs.iter().map(|r| r.id).collect::<Vec<_>>(), [3, 1, 2]);
            assert!(ws.is_lookout(3) && ws.pinned() == 1);
            assert_eq!(ws.run_name(&ws.runs[0]), LOOKOUT);
            assert_eq!(ws.run().map(|r| r.id), Some(2));
            assert!(!ws.runs[0].close_when_merged);
            // With nothing changed and no pull request, only these.
            assert_eq!(
                ws.views(&ws.runs[0], cx),
                [View::Runs, View::Files, View::Bench]
            );
            assert_eq!(ws.views(&ws.runs[1], cx), View::ALL);

            // Its checkout is locked, not the runs' worktrees, until the
            // user unlocks it.
            assert!(ws.host.read(cx).is_locked("/r/src/main.rs"));
            assert!(!ws.host.read(cx).is_locked("/r.worktrees/1/src/main.rs"));
            ws.set_unlocked(true, cx);
            assert!(!ws.host.read(cx).is_locked("/r/src/main.rs"));
            assert!(ws.views(&ws.runs[0], cx).contains(&View::Changes));
            ws.set_unlocked(false, cx);
            assert!(ws.host.read(cx).is_locked("/r/src/main.rs"));
        });
    }

    #[gpui::test]
    fn a_repository_with_no_run_in_its_checkout_gets_a_lookout(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut ws = three_runs(cx);
            let kind = AgentKind::default();
            ws.learn_flow(Flow::Worktrees, kind, test_colors(), cx);
            assert_eq!(
                ws.runs.iter().map(|r| r.id).collect::<Vec<_>>(),
                [4, 1, 2, 3]
            );
            assert!(ws.is_lookout(4) && ws.lookout().unwrap().view == View::Runs);
            // The first run was shown, and still is; and learning it again,
            // as at each start, makes no other.
            assert_eq!(ws.run().map(|r| r.id), Some(1));
            ws.learn_flow(Flow::Worktrees, kind, test_colors(), cx);
            assert_eq!(ws.runs.len(), 4);
            // A folder that can't have worktrees has none.
            let mut ws = with_a_checkout_run(cx);
            ws.learn_flow(Flow::Folder, kind, test_colors(), cx);
            assert!(ws.lookout().is_none() && ws.runs.len() == 3);
            assert!(!ws.host.read(cx).is_locked("/r/a"));
        });
    }

    #[gpui::test]
    fn the_lookout_comes_out_of_its_container(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let host = a_host("local", cx);
            let mut ws = Workspace::new(host.clone(), "/r".into(), true, cx);
            for (id, path) in [(1, "/r"), (2, "/r.worktrees/2")] {
                let kind = AgentKind::default();
                let mut saved = SavedRun::unstarted(id, path.into(), kind, View::Bench);
                let shell = |n| SavedTab {
                    tab: SavedKind::Shell(n),
                    name: None,
                    number: None,
                };
                saved.conversation = Some("abc".into());
                saved.tabs = vec![shell(1)];
                ws.order.push(id);
                ws.pending.push(Pending {
                    id,
                    path: path.into(),
                    credentials: Credentials::default(),
                    error: None,
                    saved,
                });
            }
            let kind = AgentKind::default();
            ws.learn_flow(Flow::Worktrees, kind, test_colors(), cx);
            // The checkout's run is on the workspace's host; the worktree's
            // still waits on its container.
            let lookout = ws.lookout().expect("a lookout");
            assert!(lookout.id == 1 && lookout.place.container.is_none());
            assert!(lookout.place.host == host && lookout.tabs.is_empty());
            assert_ne!(lookout.conversation, "abc");
            assert_eq!(ws.pending.iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
        });
    }

    fn test_colors() -> Colors {
        crate::theme::Theme::new(crate::theme::Pair::House, true).terminal
    }

    fn file(path: &str) -> Tab {
        Tab::File {
            path: path.into(),
            view: None,
            name: None,
        }
    }

    fn page(agent: bool) -> Tab {
        Tab::Page {
            url: "https://a.b/".into(),
            agents: None,
            by_agent: false,
            popup: false,
            kept: Kept {
                agent,
                zoom: 1.5,
                ..Kept::default()
            },
            view: None,
            name: Some("docs".into()),
        }
    }

    #[gpui::test]
    fn a_tab_moves_only_where_it_can_live(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut ws = three_runs(cx);
            ws.add_shell(test_colors(), cx);
            ws.runs[0].tabs.extend([
                file("a.rs"),
                page(false),
                Tab::page("about:blank".into(), agents("a")),
            ]);
            // A shell's session is on its host, not in the container.
            assert_eq!(ws.tab_can_move_to(0), [1]);
            assert_eq!(ws.tab_can_move_to(1), [1, 2]);
            assert_eq!(ws.tab_can_move_to(2), [1, 2]);
            assert_eq!(ws.tab_can_move_to(3), [1, 2]);
            assert_eq!(ws.tab_can_move_to(9), [0; 0]);
            // Open there already, by its full path.
            ws.runs[1].tabs.push(file("/r.worktrees/1/a.rs"));
            assert_eq!(ws.tab_can_move_to(1), [2]);
            // No other run.
            ws.runs.truncate(1);
            assert_eq!(ws.tab_can_move_to(0), [0; 0]);
        });
    }

    #[gpui::test]
    fn a_tab_moved_to_another_run_is_there_after_a_restart(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let mut ws = three_runs(cx);
            ws.add_shell(test_colors(), cx);
            ws.add_shell(test_colors(), cx);
            ws.runs[0].tabs.extend([file("src/a.rs"), page(true)]);
            // The second of four, with the third shown: it stays shown.
            ws.runs[0].active_tab = 2;
            assert!(ws.move_tab_to_run(1, 2, cx));
            assert_eq!(ws.active_run, 1, "shown in its new run");
            assert!(matches!(ws.runs[0].active(), Some(Tab::File { .. })));
            for _ in 0..2 {
                ws.active_run = 0;
                assert!(ws.move_tab_to_run(1, 2, cx));
            }
            // And a file of the second run's, open in the first, goes home.
            ws.active_run = 0;
            ws.runs[0].tabs.push(file("/r.worktrees/2/b.rs"));
            assert!(ws.move_tab_to_run(1, 2, cx));
            assert!(!ws.move_tab_to_run(0, 9, cx), "no such run");
            assert_eq!(ws.runs[0].tabs.len(), 1);
            assert_eq!((ws.runs[1].tabs.len(), ws.runs[1].active_tab), (4, 3));

            let json = serde_json::to_string(&ws.runs[1].saved(cx)).unwrap();
            let saved: SavedRun = serde_json::from_str(&json).unwrap();
            let kinds: Vec<_> = saved.tabs.iter().map(|t| t.tab.clone()).collect();
            let handed_back = SavedPage {
                zoom: 1.5,
                ..SavedPage::at("https://a.b/")
            };
            assert_eq!(
                kinds,
                [
                    SavedKind::MovedShell { run: 1, n: 2 },
                    SavedKind::File("/r.worktrees/1/src/a.rs".into()),
                    SavedKind::Page(handed_back),
                    SavedKind::File("b.rs".into()),
                ]
            );
            assert_eq!(saved.tabs[2].name.as_deref(), Some("docs"));

            // The app opened again: the same session, in the second run.
            let host = a_host("local", cx);
            let mut again = Workspace::new(host, "/r".into(), false, cx);
            let first = ws.runs[0].saved(cx);
            for (id, saved) in [(1, first), (2, saved)] {
                let place = again.plain(&saved.path);
                let (path, kind) = (saved.path.clone(), saved.agent);
                again.open_run(id, path, place, Some(saved), kind, None, test_colors(), cx);
            }
            assert!(again.runs[1].has_terminal("/r#1/shell2"));
            assert!(!again.runs[0].has_terminal("/r#1/shell2"));
            // Nor does the first run's next shell take it.
            again.active_run = 0;
            again.add_shell(test_colors(), cx);
            assert!(again.runs[0].has_terminal("/r#1/shell3"));
            // Moved back, it's the first's own again.
            again.active_run = 1;
            assert!(again.move_tab_to_run(0, 1, cx));
            let back = again.runs[0].saved(cx).tabs.pop().unwrap();
            assert_eq!(back.tab, SavedKind::Shell(2));
        });
    }

    #[test]
    fn a_run_is_named_once_and_keeps_its_name_as_its_branch_changes() {
        let mut name = RunName::default();
        assert_eq!(name.shown(), None);
        // Not known as the run starts.
        assert!(!name.learn(None));
        assert!(name.learn(Some("fix/a")));
        // Walked up its stack, or switched by the agent.
        assert!(!name.learn(Some("fix/b")));
        assert!(!name.learn(None));
        assert_eq!(name.shown(), Some("fix/a"));
    }

    #[test]
    fn a_rename_shows_and_an_empty_one_goes_back_to_where_it_started() {
        let mut name = RunName::default();
        name.learn(Some("fix/a"));
        name.rename("  parser crash ");
        assert_eq!(name.shown(), Some("parser crash"));
        // Its branch is known by now; the name still isn't it.
        name.learn(Some("fix/b"));
        assert_eq!(name.shown(), Some("parser crash"));
        name.rename(" ");
        assert_eq!(name.shown(), Some("fix/a"));
        assert_eq!(name.renamed, None);
        // Left as it started, it isn't a rename.
        name.rename("fix/a");
        assert_eq!(name.renamed, None);
        // Renamed before its branch was known, it keeps the user's name.
        let mut early = RunName::default();
        early.rename("spike");
        early.learn(Some("main"));
        assert_eq!(early.shown(), Some("spike"));
        early.rename("");
        assert_eq!(early.shown(), Some("main"));
    }

    #[test]
    fn a_finished_run_once_seen_stays_seen_through_a_repeated_done() {
        let start = Instant::now();
        let mut agent = None;
        AgentState::Done.report(&mut agent, start);
        assert_eq!(run_state(agent, None).0, RunState::Done);
        // Looked at, then the agent reports done again.
        let seen = Some(start + Duration::from_secs(5));
        AgentState::Done.report(&mut agent, start + Duration::from_secs(10));
        assert_eq!(run_state(agent, seen), (RunState::Idle, Some(start)));
        // A new turn that finishes is done again, until looked at.
        AgentState::Working.report(&mut agent, start + Duration::from_secs(20));
        AgentState::Done.report(&mut agent, start + Duration::from_secs(30));
        assert_eq!(run_state(agent, seen).0, RunState::Done);
    }

    #[test]
    fn a_pull_request_is_pending_until_its_branch_is_answered() {
        let asked = |waiting: bool| AskedPullRequest {
            at: Instant::now(),
            branch: Some("a".into()),
            pull_request: None,
            waiting,
        };
        assert!(pull_request_pending(None, Some("a")));
        assert!(pull_request_pending(Some(&asked(true)), Some("a")));
        // Checked out, and not asked for yet.
        assert!(pull_request_pending(Some(&asked(false)), Some("b")));
        // Midway through a rebase, answered for or not.
        assert!(pull_request_pending(Some(&asked(false)), None));
        let detached = AskedPullRequest {
            branch: Some("(detached)".into()),
            ..asked(false)
        };
        assert!(pull_request_pending(Some(&detached), Some("(detached)")));
        // Answered: it has none.
        assert!(!pull_request_pending(Some(&asked(false)), Some("a")));
    }

    #[test]
    fn a_pull_request_is_asked_for_once_a_minute_or_at_once() {
        let at = Instant::now();
        let asked = |branch: &str, waiting: bool| AskedPullRequest {
            at,
            branch: Some(branch.into()),
            pull_request: None,
            waiting,
        };
        let soon = at + std::time::Duration::from_secs(10);
        let later = at + std::time::Duration::from_secs(61);
        // Never asked for, or on another branch: asked at once either way.
        for at_once in [false, true] {
            assert!(ask_pull_request(None, Some("a"), at_once, soon));
            let other = asked("b", true);
            assert!(ask_pull_request(Some(&other), Some("a"), at_once, soon));
        }
        // On its branch, answered: once a minute, or at once.
        let answered = asked("a", false);
        assert!(!ask_pull_request(Some(&answered), Some("a"), false, soon));
        assert!(ask_pull_request(Some(&answered), Some("a"), false, later));
        assert!(ask_pull_request(Some(&answered), Some("a"), true, soon));
        // Still waiting: not asked again at once, as that answer comes;
        // the minute's ask goes on as before.
        let waiting = asked("a", true);
        assert!(!ask_pull_request(Some(&waiting), Some("a"), true, soon));
        assert!(!ask_pull_request(Some(&waiting), Some("a"), false, soon));
        assert!(ask_pull_request(Some(&waiting), Some("a"), false, later));
    }

    #[test]
    fn the_run_keys_wrap_around_and_need_another_run() {
        assert_eq!(neighbor(0, 3, true), Some(1));
        assert_eq!(neighbor(2, 3, true), Some(0));
        assert_eq!(neighbor(0, 3, false), Some(2));
        assert_eq!(neighbor(1, 3, false), Some(0));
        assert_eq!(neighbor(0, 2, true), Some(1));
        assert_eq!(neighbor(1, 2, true), Some(0));
        assert_eq!(neighbor(0, 1, true), None);
        assert_eq!(neighbor(0, 1, false), None);
        assert_eq!(neighbor(0, 0, true), None);
    }

    #[test]
    fn a_moved_tab_takes_its_neighbors_along() {
        // Tabs a b c d, b moved to after d: a c d b.
        assert_eq!([0, 1, 2, 3].map(|i| moved(i, 1, 3)), [0, 3, 1, 2]);
        // d moved to the front: d a b c.
        assert_eq!([0, 1, 2, 3].map(|i| moved(i, 3, 0)), [1, 2, 3, 0]);
    }

    #[test]
    fn a_run_can_be_moved_only_to_an_end_it_isnt_at() {
        // Runs a b c: a is at the front, c at the back, b at neither.
        assert_eq!(end_moves(0, 3), (None, Some(2)));
        assert_eq!(end_moves(1, 3), (Some(0), Some(2)));
        assert_eq!(end_moves(2, 3), (Some(0), None));
        // Two runs: each at one end.
        assert_eq!(end_moves(0, 2), (None, Some(1)));
        assert_eq!(end_moves(1, 2), (Some(0), None));
    }

    #[test]
    fn a_run_moved_to_an_end_takes_its_place_in_the_kept_order() {
        // Runs 1 to 5, 2 waiting on its container, so the strip shows
        // 1 3 4 5, with 3 shown.
        let mut runs = vec![1, 3, 4, 5];
        let mut order = vec![1, 2, 3, 4, 5];
        let mut shown = 1;
        let mut to_end = |runs: &mut Vec<u32>, order: &mut Vec<u32>, run: u32, back: bool| {
            let from = runs.iter().position(|r| *r == run).unwrap();
            let (front, end) = end_moves(from, runs.len());
            let to = if back { end } else { front }.unwrap();
            shown = reorder(runs, order, |r| *r, shown, from, to);
            runs[shown]
        };
        // 4 brought to the front, ahead of 1; 2 keeps its place in the
        // order. The run shown is still 3.
        assert_eq!(to_end(&mut runs, &mut order, 4, false), 3);
        assert_eq!(runs, [4, 1, 3, 5]);
        assert_eq!(order, [4, 2, 1, 3, 5]);
        // 1 moved to the back, before the "+".
        assert_eq!(to_end(&mut runs, &mut order, 1, true), 3);
        assert_eq!(runs, [4, 3, 5, 1]);
        assert_eq!(order, [4, 2, 3, 5, 1]);
        // The run shown, moved itself, stays shown.
        assert_eq!(to_end(&mut runs, &mut order, 3, true), 3);
        assert_eq!(runs, [4, 5, 1, 3]);
        assert_eq!(order, [4, 2, 5, 1, 3]);
    }

    #[test]
    fn a_moved_run_leaves_those_waiting_on_containers_in_place() {
        // Runs 1 to 4, 2 waiting on its container; 4 dragged to the front
        // of the open ones: 4 takes 1's place, and 2 stays second.
        let mut order = [1, 2, 3, 4];
        reordered(&mut order, &[4, 1, 3]);
        assert_eq!(order, [4, 2, 1, 3]);
    }

    #[test]
    fn a_shell_is_left_behind_only_where_it_belongs() {
        let at = |started: Option<&str>, now: &str, run: &str| ShellWorktrees {
            run: run.into(),
            started: started.map(str::to_string),
            now: now.into(),
            removed: false,
        };
        let behind = |home: &str| {
            Some(Behind {
                home: home.into(),
                run: "/r/b".into(),
                path: "/r/b".into(),
                removed: false,
            })
        };
        // Started in a, still there, the run gone to b.
        let moved = at(Some("/r/a"), "/r/a", "/r/b");
        assert_eq!(left_behind(&moved, None, None, "/r/b"), behind("/r/a"));
        // The run still in a.
        let a = at(Some("/r/a"), "/r/a", "/r/a");
        assert_eq!(left_behind(&a, None, None, "/r/a"), None);
        // Taken elsewhere by the user: to c, or to b themselves.
        let c = at(Some("/r/a"), "/r/c", "/r/b");
        assert_eq!(left_behind(&c, None, None, "/r/b"), None);
        let b = at(Some("/r/a"), "/r/b", "/r/b");
        assert_eq!(left_behind(&b, None, None, "/r/b"), None);
        // Followed to c, still there, the run gone on to b: it belongs to c.
        assert_eq!(left_behind(&c, Some("/r/c"), None, "/r/b"), behind("/r/c"));
        // Followed to c and back in a by hand: not where it belongs.
        assert_eq!(left_behind(&moved, Some("/r/c"), None, "/r/b"), None);
        // Hidden for this move, and back for the next.
        assert_eq!(left_behind(&moved, None, Some("/r/b"), "/r/b"), None);
        assert_eq!(
            left_behind(&moved, None, Some("/r/c"), "/r/b"),
            behind("/r/a")
        );
        // Started outside the run's repository, never followed.
        let outside = at(None, "/r/a", "/r/b");
        assert_eq!(left_behind(&outside, None, None, "/r/b"), None);
        // Its worktree removed under it, in a folder of it or at its top,
        // after it followed there or started there.
        let removed = |started: Option<&str>, now: &str| ShellWorktrees {
            removed: true,
            ..at(started, now, "/r/b")
        };
        let gone = Some(Behind {
            removed: true,
            ..behind("/r/c").unwrap()
        });
        let in_c = removed(Some("/r/a"), "/r/c/src");
        assert_eq!(left_behind(&in_c, Some("/r/c"), None, "/r/b"), gone);
        assert_eq!(
            left_behind(&removed(Some("/r/c"), "/r/c"), None, None, "/r/b"),
            gone
        );
        // A removed folder elsewhere, or only named like it: not its own.
        assert_eq!(left_behind(&in_c, None, None, "/r/b"), None);
        let cc = removed(Some("/r/c"), "/r/cc");
        assert_eq!(left_behind(&cc, None, None, "/r/b"), None);
    }

    #[test]
    fn a_run_follows_its_agent_only_into_the_workspaces_own_places() {
        let follows = |worktree| follows_into("/r/shop", "/r/shop.worktrees/a", worktree, true);
        // The checkout, and the worktrees the app makes beside it.
        assert!(follows("/r/shop"));
        assert!(follows("/r/shop.worktrees/a"));
        assert!(follows("/r/shop.worktrees/feat-b"));
        // A worktree of the repository elsewhere, as a scratch one.
        assert!(!follows("/tmp/claude-1000/scratchpad/old"));
        // Only named like the workspace's places.
        assert!(!follows("/r/shop2"));
        assert!(!follows("/r/shop.worktrees"));
        assert!(!follows("/r/shop.worktrees/"));
        assert!(!follows("/r/shop.worktreesx/a"));
        // Back where the run began, though that's elsewhere, as a worktree
        // that existed when the run started on it, whatever its branch.
        assert!(follows_into("/r/shop", "/srv/old", "/srv/old", false));
        assert!(!follows_into("/r/shop", "/srv/old", "/srv/other", true));
        // Not onto another branch, but back where it began.
        let began = "/r/shop.worktrees/a";
        assert!(!follows_into(
            "/r/shop",
            began,
            "/r/shop.worktrees/b",
            false
        ));
        assert!(!follows_into("/r/shop", began, "/r/shop", false));
        assert!(follows_into("/r/shop", began, began, false));
    }

    #[test]
    fn a_run_follows_its_agent_only_onto_its_own_branches() {
        // The Commands stack, from the bottom, with the run on its top.
        let stack: Vec<String> = ["feat/fix-ci", "feat/sync-stack", "feat/commands"]
            .map(String::from)
            .into();
        let ours = own_branches(Some("feat/commands"), Some(&stack));
        let own = |branch, related| own_branch(branch, related, &ours);
        // A stack sibling's branch, and its own.
        assert!(own(Some("feat/sync-stack"), false));
        assert!(own(Some("feat/fix-ci"), false));
        assert!(own(Some("feat/commands"), false));
        // An unrelated branch, in no part of the stack, and the trunk.
        assert!(!own(Some("test/mockups"), false));
        assert!(!own(Some("master"), false));
        // A detached HEAD, even in line with the run's history.
        assert!(!own(None, false));
        assert!(!own(None, true));

        // A run in no stack: only its own branch.
        let ours = own_branches(Some("fix/x"), None);
        assert!(own_branch(Some("fix/x"), false, &ours));
        assert!(!own_branch(Some("fix/y"), false, &ours));

        // Before the run's branch is known, as just after the app starts:
        // none of its own.
        let ours = own_branches(None, None);
        assert!(ours.is_empty());
        assert!(!own_branch(Some("feat/commands"), false, &ours));

        // A branch in line with the run's history, as `ridged` finds it: a
        // stack made with plain git, or one not known yet.
        assert!(own_branch(Some("feat/sync-stack"), true, &ours));
        assert!(own_branch(Some("feat/on-top"), true, &ours));
    }
    #[test]
    fn a_run_whose_worktree_is_removed_goes_back_where_it_began() {
        let began = "/r/shop.worktrees/a";
        // Moved to b, and b removed: back to a.
        let b = "/r/shop.worktrees/b";
        assert_eq!(way_back(b, began, b), Some(began));
        // Another folder removed: it stays.
        assert_eq!(way_back(b, began, "/r/shop.worktrees/c"), None);
        // Removed where it began: left as it is.
        assert_eq!(way_back(began, began, began), None);
    }

    #[test]
    fn agent_hooks_are_json_without_quotes_to_break() {
        let json = hooks();
        assert!(!json.contains('\''));
        assert!(json.contains(r#""Stop":[{"hooks":[{"type":"command","command":"exec \"${RIDGED:-true}\" hook done","timeout":5}]}]"#));
        assert!(json.contains(r#""CwdChanged":[{"hooks":[{"type":"command","command":"exec \"${RIDGED:-true}\" hook cwd","timeout":5}]}]"#));
    }

    /// What each of Claude Code's events reports, as `ridged hook`'s word.
    #[test]
    fn every_way_out_of_needs_you_reports() {
        let json: serde_json::Value = serde_json::from_str(&hooks()).unwrap();
        let word = |event: &str| {
            let command = json["hooks"][event][0]["hooks"][0]["command"].as_str()?;
            command.rsplit(' ').next()
        };
        // Asked, or a prompt shown.
        assert_eq!(word("PreToolUse"), Some("tool"));
        assert_eq!(word("PermissionRequest"), Some("needs-you"));
        // Answered or allowed: the tool ran.
        assert_eq!(word("PostToolUse"), Some("working"));
        // Declined, and the agent carries on: nothing else is sent.
        assert_eq!(word("PostToolBatch"), Some("working"));
        // Declined, and the turn ends.
        assert_eq!(word("Interrupt"), Some("done"));
    }

    /// A session's name, with what JSON must escape.
    const SESSION: &str = "/srv/my \"api\"\\x#3/agent";

    /// The command through a shell, as a session's login shell runs it,
    /// with a `claude` that prints its arguments.
    fn run_agent(shell: &str, config: &std::path::Path, prompt: Option<&str>) -> String {
        let bin = config.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("claude");
        // It lists the background sessions in `agents.json`, if any, and
        // notes each it stops in `stopped`: neither with agent view off,
        // as Claude Code refuses both then. Started as the agent, it notes
        // whether the view is off in `agent-view-off`.
        let script = format!(
            "#!/bin/sh\n\
             off=${{CLAUDE_CODE_DISABLE_AGENT_VIEW:-}}\n\
             case \"$1\" in\n\
             agents) [ -z \"$off\" ] && cat '{0}/agents.json' 2>/dev/null ;;\n\
             stop) [ -z \"$off\" ] && echo \"$2\" >> '{0}/stopped' ;;\n\
             *) echo \"$off\" > '{0}/agent-view-off'; printf '%s\\n' \"$@\" ;;\n\
             esac\n",
            config.display()
        );
        std::fs::write(&fake, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = std::process::Command::new(shell)
            .arg("-c")
            .arg(agent_command("1234-abcd", prompt))
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("CLAUDE_CONFIG_DIR", config)
            .env("RIDGE_SESSION", SESSION)
            .env("RIDGED", "/opt/r d/ridged")
            // Set when an agent in Ridgerunner runs the tests.
            .env_remove("CLAUDE_CODE_DISABLE_AGENT_VIEW")
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn the_agent_resumes_a_conversation_it_has() {
        let config = std::env::temp_dir().join(format!("ridge-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&config);
        let shells = ["sh", "bash", "fish"].into_iter().filter(|s| {
            std::process::Command::new(s)
                .arg("-c")
                .arg("true")
                .output()
                .is_ok()
        });
        for shell in shells {
            let _ = std::fs::remove_dir_all(config.join("projects"));
            let _ = std::fs::remove_file(config.join("agent-view-off"));
            let new = run_agent(shell, &config, None);
            assert!(
                new.starts_with("--session-id\n1234-abcd\n--mcp-config\n{"),
                "{shell}: {new}"
            );
            assert!(!new.contains("\n--\n"), "{shell}: {new}");
            // Agent view is off for it, so it can't leave its pane.
            let view_off = || std::fs::read_to_string(config.join("agent-view-off")).unwrap();
            assert_eq!(view_off(), "1\n", "{shell}");
            // A first prompt arrives whole, whatever it holds.
            let prompt = "-x it's \"$HOME\" `id` \\n\nand a second line";
            let prompted = run_agent(shell, &config, Some(prompt));
            assert!(
                prompted.ends_with(&format!("\n--\n{prompt}\n")),
                "{shell}: {prompted}"
            );
            // The browser tools' config reaches the agent as valid JSON.
            let mcp: serde_json::Value = serde_json::from_str(new.lines().nth(3).unwrap()).unwrap();
            assert_eq!(
                mcp["mcpServers"]["ridgerunner"]["args"][1],
                r#"exec "${RIDGED:-ridged}" mcp"#
            );
            // The hooks, with the session's own values for them, so a
            // session moved to the background still reports to it.
            let settings: serde_json::Value =
                serde_json::from_str(new.lines().nth(5).unwrap()).unwrap();
            assert_eq!(settings["env"]["RIDGE_SESSION"], SESSION, "{shell}");
            assert_eq!(settings["env"]["RIDGED"], "/opt/r d/ridged", "{shell}");
            assert_eq!(
                settings["hooks"]["Stop"][0]["hooks"][0]["command"],
                r#"exec "${RIDGED:-true}" hook done"#,
                "{shell}"
            );
            let folder = config.join("projects/-srv-api");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("1234-abcd.jsonl"), "{}").unwrap();
            std::fs::remove_file(config.join("agent-view-off")).unwrap();
            let resumed = run_agent(shell, &config, None);
            assert!(
                resumed.starts_with("--resume\n1234-abcd\n--mcp-config\n{"),
                "{shell}: {resumed}"
            );
            assert_eq!(view_off(), "1\n", "{shell}");
            // A resume carries on the conversation the prompt began.
            let resumed = run_agent(shell, &config, Some(prompt));
            assert!(!resumed.contains("second line"), "{shell}: {resumed}");
            // Moved to the background, it goes on in another conversation,
            // and that in another: the last is resumed.
            let continued = |id: &str, next: &str| {
                format!(
                    "{{\"type\":\"user\"}}\n{{\"type\":\"continued-in\",\"sessionId\":\"{id}\",\"continuedInSessionId\":\"{next}\"}}\n"
                )
            };
            std::fs::write(
                folder.join("1234-abcd.jsonl"),
                continued("1234-abcd", "5678-ef"),
            )
            .unwrap();
            std::fs::write(
                folder.join("5678-ef.jsonl"),
                continued("5678-ef", "9abc-de"),
            )
            .unwrap();
            std::fs::write(folder.join("9abc-de.jsonl"), "{}").unwrap();
            let resumed = run_agent(shell, &config, None);
            assert!(
                resumed.starts_with("--resume\n9abc-de\n"),
                "{shell}: {resumed}"
            );
            // Not to one with no transcript, nor round a loop.
            std::fs::write(
                folder.join("9abc-de.jsonl"),
                continued("9abc-de", "0000-00"),
            )
            .unwrap();
            let resumed = run_agent(shell, &config, None);
            assert!(
                resumed.starts_with("--resume\n9abc-de\n"),
                "{shell}: {resumed}"
            );
            std::fs::write(
                folder.join("9abc-de.jsonl"),
                continued("9abc-de", "1234-abcd"),
            )
            .unwrap();
            let resumed = run_agent(shell, &config, None);
            assert!(resumed.starts_with("--resume\n"), "{shell}: {resumed}");
            std::fs::write(folder.join("1234-abcd.jsonl"), "{}").unwrap();
            std::fs::remove_file(folder.join("5678-ef.jsonl")).unwrap();
            std::fs::remove_file(folder.join("9abc-de.jsonl")).unwrap();
            // Still running in the background, it's stopped first, by its
            // short id; another session isn't, nor one in a terminal.
            let agents = r#"[
  { "pid": 7, "cwd": "/srv/api", "kind": "interactive", "sessionId": "1234-abcd", "name": "a b" },
  { "pid": 8, "id": "5678", "kind": "background", "sessionId": "5678-ef", "state": "done" },
  { "pid": 9, "id": "1234", "cwd": "/srv/api", "kind": "background", "startedAt": 1,
    "sessionId": "1234-abcd", "name": "Page audio", "status": "idle", "state": "working" }
]"#;
            std::fs::write(config.join("agents.json"), agents).unwrap();
            let _ = std::fs::remove_file(config.join("stopped"));
            let resumed = run_agent(shell, &config, None);
            assert!(
                resumed.starts_with("--resume\n1234-abcd\n"),
                "{shell}: {resumed}"
            );
            let stopped = std::fs::read_to_string(config.join("stopped")).unwrap();
            assert_eq!(stopped, "1234\n", "{shell}");
            std::fs::remove_file(config.join("agents.json")).unwrap();
            std::fs::remove_file(config.join("stopped")).unwrap();
            // Nor anything when it's new.
            std::fs::write(config.join("agents.json"), agents).unwrap();
            std::fs::remove_file(folder.join("1234-abcd.jsonl")).unwrap();
            run_agent(shell, &config, None);
            assert!(!config.join("stopped").exists(), "{shell}");
            std::fs::remove_file(config.join("agents.json")).unwrap();
        }
        std::fs::remove_dir_all(&config).unwrap();
    }

    /// Copilot's command through `sh`, with a `copilot` that prints its
    /// arguments, and `COPILOT_HOME` at `home`.
    fn run_copilot(home: &std::path::Path, prompt: Option<&str>) -> String {
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("copilot");
        std::fs::write(&fake, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(copilot_command("5678-ef", prompt))
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("COPILOT_HOME", home)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn copilot_starts_new_writes_its_hooks_and_resumes_what_it_has() {
        let home = std::env::temp_dir().join(format!("ridge-copilot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let new = run_copilot(&home, None);
        let mut args = new.lines();
        assert_eq!(args.next(), Some("--additional-mcp-config"));
        let mcp: serde_json::Value = serde_json::from_str(args.next().unwrap()).unwrap();
        assert_eq!(
            mcp["mcpServers"]["ridgerunner"]["args"][1],
            r#"exec "${RIDGED:-ridged}" mcp"#
        );
        assert_eq!(args.next(), None, "{new}");
        // The hooks file is JSON Copilot reads, reporting to `ridged`.
        let hooks = std::fs::read_to_string(home.join("hooks/ridgerunner.json")).unwrap();
        let hooks: serde_json::Value = serde_json::from_str(&hooks).unwrap();
        assert_eq!(hooks["version"], 1);
        assert_eq!(
            hooks["hooks"]["agentStop"][0]["bash"],
            r#"exec "${RIDGED:-true}" hook done"#
        );
        assert_eq!(
            hooks["hooks"]["sessionStart"][0]["bash"],
            r#"exec "${RIDGED:-true}" hook start"#
        );
        // A first prompt arrives whole, whatever it holds.
        let prompt = "-x it's \"$HOME\" `id`\nand a second line";
        let prompted = run_copilot(&home, Some(prompt));
        assert!(
            prompted.ends_with(&format!("\n--interactive={prompt}\n")),
            "{prompted}"
        );
        std::fs::create_dir_all(home.join("session-state/5678-ef")).unwrap();
        let resumed = run_copilot(&home, Some(prompt));
        assert!(resumed.starts_with("--resume=5678-ef\n"), "{resumed}");
        assert!(!resumed.contains("second line"), "{resumed}");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
