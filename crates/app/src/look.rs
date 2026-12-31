//! The identity's small parts in the window: the mark in the title bar, the
//! ridges where there is nothing to show. The blaze cursor of the app's own
//! fields is gpui-component's caret, colored in `theme.rs`. See `identity/`.

use crate::theme::Theme;
use crate::workspace::AgentKind;
use gpui::{
    AssetSource, Div, IntoElement, PathBuilder, SharedString, Styled, canvas, div, point,
    prelude::*, px, svg,
};
use std::borrow::Cow;

/// The app's own files, the icons it draws that gpui-kit leaves out (see
/// `assets/icons/`), then gpui-kit's icons, which its components draw.
pub struct Assets;

const MARK: &str = "ridgerunner/mark.svg";

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match path {
            MARK => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../identity/logos/mark.svg"
            )))),
            "icons/monitor-smartphone.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/monitor-smartphone.svg"
            )))),
            "icons/bird.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/bird.svg"
            )))),
            "icons/list.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/list.svg"
            )))),
            "icons/binoculars.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/binoculars.svg"
            )))),
            "icons/lock.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/lock.svg"
            )))),
            "icons/lock-open.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/lock-open.svg"
            )))),
            "icons/code-xml.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/code-xml.svg"
            )))),
            "icons/square-check.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/square-check.svg"
            )))),
            "icons/arrow-left-to-line.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/arrow-left-to-line.svg"
            )))),
            "icons/arrow-right-to-line.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/arrow-right-to-line.svg"
            )))),
            "icons/pencil.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/pencil.svg"
            )))),
            "icons/pin.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/pin.svg"
            )))),
            "icons/app-window.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/app-window.svg"
            )))),
            "icons/volume-2.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/volume-2.svg"
            )))),
            "icons/list-todo.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/list-todo.svg"
            )))),
            "icons/wrench.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/wrench.svg"
            )))),
            "icons/lightbulb.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/lightbulb.svg"
            )))),
            "icons/file.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/file.svg"
            )))),
            "icons/file-plus.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/file-plus.svg"
            )))),
            "icons/save.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/save.svg"
            )))),
            "icons/copy-slash.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/copy-slash.svg"
            )))),
            "icons/folder-open.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/folder-open.svg"
            )))),
            "icons/corner-up-right.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/corner-up-right.svg"
            )))),
            "icons/volume-x.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/volume-x.svg"
            )))),
            "icons/panel-top.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/panel-top.svg"
            )))),
            "icons/file-diff.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/file-diff.svg"
            )))),
            "icons/git-pull-request.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/git-pull-request.svg"
            )))),
            "icons/files.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/files.svg"
            )))),
            "icons/claude.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/claude.svg"
            )))),
            "icons/github-copilot.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/github-copilot.svg"
            )))),
            _ => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

/// The two R's, in one color.
pub fn mark(t: &Theme) -> impl IntoElement {
    svg()
        .path(MARK)
        .size(px(16.))
        .flex_none()
        .text_color(t.bright)
}

/// An agent's mark: Claude's in its orange, Copilot's in the theme's text,
/// as its own is black or white, and Waxwing's bird in the theme's accent,
/// as Ridgerunner's own.
pub fn agent_icon(kind: AgentKind, size: f32, t: &Theme) -> gpui::Svg {
    let (path, color) = match kind {
        AgentKind::Claude => ("icons/claude.svg", gpui::rgb(0xD97757).into()),
        AgentKind::Copilot => ("icons/github-copilot.svg", t.bright),
        AgentKind::Waxwing => ("icons/bird.svg", t.accent),
    };
    svg()
        .path(path)
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// Layered ridges in the theme's accent, filling their box from the bottom,
/// for a view with nothing in it. `seed` varies the crests.
pub fn ridges(t: &Theme, seed: f32) -> impl IntoElement {
    let colors = t.ridges;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
            if w < 1. || h < 1. {
                return;
            }
            // As wide as the identity's scenes are, at the least, so the
            // crests roll in a tall box too; the rest above is sky.
            let band = h.min(w / 4.);
            let sky = h - band;
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(sky + y));
            for (i, color) in colors.iter().enumerate() {
                let line = crest(i, seed, w, band);
                let mut path = PathBuilder::fill();
                path.move_to(at(line[0].0, line[0].1));
                for (to, a, b) in smooth(&line) {
                    path.cubic_bezier_to(at(to.0, to.1), at(a.0, a.1), at(b.0, b.1));
                }
                path.line_to(at(w + 40., band + 20.));
                path.line_to(at(-40., band + 20.));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, *color);
                }
            }
        },
    )
    .size_full()
}

/// Ridge `i`'s crest across a box `w` by `h`: lower and rougher as it comes
/// nearer, as the identity's page draws it.
fn crest(i: usize, seed: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    use std::f32::consts::TAU;
    let i_ = i as f32;
    let base = h * (0.2 + 0.135 * i_);
    let tilt = if i % 2 == 1 { 1. } else { -1. } * h * 0.11;
    let amp = h * (0.05 + 0.012 * i_);
    let step = w / 26.;
    let mut points = Vec::new();
    let mut x = -40.;
    while x <= w + 40. {
        let u = x / w;
        let wave = 0.6 * (TAU * u * (1.6 + 0.5 * i_) + seed + i_ * 1.9).sin()
            + 0.4 * (TAU * u * (3.1 + 0.7 * i_) + seed * 2. + i_ * 0.7).sin();
        points.push((x, base + tilt * (u - 0.5) + amp * wave));
        x += step;
    }
    points
}

type Xy = (f32, f32);

/// A smooth line through the points, Catmull-Rom as cubic Béziers: each
/// segment's end and its two control points.
fn smooth(pts: &[Xy]) -> Vec<(Xy, Xy, Xy)> {
    let at = |i: isize| pts[i.clamp(0, pts.len() as isize - 1) as usize];
    (0..pts.len() as isize - 1)
        .map(|i| {
            let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            (
                p2,
                (p1.0 + (p2.0 - p0.0) / 6., p1.1 + (p2.1 - p0.1) / 6.),
                (p2.0 - (p3.0 - p1.0) / 6., p2.1 - (p3.1 - p1.1) / 6.),
            )
        })
        .collect()
}

/// A view with nothing in it: its words over the ridges.
pub fn empty(t: &Theme, seed: f32, words: impl IntoElement) -> Div {
    div()
        .relative()
        .flex_1()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(gpui::relative(0.42))
                .child(ridges(t, seed)),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .bottom(gpui::relative(0.3))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(words),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_line_passes_through_its_points() {
        let pts = [(0., 0.), (10., 5.), (20., 0.), (30., 5.)];
        let segments = smooth(&pts);
        assert_eq!(segments.len(), 3);
        for (k, (to, _, _)) in segments.iter().enumerate() {
            assert_eq!(*to, pts[k + 1]);
        }
        // The first control point leans along the line from the first point
        // to the second, as the identity's does.
        assert_eq!(segments[0].1, (0. + 10. / 6., 0. + 5. / 6.));
    }

    #[test]
    fn crests_cross_the_whole_box_and_come_nearer() {
        let (w, h) = (600., 120.);
        let far = crest(0, 0.7, w, h);
        let near = crest(5, 0.7, w, h);
        assert!(far.first().unwrap().0 <= -40. && far.last().unwrap().0 >= w);
        let mean = |c: &[Xy]| c.iter().map(|p| p.1).sum::<f32>() / c.len() as f32;
        assert!(mean(&near) > mean(&far), "nearer ridges sit lower");
    }
}
