//! Settings' Shortcuts tab: every keyboard shortcut, by where it applies,
//! with its keys. A click on a shortcut's keys records new ones from the
//! next key press, Esc cancelling. Keys another shortcut has where the two
//! meet, or keys a terminal program reads, ask first; the first swaps the
//! two. A changed shortcut has a reset, and Reset all puts back every one.

use super::*;
use crate::shortcuts::{Combo, Id, Keys, Place as KeyPlace, TABLE, Taking, shortcut};

/// A shortcut's new keys being recorded.
pub(super) enum Recording {
    /// Waiting for them.
    Listening(Id),
    /// Pressed, and asking before they're used.
    Asking {
        id: Id,
        combo: Combo,
        taking: Taking,
    },
}

impl Recording {
    fn id(&self) -> Id {
        match self {
            Recording::Listening(id) | Recording::Asking { id, .. } => *id,
        }
    }
}

/// The hint under the dialog, which says what the keys do now.
pub(super) fn hint(recording: Option<&Recording>) -> &'static str {
    match recording {
        None => "↑↓ moves · Enter changes the keys · Tab switches tabs · Esc closes",
        Some(Recording::Listening(_)) => "Press the new keys · Esc cancels",
        Some(Recording::Asking { taking, .. }) if taking.conflict.is_some() => {
            "Enter swaps them · Esc cancels"
        }
        Some(Recording::Asking { .. }) => "Enter uses them · Esc cancels",
    }
}

/// The list's child that holds the table's row `at`: each place's rows
/// follow its heading.
pub(super) fn list_child(at: usize) -> usize {
    let place = TABLE[at].place;
    let headings = KeyPlace::ALL.iter().position(|p| *p == place).unwrap_or(0) + 1;
    at + headings
}

/// What asking says about the keys pressed.
fn question(id: Id, combo: &Combo, taking: &Taking, keys: &Keys) -> String {
    let mut parts = Vec::new();
    if let Some(other) = taking.conflict {
        let other = shortcut(other);
        let place = if other.place == shortcut(id).place {
            String::new()
        } else {
            format!(" ({})", other.place.name().to_lowercase())
        };
        parts.push(format!(
            "{} is {}'s{place}. Swap them, giving it {}?",
            combo.label(),
            other.name,
            keys.labels(id)
        ));
    }
    if taking.terminal {
        parts.push(format!(
            "Programs in a terminal use {}: a terminal won't get it any more.",
            combo.label()
        ));
    }
    parts.join(" ")
}

impl Root {
    /// Starts recording new keys for the table's row `at`.
    pub(super) fn start_recording(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        settings.pick = Pick::Shortcut(at);
        settings.recording = Some(Recording::Listening(TABLE[at].id));
        // Away from a file or a page, whose own bindings would take the
        // keys before the dialog saw them.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// A key while recording: the new keys, or the answer to a question.
    pub(super) fn recording_key(
        &mut self,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let Some(recording) = settings.recording.take() else {
            return;
        };
        let combo = Combo::from_keystroke(&ev.keystroke);
        let esc = combo == Combo::parse("escape").expect("Esc reads");
        match recording {
            Recording::Listening(_) | Recording::Asking { .. } if esc => {}
            Recording::Listening(id) if combo.is_modifier() => {
                settings.recording = Some(Recording::Listening(id));
            }
            Recording::Listening(id) => {
                let keys = cx.global::<Keys>();
                if keys.of(id) == [combo.clone()] {
                    return;
                }
                let taking = keys.taking(id, &combo);
                if taking.conflict.is_none() && !taking.terminal {
                    self.change_keys(id, combo, None, cx);
                } else {
                    settings.recording = Some(Recording::Asking { id, combo, taking });
                }
            }
            Recording::Asking { id, combo, taking } if ev.keystroke.key == "enter" => {
                self.change_keys(id, combo, taking.conflict, cx);
            }
            asking @ Recording::Asking { .. } => settings.recording = Some(asking),
        }
    }

    /// Answers yes to the question asked.
    fn confirm_keys(&mut self, cx: &mut Context<Self>) {
        let recording = self.settings.as_mut().and_then(|s| s.recording.take());
        if let Some(Recording::Asking { id, combo, taking }) = recording {
            self.change_keys(id, combo, taking.conflict, cx);
        }
    }

    fn cancel_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = &mut self.settings {
            settings.recording = None;
        }
        cx.notify();
    }

    /// Puts `id` on `combo`, swapping with `other` when it had them.
    fn change_keys(&mut self, id: Id, combo: Combo, other: Option<Id>, cx: &mut Context<Self>) {
        let mut keys = cx.global::<Keys>().clone();
        match other {
            Some(other) => keys.swap(id, combo, other),
            None => keys.set(id, vec![combo]),
        }
        self.use_keys(keys, cx);
    }

    fn use_keys(&mut self, keys: Keys, cx: &mut Context<Self>) {
        crate::shortcuts::apply(keys, cx);
        self.save(cx);
        cx.notify();
    }

    fn reset_shortcut(&mut self, id: Id, cx: &mut Context<Self>) {
        let mut keys = cx.global::<Keys>().clone();
        keys.reset(id);
        self.use_keys(keys, cx);
    }

    fn reset_shortcuts(&mut self, cx: &mut Context<Self>) {
        let mut keys = cx.global::<Keys>().clone();
        keys.reset_all();
        if let Some(settings) = &mut self.settings {
            settings.recording = None;
        }
        self.use_keys(keys, cx);
    }

