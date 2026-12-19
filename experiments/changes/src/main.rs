//! Spike 6: the changes view. A worktree's files as a tree with each mode's
//! changes on it, a toggle between the three modes, the "changed only"
//! filter, and a file's diff.
//!
//! changes-spike <repo> [--base <branch>] [--mode unstaged|uncommitted|branch]
//!               [--all] [--select <path>]
//!
//! Keys: 1, 2, 3 for Unstaged, Uncommitted and Branch; C for changed only;
//! Up and Down move between changed files; F5 looks again.

use changes_spike::{
    git::{Change, Changes, Line, LineKind, Mode, Repo},
    tree::{Row, Tree},
};
use gpui::{
    App, Bounds, Context, FocusHandle, FontWeight, Hsla, KeyDownEvent, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window, WindowBounds, WindowOptions, div, prelude::*,
    px, rgb, size, uniform_list,
};
use gpui_platform::application;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

const ROW: f32 = 20.;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first().cloned() else {
        eprintln!("changes-spike <repo> [--base <branch>]");
        std::process::exit(2);
    };
    let repo = Arc::new(Repo::new(path));
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let base = flag("--base")
        .or_else(|| repo.base_branch())
        .unwrap_or_else(|| "HEAD".into());
    let start = Start {
        mode: match flag("--mode").as_deref() {
            Some("unstaged") => Mode::Unstaged,
            Some("uncommitted") => Mode::Uncommitted,
            _ => Mode::Branch,
        },
        changed_only: !args.iter().any(|a| a == "--all"),
        select: flag("--select"),
    };

    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1300.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some("ridgerunner-changes-spike".into()),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|cx| View::new(repo, base, start, cx));
                let focus = view.read(cx).focus.clone();
                window.focus(&focus, cx);
                view
            },
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}

/// How the window starts.
struct Start {
    mode: Mode,
    changed_only: bool,
    select: Option<String>,
}

/// What a refresh brings back from the background.
struct Loaded {
    changes: Changes,
    tree: Tree,
    build: Duration,
    total: Duration,
}

struct View {
    focus: FocusHandle,
    repo: Arc<Repo>,
    base: String,
    mode: Mode,
    changed_only: bool,
    generation: u64,
    loading: bool,
    error: Option<String>,
    loaded: Option<Loaded>,
    untracked: HashSet<String>,
    rows: Vec<Row>,
    rows_took: Duration,
    /// Folders opened (all files) and closed (changed only), by path, so
    /// they stay so across refreshes.
    opened: HashSet<String>,
    closed: HashSet<String>,
    selected: Option<String>,
    diff: Vec<Line>,
    diff_took: Option<Duration>,
    tree_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
}

