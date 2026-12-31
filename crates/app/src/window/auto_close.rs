//! A run set to close itself once its work is merged: its worktree removed
//! and its branches deleted, when its pull request merges, or for a stack,
//! every one of its pull requests. All or nothing: when they've merged, it
//! closes only if all of it is safe to delete, as a close without asking
//! would; otherwise it's no longer set, and its ◷ turns amber and says why.
//! On screen, a countdown gives a moment to keep it open. See
//! `docs/design/workspaces-and-runs.md`, "Closing a run once it's merged".

use super::*;
use gpui_kit::component::tooltip::Tooltip;

/// How long the countdown over a run on screen lasts, in seconds.
const COUNTDOWN: u32 = 10;
/// How often a set run's pull requests are asked about, on screen or not.
const ASK_EVERY: Duration = Duration::from_secs(60);
/// How often the set runs are looked over for one due an ask.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(15);

/// The countdown over the run on screen, whose pull requests have merged.
pub(super) struct Countdown {
    ws: u64,
    run: u32,
    left: u32,
    serial: u64,
}

/// A set run's close being checked, once its pull requests have merged.
pub(super) struct Check {
    ws: u64,
    run: u32,
    plan: close_plan::Plan,
    /// A file of the run's has unsaved edits, which a close would lose.
    unsaved: bool,
    serial: u64,
}

