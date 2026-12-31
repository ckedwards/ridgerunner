//! The window: the overview and the workspace tabs in the title bar, the run
//! strip under them when a workspace has more than one run, the run's tabs,
//! and the agent sidebar on the right of every tab.
//!
//! The app's own keys, caught here before any tab's, are the everywhere
//! shortcuts of `crate::shortcuts`. Their defaults are all Ctrl+Shift,
//! Ctrl+Alt, or Ctrl with a key no program reads, so they never take a key a
//! program in a terminal needs: Ctrl+Shift+T opens a shell tab, Ctrl+Shift+W
//! closes it, Ctrl+Shift+Tab and Ctrl+Tab move between the run's tabs,
//! Ctrl+PageUp and Ctrl+PageDown between workspaces, Ctrl+Shift+PageUp and
//! Ctrl+Shift+PageDown between its runs, Ctrl+Alt+PageUp and
//! Ctrl+Alt+PageDown move the tab shown along its row, and Ctrl+Shift+A
//! shows, hides and focuses the agent. Ctrl+Shift+N starts a new run in the
//! workspace, and Ctrl+Shift+O adds a workspace. Ctrl+, opens the settings.
//!
//! A run's tab closes from its ×, a middle click or its menu, and renames
//! from a double click or its menu, which a right click opens.

mod add_workspace;
mod agent_browser;
mod agents;
mod auto_close;
mod auto_merge;
mod close_plan;
mod close_run;
mod commands;
mod current;
mod lookout;
mod new_run;
mod page_tools;
mod pull_request;
mod run_bar;
mod run_tools;
mod runs_view;
mod save_as;
mod settings;
mod stack;
mod start_run;
mod status_bar;
mod strays;
mod tab_bar;
mod tab_menu;

