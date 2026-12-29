//! Edges dragged to resize panes: the agent sidebar, the files tab's tree
//! beside the shown file, its open files under the tree, and the Commands
//! tab's list over its output. The sizes are
//! the window's, the same in every run, and kept in the state file.

use crate::theme::Theme;
use gpui::{
    App, DispatchPhase, Div, Global, Hitbox, HitboxBehavior, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Stateful, Window, WindowId, canvas, div, prelude::*, px,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, hash_map::Entry};

/// Each pane's size in pixels once dragged; until then, its own default.
#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Debug)]
pub struct Sizes {
    /// The agent sidebar's width.
    #[serde(default)]
    pub agent: Option<f32>,
    /// The files tab's tree's width.
    #[serde(default)]
    pub tree: Option<f32>,
    /// The height of the files tab's list of open files.
    #[serde(default)]
    pub open: Option<f32>,
    /// The height of the Commands tab's list, over the output.
    #[serde(default)]
    pub commands: Option<f32>,
}

impl Global for Sizes {}

impl Sizes {
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Sizes>().copied().unwrap_or_default()
    }

    pub fn set(cx: &mut App, change: impl FnOnce(&mut Sizes)) {
        cx.update_default_global(|s: &mut Sizes, _| change(s));
    }
}

/// What's dragged for each edge.
#[derive(Clone, Copy)]
pub struct AgentEdge;
#[derive(Clone, Copy)]
pub struct TreeEdge;
#[derive(Clone, Copy)]
pub struct OpenEdge;
#[derive(Clone, Copy)]
pub struct CommandsEdge;

/// Where a button held down in a window went down, for one handle: on the
/// handle, or anywhere else in the window.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Press {
    Here,
    Elsewhere,
}

/// Each handle's press, while its button is held.
#[derive(Default)]
struct Presses(HashMap<(WindowId, &'static str), Press>);

impl Global for Presses {}

fn press(id: &'static str, window: &Window, cx: &App) -> Option<Press> {
    let key = (window.window_handle().window_id(), id);
    cx.try_global::<Presses>()?.0.get(&key).copied()
}

/// A strip to drag along an edge, `sideways` for one between panes side by
/// side: placed by the caller, over what's under it.
///
/// A drag that starts anywhere else, such as a page's scrollbar or a
/// selection in a terminal, may pass over it: while its button is held the
/// strip neither lights up nor asks for its resize cursor. While a press
/// that started on the strip is held, it stays lit.
pub fn handle<T: Clone + 'static>(
    id: &'static str,
    edge: T,
    sideways: bool,
    t: &Theme,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let hover = t.accent.opacity(0.5);
    let press = press(id, window, cx);
    div()
        .id(id)
        .absolute()
        .occlude()
        .when(sideways, |d| d.top_0().bottom_0().w(px(6.)))
        .when(!sideways, |d| d.left_0().right_0().h(px(6.)))
        .when(press != Some(Press::Elsewhere), |d| {
            // The cursor is also the one a drag of the strip shows.
            let d = match sideways {
                true => d.cursor_col_resize(),
                false => d.cursor_row_resize(),
            };
            d.hover(move |s| s.bg(hover))
        })
        .when(press == Some(Press::Here), |d| d.bg(hover))
        // A click alone neither folds nor focuses what's under it.
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_drag(edge, |_, _, _, cx| cx.new(|_| gpui::EmptyView))
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| watch_presses(id, hitbox, window),
            )
            .size_full(),
        )
}

/// The window's listeners that keep a handle's press: they hear every
/// button, wherever it's pressed, first, in the capture phase, so nothing
/// that takes the press for itself keeps it from the handle. The view that
/// drew the handle draws it again when its press changes. A press whose
/// release the window never got (let go outside it) ends with the next
/// move with no button held, as a page's or a terminal's drag does.
fn watch_presses(id: &'static str, hitbox: Hitbox, window: &mut Window) {
    let key = (window.window_handle().window_id(), id);
    let view = window.current_view();
    window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let presses = &mut cx.default_global::<Presses>().0;
        if let Entry::Vacant(entry) = presses.entry(key) {
            entry.insert(match hitbox.is_hovered(window) {
                true => Press::Here,
                false => Press::Elsewhere,
            });
            cx.notify(view);
        }
    });
    let release = move |cx: &mut App| {
        let released = cx
            .try_global::<Presses>()
            .is_some_and(|p| p.0.contains_key(&key));
        if released {
            cx.global_mut::<Presses>().0.remove(&key);
            cx.notify(view);
        }
    };
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            release(cx);
        }
    });
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture && ev.pressed_button.is_none() {
            release(cx);
        }
    });
}

