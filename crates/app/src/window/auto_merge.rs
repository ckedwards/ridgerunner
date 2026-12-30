//! GitHub's auto-merge for the run's pull request, turned on and off from a
//! switch in the run's chip panel, beside Close when merged. The switch
//! shows GitHub's own state, however auto-merge was turned on, and the chip
//! says "auto-merge" while it's on. It never merges by surprise: a pull
//! request that could merge as it is asks first. See
//! `docs/design/workspaces-and-runs.md`, "Closing a run once it's merged".

use super::auto_close::switch;
use super::stack::note_button;
use super::*;
use gpui_kit::component::tooltip::Tooltip;
use proto::{AutoMerge, AutoMerged, MergeMethod, MergeOptions, PullRequest};

/// A change to a pull request's auto-merge, from its run's chip panel, and
/// how it went.
pub(super) struct Flow {
    ws: u64,
    run: u32,
    number: u64,
    step: Step,
}

enum Step {
    /// Waiting on `gh`.
    Busy(Busy),
    /// It can merge as it is: merge now?
    Ready {
        method: MergeMethod,
        head: String,
        unstable: bool,
    },
    /// What went wrong, in a few words.
    Failed { doing: Busy, why: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    On,
    Off,
    Merging,
}

impl Busy {
    fn of(to: &AutoMerge) -> Self {
        match to {
            AutoMerge::On(_) => Busy::On,
            AutoMerge::Off => Busy::Off,
            AutoMerge::MergeNow { .. } => Busy::Merging,
        }
    }

    fn doing(self) -> &'static str {
        match self {
            Busy::On => "Turning auto-merge on…",
            Busy::Off => "Turning auto-merge off…",
            Busy::Merging => "Merging…",
        }
    }

    fn failed(self) -> &'static str {
        match self {
            Busy::On => "Couldn't turn auto-merge on",
            Busy::Off => "Couldn't turn auto-merge off",
            Busy::Merging => "Couldn't merge",
        }
    }
}

impl Flow {
    pub(super) fn busy(&self) -> bool {
        matches!(self.step, Step::Busy(_))
    }
}

/// The switch for a pull request, as GitHub's state and what it allows
/// have it: on or off, why it can't be flipped, if it can't, its line under
/// "Auto-merge" and its tooltip.
#[derive(Debug, PartialEq)]
struct Switch {
    on: bool,
    blocked: Option<String>,
    line: String,
    tip: String,
}

/// The switch for open pull request `pr`, with what GitHub allows for it,
/// as last asked: none while it's first asked.
fn switch_of(pr: &PullRequest, options: Option<&Result<MergeOptions, String>>) -> Switch {
    let known = options.and_then(|o| o.as_ref().ok());
    if let Some(method) = pr.auto_merge {
        let blocked = (known.is_some_and(|o| !o.can_merge))
            .then(|| "Your GitHub account can't change this pull request's auto-merge.".into());
        let tip = format!(
            "Auto-merge is on, by {}: GitHub merges it once its required checks pass \
             and its required reviews approve.",
            method.said()
        );
        return Switch {
            on: true,
            line: format!("GitHub merges it by {} once it can.", method.said()),
            tip: match &blocked {
                Some(why) => format!("{tip}\n{why}"),
                None => format!("{tip}\nClick to turn it off."),
            },
            blocked,
        };
    }
    let blocked: Result<(MergeMethod, bool), String> = if pr.draft {
        Err("A draft can't auto-merge. Mark it ready for review first.".into())
    } else {
        match options {
            None => Err("Asking GitHub what this repository allows…".into()),
            Some(Err(e)) => Err(format!("Couldn't ask GitHub: {e}.")),
            Some(Ok(o)) if !o.allowed => Err(
                "This repository doesn't allow auto-merge. It's turned on in the repository's \
                 settings on GitHub."
                    .into(),
            ),
            Some(Ok(o)) if !o.can_merge => {
                Err("Your GitHub account can't merge into this repository.".into())
            }
            Some(Ok(o)) => match o.method {
                Some(method) => Ok((method, o.merge_queue)),
                None => Err(format!(
                    "No merge method is allowed into {}, by the repository's settings and \
                     rulesets.",
                    pr.base
                )),
            },
        }
    };
    match blocked {
        Ok((method, queue)) => Switch {
            on: false,
            blocked: None,
            line: "Let GitHub merge it once its checks pass.".into(),
            tip: format!(
                "Turns on GitHub's auto-merge, by {}{}: GitHub merges it once its required \
                 checks pass and its required reviews approve. If it could merge now, you're \
                 asked first.",
                method.said(),
                if queue {
                    ", through the merge queue"
                } else {
                    ""
                }
            ),
        },
        Err(why) => Switch {
            on: false,
            line: if options.is_none() && !pr.draft {
                "Asking GitHub…".into()
            } else {
                "Not available for this pull request.".into()
            },
            tip: why.clone(),
            blocked: Some(why),
        },
    }
}

