//! The pull request view: GitHub's page for the run's branch, with one row
//! over it in place of a page tab's bar. On the pull request the row has its
//! checks and review; anywhere else, the way back. Any pull request of the
//! run's stack opens here, but the row and the bar's mark are always the
//! run's own.

use super::stack::{on_page, review_words};
use super::*;
use crate::clipped::Clipped;
use crate::commands::Pane;
use crate::fixes::Task;
use crate::workspace::{on_branch, pull_request_pending};
use proto::PullRequest;

/// How a pull request stands, the worst of it only, for the bar's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// A check failed, or changes were asked for.
    Failing,
    Running,
    Passed,
    Merged,
}

impl Standing {
    /// Its sign as an icon; none while running, which is a dot.
    pub(super) fn icon(self) -> Option<&'static str> {
        match self {
            Standing::Failing => Some("icons/close.svg"),
            Standing::Running => None,
            Standing::Passed | Standing::Merged => Some("icons/check.svg"),
        }
    }

    pub(super) fn color(self, t: &Theme) -> Hsla {
        match self {
            Standing::Failing => t.error,
            Standing::Running => t.working,
            Standing::Passed => t.done,
            Standing::Merged => t.merged,
        }
    }
}

/// None for one with nothing to say: closed, or with no checks and no changes
/// asked for.
pub(super) fn standing(pr: &PullRequest) -> Option<Standing> {
    let (passed, failed, running) = pr.checks;
    match pr.state.as_str() {
        "MERGED" => return Some(Standing::Merged),
        "CLOSED" => return None,
        _ => {}
    }
    if failed + pr.cancelled > 0 || pr.review.as_deref() == Some("CHANGES_REQUESTED") {
        return Some(Standing::Failing);
    }
    match (running, passed) {
        (0, 0) => None,
        (0, _) => Some(Standing::Passed),
        _ => Some(Standing::Running),
    }
}

/// The checks in words, the worst of them only. A cancelled one is worse than
/// one running: GitHub doesn't merge past a required check that was cancelled
/// until it's run again.
pub(super) fn checks_say(pr: &PullRequest) -> String {
    let (passed, failed, running) = pr.checks;
    let all = passed + failed + running + pr.cancelled;
    let of = |n: u32| match all {
        1 => "1 check".to_string(),
        _ if n == all => format!("{all} checks"),
        _ => format!("{n} of {all} checks"),
    };
    match (failed, running) {
        _ if all == 0 => "no checks".into(),
        (0, _) if pr.cancelled > 0 => format!("{} cancelled", of(pr.cancelled)),
        (0, 0) => format!("{} passed", of(passed)),
        (0, _) => format!("{} running", of(running)),
        _ => match (&pr.failed, failed) {
            (Some(name), 1) => format!("{} failed: {name}", of(1)),
            (Some(name), n) => format!("{} failed: {name} and {} more", of(n), n - 1),
            (None, n) => format!("{} failed", of(n)),
        },
    }
}

/// Where the view goes for `url`, one of the pull requests `pages`' pages, or
/// a page of one: none when the page at `current` is there already.
fn opens_here<'a>(
    url: &'a str,
    current: Option<&str>,
    mut pages: impl Iterator<Item = &'a str>,
) -> Option<Option<&'a str>> {
    let page = pages.find(|page| on_page(url, page))?;
    let there = match url == page {
        true => current.is_some_and(|c| on_page(c, page)),
        false => current == Some(url),
    };
    Some((!there).then_some(url))
}

/// An address's site, as the row names it.
fn site(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// A button of the row, as tall as it has room for.
fn row_button(id: &'static str, label: String, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(8.))
        .py(px(1.))
        .rounded(px(5.))
        .border_1()
        .border_color(t.border)
        .whitespace_nowrap()
        .text_color(t.text)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover).text_color(t.bright))
        .child(label)
}

impl Root {
    /// Opens `url` in the run's pull request view if it's a page of a pull
    /// request of its stack, and the run has one of its own to come back to.
    /// Whether it did.
    pub(super) fn show_pull_request(
        &mut self,
        ws: u64,
        run: u32,
        url: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(w) = self.workspaces.iter().position(|w| w.id == ws) else {
            return false;
        };
        let workspace = &self.workspaces[w];
        let Some(r) = workspace.runs.iter().position(|r| r.id == run) else {
            return false;
        };
        let at = &workspace.runs[r];
        let Some(own) = workspace
            .pull_request(&at.path, cx)
            .map(|pr| pr.url.clone())
        else {
            return false;
        };
        let stack = (self.stack_pulls.get(&at.path).into_iter().flatten())
            .filter_map(|(_, pr)| Some(pr.as_ref()?.url.as_str()));
        // With no page yet, or one that's to go to the run's own first, as
        // `pull_page` sends it.
        let current = match &at.pull {
            Some(p) if p.of == own => p.tab.page_url(cx),
            _ => Some(own.as_str()),
        };
        let Some(go) = opens_here(url, current, std::iter::once(own.as_str()).chain(stack)) else {
            return false;
        };
        let go = go.map(String::from);
        let workspace = &mut self.workspaces[w];
        workspace.active_run = r;
        let page = workspace.runs[r].pull_page(&own, cx);
        if let Some(to) = go {
            page.go(&to, cx);
        }
        workspace.select_view(View::PullRequest);
        self.pull_request_shown(cx);
        self.refocus = true;
        self.save(cx);
        cx.notify();
        true
    }

