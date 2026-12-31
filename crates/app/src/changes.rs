//! A run's Files and Changes: every file, with the files open under it, the
//! one shown always itself in the editor with its changed lines marked in the
//! gutter; and what changed in one of the three modes, as diffs. They're two
//! sides of one view, as they share the worktree's watch, the mode and its
//! changes, and the editors. The tree lives in `ridged`; this asks for a
//! mode's changed paths, and for a folder's entries as it opens in Files.

use crate::clipped::{self, Clipped};
use crate::file::{FileView, PageEngine, ShownAs, Spot};
use crate::file_icon;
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
/// The width before a row's name, for a folder's ▸ or a file's icon.
const SLOT: f32 = 14.;

/// A path of the worktree as the tree keys it: no `./` before it or `/`
/// after it, and the root empty.
fn tree_path(path: &str) -> &str {
    let path = path.trim_start_matches("./").trim_end_matches('/');
    if path == "." { "" } else { path }
}
const LINE: f32 = 19.;
/// A section's header.
const HEADER: f32 = 30.;
/// The tree's width until dragged: a share of the view, kept between these.
const TREE_SHARE: f32 = 0.34;
const TREE_MIN: f32 = 220.;
const TREE_MAX: f32 = 320.;
/// The least the shown file is left when the tree is dragged wider.
const PANE_MIN: f32 = 240.;

/// Which side of the view is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Files,
    Changes,
}

pub struct ChangesView {
    host: Entity<Host>,
    /// The checkout or worktree, on the host.
    path: String,
    /// The side shown, or last shown.
    side: Side,
    mode: Mode,
    /// The mode `set` is from: until a look in a new mode is back, the last
    /// mode's set stays on screen.
    set_mode: Mode,
    /// The pull request's base, which Branch mode compares with when known.
    base: Option<String>,
    set: Option<Result<ChangeSet, String>>,
    /// A look is under way; `again` asks for another after it, as the
    /// worktree changed meanwhile.
    looking: bool,
    again: bool,
    /// What a side shows is from before the last look: asked for again once
    /// it's shown, so the one out of sight costs nothing.
    files_stale: bool,
    changes_stale: bool,
    pub focus: FocusHandle,
    /// A file's or a folder's menu, from a right click, and where.
    menu: Option<(Menu, Point<Pixels>)>,

    /// Files: each opened folder's entries, by its path.
    children: HashMap<String, Vec<TreeEntry>>,
    /// Folders opened in Files, where they start closed.
    opened: HashSet<String>,
    rows: Vec<Row>,
    /// The file shown in Files, and its diff, for the gutter's marks.
    file: Option<String>,
    file_diff: Option<Result<Vec<DiffLine>, String>>,
    tree_scroll: UniformListScrollHandle,
    open_scroll: ScrollHandle,
    /// The files open, in the order opened.
    open: Vec<Opened>,
    open_folded: bool,
    tree_folded: bool,
    /// A new file being named, in the tree.
    naming: Option<Naming>,
    /// Focus the shown file's editor once it is made.
    focus_file: bool,
    /// Where in a file to go once its editor is made.
    go_to: Option<(String, Spot)>,

    /// Folders closed in Changes, where they start open.
    closed: HashSet<String>,
    changed_rows: Vec<Row>,
    /// The file shown in Changes, and its diff.
    change: Option<String>,
    diff: Option<Result<Vec<DiffLine>, String>>,
    list_scroll: UniformListScrollHandle,
    diff_scroll: UniformListScrollHandle,
    /// The added file shown in Changes, as itself, when it isn't open in
    /// Files: an edit opens it there.
    added: Option<Opened>,
    /// A file was shown in Changes: the first is shown only until then.
    picked: bool,
    /// The file shown is the first changed one, shown for the user rather
    /// than by them: a new base picks again.
    first_shown: bool,
}

/// What Files asks of the window, by a file's path in the worktree.
pub enum FilesEvent {
    /// Open the file in a tab of its own.
    OpenInTab(String),
    /// Close the open file, whose unsaved edits would go, once agreed to.
    AskClose(String),
    /// Show the other side: the file is shown there.
    Show(Side),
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

impl Opened {
    fn new(path: String, preview: bool) -> Self {
        Self {
            path,
            view: None,
            preview,
            _edits: None,
        }
    }
}

impl ChangesView {
    pub fn new(host: Entity<Host>, path: String, cx: &mut Context<Self>) -> Self {
        Host::watch(&host, path.clone(), cx, |v, cx| v.look(cx));
        let mut this = Self {
            host,
            path,
            side: Side::Changes,
            mode: Mode::Branch,
            set_mode: Mode::Branch,
            base: None,
            set: None,
            looking: false,
            again: false,
            files_stale: true,
            changes_stale: true,
            focus: cx.focus_handle(),
            menu: None,
            children: HashMap::new(),
            opened: HashSet::new(),
            rows: Vec::new(),
            file: None,
            file_diff: None,
            tree_scroll: UniformListScrollHandle::new(),
            open_scroll: ScrollHandle::new(),
            open: Vec::new(),
            open_folded: false,
            tree_folded: false,
            naming: None,
            focus_file: false,
            go_to: None,
            closed: HashSet::new(),
            changed_rows: Vec::new(),
            change: None,
            diff: None,
            list_scroll: UniformListScrollHandle::new(),
            diff_scroll: UniformListScrollHandle::new(),
            added: None,
            picked: false,
            first_shown: false,
        };
        this.look(cx);
        this
    }

