//! The lookout: the run in a repository's main checkout, which reads, answers
//! and starts runs. Its item stays at the start of the run strip, with a
//! padlock: while that's locked, neither its agent nor the app writes in the
//! checkout, and only the user unlocks it.

use super::*;
use crate::workspace::{Flow, LOOKOUT};
use gpui_kit::component::tooltip::Tooltip;

/// How work goes in the folder at `place`, on `target`: with a lookout in a
/// repository's main checkout. A container opened as it is has one run, and
/// a worktree opened as a workspace is a line of work already.
pub(super) fn flow_of(place: &Place, target: &Target) -> Flow {
    match place.main && !start_run::plain_container(target) {
        true => Flow::Worktrees,
        false => Flow::Folder,
    }
}

impl Root {
    /// Asks the host of workspace `id` what its folder is, and so how work
    /// goes in it: for one saved or opened without knowing.
    pub(super) fn ask_flow(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace_by_id(id) else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let this = cx.entity().downgrade();
        host.update(cx, |h, _| {
            h.probe(path, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    let flow = (root.workspace_by_id(id)).and_then(|ws| {
                        let target = &ws.host.read(cx).target;
                        Some(flow_of(result.as_ref().ok()?, target))
                    });
                    root.flow_known(id, flow, cx);
                });
            })
        });
    }

    /// How work goes in workspace `id` is known, or can't be: it gets its
    /// lookout, or its run in the folder itself.
    fn flow_known(&mut self, id: u64, flow: Option<Flow>, cx: &mut Context<Self>) {
        let colors = Theme::get(cx).terminal;
        let agent = self.default_agent.unwrap_or_default();
        let Some(ws) = self.workspace_by_id(id) else {
            return;
        };
        if let Some(flow) = flow {
            ws.learn_flow(flow, agent, colors, cx);
        }
        if !ws.has_lookout() {
            if ws.runs.is_empty() && ws.pending.is_empty() {
                let (path, place) = (ws.path.clone(), ws.plain(&ws.path));
                let start = Start {
                    agent,
                    ..Start::default()
                };
                ws.add_run(path, place, start, colors, cx);
            }
            self.start_waiting(id, true, cx);
        }
        self.keep_shown_current(cx);
        self.refocus = true;
        self.save(cx);
        cx.notify();
    }

    /// Brings up the containers of workspace `id`'s saved runs: of those in
    /// its checkout, or of the others.
    pub(super) fn start_waiting(&mut self, id: u64, checkout: bool, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace_by_id(id) else {
            return;
        };
        let waiting: Vec<_> = (ws.pending.iter())
            .filter(|p| (p.path == ws.path) == checkout)
            .map(|p| (p.id, p.path.clone(), p.credentials))
            .collect();
        for (run, path, credentials) in waiting {
            self.container_run(
                id,
                Some(run),
                path,
                credentials,
                Start::default(),
                cx,
                move |root, result, _| {
                    if let (Err(e), Some(ws)) = (result, root.workspace_by_id(id))
                        && let Some(p) = ws.pending.iter_mut().find(|p| p.id == run)
                    {
                        p.error = Some(e);
                    }
                },
            );
        }
    }

    /// A press on the padlock: locks the lookout of workspace `ws` again at
    /// once, and asks before unlocking it.
    pub(super) fn turn_padlock(&mut self, ws: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.strip_menu = None;
        let Some(workspace) = self.workspace_by_id(ws).filter(|w| w.has_lookout()) else {
            return;
        };
        if workspace.unlocked {
            self.set_unlocked(ws, false, cx);
        } else {
            self.unlocking = Some(ws);
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn set_unlocked(&mut self, ws: u64, unlocked: bool, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace_by_id(ws) {
            ws.set_unlocked(unlocked, cx);
            let id = ws.id;
            self.save(cx);
            // What waited while it was the user's comes in, if that's by itself.
            if !unlocked {
                self.keep_current(id, true, cx);
            }
            cx.notify();
        }
    }

    /// Ends the question that comes before unlocking: `yes` unlocks.
    fn answer_unlock(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.unlocking.take()
            && yes
        {
            self.set_unlocked(ws, true, cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// The question's keys: Enter unlocks and Esc cancels.
    pub(super) fn unlock_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "enter" => self.answer_unlock(true, window, cx),
            "escape" => self.answer_unlock(false, window, cx),
            _ => {}
        }
    }

    pub(super) fn unlock_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.unlocking?;
        let ws = self.workspaces.iter().find(|w| w.id == id)?;
        let card = dialog_card(t, 480.)
            .child(dialog_title(t, "Unlock the lookout?"))
            .child(div().text_color(t.text).child(format!(
                "You and its agent will be able to edit files, commit and switch branches in \
                 {}'s main checkout, {}. It stays unlocked until you lock it again.",
                ws.name, ws.path
            )))
            .child(div().text_color(t.muted).child(
                "For a change to the code, a run keeps it apart, to try and review by itself.",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button(t, "unlock-run", "Start a run instead", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.unlocking = None;
                                this.open_new_run(window, cx);
                            }),
                        ),
                    )
                    .child(div().flex_1())
                    .child(button(t, "unlock-cancel", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| this.answer_unlock(false, window, cx)),
                    ))
                    .child(button(t, "unlock-confirm", "Unlock", true).on_click(
                        cx.listener(|this, _, window, cx| this.answer_unlock(true, window, cx)),
                    )),
            );
        Some(overlay(card))
    }

    /// The lookout at the start of the run strip, with a line after it: its
    /// agent's state, its name, and its padlock, amber while unlocked. It
    /// has no ×, isn't renamed, and stays in its place.
    pub(super) fn lookout_item(
        &self,
        ws: &Workspace,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let run = ws.lookout()?;
        let selected = ws.active_run == 0;
        let color = if selected { t.bright } else { t.muted };
        let (ws_id, run_id) = (ws.id, run.id);
        let tip = SharedString::from(match ws.unlocked {
            true => format!(
                "{}'s main checkout. Unlocked: its agent can edit, commit and switch branches \
                 here too.",
                ws.name
            ),
            false => format!(
                "{}'s main checkout. Its agent reads, answers and starts runs; the files here \
                 aren't edited.",
                ws.name
            ),
        });
        let (path, padlock, lock_tip) = match ws.unlocked {
            true => ("icons/lock-open.svg", t.input, "Unlocked. Click to lock"),
            false => (
                "icons/lock.svg",
                t.faint,
                "Locked: edits, commits and branch switches are refused here. Click to unlock",
            ),
        };
        let item = div()
            .id("lookout")
            .flex_none()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(8.))
            .pr(px(4.))
            .py(px(2.))
            .rounded(px(4.))
            .text_size(px(12.5))
            .text_color(color)
            .when(selected, |d| d.bg(t.raised))
            .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
            // Not over its menu, which opens in the same place.
            .when(self.strip_menu.is_none(), |d| {
                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.select_run(0, window, cx);
                    // As a run's in the strip: what it shows has the keys.
                    window.prevent_default();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.strip_menu = Some((run_id, ev.position));
                    cx.notify();
                }),
            )
            .child(state_dot(t, run.state(cx).0))
            .child(
                svg()
                    .path("icons/binoculars.svg")
                    .size(px(14.))
                    .flex_none()
                    .text_color(color),
            )
            .child(LOOKOUT)
            .child(
                tab_bar::own_press(
                    div()
                        .id("padlock")
                        .flex_none()
                        .p(px(3.))
                        .rounded(px(3.))
                        .hover(|s| s.bg(t.hover))
                        .tooltip(move |window, cx| Tooltip::new(lock_tip).build(window, cx))
                        .child(svg().path(path).size(px(12.)).text_color(padlock)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.turn_padlock(ws_id, window, cx);
                })),
            );
        Some(
            div()
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .pl(px(8.))
                .child(item)
                .child(div().ml(px(8.)).w(px(1.)).h(px(14.)).bg(t.border)),
        )
    }

    /// The lookout's menu, from a right click on it: the padlock's.
    pub(super) fn lookout_menu(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (id, unlocked) = (ws.id, ws.unlocked);
        let (icon, label) = match unlocked {
            true => (icon::LOCK, "Lock the lookout"),
            false => (icon::UNLOCK, "Unlock the lookout…"),
        };
        context_menu(t)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.strip_menu = None;
                cx.notify();
            }))
            .child(
                context_item(t, "strip-menu-padlock", icon, label, None).on_click(
                    cx.listener(move |this, _, window, cx| this.turn_padlock(id, window, cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repositorys_main_checkout_has_a_lookout() {
        let place = |main| Place {
            path: "/w/shop".into(),
            git: true,
            main,
            devcontainer: false,
        };
        let on = |target| Target::parse(target).unwrap();
        assert_eq!(flow_of(&place(true), &on("local")), Flow::Worktrees);
        assert_eq!(flow_of(&place(true), &on("ssh:devbox")), Flow::Worktrees);
        // A worktree opened as a workspace, or a folder with no repository.
        assert_eq!(flow_of(&place(false), &on("local")), Flow::Folder);
        // A container opened as it is has one run.
        assert_eq!(flow_of(&place(true), &on("docker:web")), Flow::Folder);
    }
}
