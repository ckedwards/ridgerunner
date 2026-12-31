//! Where a run is: one chip at the end of its tab row, with its branch, its
//! place in its `gh stack` stack and its pull request, opening a panel drawn
//! after GitHub's stack panel, where a click moves the run along the stack
//! and Add to stack makes a branch on top, or Create stack, for a branch in
//! none, starts one with it; or, for a branch of a stack made elsewhere and
//! not yet here, Get the whole stack brings it. Missing or signed-out `gh`,
//! and a missing `gh stack`, are said on the chip and in the panel, with Fix
//! with AI for what the agent can install; for a branch in no stack, a
//! missing `gh stack` only grays out Create stack. Also Branch mode's base before
//! there's a pull request, and the run's ⋯ menu. The page never moves the run.

use super::*;
use gpui::{Anchor, ClipboardItem, point};
use gpui_kit::component::tooltip::Tooltip;
use proto::{GhStatus, PullRequest, StackMove};

/// A new branch's name, typed in the chip's panel, for the run it goes on.
pub(super) struct NamingBranch {
    ws: u64,
    run: u32,
    name: Entity<InputState>,
}

/// An open chip panel or ⋯ menu: its run. It hangs from the chip or the ⋯,
/// wherever on them it was clicked.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Opened {
    pub(super) ws: u64,
    pub(super) run: u32,
}

/// What's wrong with `gh` on the run's host, where it matters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum GhProblem {
    NotInstalled,
    SignedOut,
    NoStack,
}

impl GhProblem {
    /// For the chip.
    fn word(self) -> &'static str {
        match self {
            GhProblem::NotInstalled => "no gh",
            GhProblem::SignedOut => "gh signed out",
            GhProblem::NoStack => "no gh stack",
        }
    }

    fn title(self) -> &'static str {
        match self {
            GhProblem::NotInstalled => "gh isn't installed.",
            GhProblem::SignedOut => "gh isn't signed in.",
            GhProblem::NoStack => "gh stack isn't installed.",
        }
    }

    fn why(self) -> &'static str {
        match self {
            GhProblem::NotInstalled => {
                "Without it the run's pull request can't be looked up, nor its stack moved along."
            }
            GhProblem::SignedOut => "Without it the run's pull request can't be looked up.",
            GhProblem::NoStack => "This branch is in a stack, but the run can't move along it.",
        }
    }

    /// The fix to copy: a command, or for gh itself, where to get it.
    fn fix(self) -> &'static str {
        match self {
            GhProblem::NotInstalled => "https://cli.github.com",
            GhProblem::SignedOut => "gh auth login",
            GhProblem::NoStack => "gh extension install github/gh-stack",
        }
    }

    /// What the agent is asked, for Fix with AI; none for signing in,
    /// which is the user's to do.
    fn request(self) -> Option<&'static str> {
        match self {
            GhProblem::NotInstalled => Some(
                "Ridgerunner needs the GitHub CLI, gh, on this machine for this run's pull \
                 request and stack, and it isn't installed. Please install gh the way this \
                 system installs software, check that `gh --version` works, and tell me when \
                 it's done. Don't sign it in: I'll run `gh auth login` myself.",
            ),
            GhProblem::NoStack => Some(
                "Ridgerunner needs the gh stack extension on this machine to make stacks of \
                 branches and move runs along them, and it isn't installed. Please install it \
                 with `gh extension install github/gh-stack`, check that `gh stack --version` \
                 works, and tell me when it's done.",
            ),
            GhProblem::SignedOut => None,
        }
    }
}

/// What's wrong with `gh` for the run at `path`, for its chip and panel.
pub(super) fn gh_problem(ws: &Workspace, path: &str, cx: &App) -> Option<GhProblem> {
    let host = ws.host.read(cx);
    let in_stack = host.stack(path).is_some() || host.remote_stack(path).is_some();
    problem_of(host.gh(path)?, in_stack)
}

/// What's wrong with `gh`, only where it matters: a missing or signed-out
/// `gh` for a repository on GitHub, a missing `gh stack` for a branch in a
/// stack, here or on GitHub.
fn problem_of(gh: GhStatus, in_stack: bool) -> Option<GhProblem> {
    if !gh.installed {
        (gh.on_github || in_stack).then_some(GhProblem::NotInstalled)
    } else if !gh.signed_in && gh.on_github {
        Some(GhProblem::SignedOut)
    } else if !gh.stack && in_stack {
        Some(GhProblem::NoStack)
    } else {
        None
    }
}

/// The panel's Create stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CreateStack {
    Ready,
    /// Grayed out, with why and the fix.
    NeedsGhStack,
    Absent,
}

/// Create stack, by `gh` as last asked: for a branch in no stack, here or
/// on GitHub. Without `gh stack` it's grayed out where `gh` is otherwise
/// ready and the repository is on GitHub; elsewhere it's left out, as it is
/// until `gh` is known. The chip says nothing of it, so whoever doesn't use
/// stacks isn't nagged.
fn create_stack(gh: Option<GhStatus>, in_stack: bool) -> CreateStack {
    match gh {
        Some(gh) if !in_stack && gh.stack => CreateStack::Ready,
        Some(gh) if !in_stack && gh.on_github && problem_of(gh, in_stack).is_none() => {
            CreateStack::NeedsGhStack
        }
        _ => CreateStack::Absent,
    }
}

