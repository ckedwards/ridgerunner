//! The status bar along the window's foot, always there so nothing above it
//! moves. On its left, the newest of the window's notices, with where it's
//! from, cut short to fit with the whole of it in a tooltip; a click opens
//! the list of them all above the bar, each in full with its own ×, and
//! Close all. At its right end, the link to the workspace's host, whose
//! words change length without moving the notices. See `docs/design.md`,
//! "The status bar".

use super::*;
use crate::status::LinkStatus;
use gpui::{Anchor, point};
use gpui_kit::component::tooltip::Tooltip;

/// Something the window tells the user: trouble, kept until dismissed, or
/// news, which goes by itself.
pub(super) struct Notice {
    from: Source,
    text: String,
    at: Instant,
    /// News: how much longer it stays, counted only while the window is in
    /// front, so news that came while the user was away waits for them.
    left: Option<Duration>,
}

/// How long news stays, in front.
const NEWS_LASTS: Duration = Duration::from_secs(10);

/// Where a notice comes from, which it says before its text: the run it's
/// about, even once the run is closed, as a close's results are; a
/// container; or the app itself, as at startup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Run(String),
    Container(String),
    Ridgerunner,
}

impl Source {
    pub(super) fn label(&self) -> String {
        match self {
            Source::Run(name) => format!("run {name}"),
            Source::Container(name) => format!("container {name}"),
            Source::Ridgerunner => "Ridgerunner".into(),
        }
    }

    /// A run known only by its folder, as one that never came up.
    pub(super) fn folder(path: &str) -> Self {
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path);
        Source::Run(name.to_string())
    }
}

/// The bar's height, the same in every theme.
const HEIGHT: f32 = 26.;

impl Root {
    /// Tells the user `text`, from `from`, on the status bar, as the newest
    /// notice.
    pub(super) fn tell(&mut self, from: Source, text: String) {
        self.notices.push(Notice {
            from,
            text,
            at: Instant::now(),
            left: None,
        });
    }

