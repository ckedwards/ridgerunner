//! Workspaces and runs. A workspace is a host and a folder; a run is an agent
//! working there, with its terminals. For now a workspace has one run, in its
//! checkout as it is: new runs and worktrees come with the new-run dialog.

use crate::host::Host;
use gpui::{App, Entity};
use proto::AgentState;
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
    pub name: String,
    pub host: Entity<Host>,
    pub path: String,
    pub runs: Vec<Run>,
    pub active_run: usize,
}

pub struct Run {
    /// Unique within the workspace, and part of its sessions' names.
    pub id: u32,
    pub agent: Tab,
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
pub struct Tab {
    pub title: String,
    pub session: String,
    pub view: Entity<TerminalView>,
}

impl Workspace {
    pub fn new(host: Entity<Host>, path: String, colors: Colors, cx: &mut App) -> Self {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("/")
            .to_string();
        host.update(cx, |host, _| host.watch_branch(path.clone()));
        let mut workspace = Self {
            name,
            host,
            path,
            runs: Vec::new(),
            active_run: 0,
        };
        workspace.add_run(colors, cx);
        workspace
    }

    /// A run in the checkout as it is, with its agent and one shell.
    fn add_run(&mut self, colors: Colors, cx: &mut App) {
        let id = self.runs.iter().map(|r| r.id + 1).max().unwrap_or(1);
        let agent = open(
            &self.host,
            &self.path,
            id,
            "agent",
            Some(agent_command()),
            colors,
            cx,
        );
        let mut run = Run {
            id,
            agent,
            tabs: Vec::new(),
            active_tab: 0,
            next_shell: 1,
            seen: None,
        };
        run.add_shell(&self.host, &self.path, colors, cx);
        self.runs.push(run);
    }

    pub fn run(&self) -> &Run {
        &self.runs[self.active_run]
    }

    pub fn add_shell(&mut self, colors: Colors, cx: &mut App) {
        let run = &mut self.runs[self.active_run];
        run.add_shell(&self.host, &self.path, colors, cx);
    }

    /// Closes the run's tab at `index`, ending its shell.
    pub fn close_tab(&mut self, index: usize, cx: &mut App) {
        let run = &mut self.runs[self.active_run];
        if index >= run.tabs.len() {
            return;
        }
        let tab = run.tabs.remove(index);
        if run.active_tab >= run.tabs.len() && run.active_tab > 0 {
            run.active_tab -= 1;
        }
        self.host
            .update(cx, |host, _| host.close_session(&tab.session));
    }

    /// How many runs need you, and whether one finished unseen.
    pub fn attention(&self, cx: &App) -> (usize, bool) {
        let host = self.host.read(cx);
        let states: Vec<RunState> = self.runs.iter().map(|r| r.state(host).0).collect();
        (
            states.iter().filter(|s| **s == RunState::NeedsYou).count(),
            states.contains(&RunState::Done),
        )
    }

    pub fn select_tab(&mut self, index: usize) {
        let run = &mut self.runs[self.active_run];
        if index < run.tabs.len() {
            run.active_tab = index;
        }
    }

    pub fn branch(&self, cx: &App) -> Option<String> {
        self.host.read(cx).branch(&self.path).map(str::to_string)
    }
}

impl Run {
    fn add_shell(&mut self, host: &Entity<Host>, path: &str, colors: Colors, cx: &mut App) {
        let n = self.next_shell;
        self.next_shell += 1;
        let mut tab = open(host, path, self.id, &format!("shell{n}"), None, colors, cx);
        tab.title = if n == 1 {
            "shell".into()
        } else {
            format!("shell {n}")
        };
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.active_tab)
    }

    /// The run's state, from its agent's hooks, and since when.
    pub fn state(&self, host: &Host) -> (RunState, Option<Instant>) {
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

fn open(
    host: &Entity<Host>,
    path: &str,
    run: u32,
    what: &str,
    command: Option<String>,
    colors: Colors,
    cx: &mut App,
) -> Tab {
    // Named by folder, run and terminal, so opening the app again attaches
    // to the sessions `ridged` kept.
    let session = format!("{path}#{run}/{what}");
    let view = host.update(cx, |host, cx| {
        host.open_session(session.clone(), path.into(), command, colors, cx)
    });
    Tab {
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
