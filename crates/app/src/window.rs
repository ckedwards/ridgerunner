//! The window: workspace tabs in the title bar, the run strip under them when
//! a workspace has more than one run, the run's tabs, and the agent sidebar
//! on the right of every tab.
//!
//! The app's own keys are all Ctrl+Shift, so they never take a key a program
//! in a terminal needs: Ctrl+Shift+T opens a shell tab, Ctrl+Shift+W closes
//! it, Ctrl+Shift+Tab and Ctrl+Tab move between the run's tabs, Ctrl+PageUp
//! and Ctrl+PageDown between workspaces, and Ctrl+Shift+A shows, hides and
//! focuses the agent.

use crate::{host::Host, theme::Theme, workspace::Workspace};
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, KeyDownEvent, MouseButton, SharedString, Stateful,
    Window, div, prelude::*, px, relative,
};

/// The agent sidebar's share of the window, and its widest.
const AGENT_SHARE: f32 = 0.4;
const AGENT_MAX: f32 = 560.;

pub struct Root {
    workspaces: Vec<Workspace>,
    active: usize,
    agent_open: bool,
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
        let root = Self {
            workspaces,
            active: 0,
            agent_open: true,
        };
        root.focus_active(window, cx);
        root
    }

    fn workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active)
    }

    /// Focus the active tab's terminal, or the agent when there is none.
    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace() else { return };
        let run = ws.run();
        let view = match run.active() {
            Some(tab) => &tab.view,
            None => &run.agent.view,
        };
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
    }

    fn select_workspace(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.workspaces.len() {
            self.active = index;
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

    /// Workspace tabs, as a window's native tabs: equal widths across the
    /// title bar.
    fn title_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border);
        for (i, ws) in self.workspaces.iter().enumerate() {
            let selected = i == self.active;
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
            bar = bar.child(tab.child(div().truncate().child(label)));
        }
        bar
    }

    /// The run strip: each run's state and branch. Hidden with one run.
    fn run_strip(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if ws.runs.len() < 2 {
            return None;
        }
        let branch = ws.branch(cx).unwrap_or_else(|| "checkout".into());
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
        for (i, _run) in ws.runs.iter().enumerate() {
            let selected = i == ws.active_run;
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
                    .child(dot(t.idle, true))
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
        let exited = ws
            .host
            .read(cx)
            .session(&agent.session)
            .and_then(|s| s.exited);
        let status = match exited {
            Some(code) => format!(
                "ended{}",
                code.map(|c| format!(" ({c})")).unwrap_or_default()
            ),
            None => String::new(),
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(13.))
            .capture_key_down(cx.listener(Self::capture_key))
            .child(self.title_bar(&t, cx));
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
