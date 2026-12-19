//! Workspaces and runs. A workspace is a host and a folder; a run is an agent
//! working there, with its terminals. For now a workspace has one run, in its
//! checkout as it is: new runs and worktrees come with the new-run dialog.

use crate::host::Host;
use gpui::{App, Entity};
use term::{Colors, TerminalView};

/// The command the agent sidebar runs, in the user's login shell.
pub const AGENT: &str = "claude";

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
            Some(AGENT.into()),
            colors,
            cx,
        );
        let mut run = Run {
            id,
            agent,
            tabs: Vec::new(),
            active_tab: 0,
            next_shell: 1,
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
