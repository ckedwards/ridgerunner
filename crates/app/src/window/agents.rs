//! Choosing the agent: the first launch's question of which agent new runs
//! start with, and switching a run's agent from its bar, which ends the
//! conversation it had, as there's no handing one over.

use super::*;
use crate::look::agent_icon;

impl Root {
    /// The first launch's question, asked until it's answered: which agent
    /// new runs start with. Over everything else, the add-workspace dialog
    /// among them, which is left out while it's open. An agent this machine
    /// doesn't have is grayed out.
    pub(super) fn onboarding_dialog(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.default_agent.is_some() {
            return None;
        }
        let here = self.local_host(cx);
        let mut card = dialog_card(t, 520.)
            .child(dialog_title(t, "Which agent?"))
            .child(div().text_color(t.muted).text_size(px(12.)).child(
                "New runs start with this agent. The new-run dialog can pick the \
                 other for one run, and settings can change it.",
            ));
        for (i, kind) in AgentKind::ALL.into_iter().enumerate() {
            let missing = missing(here, kind, cx);
            let note = match (missing, kind) {
                (true, AgentKind::Waxwing) => "Not carried for this machine's system.".into(),
                (true, _) => format!("Not installed: no `{}` here.", kind.command_name()),
                (false, AgentKind::Claude) => "Anthropic's agent, the `claude` command.".into(),
                (false, AgentKind::Copilot) => "GitHub's agent, the `copilot` command.".into(),
                (false, AgentKind::Waxwing) => waxwing_note(),
            };
            card = card.child(agent_card(t, i, kind, note, missing).when(!missing, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_default_agent(kind, window, cx)
                }))
            }));
        }
        card = card.child(
            div()
                .text_color(t.faint)
                .text_size(px(12.))
                .child("1 Claude Code · 2 GitHub Copilot · 3 Waxwing"),
        );
        Some(overlay(card))
    }

    /// This machine's host, made for the first launch's question to ask.
    pub(super) fn local_host(&self, cx: &App) -> Option<&Entity<Host>> {
        (self.hosts.iter()).find(|h| h.read(cx).target.hops.is_empty())
    }

    /// The new-run dialog's host: where its agent would start, but for a
    /// devcontainer workspace, whose container can't be asked yet.
    fn new_run_host(&self) -> Option<&Entity<Host>> {
        let ws = self.workspaces.get(self.new_run.as_ref()?.ws)?;
        (!ws.devcontainer).then_some(&ws.host)
    }

    /// Before a frame: the first launch's question has this machine's host
    /// to ask, and the new-run dialog picks an agent its host has.
    pub(super) fn fit_agents(&mut self, cx: &mut Context<Self>) {
        if self.default_agent.is_none() && self.local_host(cx).is_none() {
            self.host_for(Target { hops: Vec::new() }, cx);
        }
        let Some(on) = self.new_run.as_ref().map(|d| d.agent) else {
            return;
        };
        let host = self.new_run_host();
        if missing(host, on, cx) {
            let other = (AgentKind::ALL.into_iter()).find(|k| !missing(host, *k, cx));
            if let (Some(other), Some(d)) = (other, self.new_run.as_mut()) {
                d.agent = other;
            }
        }
    }

    pub(super) fn choose_default_agent(
        &mut self,
        kind: AgentKind,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.default_agent = Some(kind);
        if let Some(dialog) = self.new_run.as_mut() {
            dialog.agent = kind;
        }
        self.save(cx);
        self.refocus = self.add_workspace.is_none() && self.new_run.is_none();
        cx.notify();
    }

    /// The keys while the first launch's question is open: 1, 2 or 3 answers
    /// it, and the rest go nowhere, save the app's own with a modifier.
    /// Whether it took the key.
    pub(super) fn onboarding_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.default_agent.is_some() {
            return false;
        }
        let m = ev.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return false;
        }
        let kind = match ev.keystroke.key.as_str() {
            "1" => Some(AgentKind::Claude),
            "2" => Some(AgentKind::Copilot),
            "3" => Some(AgentKind::Waxwing),
            _ => None,
        };
        if let Some(kind) = kind.filter(|k| !missing(self.local_host(cx), *k, cx)) {
            self.choose_default_agent(kind, window, cx);
        }
        true
    }

    /// Asks before switching the run's agent, as it ends the conversation.
    pub(super) fn ask_switch_agent(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let kind = (self.workspaces.iter().find(|w| w.id == ws))
            .and_then(|w| w.runs.iter().find(|r| r.id == run))
            .map(|r| r.kind);
        let Some(kind) = kind else { return };
        let at = AgentKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let other = AgentKind::ALL[(at + 1) % AgentKind::ALL.len()];
        self.switching_agent = Some((ws, run, other));
        cx.notify();
    }

    pub(super) fn switch_agent_dialog(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (ws, run, to) = self.switching_agent?;
        let ws = self.workspaces.iter().find(|w| w.id == ws)?;
        let run = ws.runs.iter().find(|r| r.id == run)?;
        let from = run.kind;
        let missing = missing(Some(&run.place.host), to, cx);
        let card =
            dialog_card(t, 480.)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(agent_icon(to, 18., t))
                        .child(dialog_title(t, &format!("Switch to {}?", to.name()))),
                )
                .child(self.switch_choices(from, to, t, cx))
                .child(div().text_color(t.text).child(format!(
                    "This run's {} conversation ends, and {} starts fresh in the same folder. \
                 Nothing of the conversation is handed over.",
                    from.name(),
                    to.name()
                )))
                .when(missing, |card| {
                    card.child(div().text_color(t.error).text_size(px(12.)).child(format!(
                        "{} isn't installed where this run's agent works: no `{}` there.",
                        to.name(),
                        to.command_name()
                    )))
                })
                .when(to == AgentKind::Waxwing && !missing, |card| {
                    card.child(
                        div()
                            .text_color(t.muted)
                            .text_size(px(12.))
                            .child(waxwing_note()),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_color(t.faint)
                                .text_size(px(12.))
                                .child("Enter switches · Esc cancels"),
                        )
                        .child(div().flex_1())
                        .child(button(t, "switch-cancel", "Cancel", false).on_click(
                            cx.listener(|this, _, window, cx| this.cancel_switch_agent(window, cx)),
                        ))
                        .child(
                            button(t, "switch-agent", "Switch", true)
                                .when(missing, |b| b.opacity(0.4).cursor_default())
                                .when(!missing, |b| {
                                    b.on_click(cx.listener(|this, _, window, cx| {
                                        this.switch_agent(window, cx)
                                    }))
                                }),
                        ),
                );
        Some(overlay(card))
    }

    pub(super) fn switch_agent_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.switching_agent.is_none() {
            return false;
        }
        match ev.keystroke.key.as_str() {
            "enter" => self.switch_agent(window, cx),
            "escape" => self.cancel_switch_agent(window, cx),
            _ => {}
        }
        true
    }

    fn cancel_switch_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switching_agent = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Switches the run's agent, as asked: the old one's session ends and
    /// the new one starts in a new conversation.
    fn switch_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((ws, run, kind)) = self.switching_agent else {
            return;
        };
        let host = (self.workspaces.iter().find(|w| w.id == ws))
            .and_then(|w| w.runs.iter().find(|r| r.id == run))
            .map(|r| r.place.host.clone());
        if missing(host.as_ref(), kind, cx) {
            return;
        }
        self.switching_agent = None;
        let colors = Theme::get(cx).terminal;
        if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == ws) {
            let path = ws.path.clone();
            if let Some(run) = ws.runs.iter_mut().find(|r| r.id == run) {
                run.switch_agent(&path, kind, colors, cx);
            }
        }
        self.save(cx);
        self.focus_active(window, cx);
        cx.notify();
    }

    /// The agents a run can switch to, side by side: the one picked
    /// highlighted.
    fn switch_choices(
        &self,
        from: AgentKind,
        to: AgentKind,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().gap(px(6.));
        for (i, kind) in (AgentKind::ALL.into_iter())
            .filter(|k| *k != from)
            .enumerate()
        {
            let chosen = kind == to;
            row = row.child(
                div()
                    .id(SharedString::from(format!("switch-to-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if chosen { t.accent } else { t.border })
                    .text_size(px(12.))
                    .text_color(if chosen { t.bright } else { t.muted })
                    .when(!chosen, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(switching) = this.switching_agent.as_mut() {
                                    switching.2 = kind;
                                }
                                cx.notify();
                            }))
                    })
                    .child(agent_icon(kind, 13., t))
                    .child(kind.name()),
            );
        }
        row
    }

    /// The new-run dialog's choice of agent, side by side, those its host
    /// doesn't have grayed out.
    pub(super) fn new_run_agents(&self, t: &Theme, on: AgentKind, cx: &mut Context<Self>) -> Div {
        let host = self.new_run_host();
        let mut seg = div()
            .flex_none()
            .flex()
            .border_1()
            .border_color(t.border)
            .rounded(px(6.))
            .overflow_hidden();
        let mut absent = Vec::new();
        for (i, kind) in AgentKind::ALL.into_iter().enumerate() {
            let chosen = kind == on;
            let missing = missing(host, kind, cx);
            if missing {
                absent.push(kind.name());
            }
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("new-run-agent-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .py(px(3.))
                    .text_size(px(12.))
                    .when(i > 0, |d| d.border_l_1().border_color(t.border))
                    .text_color(if chosen { t.bright } else { t.muted })
                    .when(chosen, |d| d.bg(t.select))
                    .when(missing, |d| d.opacity(0.4))
                    .when(!chosen && !missing, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.hover).text_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(d) = this.new_run.as_mut().filter(|d| !d.busy) {
                                    d.agent = kind;
                                }
                                cx.notify();
                            }))
                    })
                    .child(agent_icon(kind, 13., t))
                    .child(kind.name()),
            );
        }
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child("Agent"),
            )
            .child(seg)
            .when(!absent.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.faint)
                        .child(format!("{} isn't installed there", absent.join(", "))),
                )
            })
    }
}

