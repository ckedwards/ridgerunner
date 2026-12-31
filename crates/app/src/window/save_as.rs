//! Save As: a folder on the workspace's host and a name. The folder is
//! listed through the host's `ridged`, as the add-workspace dialog's browser
//! lists one, so it's the same on this machine, an SSH host or in a
//! container, where the system's save dialog can't see. It starts in the
//! file's own folder, or the run's worktree; its folders go in, its files
//! show dimmed so a clash shows, and a click on one takes its name. A name
//! that's there turns Save into Replace.

use super::*;
use crate::field::Field;
use crate::file::FileView;
use crate::new_file::{self, Refused};
use gpui::ScrollHandle;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use proto::{Kind, Listing};

pub(super) struct SaveAs {
    ws: u64,
    run: u32,
    view: Entity<FileView>,
    host: Entity<Host>,
    /// The run's worktree: where a file saved in it is followed from.
    worktree: String,
    /// The folder listed, as `ridged` resolved it; None until it answers.
    path: Option<String>,
    folders: Vec<String>,
    files: Vec<String>,
    /// The folder asked for and not listed yet.
    going: Option<String>,
    name: Field,
    scroll: ScrollHandle,
    /// Why the folder didn't list, or the file didn't save.
    error: Option<String>,
    /// The file named is there, so Save writes over it: seen in the folder
    /// listed, or told by `ridged`.
    there: bool,
    saving: bool,
}

impl SaveAs {
    /// The file it would write, or why not.
    fn target(&self) -> Result<String, Refused> {
        let folder = self.path.as_deref().unwrap_or(&self.worktree);
        new_file::save_target(folder, &self.name.text)
    }

    /// Whether the folder listed has a file by the name typed.
    fn listed_there(&self) -> bool {
        let (Some(folder), Ok(target)) = (&self.path, self.target()) else {
            return false;
        };
        match target.rsplit_once('/') {
            Some((parent, name)) => {
                let parent = if parent.is_empty() { "/" } else { parent };
                parent == folder && self.files.iter().any(|f| f == name)
            }
            None => false,
        }
    }
}

impl Root {
    /// Opens Save As for the file view `view` of the run `run`, in workspace
    /// `ws`: in its file's folder with its name written in, or in the run's
    /// worktree for a file not saved yet.
    pub(super) fn open_save_as(
        &mut self,
        ws: u64,
        run: u32,
        view: Entity<FileView>,
        cx: &mut Context<Self>,
    ) {
        self.tab_menu = None;
        if !crate::file::has_text(view.read(cx).path()) {
            return;
        }
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let host = workspace.host.clone();
        let Some(r) = workspace.runs.iter().find(|r| r.id == run) else {
            return;
        };
        let worktree = r.path.clone();
        let (start, name) = match view.read(cx).path().rsplit_once('/') {
            Some((folder, name)) if !name.is_empty() => (
                if folder.is_empty() { "/" } else { folder }.to_string(),
                name.to_string(),
            ),
            _ => (worktree.clone(), String::new()),
        };
        self.save_as = Some(SaveAs {
            ws,
            run,
            view,
            host,
            worktree,
            path: None,
            folders: Vec::new(),
            files: Vec::new(),
            going: None,
            name: Field::new(name, "The file's name"),
            scroll: ScrollHandle::new(),
            error: None,
            there: false,
            saving: false,
        });
        self.save_as_go_to(start, cx);
        cx.notify();
    }