/// What Branch mode compares the run at `path` with: its open pull
/// request's base, which on GitHub is the branch below; else, before
/// there's one, the branch below in its stack; else the default branch.
pub(super) fn branch_base(ws: &Workspace, path: &str, cx: &App) -> Option<String> {
    let host = ws.host.read(cx);
    let from_pull_request = ws
        .pull_request(path, cx)
        .filter(|pr| pr.state == "OPEN")
        .map(|pr| pr.base.clone());
    from_pull_request.or_else(|| host.stack(path).map(|s| s.below().to_string()))
}

/// A pull request's state, when it isn't simply open, and its review, each
/// in its color.
pub(super) fn review_words(pr: &PullRequest, t: &Theme) -> Vec<(&'static str, Hsla)> {
    let state = match (pr.state.as_str(), pr.draft) {
        ("MERGED", _) => Some(("merged", t.renamed)),
        ("CLOSED", _) => Some(("closed", t.muted)),
        (_, true) => Some(("draft", t.muted)),
        _ => None,
    };
    let review = match pr.review.as_deref() {
        Some("APPROVED") => Some(("approved", t.added)),
        Some("CHANGES_REQUESTED") => Some(("changes asked", t.deleted)),
        Some("REVIEW_REQUIRED") => Some(("review needed", t.muted)),
        _ => None,
    };
    state.into_iter().chain(review).collect()
}

/// A pull request's state, review and checks, each in its color, as the
/// chip and the panel show them.
pub(super) fn pull_request_marks(pr: &PullRequest, t: &Theme) -> Vec<Div> {
    let (passed, failed, pending) = pr.checks;
    let checks = match (failed, pending) {
        (0, _) if pr.cancelled > 0 => Some((format!("✗ {}", pr.cancelled), t.deleted)),
        (0, 0) if passed > 0 => Some((format!("✓ {passed}"), t.added)),
        (0, 0) => None,
        (0, n) => Some((format!("● {n}"), t.input)),
        (n, _) => Some((format!("✗ {n}"), t.deleted)),
    };
    // In the purple of Close when merged's ◷, as the two go together.
    let auto_merge = (pr.state == "OPEN" && pr.auto_merge.is_some())
        .then(|| ("auto-merge".to_string(), t.merged));
    review_words(pr, t)
        .into_iter()
        .map(|(s, c)| (s.to_string(), c))
        .chain(checks)
        .chain(auto_merge)
        .map(|(s, c)| div().flex_none().text_color(c).child(s))
        .collect()
}

impl Root {
    /// Gives the shown run's files the base it compares with, as its
    /// pull request or stack last said.
    pub(super) fn sync_base(&mut self, cx: &mut Context<Self>) {
        if self.overview {
            return;
        }
        let Some(ws) = self.workspaces.get(self.active) else {
            return;
        };
        let Some(run) = ws.run() else { return };
        let base = branch_base(ws, &run.path, cx);
        run.changes.update(cx, |c, cx| c.set_base(base, cx));
    }

    /// Moves the run along its stack, through `gh stack` on the workspace's
    /// host; the branch, its pull request and the files follow from the
    /// checkout. What went wrong shows as a notice.
    pub(super) fn move_in_stack(
        &mut self,
        ws: u64,
        run: u32,
        to: StackMove,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some((path, from)) = (workspace.runs.iter().find(|r| r.id == run))
            .map(|r| (r.path.clone(), Source::Run(workspace.run_name(r))))
        else {
            return;
        };
        let this = cx.entity().downgrade();
        workspace.host.update(cx, |h, cx| {
            h.move_in_stack(
                path,
                to,
                move |result, cx| {
                    if let Err(e) = result {
                        let _ = this.update(cx, |root, cx| {
                            root.tell(from, format!("gh stack: {e}"));
                            cx.notify();
                        });
                    }
                },
                cx,
            )
        });
    }

    /// Opens the run's chip panel, or closes it if it's open: asks again
    /// about `gh`, for the run's pull request, without waiting out the
    /// minute, and for the stack's other pull requests; or, for a branch in
    /// no stack here, whether its pull request is in one on GitHub.
    fn toggle_chip_panel(
        &mut self,
        ws: u64,
        run: u32,
        clicked: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.run_menu.close();
        if !self.chip_panel.toggle(Opened { ws, run }, Some(clicked)) {
            self.naming_branch = None;
            self.chip_panel_closed();
            cx.notify();
            return;
        }
        self.chip_panel_closed();
        self.keep_shown_current(cx);
        self.ask_merge_options(ws, run, cx);
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(path) = (workspace.runs.iter().find(|r| r.id == run)).map(|r| r.path.clone())
        else {
            return;
        };
        let in_stack = workspace.host.read(cx).stack(&path).is_some();
        self.look_up_pull_request(ws, path.clone(), true, cx);
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        // The pull request as last known, kept while it's asked again.
        let on_github = match (in_stack, workspace.pull_request(&path, cx)) {
            (false, Some(pr)) => (workspace.host.read(cx).branch(&path))
                .map(|branch| (branch.to_string(), pr.number)),
            _ => None,
        };
        workspace.host.update(cx, |h, _| {
            h.ask_gh(path.clone());
            if let Some((branch, number)) = on_github {
                h.ask_remote_stack(path.clone(), branch, number);
            }
        });
        self.ask_stack_pulls(ws, path, cx);
        cx.notify();
    }

