//! Find in page: the box over a page's top right corner, through Ladybird's
//! own find, and working as Ladybird's own find bar does. A page tab has
//! one, and so does rendered markdown in a file tab; each puts it where it
//! goes, and opens it with its own keys.

use crate::field;
use crate::page_tab::button;
use crate::shortcuts::{Id, Keys};
use crate::theme::Theme;
use browser::{PageEvent, PageView};
use gpui::{
    Context, Entity, Focusable, IntoElement, KeyDownEvent, Render, Subscription, Window, div,
    prelude::*, px,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};

pub struct FindBox {
    /// The page it finds in: none while its view has none.
    page: Option<Entity<PageView>>,
    /// Whether it's shown.
    open: bool,
    field: Entity<InputState>,
    /// The last ask for the page's selected text, which only the last one's
    /// answer may fill in.
    asked: u64,
    _field: Subscription,
    _page: Option<Subscription>,
}

impl FindBox {
    pub fn new(
        page: Option<Entity<PageView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = field::state("", "Find", window, cx);
        let _field =
            cx.subscribe_in(
                &field,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.run(cx),
                    InputEvent::PressEnter { shift, .. } => this.step(!*shift, cx),
                    _ => {}
                },
            );
        let mut this = Self {
            page: None,
            open: false,
            field,
            asked: 0,
            _field,
            _page: None,
        };
        this.set_page(page, cx);
        this
    }

    /// Finds in `page` from now on. The find stays as it was: its view
    /// closes it, or runs it again there.
    pub fn set_page(&mut self, page: Option<Entity<PageView>>, cx: &mut Context<Self>) {
        // The count is redrawn as the page tells it.
        self._page = page.as_ref().map(|page| {
            cx.subscribe(page, |this, _, event: &PageEvent, cx| {
                if this.open && matches!(event, PageEvent::Changed) {
                    cx.notify();
                }
            })
        });
        self.page = page;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens it, its text selected and its keys, finding that again. As
    /// in Ladybird, text selected in the page replaces what it had: asked
    /// for before it finds, as finding moves the selection. A field that
    /// has the keys already keeps its text.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_keys = self.has_keys(window, cx);
        self.show(window, cx);
        let (false, Some(page)) = (had_keys, self.page.clone()) else {
            return self.run(cx);
        };
        self.asked += 1;
        let asked = self.asked;
        let before = field::value(&self.field, cx);
        let selected = page.update(cx, |p, _| p.evaluate("getSelection().toString()"));
        cx.spawn_in(window, async move |this, cx| {
            // One line of it, as a field takes.
            let selected = selected.await.ok().and_then(Result::ok);
            let selected = selected.and_then(|s| {
                let line = s.lines().find(|l| !l.trim().is_empty())?;
                Some(line.to_string())
            });
            let _ = this.update_in(cx, |this, window, cx| {
                // Closed, typed into or asked again since, it's out of date.
                if this.asked != asked || field::value(&this.field, cx) != before {
                    return;
                }
                if let Some(selected) = selected {
                    this.field.update(cx, |s, cx| {
                        s.set_value(selected, window, cx);
                        s.select_all(window, cx);
                    });
                }
                this.run(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Find Next, or Find Previous: the next match, or the one before, the
    /// keys staying where they are; a closed one opens again with what it
    /// had, as in Ladybird.
    pub fn next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            return self.step(forward, cx);
        }
        self.show(window, cx);
        self.run(cx);
    }

    /// Shown, its text selected and its keys.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.field.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    /// Esc: it closes, its highlights go, and the page has the keys.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide(cx);
        if let Some(page) = &self.page {
            let focus = page.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    /// It closes, and its highlights go, leaving the keys where they are:
    /// for a view that stops showing its page.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        // The selected text asked for isn't wanted now.
        self.asked += 1;
        if let Some(page) = &self.page {
            page.update(cx, |p, cx| p.end_find(cx));
        }
        cx.notify();
    }

    /// Finds what's in it again, if it's open: as it's typed, and in a page
    /// that's new or changed.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let (true, Some(page)) = (self.open, &self.page) else {
            return;
        };
        let query = field::value(&self.field, cx);
        page.update(cx, |p, cx| p.find(&query, false, cx));
    }

    /// The next match, or the one before.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(page) = &self.page {
            page.update(cx, |p, _| p.find_step(forward));
        }
    }

    /// Whether its field has the keys.
    pub fn has_keys(&self, window: &Window, cx: &gpui::App) -> bool {
        self.field.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Its own Esc, taken before the page's: true if it took it.
    pub fn escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = event.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.shift && !m.platform;
        if event.keystroke.key != "escape" || !plain || !self.has_keys(window, cx) {
            return false;
        }
        self.close(window, cx);
        true
    }
}

impl Render for FindBox {
    /// The field, which match of how many, the one before and the next, and
    /// closing it; nothing while it's closed. Its view places it.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let t = Theme::get(cx);
        let typed = !field::value(&self.field, cx).is_empty();
        let found = self.page.as_ref().and_then(|p| p.read(cx).found());
        let count = match (typed, found) {
            (false, _) | (true, None) => String::new(),
            (true, Some((_, Some(0)))) => "No matches".into(),
            (true, Some((current, Some(total)))) => format!("{} of {total}", current + 1),
            (true, Some((current, None))) => format!("{}", current + 1),
        };
        let found = matches!(found, Some((_, Some(n))) if n > 0);
        // The keys that work wherever the keys are: Enter, Shift+Enter and
        // Esc work only in the field.
        let keys = cx.global::<Keys>();
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(8.))
            .pr(px(4.))
            .py(px(4.))
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(6.))
            .shadow_lg()
            .text_size(px(12.5))
            .occlude()
            .child(
                div()
                    .w(px(200.))
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .bg(t.chrome)
                    .border_1()
                    .border_color(t.accent)
                    .rounded(px(4.))
                    .child(Input::new(&self.field).appearance(false).px_0().flex_1()),
            )
            .child(
                div()
                    .w(px(70.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(count),
            )
            .child(
                button(
                    &t,
                    "page-find-previous",
                    "icons/chevron-up.svg",
                    format!("Previous  {}", keys.label(Id::FindPrevious)),
                    found,
                )
                .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                button(
                    &t,
                    "page-find-next",
                    "icons/chevron-down.svg",
                    format!("Next  {}", keys.label(Id::FindNext)),
                    found,
                )
                .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                button(&t, "page-find-close", "icons/close.svg", "Close", true)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            )
            .into_any_element()
    }
}
