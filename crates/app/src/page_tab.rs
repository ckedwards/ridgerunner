//! A page tab: a browser page with its bar over it, after VS Code's
//! integrated browser. Back, forward, reload or stop, the address, the zoom
//! while it isn't 100%, the page's size, handing it to the agent, and a ⋯
//! menu, with find in page over it; see "Pages" in `docs/design.md`. What the page is, its address,
//! history, zoom and size, is the page's (`PageView`): this only shows it
//! and asks for changes.

mod strip;

use crate::field;
use crate::handoff;
use crate::shortcuts::{Id, Keys, Place as KeyPlace};
use crate::theme::Theme;
use browser::{PageEvent, PageView};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, FocusHandle, Focusable, Hsla,
    KeyDownEvent, MouseButton, SharedString, Stateful, Subscription, Window, div, img, prelude::*,
    px, svg,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;

/// The bar's height.
const BAR: f32 = 36.;

/// The menu open over the page.
#[derive(Clone, Copy, PartialEq)]
enum Menu {
    More,
    Size,
}

/// The sizes a page can be forced to, in CSS pixels.
const SIZES: [(&str, (u32, u32)); 4] = [
    ("Phone", (390, 844)),
    ("Tablet", (820, 1180)),
    ("Laptop", (1280, 800)),
    ("Desktop", (1920, 1080)),
];

/// What the custom size's fields start at, when no size is forced.
const CUSTOM: (u32, u32) = (1024, 768);

/// A page tab asks for the cookie handoff's setting, from its strip's "Set
/// it up".
pub struct SetUpHandoff;

impl gpui::EventEmitter<SetUpHandoff> for PageTab {}

pub struct PageTab {
    page: Entity<PageView>,
    /// The agent's own page, which needs no handing over.
    agents: bool,
    address: Entity<InputState>,
    /// The page's address as the field last had it, to follow the page's
    /// changes without overwriting what's being typed.
    shown: String,
    /// The page's new address, for the field at the next frame.
    pending_address: Option<String>,
    menu: Option<Menu>,
    /// The custom size's width and height.
    custom: (Entity<InputState>, Entity<InputState>),
    /// Find in page: whether its box is open, and its field.
    finding: bool,
    find: Entity<InputState>,
    /// A cookie handoff under way, or how one failed, shown in a strip
    /// under the bar.
    handoff: Option<strip::Handoff>,
    /// The site of the last handoff, until a page of it loads.
    handed: Option<String>,
    generation: u64,
    /// The browser a handoff would go through, as last found, for the menu.
    handoff_name: Option<&'static str>,
    _subscriptions: Vec<Subscription>,
}

