//! Spike 2: open, highlight and edit a large file in gpui-component's code
//! editor.
//!
//! `cargo run --release -- <file>` opens the file. Ctrl+S saves and
//! Ctrl+Shift+R reloads from disk, dropping unsaved edits. The editor's own
//! keys do the rest: Ctrl+F finds, Ctrl+H replaces, Ctrl+Z and Ctrl+Y undo and
//! redo. In the replace bar, Ctrl+Shift+Enter replaces one match and
//! Ctrl+Alt+Enter replaces them all.
//!
//! The file is watched the way the design asks for agents editing the same
//! files: a change on disk reloads a clean buffer in place, keeping the cursor
//! and scroll position, and a buffer with unsaved edits is only marked as
//! changed underneath. A save is refused if the file changed since it was read.
//!
//! `SPIKE_STATS=1` prints latency and frame-time statistics as it runs, and a
//! summary on quit.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::component::{
    ActiveTheme, Theme, ThemeMode, h_flex,
    input::{Editor, EditorState, InputEvent, ReplaceAll, ReplaceNext, Rope, RopeExt, TabSize},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder, *};

actions!(spike, [Save, Reload]);

const POLL: Duration = Duration::from_millis(250);

fn main() {
    let started = Instant::now();
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: editor-spike <file>");

    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = Theme::global_mut(cx);
        theme.mono_font_family = std::env::var("SPIKE_FONT")
            .unwrap_or("JetBrainsMono Nerd Font".into())
            .into();
        // 9pt, as in the terminal spike.
        theme.mono_font_size = px(12.);

        cx.bind_keys([
            KeyBinding::new("ctrl-s", Save, None),
            KeyBinding::new("ctrl-shift-r", Reload, None),
            // The replace bar's buttons have no keys of their own.
            KeyBinding::new("ctrl-shift-enter", ReplaceNext, None),
            KeyBinding::new("ctrl-alt-enter", ReplaceAll, None),
        ]);

        let bounds = Bounds::centered(None, size(px(1100.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("ridgerunner-editor-spike".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| Spike::new(path, started, window, cx));
            let focus = view.read(cx).editor.focus_handle(cx);
            window.focus(&focus, cx);
            view
        })
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
}

/// What a file on disk looked like when we last read or wrote it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok()?,
        len: meta.len(),
    })
}

/// The editor's language name for a file, from its extension.
fn language_for(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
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

// ---------------------------------------------------------------------------
// Measurements
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Stats {
    print: bool,
    /// Process start, until the first frame is painted.
    started: Option<Instant>,
    /// When the oldest keystroke not yet shown was received.
    key_sent: Option<Instant>,
    /// When a reload from disk began, until the frame that shows it.
    reload_started: Option<Instant>,
    /// When the current frame's render began.
    render_started: Option<Instant>,
    key_to_frame: Vec<Duration>,
    frame: Vec<Duration>,
    reload: Vec<Duration>,
}

impl Stats {
    fn painted(&mut self) {
        let now = Instant::now();
        if let Some(t) = self.started.take() {
            eprintln!("first frame: {:.2?} after start", now - t);
        }
        if let Some(t) = self.render_started.take() {
            self.frame.push(now - t);
        }
        if let Some(t) = self.key_sent.take() {
            self.key_to_frame.push(now - t);
            if self.print && now - t > Duration::from_millis(20) {
                eprintln!("slow key→frame: {:.2?}", now - t);
            }
            if self.print && self.key_to_frame.len() % 50 == 0 {
                self.report();
            }
        }
        if let Some(t) = self.reload_started.take() {
            self.reload.push(now - t);
            if self.print {
                eprintln!("reload shown: {:.2?}", now - t);
            }
        }
    }

    fn report(&self) {
        fn summary(name: &str, samples: &[Duration]) {
            if samples.is_empty() {
                return;
            }
            let mut sorted = samples.to_vec();
            sorted.sort();
            let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q).round() as usize];
            eprintln!(
                "{name}: n={} median={:.2?} p95={:.2?} p99={:.2?} max={:.2?}",
                sorted.len(),
                at(0.5),
                at(0.95),
                at(0.99),
                sorted[sorted.len() - 1],
            );
        }
        summary("key→frame", &self.key_to_frame);
        summary("frame", &self.frame);
        summary("reload", &self.reload);
    }
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

struct Spike {
    path: PathBuf,
    editor: Entity<EditorState>,
    /// The file the buffer is based on, as last read or written; `None` if
    /// it could not be read. A save is refused unless the file still matches.
    base: Option<Stamp>,
    /// The file as the watcher last saw it.
    seen: Option<Stamp>,
    /// The text as last read or written.
    saved: Rope,
    /// The buffer differs from `saved`.
    dirty: bool,
    /// Reload by replacing the whole buffer rather than applying the change.
    reload_whole: bool,
    /// The file changed on disk while the buffer had unsaved edits.
    changed_on_disk: bool,
    message: SharedString,
    stats: Rc<RefCell<Stats>>,
    _subscriptions: Vec<Subscription>,
    _watch: Task<()>,
}