    /// The files open, the one of them shown, and the one shown in Changes:
    /// for the state file.
    pub fn saved(&self) -> (Vec<String>, Option<String>, Option<String>) {
        let open = (self.open.iter())
            .filter(|o| !o.preview)
            .map(|o| o.path.clone())
            .collect();
        // One shown for the user is picked again.
        let change = self.change.clone().filter(|_| !self.first_shown);
        (open, self.file.clone(), change)
    }

    /// As it was saved: the files open, and the one shown on each side.
    pub fn restore(
        &mut self,
        open: Vec<String>,
        file: Option<String>,
        change: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.open = open.into_iter().map(|p| Opened::new(p, false)).collect();
        if let Some(file) = file {
            self.show_file(file, false, cx);
        }
        if let Some(change) = change {
            self.show_change(change, cx);
        }
    }

    /// Which side is on screen, or would be with its run shown: what it
    /// shows is asked for again if the worktree was looked at since.
    pub fn show_side(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.side != side {
            self.side = side;
            self.menu = None;
            self.refresh_side(cx);
        }
    }

    /// Asks for what the side shown shows, if it's from before the last
    /// look.
    fn refresh_side(&mut self, cx: &mut Context<Self>) {
        // Before the first look there's no tree to ask for.
        if self.set.is_none() {
            return;
        }
        match self.side {
            Side::Files if std::mem::take(&mut self.files_stale) => {
                // The folders shown stay on screen as they were until
                // they're back, so the tree doesn't blank. The rest are
                // asked for when opened.
                let shown = self.shown_folders();
                self.children.retain(|folder, _| shown.contains(folder));
                for folder in shown {
                    self.fetch_children(folder, cx);
                }
                if let Some(file) = self.file.clone() {
                    self.fetch_diff(Side::Files, file, cx);
                }
            }
            Side::Changes if std::mem::take(&mut self.changes_stale) => match self.change.clone() {
                Some(file) => self.fetch_diff(Side::Changes, file, cx),
                None if !self.picked => self.show_first(cx),
                None => {}
            },
            _ => {}
        }
    }

    /// Opens a file in Files and shows it, kept in the open list, at a line
    /// and column if given: a link followed, or a file its agent opens.
    pub fn open_file(&mut self, file: String, at: Option<Spot>, cx: &mut Context<Self>) {
        self.show_file(file.clone(), true, cx);
        let Some(spot) = at else { return };
        match self.held(&file).and_then(|o| o.view.clone()) {
            Some(view) => view.update(cx, |v, cx| v.go_to(spot, cx)),
            None => self.go_to = Some((file, spot)),
        }
    }

    /// Whether a path of the worktree is a folder the tree knows of: the
    /// root (`.`), or one listed in its folder.
    pub fn is_folder(&self, path: &str) -> bool {
        let path = tree_path(path);
        if path.is_empty() {
            return true;
        }
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        (self.children.get(folder).into_iter().flatten()).any(|e| e.dir && e.name == name)
    }

    /// Shows a folder in Files' tree: it and the folders it's in opened, and
    /// scrolled to; the root scrolls to the top.
    pub fn reveal_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
        let folder = tree_path(folder).to_string();
        let mut at = String::new();
        for part in folder.split('/').filter(|p| !p.is_empty()) {
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            if !self.children.contains_key(&at) {
                self.fetch_children(at.clone(), cx);
            }
            self.opened.insert(at.clone());
        }
        self.rebuild_files();
        let row = self.rows.iter().position(|r| r.path == folder);
        self.tree_scroll
            .scroll_to_item(row.unwrap_or(0), ScrollStrategy::Top);
        cx.notify();
    }

    /// A file with an editor here: open in Files, or the added one shown in
    /// Changes.
    fn held(&self, file: &str) -> Option<&Opened> {
        self.open.iter().chain(&self.added).find(|o| o.path == file)
    }

    /// What an open file is shown as.
    pub fn shown_as(&self, file: &str, cx: &App) -> ShownAs {
        let view = self.held(file).and_then(|o| o.view.as_ref());
        view.map_or_else(|| ShownAs::at_first(file), |v| v.read(cx).shown_as())
    }