    /// Asks for the pull requests of the stack's branches, for a branch in
    /// one.
    fn ask_stack_pulls(&mut self, ws: u64, path: String, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(branches) = (workspace.host.read(cx).stack(&path)).map(|s| s.branches.clone())
        else {
            return;
        };
        workspace.host.update(cx, |h, _| {
            h.stack_pull_requests(path.clone(), branches, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    match result {
                        Ok(pulls) => {
                            root.stack_pulls.insert(path, pulls);
                        }
                        Err(e) => eprintln!("ridge: {path}: stack's pull requests: {e}"),
                    }
                    cx.notify();
                });
            });
        });
    }

    /// The run's pull request was asked again: the rest of its stack's are
    /// asked for if they aren't known, so their pages open in the pull
    /// request view.
    pub(super) fn know_stack_pulls(&mut self, ws: u64, path: &str, cx: &mut Context<Self>) {
        let unknown = self
            .workspaces
            .iter()
            .find(|w| w.id == ws)
            .is_some_and(|w| {
                let known = self.stack_pulls.get(path);
                (w.host.read(cx).stack(path)).is_some_and(|s| {
                    known.is_none_or(|k| !k.iter().map(|(b, _)| b).eq(s.branches.iter()))
                })
            });
        if unknown {
            self.ask_stack_pulls(ws, path.to_string(), cx);
        }
    }

    /// Closes the chip's panel and the ⋯ menu. Whether one was open.
    pub(super) fn close_chip_panel(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.chip_panel.close() | self.run_menu.close();
        self.naming_branch = None;
        self.chip_panel_closed();
        cx.notify();
        open
    }

    /// Asks the run's agent to fix what's wrong with `gh`, in its own
    /// terminal, and shows it.
    fn fix_with_ai(
        &mut self,
        ws: u64,
        run: u32,
        problem: GhProblem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = problem.request() else {
            return;
        };
        self.close_chip_panel(cx);
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(agent) =
            (workspace.runs.iter().find(|r| r.id == run)).map(|r| r.agent.view.clone())
        else {
            return;
        };
        agent.send_message(request, cx);
        self.show_pane(Pane::Agent, window, cx);
    }

    /// Opens the field for a new branch's name in the chip's panel.
    fn start_naming_branch(
        &mut self,
        ws: u64,
        run: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = field::state("", "new branch", window, cx);
        field::focus(&name, window, cx);
        self.naming_branch = Some(NamingBranch { ws, run, name });
        cx.notify();
    }

    /// Closes the field: with `keep` and a name, adds the branch on top of
    /// the run's stack, or starts one with it for a branch in none.
    pub(super) fn finish_naming_branch(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(naming) = self.naming_branch.take() else {
            return;
        };
        let name = field::value(&naming.name, cx).trim().to_string();
        if keep && !name.is_empty() {
            self.chip_panel.close();
            let to = self.workspace_by_id(naming.ws).and_then(|ws| {
                let run = ws.runs.iter().find(|r| r.id == naming.run)?;
                Some(match ws.host.read(cx).stack(&run.path) {
                    Some(_) => StackMove::Add(name),
                    None => StackMove::Start {
                        base: branch_base(ws, &run.path, cx),
                        name,
                    },
                })
            });
            if let Some(to) = to {
                self.move_in_stack(naming.ws, naming.run, to, cx);
            }
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Keys for the name's field that it leaves: Enter makes the branch,
    /// Esc doesn't.
    pub(super) fn naming_branch_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match key {
            "enter" => self.finish_naming_branch(true, window, cx),
            "escape" => self.finish_naming_branch(false, window, cx),
            _ => return false,
        }
        true
    }

    /// The chip at the end of each view's row: the branch, its place in its
    /// stack, counted from the bottom as GitHub counts it, its pull request,
    /// and an amber ⚠ when it needs a rebase or `gh` has a problem. None
    /// when the folder has no branch.
    pub(super) fn run_chip(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let host = ws.host.read(cx);
        let branch = host.branch(&run.path)?.to_string();
        let stack = host.stack(&run.path).cloned();
        let problem = gh_problem(ws, &run.path, cx);
        let pr = ws.pull_request(&run.path, cx).cloned();
        let alert = problem.is_some() || stack.as_ref().is_some_and(|s| s.needs_rebase);
        let (ws_id, run_id) = (ws.id, run.id);
        let open = self.chip_panel.shows(Opened {
            ws: ws_id,
            run: run_id,
        });
        let branch = Clipped::new(branch);
        let current = self.current_mark(ws, run, t, cx);
        Some(
            div()
                .id("run-chip")
                .flex()
                .items_center()
                .gap(px(7.))
                .my(px(6.))
                .mx(px(4.))
                .px(px(10.))
                .rounded(px(7.))
                .border_1()
                .border_color(if open { t.faint } else { t.border })
                .bg(t.raised)
                .text_size(px(12.5))
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.border_color(t.faint))
                .map(|d| match &current {
                    Some((.., tip)) if !open => {
                        let tip = SharedString::from(tip.clone());
                        d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    }
                    _ => d.tooltip(branch.tooltip()),
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.toggle_chip_panel(ws_id, run_id, ev.position, cx)
                    }),
                )
                .when(alert, |d| {
                    d.child(div().flex_none().text_color(t.input).child("⚠"))
                })
                // With one run there's no strip to show its ◷.
                .when(!ws.strip_shown(), |d| {
                    d.children(self.close_mark(ws, run, "chip", t))
                })
                // It hugs what it shows; in a narrow window the branch
                // shortens, and the rest stays whole.
                .child(branch.shortening(px(40.)))
                .children(
                    current.map(|(mark, color, _)| div().flex_none().text_color(color).child(mark)),
                )
                .children(stack.map(|s| {
                    (div().flex_none().text_color(t.muted)).child(format!(
                        "{}/{}",
                        s.at + 1,
                        s.branches.len()
                    ))
                }))
                .children(pr.map(|pr| {
                    div()
                        .flex()
                        .flex_none()
                        .gap(px(6.))
                        .child(div().text_color(t.faint).child("·"))
                        .child(format!("#{}", pr.number))
                        .children(pull_request_marks(&pr, t))
                }))
                .children(problem.map(|p| div().flex_none().text_color(t.input).child(p.word())))
                .child(div().flex_none().text_color(t.faint).child("▾"))
                .when(open, |d| d.children(self.chip_panel_card(t, cx))),
        )
    }

    /// The ⋯ at the end of each view's row, with one run: New run and Close
    /// run.
    pub(super) fn run_menu_button(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let menu = Opened {
            ws: ws.id,
            run: run.id,
        };
        let open = self.run_menu.shows(menu);
        div()
            .id("run-menu")
            .flex_none()
            .flex()
            .items_center()
            .px(px(10.))
            .mr(px(4.))
            .text_color(t.muted)
            .cursor_pointer()
            .hover(|s| s.text_color(t.bright))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.chip_panel.close();
                    this.naming_branch = None;
                    this.run_menu.toggle(menu, Some(ev.position));
                    cx.notify();
                }),
            )
            .child("⋯")
            .when(open, |d| d.children(self.run_menu_card(t, cx)))
    }

    /// The ⋯ menu, open, hung from the ⋯.
    fn run_menu_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Opened { ws, run } = self.run_menu.get()?;
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(10.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(t.text)
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .child(label)
        };
        let menu = popup(t, 170.)
            .p(px(4.))
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.run_menu.press_outside(ev);
                cx.notify();
            }))
            .child(
                item("run-menu-new", "New run…").on_click(cx.listener(|this, _, window, cx| {
                    this.run_menu.close();
                    this.open_new_run(window, cx)
                })),
            )
            .child(item("run-menu-close", "Close run").on_click(cx.listener(
                move |this, _, window, cx| {
                    this.run_menu.close();
                    this.ask_close(ws, Some(run), window, cx)
                },
            )));
        Some(hung_below(BELOW_MENU, menu))
    }

    /// The chip's panel, open: gh's problem and the rebase note, then the
    /// stack from the top branch down to the trunk, each with its pull
    /// request, and Add to stack; or, in no stack, Create stack, or Get the
    /// whole stack for a branch of one on GitHub, and the pull request.
    /// Hung from the chip.
    fn chip_panel_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Opened {
            ws: ws_id,
            run: run_id,
        } = self.chip_panel.get()?;
        let ws = self.workspaces.iter().find(|w| w.id == ws_id)?;
        let run = ws.runs.iter().find(|r| r.id == run_id)?;
        let host = ws.host.read(cx);
        let branch = host.branch(&run.path)?.to_string();
        let stack = host.stack(&run.path).cloned();
        let problem = gh_problem(ws, &run.path, cx);
        let shown = ws.pull_request(&run.path, cx).cloned();
        let pulls = self.stack_pulls.get(&run.path);
        let pull_of = |b: &str| -> Option<PullRequest> {
            if b == branch {
                return shown.clone();
            }
            pulls?.iter().find(|(name, _)| name == b)?.1.clone()
        };

        let title = match &stack {
            Some(s) => format!("Stack · {} branches", s.branches.len()),
            None => branch.clone(),
        };
        let mut panel = popup(t, 380.)
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if this.naming_branch.is_none() {
                    this.chip_panel.press_outside(ev);
                    this.close_chip_panel(cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px(px(14.))
                    .py(px(11.))
                    .border_b_1()
                    .border_color(t.border)
                    .text_color(t.bright)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title)
                    .child(
                        div()
                            .text_color(t.faint)
                            .font_weight(gpui::FontWeight::NORMAL)
                            .child("esc"),
                    ),
            );

        if let Some(problem) = problem {
            let buttons = fix_buttons(t, problem, ws_id, run_id, cx);
            panel = panel.child(note(
                t,
                problem.title(),
                problem.why(),
                problem.fix(),
                buttons,
            ));
        }
        if let Some(s) = stack.as_ref().filter(|s| s.needs_rebase) {
            let copy = note_button(t, "rebase-copy", "Copy", false).on_click(cx.listener(
                |_, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string("gh stack rebase".into()))
                },
            ));
            let sync = note_button(t, "rebase-sync", "Sync stack", true).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.close_chip_panel(cx);
                    this.show_pane(Pane::Commands, window, cx);
                    this.open_sync_options(ws_id, run_id, cx);
                },
            ));
            panel = panel.child(note(
                t,
                &format!("Needs rebase on {}.", s.below()),
                "It has moved since this branch was made on it.",
                "gh stack rebase",
                vec![sync, copy],
            ));
        }

        let row = |id: SharedString, current: bool| {
            div()
                .id(id)
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(14.))
                .py(px(7.))
                .when(current, |d| {
                    d.bg(t.hover).border_l_2().border_color(t.accent)
                })
        };
        let gh = host.gh(&run.path);
        let has_gh_stack = gh.is_some_and(|g| g.stack);
        // A branch of a stack on GitHub that isn't here: the stack's size,
        // to get it rather than start another.
        let remote = (stack.is_none())
            .then(|| host.remote_stack(&run.path).map(<[String]>::len))
            .flatten();
        // A new branch: on top of the stack, or starting one. Either needs
        // gh stack.
        let create = create_stack(gh, stack.is_some() || remote.is_some());
        let can_make = match &stack {
            Some(s) => s.can_move,
            None => create == CreateStack::Ready,
        };
        let naming = (self.naming_branch.as_ref()).filter(|n| n.ws == ws_id && n.run == run_id);
        // Never from the locked lookout, whose checkout stays on its branch.
        let make = if ws.is_lookout(run_id) && !ws.unlocked {
            None
        } else if let Some(naming) = naming {
            Some(
                row("stack-add".into(), false)
                    .items_center()
                    .child(div().text_color(t.muted).child("+"))
                    .child(field::view(&naming.name, 24., t).flex_1()),
            )
        } else if can_make {
            let label = if stack.is_some() {
                "Add to stack"
            } else {
                "Create stack"
            };
            Some(
                row("stack-add".into(), false)
                    .cursor_pointer()
                    .hover(|d| d.bg(t.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_naming_branch(ws_id, run_id, window, cx)
                    }))
                    .child(div().text_color(t.muted).child("+"))
                    .child(div().text_color(t.bright).child(label)),
            )
        } else if create == CreateStack::NeedsGhStack {
            let problem = GhProblem::NoStack;
            let buttons = fix_buttons(t, problem, ws_id, run_id, cx);
            Some(
                row("stack-add".into(), false)
                    .child(div().opacity(0.45).text_color(t.muted).child("+"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .opacity(0.45)
                                    .text_color(t.bright)
                                    .child("Create stack"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(t.muted)
                                    .child("Needs gh stack, which isn't installed."),
                            )
                            .child(fix_line(t, problem.fix(), buttons)),
                    ),
            )
        } else {
            None
        };
        match stack {
            Some(s) => {
                let movable = s.can_move;
                panel = panel.children(make);
                for (i, b) in s.branches.iter().enumerate().rev() {
                    let current = i == s.at;
                    let pr = pull_of(b);
                    let target = b.clone();
                    panel = panel.child(
                        row(format!("stack-{i}").into(), current)
                            .when(movable && !current, |d| {
                                d.cursor_pointer()
                                    .hover(|d| d.bg(t.hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.close_chip_panel(cx);
                                        let to = StackMove::To(target.clone());
                                        this.move_in_stack(ws_id, run_id, to, cx)
                                    }))
                            })
                            .child(branch_mark(t, pr.as_ref()))
                            .map(|row| {
                                let (lines, texts) =
                                    pull_request_lines(t, b, pr.as_ref(), ws_id, run_id, cx);
                                row.tooltip(clipped::tooltip_of(texts)).child(lines)
                            }),
                    );
                }
                panel = panel.child(
                    row("stack-trunk".into(), false)
                        .child(div().text_color(t.faint).child("○"))
                        .child(
                            div()
                                .font_family(theme::mono())
                                .text_color(t.muted)
                                .child(s.trunk.clone()),
                        ),
                );
                if !movable && problem.is_none() {
                    panel = panel.child(footer(t, "Moving along the stack needs gh stack"));
                }
            }
            None => {
                if let Some(n) = remote.filter(|_| has_gh_stack) {
                    panel = panel.child(
                        row("stack-pull".into(), false)
                            .cursor_pointer()
                            .hover(|d| d.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_chip_panel(cx);
                                this.move_in_stack(ws_id, run_id, StackMove::Pull, cx)
                            }))
                            .child(div().text_color(t.muted).child("⇣"))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(div().text_color(t.bright).child("Get the whole stack"))
                                    .child(div().text_size(px(12.)).text_color(t.muted).child(
                                        format!(
                                            "This branch is one of {n} in a stack on GitHub. \
                                             Its other branches aren't here yet."
                                        ),
                                    )),
                            ),
                    );
                }
                panel = panel.children(make);
                panel = match shown {
                    Some(pr) => panel.child(
                        row("pull-request".into(), false)
                            .child(branch_mark(t, Some(&pr)))
                            .map(|row| {
                                let (lines, texts) =
                                    pull_request_lines(t, &branch, Some(&pr), ws_id, run_id, cx);
                                row.tooltip(clipped::tooltip_of(texts)).child(lines)
                            }),
                    ),
                    // The lookout's default branch never has one.
                    None => match self.current_card(ws, run, t, cx) {
                        Some(card) => panel.child(card),
                        None => panel.child(footer(t, "No pull request yet")),
                    },
                };
            }
        }
        let panel = (panel.children(self.auto_merge_row(ws, run, t, cx)))
            .children((!ws.is_lookout(run.id)).then(|| self.close_when_merged_row(ws, run, t, cx)));
        Some(hung_below(BELOW_CHIP, panel))
    }
}

