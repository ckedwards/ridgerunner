//! Edges dragged to resize panes: the agent sidebar, the files tab's tree
//! beside the shown file, and its open files under the tree. The sizes are
//! the window's, the same in every run, and kept in the state file.

use crate::theme::Theme;
use gpui::{App, Div, Global, Stateful, div, prelude::*, px};
use serde::{Deserialize, Serialize};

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

/// A strip to drag along an edge, `sideways` for one between panes side by
/// side: placed by the caller, over what's under it.
pub fn handle<T: Clone + 'static>(
    id: &'static str,
    edge: T,
    sideways: bool,
    t: &Theme,
) -> Stateful<Div> {
    let hover = t.accent.opacity(0.5);
    div()
        .id(id)
        .absolute()
        .occlude()
        .when(sideways, |d| {
            d.top_0().bottom_0().w(px(6.)).cursor_col_resize()
        })
        .when(!sideways, |d| {
            d.left_0().right_0().h(px(6.)).cursor_row_resize()
        })
        .hover(move |s| s.bg(hover))
        // A click alone neither folds nor focuses what's under it.
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_drag(edge, |_, _, _, cx| cx.new(|_| gpui::EmptyView))
}

/// `size` kept between `min` and `max`, and `min` when there's no room.
pub fn clamp(size: f32, min: f32, max: f32) -> f32 {
    size.min(max).max(min)
}

#[cfg(test)]
mod tests {
    use super::*;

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