/// What's said of Waxwing where it's picked: whose key it uses, and from
/// where, as its config says.
fn waxwing_note() -> String {
    match crate::waxwing::key_source() {
        Ok(source) => format!("Ridgerunner's own agent, on your Anthropic API key from {source}."),
        Err(why) => format!("Ridgerunner's own agent. Its config doesn't read: {why}"),
    }
}

/// Whether an agent is to be grayed out on `host`: it has said the agent
/// isn't installed, and that another is. Until it has said, or when it has
/// none of them, every agent can be picked, so there's always a choice.
pub(super) fn missing(host: Option<&Entity<Host>>, kind: AgentKind, cx: &App) -> bool {
    let Some(host) = host.map(|h| h.read(cx)) else {
        return false;
    };
    host.has_agent(kind) == Some(false)
        && (AgentKind::ALL.into_iter()).any(|k| host.has_agent(k) == Some(true))
}

/// One of the first launch's choices: the agent's mark, its name and a note.
fn agent_card(t: &Theme, i: usize, kind: AgentKind, note: String, missing: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("onboarding-agent-{i}")))
        .flex()
        .items_center()
        .gap(px(12.))
        .p(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.border)
        .when(missing, |d| d.opacity(0.45))
        .when(!missing, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(t.hover).border_color(t.accent))
        })
        .child(agent_icon(kind, 24., t))
        .child(
            // Shrinks to wrap a long note, as Waxwing's key source can be.
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(t.bright).child(kind.name()))
                .child(div().text_color(t.muted).text_size(px(12.)).child(note)),
        )
}