use crate::file::{FileView, LockedWanted, OpenLink, SaveAsWanted, Spot};
use crate::menu::{self, Dropdown, context_item, context_menu, context_toggle, icon};
use crate::waxwing::{WaxwingEvent, WaxwingView};
use crate::{
    attention::{self, Sound},
    changes::{ChangesView, FilesEvent, Side},
    clipped::{self, Clipped},
    commands::Pane,
    field::{self, Field},
    host::{
        AgentChanged, AgentMoved, Branches, CommandStarted, ConversationChanged, FolderRemoved,
        Host, SessionEnded, ToolCall,
    },
    link::{Daemon, Target, parse_place},
    look,
    shortcuts::{Id, Keys, Place as KeyPlace},
    split::{self, AgentEdge, Sizes},
    state::{self, AgentPane, Appearance, SavedRun, SavedWorkspace, State},
    terminal_link,
    theme::{self, Theme},
    workspace::{
        AgentKind, AskedPullRequest, Attention, Behind, Credentials, Pending, Place as RunPlace,
        Run, RunState, Start, Tab, View, Workspace, container_target,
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
use gpui_kit::component::input::{
    IndentInline, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp,
};
use gpui_kit::component::scroll::Scrollbar;
use proto::{AgentState, Container, Place};
use status_bar::{Notice, Source};
use std::{
    cell::Cell,
    sync::Arc,
    time::{Duration, Instant},
};
pub(crate) use tab_bar::move_item;
use tab_bar::{Bar, Bars};
use term::{LinkEvent, TerminalView};

/// The agent sidebar's share of the window, and its widest, until dragged;
/// and the least it and the tabs beside it are dragged to.
const AGENT_SHARE: f32 = 0.4;
const AGENT_MAX: f32 = 560.;
const AGENT_MIN: f32 = 260.;
const TABS_MIN: f32 = 360.;
/// How long a close without asking waits to find everything safe before it
/// asks after all.
const QUIET_CLOSE_WAIT: Duration = Duration::from_secs(4);

pub struct Root {
    workspaces: Vec<Workspace>,
    active: usize,
    /// The overview tab is open, rather than the active workspace.
    overview: bool,
    overview_scroll: ScrollHandle,
    agent_open: bool,
    /// The agent fills the run, its view hidden, rather than being a
    /// sidebar.
    agent_wide: bool,
    /// Holds the keys while no terminal is on screen.
    focus: FocusHandle,
    new_run: Option<NewRun>,
    /// Focus the active terminal at the next frame: a run started from a
    /// callback, which has no window to focus with.
    refocus: bool,
    /// Focus the tab shown once its view is made, in the frame being drawn.
    focus_made: bool,
    add_workspace: Option<AddWorkspace>,
    /// Save As, for a file view.
    save_as: Option<save_as::SaveAs>,
    /// Every host reached, shared by the workspaces on it.
    hosts: Vec<Entity<Host>>,
    daemon: Arc<Daemon>,
    /// This app's id, from the state file, which its sessions are kept with.
    app: String,
    /// Places added before, most recent first.
    recent: Vec<String>,
    closing: Option<Closing>,
    /// Close a run without asking when everything that can go is safe to:
    /// its worktree clean, its branches merged.
    close_quietly: bool,
    /// What the agent may do to the workspace's runs.
    agent_runs: state::AgentRuns,
    /// Sounds for runs off screen that need you or finish.
    sounds: bool,
    /// The cookie handoff, an advanced setting; the pages read it as
    /// `handoff::Enabled`.
    cookie_handoff: bool,
    /// Advanced's "Tool calls as sent", for Waxwing: `waxwing::Raw`.
    waxwing_raw: bool,
    /// The lookout pulls by itself, as Settings has it.
    auto_pull: bool,
    /// The sites a 404 offers no handoff on; the pages read it as
    /// `handoff::Quiet`.
    handoff_quiet: std::collections::BTreeSet<String>,
    /// Where a handoff signs in for pages that don't say; the pages read
    /// it as `handoff::Starts`. Settings' fields for a new one, and why
    /// the last one added wasn't.
    handoff_starts: std::collections::BTreeMap<String, String>,
    handoff_fields: (Entity<InputState>, Entity<InputState>),
    handoff_start_error: Option<String>,
    /// Settings' Waxwing tab's fields.
    waxwing_fields: settings::waxwing_tab::Fields,
    /// The browsers and the extension's state in each, for Settings'
    /// Advanced tab, and why turning the handoff on failed, if it did.
    handoff_browsers: Vec<crate::handoff::BrowserState>,
    handoff_error: Option<String>,
    /// The page tabs' requests for the handoff's setting.
    page_tab_events: std::collections::HashMap<gpui::EntityId, gpui::Subscription>,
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
    /// The field that starts a run in each workspace's Runs view, by the
    /// workspace's id, and where the view is scrolled.
    first_prompts: std::collections::HashMap<u64, runs_view::FirstPrompt>,
    runs_scroll: ScrollHandle,
    /// How each lookout's default branch stands, by its workspace's id.
    kept: std::collections::HashMap<u64, current::Kept>,
    /// Each lookout's checkout, watched for changes, by its workspace's id.
    strays: std::collections::HashMap<u64, (Entity<strays::Watched>, gpui::Subscription)>,
    /// What's being done about a lookout's changes, or asked first.
    clearing: Option<strays::Clearing>,
    /// The workspace just added, until it's known whether its checkout is on
    /// its default branch.
    just_added: Option<u64>,
    /// The settings dialog, when open.
    settings: Option<settings::Settings>,
    /// The agents' browsers, and their use of pages.
    agent_browser: agent_browser::AgentBrowser,
    /// The window, for what arrives outside a render: an agent's call.
    handle: gpui::AnyWindowHandle,
    /// The browser's engine, for every page of the user's; its host starts
    /// with the first page.
    pub(crate) engine: Entity<browser::Engine>,
    /// The window is in front, as the system last said.
    in_front: bool,
    /// What went wrong out of sight, such as a worktree that couldn't be
    /// removed, oldest first, each until dismissed: on the status bar.
    notices: Vec<Notice>,
    /// The status bar's list of every notice is open.
    notices_open: Dropdown,
    notice_scroll: ScrollHandle,
    /// A file with unsaved edits in the active run, asked about before it
    /// closes.
    discard: Option<Discard>,
    /// The workspace whose lookout is to be unlocked, once the user agrees.
    unlocking: Option<u64>,
    /// Each run's Files, listened to for what it asks and watched for
    /// changes to save, and its pages and files listened to.
    listening: std::collections::HashMap<gpui::EntityId, Vec<gpui::Subscription>>,
    /// Each page's tab, its bar over it, by the page's entity.
    page_tabs: std::collections::HashMap<gpui::EntityId, Entity<crate::page_tab::PageTab>>,
    /// A tab of the active run, or a run, being renamed, with the field its
    /// name is typed in.
    renaming: Option<(Renaming, Entity<InputState>)>,
    /// A new branch's name for the top of a run's stack, being typed.
    naming_branch: Option<stack::NamingBranch>,
    /// The run chip's panel, open.
    chip_panel: Dropdown<stack::Opened>,
    /// The run's ⋯ menu, open.
    run_menu: Dropdown<stack::Opened>,
    /// The pull requests of the branches of each folder's stack, as last
    /// asked when its chip's panel opened.
    stack_pulls: std::collections::HashMap<String, Vec<(String, Option<proto::PullRequest>)>>,
    /// What GitHub allows for the auto-merge of each folder's open pull
    /// request, by its number, as last asked when its chip's panel opened.
    merge_options: std::collections::HashMap<String, (u64, Result<proto::MergeOptions, String>)>,
    /// A change to a pull request's auto-merge from the chip's panel.
    auto_merge: Option<auto_merge::Flow>,
    /// A tab's menu, open.
    tab_menu: Option<tab_menu::TabMenu>,
    /// A run's menu in the run strip, by its id in the active workspace,
    /// where the right click was.
    strip_menu: Option<(u32, Point<Pixels>)>,
    /// The "+" menu, Shell or Page.
    new_menu: Dropdown,
    /// A page tab just opened from it, whose address field gets the keys
    /// once its bar is made.
    edit_new_page: bool,
    /// The rows of tabs, scrolled sideways when they don't fit and
    /// reordered by dragging: the workspaces, the active workspace's runs,
    /// and the active run's tabs.
    bars: [tab_bar::TabBar; 3],
    /// The state file, written when what's kept changes.
    store: std::cell::RefCell<state::Store>,
    /// Saved workspaces that didn't read, or whose target didn't, kept as
    /// they were in the file so each save writes them back.
    unread: Vec<serde_json::Value>,
    /// A save soon, after a change: one for a burst of changes.
    saving: Option<gpui::Task<()>>,
    /// The countdown over the run on screen, set to close when merged, as
    /// its pull requests merged.
    countdown: Option<auto_close::Countdown>,
    /// Runs set to close when merged whose close is being checked.
    checks: Vec<auto_close::Check>,
    /// The run on screen as last drawn, by workspace and run id.
    shown: Option<(u64, u32)>,
}

/// What's being renamed.
#[derive(Clone, Copy, PartialEq)]
enum Renaming {
    /// A tab of the active run, by index in its tabs.
    Tab(usize),
    /// A run, by its workspace's id and its own: ids repeat across
    /// workspaces, and another's tab may be shown before the rename ends.
    Run { ws: u64, id: u32 },
}

/// A file with unsaved edits, asked about before it closes.
#[derive(Clone, PartialEq)]
enum Discard {
    /// A file tab, by index in the run's tabs.
    Tab(usize),
    /// A file open in Files, by its path in the worktree.
    Open(String),
}

/// The close dialog: for a run, or a workspace and all its runs.
struct Closing {
    ws: u64,
    /// The run, by id; None for the whole workspace.
    run: Option<u32>,
    /// The worktrees and branches that can go, and which are ticked.
    plan: close_plan::Plan,
    /// The box "Don't ask again", as ticked here: the setting, once the
    /// dialog closes with either button. It skips the dialog only for a
    /// close that's all merged, clean and saved.
    quietly: bool,
    /// Closing without asking unless something turns out not to be safe:
    /// nothing is drawn while it's counted and checked.
    quiet: bool,
    /// What the keys are on, among the plan's toggles and then the box;
    /// None until they move.
    at: Option<usize>,
    /// Tells this close from a later one, for its wait without asking.
    serial: u64,
}

/// What goes with a run that closes, besides its agent, terminals and a
/// container no other run shares.
#[derive(Clone, Default)]
pub(super) struct Removing {
    pub worktree: bool,
    /// Branches deleted once the worktree's gone, or at once when it stays:
    /// each only if it's merged, unless forced.
    pub branches: Vec<close_plan::Deleting>,
}

/// Hears how closing a run went: what was removed, or what failed.
pub(super) type Done = Box<dyn FnOnce(Result<String, String>, &mut App)>;

/// The new-run dialog. Its first page: a new worktree on a new branch or
/// one that exists, a worktree that exists, or the checkout as it is. Its
/// second, for a worktree that gets a container: what of the host's the
/// container is given.
struct NewRun {
    ws: usize,
    setup: new_run::Setup,
    /// None while they load.
    branches: Option<Result<Branches, String>>,
    /// The line picked in the setup's list: a base, a branch or a worktree.
    base: usize,
    /// The remotes, fetched for the branches that exist.
    fetch: new_run::Fetch,
    /// The new branch's name.
    name: Field,
    /// Where the setup's list is scrolled.
    bases_scroll: ScrollHandle,
    error: Option<String>,
    /// Where a long error is scrolled, on either page: only one shows.
    error_scroll: ScrollHandle,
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
            match this.in_front {
                true => this.keep_shown_current(cx),
                false => this.save(cx),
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
        // The pull requests of runs set to close when merged.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(auto_close::LOOK_EVERY).await;
                if this.update(cx, |r, cx| r.watch_merges(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        // A running command's time, in its output's header, moves on by the
        // second while it's on screen; Sync stack's steps with it.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let tick = |r: &mut Self, cx: &mut Context<Self>| {
                    r.ask_sync_state_again(cx);
                    if r.command_on_screen_running() {
                        r.poll_sync_output(cx);
                        cx.notify()
                    }
                };
                if this.update(cx, tick).is_err() {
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
        cx.set_global(crate::handoff::Enabled(state.cookie_handoff));
        cx.set_global(crate::waxwing::Raw(state.waxwing_raw));
        cx.set_global(crate::handoff::Quiet(state.handoff_quiet.clone()));
        cx.set_global(crate::handoff::Starts(state.handoff_starts.clone()));
        let handoff_fields = (
            crate::field::state("", "Start of the pages' address", window, cx),
            crate::field::state("", "Page to sign in from", window, cx),
        );
        for field in [&handoff_fields.0, &handoff_fields.1] {
            cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.add_handoff_start(window, cx);
                }
            })
            .detach();
        }
        let waxwing_fields = settings::waxwing_tab::Fields::new(window, cx);
        let mut root = Self {
            workspaces: Vec::new(),
            active: 0,
            overview: false,
            overview_scroll: ScrollHandle::new(),
            agent_open: state.agent != AgentPane::Collapsed,
            agent_wide: state.agent == AgentPane::Wide,
            focus: cx.focus_handle(),
            new_run: None,
            first_prompts: Default::default(),
            runs_scroll: ScrollHandle::new(),
            kept: Default::default(),
            strays: Default::default(),
            clearing: None,
            just_added: None,
            refocus: false,
            focus_made: false,
            save_as: None,
            add_workspace: None,
            hosts: Vec::new(),
            daemon,
            app: state.app,
            recent: state.recent,
            closing: None,
            close_quietly: state.close_quietly,
            agent_runs: state.agent_runs,
            sounds: state.sounds,
            cookie_handoff: state.cookie_handoff,
            waxwing_raw: state.waxwing_raw,
            auto_pull: state.auto_pull,
            handoff_quiet: state.handoff_quiet,
            handoff_starts: state.handoff_starts,
            handoff_fields,
            handoff_start_error: None,
            waxwing_fields,
            handoff_browsers: Vec::new(),
            handoff_error: None,
            page_tab_events: std::collections::HashMap::new(),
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
            notices: Vec::new(),
            notices_open: Dropdown::default(),
            notice_scroll: ScrollHandle::new(),
            listening: std::collections::HashMap::new(),
            page_tabs: std::collections::HashMap::new(),
            discard: None,
            unlocking: None,
            renaming: None,
            naming_branch: None,
            chip_panel: Dropdown::default(),
            run_menu: Dropdown::default(),
            stack_pulls: std::collections::HashMap::new(),
            merge_options: std::collections::HashMap::new(),
            auto_merge: None,
            tab_menu: None,
            strip_menu: None,
            new_menu: Dropdown::default(),
            edit_new_page: false,
            bars: [
                tab_bar::TabBar::new(),
                tab_bar::TabBar::new(),
                tab_bar::TabBar::new(),
            ],
            store: std::cell::RefCell::new(store),
            unread: Vec::new(),
            saving: None,
            countdown: None,
            checks: Vec::new(),
            shown: None,
        };
        cx.set_global(crate::file::PageEngine(root.engine.clone()));
        cx.set_global(state.sizes);
        cx.observe_global::<Sizes>(|this, cx| this.save_soon(cx))
            .detach();
        // The settings, before any terminal opens.
        term::set_scrollback_lines(root.scrollback as usize);
        crate::shortcuts::apply(Keys::from_saved(&state.shortcuts), cx);
        root.apply_theme(window, cx);
        // The extension and its helper put in place again, as an update
        // brings new ones, and the helper told this is the app to answer.
        if root.cookie_handoff {
            root.set_cookie_handoff(true, cx);
        }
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
            ws.order = saved.runs.iter().map(|r| r.id).collect();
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
            ws.unlocked = saved.unlocked;
            // Its checkout's saved container isn't brought up until it's
            // known that it has no lookout, which runs on the host.
            if let Some(flow) = saved.flow {
                ws.learn_flow(flow, root.default_agent.unwrap_or_default(), colors, cx);
            }
            let ws_id = ws.id;
            root.workspaces.push(ws);
            root.start_waiting(ws_id, false, cx);
            match saved.flow {
                Some(_) => root.start_waiting(ws_id, true, cx),
                None => root.ask_flow(ws_id, cx),
            }
        }
        // The state file set aside at startup, if it was.
        if let Some(notice) = notice {
            root.tell(Source::Ridgerunner, notice);
        }
        if !unread.is_empty() {
            let kept = format!(
                "Saved workspaces left closed, and kept in the state file as they were: {}.",
                unread.join("; ")
            );
            eprintln!("ridge: {kept}");
            root.tell(Source::Ridgerunner, kept);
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
                    // Its first run comes once its host says what the folder
                    // is: a lookout, or a run in the folder.
                    let ws = Workspace::new(host, path, false, cx);
                    let id = ws.id;
                    root.workspaces.push(ws);
                    root.active = root.workspaces.len() - 1;
                    root.ask_flow(id, cx);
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
        let app = self.app.clone();
        let host = cx.new(|cx| Host::new(target, daemon, app, cx));
        cx.observe(&host, |this, host, cx| {
            // A run is named after its branch once that's known.
            let mut named = false;
            for ws in (this.workspaces.iter_mut()).filter(|ws| ws.host == host) {
                named |= ws.name_runs(cx);
            }
            if named {
                this.save_soon(cx);
            }
            cx.notify()
        })
        .detach();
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
        cx.subscribe(&host, |this, host, ev: &FolderRemoved, cx| {
            this.folder_removed(host, ev, cx)
        })
        .detach();
        cx.subscribe(&host, |this, _, ev: &SessionEnded, cx| {
            this.command_ended(ev, cx)
        })
        .detach();
        cx.subscribe(&host, |this, _, ev: &CommandStarted, cx| {
            this.command_changed(&ev.terminal, cx)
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
                flow: ws.flow,
                unlocked: ws.unlocked,
                // In the strip's order, those waiting on their containers
                // among them.
                runs: {
                    let mut runs: Vec<SavedRun> = (ws.runs.iter())
                        .map(|run| run.saved(cx))
                        .chain(ws.pending.iter().map(|p| p.saved.clone()))
                        .collect();
                    runs.sort_by_key(|r| (ws.rank(r.id), r.id));
                    runs
                },
                active_run: {
                    let id = ws.run().map(|r| r.id).or(ws.want_run);
                    let mut ids: Vec<u32> = (ws.runs.iter().map(|r| r.id))
                        .chain(ws.pending.iter().map(|p| p.id))
                        .collect();
                    ids.sort_by_key(|id| (ws.rank(*id), *id));
                    id.and_then(|id| ids.iter().position(|i| *i == id))
                        .unwrap_or(0)
                },
            })
            .map(state::Kept::Read)
            .chain((self.unread.iter()).map(|v| state::Kept::Unread(v.clone(), String::new())))
            .collect();
        State {
            app: self.app.clone(),
            workspaces,
            active: self.active,
            recent: self.recent.clone(),
            close_quietly: self.close_quietly,
            agent_runs: self.agent_runs,
            sounds: self.sounds,
            cookie_handoff: self.cookie_handoff,
            waxwing_raw: self.waxwing_raw,
            auto_pull: self.auto_pull,
            handoff_quiet: self.handoff_quiet.clone(),
            handoff_starts: self.handoff_starts.clone(),
            theme: self.theme_pair,
            appearance: self.appearance,
            scrollback: self.scrollback,
            container: self.container_defaults,
            default_agent: self.default_agent,
            shortcuts: cx.global::<Keys>().saved(),
            sizes: Sizes::get(cx),
            agent: match (self.agent_open, self.agent_wide) {
                (false, _) => AgentPane::Collapsed,
                (true, false) => AgentPane::Sidebar,
                (true, true) => AgentPane::Wide,
            },
        }
    }

    /// Listens to Files and the file views of each run not yet listened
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
        let pages: Vec<(gpui::EntityId, Entity<PageView>)> = (self.workspaces.iter())
            .flat_map(|ws| ws.pages().map(|v| (v.entity_id(), v.clone())))
            .collect();
        let app: &App = cx;
        let files: Vec<(gpui::EntityId, u64, u32, Entity<FileView>)> = (self.workspaces.iter())
            .flat_map(|ws| {
                ws.runs.iter().flat_map(move |r| {
                    (r.tabs.iter())
                        .filter_map(|t| match t {
                            Tab::File { view: Some(v), .. }
                            | Tab::Scratch { view: Some(v), .. } => Some(v.clone()),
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
                        (r.agent.view.terminal().cloned().into_iter())
                            .chain(r.tabs.iter().filter_map(|t| match t {
                                Tab::Terminal(t) => Some(t.view.clone()),
                                _ => None,
                            }))
                            .map(move |v| (v.entity_id(), ws.id, r.id, v))
                    })
                })
                .collect();
        let natives: Vec<(gpui::EntityId, u64, u32, Entity<WaxwingView>)> =
            (self.workspaces.iter())
                .flat_map(|ws| {
                    (ws.runs.iter()).filter_map(move |r| {
                        let v = r.agent.view.waxwing()?.clone();
                        Some((v.entity_id(), ws.id, r.id, v))
                    })
                })
                .collect();
        self.listening.retain(|id, _| {
            views.iter().any(|(v, ..)| v == id)
                || pages.iter().any(|(v, ..)| v == id)
                || files.iter().any(|(v, ..)| v == id)
                || terminals.iter().any(|(v, ..)| v == id)
                || natives.iter().any(|(v, ..)| v == id)
        });
        for (id, ws, run, native) in natives {
            if self.listening.contains_key(&id) {
                continue;
            }
            let subscription = cx.subscribe_in(
                &native,
                window,
                move |root, _, event: &WaxwingEvent, window, cx| match event {
                    // A file, or a folder read before its answer said so.
                    WaxwingEvent::ShowFile(path) if root.is_folder(ws, run, path, cx) => {
                        root.show_folder(ws, run, path, window, cx)
                    }
                    WaxwingEvent::ShowFile(path) => {
                        root.show_file(ws, run, path.clone(), None, window, cx)
                    }
                    WaxwingEvent::ShowFolder(path) => root.show_folder(ws, run, path, window, cx),
                    WaxwingEvent::OpenLink(url) => root.follow_link(ws, run, url, window, cx),
                    WaxwingEvent::ShowCommand(session) => {
                        root.show_pane(Pane::Commands, window, cx);
                        root.show_command(ws, run, session.clone(), window, cx);
                    }
                },
            );
            self.listening.insert(id, vec![subscription]);
        }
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
            let save_as = cx.subscribe(&file, move |root, view, _: &SaveAsWanted, cx| {
                root.open_save_as(ws, run, view, cx)
            });
            // Typed in, in the lookout's checkout: the two ways on.
            let locked = cx.subscribe_in(
                &file,
                window,
                move |root, _, event: &LockedWanted, window, cx| match event {
                    LockedWanted::NewRun => root.open_new_run(window, cx),
                    LockedWanted::Unlock => root.turn_padlock(ws, window, cx),
                },
            );
            self.listening
                .insert(id, vec![subscription, save_as, locked]);
        }
        for (id, page) in pages {
            if self.listening.contains_key(&id) {
                continue;
            }
            let subscription = cx.subscribe(&page, move |root, page, event: &PageEvent, cx| {
                match event {
                    // The page's own bar says a window can't be shown, or a
                    // download was refused.
                    PageEvent::Title
                    | PageEvent::Changed
                    | PageEvent::WindowUnshown
                    | PageEvent::SignIn(_)
                    | PageEvent::NotFound
                    | PageEvent::LoadStarted
                    | PageEvent::DownloadRefused { .. }
                    // Its tab's: the menu.
                    | PageEvent::ContextMenu(_) => {}
                    // A link that asks for a new window: another tab in the run.
                    PageEvent::NewWindow { url, popup } => {
                        root.open_from_page(&page, url.clone(), *popup, cx)
                    }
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
                        // Asked for in the run on screen, by a click.
                        FilesEvent::Show(side) => root.select_view(
                            match side {
                                Side::Files => View::Files,
                                Side::Changes => View::Changes,
                            },
                            window,
                            cx,
                        ),
                    },
                );
            // The files open and those shown are kept.
            let changes = cx.observe(&view, |root, _, cx| root.save_soon(cx));
            self.listening.insert(id, vec![subscription, changes]);
        }
    }

    /// A tab, its bar over it, for each page that hasn't one, and none for a
    /// page gone; and no browser for an agent with no page left.
    fn make_page_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_agent_browsers();
        let pulls: std::collections::HashSet<gpui::EntityId> = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .filter_map(|r| r.pull.as_ref()?.tab.view_id())
            .collect();
        let views: Vec<(Entity<PageView>, bool, bool)> = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .flat_map(|r| r.all_tabs())
            .filter_map(|t| match t {
                Tab::Page {
                    view: Some(v),
                    agents,
                    popup,
                    ..
                } => Some((v.clone(), agents.is_some(), *popup)),
                _ => None,
            })
            .collect();
        self.page_tabs
            .retain(|id, _| views.iter().any(|(v, ..)| v.entity_id() == *id));
        self.page_tab_events
            .retain(|id, _| views.iter().any(|(v, ..)| v.entity_id() == *id));
        for (view, agents, popup) in views {
            let id = view.entity_id();
            if self.page_tabs.contains_key(&id) {
                continue;
            }
            let tab = cx.new(|cx| {
                let tab = crate::page_tab::PageTab::new(view.clone(), agents, popup, window, cx);
                match pulls.contains(&id) {
                    true => tab.without_bar(),
                    false => tab,
                }
            });
            let events =
                cx.subscribe(
                    &tab,
                    move |root, _, event: &crate::page_tab::TabAsk, cx| match event {
                        crate::page_tab::TabAsk::SetUpHandoff => root.open_advanced_settings(cx),
                        crate::page_tab::TabAsk::Quiet(site) => {
                            let mut quiet = root.handoff_quiet.clone();
                            quiet.insert(site.clone());
                            root.set_handoff_quiet(quiet, cx);
                            root.save(cx);
                        }
                        crate::page_tab::TabAsk::OpenAsUser => root.open_as_user(id, cx),
                    },
                );
            self.page_tabs.insert(id, tab);
            self.page_tab_events.insert(id, events);
        }
    }

    /// Shows a page of the user's in a run: in a tab on its bench, or, a
    /// pull request of its stack, in its pull request view.
    fn open_page(&mut self, ws: u64, run: u32, url: String, cx: &mut Context<Self>) {
        if self.show_pull_request(ws, run, &url, cx) {
            return;
        }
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

    /// Asks for the pull request of the run shown, or of each run in the
    /// Runs view, if it wasn't asked for in the last minute.
    fn refresh_pull_request(&mut self, cx: &mut Context<Self>) {
        if self.overview {
            return;
        }
        let Some(ws) = self.workspaces.get(self.active) else {
            return;
        };
        let Some(run) = ws.run() else {
            return;
        };
        let id = ws.id;
        // The Runs view shows every other run's.
        let paths: Vec<_> = match run.view {
            View::Runs => (ws.runs.iter().skip(ws.pinned()))
                .map(|r| r.path.clone())
                .collect(),
            _ => vec![run.path.clone()],
        };
        for path in paths {
            self.look_up_pull_request(id, path, false, cx);
        }
    }

    /// Asks for the pull request of the folder at `path`, in workspace
    /// `ws`: once a minute, and at once on another branch, as after a
    /// checkout, since a branch's pull request isn't shown on another; or
    /// at once when `at_once`, unless an ask is already waiting.
    pub(super) fn look_up_pull_request(
        &mut self,
        ws: u64,
        path: String,
        at_once: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(w) = self.workspaces.iter().position(|w| w.id == ws) else {
            return;
        };
        let ws = &mut self.workspaces[w];
        let branch = ws.host.read(cx).branch(&path).map(str::to_string);
        let asked = ws.pull_requests.get(&path);
        if !crate::workspace::ask_pull_request(asked, branch.as_deref(), at_once, Instant::now()) {
            return;
        }
        let same = asked.is_some_and(|a| a.branch == branch);
        // Another branch of its stack has its pull request known already, as
        // it was last: shown until the answer.
        let of_stack = || {
            let mut pulls = self.stack_pulls.get(&path)?.iter();
            pulls.find(|(b, _)| Some(b) == branch.as_ref())?.1.clone()
        };
        let known = match asked.filter(|_| same) {
            Some(asked) => asked.pull_request.clone(),
            None => of_stack(),
        };
        let entry = AskedPullRequest {
            at: Instant::now(),
            branch: branch.clone(),
            pull_request: known,
            waiting: true,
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
                            let state =
                                |pr: Option<&proto::PullRequest>| pr.map(|p| p.state == "MERGED");
                            let was = (ws.pull_requests.get(&path))
                                .and_then(|asked| state(asked.pull_request.as_ref()));
                            let merged = was == Some(false) && state(pr.as_ref()) == Some(true);
                            let entry = AskedPullRequest {
                                at: Instant::now(),
                                branch,
                                pull_request: pr,
                                waiting: false,
                            };
                            ws.pull_requests.insert(path.clone(), entry);
                            root.pull_request_known(ws_id, &path, cx);
                            root.pull_request_told(ws_id, &path, cx);
                            // What it brought to the default branch is there.
                            if merged {
                                root.keep_current(ws_id, true, cx);
                            }
                        }
                        Err(e) => {
                            if let Some(asked) = ws.pull_requests.get_mut(&path) {
                                asked.waiting = false;
                            }
                            eprintln!("ridge: {path}: pull request: {e}");
                        }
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
        let mut place = run_paths(workspace, r, cx);
        let session = match r.agent.view.terminal() {
            Some(agent) if *agent == view => Some(r.agent.session.clone()),
            _ => (r.tabs.iter())
                .filter_map(|t| match t {
                    Tab::Terminal(t) => Some(t),
                    _ => None,
                })
                .find(|t| t.view == view)
                .map(|t| t.session.clone()),
        };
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
    /// tab, another in a tab of its own, or a page. The editor takes the
    /// keys at the line given, if `takes_keys`.
    fn open_reference(
        &mut self,
        ws: u64,
        run: u32,
        opening: terminal_link::Opening,
        takes_keys: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = |line: Option<u32>, column: Option<u32>| {
            line.map(|line| Spot {
                line,
                column: column.unwrap_or(1),
                takes_keys,
            })
        };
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

    /// Opens a file of a run in Files, at a line and column
    /// if given, and shows them.
    fn show_file(
        &mut self,
        ws: u64,
        run: u32,
        file: String,
        at: Option<Spot>,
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
        run.view = View::Files;
        run.changes.update(cx, |v, cx| v.open_file(file, at, cx));
        self.focus_active(window, cx);
        self.save(cx);
        cx.notify();
    }

    /// Whether a path of a run's worktree is a folder its tree knows of.
    fn is_folder(&self, ws: u64, run: u32, path: &str, cx: &App) -> bool {
        (self.workspaces.iter())
            .find(|w| w.id == ws)
            .and_then(|w| w.runs.iter().find(|r| r.id == run))
            .is_some_and(|r| r.changes.read(cx).is_folder(path))
    }

    /// Shows a folder of a run in Files' tree, opened and scrolled to.
    fn show_folder(
        &mut self,
        ws: u64,
        run: u32,
        folder: &str,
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
        run.view = View::Files;
        run.changes.update(cx, |v, cx| v.reveal_folder(folder, cx));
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
    /// line and column if given.
    fn open_file(
        &mut self,
        ws: u64,
        run: u32,
        file: String,
        at: Option<Spot>,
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
        if run.view != View::Bench || run.place.container.is_some() {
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
        let pages: Vec<(usize, gpui::EntityId, Option<Duration>, bool)> = (self.workspaces.iter())
            .enumerate()
            .flat_map(|(w, ws)| {
                ws.pages().map(move |page| {
                    let v = page.read(app);
                    (w, page.entity_id(), v.hidden_for(), v.typed())
                })
            })
            .collect();
        if pages.iter().all(|p| p.2.is_none()) {
            return;
        }
        let summary: Vec<_> = pages.iter().map(|p| (p.2, p.3)).collect();
        let drop = crate::memory::pages_to_drop(&summary, crate::memory::low());
        for &i in &drop {
            let (w, page, ..) = pages[i];
            self.workspaces[w].drop_page(page, cx);
        }
        if !drop.is_empty() {
            cx.notify();
        }
    }

    fn workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active)
    }

    /// Focus the active tab's terminal, or the agent when there is none.
    /// A tab whose view isn't made, as one not shown since the app started,
    /// has the keys once `body` makes it, in the next frame.
    fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_focus(cx) {
            Some(focus) => window.focus(&focus, cx),
            None => self.focus_made = true,
        }
    }

    /// What `focus_active` focuses: none for a tab whose view isn't made.
    fn active_focus(&self, cx: &App) -> Option<FocusHandle> {
        let run = (self.workspace().filter(|_| !self.overview)).and_then(|ws| ws.run());
        let Some(run) = run else {
            return Some(self.focus.clone());
        };
        Some(match (run.view, run.active()) {
            (View::Files | View::Changes, _) => run.changes.read(cx).focus.clone(),
            (View::Runs, _) => return self.first_prompt_focus(cx),
            (View::PullRequest, _) => return self.pull_request_focus(cx),
            (View::Bench, Some(Tab::Terminal(tab))) => tab.view.read(cx).focus.clone(),
            (
                View::Bench,
                Some(
                    Tab::File {
                        view: Some(view), ..
                    }
                    | Tab::Scratch {
                        view: Some(view), ..
                    },
                ),
            ) => view.read(cx).focus(cx),
            (
                View::Bench,
                Some(Tab::Page {
                    view: Some(view), ..
                }),
            ) => view.read(cx).focus_handle(cx),
            (
                View::Bench,
                Some(
                    Tab::File { view: None, .. }
                    | Tab::Scratch { view: None, .. }
                    | Tab::Page { view: None, .. },
                ),
            ) => return None,
            // The agent's terminal can't have the keys while it isn't drawn.
            (View::Bench, None) if self.agent_open && run.pane == crate::commands::Pane::Agent => {
                run.agent.view.focus(cx)
            }
            (View::Bench, None) => self.focus.clone(),
        })
    }

    fn select_run(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspaces.get_mut(self.active)
            && index < ws.runs.len()
        {
            ws.active_run = index;
            self.focus_active(window, cx);
            self.save(cx);
            cx.notify();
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
        if ev.state != AgentState::Working {
            self.agent_turn_ended(w, r, cx);
        }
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
                    attention::notify(format!("{} needs you", ws.name), ws.run_name(run));
                }
            }
            AgentState::Done if self.sounds => attention::play(Sound::Done),
            _ => {}
        }
    }

    /// Across the window while any run is still in another build's
    /// `ridged`, as after an update: how many, with Restart all.
    fn elsewhere_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let waiting: Vec<_> = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .filter(|run| !run.elsewhere(cx).is_empty())
            .collect();
        if waiting.is_empty() {
            return None;
        }
        // Read only if the version they're in is from before input could
        // be passed on to it.
        let read_only = waiting.iter().any(|run| run.read_only_elsewhere(cx));
        let text = elsewhere_text(waiting.len(), read_only);
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(12.))
                .py(px(4.))
                .bg(t.chrome)
                .border_b_1()
                .border_color(t.border)
                .text_size(px(12.))
                .text_color(t.input)
                .child(div().flex_1().child(text))
                .child(
                    div()
                        .id("restart-all")
                        .cursor_pointer()
                        .text_color(t.bright)
                        .hover(|s| s.text_color(t.input))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.restart_all_here(cx);
                            this.focus_active(window, cx);
                            cx.notify();
                        }))
                        .child("Restart all"),
                ),
        )
    }

    /// Restarts here every session still in another build's `ridged`.
    fn restart_all_here(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<(Entity<Host>, Vec<String>)> = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .map(|run| (run.place.host.clone(), run.elsewhere(cx)))
            .filter(|(_, sessions)| !sessions.is_empty())
            .collect();
        for (host, sessions) in waiting {
            host.update(cx, |h, _| {
                for session in &sessions {
                    h.restart_here(session);
                }
            });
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
        if let Some(command) = run.kind.command(&run.conversation, None) {
            host.update(cx, |h, _| h.set_command(&ev.session, command));
        }
        self.save(cx);
    }

    /// The run follows its agent into another worktree of its repository,
    /// on one of the run's own branches. A run in a container stays: its
    /// agent's folders are the container's, not the workspace host's, where
    /// the run's files are.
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
        // The lookout is its checkout's, wherever its agent works.
        if ws.is_lookout(run) {
            return;
        }
        let from = (ws.runs.iter().find(|r| r.id == run)).map(|r| Source::Run(ws.run_name(r)));
        // Only into the workspace's own places: not a scratch worktree
        // elsewhere, which may be gone in a minute. And only onto the run's
        // own branches, its branch and its stack's: a worktree on any other
        // branch is another line of work, so the run stays where it is.
        if !ws.follows_into(run, ev, cx) {
            return;
        }
        if !ws.move_run(run, ev.worktree.clone(), cx) {
            let from = from.unwrap_or(Source::Ridgerunner);
            self.tell(
                from,
                format!(
                    "The agent moved to {}; the run stays, with unsaved edits here.",
                    ev.worktree
                ),
            );
        }
        self.save(cx);
        cx.notify();
    }

    /// A folder watched on `host` is gone: each run that had moved to it,
    /// as its agent went there, goes back to the worktree it began in.
    fn folder_removed(&mut self, host: Entity<Host>, ev: &FolderRemoved, cx: &mut Context<Self>) {
        let mut stayed = Vec::new();
        for ws in self.workspaces.iter_mut().filter(|ws| ws.host == host) {
            for id in ws.folder_removed(&ev.path, cx) {
                if let Some(run) = ws.runs.iter().find(|r| r.id == id) {
                    stayed.push(ws.run_name(run));
                }
            }
        }
        for name in stayed {
            self.tell(
                Source::Run(name),
                format!(
                    "{} was removed; the run stays there, with unsaved edits.",
                    ev.path
                ),
            );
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
            let agent = run.agent.view.focus(cx);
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

    /// Shows one of the active run's views, over the agent if it fills the
    /// run: its icon in the run's bar, or its keys.
    fn select_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_wide = false;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            // The lookout has fewer: its keys do nothing there.
            if !(ws.run()).is_some_and(|run| ws.views(run, cx).contains(&view)) {
                return;
            }
            ws.select_view(view);
            if view == View::PullRequest {
                self.pull_request_shown(cx);
            }
            self.focus_active(window, cx);
            self.save_soon(cx);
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
        self.new_menu.close();
        self.agent_wide = false;
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.add_page(cx);
            self.edit_new_page = true;
            self.save(cx);
            cx.notify();
        }
    }

    /// A scratchpad at the end of the run, its editor taking the keys.
    fn new_scratch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_menu.close();
        self.agent_wide = false;
        let engine = self.engine.clone();
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.add_scratch(&engine, window, cx);
            self.focus_active(window, cx);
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

    /// The "+" menu: a shell or a page. Hung below the "+", so it doesn't
    /// cover it, and a click there again closes it.
    fn new_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.new_menu.is_open() {
            return None;
        }
        let keys = cx.global::<Keys>().clone();
        let item = |id: &'static str, label: &'static str, key: String| {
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
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                this.new_menu.press_outside(ev);
                cx.notify();
            }))
            .child(
                item("new-menu-shell", "Shell", keys.label(Id::NewShell)).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.new_menu.close();
                        this.new_shell(window, cx);
                    },
                )),
            )
            .child(
                item("new-menu-page", "Page", keys.label(Id::NewPage))
                    .on_click(cx.listener(|this, _, _, cx| this.new_page(cx))),
            )
            .child(
                item(
                    "new-menu-scratch",
                    "Untitled",
                    keys.label(Id::NewScratchpad),
                )
                .on_click(cx.listener(|this, _, window, cx| this.new_scratch(window, cx))),
            );
        let card = anchored()
            .offset(gpui::point(px(0.), px(3.)))
            .snap_to_window_with_margin(px(8.))
            .child(menu);
        Some(
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .child(deferred(card))
                .into_any_element(),
        )
    }

    /// Save As for the active run's file tab at `index`, its view made if
    /// it hasn't been shown since a restore.
    fn save_tab_as(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        let engine = self.engine.clone();
        let Some(ws) = self.workspaces.get_mut(self.active) else {
            return;
        };
        let ws_id = ws.id;
        let Some(run) = ws.run().map(|r| r.id) else {
            return;
        };
        if let Some(view) = ws.file_view(index, &engine, window, cx) {
            self.open_save_as(ws_id, run, view, cx);
        }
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
        self.stop_renaming_tab();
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

    /// Moves the workspace at `from` to `to`, dragged there.
    fn reorder_workspace(
        &mut self,
        from: usize,
        to: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = self.workspaces.len();
        if from == to || from >= n || to >= n {
            return;
        }
        tab_bar::move_item(&mut self.workspaces, from, to);
        self.active = crate::workspace::moved(self.active, from, to);
        if let Some(dialog) = self.new_run.as_mut() {
            dialog.ws = crate::workspace::moved(dialog.ws, from, to);
        }
        self.save(cx);
        cx.notify();
    }

    /// Moves the active workspace's run at `from` to `to`, dragged there.
    fn reorder_run(&mut self, from: usize, to: usize, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspaces.get_mut(self.active) {
            ws.reorder_run(from, to);
            self.save(cx);
            cx.notify();
        }
    }

    /// Moves the active run's tab shown one place along its row, toward
    /// its end if `later`: not past either end.
    fn nudge_tab(&mut self, later: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.workspace().and_then(|ws| ws.run()) else {
            return;
        };
        if self.overview || run.view != View::Bench {
            return;
        }
        let from = run.active_tab;
        let to = match later {
            true if from + 1 < run.tabs.len() => from + 1,
            false if from > 0 => from - 1,
            _ => return,
        };
        self.bar_nudge(Bar::Tabs, from, to, window, cx);
    }

    /// Moves the active run's tab at `from` to `to`, dragged there.
    fn move_tab(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Each names a tab by its place, which moving changes.
        self.stop_renaming_tab();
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

    /// Drops the rename of a tab, named by its place, when its place
    /// changes.
    fn stop_renaming_tab(&mut self) {
        if matches!(self.renaming, Some((Renaming::Tab(_), _))) {
            self.renaming = None;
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
        self.renaming = Some((Renaming::Tab(index), name));
        cx.notify();
    }

    /// Starts renaming the active workspace's run `id`, from its name.
    fn start_rename_run(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some((ws, name)) = self
            .workspace()
            .filter(|ws| !ws.is_lookout(id))
            .and_then(|ws| (ws.runs.iter().find(|r| r.id == id)).map(|r| (ws.id, ws.run_name(r))))
        else {
            return;
        };
        let name = field::state(&name, "", window, cx);
        field::focus(&name, window, cx);
        self.renaming = Some((Renaming::Run { ws, id }, name));
        cx.notify();
    }

    /// Ends a rename: keeps the name typed, or drops it. A tab's name left
    /// as its title isn't given, so a page's title can still change; an
    /// empty one goes back to the title. A run's empty name goes back to the
    /// one it started with.
    fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((renaming, name)) = self.renaming.take() else {
            return;
        };
        let text = field::value(&name, cx);
        if keep {
            match renaming {
                Renaming::Tab(index) => {
                    let tab = (self.workspaces.get_mut(self.active))
                        .and_then(|ws| ws.runs.get_mut(ws.active_run))
                        .and_then(|run| run.tabs.get_mut(index));
                    if let Some(tab) = tab
                        && (tab.name().is_some() || text.trim() != tab.title(cx))
                    {
                        tab.rename(&text);
                    }
                }
                Renaming::Run { ws, id } => {
                    let run = (self.workspace_by_id(ws))
                        .and_then(|ws| ws.runs.iter_mut().find(|r| r.id == id));
                    if let Some(run) = run {
                        run.name.rename(&text);
                    }
                }
            }
            self.save(cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Keys while a tab or run is renamed, those its field leaves: Enter keeps the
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
    /// the agent focused, closes the sidebar. With Commands shown, shows the
    /// agent.
    fn toggle_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.workspace().and_then(|ws| ws.run()) else {
            return;
        };
        if self.agent_open && run.pane == Pane::Commands {
            return self.show_pane(Pane::Agent, window, cx);
        }
        let agent = run.agent.view.focus(cx);
        if self.agent_open && !agent.contains_focused(window, cx) {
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
        let agent = (self.workspace().and_then(|ws| ws.run())).map(|run| run.agent.view.focus(cx));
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
            let agent = run.agent.view.focus(cx);
            window.focus(&agent, cx);
        }
        cx.notify();
    }

    /// Brings up the container of a run in `path`, the checkout or a
    /// worktree of workspace `ws`, and opens the run in it: under `id` for a
    /// saved run, else as a new one, started as `start` says. `done` hears
    /// how it went.
    // Each is a separate part of the run; a struct of them would serve only
    // this call and `open_in_container`.
    #[allow(clippy::too_many_arguments)]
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

    /// Opens the run in `path` in its container, now that it's up, as
    /// [`Self::container_run`] says.
    // Its arguments, with the container: see `container_run`.
    #[allow(clippy::too_many_arguments)]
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
        if self.workspace().is_none() {
            return;
        }
        self.new_run = Some(NewRun {
            ws: self.active,
            setup: new_run::Setup::NewBranch,
            branches: None,
            base: 0,
            fetch: new_run::Fetch::NotYet,
            // What a branch name can hold, near enough: git refuses the rest.
            name: Field::new("", "feat/…").allowing(|name| {
                name.chars()
                    .all(|c| c.is_alphanumeric() || "-_./".contains(c))
            }),
            bases_scroll: ScrollHandle::new(),
            error: None,
            error_scroll: ScrollHandle::new(),
            busy: false,
            credentials: None,
            pick: 0,
            agent: self.default_agent.unwrap_or_default(),
            made: None,
        });
        self.list_new_run_branches(cx);
        cx.notify();
    }

    /// Lists the branches and worktrees the new-run dialog picks from, again
    /// after a fetch.
    fn list_new_run_branches(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = (self.new_run.as_ref()).and_then(|d| self.workspaces.get(d.ws)) else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let lookout = ws.has_lookout();
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.list_branches(path, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    if let Some(dialog) = root.new_run.as_mut() {
                        let first = dialog.branches.is_none();
                        if let (Ok(branches), true) = (&result, first) {
                            dialog.base = branches
                                .current
                                .as_ref()
                                .and_then(|c| branches.list.iter().position(|b| b == c))
                                .unwrap_or(0);
                        }
                        // Not a repository: only the checkout as it is. One
                        // with a lookout is: why it wasn't listed is said.
                        if let Err(e) = &result {
                            match lookout {
                                true => dialog.error = Some(e.clone()),
                                false => dialog.setup = new_run::Setup::Checkout,
                            }
                        }
                        dialog.branches = Some(result);
                    }
                    root.clamp_new_run_pick();
                    cx.notify();
                });
            })
        });
    }

    /// What the new-run dialog's setup picks from.
    fn new_run_choices(&self) -> Vec<new_run::Choice> {
        let Some(dialog) = &self.new_run else {
            return Vec::new();
        };
        let (Some(ws), Some(Ok(branches))) = (self.workspaces.get(dialog.ws), &dialog.branches)
        else {
            return Vec::new();
        };
        let open: Vec<&str> = (ws.runs.iter().map(|r| r.path.as_str()))
            .chain(ws.pending.iter().map(|p| p.path.as_str()))
            .collect();
        new_run::choices(dialog.setup, branches, &open)
    }

    /// Keeps the new-run dialog's pick in its list, which a fetch or another
    /// setup changes.
    fn clamp_new_run_pick(&mut self) {
        let count = self.new_run_choices().len();
        if let Some(dialog) = self.new_run.as_mut() {
            dialog.base = dialog.base.min(count.saturating_sub(1));
        }
    }

    /// Moves the new-run dialog to another setup, fetching the remotes the
    /// first time it lists the branches that exist.
    fn new_run_setup(&mut self, setup: new_run::Setup, cx: &mut Context<Self>) {
        let Some(dialog) = self.new_run.as_mut().filter(|d| !d.busy) else {
            return;
        };
        if !matches!(dialog.branches, Some(Ok(_))) && setup != new_run::Setup::Checkout {
            return;
        }
        if dialog.setup != setup {
            dialog.setup = setup;
            dialog.base = 0;
            dialog.made = None;
            dialog.error = None;
        }
        if setup == new_run::Setup::Branch && dialog.fetch == new_run::Fetch::NotYet {
            dialog.fetch = new_run::Fetch::Running;
            if let Some(ws) = self.workspaces.get(dialog.ws) {
                let (host, path) = (ws.host.clone(), ws.path.clone());
                let this = cx.entity().downgrade();
                host.update(cx, |host, _| {
                    host.fetch(path, move |result, cx| {
                        let _ = this.update(cx, |root, cx| {
                            if let Some(dialog) = root.new_run.as_mut() {
                                dialog.fetch = match result {
                                    Ok(()) => new_run::Fetch::Done,
                                    Err(e) => new_run::Fetch::Failed(e),
                                };
                            }
                            root.list_new_run_branches(cx);
                            cx.notify();
                        });
                    })
                });
            }
        }
        self.clamp_new_run_pick();
        cx.notify();
    }

    fn close_new_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_run = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Starts the run the dialog describes: in the checkout, a worktree
    /// that exists, or a new worktree; in its container, in a devcontainer
    /// workspace, after the second page for a worktree.
    fn start_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use new_run::Setup;
        let defaults = self.container_defaults;
        let colors = Theme::get(cx).terminal;
        let chosen = (self.new_run.as_ref())
            .and_then(|d| self.new_run_choices().into_iter().nth(d.base))
            .map(|c| c.value);
        let Some(dialog) = self.new_run.as_mut().filter(|d| !d.busy) else {
            return;
        };
        let Some(ws) = self.workspaces.get_mut(dialog.ws) else {
            return;
        };
        let ws_id = ws.id;
        let mut start = Start {
            agent: dialog.agent,
            ..Start::default()
        };
        if dialog.setup == Setup::Checkout {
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
        let Some(chosen) = chosen else {
            dialog.error = Some(match dialog.setup {
                Setup::Worktree => "No worktree is free: each is open in a run.".into(),
                _ => "Pick a branch.".into(),
            });
            cx.notify();
            return;
        };
        let (name, base) = match dialog.setup {
            Setup::NewBranch => {
                let name = dialog.name.text.trim().to_string();
                if name.is_empty() {
                    dialog.error = Some("The new branch needs a name.".into());
                    cx.notify();
                    return;
                }
                // It names the run; a branch that exists may be a remote's,
                // so that run is named after the local one, once known.
                start.branch = Some(name.clone());
                (name, Some(chosen))
            }
            Setup::Branch => (chosen, None),
            _ => {
                // It's there already, as if made.
                dialog.made = Some(chosen.clone());
                (chosen, None)
            }
        };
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
        if let Some(folder) = dialog.made.clone() {
            let place = ws.plain(&folder);
            ws.add_run(folder, place, start, colors, cx);
            self.save(cx);
            self.close_new_run(window, cx);
            return;
        }
        let (host, path, latest) = (ws.host.clone(), ws.path.clone(), ws.has_lookout());
        if base.is_some() {
            self.keep_current(ws_id, true, cx);
        }
        let this = cx.entity().downgrade();
        host.update(cx, |host, cx| {
            host.add_worktree(
                path,
                name,
                base,
                latest,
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
        let count = self.new_run_choices().len();
        let Some(dialog) = self.new_run.as_mut() else {
            return false;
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
            "tab" => {
                let lookout = (self.workspaces.get(dialog.ws)).is_some_and(|ws| ws.has_lookout());
                let next = dialog.setup.next(lookout);
                self.new_run_setup(next, cx);
                return true;
            }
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
        if dialog.setup == new_run::Setup::NewBranch && dialog.credentials.is_none() {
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
            || self.naming_branch.is_some()
            || self.is_clearing();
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
            // A field of Settings' takes what's typed, all but leaving it.
            if self.handoff_field_key(ev, window, cx) || self.waxwing_field_key(ev, window, cx) {
                return;
            }
            self.settings_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        let found = cx
            .global::<Keys>()
            .find(KeyPlace::Everywhere, &ev.keystroke);
        if found == Some(Id::Settings) {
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
        if ev.keystroke.key == "escape" && self.close_notice_list(cx) {
            cx.stop_propagation();
            return;
        }
        if ev.keystroke.key == "escape" && (self.chip_panel.is_open() || self.run_menu.is_open()) {
            self.close_chip_panel(cx);
            cx.stop_propagation();
            return;
        }
        if ev.keystroke.key == "escape"
            && (self.new_menu.close() || self.close_first_prompt_agents())
        {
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
        if self.strip_menu.is_some() && ev.keystroke.key == "escape" {
            self.strip_menu = None;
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
        if self.unlocking.is_some() {
            self.unlock_key(&ev.keystroke.key, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.is_clearing() {
            if self.clearing_key(&ev.keystroke.key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.save_as.is_some() {
            if self.save_as_key(&ev.keystroke.key, window, cx) {
                cx.stop_propagation();
            }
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
        let Some(id) = found else { return };
        match id {
            Id::AddWorkspace => {
                self.open_add_workspace(window, cx);
                cx.stop_propagation();
                return;
            }
            Id::NextNeedingYou => {
                self.next_needing(window, cx);
                cx.stop_propagation();
                return;
            }
            // Move the tab shown along its row.
            Id::MoveTabLeft | Id::MoveTabRight => {
                self.nudge_tab(id == Id::MoveTabRight, window, cx);
                cx.stop_propagation();
                return;
            }
            _ => {}
        }
        let Some(ws) = self.workspace() else { return };
        let (tabs, current, bench) = ws
            .run()
            .map(|run| (run.tabs.len(), run.active_tab, run.view == View::Bench))
            .unwrap_or((0, 0, false));
        let has_run = ws.run().is_some();
        match id {
            Id::NewShell => self.new_shell(window, cx),
            Id::NewPage => self.new_page(cx),
            Id::NewScratchpad => self.new_scratch(window, cx),
            Id::CloseTab if tabs > 0 && bench => self.close_tab(current, window, cx),
            Id::ToggleAgent => self.toggle_agent(window, cx),
            Id::ToggleCommands => self.toggle_commands(window, cx),
            Id::NewRun => self.open_new_run(window, cx),
            // From another view, back to the bench as it was left.
            Id::NextTab | Id::PreviousTab if has_run && (!bench || tabs == 0) => {
                self.select_view(View::Bench, window, cx)
            }
            Id::NextTab if has_run => self.select_tab((current + 1) % tabs, window, cx),
            Id::PreviousTab if has_run => self.select_tab((current + tabs - 1) % tabs, window, cx),
            Id::ShowRuns if has_run && !self.overview => self.select_view(View::Runs, window, cx),
            Id::ShowBench if has_run && !self.overview => self.select_view(View::Bench, window, cx),
            Id::ShowFiles if has_run && !self.overview => self.select_view(View::Files, window, cx),
            Id::ShowPullRequest if has_run && !self.overview => {
                self.select_view(View::PullRequest, window, cx)
            }
            Id::ShowChanges if has_run && !self.overview => {
                self.select_view(View::Changes, window, cx)
            }
            // The workspace's runs, as a click in the run strip.
            Id::NextRun | Id::PreviousRun if !self.overview => {
                if let Some(run) = ws.neighbor_run(id == Id::NextRun) {
                    self.select_run(run, window, cx)
                }
            }
            Id::NextWorkspace => {
                let next = (self.active + 1) % self.workspaces.len();
                self.select_workspace(next, window, cx)
            }
            Id::PreviousWorkspace => {
                let n = self.workspaces.len();
                self.select_workspace((self.active + n - 1) % n, window, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The overview, then the workspace tabs, as a window's native tabs:
    /// equal widths across the title bar, down to `WS_TAB_MIN`, past which
    /// they scroll sideways, the one shown kept in view. The overview's tab
    /// and the "+" stay put, and a workspace moves by dragging. A count is
    /// the runs that need you; a green dot, a run that finished since you
    /// last looked; a blue one, a run working. A workspace's × sits at its
    /// tab's right edge, away from its name, so it isn't clicked by mistake.
    fn title_bar(&self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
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
            // Shown as the mouse goes down, as the workspaces' tabs are.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.show_overview(window, cx)),
            )
            .child("Overview")
            .children(badges(t, all));
        overview = if self.overview {
            overview.bg(t.bg)
        } else {
            overview.hover(|s| s.bg(t.hover))
        };
        bar = bar.child(overview);
        let tabs = self.bar(Bar::Workspaces);
        // Back from the overview, the workspace shown is brought into view.
        tabs.keep_in_view(
            (
                f32::from(window.viewport_size().width).to_bits(),
                self.overview,
            ),
            self.active,
        );
        let lifted = tabs.lifted();
        let count = self.workspaces.len();
        let mut row = div().id("workspaces").flex_1().min_w_0().h_full().flex();
        for (i, ws) in self.workspaces.iter().enumerate() {
            let selected = i == self.active && !self.overview;
            let attention = ws.attention(cx);
            let host = ws.host.read(cx);
            let label = Clipped::new(match host.target.hops.is_empty() {
                true => ws.name.clone(),
                false => format!("{} · {}", ws.name, host.target.short()),
            });
            let mut tab = div()
                .id(SharedString::from(format!("ws-{i}")))
                .flex_1()
                .min_w(px(WS_TAB_MIN))
                .flex()
                .items_center()
                .pl(px(WS_CLOSE + 6.))
                .pr(px(6.))
                .text_size(px(13.))
                .text_color(if selected { t.bright } else { t.muted })
                .border_r_1()
                .border_color(t.border)
                .cursor_pointer();
            if selected {
                tab = tab.bg(t.bg);
            } else {
                tab = tab.hover(|s| s.bg(t.hover));
            }
            // Dragged, it's drawn over the tabs it passes.
            tab = tab.when(lifted == Some(i), |d| lift(d, selected, t));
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
                .child(label.text())
                .children(badges(t, attention));
            let ws_id = ws.id;
            let tab = tab.tooltip(label.tooltip()).child(name).child(
                div()
                    .w(px(WS_CLOSE))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(
                        tab_bar::own_press(close_x(t, SharedString::from(format!("ws-close-{i}"))))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.ask_close(ws_id, None, window, cx);
                            })),
                    ),
            );
            row = row.child(self.bar_tab(Bar::Workspaces, i, count, tab, cx));
        }
        bar = bar.child(
            self.bar_row(Bar::Workspaces, row, t, window, cx)
                .when(count > 0, |d| d.flex_1()),
        );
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

    /// The run strip: the lookout, then each run's state and name. Hidden
    /// with one run, unless that's the lookout.
    /// Runs that don't fit scroll sideways, the one shown kept in view, and
    /// a run moves by dragging; the "+" stays put after them.
    fn run_strip(
        &self,
        ws: &Workspace,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !ws.strip_shown() {
            return None;
        }
        // The lookout stays put before the row, which scrolls: its places
        // are those of the runs after it.
        let pinned = ws.pinned();
        let bar = self.bar(Bar::Runs);
        if ws.active_run >= pinned {
            bar.keep_in_view(
                (ws.id, f32::from(window.viewport_size().width).to_bits()),
                ws.active_run - pinned,
            );
        }
        let lifted = bar.lifted();
        let count = ws.runs.len() - pinned;
        let mut row = div()
            .id("runs")
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.));
        for (i, run) in ws.runs.iter().skip(pinned).enumerate() {
            let selected = i + pinned == ws.active_run;
            let state = run.state(cx).0;
            let label = match self.renaming.as_ref() {
                // Within its place's width, a long name scrolling in it.
                Some((Renaming::Run { ws: w, id }, name)) if (*w, *id) == (ws.id, run.id) => {
                    field::view(name, 20., t)
                        .min_w(px(90.))
                        .max_w(px(220.))
                        // A click in it moves its cursor, rather than selecting,
                        // dragging or renaming the run.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.finish_rename(true, window, cx)),
                        )
                }
                _ => div().child(ws.run_name(run)),
            };
            let item = div()
                .id(SharedString::from(format!("run-{i}")))
                .flex_none()
                .cursor_pointer()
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
                // Dragged, it's drawn over the runs it passes.
                .when(lifted == Some(i), |d| {
                    let fill = t.raised;
                    d.bg(fill).hover(move |s| s.bg(fill)).shadow_sm()
                })
                // Shown as the mouse went down; a double click renames it.
                .on_click({
                    let run_id = run.id;
                    cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if ev.click_count() > 1 {
                            this.start_rename_run(run_id, window, cx)
                        }
                    })
                })
                // Its menu, without showing it: the run shown stays shown.
                .on_mouse_down(MouseButton::Right, {
                    let run_id = run.id;
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.strip_menu = Some((run_id, ev.position));
                        cx.notify();
                    })
                })
                .child(state_dot(t, state))
                .child(label)
                .children(self.close_mark(ws, run, "strip", t))
                .child(
                    tab_bar::own_press(close_x(t, SharedString::from(format!("run-close-{i}"))))
                        .on_click({
                            let (ws_id, run_id) = (ws.id, run.id);
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.ask_close(ws_id, Some(run_id), window, cx);
                            })
                        }),
                );
            row = row.child(self.bar_tab(Bar::Runs, i, count, item, cx));
        }
        Some(
            div()
                .h(px(30.))
                .flex_none()
                .flex()
                .bg(t.chrome)
                .border_b_1()
                .border_color(t.border)
                .children(self.lookout_item(ws, t, cx))
                .child(self.bar_row(Bar::Runs, row, t, window, cx))
                .child(add_run_button(
                    t,
                    match pinned > 0 && ws.active_run == 0 {
                        true => "+ New run",
                        false => "+",
                    },
                    cx,
                )),
        )
    }

    /// The bench's tabs, and the "+" after them.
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
        let bar = self.bar(Bar::Tabs);
        bar.keep_in_view(
            (
                ws.id,
                run.id,
                f32::from(window.viewport_size().width).to_bits(),
                self.agent_open,
                Sizes::get(cx).agent.map(f32::to_bits),
            ),
            run.active_tab,
        );
        let lifted = bar.lifted();
        let tabs = run.tabs.len();
        let mut row = div().id("tabs").min_w_0().h_full().flex();
        for (i, tab) in run.tabs.iter().enumerate() {
            let selected = i == run.active_tab;
            let exited = match tab {
                Tab::Terminal(tab) => (run.place.host.read(cx))
                    .session(&tab.session)
                    .and_then(|s| s.exited),
                Tab::File { .. } | Tab::Scratch { .. } | Tab::Page { .. } => None,
            };
            let title = match exited {
                Some(_) => format!("{} (ended)", tab.title(cx)),
                None if ws.tab_dirty(run, tab, cx) => format!("{} •", tab.title(cx)),
                None => tab.title(cx),
            };
            let title = Clipped::new(title);
            let label = match self
                .renaming
                .as_ref()
                .filter(|(r, _)| *r == Renaming::Tab(i))
            {
                // Within the tab's width, a long name scrolling in it.
                Some((_, name)) => field::view(name, 22., t)
                    .min_w(px(90.))
                    // A click in it moves its cursor, rather than selecting,
                    // dragging or renaming the tab.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(
                        cx.listener(|this, _, window, cx| this.finish_rename(true, window, cx)),
                    ),
                None => title
                    .text()
                    .when(matches!(tab, Tab::Scratch { .. }), |d| d.italic()),
            };
            // A page the agent may use, the mark pulsing while it acts.
            let handed = tab
                .agent_may_use(cx)
                .then(|| matches!(tab, Tab::Page { view: Some(v), .. } if v.read(cx).acting()));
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
            // A page's speaker, while it plays sound or is muted, other than
            // as the agent's page starts: a click on it mutes or unmutes it,
            // and is its own, as the ×'s is.
            let speaker = tab.speaker(cx).map(|(muted, audible)| {
                let (path, tip, color) = match (muted, audible) {
                    (false, _) => (
                        "icons/volume-2.svg",
                        "Mute page",
                        if selected { t.text } else { t.muted },
                    ),
                    (true, true) => ("icons/volume-x.svg", "Unmute page", t.bright),
                    // Muted and quiet: kept, faint, so it can be unmuted.
                    (true, false) => ("icons/volume-x.svg", "Unmute page", t.faint),
                };
                let button = div()
                    .id(SharedString::from(format!("tab-sound-{i}")))
                    .flex_none()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .text_color(color)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.bright).bg(t.hover))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_mute(i, cx);
                    }))
                    .child(svg().path(path).size(px(14.)).text_color(color));
                tab_bar::own_press(button)
            });
            let group = SharedString::from(format!("tab-{i}"));
            let item = tab_button(group.clone(), t, selected)
                .group(group.clone())
                // Dragged, it's drawn over the tabs it passes.
                .when(lifted == Some(i), |d| lift(d, selected, t))
                .gap(px(6.))
                .pr(px(6.))
                // Shown as the mouse went down; a double click renames it.
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.click_count() > 1 {
                        this.start_rename(i, window, cx)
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
                        this.tab_menu = Some(tab_menu::TabMenu::new(i, ev.position));
                    }),
                )
                // A long title, a page's most of all, is cut short, and
                // shown whole on hover.
                .flex_none()
                .max_w(px(220.))
                .tooltip(title.tooltip())
                .child(label)
                .children(mark)
                .children(speaker)
                .child(
                    // Seen on the tab shown, and on the one under the
                    // mouse.
                    tab_bar::own_press(close_x(t, SharedString::from(format!("tab-close-{i}"))))
                        .when(!selected, |x| {
                            let faint = t.faint;
                            x.text_color(gpui::transparent_black())
                                .group_hover(group, move |s| s.text_color(faint))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(i, window, cx);
                        })),
                );
            row = row.child(self.bar_tab(Bar::Tabs, i, tabs, item, cx));
        }
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .child(self.bar_row(Bar::Tabs, row, t, window, cx))
            .child(
                div()
                    .id("new-tab")
                    .flex_none()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .text_color(if self.new_menu.is_open() {
                        t.bright
                    } else {
                        t.muted
                    })
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.bright))
                    .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                        this.new_menu.toggle((), menu::pressed(ev));
                        cx.notify();
                    }))
                    .child("+")
                    .children(self.new_menu(t, cx)),
            )
    }

    fn agent_bar(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agent = &run.agent;
        if !self.agent_open {
            return self.pane_strip(run, t, cx);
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
                    .pr(px(10.))
                    .bg(t.chrome)
                    .border_b_1()
                    .border_color(t.border)
                    .text_size(px(12.5))
                    .child(self.pane_tabs(ws, run, status, t, cx))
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
            .child(div().flex_1().min_h_0().child(match run.pane {
                Pane::Agent => agent.view.element(),
                Pane::Commands => self.commands_panel(ws, run, t, window, cx),
            }))
            // Last, so it's over the agent's terminal.
            .when(!wide, |d| {
                d.child(split::handle("agent-edge", AgentEdge, true, t, window, cx).left_0())
            })
            .into_any_element()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        self.load_shown_commands(cx);
        // The status bar along the foot, always there, so nothing above it
        // moves as what it says comes and goes.
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.body(&t, window, cx).flex_1().min_h_0())
            .child(self.status_bar(&t, cx));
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
            .children(self.unlock_dialog(&t, cx))
            .children(self.clearing_dialog(&t, cx))
            .children(self.save_as_dialog(&t, cx))
            .children(self.settings_dialog(&t, window, cx))
            .children(self.tab_menu(&t, window, cx))
            .children(self.strip_menu(&t, cx))
            .children(self.switch_agent_dialog(&t, cx))
            .children(self.onboarding_dialog(&t, cx))
    }
}