    /// The view was switched to: its row's comments are counted.
    pub(super) fn pull_request_shown(&mut self, cx: &mut Context<Self>) {
        let shown = (self.workspaces.get(self.active))
            .and_then(|ws| Some((ws.id, ws.run()?.id)))
            .filter(|_| !self.overview);
        if let Some((ws, run)) = shown {
            self.refresh_threads(ws, run, cx);
        }
    }

    /// What has the keys in the view: its page, none while that isn't made.
    pub(super) fn pull_request_focus(&self, cx: &App) -> Option<FocusHandle> {
        let ws = self.workspace()?;
        let run = ws.run()?;
        if !ws.shows_pull_page(run, cx) {
            return Some(self.focus.clone());
        }
        match &run.pull.as_ref()?.tab {
            Tab::Page { view: Some(v), .. } => Some(v.read(cx).focus_handle(cx)),
            _ => None,
        }
    }

    /// The view under its row: the page, or that there's no pull request.
    pub(super) fn pull_request_view(&self, ws: &Workspace, run: &Run, t: &Theme, cx: &App) -> Div {
        if !ws.shows_pull_page(run, cx) {
            let branch = ws.host.read(cx).branch(&run.path);
            let pending = pull_request_pending(ws.pull_requests.get(&run.path), branch);
            let words = match on_branch(branch) {
                None => "No branch, so no pull request".to_string(),
                Some(_) if pending => "Looking for the pull request…".to_string(),
                Some(branch) => format!("No pull request for {branch} yet"),
            };
            return look::empty(t, 2.1, div().text_color(t.muted).child(words));
        }
        let page = (run.pull.as_ref())
            .and_then(|p| p.tab.view_id())
            .and_then(|id| self.page_tabs.get(&id));
        div().size_full().children(page.cloned())
    }

