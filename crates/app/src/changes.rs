//! A run's files tab: the three modes, the tree with each mode's changes on
//! it, or every file, as the sixth spike settled, and under it the files
//! open. The file shown is its diff, or the file itself in the editor with
//! its changed lines marked in the gutter. The tree lives in `ridged`; this
//! asks for a mode's changed paths, and for a folder's entries as it opens
//! when every file is shown.

use crate::clipped::{self, Clipped};
use crate::file::{FileView, PageEngine, ShownAs, Spot};
use crate::host::Host;
use crate::menu::{context_item, context_menu, icon};
use crate::new_file::{self, Refused};
use crate::shortcuts::{Id, Keys, Place as KeyPlace};
use crate::split::{self, OpenEdge, Sizes, TreeEdge};
use crate::state;
use crate::theme::Theme;
use gpui::{
    App, ClickEvent, Context, DragMoveEvent, Entity, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Point, ScrollHandle, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, anchored, deferred, div, prelude::*, px, uniform_list,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::tooltip::Tooltip;
use proto::{Change, ChangeSet, DiffLine, LineKind, Mode, TreeEntry};
use std::collections::{BTreeMap, HashMap, HashSet};

const ROW: f32 = 22.;
const LINE: f32 = 19.;
/// A section's header, and the shown file's, beside it.
const HEADER: f32 = 30.;
/// The tree's width until dragged: a share of the tab, kept between these.
const TREE_SHARE: f32 = 0.34;
const TREE_MIN: f32 = 220.;
const TREE_MAX: f32 = 320.;
/// The least the shown file is left when the tree is dragged wider.
const PANE_MIN: f32 = 240.;

pub struct ChangesView {
    host: Entity<Host>,
    /// The checkout or worktree, on the host.
    path: String,
    mode: Mode,
    /// The mode `set` is from: until a look in a new mode is back, the last
    /// mode's set stays on screen.
    set_mode: Mode,
    /// The pull request's base, which Branch mode compares with when known.
    base: Option<String>,
    /// The tree has the mode's changed files only, rather than every file.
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
    open_scroll: ScrollHandle,
    diff_scroll: UniformListScrollHandle,
    /// A look is under way; `again` asks for another after it, as the
    /// worktree changed meanwhile.
    looking: bool,
    again: bool,
    /// The files open, in the order opened.
    open: Vec<Opened>,
    /// The shown changed file as its diff (true) or itself, where it was
    /// switched from what the tree's mode shows.
    as_diff: Option<bool>,
    open_folded: bool,
    tree_folded: bool,
    /// A file's or a folder's menu, from a right click, and where.
    menu: Option<(Menu, Point<Pixels>)>,
    /// A new file being named, in the tree.
    naming: Option<Naming>,
    /// Focus the shown file's editor once it is made.
    focus_file: bool,
    /// A file was shown: the first changed one is shown only until then, so
    /// closing every file leaves none shown.
    picked: bool,
    /// The file shown is the first changed one, shown for the user rather
    /// than by them: a new base picks again.
    first_shown: bool,
    /// Where in a file to go once its editor is made.
    go_to: Option<(String, Spot)>,
}

/// What the files tab asks of the window, by a file's path in the worktree.
pub enum FilesEvent {
    /// Open the file in a tab of its own.
    OpenInTab(String),
    /// Close the open file, whose unsaved edits would go, once agreed to.
    AskClose(String),
}

impl gpui::EventEmitter<FilesEvent> for ChangesView {}

/// A file in the open list, with its editor once shown.
struct Opened {
    path: String,
    view: Option<Entity<FileView>>,
    /// Shown by one click, and replaced by the next: a double click or an
    /// edit keeps it.
    preview: bool,
    _edits: Option<gpui::Subscription>,
}

/// What a right click was on.
#[derive(Clone)]
enum Menu {
    /// A file, in the tree or the open list, by its path.
    File(String),
    /// A folder in the tree, by its path; "" for the tree's empty space,
    /// which is the worktree's top.
    Folder(String),
}

/// A new file's name, typed in a field in the tree, under the folder it's
/// typed in, or at the top for the worktree's root.
struct Naming {
    /// The folder, from the worktree's root; "" for the root.
    folder: String,
    input: Entity<InputState>,
    /// What's under the field: the path Enter makes, or why it won't.
    note: Result<String, String>,
    /// Being made on the host.
    making: bool,
    _heard: gpui::Subscription,
}

/// A row of the tree: a file or folder, or the new file's field and the
/// note under it.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Entry,
    Field,
    Note,
}

