//! Find and replace in a file's source: the bar over the editor. It stands in
//! for gpui-component's own search panel, whose buttons have no tooltips, and
//! is laid out as that is. The editor still does the searching: it keeps the
//! query and its matches, draws them and replaces them, through the methods
//! it has for a search bar that isn't its own.

use crate::field;
use crate::file::FindAndReplace;
use crate::shortcuts::{Id, Keys};
use crate::theme::Theme;
use gpui::{
    App, Context, Entity, Focusable, IntoElement, Pixels, Render, SharedString, Subscription,
    Window, div, prelude::*, px,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{
    EditorState, Enter, Escape, IndentInline, Input, InputEvent, InputState, OutdentInline,
};
use gpui_kit::component::{Disableable, ElementExt, IconName, Selectable, Sizable};

pub struct SourceFind {
    editor: Entity<EditorState>,
    /// Whether it's shown.
    open: bool,
    /// Whether the replacement's row is shown, where the file can be edited.
    replacing: bool,
    field: Entity<InputState>,
    replacement: Entity<InputState>,
    /// How wide the field was last laid out, for the replacement's to match.
    field_width: Pixels,
    _field: Subscription,
    _editor: Subscription,
}

impl SourceFind {
    /// The bar for `editor`, which has its own panel turned off. The file
    /// view passes find's keys on to it.
    pub fn new(editor: Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = field::state("", "", window, cx);
        let replacement = field::state("", "", window, cx);
        let _field = cx.subscribe(&field, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.run(cx);
            }
        });
        // The count, and what can be replaced, are the editor's.
        let _editor = cx.observe(&editor, |this, _, cx| {
            if this.open {
                cx.notify();
            }
        });
        Self {
            editor,
            open: false,
            replacing: false,
            field,
            replacement,
            field_width: Pixels::ZERO,
            _field,
            _editor,
        }
    }

    /// Find's keys, or the ones for find and replace: it's shown, its text
    /// selected and its keys, finding the editor's selected text, or what it
    /// had if none is.
    pub fn open(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.replacing = replacing;
        let selected = self.editor.read(cx).selected_text().to_string();
        self.field.update(cx, |s, cx| {
            if !selected.is_empty() {
                s.set_value(selected, window, cx);
            }
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.run(cx);
    }

    /// Find next, or Find previous, the keys staying where they are; a
    /// closed one opens again with what it had.
    pub fn next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.step(forward, cx);
        } else {
            self.open(false, window, cx);
        }
    }

    /// It closes, its highlights go, and the editor has the keys.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.editor.update(cx, |e, cx| {
            e.close_search(cx);
            e.focus(window, cx);
        });
        cx.notify();
    }

    /// Finds what's in it, as it's typed.
    fn run(&mut self, cx: &mut Context<Self>) {
        let query = field::value(&self.field, cx);
        self.editor.update(cx, |e, cx| {
            let any_case = e.search_session().case_insensitive;
            e.set_search_query(query, any_case, cx);
        });
        cx.notify();
    }

    fn toggle_case(&mut self, cx: &mut Context<Self>) {
        let query = field::value(&self.field, cx);
        self.editor.update(cx, |e, cx| {
            let any_case = e.search_session().case_insensitive;
            e.set_search_query(query, !any_case, cx);
        });
    }

    fn toggle_whole_word(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            let whole = e.search_session().is_whole_word();
            e.set_search_whole_word(!whole, cx);
        });
    }

    /// The next match, or the one before.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            if forward {
                e.next_search_match(cx);
            } else {
                e.previous_search_match(cx);
            }
        });
    }

    /// Whether the replacement's row is shown, with something to do.
    fn replaces(&self, cx: &App) -> bool {
        self.open && self.replacing && self.editor.read(cx).is_replaceable()
    }

    /// Shows the replacement's row, or hides it, the keys going to the field
    /// used next.
    fn toggle_replacing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.read(cx).is_replaceable() {
            return;
        }
        self.replacing = !self.replacing;
        let next = if self.replacing {
            &self.replacement
        } else {
            &self.field
        };
        field::focus(next, window, cx);
        cx.notify();
    }

    /// Replaces the current match, or every one: false if the replacement's
    /// row isn't shown, so the keys for it are left alone.
    pub fn replace(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.replaces(cx) {
            return false;
        }
        let with = field::value(&self.replacement, cx);
        self.editor.update(cx, |e, cx| {
            if all {
                e.replace_all_search_matches(&with, window, cx);
            } else {
                e.replace_current_search_match(&with, window, cx);
            }
        });
        true
    }

    /// Tab, either way, goes between its two fields.
    fn other_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.replaces(cx) {
            return;
        }
        let in_field = self.field.read(cx).focus_handle(cx).is_focused(window);
        let next = if in_field {
            &self.replacement
        } else {
            &self.field
        };
        field::focus(next, window, cx);
    }
}