impl Spike {
    fn new(path: PathBuf, started: Instant, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let read_started = Instant::now();
        let base = stamp(&path);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            eprintln!("{}: {e}; starting empty", path.display());
            String::new()
        });
        let read = read_started.elapsed();
        let language = language_for(&path);

        let set_started = Instant::now();
        let lines = text.lines().count();
        let bytes = text.len();
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .indent_guides(true)
                .searchable(true)
                .soft_wrap(std::env::var_os("SPIKE_WRAP").is_some())
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
                .default_value(text)
        });
        eprintln!(
            "{}: {lines} lines, {:.1} MiB, {language}; read {read:.2?}, editor built {:.2?}",
            path.display(),
            bytes as f64 / 1048576.0,
            set_started.elapsed(),
        );

        let stats = Rc::new(RefCell::new(Stats {
            print: std::env::var_os("SPIKE_STATS").is_some(),
            started: Some(started),
            ..Default::default()
        }));

        let subscriptions = vec![
            cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
                if let InputEvent::Change = event {
                    let dirty = *editor.read(cx).text() != this.saved;
                    if dirty != this.dirty {
                        this.dirty = dirty;
                        cx.notify();
                    }
                }
            }),
            {
                let stats = stats.clone();
                cx.intercept_keystrokes(move |event, _, _| {
                    let modifier = matches!(
                        event.keystroke.key.as_str(),
                        "shift" | "control" | "alt" | "platform" | "function"
                    );
                    if !modifier {
                        stats.borrow_mut().key_sent.get_or_insert_with(Instant::now);
                    }
                })
            },
            cx.on_app_quit(|this, _| {
                this.stats.borrow().report();
                async {}
            }),
        ];

        let watch = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let Ok((path, known)) =
                    this.read_with(cx, |this, _| (this.path.clone(), this.seen))
                else {
                    break;
                };
                let now = stamp(&path);
                if now.is_none() || now == known {
                    continue;
                }
                let read = cx
                    .background_spawn(async move { std::fs::read_to_string(&path) })
                    .await;
                let Ok(text) = read else { continue };
                let update = this.update_in(cx, |this, window, cx| {
                    this.changed_on_disk_to(text, now, window, cx)
                });
                if update.is_err() {
                    break;
                }
            }
        });

        let saved = editor.read(cx).text().clone();
        Self {
            path,
            editor,
            base,
            seen: base,
            saved,
            dirty: false,
            reload_whole: std::env::var("SPIKE_RELOAD").as_deref() == Ok("whole"),
            changed_on_disk: false,
            message: "".into(),
            stats,
            _subscriptions: subscriptions,
            _watch: watch,
        }
    }

    /// The file on disk now holds `text`.
    fn changed_on_disk_to(
        &mut self,
        text: String,
        now: Option<Stamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.seen = now;
        if self.dirty {
            self.changed_on_disk = true;
            self.message = "changed on disk: Ctrl+Shift+R reloads, dropping your edits".into();
            cx.notify();
            return;
        }
        self.base = now;
        self.load(text, window, cx);
        self.message = "reloaded from disk".into();
    }

    /// Makes the buffer hold `text`.
    fn load(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.stats.borrow_mut().reload_started = Some(Instant::now());
        let whole = self.reload_whole;
        self.editor.update(cx, |state, cx| {
            if whole {
                replace_whole(state, text, window, cx)
            } else {
                apply_change(state, &text, window, cx)
            }
        });
        self.saved = self.editor.read(cx).text().clone();
        self.dirty = false;
        self.changed_on_disk = false;
        cx.notify();
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        // The check the daemon is to make: never write over a change we have
        // not seen.
        if self.changed_on_disk || stamp(&self.path) != self.base {
            self.changed_on_disk = true;
            self.message = "not saved: the file changed on disk since it was read".into();
            cx.notify();
            return;
        }
        let text = self.editor.read(cx).value();
        match std::fs::write(&self.path, text.as_bytes()) {
            Ok(()) => {
                self.base = stamp(&self.path);
                self.seen = self.base;
                self.saved = self.editor.read(cx).text().clone();
                self.dirty = false;
                self.message = "saved".into();
            }
            Err(e) => self.message = format!("not saved: {e}").into(),
        }
        cx.notify();
    }

    fn reload(&mut self, _: &Reload, window: &mut Window, cx: &mut Context<Self>) {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                self.base = stamp(&self.path);
                self.seen = self.base;
                self.load(text, window, cx);
                self.message = "reloaded from disk".into();
            }
            Err(e) => self.message = format!("not reloaded: {e}").into(),
        }
        cx.notify();
    }
}

/// Replaces the whole buffer, keeping the cursor's line and column and the
/// scroll position. This drops the syntax tree and the undo history, and
/// leaves the view on the same line numbers even when lines were added above.
fn replace_whole(
    state: &mut EditorState,
    text: String,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let cursor = state.cursor_position();
    let scroll = state.scroll_offset();
    state.set_value(text, window, cx);
    state.set_cursor_position(cursor, window, cx);
    state.set_scroll_offset(scroll, cx);
}

/// Applies the difference between the buffer and `new` as edits, one per
/// changed run of lines. The syntax tree is updated incrementally, so the
/// unchanged text keeps its colours; the edits join the undo history; the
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
        .timeout(Duration::from_millis(100))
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

impl Render for Spike {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.stats.borrow_mut().render_started = Some(Instant::now());
        let theme = cx.theme();
        let state = self.editor.read(cx);
        let cursor = state.cursor_position();
        let lines = state.text().lines_len();
        let stats = self.stats.clone();

        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::reload))
            .when(self.changed_on_disk, |this| {
                this.child(
                    div()
                        .px_3()
                        .py_1()
                        .bg(theme.warning)
                        .text_color(theme.warning_foreground)
                        .child("The file changed on disk while you were editing it."),
                )
            })
            .child(Editor::new(&self.editor).bordered(false).flex_1())
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .gap_4()
                    .text_sm()
                    .bg(theme.secondary)
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{}{}",
                        self.path.display(),
                        if self.dirty { " ●" } else { "" }
                    ))
                    .child(format!(
                        "{}:{} of {lines}",
                        cursor.line + 1,
                        cursor.character + 1
                    ))
                    .child(self.message.clone()),
            )
            .child(
                canvas(|_, _, _| {}, move |_, _, _, _| stats.borrow_mut().painted())
                    .absolute()
                    .size_0(),
            )
    }
}