#[derive(Clone)]
struct Row {
    kind: Kind,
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
        Host::watch(&host, path.clone(), cx, |v, cx| v.look(cx));
        let mut this = Self {
            host,
            path,
            mode: Mode::Branch,
            set_mode: Mode::Branch,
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
            open_scroll: ScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            looking: false,
            again: false,
            open: Vec::new(),
            as_diff: None,
            open_folded: false,
            tree_folded: false,
            menu: None,
            naming: None,
            focus_file: false,
            picked: false,
            first_shown: false,
            go_to: None,
        };
        this.look(cx);
        this
    }

    /// The files open, the one shown and whether every file is in the tree:
    /// for the state file.
    pub fn saved(&self) -> (Vec<String>, Option<String>, bool) {
        let open = (self.open.iter())
            .filter(|o| !o.preview)
            .map(|o| o.path.clone())
            .collect();
        (open, self.selected.clone(), !self.changed_only)
    }

    /// As it was saved: the files open, the one shown, and the tree's mode.
    pub fn restore(
        &mut self,
        open: Vec<String>,
        shown: Option<String>,
        all_files: bool,
        cx: &mut Context<Self>,
    ) {
        self.changed_only = !all_files;
        self.open = (open.into_iter())
            .map(|path| Opened {
                path,
                view: None,
                preview: false,
                _edits: None,
            })
            .collect();
        if let Some(file) = shown {
            self.show_file(file, false, cx);
        }
    }

    /// Opens a file and shows it, kept in the open list, at a line and
    /// column if given: a link followed, or a file its agent opens.
    pub fn open_file(&mut self, file: String, at: Option<Spot>, cx: &mut Context<Self>) {
        self.show_file(file.clone(), true, cx);
        self.as_diff = Some(false);
        let Some(spot) = at else { return };
        let view = (self.open.iter().find(|o| o.path == file)).and_then(|o| o.view.clone());
        match view {
            Some(view) => view.update(cx, |v, cx| v.go_to(spot, cx)),
            None => self.go_to = Some((file, spot)),
        }
    }

    /// What an open file is shown as, when not as its diff.
    pub fn shown_as(&self, file: &str, cx: &App) -> ShownAs {
        let view = (self.open.iter().find(|o| o.path == file)).and_then(|o| o.view.as_ref());
        view.map_or_else(|| ShownAs::at_first(file), |v| v.read(cx).shown_as())
    }

    /// The open files' editors, made so far.
    pub fn file_views(&self) -> impl Iterator<Item = &Entity<FileView>> {
        self.open.iter().filter_map(|o| o.view.as_ref())
    }

    /// The open files, by their paths in the worktree.
    pub fn open_paths(&self) -> impl Iterator<Item = &str> {
        self.open.iter().map(|o| o.path.as_str())
    }

    /// The names of the open files with unsaved edits.
    pub fn unsaved(&self, cx: &App) -> Vec<String> {
        (self.open.iter())
            .filter(|o| self.opened_dirty(o, cx))
            .map(|o| o.path.rsplit('/').next().unwrap_or(&o.path).to_string())
            .collect()
    }

    /// Drops the rendered pages of the open files not on screen; `shown` is
    /// whether the tab is.
    pub fn discard_pages(&mut self, shown: bool, cx: &mut App) {
        let on = (shown && self.shows_file())
            .then(|| self.selected.clone())
            .flatten();
        for o in &self.open {
            if let Some(v) = o.view.as_ref().filter(|_| on.as_ref() != Some(&o.path)) {
                v.update(cx, |v, cx| v.discard_page(cx));
            }
        }
    }

    /// Shows `file`, and puts it in the open list: kept, or as the file
    /// previewed, which the next one shown replaces. A deleted file has
    /// nothing to open.
    fn show_file(&mut self, file: String, keep: bool, cx: &mut Context<Self>) {
        if !matches!(self.change_of(&file), Some(Change::Deleted)) {
            match self.open.iter().position(|o| o.path == file) {
                Some(i) => self.open[i].preview &= !keep,
                None => {
                    let entry = Opened {
                        path: file.clone(),
                        view: None,
                        preview: !keep,
                        _edits: None,
                    };
                    // A preview with edits kept from before a quit stays.
                    let preview =
                        (self.open.iter()).position(|o| o.preview && !self.opened_dirty(o, cx));
                    match preview {
                        Some(i) => self.open[i] = entry,
                        None => self.open.push(entry),
                    }
                }
            }
        }
        if self.selected.as_ref() != Some(&file) {
            self.select(file, cx);
        }
        cx.notify();
    }

    /// Closes an open file. One with unsaved edits is asked about first,
    /// unless `force`, and its edits go.
    pub fn close_file(&mut self, file: &str, force: bool, cx: &mut Context<Self>) {
        let Some(i) = self.open.iter().position(|o| o.path == file) else {
            return;
        };
        if !force && self.opened_dirty(&self.open[i], cx) {
            cx.emit(FilesEvent::AskClose(file.to_string()));
            return;
        }
        let gone = self.open.remove(i);
        match gone.view {
            Some(v) => v.update(cx, |v, _| v.forget_unsaved()),
            None => state::forget_unsaved(&self.unsaved_key(file, cx)),
        }
        if self.selected.as_deref() == Some(file) {
            match self
                .open
                .get(i)
                .or(i.checked_sub(1).and_then(|i| self.open.get(i)))
            {
                Some(next) => {
                    let next = next.path.clone();
                    self.select(next, cx);
                }
                None => {
                    self.selected = None;
                    self.diff = None;
                }
            }
        }
        cx.notify();
    }

    /// An open file's view was saved as the worktree's file at `path`, or
    /// outside the worktree for None: it's open by that name, or, outside,
    /// it leaves the list for a tab of its own. Whether it was held here,
    /// and if so whether it stays.
    pub fn saved_as(
        &mut self,
        view: &Entity<FileView>,
        path: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let i = self
            .open
            .iter()
            .position(|o| o.view.as_ref() == Some(view))?;
        let shown = self.selected.as_deref() == Some(self.open[i].path.as_str());
        let Some(path) = path else {
            self.open.remove(i);
            if shown {
                match self
                    .open
                    .get(i)
                    .or(i.checked_sub(1).and_then(|i| self.open.get(i)))
                {
                    Some(next) => {
                        let next = next.path.clone();
                        self.select(next, cx);
                    }
                    None => {
                        self.selected = None;
                        self.diff = None;
                    }
                }
            }
            cx.notify();
            return Some(false);
        };
        // The file saved over was open too: this one takes its place.
        self.open
            .retain(|o| o.path != path || o.view.as_ref() == Some(view));
        if let Some(o) = self.open.iter_mut().find(|o| o.view.as_ref() == Some(view)) {
            o.path = path.clone();
            o.preview = false;
        }
        if shown {
            self.select(path, cx);
            self.as_diff = Some(false);
        }
        self.look(cx);
        cx.notify();
        Some(true)
    }

    fn unsaved_key(&self, file: &str, cx: &App) -> String {
        let target = self.host.read(cx).target.to_string();
        state::unsaved_key(&target, &format!("{}/{file}", self.path))
    }

    /// Has unsaved edits: in its editor, or kept from before a quit for a
    /// file not shown since.
    fn opened_dirty(&self, o: &Opened, cx: &App) -> bool {
        match &o.view {
            Some(v) => v.read(cx).dirty(),
            None => state::has_unsaved(&self.unsaved_key(&o.path, cx)),
        }
    }

    fn change_of(&self, file: &str) -> Option<&Change> {
        match &self.set {
            Some(Ok(set)) => set.files.iter().find(|f| f.path == file).map(|f| &f.change),
            _ => None,
        }
    }

    /// The shown file is in the editor, rather than its diff.
    fn shows_file(&self) -> bool {
        let Some(file) = &self.selected else {
            return false;
        };
        shows_as_file(self.change_of(file), self.as_diff, self.changed_only)
    }

    /// What it shows, for the agent: the file, or its diff and what against,
    /// with the lines on screen.
    pub fn viewing(&self, cx: &App) -> String {
        let Some(file) = &self.selected else {
            return "The files tab, with no file shown.".into();
        };
        if self.shows_file() {
            let view = (self.open.iter().find(|o| &o.path == file)).and_then(|o| o.view.as_ref());
            return match view {
                Some(view) => format!("The files tab, showing {}", view.read(cx).viewing(cx)),
                None => format!("The files tab, showing the file {file} in {}", self.path),
            };
        }
        let against = match self.set_mode {
            Mode::Unstaged => "the index: changes not staged".to_string(),
            Mode::Uncommitted => "HEAD: changes not committed".to_string(),
            Mode::Branch => match &self.base {
                Some(base) => format!("where it branched from {base}"),
                None => "where it branched from the default branch".to_string(),
            },
        };
        let mut out = format!(
            "The files tab, showing the diff of {file} in {}, against {against}",
            self.path
        );
        let Some(Ok(lines)) = &self.diff else {
            return out;
        };
        let rows: Vec<&DiffLine> = (lines.iter())
            .filter(|l| l.kind != LineKind::Header)
            .collect();
        let state = self.diff_scroll.0.borrow();
        let top = (f32::from(-state.base_handle.offset().y) / LINE).max(0.) as usize;
        let height = f32::from(state.base_handle.bounds().size.height);
        let shown = match (height / LINE).ceil() as usize {
            0 => 60,
            n => n,
        };
        let (top, end) = (top.min(rows.len()), (top + shown).min(rows.len()));
        out.push_str(&format!(
            "\nRows {}–{end} of its {} on screen (old and new line numbers, then the line):",
            top + 1,
            rows.len()
        ));
        let number = |n: Option<u32>| n.map_or(String::new(), |n| n.to_string());
        for line in &rows[top..end] {
            let sign = match line.kind {
                LineKind::Added => "+",
                LineKind::Removed => "-",
                LineKind::Hunk => "",
                _ => " ",
            };
            out.push_str(&format!(
                "\n{:>5} {:>5} {sign}{}",
                number(line.old),
                number(line.new),
                line.text
            ));
        }
        out
    }

    /// The shown file's editor, made if it isn't.
    fn file_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<FileView>> {
        let file = self.selected.clone()?;
        let i = self.open.iter().position(|o| o.path == file)?;
        if self.open[i].view.is_none() {
            let (host, root) = (self.host.clone(), self.path.clone());
            let engine = cx.global::<PageEngine>().0.clone();
            let full = format!("{root}/{file}");
            let view = cx.new(|cx| FileView::new(host, engine, Some(root), full, window, cx));
            if let Some((_, spot)) = self.go_to.take_if(|(f, _)| *f == file) {
                view.update(cx, |v, cx| v.go_to(spot, cx));
            }
            // An edit keeps a previewed file open; and its dot shows.
            let edits = cx.observe(&view, move |this, view, cx| {
                if view.read(cx).dirty()
                    && let Some(o) = this.open.iter_mut().find(|o| o.path == file)
                {
                    o.preview = false;
                }
                cx.notify();
            });
            self.open[i].view = Some(view);
            self.open[i]._edits = Some(edits);
            self.mark(cx);
        }
        self.open[i].view.clone()
    }

    /// Marks the shown file's changed lines in its editor's gutter, from its
    /// diff.
    fn mark(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(lines)) = &self.diff else {
            return;
        };
        let view = (self.selected.as_ref())
            .and_then(|file| self.open.iter().find(|o| o.path == *file))
            .and_then(|o| o.view.clone());
        if let Some(view) = view {
            let t = Theme::get(cx);
            let lines = (marks(lines).into_iter())
                .map(|(lines, mark)| {
                    let color = match mark {
                        Mark::Added => t.added,
                        Mark::Modified => t.modified,
                        Mark::Deleted => t.deleted,
                    };
                    (lines, color)
                })
                .collect();
            view.update(cx, |v, cx| v.mark_lines(lines, cx));
        }
    }

    /// How many files changed in the mode shown, once known: for the tab.
    pub fn count(&self) -> Option<usize> {
        match &self.set {
            Some(Ok(set)) => Some(set.files.len()),
            _ => None,
        }
    }

    /// Sets the branch Branch mode compares with: the pull request's base,
    /// or the branch below in its stack. A file shown only as the first
    /// changed one may not be changed against the new base: the first is
    /// picked again.
    pub fn set_base(&mut self, base: Option<String>, cx: &mut Context<Self>) {
        if self.base != base {
            self.base = base;
            // Unless it was kept since, by an edit or a double click.
            let previewed = (self.selected.as_ref())
                .is_some_and(|file| self.open.iter().any(|o| o.preview && o.path == *file));
            if std::mem::take(&mut self.first_shown) && previewed {
                if let Some(file) = self.selected.take() {
                    self.open.retain(|o| !(o.preview && o.path == file));
                }
                self.picked = false;
                self.diff = None;
            }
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
        let asked = base.clone();
        self.host.update(cx, |h, _| {
            h.changes(self.path.clone(), mode, asked, move |result, cx| {
                let _ = view.update(cx, |v, cx| v.looked(mode, base, result, cx));
            })
        });
    }

    /// A look's answer, for the mode and base it asked with: one for a mode
    /// or base no longer wanted is dropped, and the look asked again, so a
    /// file isn't picked from changes against the wrong base.
    fn looked(
        &mut self,
        mode: Mode,
        base: Option<String>,
        result: Result<ChangeSet, String>,
        cx: &mut Context<Self>,
    ) {
        self.looking = false;
        let stale = mode != self.mode || (mode == Mode::Branch && base != self.base);
        if !stale {
            self.set = Some(result);
            self.set_mode = mode;
            // The tree in ridged is new: the folders shown are asked for
            // again, and stay on screen as they were until they're back, so
            // the tree doesn't blank. The rest are asked for when opened.
            if self.changed_only {
                self.children.clear();
            } else {
                let shown = self.shown_folders();
                self.children.retain(|folder, _| shown.contains(folder));
                for folder in shown {
                    self.fetch_children(folder, cx);
                }
            }
            self.rebuild();
            match self.selected.clone() {
                Some(file) => self.show_diff(file, cx),
                None if !self.picked => self.select_first(cx),
                None => {}
            }
        }
        if std::mem::take(&mut self.again) || stale {
            self.look(cx);
        }
        cx.notify();
    }

    /// The folders whose entries show with every file in the tree: the top,
    /// and each one opened.
    fn shown_folders(&self) -> Vec<String> {
        std::iter::once(String::new())
            .chain(self.opened.iter().cloned())
            .collect()
    }

    fn fetch_children(&mut self, folder: String, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let path = self.path.clone();
        self.host.update(cx, |h, _| {
            h.children(path, folder.clone(), move |result, cx| {
                let _ = view.update(cx, |v, cx| {
                    match result {
                        Ok(entries) => v.children.insert(folder, entries),
                        // Gone since: its old entries go too.
                        Err(_) => v.children.remove(&folder),
                    };
                    v.rebuild();
                    cx.notify();
                });
            })
        });
    }

    /// Looks again in `mode`; the last mode's changes stay on screen until
    /// the look is back.
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode != self.mode {
            self.mode = mode;
            self.look(cx);
            cx.notify();
        }
    }

    /// Between the mode's changed files and every file. Every file's
    /// folders, opened before, open again as they were, each asked for if
    /// a look since has dropped it.
    fn toggle_changed_only(&mut self, cx: &mut Context<Self>) {
        self.changed_only = !self.changed_only;
        if !self.changed_only {
            for folder in self.shown_folders() {
                if !self.children.contains_key(&folder) {
                    self.fetch_children(folder, cx);
                }
            }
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
        self.picked = true;
        self.first_shown = false;
        self.as_diff = None;
        self.diff = None;
        self.show_diff(file, cx);
        cx.notify();
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.iter().find(|r| r.change.is_some()) {
            let path = row.path.clone();
            self.show_file(path, false, cx);
            self.first_shown = true;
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
            self.show_file(path, false, cx);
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
                        v.mark(cx);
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
                        kind: Kind::Entry,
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
                        kind: Kind::Entry,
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
                        kind: Kind::Entry,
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
        // The new file's field, and its note: first in the folder it's
        // typed in, or at the top.
        if let Some(naming) = &self.naming {
            let (at, depth) = match naming.folder.as_str() {
                "" => (0, 0),
                folder => match rows.iter().position(|r| r.dir && r.path == folder) {
                    Some(i) => (i + 1, rows[i].depth + 1),
                    None => (0, 0),
                },
            };
            for (i, kind) in [Kind::Field, Kind::Note].into_iter().enumerate() {
                rows.insert(
                    at + i,
                    Row {
                        kind,
                        path: String::new(),
                        name: String::new(),
                        depth,
                        dir: false,
                        open: false,
                        change: None,
                        changed: 0,
                    },
                );
            }
        }
        self.rows = rows;
    }

    /// Opens the field for a new file's name in `folder`, "" for the root,
    /// with `start` in it, selected, to type over or after.
    fn start_naming(
        &mut self,
        folder: String,
        start: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.tree_folded = false;
        // Its folder opens, to type in it.
        if !folder.is_empty() {
            if self.changed_only {
                self.closed.remove(&folder);
            } else if self.opened.insert(folder.clone()) && !self.children.contains_key(&folder) {
                self.fetch_children(folder.clone(), cx);
            }
        }
        let input = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder("A name, or a path such as docs/notes.md");
            state.set_value(start.clone(), window, cx);
            if !start.is_empty() {
                state.select_all(window, cx);
            }
            state
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        let heard = cx.subscribe(&input, |v, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                v.judge_name(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => v.make_new_file(cx),
            _ => {}
        });
        self.naming = Some(Naming {
            folder,
            input,
            note: Ok(String::new()),
            making: false,
            _heard: heard,
        });
        self.judge_name(cx);
        self.rebuild();
        if let Some(i) = self.rows.iter().position(|r| r.kind == Kind::Field) {
            self.tree_scroll.scroll_to_item(i, ScrollStrategy::Top);
        }
        cx.notify();
    }

    /// The new file's path from what's typed, or why it won't do.
    fn typed_new_file(&self, cx: &App) -> Option<Result<String, Refused>> {
        let naming = self.naming.as_ref()?;
        let typed = naming.input.read(cx).value().to_string();
        Some(new_file::typed_path(&naming.folder, &typed).and_then(
            |path| match self.is_there(&path) {
                true => Err(Refused::There(path)),
                false => Ok(path),
            },
        ))
    }

    /// Puts under the field what Enter would make, or why it won't.
    fn judge_name(&mut self, cx: &mut Context<Self>) {
        let Some(judged) = self.typed_new_file(cx) else {
            return;
        };
        if let Some(naming) = &mut self.naming {
            naming.note = match judged {
                Ok(path) => Ok(path),
                // Nothing typed yet is no trouble: the note says what to type.
                Err(Refused::Empty) => Ok(String::new()),
                Err(refused) => Err(refused.says()),
            };
        }
    }

    /// Whether the tree knows a file or folder at `path`: a changed one, or
    /// one listed in a folder opened. Any other is found by `ridged`, which
    /// makes a file only where there's none.
    fn is_there(&self, path: &str) -> bool {
        let changed = match &self.set {
            Some(Ok(set)) => set.files.iter().any(|f| {
                f.change != Change::Deleted
                    && (f.path == path || f.path.starts_with(&format!("{path}/")))
            }),
            _ => false,
        };
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let listed = (self.children.get(folder).into_iter().flatten())
            .any(|e| e.name == name && e.change != Some(Change::Deleted));
        changed || listed
    }

    /// Makes the file named on the host, empty, then opens it, kept, with
    /// the keys in its editor.
    fn make_new_file(&mut self, cx: &mut Context<Self>) {
        let Some(judged) = self.typed_new_file(cx) else {
            return;
        };
        let Some(naming) = self.naming.as_mut().filter(|n| !n.making) else {
            return;
        };
        let path = match judged {
            Ok(path) => path,
            Err(refused) => {
                naming.note = Err(refused.says());
                cx.notify();
                return;
            }
        };
        naming.making = true;
        let full = format!("{}/{path}", self.path);
        let view = cx.entity().downgrade();
        self.host.update(cx, |h, _| {
            h.create_file(full, String::new(), false, move |result, cx| {
                let _ = view.update(cx, |v, cx| v.new_file_made(path, result, cx));
            })
        });
        cx.notify();
    }

    /// The new file is made: it opens, kept, its editor taking the keys,
    /// and the tree looks again to show it.
    fn new_file_made(&mut self, path: String, result: Result<u64, String>, cx: &mut Context<Self>) {
        match result {
            Ok(_) => {
                self.naming = None;
                self.look(cx);
                self.open_file(path, None, cx);
                self.focus_file = true;
            }
            Err(e) => {
                if let Some(naming) = &mut self.naming {
                    naming.making = false;
                    naming.note = Err(e);
                }
            }
        }
        self.rebuild();
        cx.notify();
    }

    /// Drops the new file's field, the keys going back to the tree.
    fn cancel_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.take().is_some() {
            self.rebuild();
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// A file clicked, in the tree or the open list: shown, or with a double
    /// click kept open and shown in its editor, which takes the keys.
    fn click_file(&mut self, file: String, double: bool, cx: &mut Context<Self>) {
        self.show_file(file, double, cx);
        if double {
            self.as_diff = Some(false);
            self.focus_file = true;
        }
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The tree's keys, not those typed in a file's editor.
        if !self.focus.is_focused(window) {
            return;
        }
        let m = ev.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.shift && !m.platform;
        if plain && ev.keystroke.key == "escape" && self.menu.take().is_some() {
            cx.notify();
            cx.stop_propagation();
            return;
        }
        let keys = cx.global::<Keys>();
        match keys.find(KeyPlace::FilesTab, &ev.keystroke) {
            Some(Id::Unstaged) => self.set_mode(Mode::Unstaged, cx),
            Some(Id::Uncommitted) => self.set_mode(Mode::Uncommitted, cx),
            Some(Id::Branch) => self.set_mode(Mode::Branch, cx),
            Some(Id::ChangedOnly) => self.toggle_changed_only(cx),
            Some(Id::PreviousFile) => self.step(false, cx),
            Some(Id::NextFile) => self.step(true, cx),
            Some(Id::Refresh) => self.look(cx),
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
                match row.kind {
                    Kind::Field => return self.name_field(&t, row.depth, cx),
                    Kind::Note => return self.name_note(&t, row.depth),
                    Kind::Entry => {}
                }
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
                let name = Clipped::new(row.name.clone());
                div()
                    .id(SharedString::from(format!("row-{}", row.path)))
                    .tooltip(name.tooltip())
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
                        name.text()
                            .flex_1()
                            .text_color(color)
                            .when(ghost, |d| d.line_through().opacity(0.6)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if row.dir { t.faint } else { color })
                            .child(right),
                    )
                    .on_click({
                        let path = path.clone();
                        cx.listener(move |v, ev: &ClickEvent, _, cx| {
                            if dir {
                                v.toggle_folder(path.clone(), cx);
                            } else {
                                v.click_file(path.clone(), ev.click_count() > 1, cx);
                            }
                        })
                    })
                    .when(!ghost, |d| {
                        d.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
                                // Its own, not the empty space's under it.
                                cx.stop_propagation();
                                let on = match dir {
                                    true => Menu::Folder(path.clone()),
                                    false => Menu::File(path.clone()),
                                };
                                v.menu = Some((on, ev.position));
                                cx.notify();
                            }),
                        )
                    })
                    .into_any_element()
            })
            .collect()
    }

    /// The new file's field, in the tree: Enter makes the file, Esc drops
    /// the field.
    fn name_field(&self, t: &Theme, depth: u16, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(naming) = &self.naming else {
            return div().into_any_element();
        };
        div()
            .id("new-file-field")
            .w_full()
            .h(px(ROW))
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(10. + 14. * depth as f32))
            .pr(px(8.))
            .child(div().w(px(8.)).flex_none().text_color(t.faint).child("+"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(ROW - 2.))
                    .flex()
                    .items_center()
                    .px(px(5.))
                    .bg(t.bg)
                    .border_1()
                    .border_color(match naming.note {
                        Ok(_) => t.accent,
                        Err(_) => t.error,
                    })
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .text_color(t.bright)
                    .child(
                        Input::new(&naming.input)
                            .appearance(false)
                            .px_0()
                            .flex_1()
                            .min_w_0(),
                    ),
            )
            // A click in it stays in it, rather than taking the keys to the
            // tree.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|v, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    v.cancel_naming(window, cx);
                }
            }))
            .into_any_element()
    }

    /// The line under the new file's field: what Enter makes, or why it
    /// won't.
    fn name_note(&self, t: &Theme, depth: u16) -> gpui::AnyElement {
        let Some(naming) = &self.naming else {
            return div().into_any_element();
        };
        let (text, color) = match &naming.note {
            _ if naming.making => ("Making it…".to_string(), t.muted),
            Ok(path) if path.is_empty() => (Refused::Empty.says(), t.muted),
            Ok(path) => (format!("Enter makes {path} · Esc cancels"), t.muted),
            Err(why) => (why.clone(), t.error),
        };
        let text = Clipped::new(text);
        div()
            .id("new-file-note")
            .tooltip(text.tooltip())
            .w_full()
            .h(px(ROW))
            .flex()
            .items_center()
            .pl(px(24. + 14. * depth as f32))
            .pr(px(8.))
            .text_size(px(11.5))
            .child(text.text().flex_1().text_color(color))
            .into_any_element()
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
                    .font_family(crate::theme::mono())
                    .font_features(gpui::FontFeatures::disable_ligatures())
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

    /// Under the tree's header: the three modes, which decide what's
    /// changed in both of the tree's, and what the mode shown has changed.
    fn mode_rows(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut seg = div()
            .flex()
            .border_1()
            .border_color(t.border)
            .rounded(px(5.))
            .overflow_hidden();
        for (i, mode) in Mode::ALL.into_iter().enumerate() {
            let on = mode == self.mode;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("mode-{i}")))
                    .flex_1()
                    .flex()
                    .justify_center()
                    .py(px(2.))
                    .cursor_pointer()
                    .when(i > 0, |d| d.border_l_1().border_color(t.border))
                    .text_color(if on { t.bright } else { t.muted })
                    .when(on, |d| d.bg(t.select))
                    .when(!on, |d| d.hover(|s| s.bg(t.hover).text_color(t.text)))
                    .on_click(cx.listener(move |v, _, _, cx| v.set_mode(mode, cx)))
                    .child(mode.name()),
            );
        }
        let item = || div().mr(px(6.));
        let summary = match &self.set {
            Some(Err(e)) if self.set_mode == self.mode => Clipped::new(e.clone())
                .el("set-error")
                .text_color(t.error)
                .into_any_element(),
            Some(Ok(set)) if self.set_mode == self.mode => {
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
                    .flex_wrap()
                    .text_color(t.muted)
                    .child(item().child(files))
                    .child(item().text_color(t.added).child(format!("+{add}")))
                    .child(item().text_color(t.deleted).child(format!("−{del}")))
                    .child(item().child(format!("against {}", set.against)))
                    .into_any_element()
            }
            _ => div()
                .text_color(t.muted)
                .child("Looking…")
                .into_any_element(),
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(5.))
            .px(px(8.))
            .py(px(6.))
            .border_b_1()
            .border_color(t.border)
            .text_size(px(11.5))
            .child(seg)
            .child(summary)
    }

    fn diff_header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let file = self.selected.clone().unwrap_or_default();
        let changed = match &self.set {
            Some(Ok(set)) => set.files.iter().find(|f| f.path == file).cloned(),
            _ => None,
        };
        let switchable = changed.as_ref().is_some_and(|c| switches(&c.change));
        let dirty = (self.open.iter())
            .find(|o| o.path == file)
            .is_some_and(|o| self.opened_dirty(o, cx));
        let showing_diff = !self.shows_file();
        div()
            .h(px(HEADER))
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
            .child(Clipped::new(file).el("diff-file").text_color(t.bright))
            .when(dirty, |d| d.child(div().text_color(t.text).child("•")))
            .child(div().flex_1())
            .children(changed.as_ref().and_then(|c| c.lines).map(|(a, d)| {
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().text_color(t.added).child(format!("+{a}")))
                    .child(div().text_color(t.deleted).child(format!("−{d}")))
            }))
            .when(switchable, |d| {
                d.child(
                    div()
                        .id("as-diff")
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(if showing_diff { t.accent } else { t.muted })
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.bright))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.as_diff = Some(!showing_diff);
                            cx.notify();
                        }))
                        .child("Diff"),
                )
            })
    }

    /// Over the tree: its name, folding it, and its two modes.
    fn tree_header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut seg = div()
            .flex_none()
            .flex()
            .border_1()
            .border_color(t.border)
            .rounded(px(5.))
            .overflow_hidden();
        for (i, (label, changed_only)) in [("Changes", true), ("All files", false)]
            .into_iter()
            .enumerate()
        {
            let on = self.changed_only == changed_only;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("tree-mode-{i}")))
                    .px(px(8.))
                    .py(px(1.))
                    .cursor_pointer()
                    .when(i > 0, |d| d.border_l_1().border_color(t.border))
                    .text_color(if on { t.bright } else { t.muted })
                    .when(on, |d| d.bg(t.select))
                    .when(!on, |d| d.hover(|s| s.bg(t.hover).text_color(t.text)))
                    // In the header, which a click otherwise folds.
                    .on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        if v.changed_only != changed_only {
                            v.toggle_changed_only(cx);
                        }
                    }))
                    .child(label),
            );
        }
        // A new file, in the shown file's folder unless that's typed over.
        let new = div()
            .id("new-file")
            .tooltip(|window, cx| Tooltip::new("New file").build(window, cx))
            .flex_none()
            .w(px(20.))
            .h(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .text_size(px(15.))
            .font_weight(FontWeight::NORMAL)
            .text_color(if self.naming.is_some() {
                t.bright
            } else {
                t.muted
            })
            .when(self.naming.is_some(), |d| d.bg(t.hover))
            .hover(|s| s.bg(t.hover).text_color(t.bright))
            .child("+")
            .on_click(cx.listener(|v, _, window, cx| {
                cx.stop_propagation();
                let start = new_file::header_start(v.selected.as_deref());
                v.start_naming(String::new(), start, window, cx);
            }));
        section_header(t, "tree-fold", "Files", self.tree_folded)
            .on_click(cx.listener(|v, _, _, cx| {
                v.tree_folded = !v.tree_folded;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(seg)
                    .child(new),
            )
    }

    /// The open files, under the tree.
    fn open_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        (self.open.iter())
            .enumerate()
            .map(|(i, o)| {
                let selected = self.selected.as_deref() == Some(o.path.as_str());
                let change = self.change_of(&o.path);
                let (folder, name) = o.path.rsplit_once('/').unwrap_or(("", &o.path));
                let group = SharedString::from(format!("open-{i}"));
                let path = o.path.clone();
                // Either part cut shows the whole path.
                let name = Clipped::new(name.to_string()).full(path.clone());
                let folder = Clipped::new(folder.to_string()).full(path.clone());
                div()
                    .id(group.clone())
                    .tooltip(clipped::tooltip_of(vec![name.clone(), folder.clone()]))
                    .group(group.clone())
                    .w_full()
                    .h(px(ROW))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(10.))
                    .pr(px(6.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.select))
                    .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
                    .child(
                        div()
                            .w(px(10.))
                            .flex_none()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(change.map_or(t.faint, |c| change_color(t, c)))
                            .children(change.map(|c| c.letter().to_string())),
                    )
                    .child(
                        name.text()
                            .flex_none()
                            .max_w(gpui::relative(0.6))
                            .text_color(if selected { t.bright } else { t.text })
                            .when(o.preview, |d| d.italic()),
                    )
                    .child(
                        folder
                            .text()
                            .flex_1()
                            .text_size(px(11.))
                            .text_color(t.faint),
                    )
                    .when(self.opened_dirty(o, cx), |d| {
                        d.child(div().flex_none().text_color(t.text).child("•"))
                    })
                    .child({
                        let (faint, path) = (t.faint, path.clone());
                        div()
                            .id(SharedString::from(format!("open-close-{i}")))
                            .flex_none()
                            .px(px(4.))
                            .rounded(px(3.))
                            .text_size(px(12.))
                            .text_color(gpui::transparent_black())
                            .group_hover(group, move |s| s.text_color(faint))
                            .hover(|s| s.bg(t.hover))
                            .child("×")
                            .on_click(cx.listener(move |v, _, _, cx| {
                                cx.stop_propagation();
                                v.close_file(&path, false, cx);
                            }))
                    })
                    .on_click({
                        let path = path.clone();
                        cx.listener(move |v, ev: &ClickEvent, _, cx| {
                            v.click_file(path.clone(), ev.click_count() > 1, cx)
                        })
                    })
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener({
                            let path = path.clone();
                            move |v, _, _, cx| v.close_file(&path, false, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
                            v.menu = Some((Menu::File(path.clone()), ev.position));
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// A file's menu: keep it open or close it, open it in a tab of its
    /// own, or a new file beside it. A folder's, or the tree's empty space's,
    /// has the new file alone, in that folder.
    fn file_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (on, at) = self.menu.clone()?;
        let item = |id, icon, label| context_item(t, id, icon, label, None);
        let new_file = |folder: String| {
            item("file-menu-new", icon::NEW_FILE, "New file…").on_click(cx.listener(
                move |v, _, window, cx| v.start_naming(folder.clone(), String::new(), window, cx),
            ))
        };
        let menu = context_menu(t).on_mouse_down_out(cx.listener(|v, _, _, cx| {
            v.menu = None;
            cx.notify();
        }));
        let file = match on {
            Menu::Folder(folder) => {
                let menu = menu.child(new_file(folder));
                return Some(deferred(anchored().position(at).child(menu)).into_any_element());
            }
            Menu::File(file) => file,
        };
        let open = self.open.iter().find(|o| o.path == file);
        let folder = new_file::folder_of(&file, false);
        let (keep, close, tab) = (file.clone(), file.clone(), file);
        let menu = menu
            .when(open.is_none_or(|o| o.preview), |m| {
                m.child(
                    item("file-menu-keep", icon::KEEP_OPEN, "Keep open").on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.menu = None;
                            v.show_file(keep.clone(), true, cx);
                        },
                    )),
                )
            })
            .when(open.is_some(), |m| {
                m.child(
                    item("file-menu-close", icon::CLOSE, "Close").on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.menu = None;
                            v.close_file(&close, false, cx);
                        },
                    )),
                )
            })
            .child(
                item("file-menu-tab", icon::IN_TAB, "Open in a tab").on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.menu = None;
                        cx.emit(FilesEvent::OpenInTab(tab.clone()));
                        cx.notify();
                    },
                )),
            )
            .child(new_file(folder));
        Some(deferred(anchored().position(at).child(menu)).into_any_element())
    }
}

