//! Markdown as a page: GitHub-flavored markdown rendered to HTML, sanitized
//! as GitHub sanitizes it, and shown in a Ladybird view by the file tab.
//!
//! A README is untrusted, and the page shares the browser's profile, which
//! holds the GitHub sign-in. So raw HTML is cleaned to an allowlist with no
//! scripts or handlers in it, and the page's content security policy runs
//! scripts only from files: Ladybird matches a `file:` source by its scheme
//! alone, and only the app's own files are named by a script tag.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};

/// The page's assets, written beside it, with the fonts in `fonts/`.
const ASSETS: [(&str, &[u8]); 4] = [
    (
        "markdown.css",
        include_bytes!("../assets/markdown/markdown.css"),
    ),
    (
        "markdown.js",
        include_bytes!("../assets/markdown/markdown.js"),
    ),
    (
        "highlight.min.js",
        include_bytes!("../assets/markdown/highlight.min.js"),
    ),
    (
        "mermaid.min.js",
        include_bytes!("../assets/markdown/mermaid.min.js"),
    ),
];

/// `markdown` as sanitized HTML: tables, task lists, strikethrough and
/// footnotes; headings with GitHub's ids; mermaid blocks left for the page
/// to draw.
pub fn to_html(markdown: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let mut events: Vec<Event> = Parser::new_ext(markdown, options).collect();
    name_headings(&mut events);
    let events = mermaid_blocks(events);
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    sanitize(&out)
}

/// Gives each heading GitHub's id: its text in lowercase, with spaces as
/// hyphens and other punctuation dropped, numbered after the first.
fn name_headings(events: &mut [Event]) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut i = 0;
    while i < events.len() {
        if let Event::Start(Tag::Heading { id: None, .. }) = &events[i] {
            let mut text = String::new();
            for event in &events[i + 1..] {
                match event {
                    Event::End(TagEnd::Heading(_)) => break,
                    Event::Text(t) | Event::Code(t) => text.push_str(t),
                    _ => {}
                }
            }
            let base = slug(&text);
            let n = seen.entry(base.clone()).or_insert(0);
            let id = if *n == 0 { base } else { format!("{base}-{n}") };
            *n += 1;
            if let Event::Start(Tag::Heading { id: slot, .. }) = &mut events[i] {
                *slot = Some(id.into());
            }
        }
        i += 1;
    }
}

fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// A fenced block in `mermaid` as `<pre class="mermaid">`, which the page
/// draws.
fn mermaid_blocks(events: Vec<Event>) -> Vec<Event> {
    let mut out = Vec::with_capacity(events.len());
    let mut source: Option<String> = None;
    for event in events {
        match (&mut source, event) {
            (None, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))))
                if lang.split_whitespace().next() == Some("mermaid") =>
            {
                source = Some(String::new());
            }
            (Some(text), Event::Text(t)) => text.push_str(&t),
            (Some(_), Event::End(TagEnd::CodeBlock)) => {
                let text = source.take().unwrap_or_default();
                out.push(Event::Html(
                    format!("<pre class=\"mermaid\">{}</pre>\n", escape(&text)).into(),
                ));
            }
            (Some(_), _) => {}
            (None, event) => out.push(event),
        }
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Cleans HTML to GitHub's sort of allowlist: no scripts, styles, forms or
/// frames; links and images to http, https, mailto and relative URLs.
fn sanitize(html: &str) -> String {
    let mut cleaner = ammonia::Builder::default();
    cleaner
        .add_generic_attributes(["id", "class", "align"])
        .add_tags(["input", "details", "summary"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("img", ["width", "height"])
        // A table column's alignment, and no other style.
        .add_tag_attributes("th", ["style"])
        .add_tag_attributes("td", ["style"])
        .filter_style_properties(["text-align"].into())
        .link_rel(None)
        .id_prefix(None::<&str>);
    cleaner.clean(html).to_string()
}

/// Where markdown pages and their assets are written.
pub struct Pages {
    dir: PathBuf,
    written: bool,
}

impl gpui::Global for Pages {}

impl Default for Pages {
    /// In the app's cache folder.
    fn default() -> Self {
        let dir = crate::state::cache_dir()
            .unwrap_or_else(|| std::env::temp_dir().join("ridgerunner"))
            .join("markdown");
        Self::new(dir)
    }
}

impl Pages {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            written: false,
        }
    }

    /// Writes the page for the markdown file at `path`, showing `body` in
    /// the theme `css` gives (`Theme::page_css`), and gives its URL. Relative
    /// links and images resolve in `folder`, the file's folder, when it is on
    /// this machine.
    pub fn write(
        &mut self,
        path: &str,
        folder: Option<&str>,
        body: &str,
        css: &str,
    ) -> std::io::Result<String> {
        self.assets()?;
        let page = self
            .dir
            .join(format!("page-{:016x}.html", proto::digest(path.as_bytes())));
        let assets = file_url(&self.dir) + "/";
        let base = match folder {
            Some(folder) => file_url(Path::new(folder)) + "/",
            None => assets.clone(),
        };
        let title = escape(path.rsplit('/').next().unwrap_or(path));
        let html = format!(
            r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src file:; style-src file: 'unsafe-inline'; font-src file:; img-src file: http: https: data:">
<base href="{base}" target="_blank">
<title>{title}</title>
<link rel="stylesheet" href="{assets}markdown.css">
<style id="ridge-theme">{css}</style>
<script src="{assets}highlight.min.js"></script>
<script src="{assets}mermaid.min.js"></script>
<script src="{assets}markdown.js"></script>
</head>
<body><article id="md" class="markdown-body">
{body}
</article></body>
</html>
"#
        );
        std::fs::write(&page, html)?;
        Ok(file_url(&page))
    }

    /// The assets, written once a launch, over any from another version.
    fn assets(&mut self) -> std::io::Result<()> {
        if !self.written {
            std::fs::create_dir_all(&self.dir)?;
            for (name, bytes) in ASSETS {
                std::fs::write(self.dir.join(name), bytes)?;
            }
            let fonts = self.dir.join("fonts");
            std::fs::create_dir_all(&fonts)?;
            for (name, bytes) in crate::theme::FONTS {
                std::fs::write(fonts.join(name), bytes)?;
            }
            self.written = true;
        }
        Ok(())
    }
}