impl Root {
    fn body(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = *t;
        self.listen(window, cx);
        self.watch_strays(cx);
        if std::mem::take(&mut self.refocus) {
            self.focus_active(window, cx);
        }
        // A dialog's field is made, and has the keys, once there's a window.
        self.show_add_workspace_fields(window, cx);
        self.show_new_run_field(window, cx);
        self.show_save_as_field(window, cx);
        self.show_clearing_field(window, cx);
        self.show_first_prompt(window, cx);
        self.fit_agents(cx);
        // Before what's shown is decided: a branch just checked out is asked
        // about first.
        self.refresh_pull_request(cx);
        // The run on screen starts what `ridged` lost, and opens its file.
        if !self.overview {
            let agents = (self.workspace().and_then(|ws| ws.run()))
                .filter(|run| run.view == View::Bench)
                .and_then(|run| run.active()?.agents().cloned());
            let engine = self.engine_for(agents.as_ref(), cx);
            if let Some(ws) = self.workspaces.get_mut(self.active) {
                ws.show_active(&engine, window, cx);
            }
            if std::mem::take(&mut self.focus_made)
                && let Some(focus) = self.active_focus(cx)
            {
                window.focus(&focus, cx);
            }
            self.edit_new_page_address(window, cx);
        }
        // Pages not on screen stay loaded, told they're hidden, but for those
        // an agent is using; rendered markdown not on screen is dropped.
        let (active, overview) = (self.active, self.overview);
        let awake = self.agent_browser.awake();
        for (i, ws) in self.workspaces.iter_mut().enumerate() {
            ws.hide_pages(!overview && i == active, &awake, cx);
        }
        self.agent_browser.rest_hidden(cx);
        self.sync_base(cx);
        self.shown_changed(cx);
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
        self.tend_bars(window, cx);
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(13.))
            .track_focus(&self.focus)
            .child(self.title_bar(&t, window, cx));
        root = root.children(self.elsewhere_bar(&t, cx));
        if self.overview {
            return root.child(self.overview(&t, cx));
        }
        let Some(ws) = self.workspace() else {
            return root.child(look::empty(&t, 1.3, div()));
        };
        if let Some(strip) = self.run_strip(ws, &t, window, cx) {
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
        let content = match (run.view, run.active()) {
            (View::Files | View::Changes, _) => div().size_full().child(run.changes.clone()),
            (View::Runs, _) => self.runs_view(ws, &t, cx),
            (View::PullRequest, _) => self.pull_request_view(ws, run, &t, cx),
            (View::Bench, Some(Tab::Terminal(tab))) => div()
                .size_full()
                .flex()
                .flex_col()
                .children(
                    run.left_behind(tab)
                        .map(|b| behind_bar(&tab.session, b, &t, cx)),
                )
                .child(div().flex_1().min_h_0().child(tab.view.clone())),
            (View::Bench, Some(Tab::File { view, .. } | Tab::Scratch { view, .. })) => {
                div().size_full().children(view.clone())
            }
            (View::Bench, Some(Tab::Page { view: Some(v), .. })) => {
                match self.page_tabs.get(&v.entity_id()) {
                    Some(tab) => div().size_full().child(tab.clone()),
                    None => div().size_full().child(v.clone()),
                }
            }
            (View::Bench, Some(Tab::Page { view: None, .. })) => div().size_full(),
            (View::Bench, None) => self.empty_bench(&t, cx),
        };
        root.children(self.countdown_bar(ws, run, &t, cx))
            .children(self.strays_bar(ws, run, &t, cx))
            .child(
                div()
                    .id("run-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .on_drag_move(cx.listener(|_, ev: &DragMoveEvent<AgentEdge>, _, cx| {
                        let b = ev.bounds;
                        let width = f32::from(b.right() - ev.event.position.x);
                        let max = f32::from(b.size.width) - TABS_MIN - run_bar::WIDTH;
                        let width = split::clamp(width, AGENT_MIN, max);
                        Sizes::set(cx, |s| s.agent = Some(width));
                        cx.notify();
                    }))
                    .child(self.run_bar(ws, run, &t, cx))
                    .when(!(self.agent_open && self.agent_wide), |body| {
                        body.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(self.view_row(ws, run, &t, window, cx))
                                .child(div().flex_1().min_h_0().child(content)),
                        )
                    })
                    .child(self.agent_bar(ws, run, &t, window, cx)),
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
        // Centered across the pane, as wide as a group gets.
        let mut page = div()
            .id("overview-page")
            .size_full()
            .track_scroll(&self.overview_scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.))
            .p(px(24.))
            .child(
                div()
                    .w_full()
                    .max_w(px(900.))
                    .mb(px(-6.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.bright)
                    .child("Runs"),
            );
        for state in order {
            let mut group: Vec<_> = rows.iter().filter(|row| row.0 == state).collect();
            if group.is_empty() {
                continue;
            }
            overview_order(&mut group);
            let mut list = div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.border)
                .rounded(px(6.));
            for &&(state, since, w, r) in &group {
                let ws = &self.workspaces[w];
                let name = ws.run_name(&ws.runs[r]);
                let host = ws.host.read(cx).status().who.name();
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
                        .child(div().text_color(t.muted).child(name))
                        .children(self.close_mark(ws, &ws.runs[r], "overview", t))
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
                    .w_full()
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
        page = page.children(self.connections(t, cx));
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(page)
            .child(Scrollbar::vertical(&self.overview_scroll).id("overview-scrollbar"))
    }

    /// The overview's Connections, under its runs: a card of its own, set
    /// apart from the runs' groups, with a row for every machine a
    /// workspace or run is on, what's there, and how its link is. The
    /// status bar shows no link on the overview: this says it.
    fn connections(&self, t: &Theme, cx: &App) -> Option<Div> {
        if self.hosts.is_empty() {
            return None;
        }
        let rows = self.hosts.iter().enumerate().map(|(i, host)| {
            let status = host.read(cx).status();
            // What's there: the workspaces on it, and the runs in it, for a
            // container.
            let mut there: Vec<String> = (self.workspaces.iter())
                .filter(|ws| &ws.host == host)
                .map(|ws| ws.name.clone())
                .collect();
            for ws in &self.workspaces {
                for run in (ws.runs.iter()).filter(|r| &r.place.host == host && ws.host != *host) {
                    there.push(format!("{}'s run {}", ws.name, ws.run_name(run)));
                }
            }
            let troubled = status.troubled();
            let detail = SharedString::from(status.detail());
            div()
                .id(SharedString::from(format!("connection-{i}")))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(7.))
                .rounded(px(5.))
                .hover(|s| s.bg(t.hover))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(detail.clone())
                        .max_w(px(420.))
                        .text_size(px(12.5))
                        .build(window, cx)
                })
                .child(dot(if troubled { t.input } else { t.faint }, false))
                .child(
                    div()
                        .flex_none()
                        .text_color(if troubled { t.bright } else { t.text })
                        .child(status.who.name()),
                )
                .child(
                    Clipped::new(there.join(", "))
                        .el(SharedString::from(format!("connection-there-{i}")))
                        .flex_1()
                        .text_color(t.faint),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(if troubled { t.input } else { t.faint })
                        .child(status.state()),
                )
        });
        Some(
            div()
                .w_full()
                .max_w(px(900.))
                .mt(px(10.))
                .flex()
                .flex_col()
                .p(px(6.))
                .bg(t.chrome)
                .border_1()
                .border_color(t.border)
                .rounded(px(9.))
                .child(
                    heading("Connections")
                        .px(px(14.))
                        .pt(px(4.))
                        .pb(px(4.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted),
                )
                .children(rows),
        )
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
        use new_run::{Fetch, Setup};
        let can_worktree = matches!(dialog.branches, Some(Ok(_)));
        let mut card = div()
            .w(px(520.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(18.))
            .bg(t.raised)
            .border_1()
            .border_color(t.border)
            .rounded(px(10.))
            .shadow_lg()
            .child(dialog_title(t, &format!("New run in {}", ws.name)));
        let checkout_note = match ws.devcontainer {
            true => "Shared with the runs already working there, in its container.",
            false => "Shared with the runs already working there.",
        };
        for (setup, id, title, note) in [
            (
                Setup::NewBranch,
                "new-worktree",
                "New branch",
                "A new worktree on a new branch, beside the repository.",
            ),
            (
                Setup::Branch,
                "existing-branch",
                "A branch that exists",
                "A new worktree on it: a local branch, or a remote's, which gets one tracking it.",
            ),
            (
                Setup::Worktree,
                "existing-worktree",
                "A worktree that exists",
                "One of the repository's that no run has open.",
            ),
            (
                Setup::Checkout,
                "checkout",
                "The checkout as it is",
                checkout_note,
            ),
        ] {
            // The lookout's: it isn't worked in.
            if setup == Setup::Checkout && ws.has_lookout() {
                continue;
            }
            let usable = can_worktree || setup == Setup::Checkout;
            card = card.child(
                option(id, dialog.setup == setup, title.into(), note.into())
                    .when(usable, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| this.new_run_setup(setup, cx)))
                    })
                    .when(!usable, |d| d.opacity(0.5)),
            );
        }
        if dialog.setup != Setup::Checkout {
            let label = |text: String| {
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(text)
            };
            let mut list = div()
                .id("bases")
                .max_h(px(150.))
                .track_scroll(&dialog.bases_scroll)
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.border)
                .rounded(px(6.));
            let note = |text: String, color| div().p(px(8.)).text_color(color).child(text);
            let choices = self.new_run_choices();
            match &dialog.branches {
                None => list = list.child(note("Loading branches…".into(), t.muted)),
                Some(Err(e)) => list = list.child(note(e.clone(), t.error)),
                Some(Ok(_)) if choices.is_empty() => {
                    list = list.child(note(
                        match dialog.setup {
                            Setup::Worktree => "No worktree is free: each is open in a run.",
                            _ => "No branch is free: each is in a worktree.",
                        }
                        .into(),
                        t.muted,
                    ))
                }
                Some(Ok(_)) => {
                    for (i, choice) in choices.into_iter().enumerate() {
                        let on = i == dialog.base;
                        list = list.child(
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
                                .child(choice.label),
                        );
                    }
                }
            }
            let heading = match (dialog.setup, &dialog.fetch) {
                (Setup::NewBranch, _) => "From".to_string(),
                (Setup::Branch, Fetch::Running) => "Branch · fetching…".into(),
                (Setup::Branch, Fetch::Failed(e)) => format!("Branch · couldn't fetch: {e}"),
                (Setup::Branch, _) => "Branch".into(),
                _ => "Worktree".into(),
            };
            let list = div()
                .relative()
                .child(list)
                .child(Scrollbar::vertical(&dialog.bases_scroll).id("bases-scrollbar"));
            card = card.child(label(heading)).child(list);
            if dialog.setup == Setup::NewBranch {
                card = card
                    .child(label("New branch".into()))
                    .child(dialog.name.view(30., t));
            }
        }
        card = card.child(self.new_run_agents(t, dialog.agent, cx));
        if dialog.busy && ws.devcontainer && !dialog.setup.worktree() {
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
                    .relative()
                    .child(
                        div()
                            .id("run-error")
                            .max_h(px(160.))
                            .track_scroll(&dialog.error_scroll)
                            .overflow_y_scroll()
                            .text_color(t.error)
                            .text_size(px(12.))
                            .child(error.clone()),
                    )
                    .child(Scrollbar::vertical(&dialog.error_scroll).id("run-error-scrollbar")),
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
                            .child("Enter starts · Esc cancels · ↑↓ picks · Tab switches"),
                    )
                    .child(div().flex_1())
                    .child(button(t, "cancel", "Cancel", false).on_click(
                        cx.listener(|this, _, window, cx| this.close_new_run(window, cx)),
                    ))
                    .child(
                        button(
                            t,
                            "start",
                            match (dialog.busy, ws.devcontainer && dialog.setup.worktree()) {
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
                        match dialog.setup {
                            new_run::Setup::NewBranch => dialog.name.text.trim().to_string(),
                            _ => (self.new_run_choices().into_iter().nth(dialog.base))
                                .map_or("The worktree".into(), |c| c.value),
                        }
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
                    .relative()
                    .child(
                        div()
                            .id("container-error")
                            .max_h(px(160.))
                            .track_scroll(&dialog.error_scroll)
                            .overflow_y_scroll()
                            .text_color(t.error)
                            .text_size(px(12.))
                            .child(error.clone()),
                    )
                    .child(
                        Scrollbar::vertical(&dialog.error_scroll).id("container-error-scrollbar"),
                    ),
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
    /// which of its worktrees and branches go too, with only what's safe to
    /// delete ticked to start, a clean worktree and a merged branch. With
    /// "Don't ask again" set, it closes without asking once it finds it's
    /// all merged, clean and saved, and asks when anything isn't.
    fn ask_close(
        &mut self,
        ws: u64,
        run: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(workspace) = self.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        // The lookout goes only with its workspace.
        if run.is_some_and(|run| workspace.is_lookout(run)) {
            return;
        }
        let host = workspace.host.clone();
        let repo = workspace.path.clone();
        let groups: Vec<close_plan::Group> = {
            let h = host.read(cx);
            (workspace.runs.iter().map(|r| (r.id, &r.path)))
                .chain(workspace.pending.iter().map(|p| (p.id, &p.path)))
                .filter(|(id, _)| run.is_none_or(|r| r == *id))
                .map(|(_, path)| {
                    let checked_out = h.branch(path);
                    let branches = close_plan::run_branches(checked_out, h.stack(path));
                    let worktree = *path != workspace.path;
                    close_plan::Group::new(path.clone(), worktree, checked_out, branches)
                })
                .collect()
        };
        let nothing = groups.is_empty();
        let unsaved = !unsaved_edits(workspace, run, cx).is_empty();
        let plan = close_plan::Plan::new(groups);
        let (trees, branches) = (plan.tree_paths(), plan.branch_names());
        self.closing = Some(Closing {
            ws,
            run,
            plan,
            quietly: self.close_quietly,
            quiet: nothing || self.close_quietly && !unsaved,
            at: None,
            serial,
        });
        if nothing {
            // No run, so nothing to lose.
            return self.finish_close(true, window, cx);
        }
        self.ask_plan(
            &host,
            repo,
            trees,
            branches,
            move |root, heard, cx| {
                if let Some(c) = root.closing.as_mut().filter(|c| c.serial == serial) {
                    c.plan.hear(heard);
                }
                root.close_checked(cx);
            },
            cx,
        );
        if self.closing.as_ref().is_some_and(|c| c.quiet) {
            // Asked after all if it's taking long, as gh can.
            let timer = cx.background_executor().timer(QUIET_CLOSE_WAIT);
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |root, cx| {
                    let closing = root.closing.as_mut();
                    if let Some(c) = closing.filter(|c| c.serial == serial && c.quiet) {
                        c.quiet = false;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.close_checked(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Asks what a close plan waits on: the changes in each of `trees`, and
    /// for `branches` of the repository at `repo`, its listing and whether
    /// each is merged. `heard` gets each answer as it comes.
    fn ask_plan(
        &mut self,
        host: &Entity<Host>,
        repo: String,
        trees: Vec<String>,
        branches: Vec<String>,
        heard: impl Fn(&mut Root, close_plan::Heard, &mut Context<Root>) + 'static,
        cx: &mut Context<Self>,
    ) {
        use close_plan::Heard;
        let heard = std::rc::Rc::new(heard);
        let this = cx.entity().downgrade();
        let tell = move |answer: Heard, cx: &mut App| {
            let heard = heard.clone();
            let _ = this.update(cx, |root, cx| heard(root, answer, cx));
        };
        let tell = std::rc::Rc::new(tell);
        host.update(cx, |h, cx| {
            for path in trees {
                let tell = tell.clone();
                let counted = path.clone();
                h.dirty(
                    path,
                    move |result, cx| tell(Heard::Counted(counted, result), cx),
                    cx,
                );
            }
            if branches.is_empty() {
                return;
            }
            let told = tell.clone();
            h.list_branches(repo.clone(), move |result, cx| {
                let repo = result.map(|b| close_plan::Repo {
                    worktrees: (b.worktrees.into_iter())
                        .map(|w| (w.path, w.branch))
                        .collect(),
                    local: b.list,
                });
                told(Heard::Listed(repo), cx)
            });
            for branch in branches {
                let tell = tell.clone();
                let name = branch.clone();
                h.branch_state(repo.clone(), branch, move |result, cx| {
                    tell(Heard::Merged(name, result), cx)
                });
            }
        });
    }

    /// Something the close dialog waits on has come: a close without asking
    /// goes ahead once it's all safe, and asks once anything isn't.
    fn close_checked(&mut self, cx: &mut Context<Self>) {
        let Some(closing) = self.closing.as_mut() else {
            return;
        };
        if closing.quiet {
            match closing.plan.settled() {
                close_plan::Settled::Safe => {
                    self.refocus = true;
                    self.finish_close_now(true, cx);
                }
                close_plan::Settled::Unsafe => closing.quiet = false,
                close_plan::Settled::Waiting => {}
            }
        }
        cx.notify();
    }

    fn finish_close(&mut self, delete: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_close_now(delete, cx);
        self.focus_active(window, cx);
    }

    /// Closes what the close dialog was for, deleting what's ticked, or
    /// nothing unless `delete`.
    fn finish_close_now(&mut self, delete: bool, cx: &mut Context<Self>) {
        let Some(closing) = self.closing.take() else {
            return;
        };
        self.close_quietly = closing.quietly;
        let Some(index) = self.workspaces.iter().position(|w| w.id == closing.ws) else {
            return;
        };
        let ids: Vec<u32> = match closing.run {
            Some(id) => vec![id],
            None => self.workspaces[index].runs.iter().map(|r| r.id).collect(),
        };
        let removing = |path: &str| match delete {
            true => {
                let (worktree, branches) = closing.plan.going(path);
                Removing { worktree, branches }
            }
            false => Removing::default(),
        };
        for id in ids {
            let ws = &self.workspaces[index];
            let Some(path) = ws.runs.iter().find(|r| r.id == id).map(|r| r.path.clone()) else {
                continue;
            };
            self.close_run(index, id, removing(&path), None, cx);
        }
        let ws = &mut self.workspaces[index];
        let dropped: Vec<_> = match closing.run {
            Some(id) => ws.pending.extract_if(.., |p| p.id == id).collect(),
            None => std::mem::take(&mut ws.pending),
        };
        // A run whose container never came up: only its worktree is left.
        let (host, checkout) = (ws.host.clone(), ws.path.clone());
        for p in dropped {
            let Removing { worktree, branches } = removing(&p.path);
            let from = Source::folder(&p.path);
            let worktree = (worktree && p.path != checkout).then_some(p.path);
            if worktree.is_some() || !branches.is_empty() {
                self.clear_away(&host, &checkout, worktree, branches, from, None, cx);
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
    /// shares it, and its worktree and branch if asked. `done` hears how it
    /// went, once its worktree and branch are gone.
    pub(super) fn close_run(
        &mut self,
        index: usize,
        id: u32,
        removing: Removing,
        done: Option<Done>,
        cx: &mut Context<Self>,
    ) {
        let ws = &mut self.workspaces[index];
        let Some(at) = ws.runs.iter().position(|r| r.id == id) else {
            if let Some(done) = done {
                cx.defer(|cx| done(Err("the run had closed already".into()), cx));
            }
            return;
        };
        let from = Source::Run(ws.run_name(&ws.runs[at]));
        let run = ws.runs.remove(at);
        if run.path == ws.path && ws.has_lookout() {
            let session = run.agent.session.clone();
            (ws.host).update(cx, |h, _| h.set_lookout(session, None));
        }
        // Its name's field goes with it, and would keep the keys.
        let ws_id = ws.id;
        if matches!(self.renaming, Some((Renaming::Run { ws, id: r }, _)) if (ws, r) == (ws_id, id))
        {
            self.renaming = None;
        }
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
        let sessions: Vec<String> = std::iter::once(run.agent.session.clone())
            .chain(run.tabs.iter().filter_map(|tab| match tab {
                Tab::Terminal(tab) => Some(tab.session.clone()),
                _ => None,
            }))
            // Its commands still running, as a dev server.
            .chain(run.commands.running().map(|e| e.session.clone()))
            .collect();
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
        let worktree = (removing.worktree && run.path != checkout).then(|| run.path.clone());
        let branches = removing.branches;
        match container {
            // Removing the container ends everything in it.
            Some(container) => {
                let boxed = Source::Container(run.place.host.read(cx).target.short().to_string());
                run.place.host.update(cx, |h, _| {
                    for session in &sessions {
                        h.close_session(session);
                    }
                    h.stop();
                });
                let this = cx.entity().downgrade();
                let host2 = host.clone();
                host.update(cx, |h, cx| {
                    h.remove_container(
                        &container,
                        move |result, cx| {
                            let _ = this.update(cx, |root, cx| {
                                if let Err(e) = result {
                                    root.tell(
                                        boxed,
                                        format!("The run's container wasn't removed: {e}"),
                                    );
                                }
                                // Its folder is free once nothing in the
                                // container holds it.
                                root.clear_away(
                                    &host2, &checkout, worktree, branches, from, done, cx,
                                );
                                cx.notify();
                            });
                        },
                        cx,
                    )
                });
            }
            // What its sessions started has exited before its worktree goes,
            // so no build of theirs is still writing into it as it's
            // removed, as one did, leaving the folder behind.
            None => {
                let this = cx.entity().downgrade();
                let host2 = host.clone();
                run.place.host.update(cx, |h, cx| {
                    h.end_sessions(
                        &sessions,
                        move |cx| {
                            let _ = this.update(cx, |root, cx| {
                                root.clear_away(
                                    &host2, &checkout, worktree, branches, from, done, cx,
                                );
                                cx.notify();
                            });
                        },
                        cx,
                    )
                });
            }
        }
        self.drop_unused_hosts(cx);
    }

    /// Removes the worktree at `worktree` if given, then deletes `branches`
    /// from the repository at `repo`: each only if merged, unless forced.
    /// Only what wasn't done, a branch kept or a failure, shows in the
    /// notice; `done` hears all of it, a deleted branch's commit too.
    #[allow(clippy::too_many_arguments)] // each is the close's own, none a setting
    fn clear_away(
        &mut self,
        host: &Entity<Host>,
        repo: &str,
        worktree: Option<String>,
        branches: Vec<close_plan::Deleting>,
        from: Source,
        done: Option<Done>,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let (host2, repo) = (host.clone(), repo.to_string());
        let Some(path) = worktree else {
            cx.defer(move |cx| {
                delete_branches(
                    this,
                    host2,
                    repo,
                    branches,
                    "Closed the run.".into(),
                    from,
                    done,
                    cx,
                )
            });
            return;
        };
        let name = path.clone();
        host.update(cx, |h, cx| {
            h.remove_worktree(
                path,
                move |result, cx| {
                    if let Err(e) = result {
                        let mut e = format!("{name} wasn't removed: {e}");
                        if !e.ends_with('.') {
                            e.push('.');
                        }
                        if !branches.is_empty() {
                            e.push_str(
                                " Its branches weren't deleted, as its folder is still there.",
                            );
                        }
                        let _ = this.update(cx, |root, cx| {
                            root.tell(from, e.clone());
                            cx.notify();
                        });
                        return done.map_or((), |done| done(Err(e), cx));
                    }
                    let removed = format!("Removed the worktree {name}.");
                    delete_branches(this, host2, repo, branches, removed, from, done, cx)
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
        // What's kept by a workspace's id goes with it.
        let open: Vec<u64> = self.workspaces.iter().map(|ws| ws.id).collect();
        self.first_prompts.retain(|id, _| open.contains(id));
        self.kept.retain(|id, _| open.contains(id));
        self.strays.retain(|id, _| open.contains(id));
    }

    /// Keys while the close dialog is open: it takes them all.
    fn close_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(closing) = self.closing.as_mut() else {
            return;
        };
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.closing = None;
            self.focus_active(window, cx);
            cx.notify();
            return;
        }
        if closing.quiet {
            return;
        }
        let toggles = closing.plan.toggles();
        // The toggles, then the box; none of either with nothing offered.
        let n = match closing.plan.is_empty() {
            true => 0,
            false => toggles.len() + 1,
        };
        match key {
            "enter" => return self.finish_close(true, window, cx),
            "up" if n > 0 => closing.at = Some(closing.at.map_or(n - 1, |at| (at + n - 1) % n)),
            "down" | "tab" if n > 0 => closing.at = Some(closing.at.map_or(0, |at| (at + 1) % n)),
            "space" => match closing.at {
                Some(at) if at < toggles.len() => closing.plan.toggle(toggles[at]),
                Some(at) if at == toggles.len() && n > 0 => closing.quietly = !closing.quietly,
                _ => {}
            },
            _ => {}
        }
        cx.notify();
    }

    /// Mutes the run's tab at `index` if it's a page that isn't, and
    /// unmutes it if it is.
    fn toggle_mute(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tab_menu = None;
        let Some(tab) = (self.workspaces.get_mut(self.active))
            .and_then(|ws| ws.runs.get_mut(ws.active_run))
            .and_then(|run| run.tabs.get_mut(index))
        else {
            return;
        };
        if let Some((muted, _)) = tab.sound(cx) {
            tab.set_muted(!muted, cx);
        }
        cx.notify();
    }

    /// A run's menu in the run strip, from a right click on it: close it,
    /// as its × does, or move it to either end of the strip, those it's
    /// already at left out.
    fn strip_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (run_id, at) = self.strip_menu?;
        let ws = self.workspace().filter(|ws| ws.strip_shown())?;
        if ws.is_lookout(run_id) {
            let menu = self.lookout_menu(ws, t, cx);
            return Some(deferred(anchored().position(at).child(menu)).into_any_element());
        }
        let run = ws.runs.iter().position(|r| r.id == run_id)?;
        let (index, pinned) = (run - ws.pinned(), ws.pinned());
        let (front, back) = crate::workspace::end_moves(index, ws.runs.len() - pinned);
        let (front, back) = (front.is_some(), back.is_some());
        let ws_id = ws.id;
        let set = ws.runs[run].close_when_merged;
        let menu = context_menu(t)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.strip_menu = None;
                cx.notify();
            }))
            .child(
                context_item(t, "strip-menu-close", icon::CLOSE, "Close", None).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.strip_menu = None;
                        this.ask_close(ws_id, Some(run_id), window, cx);
                    }),
                ),
            )
            .child(
                context_toggle(t, "strip-menu-merged", "Close when merged", set, t.merged)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.strip_menu = None;
                        this.set_close_when_merged(ws_id, run_id, !set, cx);
                    })),
            )
            .children(front.then(|| {
                context_item(
                    t,
                    "strip-menu-front",
                    icon::TO_FRONT,
                    "Bring to front",
                    None,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.move_run_to_end(run_id, false, window, cx)
                }))
            }))
            .children(back.then(|| {
                context_item(t, "strip-menu-back", icon::TO_BACK, "Move to back", None).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.move_run_to_end(run_id, true, window, cx)
                    }),
                )
            }));
        Some(deferred(anchored().position(at).child(menu)).into_any_element())
    }

    /// Moves the active workspace's run `id` to the start of the run strip,
    /// or to its end if `back`, sliding there as a dragged run does, the
    /// strip scrolling along when that's out of sight so it ends in view.
    /// The run shown stays shown.
    fn move_run_to_end(
        &mut self,
        id: u32,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.strip_menu = None;
        let Some(ws) = self.workspace() else {
            return;
        };
        // Among those after the lookout, as the row that slides is.
        let after = &ws.runs[ws.pinned()..];
        let Some(from) = after.iter().position(|r| r.id == id) else {
            return;
        };
        let (front, end) = crate::workspace::end_moves(from, after.len());
        if let Some(to) = if back { end } else { front } {
            self.bar_send(Bar::Runs, from, to, window, cx);
        }
        cx.notify();
    }

    /// Asks before a file tab's unsaved edits go with it.
    fn discard_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let discard = self.discard.clone()?;
        let run = self.workspace()?.run()?;
        let name = match &discard {
            Discard::Tab(index) => run.tabs.get(*index)?.title(cx),
            Discard::Open(path) => path.rsplit('/').next().unwrap_or(path).to_string(),
        };
        let scratch = matches!(&discard, Discard::Tab(i) if matches!(run.tabs.get(*i), Some(Tab::Scratch { .. })));
        let card = dialog_card(t, 460.)
            .child(dialog_title(t, &format!("Close {name}?")))
            .child(div().text_color(t.muted).child(match scratch {
                true => "Its text is in no file, and is lost.",
                false => "Its unsaved edits are lost.",
            }))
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
        let (title, what) = match closing.run {
            Some(id) => {
                let run = ws.runs.iter().find(|r| r.id == id);
                let name = run
                    .and_then(|r| r.name.shown())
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
        let unsaved = unsaved_edits(ws, closing.run, cx);
        let offers = !closing.plan.is_empty();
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
        if offers {
            let picked = closing.plan.toggles().len();
            card = card.child(self.close_list(t, closing, cx)).child(
                checkbox(
                    t,
                    "close-quietly",
                    closing.quietly,
                    close_plan::QUIETLY,
                    cx.listener(|this, _, _, cx| {
                        if let Some(c) = this.closing.as_mut() {
                            c.quietly = !c.quietly;
                        }
                        cx.notify();
                    }),
                )
                .px(px(6.))
                .py(px(3.))
                .rounded(px(4.))
                .when(closing.at == Some(picked), |d| d.bg(t.hover)),
            );
        }
        let close = |delete: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.finish_close(delete, window, cx)
            })
        };
        let hint = match offers {
            true => "Enter closes and deletes · ↑↓ Space ticks · Esc cancels",
            false => "Enter closes · Esc cancels",
        };
        let buttons = match offers {
            true => vec![
                button(t, "close-keep", "Close only", false).on_click(close(false)),
                button(t, "close-confirm", "Close and delete", true).on_click(close(true)),
            ],
            false => vec![button(t, "close-confirm", "Close", true).on_click(close(true))],
        };
        let footer = dialog_footer(t, hint, buttons);
        Some(overlay(card.child(footer)))
    }
}