impl Render for ChangesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let pane: gpui::AnyElement = match self.shows_file().then(|| self.file_view(window, cx)) {
            Some(Some(view)) => {
                if std::mem::take(&mut self.focus_file) {
                    window.focus(&view.read(cx).focus(cx), cx);
                }
                div().flex_1().min_h_0().child(view).into_any_element()
            }
            _ => {
                self.focus_file = false;
                self.diff_pane(&t, cx)
            }
        };
        let focus_tree = |d: gpui::Stateful<gpui::Div>, cx: &mut Context<Self>| {
            d.on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, window, cx| window.focus(&v.focus, cx)),
            )
        };
        let tree = div()
            .id("tree")
            .relative()
            .flex_1()
            .min_h_0()
            .py(px(4.))
            // Under the rows: the worktree's top, for a new file there.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, ev: &MouseDownEvent, _, cx| {
                    v.menu = Some((Menu::Folder(String::new()), ev.position));
                    cx.notify();
                }),
            )
            .child(
                uniform_list(
                    "tree",
                    self.rows.len(),
                    cx.processor(|v, range, _, cx| v.tree_rows(range, cx)),
                )
                .track_scroll(&self.tree_scroll)
                .size_full(),
            )
            .child(Scrollbar::vertical(&self.tree_scroll).id("tree-scrollbar"));
        let sizes = Sizes::get(cx);
        let both = !self.tree_folded && !self.open_folded;
        let open_header = section_header(&t, "open-fold", "Open", self.open_folded)
            .on_click(cx.listener(|v, _, _, cx| {
                v.open_folded = !v.open_folded;
                cx.notify();
            }))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(self.open.len().to_string()),
            )
            .relative()
            .border_t_1()
            .when(both, |d| {
                d.child(split::handle("open-edge", OpenEdge, false, &t, window, cx).top(px(-3.)))
            });
        let open_list = div()
            .id("open-files")
            .flex_none()
            .when(!self.tree_folded, |d| match sizes.open {
                Some(height) => d.h(px(height)).max_h(gpui::relative(0.75)),
                None => d.max_h(px(ROW * 7. + 8.)),
            })
            .when(self.tree_folded, |d| d.flex_1().min_h_0())
            .track_scroll(&self.open_scroll)
            .overflow_y_scroll()
            .py(px(4.))
            .flex()
            .flex_col()
            .when(self.open.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(2.))
                        .text_size(px(12.))
                        .text_color(t.faint)
                        .child("A double click keeps a file here."),
                )
            })
            .children(self.open_rows(&t, cx));
        let panel = match sizes.tree {
            Some(width) => div().w(px(width)).max_w(gpui::relative(0.6)),
            None => div()
                .w(gpui::relative(TREE_SHARE))
                .min_w(px(TREE_MIN))
                .max_w(px(TREE_MAX)),
        };
        let panel = panel
            .id("files-panel")
            .relative()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(t.border)
            .on_drag_move(cx.listener(|_, ev: &DragMoveEvent<OpenEdge>, _, cx| {
                let b = ev.bounds;
                let height = f32::from(b.bottom() - ev.event.position.y) - HEADER;
                // Room left for the tree's header, its modes and a few rows.
                let max = f32::from(b.size.height) - HEADER * 2. - 120.;
                let height = split::clamp(height, ROW + 8., max);
                Sizes::set(cx, |s| s.open = Some(height));
                cx.notify();
            }))
            .child(self.tree_header(&t, cx))
            .when(!self.tree_folded, |d| {
                d.child(self.mode_rows(&t, cx)).child(tree)
            })
            .child(open_header)
            // The list's scrollbar is the panel's, beside it rather than in
            // a box around it, which would take its height in place of the
            // panel's: it's drawn over the list's bounds all the same.
            .when(!self.open_folded, |d| {
                d.child(open_list)
                    .child(Scrollbar::vertical(&self.open_scroll).id("open-files-scrollbar"))
            })
            // Last, so it's over the rows.
            .child(split::handle("tree-edge", TreeEdge, true, &t, window, cx).right_0());
        div()
            .id("changes")
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .id("files-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .on_drag_move(cx.listener(|_, ev: &DragMoveEvent<TreeEdge>, _, cx| {
                        let b = ev.bounds;
                        let width = f32::from(ev.event.position.x - b.left());
                        let max = f32::from(b.size.width) - PANE_MIN;
                        let width = split::clamp(width, TREE_MIN, max);
                        Sizes::set(cx, |s| s.tree = Some(width));
                        cx.notify();
                    }))
                    .child(focus_tree(panel, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .when(self.selected.is_some(), |d| {
                                d.child(self.diff_header(&t, cx))
                            })
                            .child(pane),
                    ),
            )
            .children(self.file_menu(&t, cx))
    }
}

