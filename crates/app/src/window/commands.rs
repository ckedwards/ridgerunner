//! The Commands tab of the agent's sidebar: the project's commands in their
//! groups over the output of the one shown, live while it runs, a `ridged`
//! session in the run's worktree, and its text once it ends, as `ridged`
//! keeps it. What's in the list, and what's said of a command that ran, is
//! worked out in `crate::commands`.

use super::*;
use crate::checks;
use crate::clipped::{self, Clipped};
use crate::commands::{self as cmds, Blocked, Command, Pane, Source};
use crate::fixes::{self, Task};
use crate::host::SessionEnded;
use crate::split::CommandsEdge;
use crate::sync::{self, Plan};
use gpui_kit::component::scroll::Scrollbar;
use proto::{CommandEntry, Record};

/// The list's height until dragged, and the least of each.
const LIST_SHARE: f32 = 0.45;
const LIST_MIN: f32 = 60.;
const OUTPUT_MIN: f32 = 80.;

/// An ended command's terminal, which nothing reads from.
struct Quiet;

impl term::Pty for Quiet {
    fn input(&self, _: &[u8]) {}
    fn resize(&self, _: u16, _: u16) {}
    fn size(&self) -> (u16, u16) {
        (80, 24)
    }
}

/// A run's sessions' prefix, which its commands are kept by.
fn prefix(ws: &Workspace, run: &Run) -> String {
    format!("{}#{}", ws.path, run.id)
}

impl Root {
    /// A run, with its workspace's id and its prefix.
    fn command_run(&mut self, ws: u64, run: u32) -> Option<(String, &mut Run)> {
        let workspace = self.workspace_by_id(ws)?;
        let path = workspace.path.clone();
        let run = workspace.runs.iter_mut().find(|r| r.id == run)?;
        Some((format!("{path}#{}", run.id), run))
    }

    /// Shows one of the sidebar's tabs, opening the sidebar: the agent
    /// focused, or the command shown if it's running.
    pub(super) fn show_pane(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspaces.get_mut(self.active) else {
            return;
        };
        let Some(run) = ws.runs.get_mut(ws.active_run) else {
            return;
        };
        if run.pane != pane {
            run.commands.seen = cmds::now();
        }
        run.pane = pane;
        let focus = match pane {
            Pane::Agent => Some(run.agent.view.focus(cx)),
            Pane::Commands => shown_terminal(run, cx).map(|v| v.read(cx).focus.clone()),
        };
        self.agent_open = true;
        self.save(cx);
        match focus {
            Some(focus) => window.focus(&focus, cx),
            None => self.focus_active(window, cx),
        }
        cx.notify();
    }

