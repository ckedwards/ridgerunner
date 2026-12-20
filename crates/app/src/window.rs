//! The window: the overview and the workspace tabs in the title bar, the run
//! strip under them when a workspace has more than one run, the run's tabs,
//! and the agent sidebar on the right of every tab.
//!
//! The app's own keys are all Ctrl+Shift, so they never take a key a program
//! in a terminal needs: Ctrl+Shift+T opens a shell tab, Ctrl+Shift+W closes
//! it, Ctrl+Shift+Tab and Ctrl+Tab move between the run's tabs, Ctrl+PageUp
//! and Ctrl+PageDown between workspaces, and Ctrl+Shift+A shows, hides and
//! focuses the agent. Ctrl+Shift+N starts a new run in the workspace, and
//! Ctrl+Shift+O adds a workspace. Ctrl+, opens the settings.
//!
//! A run's tab closes from its ×, a middle click or its menu, and renames
//! from a double click or its menu, which a right click opens.

mod add_workspace;
mod agent_browser;
mod agents;
mod handed_page;
mod run_tools;
mod settings;
mod stack;
mod start_run;

use crate::file::{FileView, OpenLink};
use crate::{
    attention::{self, Sound},
    changes::{ChangesView, FilesEvent},
    field::{self, Field},
    host::{AgentChanged, AgentMoved, Branches, ConversationChanged, Host, ToolCall},
    link::{Daemon, Target, parse_place},
    look,
    split::{self, AgentEdge, Sizes},
    state::{self, AgentPane, Appearance, SavedRun, SavedWorkspace, State},
    terminal_link,
    theme::{self, Theme},
    workspace::{
        AgentKind, AskedPullRequest, Attention, Behind, Credentials, Pending, Place as RunPlace,
        Run, RunState, Start, Tab, Workspace, container_target,
    },
};
use add_workspace::AddWorkspace;
use browser::{PageEvent, PageView};
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Context, Div, DragMoveEvent, Entity,
    FocusHandle, Focusable, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, Pixels,
    Point, ScrollHandle, SharedString, Stateful, Window, anchored, deferred, div, prelude::*, px,
    relative, svg,
};
use gpui_kit::component::input::{IndentInline, InputState, MoveDown, MoveLeft, MoveRight, MoveUp};
use proto::{AgentState, Container, Place};
use std::{
    cell::Cell,
    sync::Arc,
    time::{Duration, Instant},
};
use term::{LinkEvent, TerminalView};

/// The agent sidebar's share of the window, and its widest, until dragged;
/// and the least it and the tabs beside it are dragged to.
const AGENT_SHARE: f32 = 0.4;
const AGENT_MAX: f32 = 560.;
const AGENT_MIN: f32 = 260.;
const TABS_MIN: f32 = 360.;

pub struct Root {
    workspaces: Vec<Workspace>,
    active: usize,
    /// The overview tab is open, rather than the active workspace.
    overview: bool,
    agent_open: bool,
    /// The agent fills the run, its tabs hidden, rather than being a
    /// sidebar.
    agent_wide: bool,
    /// Holds the keys while no terminal is on screen.
    focus: FocusHandle,
    new_run: Option<NewRun>,
    /// Focus the active terminal at the next frame: a run started from a
    /// callback, which has no window to focus with.
    refocus: bool,
    add_workspace: Option<AddWorkspace>,
    /// Every host reached, shared by the workspaces on it.
    hosts: Vec<Entity<Host>>,
    daemon: Arc<Daemon>,
    /// Places added before, most recent first.
    recent: Vec<String>,
    closing: Option<Closing>,
    /// What closing a run does with its worktree, when remembered.
    close_removes_worktree: Option<bool>,
    /// Sounds for runs off screen that need you or finish.
    sounds: bool,
    /// Which pair of themes.
    theme_pair: theme::Pair,
    /// Which of the pair: the system's, or one chosen.
    appearance: Appearance,
    /// Lines each new terminal keeps.
    scrollback: u32,
    /// What a new worktree's container gets, to start.
    container_defaults: Credentials,
    /// The agent a new run starts with; none until the first launch's
    /// question is answered, which is asked until then.
    default_agent: Option<AgentKind>,
    /// The agent-switch question, when asked: the run, by workspace and run
    /// id, and the agent it would get.
    switching_agent: Option<(u64, u32, AgentKind)>,
    /// The settings dialog, when open.
    settings: Option<settings::Settings>,
    /// The agents' pages, driven through WebDriver.
    agent_browser: agent_browser::AgentBrowser,
    /// The window, for what arrives outside a render: an agent's page.
    handle: gpui::AnyWindowHandle,
    /// The browser's engine, for every page tab; its host starts with the
    /// first page.
    pub(crate) engine: Entity<browser::Engine>,
    /// The window is in front, as the system last said.
    in_front: bool,
    /// Something that went wrong out of sight, such as a worktree that
    /// couldn't be removed, until dismissed.
    notice: Option<String>,
    /// A file with unsaved edits in the active run, asked about before it
    /// closes.
    discard: Option<Discard>,
    /// Each run's files tab, listened to for what it asks and watched for
    /// changes to save, and its pages and files listened to.
    listening: std::collections::HashMap<gpui::EntityId, Vec<gpui::Subscription>>,
    /// Each page's tab, its bar over it, by the page's entity.
    page_tabs: std::collections::HashMap<gpui::EntityId, Entity<crate::page_tab::PageTab>>,
    /// A tab of the active run being renamed, by index, with the field its
    /// name is typed in.
    renaming: Option<(usize, Entity<InputState>)>,
    /// A new branch's name for the top of a run's stack, being typed.
    naming_branch: Option<stack::NamingBranch>,
    /// The run chip's panel, open.
    chip_panel: Option<stack::Opened>,
    /// The run's ⋯ menu, open.
    run_menu: Option<stack::Opened>,
    /// Where the last click outside the chip's panel or the ⋯ menu closed
    /// it.
    closed_at: Option<Point<Pixels>>,
    /// The pull requests of the branches of each folder's stack, as last
    /// asked when its chip's panel opened.
    stack_pulls: std::collections::HashMap<String, Vec<(String, Option<proto::PullRequest>)>>,
    /// A tab's menu, by index in the active run, where the right click was.
    tab_menu: Option<(usize, Point<Pixels>)>,
    /// The "+" menu, Shell or Page, where it was clicked.
    new_menu: Option<Point<Pixels>>,
    /// A page tab just opened from it, whose address field gets the keys
    /// once its bar is made.
    edit_new_page: bool,
    /// The active run's tabs, scrolled sideways when they don't fit.
    tab_scroll: ScrollHandle,
    /// The tab last brought into view, and what the row's width was then.
    tab_in_view: Cell<Option<TabInView>>,
    /// While a tab is dragged near an end of the row, how fast the row
    /// scrolls that way, in pixels a frame: less than 0 to the start.
    tab_drag_speed: f32,
    /// Scrolls the row while a dragged tab is held near one of its ends.
    tab_drag_scrolling: Option<gpui::Task<()>>,
    /// Where the mouse went down on the tabs' scrollbar, and the row's
    /// offset then, while its thumb is dragged.
    tab_thumb_grab: Option<(Pixels, Pixels)>,
    /// The state file, written when what's kept changes.
    store: std::cell::RefCell<state::Store>,
    /// Saved workspaces that didn't read, or whose target didn't, kept as
    /// they were in the file so each save writes them back.
    unread: Vec<serde_json::Value>,
    /// A save soon, after a change: one for a burst of changes.
    saving: Option<gpui::Task<()>>,
}

/// A file with unsaved edits, asked about before it closes.
#[derive(Clone, PartialEq)]
enum Discard {
    /// A file tab, by index in the run's tabs.
    Tab(usize),
    /// A file open in the files tab, by its path in the worktree.
    Open(String),
}

/// The close dialog: for a run, or a workspace and all its runs.
struct Closing {
    ws: u64,
    /// The run, by id; None for the whole workspace.
    run: Option<u32>,
    /// The worktrees that would go, with their uncommitted changes once
    /// counted.
    worktrees: Vec<(String, Option<Result<usize, String>>)>,
    remove: bool,
    remember: bool,
    /// Removal was remembered: close without asking, unless a worktree has
    /// changes. Nothing is drawn while they are counted.
    quiet: bool,
}

/// The new-run dialog. Its first page: a new worktree from a branch, or the
/// checkout as it is. Its second, for a new worktree that gets a container:
/// what of the host's the container is given.
struct NewRun {
    ws: usize,
    worktree: bool,
    /// None while they load.
    branches: Option<Result<Branches, String>>,
    base: usize,
    /// The new branch's name.
    name: Field,
    error: Option<String>,
    busy: bool,
    credentials: Option<Credentials>,
    /// The second page's option with the keys: the SSH agent or `gh`.
    pick: usize,
    /// The agent the run gets, the default to start.
    agent: AgentKind,
    /// The worktree made, when its container then failed: tried again
    /// without making it twice.
    made: Option<String>,
}