/// The question once turning auto-merge on found it could merge as it is.
fn ready_question(unstable: bool, queue: bool) -> &'static str {
    match (queue, unstable) {
        (true, false) => "Checks have passed: add it to the merge queue now?",
        (true, true) => {
            "It can merge, though checks that aren't required failed: add it to the merge \
             queue now?"
        }
        (false, false) => "Checks have passed: merge now?",
        (false, true) => "It can merge, though checks that aren't required failed: merge now?",
    }
}

impl Root {
    /// What GitHub allows for the auto-merge of the open pull request of
    /// the run at `path`, as last asked about that pull request.
    fn merge_options_of(&self, path: &str, number: u64) -> Option<&Result<MergeOptions, String>> {
        (self.merge_options.get(path))
            .filter(|(n, _)| *n == number)
            .map(|(_, o)| o)
    }

    /// Asks what GitHub allows for the auto-merge of the open pull request
    /// of run `run` of workspace `ws`, as its chip panel opens or its pull
    /// request is first known with the panel open. What was known stays
    /// while it's asked again.
    pub(super) fn ask_merge_options(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(path) = (workspace.runs.iter().find(|r| r.id == run)).map(|r| r.path.clone())
        else {
            return;
        };
        let Some(number) = workspace
            .pull_request(&path, cx)
            .filter(|pr| pr.state == "OPEN")
            .map(|pr| pr.number)
        else {
            return;
        };
        let this = cx.entity().downgrade();
        workspace.host.update(cx, |h, _| {
            h.merge_options(path.clone(), number, move |number, result, cx| {
                let _ = this.update(cx, |root, cx| {
                    root.merge_options.insert(path, (number, result));
                    cx.notify();
                });
            })
        });
    }

    /// The pull request of run `run` was just told: with its chip panel
    /// open, what GitHub allows for it is asked, unless known already.
    pub(super) fn pull_request_told(&mut self, ws: u64, path: &str, cx: &mut Context<Self>) {
        let Some(opened) = self.chip_panel.get() else {
            return;
        };
        let Some(workspace) = (self.workspaces.iter()).find(|w| w.id == ws && w.id == opened.ws)
        else {
            return;
        };
        if !(workspace.runs.iter()).any(|r| r.id == opened.run && r.path == path) {
            return;
        }
        let number = workspace.pull_request(path, cx).map(|pr| pr.number);
        if number.is_some_and(|n| self.merge_options_of(path, n).is_none()) {
            self.ask_merge_options(ws, opened.run, cx);
        }
    }

    /// The chip panel closed: a question or a failure goes with it, while a
    /// change waiting on `gh` stays to hear its answer.
    pub(super) fn chip_panel_closed(&mut self) {
        self.auto_merge.take_if(|f| !f.busy());
    }

    /// Flips the switch of run `run`'s pull request, if it can be.
    fn flip_auto_merge(&mut self, ws: u64, run: u32, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(r) = workspace.runs.iter().find(|r| r.id == run) else {
            return;
        };
        let Some(pr) = workspace.pull_request(&r.path, cx).cloned() else {
            return;
        };
        let options = self.merge_options_of(&r.path, pr.number).cloned();
        let switch = switch_of(&pr, options.as_ref());
        if switch.blocked.is_some() {
            return;
        }
        let to = match (switch.on, options) {
            (true, _) => AutoMerge::Off,
            (
                false,
                Some(Ok(MergeOptions {
                    method: Some(method),
                    ..
                })),
            ) => AutoMerge::On(method),
            _ => return,
        };
        self.change_auto_merge(ws, run, pr.number, to, cx);
    }

    /// Asks `gh`, on the run's host, for the change.
    fn change_auto_merge(
        &mut self,
        ws: u64,
        run: u32,
        number: u64,
        to: AutoMerge,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(path) = (workspace.runs.iter().find(|r| r.id == run)).map(|r| r.path.clone())
        else {
            return;
        };
        self.auto_merge = Some(Flow {
            ws,
            run,
            number,
            step: Step::Busy(Busy::of(&to)),
        });
        let host = workspace.host.clone();
        let this = cx.entity().downgrade();
        host.update(cx, |h, cx| {
            h.auto_merge(
                path.clone(),
                number,
                to.clone(),
                move |result, cx| {
                    let _ = this.update(cx, |root, cx| {
                        root.auto_merge_answered((ws, run, number), &path, &to, result, cx)
                    });
                },
                cx,
            )
        });
        cx.notify();
    }