fn serial() -> u64 {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Whether a run's work is merged: every one of its branches has a pull
/// request, and each was merged.
pub(super) fn all_merged(pulls: &[(String, Option<proto::PullRequest>)]) -> bool {
    !pulls.is_empty()
        && (pulls.iter()).all(|(_, pr)| pr.as_ref().is_some_and(|p| p.state == "MERGED"))
}

/// What the status bar says once a set run has closed.
fn closed_text(worktree: bool, branches: usize) -> String {
    let branches = match branches {
        0 => None,
        1 => Some("1 branch".to_string()),
        n => Some(format!("{n} branches")),
    };
    match (worktree, branches) {
        (true, Some(b)) => format!("Closed when merged: worktree and {b} deleted."),
        (true, None) => "Closed when merged: worktree deleted.".into(),
        (false, Some(b)) => format!("Closed when merged: {b} deleted."),
        (false, None) => "Closed when merged.".into(),
    }
}

/// The ◷'s tooltip: what it means, or why the run didn't close.
fn mark_text(run: &Run, in_checkout: bool) -> String {
    match &run.stopped {
        Some(why) => {
            let mut why = why.clone();
            if let Some(first) = why.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            format!("Didn't close when merged\n{why}.")
        }
        None if in_checkout => "Closes when merged\nThen deletes its branches.".into(),
        None => "Closes when merged\nThen deletes its worktree and branches.".into(),
    }
}

impl Root {
    /// Sets run `id` of workspace `ws` to close when merged, or unsets it.
    /// Either way, the amber of one that didn't close goes.
    pub(super) fn set_close_when_merged(
        &mut self,
        ws: u64,
        id: u32,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(run) =
            (self.workspace_by_id(ws)).and_then(|w| w.runs.iter_mut().find(|r| r.id == id))
        else {
            return;
        };
        run.close_when_merged = on;
        run.stopped = None;
        run.merge_asked = None;
        if !on {
            self.countdown.take_if(|c| (c.ws, c.run) == (ws, id));
            self.checks.retain(|c| (c.ws, c.run) != (ws, id));
        }
        self.save(cx);
        self.watch_merges(cx);
        cx.notify();
    }

    /// Asks after the pull requests of every run set to close when merged,
    /// on screen or not, once a minute each.
    pub(super) fn watch_merges(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut asks = Vec::new();
        let busy: Vec<(u64, u32)> = (self.countdown.iter().map(|c| (c.ws, c.run)))
            .chain(self.checks.iter().map(|c| (c.ws, c.run)))
            .collect();
        for ws in &mut self.workspaces {
            let host = ws.host.read(cx);
            for run in &mut ws.runs {
                let due = run
                    .merge_asked
                    .is_none_or(|at| now.duration_since(at) >= ASK_EVERY);
                if !run.close_when_merged || !due || busy.contains(&(ws.id, run.id)) {
                    continue;
                }
                let branches =
                    close_plan::run_branches(host.branch(&run.path), host.stack(&run.path));
                if branches.is_empty() {
                    continue;
                }
                run.merge_asked = Some(now);
                asks.push((ws.id, run.id, ws.host.clone(), run.path.clone(), branches));
            }
        }
        for (ws, id, host, path, branches) in asks {
            let this = cx.entity().downgrade();
            host.update(cx, |h, _| {
                h.stack_pull_requests(path, branches, move |result, cx| {
                    if result.is_ok_and(|pulls| all_merged(&pulls)) {
                        let _ = this.update(cx, |root, cx| root.merged(ws, id, cx));
                    }
                })
            });
        }
    }

    /// Whether run `id` of workspace `ws` is the one on screen.
    fn is_on_screen(&self, ws: u64, id: u32) -> bool {
        !self.overview
            && (self.workspace()).is_some_and(|w| w.id == ws && w.run().is_some_and(|r| r.id == id))
    }

    fn is_set(&self, ws: u64, id: u32) -> bool {
        (self.workspaces.iter())
            .find(|w| w.id == ws)
            .and_then(|w| w.runs.iter().find(|r| r.id == id))
            .is_some_and(|r| r.close_when_merged)
    }

    /// Run `id`'s pull requests have all merged: on screen, the countdown
    /// first; off screen, its close is checked at once.
    fn merged(&mut self, ws: u64, id: u32, cx: &mut Context<Self>) {
        let busy = (self.countdown.as_ref()).is_some_and(|c| (c.ws, c.run) == (ws, id))
            || self.checks.iter().any(|c| (c.ws, c.run) == (ws, id));
        if busy || !self.is_set(ws, id) {
            return;
        }
        if !self.is_on_screen(ws, id) {
            return self.check_close(ws, id, cx);
        }
        let serial = serial();
        self.countdown = Some(Countdown {
            ws,
            run: id,
            left: COUNTDOWN,
            serial,
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let going = this.update(cx, |root, cx| root.count_down(serial, cx));
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// A second of the countdown gone. At its end, or once the run is left,
    /// its close is checked. Whether it goes on.
    fn count_down(&mut self, serial: u64, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.countdown.as_mut().filter(|c| c.serial == serial) else {
            return false;
        };
        c.left = c.left.saturating_sub(1);
        let (ws, id, left) = (c.ws, c.run, c.left);
        cx.notify();
        if left > 0 && self.is_on_screen(ws, id) {
            return true;
        }
        self.countdown = None;
        self.check_close(ws, id, cx);
        false
    }

    /// Checks whether all of run `id` is safe to delete, as a close without
    /// asking does, and closes it once it is, or unsets it if it isn't.
    fn check_close(&mut self, ws: u64, id: u32, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(run) = workspace.runs.iter().find(|r| r.id == id) else {
            return;
        };
        let host = workspace.host.clone();
        let repo = workspace.path.clone();
        let group = {
            let h = host.read(cx);
            let checked_out = h.branch(&run.path);
            let branches = close_plan::run_branches(checked_out, h.stack(&run.path));
            let worktree = run.path != workspace.path;
            close_plan::Group::new(run.path.clone(), worktree, checked_out, branches)
        };
        let unsaved = !unsaved_edits(workspace, Some(id), cx).is_empty();
        let plan = close_plan::Plan::new(vec![group]);
        let (trees, branches) = (plan.tree_paths(), plan.branch_names());
        let serial = serial();
        self.checks.push(Check {
            ws,
            run: id,
            plan,
            unsaved,
            serial,
        });
        if !unsaved {
            self.ask_plan(
                &host,
                repo,
                trees,
                branches,
                move |root, heard, cx| {
                    if let Some(c) = root.checks.iter_mut().find(|c| c.serial == serial) {
                        c.plan.hear(heard);
                    }
                    root.close_checked_when_merged(serial, cx);
                },
                cx,
            );
        }
        self.close_checked_when_merged(serial, cx);
    }

    /// Something a set run's close waits on has come: it closes once all of
    /// it is known safe, or is unset with why once anything isn't.
    fn close_checked_when_merged(&mut self, serial: u64, cx: &mut Context<Self>) {
        let Some(at) = self.checks.iter().position(|c| c.serial == serial) else {
            return;
        };
        let check = &self.checks[at];
        let stopped = match check.plan.settled() {
            _ if check.unsaved => Some("unsaved edits".to_string()),
            close_plan::Settled::Waiting => return,
            close_plan::Settled::Safe => None,
            close_plan::Settled::Unsafe => Some(
                (check.plan.blocker()).unwrap_or_else(|| "something couldn't be checked".into()),
            ),
        };
        let check = self.checks.remove(at);
        let Some(index) = self.workspaces.iter().position(|w| w.id == check.ws) else {
            return;
        };
        let ws = &mut self.workspaces[index];
        let Some(run) = (ws.runs.iter_mut())
            .find(|r| r.id == check.run)
            .filter(|r| r.close_when_merged)
        else {
            // Unset, or closed, meanwhile.
            return;
        };
        if let Some(why) = stopped {
            run.close_when_merged = false;
            run.stopped = Some(why);
            self.save(cx);
            cx.notify();
            return;
        }
        let path = run.path.clone();
        let ws = &self.workspaces[index];
        let Some(run) = ws.runs.iter().find(|r| r.id == check.run) else {
            return;
        };
        let name = ws.run_name(run);
        let (worktree, branches) = check.plan.going(&path);
        let text = closed_text(worktree, branches.len());
        let this = cx.entity().downgrade();
        let done: Done = Box::new(move |result, cx| {
            if result.is_ok() {
                let _ = this.update(cx, |root, cx| {
                    root.tell_news(Source::Run(name), text, cx);
                    cx.notify();
                });
            }
        });
        let removing = Removing { worktree, branches };
        self.close_run(index, check.run, removing, Some(done), cx);
        self.save(cx);
        cx.notify();
    }

    /// The run on screen has changed: the amber of one that didn't close
    /// goes once it's shown.
    pub(super) fn shown_changed(&mut self, cx: &mut Context<Self>) {
        let shown = (!self.overview)
            .then(|| self.workspace())
            .flatten()
            .and_then(|w| w.run().map(|r| (w.id, r.id)));
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        self.keep_shown_current(cx);
        let Some((ws, id)) = shown else {
            return;
        };
        let run = (self.workspace_by_id(ws)).and_then(|w| w.runs.iter_mut().find(|r| r.id == id));
        if let Some(run) = run.filter(|r| r.stopped.is_some()) {
            run.stopped = None;
            self.save_soon(cx);
        }
    }

    /// The ◷ of a run set to close when merged, purple, or amber once it
    /// didn't; hovered, it says which. None for any other run.
    pub(super) fn close_mark(
        &self,
        ws: &Workspace,
        run: &Run,
        place: &str,
        t: &Theme,
    ) -> Option<Stateful<Div>> {
        if !run.close_when_merged && run.stopped.is_none() {
            return None;
        }
        let text: SharedString = mark_text(run, run.path == ws.path).into();
        let color = match run.stopped {
            Some(_) => t.input,
            None => t.merged,
        };
        Some(
            div()
                .id(SharedString::from(format!(
                    "close-mark-{place}-{}-{}",
                    ws.id, run.id
                )))
                .flex_none()
                .text_size(px(14.))
                .line_height(px(14.))
                .text_color(color)
                .child("◷")
                .tooltip(move |window, cx| {
                    Tooltip::new(text.clone())
                        .max_w(px(300.))
                        .text_size(px(12.5))
                        .build(window, cx)
                }),
        )
    }

    /// The countdown, over the run on screen as its pull requests merged:
    /// Keep open unsets it, and Close now doesn't wait.
    pub(super) fn countdown_bar(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let c = (self.countdown.as_ref()).filter(|c| (c.ws, c.run) == (ws.id, run.id))?;
        let (ws_id, id) = (ws.id, run.id);
        let gone = (COUNTDOWN - c.left) as f32 / COUNTDOWN as f32;
        let link = |id: &'static str, label: &'static str, color: Hsla| {
            div()
                .id(id)
                .flex_none()
                .px(px(6.))
                .cursor_pointer()
                .text_color(color)
                .hover(|s| s.text_color(t.bright))
                .child(label)
        };
        Some(
            div()
                .relative()
                .flex_none()
                .h(px(26.))
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(12.))
                .pr(px(6.))
                .text_size(px(12.))
                .bg(t.merged.opacity(0.12))
                .border_b_1()
                .border_color(t.merged.opacity(0.4))
                .child(div().flex_none().text_color(t.merged).child("◷"))
                .child(
                    div()
                        .flex_none()
                        .text_color(t.bright)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Merged."),
                )
                .child(
                    div()
                        .text_color(t.text)
                        .child(format!("Closing in {} s.", c.left)),
                )
                .child(div().flex_1())
                .child(
                    link("countdown-keep", "Keep open", t.accent).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.countdown = None;
                            this.set_close_when_merged(ws_id, id, false, cx);
                        },
                    )),
                )
                .child(
                    link("countdown-close", "Close now", t.merged).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.countdown = None;
                            this.check_close(ws_id, id, cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .h(px(2.))
                        .w(relative(gone))
                        .bg(t.merged),
                ),
        )
    }

    /// The switch in the chip's panel: Close when merged, and what it does.
    pub(super) fn close_when_merged_row(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = run.close_when_merged;
        let (ws_id, id) = (ws.id, run.id);
        let what = match (&run.stopped, run.path == ws.path) {
            (Some(why), _) => div()
                .child(
                    div()
                        .text_color(t.input)
                        .child("◷ Didn't close when merged:"),
                )
                .child(div().text_color(t.muted).child(format!("{why}."))),
            (None, true) => div().child("Then delete its branches."),
            (None, false) => div().child("Then delete its worktree and branches."),
        };
        div()
            .id("close-when-merged")
            .flex()
            .items_start()
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .border_t_1()
            .border_color(t.border)
            .cursor_pointer()
            .hover(|s| s.bg(t.hover))
            .on_click(
                cx.listener(move |this, _, _, cx| this.set_close_when_merged(ws_id, id, !on, cx)),
            )
            .child(switch(t, on))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().text_color(t.bright).child("Close when merged"))
                    .child(
                        what.flex()
                            .flex_wrap()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .text_color(t.muted),
                    ),
            )
    }
}