/// Where the chip's panel and the ⋯ menu hang from what opens them: past
/// its border, which an absolute child's insets don't count, and a gap
/// below. The ⋯ is the row's full height and the chip isn't, so both clear
/// the row's foot by 2 px.
const BELOW_CHIP: (f32, f32) = (1., 8.);
const BELOW_MENU: (f32, f32) = (0., 3.);

/// `card` hung below the element it's a child of, its right edge on the
/// element's, and kept in the window. The element's own layout places it,
/// in the frame it's drawn, so it lines up wherever the element was
/// clicked and follows it as the window resizes.
fn hung_below((border, gap): (f32, f32), card: Div) -> AnyElement {
    // A point at the element's outer bottom right, which the card's top
    // right anchors on.
    div()
        .absolute()
        .right(px(-border))
        .bottom(px(-border))
        .child(deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .offset(point(px(0.), px(gap)))
                .snap_to_window_with_margin(px(8.))
                .child(card),
        ))
        .into_any_element()
}

/// A floating card: the chip's panel, the ⋯ menu or the status bar's
/// notices. The wheel, clicks and hover over it stop at it, rather than
/// reach the page or terminal under it.
pub(super) fn popup(t: &Theme, width: f32) -> Div {
    div()
        .w(px(width))
        .flex()
        .flex_col()
        .bg(t.raised)
        .border_1()
        .border_color(t.border)
        .rounded(px(9.))
        .shadow_lg()
        .overflow_hidden()
        .text_size(px(12.5))
        .occlude()
}