impl Root {
    /// The window, with the saved workspaces and their runs, and the places
    /// named on the command line added to them. With none at all, it opens
    /// on the add-workspace field.
    pub fn new(
        state: State,
        store: state::Store,
        notice: Option<String>,
        places: Vec<(Target, String)>,
        daemon: Arc<Daemon>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Whatever changes the window's state is saved soon after: a quit
        // that skips the handlers below, as a logout's SIGTERM does, loses
        // only the last moment.
        cx.observe_self(|this, cx| this.save_soon(cx)).detach();
        cx.on_app_quit(|this, cx| {
            this.save(cx);
            async {}
        })
        .detach();
        // Closing the window drops the root before the app's quit handlers
        // run, so it saves on its own.
        let root = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = root.update(cx, |this, cx| this.save(cx));
            true
        });
        cx.observe_window_activation(window, |this, window, cx| {
            this.in_front = window.is_window_active();
            // When it was last looked at, kept for the next launch.
            if !this.in_front {
                this.save(cx);
            }
            cx.notify();
        })
        .detach();
        // Follow the system between light and dark.
        cx.observe_window_appearance(window, |this, window, cx| {
            if this.appearance == Appearance::System {
                this.apply_theme(window, cx);
            }
        })
        .detach();
        // Times like "working · 4m" move on by themselves.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
        // Hidden pages left a long while, or any when memory runs low, are
        // dropped.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                if this.update(cx, |r, cx| r.drop_idle_pages(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        // Whether the shell on screen was left behind by its run.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                if this.update(cx, |r, cx| r.ask_shell_behind(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        let mut root = Self {
            workspaces: Vec::new(),
            active: 0,
            overview: false,
            agent_open: state.agent != AgentPane::Collapsed,
            agent_wide: state.agent == AgentPane::Wide,
            focus: cx.focus_handle(),
            new_run: None,
            refocus: false,
            add_workspace: None,
            hosts: Vec::new(),
            daemon,
            recent: state.recent,
            closing: None,
            close_removes_worktree: state.close_removes_worktree,
            sounds: state.sounds,
            theme_pair: state.theme,
            appearance: state.appearance,
            scrollback: state.scrollback,
            container_defaults: state.container,
            default_agent: state.default_agent,
            switching_agent: None,
            settings: None,
            agent_browser: Default::default(),
            handle: window.window_handle(),
            engine: cx.new(|_| {
                let profile = state::browser_profile()
                    .unwrap_or_else(|| std::env::temp_dir().join("ridgerunner-browser"));
                browser::Engine::new(profile)
            }),
            in_front: window.is_window_active(),
            notice,
            listening: std::collections::HashMap::new(),
            page_tabs: std::collections::HashMap::new(),
            discard: None,
            renaming: None,
            naming_branch: None,
            chip_panel: None,
            run_menu: None,
            closed_at: None,
            stack_pulls: std::collections::HashMap::new(),
            tab_menu: None,
            new_menu: None,
            edit_new_page: false,
            tab_scroll: ScrollHandle::new(),
            tab_in_view: Cell::new(None),
            tab_drag_speed: 0.,
            tab_drag_scrolling: None,
            tab_thumb_grab: None,
            store: std::cell::RefCell::new(store),
            unread: Vec::new(),
            saving: None,
        };
        cx.set_global(crate::file::PageEngine(root.engine.clone()));
        cx.set_global(state.sizes);
        cx.observe_global::<Sizes>(|this, cx| this.save_soon(cx))
            .detach();
        // The settings, before any terminal opens.
        term::set_scrollback_lines(root.scrollback as usize);
        root.apply_theme(window, cx);
        let colors = Theme::get(cx).terminal;
        // The active workspace, among those that open.
        let mut active = None;
        let mut unread = Vec::new();
        for (index, saved) in state.workspaces.into_iter().enumerate() {
            if index == state.active {
                active = Some(root.workspaces.len());
            }
            let saved = match saved {
                state::Kept::Read(saved) => saved,
                state::Kept::Unread(value, why) => {
                    unread.push(format!("one didn't read ({why})"));
                    root.unread.push(value);
                    continue;
                }
            };
            let Ok(target) = Target::parse(&saved.target) else {
                unread.push(format!(
                    "{}'s target {:?} didn't read",
                    saved.path, saved.target
                ));
                root.unread.extend(serde_json::to_value(&saved).ok());
                continue;
            };
            let host = root.host_for(target, cx);
            let mut ws = Workspace::new(host, saved.path, saved.devcontainer, cx);
            ws.want_run = saved.runs.get(saved.active_run).map(|r| r.id);
            for run in saved.runs {
                match run.container {
                    None => {
                        let place = ws.plain(run.cwd.as_deref().unwrap_or(&run.path));
                        ws.open_run(
                            run.id,
                            run.path.clone(),
                            place,
                            Some(run),
                            AgentKind::default(),
                            None,
                            colors,
                            cx,
                        );
                    }
                    Some(credentials) => ws.pending.push(Pending {
                        id: run.id,
                        path: run.path.clone(),
                        credentials,
                        error: None,
                        saved: run,
                    }),
                }
            }
            ws.settle(None);
            let ws_id = ws.id;
            let pending: Vec<_> = (ws.pending.iter())
                .map(|p| (p.id, p.path.clone(), p.credentials))
                .collect();
            root.workspaces.push(ws);
            for (id, path, credentials) in pending {
                root.container_run(
                    ws_id,
                    Some(id),
                    path,
                    credentials,
                    Start::default(),
                    cx,
                    move |root, result, _| {
                        if let (Err(e), Some(ws)) = (result, root.workspace_by_id(ws_id)) {
                            if let Some(p) = ws.pending.iter_mut().find(|p| p.id == id) {
                                p.error = Some(e);
                            }
                        }
                    },
                );
            }
        }
        if !unread.is_empty() {
            let kept = format!(
                "Saved workspaces left closed, and kept in the state file as they were: {}.",
                unread.join("; ")
            );
            eprintln!("ridge: {kept}");
            root.notice = Some(match root.notice.take() {
                Some(notice) => format!("{notice} {kept}"),
                None => kept,
            });
        }
        root.active = active
            .unwrap_or(0)
            .min(root.workspaces.len().saturating_sub(1));
        for (target, path) in places {
            let known = root
                .workspaces
                .iter()
                .position(|ws| ws.path == path && ws.host.read(cx).target == target);
            match known {
                Some(index) => root.active = index,
                None => {
                    let host = root.host_for(target, cx);
                    let mut ws = Workspace::new(host, path.clone(), false, cx);
                    let place = ws.plain(&path);
                    let start = Start {
                        agent: root.default_agent.unwrap_or_default(),
                        ..Start::default()
                    };
                    ws.add_run(path, place, start, colors, cx);
                    root.workspaces.push(ws);
                    root.active = root.workspaces.len() - 1;
                }
            }
        }
        if root.workspaces.is_empty() {
            root.open_add_workspace(window, cx);
        } else {
            root.focus_active(window, cx);
        }
        root.save(cx);
        root
    }

    /// The host for a target: the one already reached, or a new one.
    fn host_for(&mut self, target: Target, cx: &mut Context<Self>) -> Entity<Host> {
        if let Some(host) = self.hosts.iter().find(|h| h.read(cx).target == target) {
            return host.clone();
        }
        let daemon = self.daemon.clone();
        let host = cx.new(|cx| Host::new(target, daemon, cx));
        cx.observe(&host, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&host, |this, host, ev: &AgentChanged, cx| {
            this.agent_changed(host, ev, cx)
        })
        .detach();
        cx.subscribe(&host, |this, host, ev: &ConversationChanged, cx| {
            this.conversation_changed(host, ev, cx)
        })
        .detach();
        cx.subscribe(&host, |this, host, ev: &ToolCall, cx| {
            this.tool_call(host, ev, cx)
        })
        .detach();
        cx.subscribe(&host, |this, host, ev: &AgentMoved, cx| {
            this.agent_moved(host, ev, cx)
        })
        .detach();
        self.hosts.push(host.clone());
        host
    }

    /// Writes the workspaces and their runs down, for the next launch, when
    /// they changed since the last save.
    fn save(&self, cx: &App) {
        let state = self.state(cx);
        self.store.borrow_mut().save(&state);
    }

    /// Saves a moment after a change, so a burst of changes writes once.
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            return;
        }
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.saving = None;
                this.save(cx);
            });
        }));
    }

    /// What's kept for the next launch.
    fn state(&self, cx: &App) -> State {
        let workspaces = self
            .workspaces
            .iter()
            .map(|ws| SavedWorkspace {
                target: ws.host.read(cx).target.to_string(),
                path: ws.path.clone(),
                devcontainer: ws.devcontainer,
                runs: {
                    let mut runs: Vec<SavedRun> = (ws.runs.iter())
                        .map(|run| run.saved(cx))
                        .chain(ws.pending.iter().map(|p| p.saved.clone()))
                        .collect();
                    runs.sort_by_key(|r| r.id);
                    runs
                },
                active_run: {
                    let id = ws.run().map(|r| r.id).or(ws.want_run);
                    let mut ids: Vec<u32> = (ws.runs.iter().map(|r| r.id))
                        .chain(ws.pending.iter().map(|p| p.id))
                        .collect();
                    ids.sort();
                    id.and_then(|id| ids.iter().position(|i| *i == id))
                        .unwrap_or(0)
                },
            })
            .map(state::Kept::Read)
            .chain((self.unread.iter()).map(|v| state::Kept::Unread(v.clone(), String::new())))
            .collect();
        State {
            workspaces,
            active: self.active,
            recent: self.recent.clone(),
            close_removes_worktree: self.close_removes_worktree,
            sounds: self.sounds,
            theme: self.theme_pair,
            appearance: self.appearance,
            scrollback: self.scrollback,
            container: self.container_defaults,
            default_agent: self.default_agent,
            sizes: Sizes::get(cx),
            agent: match (self.agent_open, self.agent_wide) {
                (false, _) => AgentPane::Collapsed,
                (true, false) => AgentPane::Sidebar,
                (true, true) => AgentPane::Wide,
            },
        }
    }

    /// Listens to the files tab and file views of each run not yet listened
    /// to, for what they ask, and forgets those of runs gone.
    fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let views: Vec<(gpui::EntityId, u64, u32, Entity<ChangesView>)> = (self.workspaces.iter())
            .flat_map(|ws| {
                ws.runs
                    .iter()
                    .map(move |r| (r.changes.entity_id(), ws.id, r.id, r.changes.clone()))
            })
            .collect();
        self.make_page_tabs(window, cx);
        let pages: Vec<(gpui::EntityId, u64, u32, Entity<PageView>)> = (self.workspaces.iter())
            .flat_map(|ws| {
                ws.runs.iter().flat_map(move |r| {
                    r.tabs.iter().filter_map(move |t| match t {
                        Tab::Page { view: Some(v), .. } => {
                            Some((v.entity_id(), ws.id, r.id, v.clone()))
                        }
                        _ => None,
                    })
                })
            })
            .collect();
        let app: &App = cx;
        let files: Vec<(gpui::EntityId, u64, u32, Entity<FileView>)> = (self.workspaces.iter())
            .flat_map(|ws| {
                ws.runs.iter().flat_map(move |r| {
                    (r.tabs.iter())
                        .filter_map(|t| match t {
                            Tab::File { view: Some(v), .. } => Some(v.clone()),
                            _ => None,
                        })
                        .chain(
                            r.changes
                                .read(app)
                                .file_views()
                                .cloned()
                                .collect::<Vec<_>>(),
                        )
                        .map(move |v| (v.entity_id(), ws.id, r.id, v))
                })
            })
            .collect();
        let terminals: Vec<(gpui::EntityId, u64, u32, Entity<TerminalView>)> =
            (self.workspaces.iter())
                .flat_map(|ws| {
                    ws.runs.iter().flat_map(move |r| {
                        std::iter::once(r.agent.view.clone())
                            .chain(r.tabs.iter().filter_map(|t| match t {
                                Tab::Terminal(t) => Some(t.view.clone()),
                                _ => None,
                            }))
                            .map(move |v| (v.entity_id(), ws.id, r.id, v))
                    })
                })
                .collect();
        self.listening.retain(|id, _| {
            views.iter().any(|(v, ..)| v == id)
                || pages.iter().any(|(v, ..)| v == id)
                || files.iter().any(|(v, ..)| v == id)
                || terminals.iter().any(|(v, ..)| v == id)
        });
        for (id, ws, run, terminal) in terminals {
            if self.listening.contains_key(&id) {
                continue;
            }
            let subscription = cx.subscribe_in(
                &terminal,
                window,
                move |root, view, event: &LinkEvent, window, cx| {
                    root.terminal_link(ws, run, view.clone(), event, window, cx)
                },
            );
            self.listening.insert(id, vec![subscription]);
        }
        for (id, ws, run, file) in files {
            if self.listening.contains_key(&id) {
                continue;
            }
            let subscription =
                cx.subscribe_in(&file, window, move |root, _, OpenLink(url), window, cx| {
                    root.follow_link(ws, run, url, window, cx)
                });
            self.listening.insert(id, vec![subscription]);
        }
        for (id, ws, run, page) in pages {
            if self.listening.contains_key(&id) {
                continue;
            }
            let subscription = cx.subscribe(&page, move |root, _, event: &PageEvent, cx| {
                match event {
                    PageEvent::Title | PageEvent::Changed => {}
                    // A link that asks for a new window: another tab in the run.
                    PageEvent::NewWindow(url) => root.open_page(ws, run, url.clone(), cx),
                }
                cx.notify();
            });
            self.listening.insert(id, vec![subscription]);
        }
        for (id, ws, run, view) in views {
            if self.listening.contains_key(&id) {
                continue;
            }
            let subscription =
                cx.subscribe_in(
                    &view,
                    window,
                    move |root, _, event, window, cx| match event {
                        FilesEvent::OpenInTab(file) => {
                            root.open_file(ws, run, file.clone(), None, window, cx)
                        }
                        FilesEvent::AskClose(file) => {
                            root.discard = Some(Discard::Open(file.clone()));
                            cx.notify();
                        }
                    },
                );
            // The files open, the one shown and the tree's mode are kept.
            let changes = cx.observe(&view, |root, _, cx| root.save_soon(cx));
            self.listening.insert(id, vec![subscription, changes]);
        }
    }

    /// A tab, its bar over it, for each page and agent page that hasn't one,
    /// and none for a page gone.
    fn make_page_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let views: Vec<(Entity<PageView>, bool)> = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .flat_map(|r| r.tabs.iter())
            .filter_map(|t| match t {
                Tab::Page { view: Some(v), .. } => Some((v.clone(), false)),
                Tab::Agent { view: Some(v), .. } => Some((v.clone(), true)),
                _ => None,
            })
            .collect();
        self.page_tabs
            .retain(|id, _| views.iter().any(|(v, _)| v.entity_id() == *id));
        for (view, agents) in views {
            self.page_tabs.entry(view.entity_id()).or_insert_with(|| {
                cx.new(|cx| crate::page_tab::PageTab::new(view.clone(), agents, window, cx))
            });
        }
    }

    /// Shows a page in a run's tab.
    fn open_page(&mut self, ws: u64, run: u32, url: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(index) = workspace.runs.iter().position(|r| r.id == run) else {
            return;
        };
        workspace.active_run = index;
        workspace.open_page(url, cx);
        self.refocus = true;
        self.save(cx);
        cx.notify();
    }

    /// Asks for the shown run's pull request, if it wasn't asked for in the
    /// last minute.
    fn refresh_pull_request(&mut self, cx: &mut Context<Self>) {
        if self.overview {
            return;
        }
        let Some(ws) = self.workspaces.get_mut(self.active) else {
            return;
        };
        let Some(path) = ws.run().map(|r| r.path.clone()) else {
            return;
        };
        // Asked again each minute, and at once on another branch, as after
        // a checkout; a branch's pull request isn't shown on another.
        let branch = ws.host.read(cx).branch(&path).map(str::to_string);
        let asked = ws.pull_requests.get(&path);
        let same = asked.is_some_and(|a| a.branch == branch);
        if same && asked.is_some_and(|a| a.at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        let known = asked.filter(|_| same).and_then(|a| a.pull_request.clone());
        // The page last known, for a tab on it to follow the run to the
        // next branch's.
        let last_page = asked.and_then(|a| {
            (a.pull_request.as_ref().map(|p| p.url.clone())).or_else(|| a.last_page.clone())
        });
        let entry = AskedPullRequest {
            at: Instant::now(),
            branch: branch.clone(),
            pull_request: known,
            last_page: last_page.clone(),
        };
        ws.pull_requests.insert(path.clone(), entry);
        let ws_id = ws.id;
        let this = cx.entity().downgrade();
        ws.host.update(cx, |h, _| {
            h.pull_request(path.clone(), move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    let Some(ws) = root.workspace_by_id(ws_id) else {
                        return;
                    };
                    match result {
                        Ok(pr) => {
                            let page = pr.as_ref().map(|p| p.url.clone());
                            let entry = AskedPullRequest {
                                at: Instant::now(),
                                branch,
                                pull_request: pr,
                                last_page: last_page.clone(),
                            };
                            ws.pull_requests.insert(path.clone(), entry);
                            if let (Some(old), Some(new)) = (last_page, page) {
                                if old != new {
                                    root.follow_pull_request(ws_id, &path, &old, &new, cx);
                                }
                            }
                        }
                        Err(e) => eprintln!("ridge: {path}: pull request: {e}"),
                    }
                    cx.notify();
                });
            })
        });
    }

    /// A link rendered markdown followed: a file of the run opens in a file
    /// tab, a web page in a page tab; anything else stays where it is.
    fn follow_link(
        &mut self,
        ws: u64,
        run: u32,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if url.starts_with("http://") || url.starts_with("https://") {
            return self.open_page(ws, run, url.to_string(), cx);
        }
        let Some(path) = url.strip_prefix("file://") else {
            return;
        };
        let path = crate::markdown::url_path(path.split(['#', '?']).next().unwrap_or(path));
        let root = (self.workspaces.iter())
            .find(|w| w.id == ws)
            .and_then(|w| w.runs.iter().find(|r| r.id == run))
            .map(|r| format!("{}/", r.path));
        if let Some(file) = root.and_then(|root| path.strip_prefix(&root).map(String::from)) {
            self.show_file(ws, run, file, None, window, cx);
        }
    }

    /// A link in a terminal's text, held with Ctrl: whether it leads
    /// anywhere, told the terminal, or opened, clicked.
    fn terminal_link(
        &mut self,
        ws: u64,
        run: u32,
        view: Entity<TerminalView>,
        event: &LinkEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (link, open) = match event {
            LinkEvent::Check(link) => (link.clone(), false),
            LinkEvent::Open(link) => (link.clone(), true),
        };
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let Some(r) = workspace.runs.iter().find(|r| r.id == run) else {
            return;
        };
        let host = workspace.host.clone();
        let mut place = terminal_link::RunPaths {
            path: r.path.clone(),
            cwd: r.place.cwd.clone(),
            container: r.place.container.is_some(),
            folder: None,
            local: host.read(cx).target.hops.is_empty(),
        };
        let session = (std::iter::once(&r.agent))
            .chain(r.tabs.iter().filter_map(|t| match t {
                Tab::Terminal(t) => Some(t),
                _ => None,
            }))
            .find(|t| t.view == view)
            .map(|t| t.session.clone());
        let (this, handle) = (cx.entity().downgrade(), window.window_handle());
        let wants_folder = place.wants_folder(&link);
        let follow = move |place, cx: &mut App| {
            follow_link(this, handle, ws, run, view, link, open, place, host, cx)
        };
        match session.filter(|_| wants_folder) {
            // A relative path the shell gave no folder for, as bash gives
            // none unless set up to: from the folder its program is in.
            Some(session) => r.place.host.clone().update(cx, |h, _| {
                h.session_cwd(session, move |folder, cx| {
                    place.folder = folder;
                    follow(place, cx)
                })
            }),
            None => follow(place, cx),
        }
    }

    /// Opens what a terminal's link led to: a file of the run in its files
    /// tab, another in a tab of its own, or a page.
    fn open_reference(
        &mut self,
        ws: u64,
        run: u32,
        opening: terminal_link::Opening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = |line: Option<u32>, column: Option<u32>| line.map(|l| (l, column.unwrap_or(1)));
        match opening {
            terminal_link::Opening::RunFile { file, line, column } => {
                self.show_file(ws, run, file, at(line, column), window, cx)
            }
            terminal_link::Opening::File { path, line, column } => {
                self.open_file(ws, run, path, at(line, column), window, cx)
            }
            terminal_link::Opening::Page(url) => self.open_page(ws, run, url, cx),
        }
    }

    /// Opens a file of a run in its files tab, at a line and column from 1
    /// if given, and shows the tab.
    fn show_file(
        &mut self,
        ws: u64,
        run: u32,
        file: String,
        at: Option<(u32, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(index) = workspace.runs.iter().position(|r| r.id == run) else {
            return;
        };
        workspace.active_run = index;
        let run = &mut workspace.runs[index];
        run.showing_changes = true;
        run.changes.update(cx, |v, cx| v.open_file(file, at, cx));
        self.focus_active(window, cx);
        self.save(cx);
        cx.notify();
    }

    /// Closes the file asked about, and its unsaved edits go.
    fn confirm_discard(&mut self, discard: Discard, window: &mut Window, cx: &mut Context<Self>) {
        match discard {
            Discard::Tab(index) => self.close_tab(index, window, cx),
            Discard::Open(file) => {
                self.discard = None;
                if let Some(run) = self.workspace().and_then(|ws| ws.run()) {
                    run.changes
                        .update(cx, |v, cx| v.close_file(&file, true, cx));
                }
                self.focus_active(window, cx);
                self.save(cx);
                cx.notify();
            }
        }
    }

    /// Opens a file of a run, or a full path outside it, in a tab, at a
    /// line and column from 1 if given.
    fn open_file(
        &mut self,
        ws: u64,
        run: u32,
        file: String,
        at: Option<(u32, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.engine.clone();
        let Some(workspace) = self.workspace_by_id(ws) else {
            return;
        };
        let Some(index) = workspace.runs.iter().position(|r| r.id == run) else {
            return;
        };
        workspace.active_run = index;
        workspace.open_file(file, at, &engine, window, cx);
        self.focus_active(window, cx);
        self.save(cx);
        cx.notify();
    }

    fn workspace_by_id(&mut self, id: u64) -> Option<&mut Workspace> {
        self.workspaces.iter_mut().find(|ws| ws.id == id)
    }

    /// The run, of any workspace, with the shell tab `session`.
    fn run_with_terminal(&mut self, session: &str) -> Option<&mut Run> {
        (self.workspaces.iter_mut())
            .flat_map(|ws| ws.runs.iter_mut())
            .find(|r| r.has_terminal(session))
    }

    /// Asks where the shell on screen is, for its bar when the run has
    /// moved on without it. Not for a run in a container, whose folders are
    /// its own.
    fn ask_shell_behind(&mut self, cx: &mut Context<Self>) {
        if self.overview || (self.agent_open && self.agent_wide) {
            return;
        }
        let Some(run) = self.workspaces.get(self.active).and_then(|ws| ws.run()) else {
            return;
        };
        if run.showing_changes || run.place.container.is_some() {
            return;
        }
        let Some(Tab::Terminal(tab)) = run.active() else {
            return;
        };
        let (session, path, host) = (
            tab.session.clone(),
            run.path.clone(),
            run.place.host.clone(),
        );
        let root = cx.weak_entity();
        host.clone().update(cx, |h, _| {
            h.shell_worktrees(session.clone(), path.clone(), move |worktrees, cx| {
                let _ = root.update(cx, |this, cx| {
                    let run = (this.workspaces.iter_mut())
                        .flat_map(|ws| ws.runs.iter_mut())
                        .find(|r| r.place.host == host && r.has_terminal(&session));
                    if let Some(run) = run
                        && run.shell_answered(&session, &path, worktrees)
                    {
                        cx.notify();
                    }
                });
            })
        });
    }

    /// Drops the hidden pages `memory::pages_to_drop` picks.
    fn drop_idle_pages(&mut self, cx: &mut Context<Self>) {
        let app: &App = cx;
        let pages: Vec<(usize, usize, usize, Option<Duration>, bool)> = (self.workspaces.iter())
            .enumerate()
            .flat_map(|(w, ws)| {
                ws.pages().map(move |(r, t, v)| {
                    let v = v.read(app);
                    (w, r, t, v.hidden_for(), v.typed())
                })
            })
            .collect();
        if pages.iter().all(|p| p.3.is_none()) {
            return;
        }
        let summary: Vec<_> = pages.iter().map(|p| (p.3, p.4)).collect();
        let drop = crate::memory::pages_to_drop(&summary, crate::memory::low());
        for &i in &drop {
            let (w, r, t, ..) = pages[i];
            self.workspaces[w].drop_page(r, t, cx);
        }
        if !drop.is_empty() {
            cx.notify();
        }
    }

    fn workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active)
    }

    /// Focus the active tab's terminal, or the agent when there is none.
    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace().filter(|_| !self.overview) else {
            window.focus(&self.focus, cx);
            return;
        };
        let Some(run) = ws.run() else {
            window.focus(&self.focus, cx);
            return;
        };
        let focus = match (run.showing_changes, run.active()) {
            (true, _) => run.changes.read(cx).focus.clone(),
            (false, Some(Tab::Terminal(tab))) => tab.view.read(cx).focus.clone(),
            (
                false,
                Some(Tab::File {
                    view: Some(view), ..
                }),
            ) => view.read(cx).focus(cx),
            (
                false,
                Some(Tab::Page {
                    view: Some(view), ..
                }),
            ) => view.read(cx).focus_handle(cx),
            (
                false,
                Some(
                    Tab::File { view: None, .. }
                    | Tab::Page { view: None, .. }
                    | Tab::Agent { view: None, .. },
                ),
            ) => return,
            (
                false,
                Some(Tab::Agent {
                    view: Some(view), ..
                }),
            ) => view.read(cx).focus_handle(cx),
            (false, None) => run.agent.view.read(cx).focus.clone(),
        };
        window.focus(&focus, cx);
    }

    fn select_run(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            if index < ws.runs.len() {
                ws.active_run = index;
                self.focus_active(window, cx);
                self.save(cx);
                cx.notify();
            }
        }
    }

    /// Sounds, and a notification when the window is behind, for a run that
    /// isn't on screen.
    fn agent_changed(&mut self, host: Entity<Host>, ev: &AgentChanged, cx: &mut Context<Self>) {
        let found = self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            (ws.runs.iter())
                .position(|r| r.agent.session == ev.session && r.place.host == host)
                .map(|r| (w, r))
        });
        let Some((w, r)) = found else { return };
        if self.in_front && self.on_screen(w, r) {
            return;
        }
        match ev.state {
            AgentState::NeedsYou => {
                if self.sounds {
                    attention::play(Sound::NeedsYou);
                }
                if !self.in_front {
                    let ws = &self.workspaces[w];
                    let run = &ws.runs[r];
                    let branch = (ws.host.read(cx).branch(&run.path))
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("run {}", run.id));
                    attention::notify(format!("{} needs you", ws.name), branch);
                }
            }
            AgentState::Done if self.sounds => attention::play(Sound::Done),
            _ => {}
        }
    }

    /// Keeps a run's conversation as its agent reports it, to resume by.
    fn conversation_changed(
        &mut self,
        host: Entity<Host>,
        ev: &ConversationChanged,
        cx: &mut Context<Self>,
    ) {
        let run = (self.workspaces.iter_mut())
            .flat_map(|ws| ws.runs.iter_mut())
            .find(|r| r.agent.session == ev.session && r.place.host == host);
        let Some(run) = run else { return };
        if run.conversation == ev.conversation {
            return;
        }
        run.conversation = ev.conversation.clone();
        let command = run.kind.command(&run.conversation, None);
        host.update(cx, |h, _| h.set_command(&ev.session, command));
        self.save(cx);
    }

    /// The run follows its agent into another worktree of its repository.
    /// A run in a container stays: its agent's folders are the
    /// container's, not the workspace host's, where the run's files are.
    fn agent_moved(&mut self, host: Entity<Host>, ev: &AgentMoved, cx: &mut Context<Self>) {
        let found = self.workspaces.iter_mut().find_map(|ws| {
            let run =
                (ws.runs.iter()).find(|r| r.agent.session == ev.session && r.place.host == host)?;
            let (here, id) = (
                run.place.container.is_none() && run.place.host == ws.host,
                run.id,
            );
            here.then_some((ws, id))
        });
        let Some((ws, run)) = found else { return };
        if !ws.move_run(run, ev.worktree.clone(), cx) {
            self.notice = Some(format!(
                "The agent moved to {}; the run stays, with unsaved edits here",
                ev.worktree
            ));
        }
        self.save(cx);
        cx.notify();
    }

    /// The run is the one shown, though the window may be behind.
    fn on_screen(&self, w: usize, r: usize) -> bool {
        !self.overview && w == self.active && self.workspaces[w].active_run == r
    }

    /// The runs that need you, oldest first, by workspace and run index.
    fn queue(&self, cx: &App) -> Vec<(usize, usize)> {
        let mut queue: Vec<(Instant, usize, usize)> = (self.workspaces.iter().enumerate())
            .flat_map(|(w, ws)| {
                ws.runs
                    .iter()
                    .enumerate()
                    .filter_map(move |(r, run)| match run.state(cx) {
                        (RunState::NeedsYou, at) => Some((at.unwrap_or_else(Instant::now), w, r)),
                        _ => None,
                    })
            })
            .collect();
        queue.sort_by_key(|(at, ..)| *at);
        queue.into_iter().map(|(_, w, r)| (w, r)).collect()
    }

    /// Goes to the oldest run that needs you, after the one on screen, with
    /// its agent in view.
    fn next_needing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let queue = self.queue(cx);
        let Some(&(w, r)) = (queue.iter())
            .find(|(w, r)| !self.on_screen(*w, *r))
            .or(queue.first())
        else {
            return;
        };
        self.workspaces[w].active_run = r;
        self.agent_open = true;
        self.select_workspace(w, window, cx);
        if let Some(run) = self.workspace().and_then(|ws| ws.run()) {
            let agent = run.agent.view.read(cx).focus.clone();
            window.focus(&agent, cx);
        }
    }

    fn show_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overview = true;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Opens a run, from the overview.
    fn open_run(&mut self, ws: usize, run: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(workspace) = self.workspaces.get_mut(ws) {
            workspace.active_run = run.min(workspace.runs.len().saturating_sub(1));
            self.select_workspace(ws, window, cx);
        }
    }

    fn select_workspace(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.workspaces.len() {
            self.active = index;
            self.overview = false;
            self.focus_active(window, cx);
            self.save(cx);
            cx.notify();
        }
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A tab chosen, by its keys, shows the tabs again.
        self.agent_wide = false;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.select_tab(index);
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Selects the files tab at 0, else the run's tab before `position`.
    fn select_position(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        match position {
            0 => self.select_changes(window, cx),
            n => self.select_tab(n - 1, window, cx),
        }
    }

    fn select_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_wide = false;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.select_changes();
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    fn new_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let colors = Theme::get(cx).terminal;
        self.agent_wide = false;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.add_shell(colors, cx);
            self.focus_active(window, cx);
            // Saved now, as `ridged` has the shell: one left out of the
            // file would be found by the next shell given its name.
            self.save(cx);
            cx.notify();
        }
    }

    /// A blank page tab at the end of the run, its address field ready.
    fn new_page(&mut self, cx: &mut Context<Self>) {
        self.new_menu = None;
        self.agent_wide = false;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.add_page(cx);
            self.edit_new_page = true;
            self.save(cx);
            cx.notify();
        }
    }

    /// Puts the keys in the address field of the page tab just opened, once
    /// its page and bar are made, which takes a frame or two.
    fn edit_new_page_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.edit_new_page {
            return;
        }
        let view = (self.workspace().and_then(|ws| ws.run())).and_then(|run| match run.active() {
            Some(Tab::Page { view, .. }) => Some(view.clone()),
            _ => None,
        });
        match view {
            Some(Some(view)) => match self.page_tabs.get(&view.entity_id()).cloned() {
                Some(tab) => {
                    self.edit_new_page = false;
                    tab.update(cx, |tab, cx| tab.edit_address(window, cx));
                }
                None => cx.notify(),
            },
            Some(None) => cx.notify(),
            // Something else was shown meanwhile.
            None => self.edit_new_page = false,
        }
    }

    /// The "+" menu: a shell or a page.
    fn new_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.new_menu?;
        let item = |id: &'static str, label: &'static str, key: &'static str| {
            div()
                .id(id)
                .flex()
                .justify_between()
                .gap(px(18.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(t.text)
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .child(label)
                .child(div().text_size(px(11.)).text_color(t.faint).child(key))
        };
        let menu = div()
            .min_w(px(190.))
            .p(px(4.))
            .flex()
            .flex_col()
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(8.))
            .shadow_lg()
            .text_size(px(12.5))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.new_menu = None;
                cx.notify();
            }))
            .child(
                item("new-menu-shell", "Shell", "Ctrl+Shift+T").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.new_menu = None;
                        this.new_shell(window, cx);
                    },
                )),
            )
            .child(
                item("new-menu-page", "Page", "Ctrl+Shift+B")
                    .on_click(cx.listener(|this, _, _, cx| this.new_page(cx))),
            );
        Some(deferred(anchored().position(at).child(menu)).into_any_element())
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let dirty = (self.workspace().and_then(|ws| ws.run()))
            .and_then(|run| run.tabs.get(index))
            .is_some_and(|tab| tab.dirty(cx));
        if dirty && self.discard != Some(Discard::Tab(index)) {
            self.discard = Some(Discard::Tab(index));
            cx.notify();
            return;
        }
        self.discard = None;
        // Both name a tab by its place, which closing moves.
        self.renaming = None;
        self.tab_menu = None;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.close_tab(index, cx);
            self.focus_active(window, cx);
            // Saved now, as `ridged` has let a closed shell go: one left in
            // the file would start again.
            self.save(cx);
            cx.notify();
        }
    }

    /// Moves the active run's tab at `from` to `to`: a tab dropped on
    /// another.
    fn move_tab(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Each names a tab by its place, which moving changes.
        self.renaming = None;
        self.tab_menu = None;
        if matches!(self.discard, Some(Discard::Tab(_))) {
            self.discard = None;
        }
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.move_tab(from, to);
            self.focus_active(window, cx);
            self.save(cx);
            cx.notify();
        }
    }

    /// While a tab is dragged, scrolls the row when it's held within
    /// `TAB_DRAG_EDGE` of either end, or past it: faster the nearer the end,
    /// so a tab can be dropped on one scrolled out of sight.
    fn drag_tab_near_end(&mut self, ev: &DragMoveEvent<DraggedTab>, cx: &mut Context<Self>) {
        let (at, row) = (ev.event.position, ev.bounds);
        // Only along the row: a tab dragged well below it is being dropped
        // somewhere else.
        let along = at.y > row.top() - px(TAB_DRAG_EDGE) && at.y < row.bottom() + px(TAB_DRAG_EDGE);
        let from_start = f32::from(at.x - row.left());
        let from_end = f32::from(row.right() - at.x);
        let nearness = |d: f32| ((TAB_DRAG_EDGE - d) / TAB_DRAG_EDGE).clamp(0., 1.);
        self.tab_drag_speed = match along {
            true if from_start < TAB_DRAG_EDGE => -nearness(from_start) * TAB_DRAG_SPEED,
            true if from_end < TAB_DRAG_EDGE => nearness(from_end) * TAB_DRAG_SPEED,
            _ => 0.,
        };
        if self.tab_drag_speed == 0. || self.tab_drag_scrolling.is_some() {
            return;
        }
        self.tab_drag_scrolling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let going = this.update(cx, |this, cx| {
                    if this.tab_drag_speed == 0. || !cx.has_active_drag() {
                        this.tab_drag_scrolling = None;
                        return false;
                    }
                    let (offset, max) = (this.tab_scroll.offset(), this.tab_scroll.max_offset());
                    let x = (offset.x - px(this.tab_drag_speed)).clamp(-max.x, px(0.));
                    if x != offset.x {
                        this.tab_scroll.set_offset(gpui::point(x, offset.y));
                        cx.notify();
                    }
                    true
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        }));
    }

    /// The row of tabs, with a thin scrollbar along its bottom, as VS Code
    /// has, while the mouse is over it and tabs are out of sight. The scroll
    /// offsets are those of the frame before: once this one is drawn, it's
    /// drawn again if they say otherwise.
    fn tab_strip(
        &self,
        row: Stateful<Div>,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scroll = self.tab_scroll.clone();
        let seen = |s: &ScrollHandle| (s.offset().x, s.max_offset().x, s.bounds().size.width);
        let drawn = seen(&scroll);
        let view = cx.entity_id();
        window.on_next_frame(move |_, cx| {
            if seen(&scroll) != drawn {
                cx.notify(view);
            }
        });
        let (offset, max, width) = drawn;
        let span = thumb_span(f32::from(offset), f32::from(max), f32::from(width));
        let dragging = self.tab_thumb_grab.is_some() && cx.has_active_drag();
        let (shown, hovered) = (t.muted.opacity(0.4), t.muted.opacity(0.8));
        let thumb = span.map(|(left, w)| {
            div()
                .id("tab-thumb")
                .absolute()
                .bottom_0()
                .left(px(left))
                .w(px(w))
                .h(px(TAB_THUMB))
                .occlude()
                .when(dragging, |d| d.bg(hovered))
                .when(!dragging, |d| {
                    d.group_hover("tab-strip", move |s| s.bg(shown))
                        .hover(move |s| s.bg(hovered))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        this.tab_thumb_grab = Some((ev.position.x, this.tab_scroll.offset().x));
                        cx.stop_propagation();
                    }),
                )
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_drag(TabThumb, |_, _, _, cx| cx.new(|_| gpui::EmptyView))
        });
        div()
            .group("tab-strip")
            .relative()
            .min_w_0()
            .h_full()
            .flex()
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<TabThumb>, _, cx| {
                this.drag_tab_thumb(ev.event.position.x, cx)
            }))
            .child(row)
            .children(thumb)
    }

    /// Scrolls the row of tabs as its scrollbar's thumb is dragged to `x`.
    fn drag_tab_thumb(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some((start, from)) = self.tab_thumb_grab else {
            return;
        };
        let (max, width) = (
            self.tab_scroll.max_offset().x,
            self.tab_scroll.bounds().size.width,
        );
        let Some((_, thumb)) = thumb_span(f32::from(from), f32::from(max), f32::from(width)) else {
            return;
        };
        let travel = f32::from(width) - thumb;
        if travel <= 0. {
            return;
        }
        let moved = f32::from(x - start) * f32::from(max) / travel;
        let offset = self.tab_scroll.offset();
        let to = (from - px(moved)).clamp(-max, px(0.));
        if to != offset.x {
            self.tab_scroll.set_offset(gpui::point(to, offset.y));
            cx.notify();
        }
    }

    /// Starts renaming the active run's tab at `index`, from its title.
    fn start_rename(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = (self.workspace().and_then(|ws| ws.run()))
            .and_then(|run| run.tabs.get(index))
            .map(|tab| tab.title(cx))
        else {
            return;
        };
        self.tab_menu = None;
        let name = field::state(&title, "", window, cx);
        field::focus(&name, window, cx);
        self.renaming = Some((index, name));
        cx.notify();
    }

    /// Ends a rename: keeps the name typed, or drops it. A name left as the
    /// title isn't given, so a page's title can still change; an empty one
    /// goes back to the title.
    fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((index, name)) = self.renaming.take() else {
            return;
        };
        let text = field::value(&name, cx);
        if keep {
            let tab = (self.workspaces.get_mut(self.active))
                .and_then(|ws| ws.runs.get_mut(ws.active_run))
                .and_then(|run| run.tabs.get_mut(index));
            if let Some(tab) = tab {
                if tab.name().is_some() || text.trim() != tab.title(cx) {
                    tab.rename(&text);
                }
            }
            self.save(cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Keys while a tab is renamed, those its field leaves: Enter keeps the
    /// name, Esc drops it. Whether it took `key`.
    fn rename_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            "enter" => self.finish_rename(true, window, cx),
            "escape" => self.finish_rename(false, window, cx),
            _ => return false,
        }
        true
    }

    /// Ctrl+Shift+A: opens the agent sidebar, focuses the agent, or, with
    /// the agent focused, closes the sidebar.
    fn toggle_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.workspace().and_then(|ws| ws.run()) else {
            return;
        };
        let agent = run.agent.view.read(cx).focus.clone();
        if self.agent_open && !agent.is_focused(window) {
            window.focus(&agent, cx);
            cx.notify();
        } else {
            self.show_agent(!self.agent_open, window, cx);
        }
    }

    /// Opens the agent sidebar, with the agent focused, or closes it: its
    /// buttons.
    fn show_agent(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_open = open;
        self.agent_wide &= open;
        self.save(cx);
        let agent = (self.workspace().and_then(|ws| ws.run()))
            .map(|run| run.agent.view.read(cx).focus.clone());
        match agent {
            Some(agent) if open => window.focus(&agent, cx),
            _ => self.focus_active(window, cx),
        }
        cx.notify();
    }

    /// Widens the agent to fill the run, or narrows it to the sidebar: its
    /// ⇤ and ⇥.
    fn widen_agent(&mut self, wide: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_wide = wide;
        self.save(cx);
        if let Some(run) = self.workspace().and_then(|ws| ws.run()) {
            let agent = run.agent.view.read(cx).focus.clone();
            window.focus(&agent, cx);
        }
        cx.notify();
    }

    /// Brings up the container of a run in `path`, the checkout or a
    /// worktree of workspace `ws`, and opens the run in it: under `id` for a
    /// saved run, else as a new one, started as `start` says. `done` hears
    /// how it went.
    fn container_run(
        &mut self,
        ws: u64,
        id: Option<u32>,
        path: String,
        credentials: Credentials,
        start: Start,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static,
    ) {
        let Some(host) = self.workspace_by_id(ws).map(|w| w.host.clone()) else {
            return done(self, Err("its workspace has closed".into()), cx);
        };
        let this = cx.entity().downgrade();
        host.update(cx, |h, _| {
            h.devcontainer_up(
                path.clone(),
                credentials.ssh_agent,
                credentials.gh,
                credentials.claude,
                move |result, cx| {
                    let _ = this.update(cx, |root, cx| {
                        let result = result.map(|container| {
                            for note in &container.notes {
                                eprintln!("ridge: {path}: {note}");
                            }
                            root.open_in_container(ws, id, path, container, credentials, start, cx)
                        });
                        done(root, result, cx);
                        root.save(cx);
                        cx.notify();
                    });
                },
            )
        });
    }

    fn open_in_container(
        &mut self,
        ws: u64,
        id: Option<u32>,
        path: String,
        container: Container,
        credentials: Credentials,
        start: Start,
        cx: &mut Context<Self>,
    ) {
        let colors = Theme::get(cx).terminal;
        let Some(target) = self
            .workspaces
            .iter()
            .find(|w| w.id == ws)
            .map(|w| w.host.read(cx).target.clone())
        else {
            return;
        };
        let host = self.host_for(container_target(&target, &container), cx);
        let place = RunPlace {
            host,
            cwd: container.folder.clone(),
            env: container.env.clone(),
            container: Some((container, credentials)),
        };
        let Some(ws) = self.workspace_by_id(ws) else {
            return;
        };
        match id {
            Some(id) => {
                let before = ws.run().map(|r| r.id);
                let saved = (ws.pending.iter().find(|p| p.id == id)).map(|p| p.saved.clone());
                ws.open_run(id, path, place, saved, start.agent, None, colors, cx);
                ws.settle(before);
            }
            None => ws.add_run(path, place, start, colors, cx),
        }
    }

    fn open_new_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overview || self.workspace().is_none() {
            return;
        }
        self.start_new_run(cx);
        window.focus(&self.focus, cx);
    }

    /// Opens the new-run dialog on the active workspace.
    fn start_new_run(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace() else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        self.new_run = Some(NewRun {
            ws: self.active,
            worktree: true,
            branches: None,
            base: 0,
            // What a branch name can hold, near enough: git refuses the rest.
            name: Field::new("", "feat/…").allowing(|name| {
                name.chars()
                    .all(|c| c.is_alphanumeric() || "-_./".contains(c))
            }),
            error: None,
            busy: false,
            credentials: None,
            pick: 0,
            agent: self.default_agent.unwrap_or_default(),
            made: None,
        });
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.list_branches(path, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    if let Some(dialog) = root.new_run.as_mut() {
                        if let Ok(branches) = &result {
                            dialog.base = branches
                                .current
                                .as_ref()
                                .and_then(|c| branches.list.iter().position(|b| b == c))
                                .unwrap_or(0);
                        }
                        // Not a repository: only the checkout as it is.
                        dialog.worktree = result.is_ok();
                        dialog.branches = Some(result);
                    }
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn close_new_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_run = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Starts the run the dialog describes: in the checkout, or in a new
    /// worktree; in its container, in a devcontainer workspace, after the
    /// second page for a new worktree.
    fn start_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = self.container_defaults;
        let colors = Theme::get(cx).terminal;
        let Some(dialog) = self.new_run.as_mut().filter(|d| !d.busy) else {
            return;
        };
        let Some(ws) = self.workspaces.get_mut(dialog.ws) else {
            return;
        };
        let ws_id = ws.id;
        let start = Start {
            agent: dialog.agent,
            ..Start::default()
        };
        if !dialog.worktree {
            let path = ws.path.clone();
            if ws.devcontainer {
                // The checkout's container, shared by the runs in it.
                dialog.busy = true;
                dialog.error = None;
                return self.container_run(
                    ws_id,
                    None,
                    path,
                    defaults,
                    start.clone(),
                    cx,
                    Self::container_started,
                );
            }
            let place = ws.plain(&path);
            ws.add_run(path, place, start.clone(), colors, cx);
            self.save(cx);
            self.close_new_run(window, cx);
            return;
        }
        let name = dialog.name.text.trim().to_string();
        let base = match &dialog.branches {
            Some(Ok(branches)) => branches.list.get(dialog.base).cloned(),
            _ => None,
        };
        let Some(base) = base else { return };
        if name.is_empty() {
            dialog.error = Some("The new branch needs a name.".into());
            cx.notify();
            return;
        }
        if ws.devcontainer && dialog.credentials.is_none() {
            dialog.credentials = Some(defaults);
            dialog.error = None;
            cx.notify();
            return;
        }
        let credentials = dialog.credentials;
        dialog.busy = true;
        dialog.error = None;
        if let (Some(folder), Some(credentials)) = (dialog.made.clone(), credentials) {
            return self.container_run(
                ws_id,
                None,
                folder,
                credentials,
                start.clone(),
                cx,
                Self::container_started,
            );
        }
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let this = cx.entity().downgrade();
        host.update(cx, |host, cx| {
            host.add_worktree(
                path,
                name,
                base,
                move |result, cx| {
                    let _ = this.update(cx, |root, cx| {
                        match (result, credentials) {
                            (Ok(folder), Some(credentials)) => {
                                if let Some(dialog) = root.new_run.as_mut() {
                                    dialog.made = Some(folder.clone());
                                }
                                root.container_run(
                                    ws_id,
                                    None,
                                    folder,
                                    credentials,
                                    start.clone(),
                                    cx,
                                    Self::container_started,
                                );
                            }
                            (Ok(folder), None) => {
                                if let Some(ws) = root.workspace_by_id(ws_id) {
                                    let place = ws.plain(&folder);
                                    ws.add_run(folder, place, start.clone(), colors, cx);
                                }
                                root.save(cx);
                                root.new_run = None;
                                root.refocus = true;
                            }
                            (Err(e), _) => {
                                if let Some(dialog) = root.new_run.as_mut() {
                                    dialog.busy = false;
                                    dialog.error = Some(e);
                                }
                            }
                        }
                        cx.notify();
                    });
                },
                cx,
            )
        });
        cx.notify();
    }

    /// A new run's container came up, or didn't.
    fn container_started(&mut self, result: Result<(), String>, _: &mut Context<Self>) {
        match result {
            Ok(()) => {
                self.new_run = None;
                self.refocus = true;
            }
            Err(e) => {
                if let Some(dialog) = self.new_run.as_mut() {
                    dialog.busy = false;
                    dialog.error = Some(e);
                }
            }
        }
    }

    /// Keys while the new-run dialog is open, those its field leaves and
    /// those it takes before the field: Enter, Esc, Tab, and ↑ and ↓ for
    /// the branches. Whether it took `key`.
    fn dialog_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.new_run.as_mut() else {
            return false;
        };
        let count = match &dialog.branches {
            Some(Ok(b)) => b.list.len(),
            _ => 0,
        };
        if let Some(credentials) = dialog.credentials.as_mut() {
            if dialog.busy {
                return true;
            }
            match key {
                "escape" => dialog.credentials = None,
                "enter" => self.start_run(window, cx),
                "up" => dialog.pick = (dialog.pick + 2) % 3,
                "down" | "tab" => dialog.pick = (dialog.pick + 1) % 3,
                "space" => match dialog.pick {
                    0 => credentials.claude = !credentials.claude,
                    1 => credentials.ssh_agent = !credentials.ssh_agent,
                    _ => credentials.gh = !credentials.gh,
                },
                _ => return false,
            }
            cx.notify();
            return true;
        }
        match key {
            "escape" => {
                self.close_new_run(window, cx);
                return true;
            }
            // Its error stays: starting may have set it.
            "enter" => {
                self.start_run(window, cx);
                return true;
            }
            "tab" if count > 0 => dialog.worktree = !dialog.worktree,
            "up" if count > 0 => dialog.base = (dialog.base + count - 1) % count,
            "down" if count > 0 => dialog.base = (dialog.base + 1) % count,
            _ => return false,
        }
        if let Some(dialog) = self.new_run.as_mut() {
            dialog.error = None;
        }
        cx.notify();
        true
    }

    /// The new-run dialog's field, at each frame: made if it isn't, and
    /// given the keys while it's shown; the dialog has them otherwise.
    fn show_new_run_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.new_run.as_mut() else {
            return;
        };
        if dialog.worktree && dialog.credentials.is_none() {
            dialog.name.show(window, cx, |root: &mut Self, cx| {
                if let Some(dialog) = root.new_run.as_mut() {
                    dialog.name.pull(cx);
                    dialog.error = None;
                }
                cx.notify();
            });
        } else if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
    }

    /// A key a dialog may take before its field does, from the field's
    /// action for it: ↑ and ↓ for a list, Tab, ← and →.
    fn field_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let took = if self.add_workspace.is_some() {
            self.add_workspace_key(key, gpui::Modifiers::default(), window, cx)
        } else if self.new_run.is_some() && self.renaming.is_none() {
            self.dialog_key(key, window, cx)
        } else {
            false
        };
        // A tab has no place in a name, a host or a folder.
        let field = self.add_workspace.is_some()
            || self.new_run.is_some()
            || self.renaming.is_some()
            || self.naming_branch.is_some();
        if took || (field && key == "tab") {
            cx.stop_propagation();
        }
    }

    /// The app's keys, before the terminal sees them.
    fn capture_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding_key(ev, window, cx) || self.switch_agent_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.settings.is_some() {
            self.settings_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        let m = ev.keystroke.modifiers;
        if m.control && !m.shift && !m.alt && ev.keystroke.key == "," {
            self.open_settings(cx);
            cx.stop_propagation();
            return;
        }
        // The rest go to the name's field.
        if self.renaming.is_some() {
            if self.rename_key(&ev.keystroke.key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.naming_branch.is_some() {
            if self.naming_branch_key(&ev.keystroke.key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if ev.keystroke.key == "escape" && (self.chip_panel.is_some() || self.run_menu.is_some()) {
            self.close_chip_panel(cx);
            cx.stop_propagation();
            return;
        }
        if self.new_menu.is_some() && ev.keystroke.key == "escape" {
            self.new_menu = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.tab_menu.is_some() && ev.keystroke.key == "escape" {
            self.tab_menu = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if let Some(discard) = self.discard.clone() {
            match ev.keystroke.key.as_str() {
                "enter" => self.confirm_discard(discard, window, cx),
                "escape" => {
                    self.discard = None;
                    self.focus_active(window, cx);
                    cx.notify();
                }
                _ => {}
            }
            cx.stop_propagation();
            return;
        }
        if self.closing.is_some() {
            self.close_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // The rest go to the dialog's field.
        if self.add_workspace.is_some() {
            let (key, m) = (ev.keystroke.key.as_str(), ev.keystroke.modifiers);
            if self.add_workspace_key(key, m, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.new_run.is_some() {
            if self.dialog_key(&ev.keystroke.key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        let m = ev.keystroke.modifiers;
        if m.control && m.shift && !m.alt && ev.keystroke.key == "o" {
            self.open_add_workspace(window, cx);
            cx.stop_propagation();
            return;
        }
        if m.control && m.shift && !m.alt && ev.keystroke.key == "j" {
            self.next_needing(window, cx);
            cx.stop_propagation();
            return;
        }
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        if !m.control || m.alt || m.platform {
            return;
        }
        let Some(ws) = self.workspace() else { return };
        let (tabs, current, changes) = ws
            .run()
            .map(|run| (run.tabs.len(), run.active_tab, run.showing_changes))
            .unwrap_or((0, 0, false));
        let has_run = ws.run().is_some();
        // Ctrl+Tab goes through the files tab, then the others.
        let positions = tabs + 1;
        let at = if changes { 0 } else { current + 1 };
        match (m.shift, key) {
            (true, "t") => self.new_shell(window, cx),
            (true, "b") => self.new_page(cx),
            (true, "w") if tabs > 0 && !changes => self.close_tab(current, window, cx),
            (true, "a") => self.toggle_agent(window, cx),
            (true, "n") => self.open_new_run(window, cx),
            (false, "tab") if has_run => self.select_position((at + 1) % positions, window, cx),
            (true, "tab") if has_run => {
                self.select_position((at + positions - 1) % positions, window, cx)
            }
            (false, "pagedown") => {
                let next = (self.active + 1) % self.workspaces.len();
                self.select_workspace(next, window, cx)
            }
            (false, "pageup") => {
                let n = self.workspaces.len();
                self.select_workspace((self.active + n - 1) % n, window, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The overview, then the workspace tabs, as a window's native tabs:
    /// equal widths across the title bar. A count is the runs that need you;
    /// a green dot, a run that finished since you last looked; a blue one, a
    /// run working. A workspace's × sits at its tab's right edge, away from
    /// its name, so it isn't clicked by mistake.
    fn title_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .h(px(34.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border);
        let all = self
            .workspaces
            .iter()
            .map(|ws| ws.attention(cx))
            .fold(Attention::default(), Attention::and);
        bar = bar.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .pl(px(12.))
                .pr(px(10.))
                .child(look::mark(t)),
        );
        let mut overview = div()
            .id("overview")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(16.))
            .text_size(px(13.))
            .text_color(if self.overview { t.bright } else { t.muted })
            .border_r_1()
            .border_color(t.border)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| this.show_overview(window, cx)))
            .child("Overview")
            .children(badges(t, all));
        overview = if self.overview {
            overview.bg(t.bg)
        } else {
            overview.hover(|s| s.bg(t.hover))
        };
        bar = bar.child(overview);
        for (i, ws) in self.workspaces.iter().enumerate() {
            let selected = i == self.active && !self.overview;
            let attention = ws.attention(cx);
            let host = ws.host.read(cx);
            let label = match host.target.hops.is_empty() {
                true => ws.name.clone(),
                false => format!("{} · {}", ws.name, host.target.short()),
            };
            let mut tab = div()
                .id(SharedString::from(format!("ws-{i}")))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .pl(px(WS_CLOSE + 6.))
                .pr(px(6.))
                .text_size(px(13.))
                .text_color(if selected { t.bright } else { t.muted })
                .border_r_1()
                .border_color(t.border)
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_workspace(i, window, cx)),
                );
            if selected {
                tab = tab.bg(t.bg);
            } else {
                tab = tab.hover(|s| s.bg(t.hover));
            }
            // The name and badges centered in the tab, padded on the left
            // as wide as the × on the right, so they stay centered.
            let name = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .when(!host.is_up(), |d| d.child(dot(t.faint, true)))
                .child(div().truncate().child(label))
                .children(badges(t, attention));
            let ws_id = ws.id;
            bar = bar.child(
                tab.child(name).child(
                    div()
                        .w(px(WS_CLOSE))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .child(
                            close_x(t, SharedString::from(format!("ws-close-{i}"))).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.ask_close(ws_id, None, window, cx);
                                }),
                            ),
                        ),
                ),
            );
        }
        let need = self.queue(cx).len();
        if need > 0 {
            bar = bar.child(
                div()
                    .id("need-you")
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(14.))
                    .text_size(px(13.))
                    .text_color(t.input)
                    .border_r_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(|this, _, window, cx| this.next_needing(window, cx)))
                    .child(format!(
                        "{need} need{} you ›",
                        if need == 1 { "s" } else { "" }
                    )),
            );
        }
        bar.child(
            div()
                .id("add-workspace")
                .flex_none()
                .flex()
                .items_center()
                .px(px(14.))
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.bright).bg(t.hover))
                .on_click(cx.listener(|this, _, window, cx| this.open_add_workspace(window, cx)))
                .child("+"),
        )
        .child(self.settings_button(t, cx))
    }

    /// The gear, at the title bar's end: the settings.
    fn settings_button(&self, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("settings")
            .flex_none()
            .flex()
            .items_center()
            .px(px(12.))
            .text_color(t.muted)
            .cursor_pointer()
            .hover(|s| s.text_color(t.bright).bg(t.hover))
            .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx)))
            .child("⚙")
    }

    /// The run strip: each run's state and branch. Hidden with one run.
    fn run_strip(&self, ws: &Workspace, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        if ws.runs.len() < 2 {
            return None;
        }
        let host = ws.host.read(cx);
        let mut strip = div()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border);
        for (i, run) in ws.runs.iter().enumerate() {
            let selected = i == ws.active_run;
            let state = run.state(cx).0;
            let branch = host
                .branch(&run.path)
                .unwrap_or(if run.path == ws.path {
                    "checkout"
                } else {
                    "worktree"
                })
                .to_string();
            strip = strip.child(
                div()
                    .id(SharedString::from(format!("run-{i}")))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_run(i, window, cx)),
                    )
                    .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .font_family(theme::mono())
                    .font_features(gpui::FontFeatures::disable_ligatures())
                    .text_color(if selected { t.bright } else { t.muted })
                    .when(selected, |d| d.bg(t.raised))
                    .child(state_dot(t, state))
                    .child(branch)
                    .child(
                        close_x(t, SharedString::from(format!("run-close-{i}"))).on_click({
                            let (ws_id, run_id) = (ws.id, run.id);
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.ask_close(ws_id, Some(run_id), window, cx);
                            })
                        }),
                    ),
            );
        }
        Some(strip.child(add_run_button(t, "+", cx)))
    }

    fn tab_row(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // Tabs that don't fit scroll sideways, by the wheel or a touchpad,
        // rather than shrink to a letter each. The tab shown is brought into
        // view whenever it changes, however it was chosen, and when the row
        // is resized, as a window opened wide and then tiled is.
        let shown = TabInView {
            workspace: ws.id,
            run: run.id,
            at: match run.showing_changes {
                true => 0,
                false => run.active_tab + 1,
            },
            window: window.viewport_size().width,
            agent: (self.agent_open, Sizes::get(cx).agent),
        };
        if self.tab_in_view.replace(Some(shown)) != Some(shown) {
            self.tab_scroll.scroll_to_item(shown.at);
        }
        let mut row = div()
            .id("tabs")
            .min_w_0()
            .h_full()
            .flex()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedTab>, _, cx| {
                this.drag_tab_near_end(ev, cx)
            }));
        let count = run.changes.read(cx).count();
        let unsaved = !run.changes.read(cx).unsaved(cx).is_empty();
        row = row.child(
            tab_button("tab-changes".into(), t, run.showing_changes)
                .flex_none()
                .gap(px(6.))
                .on_click(cx.listener(|this, _, window, cx| this.select_changes(window, cx)))
                .child(if unsaved { "files •" } else { "files" })
                .children(count.filter(|n| *n > 0).map(|n| {
                    div()
                        .text_size(px(11.))
                        .text_color(t.muted)
                        .child(n.to_string())
                })),
        );
        for (i, tab) in run.tabs.iter().enumerate() {
            let selected = i == run.active_tab && !run.showing_changes;
            let exited = match tab {
                Tab::Terminal(tab) => (run.place.host.read(cx))
                    .session(&tab.session)
                    .and_then(|s| s.exited),
                Tab::File { .. } | Tab::Page { .. } | Tab::Agent { .. } => None,
            };
            let title = match exited {
                Some(_) => format!("{} (ended)", tab.title(cx)),
                None if ws.tab_dirty(run, tab, cx) => format!("{} •", tab.title(cx)),
                None => tab.title(cx),
            };
            let label = match self.renaming.as_ref().filter(|(r, _)| *r == i) {
                // Within the tab's width, a long name scrolling in it.
                Some((_, name)) => field::view(name, 22., t)
                    .min_w(px(90.))
                    // A click in it moves its cursor, rather than selecting,
                    // dragging or renaming the tab.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(
                        cx.listener(|this, _, window, cx| this.finish_rename(true, window, cx)),
                    ),
                None => div().min_w_0().truncate().child(title),
            };
            // A page handed to the agent, the mark pulsing while it acts.
            let handed = match tab {
                Tab::Page { view: Some(v), .. } if v.read(cx).agent_may_use() => {
                    Some(v.read(cx).acting())
                }
                _ => None,
            };
            let mark = handed.map(|acting| {
                let icon = svg()
                    .path("icons/bot.svg")
                    .size(px(14.))
                    .flex_none()
                    .text_color(t.accent);
                if acting {
                    icon.with_animation(
                        SharedString::from(format!("tab-agent-{i}")),
                        Animation::new(std::time::Duration::from_millis(1000)).repeat(),
                        |icon, delta| icon.opacity(0.35 + 0.65 * (1. - (delta * 2. - 1.).abs())),
                    )
                    .into_any_element()
                } else {
                    icon.into_any_element()
                }
            });
            let group = SharedString::from(format!("tab-{i}"));
            let accent = t.accent;
            let dragged = DraggedTab {
                from: i,
                title: tab.title(cx).into(),
                theme: *t,
            };
            row = row.child(
                tab_button(group.clone(), t, selected)
                    .group(group.clone())
                    // Dragged onto another tab, it takes that tab's place: a
                    // line on the side it goes.
                    .on_drag(dragged, |tab, _, _, cx| cx.new(|_| tab.clone()))
                    .drag_over::<DraggedTab>(move |s, tab, _, _| {
                        if tab.from < i {
                            s.border_r_2().border_color(accent)
                        } else if tab.from > i {
                            s.border_l_2().border_color(accent)
                        } else {
                            s
                        }
                    })
                    .on_drop(cx.listener(move |this, tab: &DraggedTab, window, cx| {
                        this.move_tab(tab.from, i, window, cx)
                    }))
                    .gap(px(6.))
                    .pr(px(6.))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        match ev.click_count() {
                            1 => this.select_tab(i, window, cx),
                            _ => this.start_rename(i, window, cx),
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| this.close_tab(i, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.select_tab(i, window, cx);
                            this.tab_menu = Some((i, ev.position));
                        }),
                    )
                    // A long title, a page's most of all, is cut short.
                    .flex_none()
                    .max_w(px(220.))
                    .child(label)
                    .children(mark)
                    .child(
                        // Seen on the tab shown, and on the one under the
                        // mouse.
                        close_x(t, SharedString::from(format!("tab-close-{i}")))
                            .when(!selected, |x| {
                                let faint = t.faint;
                                x.text_color(gpui::transparent_black())
                                    .group_hover(group, move |s| s.text_color(faint))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(i, window, cx);
                            })),
                    ),
            );
        }
        div()
            .h(px(32.))
            .flex_none()
            .flex()
            .bg(t.chrome)
            .border_b_1()
            .border_color(t.border)
            .child(self.tab_strip(row, t, window, cx))
            .child(
                div()
                    .id("new-tab")
                    .flex_none()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .text_color(if self.new_menu.is_some() {
                        t.bright
                    } else {
                        t.muted
                    })
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.bright))
                    .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                        this.new_menu = match this.new_menu {
                            Some(_) => None,
                            None => Some(ev.position()),
                        };
                        cx.notify();
                    }))
                    .child("+"),
            )
            .child(div().flex_1())
            .children(self.run_chip(ws, run, t, cx))
            .when(ws.runs.len() < 2, |row| {
                row.child(self.run_menu_button(ws, run, t, cx))
            })
    }

    fn agent_bar(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agent = &run.agent;
        if !self.agent_open {
            return div()
                .id("agent-open")
                .w(px(30.))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(8.))
                .bg(t.chrome)
                .border_l_1()
                .border_color(t.border)
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.bright))
                .on_click(cx.listener(|this, _, window, cx| this.show_agent(true, window, cx)))
                .child("⇤")
                .into_any_element();
        }
        let host = ws.host.read(cx);
        let exited = host.session(&agent.session).and_then(|s| s.exited);
        let (state, since) = run.state(cx);
        let status = match exited {
            Some(code) => format!(
                "ended{}",
                code.map(|c| format!(" ({c})")).unwrap_or_default()
            ),
            None => match since {
                Some(at) if state != RunState::Idle => {
                    format!("{} · {}", state.label(), ago(at))
                }
                _ => state.label().into(),
            },
        };
        let wide = self.agent_wide;
        let sidebar = match Sizes::get(cx).agent {
            // Grows into the run, where the sidebar keeps its width.
            _ if wide => div().flex_1().min_w_0(),
            Some(width) => div().flex_none().w(px(width)).max_w(relative(0.75)),
            None => div()
                .flex_none()
                .w(relative(AGENT_SHARE))
                .max_w(px(AGENT_MAX)),
        };
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .text_color(t.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.bright))
                .child(label)
        };
        sidebar
            .relative()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(t.border)
            .child(
                div()
                    .h(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .bg(t.chrome)
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.5))
                    .child(state_dot(t, state))
                    .child({
                        let (ws_id, run_id) = (ws.id, run.id);
                        div()
                            .id("agent-kind")
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.bright)
                            .cursor_pointer()
                            .rounded(px(4.))
                            .px(px(4.))
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ask_switch_agent(ws_id, run_id, cx)
                            }))
                            .child(crate::look::agent_icon(run.kind, 13., t))
                            .child(run.kind.short())
                            .child(div().text_color(t.muted).child("⇄"))
                    })
                    .child(div().text_color(t.muted).child(status))
                    .child(div().flex_1())
                    // Each steps between collapsed, the sidebar and filling
                    // the run: ⇤ wider, ⇥ narrower.
                    .when(!wide, |bar| {
                        bar.child(button("agent-widen", "⇤").on_click(
                            cx.listener(|this, _, window, cx| this.widen_agent(true, window, cx)),
                        ))
                        .child(button("agent-close", "⇥").on_click(
                            cx.listener(|this, _, window, cx| this.show_agent(false, window, cx)),
                        ))
                    })
                    .when(wide, |bar| {
                        bar.child(button("agent-narrow", "⇥").on_click(
                            cx.listener(|this, _, window, cx| this.widen_agent(false, window, cx)),
                        ))
                    }),
            )
            .child(div().flex_1().min_h_0().child(agent.view.clone()))
            // Last, so it's over the agent's terminal.
            .when(!wide, |d| {
                d.child(split::handle("agent-edge", AgentEdge, true, t).left_0())
            })
            .into_any_element()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let body = self.body(&t, window, cx);
        // The dialog last, so it paints over the rest.
        // The app's keys come first, over the dialogs as well as the run;
        // and the field keys a dialog takes for its own, such as ↑ and ↓ for
        // its list, before its field does.
        div()
            .relative()
            .size_full()
            .font_family(theme::UI_FONT)
            .capture_key_down(cx.listener(Self::capture_key))
            .capture_action(
                cx.listener(|this, _: &MoveUp, window, cx| this.field_key("up", window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &MoveDown, window, cx| this.field_key("down", window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &MoveLeft, window, cx| this.field_key("left", window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &MoveRight, window, cx| this.field_key("right", window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &IndentInline, window, cx| this.field_key("tab", window, cx)),
            )
            .child(body)
            // The first launch's question stands alone, without the
            // dialogs that would open under it showing round its edges.
            .when(self.default_agent.is_some(), |d| {
                d.children(self.new_run_dialog(&t, cx))
                    .children(self.add_workspace_dialog(&t, cx))
            })
            .children(self.close_dialog(&t, cx))
            .children(self.discard_dialog(&t, cx))
            .children(self.settings_dialog(&t, window, cx))
            .children(self.tab_menu(&t, cx))
            .children(self.new_menu(&t, cx))
            .children(self.chip_panel_card(&t, cx))
            .children(self.run_menu_card(&t, cx))
            .children(self.switch_agent_dialog(&t, cx))
            .children(self.onboarding_dialog(&t, cx))
    }
}

impl Root {
    fn body(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = *t;
        self.listen(window, cx);
        if std::mem::take(&mut self.refocus) {
            self.focus_active(window, cx);
        }
        // A dialog's field is made, and has the keys, once there's a window.
        self.show_add_workspace_fields(window, cx);
        self.show_new_run_field(window, cx);
        self.fit_agents(cx);
        // The run on screen starts what `ridged` lost, and opens its file.
        if !self.overview {
            if let Some(ws) = self.workspaces.get_mut(self.active) {
                ws.show_active(&self.engine, window, cx);
            }
            self.load_agent_page(cx);
            self.edit_new_page_address(window, cx);
        }
        // Pages not on screen stay loaded, told they're hidden; rendered
        // markdown not on screen is dropped.
        let (active, overview) = (self.active, self.overview);
        for (i, ws) in self.workspaces.iter_mut().enumerate() {
            ws.hide_pages(!overview && i == active, cx);
        }
        self.refresh_pull_request(cx);
        self.sync_base(cx);
        // The run on screen, in a window in front, has been looked at: kept
        // when that clears its finish, and not at every frame.
        if !self.overview && window.is_window_active() {
            let app: &App = cx;
            let looked = (self.workspaces.get_mut(self.active))
                .and_then(|ws| ws.runs.get_mut(ws.active_run))
                .filter(|run| run.state(app).0 == RunState::Done)
                .map(|run| run.seen = Some(Instant::now()))
                .is_some();
            if looked {
                self.save_soon(cx);
            }
        }
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(13.))
            .track_focus(&self.focus)
            .child(self.title_bar(&t, cx));
        if let Some(notice) = &self.notice {
            root = root.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(4.))
                    .bg(t.chrome)
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.))
                    .text_color(t.error)
                    .child(div().flex_1().child(notice.clone()))
                    .child(close_x(&t, "notice-close".into()).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        },
                    ))),
            );
        }
        if self.overview {
            return root.child(self.overview(&t, cx));
        }
        let Some(ws) = self.workspace() else {
            return root.child(look::empty(&t, 1.3, div()));
        };
        let trouble = (ws.host.read(cx).trouble()).or_else(|| {
            let run = ws.run()?;
            let host = run.place.host.read(cx);
            host.trouble().map(|t| format!("Container: {t}"))
        });
        if let Some(trouble) = trouble {
            root = root.child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .py(px(4.))
                    .bg(t.chrome)
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(trouble),
            );
        }
        if let Some(strip) = self.run_strip(ws, &t, cx) {
            root = root.child(strip);
        }
        let Some(run) = ws.run() else {
            // Added, with no run started yet.
            return root.child(look::empty(
                &t,
                2.1,
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .text_color(t.muted)
                    .children(ws.pending.iter().map(|p| {
                        let name = p.path.rsplit('/').next().unwrap_or("").to_string();
                        match &p.error {
                            None => div().child(format!("Starting the container for {name}…")),
                            Some(e) => div()
                                .max_w(px(640.))
                                .text_color(t.error)
                                .child(format!("{name}'s container didn't start: {e}")),
                        }
                    }))
                    .when(ws.pending.is_empty(), |d| d.child("No runs here yet."))
                    .child(add_run_button(&t, "Start a run ›", cx)),
            ));
        };
        let content = match (run.showing_changes, run.active()) {
            (true, _) => div().size_full().child(run.changes.clone()),
            (false, Some(Tab::Terminal(tab))) => div()
                .size_full()
                .flex()
                .flex_col()
                .children(
                    run.left_behind(tab)
                        .map(|b| behind_bar(&tab.session, b, &t, cx)),
                )
                .child(div().flex_1().min_h_0().child(tab.view.clone())),
            (false, Some(Tab::File { view, .. })) => div().size_full().children(view.clone()),
            (false, Some(Tab::Page { view: Some(v), .. } | Tab::Agent { view: Some(v), .. })) => {
                match self.page_tabs.get(&v.entity_id()) {
                    Some(tab) => div().size_full().child(tab.clone()),
                    None => div().size_full().child(v.clone()),
                }
            }
            (false, Some(Tab::Page { view: None, .. } | Tab::Agent { view: None, .. })) => {
                div().size_full()
            }
            (false, None) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.muted)
                .child("No tabs. Ctrl+Shift+T opens a shell."),
        };
        root.child(
            div()
                .id("run-body")
                .flex_1()
                .min_h_0()
                .flex()
                .on_drag_move(cx.listener(|_, ev: &DragMoveEvent<AgentEdge>, _, cx| {
                    let b = ev.bounds;
                    let width = f32::from(b.right() - ev.event.position.x);
                    let max = f32::from(b.size.width) - TABS_MIN;
                    let width = split::clamp(width, AGENT_MIN, max);
                    Sizes::set(cx, |s| s.agent = Some(width));
                    cx.notify();
                }))
                // The tabs, unless the agent fills the run.
                .when(!(self.agent_open && self.agent_wide), |body| {
                    body.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(self.tab_row(ws, run, &t, window, cx))
                            .child(div().flex_1().min_h_0().child(content)),
                    )
                })
                .child(self.agent_bar(ws, run, &t, cx)),
        )
    }
}

