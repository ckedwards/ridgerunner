//! Workspaces and runs. A workspace is a host and a folder; a run is an agent
//! working there, with its terminals, in the workspace's checkout as it is or
//! in a worktree of its own.

use crate::changes::ChangesView;
use crate::file::FileView;
use crate::host::Host;
use crate::link::{Hop, Target};
use gpui::{App, AppContext, Entity};
use proto::{AgentState, Container};
use serde::{Deserialize, Serialize};
use std::time::Instant;
use term::{Colors, TerminalView};

/// The command the agent sidebar runs, in the user's login shell: Claude
/// Code, with hooks that report its state to `ridged`, which put
/// `RIDGED` and `RIDGE_SESSION` in the session's environment. The hooks
/// add to the user's own; outside a session they do nothing.
pub fn agent_command() -> String {
    let hook = |word: &str| {
        format!(
            r#"[{{"hooks":[{{"type":"command","command":"\"${{RIDGED:-true}}\" hook {word}","timeout":5}}]}}]"#
        )
    };
    let waiting = format!(
        r#"[{{"matcher":"permission_prompt|agent_needs_input|elicitation_dialog","hooks":[{{"type":"command","command":"\"${{RIDGED:-true}}\" hook needs-you","timeout":5}}]}}]"#
    );
    let events = [
        ("UserPromptSubmit", hook("working")),
        ("PreToolUse", hook("tool")),
        ("PostToolUse", hook("working")),
        ("PostToolUseFailure", hook("working")),
        ("PermissionRequest", hook("needs-you")),
        ("Notification", waiting),
        ("Stop", hook("done")),
        ("StopFailure", hook("done")),
        ("Interrupt", hook("done")),
    ];
    let hooks: Vec<String> = events
        .iter()
        .map(|(event, entry)| format!(r#""{event}":{entry}"#))
        .collect();
    format!(r#"claude --settings '{{"hooks":{{{}}}}}'"#, hooks.join(","))
}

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
    pub runs: Vec<Run>,
    pub active_run: usize,
    /// Saved runs waiting on their containers to come up again.
    pub pending: Vec<Pending>,
    /// The run to show once restored, by id.
    pub want_run: Option<u32>,
}

/// A saved run in a container, waiting on it to come up.
pub struct Pending {
    pub id: u32,
    pub path: String,
    pub credentials: Credentials,
    /// It didn't come up: why.
    pub error: Option<String>,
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
    /// Where it works on the workspace's host: the workspace's folder, or
    /// its worktree.
    pub path: String,
    pub place: Place,
    pub agent: Terminal,
    /// The changes tab, first among the run's tabs.
    pub changes: Entity<ChangesView>,
    /// The changes tab is shown, rather than the active one of `tabs`.
    pub showing_changes: bool,
    pub tabs: Vec<Tab>,
    pub active_tab: usize,
    next_shell: u32,
    /// When the run was last on screen, for "done until you look".
    pub seen: Option<Instant>,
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
#[derive(Clone)]
pub struct Terminal {
    pub title: String,
    pub session: String,
    pub view: Entity<TerminalView>,
}

/// One of a run's tabs, after its changes tab.
#[derive(Clone)]
pub enum Tab {
    Terminal(Terminal),
    /// A file of the run's worktree, by its path in it.
    File {
        path: String,
        view: Entity<FileView>,
    },
}

impl Tab {
    pub fn title(&self) -> String {
        match self {
            Tab::Terminal(t) => t.title.clone(),
            Tab::File { path, .. } => path.rsplit('/').next().unwrap_or(path).to_string(),
        }
    }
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
            runs: Vec::new(),
            active_run: 0,
            pending: Vec::new(),
            want_run: None,
        }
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
    /// at `place`; it becomes the active run.
    pub fn add_run(&mut self, path: String, place: Place, colors: Colors, cx: &mut App) {
        let id = (self.runs.iter().map(|r| r.id))
            .chain(self.pending.iter().map(|p| p.id))
            .max()
            .map_or(1, |id| id + 1);
        self.open_run(id, path, place, colors, cx);
    }

    /// A run with its agent and one shell, under the id that names its
    /// sessions: a saved run's id attaches to the sessions `ridged` kept.
    pub fn open_run(&mut self, id: u32, path: String, place: Place, colors: Colors, cx: &mut App) {
        if path != self.path {
            self.host
                .update(cx, |host, _| host.watch_branch(path.clone()));
        }
        let agent = open(
            &place,
            &self.path,
            id,
            "agent",
            Some(agent_command()),
            colors,
            cx,
        );
        // On the workspace's host, where the folder is, even for a run in a
        // container: git there reaches it as quickly.
        let changes = {
            let (host, path) = (self.host.clone(), path.clone());
            cx.new(|cx| ChangesView::new(host, path, cx))
        };
        let mut run = Run {
            id,
            path,
            place,
            agent,
            changes,
            showing_changes: false,
            tabs: Vec::new(),
            active_tab: 0,
            next_shell: 1,
            seen: None,
        };
        run.add_shell(&self.path, colors, cx);
        // In id order: runs restored as their containers come up arrive in
        // any order.
        let at = self.runs.partition_point(|r| r.id < id);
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

    pub fn add_shell(&mut self, colors: Colors, cx: &mut App) {
        if let Some(run) = self.runs.get_mut(self.active_run) {
            run.add_shell(&self.path, colors, cx);
        }
    }

    /// Closes the run's tab at `index`, ending its shell.
    pub fn close_tab(&mut self, index: usize, cx: &mut App) {
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        if index >= run.tabs.len() {
            return;
        }
        let tab = run.tabs.remove(index);
        if run.active_tab >= run.tabs.len() && run.active_tab > 0 {
            run.active_tab -= 1;
        }
        if let Tab::Terminal(tab) = tab {
            run.place
                .host
                .update(cx, |host, _| host.close_session(&tab.session));
        }
    }

    /// Shows a file of the active run in a tab: the one open, or a new one
    /// at the end.
    pub fn open_file(&mut self, file: String, window: &mut gpui::Window, cx: &mut App) {
        let host = self.host.clone();
        let Some(run) = self.runs.get_mut(self.active_run) else {
            return;
        };
        let open = run
            .tabs
            .iter()
            .position(|t| matches!(t, Tab::File { path, .. } if *path == file));
        let index = match open {
            Some(index) => index,
            None => {
                let (root, full) = (run.path.clone(), format!("{}/{file}", run.path));
                let view = cx.new(|cx| FileView::new(host, root, full, window, cx));
                run.tabs.push(Tab::File { path: file, view });
                run.tabs.len() - 1
            }
        };
        run.active_tab = index;
        run.showing_changes = false;
    }

    /// How many runs need you, and whether one finished unseen.
    pub fn attention(&self, cx: &App) -> (usize, bool) {
        let states: Vec<RunState> = self.runs.iter().map(|r| r.state(cx).0).collect();
        (
            states.iter().filter(|s| **s == RunState::NeedsYou).count(),
            states.contains(&RunState::Done),
        )
    }

    pub fn select_tab(&mut self, index: usize) {
        if let Some(run) = self.runs.get_mut(self.active_run) {
            if index < run.tabs.len() {
                run.active_tab = index;
                run.showing_changes = false;
            }
        }
    }

    pub fn select_changes(&mut self) {
        if let Some(run) = self.runs.get_mut(self.active_run) {
            run.showing_changes = true;
        }
    }

    pub fn run_branch(&self, run: &Run, cx: &App) -> Option<String> {
        self.host.read(cx).branch(&run.path).map(str::to_string)
    }
}

impl Run {
    fn add_shell(&mut self, workspace: &str, colors: Colors, cx: &mut App) {
        let n = self.next_shell;
        self.next_shell += 1;
        let name = format!("shell{n}");
        let mut tab = open(&self.place, workspace, self.id, &name, None, colors, cx);
        tab.title = if n == 1 {
            "shell".into()
        } else {
            format!("shell {n}")
        };
        self.tabs.push(Tab::Terminal(tab));
        self.active_tab = self.tabs.len() - 1;
        self.showing_changes = false;
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.active_tab)
    }

    /// The run's state, from its agent's hooks, and since when.
    pub fn state(&self, cx: &App) -> (RunState, Option<Instant>) {
        let host = self.place.host.read(cx);
        let Some(session) = host.session(&self.agent.session) else {
            return (RunState::Idle, None);
        };
        if session.exited.is_some() {
            return (RunState::Idle, None);
        }
        match session.agent {
            Some((AgentState::Working, at)) => (RunState::Working, Some(at)),
            Some((AgentState::NeedsYou, at)) => (RunState::NeedsYou, Some(at)),
            Some((AgentState::Done, at)) if self.seen.is_none_or(|seen| seen < at) => {
                (RunState::Done, Some(at))
            }
            Some((AgentState::Done, at)) => (RunState::Idle, Some(at)),
            None => (RunState::Idle, None),
        }
    }
}

/// A terminal at a run's place, named by workspace folder, run and terminal,
/// so opening the app again attaches to the sessions `ridged` kept.
fn open(
    place: &Place,
    workspace: &str,
    run: u32,
    what: &str,
    command: Option<String>,
    colors: Colors,
    cx: &mut App,
) -> Terminal {
    let session = format!("{workspace}#{run}/{what}");
    let view = place.host.update(cx, |host, cx| {
        host.open_session(
            session.clone(),
            place.cwd.clone(),
            command,
            place.env.clone(),
            colors,
            cx,
        )
    });
    Terminal {
        title: what.into(),
        session,
        view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_hooks_are_one_shell_word_of_json() {
        let command = agent_command();
        let json = command
            .strip_prefix("claude --settings '")
            .and_then(|rest| rest.strip_suffix('\''))
            .unwrap();
        assert!(!json.contains('\''));
        assert!(json.contains(r#""Stop":[{"hooks":[{"type":"command","command":"\"${RIDGED:-true}\" hook done","timeout":5}]}]"#));
    }
}