/// A note in the chip's panel: what's off, why, and the fix to copy, with
/// its buttons.
fn note(t: &Theme, title: &str, why: &str, fix: &str, buttons: Vec<Stateful<Div>>) -> Div {
    div()
        .mx(px(12.))
        .my(px(8.))
        .p(px(10.))
        .rounded(px(7.))
        .bg(t.input.opacity(0.1))
        .border_1()
        .border_color(t.input.opacity(0.35))
        .text_color(t.text)
        .child(
            div()
                .text_color(t.input)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(format!("⚠ {title}")),
        )
        .child(div().child(why.to_string()))
        .child(fix_line(t, fix, buttons))
}

/// The fix to copy, with its buttons.
fn fix_line(t: &Theme, fix: &str, buttons: Vec<Stateful<Div>>) -> Div {
    div()
        .mt(px(7.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(4.))
        .rounded(px(5.))
        .bg(t.chrome)
        .child(
            Clipped::new(fix.to_string())
                .el(SharedString::from(format!("note-{fix}")))
                .flex_1()
                .font_family(theme::mono())
                .text_size(px(12.))
                .text_color(t.bright),
        )
        .children(buttons)
}

/// What fixes `problem` for the run: Copy, or Open for a page, and Fix with
/// AI where the agent can do it.
fn fix_buttons(
    t: &Theme,
    problem: GhProblem,
    ws: u64,
    run: u32,
    cx: &Context<Root>,
) -> Vec<Stateful<Div>> {
    let fix = problem.fix();
    let mut buttons = vec![if problem == GhProblem::NotInstalled {
        note_button(t, "gh-fix", "Open", false).on_click(cx.listener(move |this, _, _, cx| {
            this.close_chip_panel(cx);
            this.open_page(ws, run, fix.to_string(), cx)
        }))
    } else {
        note_button(t, "gh-fix", "Copy", false).on_click(cx.listener(move |_, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(fix.to_string()))
        }))
    }];
    if problem.request().is_some() {
        buttons.push(note_button(t, "fix-with-ai", "Fix with AI", true).on_click(
            cx.listener(move |this, _, window, cx| this.fix_with_ai(ws, run, problem, window, cx)),
        ));
    }
    buttons
}