/// The script that restyles a page already open in the theme `css` gives.
pub fn theme_script(css: &str) -> String {
    format!(
        "window.ridgeTheme && window.ridgeTheme({})",
        serde_json::to_string(css).unwrap_or_default()
    )
}

/// The script that shows `body` in a page already open, keeping its scroll.
pub fn update_script(body: &str) -> String {
    format!(
        "window.ridgeShow && window.ridgeShow({})",
        serde_json::to_string(body).unwrap_or_default()
    )
}

/// A `file:` URL's path, its escapes undone.
pub fn url_path(escaped: &str) -> String {
    let bytes = escaped.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A local path as a `file:` URL, with what URLs can't hold escaped.
pub fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                url.push(byte as char)
            }
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_what_github_does() {
        let html = to_html(
            "# Hello, World\n\n## Hello, World\n\n- [x] done\n- [ ] not\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n~~gone~~\n",
        );
        assert!(html.contains(r#"<h1 id="hello-world">"#), "{html}");
        assert!(html.contains(r#"<h2 id="hello-world-1">"#), "{html}");
        assert!(
            html.contains(r#"type="checkbox""#) && html.contains("checked"),
            "{html}"
        );
        assert!(
            html.contains("<table>") && html.contains("<del>gone</del>"),
            "{html}"
        );
        let aligned = to_html("| a |\n|--:|\n| 1 |\n\n<p style=\"color: red\">x</p>\n");
        assert!(
            aligned.contains(r#"<td style="text-align:right">"#),
            "{aligned}"
        );
        assert!(!aligned.contains("color"), "{aligned}");
    }

    #[test]
    fn mermaid_is_left_for_the_page() {
        let html = to_html("```mermaid\ngraph TD\n  A-->B\n```\n\n```rust\nfn a() {}\n```\n");
        assert!(
            html.contains("<pre class=\"mermaid\">graph TD\n  A--&gt;B\n</pre>"),
            "{html}"
        );
        assert!(html.contains(r#"<code class="language-rust">"#), "{html}");
    }

    #[test]
    fn untrusted_html_is_cleaned() {
        let html = to_html(
            "<script>steal()</script>\n\n<img src=x onerror=steal()>\n\n[a](javascript:steal())\n\n<iframe src=https://example.com></iframe>\n\n<details><summary>more</summary>kept</details>\n",
        );
        assert!(
            !html.contains("script") && !html.contains("onerror"),
            "{html}"
        );
        assert!(
            !html.contains("javascript:") && !html.contains("iframe"),
            "{html}"
        );
        assert!(html.contains("<summary>more</summary>"), "{html}");
    }

    /// The theme, its background with it, is in the page's head, after
    /// the stylesheet whose house colors it overrides, so the page's first
    /// paint is in it.
    #[test]
    fn a_page_is_in_the_theme_from_its_head() {
        let dir = std::env::temp_dir().join(format!("ridge-md-test-{}", std::process::id()));
        let css = crate::theme::Theme::new(crate::theme::Pair::House, true).page_css();
        let url = Pages::new(dir.clone())
            .write("/srv/README.md", None, "<p>hi</p>", &css)
            .unwrap();
        let html = std::fs::read_to_string(url_path(url.trim_start_matches("file://"))).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let head = &html[..html.find("</head>").unwrap()];
        let theme = head.find(&format!(r#"<style id="ridge-theme">{css}</style>"#));
        let sheet = head.find("markdown.css");
        assert!(theme.is_some() && sheet < theme, "{head}");
        assert!(css.contains("background:var(--bg)"), "{css}");
    }

    #[test]
    fn paths_become_file_urls() {
        assert_eq!(
            file_url(Path::new("/srv/my docs/#1")),
            "file:///srv/my%20docs/%231"
        );
        assert_eq!(url_path("/srv/my%20docs/%231"), "/srv/my docs/#1");
    }
}