    /// Ctrl+Shift+K: shows Commands, or with it shown, closes the sidebar.
    pub(super) fn toggle_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = (self.workspace().and_then(|ws| ws.run())).map(|r| r.pane);
        match pane {
            Some(Pane::Commands) if self.agent_open => self.show_agent(false, window, cx),
            Some(_) => self.show_pane(Pane::Commands, window, cx),
            None => {}
        }
    }

    /// Asks for the shown run's commands the first time it's shown, for
    /// its tab's dot; and reads its list the first time its tab is, watching
    /// its worktree for changes to it.
    /// Whether the run on screen shows a running command in its Commands
    /// tab, whose time moves on by the second.
    pub(super) fn command_on_screen_running(&self) -> bool {
        if self.overview || !self.agent_open {
            return false;
        }
        let Some(run) =
            (self.workspaces.get(self.active)).and_then(|ws| ws.runs.get(ws.active_run))
        else {
            return false;
        };
        run.pane == Pane::Commands
            && (run.commands.shown.as_ref())
                .and_then(|s| run.commands.entry(s))
                .is_some_and(|e| e.running)
    }

    pub(super) fn load_shown_commands(&mut self, cx: &mut Context<Self>) {
        if self.overview {
            return;
        }
        let agent_open = self.agent_open;
        let Some(ws) = self.workspaces.get_mut(self.active) else {
            return;
        };
        let (ws_id, host) = (ws.id, ws.host.clone());
        let Some(run) = ws.runs.get_mut(ws.active_run) else {
            return;
        };
        let run_id = run.id;
        if !run.commands.loaded {
            run.commands.loaded = true;
            // A failure before the app opened isn't news.
            run.commands.seen = cmds::now();
            self.refresh_history(ws_id, run_id, cx);
            self.refresh_sync(ws_id, run_id, cx);
        }
        let Some((_, run)) = self.command_run(ws_id, run_id) else {
            return;
        };
        if !agent_open || run.pane != Pane::Commands || run.commands.listing {
            return;
        }
        run.commands.listing = true;
        let (path, files) = (run.path.clone(), run.changes.clone());
        let this = cx.entity().downgrade();
        // For as long as the run's files view, which is the run's.
        files.update(cx, |_, cx| {
            Host::watch(&host, path, cx, move |_, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.refresh_command_list(ws_id, run_id, cx);
                    this.refresh_sync(ws_id, run_id, cx);
                });
            })
        });
        self.refresh_command_list(ws_id, run_id, cx);
    }

    /// Reads the run's list again: its project files, on the workspace's
    /// host, where the folder is, and the user's own files, here.
    fn refresh_command_list(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let (host, checkout) = (workspace.host.clone(), workspace.path.clone());
        let Some(path) = (workspace.runs.iter().find(|r| r.id == run)).map(|r| r.path.clone())
        else {
            return;
        };
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.project_files(path.clone(), move |result, cx| {
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |this, cx| {
                    let Some((_, r)) = this.command_run(ws, run) else {
                        return;
                    };
                    match result {
                        Ok(project) => {
                            let places = [checkout.as_str(), path.as_str()];
                            r.commands.list =
                                Some(cmds::list(&project, &cmds::user_files(), &places));
                            r.commands.error = None;
                        }
                        Err(e) => r.commands.error = Some(e),
                    }
                    cx.notify();
                });
            })
        });
    }

    /// Asks `ridged` for the run's commands, where they run: what's running,
    /// how each ended, and their output.
    fn refresh_history(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some((prefix, r)) = self.command_run(ws, run) else {
            return;
        };
        let host = r.place.host.clone();
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.command_history(prefix, move |entries, cx| {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |this, cx| this.got_history(ws, run, entries, cx));
                }
            })
        });
    }

    fn got_history(
        &mut self,
        ws: u64,
        run: u32,
        mut entries: Vec<CommandEntry>,
        cx: &mut Context<Self>,
    ) {
        let colors = Theme::get(cx).terminal;
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        cmds::in_order(&mut entries);
        let host = r.place.host.clone();
        // Attached to those still running, as after a restart of the app;
        // those that ended are only text now.
        host.update(cx, |host, cx| {
            for e in &entries {
                let open = host.session(&e.session).is_some();
                if e.running && !open {
                    host.open_session(
                        e.session.clone(),
                        Vec::new(),
                        None,
                        Vec::new(),
                        true,
                        None,
                        colors,
                        cx,
                    );
                } else if !e.running && open {
                    host.forget_session(&e.session);
                }
            }
        });
        let shown_gone =
            (r.commands.shown.as_ref()).is_none_or(|s| !entries.iter().any(|e| &e.session == s));
        if shown_gone {
            r.commands.shown = entries.first().map(|e| e.session.clone());
        }
        let builtin_ended = (entries.iter()).any(|e| {
            e.key.starts_with("builtin:")
                && !e.running
                && r.commands.entry(&e.session).is_some_and(|old| old.running)
        });
        r.commands.history = entries;
        if builtin_ended {
            self.refresh_sync(ws, run, cx);
        }
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        // A command waiting on a port its holder held, now let go.
        let free = (r.commands.waiting.as_ref())
            .is_some_and(|(_, _, holder)| !r.commands.running().any(|e| &e.session == holder));
        if free && let Some((command, port, _)) = r.commands.waiting.take() {
            self.launch(ws, run, command, Some(port), cx);
        }
        self.load_ended_output(ws, run, cx);
        cx.notify();
    }

    /// Reads the shown command's output, if it has ended and isn't read.
    fn load_ended_output(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let Some(entry) = (r.commands.shown.as_ref()).and_then(|s| r.commands.entry(s)) else {
            return;
        };
        if entry.running
            || r.commands
                .ended
                .as_ref()
                .is_some_and(|(s, _)| *s == entry.session)
        {
            return;
        }
        let (session, output) = (entry.session.clone(), entry.output.clone());
        let sync = entry.key == "builtin:sync";
        let host = r.place.host.clone();
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.command_output(output, move |result, cx| {
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |this, cx| {
                    let colors = Theme::get(cx).terminal;
                    let text =
                        result.unwrap_or_else(|e| format!("Its output can't be read: {e}\n"));
                    if sync && let Some((_, r)) = this.command_run(ws, run) {
                        r.commands.sync_text = Some((session.clone(), text.clone()));
                    }
                    let view = cx.new(|cx| {
                        TerminalView::new(Arc::new(Quiet), colors, cx).expect("terminal")
                    });
                    view.update(cx, |v, cx| {
                        // Text, with no cursor: nothing types here.
                        v.feed(b"\x1b[?25l", cx);
                        v.feed(
                            cmds::dim_shown_line(&text).replace('\n', "\r\n").as_bytes(),
                            cx,
                        )
                    });
                    if let Some((_, r)) = this.command_run(ws, run)
                        && r.commands.shown.as_deref() == Some(&session)
                    {
                        r.commands.ended = Some((session, view));
                        cx.notify();
                    }
                });
            })
        });
    }

    /// A session ended: if one of a run's commands, its run reads how.
    pub(super) fn command_ended(&mut self, ev: &SessionEnded, cx: &mut Context<Self>) {
        self.command_changed(&ev.session, cx);
    }

    /// A command of a run's started or ended, as one Waxwing runs: its run
    /// reads its commands again, attaching to the new one.
    pub(super) fn command_changed(&mut self, session: &str, cx: &mut Context<Self>) {
        let Some((prefix, _)) = session.rsplit_once("/cmd-") else {
            return;
        };
        let found = (self.workspaces.iter()).find_map(|ws| {
            let run = ws.runs.iter().find(|r| prefix == self::prefix(ws, r))?;
            Some((ws.id, run.id))
        });
        if let Some((ws, run)) = found {
            self.refresh_history(ws, run, cx);
        }
    }

    /// Starts a command of the list: the others running that don't stay up
    /// are stopped, as is this one if it's running; one with a port waits on
    /// its being free, unless started `anyway`.
    fn start_command(
        &mut self,
        ws: u64,
        run: u32,
        key: &str,
        anyway: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let Some(command) = (r.commands.list.as_ref()).and_then(|l| l.get(key)).cloned() else {
            return;
        };
        r.commands.blocked = None;
        let list = r.commands.list.clone().unwrap_or_default();
        let running: Vec<(String, String, bool)> = (r.commands.running())
            .map(|e| {
                let stays = list.get(&e.key).is_some_and(|c| c.long_running);
                (e.session.clone(), e.key.clone(), stays)
            })
            .collect();
        let stopping = cmds::ended_by(&command, running.iter().map(|(_, k, s)| (k.as_str(), *s)));
        let host = r.place.host.clone();
        for (session, key, _) in &running {
            if stopping.contains(&key.as_str()) {
                host.update(cx, |h, _| h.stop_session(session));
            }
        }
        let Some(port) = command.port else {
            return self.launch(ws, run, command, None, cx);
        };
        if anyway {
            return self.launch(ws, run, command, Some(port), cx);
        }
        // A port its own earlier attempt holds is free once that has ended.
        let holder = (r.commands.running())
            .find(|e| e.key == command.key && e.port == Some(port))
            .map(|e| e.session.clone());
        if let Some(holder) = holder {
            r.commands.waiting = Some((command, port, holder));
            return cx.notify();
        }
        let this = cx.entity().downgrade();
        let next = command.next_free_port;
        host.update(cx, |host, _| {
            host.free_port(port, next, move |result, cx| {
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |this, cx| match result {
                    Ok(free) => this.launch(ws, run, command, Some(free), cx),
                    Err(_) => {
                        let Some((_, r)) = this.command_run(ws, run) else {
                            return;
                        };
                        let by = (r.commands.running())
                            .find(|e| e.port == Some(port))
                            .map(|e| e.session.clone());
                        r.commands.blocked = Some(Blocked {
                            key: command.key.clone(),
                            port,
                            by,
                            at: cmds::now(),
                        });
                        r.commands.shown = None;
                        cx.notify();
                    }
                });
            })
        });
    }

    /// Starts `command` as a session where the run's terminals are, in its
    /// folder, with `$PORT` if it has a port.
    fn launch(
        &mut self,
        ws: u64,
        run: u32,
        command: Command,
        port: Option<u16>,
        cx: &mut Context<Self>,
    ) {
        let line = cmds::with_shown_line(&cmds::in_folder(command.folder.as_deref(), &command.run));
        self.launch_line(ws, run, command, port, line, cx)
    }

    /// Starts `command` running `line`, which its `run` only names, as Sync
    /// stack's script.
    fn launch_line(
        &mut self,
        ws: u64,
        run: u32,
        command: Command,
        port: Option<u16>,
        line: String,
        cx: &mut Context<Self>,
    ) {
        let colors = Theme::get(cx).terminal;
        let Some((prefix, r)) = self.command_run(ws, run) else {
            return;
        };
        let millis = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
            .map_or(0, |d| d.as_millis());
        let session = format!("{prefix}/cmd-{millis}");
        // From the worktree's top, as the run's shells start, then into
        // its folder.
        let cwd = match r.place.container {
            Some(_) => vec![r.place.cwd.clone()],
            None => vec![r.path.clone(), r.place.cwd.clone()],
        };
        let mut env = r.place.env.clone();
        env.push((
            cmds::SHOWN_VARIABLE.into(),
            cmds::shown_line(&command.run, port),
        ));
        env.extend(command.env.iter().cloned());
        if let Some(port) = port {
            env.push(("PORT".into(), port.to_string()));
        }
        env.push((cmds::LINE_VARIABLE.into(), line));
        let record = Record {
            run: prefix,
            key: command.key.clone(),
            name: command.name.clone(),
            line: command.run.clone(),
            port,
        };
        let host = r.place.host.clone();
        host.update(cx, |host, cx| {
            host.open_session(
                session.clone(),
                cwd,
                Some(cmds::RUN_LINE.into()),
                env,
                false,
                Some(record),
                colors,
                cx,
            )
        });
        r.commands.shown = Some(session);
        r.commands.blocked = None;
        r.commands.menu = false;
        r.commands.sync_text = None;
        r.commands.sync_raw = false;
        self.refresh_history(ws, run, cx);
        cx.notify();
    }

    fn stop_command(&mut self, ws: u64, run: u32, session: &str, cx: &mut Context<Self>) {
        if let Some((_, r)) = self.command_run(ws, run) {
            r.place
                .host
                .clone()
                .update(cx, |h, _| h.stop_session(session));
        }
    }

    /// Stop that one and start this: a command whose port another of the
    /// run's holds starts with it once that one has ended.
    fn take_port(&mut self, ws: u64, run: u32, holder: String, key: &str, cx: &mut Context<Self>) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let command = (r.commands.list.as_ref()).and_then(|l| l.get(key)).cloned();
        let (Some(command), Some(blocked)) = (command, r.commands.blocked.take()) else {
            return;
        };
        r.commands.waiting = Some((command, blocked.port, holder.clone()));
        self.stop_command(ws, run, &holder, cx);
        cx.notify();
    }

    /// Asks `ridged` what Sync stack would do, for its row and its options,
    /// and how many review threads are left, for Address review comments'.
    fn refresh_sync(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        self.refresh_threads(ws, run, cx);
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(r) = workspace.runs.iter().find(|r| r.id == run) else {
            return;
        };
        let host = workspace.host.clone();
        let path = r.path.clone();
        let (trunk, branches) = {
            let h = host.read(cx);
            match h.stack(&path) {
                Some(stack) => (stack.trunk.clone(), stack.branches.clone()),
                None => match h.branch(&path) {
                    Some(branch) => (String::new(), vec![branch.to_string()]),
                    None => return,
                },
            }
        };
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.sync_state(path, trunk, branches, move |result, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some((_, r)) = this.command_run(ws, run) {
                        r.commands.sync = result.ok();
                        cx.notify();
                    }
                });
            })
        });
    }

    /// Asks how many of the run's pull request's review threads aren't
    /// resolved, when it has one open.
    pub(super) fn refresh_threads(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(r) = workspace.runs.iter().find(|r| r.id == run) else {
            return;
        };
        let Some(pr) = workspace
            .pull_request(&r.path, cx)
            .filter(|pr| pr.state == "OPEN")
        else {
            return;
        };
        let (host, path, url) = (workspace.host.clone(), r.path.clone(), pr.url.clone());
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.review_threads(path, url, move |result, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some((_, r)) = this.command_run(ws, run) {
                        r.commands.threads = result.ok();
                        cx.notify();
                    }
                });
            })
        });
    }

    /// A pull request was asked again: its review threads are counted again
    /// for the runs at `path` whose Commands tab has loaded, or that
    /// show the pull request.
    pub(super) fn pull_request_known(&mut self, ws: u64, path: &str, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let runs: Vec<u32> = (workspace.runs.iter())
            .filter(|r| r.path == path)
            .filter(|r| r.commands.loaded || r.view == View::PullRequest)
            .map(|r| r.id)
            .collect();
        for run in runs {
            self.refresh_threads(ws, run, cx);
        }
        self.know_stack_pulls(ws, path, cx);
    }

    /// The run's open pull request, as last asked.
    fn open_pull_request(&self, ws: u64, run: u32, cx: &App) -> Option<proto::PullRequest> {
        let workspace = self.workspaces.iter().find(|w| w.id == ws)?;
        let r = workspace.runs.iter().find(|r| r.id == run)?;
        workspace
            .pull_request(&r.path, cx)
            .filter(|pr| pr.state == "OPEN")
            .cloned()
    }

    /// Sync stack's plan, as `options` set it: its stack, or its branch alone,
    /// and the run's agent for a conflict.
    fn sync_plan(
        &self,
        ws: &Workspace,
        run: &Run,
        options: &sync::Options,
        cx: &App,
    ) -> Option<Plan> {
        let host = ws.host.read(cx);
        let branch = host.branch(&run.path)?.to_string();
        let stack = host.stack(&run.path);
        let fetched =
            (run.commands.sync.as_ref()).map(|s| s.trunk.trim_start_matches("origin/").to_string());
        Some(Plan {
            trunk: match stack {
                Some(s) => s.trunk.clone(),
                None => fetched
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "main".into()),
            },
            stack: stack.map(|s| s.branches.clone()),
            branch,
            whole: options.whole,
            push: options.push,
            check_clean: options.check_clean,
            agent: run.kind.separate(),
            model: options.model.clone(),
            checks: project_checks(run),
        })
    }

    /// Opens Sync stack's options in place of the output, asking what it
    /// would do and the model the run's agent has.
    pub(super) fn open_sync_options(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        r.commands.sync_options = Some(sync::Options::default());
        r.commands.fix = None;
        r.commands.menu = false;
        self.ask_agent_model(ws, run, cx);
        self.refresh_sync(ws, run, cx);
        cx.notify();
    }

    /// Asks the model the run's agent has, for a separate agent's default.
    fn ask_agent_model(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        // Waxwing's model isn't a separate agent's: Claude Code takes one.
        if r.kind == AgentKind::Waxwing {
            return;
        }
        let (host, agent, conversation) = (
            r.place.host.clone(),
            r.kind.command_name().to_string(),
            r.conversation.clone(),
        );
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.agent_model(agent, conversation, move |model, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some((_, r)) = this.command_run(ws, run) {
                        r.commands.agent_model = model;
                        cx.notify();
                    }
                });
            })
        });
    }

    /// Opens Fix CI's or Address review comments' options in place of the
    /// output, asking what they'd give the agent.
    pub(super) fn open_fix_options(
        &mut self,
        ws: u64,
        run: u32,
        task: Task,
        cx: &mut Context<Self>,
    ) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        r.commands.fix = Some(fixes::Options::new(task));
        r.commands.sync_options = None;
        r.commands.menu = false;
        self.ask_agent_model(ws, run, cx);
        match task {
            Task::Ci => {
                let Some((_, r)) = self.command_run(ws, run) else {
                    return;
                };
                r.commands.failed_checks = None;
                let (host, path) = (r.place.host.clone(), r.path.clone());
                let this = cx.entity().downgrade();
                host.update(cx, |host, _| {
                    host.failed_checks(path, move |result, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if let Some((_, r)) = this.command_run(ws, run) {
                                r.commands.failed_checks = Some(result);
                                cx.notify();
                            }
                        });
                    })
                });
            }
            Task::Review => self.refresh_threads(ws, run, cx),
        }
        cx.notify();
    }

    /// The message Fix CI's or Address review comments' agent is given,
    /// once what it needs is known.
    /// `separate` is whether a separate agent takes it, allowed only the
    /// project's checks beside git and `gh`.
    fn fix_message(
        &self,
        ws: u64,
        run: u32,
        task: Task,
        separate: bool,
        cx: &App,
    ) -> Option<String> {
        let pr = self.open_pull_request(ws, run, cx)?;
        let workspace = self.workspaces.iter().find(|w| w.id == ws)?;
        let r = workspace.runs.iter().find(|r| r.id == run)?;
        let project = project_checks(r);
        let separate = separate.then_some(r.kind.separate());
        match task {
            Task::Ci => match &r.commands.failed_checks {
                Some(Ok(checks)) if !checks.is_empty() => {
                    Some(fixes::ci_message(&pr, checks, &project, separate))
                }
                _ => None,
            },
            Task::Review => match r.commands.threads {
                Some(n) if n > 0 => Some(fixes::review_message(&pr, n, &project, separate)),
                _ => None,
            },
        }
    }

    /// Start: gives Fix CI or Address review comments to the run's agent,
    /// showing its tab, or starts a separate agent as a command of the run.
    fn start_fix(&mut self, ws: u64, run: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let Some(options) = r.commands.fix.clone() else {
            return;
        };
        let Some(message) = self.fix_message(ws, run, options.task, options.separate, cx) else {
            return;
        };
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        r.commands.fix = None;
        if !options.separate {
            r.agent.view.clone().send_message(&message, cx);
            self.show_pane(Pane::Agent, window, cx);
            return;
        }
        let model = options
            .model
            .clone()
            .or_else(|| r.commands.agent_model.clone());
        let kind = r.kind.separate();
        let agent = fixes::agent_command(kind, model.as_deref(), &project_checks(r));
        let command = Command {
            key: options.task.key().into(),
            name: options.task.name().into(),
            run: format!("{} -p, a separate agent", kind.command_name()),
            folder: None,
            env: vec![(sync::PROMPT_VARIABLE.into(), message)],
            long_running: false,
            port: None,
            next_free_port: false,
            source: Source::BuiltIn,
        };
        let script = fixes::script(kind, &agent);
        self.stop_short_lived(ws, run, cx);
        self.launch_line(ws, run, command, None, script, cx);
    }

    /// Ends the run's commands running that don't stay up, as when any
    /// command starts.
    fn stop_short_lived(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let running: Vec<String> = (r.commands.running())
            .filter(|e| {
                !(r.commands.list.as_ref())
                    .and_then(|l| l.get(&e.key))
                    .is_some_and(|c| c.long_running)
            })
            .map(|e| e.session.clone())
            .collect();
        for session in running {
            self.stop_command(ws, run, &session, cx);
        }
    }

    fn change_fix_options(
        &mut self,
        ws: u64,
        run: u32,
        change: impl FnOnce(&mut fixes::Options),
        cx: &mut Context<Self>,
    ) {
        if let Some((_, r)) = self.command_run(ws, run)
            && let Some(options) = &mut r.commands.fix
        {
            change(options);
            cx.notify();
        }
    }

    fn change_sync_options(
        &mut self,
        ws: u64,
        run: u32,
        change: impl FnOnce(&mut sync::Options),
        cx: &mut Context<Self>,
    ) {
        if let Some((_, r)) = self.command_run(ws, run)
            && let Some(options) = &mut r.commands.sync_options
        {
            change(options);
            cx.notify();
        }
    }

    /// Sync: starts Sync stack's script as a command of the run.
    fn start_sync(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let plan = {
            let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
                return;
            };
            let Some(r) = workspace.runs.iter().find(|r| r.id == run) else {
                return;
            };
            let options = r.commands.sync_options.clone().unwrap_or_default();
            self.sync_plan(workspace, r, &options, cx)
        };
        let Some(plan) = plan else { return };
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        r.commands.sync_options = None;
        r.commands.sync_plan = Some(plan.clone());
        let shown = match plan.push {
            true => format!("{}, then {}", plan.rebase(), plan.push_command()),
            false => plan.rebase(),
        };
        let command = Command {
            key: "builtin:sync".into(),
            name: plan.name().into(),
            run: shown,
            folder: None,
            env: vec![
                (sync::PROMPT_VARIABLE.into(), sync::prompt(&plan)),
                (sync::FIX_PROMPT_VARIABLE.into(), sync::fix_prompt(&plan)),
            ],
            long_running: false,
            port: None,
            next_free_port: false,
            source: Source::BuiltIn,
        };
        let script = sync::script(&plan, &sync::agent_command(&plan));
        self.stop_short_lived(ws, run, cx);
        self.launch_line(ws, run, command, None, script, cx);
    }

    /// Abort, after Sync stack's agent stopped: ends the rebase.
    fn abort_sync(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some(plan) = self.last_sync_plan(ws, run, cx) else {
            return;
        };
        let command = Command {
            key: "builtin:abort".into(),
            name: "Abort the rebase".into(),
            run: plan.abort().into(),
            folder: None,
            env: Vec::new(),
            long_running: false,
            port: None,
            next_free_port: false,
            source: Source::BuiltIn,
        };
        self.launch(ws, run, command, None, cx);
        self.refresh_sync(ws, run, cx);
    }

    /// The plan Sync stack last ran, or as it would run now, as after a
    /// restart of the app.
    fn last_sync_plan(&self, ws: u64, run: u32, cx: &App) -> Option<Plan> {
        let workspace = self.workspaces.iter().find(|w| w.id == ws)?;
        let r = workspace.runs.iter().find(|r| r.id == run)?;
        (r.commands.sync_plan.clone())
            .or_else(|| self.sync_plan(workspace, r, &sync::Options::default(), cx))
    }

    /// Hand to Claude: gives the run's agent the rebase Sync stack's agent
    /// left, at once, or once its turn ends if it's working.
    fn hand_to_agent(
        &mut self,
        ws: u64,
        run: u32,
        session: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(plan) = self.last_sync_plan(ws, run, cx) else {
            return;
        };
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let Some(output) = r.commands.entry(session).map(|e| e.output.clone()) else {
            return;
        };
        let progress = (r.commands.sync_text.as_ref())
            .filter(|(s, _)| s == session)
            .map(|(_, text)| sync::progress(text))
            .unwrap_or_default();
        let model = plan
            .model
            .clone()
            .or_else(|| r.commands.agent_model.clone());
        let message = sync::hand_over(&plan, &progress, model.as_deref(), &output);
        if r.state(cx).0 == RunState::Working {
            r.commands.hand_over = Some(message);
            return cx.notify();
        }
        r.agent.view.clone().send_message(&message, cx);
        self.show_pane(Pane::Agent, window, cx);
    }

    /// A run's agent's turn ended: the message Hand to Claude kept for it
    /// goes now.
    pub(super) fn agent_turn_ended(&mut self, w: usize, r: usize, cx: &mut Context<Self>) {
        let Some(run) = self.workspaces.get_mut(w).and_then(|ws| ws.runs.get_mut(r)) else {
            return;
        };
        if let Some(message) = run.commands.hand_over.take() {
            run.agent.view.clone().send_message(&message, cx);
            cx.notify();
        }
    }

    /// Shows an earlier command's output, from the ▾ list.
    pub(super) fn show_command(
        &mut self,
        ws: u64,
        run: u32,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        r.commands.shown = Some(session);
        r.commands.menu = false;
        r.commands.blocked = None;
        if let Some(view) = shown_terminal(r, cx) {
            window.focus(&view.read(cx).focus.clone(), cx);
        }
        self.load_ended_output(ws, run, cx);
        cx.notify();
    }

    /// Ask Claude: sends the run's agent the command, its code and where
    /// its output is, at once, and shows the agent. Waxwing, whose tools
    /// reach only the worktree, gets the end of the output itself, once read.
    fn ask_agent_about(
        &mut self,
        ws: u64,
        run: u32,
        session: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let Some(entry) = r.commands.entry(session).cloned() else {
            return;
        };
        let agent = r.agent.view.clone();
        if r.kind == AgentKind::Waxwing {
            let host = r.place.host.clone();
            host.update(cx, |host, _| {
                host.command_output(entry.output.clone(), move |result, cx| {
                    let output =
                        result.unwrap_or_else(|e| format!("(its output can't be read: {e})"));
                    if let Some(message) = cmds::ask_message_with_output(&entry, &output) {
                        agent.send_message(&message, cx);
                    }
                })
            });
        } else if let Some(message) = cmds::ask_message(&entry) {
            agent.send_message(&message, cx);
        }
        self.show_pane(Pane::Agent, window, cx);
    }

    /// The sidebar's tabs: the agent's, with its state, mark, name and, while
    /// shown, ⇄ and its time; and ▶ Commands, each with a dot while hidden:
    /// a command running or failed since looked at.
    pub(super) fn pane_tabs(
        &self,
        ws: &Workspace,
        run: &Run,
        status: String,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (state, _) = run.state(cx);
        // Showing one changes its colors and nothing else: its contents, its
        // weight and what follows stay where they are.
        let tab = |id: &'static str, shown: bool| {
            div()
                .id(id)
                .relative()
                .h_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(11.))
                .border_r_1()
                .border_color(t.border)
                .cursor_pointer()
                .text_color(if shown { t.bright } else { t.muted })
                .when(shown, |d| {
                    d.bg(t.bg).child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(t.accent),
                    )
                })
                .when(!shown, |d| d.hover(|s| s.text_color(t.bright)))
        };
        let agent_shown = run.pane == Pane::Agent;
        let (ws_id, run_id) = (ws.id, run.id);
        let agent = tab("pane-agent", agent_shown)
            .on_click(cx.listener(|this, _, window, cx| this.show_pane(Pane::Agent, window, cx)))
            .child(state_dot(t, state))
            .child(crate::look::agent_icon(run.kind, 13., t))
            .child(run.kind.short())
            .child(
                div()
                    .id("agent-kind")
                    .text_color(t.muted)
                    .rounded(px(4.))
                    .px(px(3.))
                    .hover(|s| s.bg(t.hover).text_color(t.bright))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.ask_switch_agent(ws_id, run_id, cx)
                    }))
                    .child("⇄"),
            );
        let commands_shown = run.pane == Pane::Commands;
        let commands = tab("pane-commands", commands_shown)
            .on_click(cx.listener(|this, _, window, cx| this.show_pane(Pane::Commands, window, cx)))
            .child(div().text_size(px(9.)).child("▶"))
            .child("Commands")
            .children(commands_dot(run, t));
        div()
            .h_full()
            .flex()
            .items_center()
            .child(agent)
            .child(commands)
            .child(
                div()
                    .pl(px(10.))
                    .min_w_0()
                    .child(Clipped::new(status).el("agent-status").text_color(t.muted)),
            )
    }

    /// The collapsed sidebar's strip: ⇤, then each tab as an icon with its
    /// dot, a click opening the sidebar on it.
    pub(super) fn pane_strip(&self, run: &Run, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (state, _) = run.state(cx);
        let icon = |id: &'static str| {
            div()
                .id(id)
                .relative()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover).text_color(t.bright))
        };
        let corner = |d: Div| div().absolute().top(px(1.)).right(px(1.)).child(d);
        div()
            .w(px(30.))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .pt(px(8.))
            .bg(t.chrome)
            .border_l_1()
            .border_color(t.border)
            .text_color(t.muted)
            .child(
                icon("agent-open")
                    .on_click(cx.listener(|this, _, window, cx| this.show_agent(true, window, cx)))
                    .child("⇤"),
            )
            .child(div().w(px(14.)).h(px(1.)).bg(t.border))
            .child(
                icon("strip-agent")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.show_pane(Pane::Agent, window, cx)),
                    )
                    .child(crate::look::agent_icon(run.kind, 13., t))
                    .child(corner(state_dot(t, state).size(px(6.)))),
            )
            .child(
                icon("strip-commands")
                    .on_click(
                        cx.listener(|this, _, window, cx| {
                            this.show_pane(Pane::Commands, window, cx)
                        }),
                    )
                    .child(div().text_size(px(11.)).child("▶"))
                    .children(commands_dot(run, t).map(|d| corner(d.size(px(6.))))),
            )
            .into_any_element()
    }

    /// The Commands tab: the list over the shown command's output.
    pub(super) fn commands_panel(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = &run.commands;
        let list_height = Sizes::get(cx).commands;
        let list = self.command_list(ws, run, t, cx);
        let empty = panel.list.as_ref().is_some_and(|l| l.commands.is_empty());
        // Its scrollbar beside it rather than in it, so it stays put as the
        // rows scroll, and last, so it's drawn over them.
        let scrolled = |list: Stateful<Div>| {
            div()
                .relative()
                .flex_none()
                .flex()
                .flex_col()
                .child(list.track_scroll(&panel.list_scroll).flex_1().min_h_0())
                .child(Scrollbar::vertical(&panel.list_scroll).id("command-list-scrollbar"))
        };
        let list = match (list_height, empty) {
            (Some(h), false) => scrolled(list).h(px(h)).into_any_element(),
            (None, false) => scrolled(list).h(relative(LIST_SHARE)).into_any_element(),
            // The empty list's words take what they need.
            (_, true) => list.flex_none().into_any_element(),
        };
        let mut options = (panel.sync_options.as_ref())
            .map(|o| self.sync_options_view(ws, run, o, t, cx))
            .unwrap_or_default();
        if let Some(fix) = &panel.fix {
            options.extend(self.fix_options_view(ws, run, fix, t, cx));
        }
        div()
            .id("commands")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .on_drag_move(cx.listener(|_, ev: &DragMoveEvent<CommandsEdge>, _, cx| {
                let b = ev.bounds;
                let height = f32::from(ev.event.position.y - b.top());
                let max = f32::from(b.size.height) - OUTPUT_MIN;
                Sizes::set(cx, |s| {
                    s.commands = Some(split::clamp(height, LIST_MIN, max))
                });
                cx.notify();
            }))
            .child(list)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(t.border)
                    .when(!empty, |d| {
                        d.child(
                            split::handle("commands-edge", CommandsEdge, false, t, window, cx)
                                .top(px(-3.)),
                        )
                    })
                    .child(self.command_output(ws, run, t, cx))
                    .children(panel.menu.then(|| self.earlier_commands(ws, run, t, cx))),
            )
            .children(options)
            .into_any_element()
    }

    /// A group's heading: its name in small capitals, then where its
    /// commands come from.
    fn group_heading(title: &str, source: Option<String>, t: &Theme) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .pt(px(8.))
            .pb(px(3.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.faint)
            .whitespace_nowrap()
            .child(title.to_uppercase())
            .children(source.map(|source| {
                Clipped::new(source)
                    .el(SharedString::from(format!("group-source-{title}")))
                    .font_weight(FontWeight::NORMAL)
                    .font_family(theme::mono())
            }))
    }

    fn command_list(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let panel = &run.commands;
        let (ws_id, run_id) = (ws.id, run.id);
        let mut list = div()
            .id("command-list")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .pb(px(4.))
            .text_size(px(12.5));
        let note =
            |text: String, color: Hsla| div().px(px(12.)).py(px(4.)).text_color(color).child(text);
        if let Some(error) = &panel.error {
            list = list.child(note(
                format!("The project's files can't be read: {error}"),
                t.error,
            ));
        }
        let Some(commands) = &panel.list else {
            if panel.error.is_some() {
                return list;
            }
            return list.child(note("Reading the project's commands…".into(), t.muted));
        };
        for problem in &commands.problems {
            list = list.child(note(problem.clone(), t.error));
        }
        list = list.children(self.builtin_rows(ws, run, t, cx));
        if commands.commands.is_empty() {
            return list.child(self.empty_commands(ws_id, run_id, t, cx));
        }
        let now = cmds::now();
        let shown_key = (panel.shown.as_ref())
            .and_then(|s| panel.entry(s))
            .map(|e| e.key.clone())
            .or_else(|| panel.blocked.as_ref().map(|b| b.key.clone()));
        let mut heading: Option<String> = None;
        for (i, command) in commands.commands.iter().enumerate() {
            let group = command.source.heading();
            if heading.as_ref() != Some(&group) {
                let source = match &command.source {
                    Source::BuiltIn => None,
                    Source::Repository => Some(cmds::REPOSITORY_FILE.to_string()),
                    Source::Yours(file) => Some(format!("~/.config/ridgerunner/repos/{file}")),
                    Source::Found(file) => {
                        let hidden: Vec<&str> = (commands.hidden_found.iter())
                            .filter(|(f, _)| f == file)
                            .map(|(_, name)| name.as_str())
                            .collect();
                        Some(match hidden.is_empty() {
                            true => file.clone(),
                            false => format!("{file} · {} hidden", hidden.join(", ")),
                        })
                    }
                };
                list = list.child(Self::group_heading(command.source.title(), source, t));
                heading = Some(group);
            }
            let running = panel.running().find(|e| e.key == command.key);
            let failure = cmds::last_failure(&panel.history, &command.key);
            let key = command.key.clone();
            let session = running.map(|e| e.session.clone());
            let stop = session.clone();
            let selected = shown_key.as_deref() == Some(&command.key);
            let found = matches!(command.source, Source::Found(_));
            let name = Clipped::new(command.name.clone());
            let line = Clipped::new(if found {
                String::new()
            } else {
                command.run.clone()
            });
            let row = div()
                .id(("command", i))
                .tooltip(clipped::tooltip_of(vec![name.clone(), line.clone()]))
                .group("command-row")
                .h(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(12.))
                .pr(px(10.))
                .whitespace_nowrap()
                .cursor_pointer()
                .text_color(if selected { t.bright } else { t.text })
                .when(selected, |d| d.bg(t.select))
                .when(!selected, |d| {
                    d.hover(|s| s.bg(t.hover).text_color(t.bright))
                })
                .on_click(cx.listener(move |this, _, window, cx| match &session {
                    Some(session) => this.show_command(ws_id, run_id, session.clone(), window, cx),
                    None => this.start_command(ws_id, run_id, &key, false, cx),
                }))
                .child(
                    div()
                        .w(px(12.))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .text_size(px(10.))
                        .map(|d| match running {
                            Some(_) => d.text_color(t.working).child("●"),
                            None => d
                                .text_color(t.faint)
                                .group_hover("command-row", |s| s.text_color(t.accent))
                                .child("▶"),
                        }),
                )
                .child(name.text().flex_none().max_w(relative(0.6)))
                .when(command.long_running, |d| d.child(tag("stays up", t)))
                .child(
                    line.text()
                        .flex_1()
                        .font_family(theme::mono())
                        .text_size(px(11.5))
                        .text_color(t.faint),
                )
                .children(failure.filter(|_| running.is_none()).map(|e| {
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(t.error)
                        .child(format!(
                            "✗ {} · {}",
                            cmds::how_it_ended(e),
                            cmds::ago(e.ended.unwrap_or(e.started), now)
                        ))
                }))
                .children(stop.map(|stop| {
                    div()
                        .id(("command-stop", i))
                        .flex_none()
                        .px(px(4.))
                        .rounded(px(4.))
                        .text_size(px(10.))
                        .text_color(t.error)
                        .hover(|s| s.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.stop_command(ws_id, run_id, &stop, cx)
                        }))
                        .child("■")
                }));
            list = list.child(row);
        }
        list
    }

    /// The list with nothing found and nothing configured: where commands
    /// come from, and a file to start with.
    fn empty_commands(&self, ws: u64, run: u32, t: &Theme, cx: &mut Context<Self>) -> Div {
        // A sentence laid out word by word, so it wraps as text does;
        // `code` parts in the monospace font.
        let words = |parts: &[(&'static str, bool)]| {
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(px(4.))
                .children(parts.iter().flat_map(|&(text, code)| {
                    text.split_whitespace().map(move |word| {
                        div()
                            .when(code, |d| {
                                d.font_family(theme::mono())
                                    .text_size(px(11.5))
                                    .text_color(t.text)
                            })
                            .child(word)
                    })
                }))
        };
        div()
            .px(px(16.))
            .pt(px(14.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(12.))
            .text_color(t.muted)
            .child(
                div()
                    .h(px(42.))
                    .w_full()
                    .overflow_hidden()
                    .opacity(0.35)
                    .child(crate::look::ridges(t, 3.)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.bright)
                    .child("No commands of this project's yet"),
            )
            .child(words(&[
                ("Nothing to find here: no", false),
                ("package.json, Cargo.toml, Makefile, justfile", true),
                ("or", false),
                ("mise.toml.", true),
            ]))
            .child(words(&[
                ("Add a", false),
                (".ridgerunner.yaml", true),
                (
                    "to the repository, for everyone who clones it, or a file in",
                    false,
                ),
                ("~/.config/ridgerunner/repos/", true),
                ("for you alone.", false),
            ]))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("commands-new-file")
                            .px(px(11.))
                            .py(px(4.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(t.border)
                            .text_color(t.bright)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.new_commands_file(ws, run, window, cx)
                            }))
                            .child(format!("New {}…", cmds::REPOSITORY_FILE)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.faint)
                            .child("opens it in a file tab, with a sample"),
                    ),
            )
    }

    /// New .ridgerunner.yaml: makes the file at the worktree's top with a
    /// sample, unless there's one, and opens it in a file tab.
    fn new_commands_file(
        &mut self,
        ws: u64,
        run: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = (self.workspace_by_id(ws))
            .and_then(|w| {
                Some(status_bar::Source::Run(
                    w.run_name(w.runs.iter().find(|r| r.id == run)?),
                ))
            })
            .unwrap_or(status_bar::Source::Ridgerunner);
        let Some((_, r)) = self.command_run(ws, run) else {
            return;
        };
        let (host, path) = (
            r.place.host.clone(),
            format!("{}/{}", r.path, cmds::REPOSITORY_FILE),
        );
        let this = cx.entity().downgrade();
        let window_handle = window.window_handle();
        host.update(cx, |host, _| {
            host.create_file(path, cmds::SAMPLE_FILE.into(), false, move |result, cx| {
                let _ = window_handle.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if let Err(e) = &result
                            && !e.ends_with("is there already")
                        {
                            this.tell(
                                from.clone(),
                                format!("{} wasn't made: {e}", cmds::REPOSITORY_FILE),
                            );
                            return cx.notify();
                        }
                        this.open_file(ws, run, cmds::REPOSITORY_FILE.into(), None, window, cx);
                        this.refresh_command_list(ws, run, cx);
                    });
                });
            })
        });
    }

    /// The shown command's header and output, or the card of one whose port
    /// is taken.
    fn command_output(&self, ws: &Workspace, run: &Run, t: &Theme, cx: &mut Context<Self>) -> Div {
        let panel = &run.commands;
        let (ws_id, run_id) = (ws.id, run.id);
        let header = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(8.))
            .pr(px(6.))
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .text_size(px(12.));
        // The ▾: what's shown, how it stands, and the earlier ones.
        let pick = |mark: Option<cmds::Mark>, name: String, meta: String| {
            div()
                .id("commands-earlier")
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(3.))
                .rounded(px(5.))
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(t.bright)
                .cursor_pointer()
                .when(panel.menu, |d| d.bg(t.hover))
                .hover(|s| s.bg(t.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some((_, r)) = this.command_run(ws_id, run_id) {
                        r.commands.menu = !r.commands.menu;
                        cx.notify();
                    }
                }))
                .children(mark.map(|m| mark_view(m, t)))
                .child(div().flex_none().child(name))
                .child(
                    Clipped::new(meta)
                        .el("commands-pick-meta")
                        .text_color(t.muted),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(10.))
                        .text_color(t.muted)
                        .child("▾"),
                )
        };
        if let Some(blocked) = &panel.blocked {
            let command = (panel.list.as_ref()).and_then(|l| l.get(&blocked.key));
            let name = command.map_or(blocked.key.clone(), |c| c.name.clone());
            let header = header.child(pick(
                Some(cmds::Mark::Failed),
                name.clone(),
                format!("not started · {}", cmds::clock(blocked.at)),
            ));
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(self.port_taken(ws, run, blocked, &name, t, cx));
        }
        let Some(entry) = (panel.shown.as_ref()).and_then(|s| panel.entry(s)) else {
            return div().size_full().child(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .text_size(px(12.))
                    .text_color(t.faint)
                    .child(
                        "Nothing started in this run yet. A command's output shows here: live \
                         while it runs, then as text.",
                    ),
            );
        };
        let now = cmds::now();
        let command = (panel.list.as_ref()).and_then(|l| l.get(&entry.key));
        let stays_up = command.is_some_and(|c| c.long_running);
        let meta = cmds::header_meta(entry, stays_up, command.and_then(|c| c.port), now);
        let session = entry.session.clone();
        let header_base = header;
        let button = |id: &'static str| {
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(8.))
                .py(px(3.))
                .rounded(px(5.))
                .whitespace_nowrap()
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover).text_color(t.bright))
        };
        if entry.key == "builtin:sync" {
            let p = (panel.sync_text.as_ref())
                .filter(|(s, _)| *s == entry.session)
                .map(|(_, text)| sync::progress(text))
                .unwrap_or_default();
            let in_stack = ws.host.read(cx).stack(&run.path).is_some();
            let meta = sync_meta(entry, &p, in_stack, now);
            let mut header = header_base
                .child(pick(Some(cmds::mark(entry)), entry.name.clone(), meta))
                .child(div().flex_1());
            if entry.running {
                let stop = session.clone();
                header = header.child(
                    button("commands-stop")
                        .text_color(t.error)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stop_command(ws_id, run_id, &stop, cx)
                        }))
                        .child("■ Stop"),
                );
            }
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(self.sync_body(ws, run, entry, &p, t, cx));
        }
        let mut header = header_base
            .child(pick(Some(cmds::mark(entry)), entry.name.clone(), meta))
            .child(div().flex_1());
        if entry.running {
            if let Some(port) = entry.port {
                header = header.child(
                    button("commands-port")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_page(ws_id, run_id, format!("http://localhost:{port}"), cx)
                        }))
                        .child(format!("↗ localhost:{port}")),
                );
            }
            let (stop, restart) = (session.clone(), entry.key.clone());
            header = header
                .child(
                    button("commands-stop")
                        .text_color(t.error)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stop_command(ws_id, run_id, &stop, cx)
                        }))
                        .child("■ Stop"),
                )
                .child(
                    button("commands-restart")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start_command(ws_id, run_id, &restart, false, cx)
                        }))
                        .child("↻ Restart"),
                );
        } else {
            if cmds::ask_message(entry).is_some() {
                let ask = session.clone();
                header = header.child(
                    button("commands-ask")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ask_agent_about(ws_id, run_id, &ask, window, cx)
                        }))
                        .child(crate::look::agent_icon(run.kind, 11., t))
                        .child(format!("Ask {}", run.kind.short())),
                );
            }
            let task = match entry.key.as_str() {
                "builtin:ci" => Some(Task::Ci),
                "builtin:review" => Some(Task::Review),
                _ => None,
            };
            if let Some(task) = task {
                header = header.child(
                    button("commands-again")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_fix_options(ws_id, run_id, task, cx)
                        }))
                        .child("↻ Again"),
                );
            }
            let again = entry.key.clone();
            if command.is_some() {
                header = header.child(
                    button("commands-again")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start_command(ws_id, run_id, &again, false, cx)
                        }))
                        .child("↻ Again"),
                );
            }
        }
        let body = match shown_terminal(run, cx) {
            Some(view) => div().flex_1().min_h_0().child(view),
            None => div().flex_1().min_h_0(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
    }

    /// The card of a command whose port is taken: who has it, and what to
    /// do: stop that one and start this, open the port, or start anyway.
    fn port_taken(
        &self,
        ws: &Workspace,
        run: &Run,
        blocked: &Blocked,
        name: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = &run.commands;
        let (ws_id, run_id) = (ws.id, run.id);
        let port = blocked.port;
        let now = cmds::now();
        let holder = (blocked.by.as_ref()).and_then(|s| panel.entry(s));
        let who = match holder {
            Some(e) => format!(
                "By {}, in this run, up for {}. The config says {name} listens on {port}, so it \
                 wasn't started.",
                e.name,
                cmds::length(now.saturating_sub(e.started))
            ),
            None => format!(
                "By a program that isn't one of this run's commands. The config says {name} \
                 listens on {port}, so it wasn't started."
            ),
        };
        let button = |id: &'static str, label: String| {
            div()
                .id(id)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(5.))
                .border_1()
                .border_color(t.border)
                .text_color(t.bright)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .child(label)
        };
        let (key, key2, by) = (blocked.key.clone(), blocked.key.clone(), blocked.by.clone());
        card(t, t.input)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.input)
                    .child(format!("Port {port} is taken")),
            )
            .child(div().text_color(t.text).child(who))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(by.map(|by| {
                        button("commands-stop-that", "Stop that one and start this".into())
                            .bg(t.input.opacity(0.18))
                            .border_color(t.input.opacity(0.5))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.take_port(ws_id, run_id, by.clone(), &key, cx)
                            }))
                    }))
                    .child(
                        button("commands-open-port", format!("Open localhost:{port}")).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.open_page(
                                    ws_id,
                                    run_id,
                                    format!("http://localhost:{port}"),
                                    cx,
                                )
                            }),
                        ),
                    )
                    .child(
                        button("commands-start-anyway", "Start anyway".into())
                            .border_color(gpui::transparent_black())
                            .text_color(t.muted)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_command(ws_id, run_id, &key2, true, cx)
                            })),
                    ),
            )
            .child(div().text_size(px(11.5)).text_color(t.faint).child(
                "With next_free_port: true it would start on the next free port instead. \
                         Without port: the app can't check first, and the command's own error \
                         shows.",
            ))
    }

    /// Sync stack's options open with no answer yet on what it would do:
    /// asked again, as the run's branch may not have been known when they
    /// opened.
    pub(super) fn ask_sync_state_again(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.workspaces.get(self.active) else {
            return;
        };
        let Some(r) = ws.runs.get(ws.active_run) else {
            return;
        };
        if r.commands.sync_options.is_some() && r.commands.sync.is_none() {
            let (ws_id, run_id) = (ws.id, r.id);
            self.refresh_sync(ws_id, run_id, cx);
        }
    }

    /// The shown Sync stack's output so far, read for its steps while it
    /// runs: by the second, with the header's time.
    pub(super) fn poll_sync_output(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.workspaces.get(self.active) else {
            return;
        };
        let Some(r) = ws.runs.get(ws.active_run) else {
            return;
        };
        let Some(entry) = (r.commands.shown.as_ref()).and_then(|s| r.commands.entry(s)) else {
            return;
        };
        if !entry.running || entry.key != "builtin:sync" {
            return;
        }
        let (ws_id, run_id) = (ws.id, r.id);
        let (session, output) = (entry.session.clone(), entry.output.clone());
        let host = r.place.host.clone();
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.command_output(output, move |result, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let (Ok(text), Some((_, r))) = (result, this.command_run(ws_id, run_id)) {
                        r.commands.sync_text = Some((session, text));
                        cx.notify();
                    }
                });
            })
        });
    }

    /// The Built in group: Sync stack, but where `hide:` hides it.
    fn builtin_rows(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let panel = &run.commands;
        let hidden =
            |key: &str| (panel.list.as_ref()).is_some_and(|l| l.hidden.iter().any(|h| h == key));
        let mut rows = Vec::new();
        let host = ws.host.read(cx);
        if host.branch(&run.path).is_none() {
            return rows;
        }
        let in_stack = host.stack(&run.path).is_some();
        let (ci, review) = fix_notes(ws, run, t, cx);
        if !hidden("builtin:sync") {
            let name = if in_stack {
                "Sync stack"
            } else {
                "Sync branch"
            };
            rows.push(self.builtin_row(
                ("builtin-sync", "builtin-sync-options"),
                ws.id,
                run,
                "builtin:sync",
                name.into(),
                None,
                true,
                Root::open_sync_options,
                t,
                cx,
            ));
        }
        if !hidden(Task::Ci.key()) {
            rows.push(self.builtin_row(
                ("builtin-ci", "builtin-ci-options"),
                ws.id,
                run,
                Task::Ci.key(),
                Task::Ci.name().into(),
                Some(ci),
                false,
                |this, ws, run, cx| this.open_fix_options(ws, run, Task::Ci, cx),
                t,
                cx,
            ));
        }
        if !hidden(Task::Review.key()) {
            rows.push(self.builtin_row(
                ("builtin-review", "builtin-review-options"),
                ws.id,
                run,
                Task::Review.key(),
                Task::Review.name().into(),
                Some(review),
                false,
                |this, ws, run, cx| this.open_fix_options(ws, run, Task::Review, cx),
                t,
                cx,
            ));
        }
        if !rows.is_empty() {
            rows.insert(
                0,
                Self::group_heading(Source::BuiltIn.title(), None, t).into_any_element(),
            );
        }
        rows
    }

    /// A built-in's row: ▶ (● while it runs), its name and AI, then `note`,
    /// what it has to do, or dimmed with none; its last failure, ■ while it
    /// runs, and ⋯ with `options`. A click shows it while it runs, else
    /// `open`s it.
    #[allow(clippy::too_many_arguments)]
    fn builtin_row(
        &self,
        (id, options_id): (&'static str, &'static str),
        ws_id: u64,
        run: &Run,
        key: &'static str,
        name: String,
        note: Option<(String, Hsla, bool)>,
        options: bool,
        open: fn(&mut Self, u64, u32, &mut Context<Self>),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = &run.commands;
        let run_id = run.id;
        let running = panel
            .running()
            .find(|e| e.key == key)
            .map(|e| e.session.clone());
        let failure = cmds::last_failure(&panel.history, key).filter(|_| running.is_none());
        let selected = (panel.shown.as_ref())
            .and_then(|s| panel.entry(s))
            .is_some_and(|e| e.key == key);
        let dim = note.as_ref().is_some_and(|(_, _, dim)| *dim) && running.is_none();
        let (session, stop) = (running.clone(), running.clone());
        let name = Clipped::new(name);
        let (note, color) = match note {
            Some((text, color, _)) => (Clipped::new(text), color),
            None => (Clipped::new(""), t.muted),
        };
        div()
            .id(id)
            .tooltip(clipped::tooltip_of(vec![name.clone(), note.clone()]))
            .group("command-row")
            .h(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(10.))
            .whitespace_nowrap()
            .cursor_pointer()
            .text_color(if selected { t.bright } else { t.text })
            .when(selected, |d| d.bg(t.select))
            .when(!selected, |d| {
                d.hover(|s| s.bg(t.hover).text_color(t.bright))
            })
            .on_click(cx.listener(move |this, _, window, cx| match &session {
                Some(session) => this.show_command(ws_id, run_id, session.clone(), window, cx),
                None => open(this, ws_id, run_id, cx),
            }))
            .child(play_mark(running.is_some(), t))
            .child(
                name.text()
                    .flex_none()
                    .max_w(relative(0.6))
                    .when(dim, |d| d.opacity(0.5)),
            )
            .child(ai_tag(t))
            .child(
                note.text()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(color)
                    .when(dim, |d| d.opacity(0.5)),
            )
            .children(failure.map(|e| failure_mark(e, t)))
            .children(stop.map(|stop| {
                div()
                    .id((id, 1usize))
                    .flex_none()
                    .px(px(4.))
                    .rounded(px(4.))
                    .text_size(px(10.))
                    .text_color(t.error)
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.stop_command(ws_id, run_id, &stop, cx)
                    }))
                    .child("■")
            }))
            .when(options, |d| {
                d.child(
                    div()
                        .id(options_id)
                        .flex_none()
                        .px(px(2.))
                        .text_color(t.faint)
                        .hover(|s| s.text_color(t.bright))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            open(this, ws_id, run_id, cx)
                        }))
                        .child("⋯"),
                )
            })
            .into_any_element()
    }

    /// Sync stack's options, a popover under its row: whether it's needed,
    /// the whole stack or this branch, the model for a conflict, and Push
    /// after. A click beside it closes it.
    fn sync_options_view(
        &self,
        ws: &Workspace,
        run: &Run,
        options: &sync::Options,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (ws_id, run_id) = (ws.id, run.id);
        let host = ws.host.read(cx);
        let stack = host.stack(&run.path).map(|s| s.branches.clone());
        let name = if stack.is_some() {
            "Sync stack"
        } else {
            "Sync branch"
        };
        let close = move |this: &mut Self, cx: &mut Context<Self>| {
            if let Some((_, r)) = this.command_run(ws_id, run_id) {
                r.commands.sync_options = None;
                cx.notify();
            }
        };
        let need = match &run.commands.sync {
            None => div().text_color(t.muted).child("Looking…"),
            Some(state) => match sync::need(state, stack.as_deref().unwrap_or(&[])) {
                Some(text) => div().text_color(t.input).child(text),
                None => div().text_color(t.muted).child("Up to date."),
            },
        };
        let mut pop = popover(t)
            .id("sync-options")
            .top(px(54.))
            .left(px(12.))
            .w(px(300.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.bright)
                    .child(name),
            )
            .child(need.text_size(px(11.5)));
        if stack.is_some() {
            pop = pop.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        radio("sync-whole", "Whole stack", options.whole, t).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.change_sync_options(ws_id, run_id, |o| o.whole = true, cx)
                            },
                        )),
                    )
                    .child(
                        radio("sync-mine", "This branch", !options.whole, t).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.change_sync_options(ws_id, run_id, |o| o.whole = false, cx)
                            },
                        )),
                    ),
            );
        }
        pop = pop
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.muted)
                            .child("On a conflict"),
                    )
                    .child(self.model_select(
                        "sync-model",
                        ws_id,
                        run,
                        &options.model,
                        options.models_open,
                        |this, ws, run, cx| {
                            this.change_sync_options(
                                ws,
                                run,
                                |o| o.models_open = !o.models_open,
                                cx,
                            )
                        },
                        |this, ws, run, model, cx| {
                            this.change_sync_options(
                                ws,
                                run,
                                |o| {
                                    o.model = model;
                                    o.models_open = false;
                                },
                                cx,
                            )
                        },
                        t,
                        cx,
                    )),
            )
            .child(
                checkbox("sync-push", "Push after", options.push, t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.change_sync_options(ws_id, run_id, |o| o.push = !o.push, cx)
                    },
                )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        checkbox(
                            "sync-check-clean",
                            "Check a clean rebase too",
                            options.check_clean,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.change_sync_options(
                                ws_id,
                                run_id,
                                |o| o.check_clean = !o.check_clean,
                                cx,
                            )
                        })),
                    )
                    .child(
                        div()
                            .pl(px(19.))
                            .text_size(px(11.))
                            .text_color(t.muted)
                            .child(match project_checks(run).is_empty() {
                                true => "The project has no build, lint or test commands to run."
                                    .to_string(),
                                false => "Runs the build, lint and tests even with no conflict, \
                                          before the push; slower."
                                    .to_string(),
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("sync-cancel", "Cancel", t)
                            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                    )
                    .child(primary(button("sync-go", "Sync", t), t).on_click(
                        cx.listener(move |this, _, _, cx| this.start_sync(ws_id, run_id, cx)),
                    )),
            );
        vec![
            backdrop("sync-options-backdrop")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| close(this, cx)),
                )
                .into_any_element(),
            pop.into_any_element(),
        ]
    }

    /// A separate agent's model: the run's agent's, named, or another, from a
    /// menu under it. `toggle` opens and closes the menu; `pick` chooses.
    #[allow(clippy::too_many_arguments)]
    fn model_select(
        &self,
        id: &'static str,
        ws_id: u64,
        run: &Run,
        chosen: &Option<String>,
        open: bool,
        toggle: fn(&mut Self, u64, u32, &mut Context<Self>),
        pick: fn(&mut Self, u64, u32, Option<String>, &mut Context<Self>),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let run_id = run.id;
        let run_model = run.commands.agent_model.as_deref();
        let label = |model: &Option<String>| match model {
            None => (
                run_model.map_or("The run's model".into(), sync::model_name),
                run_model.map(|_| "as the run's"),
            ),
            Some(m) => (sync::model_name(m), None),
        };
        let (name, note) = label(chosen);
        let select = div()
            .id(id)
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .bg(t.bg)
            .border_1()
            .border_color(if open { t.accent } else { t.border })
            .rounded(px(6.))
            .text_color(t.bright)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| toggle(this, ws_id, run_id, cx)))
            .child(crate::look::agent_icon(run.kind, 11., t))
            .child(name)
            .children(note.map(|n| div().text_size(px(11.5)).text_color(t.muted).child(n)))
            .child(
                div()
                    .ml_auto()
                    .text_size(px(10.))
                    .text_color(t.muted)
                    .child("▾"),
            );
        let menu = open.then(|| {
            let mut menu = div()
                .id((id, 0usize))
                .absolute()
                .top(px(33.))
                .left_0()
                .right_0()
                .occlude()
                .p(px(4.))
                .flex()
                .flex_col()
                .bg(t.raised)
                .border_1()
                .border_color(t.border)
                .rounded(px(8.))
                .shadow_lg();
            for (i, model) in sync::model_choices(run.kind, run_model)
                .into_iter()
                .enumerate()
            {
                let on = *chosen == model;
                let (name, note) = label(&model);
                menu = menu.child(
                    div()
                        .id((id, i + 1))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(9.))
                        .py(px(5.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .when(on, |d| d.bg(t.hover).text_color(t.bright))
                        .hover(|s| s.bg(t.hover).text_color(t.bright))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            pick(this, ws_id, run_id, model.clone(), cx)
                        }))
                        .child(div().w(px(10.)).child(if on { "✓" } else { "" }))
                        .child(name)
                        .children(note.map(|n| {
                            div()
                                .ml_auto()
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child(n)
                        })),
                );
            }
            menu
        });
        // Deferred, so it paints over what comes after it in the popover.
        div()
            .relative()
            .child(select)
            .children(menu.map(|menu| gpui::deferred(menu).with_priority(1)))
    }

    /// Where a built-in's popover opens: under its row, the `key`'s place
    /// among those shown.
    fn builtin_top(run: &Run, key: &str) -> Pixels {
        let hidden = |key: &str| {
            (run.commands.list.as_ref()).is_some_and(|l| l.hidden.iter().any(|h| h == key))
        };
        let place = ["builtin:sync", Task::Ci.key(), Task::Review.key()]
            .iter()
            .filter(|k| !hidden(k))
            .position(|k| *k == key)
            .unwrap_or(0);
        px(54. + 26. * place as f32)
    }

    /// Fix CI's or Address review comments' options, a popover under its
    /// row: what the agent is given, and who takes it, with a model for a
    /// separate agent. A click beside it closes it.
    fn fix_options_view(
        &self,
        ws: &Workspace,
        run: &Run,
        options: &fixes::Options,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (ws_id, run_id) = (ws.id, run.id);
        let task = options.task;
        let close = move |this: &mut Self, cx: &mut Context<Self>| {
            if let Some((_, r)) = this.command_run(ws_id, run_id) {
                r.commands.fix = None;
                cx.notify();
            }
        };
        let pr = ws
            .pull_request(&run.path, cx)
            .filter(|pr| pr.state == "OPEN")
            .cloned();
        let muted = |text: String| div().text_color(t.muted).child(text);
        let link =
            |id: &'static str, text: &'static str, url: String| {
                div()
                    .id(id)
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.bright))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_page(ws_id, run_id, url.clone(), cx)
                    }))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(text)
                    // Apart from the words: from a fallback font, it would
                    // lower their baseline off the count's.
                    .child(div().child("↗"))
            };
        // Centered, each part its own line of text.
        let words = |parts: Vec<AnyElement>| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(4.))
                .children(parts)
        };
        let mut what = div().flex().flex_col().gap(px(4.));
        match (&pr, task) {
            (None, _) => what = what.child(muted("This branch has no open pull request.".into())),
            (Some(pr), Task::Ci) => match &run.commands.failed_checks {
                None => what = what.child(muted("Reading the failing jobs' logs…".into())),
                Some(Err(e)) => what = what.child(div().text_color(t.error).child(e.clone())),
                Some(Ok(checks)) if checks.is_empty() && pr.cancelled > 0 => {
                    what = what.child(muted(format!(
                        "{}, with nothing to fix. Run them again on GitHub.",
                        cancelled_say(pr)
                    )))
                }
                Some(Ok(checks)) if checks.is_empty() => {
                    what = what.child(muted(format!(
                        "No checks are failing on #{} now.",
                        pr.number
                    )))
                }
                Some(Ok(checks)) => {
                    let count = match checks.len() {
                        1 => format!("1 check failing on #{} ·", pr.number),
                        n => format!("{n} checks failing on #{} ·", pr.number),
                    };
                    what = what.child(words(vec![
                        div().child(count).into_any_element(),
                        link(
                            "fix-checks",
                            "see them on GitHub",
                            format!("{}/checks", pr.url),
                        )
                        .into_any_element(),
                    ]));
                    for check in checks {
                        let name = match check.workflow.as_str() {
                            "" => check.name.clone(),
                            workflow => format!("{workflow} / {}", check.name),
                        };
                        what = what.child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .child(div().text_color(t.error).child(format!("✗ {name}")))
                                .when(check.log.is_empty(), |d| {
                                    d.child(
                                        div().text_color(t.muted).child("no log, only its page"),
                                    )
                                }),
                        );
                    }
                    what =
                        what.child(div().text_size(px(11.5)).text_color(t.muted).child(format!(
                            "The agent is given each log's last {} lines.",
                            proto::LOG_LINES
                        )));
                }
            },
            (Some(pr), Task::Review) => match run.commands.threads {
                None => what = what.child(muted("Counting the review threads…".into())),
                Some(0) => {
                    what = what.child(muted(format!(
                        "Every review thread on #{} is resolved.",
                        pr.number
                    )))
                }
                Some(n) => {
                    let count = match n {
                        1 => format!("1 unresolved thread on #{} ·", pr.number),
                        n => format!("{n} unresolved threads on #{} ·", pr.number),
                    };
                    what = what.child(words(vec![
                        div().child(count).into_any_element(),
                        link("fix-read", "read them on GitHub", pr.url.clone()).into_any_element(),
                    ]));
                }
            },
        }
        let agent = run.kind.short();
        let mut who = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(t.muted)
                    .child(match task {
                        Task::Ci => "Who takes it",
                        Task::Review => "Who takes them",
                    }),
            )
            .child(
                radio(
                    "fix-run",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(crate::look::agent_icon(run.kind, 11., t))
                        .child(format!("{agent}, the run's agent")),
                    !options.separate,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_fix_options(ws_id, run_id, |o| o.separate = false, cx)
                })),
            )
            .child(
                radio("fix-separate", "A separate agent", options.separate, t).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change_fix_options(ws_id, run_id, |o| o.separate = true, cx)
                    }),
                ),
            );
        if options.separate {
            who = who.child(self.model_select(
                "fix-model",
                ws_id,
                run,
                &options.model,
                options.models_open,
                |this, ws, run, cx| {
                    this.change_fix_options(ws, run, |o| o.models_open = !o.models_open, cx)
                },
                |this, ws, run, model, cx| {
                    this.change_fix_options(
                        ws,
                        run,
                        |o| {
                            o.model = model;
                            o.models_open = false;
                        },
                        cx,
                    )
                },
                t,
                cx,
            ));
        }
        let ready = self.fix_message(ws_id, run_id, task, false, cx).is_some();
        let go = primary(
            button(
                "fix-go",
                match options.separate {
                    true => "Start".to_string(),
                    false => format!("Send to {agent}"),
                },
                t,
            ),
            t,
        );
        let go = match ready {
            true => go.on_click(
                cx.listener(move |this, _, window, cx| this.start_fix(ws_id, run_id, window, cx)),
            ),
            false => go.opacity(0.5).cursor_default(),
        };
        let pop = popover(t)
            .id("fix-options")
            .top(Self::builtin_top(run, task.key()))
            .left(px(12.))
            .w(px(320.))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.bright)
                    .child(task.name()),
            )
            .child(what)
            .child(who)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("fix-cancel", "Cancel", t)
                            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                    )
                    .child(go),
            );
        vec![
            backdrop("fix-options-backdrop")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| close(this, cx)),
                )
                .into_any_element(),
            pop.into_any_element(),
        ]
    }

    /// Sync stack's steps so far, from its output: the plain step, the
    /// agent's with what it did, and the push.
    fn sync_steps(&self, entry: &CommandEntry, p: &sync::Progress, now: u64, t: &Theme) -> Div {
        let row = |mark: cmds::Mark, text: Div| {
            div()
                .flex()
                .gap(px(8.))
                .items_start()
                .child(
                    div()
                        .w(px(14.))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .child(mark_view(mark, t)),
                )
                .child(text.flex_1().min_w_0())
        };
        let code = |text: &str| {
            div()
                .flex_none()
                .font_family(theme::mono())
                .text_size(px(11.5))
                .text_color(t.bright)
                .child(text.to_string())
        };
        let words = |parts: Vec<Div>| {
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(px(5.))
                .children(parts)
        };
        let muted = |text: String| div().text_color(t.muted).child(text);
        let took = cmds::length(entry.ended.unwrap_or(now).saturating_sub(entry.started));
        let mut steps = div()
            .flex_none()
            .px(px(12.))
            .pt(px(8.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(px(12.5))
            .border_b_1()
            .border_color(t.border);
        if let Some(plain) = &p.plain {
            let (mark, tail) = match &p.stopped_at {
                Some((at, _)) => (
                    cmds::Mark::Failed,
                    format!("· stopped on a conflict at {at}"),
                ),
                None if p.no_conflict => (
                    cmds::Mark::Failed,
                    "· failed, with no conflict to resolve".into(),
                ),
                None if !p.clean_checks.is_empty() => (cmds::Mark::Done, "· no conflicts".into()),
                None if entry.running && p.push.is_none() => {
                    (cmds::Mark::Running, format!("· {took}"))
                }
                None if entry.stopped && p.push.is_none() => {
                    (cmds::Mark::Stopped, "· stopped".into())
                }
                // It stopped after the rebase, before the push.
                None if !p.kept.is_empty() => (cmds::Mark::Done, "· no conflicts".into()),
                None if p.push.is_none() && !p.synced => (cmds::Mark::Failed, String::new()),
                None => (cmds::Mark::Done, "· no conflicts".into()),
            };
            steps = steps.child(row(
                mark,
                words(vec![div().child("Sync"), code(plain), muted(tail)]),
            ));
        }
        for (command, passed) in &p.clean_checks {
            let mark = match passed {
                Some(true) => cmds::Mark::Done,
                Some(false) => cmds::Mark::Failed,
                None if entry.running => cmds::Mark::Running,
                None if entry.stopped => cmds::Mark::Stopped,
                None => cmds::Mark::Failed,
            };
            let tail = match passed {
                Some(false) => muted("· failed".into()),
                None if entry.running => muted("· checking".into()),
                _ => div(),
            };
            steps = steps.child(row(
                mark,
                words(vec![div().child("Check"), code(command), tail]),
            ));
        }
        if let Some(agent) = &p.agent {
            let going = agent.to.is_none() && entry.running;
            let mark = match () {
                _ if going => cmds::Mark::Running,
                _ if entry.stopped && agent.to.is_none() => cmds::Mark::Stopped,
                _ if p.left.is_some() || p.not_done.is_some() || agent.stopped.is_some() => {
                    cmds::Mark::Failed
                }
                _ => cmds::Mark::Done,
            };
            let seconds = agent.seconds().or_else(|| {
                let from = sync::clock_seconds(agent.from.as_deref()?)?;
                let at = cmds::day_seconds(now)?;
                going.then_some((at + 86_400 - from) % 86_400)
            });
            let model = agent.model.as_deref().map(sync::model_name);
            // Once it runs a check, which can take minutes, it says so.
            let task = match (agent.fixing, agent.checking()) {
                (true, _) => "fixes what the rebase broke",
                (false, true) => "resolves it and runs the checks",
                (false, false) => "resolves it",
            };
            let mut what = vec![div().child(match model {
                Some(model) => format!("{} · {model} {task}", agent.name),
                None => format!("{} {task}", agent.name),
            })];
            if let Some(s) = seconds {
                what.push(muted(format!("· {}", cmds::length(u64::from(s)))));
            }
            steps = steps.child(row(mark, words(what)));
            let last = agent.steps.len().saturating_sub(1);
            for (i, step) in agent.steps.iter().enumerate() {
                let live = going && i == last;
                steps = steps.child(
                    div()
                        .pl(px(22.))
                        .flex()
                        .gap(px(6.))
                        .font_family(theme::mono())
                        .text_size(px(11.5))
                        .line_height(relative(1.5))
                        .text_color(t.muted)
                        .child(
                            div()
                                .flex_none()
                                .text_color(if live { t.working } else { t.done })
                                .child("●"),
                        )
                        .child(div().min_w_0().child(step.clone()))
                        .when(live && sync::is_check_step(step), |d| {
                            d.child(div().flex_none().child("· checking"))
                        }),
                );
            }
        }
        if let Some(push) = &p.push {
            let mark = match () {
                _ if p.synced => cmds::Mark::Done,
                _ if entry.running => cmds::Mark::Running,
                _ if entry.stopped => cmds::Mark::Stopped,
                _ => cmds::Mark::Failed,
            };
            steps = steps.child(row(mark, words(vec![div().child("Push"), code(push)])));
        }
        steps
    }

    /// Sync stack's output: its steps, the plain step's own output while it
    /// runs, then how it ended as a card; its whole output under ⌄, in
    /// their place, so it scrolls alone rather than in them.
    fn sync_body(
        &self,
        ws: &Workspace,
        run: &Run,
        entry: &CommandEntry,
        p: &sync::Progress,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (ws_id, run_id) = (ws.id, run.id);
        let now = cmds::now();
        // None yet while it looks on the remote, nor when it stopped there.
        let steps = (p.plain.is_some()).then(|| self.sync_steps(entry, p, now, t));
        let terminal = shown_terminal(run, cx);
        if entry.running && p.agent.is_none() {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .children(steps)
                .child(div().flex_1().min_h_0().children(terminal))
                .into_any_element();
        }
        let raw = run.commands.sync_raw;
        let toggle = div()
            .id("sync-raw")
            .px(px(12.))
            .py(px(6.))
            .text_size(px(11.5))
            .text_color(t.muted)
            .cursor_pointer()
            .hover(|s| s.text_color(t.bright))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some((_, r)) = this.command_run(ws_id, run_id) {
                    r.commands.sync_raw = !r.commands.sync_raw;
                    cx.notify();
                }
            }))
            .child(match (raw, entry.running) {
                (true, _) => "⌃ Hide its whole output",
                (false, true) => "Its steps, from the agent's stream of events. ⌄ Its whole output",
                (false, false) => "⌄ Its whole output",
            });
        if raw {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(toggle.flex_none().border_b_1().border_color(t.border))
                .child(div().flex_1().min_h_0().children(terminal))
                .into_any_element();
        }
        let body = div()
            .id("sync-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&run.commands.sync_scroll)
            .flex()
            .flex_col()
            .children(steps)
            .children(self.sync_card(ws, run, entry, p, t, cx))
            .child(toggle);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body)
            .child(Scrollbar::vertical(&run.commands.sync_scroll).id("sync-body-scrollbar"))
            .into_any_element()
    }

    /// How Sync stack ended: synced, with what was resolved and the undo; its agent stopped, with why, what's left and
    /// Hand to Claude; stopped before it deleted commits that are only on the
    /// remote, with how to bring them in; or failed otherwise.
    fn sync_card(
        &self,
        ws: &Workspace,
        run: &Run,
        entry: &CommandEntry,
        p: &sync::Progress,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if entry.running || entry.stopped {
            return None;
        }
        let (ws_id, run_id) = (ws.id, run.id);
        let host = ws.host.read(cx);
        let in_stack = host.stack(&run.path).is_some();
        let branch = host.branch(&run.path).unwrap_or("the branch").to_string();
        let agent = run.kind.short();
        let title = |text: String, color: Hsla| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(text)
        };
        let note = |text: String| div().text_size(px(11.5)).text_color(t.muted).child(text);
        let conflicts = (p.stopped_at.as_ref()).map_or_else(Vec::new, |s| s.1.clone());
        let plan_checks =
            (self.last_sync_plan(ws_id, run_id, cx)).map_or_else(Vec::new, |p| p.checks);
        match entry.code {
            Some(0) => {
                let mut facts: Vec<(bool, String)> = Vec::new();
                if let Some(stack) = host.stack(&run.path) {
                    facts.push((
                        true,
                        format!("{} branches on {}", stack.branches.len(), stack.trunk),
                    ));
                }
                match (p.push.is_some(), in_stack) {
                    (true, true) => {
                        facts.push((true, "Pushed".into()));
                        facts.push((true, "The pull requests updated".into()));
                    }
                    (true, false) => facts.push((true, "Pushed".into())),
                    (false, _) => facts.push((false, "Not pushed".into())),
                }
                Some(
                    card(t, t.done)
                        .child(title(
                            match in_stack {
                                true => "Synced the stack".into(),
                                false => format!("Synced {branch}"),
                            },
                            t.done,
                        ))
                        .child(resolved(p, &conflicts, t))
                        .children(checked(p, &plan_checks, t))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(14.))
                                .gap_y(px(2.))
                                .text_size(px(12.))
                                .text_color(t.muted)
                                .children(facts.into_iter().map(|(done, fact)| {
                                    div()
                                        .flex()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .text_color(if done { t.done } else { t.muted })
                                                .child(if done { "✓" } else { "–" }),
                                        )
                                        .child(fact)
                                })),
                        )
                        .when_some(undo_button(p, t), |d, undo| {
                            d.child(div().flex().child(undo))
                                .child(note(match p.undo.len() > 1 {
                                    true => "Undo copies the commands that set each branch back \
                                         where it was."
                                        .into(),
                                    false => "Undo copies the command that sets the branch back \
                                          where it was."
                                        .into(),
                                }))
                        }),
                )
            }
            Some(sync::STOPPED) => {
                let name = p.agent.as_ref().map_or(agent, |a| a.name.as_str());
                let last_words = (p.agent.as_ref()).and_then(sync::AgentPart::last_words);
                let fixing = p.agent.as_ref().is_some_and(|a| a.fixing);
                let (heading, why) = match &p.checks_stopped {
                    // What fails is listed, from its report.
                    Some(failing) if !failing.is_empty() && fixing => (
                        format!("The rebase broke the checks, and {name} couldn't fix them"),
                        None,
                    ),
                    Some(failing) if !failing.is_empty() => (
                        format!("{name} resolved the conflicts, but the checks fail"),
                        None,
                    ),
                    Some(_) => (
                        format!("{name} didn't say how the checks went"),
                        last_words.map(|w| format!("What {name} said last: {w}")),
                    ),
                    None => (
                        format!("{name} couldn't finish the rebase"),
                        last_words.map(|w| format!("{name} stopped: {w}")),
                    ),
                };
                let left = match (&p.left, &p.not_done) {
                    _ if p.checks_stopped.is_some() => {
                        "The rebase is done, and nothing was pushed.".to_string()
                    }
                    (Some((at, still)), _) => {
                        let resolved: Vec<&str> = (conflicts.iter())
                            .filter(|f| !still.contains(f))
                            .map(String::as_str)
                            .collect();
                        let mut text = format!("The rebase is paused at {at}");
                        match still.len() {
                            0 => {}
                            1 => text.push_str(&format!(": {} still conflicts", still[0])),
                            _ => text.push_str(&format!(": {} still conflict", still.join(", "))),
                        }
                        match resolved.len() {
                            0 => {}
                            1 => text.push_str(&format!("; {} is resolved and added", resolved[0])),
                            _ => text.push_str(&format!(
                                "; {} are resolved and added",
                                resolved.join(", ")
                            )),
                        }
                        text + "."
                    }
                    (None, Some(why)) => format!("No rebase is going: {why}."),
                    (None, None) => "The rebase isn't done.".into(),
                };
                let working = run.state(cx).0 == RunState::Working;
                let waiting = run.commands.hand_over.is_some();
                let hand = entry.session.clone();
                let label = match (waiting, working) {
                    (true, _) => format!("Waiting for {agent}'s turn to end"),
                    (false, true) => format!("Hand to {agent} when it's done"),
                    (false, false) => format!("Hand to {agent}"),
                };
                let plan = self.last_sync_plan(ws_id, run_id, cx);
                let abort = plan.as_ref().map(|p| p.abort().to_string());
                Some(
                    card(t, t.error)
                        .child(title(heading, t.error))
                        .children(why.map(|w| div().child(w)))
                        .children(
                            (p.checks_stopped.as_ref())
                                .filter(|f| !f.is_empty())
                                .and_then(|_| checked(p, &plan_checks, t)),
                        )
                        .child(div().child(left))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .child(
                                    primary(button("sync-hand", label, t), t)
                                        .when(waiting, |d| d.opacity(0.6))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if !waiting {
                                                this.hand_to_agent(ws_id, run_id, &hand, window, cx)
                                            }
                                        })),
                                )
                                // With the rebase done, there's none to abort, and Undo
                                // sets the branches back.
                                .when_some(
                                    undo_button(p, t).filter(|_| p.checks_stopped.is_some()),
                                    |d, undo| d.child(undo),
                                )
                                .when_some(abort.filter(|_| p.left.is_some()), |d, abort| {
                                    d.child(
                                        button("sync-abort", "Abort:", t)
                                            .child(copy_chip(abort, t))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.abort_sync(ws_id, run_id, cx)
                                            })),
                                    )
                                })
                                .child(button("sync-shell", "Open a shell here", t).on_click(
                                    cx.listener(|this, _, window, cx| this.new_shell(window, cx)),
                                )),
                        )
                        .child(note(match working {
                            true => format!(
                                "Hand to {agent} sends the run's agent the conflict, the files, \
                                 what was tried and why it stopped, and shows its tab. With \
                                 {agent} working, it waits for its turn to end."
                            ),
                            false => format!(
                                "Hand to {agent} sends the run's agent the conflict, the files, \
                                 what was tried and why it stopped, and shows its tab."
                            ),
                        })),
                )
            }
            Some(sync::KEPT) => {
                let remote = p.kept_on.as_deref().unwrap_or("origin");
                let count: usize = p.kept.iter().map(|k| k.commits.len()).sum();
                let plan = self.last_sync_plan(ws_id, run_id, cx);
                let (commits, them) = match count {
                    1 => ("1 commit that's".to_string(), "it"),
                    n => (format!("{n} commits that are"), "them"),
                };
                let branches = p.kept.iter().map(|kept| {
                    let command = kept.bring_in.clone();
                    div()
                        .id(SharedString::from(format!("sync-kept-{}", kept.branch)))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(kept.branch.clone()),
                        )
                        .children(kept.commits.iter().map(|c| div().child(c.clone())))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                // It wraps, as a long branch's name is in it twice.
                                .child(copy_chip(command.clone(), t).min_w_0())
                                .child(button("sync-bring", "Copy", t).flex_none().on_click(
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            command.clone(),
                                        ))
                                    },
                                )),
                        )
                });
                let state = match p.plain {
                    None => "Nothing was changed here.",
                    Some(_) => "The rebase is done, but not this push.",
                };
                Some(
                    card(t, t.error)
                        .child(title(
                            format!("Stopped, to keep {commits} only on {remote}"),
                            t.error,
                        ))
                        .child(div().child(format!(
                            "The push would delete {them}: {remote} has {them}, and the branch \
                             here never did. {state}"
                        )))
                        .children(branches)
                        .child(div().child(format!(
                            "Run the command to bring {them} into the branch, then sync again."
                        )))
                        .children(plan.map(|plan| {
                            div().text_size(px(11.5)).text_color(t.muted).child(code_spans(
                                &format!(
                                    "If you don't want {them}, `{}` replaces {them} with what's \
                                     here.",
                                    plan.push_command()
                                ),
                                t,
                            ))
                        })),
                )
            }
            code => {
                let why = match (p.no_conflict, &p.push) {
                    (true, _) => "It stopped with no conflict to resolve: its whole output, \
                                  below, says why."
                        .to_string(),
                    (false, Some(push)) => {
                        format!(
                            "The rebase is done, but `{push}` failed: its whole output, below, says why."
                        )
                    }
                    _ => "Its whole output, below, says why.".to_string(),
                };
                Some(
                    card(t, t.error)
                        .child(title(
                            match code {
                                Some(code) => format!("{} failed, with exit {code}", entry.name),
                                None => format!("{} ended", entry.name),
                            },
                            t.error,
                        ))
                        .child(div().child(why)),
                )
            }
        }
    }

    /// The ▾ list: the run's commands, those running first, then the newest
    /// by when each was started.
    fn earlier_commands(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (ws_id, run_id) = (ws.id, run.id);
        let now = cmds::now();
        let mut menu = div()
            .id("commands-menu")
            .max_h(px(360.))
            .overflow_y_scroll()
            .track_scroll(&run.commands.menu_scroll)
            .flex()
            .flex_col()
            .p(px(4.))
            .child(
                div()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(2.))
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(format!(
                        "The last {} commands, newest first",
                        proto::KEPT_COMMANDS
                    )),
            );
        if run.commands.history.is_empty() {
            menu = menu.child(
                div()
                    .px(px(8.))
                    .py(px(4.))
                    .text_color(t.muted)
                    .child("None yet."),
            );
        }
        let list = run.commands.list.as_ref();
        for (i, e) in run.commands.history.iter().enumerate() {
            let session = e.session.clone();
            let shown = run.commands.shown.as_deref() == Some(&e.session);
            let stays_up = (list.and_then(|l| l.get(&e.key))).is_some_and(|c| c.long_running);
            menu = menu.child(
                div()
                    .id(("earlier", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .text_color(t.text)
                    .when(shown, |d| d.bg(t.hover).text_color(t.bright))
                    .hover(|s| s.bg(t.hover).text_color(t.bright))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_command(ws_id, run_id, session.clone(), window, cx)
                    }))
                    .child(
                        div()
                            .w(px(12.))
                            .flex_none()
                            .child(mark_view(cmds::mark(e), t)),
                    )
                    .child(
                        Clipped::new(e.name.clone())
                            .el(("earlier-name", i))
                            .flex_1(),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.5))
                            .text_color(t.muted)
                            .child(cmds::earlier_meta(e, stays_up, now)),
                    ),
            );
        }
        div()
            .id("commands-menu-box")
            .absolute()
            .top(px(32.))
            .left(px(8.))
            .right(px(8.))
            .max_w(px(560.))
            .occlude()
            .flex()
            .flex_col()
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(8.))
            .shadow_lg()
            .overflow_hidden()
            .text_size(px(12.5))
            .child(menu)
            .child(Scrollbar::vertical(&run.commands.menu_scroll).id("commands-menu-scrollbar"))
            .into_any_element()
    }
}