impl Root {
    /// Every run in every workspace, sorted into needs you, done, working
    /// and idle; the longest waiting first within each.
    fn overview(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<(RunState, Option<Instant>, usize, usize)> = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (r, run) in ws.runs.iter().enumerate() {
                let (state, since) = run.state(cx);
                rows.push((state, since, w, r));
            }
        }
        if rows.is_empty() {
            return look::empty(t, 0.7, div().text_color(t.muted).child("No runs yet"));
        }
        let order = [
            RunState::NeedsYou,
            RunState::Done,
            RunState::Working,
            RunState::Idle,
        ];
        let mut page = div()
            .id("overview-page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(18.))
            .p(px(24.));
        for state in order {
            let mut group: Vec<_> = rows.iter().filter(|row| row.0 == state).collect();
            if group.is_empty() {
                continue;
            }
            group.sort_by_key(|row| row.1);
            let mut list = div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.border)
                .rounded(px(6.));
            for &&(state, since, w, r) in &group {
                let ws = &self.workspaces[w];
                let branch = ws
                    .run_branch(&ws.runs[r], cx)
                    .unwrap_or_else(|| "checkout".into());
                let host = ws.host.read(cx).target.short().to_string();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("row-{w}-{r}")))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(9.))
                        .border_b_1()
                        .border_color(t.border)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hover))
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.open_run(w, r, window, cx)),
                        )
                        .child(state_dot(t, state))
                        .child(div().text_color(t.bright).child(ws.name.clone()))
                        .child(div().text_color(t.muted).child(branch))
                        .child(div().flex_1())
                        .child(div().text_color(t.faint).text_size(px(12.)).child(host))
                        .child(
                            div()
                                .w(px(48.))
                                .text_color(t.muted)
                                .text_size(px(12.))
                                .text_right()
                                .child(since.map(ago).unwrap_or_default()),
                        ),
                );
            }
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .max_w(px(900.))
                    .child(
                        heading(&format!("{} · {}", state.label(), group.len()))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted),
                    )
                    .child(list),
            );
        }
        div().flex_1().min_h_0().child(page)
    }
}