impl ChangesView {
    /// The shown file's diff, or why there is none.
    fn diff_pane(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let diff = match (&self.selected, &self.diff) {
            (None, _) => placeholder(
                t,
                match &self.set {
                    Some(Ok(set)) if set.files.is_empty() => {
                        format!("No changes in {} mode.", self.mode.name())
                    }
                    _ => String::new(),
                },
            ),
            (Some(_), None) => placeholder(t, String::new()),
            (Some(_), Some(Err(e))) => placeholder(t, e.clone()),
            (Some(file), Some(Ok(lines))) => {
                let deleted = matches!(
                    &self.set,
                    Some(Ok(set)) if set.files.iter().any(|f| f.path == *file && f.change == Change::Deleted)
                );
                let count = lines.iter().filter(|l| l.kind != LineKind::Header).count();
                if count == 0 {
                    placeholder(
                        t,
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
                    let list = uniform_list(
                        "diff",
                        count,
                        cx.processor(|v, range, _, cx| v.diff_rows(range, cx)),
                    )
                    .with_horizontal_sizing_behavior(
                        gpui::ListHorizontalSizingBehavior::Unconstrained,
                    )
                    .with_width_from_item(widest)
                    .track_scroll(&self.diff_scroll)
                    .flex_1();
                    // The hunk the top is in, its line pinned over it, with
                    // git's context: the function or heading it's in.
                    let offset = self.diff_scroll.0.borrow().base_handle.offset();
                    let scrolled = (f32::from(-offset.y) / LINE).max(0.);
                    let hunk = crate::sticky::hunk(
                        (lines.iter())
                            .filter(|l| l.kind != LineKind::Header)
                            .map(|l| l.kind == LineKind::Hunk),
                        scrolled,
                    );
                    // The next hunk's line pushes it up and away.
                    let pinned = hunk.map(|(row, at)| {
                        div()
                            .id("diff-pinned")
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(LINE * (at + 1.)))
                            .overflow_hidden()
                            .bg(t.bg)
                            .shadow(crate::sticky::shadow(t))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.diff_scroll.scroll_to_item(row, ScrollStrategy::Top);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(LINE * at))
                                    .left(offset.x)
                                    .children(self.diff_rows(row..row + 1, cx)),
                            )
                    });
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(list)
                        .children(pinned)
                        // The source view's own: both ways, shown and colored
                        // as the theme has the editor's. Last, so its thumb
                        // stays over the pinned line.
                        .child(Scrollbar::new(&self.diff_scroll).id("diff-scrollbar"))
                        .into_any_element()
                }
            }
        };
        div()
            .id("diff")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, window, cx| window.focus(&v.focus, cx)),
            )
            .child(diff)
            .into_any_element()
    }
}

