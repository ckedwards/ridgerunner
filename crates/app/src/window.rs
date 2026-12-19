//! The window: the overview and the workspace tabs in the title bar, the run
//! strip under them when a workspace has more than one run, the run's tabs,
//! and the agent sidebar on the right of every tab.
//!
//! The app's own keys are all Ctrl+Shift, so they never take a key a program
//! in a terminal needs: Ctrl+Shift+T opens a shell tab, Ctrl+Shift+W closes
//! it, Ctrl+Shift+Tab and Ctrl+Tab move between the run's tabs, Ctrl+PageUp
//! and Ctrl+PageDown between workspaces, and Ctrl+Shift+A shows, hides and
//! focuses the agent.

use crate::{
    host::Host,
    theme::Theme,
    workspace::{RunState, Workspace},
};
use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton,
    SharedString, Stateful, Window, div, prelude::*, px, relative,
};
use std::time::{Duration, Instant};

/// The agent sidebar's share of the window, and its widest.
const AGENT_SHARE: f32 = 0.4;
const AGENT_MAX: f32 = 560.;

pub struct Root {
    workspaces: Vec<Workspace>,
    active: usize,
    /// The overview tab is open, rather than the active workspace.
    overview: bool,
    agent_open: bool,
    /// Holds the keys while no terminal is on screen.
    focus: FocusHandle,
}

impl Root {
    pub fn new(workspaces: Vec<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Follow the system between light and dark.
        cx.observe_window_appearance(window, |this, window, cx| {
            let theme = Theme::for_appearance(window.appearance());
            cx.set_global(theme);
            let mut hosts: Vec<gpui::Entity<Host>> = Vec::new();
            for ws in &this.workspaces {
                if !hosts.iter().any(|h| h == &ws.host) {
                    hosts.push(ws.host.clone());
                }
            }
            for host in hosts {
                host.update(cx, |host, cx| host.set_colors(theme.terminal, cx));
            }
            cx.notify();
        })
        .detach();
        for ws in &workspaces {
            cx.observe(&ws.host, |_, _, cx| cx.notify()).detach();
        }
        // Times like "working · 4m" move on by themselves.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
        let root = Self {
            workspaces,
            active: 0,
            overview: false,
            agent_open: true,
            focus: cx.focus_handle(),
        };
        root.focus_active(window, cx);
        root
    }

