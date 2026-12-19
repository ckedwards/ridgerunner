//! Sticky lines, as VS Code has them: the first lines of the scopes the top
//! of the view is inside stay pinned over it as it scrolls, so it's plain
//! which function, block or element the lines in view are in. A diff pins
//! the line of the hunk it's in, which carries git's own context.

use crate::theme::Theme;
use gpui::{App, BoxShadow, HighlightStyle, SharedString, px};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::input::{FoldRange, Rope};
use std::ops::Range;

/// The most lines pinned at once.
pub const MOST: usize = 5;

/// The lines to pin over a view scrolled `scrolled` rows down, each with
/// where it's drawn, in rows from the top: the first line of each scope
/// still open below the lines pinned over it, outermost first, at most
/// `most`. A pinned line sits in its slot until its scope's last line comes
/// up under it, then rides up ahead of that line and slides away under the
/// line above, as VS Code's do. `scopes` are the editor's fold ranges;
/// `row_of` gives a line's row, past folds; `bracket` tells a line that's
/// only an opening bracket, a brace on a line of its own: a scope starting
/// there is pinned by the line above it, which says what it is.
pub fn lines(
    scopes: &[FoldRange],
    scrolled: f32,
    row_of: impl Fn(usize) -> usize,
    bracket: impl Fn(usize) -> bool,
    most: usize,
) -> Vec<(usize, f32)> {
    let start = |s: &FoldRange| match s.start_line {
        0 => 0,
        line if bracket(line) => line - 1,
        line => line,
    };
    let mut scopes: Vec<(usize, &FoldRange)> = scopes.iter().map(|s| (start(s), s)).collect();
    // Outer before inner where two start on one line.
    scopes.sort_by_key(|(start, s)| (*start, std::cmp::Reverse(s.end_line)));
    let y = |line: usize| row_of(line) as f32 - scrolled;
    let mut pinned: Vec<(usize, f32)> = Vec::new();
    for (start, scope) in scopes {
        if pinned.len() == most {
            break;
        }
        // Where the next pinned line goes, under those pinned so far.
        let slot = pinned.len() as f32;
        if y(start) >= slot {
            break;
        }
        if pinned.last().map(|p| p.0) == Some(start) {
            continue;
        }
        let at = slot.min(y(scope.end_line) - 1.);
        if at > slot - 1. {
            pinned.push((start, at));
        }
    }
    pinned
}

/// Whether a line is only an opening bracket, or brackets: `{` on a line
/// of its own.
pub fn is_bracket(line: impl IntoIterator<Item = char>) -> bool {
    let mut seen = false;
    for c in line.into_iter().filter(|c| !c.is_whitespace()) {
        if !"{[(".contains(c) {
            return false;
        }
        seen = true;
    }
    seen
}

/// In a diff's rows, scrolled `scrolled` rows down, the hunk line to pin
/// and where it's drawn: the last hunk whose line has gone up out of
/// sight, pushed up and away by the next hunk's line as it comes.
pub fn hunk(is_hunk: impl Iterator<Item = bool>, scrolled: f32) -> Option<(usize, f32)> {
    let (mut current, mut next) = (None, None);
    for row in (is_hunk.enumerate()).filter_map(|(row, hunk)| hunk.then_some(row)) {
        if (row as f32) < scrolled {
            current = Some(row);
        } else {
            next = Some(row);
            break;
        }
    }
    let at = next.map_or(0., |next| (next as f32 - scrolled - 1.).min(0.));
    current.filter(|_| at > -1.).map(|row| (row, at))
}

/// The shadow under the pinned lines, as VS Code draws it: no rule, only a
/// soft edge a few pixels deep, so the lines look to float over the text
/// scrolling under them.
pub fn shadow(t: &Theme) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::black().opacity(if t.dark { 0.6 } else { 0.18 }),
        offset: gpui::point(px(0.), px(3.)),
        blur_radius: px(3.),
        spread_radius: px(-2.),
        inset: false,
    }]
}