/// How many of a pull request's checks were cancelled.
fn cancelled_say(pr: &proto::PullRequest) -> String {
    match pr.cancelled {
        1 => format!("1 check cancelled on #{}", pr.number),
        n => format!("{n} checks cancelled on #{}", pr.number),
    }
}

/// What Fix CI's and Address review comments' rows say: the failing checks
/// or the unresolved threads of the open pull request, or, dimmed, that
/// there are none, or no pull request.
fn fix_notes(
    ws: &Workspace,
    run: &Run,
    t: &Theme,
    cx: &App,
) -> ((String, Hsla, bool), (String, Hsla, bool)) {
    let Some(pr) = ws
        .pull_request(&run.path, cx)
        .filter(|pr| pr.state == "OPEN")
    else {
        let none = ("No open pull request".to_string(), t.muted, true);
        return (none.clone(), none);
    };
    let ci = match pr.checks.1 {
        // Nothing in them to fix: they need running again.
        0 if pr.cancelled > 0 => (cancelled_say(pr), t.error, true),
        0 => (format!("Checks pass on #{}", pr.number), t.muted, true),
        1 => (format!("1 check failing on #{}", pr.number), t.error, false),
        n => (
            format!("{n} checks failing on #{}", pr.number),
            t.error,
            false,
        ),
    };
    let review = match run.commands.threads {
        Some(n) if n > 0 => (format!("{n} unresolved on #{}", pr.number), t.input, false),
        Some(_) => ("No unresolved comments".to_string(), t.muted, true),
        None => (String::new(), t.muted, true),
    };
    (ci, review)
}