/// A small on and off switch.
pub(super) fn switch(t: &Theme, on: bool) -> Div {
    div()
        .flex_none()
        .mt(px(1.))
        .w(px(28.))
        .h(px(16.))
        .rounded_full()
        .border_1()
        .border_color(if on { t.merged } else { t.faint })
        .bg(if on { t.merged } else { t.chrome })
        .flex()
        .items_center()
        .px(px(2.))
        .when(on, |d| d.justify_end())
        .child(
            div()
                .size(px(10.))
                .rounded_full()
                .bg(if on { t.bright } else { t.muted }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(state: &str) -> Option<proto::PullRequest> {
        Some(proto::PullRequest {
            number: 1,
            title: String::new(),
            url: String::new(),
            state: state.into(),
            draft: false,
            review: None,
            checks: (0, 0, 0),
            cancelled: 0,
            failed: None,
            base: "main".into(),
            auto_merge: None,
        })
    }

    #[test]
    fn it_is_merged_once_every_branch_has_a_merged_pull_request() {
        let pulls = |states: &[Option<&str>]| -> Vec<(String, Option<proto::PullRequest>)> {
            (states.iter().enumerate())
                .map(|(i, s)| (format!("b{i}"), s.and_then(pr)))
                .collect()
        };
        assert!(all_merged(&pulls(&[Some("MERGED")])));
        assert!(all_merged(&pulls(&[Some("MERGED"), Some("MERGED")])));
        assert!(!all_merged(&pulls(&[Some("MERGED"), Some("OPEN")])));
        assert!(!all_merged(&pulls(&[Some("MERGED"), None])));
        assert!(!all_merged(&pulls(&[Some("CLOSED")])));
        assert!(!all_merged(&[]));
    }

    #[test]
    fn the_closed_notice_says_what_went() {
        assert_eq!(
            closed_text(true, 3),
            "Closed when merged: worktree and 3 branches deleted."
        );
        assert_eq!(
            closed_text(true, 1),
            "Closed when merged: worktree and 1 branch deleted."
        );
        assert_eq!(
            closed_text(false, 2),
            "Closed when merged: 2 branches deleted."
        );
        assert_eq!(closed_text(false, 0), "Closed when merged.");
    }
}