    /// The files' editors, made so far.
    pub fn file_views(&self) -> impl Iterator<Item = &Entity<FileView>> {
        (self.open.iter().chain(&self.added)).filter_map(|o| o.view.as_ref())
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

    /// Drops the rendered pages of the files not on screen; `shown` is
    /// whether the view is.
    pub fn discard_pages(&mut self, shown: bool, cx: &mut App) {
        let on = match (shown, self.side) {
            (false, _) => None,
            (true, Side::Files) => self.file.as_ref(),
            (true, Side::Changes) => self.change.as_ref(),
        };
        for o in self.open.iter().chain(&self.added) {
            if let Some(v) = o.view.as_ref().filter(|_| on != Some(&o.path)) {
                v.update(cx, |v, cx| v.discard_page(cx));
            }
        }
    }

    /// Shows `file` in Files, and puts it in the open list: kept, or as the
    /// file previewed, which the next one shown replaces.
    fn show_file(&mut self, file: String, keep: bool, cx: &mut Context<Self>) {
        match self.open.iter().position(|o| o.path == file) {
            Some(i) => self.open[i].preview &= !keep,
            None => {
                // Its editor, if Changes has it.
                let mut entry = (self.added.take_if(|o| o.path == file))
                    .unwrap_or_else(|| Opened::new(file.clone(), true));
                entry.preview = !keep;
                // A preview with edits kept from before a quit stays.
                let preview =
                    (self.open.iter()).position(|o| o.preview && !self.opened_dirty(o, cx));
                match preview {
                    Some(i) => self.open[i] = entry,
                    None => self.open.push(entry),
                }
            }
        }
        if self.file.as_ref() != Some(&file) {
            self.select(file, cx);
        }
        cx.notify();
    }

    /// Shows a changed file in Changes: its diff, or an added one itself.
    fn show_change(&mut self, file: String, cx: &mut Context<Self>) {
        self.picked = true;
        self.first_shown = false;
        if self.change.as_ref() != Some(&file) {
            self.added = None;
            self.diff = None;
            self.change = Some(file.clone());
            self.fetch_diff(Side::Changes, file, cx);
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
        if self.file.as_deref() == Some(file) {
            self.select_near(i, cx);
        }
        cx.notify();
    }

    /// Shows the open file now at `i`, where the one shown was, or the one
    /// before it, or none.
    fn select_near(&mut self, i: usize, cx: &mut Context<Self>) {
        let next = self
            .open
            .get(i)
            .or(i.checked_sub(1).and_then(|i| self.open.get(i)));
        match next.map(|o| o.path.clone()) {
            Some(next) => self.select(next, cx),
            None => {
                self.file = None;
                self.file_diff = None;
            }
        }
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
        // An added file shown in Changes is open by its new name, and shown
        // there by it.
        if let Some(added) = self.added.take_if(|o| o.view.as_ref() == Some(view)) {
            self.open.push(added);
            self.change = path.clone();
            self.diff = None;
        }
        let i = self
            .open
            .iter()
            .position(|o| o.view.as_ref() == Some(view))?;
        let shown = self.file.as_deref() == Some(self.open[i].path.as_str());
        let Some(path) = path else {
            self.open.remove(i);
            if shown {
                self.select_near(i, cx);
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

    /// What a side shows, for the agent: the file, or its diff and what
    /// against, with the lines on screen.
    pub fn viewing(&self, side: Side, cx: &App) -> String {
        let (name, file) = match side {
            Side::Files => ("Files", &self.file),
            Side::Changes => ("Changes", &self.change),
        };
        let Some(file) = file else {
            if let (Side::Changes, Some(Ok(set))) = (side, &self.set)
                && let Some(unrelated) = &set.unrelated
            {
                return format!(
                    "{name}, in Branch mode: {}",
                    unrelated_note(&set.against, unrelated)
                );
            }
            return format!("{name}, with no file shown.");
        };
        if side == Side::Files || is_added(self.change_of(file)) {
            return match self.held(file).and_then(|o| o.view.as_ref()) {
                Some(view) => format!("{name}, showing {}", view.read(cx).viewing(cx)),
                None => format!("{name}, showing the file {file} in {}", self.path),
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
            "{name}, showing the diff of {file} in {}, against {against}",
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

    /// The editor of the file a side shows, made if it isn't.
    fn file_view(
        &mut self,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<FileView>> {
        let file = match side {
            Side::Files => self.file.clone()?,
            Side::Changes => self.change.clone()?,
        };
        let open = self.open.iter().position(|o| o.path == file);
        let held = match open {
            Some(i) => &self.open[i],
            None if side == Side::Changes => {
                if self.added.as_ref().is_none_or(|o| o.path != file) {
                    self.added = Some(Opened::new(file.clone(), true));
                }
                self.added.as_ref()?
            }
            None => return None,
        };
        if let Some(view) = &held.view {
            return Some(view.clone());
        }
        let (host, root) = (self.host.clone(), self.path.clone());
        let engine = cx.global::<PageEngine>().0.clone();
        let full = format!("{root}/{file}");
        let view = cx.new(|cx| FileView::new(host, engine, Some(root), full, window, cx));
        if let Some((_, spot)) = self.go_to.take_if(|(f, _)| *f == file) {
            view.update(cx, |v, cx| v.go_to(spot, cx));
        }
        // An edit keeps the file open; and its dot shows.
        let edits = cx.observe(&view, |this, view, cx| {
            if view.read(cx).dirty() {
                this.keep_edited(&view);
            }
            cx.notify();
        });
        let held = match open {
            Some(i) => &mut self.open[i],
            None => self.added.as_mut()?,
        };
        held.view = Some(view.clone());
        held._edits = Some(edits);
        self.mark(side, cx);
        Some(view)
    }

    /// Keeps an edited file in the open list: one previewed there, or one
    /// shown in Changes, whose edits would go with the next file shown.
    fn keep_edited(&mut self, view: &Entity<FileView>) {
        if let Some(added) = self.added.take_if(|o| o.view.as_ref() == Some(view)) {
            self.open.push(added);
            self.first_shown = false;
        }
        if let Some(o) = (self.open.iter_mut()).find(|o| o.view.as_ref() == Some(view)) {
            o.preview = false;
        }
    }

    /// Marks the changed lines of the file a side shows in its editor's
    /// gutter, from its diff.
    fn mark(&mut self, side: Side, cx: &mut Context<Self>) {
        let (file, diff) = match side {
            Side::Files => (&self.file, &self.file_diff),
            Side::Changes => (&self.change, &self.diff),
        };
        let (Some(file), Some(Ok(lines))) = (file, diff) else {
            return;
        };
        if let Some(view) = self.held(file).and_then(|o| o.view.clone()) {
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

    /// How many files changed in the mode shown, once known.
    pub fn count(&self) -> Option<usize> {
        match &self.set {
            Some(Ok(set)) if set.unrelated.is_none() => Some(set.files.len()),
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
            if std::mem::take(&mut self.first_shown) {
                self.change = None;
                self.added = None;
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
            // The tree in ridged is new, and so may each side's file be.
            self.files_stale = true;
            self.changes_stale = true;
            self.rebuild_changes();
            self.refresh_side(cx);
        }
        if std::mem::take(&mut self.again) || stale {
            self.look(cx);
        }
        cx.notify();
    }

    /// The folders whose entries show in Files: the top,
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
                    v.rebuild_files();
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

    fn toggle_folder(&mut self, path: String, cx: &mut Context<Self>) {
        match self.side {
            Side::Changes => {
                if !self.closed.remove(&path) {
                    self.closed.insert(path);
                }
                self.rebuild_changes();
            }
            Side::Files => {
                if !self.opened.remove(&path) {
                    if !self.children.contains_key(&path) {
                        self.fetch_children(path.clone(), cx);
                    }
                    self.opened.insert(path);
                }
                self.rebuild_files();
            }
        }
        cx.notify();
    }

    fn select(&mut self, file: String, cx: &mut Context<Self>) {
        self.file = Some(file.clone());
        self.file_diff = None;
        self.fetch_diff(Side::Files, file, cx);
        cx.notify();
    }

    fn show_first(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.changed_rows.iter().find(|r| r.change.is_some()) {
            let path = row.path.clone();
            self.show_change(path, cx);
            self.first_shown = true;
        }
    }

    /// The previous or next file in the side's tree, as drawn.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (rows, shown, scroll) = match self.side {
            Side::Files => (&self.rows, &self.file, &self.tree_scroll),
            Side::Changes => (&self.changed_rows, &self.change, &self.list_scroll),
        };
        let files: Vec<usize> = (0..rows.len())
            .filter(|&i| rows[i].kind == Kind::Entry && !rows[i].dir)
            .collect();
        let at = (shown.as_ref()).and_then(|s| files.iter().position(|&i| rows[i].path == *s));
        let next = match (at, forward) {
            (None, _) => files.first(),
            (Some(i), true) => files.get(i + 1),
            (Some(i), false) => i.checked_sub(1).and_then(|i| files.get(i)),
        };
        if let Some(&row) = next {
            let path = rows[row].path.clone();
            scroll.scroll_to_item(row, ScrollStrategy::Center);
            match self.side {
                Side::Files => self.show_file(path, false, cx),
                Side::Changes => self.show_change(path, cx),
            }
        }
    }

    /// Asks for the diff of the file a side shows.
    fn fetch_diff(&mut self, side: Side, file: String, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let wanted = file.clone();
        self.host.update(cx, |h, _| {
            h.file_diff(self.path.clone(), file, move |result, cx| {
                let _ = view.update(cx, |v, cx| {
                    let (shown, diff) = match side {
                        Side::Files => (&v.file, &mut v.file_diff),
                        Side::Changes => (&v.change, &mut v.diff),
                    };
                    if shown.as_deref() == Some(&wanted) {
                        let new = !matches!(diff, Some(Ok(_)));
                        *diff = Some(result);
                        v.mark(side, cx);
                        if new && side == Side::Changes {
                            v.diff_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    }
                });
            })
        });
    }

    /// The rows of Changes as drawn: the changed paths as nested folders.
    fn rebuild_changes(&mut self) {
        let Some(Ok(set)) = &self.set else {
            self.changed_rows = Vec::new();
            return;
        };
        let mut rows = Vec::new();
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
        self.changed_rows = rows;
    }

    /// The rows of Files as drawn.
    fn rebuild_files(&mut self) {
        let mut rows = Vec::new();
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
    /// In the checkout of a lookout that's locked: files open read only,
    /// and none is made.
    fn locked(&self, cx: &App) -> bool {
        self.host.read(cx).is_locked(&self.path)
    }

    fn start_naming(
        &mut self,
        folder: String,
        start: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        if self.locked(cx) {
            return;
        }
        self.tree_folded = false;
        // Its folder opens, to type in it.
        if !folder.is_empty()
            && self.opened.insert(folder.clone())
            && !self.children.contains_key(&folder)
        {
            self.fetch_children(folder.clone(), cx);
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
        self.rebuild_files();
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
        self.rebuild_files();
        cx.notify();
    }

    /// Drops the new file's field, the keys going back to the tree.
    fn cancel_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.take().is_some() {
            self.rebuild_files();
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// A file clicked in Files, in the tree or the open list: shown, or with
    /// a double click kept open, its editor taking the keys.
    fn click_file(&mut self, file: String, double: bool, cx: &mut Context<Self>) {
        self.show_file(file, double, cx);
        if double {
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
        // The modes are chosen where they're shown.
        let changes = self.side == Side::Changes;
        match keys.find(KeyPlace::FileList, &ev.keystroke) {
            Some(Id::Unstaged) if changes => self.set_mode(Mode::Unstaged, cx),
            Some(Id::Uncommitted) if changes => self.set_mode(Mode::Uncommitted, cx),
            Some(Id::Branch) if changes => self.set_mode(Mode::Branch, cx),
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
        let side = self.side;
        let (rows, shown) = match side {
            Side::Files => (&self.rows, self.file.clone()),
            Side::Changes => (&self.changed_rows, self.change.clone()),
        };
        let rows: Vec<Row> = range.filter_map(|i| rows.get(i).cloned()).collect();
        (rows.into_iter())
            .map(|row| {
                match row.kind {
                    Kind::Field => return self.name_field(&t, row.depth, cx),
                    Kind::Note => return self.name_note(&t, row.depth),
                    Kind::Entry => {}
                }
                let selected = !row.dir && shown.as_deref() == Some(row.path.as_str());
                let color = match (&row.change, row.dir) {
                    (Some(c), _) => change_color(&t, c),
                    (None, true) if row.changed > 0 => t.folder,
                    (None, true) => t.muted,
                    (None, false) => t.text,
                };
                // A folder's ▸ or ▾, or a file's icon, in one slot, so names
                // line up.
                let icon = match (row.dir, row.open) {
                    (true, true) => div().child("▾").into_any_element(),
                    (true, false) => div().child("▸").into_any_element(),
                    (false, _) => file_icon::view(&row.path, px(14.), t.faint),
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
                    .child(
                        div()
                            .w(px(SLOT))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .text_color(t.faint)
                            .child(icon),
                    )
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
                        cx.listener(move |v, ev: &ClickEvent, _, cx| match (dir, side) {
                            (true, _) => v.toggle_folder(path.clone(), cx),
                            (false, Side::Files) => {
                                v.click_file(path.clone(), ev.click_count() > 1, cx)
                            }
                            (false, Side::Changes) => v.show_change(path.clone(), cx),
                        })
                    })
                    // In Changes, a folder has none, nor a file that's gone.
                    .when(side == Side::Files || !(dir || ghost), |d| {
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
            .child(
                div()
                    .w(px(SLOT))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .text_color(t.faint)
                    .child("+"),
            )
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
            .pl(px(16. + SLOT + 14. * depth as f32))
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

    /// Over the changed files: the three modes, which decide the badges in
    /// Files too, and what the mode shown has changed.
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
            Some(Err(e)) if self.set_mode == self.mode => Clipped::new(said(e))
                .el("set-error")
                .text_color(t.error)
                .into_any_element(),
            Some(Ok(set)) if self.set_mode == self.mode && set.unrelated.is_some() => {
                Clipped::new(format!("No history shared with {}", set.against))
                    .el("set-unrelated")
                    .text_color(t.muted)
                    .into_any_element()
            }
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

    /// The row over the side shown, for the window to draw with the run's
    /// chip after it: the tree's header, as wide as the tree, then the shown
    /// file's.
    pub fn top_row(&self, t: &Theme, cx: &mut Context<Self>) -> [gpui::AnyElement; 2] {
        let header = match self.side {
            Side::Files => self.tree_header(t, cx).into_any_element(),
            Side::Changes => div()
                .flex_1()
                .pl(px(10.))
                .child("Changes")
                .into_any_element(),
        };
        let header = tree_wide(cx)
            .h_full()
            .flex_none()
            .flex()
            .items_center()
            .border_r_1()
            .border_color(t.border)
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.muted)
            .child(header);
        [
            header.into_any_element(),
            self.file_header(t, cx).into_any_element(),
        ]
    }

    /// The shown file's path, its change and lines, and the way to it on the
    /// other side.
    fn file_header(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let row = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.));
        let shown = match self.side {
            Side::Files => &self.file,
            Side::Changes => &self.change,
        };
        let Some(file) = shown.clone() else {
            return row;
        };
        let changed = match &self.set {
            Some(Ok(set)) => set.files.iter().find(|f| f.path == file).cloned(),
            _ => None,
        };
        let change = changed.as_ref().map(|c| &c.change);
        let dirty = self.held(&file).is_some_and(|o| self.opened_dirty(o, cx));
        let link = |id: &'static str, label: &'static str, tip: &'static str| {
            div()
                .id(id)
                .flex_none()
                .text_size(px(12.))
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.bright))
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
                .child(label)
        };
        let across = match self.side {
            Side::Files => change.is_some_and(has_diff).then(|| {
                let file = file.clone();
                link("to-diff", "Diff", "Its diff, in Changes").on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.show_change(file.clone(), cx);
                        cx.emit(FilesEvent::Show(Side::Changes));
                    },
                ))
            }),
            Side::Changes => (change != Some(&Change::Deleted)).then(|| {
                let file = file.clone();
                link("to-file", "File", "The file, in Files").on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.show_file(file.clone(), false, cx);
                        cx.emit(FilesEvent::Show(Side::Files));
                    },
                ))
            }),
        };
        row.children(changed.as_ref().map(|c| {
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(change_color(t, &c.change))
                .child(c.change.letter())
        }))
        .child(
            Clipped::new(file)
                .el("shown-file")
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.bright),
        )
        .when(dirty, |d| {
            d.child(div().flex_none().text_color(t.text).child("•"))
        })
        .when(self.side == Side::Files && self.locked(cx), |d| {
            d.child(
                div()
                    .id("read-only")
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .tooltip(|window, cx| {
                        Tooltip::new("Nothing is written in the lookout's checkout")
                            .build(window, cx)
                    })
                    .child(
                        gpui::svg()
                            .path("icons/lock.svg")
                            .size(px(11.))
                            .text_color(t.muted),
                    )
                    .child("read only"),
            )
        })
        .child(div().flex_1())
        .children(changed.as_ref().and_then(|c| c.lines).map(|(a, d)| {
            div()
                .flex_none()
                .flex()
                .gap(px(6.))
                .child(div().text_color(t.added).child(format!("+{a}")))
                .child(div().text_color(t.deleted).child(format!("−{d}")))
        }))
        .children(across)
    }

    /// Over the tree in Files: its name, folding it, and a new file.
    fn tree_header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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
                let start = new_file::header_start(v.file.as_deref());
                v.start_naming(String::new(), start, window, cx);
            }));
        div()
            .id("tree-fold")
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(10.))
            .pr(px(8.))
            .cursor_pointer()
            .on_click(cx.listener(|v, _, _, cx| {
                v.tree_folded = !v.tree_folded;
                cx.notify();
            }))
            .child(if self.tree_folded {
                "▸ Files"
            } else {
                "▾ Files"
            })
            .children((!self.locked(cx)).then_some(new))
    }

    /// The open files, under the tree.
    fn open_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        (self.open.iter())
            .enumerate()
            .map(|(i, o)| {
                let selected = self.file.as_deref() == Some(o.path.as_str());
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

    /// A file's menu in Files: keep it open or close it, open it in a tab of
    /// its own, or a new file beside it; in Changes, open it in Files or in a
    /// tab. A folder's, or the tree's empty space's, has the new file alone,
    /// in that folder.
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
            // There's only a new file to make in one.
            Menu::Folder(_) if self.locked(cx) => return None,
            Menu::Folder(folder) => {
                let menu = menu.child(new_file(folder));
                return Some(deferred(anchored().position(at).child(menu)).into_any_element());
            }
            Menu::File(file) => file,
        };
        let open = self.open.iter().find(|o| o.path == file);
        let folder = new_file::folder_of(&file, false);
        let (keep, close, tab) = (file.clone(), file.clone(), file);
        let in_tab = item("file-menu-tab", icon::IN_TAB, "Open in a tab").on_click(cx.listener(
            move |v, _, _, cx| {
                v.menu = None;
                cx.emit(FilesEvent::OpenInTab(tab.clone()));
                cx.notify();
            },
        ));
        if self.side == Side::Changes {
            let menu = menu
                .child(
                    item("file-menu-files", icon::IN_FILES, "Open in Files").on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.menu = None;
                            v.show_file(keep.clone(), true, cx);
                            cx.emit(FilesEvent::Show(Side::Files));
                        },
                    )),
                )
                .child(in_tab);
            return Some(deferred(anchored().position(at).child(menu)).into_any_element());
        }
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
            .child(in_tab)
            .children((!self.locked(cx)).then(|| new_file(folder)));
        Some(deferred(anchored().position(at).child(menu)).into_any_element())
    }
}