    fn workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active)
    }

    /// Focus the active tab's terminal, or the agent when there is none.
    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace().filter(|_| !self.overview) else {
            window.focus(&self.focus, cx);
            return;
        };
        let run = ws.run();
        let view = match run.active() {
            Some(tab) => &tab.view,
            None => &run.agent.view,
        };
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
    }

    fn show_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overview = true;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Opens a run, from the overview.
    fn open_run(&mut self, ws: usize, run: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(workspace) = self.workspaces.get_mut(ws) {
            workspace.active_run = run.min(workspace.runs.len() - 1);
            self.select_workspace(ws, window, cx);
        }
    }

    fn select_workspace(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.workspaces.len() {
            self.active = index;
            self.overview = false;
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.select_tab(index);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn new_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let colors = Theme::get(cx).terminal;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.add_shell(colors, cx);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.close_tab(index, cx);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn toggle_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace() else { return };
        let agent = ws.run().agent.view.read(cx).focus.clone();
        if !self.agent_open {
            self.agent_open = true;
            window.focus(&agent, cx);
        } else if agent.is_focused(window) {
            self.agent_open = false;
            self.focus_active(window, cx);
        } else {
            window.focus(&agent, cx);
        }
        cx.notify();
    }

    /// The app's keys, before the terminal sees them.
    fn capture_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        if !m.control || m.alt || m.platform {
            return;
        }
        let Some(ws) = self.workspace() else { return };
        let (tabs, current) = (ws.run().tabs.len(), ws.run().active_tab);
        match (m.shift, key) {
            (true, "t") => self.new_shell(window, cx),
            (true, "w") if tabs > 0 => self.close_tab(current, window, cx),
            (true, "a") => self.toggle_agent(window, cx),
            (false, "tab") if tabs > 0 => self.select_tab((current + 1) % tabs, window, cx),
            (true, "tab") if tabs > 0 => self.select_tab((current + tabs - 1) % tabs, window, cx),
            (false, "pagedown") => {
                let next = (self.active + 1) % self.workspaces.len();
                self.select_workspace(next, window, cx)
            }
            (false, "pageup") => {
                let n = self.workspaces.len();
                self.select_workspace((self.active + n - 1) % n, window, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The overview, then the workspace tabs, as a window's native tabs:
    /// equal widths across the title bar. A count is the runs that need you;
    /// a green dot, a run that finished since you last looked.
    fn title_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border);
        let (need, done) = self
            .workspaces
            .iter()
            .map(|ws| ws.attention(cx))
            .fold((0, false), |(n, d), (wn, wd)| (n + wn, d || wd));
        let mut overview = div()
            .id("overview")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(16.))
            .text_size(px(13.))
            .text_color(if self.overview { t.bright } else { t.muted })
            .border_r_1()
            .border_color(t.border)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.show_overview(window, cx)))
            .child("Overview")
            .children(badges(t, need, done));
        overview = if self.overview {
            overview.bg(t.bg)
        } else {
            overview.hover(|s| s.bg(t.hover))
        };
        bar = bar.child(overview);
        for (i, ws) in self.workspaces.iter().enumerate() {
            let selected = i == self.active && !self.overview;
            let (need, done) = ws.attention(cx);
            let host = ws.host.read(cx);
            let label = match host.target.hops.is_empty() {
                true => ws.name.clone(),
                false => format!("{} · {}", ws.name, host.target.short()),
            };
            let mut tab = div()
                .id(SharedString::from(format!("ws-{i}")))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(12.))
                .text_size(px(13.))
                .text_color(if selected { t.bright } else { t.muted })
                .border_r_1()
                .border_color(t.border)
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_workspace(i, window, cx)),
                );
            if selected {
                tab = tab.bg(t.bg);
            } else {
                tab = tab.hover(|s| s.bg(t.hover));
            }
            if !host.is_up() {
                tab = tab.child(dot(t.faint, true));
            }
            bar = bar.child(
                tab.child(div().truncate().child(label))
                    .children(badges(t, need, done)),
            );
        }
        bar
    }

    /// The run strip: each run's state and branch. Hidden with one run.
    fn run_strip(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if ws.runs.len() < 2 {
            return None;
        }
        let branch = ws.branch(cx).unwrap_or_else(|| "checkout".into());
        let host = ws.host.read(cx);
        let mut strip = div()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border);
        for (i, run) in ws.runs.iter().enumerate() {
            let selected = i == ws.active_run;
            let state = run.state(host).0;
            strip = strip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .text_size(px(12.5))
                    .text_color(if selected { t.bright } else { t.muted })
                    .when(selected, |d| d.bg(t.raised))
                    .child(state_dot(t, state))
                    .child(branch.clone()),
            );
        }
        Some(strip)
    }

    fn tab_row(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Div {
        let run = ws.run();
        let mut row = div()
            .h(px(32.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border);
        for (i, tab) in run.tabs.iter().enumerate() {
            let selected = i == run.active_tab;
            let exited = ws
                .host
                .read(cx)
                .session(&tab.session)
                .and_then(|s| s.exited);
            let title = match exited {
                Some(_) => format!("{} (ended)", tab.title),
                None => tab.title.clone(),
            };
            row = row.child(
                tab_button(SharedString::from(format!("tab-{i}")), t, selected)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_tab(i, window, cx)),
                    )
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| this.close_tab(i, window, cx)),
                    )
                    .child(title),
            );
        }
        row.child(
            div()
                .id("new-shell")
                .px(px(12.))
                .flex()
                .items_center()
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.bright))
                .on_click(cx.listener(|this, _, window, cx| this.new_shell(window, cx)))
                .child("+"),
        )
    }

    fn agent_bar(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let agent = &ws.run().agent;
        if !self.agent_open {
            return div()
                .id("agent-open")
                .w(px(30.))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(8.))
                .bg(t.chrome)
                .border_l_1()
                .border_color(t.border)
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.bright))
                .on_click(cx.listener(|this, _, window, cx| this.toggle_agent(window, cx)))
                .child("⇤")
                .into_any_element();
        }
        let host = ws.host.read(cx);
        let exited = host.session(&agent.session).and_then(|s| s.exited);
        let (state, since) = ws.run().state(host);
        let status = match exited {
            Some(code) => format!(
                "ended{}",
                code.map(|c| format!(" ({c})")).unwrap_or_default()
            ),
            None => match since {
                Some(at) if state != RunState::Idle => {
                    format!("{} · {}", state.label(), ago(at))
                }
                _ => state.label().into(),
            },
        };
        div()
            .w(relative(AGENT_SHARE))
            .max_w(px(AGENT_MAX))
            .flex_none()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(t.border)
            .child(
                div()
                    .h(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .bg(t.chrome)
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.5))
                    .child(state_dot(t, state))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.bright)
                            .child("agent"),
                    )
                    .child(div().text_color(t.muted).child(status))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("agent-close")
                            .text_color(t.muted)
                            .cursor_pointer()
                            .hover(|s| s.text_color(t.bright))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_agent(window, cx)),
                            )
                            .child("⇥"),
                    ),
            )
            .child(div().flex_1().min_h_0().child(agent.view.clone()))
            .into_any_element()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        // The run on screen, in a window in front, has been looked at.
        if !self.overview && window.is_window_active() {
            if let Some(ws) = self.workspaces.get_mut(self.active) {
                let active = ws.active_run;
                ws.runs[active].seen = Some(Instant::now());
            }
        }
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(13.))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::capture_key))
            .child(self.title_bar(&t, cx));
        if self.overview {
            return root.child(self.overview(&t, cx));
        }
        let Some(ws) = self.workspace() else {
            return root;
        };
        if let Some(trouble) = ws.host.read(cx).trouble() {
            root = root.child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .py(px(4.))
                    .bg(t.chrome)
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(trouble),
            );
        }
        if let Some(strip) = self.run_strip(ws, &t, cx) {
            root = root.child(strip);
        }
        let content = match ws.run().active() {
            Some(tab) => div().size_full().child(tab.view.clone()),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.muted)
                .child("No tabs. Ctrl+Shift+T opens a shell."),
        };
        root.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(self.tab_row(ws, &t, cx))
                        .child(div().flex_1().min_h_0().child(content)),
                )
                .child(self.agent_bar(ws, &t, cx)),
        )
    }
}

