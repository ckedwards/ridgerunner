//! The right-click menus: a card of items, each with its icon in a column of
//! its own before its label, so the labels line up whatever the icons. And
//! [`Dropdown`], whether a menu a button opens is open.

use crate::theme::Theme;
use gpui::{
    ClickEvent, Div, Hsla, MouseButton, MouseDownEvent, Pixels, Point, Stateful, div, prelude::*,
    px, svg,
};

/// Which menu is open, if any, of those a view's buttons open: a click on
/// its own button closes it, one on another's opens that instead.
///
/// A press outside a menu closes it before the button under the press hears
/// of it, so a button that only looked at whether its menu is open would
/// open it again. The press that closed it is kept, for the button to tell.
pub struct Dropdown<M = ()> {
    open: Option<M>,
    /// The menu last closed by a press outside it, and where that was.
    closed: Option<(M, Point<Pixels>)>,
}

impl<M> Default for Dropdown<M> {
    fn default() -> Self {
        Dropdown {
            open: None,
            closed: None,
        }
    }
}

impl<M: Copy + PartialEq> Dropdown<M> {
    /// The menu open.
    pub fn get(&self) -> Option<M> {
        self.open
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether `menu` is the one open.
    pub fn shows(&self, menu: M) -> bool {
        self.open == Some(menu)
    }

    /// Closes the menu. Whether one was open.
    pub fn close(&mut self) -> bool {
        self.open.take().is_some()
    }

    /// Closes the menu for a press outside it, from its `on_mouse_down_out`.
    pub fn press_outside(&mut self, press: &MouseDownEvent) {
        let menu = self.open.take();
        // Only the left button's press goes on to be a click.
        self.closed = menu
            .filter(|_| press.button == MouseButton::Left)
            .map(|menu| (menu, press.position));
    }

    /// Opens `menu`, or closes it if it's open or this press just closed it,
    /// for a click on its button pressed at `pressed`: see [`pressed`].
    /// Whether it's open now.
    pub fn toggle(&mut self, menu: M, pressed: Option<Point<Pixels>>) -> bool {
        let closed = self.closed.take();
        let was_open =
            self.shows(menu) || closed.is_some_and(|(was, at)| was == menu && Some(at) == pressed);
        self.open = (!was_open).then_some(menu);
        self.is_open()
    }
}

/// Where the mouse went down for a click; none for one by the keyboard.
pub fn pressed(click: &ClickEvent) -> Option<Point<Pixels>> {
    match click {
        ClickEvent::Mouse(click) => Some(click.down.position),
        _ => None,
    }
}

/// The menus' icons, Lucide's: gpui-kit's own, or the app's in `assets/icons/`.
pub mod icon {
    pub const CLOSE: &str = "icons/close.svg";
    pub const RENAME: &str = "icons/pencil.svg";
    pub const TO_FRONT: &str = "icons/arrow-left-to-line.svg";
    pub const TO_BACK: &str = "icons/arrow-right-to-line.svg";
    pub const KEEP_OPEN: &str = "icons/pin.svg";
    pub const IN_FILES: &str = "icons/files.svg";
    pub const IN_TAB: &str = "icons/app-window.svg";
    pub const MUTE: &str = "icons/volume-x.svg";
    pub const UNMUTE: &str = "icons/volume-2.svg";
    pub const NEW_FILE: &str = "icons/file-plus.svg";
    pub const SAVE_AS: &str = "icons/save.svg";
    pub const COPY_PATH: &str = "icons/copy.svg";
    pub const COPY_RELATIVE: &str = "icons/copy-slash.svg";
    pub const FOLDER: &str = "icons/folder-open.svg";
    pub const TO_RUN: &str = "icons/corner-up-right.svg";
    pub const SOURCE: &str = "icons/code-xml.svg";
    pub const LOCK: &str = "icons/lock.svg";
    pub const UNLOCK: &str = "icons/lock-open.svg";
    pub(super) const MORE: &str = "icons/chevron-right.svg";
    pub(super) const OFF: &str = "icons/square.svg";
    pub(super) const ON: &str = "icons/square-check.svg";