impl Root {
    /// The close dialog's list, top to bottom: each run's worktree with its
    /// changes, then its branches from the top of its stack down, each with
    /// whether it's merged, and why it's kept when it's unticked.
    fn close_list(&self, t: &Theme, closing: &Closing, cx: &mut Context<Self>) -> Div {
        let plan = &closing.plan;
        let toggles = plan.toggles();
        let picked = |toggle| {
            closing
                .at
                .is_some_and(|at| toggles.get(at) == Some(&toggle))
        };
        let several = plan.groups.len() > 1;
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border);
        for (g, group) in plan.groups.iter().enumerate() {
            let folder = folder_name(&group.path);
            match &group.tree {
                Some(tree) => {
                    let (note, tone) = close_plan::tree_note(tree);
                    let toggle = close_plan::Toggle::Tree(g);
                    list = list.child(
                        close_row(
                            t,
                            SharedString::from(format!("close-tree-{g}")),
                            Some(tree.checked()),
                            picked(toggle),
                            format!("Remove the worktree {folder}"),
                            note,
                            tone,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(c) = this.closing.as_mut() {
                                c.plan.toggle(toggle);
                            }
                            cx.notify();
                        })),
                    );
                }
                None if several && !group.branches.is_empty() => {
                    list = list.child(
                        div()
                            .px(px(6.))
                            .py(px(3.))
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(format!("{folder}, the workspace's checkout, stays")),
                    );
                }
                None => {}
            }
            for (b, branch) in group.branches.iter().enumerate() {
                let state = plan.state(group, branch);
                let deletable = state.deletable();
                let checked = plan.checked(group, branch);
                let (note, tone) = close_plan::branch_note(&state, checked);
                let toggle = close_plan::Toggle::Branch(g, b);
                let mut row = close_row(
                    t,
                    SharedString::from(format!("close-branch-{g}-{b}")),
                    deletable.then_some(checked),
                    picked(toggle),
                    format!("Delete {}", branch.name),
                    note,
                    tone,
                )
                .when(group.tree.is_some(), |d| d.ml(px(18.)));
                if deletable {
                    row = row.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(c) = this.closing.as_mut() {
                            c.plan.toggle(toggle);
                        }
                        cx.notify();
                    }));
                }
                list = list.child(row);
            }
        }
        list
    }
}