impl Render for ChangesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let as_file = match self.side {
            Side::Files => self.file.is_some(),
            Side::Changes => (self.change.as_ref()).is_some_and(|f| is_added(self.change_of(f))),
        };
        let side = self.side;
        let pane = match as_file.then(|| self.file_view(side, window, cx)).flatten() {
            Some(view) => {
                if std::mem::take(&mut self.focus_file) {
                    window.focus(&view.read(cx).focus(cx), cx);
                }
                div().flex_1().min_h_0().child(view).into_any_element()
            }
            None => {
                self.focus_file = false;
                match side {
                    Side::Files => placeholder(&t, "Pick a file to read or edit it.".into()),
                    Side::Changes => self.diff_pane(&t, cx),
                }
            }
        };
        let focus_tree = |d: gpui::Stateful<gpui::Div>, cx: &mut Context<Self>| {
            d.on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, window, cx| window.focus(&v.focus, cx)),
            )
        };
        let (count, scroll) = match side {
            Side::Files => (self.rows.len(), &self.tree_scroll),
            Side::Changes => (self.changed_rows.len(), &self.list_scroll),
        };
        let tree = div()
            .id("tree")
            .relative()
            .flex_1()
            .min_h_0()
            .py(px(4.))
            // Under the rows: the worktree's top, for a new file there.
            .when(side == Side::Files, |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|v, ev: &MouseDownEvent, _, cx| {
                        v.menu = Some((Menu::Folder(String::new()), ev.position));
                        cx.notify();
                    }),
                )
            })
            .child(
                uniform_list(
                    match side {
                        Side::Files => "tree",
                        Side::Changes => "changed",
                    },
                    count,
                    cx.processor(|v, range, _, cx| v.tree_rows(range, cx)),
                )
                .track_scroll(scroll)
                .size_full(),
            )
            .child(Scrollbar::vertical(scroll).id("tree-scrollbar"));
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
        let panel = tree_wide(cx)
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
                // Room left for the tree's first rows.
                let max = f32::from(b.size.height) - HEADER - 120.;
                let height = split::clamp(height, ROW + 8., max);
                Sizes::set(cx, |s| s.open = Some(height));
                cx.notify();
            }))
            .map(|d| match side {
                Side::Changes => d.child(self.mode_rows(&t, cx)).child(tree),
                // The list's scrollbar is the panel's, beside it rather than
                // in a box around it, which would take its height in place
                // of the panel's: it's drawn over the list's bounds all the
                // same.
                Side::Files => d
                    .when(!self.tree_folded, |d| d.child(tree))
                    .child(open_header)
                    .when(!self.open_folded, |d| {
                        d.child(open_list).child(
                            Scrollbar::vertical(&self.open_scroll).id("open-files-scrollbar"),
                        )
                    }),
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
                    .child(div().flex_1().min_w_0().flex().flex_col().child(pane)),
            )
            .children(self.file_menu(&t, cx))
    }
}