impl Root {
    /// The new-run dialog, over the window.
    fn new_run_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.new_run.as_ref()?;
        let ws = self.workspaces.get(dialog.ws)?;
        if let Some(credentials) = dialog.credentials {
            return Some(self.credentials_page(t, ws, dialog, credentials, cx));
        }
        let option = |id: &'static str, on: bool, title: String, note: String| {
            div()
                .id(id)
                .flex()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(if on { t.accent } else { t.border })
                .cursor_pointer()
                .child(
                    div()
                        .mt(px(3.))
                        .size(px(10.))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(if on { t.accent } else { t.muted })
                        .when(on, |d| d.bg(t.accent)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_color(t.bright).child(title))
                        .child(div().text_color(t.muted).text_size(px(12.)).child(note)),
                )
        };
        let can_worktree = matches!(dialog.branches, Some(Ok(_)));
        let mut card = div()
            .w(px(520.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(10.))
            .shadow_lg()
            .child(dialog_title(t, &format!("New run in {}", ws.name)))
            .child(
                option(
                    "new-worktree",
                    dialog.worktree,
                    "New worktree".into(),
                    "A branch and folder of its own, beside the repository.".into(),
                )
                .when(can_worktree, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        if let Some(d) = this.new_run.as_mut() {
                            d.worktree = true;
                        }
                        cx.notify();
                    }))
                })
                .when(!can_worktree, |d| d.opacity(0.5)),
            )
            .child(
                option(
                    "checkout",
                    !dialog.worktree,
                    "The checkout as it is".into(),
                    if ws.devcontainer {
                        "Shared with the runs already working there, in its container."
                    } else {
                        "Shared with the runs already working there."
                    }
                    .into(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = this.new_run.as_mut() {
                        d.worktree = false;
                    }
                    cx.notify();
                })),
            );
        if dialog.worktree {
            let label = |text: &str| {
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(text.to_string())
            };
            let mut bases = div()
                .id("bases")
                .max_h(px(150.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.border)
                .rounded(px(6.));
            match &dialog.branches {
                None => {
                    bases = bases.child(
                        div()
                            .p(px(8.))
                            .text_color(t.muted)
                            .child("Loading branches…"),
                    )
                }
                Some(Err(e)) => {
                    bases = bases.child(div().p(px(8.)).text_color(t.error).child(e.clone()))
                }
                Some(Ok(branches)) => {
                    for (i, branch) in branches.list.iter().enumerate() {
                        let on = i == dialog.base;
                        bases = bases.child(
                            div()
                                .id(SharedString::from(format!("base-{i}")))
                                .px(px(10.))
                                .py(px(4.))
                                .cursor_pointer()
                                .text_color(if on { t.bright } else { t.text })
                                .when(on, |d| d.bg(t.hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(d) = this.new_run.as_mut() {
                                        d.base = i;
                                    }
                                    cx.notify();
                                }))
                                .child(branch.clone()),
                        );
                    }
                }
            }
            card = card
                .child(label("From"))
                .child(bases)
                .child(label("New branch"))
                .child(dialog.name.view(30., &t));
        }
        card = card.child(self.new_run_agents(t, dialog.agent, cx));
        if dialog.busy && ws.devcontainer && !dialog.worktree {
            card = card.child(
                div()
                    .text_color(t.muted)
                    .text_size(px(12.))
                    .child("Starting the container: the first time can take a few minutes."),
            );
        }
        if let Some(error) = &dialog.error {
            card = card.child(
                div()
                    .id("run-error")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .text_color(t.error)
                    .text_size(px(12.))
                    .child(error.clone()),
            );
        }
        card =
            card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(t.faint)
                            .text_size(px(12.))
                            .child("Enter starts · Esc cancels · ↑↓ base · Tab switches"),
                    )
                    .child(div().flex_1())
                    .child(button(t, "cancel", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| this.close_new_run(window, cx)),
                    ))
                    .child(
                        button(
                            t,
                            "start",
                            match (dialog.busy, ws.devcontainer && dialog.worktree) {
                                (true, _) => "Starting…",
                                (false, true) => "Next ›",
                                (false, false) => "Start run",
                            },
                            true,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.start_run(window, cx))),
                    ),
            );
        Some(overlay(card))
    }
}