impl View {
    fn new(repo: Arc<Repo>, base: String, start: Start, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            focus: cx.focus_handle(),
            repo,
            base,
            mode: start.mode,
            changed_only: start.changed_only,
            generation: 0,
            loading: false,
            error: None,
            loaded: None,
            untracked: HashSet::new(),
            rows: Vec::new(),
            rows_took: Duration::ZERO,
            opened: HashSet::new(),
            closed: HashSet::new(),
            selected: start.select,
            diff: Vec::new(),
            diff_took: None,
            tree_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
        };
        view.refresh(cx);
        view
    }

    /// Asks git again, off the UI thread: the mode's changes, every tracked
    /// file, and the tree built from them.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.loading = true;
        let (repo, mode, base) = (self.repo.clone(), self.mode, self.base.clone());
        let work = cx.background_spawn(async move {
            let started = Instant::now();
            let mut changes = repo.changes(mode, &base, true)?;
            let mut files = changes.tracked.take().unwrap_or_default();
            files.extend(changes.untracked.iter().cloned());
            let t = Instant::now();
            let tree = Tree::build(&files, &changes.files);
            let build = t.elapsed();
            Ok::<_, String>(Loaded {
                changes,
                tree,
                build,
                total: started.elapsed(),
            })
        });
        cx.spawn(async move |this, cx| {
            let loaded = work.await;
            let _ = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.loading = false;
                match loaded {
                    Ok(loaded) => {
                        view.error = None;
                        view.untracked = loaded.changes.untracked.iter().cloned().collect();
                        view.loaded = Some(loaded);
                        view.relayout();
                        if let Some(path) = view.selected.clone() {
                            view.select(path, cx);
                        }
                    }
                    Err(e) => view.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn relayout(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let tree = &loaded.tree;
        let toggled_paths = if self.changed_only {
            &self.closed
        } else {
            &self.opened
        };
        let toggled: HashSet<usize> = toggled_paths.iter().filter_map(|p| tree.find(p)).collect();
        let started = Instant::now();
        self.rows = tree.rows(&toggled, self.changed_only);
        self.rows_took = started.elapsed();
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode != mode {
            self.mode = mode;
            self.refresh(cx);
        }
    }

    fn toggle_changed_only(&mut self, cx: &mut Context<Self>) {
        self.changed_only = !self.changed_only;
        self.relayout();
        cx.notify();
    }

    fn toggle_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let set = if self.changed_only {
            &mut self.closed
        } else {
            &mut self.opened
        };
        if !set.remove(&path) {
            set.insert(path);
        }
        self.relayout();
        cx.notify();
    }

    /// Shows a file's diff in the current mode, fetched off the UI thread.
    fn select(&mut self, path: String, cx: &mut Context<Self>) {
        self.selected = Some(path.clone());
        let Some(loaded) = &self.loaded else {
            return;
        };
        let Some(file) = loaded
            .changes
            .files
            .iter()
            .find(|f| f.path == path)
            .cloned()
        else {
            self.diff = vec![Line {
                kind: LineKind::Header,
                old: None,
                new: None,
                text: format!("No changes in {} mode.", self.mode.name()),
            }];
            self.diff_took = None;
            cx.notify();
            return;
        };
        let changes = loaded.changes.clone();
        let untracked = self.untracked.contains(&path);
        let repo = self.repo.clone();
        let work = cx.background_spawn(async move {
            let started = Instant::now();
            let lines = repo.file_diff(&changes, &file, untracked);
            (lines, started.elapsed())
        });
        cx.spawn(async move |this, cx| {
            let (lines, took) = work.await;
            let _ = this.update(cx, |view, cx| {
                if view.selected.as_deref() != Some(path.as_str()) {
                    return;
                }
                view.diff = lines.unwrap_or_else(|e| {
                    vec![Line {
                        kind: LineKind::Header,
                        old: None,
                        new: None,
                        text: e,
                    }]
                });
                view.diff_took = Some(took);
                view.diff_scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            });
        })
        .detach();
    }

    /// The next or previous changed file among the rows.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let tree = &loaded.tree;
        let files: Vec<(usize, String)> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| tree.nodes[r.node].change.is_some())
            .map(|(i, r)| (i, tree.path(r.node)))
            .collect();
        if files.is_empty() {
            return;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|s| files.iter().position(|(_, p)| p == s));
        let next = match (at, forward) {
            (None, _) => 0,
            (Some(i), true) => (i + 1).min(files.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
        };
        let (row, path) = files[next].clone();
        self.tree_scroll.scroll_to_item(row, ScrollStrategy::Center);
        self.select(path, cx);
    }

    fn key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "1" => self.set_mode(Mode::Unstaged, cx),
            "2" => self.set_mode(Mode::Uncommitted, cx),
            "3" => self.set_mode(Mode::Branch, cx),
            "c" => self.toggle_changed_only(cx),
            "f5" => self.refresh(cx),
            "down" => self.step(true, cx),
            "up" => self.step(false, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tree_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let Some(loaded) = &self.loaded else {
            return Vec::new();
        };
        let tree = &loaded.tree;
        range
            .filter_map(|i| self.rows.get(i).copied())
            .map(|row| {
                let node = &tree.nodes[row.node];
                let path = tree.path(row.node);
                let selected = self.selected.as_deref() == Some(path.as_str());
                let (letter, color): (&str, Hsla) = match &node.change {
                    Some(Change::Added) => ("A", rgb(0x98c379).into()),
                    Some(Change::Modified) => ("M", rgb(0xe5c07b).into()),
                    Some(Change::Deleted) => ("D", rgb(0xe06c75).into()),
                    Some(Change::Renamed(_)) => ("R", rgb(0x61afef).into()),
                    None if node.dir && node.changed > 0 => ("", rgb(0xd19a66).into()),
                    None => ("", rgb(0xabb2bf).into()),
                };
                let open = node.dir && {
                    let toggled = if self.changed_only {
                        &self.closed
                    } else {
                        &self.opened
                    };
                    toggled.contains(&path) != self.changed_only
                };
                let icon = match (node.dir, open) {
                    (true, true) => "▾ ",
                    (true, false) => "▸ ",
                    _ => "  ",
                };
                let mut name = div()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(format!("{icon}{}", node.name));
                if matches!(node.change, Some(Change::Deleted)) {
                    // A ghost: the file is gone, but the change is shown.
                    name = name.line_through().opacity(0.6);
                }
                let right = match (&node.change, node.dir) {
                    // The old name, or the old folder if only that changed.
                    (Some(Change::Renamed(from)), _) => match from.rsplit_once('/') {
                        Some((folder, name)) if name == node.name => format!("← {folder}/ R"),
                        Some((_, name)) => format!("← {name} R"),
                        None => format!("← {from} R"),
                    },
                    (Some(_), _) => letter.to_string(),
                    (None, true) if node.changed > 0 => node.changed.to_string(),
                    _ => String::new(),
                };
                let click_path = path.clone();
                let dir = node.dir;
                div()
                    .id(SharedString::from(path))
                    .w_full()
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pl(px(8. + 14. * row.depth as f32))
                    .pr(px(8.))
                    .text_color(color)
                    .when(selected, |d| d.bg(rgb(0x3e4451)))
                    .hover(|s| s.bg(rgb(0x2c313a)))
                    .child(name)
                    .child(div().flex_none().opacity(0.8).child(right))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if dir {
                            view.toggle_folder(click_path.clone(), cx);
                        } else {
                            view.select(click_path.clone(), cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn diff_rows(&mut self, range: std::ops::Range<usize>) -> Vec<gpui::AnyElement> {
        range
            .filter_map(|i| self.diff.get(i))
            .map(|line| {
                let (bg, fg): (Option<Hsla>, Hsla) = match line.kind {
                    LineKind::Added => (Some(rgb(0x2b3a2b).into()), rgb(0xb5d99c).into()),
                    LineKind::Removed => (Some(rgb(0x45282b).into()), rgb(0xf0a0a8).into()),
                    LineKind::Hunk => (Some(rgb(0x262c3a).into()), rgb(0x61afef).into()),
                    LineKind::Header => (None, rgb(0x7f848e).into()),
                    LineKind::Context => (None, rgb(0xabb2bf).into()),
                };
                let number = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                let sign = match line.kind {
                    LineKind::Added => "+",
                    LineKind::Removed => "-",
                    _ => " ",
                };
                div()
                    .w_full()
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_color(fg)
                    .when_some(bg, |d, bg| d.bg(bg))
                    .child(
                        div()
                            .w(px(48.))
                            .flex_none()
                            .text_right()
                            .pr_2()
                            .opacity(0.5)
                            .child(number(line.old)),
                    )
                    .child(
                        div()
                            .w(px(48.))
                            .flex_none()
                            .text_right()
                            .pr_2()
                            .opacity(0.5)
                            .child(number(line.new)),
                    )
                    .child(div().w(px(14.)).flex_none().child(sign))
                    .child(line.text.replace('\t', "    "))
                    .into_any_element()
            })
            .collect()
    }

    fn status(&self) -> String {
        let Some(loaded) = &self.loaded else {
            return if self.loading {
                "looking…".into()
            } else {
                String::new()
            };
        };
        let ms = |d: Duration| format!("{:.0} ms", d.as_secs_f64() * 1000.0);
        let git: Vec<String> = loaded
            .changes
            .timings
            .iter()
            .map(|(name, d)| format!("{name} {}", ms(*d)))
            .collect();
        let mut text = String::new();
        if self.loading {
            text.push_str("looking again… · ");
        }
        if let Some(took) = self.diff_took {
            text.push_str(&format!(
                "diff {} lines in {} · ",
                self.diff.len(),
                ms(took)
            ));
        }
        text.push_str(&format!(
            "git, in parallel: {} · tree {} nodes in {} · {} rows in {:.1} ms · refresh {}",
            git.join(", "),
            loaded.tree.nodes.len(),
            ms(loaded.build),
            self.rows.len(),
            self.rows_took.as_secs_f64() * 1000.0,
            ms(loaded.total),
        ));
        text
    }
}

impl Render for View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mode_buttons = Mode::ALL.map(|mode| {
            let on = mode == self.mode;
            div()
                .id(mode.name())
                .px_3()
                .py_1()
                .rounded_md()
                .when(on, |d| d.bg(rgb(0x3e4451)).text_color(rgb(0xffffff)))
                .hover(|s| s.bg(rgb(0x2c313a)))
                .child(mode.name())
                .on_click(cx.listener(move |view, _, _, cx| view.set_mode(mode, cx)))
        });
        let summary = match &self.loaded {
            Some(loaded) => {
                let n = loaded.changes.files.len();
                let against = match (&loaded.changes.base, self.mode) {
                    (_, Mode::Unstaged) => "the index".to_string(),
                    (_, Mode::Uncommitted) => "HEAD".to_string(),
                    (Some(base), Mode::Branch) => {
                        format!("{} (merge-base {})", self.base, &base[..base.len().min(10)])
                    }
                    (None, Mode::Branch) => self.base.clone(),
                };
                format!("{n} changed against {against}")
            }
            None => String::new(),
        };
        let selected = self.selected.clone().unwrap_or_default();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1e2127))
            .text_color(rgb(0xabb2bf))
            .font_family("JetBrainsMono Nerd Font")
            .text_size(px(12.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(0x333842))
                    .children(mode_buttons)
                    .child(
                        div()
                            .id("changed-only")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(rgb(0x2c313a)))
                            .child(format!(
                                "{} Changed only",
                                if self.changed_only { "☑" } else { "☐" }
                            ))
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_changed_only(cx))),
                    )
                    .child(div().ml_2().child(summary))
                    .when_some(self.error.clone(), |d, e| {
                        d.child(div().text_color(rgb(0xe06c75)).child(e))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(420.))
                            .flex_none()
                            .border_r_1()
                            .border_color(rgb(0x333842))
                            .child(
                                uniform_list(
                                    "tree",
                                    self.rows.len(),
                                    cx.processor(|view, range, _, cx| view.tree_rows(range, cx)),
                                )
                                .track_scroll(&self.tree_scroll)
                                .size_full(),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .border_b_1()
                                    .border_color(rgb(0x333842))
                                    .font_weight(FontWeight::BOLD)
                                    .child(if selected.is_empty() {
                                        "Select a changed file".to_string()
                                    } else {
                                        selected
                                    }),
                            )
                            .child(
                                uniform_list(
                                    "diff",
                                    self.diff.len(),
                                    cx.processor(|view, range, _, _| view.diff_rows(range)),
                                )
                                .track_scroll(&self.diff_scroll)
                                .flex_1(),
                            ),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(0x333842))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(self.status()),
            )
    }
}
