//! The Commands tab of the agent's sidebar: the project's commands in their
//! groups over the output of the one shown, live while it runs, a `ridged`
//! session in the run's worktree, and its text once it ends, as `ridged`
//! keeps it. What's in the list, and what's said of a command that ran, is
//! worked out in `crate::commands`.

use super::*;
use crate::commands::{self as cmds, Blocked, Command, Pane, Source};
use crate::host::SessionEnded;
use crate::split::CommandsEdge;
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
            Pane::Agent => Some(run.agent.view.read(cx).focus.clone()),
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
                let _ = this.update(cx, |this, cx| this.refresh_command_list(ws_id, run_id, cx));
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
        r.commands.history = entries;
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
        let host = r.place.host.clone();
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.command_output(output, move |result, cx| {
                let Some(this) = this.upgrade() else { return };
                this.update(cx, |this, cx| {
                    let colors = Theme::get(cx).terminal;
                    let text =
                        result.unwrap_or_else(|e| format!("Its output can't be read: {e}\n"));
                    let view = cx.new(|cx| {
                        TerminalView::new(Arc::new(Quiet), colors, cx).expect("terminal")
                    });
                    view.update(cx, |v, cx| {
                        // Text, with no cursor: nothing types here.
                        v.feed(b"\x1b[?25l", cx);
                        v.feed(text.replace('\n', "\r\n").as_bytes(), cx)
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
        let Some((prefix, _)) = ev.session.rsplit_once("/cmd-") else {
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
        let line = cmds::in_folder(command.folder.as_deref(), &command.run);
        let mut env = r.place.env.clone();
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

    /// Shows an earlier command's output, from the ▾ list.
    fn show_command(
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
    /// its output is, at once, and shows the agent.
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
        let Some(message) = r.commands.entry(session).and_then(cmds::ask_message) else {
            return;
        };
        r.agent
            .view
            .update(cx, |v, cx| v.send_message(&message, cx));
        self.show_pane(Pane::Agent, window, cx);
    }

    /// The sidebar's tabs: the agent's, with its state, mark, name and ⇄,
    /// and Commands, each with a dot while hidden: the agent's state, or a
    /// command running or failed since looked at.
    pub(super) fn pane_tabs(
        &self,
        ws: &Workspace,
        run: &Run,
        status: String,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (state, _) = run.state(cx);
        let tab = |id: &'static str, shown: bool| {
            div()
                .id(id)
                .h_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .border_r_1()
                .border_color(t.border)
                .cursor_pointer()
                .text_color(if shown { t.bright } else { t.muted })
                .when(shown, |d| d.bg(t.bg))
                .when(!shown, |d| d.hover(|s| s.bg(t.hover)))
        };
        let agent_shown = run.pane == Pane::Agent;
        let (ws_id, run_id) = (ws.id, run.id);
        let agent = tab("pane-agent", agent_shown)
            .on_click(cx.listener(|this, _, window, cx| this.show_pane(Pane::Agent, window, cx)))
            .child(state_dot(t, state))
            .child(crate::look::agent_icon(run.kind, 13., t))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(run.kind.short()),
            )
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
            )
            .when(agent_shown, |d| {
                d.child(div().text_color(t.muted).child(status))
            });
        let commands_shown = run.pane == Pane::Commands;
        let commands = tab("pane-commands", commands_shown)
            .on_click(cx.listener(|this, _, window, cx| this.show_pane(Pane::Commands, window, cx)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Commands"))
            .children((!commands_shown).then(|| commands_dot(run, t)).flatten());
        div()
            .h_full()
            .flex()
            .items_center()
            .child(agent)
            .child(commands)
    }

    /// The collapsed sidebar's strip: ⇤, then each tab as an icon with its
    /// dot, a click opening the sidebar on it.
    pub(super) fn pane_strip(&self, run: &Run, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (state, _) = run.state(cx);
        let icon = |id: &'static str| {
            div()
                .id(id)
                .relative()
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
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
            .pt(px(6.))
            .bg(t.chrome)
            .border_l_1()
            .border_color(t.border)
            .text_color(t.muted)
            .child(
                icon("agent-open")
                    .on_click(cx.listener(|this, _, window, cx| this.show_agent(true, window, cx)))
                    .child("⇤"),
            )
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
                    .child("❯")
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
        let list = match list_height {
            Some(h) => list.flex_none().h(px(h)),
            None => list.flex_none().h(relative(LIST_SHARE)),
        };
        div()
            .id("commands")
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
                    .child(
                        split::handle("commands-edge", CommandsEdge, false, t, window, cx)
                            .top(px(-3.)),
                    )
                    .child(self.command_output(ws, run, t, cx))
                    .children(panel.menu.then(|| self.earlier_commands(ws, run, t, cx))),
            )
            .into_any_element()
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
            .py(px(4.))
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
            return list.child(note("Reading the project's commands…".into(), t.muted));
        };
        for problem in &commands.problems {
            list = list.child(note(problem.clone(), t.error));
        }
        if commands.commands.is_empty() {
            return list.child(note(
                format!(
                    "No commands yet. They come from {} at the repository's top, your own file \
                     for the repository in ~/.config/ridgerunner/repos/, and the project's \
                     package.json, Cargo.toml, Makefile, justfile and mise.toml.",
                    cmds::REPOSITORY_FILE
                ),
                t.muted,
            ));
        }
        let now = cmds::now();
        let mut heading: Option<String> = None;
        for (i, command) in commands.commands.iter().enumerate() {
            let group = command.source.heading();
            if heading.as_ref() != Some(&group) {
                list = list.child(
                    div()
                        .px(px(12.))
                        .pt(px(8.))
                        .pb(px(2.))
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child(match &command.source {
                            Source::Yours(file) => format!("{group} · {file}"),
                            _ => group.clone(),
                        }),
                );
                heading = Some(group);
            }
            let running = panel.running().find(|e| e.key == command.key);
            let failure = cmds::last_failure(&panel.history, &command.key);
            let key = command.key.clone();
            let session = running.map(|e| e.session.clone());
            let row = div()
                .id(("command", i))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(3.))
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_click(cx.listener(move |this, _, window, cx| match &session {
                    Some(session) => this.show_command(ws_id, run_id, session.clone(), window, cx),
                    None => this.start_command(ws_id, run_id, &key, false, cx),
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_color(t.bright)
                                .child(command.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(theme::mono())
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child(command.run.clone()),
                        ),
                )
                .when(command.long_running && running.is_none(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child("stays up"),
                    )
                })
                .children(running.map(|_| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(11.))
                        .text_color(t.working)
                        .child(dot(t.working, false).size(px(6.)))
                        .child("running")
                }))
                .children(failure.filter(|_| running.is_none()).map(|e| {
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(t.error)
                        .child(format!(
                            "✗ {} · {}",
                            cmds::how_it_ended(e),
                            cmds::ago(e.ended.unwrap_or(e.started), now)
                        ))
                }));
            list = list.child(row);
        }
        list
    }

    /// The shown command's header and output, or the note of one whose port
    /// is taken.
    fn command_output(&self, ws: &Workspace, run: &Run, t: &Theme, cx: &mut Context<Self>) -> Div {
        let panel = &run.commands;
        let (ws_id, run_id) = (ws.id, run.id);
        let button = |id: &'static str, label: String| {
            div()
                .id(id)
                .flex_none()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(4.))
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .child(label)
        };
        let header = div()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .text_size(px(12.5));
        let earlier =
            button("commands-earlier", "▾".into()).on_click(cx.listener(move |this, _, _, cx| {
                if let Some((_, r)) = this.command_run(ws_id, run_id) {
                    r.commands.menu = !r.commands.menu;
                    cx.notify();
                }
            }));
        if let Some(blocked) = &panel.blocked {
            let name = (panel.list.as_ref())
                .and_then(|l| l.get(&blocked.key))
                .map_or(blocked.key.clone(), |c| c.name.clone());
            let holder = (blocked.by.as_ref())
                .and_then(|s| panel.entry(s))
                .map(|e| e.name.clone());
            let (key, by) = (blocked.key.clone(), blocked.by.clone());
            let key2 = key.clone();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    header
                        .child(div().text_color(t.bright).child(name))
                        .child(div().flex_1())
                        .child(earlier),
                )
                .child(
                    div()
                        .p(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .text_size(px(12.5))
                        .child(match &holder {
                            Some(holder) => format!("Port {} is taken, by {holder}.", blocked.port),
                            None => format!("Port {} is taken.", blocked.port),
                        })
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .children(by.map(|by| {
                                    button(
                                        "commands-stop-that",
                                        "Stop that one and start this".into(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.take_port(ws_id, run_id, by.clone(), &key, cx)
                                        },
                                    ))
                                }))
                                .child(
                                    button("commands-start-anyway", "Start anyway".into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.start_command(ws_id, run_id, &key2, true, cx)
                                        })),
                                )
                                .child(button("commands-cancel", "Cancel".into()).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some((_, r)) = this.command_run(ws_id, run_id) {
                                            r.commands.blocked = None;
                                            r.commands.shown = r
                                                .commands
                                                .history
                                                .first()
                                                .map(|e| e.session.clone());
                                            cx.notify();
                                        }
                                    }),
                                )),
                        ),
                );
        }
        let Some(entry) = (panel.shown.as_ref()).and_then(|s| panel.entry(s)) else {
            let hint = match panel.list.as_ref().is_some_and(|l| !l.commands.is_empty()) {
                true => "A click on a command starts it; its output shows here.",
                false => "",
            };
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(header.child(div().flex_1()).child(earlier))
                .child(
                    div()
                        .p(px(12.))
                        .text_size(px(12.5))
                        .text_color(t.muted)
                        .child(hint),
                );
        };
        let now = cmds::now();
        let status = match entry.running {
            true => cmds::running_for(now.saturating_sub(entry.started)),
            false => format!(
                "{} · took {} · {}",
                cmds::how_it_ended(entry),
                cmds::took(
                    entry
                        .ended
                        .unwrap_or(entry.started)
                        .saturating_sub(entry.started)
                ),
                cmds::ago(entry.ended.unwrap_or(entry.started), now)
            ),
        };
        let status_color = match (entry.running, cmds::failed(entry)) {
            (true, _) => t.working,
            (false, true) => t.error,
            _ => t.muted,
        };
        let session = entry.session.clone();
        let mut header = header
            .child(
                div()
                    .flex_none()
                    .text_color(t.bright)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(entry.name.clone()),
            )
            .child(div().truncate().text_color(status_color).child(status));
        if let (true, Some(port)) = (entry.running, entry.port) {
            header = header.child(
                button("commands-port", format!("↗ localhost:{port}"))
                    .text_color(t.accent)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_page(ws_id, run_id, format!("http://localhost:{port}"), cx)
                    })),
            );
        }
        header = header.child(div().flex_1());
        if entry.running {
            let (stop, restart) = (session.clone(), entry.key.clone());
            header = header
                .child(button("commands-stop", "■ Stop".into()).on_click(
                    cx.listener(move |this, _, _, cx| this.stop_command(ws_id, run_id, &stop, cx)),
                ))
                .child(
                    button("commands-restart", "↻ Restart".into()).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.start_command(ws_id, run_id, &restart, false, cx)
                        },
                    )),
                );
        } else {
            if cmds::ask_message(entry).is_some() {
                let ask = session.clone();
                header = header.child(
                    button("commands-ask", format!("Ask {}", run.kind.short()))
                        .text_color(t.accent)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ask_agent_about(ws_id, run_id, &ask, window, cx)
                        })),
                );
            }
            let again = entry.key.clone();
            let known = panel.list.as_ref().is_some_and(|l| l.get(&again).is_some());
            if known {
                header = header.child(button("commands-again", "↻ Again".into()).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.start_command(ws_id, run_id, &again, false, cx)
                    }),
                ));
            }
        }
        header = header.child(earlier);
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
            .absolute()
            .top(px(30.))
            .right(px(6.))
            .w(px(320.))
            .max_h(px(360.))
            .overflow_y_scroll()
            .occlude()
            .flex()
            .flex_col()
            .py(px(4.))
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(6.))
            .text_size(px(12.5))
            .child(
                div()
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(format!(
                        "Newest first, by when each was started. Running ones stay on top; the last {} that ended are kept, across restarts.",
                        proto::KEPT_COMMANDS
                    )),
            );
        if run.commands.history.is_empty() {
            menu = menu.child(
                div()
                    .px(px(10.))
                    .py(px(4.))
                    .text_color(t.muted)
                    .child("None yet."),
            );
        }
        for (i, e) in run.commands.history.iter().enumerate() {
            let session = e.session.clone();
            let shown = run.commands.shown.as_deref() == Some(&e.session);
            let color = match (e.running, cmds::failed(e)) {
                (true, _) => t.working,
                (false, true) => t.error,
                _ => t.muted,
            };
            menu = menu.child(
                div()
                    .id(("earlier", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(3.))
                    .cursor_pointer()
                    .when(shown, |d| d.bg(t.hover))
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_command(ws_id, run_id, session.clone(), window, cx)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.bright)
                            .child(e.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(color)
                            .child(cmds::how_it_ended(e)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.faint)
                            .child(cmds::ago(e.started, now)),
                    ),
            );
        }
        menu.into_any_element()
    }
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

/// The Commands tab's dot while it's hidden: red for a command failed since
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
