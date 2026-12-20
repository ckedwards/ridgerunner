//! Finding what a terminal's text points at: a web address, or a path such
//! as `src/main.rs:12:5`, under the pointer. Whether a path names a file is
//! for whoever opens it to say; this only reads the text.

use std::ops::Range;

/// What a stretch of a terminal's text points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// An address with its scheme: `https://…`, or `file://…` from a
    /// program's own hyperlink (OSC 8).
    Url(String),
    /// A path as printed, absolute, relative or from `~`, and the line and
    /// column after it, if any.
    Path {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
}

/// What's at `at` in `line`, one char a cell, and the chars it spans.
pub fn find_at(line: &[char], at: usize) -> Option<(Range<usize>, Found)> {
    if at >= line.len() {
        return None;
    }
    if let Some(found) = url_at(line, at) {
        return Some(found);
    }
    path_at(line, at)
}

const SCHEMES: [&str; 3] = ["https://", "http://", "file://"];

/// The web address around `at`, from its scheme to the first space or
/// quote, less the punctuation that ends a sentence and a bracket it
/// didn't open.
fn url_at(line: &[char], at: usize) -> Option<(Range<usize>, Found)> {
    let text: String = line.iter().collect();
    // Char indices, as `text` may hold chars of more than a byte.
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    for scheme in SCHEMES {
        let mut from = 0;
        while let Some(found) = text[from..].find(scheme) {
            let byte = from + found;
            from = byte + scheme.len();
            let start = starts.partition_point(|&b| b < byte);
            let mut end = start + scheme.chars().count();
            while end < line.len() && !ends_url(line[end]) {
                end += 1;
            }
            end = trim_end(line, start, end);
            if end - start <= scheme.len() {
                continue;
            }
            if (start..end).contains(&at) {
                let url: String = line[start..end].iter().collect();
                return Some((start..end, Found::Url(url)));
            }
        }
    }
    None
}

fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>') || is_drawing(c)
}

/// Box drawing, blocks and the like, which a program draws round text: not
/// part of a path or an address.
fn is_drawing(c: char) -> bool {
    matches!(c as u32, 0x2300..=0x23FF | 0x2500..=0x25FF | 0x2700..=0x27BF)
}

/// Backs `end` off trailing punctuation, and off a closing bracket with no
/// opening one in `start..end`.
fn trim_end(line: &[char], start: usize, mut end: usize) -> usize {
    loop {
        let Some(&last) = line[start..end].last() else {
            return end;
        };
        let unopened = |open: char, close: char| {
            last == close && {
                let span = &line[start..end];
                span.iter().filter(|&&c| c == open).count()
                    < span.iter().filter(|&&c| c == close).count()
            }
        };
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
            || unopened('(', ')')
            || unopened('[', ']')
        {
            end -= 1;
        } else {
            return end;
        }
    }
}

fn ends_path(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | ',' | ';'
        )
        || is_drawing(c)
}

/// The path around `at`: the word it's in, between spaces, quotes and
/// brackets, less a trailing `:line:column` and an `@` before it, as
/// Claude Code names files. A word counts as a path when it has a `/` in
/// it or ends in an extension.
fn path_at(line: &[char], at: usize) -> Option<(Range<usize>, Found)> {
    if ends_path(line[at]) {
        return None;
    }
    let mut start = at;
    while start > 0 && !ends_path(line[start - 1]) {
        start -= 1;
    }
    let mut end = at + 1;
    while end < line.len() && !ends_path(line[end]) {
        end += 1;
    }
    end = trim_end(line, start, end);
    if line.get(start) == Some(&'@') {
        start += 1;
    }
    if start >= end || !(start..end).contains(&at) {
        return None;
    }
    let word: String = line[start..end].iter().collect();
    let (path, line_no, column) = split_position(&word);
    if !looks_like_path(path) {
        return None;
    }
    Some((
        start..end,
        Found::Path {
            path: path.to_string(),
            line: line_no,
            column,
        },
    ))
}

/// `file:12:5` into the file, line and column.
fn split_position(word: &str) -> (&str, Option<u32>, Option<u32>) {
    fn number(s: &str) -> Option<&str> {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then_some(s)
    }
    let mut parts = word.rsplitn(3, ':');
    let last = parts.next().unwrap_or_default();
    let middle = parts.next();
    let first = parts.next();
    match (first, middle.and_then(number), number(last)) {
        (Some(path), Some(line), Some(column)) => (path, line.parse().ok(), column.parse().ok()),
        (_, _, Some(line)) if middle.is_some() => {
            let path = &word[..word.len() - last.len() - 1];
            (path, line.parse().ok(), None)
        }
        _ => (word, None, None),
    }
}