/// Sync stack's header, after its name: how far it's got while it runs,
/// then how long it took, or that its agent stopped.
fn sync_meta(entry: &CommandEntry, p: &sync::Progress, in_stack: bool, now: u64) -> String {
    let took = cmds::length(entry.ended.unwrap_or(now).saturating_sub(entry.started));
    if entry.running {
        return match &p.agent {
            Some(a) if a.to.is_none() => format!("{} resolving · {took}", a.name),
            _ if p.push.is_some() => format!("pushing · {took}"),
            _ => format!("running · {took}"),
        };
    }
    match entry.code {
        _ if entry.stopped => cmds::header_meta(entry, false, None, now),
        Some(0) => match in_stack {
            true => format!("{took} · the stack"),
            false => format!("{took} · {}", cmds::clock(entry.ended.unwrap_or(now))),
        },
        Some(sync::STOPPED | sync::KEPT) => format!("stopped · {took}"),
        _ => cmds::header_meta(entry, false, None, now),
    }
}

/// A command's mark: ● running, ✓ done, ✗ failed, ■ stopped.
fn mark_view(mark: cmds::Mark, t: &Theme) -> Div {
    let (text, color) = match mark {
        cmds::Mark::Running => ("●", t.working),
        cmds::Mark::Done => ("✓", t.done),
        cmds::Mark::Failed => ("✗", t.error),
        cmds::Mark::Stopped => ("■", t.muted),
    };
    div().flex_none().text_color(color).child(text)
}

