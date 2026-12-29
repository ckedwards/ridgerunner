//! A tab's right-click menu: rename or close it, save it as another file,
//! mute its page, copy its file's path, open the folder it's in, or move it
//! to another of the workspace's runs. Each item shows only for the tabs it
//! makes sense for.

use super::*;
use crate::menu::context_submenu;
use gpui::ClipboardItem;

/// The menu, open.
pub(super) struct TabMenu {
    /// The tab, by index in the active run.
    index: usize,
    /// Where the right click was.
    at: Point<Pixels>,
    /// The runs it can move to are listed beside "Move to run".
    runs: bool,
    /// The mouse is over that list, which is outside the menu's own box: a
    /// press there isn't one outside the menu.
    over_runs: bool,
    scroll: ScrollHandle,
}

impl TabMenu {
    pub fn new(index: usize, at: Point<Pixels>) -> Self {
        Self {
            index,
            at,
            runs: false,
            over_runs: false,
            scroll: ScrollHandle::new(),
        }
    }
}

/// The menu's width, and its list of runs': set, so the list is known to
/// fit beside it before either is drawn.
const WIDTH: f32 = 220.;
const RUNS_WIDTH: f32 = 260.;
/// The most of the list shown at once, before it scrolls.
const RUNS_HEIGHT: f32 = 320.;

/// Whether the list of runs goes at the menu's left, for a right click at
/// `x` in a window `window` wide: when there's no room for it at the right,
/// and more at the left. The menu itself opens to the left of the click when
/// it doesn't fit to its right.
fn runs_at_left(x: f32, window: f32) -> bool {
    let menu = if x + WIDTH > window { x - WIDTH } else { x };
    let right = window - (menu + WIDTH);
    right < RUNS_WIDTH && menu > right
}

/// What the menu can copy of where a tab is, and open.
#[derive(Debug, Default, PartialEq)]
struct Paths {
    /// Copy path.
    path: Option<Copied>,
    /// Copy relative path: from the run's worktree, for a file in it.
    relative: Option<String>,
    /// Open containing folder: the file on this machine to show in it.
    here: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Copied {
    /// The path of a file.
    File(String),
    /// The folder the shell in this session is in, asked for as it's
    /// copied: it changes as the shell does.
    Folder(String),
}

/// The file at `full`, from the top of `worktree`, when it's in it.
fn relative(worktree: &str, full: &str) -> Option<String> {
    let path = crate::new_file::tab_path(worktree, full);
    (!path.starts_with('/')).then_some(path)
}

/// What there is to copy and open of `tab`, in a run whose worktree is
/// `worktree`; `local` when that's on this machine, and `running` when a
/// shell's session is one that can say where it is.
fn paths(tab: &Tab, worktree: &str, local: bool, running: bool, cx: &App) -> Paths {
    match tab {
        Tab::File { path, .. } => {
            let full = crate::workspace::file_path(worktree, path);
            Paths {
                relative: relative(worktree, &full),
                here: local.then(|| full.clone()),
                path: Some(Copied::File(full)),
            }
        }
        // The browser is on this machine, wherever the workspace is.
        Tab::Page { .. } => match tab.url(cx).and_then(terminal_link::from_file_url) {
            Some(full) => Paths {
                relative: local.then(|| relative(worktree, &full)).flatten(),
                here: Some(full.clone()),
                path: Some(Copied::File(full)),
            },
            None => Paths::default(),
        },
        Tab::Terminal(t) => Paths {
            path: running.then(|| Copied::Folder(t.session.clone())),
            ..Paths::default()
        },
        Tab::Scratch { .. } => Paths::default(),
    }
}

impl Root {
    /// The active run's tab at `index`, with its run and workspace.
    fn tab_at(&self, index: usize) -> Option<(&Workspace, &Run, &Tab)> {
        let ws = self.workspace()?;
        let run = ws.run()?;
        Some((ws, run, run.tabs.get(index)?))
    }

