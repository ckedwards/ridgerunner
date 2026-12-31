//! The settings dialog: one card in five tabs, opened with Ctrl+, or the
//! gear in the title bar. A change applies at once and is saved with the
//! state.
//!
//! General holds the settings that are a choice or a box to tick; Themes
//! holds the twelve themes in a grid, dark beside light, each drawn as a
//! small window in its own colors. The app follows the system's light or
//! dark until a theme is clicked, and again after Reset. Shortcuts lists
//! every keyboard shortcut, whose keys change from a click. Waxwing holds
//! Waxwing's config: where its key comes from, its model and the rest.
//! Advanced holds the cookie handoff, with the extension's state in each
//! browser, and Waxwing's tool calls as sent, for looking into what the
//! model did. The tabs are the same size, so switching doesn't move the dialog.

mod shortcuts;
pub(super) mod waxwing_tab;

use super::*;
use crate::state::{AgentRuns, Appearance, SCROLLBACKS};
use crate::theme::Pair;
use gpui::ScrollHandle;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use waxwing_tab::{SOURCES, WaxwingTab};

/// General's settings, by number.
const SOUNDS: usize = 0;
const SCROLLBACK: usize = 1;
const CLAUDE: usize = 2;
const SSH_AGENT: usize = 3;
const GH: usize = 4;
const CLOSE_QUIETLY: usize = 5;
const AGENT: usize = 6;
const AGENT_RUNS: usize = 7;
/// Advanced's settings.
const HANDOFF: usize = 8;
const HANDOFF_404: usize = 9;
const HANDOFF_STARTS: usize = 10;
const RAW: usize = 17;
const AUTO_PULL: usize = 18;

/// How often Advanced looks at the browsers again while it's shown, so a
/// browser turns connected once its extension is added.
const BROWSERS_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// General's rows, in order, for the keys.
const GENERAL: [usize; 8] = [
    AGENT,
    SOUNDS,
    SCROLLBACK,
    CLAUDE,
    SSH_AGENT,
    GH,
    CLOSE_QUIETLY,
    AGENT_RUNS,
];

/// Advanced's rows, in order, for the keys: the handoff's after its first
/// only while it's on.
const ADVANCED: [usize; 5] = [HANDOFF, HANDOFF_STARTS, HANDOFF_404, RAW, AUTO_PULL];

/// The grid's cells: a pair to a row, dark then light.
const CELLS: usize = Pair::ALL.len() * 2;

const AGENT_RUNS_ALL: [AgentRuns; 3] = [AgentRuns::Off, AgentRuns::Start, AgentRuns::StartAndClose];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Themes,
    Shortcuts,
    Waxwing,
    Advanced,
}

/// What the keys are on: a setting's row, a theme's cell, or Reset.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Setting(usize),
    Theme(usize),
    Reset,
    /// A shortcut's row, by its place in the table.
    Shortcut(usize),
}

/// The open dialog.
pub(super) struct Settings {
    tab: Tab,
    pick: Pick,
    /// The grid, kept scrolled to the picked cell.
    scroll: ScrollHandle,
    /// The keys have moved since the last click: only then is what they're
    /// on marked, so a click leaves nothing that looks selected.
    keys: bool,
    /// The shortcuts' list, kept scrolled to the picked row.
    shortcut_scroll: ScrollHandle,
    /// A shortcut's new keys being recorded.
    recording: Option<shortcuts::Recording>,
    /// Looking at the browsers again, while Advanced is shown.
    _browsers: Option<gpui::Task<()>>,
    waxwing: WaxwingTab,
}

/// A cell's pair and whether it's the dark one.
fn cell(index: usize) -> (Pair, bool) {
    (Pair::ALL[index / 2], index.is_multiple_of(2))
}

/// The cell of the theme in use.
fn cell_of(t: &Theme) -> usize {
    (0..CELLS)
        .find(|&i| {
            let (pair, dark) = cell(i);
            Theme::new(pair, dark).name == t.name
        })
        .unwrap_or(0)
}