/// A section's header in the files panel, folding it with a click.
fn section_header(
    t: &Theme,
    id: &'static str,
    label: &'static str,
    folded: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(HEADER))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .pl(px(10.))
        .pr(px(8.))
        .bg(t.chrome)
        .border_b_1()
        .border_color(t.border)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.muted)
        .cursor_pointer()
        .child(format!("{} {label}", if folded { "▸" } else { "▾" }))
}

/// How lines changed, for the gutter.
#[derive(Debug, PartialEq)]
enum Mark {
    Added,
    Modified,
    Deleted,
}

/// The lines a diff added or changed, by their numbers in the new file from
/// 1, and where it removed lines, as an empty range before the line after.
fn marks(lines: &[DiffLine]) -> Vec<(std::ops::Range<u32>, Mark)> {
    let mut out = Vec::new();
    let mut removed = 0;
    let mut added: Option<std::ops::Range<u32>> = None;
    // The new file's line after the last one seen.
    let mut next = 1;
    let flush = |removed: &mut u32,
                 added: &mut Option<std::ops::Range<u32>>,
                 next: u32,
                 out: &mut Vec<(std::ops::Range<u32>, Mark)>| {
        match (added.take(), *removed) {
            (Some(lines), 0) => out.push((lines, Mark::Added)),
            (Some(lines), _) => out.push((lines, Mark::Modified)),
            (None, n) if n > 0 => out.push((next..next, Mark::Deleted)),
            (None, _) => {}
        }
        *removed = 0;
    };
    for line in lines {
        match line.kind {
            LineKind::Removed => {
                if added.is_some() {
                    flush(&mut removed, &mut added, next, &mut out);
                }
                removed += 1;
            }
            LineKind::Added => {
                let n = line.new.unwrap_or(next);
                added = Some(added.map_or(n..n + 1, |lines| lines.start..n + 1));
                next = n + 1;
            }
            _ => {
                flush(&mut removed, &mut added, next, &mut out);
                if let Some(n) = line.new {
                    next = n + 1;
                }
            }
        }
    }
    flush(&mut removed, &mut added, next, &mut out);
    out
}

