//! The app's text fields: gpui-component's single-line input, which brings
//! selection, the clipboard, undo and input methods, in a box drawn as the
//! identity draws a field, its cursor blaze orange.

use crate::theme::Theme;
use gpui::{App, Context, Div, Entity, Focusable, Subscription, Window, div, prelude::*, px};
use gpui_kit::component::input::{Input, InputEvent, InputState};

/// A field's input, made where there's a window: `value` to start with,
/// the cursor after it, and `placeholder` while empty.
pub fn state(
    value: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let (value, placeholder) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        state.set_value(value, window, cx);
        state
    })
}

/// Puts the keys in the field.
pub fn focus(state: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    state.update(cx, |s, cx| s.focus(window, cx));
}

/// The field's text.
pub fn value(state: &Entity<InputState>, cx: &App) -> String {
    state.read(cx).value().to_string()
}

/// The field in the app's box: `height` tall, edged in the accent.
pub fn view(state: &Entity<InputState>, height: f32, t: &Theme) -> Div {
    frame(height, t).child(
        Input::new(state)
            .appearance(false)
            .px_0()
            .flex_1()
            .min_w_0(),
    )
}

fn frame(height: f32, t: &Theme) -> Div {
    let small = height < 28.;
    div()
        .flex()
        .items_center()
        .min_w_0()
        .h(px(height))
        .px(px(if small { 6. } else { 10. }))
        .bg(t.bg)
        .border_1()
        .border_color(t.accent)
        .rounded(px(if small { 4. } else { 6. }))
        .text_color(t.bright)
}

/// A dialog's field, which can be made, and given text, where there's no
/// window, as in a callback: its input is made, and the text put in it, at
/// the next frame. `text` follows what's typed.
pub struct Field {
    pub text: String,
    placeholder: &'static str,
    allowed: Option<fn(&str) -> bool>,
    input: Option<(Entity<InputState>, Subscription)>,
    /// Text set since the input last had it.
    pushed: bool,
}

impl Field {
    pub fn new(text: impl Into<String>, placeholder: &'static str) -> Self {
        Self {
            text: text.into(),
            placeholder,
            allowed: None,
            input: None,
            pushed: false,
        }
    }

    /// Takes only what `allowed` passes: an edit that would leave other
    /// text is refused.
    pub fn allowing(mut self, allowed: fn(&str) -> bool) -> Self {
        self.allowed = Some(allowed);
        self
    }

    /// Replaces the text, the cursor going to its end.
    pub fn set(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.pushed = true;
    }

    /// Makes the input if it isn't made, puts in it text set since, and
    /// keeps the keys in it. `changed` hears of each edit typed, once
    /// `text` has it.
    pub fn show<V: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<V>,
        changed: fn(&mut V, &mut Context<V>),
    ) {
        let input = match &self.input {
            Some((input, _)) => input.clone(),
            None => {
                let (placeholder, allowed) = (self.placeholder, self.allowed);
                let input = cx.new(|cx| {
                    let state = InputState::new(window, cx).placeholder(placeholder);
                    match allowed {
                        Some(allowed) => state.validate(move |text, _| allowed(text)),
                        None => state,
                    }
                });
                let heard = cx.subscribe(&input, move |view, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        changed(view, cx);
                    }
                });
                self.input = Some((input.clone(), heard));
                // Its text goes in as text set does, the cursor after it.
                self.pushed = !self.text.is_empty();
                input
            }
        };
        if std::mem::take(&mut self.pushed) {
            let text = self.text.clone();
            input.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        if !input.read(cx).focus_handle(cx).is_focused(window) {
            input.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// Takes in what's been typed.
    pub fn pull(&mut self, cx: &App) {
        if let Some((input, _)) = &self.input {
            self.text = input.read(cx).value().to_string();
        }
    }

    /// The field in the app's box, `height` tall; empty until shown.
    pub fn view(&self, height: f32, t: &Theme) -> Div {
        match &self.input {
            Some((input, _)) => view(input, height, t),
            None => frame(height, t),
        }
    }
}