impl PageTab {
    /// `agents` for the agent's own page.
    pub fn new(
        page: Entity<PageView>,
        agents: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url = shown_address(page.read(cx).url());
        let address = field::state(&url, "Type an address", window, cx);
        let custom = (
            field::state(&CUSTOM.0.to_string(), "Width", window, cx),
            field::state(&CUSTOM.1.to_string(), "Height", window, cx),
        );
        let custom_enter = |this: &mut Self,
                            _: &Entity<InputState>,
                            event: &InputEvent,
                            _: &mut Window,
                            cx: &mut Context<Self>| {
            if let InputEvent::PressEnter { .. } = event {
                this.force_custom(cx);
            }
        };
        let find = field::state("", "Find", window, cx);
        let subscriptions = vec![
            cx.subscribe_in(
                &find,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.run_find(cx),
                    InputEvent::PressEnter { shift, .. } => {
                        let forward = !*shift;
                        this.page.update(cx, |p, _| p.find_step(forward));
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(&custom.0, window, custom_enter),
            cx.subscribe_in(&custom.1, window, custom_enter),
            cx.subscribe(&page, |this, _, event: &PageEvent, cx| match event {
                PageEvent::Changed | PageEvent::Title => {
                    this.follow_page(cx);
                    this.handoff_page_changed(cx);
                }
                PageEvent::SignIn(plan) => this.sign_in(plan.clone(), false, cx),
                PageEvent::NotFound => this.offer_handoff(cx),
                PageEvent::NewWindow(_) => {}
            }),
            // The agent's own page has a profile of its own, with no
            // sign-ins: no handoff there.
            cx.observe_global::<handoff::Enabled>(move |this, cx| {
                let on = cx.global::<handoff::Enabled>().0 && !agents;
                this.page.update(cx, |p, _| p.set_stop_at_sign_in(on));
                if !on {
                    this.end_handoff();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &address,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.go(window, cx);
                    }
                },
            ),
        ];
        let on = cx.try_global::<handoff::Enabled>().is_some_and(|e| e.0) && !agents;
        page.update(cx, |p, _| p.set_stop_at_sign_in(on));
        Self {
            page,
            agents,
            address,
            shown: url,
            pending_address: None,
            menu: None,
            custom,
            finding: false,
            find,
            handoff: None,
            handed: None,
            generation: 0,
            handoff_name: None,
            _subscriptions: subscriptions,
        }
    }

    /// Ctrl+F: the find box, its text selected, finding it again.
    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = true;
        self.menu = None;
        self.find.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.run_find(cx);
        cx.notify();
    }

    /// Esc: the find box closes, its highlights go, and the page has the
    /// keys.
    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = false;
        self.page.update(cx, |p, cx| p.end_find(cx));
        let focus = self.page.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Finds what's in the find box, as it's typed.
    fn run_find(&mut self, cx: &mut Context<Self>) {
        if !self.finding {
            return;
        }
        let query = field::value(&self.find, cx);
        self.page.update(cx, |p, cx| p.find(&query, false, cx));
    }

    /// Puts the page's address in the field, unless something's being typed
    /// there.
    fn follow_page(&mut self, cx: &mut Context<Self>) {
        let url = shown_address(self.page.read(cx).url());
        if url != self.shown {
            // A new page: the find, if open, is found in it.
            self.run_find(cx);
            // An address still waiting for the next frame isn't in the
            // field yet: it's not being typed in, and the new one replaces it.
            let typing =
                self.pending_address.is_none() && field::value(&self.address, cx) != self.shown;
            self.shown = url.clone();
            if !typing {
                self.pending_address = Some(url);
            }
        }
        cx.notify();
    }

    /// Loads what's typed in the address field, and gives the page the keys.
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = address_url(&field::value(&self.address, cx)) else {
            return;
        };
        self.page.read(cx).load(&url);
        let focus = self.page.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Ctrl+L: the address field, its text selected.
    pub fn edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.address.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    /// Esc in the address field: the page's address back, and the keys to
    /// the page.
    fn drop_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.shown.clone();
        self.address
            .update(cx, |s, cx| s.set_value(url, window, cx));
        let focus = self.page.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// The bar's keys, taken before the page's: Ctrl+L, Ctrl+F, the zoom,
    /// and Esc in the address and find fields.
    fn capture_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = k.modifiers;
        let in_address = self.address.read(cx).focus_handle(cx).is_focused(window);
        let in_find = self.find.read(cx).focus_handle(cx).is_focused(window);
        let plain = !m.control && !m.alt && !m.shift && !m.platform;
        // A field's or the menu's own Esc.
        if k.key == "escape" && plain {
            let handled = if in_find {
                self.close_find(window, cx);
                true
            } else if in_address {
                self.drop_address(window, cx);
                true
            } else if self.menu.take().is_some() {
                cx.notify();
                true
            } else {
                false
            };
            if handled {
                cx.stop_propagation();
            }
            return;
        }
        let Some(id) = cx.global::<Keys>().find(KeyPlace::Page, k) else {
            return;
        };
        // In a field, its own arrows and keys win over the page's.
        let in_page = !in_address && !in_find;
        match id {
            Id::Find => self.open_find(window, cx),
            Id::EditAddress => self.edit_address(window, cx),
            Id::ZoomIn => self.page.update(cx, |p, cx| p.step_zoom(1, cx)),
            Id::ZoomOut => self.page.update(cx, |p, cx| p.step_zoom(-1, cx)),
            Id::ZoomReset => self.page.update(cx, |p, cx| p.set_zoom(1., cx)),
            Id::Back if in_page => self.page.read(cx).back(),
            Id::Forward if in_page => self.page.read(cx).forward(),
            Id::Reload if in_page => self.page.read(cx).reload(),
            Id::ReloadWithoutCache if in_page => self.page.read(cx).reload_without_cache(),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn toggle_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = (self.menu != Some(menu)).then_some(menu);
        // The browser the menu's handoff names, found again.
        if self.menu == Some(Menu::More) && self.handoff_on(cx) {
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async { handoff::helper() }).await;
                let _ = this.update(cx, |this, cx| {
                    this.handoff_name = found.map(|(_, name)| name);
                    cx.notify();
                });
            })
            .detach();
        }
        // The custom size's fields start at the size forced, if any.
        if self.menu == Some(Menu::Size) {
            let (w, h) = self.page.read(cx).forced_size().unwrap_or(CUSTOM);
            self.custom
                .0
                .update(cx, |s, cx| s.set_value(w.to_string(), window, cx));
            self.custom
                .1
                .update(cx, |s, cx| s.set_value(h.to_string(), window, cx));
        }
        cx.notify();
    }

    /// Forces a size on the page, or fits it to the tab again, and closes
    /// the menu.
    fn force(&mut self, size: Option<(u32, u32)>, cx: &mut Context<Self>) {
        self.menu = None;
        self.page.update(cx, |p, cx| p.set_forced_size(size, cx));
        cx.notify();
    }

    /// The size typed in the custom fields, if both are numbers.
    fn force_custom(&mut self, cx: &mut Context<Self>) {
        let number = |f: &Entity<InputState>| field::value(f, cx).trim().parse::<u32>().ok();
        if let (Some(w), Some(h)) = (number(&self.custom.0), number(&self.custom.1)) {
            self.force(Some((w, h)), cx);
        }
    }

    fn render_bar(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = self.page.read(cx);
        let (back, forward, loading, zoom) = (
            page.can_go_back(),
            page.can_go_forward(),
            page.loading(),
            page.zoom(),
        );
        let favicon = page.favicon();
        let handed = page.agent_may_use();
        let forced = page.forced_size();
        let focused = self.address.read(cx).focus_handle(cx).is_focused(window);
        let keys = cx.global::<Keys>().clone();
        let reset_tip =
            SharedString::from(format!("Reset the zoom  {}", keys.label(Id::ZoomReset)));
        let address = div()
            .flex_1()
            .min_w_0()
            .h(px(26.))
            .mx(px(6.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(7.))
            .bg(t.chrome)
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .rounded(px(6.))
            .text_color(t.text)
            .child(match favicon {
                Some(icon) => img(icon).size(px(14.)).flex_none().into_any_element(),
                None => icon("icons/globe.svg", t.faint).into_any_element(),
            })
            .child(
                Input::new(&self.address)
                    .appearance(false)
                    .px_0()
                    .flex_1()
                    .min_w_0(),
            );
        div()
            .relative()
            .h(px(BAR))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .bg(t.bg)
            .border_b_1()
            .border_color(t.border)
            .child(
                button(
                    t,
                    "page-back",
                    "icons/chevron-left.svg",
                    format!("Back  {}", keys.label(Id::Back)),
                    back,
                )
                .on_click(cx.listener(|this, _, _, cx| this.page.read(cx).back())),
            )
            .child(
                button(
                    t,
                    "page-forward",
                    "icons/chevron-right.svg",
                    format!("Forward  {}", keys.label(Id::Forward)),
                    forward,
                )
                .on_click(cx.listener(|this, _, _, cx| this.page.read(cx).forward())),
            )
            .child(if loading {
                button(t, "page-stop", "icons/close.svg", "Stop", true)
                    .on_click(cx.listener(|this, _, _, cx| this.page.read(cx).stop()))
            } else {
                button(
                    t,
                    "page-reload",
                    "icons/rotate-cw.svg",
                    format!("Reload  {} · Shift: skip the cache", keys.label(Id::Reload)),
                    true,
                )
                .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    let page = this.page.read(cx);
                    if event.modifiers().shift {
                        page.reload_without_cache();
                    } else {
                        page.reload();
                    }
                }))
            })
            .child(address)
            .when(zoom != 1., |bar| {
                bar.child(
                    chip(t, "page-zoom", format!("{}%", (zoom * 100.).round()))
                        .tooltip(move |window, cx| {
                            Tooltip::new(reset_tip.clone()).build(window, cx)
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page.update(cx, |p, cx| p.set_zoom(1., cx))
                        })),
                )
            })
            .when_some(forced, |bar, (w, h)| {
                bar.child(
                    chip(t, "page-size", format!("{w} × {h}"))
                        .tooltip(|window, cx| {
                            Tooltip::new("Back to fitting the tab").build(window, cx)
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.force(None, cx))),
                )
            })
            .child(
                lit_button(
                    t,
                    "page-size-menu",
                    "icons/monitor-smartphone.svg",
                    "Page size",
                    forced.is_some(),
                )
                .when(self.menu == Some(Menu::Size), |b| b.bg(t.hover))
                .on_click(
                    cx.listener(|this, _, window, cx| this.toggle_menu(Menu::Size, window, cx)),
                ),
            )
            .when(!self.agents, |bar| {
                let tip = if handed {
                    "Stop letting the agent use this page"
                } else {
                    "Let the agent use this page"
                };
                bar.child(
                    lit_button(t, "page-agent", "icons/bot.svg", tip, handed).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.page.update(cx, |p, cx| {
                                let may = !p.agent_may_use();
                                p.set_agent_may_use(may, cx)
                            })
                        }),
                    ),
                )
            })
            .child(
                button(t, "page-more", "icons/ellipsis.svg", "More", true)
                    .when(self.menu == Some(Menu::More), |b| b.bg(t.hover))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle_menu(Menu::More, window, cx)),
                    ),
            )
            .child(
                // The line under the bar while the page loads.
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(-1.))
                    .h(px(2.))
                    .when(loading, |d| d.child(loading_line(t))),
            )
    }

    /// The find box, at the page's top right: the field, which match of how
    /// many, the one before and the next, and closing it.
    fn render_find(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.finding {
            return None;
        }
        let typed = !field::value(&self.find, cx).is_empty();
        let count = match (typed, self.page.read(cx).found()) {
            (false, _) | (true, None) => String::new(),
            (true, Some((_, Some(0)))) => "No results".into(),
            (true, Some((current, Some(total)))) => format!("{} of {total}", current + 1),
            (true, Some((current, None))) => format!("{}", current + 1),
        };
        let found = matches!(self.page.read(cx).found(), Some((_, Some(n)))  if n > 0);
        Some(
            div()
                .absolute()
                .top(px(BAR + 4.))
                .right(px(12.))
                .flex()
                .items_center()
                .gap(px(4.))
                .pl(px(8.))
                .pr(px(4.))
                .py(px(4.))
                .bg(t.raised)
                .border_1()
                .border_color(t.border)
                .rounded(px(6.))
                .shadow_lg()
                .text_size(px(12.5))
                .occlude()
                .child(
                    div()
                        .w(px(200.))
                        .h(px(24.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .bg(t.chrome)
                        .border_1()
                        .border_color(t.accent)
                        .rounded(px(4.))
                        .child(Input::new(&self.find).appearance(false).px_0().flex_1()),
                )
                .child(
                    div()
                        .w(px(70.))
                        .text_center()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(count),
                )
                .child(
                    button(
                        t,
                        "page-find-previous",
                        "icons/chevron-up.svg",
                        "Previous  Shift+Enter",
                        found,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| {
                            this.page.update(cx, |p, _| p.find_step(false))
                        }),
                    ),
                )
                .child(
                    button(
                        t,
                        "page-find-next",
                        "icons/chevron-down.svg",
                        "Next  Enter",
                        found,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| {
                            this.page.update(cx, |p, _| p.find_step(true))
                        }),
                    ),
                )
                .child(
                    button(t, "page-find-close", "icons/close.svg", "Close  Esc", true)
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                )
                .into_any_element(),
        )
    }

    /// A menu's box, under the bar, `right` from the tab's right edge.
    fn menu_box(&self, t: &Theme, right: f32, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .top(px(BAR - 2.))
            .right(px(right))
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
                this.menu = None;
                cx.notify();
            }))
    }

    /// The size menu: fit the tab, a size of a kind of device, one typed, or
    /// the one forced turned.
    fn render_size_menu(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let forced = self.page.read(cx).forced_size();
        let preset = forced.is_some_and(|f| SIZES.iter().any(|(_, s)| *s == f));
        let item = |id: &'static str, label: String, key: Option<String>, checked: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(t.text)
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .child(div().w(px(16.)).flex_none().when(checked, |d| {
                    d.child(icon("icons/check.svg", t.accent).size(px(14.)))
                }))
                .child(div().flex_1().child(label))
                .children(key.map(|k| div().text_size(px(11.)).text_color(t.faint).child(k)))
        };
        let number = |state: &Entity<InputState>| {
            div()
                .w(px(62.))
                .h(px(24.))
                .px(px(6.))
                .flex()
                .items_center()
                .bg(t.chrome)
                .border_1()
                .border_color(t.border)
                .rounded(px(4.))
                .child(Input::new(state).appearance(false).px_0())
        };
        let ids = [
            "page-size-phone",
            "page-size-tablet",
            "page-size-laptop",
            "page-size-desktop",
        ];
        // The size button sits left of ⋯, and of the robot when it shows.
        let right = if self.agents { 36. } else { 66. };
        self.menu_box(t, right, cx)
            .w(px(230.))
            .child(
                item(
                    "page-size-fit",
                    "Fit the tab".into(),
                    None,
                    forced.is_none(),
                )
                .on_click(cx.listener(|this, _, _, cx| this.force(None, cx))),
            )
            .child(rule(t))
            .children(SIZES.iter().zip(ids).map(|((label, (w, h)), id)| {
                let size = (*w, *h);
                item(
                    id,
                    label.to_string(),
                    Some(format!("{w} × {h}")),
                    forced == Some(size),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.force(Some(size), cx)))
            }))
            .child(
                item(
                    "page-size-custom",
                    "Custom".into(),
                    None,
                    forced.is_some() && !preset,
                )
                .on_click(cx.listener(|this, _, _, cx| this.force_custom(cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .pl(px(28.))
                    .pb(px(4.))
                    .text_color(t.muted)
                    .child(number(&self.custom.0))
                    .child("×")
                    .child(number(&self.custom.1)),
            )
            .child(rule(t))
            .child(match forced {
                Some((w, h)) => item("page-size-rotate", "Rotate".into(), None, false)
                    .on_click(cx.listener(move |this, _, _, cx| this.force(Some((h, w)), cx))),
                None => item("page-size-rotate", "Rotate".into(), None, false)
                    .text_color(t.faint)
                    .cursor_default()
                    .hover(|s| s.bg(gpui::transparent_black()).text_color(t.faint)),
            })
            .into_any_element()
    }

    fn render_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.menu? == Menu::Size {
            return Some(self.render_size_menu(t, cx));
        }
        let zoom = self.page.read(cx).zoom();
        let keys = cx.global::<Keys>().clone();
        let item = |id: &'static str, label: &'static str, key: Option<String>| {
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
        let zoom_row = div()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(10.))
            .pr(px(4.))
            .py(px(2.))
            .text_color(t.text)
            .child("Zoom")
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        button(
                            t,
                            "page-zoom-out",
                            "icons/minus.svg",
                            format!("Zoom out  {}", keys.label(Id::ZoomOut)),
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page.update(cx, |p, cx| p.step_zoom(-1, cx))
                        })),
                    )
                    .child(
                        div()
                            .w(px(46.))
                            .text_center()
                            .text_color(t.bright)
                            .child(format!("{}%", (zoom * 100.).round())),
                    )
                    .child(
                        button(
                            t,
                            "page-zoom-in",
                            "icons/plus.svg",
                            format!("Zoom in  {}", keys.label(Id::ZoomIn)),
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.page.update(cx, |p, cx| p.step_zoom(1, cx))
                        })),
                    ),
            );
        let menu = self
            .menu_box(t, 6., cx)
            .w(px(270.))
            .child(
                item("page-find", "Find in page", Some(keys.label(Id::Find)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_find(window, cx))),
            )
            .child(zoom_row)
            .child(rule(t))
            .child(
                item(
                    "page-hard-reload",
                    "Reload, skipping the cache",
                    Some(keys.label(Id::ReloadWithoutCache)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    this.page.read(cx).reload_without_cache();
                    cx.notify();
                })),
            )
            .child(
                item("page-copy", "Copy address", None).on_click(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    let url = this.page.read(cx).url().to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    cx.notify();
                })),
            )
            .child(
                item("page-external", "Open in your browser", None).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu = None;
                        let url = this.page.read(cx).url().to_string();
                        cx.open_url(&url);
                        cx.notify();
                    },
                )),
            );
        let menu = if self.handoff_on(cx) {
            let label = SharedString::from(format!("Sign in through {}", self.handoff_browser()));
            menu.child(
                div()
                    .id("page-handoff")
                    .px(px(10.))
                    .py(px(5.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .text_color(t.text)
                    .hover(|s| s.bg(t.hover).text_color(t.bright))
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        if let Some(plan) = this.page.read(cx).handoff_by_hand() {
                            this.sign_in(plan, true, cx);
                        }
                        cx.notify();
                    })),
            )
        } else {
            menu
        };
        Some(menu.into_any_element())
    }
}