fn placeholder(t: &Theme, text: String) -> gpui::AnyElement {
    div()
        .p(px(16.))
        .text_color(t.muted)
        .child(text)
        .into_any_element()
}

/// A file is shown in the editor, rather than as its diff: one unchanged or
/// added always is, as an added file's diff is all additions and the editor
/// has its syntax; a deleted one never; and one modified or renamed as the
/// tree's mode says, unless switched.
fn shows_as_file(change: Option<&Change>, as_diff: Option<bool>, changed_only: bool) -> bool {
    match change {
        None | Some(Change::Added) => true,
        Some(Change::Deleted) => false,
        Some(Change::Modified | Change::Renamed(_)) => !as_diff.unwrap_or(changed_only),
    }
}

/// "Diff" over a file switches between it and its diff: only for one
/// modified or renamed, as the others are only ever one of the two.
fn switches(change: &Change) -> bool {
    matches!(change, Change::Modified | Change::Renamed(_))
}

fn change_color(t: &Theme, change: &Change) -> gpui::Hsla {
    match change {
        Change::Added => t.added,
        Change::Modified => t.modified,
        Change::Deleted => t.deleted,
        Change::Renamed(_) => t.renamed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: LineKind, old: Option<u32>, new: Option<u32>) -> DiffLine {
        DiffLine {
            kind,
            old,
            new,
            text: String::new(),
        }
    }

    #[test]
    fn a_diff_marks_lines_added_changed_and_where_lines_went() {
        use LineKind::*;
        let lines = vec![
            line(Hunk, None, None),
            line(Context, Some(1), Some(1)),
            // Two lines for one: changed.
            line(Removed, Some(2), None),
            line(Added, None, Some(2)),
            line(Added, None, Some(3)),
            line(Context, Some(3), Some(4)),
            // Gone: marked before the line after.
            line(Removed, Some(4), None),
            line(Context, Some(5), Some(5)),
            // New at the end.
            line(Added, None, Some(6)),
        ];
        assert_eq!(
            marks(&lines),
            vec![
                (2..4, Mark::Modified),
                (5..5, Mark::Deleted),
                (6..7, Mark::Added),
            ]
        );
    }

    #[test]
    fn a_new_file_is_added_throughout() {
        let lines: Vec<DiffLine> = (1..=3)
            .map(|n| line(LineKind::Added, None, Some(n)))
            .collect();
        assert_eq!(marks(&lines), vec![(1..4, Mark::Added)]);
    }

    #[test]
    fn an_added_file_is_itself_in_either_mode_and_has_no_switch() {
        for changed_only in [true, false] {
            for as_diff in [None, Some(true), Some(false)] {
                assert!(shows_as_file(Some(&Change::Added), as_diff, changed_only));
                assert!(shows_as_file(None, as_diff, changed_only));
                assert!(!shows_as_file(
                    Some(&Change::Deleted),
                    as_diff,
                    changed_only
                ));
            }
        }
        assert!(!switches(&Change::Added));
        assert!(!switches(&Change::Deleted));
    }

    #[test]
    fn a_modified_or_renamed_file_is_its_diff_in_changes_unless_switched() {
        for change in [Change::Modified, Change::Renamed("old.rs".into())] {
            assert!(!shows_as_file(Some(&change), None, true));
            assert!(shows_as_file(Some(&change), None, false));
            assert!(shows_as_file(Some(&change), Some(false), true));
            assert!(!shows_as_file(Some(&change), Some(true), false));
            assert!(switches(&change));
        }
    }
}