    /// The menu, from a right click on a tab.
    pub(super) fn tab_menu(
        &self,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.tab_menu.as_ref()?;
        let index = open.index;
        let (ws, run, tab) = self.tab_at(index)?;
        let muted = tab.sound(cx).map(|(muted, _)| muted);
        let has_text = match tab {
            Tab::File { path, .. } => crate::file::has_text(path),
            tab => matches!(tab, Tab::Scratch { .. }),
        };
        let local = ws.host.read(cx).target.hops.is_empty();
        let running = match tab {
            Tab::Terminal(t) => {
                let host = run.place.host.read(cx);
                host.is_up()
                    && (host.session(&t.session))
                        .is_some_and(|s| s.exited.is_none() && !s.asleep && s.elsewhere.is_none())
            }
            _ => false,
        };
        let paths = paths(tab, &run.path, local, running, cx);
        let runs = ws.tab_can_move_to(index);
        let keys = cx.global::<Keys>();
        let (close_keys, save_as_keys) = (keys.label(Id::CloseTab), keys.label(Id::SaveAs));
        let menu = context_menu(t)
            .w(px(WIDTH))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.tab_menu.as_ref().is_some_and(|m| !m.over_runs) {
                    this.tab_menu = None;
                    cx.notify();
                }
            }))
            .child(
                context_item(t, "tab-menu-rename", icon::RENAME, "Rename", None).on_click(
                    cx.listener(move |this, _, window, cx| this.start_rename(index, window, cx)),
                ),
            )
            .when(has_text, |m| {
                m.child(
                    context_item(
                        t,
                        "tab-menu-save-as",
                        icon::SAVE_AS,
                        "Save as…",
                        Some(save_as_keys),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.save_tab_as(index, window, cx)),
                    ),
                )
            })
            .children(muted.map(|muted| {
                let (glyph, label) = match muted {
                    true => (icon::UNMUTE, "Unmute page"),
                    false => (icon::MUTE, "Mute page"),
                };
                context_item(t, "tab-menu-mute", glyph, label, None)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_mute(index, cx)))
            }))
            .children(paths.path.map(|path| {
                let host = run.place.host.clone();
                let from = ws.run_name(run);
                context_item(t, "tab-menu-copy", icon::COPY_PATH, "Copy path", None).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.tab_menu = None;
                        match &path {
                            Copied::File(path) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
                            }
                            Copied::Folder(session) => {
                                this.copy_shell_folder(&host, session, from.clone(), cx)
                            }
                        }
                        cx.notify();
                    }),
                )
            }))
            .children(paths.relative.map(|path| {
                context_item(
                    t,
                    "tab-menu-copy-relative",
                    icon::COPY_RELATIVE,
                    "Copy relative path",
                    None,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab_menu = None;
                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                    cx.notify();
                }))
            }))
            .children(paths.here.map(|path| {
                let from = ws.run_name(run);
                context_item(
                    t,
                    "tab-menu-folder",
                    icon::FOLDER,
                    "Open containing folder",
                    None,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab_menu = None;
                    this.open_containing(&path, from.clone(), cx);
                    cx.notify();
                }))
            }))
            .when(!runs.is_empty(), |m| {
                let item = context_submenu(t, "tab-menu-move", icon::TO_RUN, "Move to run")
                    // Listed as the mouse comes to it, until the menu closes:
                    // going away with it would lose the list to a mouse
                    // cutting the corner on its way there.
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        if *over {
                            this.list_runs(cx);
                        }
                    }))
                    .on_click(cx.listener(|this, _, _, cx| this.list_runs(cx)));
                m.child(
                    div().relative().child(item).children(
                        open.runs
                            .then(|| self.runs_to_move_to(open, ws, &runs, t, window, cx)),
                    ),
                )
            })
            .child(
                context_item(t, "tab-menu-close", icon::CLOSE, "Close", Some(close_keys)).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.tab_menu = None;
                        this.close_tab(index, window, cx);
                    }),
                ),
            );
        Some(deferred(anchored().position(open.at).child(menu)).into_any_element())
    }

    fn list_runs(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self.tab_menu.as_mut().filter(|m| !m.runs) {
            menu.runs = true;
            cx.notify();
        }
    }

    /// The runs the menu's tab can move to, each with its state, as the run
    /// strip has them, beside "Move to run".
    fn runs_to_move_to(
        &self,
        open: &TabMenu,
        ws: &Workspace,
        runs: &[usize],
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = open.index;
        let size = window.viewport_size();
        let left = runs_at_left(f32::from(open.at.x), f32::from(size.width));
        // Below the click by the items over it, at most.
        let room = f32::from(size.height - open.at.y) - 220.;
        let rows = runs.iter().map(|&i| {
            let run = &ws.runs[i];
            let id = run.id;
            let name = Clipped::new(ws.run_name(run));
            div()
                .id(SharedString::from(format!("tab-menu-run-{id}")))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(t.text)
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .tooltip(name.tooltip())
                .child(state_dot(t, run.state(cx).0))
                .child(name.text().flex_1().min_w_0())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.move_tab_to_run(index, id, window, cx)
                }))
        });
        let list = context_menu(t)
            .id("tab-menu-runs")
            .absolute()
            // Its first row level with the item, past its padding and edge.
            .top(px(-5.))
            .map(|d| match left {
                true => d.right_full(),
                false => d.left_full(),
            })
            .w(px(RUNS_WIDTH))
            .p_0()
            .on_hover(cx.listener(|this, over: &bool, _, _| {
                if let Some(menu) = this.tab_menu.as_mut() {
                    menu.over_runs = *over;
                }
            }))
            .child(
                div()
                    .id("tab-menu-runs-list")
                    .p(px(4.))
                    .flex()
                    .flex_col()
                    .max_h(px(room.clamp(90., RUNS_HEIGHT)))
                    .overflow_y_scroll()
                    .track_scroll(&open.scroll)
                    .children(rows),
            )
            .child(Scrollbar::vertical(&open.scroll).id("tab-menu-runs-scrollbar"));
        list.into_any_element()
    }

    /// Moves the active run's tab at `index` to the run `to`, and shows it
    /// there. The tab was on screen, as the right click showed it, so it
    /// stays there, and where it went is seen.
    fn move_tab_to_run(
        &mut self,
        index: usize,
        to: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_menu = None;
        // Both name a tab by its place, which this changes.
        self.stop_renaming_tab();
        if matches!(self.discard, Some(Discard::Tab(_))) {
            self.discard = None;
        }
        let view = self.tab_at(index).and_then(|(_, _, tab)| tab.view_id());
        let Some(ws) = self.workspaces.get_mut(self.active) else {
            return;
        };
        if ws.move_tab_to_run(index, to, cx) {
            // Listened to again as the new run's: its links open there.
            if let Some(view) = view {
                self.listening.remove(&view);
            }
            self.focus_active(window, cx);
            self.save(cx);
        }
        cx.notify();
    }

    /// Copies the folder the shell in `session` is in, or says it couldn't,
    /// from the run named `from`.
    fn copy_shell_folder(
        &mut self,
        host: &Entity<Host>,
        session: &str,
        from: String,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        host.update(cx, |h, _| {
            h.session_cwd(session.to_string(), move |folder, cx| match folder {
                Some(folder) => cx.write_to_clipboard(ClipboardItem::new_string(folder)),
                None => {
                    let _ = this.update(cx, |root, cx| {
                        root.tell(
                            Source::Run(from),
                            "Its path wasn't copied: the shell's folder couldn't be read.".into(),
                        );
                        cx.notify();
                    });
                }
            })
        });
    }

    /// Shows the file at `path`, on this machine, in the system's file
    /// manager, selected where that can: through the desktop's portal on
    /// Linux, which falls back to opening its folder, and in Finder on macOS.
    fn open_containing(&mut self, path: &str, from: String, cx: &mut Context<Self>) {
        let file = std::path::Path::new(path);
        if file.exists() {
            return cx.reveal_path(file);
        }
        let text = format!("The folder wasn't opened: {path} isn't there any more.");
        self.tell(Source::Run(from), text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &str = "/r/shop.worktrees/a";

    fn file(path: &str) -> Tab {
        Tab::File {
            path: path.into(),
            view: None,
            name: None,
        }
    }

    fn page(url: &str) -> Tab {
        Tab::page(url.into(), None)
    }

    fn copies(path: &str, relative: Option<&str>, here: bool) -> Paths {
        Paths {
            path: Some(Copied::File(path.into())),
            relative: relative.map(String::from),
            here: here.then(|| path.into()),
        }
    }

    #[gpui::test]
    fn a_file_tab_copies_its_paths_and_opens_its_folder_only_here(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let full = "/r/shop.worktrees/a/src/main.rs";
            let inside = file("src/main.rs");
            assert_eq!(
                paths(&inside, RUN, true, false, cx),
                copies(full, Some("src/main.rs"), true)
            );
            // On an SSH host or in a container, there's no folder here.
            assert_eq!(
                paths(&inside, RUN, false, false, cx),
                copies(full, Some("src/main.rs"), false)
            );
            // Outside the worktree, though only just: no relative path.
            for outside in ["/etc/hosts", "/r/shop.worktrees/ab/x.rs"] {
                assert_eq!(
                    paths(&file(outside), RUN, true, false, cx),
                    copies(outside, None, true)
                );
            }
        });
    }

    #[gpui::test]
    fn a_page_has_paths_only_for_a_local_file(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            for url in ["https://example.com/a/b", "about:blank"] {
                assert_eq!(paths(&page(url), RUN, true, false, cx), Paths::default());
            }
            let report = page("file:///r/shop.worktrees/a/out/my%20report.html?x=1#top");
            let full = "/r/shop.worktrees/a/out/my report.html";
            assert_eq!(
                paths(&report, RUN, true, false, cx),
                copies(full, Some("out/my report.html"), true)
            );
            // The workspace elsewhere: the page's file is still here, and in
            // none of its worktrees.
            assert_eq!(
                paths(&report, RUN, false, false, cx),
                copies(full, None, true)
            );
        });
    }

    #[gpui::test]
    fn a_scratchpad_has_no_path(cx: &mut gpui::TestAppContext) {
        let tab = Tab::Scratch {
            n: 1,
            view: None,
            name: None,
        };
        cx.update(|cx| assert_eq!(paths(&tab, RUN, true, false, cx), Paths::default()));
    }

    #[test]
    fn the_runs_go_beside_the_menu_where_there_is_room() {
        // Room at the right.
        assert!(!runs_at_left(100., 1400.));
        // The menu fits at the right, its list doesn't.
        assert!(runs_at_left(1000., 1400.));
        // The menu itself opens to the left of the click.
        assert!(runs_at_left(1390., 1400.));
        // Room for neither: the wider side.
        assert!(!runs_at_left(50., 500.));
    }
}