pub(super) fn note_button(
    t: &Theme,
    id: &'static str,
    label: &'static str,
    strong: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(4.))
        .cursor_pointer()
        .text_color(if strong { t.bg } else { t.accent })
        .when(strong, |d| d.bg(t.accent))
        .hover(|d| d.opacity(0.85))
        .child(label)
}

fn footer(t: &Theme, text: &str) -> Div {
    div()
        .px(px(14.))
        .py(px(9.))
        .border_t_1()
        .border_color(t.border)
        .text_color(t.muted)
        .text_size(px(12.))
        .child(text.to_string())
}

/// The mark before a branch in the panel, as GitHub draws a pull request's:
/// green while open, gray as a draft or with none.
fn branch_mark(t: &Theme, pr: Option<&PullRequest>) -> Div {
    let color = match pr {
        Some(pr) if pr.state == "MERGED" => t.renamed,
        Some(pr) if pr.state == "OPEN" && !pr.draft => t.added,
        _ => t.faint,
    };
    div().flex_none().text_color(color).child("⇅")
}

/// A branch's two lines in the panel: its pull request's title, or the
/// branch's name when it has none; then its number, which opens its page,
/// the branch, and its marks. With the texts that may be cut, for the row's
/// tooltip.
fn pull_request_lines(
    t: &Theme,
    branch: &str,
    pr: Option<&PullRequest>,
    ws: u64,
    run: u32,
    cx: &mut Context<Root>,
) -> (Div, Vec<Clipped>) {
    let title = Clipped::new(pr.map_or(branch.to_string(), |p| p.title.clone()));
    let mut texts = vec![title.clone()];
    let mut second = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(t.muted);
    if let Some(pr) = pr {
        let branch = Clipped::new(branch.to_string());
        texts.push(branch.clone());
        let url = pr.url.clone();
        second = second
            .child(
                div()
                    .id(SharedString::from(format!("pr-{}", pr.number)))
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(|d| d.underline())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_chip_panel(cx);
                        this.open_page(ws, run, url.clone(), cx)
                    }))
                    .child(format!("#{}", pr.number)),
            )
            .child(branch.text())
            .children(pull_request_marks(pr, t));
    }
    let lines = div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(title.text().text_color(t.bright))
        .when(pr.is_some(), |d| d.child(second));
    (lines, texts)
}

