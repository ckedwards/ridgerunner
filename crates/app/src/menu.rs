//! The right-click menus: a card of items, each with its icon in a column of
//! its own before its label, so the labels line up whatever the icons.

use crate::theme::Theme;
use gpui::{Div, Hsla, Stateful, div, prelude::*, px, svg};

/// The menus' icons, Lucide's: gpui-kit's own, or the app's in `assets/icons/`.
pub mod icon {
    pub const CLOSE: &str = "icons/close.svg";
    pub const RENAME: &str = "icons/pencil.svg";
    pub const TO_FRONT: &str = "icons/arrow-left-to-line.svg";
    pub const TO_BACK: &str = "icons/arrow-right-to-line.svg";
    pub const KEEP_OPEN: &str = "icons/pin.svg";
    pub const IN_TAB: &str = "icons/app-window.svg";
    pub const MUTE: &str = "icons/volume-x.svg";
    pub const UNMUTE: &str = "icons/volume-2.svg";
    pub const NEW_FILE: &str = "icons/file-plus.svg";
    pub const SAVE_AS: &str = "icons/save.svg";
    pub(super) const OFF: &str = "icons/square.svg";
    pub(super) const ON: &str = "icons/square-check.svg";

    #[cfg(test)]
    pub(super) const ALL: [&str; 12] = [
        CLOSE, RENAME, TO_FRONT, TO_BACK, KEEP_OPEN, IN_TAB, MUTE, UNMUTE, NEW_FILE, SAVE_AS, OFF,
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
    use super::icon;
    use gpui::AssetSource;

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