    pub(super) fn shortcuts_page(
        &self,
        t: &Theme,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = *t;
        let keys = cx.global::<Keys>().clone();
        let changed = keys.any_changed();
        // Its place is kept while it's hidden, so the list stays put.
        let reset_all = button(&t, "shortcuts-reset", "Reset all", false)
            .flex_none()
            .when(!changed, |d| d.invisible())
            .when(changed, |d| {
                d.on_click(cx.listener(|this, _, _, cx| {
                    this.clicked();
                    this.reset_shortcuts(cx)
                }))
            });
        let recording = settings.recording.as_ref();
        let mut list = div()
            .id("shortcut-list")
            .size_full()
            .track_scroll(&settings.shortcut_scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            // A gutter for the scrollbar.
            .pr(px(14.));
        for place in KeyPlace::ALL {
            list = list.child(
                div()
                    .flex_none()
                    .pt(px(10.))
                    .pb(px(4.))
                    .px(px(10.))
                    .text_size(px(12.))
                    .text_color(t.faint)
                    .child(place.name()),
            );
            for (at, row) in TABLE.iter().enumerate().filter(|(_, s)| s.place == place) {
                let picked = settings.keys && settings.pick == Pick::Shortcut(at);
                let recording = recording.filter(|r| r.id() == row.id);
                list = list.child(self.shortcut_row(&t, at, &keys, picked, recording, cx));
            }
        }
        let list = div().relative().flex_1().min_h_0().child(list).child(
            Scrollbar::vertical(&settings.shortcut_scroll)
                .id("shortcut-list-scrollbar")
                .mode(ScrollbarMode::Always),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child("Click a shortcut's keys to change them."),
                    )
                    .child(reset_all),
            )
            .child(list)
    }

    /// A shortcut's row: its name, its keys to click, and its reset once
    /// changed; with the question under it while one is asked.
    fn shortcut_row(
        &self,
        t: &Theme,
        at: usize,
        keys: &Keys,
        picked: bool,
        recording: Option<&Recording>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = *t;
        let row = &TABLE[at];
        let id = row.id;
        let listening = matches!(recording, Some(Recording::Listening(_)));
        let shown = match recording {
            Some(Recording::Listening(_)) => "Press the new keys…".to_string(),
            Some(Recording::Asking { combo, .. }) => combo.label(),
            None => keys.labels(id),
        };
        let chip = div()
            .id(SharedString::from(format!("shortcut-{}-keys", row.key)))
            .flex_none()
            .min_w(px(120.))
            .px(px(8.))
            .py(px(2.))
            .rounded(px(5.))
            .border_1()
            .border_color(if recording.is_some() {
                t.accent
            } else {
                t.border
            })
            .bg(t.chrome)
            .font_family(theme::mono())
            .text_size(px(12.))
            .text_center()
            .text_color(if listening { t.muted } else { t.bright })
            .cursor_pointer()
            .hover(|s| s.border_color(t.accent))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.clicked();
                this.start_recording(at, window, cx);
            }))
            .child(shown);
        let reset = div()
            .id(SharedString::from(format!("shortcut-{}-reset", row.key)))
            .flex_none()
            .w(px(44.))
            .text_size(px(12.))
            .text_color(t.muted)
            .when(!keys.changed(id), |d| d.invisible())
            .when(keys.changed(id), |d| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(t.bright))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.clicked();
                        this.reset_shortcut(id, cx);
                    }))
            })
            .child("Reset");
        let line = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().text_color(t.text).child(row.name))
            .child(chip)
            .child(reset);
        let asking = match recording {
            Some(Recording::Asking { combo, taking, .. }) => {
                let yes = if taking.conflict.is_some() {
                    "Swap"
                } else {
                    "Use it"
                };
                Some(
                    div()
                        .mt(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.))
                                .text_color(t.text)
                                .child(question(id, combo, taking, keys)),
                        )
                        .child(
                            button(&t, "shortcut-cancel", "Cancel", false)
                                .flex_none()
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_recording(cx))),
                        )
                        .child(
                            button(&t, "shortcut-yes", yes, true)
                                .flex_none()
                                .on_click(cx.listener(|this, _, _, cx| this.confirm_keys(cx))),
                        ),
                )
            }
            _ => None,
        };
        div()
            .id(SharedString::from(format!("shortcut-{}", row.key)))
            .flex_none()
            .flex()
            .flex_col()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .when(picked || recording.is_some(), |d| d.bg(t.hover))
            .child(line)
            .children(asking)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_finds_each_rows_child_after_its_heading() {
        // The table is in the list's order, its places together.
        let mut places: Vec<KeyPlace> = TABLE.iter().map(|s| s.place).collect();
        places.dedup();
        assert_eq!(places, KeyPlace::ALL);
        assert_eq!(list_child(0), 1);
        let first_page = TABLE.iter().position(|s| s.place == KeyPlace::Page);
        // Everywhere's heading and rows, the terminal's, find's, then the
        // page's heading.
        assert_eq!(list_child(first_page.unwrap()), first_page.unwrap() + 4);
    }

    #[test]
    fn the_question_names_the_other_shortcut_and_the_terminal() {
        let keys = Keys::default();
        let combo = Combo::parse("ctrl-shift-b").unwrap();
        let taking = keys.taking(Id::NewShell, &combo);
        assert_eq!(
            question(Id::NewShell, &combo, &taking, &keys),
            "Ctrl+Shift+B is New page's. Swap them, giving it Ctrl+Shift+T?"
        );
        let combo = Combo::parse("ctrl-l").unwrap();
        let taking = keys.taking(Id::NewShell, &combo);
        assert_eq!(
            question(Id::NewShell, &combo, &taking, &keys),
            "Ctrl+L is Edit the address's (in a page). Swap them, giving it Ctrl+Shift+T? \
             Programs in a terminal use Ctrl+L: a terminal won't get it any more."
        );
    }
}