/// `size` kept between `min` and `max`, and `min` when there's no room.
pub fn clamp(size: f32, min: f32, max: f32) -> f32 {
    size.min(max).max(min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Pair;
    use gpui::{
        Context, DragMoveEvent, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
        VisualTestContext, point,
    };

    /// A page beside a pane, with the agent's edge over the pane's left
    /// side: the page is 500 wide, the edge from 500 to 506, and a terminal
    /// fills the pane under it. Both take their presses for themselves, as
    /// a page and a terminal do.
    struct Panes {
        theme: Theme,
        dragged: bool,
    }

    impl Render for Panes {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let take = |_: &MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
            div()
                .id("body")
                .size_full()
                .flex()
                .on_drag_move(
                    cx.listener(|this, _: &DragMoveEvent<AgentEdge>, _, _| this.dragged = true),
                )
                .child(
                    div()
                        .id("page")
                        .w(px(500.))
                        .h_full()
                        .on_any_mouse_down(take),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .relative()
                        .child(
                            div()
                                .id("terminal")
                                .size_full()
                                .cursor_text()
                                .on_any_mouse_down(take),
                        )
                        .child(
                            handle("agent-edge", AgentEdge, true, &self.theme, window, cx).left_0(),
                        ),
                )
        }
    }

    fn panes(cx: &mut TestAppContext) -> (Entity<Panes>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|_, _| Panes {
            theme: Theme::new(Pair::Warm, true),
            dragged: false,
        });
        cx.simulate_resize(gpui::size(px(800.), px(600.)));
        cx.run_until_parked();
        (view, cx)
    }

    const PAGE_SCROLLBAR: Point<Pixels> = point(px(495.), px(300.));
    const PAGE_TEXT: Point<Pixels> = point(px(200.), px(300.));
    const TERMINAL: Point<Pixels> = point(px(600.), px(300.));
    const EDGE: Point<Pixels> = point(px(503.), px(300.));

    fn press_at(cx: &mut VisualTestContext) -> Option<Press> {
        cx.update(|window, cx| press("agent-edge", window, cx))
    }

    /// Pressed with `button` at `from`, then held while the pointer passes
    /// over the edge in steps, and on past it.
    fn drag_over_edge(cx: &mut VisualTestContext, from: Point<Pixels>, button: MouseButton) {
        cx.simulate_mouse_move(from, None, Modifiers::none());
        cx.simulate_mouse_down(from, button, Modifiers::none());
        let x0 = f32::from(from.x);
        let x1 = f32::from(EDGE.x);
        for i in 1..=4 {
            let x = x0 + (x1 - x0) * i as f32 / 4.;
            cx.simulate_mouse_move(point(px(x), from.y), button, Modifiers::none());
        }
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_drag_from_anywhere_else_leaves_the_edge_quiet_until_its_release(cx: &mut TestAppContext) {
        let cases = [
            ("the page's scrollbar", PAGE_SCROLLBAR, MouseButton::Left),
            ("a selection in the page", PAGE_TEXT, MouseButton::Left),
            ("a selection in the terminal", TERMINAL, MouseButton::Left),
            (
                "the terminal's middle button",
                TERMINAL,
                MouseButton::Middle,
            ),
            ("the page's right button", PAGE_TEXT, MouseButton::Right),
        ];
        let (_, cx) = panes(cx);
        for (what, from, button) in cases {
            drag_over_edge(cx, from, button);
            assert_eq!(press_at(cx), Some(Press::Elsewhere), "{what}");
            cx.simulate_mouse_up(EDGE, button, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(press_at(cx), None, "{what}, let go");
        }
    }

    #[gpui::test]
    fn a_drag_let_go_outside_the_window_ends_at_the_next_move(cx: &mut TestAppContext) {
        let (_, cx) = panes(cx);
        drag_over_edge(cx, PAGE_SCROLLBAR, MouseButton::Left);
        assert_eq!(press_at(cx), Some(Press::Elsewhere));
        cx.simulate_mouse_move(EDGE, None, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(press_at(cx), None);
    }

    #[gpui::test]
    fn a_drag_from_the_edge_still_resizes_and_keeps_it_lit(cx: &mut TestAppContext) {
        let (view, cx) = panes(cx);
        cx.simulate_mouse_move(EDGE, None, Modifiers::none());
        cx.simulate_mouse_down(EDGE, MouseButton::Left, Modifiers::none());
        for x in [520., 560., 600.] {
            cx.simulate_mouse_move(point(px(x), EDGE.y), MouseButton::Left, Modifiers::none());
        }
        cx.run_until_parked();
        assert_eq!(press_at(cx), Some(Press::Here));
        assert!(view.read_with(cx, |v, _| v.dragged));
        cx.simulate_mouse_up(
            point(px(600.), EDGE.y),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.run_until_parked();
        assert_eq!(press_at(cx), None);
    }

    #[test]
    fn a_size_stays_in_its_bounds_and_the_least_wins_without_room() {
        assert_eq!(clamp(50., 100., 400.), 100.);
        assert_eq!(clamp(500., 100., 400.), 400.);
        assert_eq!(clamp(250., 100., 400.), 250.);
        assert_eq!(clamp(250., 300., 200.), 300.);
    }

    #[test]
    fn sizes_not_dragged_are_left_out_and_read_back_as_none() {
        let s: Sizes = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Sizes::default());
        let s: Sizes = serde_json::from_str(r#"{"agent":420.0}"#).unwrap();
        assert_eq!(s.agent, Some(420.));
    }
}