impl Root {
    /// The new-run dialog's second page: what of the host's a new
    /// worktree's container is given.
    fn credentials_page(
        &self,
        t: &Theme,
        ws: &Workspace,
        dialog: &NewRun,
        credentials: Credentials,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toggle = |which: usize| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                if let Some(d) = this.new_run.as_mut().filter(|d| !d.busy) {
                    d.pick = which;
                    if let Some(c) = d.credentials.as_mut() {
                        match which {
                            0 => c.claude = !c.claude,
                            1 => c.ssh_agent = !c.ssh_agent,
                            _ => c.gh = !c.gh,
                        }
                    }
                }
                cx.notify();
            })
        };
        let focused =
            |d: Stateful<Div>, which: usize| d.when(dialog.pick == which, |d| d.bg(t.hover));
        let mut card = dialog_card(t, 520.)
            .child(dialog_title(
                t,
                &format!("New run in {}: its container", ws.name),
            ))
            .child(
                div()
                    .text_color(t.muted)
                    .text_size(px(12.))
                    .child(format!(
                        "{} gets a container of its own. What should it have of this machine's?",
                        dialog.name.text.trim()
                    )),
            )
            .child(focused(
                option_card(
                    t,
                    "claude",
                    credentials.claude,
                    true,
                    "Use the shared Claude Code sign-in",
                    "One sign-in for every run's container on this machine. Off: it signs in itself.",
                )
                .on_click(toggle(0)),
                0,
            ))
            .child(focused(
                option_card(
                    t,
                    "ssh-agent",
                    credentials.ssh_agent,
                    true,
                    "Forward the SSH agent",
                    "Git there pushes with your keys, which stay on this machine.",
                )
                .on_click(toggle(1)),
                1,
            ))
            .child(focused(
                option_card(
                    t,
                    "gh",
                    credentials.gh,
                    true,
                    "Share the gh sign-in",
                    "For gh, and git over HTTPS to GitHub. The token is in the container's terminals.",
                )
                .on_click(toggle(2)),
                2,
            ));
        if dialog.busy {
            card = card.child(div().text_color(t.muted).text_size(px(12.)).child(
                "Starting the container: the first one for a project can take a few minutes.",
            ));
        }
        if let Some(error) = &dialog.error {
            card = card.child(
                div()
                    .id("container-error")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .text_color(t.error)
                    .text_size(px(12.))
                    .child(error.clone()),
            );
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_color(t.faint)
                        .text_size(px(12.))
                        .child("Enter starts · Space toggles · Esc goes back"),
                )
                .child(div().flex_1())
                .child(button(t, "creds-back", "Back", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(d) = this.new_run.as_mut().filter(|d| !d.busy) {
                            d.credentials = None;
                        }
                        cx.notify();
                    },
                )))
                .child(
                    button(
                        t,
                        "creds-start",
                        if dialog.busy {
                            "Starting…"
                        } else {
                            "Start run"
                        },
                        true,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.start_run(window, cx))),
                ),
        );
        overlay(card)
    }
}