/// A line, highlighted as the editor would by `highlighter` on its own:
/// the line is parsed alone, which colors what a line shows of itself, its
/// keywords, names and strings.
pub fn highlight(
    highlighter: &mut SyntaxHighlighter,
    text: &str,
    cx: &App,
) -> (SharedString, Vec<(Range<usize>, HighlightStyle)>) {
    let text: SharedString = text.trim_end().replace('\t', "    ").into();
    highlighter.update(None, &Rope::from(text.as_ref()), None);
    let theme = gpui_kit::component::Theme::global(cx)
        .highlight_theme
        .clone();
    let styles = (highlighter.styles(&(0..text.len()), &*theme).into_iter())
        .filter(|(range, _)| !range.is_empty())
        .collect();
    (text, styles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(start: usize, end: usize) -> FoldRange {
        FoldRange::new(start, end)
    }

    fn pinned(scopes: &[FoldRange], scrolled: f32, most: usize) -> Vec<(usize, f32)> {
        lines(scopes, scrolled, |line| line, |_| false, most)
    }

    #[test]
    fn the_scopes_open_at_the_top_are_pinned_outermost_first() {
        // impl 0..40 { fn 10..20 { if 12..15 } fn 22..38 }
        let scopes = [scope(0, 40), scope(10, 20), scope(12, 15), scope(22, 38)];
        let at = |scrolled| -> Vec<usize> {
            pinned(&scopes, scrolled, MOST)
                .into_iter()
                .map(|p| p.0)
                .collect()
        };
        assert_eq!(at(0.), Vec::<usize>::new());
        assert_eq!(at(5.), vec![0]);
        // At 11 the impl's line covers 11 and the fn's covers 12, so the
        // line under them is 13, inside the if.
        assert_eq!(at(11.), vec![0, 10, 12]);
        assert_eq!(at(12.), vec![0, 10, 12]);
        // The if's last line has reached its slot: it's gone.
        assert_eq!(at(13.), vec![0, 10]);
        assert_eq!(at(25.), vec![0, 22]);
        assert_eq!(pinned(&scopes, 12., 2), vec![(0, 0.), (10, 1.)]);
    }

    #[test]
    fn a_pinned_line_rides_up_ahead_of_its_scopes_last_line() {
        let scopes = [scope(0, 40), scope(10, 20)];
        // The fn's last line, 20, is two rows under its slot, then one and
        // a half, then at the slot below it.
        assert_eq!(pinned(&scopes, 17., MOST), vec![(0, 0.), (10, 1.)]);
        assert_eq!(pinned(&scopes, 18.5, MOST), vec![(0, 0.), (10, 0.5)]);
        assert_eq!(pinned(&scopes, 19., MOST), vec![(0, 0.)]);
    }

    #[test]
    fn folded_lines_count_as_the_rows_they_take() {
        // Lines 3..9 folded into line 3's row.
        let row_of = |line: usize| if line > 9 { line - 6 } else { line.min(3) };
        assert_eq!(
            lines(&[scope(2, 30)], 4., row_of, |_| false, MOST),
            vec![(2, 0.)]
        );
    }

    #[test]
    fn a_brace_on_its_own_line_is_pinned_by_the_line_above() {
        // fn send()      line 53
        // {              line 54, its scope 54..83
        //     while {    line 57
        let scopes = [scope(54, 83), scope(57, 82)];
        let bracket = |line| line == 54;
        let at = |scrolled| lines(&scopes, scrolled, |line| line, bracket, MOST);
        assert_eq!(at(60.), vec![(53, 0.), (57, 1.)]);
        // Where the line above starts a scope too, it's pinned once.
        let scopes = [scope(53, 83), scope(54, 83), scope(57, 82)];
        assert_eq!(
            lines(&scopes, 60., |line| line, bracket, MOST),
            vec![(53, 0.), (57, 1.)]
        );
        let is = |line: &str| is_bracket(line.chars());
        assert!(is("    {\n") && is("({") && !is("if {") && !is(""));
    }

    #[test]
    fn scopes_on_one_line_pin_it_once() {
        let scopes = [scope(3, 30), scope(3, 20)];
        assert_eq!(pinned(&scopes, 8., MOST), vec![(3, 0.)]);
    }

    #[test]
    fn a_diff_pins_the_hunk_it_is_in_until_the_next_pushes_it_out() {
        let rows = [true, false, false, true, false, false];
        let hunk_at = |scrolled| hunk(rows.iter().copied(), scrolled);
        assert_eq!(hunk_at(0.), None);
        assert_eq!(hunk_at(1.), Some((0, 0.)));
        assert_eq!(hunk_at(2.5), Some((0, -0.5)));
        assert_eq!(hunk_at(3.), None);
        assert_eq!(hunk_at(5.), Some((3, 0.)));
    }
}