/// The bar's words for `runs` runs still in another version: read only
/// there if it's from before input could be passed on to it.
fn elsewhere_text(runs: usize, read_only: bool) -> String {
    let how = if read_only { "read only " } else { "" };
    match runs {
        1 => format!(
            "A run is still running in another version of Ridgerunner, {how}until restarted here."
        ),
        n => format!(
            "{n} runs are still running in another version of Ridgerunner, {how}until restarted here."
        ),
    }
}

/// A line of the close dialog's list: a box to tick, or none for what
/// can't go (`on` None), the label, and a note on the right in its tone.
fn close_row(
    t: &Theme,
    id: SharedString,
    on: Option<bool>,
    picked: bool,
    label: String,
    note: String,
    tone: close_plan::Tone,
) -> Stateful<Div> {
    let ticked = on == Some(true);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(6.))
        .py(px(3.))
        .rounded(px(4.))
        .text_size(px(12.))
        .when(on.is_some(), |d| {
            d.cursor_pointer().hover(|s| s.bg(t.hover))
        })
        .when(picked, |d| d.bg(t.hover))
        .child(
            div()
                .flex_none()
                .size(px(10.))
                .rounded(px(2.))
                .border_1()
                .border_color(match on {
                    Some(true) => t.accent,
                    Some(false) => t.muted,
                    None => t.border,
                })
                .when(ticked, |d| d.bg(t.accent)),
        )
        // A long branch name wraps rather than pushing the note out of the
        // card; the note keeps room enough to read.
        .child(
            div()
                .min_w_0()
                .text_color(if on.is_some() { t.text } else { t.faint })
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(140.))
                .text_right()
                .text_color(match tone {
                    close_plan::Tone::Fine => t.muted,
                    close_plan::Tone::Kept => t.input,
                    close_plan::Tone::Lost => t.error,
                })
                .child(note),
        )
}