impl PageTab {
    /// Whether the cookie handoff is on for this page.
    fn handoff_on(&self, cx: &App) -> bool {
        !self.agents && cx.try_global::<handoff::Enabled>().is_some_and(|e| e.0)
    }
}

impl Focusable for PageTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.page.read(cx).focus_handle(cx)
    }
}

impl Render for PageTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(url) = self.pending_address.take() {
            self.address
                .update(cx, |s, cx| s.set_value(url, window, cx));
        }
        let t = Theme::get(cx);
        let handed = self.page.read(cx).agent_may_use();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(Self::capture_key))
            .child(self.render_bar(&t, window, cx))
            .children(self.render_strip(&t, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.page.clone())
                    // A page handed to the agent has an accent edge, over
                    // it and taking no clicks.
                    .when(handed, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .border_2()
                                .border_color(t.accent.opacity(0.7)),
                        )
                    }),
            )
            .children(self.render_find(&t, cx))
            .children(self.render_menu(&t, cx))
    }
}

/// An icon from gpui-kit's set, in `color`.
fn icon(path: &'static str, color: Hsla) -> gpui::Svg {
    svg().path(path).size(px(16.)).flex_none().text_color(color)
}

/// One of the bar's buttons: an icon, grayed when it can't be pressed, and
/// its tooltip.
fn button(
    t: &Theme,
    id: &'static str,
    path: &'static str,
    tip: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    let tip = tip.into();
    div()
        .id(id)
        .w(px(28.))
        .h(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .child(icon(path, if enabled { t.text } else { t.faint }))
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
}

/// A button that stays lit in the accent while what it turns on is on.
fn lit_button(
    t: &Theme,
    id: &'static str,
    path: &'static str,
    tip: &'static str,
    lit: bool,
) -> Stateful<Div> {
    if !lit {
        return button(t, id, path, tip, true);
    }
    let (on, hover) = (t.accent.opacity(0.15), t.accent.opacity(0.25));
    div()
        .id(id)
        .w(px(28.))
        .h(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .bg(on)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        .child(icon(path, t.accent))
}

/// A small chip on the bar, for something not at its default.
fn chip(t: &Theme, id: &'static str, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .mr(px(2.))
        .px(px(6.))
        .py(px(1.))
        .border_1()
        .border_color(t.border)
        .rounded(px(4.))
        .text_size(px(12.))
        .text_color(t.muted)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover).text_color(t.bright))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label)
}