impl Root {
    /// Every run in every workspace, sorted into needs you, done, working
    /// and idle; the longest waiting first within each.
    fn overview(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<(RunState, Option<Instant>, usize, usize)> = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            let host = ws.host.read(cx);
            for (r, run) in ws.runs.iter().enumerate() {
                let (state, since) = run.state(host);
                rows.push((state, since, w, r));
            }
        }
        let order = [
            RunState::NeedsYou,
            RunState::Done,
            RunState::Working,
            RunState::Idle,
        ];
        let mut page = div()
            .id("overview-page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(px(24.));
        for state in order {
            let mut group: Vec<_> = rows.iter().filter(|row| row.0 == state).collect();
            if group.is_empty() {
                continue;
            }
            group.sort_by_key(|row| row.1);
            let mut list = div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.border)
                .rounded(px(6.));
            for &&(state, since, w, r) in &group {
                let ws = &self.workspaces[w];
                let branch = ws.branch(cx).unwrap_or_else(|| "checkout".into());
                let host = ws.host.read(cx).target.short().to_string();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("row-{w}-{r}")))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(9.))
                        .border_b_1()
                        .border_color(t.border)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.open_run(w, r, window, cx)),
                        )
                        .child(state_dot(t, state))
                        .child(div().text_color(t.bright).child(ws.name.clone()))
                        .child(div().text_color(t.muted).child(branch))
                        .child(div().flex_1())
                        .child(div().text_color(t.faint).text_size(px(12.)).child(host))
                        .child(
                            div()
                                .w(px(48.))
                                .text_color(t.muted)
                                .text_size(px(12.))
                                .text_right()
                                .child(since.map(ago).unwrap_or_default()),
                        ),
                );
            }
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .max_w(px(900.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .child(format!("{} · {}", state.label(), group.len())),
                    )
                    .child(list),
            );
        }
        div().flex_1().min_h_0().child(page)
    }
}

/// A run's state as a small still dot: needs you, the only one that stands
/// out; working; done; and idle, a ring.
fn state_dot(t: &Theme, state: RunState) -> Div {
    match state {
        RunState::NeedsYou => dot(t.input, false),
        RunState::Done => dot(t.done, false),
        RunState::Working => dot(t.working, false),
        RunState::Idle => dot(t.idle, true),
    }
}

/// A tab's count of runs that need you, and a green dot for one finished
/// unseen.
fn badges(t: &Theme, need: usize, done: bool) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if need > 0 {
        out.push(
            div()
                .flex_none()
                .min_w(px(16.))
                .h(px(16.))
                .px(px(4.))
                .rounded_full()
                .bg(t.input)
                .text_color(gpui::black())
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(need.to_string())
                .into_any_element(),
        );
    }
    if done {
        out.push(dot(t.done, false).into_any_element());
    }
    out
}

/// How long ago, shortly: "now", "4m", "2h", "3d".
fn ago(at: Instant) -> String {
    let secs = at.elapsed().as_secs();
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

/// A run state's dot; `hollow` for idle, a ring.
fn dot(color: Hsla, hollow: bool) -> Div {
    let d = div().size(px(8.)).flex_none().rounded_full();
    if hollow {
        d.border_1().border_color(color)
    } else {
        d.bg(color)
    }
}

fn tab_button(id: SharedString, t: &Theme, selected: bool) -> Stateful<Div> {
    let d = div()
        .id(id)
        .flex()
        .items_center()
        .px(px(14.))
        .text_size(px(12.5))
        .border_r_1()
        .border_color(t.border)
        .cursor_pointer();
    if selected {
        d.bg(t.bg)
            .text_color(t.bright)
            .border_b_2()
            .border_color(t.accent)
    } else {
        d.text_color(t.muted).hover(|s| s.bg(t.hover))
    }
}
