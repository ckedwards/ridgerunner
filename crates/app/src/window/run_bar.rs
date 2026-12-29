//! The run's bar: a column of icons down its left edge, one for each of its
//! views, with a small mark on those that have something to say; and the row
//! over each view, with the run's chip at its end.

use super::pull_request::{Standing, checks_say, standing};
use super::*;

/// The bar's width.
pub(super) const WIDTH: f32 = 40.;

/// What an icon says in its corner, one at most.
#[derive(Clone, Debug, PartialEq)]
enum Mark {
    /// The agent is working in one of the bench's pages.
    Agent,
    /// A file has unsaved edits.
    Unsaved,
    /// How many files changed.
    Count(usize),
    /// How the pull request stands, and that in words.
    Pull(Standing, String),
}

impl Mark {
    /// The mark in words, for the icon's tooltip.
    fn says(&self) -> String {
        match self {
            Mark::Agent => "the agent is working in a page".into(),
            Mark::Unsaved => "unsaved edits".into(),
            Mark::Count(1) => "1 file changed".into(),
            Mark::Count(n) => format!("{n} files changed"),
            Mark::Pull(_, says) => says.clone(),
        }
    }
}

/// A count as the bar has room for it.
fn short_count(n: usize) -> String {
    match n {
        0..=99 => n.to_string(),
        _ => "99+".into(),
    }
}

fn icon_path(view: View) -> &'static str {
    match view {
        View::Bench => "icons/panel-top.svg",
        View::Files => "icons/files.svg",
        View::Changes => "icons/file-diff.svg",
        View::PullRequest => "icons/git-pull-request.svg",
    }
}

fn shortcut(view: View) -> Id {
    match view {
        View::Bench => Id::ShowBench,
        View::Files => Id::ShowFiles,
        View::Changes => Id::ShowChanges,
        View::PullRequest => Id::ShowPullRequest,
    }
}

impl Root {
    fn mark(&self, ws: &Workspace, run: &Run, view: View, cx: &App) -> Option<Mark> {
        match view {
            View::Bench => (run.tabs.iter())
                .any(|tab| {
                    tab.agent_may_use(cx)
                        && matches!(tab, Tab::Page { view: Some(v), .. } if v.read(cx).acting())
                })
                .then_some(Mark::Agent),
            View::Files => (!run.changes.read(cx).unsaved(cx).is_empty()).then_some(Mark::Unsaved),
            View::Changes => (run.changes.read(cx).count())
                .filter(|n| *n > 0)
                .map(Mark::Count),
            View::PullRequest => {
                let pr = ws.pull_request(&run.path, cx)?;
                let stands = standing(pr)?;
                let says = match (stands, pr.checks.1) {
                    (Standing::Merged, _) => "merged".into(),
                    (Standing::Failing, 0) => "changes asked for".into(),
                    _ => checks_say(pr),
                };
                Some(Mark::Pull(stands, format!("#{}, {says}", pr.number)))
            }
        }
    }

    /// The bar. With the agent filling the run no icon is filled, and a click
    /// on one brings its view back.
    pub(super) fn run_bar(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let hidden = self.agent_open && self.agent_wide;
        let mut bar = div()
            .w(px(WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .pt(px(6.))
            .bg(t.chrome)
            .border_r_1()
            .border_color(t.border);
        for view in View::ALL {
            let selected = !hidden && run.view == view;
            let mark = self.mark(ws, run, view, cx);
            let keys = cx.global::<Keys>().label(shortcut(view));
            let tip = SharedString::from(match &mark {
                Some(mark) => format!("{}: {}  {keys}", view.name(), mark.says()),
                None => format!("{}  {keys}", view.name()),
            });
            let color = if selected { t.bright } else { t.muted };
            let dot = |color| {
                div()
                    .absolute()
                    .top(px(3.))
                    .right(px(3.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(color)
            };
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("view-{}", view.name())))
                    .relative()
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.raised))
                    .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_view(view, window, cx)),
                    )
                    .child(
                        svg()
                            .path(icon_path(view))
                            .size(px(18.))
                            .flex_none()
                            .text_color(color),
                    )
                    .children(mark.map(|mark| {
                        match mark {
                            Mark::Agent => dot(t.accent),
                            Mark::Unsaved => dot(t.text),
                            // On a backing of its own, so the icon's lines
                            // don't run through the digits.
                            Mark::Count(n) => div()
                                .absolute()
                                .bottom(px(-1.))
                                .right(px(-2.))
                                .min_w(px(15.))
                                .h(px(14.))
                                .px(px(3.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .border_1()
                                .border_color(t.chrome)
                                .bg(t.border)
                                .text_size(px(10.5))
                                .line_height(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.bright)
                                .child(short_count(n)),
                            // Drawn, not typed, to be sharp, and out in the
                            // corner, clear of the icon.
                            Mark::Pull(stands, _) => div()
                                .absolute()
                                .bottom(px(-1.))
                                .right(px(-1.))
                                .size(px(11.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(match stands.icon() {
                                    Some(path) => svg()
                                        .path(path)
                                        .size(px(11.))
                                        .text_color(stands.color(t))
                                        .into_any_element(),
                                    None => div()
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(stands.color(t))
                                        .into_any_element(),
                                }),
                        }
                    })),
            );
        }
        bar
    }

    /// The row over the view shown: what's the view's own, then the run's
    /// chip, in the same corner whichever it is.
    pub(super) fn view_row(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let own: Vec<AnyElement> = match run.view {
            View::Bench => vec![self.tab_row(ws, run, t, window, cx).into_any_element()],
            View::Files | View::Changes => {
                (run.changes).update(cx, |v, cx| v.top_row(t, cx)).into()
            }
            View::PullRequest => self.pull_request_row(ws, run, t, cx),
        };
        div()
            .h(px(32.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .children(own)
            .children(self.run_chip(ws, run, t, cx))
            .when(ws.runs.len() < 2, |row| {
                row.child(self.run_menu_button(ws, run, t, cx))
            })
    }

    /// The bench with no tab on it.
    pub(super) fn empty_bench(&self, t: &Theme, cx: &App) -> Div {
        look::empty(
            t,
            1.3,
            div().text_color(t.muted).child(format!(
                "Nothing on the bench. {} opens a shell.",
                cx.global::<Keys>().label(Id::NewShell)
            )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_fits_the_bar() {
        assert_eq!(short_count(7), "7");
        assert_eq!(short_count(99), "99");
        assert_eq!(short_count(100), "99+");
    }
}