impl Root {
    /// Asks before closing a run, or a whole workspace with `run` None:
    /// whether its worktrees go too, with their uncommitted changes counted.
    /// A remembered answer skips the question, but removal still asks when
    /// a worktree has changes.
    fn ask_close(
        &mut self,
        ws: u64,
        run: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let paths: Vec<String> = (workspace.runs.iter().map(|r| (r.id, &r.path)))
            .chain(workspace.pending.iter().map(|p| (p.id, &p.path)))
            .filter(|(id, path)| run.is_none_or(|r| r == *id) && **path != workspace.path)
            .map(|(_, path)| path.clone())
            .collect();
        let quiet = !paths.is_empty() && self.close_removes_worktree == Some(true);
        if workspace.runs.is_empty() && workspace.pending.is_empty()
            || (!paths.is_empty() && self.close_removes_worktree == Some(false))
        {
            // Nothing to lose, or keeping was remembered.
            self.closing = Some(Closing {
                ws,
                run,
                worktrees: Vec::new(),
                remove: false,
                remember: false,
                quiet: true,
            });
            return self.finish_close(window, cx);
        }
        let host = workspace.host.clone();
        self.closing = Some(Closing {
            ws,
            run,
            worktrees: paths.iter().map(|p| (p.clone(), None)).collect(),
            remove: quiet,
            remember: false,
            quiet,
        });
        let this = cx.entity().downgrade();
        for path in paths {
            let this = this.clone();
            host.update(cx, |h, cx| {
                h.dirty(
                    path.clone(),
                    move |result, cx| {
                        let _ = this.update(cx, |root, cx| root.counted(path, result, cx));
                    },
                    cx,
                )
            });
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// A worktree's changes, counted.
    fn counted(&mut self, path: String, result: Result<usize, String>, cx: &mut Context<Self>) {
        let Some(closing) = self.closing.as_mut() else {
            return;
        };
        for (p, count) in closing.worktrees.iter_mut() {
            if *p == path {
                *count = Some(result.clone());
            }
        }
        if closing.quiet && closing.worktrees.iter().all(|(_, c)| c.is_some()) {
            if closing
                .worktrees
                .iter()
                .all(|(_, c)| matches!(c, Some(Ok(0))))
            {
                self.refocus = true;
                self.finish_close_now(cx);
            } else {
                // Changes would be lost: ask after all, keeping them.
                closing.quiet = false;
                closing.remove = false;
            }
        }
        cx.notify();
    }

    fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_close_now(cx);
        self.focus_active(window, cx);
    }

    /// Closes what the close dialog was for, as answered.
    fn finish_close_now(&mut self, cx: &mut Context<Self>) {
        let Some(closing) = self.closing.take() else {
            return;
        };
        if closing.remember && !closing.worktrees.is_empty() {
            self.close_removes_worktree = Some(closing.remove);
        }
        let Some(index) = self.workspaces.iter().position(|w| w.id == closing.ws) else {
            return;
        };
        let ids: Vec<u32> = match closing.run {
            Some(id) => vec![id],
            None => self.workspaces[index].runs.iter().map(|r| r.id).collect(),
        };
        for id in ids {
            self.close_run(index, id, closing.remove, cx);
        }
        let ws = &mut self.workspaces[index];
        let dropped: Vec<_> = match closing.run {
            Some(id) => ws.pending.extract_if(.., |p| p.id == id).collect(),
            None => ws.pending.drain(..).collect(),
        };
        // A run whose container never came up: only its worktree is left.
        if closing.remove {
            let (host, checkout) = (ws.host.clone(), ws.path.clone());
            for p in dropped.into_iter().filter(|p| p.path != checkout) {
                self.remove_worktree(&host, p.path, cx);
            }
        }
        if closing.run.is_none() {
            self.workspaces.remove(index);
            if self.active > index || self.active >= self.workspaces.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.drop_unused_hosts(cx);
            if self.workspaces.is_empty() {
                self.add_workspace = Some(AddWorkspace::new());
            }
        }
        self.save(cx);
        cx.notify();
    }

    /// Ends a run: its terminals and agent, its container if no other run
    /// shares it, and its worktree if asked.
    fn close_run(&mut self, index: usize, id: u32, remove_worktree: bool, cx: &mut Context<Self>) {
        let ws = &mut self.workspaces[index];
        let Some(at) = ws.runs.iter().position(|r| r.id == id) else {
            return;
        };
        let run = ws.runs.remove(at);
        if ws.active_run > at || ws.active_run >= ws.runs.len() {
            ws.active_run = ws.active_run.saturating_sub(1);
        }
        let (host, checkout) = (ws.host.clone(), ws.path.clone());
        let shared = |c: &Container| {
            ws.runs
                .iter()
                .any(|r| (r.place.container.as_ref()).is_some_and(|(other, _)| other.id == c.id))
        };
        let container = match &run.place.container {
            Some((c, _)) if !shared(c) => Some(c.clone()),
            _ => None,
        };
        run.place.host.update(cx, |h, _| {
            h.close_session(&run.agent.session);
            for tab in &run.tabs {
                if let Tab::Terminal(tab) = tab {
                    h.close_session(&tab.session);
                }
            }
        });
        // Its files' unsaved edits go with it, as the dialog said.
        let target = host.read(cx).target.to_string();
        let open: Vec<String> = (run.changes.read(cx).open_paths())
            .map(String::from)
            .collect();
        for path in (run.tabs.iter())
            .filter_map(|tab| match tab {
                Tab::File { path, .. } => Some(path),
                _ => None,
            })
            .chain(&open)
        {
            let file = run.file_path(path);
            state::forget_unsaved(&state::unsaved_key(&target, &file));
        }
        let worktree = (remove_worktree && run.path != checkout).then(|| run.path.clone());
        match container {
            Some(container) => {
                run.place.host.update(cx, |h, _| h.stop());
                let this = cx.entity().downgrade();
                let host2 = host.clone();
                host.update(cx, |h, cx| {
                    h.remove_container(
                        &container,
                        move |result, cx| {
                            let _ = this.update(cx, |root, cx| {
                                if let Err(e) = result {
                                    root.notice =
                                        Some(format!("The run's container wasn't removed: {e}"));
                                }
                                // Its folder is free once nothing in the
                                // container holds it.
                                if let Some(path) = worktree {
                                    root.remove_worktree(&host2, path, cx);
                                }
                                cx.notify();
                            });
                        },
                        cx,
                    )
                });
            }
            None => {
                if let Some(path) = worktree {
                    self.remove_worktree(&host, path, cx);
                }
            }
        }
        self.drop_unused_hosts(cx);
    }

    fn remove_worktree(&mut self, host: &Entity<Host>, path: String, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let name = path.clone();
        host.update(cx, |h, cx| {
            h.remove_worktree(
                path,
                move |result, cx| {
                    if let Err(e) = result {
                        let _ = this.update(cx, |root, cx| {
                            root.notice = Some(format!("{name} wasn't removed: {e}"));
                            cx.notify();
                        });
                    }
                },
                cx,
            )
        });
    }

    /// Stops and forgets the hosts no workspace or run uses any more: those
    /// of containers that are gone.
    fn drop_unused_hosts(&mut self, cx: &mut Context<Self>) {
        let used: Vec<Entity<Host>> = (self.workspaces.iter())
            .flat_map(|ws| {
                std::iter::once(ws.host.clone()).chain(ws.runs.iter().map(|r| r.place.host.clone()))
            })
            .collect();
        let (keep, unused): (Vec<_>, Vec<_>) = self.hosts.drain(..).partition(|h| used.contains(h));
        self.hosts = keep;
        for host in unused {
            host.update(cx, |h, _| h.stop());
        }
    }

    /// Keys while the close dialog is open: it takes them all.
    fn close_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closing) = self.closing.as_mut() else {
            return;
        };
        if closing.quiet {
            return;
        }
        let ask = !closing.worktrees.is_empty();
        match ev.keystroke.key.as_str() {
            "escape" => {
                self.closing = None;
                self.focus_active(window, cx);
            }
            "enter" => return self.finish_close(window, cx),
            "up" | "down" | "tab" if ask => closing.remove = !closing.remove,
            "space" if ask => closing.remember = !closing.remember,
            _ => {}
        }
        cx.notify();
    }

    /// A tab's menu, from a right click on it: rename or close it.
    fn tab_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (index, at) = self.tab_menu?;
        let item = |id: &'static str, label: &'static str, key: Option<&'static str>| {
            div()
                .id(id)
                .flex()
                .justify_between()
                .gap(px(18.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(t.text)
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .child(label)
                .children(key.map(|k| div().text_size(px(11.)).text_color(t.faint).child(k)))
        };
        let menu = div()
            .min_w(px(170.))
            .p(px(4.))
            .flex()
            .flex_col()
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(8.))
            .shadow_lg()
            .text_size(px(12.5))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tab_menu = None;
                cx.notify();
            }))
            .child(item("tab-menu-rename", "Rename", None).on_click(
                cx.listener(move |this, _, window, cx| this.start_rename(index, window, cx)),
            ))
            .child(
                item("tab-menu-close", "Close", Some("Ctrl+Shift+W")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.tab_menu = None;
                        this.close_tab(index, window, cx);
                    },
                )),
            );
        Some(deferred(anchored().position(at).child(menu)).into_any_element())
    }

    /// Asks before a file tab's unsaved edits go with it.
    fn discard_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let discard = self.discard.clone()?;
        let run = self.workspace()?.run()?;
        let name = match &discard {
            Discard::Tab(index) => run.tabs.get(*index)?.title(cx),
            Discard::Open(path) => path.rsplit('/').next().unwrap_or(path).to_string(),
        };
        let card = dialog_card(t, 460.)
            .child(dialog_title(t, &format!("Close {name}?")))
            .child(
                div()
                    .text_color(t.muted)
                    .child("Its unsaved edits are lost."),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(t.faint)
                            .text_size(px(12.))
                            .child("Enter closes · Esc cancels"),
                    )
                    .child(div().flex_1())
                    .child(
                        button(t, "discard-cancel", "Cancel", false).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.discard = None;
                                this.focus_active(window, cx);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button(t, "discard-confirm", "Close", true).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.confirm_discard(discard.clone(), window, cx)
                            },
                        )),
                    ),
            );
        Some(overlay(card))
    }

    fn close_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let closing = self.closing.as_ref().filter(|c| !c.quiet)?;
        let ws = self.workspaces.iter().find(|w| w.id == closing.ws)?;
        let host = ws.host.read(cx);
        let (title, what) = match closing.run {
            Some(id) => {
                let run = ws.runs.iter().find(|r| r.id == id);
                let name = run
                    .and_then(|r| host.branch(&r.path))
                    .unwrap_or("the run")
                    .to_string();
                let container = run.is_some_and(|r| r.place.container.is_some());
                (
                    format!("Close {name}?"),
                    match container {
                        true => "Its agent and terminals end, and its container is removed.",
                        false => "Its agent and terminals end.",
                    },
                )
            }
            None => (
                format!("Close {}?", ws.name),
                "Every run in it ends: agents, terminals and containers.",
            ),
        };
        let unsaved: Vec<String> = (ws.runs.iter())
            .filter(|r| closing.run.is_none_or(|id| r.id == id))
            .flat_map(|r| {
                (r.tabs.iter())
                    .filter(|t| ws.tab_dirty(r, t, cx))
                    .map(|t| t.title(cx))
                    .chain(r.changes.read(cx).unsaved(cx))
            })
            .collect();
        let mut card = dialog_card(t, 560.)
            .child(dialog_title(t, &title))
            .child(div().text_color(t.muted).child(what))
            .when(!unsaved.is_empty(), |card| {
                card.child(
                    div()
                        .text_color(t.input)
                        .child(format!("Unsaved edits are lost: {}.", unsaved.join(", "))),
                )
            });
        if !closing.worktrees.is_empty() {
            let pick = |remove: bool| {
                cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    if let Some(c) = this.closing.as_mut() {
                        c.remove = remove;
                    }
                    cx.notify();
                })
            };
            let changes: Vec<String> = (closing.worktrees.iter())
                .map(|(path, count)| {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    match count {
                        None => format!("{name}: counting changes…"),
                        Some(Ok(0)) => format!("{name}: no uncommitted changes"),
                        Some(Ok(1)) => format!("{name}: 1 uncommitted change"),
                        Some(Ok(n)) => format!("{name}: {n} uncommitted changes"),
                        Some(Err(e)) => format!("{name}: changes unknown ({e})"),
                    }
                })
                .collect();
            let losing = closing
                .worktrees
                .iter()
                .any(|(_, c)| !matches!(c, Some(Ok(0))));
            let several = closing.worktrees.len() > 1;
            card = card
                .child(
                    option_card(
                        t,
                        "keep-worktree",
                        !closing.remove,
                        false,
                        if several {
                            "Keep the worktrees"
                        } else {
                            "Keep the worktree"
                        },
                        "The folder and its branch stay, changes and all.",
                    )
                    .on_click(pick(false)),
                )
                .child(
                    option_card(
                        t,
                        "remove-worktree",
                        closing.remove,
                        false,
                        if several {
                            "Remove the worktrees"
                        } else {
                            "Remove the worktree"
                        },
                        "The folder goes, with any uncommitted changes. The branch stays.",
                    )
                    .on_click(pick(true)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .text_size(px(12.))
                        .text_color(if closing.remove && losing {
                            t.error
                        } else {
                            t.muted
                        })
                        .children(changes.into_iter().map(|c| div().child(c))),
                )
                .child(
                    div()
                        .id("remember")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(t.text)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(c) = this.closing.as_mut() {
                                c.remember = !c.remember;
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(10.))
                                .rounded(px(2.))
                                .border_1()
                                .border_color(if closing.remember { t.accent } else { t.muted })
                                .when(closing.remember, |d| d.bg(t.accent)),
                        )
                        .child("Remember this decision"),
                );
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_color(t.faint).text_size(px(12.)).child(
                    if closing.worktrees.is_empty() {
                        "Enter closes · Esc cancels"
                    } else {
                        "Enter closes · ↑↓ switches · Space remembers · Esc cancels"
                    },
                ))
                .child(div().flex_1())
                .child(
                    button(t, "close-cancel", "Cancel", false).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.closing = None;
                            this.focus_active(window, cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button(t, "close-confirm", "Close", true)
                        .on_click(cx.listener(|this, _, window, cx| this.finish_close(window, cx))),
                ),
        );
        Some(overlay(card))
    }
}

