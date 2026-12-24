//! The Commands tab of the agent's sidebar: the project's commands in their
//! groups over the output of the one shown, live while it runs, a `ridged`
//! session in the run's worktree, and its text once it ends, as `ridged`
//! keeps it. What's in the list, and what's said of a command that ran, is
//! worked out in `crate::commands`.

use super::*;
use crate::clipped::{self, Clipped};
use crate::commands::{self as cmds, Blocked, Command, Pane, Source};
use crate::host::SessionEnded;
use crate::split::CommandsEdge;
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
        let line = cmds::with_shown_line(&cmds::in_folder(command.folder.as_deref(), &command.run));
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
                    .when(!empty, |d| {
                        d.child(
                            split::handle("commands-edge", CommandsEdge, false, t, window, cx)
                                .top(px(-3.)),
                        )
                    })
                    .child(self.command_output(ws, run, t, cx))
                    .children(panel.menu.then(|| self.earlier_commands(ws, run, t, cx))),
            )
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
            host.create_file(path, cmds::SAMPLE_FILE.into(), move |result, cx| {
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
        let mut header = header
            .child(pick(Some(cmds::mark(entry)), entry.name.clone(), meta))
            .child(div().flex_1());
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
                        "Newest first, by when each was started. Running ones stay on top; the last {} that ended are kept, across restarts",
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
