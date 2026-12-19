//! The settings dialog: one card, opened with Ctrl+, or the gear in the
//! title bar. A change applies at once and is saved with the state.

use super::*;
use crate::state::{Appearance, SCROLLBACKS};
use crate::theme::Pair;

/// The rows, in order, for the keys.
const THEME: usize = 0;
const APPEARANCE: usize = 1;
const SOUNDS: usize = 2;
const SCROLLBACK: usize = 3;
const CLAUDE: usize = 4;
const SSH_AGENT: usize = 5;
const GH: usize = 6;
const WORKTREE: usize = 7;
const ROWS: usize = 8;

const APPEARANCES: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];
const WORKTREES: [Option<bool>; 3] = [None, Some(false), Some(true)];

impl Root {
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = Some(THEME);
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
        cx.set_global(browser::Palette {
            bg: theme.bg,
            raised: theme.raised,
            hover: theme.hover,
            border: theme.border,
            text: theme.text,
            bright: theme.bright,
            accent: theme.accent,
            select: theme.select,
            error: theme.error,
            cursor: theme.blaze,
        });
        theme.apply_to_components(Some(window), cx);
        self.engine.update(cx, |e, _| e.set_dark(theme.dark));
        for host in self.hosts.clone() {
            host.update(cx, |host, cx| host.set_colors(theme.terminal, cx));
        }
        cx.notify();
    }

    /// A row's choice by index, or a checkbox flipped.
    fn set_setting(
        &mut self,
        row: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            THEME => {
                self.theme_pair = Pair::ALL[index % Pair::ALL.len()];
                self.apply_theme(window, cx);
            }
            APPEARANCE => {
                self.appearance = APPEARANCES[index % APPEARANCES.len()];
                self.apply_theme(window, cx);
            }
            SOUNDS => self.sounds = !self.sounds,
            SCROLLBACK => {
                self.scrollback = SCROLLBACKS[index % SCROLLBACKS.len()];
                term::set_scrollback_lines(self.scrollback as usize);
            }
            CLAUDE => self.container_defaults.claude = !self.container_defaults.claude,
            SSH_AGENT => self.container_defaults.ssh_agent = !self.container_defaults.ssh_agent,
            GH => self.container_defaults.gh = !self.container_defaults.gh,
            WORKTREE => self.close_removes_worktree = WORKTREES[index % WORKTREES.len()],
            _ => {}
        }
        self.save(cx);
        cx.notify();
    }

    /// A row's choice moved by `step`, or its checkbox flipped.
    fn step_setting(
        &mut self,
        row: usize,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved = |at: usize, n: usize| (at as isize + step).rem_euclid(n as isize) as usize;
        let index = match row {
            THEME => moved(self.theme_pair as usize, Pair::ALL.len()),
            APPEARANCE => moved(
                (APPEARANCES.iter())
                    .position(|c| *c == self.appearance)
                    .unwrap_or(0),
                APPEARANCES.len(),
            ),
            SCROLLBACK => {
                let at = SCROLLBACKS
                    .iter()
                    .position(|s| *s == self.scrollback)
                    .unwrap_or(1);
                moved(at, SCROLLBACKS.len())
            }
            WORKTREE => {
                let at = WORKTREES
                    .iter()
                    .position(|w| *w == self.close_removes_worktree);
                moved(at.unwrap_or(0), 3)
            }
            _ => 0,
        };
        self.set_setting(row, index, window, cx);
    }

    pub(super) fn settings_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.settings else { return };
        match ev.keystroke.key.as_str() {
            "escape" => {
                self.settings = None;
                self.focus_active(window, cx);
            }
            "up" => self.settings = Some((row + ROWS - 1) % ROWS),
            "down" | "tab" => self.settings = Some((row + 1) % ROWS),
            "left" => self.step_setting(row, -1, window, cx),
            "right" | "space" | "enter" => self.step_setting(row, 1, window, cx),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn settings_dialog(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picked = self.settings?;
        let t = *t;
        let row = |i: usize, label: &'static str, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("setting-{i}")))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .when(picked == i, |d| d.bg(t.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.settings = Some(i);
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(160.))
                        .flex_none()
                        .text_color(t.muted)
                        .child(label),
                )
        };
        let segment = |r: usize, labels: &[&'static str], on: usize, cx: &mut Context<Self>| {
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
                        .id(SharedString::from(format!("setting-{r}-{i}")))
                        .px(px(10.))
                        .py(px(3.))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .when(i > 0, |d| d.border_l_1().border_color(t.border))
                        .text_color(if i == on { t.bright } else { t.muted })
                        .when(i == on, |d| d.bg(t.select))
                        .when(i != on, |d| d.hover(|s| s.bg(t.hover).text_color(t.text)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.settings = Some(r);
                            this.set_setting(r, i, window, cx);
                        }))
                        .child(*label),
                );
            }
            seg
        };
        let check = |r: usize, on: bool, label: &'static str, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("setting-{r}-check")))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.settings = Some(r);
                    this.set_setting(r, 0, window, cx);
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
        let appearance_at = (APPEARANCES.iter())
            .position(|c| *c == self.appearance)
            .unwrap_or(0);
        let pairs = Pair::ALL.map(Pair::label);
        let (dark_name, light_name) = self.theme_pair.names();
        let scroll_at = SCROLLBACKS
            .iter()
            .position(|s| *s == self.scrollback)
            .unwrap_or(1);
        let tree_at = (WORKTREES.iter())
            .position(|w| *w == self.close_removes_worktree)
            .unwrap_or(0);
        let c = self.container_defaults;
        let card = dialog_card(&t, 600.)
            .text_size(px(13.))
            .child(dialog_title(&t, "Settings"))
            .child(row(THEME, "Theme", cx).child(segment(
                THEME,
                &pairs,
                self.theme_pair as usize,
                cx,
            )))
            .child(
                row(APPEARANCE, "Appearance", cx)
                    .child(segment(
                        APPEARANCE,
                        &["System", "Light", "Dark"],
                        appearance_at,
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child(format!("{dark_name} and {light_name}")),
                    ),
            )
            .child(row(SOUNDS, "Sounds", cx).child(check(
                SOUNDS,
                self.sounds,
                "For runs off screen that need you or finish",
                cx,
            )))
            .child(
                row(SCROLLBACK, "Scrollback", cx)
                    .child(segment(
                        SCROLLBACK,
                        &["5,000", "10,000", "50,000", "100,000"],
                        scroll_at,
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child("lines, new terminals"),
                    ),
            )
            .child(row(CLAUDE, "New containers get", cx).child(check(
                CLAUDE,
                c.claude,
                "The shared Claude Code sign-in",
                cx,
            )))
            .child(row(SSH_AGENT, "", cx).child(check(SSH_AGENT, c.ssh_agent, "The SSH agent", cx)))
            .child(row(GH, "", cx).child(check(GH, c.gh, "gh's sign-in", cx)))
            .child(row(WORKTREE, "Closing a run's worktree", cx).child(segment(
                WORKTREE,
                &["Ask", "Keep", "Remove"],
                tree_at,
                cx,
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_color(t.faint)
                            .text_size(px(12.))
                            .child("↑↓ moves · ←→ or Space changes · Esc closes"),
                    )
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
}