impl ChangesView {
    /// Branch mode with no history shared with its base: why there's
    /// nothing to compare, and the modes that still show what's changed.
    fn unrelated_pane(
        &self,
        t: &Theme,
        against: &str,
        unrelated: &proto::Unrelated,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let offer = |mode: Mode| {
            div()
                .id(SharedString::from(format!("unrelated-{}", mode.name())))
                .px(px(10.))
                .py(px(4.))
                .rounded(px(5.))
                .border_1()
                .border_color(t.border)
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_click(cx.listener(move |v, _, _, cx| v.set_mode(mode, cx)))
                .child(format!("Show {}", mode.name()))
        };
        div()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_color(t.muted)
            .child(unrelated_note(against, unrelated))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(offer(Mode::Uncommitted))
                    .child(offer(Mode::Unstaged)),
            )
            .into_any_element()
    }

    /// The shown file's diff, or why there is none.
    fn diff_pane(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let diff = match (&self.change, &self.diff) {
            (None, _) => match &self.set {
                Some(Ok(set)) if self.set_mode == self.mode => match &set.unrelated {
                    Some(unrelated) => self.unrelated_pane(t, &set.against, unrelated, cx),
                    None if set.files.is_empty() => {
                        placeholder(t, format!("No changes in {} mode.", self.mode.name()))
                    }
                    None => placeholder(t, String::new()),
                },
                _ => placeholder(t, String::new()),
            },
            (Some(_), None) => placeholder(t, String::new()),
            (Some(_), Some(Err(e))) => placeholder(t, said(e)),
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

/// A box as wide as the tree: a share of the view until dragged.
fn tree_wide(cx: &App) -> gpui::Div {
    match Sizes::get(cx).tree {
        Some(width) => div().w(px(width)).max_w(gpui::relative(0.6)),
        None => div()
            .w(gpui::relative(TREE_SHARE))
            .min_w(px(TREE_MIN))
            .max_w(px(TREE_MAX)),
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

/// What Branch mode says when `HEAD` shares no history with `against`.
fn unrelated_note(against: &str, unrelated: &proto::Unrelated) -> String {
    let who = match &unrelated.branch {
        Some(branch) => branch.clone(),
        None => "The commit checked out".to_string(),
    };
    let mut note =
        format!("{who} shares no history with {against}, so there's nothing to compare it with.");
    if unrelated.shallow {
        note.push_str(
            " This is a shallow clone, so the history they share may not have been fetched.",
        );
    }
    note.push_str(" Uncommitted and Unstaged still show what's changed in the worktree.");
    note
}

/// An error to show: never empty, as git's can be when it says nothing.
fn said(e: &str) -> String {
    match e.trim() {
        "" => "Something went wrong, with no reason given.".to_string(),
        e => e.to_string(),
    }
}

fn placeholder(t: &Theme, text: String) -> gpui::AnyElement {
    div()
        .p(px(16.))
        .text_color(t.muted)
        .child(text)
        .into_any_element()
}

/// An added file is itself in Changes too, as its diff is all additions and
/// the editor has its syntax.
fn is_added(change: Option<&Change>) -> bool {
    matches!(change, Some(Change::Added))
}

/// "Diff" over a file in Files goes to its diff: only for one modified or
/// renamed, as an added one is itself in both.
fn has_diff(change: &Change) -> bool {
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

    #[test]
    fn a_folder_s_path_is_keyed_as_the_tree_keys_it() {
        assert_eq!(tree_path("."), "");
        assert_eq!(tree_path("./"), "");
        assert_eq!(tree_path("./packages/api/src/"), "packages/api/src");
        assert_eq!(tree_path("docs"), "docs");
    }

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
    fn no_shared_history_is_said_plainly() {
        let on = |branch: Option<&str>, shallow| proto::Unrelated {
            branch: branch.map(String::from),
            shallow,
        };
        assert_eq!(
            unrelated_note("master", &on(Some("spike/native-agent"), false)),
            "spike/native-agent shares no history with master, so there's nothing to compare \
             it with. Uncommitted and Unstaged still show what's changed in the worktree."
        );
        let shallow = unrelated_note("main", &on(None, true));
        assert!(shallow.starts_with("The commit checked out shares no history with main"));
        assert!(shallow.contains("shallow clone"));
        assert_eq!(said(""), "Something went wrong, with no reason given.");
        assert_eq!(said("git diff: bad"), "git diff: bad");
    }

    #[test]
    fn a_new_file_is_added_throughout() {
        let lines: Vec<DiffLine> = (1..=3)
            .map(|n| line(LineKind::Added, None, Some(n)))
            .collect();
        assert_eq!(marks(&lines), vec![(1..4, Mark::Added)]);
    }

    #[test]
    fn only_a_modified_or_renamed_file_has_a_diff_to_go_to() {
        assert!(has_diff(&Change::Modified));
        assert!(has_diff(&Change::Renamed("old.rs".into())));
        assert!(!has_diff(&Change::Added));
        assert!(!has_diff(&Change::Deleted));
        assert!(is_added(Some(&Change::Added)));
        assert!(!is_added(Some(&Change::Deleted)));
        assert!(!is_added(None));
    }
}