/// `url` is the pull request page at `page`, or one of its tabs, such as
/// its files or checks.
pub(super) fn on_page(url: &str, page: &str) -> bool {
    url.strip_prefix(page)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '#', '?']))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, size};

    #[test]
    fn a_pull_request_page_includes_its_tabs() {
        let page = "https://github.com/o/r/pull/12";
        assert!(on_page(page, page));
        assert!(on_page(&format!("{page}/files"), page));
        assert!(on_page(&format!("{page}#discussion"), page));
        assert!(!on_page("https://github.com/o/r/pull/123", page));
    }

    /// A row like the tab row: a chip pushed to its right end, with its
    /// panel hung from it.
    struct Row;

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let panel = div()
                .debug_selector(|| "panel".into())
                .w(px(380.))
                .h(px(200.));
            div().size_full().child(
                div().h(px(32.)).flex().child(div().flex_1()).child(
                    div()
                        .debug_selector(|| "chip".into())
                        .my(px(6.))
                        .mx(px(4.))
                        .px(px(10.))
                        .border_1()
                        .child("master ▾")
                        .child(hung_below(BELOW_CHIP, panel)),
                ),
            )
        }
    }

    fn placed(cx: &mut gpui::VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
        cx.run_until_parked();
        (
            cx.debug_bounds("chip").unwrap(),
            cx.debug_bounds("panel").unwrap(),
        )
    }

    #[gpui::test]
    fn the_panel_hangs_from_the_chips_right_edge(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Row);
        let (chip, panel) = placed(cx);
        assert_eq!(panel.right(), chip.right());
        assert_eq!(panel.top(), chip.bottom() + px(BELOW_CHIP.1));

        // It follows the chip as the window resizes, in the same frame.
        cx.simulate_resize(size(px(700.), px(500.)));
        let (chip, panel) = placed(cx);
        assert_eq!(chip.right(), px(700. - 4.));
        assert_eq!(panel.right(), chip.right());

        // And stays in a window too narrow to hang it from the chip.
        cx.simulate_resize(size(px(300.), px(500.)));
        let (_, panel) = placed(cx);
        assert_eq!(panel.left(), px(8.));
    }

    /// The tab row in short: tabs that scroll, the chip with its branch,
    /// and the ⋯.
    struct ChipRow(&'static str);

    impl Render for ChipRow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let tabs = div().flex_none().w(px(600.));
            let chip = div()
                .debug_selector(|| "chip".into())
                .flex()
                .items_center()
                .gap(px(7.))
                .mx(px(4.))
                .px(px(10.))
                .border_1()
                .child(Clipped::new(self.0).shortening(px(40.)))
                .child(div().flex_none().child("2/3"))
                .child(
                    div()
                        .debug_selector(|| "caret".into())
                        .flex_none()
                        .child("▾"),
                );
            div().size_full().child(
                div()
                    .h(px(32.))
                    .flex()
                    .child(div().min_w_0().flex().child(tabs))
                    .child(div().flex_1())
                    .child(chip)
                    .child(div().flex_none().w(px(30.))),
            )
        }
    }

    /// The chip's width, and the room after its ▾ inside it.
    fn chip_at(branch: &'static str, width: f32, cx: &mut gpui::TestAppContext) -> (f32, f32) {
        let (_, cx) = cx.add_window_view(|_, _| ChipRow(branch));
        cx.simulate_resize(size(px(width), px(400.)));
        cx.run_until_parked();
        let chip = cx.debug_bounds("chip").unwrap();
        let caret = cx.debug_bounds("caret").unwrap();
        (
            f32::from(chip.size.width),
            f32::from(chip.right() - caret.right()),
        )
    }

    #[gpui::test]
    fn the_chip_hugs_its_branch_and_keeps_its_caret(cx: &mut gpui::TestAppContext) {
        // Its padding and border, and nothing more.
        const AFTER: f32 = 11.;
        let long = "a-long-branch-name-that-goes-on-and-on-past-the-tabs";

        for short in ["master", "a"] {
            let (_, after) = chip_at(short, 1200., cx);
            assert_eq!(after, AFTER, "{short}");
        }
        // A branch shorter than its least takes only its own room.
        let letter = chip_at("a", 1200., cx).0 - chip_at("", 1200., cx).0;
        assert!(letter > 0. && letter < 20., "{letter}");
        let (whole, after) = chip_at(long, 1200., cx);
        assert_eq!(after, AFTER);

        // A narrow window shortens the branch, and the ▾ stays.
        let (narrow, after) = chip_at(long, 300., cx);
        assert!(narrow < whole, "{narrow} < {whole}");
        assert_eq!(after, AFTER);

        // Down to the branch's least, and no further.
        let (least, after) = chip_at(long, 150., cx);
        assert!(least < narrow, "{least} < {narrow}");
        assert_eq!(after, AFTER);
        assert_eq!(chip_at(long, 100., cx).0, least);
    }

    /// A card with a list that scrolls, over the left of what hears the
    /// mouse as a page and a terminal do.
    #[derive(Default)]
    struct Over {
        list: gpui::ScrollHandle,
        heard: Vec<&'static str>,
    }

    impl Render for Over {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::new(crate::theme::Pair::House, true);
            let list = div()
                .id("list")
                .h(px(100.))
                .overflow_y_scroll()
                .track_scroll(&self.list)
                .child(div().h(px(500.)));
            let under = div()
                .id("under")
                .size_full()
                .on_scroll(cx.listener(|this, _, _, _| this.heard.push("wheel")))
                .on_any_mouse_down(cx.listener(|this, _, _, _| this.heard.push("press")))
                .on_mouse_move(cx.listener(|this, _, _, _| this.heard.push("move")));
            div()
                .size_full()
                .child(deferred(anchored().child(popup(&t, 200.).child(list))))
                .child(under)
        }
    }

    #[gpui::test]
    fn the_mouse_over_a_card_does_not_reach_what_is_under_it(cx: &mut gpui::TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| Over::default());
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        let mut heard = |x: f32| {
            let (at, none) = (point(px(x), px(50.)), gpui::Modifiers::none());
            cx.simulate_mouse_move(at, None, none);
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-30.))),
                ..Default::default()
            });
            cx.simulate_click(at, none);
            view.update(cx, |v, _| (std::mem::take(&mut v.heard), v.list.offset().y))
        };
        assert_eq!(heard(100.), (vec![], px(-30.)), "only the list scrolls");
        let (under, list) = heard(300.);
        assert_eq!(under, ["move", "wheel", "press"], "beside the card");
        assert_eq!(list, px(-30.));
    }

    /// `gh` ready, `gh stack` too, for a repository on GitHub.
    const READY: GhStatus = GhStatus {
        installed: true,
        signed_in: true,
        stack: true,
        on_github: true,
    };

    #[test]
    fn create_stack_is_on_with_gh_stack_for_a_branch_in_none() {
        assert_eq!(create_stack(Some(READY), false), CreateStack::Ready);
        assert_eq!(create_stack(Some(READY), true), CreateStack::Absent);
        // A repository that isn't on GitHub can have stacks too.
        let elsewhere = GhStatus {
            on_github: false,
            ..READY
        };
        assert_eq!(create_stack(Some(elsewhere), false), CreateStack::Ready);
    }

    #[test]
    fn create_stack_is_grayed_out_without_gh_stack_and_the_chip_is_quiet() {
        let gh = GhStatus {
            stack: false,
            ..READY
        };
        assert_eq!(create_stack(Some(gh), false), CreateStack::NeedsGhStack);
        assert_eq!(problem_of(gh, false), None);
        // In a stack, the chip and the note say it instead.
        assert_eq!(create_stack(Some(gh), true), CreateStack::Absent);
        assert_eq!(problem_of(gh, true), Some(GhProblem::NoStack));
    }

    #[test]
    fn create_stack_is_absent_where_gh_is_unknown_unready_or_does_not_matter() {
        assert_eq!(create_stack(None, false), CreateStack::Absent);
        let signed_out = GhStatus {
            signed_in: false,
            stack: false,
            ..READY
        };
        let missing = GhStatus {
            installed: false,
            ..signed_out
        };
        // Their own notes say what's off.
        for (gh, problem) in [
            (signed_out, GhProblem::SignedOut),
            (missing, GhProblem::NotInstalled),
        ] {
            assert_eq!(create_stack(Some(gh), false), CreateStack::Absent);
            assert_eq!(problem_of(gh, false), Some(problem));
        }
        // A repository elsewhere never hears of gh or gh stack.
        for signed_in in [true, false] {
            let elsewhere = GhStatus {
                signed_in,
                stack: false,
                on_github: false,
                ..READY
            };
            assert_eq!(create_stack(Some(elsewhere), false), CreateStack::Absent);
            assert_eq!(problem_of(elsewhere, false), None);
        }
    }

    #[test]
    fn only_signing_in_is_left_to_the_user() {
        assert!(GhProblem::NotInstalled.request().is_some());
        assert!(GhProblem::NoStack.request().is_some());
        assert!(GhProblem::SignedOut.request().is_none());
        assert_eq!(GhProblem::SignedOut.fix(), "gh auth login");
    }
}