    /// `gh`'s answer to change `to` of pull request `number` of run `run`
    /// at `path`: a change made shows at once and the pull request is asked
    /// again to be sure; one that could merge now asks.
    fn auto_merge_answered(
        &mut self,
        (ws, run, number): (u64, u32, u64),
        path: &str,
        to: &AutoMerge,
        result: Result<AutoMerged, String>,
        cx: &mut Context<Self>,
    ) {
        let busy = Busy::of(to);
        let method = match to {
            AutoMerge::On(m) | AutoMerge::MergeNow { method: m, .. } => Some(*m),
            AutoMerge::Off => None,
        };
        let ours = (self.auto_merge.as_ref())
            .is_some_and(|f| (f.ws, f.run, f.number) == (ws, run, number) && f.busy());
        let step = match result {
            Ok(AutoMerged::Done) => {
                if busy != Busy::Merging {
                    self.show_auto_merge(ws, path, number, method.filter(|_| busy == Busy::On));
                }
                None
            }
            Ok(AutoMerged::Ready { head, unstable }) => method.map(|method| Step::Ready {
                method,
                head,
                unstable,
            }),
            Err(why) => Some(Step::Failed { doing: busy, why }),
        };
        if ours {
            self.auto_merge = step.map(|step| Flow {
                ws,
                run,
                number,
                step,
            });
        }
        self.look_up_pull_request(ws, path.to_string(), true, cx);
        cx.notify();
    }