    pub(super) fn close_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_as.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Lists the folder at `path` on the host, shown once listed.
    fn save_as_go_to(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(dialog) = self.save_as.as_mut() else {
            return;
        };
        dialog.going = Some(path.clone());
        let this = cx.entity().downgrade();
        dialog.host.update(cx, |h, _| {
            h.list_dir(path.clone(), move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    root.save_as_listed(&path, result, cx);
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn save_as_listed(
        &mut self,
        asked: &str,
        result: Result<Listing, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.save_as.as_mut() else {
            return;
        };
        if dialog.going.as_deref() != Some(asked) {
            return;
        }
        dialog.going = None;
        match result {
            Ok(listing) => {
                dialog.path = Some(listing.path);
                let (folders, files): (Vec<_>, Vec<_>) =
                    (listing.entries.into_iter()).partition(|e| e.kind == Kind::Dir);
                dialog.folders = folders.into_iter().map(|e| e.name).collect();
                dialog.files = files.into_iter().map(|e| e.name).collect();
                dialog.error = None;
                dialog.there = dialog.listed_there();
                dialog.scroll.scroll_to_item(0);
            }
            // The file's own folder gone: the worktree instead.
            Err(_) if dialog.path.is_none() && asked != dialog.worktree => {
                let worktree = dialog.worktree.clone();
                self.save_as_go_to(worktree, cx);
            }
            Err(e) => dialog.error = Some(e),
        }
    }

    /// The name typed: whether it's there, and what was wrong is forgotten.
    fn save_as_typed(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.save_as.as_mut() else {
            return;
        };
        dialog.name.pull(cx);
        dialog.error = None;
        dialog.there = dialog.listed_there();
        cx.notify();
    }

    /// The dialog's field, made if it isn't and given the keys, at each
    /// frame.
    pub(super) fn show_save_as_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.save_as.as_mut() {
            dialog.name.show(window, cx, Self::save_as_typed);
        }
    }

    /// Enter saves, or replaces, and Esc cancels. Whether it took `key`.
    pub(super) fn save_as_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match key {
            "escape" => self.close_save_as(window, cx),
            "enter" => self.save_as_save(cx),
            _ => return false,
        }
        true
    }

    /// Writes the buffer to the file named, over it if it's there: the view
    /// becomes that file once written.
    fn save_as_save(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.save_as.as_mut().filter(|d| !d.saving) else {
            return;
        };
        let target = match dialog.target() {
            Ok(target) => target,
            Err(refused) => {
                dialog.error = Some(refused.says());
                cx.notify();
                return;
            }
        };
        if dialog.host.read(cx).is_locked(&target) {
            dialog.error = Some(
                "Nothing is written in the lookout's checkout: save it somewhere else, or \
                 unlock the lookout."
                    .into(),
            );
            cx.notify();
            return;
        }
        let name = target.rsplit('/').next().unwrap_or_default().to_string();
        if dialog.path.as_deref().is_some_and(|folder| {
            target
                .rsplit_once('/')
                .map(|(p, _)| if p.is_empty() { "/" } else { p })
                == Some(folder)
        }) && dialog.folders.contains(&name)
        {
            dialog.error = Some(format!("{name} is a folder: open it, then name the file"));
            cx.notify();
            return;
        }
        dialog.saving = true;
        dialog.error = None;
        let (text, rope) = dialog.view.read(cx).text(cx);
        let replace = dialog.there;
        let this = cx.entity().downgrade();
        let asked = target.clone();
        dialog.host.update(cx, |h, _| {
            h.create_file(target, text.clone(), replace, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    root.save_as_written(asked, result, text, rope, cx)
                });
            })
        });
        cx.notify();
    }

    fn save_as_written(
        &mut self,
        target: String,
        result: Result<u64, String>,
        text: String,
        rope: gpui_kit::component::input::Rope,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.save_as.as_mut() else {
            return;
        };
        dialog.saving = false;
        let digest = match result {
            Ok(digest) => digest,
            // Made meanwhile, or not in the folder listed: asked first.
            Err(e) if e.ends_with("is there already") => {
                dialog.there = true;
                dialog.error = Some(format!("{target} is there already: Replace writes over it"));
                return cx.notify();
            }
            Err(e) => {
                dialog.error = Some(e);
                return cx.notify();
            }
        };
        let Some(dialog) = self.save_as.take() else {
            return;
        };
        let inside = target.starts_with(&format!("{}/", dialog.worktree));
        let root = inside.then(|| dialog.worktree.clone());
        let full = target.clone();
        dialog
            .view
            .update(cx, |v, cx| v.saved_as(full, root, digest, text, rope, cx));
        if let Some(workspace) = self.workspace_by_id(dialog.ws) {
            workspace.saved_as(dialog.run, &dialog.view, &target, cx);
        }
        self.refocus = true;
        self.save(cx);
        cx.notify();
    }

    /// The dialog, over the window.
    pub(super) fn save_as_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.save_as.as_ref()?;
        let host = dialog.host.read(cx);
        let label = host.target.short().to_string();
        let mut crumbs = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.))
            .text_size(px(12.5))
            .child(div().text_color(t.muted).mr(px(6.)).child(label));
        if let Some(path) = &dialog.path {
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            let mut at = String::new();
            for i in 0..=parts.len() {
                let name = match i {
                    0 => "/".to_string(),
                    _ => {
                        at.push('/');
                        at.push_str(parts[i - 1]);
                        parts[i - 1].to_string()
                    }
                };
                if i > 1 {
                    crumbs = crumbs.child(div().text_color(t.faint).child("/"));
                }
                let to = if i == 0 { "/".to_string() } else { at.clone() };
                let here = i == parts.len();
                crumbs = crumbs.child(
                    div()
                        .id(SharedString::from(format!("save-crumb-{i}")))
                        .px(px(3.))
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_color(if here { t.bright } else { t.text })
                        .hover(|s| s.bg(t.hover))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.save_as_go_to(to.clone(), cx)),
                        )
                        .child(name),
                );
            }
            if *path == dialog.worktree {
                crumbs = crumbs.child(
                    div()
                        .ml(px(6.))
                        .px(px(6.))
                        .rounded_full()
                        .bg(t.select)
                        .text_color(t.accent)
                        .text_size(px(11.))
                        .child("the run's worktree"),
                );
            }
        }
        let row = |id: SharedString| {
            div()
                .id(id)
                .h(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(12.5))
                .hover(|s| s.bg(t.hover))
        };
        let mut list = div()
            .id("save-as-list")
            .size_full()
            .track_scroll(&dialog.scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(3.))
            .pr(px(14.));
        if dialog.path.as_deref().is_some_and(|p| p != "/") {
            list = list.child(
                row("save-as-up".into())
                    .text_color(t.muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let parent = (this.save_as.as_ref())
                            .and_then(|d| d.path.as_deref())
                            .and_then(|p| p.rsplit_once('/'))
                            .map(|(head, _)| if head.is_empty() { "/" } else { head }.to_string());
                        if let Some(parent) = parent {
                            this.save_as_go_to(parent, cx);
                        }
                    }))
                    .child(".."),
            );
        }
        let typed = dialog.target().ok();
        let named = |name: &str| {
            typed.as_deref().and_then(|t| t.rsplit('/').next()) == Some(name) && dialog.there
        };
        // Hidden ones only once a name typed starts with a dot.
        let dots = dialog.name.text.trim_start().starts_with('.');
        for (i, folder) in (dialog.folders.iter())
            .filter(|n| dots || !n.starts_with('.'))
            .enumerate()
        {
            let name = folder.clone();
            list = list.child(
                row(SharedString::from(format!("save-as-folder-{i}")))
                    .text_color(t.text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = (this.save_as.as_ref()).and_then(|d| d.path.as_deref()).map(
                            |p| match p {
                                "/" => format!("/{name}"),
                                p => format!("{p}/{name}"),
                            },
                        );
                        if let Some(next) = next {
                            this.save_as_go_to(next, cx);
                        }
                    }))
                    .child(format!("{folder}/")),
            );
        }
        for (i, file) in (dialog.files.iter())
            .filter(|n| dots || !n.starts_with('.'))
            .enumerate()
        {
            let same = named(file);
            let name = file.clone();
            list = list.child(
                row(SharedString::from(format!("save-as-file-{i}")))
                    .text_color(if same { t.input } else { t.muted })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(dialog) = this.save_as.as_mut() {
                            dialog.name.set(name.clone());
                            dialog.error = None;
                            dialog.there = true;
                        }
                        cx.notify();
                    }))
                    .child(div().flex_1().child(file.clone()))
                    .when(same, |d| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(t.faint)
                                .child("same name"),
                        )
                    }),
            );
        }
        let empty = match (&dialog.path, &dialog.error) {
            (None, Some(e)) => Some(e.clone()),
            (None, None) => Some(host.trouble().unwrap_or_else(|| "Listing…".into())),
            (Some(_), _) if dialog.folders.is_empty() && dialog.files.is_empty() => {
                Some("Nothing in here.".into())
            }
            _ => None,
        };
        if let Some(empty) = empty {
            list = list.child(
                div()
                    .px(px(8.))
                    .py(px(5.))
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(empty),
            );
        }
        let list = div()
            .relative()
            .h(px(240.))
            .border_1()
            .border_color(t.border)
            .rounded(px(6.))
            .child(list)
            .child(
                Scrollbar::vertical(&dialog.scroll)
                    .id("save-as-scrollbar")
                    .mode(ScrollbarMode::Hover),
            );
        let field = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_none().text_color(t.muted).child("Name"))
            .child(dialog.name.view(34., t).flex_1());
        let note = match (&dialog.error, dialog.there) {
            (Some(e), _) if dialog.path.is_some() => {
                Some((e.clone(), t.error, t.error.opacity(0.13)))
            }
            (_, true) => Some((
                format!(
                    "{} is there already. Replace writes over it.",
                    typed
                        .as_deref()
                        .and_then(|t| t.rsplit('/').next())
                        .unwrap_or("The file")
                ),
                t.input,
                t.input.opacity(0.13),
            )),
            _ => None,
        };
        let primary = match dialog.there {
            true => "Replace",
            false => "Save",
        };
        let card = dialog_card(t, 560.)
            .child(dialog_title(t, "Save as"))
            .child(crumbs)
            .child(list)
            .child(field)
            .children(note.map(|(text, color, tint)| {
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .bg(tint)
                    .text_size(px(12.5))
                    .text_color(color)
                    .child(text)
            }))
            .child(dialog_footer(
                t,
                "Enter saves · Esc cancels",
                vec![
                    button(t, "save-as-cancel", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| this.close_save_as(window, cx)),
                    ),
                    button(t, "save-as-save", primary, true)
                        .on_click(cx.listener(|this, _, _, cx| this.save_as_save(cx))),
                ],
            ));
        Some(overlay(card))
    }
}