/// A small "×" that closes something, without selecting what it sits on.
/// Across the top of a shell left behind when its run moved: where it is
/// and where the run went, with Follow, which takes it there, and × to hide
/// it until the run moves again.
fn behind_bar(session: &str, behind: &Behind, t: &Theme, cx: &mut Context<Root>) -> Div {
    let (follow, hide) = (session.to_string(), session.to_string());
    div()
        .h(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(12.))
        .border_b_1()
        .border_color(t.border)
        .bg(t.chrome)
        .text_size(px(12.))
        .text_color(t.input)
        .child(match behind.removed {
            true => format!(
                "This shell's folder was removed; the run is in {}.",
                folder_name(&behind.run)
            ),
            false => format!(
                "This shell is still in {}; the run moved to {}.",
                folder_name(&behind.home),
                folder_name(&behind.run)
            ),
        })
        .child(div().flex_1())
        .child(
            div()
                .id("shell-follow")
                .cursor_pointer()
                .text_color(t.bright)
                .hover(|s| s.text_color(t.input))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(run) = this.run_with_terminal(&follow) {
                        run.follow(&follow, cx);
                    }
                    this.focus_active(window, cx);
                    cx.notify();
                }))
                .child("Follow"),
        )
        .child(close_x(t, "shell-behind-hide".into()).on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(run) = this.run_with_terminal(&hide) {
                    run.hide_behind(&hide);
                }
                cx.notify();
            },
        )))
}

