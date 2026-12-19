//! Sticky lines, as VS Code has them: the first lines of the scopes the top
//! of the view is inside stay pinned over it as it scrolls, so it's plain
//! which function, block or element the lines in view are in. A diff pins
//! the line of the hunk it's in, which carries git's own context.

use gpui::{App, HighlightStyle, SharedString};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::input::{FoldRange, Rope};
use std::ops::Range;

/// The most lines pinned at once.
pub const MOST: usize = 5;

/// The lines to pin over a view whose top line is `top`: the first line of
/// each scope still open below the pinned lines, outermost first, at most
/// `most`. `scopes` are the editor's fold ranges.
pub fn lines(scopes: &[FoldRange], top: usize, most: usize) -> Vec<usize> {
    let mut scopes: Vec<&FoldRange> = scopes.iter().collect();
    // Outer before inner where two start on one line.
    scopes.sort_by_key(|s| (s.start_line, std::cmp::Reverse(s.end_line)));
    let mut pinned: Vec<usize> = Vec::new();
    for scope in scopes {
        if pinned.len() == most {
            break;
        }
        // The line just under those pinned so far, which they cover.
        let under = top + pinned.len();
        if scope.start_line >= under {
            break;
        }
        if scope.end_line > under && pinned.last() != Some(&scope.start_line) {
            pinned.push(scope.start_line);
        }
    }
    pinned
}

/// In a diff's rows, the hunk line to pin over a view whose top row is
/// `top`: the last hunk started above it, while that hunk's own line is out
/// of sight.
pub fn hunk(is_hunk: impl Iterator<Item = bool>, top: usize) -> Option<usize> {
    let mut last = None;
    for (row, hunk) in is_hunk.enumerate().take(top + 1) {
        if hunk {
            last = Some(row);
        }
    }
    last.filter(|&row| row < top)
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

    #[test]
    fn the_scopes_open_at_the_top_are_pinned_outermost_first() {
        // impl 0..40 { fn 10..20 { if 12..15 } fn 22..38 }
        let scopes = [scope(0, 40), scope(10, 20), scope(12, 15), scope(22, 38)];
        assert_eq!(lines(&scopes, 0, MOST), Vec::<usize>::new());
        assert_eq!(lines(&scopes, 5, MOST), vec![0]);
        // At 11 the impl's line covers 11 and the fn's covers 12, so the
        // line under them is 13, inside the if.
        assert_eq!(lines(&scopes, 11, MOST), vec![0, 10, 12]);
        assert_eq!(lines(&scopes, 12, MOST), vec![0, 10, 12]);
        // The if's closing line under the pinned lines: it's let go.
        assert_eq!(lines(&scopes, 13, MOST), vec![0, 10]);
        assert_eq!(lines(&scopes, 25, MOST), vec![0, 22]);
        assert_eq!(lines(&scopes, 12, 2), vec![0, 10]);
    }

    #[test]
    fn scopes_on_one_line_pin_it_once() {
        let scopes = [scope(3, 30), scope(3, 20)];
        assert_eq!(lines(&scopes, 8, MOST), vec![3]);
    }

    #[test]
    fn a_diff_pins_the_hunk_it_is_in_once_its_line_is_gone() {
        let rows = [true, false, false, true, false, false];
        let hunk_at = |top| hunk(rows.iter().copied(), top);
        assert_eq!(hunk_at(0), None);
        assert_eq!(hunk_at(2), Some(0));
        assert_eq!(hunk_at(3), None);
        assert_eq!(hunk_at(5), Some(3));
    }
}