impl Root {
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = Some(Settings {
            tab: Tab::General,
            pick: Pick::Setting(GENERAL[0]),
            scroll: ScrollHandle::new(),
            keys: false,
            shortcut_scroll: ScrollHandle::new(),
            recording: None,
            _browsers: None,
            waxwing: WaxwingTab::default(),
        });
        cx.notify();
    }

    /// Settings, at Advanced: from a page's handoff strip.
    pub(super) fn open_advanced_settings(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
        self.settings_tab(Tab::Advanced, cx);
    }

    /// Looks at the browsers now, and again every little while until
    /// Advanced isn't shown.
    fn watch_browsers(&mut self, cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let found = cx
                    .background_spawn(async { crate::handoff::browsers() })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.handoff_browsers != found {
                            this.handoff_browsers = found;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
                cx.background_executor().timer(BROWSERS_EVERY).await;
            }
        })
    }

    /// The start typed in Advanced's fields added, the fields emptied; or
    /// why it can't be, under them.
    pub(super) fn add_handoff_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (pages, start) = self.handoff_fields.clone();
        let typed = crate::handoff::check_start(
            &crate::field::value(&pages, cx),
            &crate::field::value(&start, cx),
        );
        match typed {
            Ok((p, s)) => {
                self.handoff_starts.insert(p, s);
                self.handoff_start_error = None;
                for field in [&pages, &start] {
                    field.update(cx, |f, cx| f.set_value("", window, cx));
                }
                crate::field::focus(&pages, window, cx);
                self.handoff_starts_changed(cx);
            }
            Err(e) => self.handoff_start_error = Some(e),
        }
        cx.notify();
    }

    fn remove_handoff_start(&mut self, pages: &str, cx: &mut Context<Self>) {
        self.handoff_starts.remove(pages);
        self.handoff_starts_changed(cx);
    }

    fn handoff_starts_changed(&mut self, cx: &mut Context<Self>) {
        cx.set_global(crate::handoff::Starts(self.handoff_starts.clone()));
        self.save(cx);
        cx.notify();
    }

    /// A key while one of Advanced's fields has the keys: Esc leaves it and
    /// Tab goes to the other, and the rest are the field's. False when
    /// neither has the keys.
    pub(super) fn handoff_field_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (pages, start) = self.handoff_fields.clone();
        let in_pages = pages.read(cx).focus_handle(cx).is_focused(window);
        if !in_pages && !start.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        match ev.keystroke.key.as_str() {
            "escape" => window.focus(&self.focus, cx),
            "tab" => crate::field::focus(if in_pages { &start } else { &pages }, window, cx),
            _ => return true,
        }
        cx.stop_propagation();
        cx.notify();
        true
    }

    /// The sites a 404 offers no handoff on, the pages told.
    pub(super) fn set_handoff_quiet(
        &mut self,
        quiet: std::collections::BTreeSet<String>,
        cx: &mut Context<Self>,
    ) {
        cx.set_global(crate::handoff::Quiet(quiet.clone()));
        self.handoff_quiet = quiet;
        cx.notify();
    }

    /// Turns the cookie handoff on or off: the pages told at once, the
    /// extension's files and the browsers' manifests in the background.
    pub(super) fn set_cookie_handoff(&mut self, on: bool, cx: &mut Context<Self>) {
        self.cookie_handoff = on;
        self.handoff_error = None;
        cx.set_global(crate::handoff::Enabled(on));
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if on {
                        crate::handoff::turn_on()
                    } else {
                        crate::handoff::turn_off();
                        Ok(())
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.handoff_error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    /// The steps to add the extension to `browser`, in a page tab of the run
    /// shown.
    fn open_handoff_steps(&mut self, browser: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = crate::handoff::steps_url(browser) else {
            return;
        };
        let Some(ws) = self.workspaces.get_mut(self.active) else {
            return;
        };
        ws.open_page(url, cx);
        self.settings = None;
        self.refocus = true;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn settings_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        settings.tab = tab;
        settings.recording = None;
        settings._browsers = None;
        settings.pick = match tab {
            Tab::General => Pick::Setting(GENERAL[0]),
            Tab::Waxwing => Pick::Setting(waxwing_tab::ROWS[0]),
            Tab::Advanced => Pick::Setting(HANDOFF),
            Tab::Themes => {
                let at = cell_of(&Theme::get(cx));
                settings.scroll.scroll_to_item(at / 2);
                Pick::Theme(at)
            }
            Tab::Shortcuts => {
                settings.shortcut_scroll.scroll_to_item(0);
                Pick::Shortcut(0)
            }
        };
        if tab == Tab::Advanced {
            let watch = self.watch_browsers(cx);
            if let Some(settings) = &mut self.settings {
                settings._browsers = Some(watch);
            }
        }
        cx.notify();
    }

    /// The theme the settings pick: of the chosen pair, the one for the
    /// system's appearance, or the light or dark one.
    pub(super) fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pair = self.theme_pair;
        let theme = match self.appearance {
            Appearance::System => Theme::for_appearance(pair, window.appearance()),
            Appearance::Light => Theme::new(pair, false),
            Appearance::Dark => Theme::new(pair, true),
        };
        cx.set_global(theme);
        cx.set_global(theme.page_palette());
        theme.apply_to_components(Some(window), cx);
        self.engine.update(cx, |e, _| e.set_dark(theme.dark));
        self.agent_browser.set_dark(theme.dark, cx);
        for host in self.hosts.clone() {
            host.update(cx, |host, cx| host.set_colors(theme.terminal, cx));
        }
        cx.notify();
    }

    /// A theme from the grid, used whatever the system's light or dark.
    fn pick_theme(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (pair, dark) = cell(index);
        self.theme_pair = pair;
        self.appearance = if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        if let Some(settings) = &mut self.settings {
            settings.pick = Pick::Theme(index);
        }
        self.apply_theme(window, cx);
        self.save(cx);
        cx.notify();
    }

    /// Back to the default: Dark or Light, as the system's set.
    fn reset_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_pair = Pair::default();
        self.appearance = Appearance::System;
        self.apply_theme(window, cx);
        if let Some(settings) = &mut self.settings {
            settings.pick = Pick::Theme(cell_of(&Theme::get(cx)));
        }
        self.save(cx);
        cx.notify();
    }

    /// The default: no theme chosen, and Dark or Light as the system's set.
    fn follows_system(&self) -> bool {
        self.appearance == Appearance::System && self.theme_pair == Pair::default()
    }

    /// A setting's choice by index, or a checkbox flipped.
    fn set_setting(&mut self, setting: usize, index: usize, cx: &mut Context<Self>) {
        match setting {
            SOUNDS => self.sounds = !self.sounds,
            SCROLLBACK => {
                self.scrollback = SCROLLBACKS[index % SCROLLBACKS.len()];
                term::set_scrollback_lines(self.scrollback as usize);
            }
            CLAUDE => self.container_defaults.claude = !self.container_defaults.claude,
            SSH_AGENT => self.container_defaults.ssh_agent = !self.container_defaults.ssh_agent,
            GH => self.container_defaults.gh = !self.container_defaults.gh,
            CLOSE_QUIETLY => self.close_quietly = !self.close_quietly,
            AGENT => self.default_agent = Some(AgentKind::ALL[index % AgentKind::ALL.len()]),
            AGENT_RUNS => self.agent_runs = AGENT_RUNS_ALL[index % AGENT_RUNS_ALL.len()],
            HANDOFF => self.set_cookie_handoff(!self.cookie_handoff, cx),
            RAW => {
                self.waxwing_raw = !self.waxwing_raw;
                cx.set_global(crate::waxwing::Raw(self.waxwing_raw));
            }
            AUTO_PULL => {
                self.auto_pull = !self.auto_pull;
                if self.auto_pull {
                    self.pull_all(cx);
                }
            }
            waxwing_tab::SOURCE => self.pick_waxwing_source(SOURCES[index % SOURCES.len()], cx),
            waxwing_tab::EFFORT => {
                let all = waxwing_wire::Effort::ALL;
                self.set_waxwing_effort(all[index % all.len()], cx)
            }
            HANDOFF_404 => self.set_handoff_quiet(Default::default(), cx),
            _ => {}
        }
        if let Some(settings) = &mut self.settings {
            settings.pick = Pick::Setting(setting);
        }
        self.save(cx);
        cx.notify();
    }

    /// A setting's choice moved by `step`, or its checkbox flipped.
    fn step_setting(&mut self, setting: usize, step: isize, cx: &mut Context<Self>) {
        let moved = |at: usize, n: usize| (at as isize + step).rem_euclid(n as isize) as usize;
        let index = match setting {
            SCROLLBACK => {
                let at = SCROLLBACKS
                    .iter()
                    .position(|s| *s == self.scrollback)
                    .unwrap_or(1);
                moved(at, SCROLLBACKS.len())
            }
            AGENT_RUNS => {
                let at = AGENT_RUNS_ALL.iter().position(|a| *a == self.agent_runs);
                moved(at.unwrap_or(2), AGENT_RUNS_ALL.len())
            }
            AGENT => {
                let on = self.default_agent.unwrap_or_default();
                let at = AgentKind::ALL.iter().position(|k| *k == on);
                moved(at.unwrap_or(0), AgentKind::ALL.len())
            }
            waxwing_tab::SOURCE | waxwing_tab::EFFORT => {
                let (at, n) = self.waxwing_choice(setting);
                moved(at, n)
            }
            _ => 0,
        };
        self.set_setting(setting, index, cx);
    }

    pub(super) fn settings_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        settings.keys = true;
        if settings.recording.is_some() {
            self.recording_key(ev, window, cx);
            cx.notify();
            return;
        }
        let (tab, pick) = (settings.tab, settings.pick);
        let key = ev.keystroke.key.as_str();
        match key {
            "escape" => {
                self.settings = None;
                self.focus_active(window, cx);
            }
            "tab" => {
                let other = match tab {
                    Tab::General => Tab::Themes,
                    Tab::Themes => Tab::Shortcuts,
                    Tab::Shortcuts => Tab::Waxwing,
                    Tab::Waxwing => Tab::Advanced,
                    Tab::Advanced => Tab::General,
                };
                self.settings_tab(other, cx);
                if other == Tab::Waxwing {
                    self.open_waxwing_tab(window, cx);
                }
            }
            _ => match (tab, pick) {
                (Tab::General, Pick::Setting(setting)) => {
                    let at = GENERAL.iter().position(|s| *s == setting).unwrap_or(0);
                    let n = GENERAL.len();
                    match key {
                        "up" => self.move_pick(Pick::Setting(GENERAL[(at + n - 1) % n])),
                        "down" => self.move_pick(Pick::Setting(GENERAL[(at + 1) % n])),
                        "left" => self.step_setting(setting, -1, cx),
                        "right" | "space" | "enter" => self.step_setting(setting, 1, cx),
                        _ => {}
                    }
                }
                (Tab::Themes, Pick::Reset) => match key {
                    "down" => self.move_pick(Pick::Theme(cell_of(&Theme::get(cx)))),
                    "space" | "enter" => self.reset_theme(window, cx),
                    _ => {}
                },
                (Tab::Themes, Pick::Theme(at)) => match key {
                    // Reset, when a theme has been clicked.
                    "up" if at < 2 && !self.follows_system() => self.move_pick(Pick::Reset),
                    "up" if at < 2 => {}
                    "up" => self.move_pick(Pick::Theme(at - 2)),
                    "down" if at + 2 < CELLS => self.move_pick(Pick::Theme(at + 2)),
                    "left" | "right" => self.move_pick(Pick::Theme(at ^ 1)),
                    "space" | "enter" => self.pick_theme(at, window, cx),
                    _ => {}
                },
                (Tab::Shortcuts, Pick::Shortcut(at)) => {
                    let n = crate::shortcuts::TABLE.len();
                    match key {
                        "up" => self.move_pick(Pick::Shortcut((at + n - 1) % n)),
                        "down" => self.move_pick(Pick::Shortcut((at + 1) % n)),
                        "space" | "enter" => self.start_recording(at, window, cx),
                        _ => {}
                    }
                }
                (Tab::Waxwing, Pick::Setting(setting)) => {
                    let rows = waxwing_tab::ROWS;
                    let at = rows.iter().position(|s| *s == setting).unwrap_or(0);
                    let n = rows.len();
                    let choice = matches!(setting, waxwing_tab::SOURCE | waxwing_tab::EFFORT);
                    match key {
                        "up" => self.move_pick(Pick::Setting(rows[(at + n - 1) % n])),
                        "down" => self.move_pick(Pick::Setting(rows[(at + 1) % n])),
                        "left" if choice => self.step_setting(setting, -1, cx),
                        "right" | "space" | "enter" if choice => self.step_setting(setting, 1, cx),
                        "space" | "enter" => self.focus_waxwing_row(setting, window, cx),
                        _ => {}
                    }
                }
                (Tab::Advanced, Pick::Setting(setting)) => {
                    let rows: Vec<usize> = (ADVANCED.into_iter())
                        .filter(|&s| {
                            self.cookie_handoff || !matches!(s, HANDOFF_STARTS | HANDOFF_404)
                        })
                        .collect();
                    let n = rows.len();
                    let at = rows.iter().position(|s| *s == setting).unwrap_or(0);
                    match key {
                        "up" => self.move_pick(Pick::Setting(rows[(at + n - 1) % n])),
                        "down" => self.move_pick(Pick::Setting(rows[(at + 1) % n])),
                        "space" | "enter" if setting == HANDOFF_STARTS => {
                            crate::field::focus(&self.handoff_fields.0.clone(), window, cx)
                        }
                        "left" | "right" | "space" | "enter" => self.step_setting(setting, 1, cx),
                        _ => {}
                    }
                }
                (Tab::General | Tab::Waxwing | Tab::Advanced, _)
                | (Tab::Themes, Pick::Setting(_) | Pick::Shortcut(_))
                | (Tab::Shortcuts, _) => {}
            },
        }
        cx.notify();
    }

    /// A click, after which nothing is marked as where the keys are.
    fn clicked(&mut self) {
        if let Some(settings) = &mut self.settings {
            settings.keys = false;
        }
    }

    /// The keys moved to a row or a cell, scrolled into view.
    fn move_pick(&mut self, pick: Pick) {
        if let Some(settings) = &mut self.settings {
            settings.pick = pick;
            match pick {
                Pick::Theme(at) => settings.scroll.scroll_to_item(at / 2),
                Pick::Shortcut(at) => {
                    let row = shortcuts::list_child(at);
                    settings.shortcut_scroll.scroll_to_item(row);
                }
                _ => {}
            }
        }
    }

    pub(super) fn settings_dialog(
        &self,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let settings = self.settings.as_ref()?;
        let t = *t;
        let tab_button = |tab: Tab, label: &'static str, cx: &mut Context<Self>| {
            let on = settings.tab == tab;
            div()
                .id(label)
                .pb(px(6.))
                .border_b_2()
                .border_color(if on {
                    t.accent
                } else {
                    gpui::transparent_black()
                })
                .text_color(if on { t.bright } else { t.muted })
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.text_color(t.text)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settings_tab(tab, cx);
                    if tab == Tab::Waxwing {
                        this.open_waxwing_tab(window, cx);
                    }
                }))
                .child(label)
        };
        let tabs = div()
            .flex()
            .gap(px(18.))
            .border_b_1()
            .border_color(t.border)
            .child(tab_button(Tab::General, "General", cx))
            .child(tab_button(Tab::Themes, "Themes", cx))
            .child(tab_button(Tab::Shortcuts, "Shortcuts", cx))
            .child(tab_button(Tab::Waxwing, "Waxwing", cx))
            .child(tab_button(Tab::Advanced, "Advanced", cx));
        let page = match settings.tab {
            Tab::General => self.general_page(&t, settings.pick, cx),
            Tab::Themes => self.themes_page(&t, settings, cx),
            Tab::Shortcuts => self.shortcuts_page(&t, settings, cx),
            Tab::Waxwing => self.waxwing_page(&t, settings, cx),
            Tab::Advanced => self.advanced_page(&t, settings.pick, cx),
        };
        // One height for every tab, so switching doesn't move the dialog: as
        // much of the window as the rest of it leaves, up to the whole grid.
        let height = (window.viewport_size().height - px(250.))
            .min(px(640.))
            .max(px(260.));
        let page = div().h(height).min_h_0().flex().flex_col().child(page);
        let hint = match settings.tab {
            Tab::General => "↑↓ moves · ←→ or Space changes · Tab switches tabs · Esc closes",
            Tab::Themes => "Arrows move · Space or Enter uses one · Tab switches tabs · Esc closes",
            Tab::Shortcuts => shortcuts::hint(settings.recording.as_ref()),
            Tab::Waxwing => {
                "↑↓ moves · ←→ changes · Enter types in a field · Tab switches tabs · Esc closes"
            }
            Tab::Advanced => "↑↓ moves · Space changes · Tab switches tabs · Esc closes",
        };
        let card = dialog_card(&t, 680.)
            .text_size(px(13.))
            .child(dialog_title(&t, "Settings"))
            .child(tabs)
            .child(page)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().text_color(t.faint).text_size(px(12.)).child(hint))
                    .child(div().flex_1())
                    .child(
                        button(&t, "settings-done", "Done", true).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.settings = None;
                                this.focus_active(window, cx);
                                cx.notify();
                            },
                        )),
                    ),
            );
        Some(overlay(card))
    }

    /// A setting's row: its label, then what's added to it.
    fn setting_row(
        &self,
        t: &Theme,
        pick: Pick,
        setting: usize,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!("setting-{setting}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .when(pick == Pick::Setting(setting), |d| d.bg(t.hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.move_pick(Pick::Setting(setting));
                cx.notify();
            }))
            .child(
                div()
                    .w(px(160.))
                    .flex_none()
                    .text_color(t.muted)
                    .child(label),
            )
    }

    /// A choice of several, side by side.
    fn segment(
        &self,
        t: &Theme,
        setting: usize,
        labels: &[&'static str],
        on: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut seg = div()
            .flex_none()
            .flex()
            .border_1()
            .border_color(t.border)
            .rounded(px(6.))
            .overflow_hidden();
        for (i, label) in labels.iter().enumerate() {
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("setting-{setting}-{i}")))
                    .px(px(10.))
                    .py(px(3.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(i > 0, |d| d.border_l_1().border_color(t.border))
                    .text_color(if i == on { t.bright } else { t.muted })
                    .when(i == on, |d| d.bg(t.select))
                    .when(i != on, |d| d.hover(|s| s.bg(t.hover).text_color(t.text)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_setting(setting, i, cx);
                    }))
                    .child(*label),
            );
        }
        seg
    }

    fn general_page(&self, t: &Theme, pick: Pick, cx: &mut Context<Self>) -> Div {
        let t = *t;
        let check = |setting: usize, on: bool, label: &'static str, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("setting-{setting}-check")))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_setting(setting, 0, cx);
                }))
                .child(
                    div()
                        .size(px(10.))
                        .flex_none()
                        .rounded(px(2.))
                        .border_1()
                        .border_color(if on { t.accent } else { t.muted })
                        .when(on, |d| d.bg(t.accent)),
                )
                .child(div().text_color(t.text).child(label))
        };
        let scroll_at = SCROLLBACKS
            .iter()
            .position(|s| *s == self.scrollback)
            .unwrap_or(1);
        let runs_at = (AGENT_RUNS_ALL.iter())
            .position(|a| *a == self.agent_runs)
            .unwrap_or(2);
        let c = self.container_defaults;
        let row =
            |setting, label, cx: &mut Context<Self>| self.setting_row(&t, pick, setting, label, cx);
        let agent_at = (AgentKind::ALL.iter())
            .position(|k| Some(*k) == self.default_agent)
            .unwrap_or(0);
        let agents = AgentKind::ALL.map(AgentKind::name);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child({
                let seg = self.segment(&t, AGENT, &agents, agent_at, cx);
                row(AGENT, "New runs' agent", cx).child(seg)
            })
            .child(row(SOUNDS, "Sounds", cx).child(check(
                SOUNDS,
                self.sounds,
                "For runs off screen that need you or finish",
                cx,
            )))
            .child({
                let seg = self.segment(
                    &t,
                    SCROLLBACK,
                    &["5,000", "10,000", "50,000", "100,000"],
                    scroll_at,
                    cx,
                );
                row(SCROLLBACK, "Scrollback", cx).child(seg).child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.faint)
                        .child("lines, new terminals"),
                )
            })
            .child(row(CLAUDE, "New containers get", cx).child(check(
                CLAUDE,
                c.claude,
                "The shared Claude Code sign-in",
                cx,
            )))
            .child(row(SSH_AGENT, "", cx).child(check(SSH_AGENT, c.ssh_agent, "The SSH agent", cx)))
            .child(row(GH, "", cx).child(check(GH, c.gh, "gh's sign-in", cx)))
            .child(
                row(CLOSE_QUIETLY, "Closing a run", cx)
                    .child(check(
                        CLOSE_QUIETLY,
                        self.close_quietly,
                        close_plan::QUIETLY,
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child("Still asks when something isn't merged or clean"),
                    ),
            )
            .child({
                let choices = ["Off", "Start", "Start and close"];
                let seg = self.segment(&t, AGENT_RUNS, &choices, runs_at, cx);
                row(AGENT_RUNS, "Runs by the agent", cx).child(seg)
            })
    }

    /// Advanced's sign-in pages: each start set, with Remove, and fields
    /// for a new one.
    fn handoff_starts_row(&self, t: &Theme, pick: Pick, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = *t;
        let note = |text: &'static str| div().text_size(px(12.)).text_color(t.faint).child(text);
        let mut list = div().flex().flex_col().gap(px(6.)).min_w_0().child(note(
            "Where the browser signs in for pages that don't say, such as a GitHub \
             enterprise's, which is a 404 to a browser signed out. A GitHub enterprise or \
             organization that the sign-in names needs none.",
        ));
        for (i, (pages, start)) in self.handoff_starts.iter().enumerate() {
            let gone = pages.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(
                        Clipped::new(pages.clone())
                            .el(SharedString::from(format!("handoff-pages-{i}")))
                            .flex_1()
                            .min_w_0()
                            .text_color(t.text),
                    )
                    .child(div().flex_none().text_color(t.faint).child("→"))
                    .child(
                        Clipped::new(start.clone())
                            .el(SharedString::from(format!("handoff-start-{i}")))
                            .flex_1()
                            .min_w_0()
                            .text_color(t.text),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("handoff-remove-{i}")))
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .hover(|s| s.bg(t.hover).text_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remove_handoff_start(&gone, cx)
                            }))
                            .child("Remove"),
                    ),
            );
        }
        let (pages, start) = &self.handoff_fields;
        list = list
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(crate::field::view(pages, 26., &t).flex_1())
                    .child(div().flex_none().text_color(t.faint).child("→"))
                    .child(crate::field::view(start, 26., &t).flex_1())
                    .child(
                        button(&t, "handoff-start-add", "Add", false)
                            .flex_none()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_handoff_start(window, cx)
                            })),
                    ),
            )
            .child(note(
                "Such as https://github.com/example-org/ → https://github.com/enterprises/example/sso",
            ))
            .children(
                self.handoff_start_error
                    .clone()
                    .map(|e| div().text_size(px(12.)).text_color(t.error).child(e)),
            );
        self.setting_row(&t, pick, HANDOFF_STARTS, "Sign-in pages", cx)
            .items_start()
            .child(list.flex_1())
    }

    fn advanced_page(&self, t: &Theme, pick: Pick, cx: &mut Context<Self>) -> Div {
        let t = *t;
        let on = self.cookie_handoff;
        let note = |text: String| div().text_size(px(12.)).text_color(t.faint).child(text);
        let check = |setting: usize, on: bool, label: &'static str, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("setting-{setting}-check")))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.set_setting(setting, 0, cx)))
                .child(
                    div()
                        .size(px(10.))
                        .flex_none()
                        .rounded(px(2.))
                        .border_1()
                        .border_color(if on { t.accent } else { t.muted })
                        .when(on, |d| d.bg(t.accent)),
                )
                .child(div().text_color(t.text).child(label))
        };
        let handoff = self
            .setting_row(&t, pick, HANDOFF, "Cookie handoff", cx)
            .items_start()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .min_w_0()
                    .child(check(HANDOFF, on, "Sign in through your own browser", cx))
                    .child(note(
                        "For sites whose sign-in refuses this browser, such as an organization's \
                         \"device not compliant\". Ridgerunner asks the Ridgerunner extension in \
                         your browser for the site's session."
                            .into(),
                    ))
                    .children(
                        self.handoff_error
                            .clone()
                            .map(|e| div().text_size(px(12.)).text_color(t.error).child(e)),
                    ),
            );
        let starts = on.then(|| self.handoff_starts_row(&t, pick, cx));
        let quiet: Vec<&str> = self.handoff_quiet.iter().map(String::as_str).collect();
        let not_found = on.then(|| {
            self.setting_row(&t, pick, HANDOFF_404, "Pages not found", cx)
                .items_start()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .min_w_0()
                        .child(div().text_color(t.text).child(if quiet.is_empty() {
                            "A handoff is offered on any site".to_string()
                        } else {
                            format!("No handoff offered on {}", quiet.join(", "))
                        }))
                        .child(note(
                            "Some sites answer a page they show only signed in as not found, \
                             so one offers a handoff, unless its \"Don't show again\" was \
                             picked for the site."
                                .into(),
                        )),
                )
                .when(!quiet.is_empty(), |d| {
                    d.child(button(&t, "handoff-quiet-reset", "Reset", false).on_click(
                        cx.listener(|this, _, _, cx| this.set_setting(HANDOFF_404, 0, cx)),
                    ))
                })
        });
        let mut browsers = div().flex().flex_col().gap(px(6.)).min_w_0();
        if !on {
            browsers = browsers.child(note("Turn it on to add the extension to a browser.".into()));
        } else if self.handoff_browsers.is_empty() {
            browsers = browsers.child(note(
                "No Chrome, Edge, Brave, Chromium or Firefox found.".into(),
            ));
        }
        for b in self.handoff_browsers.iter().filter(|_| on) {
            let name = b.name;
            let (dot, state) = if b.connected {
                (t.done, "Extension connected")
            } else {
                (t.faint, "Extension not added")
            };
            browsers = browsers.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().w(px(80.)).flex_none().text_color(t.text).child(name))
                    .child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
                    .child(div().text_color(t.muted).child(state))
                    .when(!b.connected, |d| {
                        d.child(
                            button(&t, name, "How to add it", false).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.open_handoff_steps(name, window, cx)
                                },
                            )),
                        )
                    }),
            );
        }
        let browsers = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(10.))
            .py(px(6.))
            .child(
                div()
                    .w(px(160.))
                    .flex_none()
                    .text_color(t.muted)
                    .child("Browsers"),
            )
            .child(browsers);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(handoff)
            .children(starts)
            .children(not_found)
            .child(browsers)
            .child(
                self.setting_row(&t, pick, RAW, "Waxwing", cx)
                    .items_start()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .min_w_0()
                            .child(check(RAW, self.waxwing_raw, "Tool calls as sent", cx))
                            .child(note(
                                "An opened tool call shows the input the model sent and the \
                                 answer it got back, whole and as they are, for looking into \
                                 what it did."
                                    .into(),
                            )),
                    ),
            )
            .child(
                self.setting_row(&t, pick, AUTO_PULL, "Lookout", cx)
                    .items_start()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .min_w_0()
                            .child(check(AUTO_PULL, self.auto_pull, "Pull automatically", cx))
                            .child(note(
                                "New commits on the default branch are pulled when the app sees them, \
                                 except while the lookout is unlocked. With this off, you pull \
                                 them from the branch at the top right."
                                    .into(),
                            )),
                    ),
            )
    }

    fn themes_page(&self, t: &Theme, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let t = *t;
        // A theme is ringed only while it's chosen over the system's.
        let chosen = (self.appearance != Appearance::System).then(|| cell_of(&t));
        let following = self.follows_system();
        let note = if following {
            let pair = Pair::default();
            format!(
                "Following the system: {} when it's dark, {} when it's light",
                Theme::new(pair, true).name,
                Theme::new(pair, false).name
            )
        } else if self.appearance == Appearance::System {
            // Only from a state saved before themes were chosen by clicking.
            format!("{}, as the system's set", t.name)
        } else {
            format!("{}, whatever the system's setting", t.name)
        };
        // Its place is kept while it's hidden, so the grid stays put.
        let reset = button(&t, "theme-reset", "Reset to system", false)
            .flex_none()
            .when(settings.keys && settings.pick == Pick::Reset, |d| {
                d.bg(t.hover)
            })
            .when(following, |d| d.invisible())
            .when(!following, |d| {
                d.on_click(cx.listener(|this, _, window, cx| {
                    this.clicked();
                    this.reset_theme(window, cx)
                }))
            });
        let header = |label: &'static str| {
            div()
                .flex_1()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(t.faint)
                .child(label)
        };
        let mut grid = div()
            .id("theme-grid")
            .size_full()
            .track_scroll(&settings.scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            // A gutter for the scrollbar.
            .pr(px(14.));
        for row in 0..Pair::ALL.len() {
            let mut cells = div().flex_none().flex().gap(px(10.));
            for at in [row * 2, row * 2 + 1] {
                let (pair, dark) = cell(at);
                let theme = Theme::new(pair, dark);
                let picked = settings.keys && settings.pick == Pick::Theme(at);
                cells = cells.child(
                    theme_cell(&t, &theme, chosen == Some(at), picked)
                        .id(SharedString::from(format!("theme-{at}")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.clicked();
                            this.pick_theme(at, window, cx);
                        })),
                );
            }
            grid = grid.child(cells);
        }
        // Beside the grid rather than in it, so it stays put as the rows
        // scroll; always shown, so it's plain there's more below.
        let grid = div().relative().flex_1().min_h_0().child(grid).child(
            Scrollbar::vertical(&settings.scroll)
                .id("theme-grid-scrollbar")
                .mode(ScrollbarMode::Always),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(note),
                    )
                    .child(reset),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .pr(px(14.))
                    .child(header("Dark"))
                    .child(header("Light")),
            )
            .child(grid)
    }
}

