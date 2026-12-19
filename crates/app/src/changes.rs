//! A run's changes tab: the three modes, the tree with each mode's changes
//! on it, and the selected file's diff, as the sixth spike settled. The tree
//! lives in `ridged`; this asks for a mode's changed paths, and for a
//! folder's entries as it opens when every file is shown.

use crate::host::Host;
use crate::theme::Theme;
use gpui::{
    Context, Entity, FocusHandle, FontWeight, KeyDownEvent, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use proto::{Change, ChangeSet, DiffLine, LineKind, Mode, TreeEntry};
use std::collections::{BTreeMap, HashMap, HashSet};

const ROW: f32 = 22.;
const LINE: f32 = 19.;

pub struct ChangesView {
    host: Entity<Host>,
    /// The checkout or worktree, on the host.
    path: String,
    mode: Mode,
    /// The pull request's base, which Branch mode compares with when known.
    base: Option<String>,
    changed_only: bool,
    set: Option<Result<ChangeSet, String>>,
    /// With every file shown: each opened folder's entries, by its path.
    children: HashMap<String, Vec<TreeEntry>>,
    /// Folders opened with every file shown, where they start closed.
    opened: HashSet<String>,
    /// Folders closed with changed files only, where they start open.
    closed: HashSet<String>,
    rows: Vec<Row>,
    selected: Option<String>,
    diff: Option<Result<Vec<DiffLine>, String>>,
    pub focus: FocusHandle,
    tree_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
    /// A look is under way; `again` asks for another after it, as the
    /// worktree changed meanwhile.
    looking: bool,
    again: bool,
}

/// Asks for a file of the run to be opened in a tab, by its path in the
/// worktree.
pub struct OpenFile(pub String);

impl gpui::EventEmitter<OpenFile> for ChangesView {}

#[derive(Clone)]
struct Row {
    path: String,
    name: String,
    depth: u16,
    dir: bool,
    open: bool,
    change: Option<Change>,
    /// Changed files at or below a folder.
    changed: u32,
}

impl ChangesView {
    pub fn new(host: Entity<Host>, path: String, cx: &mut Context<Self>) -> Self {
        let view = cx.entity().downgrade();
        host.update(cx, |h, _| {
            h.watch(path.clone(), move |cx| {
                let _ = view.update(cx, |v, cx| v.look(cx));
            })
        });
        let mut this = Self {
            host,
            path,
            mode: Mode::Branch,
            base: None,
            changed_only: true,
            set: None,
            children: HashMap::new(),
            opened: HashSet::new(),
            closed: HashSet::new(),
            rows: Vec::new(),
            selected: None,
            diff: None,
            focus: cx.focus_handle(),
            tree_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            looking: false,
            again: false,
        };
        this.look(cx);
        this
    }

    /// How many files changed in the mode shown, once known: for the tab.
    pub fn count(&self) -> Option<usize> {
        match &self.set {
            Some(Ok(set)) => Some(set.files.len()),
            _ => None,
        }
    }

    /// Sets the branch Branch mode compares with: the pull request's base.
    pub fn set_base(&mut self, base: Option<String>, cx: &mut Context<Self>) {
        if self.base != base {
            self.base = base;
            if self.mode == Mode::Branch {
                self.look(cx);
            }
        }
    }

    /// Looks at the worktree again in the mode shown.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        if self.looking {
            self.again = true;
            return;
        }
        self.looking = true;
        let view = cx.entity().downgrade();
        let (mode, base) = (self.mode, self.base.clone());
        self.host.update(cx, |h, _| {
            h.changes(self.path.clone(), mode, base, move |result, cx| {
                let _ = view.update(cx, |v, cx| v.looked(mode, result, cx));
            })
        });
    }

    fn looked(&mut self, mode: Mode, result: Result<ChangeSet, String>, cx: &mut Context<Self>) {
        self.looking = false;
        if mode == self.mode {
            self.set = Some(result);
            // The tree in ridged is new: its folders are asked for again.
            self.children.clear();
            if !self.changed_only {
                let folders: Vec<String> = std::iter::once(String::new())
                    .chain(self.opened.iter().cloned())
                    .collect();
                for folder in folders {
                    self.fetch_children(folder, cx);
                }
            }
            self.rebuild();
            match self.selected.clone() {
                Some(file) => self.show_diff(file, cx),
                None => self.select_first(cx),
            }
        }
        if std::mem::take(&mut self.again) || mode != self.mode {
            self.look(cx);
        }
        cx.notify();
    }

    fn fetch_children(&mut self, folder: String, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let path = self.path.clone();
        self.host.update(cx, |h, _| {
            h.children(path, folder.clone(), move |result, cx| {
                let _ = view.update(cx, |v, cx| {
                    if let Ok(entries) = result {
                        v.children.insert(folder, entries);
                        v.rebuild();
                        cx.notify();
                    }
                });
            })
        });
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode != self.mode {
            self.mode = mode;
            self.set = None;
            self.look(cx);
            cx.notify();
        }
    }

    fn toggle_changed_only(&mut self, cx: &mut Context<Self>) {
        self.changed_only = !self.changed_only;
        if !self.changed_only {
            self.fetch_children(String::new(), cx);
        }
        self.rebuild();
        cx.notify();
    }

    fn toggle_folder(&mut self, path: String, cx: &mut Context<Self>) {
        if self.changed_only {
            if !self.closed.remove(&path) {
                self.closed.insert(path);
            }
        } else if !self.opened.remove(&path) {
            if !self.children.contains_key(&path) {
                self.fetch_children(path.clone(), cx);
            }
            self.opened.insert(path);
        }
        self.rebuild();
        cx.notify();
    }

    fn select(&mut self, file: String, cx: &mut Context<Self>) {
        self.selected = Some(file.clone());
        self.diff = None;
        self.show_diff(file, cx);
        cx.notify();
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.iter().find(|r| r.change.is_some()) {
            let path = row.path.clone();
            self.select(path, cx);
        }
    }

    /// The previous or next changed file in the tree, as drawn.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let changed: Vec<usize> = (0..self.rows.len())
            .filter(|&i| self.rows[i].change.is_some())
            .collect();
        let at = self
            .selected
            .as_ref()
            .and_then(|s| changed.iter().position(|&i| self.rows[i].path == *s));
        let next = match (at, forward) {
            (None, _) => changed.first(),
            (Some(i), true) => changed.get(i + 1),
            (Some(i), false) => i.checked_sub(1).and_then(|i| changed.get(i)),
        };
        if let Some(&row) = next {
            let path = self.rows[row].path.clone();
            self.tree_scroll.scroll_to_item(row, ScrollStrategy::Center);
            self.select(path, cx);
        }
    }

    fn show_diff(&mut self, file: String, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let wanted = file.clone();
        self.host.update(cx, |h, _| {
            h.file_diff(self.path.clone(), file, move |result, cx| {
                let _ = view.update(cx, |v, cx| {
                    if v.selected.as_deref() == Some(&wanted) {
                        let new = !matches!(&v.diff, Some(Ok(_)));
                        v.diff = Some(result);
                        if new {
                            v.diff_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    }
                });
            })
        });
    }

    /// The rows of the tree as drawn.
    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        if self.changed_only {
            let Some(Ok(set)) = &self.set else {
                self.rows = rows;
                return;
            };
            // The changed paths as nested folders.
            #[derive(Default)]
            struct Folder<'a> {
                folders: BTreeMap<&'a str, Folder<'a>>,
                files: BTreeMap<&'a str, &'a Change>,
                changed: u32,
            }
            let mut top = Folder::default();
            for file in &set.files {
                let mut at = &mut top;
                at.changed += 1;
                let mut parts: Vec<&str> = file.path.split('/').collect();
                let name = parts.pop().unwrap_or_default();
                for part in parts {
                    at = at.folders.entry(part).or_default();
                    at.changed += 1;
                }
                at.files.insert(name, &file.change);
            }
            fn walk(
                folder: &Folder,
                prefix: &str,
                depth: u16,
                closed: &HashSet<String>,
                rows: &mut Vec<Row>,
            ) {
                for (name, sub) in &folder.folders {
                    let path = format!("{prefix}{name}");
                    let open = !closed.contains(&path);
                    rows.push(Row {
                        path: path.clone(),
                        name: name.to_string(),
                        depth,
                        dir: true,
                        open,
                        change: None,
                        changed: sub.changed,
                    });
                    if open {
                        walk(sub, &format!("{path}/"), depth + 1, closed, rows);
                    }
                }
                for (name, change) in &folder.files {
                    rows.push(Row {
                        path: format!("{prefix}{name}"),
                        name: name.to_string(),
                        depth,
                        dir: false,
                        open: false,
                        change: Some((*change).clone()),
                        changed: 1,
                    });
                }
            }
            walk(&top, "", 0, &self.closed, &mut rows);
        } else {
            fn walk(view: &ChangesView, folder: &str, depth: u16, rows: &mut Vec<Row>) {
                let Some(entries) = view.children.get(folder) else {
                    return;
                };
                for entry in entries {
                    let path = match folder {
                        "" => entry.name.clone(),
                        folder => format!("{folder}/{}", entry.name),
                    };
                    let open = entry.dir && view.opened.contains(&path);
                    rows.push(Row {
                        path: path.clone(),
                        name: entry.name.clone(),
                        depth,
                        dir: entry.dir,
                        open,
                        change: entry.change.clone(),
                        changed: entry.changed,
                    });
                    if open {
                        walk(view, &path, depth + 1, rows);
                    }
                }
            }
            walk(self, "", 0, &mut rows);
        }
        self.rows = rows;
    }

    fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        match ev.keystroke.key.as_str() {
            "1" => self.set_mode(Mode::Unstaged, cx),
            "2" => self.set_mode(Mode::Uncommitted, cx),
            "3" => self.set_mode(Mode::Branch, cx),
            "c" => self.toggle_changed_only(cx),
            "up" | "k" => self.step(false, cx),
            "down" | "j" => self.step(true, cx),
            "f5" => self.look(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn tree_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let t = Theme::get(cx);
        range
            .filter_map(|i| self.rows.get(i).cloned())
            .map(|row| {
                let selected = self.selected.as_deref() == Some(row.path.as_str());
                let color = match (&row.change, row.dir) {
                    (Some(c), _) => change_color(&t, c),
                    (None, true) if row.changed > 0 => t.folder,
                    (None, true) => t.muted,
                    (None, false) => t.text,
                };
                let icon = match (row.dir, row.open) {
                    (true, true) => "▾",
                    (true, false) => "▸",
                    _ => "",
                };
                let right = match (&row.change, row.dir) {
                    // The old name, or the old folder if only that changed.
                    (Some(Change::Renamed(from)), _) => match from.rsplit_once('/') {
                        Some((folder, name)) if name == row.name => format!("← {folder}/ R"),
                        Some((_, name)) => format!("← {name} R"),
                        None => format!("← {from} R"),
                    },
                    (Some(c), _) => c.letter().to_string(),
                    (None, true) if row.changed > 0 => row.changed.to_string(),
                    _ => String::new(),
                };
                let ghost = matches!(row.change, Some(Change::Deleted));
                let (path, dir) = (row.path.clone(), row.dir);
                div()
                    .id(SharedString::from(format!("row-{}", row.path)))
                    .w_full()
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(10. + 14. * row.depth as f32))
                    .pr(px(8.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.select))
                    .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
                    .child(div().w(px(8.)).flex_none().text_color(t.faint).child(icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(color)
                            .when(ghost, |d| d.line_through().opacity(0.6))
                            .child(row.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if row.dir { t.faint } else { color })
                            .child(right),
                    )
                    .on_click(cx.listener(move |v, ev: &gpui::ClickEvent, _, cx| {
                        if dir {
                            v.toggle_folder(path.clone(), cx);
                        } else if ev.click_count() > 1 && !ghost {
                            cx.emit(OpenFile(path.clone()));
                        } else {
                            v.select(path.clone(), cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn diff_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let t = Theme::get(cx);
        let Some(Ok(lines)) = &self.diff else {
            return Vec::new();
        };
        let body: Vec<&DiffLine> = lines
            .iter()
            .filter(|l| l.kind != LineKind::Header)
            .collect();
        range
            .filter_map(|i| body.get(i).copied())
            .map(|line| {
                let number = |n: Option<u32>| {
                    div()
                        .w(px(44.))
                        .flex_none()
                        .pr(px(8.))
                        .flex()
                        .justify_end()
                        .text_color(t.faint)
                        .child(n.map(|n| n.to_string()).unwrap_or_default())
                };
                let (sign, bg, fg) = match line.kind {
                    LineKind::Added => ("+", Some(t.added_bg), t.text),
                    LineKind::Removed => ("−", Some(t.deleted_bg), t.text),
                    LineKind::Hunk => ("", None, t.muted),
                    _ => (" ", None, t.text),
                };
                div()
                    .h(px(LINE))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .font_family(mono())
                    .text_size(px(12.5))
                    .when_some(bg, |d, bg| d.bg(bg))
                    .child(number(line.old))
                    .child(number(line.new))
                    .child(
                        div()
                            .w(px(16.))
                            .flex_none()
                            .text_color(match line.kind {
                                LineKind::Added => t.added,
                                LineKind::Removed => t.deleted,
                                _ => t.faint,
                            })
                            .child(sign),
                    )
                    .child(div().text_color(fg).child(line.text.replace('\t', "    ")))
                    .into_any_element()
            })
            .collect()
    }

    fn mode_bar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut seg = div()
            .flex_none()
            .flex()
            .border_1()
            .border_color(t.border)
            .rounded(px(6.))
            .overflow_hidden();
        for (i, mode) in Mode::ALL.into_iter().enumerate() {
            let on = mode == self.mode;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("mode-{i}")))
                    .px(px(10.))
                    .py(px(3.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(i > 0, |d| d.border_l_1().border_color(t.border))
                    .text_color(if on { t.bright } else { t.muted })
                    .when(on, |d| d.bg(t.select))
                    .when(!on, |d| d.hover(|s| s.bg(t.hover).text_color(t.text)))
                    .on_click(cx.listener(move |v, _, _, cx| v.set_mode(mode, cx)))
                    .child(mode.name()),
            );
        }
        let summary = match &self.set {
            None => div().text_color(t.muted).child("Looking…"),
            Some(Err(e)) => div().text_color(t.error).truncate().child(e.clone()),
            Some(Ok(set)) => {
                let (add, del) = set
                    .files
                    .iter()
                    .filter_map(|f| f.lines)
                    .fold((0, 0), |(a, d), (fa, fd)| (a + fa, d + fd));
                let files = match set.files.len() {
                    1 => "1 file".to_string(),
                    n => format!("{n} files"),
                };
                div()
                    .flex()
                    .gap(px(6.))
                    .min_w_0()
                    .truncate()
                    .text_color(t.muted)
                    .child(files)
                    .child(div().text_color(t.added).child(format!("+{add}")))
                    .child(div().text_color(t.deleted).child(format!("−{del}")))
                    .child(format!("against {}", set.against))
            }
        };
        div()
            .h(px(38.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .border_b_1()
            .border_color(t.border)
            .text_size(px(12.))
            .child(seg)
            .child(summary)
            .child(div().flex_1())
            .child(
                div()
                    .id("changed-only")
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_color(t.muted)
                    .on_click(cx.listener(|v, _, _, cx| v.toggle_changed_only(cx)))
                    .child(
                        div()
                            .size(px(12.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(if self.changed_only { t.accent } else { t.muted })
                            .when(self.changed_only, |d| d.bg(t.accent)),
                    )
                    .child("Changed only"),
            )
    }

    fn diff_header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let file = self.selected.clone().unwrap_or_default();
        let changed = match &self.set {
            Some(Ok(set)) => set.files.iter().find(|f| f.path == file).cloned(),
            _ => None,
        };
        let open = file.clone();
        let deleted = changed
            .as_ref()
            .is_some_and(|c| c.change == Change::Deleted);
        div()
            .h(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .font_weight(FontWeight::SEMIBOLD)
            .children(changed.as_ref().map(|c| {
                div()
                    .text_color(change_color(t, &c.change))
                    .child(c.change.letter())
            }))
            .child(div().min_w_0().truncate().text_color(t.bright).child(file))
            .child(div().flex_1())
            .children(changed.and_then(|c| c.lines).map(|(a, d)| {
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().text_color(t.added).child(format!("+{a}")))
                    .child(div().text_color(t.deleted).child(format!("−{d}")))
            }))
            .when(!deleted, |d| {
                d.child(
                    div()
                        .id("open-file")
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.muted)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.bright))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenFile(open.clone()))))
                        .child("Open ›"),
                )
            })
    }
}

impl Render for ChangesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let diff: gpui::AnyElement = match (&self.selected, &self.diff) {
            (None, _) => placeholder(
                &t,
                match &self.set {
                    Some(Ok(set)) if set.files.is_empty() => {
                        format!("No changes in {} mode.", self.mode.name())
                    }
                    _ => String::new(),
                },
            ),
            (Some(_), None) => placeholder(&t, String::new()),
            (Some(_), Some(Err(e))) => placeholder(&t, e.clone()),
            (Some(file), Some(Ok(lines))) => {
                let deleted = matches!(
                    &self.set,
                    Some(Ok(set)) if set.files.iter().any(|f| f.path == *file && f.change == Change::Deleted)
                );
                let count = lines.iter().filter(|l| l.kind != LineKind::Header).count();
                if count == 0 {
                    placeholder(
                        &t,
                        match deleted {
                            true => "Deleted.".into(),
                            false => format!("No changes in {} mode.", self.mode.name()),
                        },
                    )
                } else {
                    // As wide as its widest line, scrolling sideways.
                    let widest = (lines.iter().filter(|l| l.kind != LineKind::Header))
                        .enumerate()
                        .max_by_key(|(_, l)| l.text.len())
                        .map(|(i, _)| i);
                    uniform_list(
                        "diff",
                        count,
                        cx.processor(|v, range, _, cx| v.diff_rows(range, cx)),
                    )
                    .with_horizontal_sizing_behavior(
                        gpui::ListHorizontalSizingBehavior::Unconstrained,
                    )
                    .with_width_from_item(widest)
                    .track_scroll(&self.diff_scroll)
                    .flex_1()
                    .into_any_element()
                }
            }
        };
        div()
            .id("changes")
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|v, _, window, cx| {
                    window.focus(&v.focus, cx);
                }),
            )
            .child(self.mode_bar(&t, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .w(gpui::relative(0.34))
                            .min_w(px(160.))
                            .max_w(px(300.))
                            .flex_none()
                            .border_r_1()
                            .border_color(t.border)
                            .py(px(4.))
                            .child(
                                uniform_list(
                                    "tree",
                                    self.rows.len(),
                                    cx.processor(|v, range, _, cx| v.tree_rows(range, cx)),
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
                            .when(self.selected.is_some(), |d| {
                                d.child(self.diff_header(&t, cx))
                            })
                            .child(diff),
                    ),
            )
    }
}

fn placeholder(t: &Theme, text: String) -> gpui::AnyElement {
    div()
        .p(px(16.))
        .text_color(t.muted)
        .child(text)
        .into_any_element()
}

fn change_color(t: &Theme, change: &Change) -> gpui::Hsla {
    match change {
        Change::Added => t.added,
        Change::Modified => t.modified,
        Change::Deleted => t.deleted,
        Change::Renamed(_) => t.renamed,
    }
}

/// The terminal's font, for diffs: `RIDGE_FONT`, else a common monospace.
pub fn mono() -> SharedString {
    std::env::var("RIDGE_FONT")
        .unwrap_or_else(|_| "JetBrainsMono Nerd Font".into())
        .into()
}