/// The titles of the files with unsaved edits in the run `run` of `ws`, or
/// in all its runs with `run` None.
fn unsaved_edits(ws: &Workspace, run: Option<u32>, cx: &App) -> Vec<String> {
    (ws.runs.iter())
        .filter(|r| run.is_none_or(|id| r.id == id))
        .flat_map(|r| {
            (r.tabs.iter())
                .filter(|t| ws.tab_dirty(r, t, cx))
                .map(|t| t.title(cx))
                .chain(r.changes.read(cx).unsaved(cx))
        })
        .collect()
}

/// Deletes `branches` from the repository at `repo`, one after another,
/// then tells `done` all of it after `answer`. A branch kept shows in the
/// notice unless it was deleted only if merged without asking; one
/// deleted, or gone already, is what was asked and doesn't.
#[allow(clippy::too_many_arguments)] // each is the close's own, none a setting
fn delete_branches(
    this: gpui::WeakEntity<Root>,
    host: Entity<Host>,
    repo: String,
    mut branches: Vec<close_plan::Deleting>,
    answer: String,
    from: Source,
    done: Option<Done>,
    cx: &mut App,
) {
    if branches.is_empty() {
        return done.map_or((), |done| done(Ok(answer), cx));
    }
    let deleting = branches.remove(0);
    let (host2, repo2) = (host.clone(), repo.clone());
    host.update(cx, |h, cx| {
        let b = deleting.name.clone();
        h.delete_branch(
            repo,
            deleting.name,
            deleting.force,
            move |result, cx| {
                let said = match result {
                    Ok(Some(tip)) => format!(
                        "Deleted the branch {b}, which was at {tip}: \
                         `git branch {b} {tip}` brings it back."
                    ),
                    Ok(None) => {
                        format!("The branch {b} was gone already, deleted outside Ridgerunner.")
                    }
                    Err(e) => {
                        let kept = format!("Kept the branch {b}: {e}.");
                        if deleting.tell {
                            let from = from.clone();
                            let _ = this.update(cx, |root, cx| {
                                root.tell(from, kept.clone());
                                cx.notify();
                            });
                        }
                        kept
                    }
                };
                let answer = format!("{answer} {said}");
                delete_branches(this, host2, repo2, branches, answer, from, done, cx)
            },
            cx,
        )
    });
}