/// A row's ▶, blue on hover, or ● while it runs.
fn play_mark(running: bool, t: &Theme) -> Div {
    div()
        .w(px(12.))
        .flex_none()
        .flex()
        .justify_center()
        .text_size(px(10.))
        .map(|d| match running {
            true => d.text_color(t.working).child("●"),
            false => d
                .text_color(t.faint)
                .group_hover("command-row", |s| s.text_color(t.accent))
                .child("▶"),
        })
}

/// A row's last failure, at its end: ✗ exit 101 · 2 min ago.
fn failure_mark(e: &CommandEntry, t: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(px(11.5))
        .text_color(t.error)
        .child(format!(
            "✗ {} · {}",
            cmds::how_it_ended(e),
            cmds::ago(e.ended.unwrap_or(e.started), cmds::now())
        ))
}

/// The tag on a built-in that uses an agent.
fn ai_tag(t: &Theme) -> Div {
    div()
        .flex_none()
        .px(px(5.))
        .rounded(px(3.))
        .bg(t.accent.opacity(0.15))
        .text_size(px(10.5))
        .text_color(t.accent)
        .child("AI")
}

/// A popover over the Commands tab, as a built-in's options are.
fn popover(t: &Theme) -> Div {
    div()
        .absolute()
        .occlude()
        .pt(px(14.))
        .px(px(14.))
        .pb(px(12.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .bg(t.raised)
        .border_1()
        .border_color(t.border)
        .rounded(px(10.))
        .shadow_lg()
        .text_size(px(12.5))
        .text_color(t.text)
}

/// What's under a popover, taking a click beside it.
fn backdrop(id: &'static str) -> Stateful<Div> {
    div().id(id).absolute().inset_0().occlude()
}

/// A choice of several, as a bordered row with its circle.
fn radio(id: &'static str, label: impl IntoElement, on: bool, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .when(on, |d| d.bg(t.accent.opacity(0.12)))
        .cursor_pointer()
        .when(!on, |d| d.hover(|s| s.bg(t.hover)))
        .child(
            div()
                .size(px(12.))
                .flex_none()
                .rounded_full()
                .map(|d| match on {
                    true => d.border_4().border_color(t.accent),
                    false => d.border_1().border_color(t.muted),
                }),
        )
        .child(label)
}

/// A box to tick, and what it's for.
fn checkbox(id: &'static str, label: &'static str, on: bool, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .cursor_pointer()
        .child(
            div()
                .size(px(13.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .border_1()
                .border_color(if on { t.accent } else { t.muted })
                .when(on, |d| d.bg(t.accent))
                .text_size(px(10.))
                .text_color(t.bg)
                .when(on, |d| d.child("✓")),
        )
        .child(label)
}

/// A button in a card or a popover.
fn button(id: &'static str, label: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(11.))
        .py(px(4.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.border)
        .whitespace_nowrap()
        .text_size(px(12.5))
        .text_color(t.text)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover).text_color(t.bright))
        .child(label.into())
}

/// The button a card or popover is for.
fn primary(button: Stateful<Div>, t: &Theme) -> Stateful<Div> {
    button
        .bg(t.accent)
        .border_color(t.accent)
        .text_color(t.bg)
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.bg(t.accent.opacity(0.85)).text_color(t.bg))
}

/// A quiet button, with no border.
fn ghost(button: Stateful<Div>, t: &Theme) -> Stateful<Div> {
    button
        .border_color(gpui::transparent_black())
        .text_color(t.muted)
}

/// A command to copy, in a button.
fn copy_chip(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .px(px(7.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(t.bg)
        .border_1()
        .border_color(t.border)
        .font_family(theme::mono())
        .text_size(px(11.5))
        .text_color(t.text)
        .child(text.into())
}

/// An undo line with its commit cut short: `git update-ref refs/heads/a 1b2c3d4`.
fn short_undo(line: &str) -> String {
    match line.rsplit_once(' ') {
        Some((head, sha)) if sha.len() > 7 => format!("{head} {}", &sha[..7]),
        _ => line.to_string(),
    }
}

/// A small tag after a row's name: `stays up`.
fn tag(text: &'static str, t: &Theme) -> Div {
    div()
        .flex_none()
        .px(px(5.))
        .rounded(px(3.))
        .bg(t.raised)
        .text_size(px(10.5))
        .text_color(t.muted)
        .child(text)
}

/// What Sync stack's agent resolved: a line for each file, as its prompt
/// asks, or its last words when it didn't write them so.
/// What the agent said of the checks and of what it changed beyond the
/// conflicts, from its report: each check passed, failed or failing before
/// the rebase; or why they weren't run. Nothing with no agent, as a clean
/// rebase isn't checked.
fn checked(p: &sync::Progress, checks: &[checks::Check], t: &Theme) -> Option<Div> {
    // A clean rebase the script checked, with every check passing.
    if p.agent.is_none() && !p.clean_checks.is_empty() {
        return Some(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children((p.clean_checks.iter()).map(|(command, passed)| {
                    let (mark, color, what) = match passed {
                        Some(true) => ("✓", t.done, "passes"),
                        _ => ("✗", t.error, "fails"),
                    };
                    div()
                        .flex()
                        .gap(px(6.))
                        .items_baseline()
                        .child(div().flex_none().text_color(color).child(mark))
                        .child(code_spans(&format!("`{command}` {what}"), t))
                })),
        );
    }
    let agent = p.agent.as_ref()?;
    let said = agent.checks();
    let fixes = agent.fixes();
    let mut out = div().flex().flex_col().gap(px(6.));
    if !fixes.is_empty() {
        out = out
            .child(match agent.fixing {
                true => format!("{} changed, as the rebase broke them:", agent.name),
                false => format!(
                    "{} also changed, beyond the conflicts, as the rebase broke them:",
                    agent.name
                ),
            })
            .children(fixes.into_iter().map(|(file, what)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .pl(px(10.))
                    .border_l_2()
                    .border_color(t.working.opacity(0.45))
                    .child(
                        div()
                            .font_family(theme::mono())
                            .text_size(px(11.5))
                            .text_color(t.bright)
                            .child(file),
                    )
                    .child(code_spans(&capitalized(&what), t))
            }));
    }
    if said.is_empty() {
        let why = (agent.not_checked()).unwrap_or_else(|| match checks.is_empty() {
            true => "the project has no build, lint or test commands Ridgerunner knows of".into(),
            false => format!("{} didn't say how they went", agent.name),
        });
        return Some(
            out.child(
                div()
                    .text_color(t.muted)
                    .child(code_spans(&format!("Not checked: {why}"), t)),
            ),
        );
    }
    let rows = said.into_iter().map(|(command, checked)| {
        let (mark, color, what) = match checked {
            sync::Checked::Passed => ("✓", t.done, "passes".to_string()),
            sync::Checked::Failed(what) => ("✗", t.error, failing("fails", &what)),
            sync::Checked::AlreadyFailing(what) => (
                "!",
                t.muted,
                failing("failed before the rebase too, and was left", &what),
            ),
        };
        div()
            .flex()
            .gap(px(6.))
            .items_baseline()
            .child(div().flex_none().text_color(color).child(mark))
            .child(code_spans(&format!("`{command}` {what}"), t))
    });
    Some(
        out.child(div().flex().flex_col().gap(px(2.)).children(rows))
            .when(agent.not_checked().is_some(), |d| {
                d.child(div().text_color(t.muted).child(format!(
                    "Not checked: {}",
                    agent.not_checked().unwrap_or_default()
                )))
            }),
    )
}

/// Undo, which copies the commands that set each moved branch back, with
/// the first as its chip; none without them.
fn undo_button(p: &sync::Progress, t: &Theme) -> Option<gpui::Stateful<Div>> {
    let chip = match p.undo.as_slice() {
        [] => return None,
        [one] => short_undo(one),
        many => format!("git update-ref … ({} branches)", many.len()),
    };
    let undo = p.undo.join("\n");
    Some(
        ghost(button("sync-undo", "Undo:", t), t)
            .child(copy_chip(chip, t))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(undo.clone()))
            }),
    )
}