/// A folder's name, the last part of its path.
fn folder_name(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

fn close_x(t: &Theme, id: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(4.))
        .rounded(px(3.))
        .text_size(px(12.))
        .text_color(t.faint)
        .cursor_pointer()
        .hover(|s| s.text_color(t.bright).bg(t.hover))
        .child("×")
}

fn dialog_card(t: &Theme, width: f32) -> Div {
    div()
        .w(px(width))
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(18.))
        .bg(t.raised)
        .border_1()
        .border_color(t.border)
        .rounded(px(10.))
        .shadow_lg()
}

/// A heading of the app's own: National Park, in capitals.
fn heading(text: &str) -> Div {
    div()
        .font_family(theme::HEADING_FONT)
        .child(text.to_uppercase())
}

fn dialog_title(t: &Theme, title: &str) -> Div {
    heading(title)
        .text_size(px(17.))
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_color(t.bright)
}

/// A dialog's card over the dimmed window.
fn overlay(card: Div) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::hsla(0., 0., 0., 0.45))
        .occlude()
        .child(card)
        .into_any_element()
}

/// One of a dialog's options: a choice of several (round), or a box to
/// tick (square).
fn option_card(
    t: &Theme,
    id: &'static str,
    on: bool,
    square: bool,
    title: &'static str,
    note: &'static str,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .gap(px(10.))
        .p(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .cursor_pointer()
        .child(
            div()
                .mt(px(3.))
                .size(px(10.))
                .flex_none()
                .border_1()
                .border_color(if on { t.accent } else { t.muted })
                .when(!square, |d| d.rounded_full())
                .when(square, |d| d.rounded(px(2.)))
                .when(on, |d| d.bg(t.accent)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(t.bright).child(title))
                .child(div().text_color(t.muted).text_size(px(12.)).child(note)),
        )
}

fn button(t: &Theme, id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(12.))
        .py(px(5.))
        .rounded(px(6.))
        .cursor_pointer()
        .border_1()
        .when(primary, |d| {
            // The background holds its contrast with the accent in every
            // theme, light accents and dark.
            d.bg(t.accent).border_color(t.accent).text_color(t.bg)
        })
        .when(!primary, |d| {
            d.border_color(t.border)
                .text_color(t.text)
                .hover(|s| s.bg(t.hover))
        })
        .child(label)
}

fn add_run_button(t: &Theme, label: &'static str, cx: &mut Context<Root>) -> Stateful<Div> {
    div()
        .id("new-run")
        .flex_none()
        .px(px(8.))
        .flex()
        .items_center()
        .text_size(px(12.5))
        .text_color(t.muted)
        .cursor_pointer()
        .hover(|s| s.text_color(t.bright))
        .on_click(cx.listener(|this, _, window, cx| this.open_new_run(window, cx)))
        .child(label)
}

/// A run's state as a small still dot: needs you, the only one that stands
/// out; working; done; and idle, a ring.
fn state_dot(t: &Theme, state: RunState) -> Div {
    match state {
        RunState::NeedsYou => dot(t.input, false),
        RunState::Done => dot(t.done, false),
        RunState::Working => dot(t.working, false),
        RunState::Idle => dot(t.idle, true),
    }
}

/// The width a workspace tab keeps at its right edge for its ×, and pads on
/// its left to match.
const WS_CLOSE: f32 = 20.;

/// A tab's count of runs that need you, a green dot for one finished
/// unseen, and a blue one for one working.
fn badges(t: &Theme, attention: Attention) -> Vec<AnyElement> {
    let Attention {
        need,
        done,
        working,
    } = attention;
    let mut out = Vec::new();
    if need > 0 {
        out.push(
            div()
                .flex_none()
                .min_w(px(16.))
                .h(px(16.))
                .px(px(4.))
                .rounded_full()
                .bg(t.input)
                .text_color(t.chrome)
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(need.to_string())
                .into_any_element(),
        );
    }
    if done {
        out.push(dot(t.done, false).into_any_element());
    }
    if working {
        out.push(dot(t.working, false).into_any_element());
    }
    out
}

/// How long ago, shortly: "now", "4m", "2h", "3d".
fn ago(at: Instant) -> String {
    let secs = at.elapsed().as_secs();
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

/// A run state's dot; `hollow` for idle, a ring.
fn dot(color: Hsla, hollow: bool) -> Div {
    let d = div().size(px(8.)).flex_none().rounded_full();
    if hollow {
        d.border_1().border_color(color)
    } else {
        d.bg(color)
    }
}

/// How near an end of the row of tabs a dragged tab scrolls it, in pixels.
const TAB_DRAG_EDGE: f32 = 48.;
/// The fastest a dragged tab scrolls the row, in pixels a frame.
const TAB_DRAG_SPEED: f32 = 14.;
/// The height of the tabs' scrollbar, and the shortest its thumb gets.
const TAB_THUMB: f32 = 4.;
const TAB_THUMB_MIN: f32 = 24.;

/// The scrollbar's thumb for a row `width` wide scrolled to `offset` (0 or
/// less) of `max`: its left edge and width, or none when nothing is out of
/// sight.
fn thumb_span(offset: f32, max: f32, width: f32) -> Option<(f32, f32)> {
    if max < 0.5 || width <= 0. {
        return None;
    }
    let thumb = (width * width / (width + max))
        .max(TAB_THUMB_MIN)
        .min(width);
    let left = (-offset / max).clamp(0., 1.) * (width - thumb);
    Some((left, thumb))
}

/// What's dragged for the tabs' scrollbar.
#[derive(Clone, Copy)]
struct TabThumb;

/// A run's tab brought into view: its place in the row, the files tab first,
/// and what decides the row's width, read as it's drawn. A change in any of
/// them brings the tab shown into view again.
#[derive(Clone, Copy, PartialEq)]
struct TabInView {
    workspace: u64,
    run: u32,
    at: usize,
    window: Pixels,
    /// The agent sidebar: open, and its width.
    agent: (bool, Option<f32>),
}

/// A tab being dragged to a new place, drawn under the mouse as it goes.
#[derive(Clone)]
struct DraggedTab {
    from: usize,
    title: SharedString,
    theme: Theme,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .h(px(32.))
            .px(px(14.))
            .flex()
            .items_center()
            .bg(t.raised)
            .border_1()
            .border_color(t.accent)
            .rounded(px(4.))
            .shadow_md()
            .font_family(theme::UI_FONT)
            .text_size(px(12.5))
            .text_color(t.bright)
            .child(self.title.clone())
    }
}

/// The size of a tab's title, and of a name typed in its place.
const TAB_TEXT: f32 = 12.5;

fn tab_button(id: SharedString, t: &Theme, selected: bool) -> Stateful<Div> {
    let d = div()
        .id(id)
        .flex()
        .items_center()
        .px(px(14.))
        .text_size(px(TAB_TEXT))
        .border_r_1()
        .border_color(t.border)
        .cursor_pointer();
    if selected {
        // The accent along the top, as the identity draws it.
        d.relative().bg(t.bg).text_color(t.bright).child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(2.))
                .bg(t.accent),
        )
    } else {
        d.text_color(t.muted).hover(|s| s.bg(t.hover))
    }
}

/// A terminal's link, once the folder its program is in is known, if it was
/// asked for: whether it leads anywhere, told the terminal, or, clicked,
/// opened or said to lead nowhere.
#[allow(clippy::too_many_arguments)]
fn follow_link(
    this: gpui::WeakEntity<Root>,
    handle: gpui::AnyWindowHandle,
    ws: u64,
    run: u32,
    view: Entity<TerminalView>,
    link: term::Link,
    open: bool,
    place: terminal_link::RunPaths,
    host: Entity<Host>,
    cx: &mut App,
) {
    // A path as the note shows it: from `~` on this machine.
    let local = place.local;
    let shown = move |path: &str| match std::env::var("HOME") {
        Ok(home) if local => match path.strip_prefix(&home) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_string(),
        },
        _ => path.to_string(),
    };
    // Once the window's update is over: a web address opens at once, from
    // within the click's, where the window can't be reached again.
    let opened = move |opening: terminal_link::Opening, cx: &mut App| {
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                this.update(cx, |root, cx| {
                    root.open_reference(ws, run, opening, window, cx)
                })
            });
        })
    };
    match place.wanted(&link) {
        None if open => {
            let text = match &link.found {
                term::links::Found::Url(url) => url.clone(),
                term::links::Found::Path { path, .. } => path.clone(),
            };
            view.update(cx, |v, cx| v.link_failed(&link, "Can't open", &text, cx))
        }
        None => view.update(cx, |v, cx| v.link_checked(&link, false, cx)),
        Some(terminal_link::Wanted::Page(url)) if open => {
            opened(terminal_link::Opening::Page(url), cx)
        }
        Some(terminal_link::Wanted::Page(_)) => {
            view.update(cx, |v, cx| v.link_checked(&link, true, cx))
        }
        Some(terminal_link::Wanted::File { path, line, column }) => {
            let looked_for = path.clone();
            host.update(cx, |h, _| {
                h.find_file(path, move |found, cx| {
                    let opening = (found.as_ref()).map(|f| place.opening(f, line, column));
                    if !open {
                        view.update(cx, |v, cx| v.link_checked(&link, opening.is_some(), cx));
                        return;
                    }
                    match opening {
                        Some(opening) => opened(opening, cx),
                        None => {
                            let path = shown(&looked_for);
                            view.update(cx, |v, cx| v.link_failed(&link, "No file at", &path, cx));
                        }
                    }
                })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tabs_thumb_is_the_share_in_sight_and_moves_with_the_row() {
        // 400 wide of 1000: the thumb is 160, from 0 to the far end.
        assert_eq!(thumb_span(0., 600., 400.), Some((0., 160.)));
        assert_eq!(thumb_span(-300., 600., 400.), Some((120., 160.)));
        assert_eq!(thumb_span(-600., 600., 400.), Some((240., 160.)));
        // Never too short to grab, and none when everything fits.
        assert_eq!(
            thumb_span(0., 100_000., 400.).map(|t| t.1),
            Some(TAB_THUMB_MIN)
        );
        assert_eq!(thumb_span(0., 0., 400.), None);
    }
}