/// What a button does, and its keys if it has any.
fn tip(what: &str, keys: &str) -> SharedString {
    if keys.is_empty() {
        return what.to_string().into();
    }
    format!("{what}  {keys}").into()
}

impl Render for SourceFind {
    /// The field with its two toggles, the replacement's toggle, the match
    /// before and the next, which match of how many, and closing it; under
    /// them the replacement's row. Nothing while it's closed.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let t = Theme::get(cx);
        let keys = cx.global::<Keys>();
        let one_tip = tip("Replace the next match", &keys.label(Id::ReplaceNext));
        let all_tip = tip("Replace every match", &keys.label(Id::ReplaceAll));
        // Keys that work from the text too, not only in the bar's fields as
        // Enter and Esc do.
        let previous_tip = tip("Previous", &keys.label(Id::FindPrevious));
        let next_tip = tip("Next", &keys.label(Id::FindNext));
        let replace_tip = tip("Replace", &keys.label(Id::FindAndReplace));
        let replacing = self.replaces(cx);
        let editor = self.editor.read(cx);
        let replaceable = editor.is_replaceable();
        let session = editor.search_session();
        let (match_case, whole_word) = (!session.case_insensitive, session.is_whole_word());
        let (found, count) = (!session.matcher.is_empty(), session.matcher.label());

