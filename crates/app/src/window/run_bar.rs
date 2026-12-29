//! The run's bar: a column of icons down its left edge, one for each of its
//! views, with a small mark on those that have something to say; and the row
//! over each view, with the run's chip at its end.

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
}

impl Mark {
    /// The mark in words, for the icon's tooltip.
    fn says(&self) -> String {
        match self {
            Mark::Agent => "the agent is working in a page".into(),
            Mark::Unsaved => "unsaved edits".into(),
            Mark::Count(1) => "1 file changed".into(),
            Mark::Count(n) => format!("{n} files changed"),
        }
    }
}

/// Files' mark: edits that could be lost before what changed.
fn files_mark(unsaved: bool, changed: Option<usize>) -> Option<Mark> {
    match (unsaved, changed) {
        (true, _) => Some(Mark::Unsaved),
        (false, Some(n)) if n > 0 => Some(Mark::Count(n)),
        _ => None,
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
    }
}

fn shortcut(view: View) -> Id {
    match view {
        View::Bench => Id::ShowBench,
        View::Files => Id::ShowFiles,
    }
}

impl Root {
    fn mark(&self, run: &Run, view: View, cx: &App) -> Option<Mark> {
        match view {
            View::Bench => (run.tabs.iter())
                .any(|tab| {
                    tab.agent_may_use(cx)
                        && matches!(tab, Tab::Page { view: Some(v), .. } if v.read(cx).acting())
                })
                .then_some(Mark::Agent),
            View::Files => {
                let changes = run.changes.read(cx);
                files_mark(!changes.unsaved(cx).is_empty(), changes.count())
            }
        }
    }

    /// The bar. With the agent filling the run no icon is filled, and a click
    /// on one brings its view back.
    pub(super) fn run_bar(&self, run: &Run, t: &Theme, cx: &mut Context<Self>) -> Div {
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
            let mark = self.mark(run, view, cx);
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
        let own = match run.view {
            View::Bench => self.tab_row(ws, run, t, window, cx),
            View::Files => div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .px(px(12.))
                .text_size(px(12.))
                .text_color(t.muted)
                .child(run.view.name()),
        };
        div()
            .h(px(32.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .child(own)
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
    fn unsaved_edits_come_before_the_count_of_changes() {
        assert_eq!(files_mark(true, Some(3)), Some(Mark::Unsaved));
        assert_eq!(files_mark(false, Some(3)), Some(Mark::Count(3)));
        assert_eq!(files_mark(false, Some(0)), None);
        assert_eq!(files_mark(false, None), None);
    }

    #[test]
    fn a_count_fits_the_bar() {
        assert_eq!(short_count(7), "7");
        assert_eq!(short_count(99), "99");
        assert_eq!(short_count(100), "99+");
    }
}