    /// Shows pull request `number` of the run at `path` with auto-merge as
    /// just changed, until it's next asked.
    fn show_auto_merge(&mut self, ws: u64, path: &str, number: u64, to: Option<MergeMethod>) {
        let mut pulls: Vec<&mut PullRequest> = Vec::new();
        if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == ws)
            && let Some(asked) = ws.pull_requests.get_mut(path)
        {
            pulls.extend(asked.pull_request.as_mut());
        }
        if let Some(stack) = self.stack_pulls.get_mut(path) {
            pulls.extend(stack.iter_mut().filter_map(|(_, pr)| pr.as_mut()));
        }
        for pr in pulls.into_iter().filter(|pr| pr.number == number) {
            pr.auto_merge = to;
        }
    }

    /// The switch in the chip's panel, Auto-merge, for the run's branch's
    /// open pull request; none without one.
    pub(super) fn auto_merge_row(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let pr = ws
            .pull_request(&run.path, cx)
            .filter(|pr| pr.state == "OPEN")?;
        let options = self.merge_options_of(&run.path, pr.number);
        let state = switch_of(pr, options);
        let queue = options.is_some_and(|o| o.as_ref().is_ok_and(|o| o.merge_queue));
        let (ws_id, run_id, number) = (ws.id, run.id, pr.number);
        let flow = (self.auto_merge.as_ref())
            .filter(|f| (f.ws, f.run, f.number) == (ws_id, run_id, number));
        let small = |d: Div| d.text_size(px(12.)).text_color(t.muted);
        let (on, line) = match flow.map(|f| &f.step) {
            Some(Step::Busy(busy)) => (*busy == Busy::On, small(div()).child(busy.doing())),
            Some(Step::Failed { doing, why }) => (
                state.on,
                small(div().flex().flex_col())
                    .child(
                        div()
                            .text_color(t.input)
                            .child(format!("{}:", doing.failed())),
                    )
                    .child(format!("{why}.")),
            ),
            Some(Step::Ready {
                method,
                head,
                unstable,
            }) => {
                let to = AutoMerge::MergeNow {
                    method: *method,
                    head: head.clone(),
                };
                let merge = if queue { "Add to queue" } else { "Merge now" };
                let question = small(div().flex().flex_col().gap(px(4.)))
                    .child(
                        div()
                            .text_color(t.bright)
                            .child(ready_question(*unstable, queue)),
                    )
                    .child(
                        "There's nothing for auto-merge to wait for, so turning it on would \
                         merge it at once.",
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .mt(px(2.))
                            .child(note_button(t, "auto-merge-now", merge, true).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.change_auto_merge(ws_id, run_id, number, to.clone(), cx)
                                }),
                            ))
                            .child(
                                note_button(t, "auto-merge-not-now", "Not now", false).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.auto_merge = None;
                                        cx.notify();
                                    }),
                                ),
                            ),
                    );
                (false, question)
            }
            None => (state.on, small(div()).child(state.line.clone())),
        };
        // Not while waiting on gh, nor while asking whether to merge now,
        // which its buttons answer.
        let flippable =
            state.blocked.is_none() && flow.is_none_or(|f| matches!(f.step, Step::Failed { .. }));
        let tip: SharedString = state.tip.into();
        Some(
            div()
                .id("auto-merge")
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .border_t_1()
                .border_color(t.border)
                .when(flippable, |d| {
                    d.cursor_pointer().hover(|s| s.bg(t.hover)).on_click(
                        cx.listener(move |this, _, _, cx| this.flip_auto_merge(ws_id, run_id, cx)),
                    )
                })
                .tooltip(move |window, cx| {
                    Tooltip::new(tip.clone())
                        .max_w(px(300.))
                        .text_size(px(12.5))
                        .build(window, cx)
                })
                .child(
                    switch(t, on).when(state.blocked.is_some() || !flippable, |d| d.opacity(0.45)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().text_color(t.bright).child("Auto-merge"))
                        .child(line),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(auto_merge: Option<MergeMethod>, draft: bool) -> PullRequest {
        PullRequest {
            number: 7,
            title: String::new(),
            url: String::new(),
            state: "OPEN".into(),
            draft,
            review: None,
            checks: (0, 0, 0),
            cancelled: 0,
            failed: None,
            base: "main".into(),
            auto_merge,
        }
    }

    fn options(allowed: bool, can_merge: bool, method: Option<MergeMethod>) -> MergeOptions {
        MergeOptions {
            allowed,
            can_merge,
            method,
            merge_queue: false,
        }
    }

    #[test]
    fn the_switch_turns_on_by_the_chosen_method_saying_it() {
        let ok = Ok(options(true, true, Some(MergeMethod::Rebase)));
        let s = switch_of(&pr(None, false), Some(&ok));
        assert!(!s.on && s.blocked.is_none());
        assert!(s.tip.contains("by rebase"), "{}", s.tip);
        let queue = Ok(MergeOptions {
            merge_queue: true,
            ..options(true, true, Some(MergeMethod::Squash))
        });
        let s = switch_of(&pr(None, false), Some(&queue));
        assert!(
            s.tip.contains("by squash, through the merge queue"),
            "{}",
            s.tip
        );
    }

    #[test]
    fn the_switch_is_on_as_github_says_however_it_was_turned_on() {
        let s = switch_of(&pr(Some(MergeMethod::Merge), false), None);
        assert!(s.on && s.blocked.is_none());
        assert!(s.tip.contains("by merge commit"), "{}", s.tip);
        assert_eq!(s.line, "GitHub merges it by merge commit once it can.");
        // Off can be asked for while GitHub's rules for turning it on
        // aren't known, or wouldn't allow it now.
        let closed = Ok(options(false, true, None));
        let s = switch_of(&pr(Some(MergeMethod::Squash), false), Some(&closed));
        assert!(s.on && s.blocked.is_none());
        let read_only = Ok(options(true, false, Some(MergeMethod::Squash)));
        let s = switch_of(&pr(Some(MergeMethod::Squash), false), Some(&read_only));
        assert!(s.blocked.is_some());
    }

    #[test]
    fn the_switch_says_why_it_cannot_turn_on() {
        let blocked = |pr: PullRequest, options: Option<Result<MergeOptions, String>>| {
            let s = switch_of(&pr, options.as_ref());
            assert!(!s.on);
            assert_eq!(Some(&s.tip), s.blocked.as_ref());
            s.blocked.unwrap()
        };
        let ok = || Some(Ok(options(true, true, Some(MergeMethod::Squash))));
        assert!(blocked(pr(None, true), ok()).contains("draft"));
        assert!(blocked(pr(None, false), None).contains("Asking GitHub"));
        let failed = Some(Err("HTTP 502".to_string()));
        assert_eq!(
            blocked(pr(None, false), failed),
            "Couldn't ask GitHub: HTTP 502."
        );
        let not_allowed = Some(Ok(options(false, true, Some(MergeMethod::Squash))));
        assert!(blocked(pr(None, false), not_allowed).contains("doesn't allow auto-merge"));
        let read_only = Some(Ok(options(true, false, Some(MergeMethod::Squash))));
        assert!(blocked(pr(None, false), read_only).contains("can't merge"));
        let no_method = Some(Ok(options(true, true, None)));
        assert!(blocked(pr(None, false), no_method).contains("into main"));
    }

    #[test]
    fn the_question_says_how_it_would_merge() {
        assert_eq!(
            ready_question(false, false),
            "Checks have passed: merge now?"
        );
        assert!(ready_question(true, false).contains("aren't required failed"));
        assert!(ready_question(false, true).contains("merge queue"));
    }
}