        let toggle = |id: &'static str, icon: IconName, tip: &'static str, on: bool| {
            Button::new(id)
                .selected(on)
                .toggled(on)
                .xsmall()
                .compact()
                .text()
                .icon(icon)
                .tooltip(tip)
        };
        let button = |id: &'static str, icon: IconName, tip: SharedString| {
            Button::new(id).xsmall().ghost().icon(icon).tooltip(tip)
        };
        let toggles = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                toggle(
                    "source-find-case",
                    IconName::CaseSensitive,
                    "Match case",
                    match_case,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_case(cx))),
            )
            .child(
                toggle(
                    "source-find-word",
                    IconName::WholeWord,
                    "Whole word",
                    whole_word,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_whole_word(cx))),
            );
        let bar = cx.entity();
        let field = div()
            .flex()
            .flex_1()
            .child(
                Input::new(&self.field)
                    .focus_bordered(false)
                    .suffix(toggles)
                    .small()
                    .w_full()
                    .shadow_none(),
            )
            .on_prepaint(move |bounds, _, cx| {
                bar.update(cx, |this, _| this.field_width = bounds.size.width)
            });
        let row = || div().flex().items_center().w_full().gap_2();
        let finding = row()
            .child(field)
            .when(replaceable, |d| {
                d.child(
                    button("source-find-replacing", IconName::Replace, replace_tip)
                        .selected(replacing)
                        .toggled(replacing)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_replacing(window, cx)),
                        ),
                )
            })
            .child(
                button("source-find-previous", IconName::ChevronLeft, previous_tip)
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                button("source-find-next", IconName::ChevronRight, next_tip)
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                div()
                    .min_w_16()
                    .text_sm()
                    .text_color(if found { t.text } else { t.muted })
                    .child(count),
            )
            .child(div().w_7())
            .child(
                button("source-find-close", IconName::Close, "Close".into())
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        let replacement = replacing.then(|| {
            row()
                .child(
                    Input::new(&self.replacement)
                        .focus_bordered(false)
                        .small()
                        .w(self.field_width)
                        .shadow_none(),
                )
                .child(
                    Button::new("source-find-replace")
                        .small()
                        .label("Replace")
                        .tooltip(one_tip)
                        .disabled(!found)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.replace(false, window, cx);
                        })),
                )
                .child(
                    Button::new("source-find-replace-all")
                        .small()
                        .label("Replace All")
                        .tooltip(all_tip)
                        .disabled(!found)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.replace(true, window, cx);
                        })),
                )
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .gap_1()
            .px_3()
            .py_2()
            .occlude()
            .font_family(crate::theme::UI_FONT)
            .bg(t.raised)
            .border_b_1()
            .border_color(t.border)
            .rounded(px(3.))
            .on_action(cx.listener(|this, enter: &Enter, _, cx| this.step(!enter.shift, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.close(window, cx)))
            .on_action(
                cx.listener(|this, _: &IndentInline, window, cx| this.other_field(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OutdentInline, window, cx| this.other_field(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FindAndReplace, window, cx| {
                    this.toggle_replacing(window, cx)
                }),
            )
            .child(finding)
            .children(replacement)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::{Find, FindNext, FindPrevious};
    use crate::shortcuts::Combo;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_kit::base::test_support::{ElementSnapshot, find_all};
    use gpui_kit::component::input::{Editor, ReplaceAll, ReplaceNext};

    /// An editor with the bar over it, and the keys passed on to the bar,
    /// as a file view has them.
    struct Source {
        editor: Entity<EditorState>,
        find: Entity<SourceFind>,
        readonly: bool,
    }

    impl Render for Source {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("FileView")
                .on_action(cx.listener(|v, _: &Find, window, cx| {
                    v.find.update(cx, |f, cx| f.open(false, window, cx));
                }))
                .on_action(cx.listener(|v, _: &FindAndReplace, window, cx| {
                    v.find.update(cx, |f, cx| f.open(true, window, cx));
                }))
                .on_action(cx.listener(|v, _: &FindNext, window, cx| {
                    v.find.update(cx, |f, cx| f.next(true, window, cx));
                }))
                .on_action(cx.listener(|v, _: &FindPrevious, window, cx| {
                    v.find.update(cx, |f, cx| f.next(false, window, cx));
                }))
                .on_action(cx.listener(|v, _: &ReplaceNext, window, cx| {
                    v.find.update(cx, |f, cx| f.replace(false, window, cx));
                }))
                .on_action(cx.listener(|v, _: &ReplaceAll, window, cx| {
                    v.find.update(cx, |f, cx| f.replace(true, window, cx));
                }))
                .size_full()
                .flex()
                .flex_col()
                .child(self.find.clone())
                .child(Editor::new(&self.editor).readonly(self.readonly).flex_1())
        }
    }

    /// `text` in an editor that has the keys, on the default shortcuts.
    fn source<'a>(
        text: &str,
        readonly: bool,
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<EditorState>,
        Entity<SourceFind>,
        &'a mut VisualTestContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Theme::new(crate::theme::Pair::ALL[0], true));
            crate::shortcuts::apply(Keys::default(), cx);
        });
        let made = std::cell::RefCell::new(None);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| {
                let mut state = EditorState::new(window, cx).searchable(false);
                state.set_value(text.to_string(), window, cx);
                state
            });
            let find = cx.new(|cx| SourceFind::new(editor.clone(), window, cx));
            editor.update(cx, |e, cx| e.focus(window, cx));
            *made.borrow_mut() = Some((editor.clone(), find.clone()));
            let view = cx.new(|_| Source {
                editor,
                find,
                readonly,
            });
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.simulate_resize(gpui::size(px(900.), px(600.)));
        cx.run_until_parked();
        let (editor, find) = made.take().unwrap();
        (editor, find, cx)
    }

    fn button(id: &'static str, cx: &mut VisualTestContext) -> Option<ElementSnapshot> {
        cx.run_until_parked();
        cx.update(|window, _| find_all(window, &[], &id.into()).into_iter().next())
    }

    fn click(id: &'static str, cx: &mut VisualTestContext) {
        let at = button(id, cx).expect(id).bounds().center();
        cx.simulate_click(at, Default::default());
        cx.run_until_parked();
    }

    fn count(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
        editor.read_with(cx, |e, _| e.search_session().matcher.label())
    }

    fn text(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
        editor.read_with(cx, |e, _| e.value().to_string())
    }

    /// Find, and Find and replace, on their default keys.
    const FIND: &str = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    const REPLACE: &str = if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    };

    const NEXT: &str = if cfg!(target_os = "macos") {
        "cmd-g"
    } else {
        "ctrl-g"
    };
    const PREVIOUS: &str = if cfg!(target_os = "macos") {
        "cmd-shift-g"
    } else {
        "ctrl-shift-g"
    };

    #[gpui::test]
    fn each_button_says_what_it_does_and_its_keys(cx: &mut TestAppContext) {
        let (_, _, cx) = source("one two one", false, cx);
        cx.simulate_keystrokes(REPLACE);
        cx.simulate_input("one");
        let replace = tip("Replace", &Combo::parse(REPLACE).unwrap().label());
        let previous = tip("Previous", &Keys::default().label(Id::FindPrevious));
        let next = tip("Next", &Keys::default().label(Id::FindNext));
        // An icon's tooltip is its name, and a word's is its description.
        for (id, says) in [
            ("source-find-case", "Match case"),
            ("source-find-word", "Whole word"),
            ("source-find-replacing", &*replace),
            ("source-find-previous", &*previous),
            ("source-find-next", &*next),
            ("source-find-close", "Close"),
        ] {
            let button = button(id, cx).expect(id);
            assert_eq!(button.label(), Some(says), "{id}");
        }
        for (id, says) in [
            (
                "source-find-replace",
                "Replace the next match  Ctrl+Shift+Enter",
            ),
            (
                "source-find-replace-all",
                "Replace every match  Ctrl+Alt+Enter",
            ),
        ] {
            let button = button(id, cx).expect(id);
            assert_eq!(button.description(), Some(says), "{id}");
        }
    }

    #[gpui::test]
    fn a_tooltip_shows_the_keys_a_shortcut_was_changed_to(cx: &mut TestAppContext) {
        let (_, find, cx) = source("one", false, cx);
        cx.simulate_keystrokes(REPLACE);
        cx.update(|_, cx| {
            let mut keys = Keys::default();
            keys.set(Id::ReplaceNext, vec![Combo::parse("ctrl-shift-r").unwrap()]);
            keys.set(Id::ReplaceAll, vec![]);
            crate::shortcuts::apply(keys, cx);
            find.update(cx, |_, cx| cx.notify());
        });
        let next = button("source-find-replace", cx).unwrap();
        assert_eq!(
            next.description(),
            Some("Replace the next match  Ctrl+Shift+R")
        );
        let all = button("source-find-replace-all", cx).unwrap();
        assert_eq!(all.description(), Some("Replace every match"));
    }

    #[gpui::test]
    fn it_finds_as_its_typed_and_steps_through_the_matches(cx: &mut TestAppContext) {
        let (editor, find, cx) = source("one two one One", false, cx);
        cx.simulate_keystrokes(FIND);
        cx.simulate_input("one");
        assert_eq!(count(&editor, cx), "1/3");
        cx.simulate_keystrokes("enter");
        assert_eq!(count(&editor, cx), "2/3");
        cx.simulate_keystrokes("shift-enter shift-enter");
        assert_eq!(count(&editor, cx), "3/3");
        click("source-find-next", cx);
        assert_eq!(count(&editor, cx), "1/3");
        click("source-find-previous", cx);
        assert_eq!(count(&editor, cx), "3/3");

        cx.simulate_keystrokes("escape");
        assert!(!find.read_with(cx, |f, _| f.open));
        assert!(!editor.read_with(cx, |e, _| e.search_session().is_active()));
        cx.simulate_input("x");
        assert_eq!(text(&editor, cx), "xone two one One", "the editor's keys");
    }

    #[gpui::test]
    fn find_next_works_from_the_text_and_opens_it_again(cx: &mut TestAppContext) {
        let (editor, find, cx) = source("one two one", false, cx);
        cx.simulate_keystrokes(FIND);
        cx.simulate_input("one");
        cx.update(|window, cx| editor.update(cx, |e, cx| e.focus(window, cx)));
        cx.simulate_keystrokes(NEXT);
        assert_eq!(count(&editor, cx), "2/2");
        cx.simulate_keystrokes(PREVIOUS);
        assert_eq!(count(&editor, cx), "1/2");
        cx.simulate_input("x");
        assert!(text(&editor, cx).contains('x'), "the text kept the keys");

        cx.simulate_keystrokes(FIND);
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes(NEXT);
        assert!(find.read_with(cx, |f, _| f.open));
        assert!(editor.read_with(cx, |e, _| e.search_session().is_active()));
    }

    #[gpui::test]
    fn its_toggles_narrow_what_it_finds(cx: &mut TestAppContext) {
        let (editor, _, cx) = source("one One ones", false, cx);
        cx.simulate_keystrokes(FIND);
        cx.simulate_input("one");
        assert_eq!(count(&editor, cx), "1/3");
        click("source-find-case", cx);
        assert_eq!(count(&editor, cx), "1/2");
        click("source-find-word", cx);
        assert_eq!(count(&editor, cx), "1/1");
        click("source-find-case", cx);
        assert_eq!(count(&editor, cx), "1/2");
    }

    #[gpui::test]
    fn it_finds_the_selected_text_and_keeps_its_own_without_any(cx: &mut TestAppContext) {
        let (editor, _, cx) = source("one two", false, cx);
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        cx.simulate_keystrokes(FIND);
        let query = |cx: &mut VisualTestContext| {
            editor.read_with(cx, |e, _| e.search_session().query.clone())
        };
        assert_eq!(query(cx), "one two");
        cx.simulate_keystrokes("escape right");
        cx.simulate_keystrokes(FIND);
        assert_eq!(query(cx), "one two");
        cx.simulate_input("two");
        assert_eq!(query(cx), "two", "typing replaces it");
    }

    #[gpui::test]
    fn it_replaces_the_next_match_or_every_one(cx: &mut TestAppContext) {
        let (editor, _, cx) = source("a b a b a", false, cx);
        cx.simulate_keystrokes(REPLACE);
        cx.simulate_input("a");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("c");
        cx.simulate_keystrokes("ctrl-shift-enter");
        assert_eq!(text(&editor, cx), "c b a b a");
        click("source-find-replace", cx);
        assert_eq!(text(&editor, cx), "c b c b a");
        cx.simulate_keystrokes("ctrl-alt-enter");
        assert_eq!(text(&editor, cx), "c b c b c");
    }

    #[gpui::test]
    fn the_replace_keys_work_from_the_text(cx: &mut TestAppContext) {
        let (editor, find, cx) = source("a b a b a", false, cx);
        cx.simulate_keystrokes(REPLACE);
        cx.simulate_input("a");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("c");
        let to_text = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| editor.update(cx, |e, cx| e.focus(window, cx)));
        };
        to_text(cx);
        cx.simulate_keystrokes("ctrl-shift-enter");
        assert_eq!(text(&editor, cx), "c b a b a");
        cx.simulate_keystrokes("ctrl-alt-enter");
        assert_eq!(text(&editor, cx), "c b c b c");
        cx.simulate_keystrokes("escape");
        to_text(cx);
        cx.simulate_keystrokes(FIND);
        assert!(!find.read_with(cx, |f, _| f.replacing));
        to_text(cx);
        cx.simulate_keystrokes(REPLACE);
        assert!(find.read_with(cx, |f, _| f.replacing));
    }

    #[gpui::test]
    fn a_file_to_view_only_has_no_replace(cx: &mut TestAppContext) {
        let (editor, _, cx) = source("a b a", true, cx);
        cx.simulate_keystrokes(REPLACE);
        cx.simulate_input("a");
        assert_eq!(count(&editor, cx), "1/2");
        assert!(button("source-find-replacing", cx).is_none());
        assert!(button("source-find-replace", cx).is_none());
        cx.simulate_keystrokes("ctrl-alt-enter");
        assert_eq!(text(&editor, cx), "a b a");
    }
}