/// A theme's cell: a small window drawn in its colors, with its name. Ringed
/// in the accent when it's chosen over the system's; `picked` is where the
/// keys are.
fn theme_cell(t: &Theme, s: &Theme, chosen: bool, picked: bool) -> Div {
    let line = |text: &'static str, color: Hsla| {
        div()
            .px(px(4.))
            .rounded(px(2.))
            .text_color(color)
            .child(text)
    };
    let run = |state: Hsla, name: &'static str, on: bool| {
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(5.))
            .py(px(1.))
            .rounded(px(3.))
            .when(on, |d| d.bg(s.select))
            .text_color(if on { s.bright } else { s.muted })
            .child(div().size(px(5.)).flex_none().rounded_full().bg(state))
            .child(name)
    };
    let tab = |name: &'static str, on: bool| {
        div()
            .px(px(6.))
            .h_full()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(if on {
                s.accent
            } else {
                gpui::transparent_black()
            })
            .when(on, |d| d.bg(s.raised))
            .text_color(if on { s.bright } else { s.muted })
            .child(name)
    };
    let title_bar = div()
        .h(px(18.))
        .flex()
        .items_center()
        .gap(px(2.))
        .pl(px(6.))
        .bg(s.chrome)
        .border_b_1()
        .border_color(s.border)
        .text_size(px(9.))
        .child(div().size(px(6.)).mr(px(4.)).rounded(px(1.)).bg(s.blaze))
        .child(tab("api", true))
        .child(tab("web", false));
    let sidebar = div()
        .w(px(84.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(2.))
        .p(px(4.))
        .bg(s.chrome)
        .border_r_1()
        .border_color(s.border)
        .text_size(px(9.))
        .child(run(s.input, "review", true))
        .child(run(s.working, "tests", false))
        .child(run(s.done, "docs", false));
    let terminal = div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(1.))
        .p(px(4.))
        .font_family(theme::mono())
        .text_size(px(9.))
        .line_height(px(12.))
        .child(
            div()
                .flex()
                .px(px(4.))
                .child(div().text_color(s.accent).child("❯ "))
                .child(div().text_color(s.text).child("cargo test")),
        )
        .child(line("+ fn ridge() {", s.added).bg(s.added_bg))
        .child(line("- fn hollow() {", s.deleted).bg(s.deleted_bg))
        .child(line("~ src/trail.rs", s.modified));
    let name_bar = div()
        .flex()
        .items_center()
        .px(px(8.))
        .py(px(4.))
        .bg(s.raised)
        .border_t_1()
        .border_color(s.border)
        .child(div().text_size(px(12.)).text_color(s.bright).child(s.name))
        .child(div().flex_1())
        .child(
            div()
                .px(px(6.))
                .rounded(px(3.))
                .bg(s.accent)
                .text_color(s.bg)
                .text_size(px(10.))
                .child("Run"),
        );
    div()
        .flex_1()
        .flex_basis(px(0.))
        .p(px(2.))
        .rounded(px(9.))
        .border_2()
        .border_color(if chosen {
            t.accent
        } else {
            gpui::transparent_black()
        })
        .cursor_pointer()
        .when(picked, |d| d.bg(t.hover))
        .hover(|d| d.bg(t.hover))
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(px(6.))
                .overflow_hidden()
                .border_1()
                .border_color(s.border)
                .bg(s.bg)
                .child(title_bar)
                .child(div().h(px(56.)).flex().child(sidebar).child(terminal))
                .child(name_bar),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cell_is_its_own_theme() {
        for at in 0..CELLS {
            let (pair, dark) = cell(at);
            assert_eq!(cell_of(&Theme::new(pair, dark)), at);
        }
        // Dark on the left, light on the right.
        assert!(Theme::new(cell(0).0, cell(0).1).dark);
        assert!(!Theme::new(cell(1).0, cell(1).1).dark);
    }
}