    #[cfg(test)]
    pub(super) const ALL: [&str; 20] = [
        CLOSE,
        RENAME,
        TO_FRONT,
        TO_BACK,
        KEEP_OPEN,
        IN_TAB,
        MUTE,
        UNMUTE,
        NEW_FILE,
        SAVE_AS,
        COPY_PATH,
        COPY_RELATIVE,
        FOLDER,
        TO_RUN,
        SOURCE,
        LOCK,
        UNLOCK,
        MORE,
        OFF,
        ON,
    ];
}

/// A right click's menu, as a tab's, a run's in the run strip or a file's:
/// a card of [`context_item`]s, a click outside closing it.
pub fn context_menu(t: &Theme) -> Div {
    div()
        .min_w(px(170.))
        .p(px(4.))
        .flex()
        .flex_col()
        .bg(t.raised)
        .border_1()
        .border_color(t.border)
        .rounded(px(8.))
        .shadow_lg()
        .text_size(px(12.5))
        .occlude()
}

/// An item in a [`context_menu`]: its icon, at the label's color, then its
/// label, and its shortcut, if it has one, at its right. The icons are all
/// one width, so every item's label starts at the same place.
pub fn context_item(
    t: &Theme,
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    key: Option<String>,
) -> Stateful<Div> {
    menu_row(t, id, icon, None, label, key)
}

/// An item in a [`context_menu`] that turns something on or off: an empty
/// box when it's off, a ticked one in `on_color` when it's on.
pub fn context_toggle(
    t: &Theme,
    id: &'static str,
    label: &'static str,
    on: bool,
    on_color: Hsla,
) -> Stateful<Div> {
    let icon = match on {
        true => icon::ON,
        false => icon::OFF,
    };
    menu_row(t, id, icon, on.then_some(on_color), label, None)
}

/// An item in a [`context_menu`] with a list of its own beside it, which a
/// chevron at its right says.
pub fn context_submenu(
    t: &Theme,
    id: &'static str,
    icon: &'static str,
    label: &'static str,
) -> Stateful<Div> {
    let more = svg().path(icon::MORE).size(px(12.)).flex_none();
    menu_row(t, id, icon, None, label, None).child(more.text_color(t.faint))
}

/// A [`context_menu`] row: the icon, in `tint` if it has one or else
/// brightening with the label on hover, then the label and the shortcut.
fn menu_row(
    t: &Theme,
    id: &'static str,
    icon: &'static str,
    tint: Option<Hsla>,
    label: &'static str,
    key: Option<String>,
) -> Stateful<Div> {
    let bright = t.bright;
    // An svg takes no color from its parent, so it follows the row's hover
    // through the group.
    let icon = svg()
        .path(icon)
        .size(px(14.))
        .flex_none()
        .text_color(tint.unwrap_or(t.text));
    let icon = match tint {
        Some(_) => icon,
        None => icon.group_hover(id, move |s| s.text_color(bright)),
    };
    div()
        .id(id)
        .group(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(18.))
        .px(px(10.))
        .py(px(5.))
        .rounded(px(5.))
        .cursor_pointer()
        .text_color(t.text)
        .hover(|s| s.bg(t.hover).text_color(t.bright))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon)
                .child(label),
        )
        .children(key.map(|k| div().text_size(px(11.)).text_color(t.faint).child(k)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AssetSource, Context, Entity, Modifiers, VisualTestContext, Window, point};

    /// Two buttons side by side, each opening a menu below them, as the
    /// page bar's are.
    #[derive(Default)]
    struct Buttons(Dropdown<usize>);

    impl Render for Buttons {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let button = |menu: usize, cx: &mut Context<Self>| {
                div().id(menu).size(px(20.)).on_click(cx.listener(
                    move |this, ev: &ClickEvent, _, cx| {
                        this.0.toggle(menu, pressed(ev));
                        cx.notify();
                    },
                ))
            };
            let card = div()
                .absolute()
                .top(px(40.))
                .size(px(100.))
                .occlude()
                .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.0.press_outside(ev);
                    cx.notify();
                }));
            div()
                .size_full()
                .flex()
                .child(button(0, cx))
                .child(button(1, cx))
                .when(self.0.is_open(), |d| d.child(card))
        }
    }

    fn buttons(cx: &mut gpui::TestAppContext) -> (Entity<Buttons>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|_, _| Buttons::default());
        cx.run_until_parked();
        (view, cx)
    }

    /// The menu open after a click at `x`, `y`.
    fn click(view: &Entity<Buttons>, x: f32, y: f32, cx: &mut VisualTestContext) -> Option<usize> {
        cx.simulate_click(point(px(x), px(y)), Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |v, _| v.0.get())
    }

    #[gpui::test]
    fn a_click_on_its_button_closes_a_menu_and_the_next_opens_it(cx: &mut gpui::TestAppContext) {
        let (view, cx) = buttons(cx);
        for _ in 0..2 {
            assert_eq!(click(&view, 10., 10., cx), Some(0));
            assert_eq!(click(&view, 10., 10., cx), None);
        }
        // Not where it was clicked before.
        assert_eq!(click(&view, 10., 10., cx), Some(0));
        assert_eq!(click(&view, 5., 5., cx), None);
    }

    #[gpui::test]
    fn a_click_on_another_button_opens_its_menu(cx: &mut gpui::TestAppContext) {
        let (view, cx) = buttons(cx);
        assert_eq!(click(&view, 10., 10., cx), Some(0));
        assert_eq!(click(&view, 30., 10., cx), Some(1));
        assert_eq!(click(&view, 30., 10., cx), None);
    }

    #[gpui::test]
    fn a_click_elsewhere_closes_a_menu_and_one_in_it_does_not(cx: &mut gpui::TestAppContext) {
        let (view, cx) = buttons(cx);
        assert_eq!(click(&view, 10., 10., cx), Some(0));
        assert_eq!(click(&view, 50., 60., cx), Some(0));
        assert_eq!(click(&view, 300., 300., cx), None);
        assert_eq!(click(&view, 10., 10., cx), Some(0));
    }

    /// A right press on the button isn't a click on it, so the left click
    /// after it opens the menu.
    #[gpui::test]
    fn a_right_press_on_its_button_only_closes_a_menu(cx: &mut gpui::TestAppContext) {
        let (view, cx) = buttons(cx);
        assert_eq!(click(&view, 10., 10., cx), Some(0));
        let at = point(px(10.), px(10.));
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        assert_eq!(view.read_with(cx, |v, _| v.0.get()), None);
        assert_eq!(click(&view, 10., 10., cx), Some(0));
    }

    /// An icon the app can't find draws nothing, leaving a blank in the
    /// column, so each one has to be served.
    #[test]
    fn every_icon_is_served() {
        for path in icon::ALL {
            let svg = crate::look::Assets.load(path).unwrap();
            assert!(svg.is_some_and(|b| !b.is_empty()), "{path} isn't served");
        }
    }
}