/// "fails: 2 tests panic", or "fails" with nothing said.
fn failing(how: &str, what: &str) -> String {
    match what.is_empty() {
        true => how.to_string(),
        false => format!("{how}: {what}"),
    }
}

/// The project's checks, from the run's Commands list, for a separate
/// agent to run.
fn project_checks(run: &Run) -> Vec<checks::Check> {
    (run.commands.list.as_ref()).map_or_else(Vec::new, |l| checks::find(&l.commands))
}

fn resolved(p: &sync::Progress, conflicts: &[String], t: &Theme) -> Div {
    // An agent that fixed a clean rebase resolved nothing.
    let Some(agent) = p.agent.as_ref().filter(|a| !a.fixing) else {
        return div().child("No conflicts.");
    };
    let said = agent.resolutions();
    if said.is_empty() {
        let what = match conflicts {
            [] => "the conflicts".to_string(),
            [one] => format!("the conflict in `{one}`"),
            many => format!("the conflicts in `{}`", many.join("`, `")),
        };
        let words = match agent.last_words() {
            Some(words) => format!("{} resolved {what}: {words}", agent.name),
            None => format!("{} resolved {what}.", agent.name),
        };
        return div().child(code_spans(&words, t));
    }
    let mut files: Vec<(String, Option<String>)> =
        (conflicts.iter()).map(|f| (f.clone(), None)).collect();
    for (file, what) in said {
        match files.iter_mut().find(|(f, _)| *f == file) {
            Some(known) => known.1 = Some(what),
            None => files.push((file, Some(what))),
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(match files.len() {
            1 => format!("{} resolved the conflict:", agent.name),
            n => format!("{} resolved the conflicts in {n} files:", agent.name),
        })
        .children(files.into_iter().map(|(file, what)| {
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .pl(px(10.))
                .border_l_2()
                .border_color(t.done.opacity(0.45))
                .child(
                    div()
                        .font_family(theme::mono())
                        .text_size(px(11.5))
                        .text_color(t.bright)
                        .child(file),
                )
                .when_some(what, |d, what| d.child(code_spans(&capitalized(&what), t)))
        }))
}

/// Text with its `code` drawn as code, as the agent writes it.
fn code_spans(text: &str, t: &Theme) -> gpui::StyledText {
    let run = |len: usize, code: bool| gpui::TextRun {
        len,
        font: gpui::font(if code {
            theme::mono()
        } else {
            theme::UI_FONT.into()
        }),
        color: if code { t.bright } else { t.text },
        background_color: code.then_some(t.bg),
        underline: None,
        strikethrough: None,
    };
    // With a backtick left open, none of it is code.
    if text.matches('`').count() % 2 == 1 || !text.contains('`') {
        return gpui::StyledText::new(text.to_string()).with_runs(vec![run(text.len(), false)]);
    }
    let mut plain = String::with_capacity(text.len());
    let mut runs = Vec::new();
    for (i, part) in text.split('`').enumerate() {
        if !part.is_empty() {
            plain.push_str(part);
            runs.push(run(part.len(), i % 2 == 1));
        }
    }
    gpui::StyledText::new(plain).with_runs(runs)
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A card in the output: a tinted box in `color`, as for a taken port.
fn card(t: &Theme, color: Hsla) -> Div {
    div()
        .m(px(12.))
        .px(px(11.))
        .py(px(9.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(px(7.))
        .bg(color.opacity(0.08))
        .border_1()
        .border_color(color.opacity(0.35))
        .text_size(px(12.5))
        .line_height(relative(1.45))
        .text_color(t.text)
}

/// The shown command's terminal: its live session's while it runs, else its
/// text, once read.
fn shown_terminal(run: &Run, cx: &App) -> Option<Entity<TerminalView>> {
    let session = run.commands.shown.as_ref()?;
    let entry = run.commands.entry(session)?;
    if entry.running {
        return run
            .place
            .host
            .read(cx)
            .session(session)
            .map(|s| s.view.clone());
    }
    (run.commands.ended.as_ref())
        .filter(|(s, _)| s == session)
        .map(|(_, v)| v.clone())
}

/// The Commands tab's dot: red for a command failed since
/// it was looked at, else blue while one runs.
fn commands_dot(run: &Run, t: &Theme) -> Option<Div> {
    let panel = &run.commands;
    if panel.failed_unseen() {
        Some(dot(t.error, false))
    } else if panel.running().next().is_some() {
        Some(dot(t.working, false))
    } else {
        None
    }
}