fn rule(t: &Theme) -> Div {
    div().h(px(1.)).my(px(4.)).bg(t.border)
}

/// A short accent bar running along under the bar while the page loads.
fn loading_line(t: &Theme) -> impl IntoElement {
    use gpui::{Animation, AnimationExt, relative};
    div()
        .absolute()
        .top_0()
        .h_full()
        .w(relative(0.3))
        .bg(t.accent)
        .with_animation(
            "page-loading",
            Animation::new(std::time::Duration::from_millis(1000)).repeat(),
            |line, delta| line.left(relative(-0.3 + 1.3 * delta)),
        )
}

/// The page's address as the field shows it: none for a blank page.
fn shown_address(url: &str) -> String {
    if url == "about:blank" {
        String::new()
    } else {
        url.to_string()
    }
}

/// What's typed in the address field as a URL to load: as it is with a
/// scheme, else `http://` for this machine and `https://` for anywhere else.
/// No searching: none for text that isn't an address.
fn address_url(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    if typed.contains("://")
        || ["about:", "data:", "file:"]
            .iter()
            .any(|s| typed.starts_with(s))
    {
        return Some(typed.to_string());
    }
    let host = typed
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(typed)
        .to_ascii_lowercase();
    let host = match host.strip_prefix('[') {
        Some(v6) => format!("[{}", v6),
        None => host.rsplit_once(':').map_or(host.clone(), |(h, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) {
                h.to_string()
            } else {
                host.clone()
            }
        }),
    };
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || host.starts_with("127.")
        || host.starts_with("[::1]")
        || host == "0.0.0.0";
    Some(format!(
        "{}://{typed}",
        if local { "http" } else { "https" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gets_a_scheme_by_where_it_is() {
        let url = |t: &str| address_url(t);
        assert_eq!(url("localhost:5173"), Some("http://localhost:5173".into()));
        assert_eq!(url("localhost"), Some("http://localhost".into()));
        assert_eq!(
            url("app.localhost:3000/x"),
            Some("http://app.localhost:3000/x".into())
        );
        assert_eq!(
            url("127.0.0.1:8080/a?b"),
            Some("http://127.0.0.1:8080/a?b".into())
        );
        assert_eq!(url("[::1]:8000"), Some("http://[::1]:8000".into()));
        assert_eq!(url("0.0.0.0:4000"), Some("http://0.0.0.0:4000".into()));
        assert_eq!(url("github.com/a/b"), Some("https://github.com/a/b".into()));
        assert_eq!(
            url("example.com:8443"),
            Some("https://example.com:8443".into())
        );
        assert_eq!(url("  docs.rs  "), Some("https://docs.rs".into()));
    }

    #[test]
    fn an_address_with_a_scheme_is_kept_and_words_are_not_searched() {
        let url = |t: &str| address_url(t);
        assert_eq!(url("http://example.com"), Some("http://example.com".into()));
        assert_eq!(url("file:///tmp/a.html"), Some("file:///tmp/a.html".into()));
        assert_eq!(url("about:blank"), Some("about:blank".into()));
        assert_eq!(url(""), None);
        assert_eq!(url("how to rust"), None);
    }

    #[test]
    fn a_blank_page_shows_no_address() {
        assert_eq!(shown_address("about:blank"), "");
        assert_eq!(shown_address("https://a.b/"), "https://a.b/");
    }
}