/// A small box to tick, with its label, as the close dialog's.
fn checkbox(
    t: &Theme,
    id: &'static str,
    on: bool,
    label: &str,
    toggle: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(t.text)
        .on_click(toggle)
        .child(
            div()
                .flex_none()
                .size(px(10.))
                .rounded(px(2.))
                .border_1()
                .border_color(if on { t.accent } else { t.muted })
                .when(on, |d| d.bg(t.accent)),
        )
        .child(label.to_string())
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

/// A dialog's card, `width` wide, or as wide as the window allows.
fn dialog_card(t: &Theme, width: f32) -> Div {
    div()
        .w(px(width))
        .max_w_full()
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

/// A dialog's bottom row: the key hint, then its buttons on the right. The
/// hint gives way to them: it wraps beside them, and below a width where it
/// can't, the buttons move to a line of their own under it, still on the
/// right. They never wrap or shrink.
fn dialog_footer(t: &Theme, hint: &'static str, buttons: Vec<Stateful<Div>>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_grow(1.)
                .flex_basis(px(160.))
                .min_w_0()
                .text_color(t.faint)
                .text_size(px(12.))
                .child(hint),
        )
        .child(
            div()
                .ml_auto()
                .flex_none()
                .flex()
                .gap(px(8.))
                .whitespace_nowrap()
                .children(buttons),
        )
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
        .p(px(16.))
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
    note: impl Into<SharedString>,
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
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(t.bright).child(title))
                .child(
                    div()
                        .text_color(t.muted)
                        .text_size(px(12.))
                        .child(note.into()),
                ),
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
/// The narrowest a workspace's tab gets before the tabs scroll.
const WS_TAB_MIN: f32 = 140.;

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
/// An overview group's order: by when each run entered its state, then by
/// workspace and place in the run strip, so a run stays put while it's in
/// the state and runs that entered it together never swap.
fn overview_order(group: &mut [&(RunState, Option<Instant>, usize, usize)]) {
    group.sort_by_key(|&&(_, since, w, r)| (since, w, r));
}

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

/// A tab being dragged, drawn over the ones it passes: opaque, as a tab not
/// shown has no fill of its own, and with a shadow under it.
fn lift(d: Stateful<Div>, selected: bool, t: &Theme) -> Stateful<Div> {
    let fill = if selected { t.bg } else { t.chrome };
    d.bg(fill).hover(move |s| s.bg(fill)).shadow_sm()
}

/// A run, as far as finding a file named in it needs.
fn run_paths(ws: &Workspace, run: &Run, cx: &App) -> terminal_link::RunPaths {
    terminal_link::RunPaths {
        path: run.path.clone(),
        cwd: run.place.cwd.clone(),
        container: run.place.container.is_some(),
        folder: None,
        local: ws.host.read(cx).target.hops.is_empty(),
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
                    root.open_reference(ws, run, opening, true, window, cx)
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
    use std::time::Duration;

    #[test]
    fn the_old_version_bar_says_read_only_only_when_it_is() {
        assert_eq!(
            elsewhere_text(1, false),
            "A run is still running in another version of Ridgerunner, until restarted here."
        );
        assert_eq!(
            elsewhere_text(2, true),
            "2 runs are still running in another version of Ridgerunner, read only until restarted here."
        );
    }

    #[test]
    fn an_overview_group_is_by_when_its_runs_entered_the_state() {
        let start = Instant::now();
        let at = |secs| Some(start + Duration::from_secs(secs));
        let w = RunState::Working;
        // (state, since, workspace, run), in no order, some entered together.
        let rows = [
            (w, at(30), 0, 0),
            (w, at(10), 1, 2),
            (w, at(10), 1, 0),
            (w, at(10), 0, 3),
            (w, at(20), 0, 1),
        ];
        let mut group: Vec<_> = rows.iter().collect();
        overview_order(&mut group);
        let order: Vec<_> = group.iter().map(|row| (row.2, row.3)).collect();
        assert_eq!(order, [(0, 3), (1, 0), (1, 2), (0, 1), (0, 0)]);
        // Whatever order they come in, they come out the same.
        let mut reversed: Vec<_> = rows.iter().rev().collect();
        overview_order(&mut reversed);
        assert_eq!(reversed, group);
    }

    /// The close dialog's card, laid out as `close_dialog` lays it out, for
    /// a run on a long branch.
    struct CloseCard;

    const LONG: &str = "fix/close-dialog-buttons-that-ran-past-the-edge-of-the-dialog";

    impl Render for CloseCard {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::new(crate::theme::Pair::House, true);
            let named = |id: &'static str, b: Stateful<Div>| b.debug_selector(|| id.into());
            let row = close_row(
                &t,
                "row".into(),
                Some(false),
                false,
                format!("Delete {LONG}"),
                "not merged: 3 commits in no copy of the trunk, so it's kept".into(),
                close_plan::Tone::Kept,
            )
            .debug_selector(|| "row".into());
            let card = dialog_card(&t, 560.)
                .debug_selector(|| "card".into())
                .child(dialog_title(&t, &format!("Close {LONG}?")))
                .child(row)
                .child(
                    dialog_footer(
                        &t,
                        "Enter closes and deletes · ↑↓ Space ticks · Esc cancels",
                        vec![
                            named("keep", button(&t, "close-keep", "Close only", false)),
                            named(
                                "confirm",
                                button(&t, "close-confirm", "Close and delete", true),
                            ),
                        ],
                    )
                    .debug_selector(|| "footer".into()),
                );
            div().size_full().child(overlay(card))
        }
    }

    #[gpui::test]
    fn the_close_dialogs_buttons_fit_in_a_narrow_window(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| CloseCard);
        // The default window, and one a little over 400 wide.
        for width in [1440., 420.] {
            cx.simulate_resize(gpui::size(px(width), px(900.)));
            cx.run_until_parked();
            let bounds = |cx: &mut gpui::VisualTestContext, id| cx.debug_bounds(id).unwrap();
            let card = bounds(cx, "card");
            assert!(
                card.left() >= px(0.) && card.right() <= px(width),
                "{width}"
            );
            // Its padding and border.
            let inside = card.right() - px(19.);
            let (keep, confirm) = (bounds(cx, "keep"), bounds(cx, "confirm"));
            for b in [keep, confirm] {
                assert!(b.right() <= inside, "{width}: {b:?} past {inside:?}");
                // One line each: a second would make it over 60 tall.
                assert!(b.size.height < px(50.), "{width}: {b:?}");
            }
            assert_eq!(keep.top(), confirm.top(), "{width}");
            assert_eq!(confirm.right(), inside, "{width}: on the right");
            let row = bounds(cx, "row");
            assert!(row.right() <= inside, "{width}: {row:?}");
            // The hint shares the buttons' line in the default window; in
            // the narrow one, the buttons drop below it.
            let footer = bounds(cx, "footer");
            match width > 1000. {
                true => assert!(keep.top() - footer.top() < px(10.), "{width}: {footer:?}"),
                false => assert!(keep.top() - footer.top() > px(10.), "{width}: {footer:?}"),
            }
        }
    }
}