    /// What the row over the view has before the run's chip.
    pub(super) fn pull_request_row(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let row = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(4.))
            .text_size(px(12.));
        if !ws.shows_pull_page(run, cx) {
            return vec![row.into_any_element()];
        }
        let view = run.pull.as_ref().and_then(|p| match &p.tab {
            Tab::Page { view, .. } => view.clone(),
            _ => None,
        });
        let url = (run.pull.as_ref())
            .and_then(|p| p.tab.page_url(cx))
            .unwrap_or_default();
        let row = match ws.pull_request(&run.path, cx).cloned() {
            // Not known yet, the page it had still shown.
            None => row.child(div().flex_1()),
            Some(pr) if url.is_empty() || on_page(url, &pr.url) => {
                self.pull_request_state(ws.id, run, &pr, row, t, cx)
            }
            Some(pr) => {
                let title = view.as_ref().map(|v| v.read(cx).title()).unwrap_or("");
                let says = match title {
                    "" => site(url).to_string(),
                    title => format!("{title} · {}", site(url)),
                };
                // The title in full, if it has one, and the whole address.
                let full = match title {
                    "" => url.to_string(),
                    title => format!("{title}\n{url}"),
                };
                let (says, full) = (Clipped::new(says), SharedString::from(full));
                let (ws, run, back) = (ws.id, run.id, pr.url.clone());
                row.child(
                    row_button("pull-return", format!("‹ Return to #{}", pr.number), t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.show_pull_request(ws, run, &back, cx);
                        }),
                    ),
                )
                .child(
                    div()
                        .id("pull-elsewhere")
                        .flex_1()
                        .min_w_0()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(full.clone())
                                .build(window, cx)
                        })
                        .child(says.text().text_color(t.muted)),
                )
            }
        };
        let page = view.and_then(|v| self.page_tabs.get(&v.entity_id()).cloned());
        let buttons = page.map(|page| page.update(cx, |page, cx| page.row_buttons(t, cx)));
        vec![
            row.children(buttons.into_iter().flatten())
                .into_any_element(),
        ]
    }

    /// The row on the pull request: its checks and review, and what to do
    /// about them.
    fn pull_request_state(
        &self,
        ws: u64,
        run: &Run,
        pr: &PullRequest,
        row: Div,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (run_id, open) = (run.id, pr.state == "OPEN");
        let (passed, failed, running) = pr.checks;
        let (sign, color) = match (failed + pr.cancelled, running, passed) {
            (0, 0, 0) => ("", t.muted),
            (0, 0, _) => ("✓", t.done),
            (0, ..) => ("●", t.working),
            _ => ("✗", t.error),
        };
        let threads = run.commands.threads.filter(|n| open && *n > 0);
        let options = |id, label: String, task: Task, cx: &mut Context<Self>| {
            row_button(id, label, t).on_click(cx.listener(move |this, _, window, cx| {
                this.show_pane(Pane::Commands, window, cx);
                this.open_fix_options(ws, run_id, task, cx);
            }))
        };
        let checks = Clipped::new(checks_say(pr));
        row.when(!sign.is_empty(), |row| {
            row.child(div().flex_none().text_color(color).child(sign))
        })
        .child(checks.el("pull-checks").min_w_0().text_color(t.text))
        .when(open && failed > 0, |row| {
            row.child(options("pull-fix-ci", "Fix CI".into(), Task::Ci, cx))
        })
        .children(review_words(pr, t).into_iter().map(|(word, color)| {
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(color)
                .child(word)
        }))
        .children(threads.map(|n| {
            let label = match n {
                1 => "1 comment".to_string(),
                n => format!("{n} comments"),
            };
            options("pull-comments", label, Task::Review, cx)
        }))
        .child(div().flex_1())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(state: &str, checks: (u32, u32, u32), review: Option<&str>) -> PullRequest {
        PullRequest {
            number: 74,
            title: String::new(),
            url: "https://github.com/o/r/pull/74".into(),
            state: state.into(),
            draft: false,
            review: review.map(String::from),
            checks,
            cancelled: 0,
            failed: (checks.1 > 0).then(|| "Build".into()),
            base: "main".into(),
            auto_merge: None,
        }
    }

    #[test]
    fn the_mark_is_the_worst_of_it() {
        let stands = |checks, review| standing(&pr("OPEN", checks, review));
        assert_eq!(stands((3, 1, 2), None), Some(Standing::Failing));
        assert_eq!(stands((3, 0, 2), None), Some(Standing::Running));
        assert_eq!(stands((3, 0, 0), Some("APPROVED")), Some(Standing::Passed));
        let asked = Some("CHANGES_REQUESTED");
        assert_eq!(stands((3, 0, 2), asked), Some(Standing::Failing));
        assert_eq!(stands((0, 0, 0), None), None);
        let cancelled = PullRequest {
            cancelled: 2,
            ..pr("OPEN", (11, 0, 1), None)
        };
        assert_eq!(standing(&cancelled), Some(Standing::Failing));
        // What the checks said no longer matters.
        let merged = pr("MERGED", (3, 1, 0), None);
        assert_eq!(standing(&merged), Some(Standing::Merged));
        assert_eq!(standing(&pr("CLOSED", (3, 1, 0), None)), None);
    }

    #[test]
    fn checks_are_said_by_the_worst_of_them() {
        let say = |checks| checks_say(&pr("OPEN", checks, None));
        assert_eq!(say((13, 1, 0)), "1 of 14 checks failed: Build");
        assert_eq!(say((10, 3, 1)), "3 of 14 checks failed: Build and 2 more");
        assert_eq!(say((9, 0, 5)), "5 of 14 checks running");
        assert_eq!(say((14, 0, 0)), "14 checks passed");
        assert_eq!(say((1, 0, 0)), "1 check passed");
        assert_eq!(say((0, 0, 0)), "no checks");
        let cancelled = |checks| {
            checks_say(&PullRequest {
                cancelled: 1,
                ..pr("OPEN", checks, None)
            })
        };
        assert_eq!(cancelled((13, 0, 0)), "1 of 14 checks cancelled");
        assert_eq!(cancelled((12, 0, 1)), "1 of 14 checks cancelled");
        assert_eq!(cancelled((12, 1, 0)), "1 of 14 checks failed: Build");
        assert_eq!(cancelled((0, 0, 0)), "1 check cancelled");
    }

    #[test]
    fn a_stacks_pull_requests_open_in_the_view() {
        let (own, below) = (
            "https://github.com/o/r/pull/74",
            "https://github.com/o/r/pull/73",
        );
        let opens = |url, current| opens_here(url, Some(current), [own, below].into_iter());
        assert_eq!(opens(below, own), Some(Some(below)));
        // Already on it, whichever of its tabs is shown.
        assert_eq!(
            opens(own, "https://github.com/o/r/pull/74/files"),
            Some(None)
        );
        // A page of it asked for by name is gone to.
        let files = "https://github.com/o/r/pull/74/files";
        assert_eq!(opens(files, own), Some(Some(files)));
        assert_eq!(opens("https://github.com/o/r/pull/7", own), None);
        assert_eq!(opens("https://github.com/o/r/issues/74", own), None);
    }

    #[test]
    fn a_page_is_named_by_its_site() {
        assert_eq!(site("https://github.com/o/r?x#y"), "github.com");
        assert_eq!(site("https://example.com?q=/a"), "example.com");
    }
}
