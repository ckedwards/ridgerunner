//! A file of the run, in a tab: gpui-component's code editor, read-only
//! until editing comes with the eighth step, as the second spike chose it.
//! It follows the file: a change on disk is shown as it happens. Markdown
//! opens rendered, by gpui-component, with its source a click away, until
//! the browser host renders it as the design has it.

use crate::host::Host;
use crate::theme::Theme;
use gpui::{
    AnyWindowHandle, Context, Entity, FocusHandle, Focusable, SharedString, Window, div,
    prelude::*, px,
};
use gpui_kit::component::input::{Editor, EditorState, TabSize};
use gpui_kit::component::text::TextView;

pub struct FileView {
    host: Entity<Host>,
    /// The file's path on the host.
    path: String,
    editor: Entity<EditorState>,
    /// What was shown last, so a change elsewhere in the worktree doesn't
    /// reset the view.
    text: Option<String>,
    error: Option<String>,
    window: AnyWindowHandle,
    /// Markdown, shown rendered rather than as its source.
    rendered: Option<bool>,
}

impl FileView {
    /// The file at `path` on `host`, in the worktree at `root`, which is
    /// watched for its changes.
    pub fn new(
        host: Entity<Host>,
        root: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = language_for(&path);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .soft_wrap(false)
                .searchable(true)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
        });
        let view = cx.entity().downgrade();
        host.update(cx, |h, _| {
            h.watch(root, move |cx| {
                let _ = view.update(cx, |v, cx| v.read(cx));
            })
        });
        let mut this = Self {
            host,
            path,
            editor,
            text: None,
            error: None,
            window: window.window_handle(),
            rendered: (language == "markdown").then_some(true),
        };
        this.read(cx);
        this
    }

    pub fn focus(&self, cx: &gpui::App) -> FocusHandle {
        self.editor.read(cx).focus_handle(cx)
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        self.host.update(cx, |h, _| {
            h.read_file(self.path.clone(), move |result, cx| {
                let _ = view.update(cx, |v, cx| v.loaded(result, cx));
            })
        });
    }

    fn loaded(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        match result {
            Ok(text) if self.text.as_ref() != Some(&text) => {
                let editor = self.editor.clone();
                let shown = text.clone();
                let first = self.text.is_none();
                let _ = cx.update_window(self.window, |_, window, cx| {
                    editor.update(cx, |e, cx| match first {
                        true => e.set_value(shown, window, cx),
                        false => apply_change(e, &shown, window, cx),
                    });
                });
                self.text = Some(text);
                self.error = None;
            }
            Ok(_) => {}
            Err(e) => self.error = Some(e),
        }
        cx.notify();
    }
}

impl Render for FileView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let name = self.path.rsplit('/').next().unwrap_or("").to_string();
        let bar = self.rendered.map(|rendered| {
            div()
                .h(px(30.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .bg(t.chrome)
                .border_b_1()
                .border_color(t.border)
                .text_size(px(12.))
                .text_color(t.muted)
                .child(format!("↻ live · {name}"))
                .child(div().flex_1())
                .child(
                    div()
                        .id("markdown-toggle")
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.bright))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.rendered = v.rendered.map(|r| !r);
                            cx.notify();
                        }))
                        .child(if rendered { "Source" } else { "Rendered" }),
                )
        });
        let body = match (self.rendered, &self.text) {
            (Some(true), Some(text)) => div()
                .id("markdown")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(px(860.))
                        .px(px(32.))
                        .py(px(24.))
                        .text_color(t.text)
                        .child(
                            TextView::markdown(
                                SharedString::from(format!("md-{}", self.path)),
                                text.clone(),
                            )
                            .selectable(true),
                        ),
                )
                .into_any_element(),
            _ => Editor::new(&self.editor)
                .bordered(false)
                .readonly(true)
                .flex_1()
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(bar)
            .when_some(self.error.clone(), |d, e| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .text_color(t.error)
                        .child(e),
                )
            })
            .child(body)
    }
}

/// Applies the difference between the buffer and `new` as edits, one per
/// changed run of lines, as the second spike found: the syntax tree is
/// updated rather than rebuilt, so the unchanged text keeps its colors; the
/// selection moves with the text around it; and the view stays on the same
/// text when lines are added or removed above it.
fn apply_change(
    state: &mut EditorState,
    new: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let old = state.value();
    let diff = similar::TextDiff::configure()
        .algorithm(similar::Algorithm::Myers)
        .timeout(std::time::Duration::from_millis(100))
        .diff_lines(old.as_str(), new);
    // Byte offset of the start of each line, and one past the end.
    fn starts(lines: &[&str]) -> Vec<usize> {
        let mut at = vec![0];
        for line in lines {
            at.push(at.last().unwrap() + line.len());
        }
        at
    }
    let old_at = starts(diff.old_slices());
    let new_at = starts(diff.new_slices());
    // (old byte range, new byte range, old lines, new lines) per change.
    let changes: Vec<_> = diff
        .ops()
        .iter()
        .filter(|op| op.tag() != similar::DiffTag::Equal)
        .map(|op| {
            let (o, n) = (op.old_range(), op.new_range());
            (
                old_at[o.start]..old_at[o.end],
                new_at[n.start]..new_at[n.end],
                o,
                n,
            )
        })
        .collect();
    if changes.is_empty() {
        return;
    }
    let selection = state.selected_range();
    let mut scroll = state.scroll_offset();
    let top_line = state.visible_row_range().map_or(0, |rows| rows.start);
    let line_height = state.line_height().unwrap_or_default();
    // Lines added or removed above the first visible line shift the view.
    let shift: isize = changes
        .iter()
        .filter(|(_, _, o, _)| o.end <= top_line)
        .map(|(_, _, o, n)| n.len() as isize - o.len() as isize)
        .sum();
    scroll.y -= line_height * shift as f32;
    // From the end, so the offsets of earlier changes stay valid.
    for (old_range, new_range, _, _) in changes.iter().rev() {
        state.set_selected_range(old_range.clone(), cx);
        state.replace(&new[new_range.clone()], window, cx);
    }
    let map = |at: usize| {
        let mut moved = at as isize;
        for (o, n, _, _) in &changes {
            if at >= o.end {
                moved += n.len() as isize - o.len() as isize;
            } else if at > o.start {
                return n.end;
            }
        }
        moved as usize
    };
    state.set_selected_range(map(selection.start)..map(selection.end), cx);
    state.set_scroll_offset(scroll, cx);
}

/// The editor's language name for a file, from its extension.
fn language_for(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "tsx" => "tsx",
        "json" => "json",
        "md" => "markdown",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "go" => "go",
        "sh" | "bash" => "bash",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "zig" => "zig",
        "html" => "html",
        "css" => "css",
        _ => "text",
    }
}