fn looks_like_path(path: &str) -> bool {
    if path.is_empty() || path.contains("://") || !path.chars().any(char::is_alphanumeric) {
        return false;
    }
    if path.contains('/') {
        return true;
    }
    // A bare name: `README.md`, `Cargo.toml`, not `e.g` nor `1.5`.
    match path.rsplit_once('.') {
        Some((name, ext)) => {
            !name.is_empty()
                && (1..=10).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
}

/// `path` in at most `max` chars, its middle folders given up for `…`: as
/// much of its start and of its end as fit, its file's name always.
pub fn elide(path: &str, max: usize) -> String {
    if path.chars().count() <= max {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('/').collect();
    let fits = |s: &String| s.chars().count() <= max;
    for head in (0..=2.min(parts.len().saturating_sub(2))).rev() {
        for tail in (1..parts.len() - head).rev() {
            let end = parts[parts.len() - tail..].join("/");
            let shown = match head {
                0 => format!("…/{end}"),
                _ => format!("{}/…/{end}", parts[..head].join("/")),
            };
            if fits(&shown) {
                return shown;
            }
        }
    }
    let chars: Vec<char> = path.chars().collect();
    let keep = max.saturating_sub(1);
    format!(
        "…{}",
        chars[chars.len() - keep..].iter().collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's under the first char of `under` in `line`.
    fn at(line: &str, under: &str) -> Option<(String, Found)> {
        let chars: Vec<char> = line.chars().collect();
        let byte = line.find(under).expect("in the line");
        let i = line[..byte].chars().count();
        find_at(&chars, i).map(|(r, f)| (chars[r].iter().collect(), f))
    }

    fn path(p: &str, line: Option<u32>, column: Option<u32>) -> Found {
        Found::Path {
            path: p.into(),
            line,
            column,
        }
    }

    #[test]
    fn a_path_with_its_line_and_column() {
        let (text, found) = at("error at crates/app/src/main.rs:12:5: oops", "app").unwrap();
        assert_eq!(text, "crates/app/src/main.rs:12:5");
        assert_eq!(found, path("crates/app/src/main.rs", Some(12), Some(5)));
    }

    #[test]
    fn a_path_with_a_line() {
        let (_, found) = at("see `src/lib.rs:40`.", "lib").unwrap();
        assert_eq!(found, path("src/lib.rs", Some(40), None));
    }

    #[test]
    fn a_path_in_brackets_as_claude_code_prints_its_tools() {
        let (text, found) = at("⏺ Update(crates/term/src/view.rs)", "view").unwrap();
        assert_eq!(text, "crates/term/src/view.rs");
        assert_eq!(found, path("crates/term/src/view.rs", None, None));
    }

    #[test]
    fn a_mention_loses_its_at() {
        let (_, found) = at("read @docs/design.md please", "docs").unwrap();
        assert_eq!(found, path("docs/design.md", None, None));
    }

    #[test]
    fn absolute_and_home_paths() {
        let (_, found) = at("saved /tmp/shot.png.", "tmp").unwrap();
        assert_eq!(found, path("/tmp/shot.png", None, None));
        let (_, found) = at("in ~/notes/todo.txt", "notes").unwrap();
        assert_eq!(found, path("~/notes/todo.txt", None, None));
    }

    #[test]
    fn a_bare_file_name() {
        let (_, found) = at("edit Cargo.toml, then build", "Cargo").unwrap();
        assert_eq!(found, path("Cargo.toml", None, None));
    }

    /// A word like `e.g` reads as a path, as `main.c` does; the check that
    /// it names a file rules it out.
    #[test]
    fn words_that_are_not_paths() {
        assert_eq!(at("version 1.5 out", "1.5"), None);
        assert_eq!(at("just words here", "words"), None);
        assert_eq!(at("a // comment", "//"), None);
    }

    #[test]
    fn a_web_address_less_its_full_stop() {
        let (text, found) = at("open https://example.com/a?b=1.", "example").unwrap();
        assert_eq!(text, "https://example.com/a?b=1");
        assert_eq!(found, Found::Url("https://example.com/a?b=1".into()));
    }

    #[test]
    fn a_web_address_keeps_brackets_it_opened() {
        let (_, found) = at("(see https://en.wikipedia.org/wiki/A_(b))", "wiki").unwrap();
        assert_eq!(
            found,
            Found::Url("https://en.wikipedia.org/wiki/A_(b)".into())
        );
    }

    #[test]
    fn a_web_address_from_its_scheme() {
        let (_, found) = at("at http://localhost:5173/", "http").unwrap();
        assert_eq!(found, Found::Url("http://localhost:5173/".into()));
    }

    #[test]
    fn after_wide_chars() {
        let (_, found) = at("✅ 完了 src/a.rs", "src").unwrap();
        assert_eq!(found, path("src/a.rs", None, None));
    }

    #[test]
    fn a_long_path_gives_up_its_middle() {
        let path =
            "~/Work/ridgerunner.worktrees/feat-open-references/docs/handoffs/language-detection.md";
        assert_eq!(elide(path, 200), path);
        assert_eq!(
            elide(path, 60),
            "~/Work/…/docs/handoffs/language-detection.md"
        );
        assert_eq!(elide(path, 40), "~/Work/…/handoffs/language-detection.md");
        assert_eq!(elide(path, 30), "~/Work/…/language-detection.md");
        assert_eq!(elide(path, 25), "~/…/language-detection.md");
        assert_eq!(elide(path, 23), "…/language-detection.md");
        assert_eq!(elide(path, 10), "…ection.md");
        assert_eq!(elide("/srv/a/b/c/d/file.rs", 16), "/srv/…/d/file.rs");
    }
}