    /// Tells the user `text`, from `from`, as news: a notice that goes by
    /// itself after a while with the window in front, as × takes it sooner.
    pub(super) fn tell_news(&mut self, from: Source, text: String, cx: &mut Context<Self>) {
        // One count runs while any news is left.
        let counting = self.notices.iter().any(|n| n.left.is_some());
        self.notices.push(Notice {
            from,
            text,
            at: Instant::now(),
            left: Some(NEWS_LASTS),
        });
        if counting {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if !matches!(this.update(cx, |r, cx| r.age_news(cx)), Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// A second gone, for the news on the status bar if the window is in
    /// front. Whether any is left.
    fn age_news(&mut self, cx: &mut Context<Self>) -> bool {
        if self.in_front {
            let before = self.notices.len();
            for notice in &mut self.notices {
                if let Some(left) = &mut notice.left {
                    *left = left.saturating_sub(Duration::from_secs(1));
                }
            }
            self.notices.retain(|n| n.left.is_none_or(|l| !l.is_zero()));
            if self.notices.len() != before {
                if self.notices.is_empty() {
                    self.notices_open = false;
                }
                cx.notify();
            }
        }
        self.notices.iter().any(|n| n.left.is_some())
    }

    fn dismiss_notice(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.notices.len() {
            self.notices.remove(at);
        }
        if self.notices.is_empty() {
            self.notices_open = false;
        }
        cx.notify();
    }

    /// Closes the list of notices, if it's open. Whether it was.
    pub(super) fn close_notice_list(&mut self, cx: &mut Context<Self>) -> bool {
        let open = std::mem::take(&mut self.notices_open);
        if open {
            cx.notify();
        }
        open
    }

    /// What the bar says of the link: the workspace's host's, and its
    /// run's container's when that's in trouble. Nothing on the overview,
    /// whose pane has Connections.
    fn link_shown(&self, cx: &App) -> Option<(String, String, bool)> {
        let troubled = |s: &LinkStatus| s.troubled();
        if self.overview {
            return None;
        }
        let ws = self.workspace()?;
        let mut statuses = vec![ws.host.read(cx).status()];
        if let Some(run) = ws.run().filter(|run| run.place.host != ws.host) {
            statuses.push(run.place.host.read(cx).status());
        }
        if let Some(status) = statuses.iter().find(|s| troubled(s)) {
            return Some((status.label(), status.detail(), true));
        }
        let label = statuses.iter().map(LinkStatus::label).collect::<Vec<_>>();
        let detail = statuses.iter().map(LinkStatus::detail).collect::<Vec<_>>();
        Some((label.join(" · "), detail.join("\n"), false))
    }

    pub(super) fn status_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let t = *t;
        let mut bar = div()
            .relative()
            .flex_none()
            .h(px(HEIGHT))
            .flex()
            .items_center()
            .px(px(4.))
            .bg(t.chrome)
            .border_t_1()
            .border_color(t.border)
            .text_size(px(12.))
            .text_color(t.muted)
            .whitespace_nowrap();
        if let Some(newest) = self.notices.last() {
            let at = self.notices.len() - 1;
            let text = Clipped::new(newest.text.clone());
            let open = || {
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    // A click outside the list closes it before this hears
                    // the click: here, that click is the closing.
                    if this.closed_at.take() == Some(ev.position) {
                        return;
                    }
                    this.notices_open = !this.notices_open;
                    cx.notify();
                })
            };
            bar = bar
                .child(
                    div()
                        .id("status-notice")
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .min_w_0()
                        .text_color(t.error)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .when(!self.notices_open, |d| d.tooltip(text.tooltip()))
                        .on_mouse_down(MouseButton::Left, open())
                        .child(source_tag(&t, &newest.from))
                        .child(text.shortening(px(80.))),
                )
                .when(self.notices.len() > 1, |d| {
                    d.child(
                        div()
                            .id("status-notice-count")
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(3.))
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover).text_color(t.bright))
                            .on_mouse_down(MouseButton::Left, open())
                            .child(format!("1 of {}", self.notices.len())),
                    )
                })
                .child(
                    close_x(&t, "status-notice-close".into())
                        .ml(px(2.))
                        .on_click(cx.listener(move |this, _, _, cx| this.dismiss_notice(at, cx))),
                );
        }
        bar = bar.child(div().flex_1());
        if let Some((label, detail, troubled)) = self.link_shown(cx) {
            let detail = SharedString::from(detail);
            bar = bar.child(
                div()
                    .flex_none()
                    .w(px(1.))
                    .h(px(14.))
                    .mx(px(2.))
                    .bg(t.border),
            );
            bar = bar.child(
                div()
                    .id("status-link")
                    .flex_none()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .when(troubled, |d| {
                        d.text_color(t.input)
                            .child(div().size(px(7.)).rounded_full().bg(t.input))
                    })
                    .hover(|s| s.bg(t.hover))
                    .tooltip(move |window, cx| {
                        Tooltip::new(detail.clone())
                            .max_w(px(420.))
                            .text_size(px(12.5))
                            .build(window, cx)
                    })
                    .child(label),
            );
        }
        bar.children(self.notice_list(&t, cx))
    }

    /// The list of notices, open: newest first, each in full, hung above
    /// the bar from its left.
    fn notice_list(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.notices_open || self.notices.is_empty() {
            return None;
        }
        let count = self.notices.len();
        let title = match count {
            1 => "Notice".to_string(),
            n => format!("{n} notices"),
        };
        let rows = (self.notices.iter().enumerate().rev()).map(|(at, notice)| {
            div()
                .flex()
                .gap(px(10.))
                .px(px(12.))
                .py(px(9.))
                .border_t_1()
                .border_color(t.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .text_size(px(11.5))
                                .child(
                                    div()
                                        .text_color(t.muted)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(notice.from.label()),
                                )
                                .child(div().text_color(t.faint).child("·"))
                                .child(div().text_color(t.faint).child(ago(notice.at.elapsed()))),
                        )
                        .child(div().text_color(t.text).child(notice.text.clone())),
                )
                .child(
                    close_x(t, format!("notice-close-{at}").into())
                        .on_click(cx.listener(move |this, _, _, cx| this.dismiss_notice(at, cx))),
                )
        });
        let card = div()
            .w(px(440.))
            .flex()
            .flex_col()
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(9.))
            .shadow_lg()
            .overflow_hidden()
            .text_size(px(12.5))
            .whitespace_normal()
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.notices_open = false;
                this.closed_at = Some(ev.position);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(9.))
                    .text_color(t.bright)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .child(
                        div()
                            .id("notices-close-all")
                            .px(px(4.))
                            .rounded(px(3.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.accent)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.notices.clear();
                                this.notices_open = false;
                                cx.notify();
                            }))
                            .child("Close all"),
                    ),
            )
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("notice-rows")
                            .max_h(px(360.))
                            .overflow_y_scroll()
                            .track_scroll(&self.notice_scroll)
                            .children(rows),
                    )
                    .child(Scrollbar::vertical(&self.notice_scroll).id("notice-scrollbar")),
            );
        Some(
            div()
                .absolute()
                .left(px(8.))
                .top(px(-1.))
                .child(deferred(
                    anchored()
                        .anchor(Anchor::BottomLeft)
                        .offset(point(px(0.), px(-6.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(card),
                ))
                .into_any_element(),
        )
    }
}

/// Where a notice is from, as a small tag before its text on the bar.
fn source_tag(t: &Theme, from: &Source) -> Div {
    div()
        .flex_none()
        .px(px(5.))
        .rounded(px(4.))
        .border_1()
        .border_color(t.border)
        .text_size(px(11.))
        .text_color(t.muted)
        .child(from.label())
}

/// How long ago a notice came, in a few words.
fn ago(elapsed: Duration) -> String {
    match elapsed.as_secs() / 60 {
        0 => "just now".into(),
        1 => "a minute ago".into(),
        m if m < 60 => format!("{m} minutes ago"),
        m if m < 120 => "an hour ago".into(),
        m => format!("{} hours ago", m / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_says_where_it_s_from() {
        assert_eq!(
            Source::Run("feat/receipt".into()).label(),
            "run feat/receipt"
        );
        assert_eq!(
            Source::Container("shop-dev".into()).label(),
            "container shop-dev"
        );
        assert_eq!(Source::Ridgerunner.label(), "Ridgerunner");
        assert_eq!(
            Source::folder("/home/me/src/shop.worktrees/feat-cart/"),
            Source::Run("feat-cart".into())
        );
    }

    #[test]
    fn a_notice_s_age_is_said_in_a_few_words() {
        assert_eq!(ago(Duration::from_secs(5)), "just now");
        assert_eq!(ago(Duration::from_secs(70)), "a minute ago");
        assert_eq!(ago(Duration::from_secs(14 * 60)), "14 minutes ago");
        assert_eq!(ago(Duration::from_secs(90 * 60)), "an hour ago");
        assert_eq!(ago(Duration::from_secs(5 * 3600)), "5 hours ago");
    }
}
