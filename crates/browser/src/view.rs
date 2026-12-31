//! A page: a view in the Ladybird host, drawn as an image of its latest
//! frame, with the mouse, wheel and keys sent to it. Adapted from the third
//! spike's window.

use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
};
use gpui::{
    App, Bounds, ClipboardItem, Context, Corners, DispatchPhase, Entity, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, RenderImage, ScrollDelta, ScrollEvent, SharedString, Task, WeakEntity, Window, canvas,
    div, prelude::FluentBuilder, prelude::*, px, rgb, size,
};

use crate::host::{self, Delivery, Frame, Host};
use crate::passkey;
use crate::protocol::{FromHost, Message, ToHost};
use crate::{install_dir, keys};

const MOUSE_DOWN: u8 = 0;
const MOUSE_UP: u8 = 1;
const MOUSE_MOVE: u8 = 2;
const KEY_DOWN: u8 = 0;
const KEY_UP: u8 = 1;

/// Where an engine's pages keep their cookies and storage.
enum Profile {
    /// In this folder.
    Kept(PathBuf),
    /// Nowhere past the host's end.
    Temporary,
    /// Nowhere: a host that can't start.
    #[cfg(test)]
    Missing,
}

/// The Ladybird host and its pages: started when the first page opens, with
/// one profile for them all, and ended with this.
pub struct Engine {
    profile: Profile,
    host: Option<Arc<Host>>,
    pages: HashMap<u64, WeakEntity<PageView>>,
    next: u64,
    /// Whether pages are told the app is dark (`prefers-color-scheme`).
    dark: bool,
    _router: Option<Task<()>>,
}

impl Engine {
    /// Pages keep their cookies and storage in `profile`.
    pub fn new(profile: PathBuf) -> Self {
        Self::with(Profile::Kept(profile))
    }

    /// Pages share cookies and storage of their own, which go when this
    /// does.
    pub fn temporary() -> Self {
        Self::with(Profile::Temporary)
    }

    fn with(profile: Profile) -> Self {
        Self {
            profile,
            host: None,
            pages: HashMap::new(),
            next: 1,
            dark: false,
            _router: None,
        }
    }

    /// Tells pages, now and later, whether the app is dark.
    pub fn set_dark(&mut self, dark: bool) {
        if self.dark != dark {
            self.dark = dark;
            if let Some(host) = &self.host {
                host.send(color_scheme(dark));
            }
        }
    }

    /// Routes what the host sends to its pages, until it ends.
    fn follow(&mut self, mut rx: mpsc::UnboundedReceiver<Delivery>, cx: &mut Context<Self>) {
        self._router = Some(cx.spawn(async move |this, cx| {
            while let Some(delivery) = rx.next().await {
                if this
                    .update(cx, |engine, cx| engine.route(delivery, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// The host, started if it isn't, with what it says routed to its pages.
    fn host(&mut self, cx: &mut Context<Self>) -> Result<Arc<Host>, String> {
        if let Some(host) = &self.host {
            return Ok(host.clone());
        }
        let profile = match &self.profile {
            Profile::Kept(folder) => {
                std::fs::create_dir_all(folder)
                    .map_err(|e| format!("{}: {e}", folder.display()))?;
                format!("--profile-path={}", folder.display())
            }
            Profile::Temporary => "--temporary-profile".to_string(),
            #[cfg(test)]
            Profile::Missing => return Err("A test's engine has no host.".into()),
        };
        let install = install_dir().ok_or(
            "Ladybird isn't installed: run crates/browser/engine/ladybird/build.py, \
             or point LADYBIRD_DIR at an install",
        )?;
        let (tx, rx) = mpsc::unbounded();
        let host = Host::start(
            &crate::program(&install, "zgx-ladybird-host"),
            &[profile],
            tx,
        )
        .map_err(|e| format!("can't start the Ladybird host: {e}"))?;
        host.send(color_scheme(self.dark));
        self.follow(rx, cx);
        self.host = Some(host.clone());
        Ok(host)
    }

    fn route(&mut self, delivery: Delivery, cx: &mut Context<Self>) {
        let page = |engine: &Self, view: u64| engine.pages.get(&view).and_then(|p| p.upgrade());
        match delivery {
            Delivery::Frame(view) => {
                if let Some(page) = page(self, view) {
                    page.update(cx, |p, cx| p.frame_came(cx));
                }
            }
            Delivery::Gone => {
                // Started again by the next page; the pages open now say so.
                self.host = None;
                self._router = None;
                for page in self.pages.values().filter_map(|p| p.upgrade()) {
                    page.update(cx, |p, cx| p.gone(cx));
                }
            }
            Delivery::Message(FromHost::ClipboardWrite { text, .. }) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text))
            }
            Delivery::Message(FromHost::ClipboardRead { request }) => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default();
                let view = self.pages.keys().next().copied().unwrap_or(0);
                if let Some(host) = &self.host {
                    host.send(
                        Message::new(ToHost::ClipboardData, view)
                            .u64(request)
                            .str(&text)
                            .str(""),
                    );
                }
            }
            Delivery::Message(FromHost::Cookie { request, value }) => {
                // Requests are numbered across pages: the one that asked takes it.
                for page in self.pages.values().filter_map(|p| p.upgrade()) {
                    let value = value.clone();
                    page.update(cx, |p, _| p.cookie_came(request, value));
                }
            }
            Delivery::Message(message) => {
                if let Some(page) = message.view().and_then(|v| page(self, v)) {
                    page.update(cx, |p, cx| p.deliver(message, cx));
                }
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The thread that reads what it says keeps its socket open.
        if let Some(host) = &self.host {
            host.end();
        }
    }
}

/// The message that tells every page the app's color scheme.
fn color_scheme(dark: bool) -> Message {
    Message::new(ToHost::ColorScheme, 0).u8(if dark { 2 } else { 1 })
}

/// What a source's address starts with, before its page's.
const SOURCE: &str = "view-source:";

/// What a page tells the tab it is in.
pub enum PageEvent {
    /// Its title changed.
    Title,
    /// What a bar or its tab shows of it changed: its address, whether it's
    /// loading, whether it can go back or forward, its icon, where a find
    /// is, or whether it's playing sound or muted.
    Changed,
    /// It asked for a new window: a page for this URL. `popup` if it was a
    /// pop-up that could talk to this page, which a page apart can't.
    NewWindow { url: String, popup: bool },
    /// It opened a window that has no address to show it by, as one its
    /// script fills. `NewWindow` follows if it's given one after all.
    WindowUnshown,
    /// It was sent to a sign-in that refuses this browser (Entra's), and was
    /// stopped there: a cookie handoff could get it through.
    SignIn(crate::sign_in::Handoff),
    /// With the handoff on, the page it finished loading was a 404: maybe
    /// one it may see only signed in, so a handoff may be worth offering.
    NotFound,
    /// A right click in it, which it left to the browser: a menu to show
    /// there, in the window.
    ContextMenu(gpui::Point<Pixels>),
    /// It began to load another page, or this one again.
    LoadStarted,
    /// It tried to download something, which pages can't: at this address,
    /// if that alone gets it, as it doesn't for what a script made.
    DownloadRefused { url: Option<String> },
}

/// Cookie requests, numbered across every page: the answer comes to no page
/// in particular.
static NEXT_COOKIE_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub struct PageView {
    id: u64,
    host: Option<Arc<Host>>,
    frame: Arc<Mutex<Frame>>,
    title: crate::title::Title,
    url: SharedString,
    /// Why there's no page: the host couldn't start, or ended.
    error: Option<String>,
    /// The frame to draw: the newest copied, and the only one kept. Off
    /// screen, frames aren't copied (`on_screen`). A frame it replaces is
    /// dropped, and GPUI frees its place in the sprite atlas once it's off
    /// screen, as it does for any image whose last `Arc` is gone.
    image: Option<Arc<RenderImage>>,
    /// Where the page is drawn: its box, or a forced size's place in it;
    /// its box; and the size and scale last asked of the host.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    area: Rc<Cell<Bounds<Pixels>>>,
    asked: Rc<Cell<(u32, u32, f64)>>,
    scale: Rc<Cell<f32>>,
    focus: FocusHandle,
    /// The buttons pressed in the page and not yet released, as Ladybird's
    /// bits: while any is, the page has the mouse, wherever in the window
    /// it goes (`follow_drag`).
    buttons: u8,
    /// The mouse events sent: kind, position, button and buttons held.
    #[cfg(test)]
    mice: Vec<(u8, (f64, f64), u8, u8)>,
    /// A passkey prompt Ladybird asked the app to show.
    prompt: Option<passkey::Prompt>,
    /// Whether the page was last told it's on screen.
    visible: bool,
    /// Whether it's on screen, which a page can be told it is while it
    /// isn't, as the agent's page is while the agent uses it. A frame that
    /// comes while it's off screen goes back to the host uncopied, and
    /// `behind` says so; the newest is copied once it's shown.
    on_screen: bool,
    behind: bool,
    /// How many times the host has said a new frame came.
    frames: u64,
    /// When its page last loaded, and how many frames had come by then.
    loaded: Option<(Instant, u64)>,
    /// Since when it's been hidden.
    hidden_since: Option<Instant>,
    /// Whether something was typed into it since its page last loaded.
    typed: bool,
    /// Evaluations asked of the host and not answered yet, by request.
    evaluations: HashMap<u64, oneshot::Sender<Result<String, String>>>,
    next_evaluation: u64,
    /// Whether its history has a page before and after this one.
    back: bool,
    forward: bool,
    loading: bool,
    favicon: Option<Arc<RenderImage>>,
    /// The link under the pointer, shown in the page's corner.
    hovered: SharedString,
    /// Ladybird's zoom: 1 is 100%.
    zoom: f64,
    /// Whether the user lets the agent use the page, and whether it's
    /// acting there now.
    agent_may_use: bool,
    acting: bool,
    /// What it logged since the agent last read it, while the agent may use
    /// it; the dialog its script waits on; and those closed for the agent.
    console: VecDeque<String>,
    dialog: Option<Dialog>,
    closed_dialogs: Vec<Dialog>,
    /// Whether its sound is muted, through Ladybird's own mute, which the
    /// page can't tell; and whether it's playing sound, muted or not, as
    /// Ladybird hears it, staying true a few seconds after the sound stops.
    muted: bool,
    audible: bool,
    /// The last download refused, until the agent is told of it: its
    /// address, if that alone gets it.
    refused: Option<Option<String>>,
    /// Waiting for the page's next load to finish, and whether it has begun.
    loads: Vec<(bool, oneshot::Sender<()>)>,
    /// Run in each page it loads, before it's shown.
    at_load: Option<&'static str>,
    /// Where it's scrolled to, in CSS pixels, as last asked; and where to
    /// scroll it once it loads, as it was left before a restart.
    scrolled: (f64, f64),
    scroll_to: Option<(f64, f64)>,
    /// Where each page left for its source was scrolled, by its address:
    /// Ladybird forgets it, as the source has a process of its own.
    left_at: HashMap<String, (f64, f64)>,
    scroll_check: Option<Task<()>>,
    /// Whether the window's background covers it, hiding its frames, and
    /// what lifts it at the latest.
    cover: Cover,
    cover_lift: Option<Task<()>>,
    /// A size forced on it, in CSS pixels, in place of fitting its box.
    forced: Option<(u32, u32)>,
    /// Where a find is: the current match from 0, and the count once known.
    found: Option<(u64, Option<u64>)>,
    /// Its navigations, for the page a sign-in was for.
    sign_in: crate::sign_in::Tracker,
    /// Whether to stop it at a sign-in that refuses this browser, and say so
    /// (`PageEvent::SignIn`): the cookie handoff's setting.
    stop_at_sign_in: bool,
    /// Stopped at such a sign-in: until the next navigation begins it shows
    /// the page it was for, and draws nothing of the sign-in's page, its
    /// address or its title. A cell, as going back, forward or elsewhere
    /// ends it too.
    held: std::cell::Cell<bool>,
    /// Cookies asked of the host and not answered yet, by request.
    cookies: HashMap<u64, oneshot::Sender<Option<String>>>,
}

/// The smallest and largest size that can be forced, in CSS pixels.
pub const MIN_FORCED: u32 = 200;
pub const MAX_FORCED: u32 = 4096;

/// The margin around a forced size, in the page's box.
const FORCED_MARGIN: f32 = 28.;

/// Where the page is drawn in its box, `area`, and the device size and pixel
/// ratio to ask of the host. A forced size is laid out at its size, and
/// drawn smaller by asking for fewer device pixels to each CSS pixel: sharp,
/// and a device pixel to each of the screen's still.
fn layout(
    area: Bounds<Pixels>,
    scale: f32,
    forced: Option<(u32, u32)>,
) -> (Bounds<Pixels>, (u32, u32, f64)) {
    let Some((w, h)) = forced else {
        let device = |logical: Pixels| (f32::from(logical) * scale).round().max(1.) as u32;
        let ask = (
            device(area.size.width),
            device(area.size.height),
            scale as f64,
        );
        return (area, ask);
    };
    let (corner, shrink) = fit(area.size, (w, h));
    let shown = size(px(w as f32 * shrink), px(h as f32 * shrink));
    let bounds = Bounds::new(area.origin + corner, shown);
    (bounds, device_size((w, h), scale as f64 * shrink as f64))
}

/// The device size and pixel ratio for a page laid out at `css`, near
/// `ratio`: the page's width and height are its device size over the ratio,
/// rounded down, so each must land in [n, n + 1). One ratio serves both, and
/// below 1 a device pixel is more than a CSS pixel, so it's searched for
/// among the device sizes near `ratio`'s; failing that, never short.
fn device_size((w, h): (u32, u32), ratio: f64) -> (u32, u32, f64) {
    let (w, h) = (w as f64, h as f64);
    // The ratios that put `css` device pixels at `n` CSS pixels.
    let range = |device: f64, n: f64| (device / (n + 1.), device / n);
    let near = |n: f64| {
        let d = (n * ratio).round().max(1.) as u32;
        d.saturating_sub(3).max(1)..=d + 3
    };
    let mut best: Option<(f64, u32, u32, f64)> = None;
    for width in near(w) {
        for height in near(h) {
            let (wl, wh) = range(width as f64, w);
            let (hl, hh) = range(height as f64, h);
            let (low, high) = (wl.max(hl), wh.min(hh));
            if low < high {
                let r = (low + high) / 2.;
                let off = (r - ratio).abs();
                if best.is_none_or(|b| off < b.0) {
                    best = Some((off, width, height, r));
                }
            }
        }
    }
    match best {
        Some((_, width, height, r)) => (width, height, r),
        None => {
            let width = (w * ratio).ceil().max(1.);
            let r = width / (w + 0.01);
            (width as u32, (h * r).ceil().max(1.) as u32, r)
        }
    }
}

fn resize(id: u64, (width, height, ratio): (u32, u32, f64)) -> Message {
    Message::new(ToHost::Resize, id)
        .u32(width)
        .u32(height)
        .f64(ratio)
}

/// Where a forced size goes in a box of `area`: its corner, from the box's,
/// and the scale it's drawn at, smaller when it doesn't fit, never larger.
pub fn fit(area: gpui::Size<Pixels>, forced: (u32, u32)) -> (gpui::Point<Pixels>, f32) {
    let (w, h) = (forced.0.max(1) as f32, forced.1.max(1) as f32);
    let (aw, ah) = (f32::from(area.width), f32::from(area.height));
    let room = |a: f32, n: f32| (a - 2. * FORCED_MARGIN).max(1.) / n;
    let scale = room(aw, w).min(room(ah, h)).min(1.);
    let x = ((aw - w * scale) / 2.).max(0.);
    // A little above the middle, leaving room for the size under it.
    let y = ((ah - h * scale) / 2. - 8.).max(FORCED_MARGIN - 10.);
    (gpui::point(px(x), px(y)), scale)
}

/// How long after the wheel or a key the page is asked where it's scrolled.
const SCROLL_CHECK: Duration = Duration::from_millis(600);

/// The script that answers where a page is scrolled.
const SCROLLED: &str = "JSON.stringify([scrollX, scrollY])";

/// The HTTP status of the page's own load, as a string: empty if Ladybird
/// has no timing for it.
const STATUS: &str =
    r#"String(performance.getEntriesByType("navigation")[0]?.responseStatus ?? "")"#;

/// What a page covered while it loads waits for before it's shown.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cover {
    /// Nothing: its frames are drawn.
    Off,
    /// Its page to load and be scrolled where it was.
    Loading,
    /// A frame newer than the count: drawn after it was scrolled.
    After(u64),
}

/// How long a covered page waits to load before it's shown anyway; and,
/// once scrolled, for a frame that shows it, which a scroll that moved
/// nothing never brings.
const COVER_LOAD: Duration = Duration::from_secs(3);
const COVER_FRAME: Duration = Duration::from_millis(150);

/// The most lines of a page's console kept for the agent between reads.
const CONSOLE_KEPT: usize = 500;

/// A dialog a page put up: an `alert`, a `confirm` or a `prompt`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub kind: &'static str,
    pub text: String,
}

/// The zooms Ctrl+= and Ctrl+- step through, as browsers have them.
const ZOOMS: [f64; 15] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3.,
];

impl EventEmitter<PageEvent> for PageView {}

impl PageView {
    /// A page in `engine`'s host, loading `url`.
    pub fn new(
        engine: &Entity<Engine>,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.entity().downgrade();
        let (id, host) = engine.update(cx, |engine, cx| {
            let id = engine.next;
            engine.next += 1;
            engine.pages.insert(id, this);
            (id, engine.host(cx))
        });
        let (host, error) = match host {
            Ok(host) => (Some(host), None),
            Err(e) => (None, Some(e)),
        };
        if let Some(host) = &host {
            // Made at a size of its own until its box is laid out.
            host.send(
                Message::new(ToHost::CreateView, id)
                    .u32(800)
                    .u32(600)
                    .f64(1.),
            );
            host.send(Message::new(ToHost::Visible, id).u8(1));
            host.send(Message::new(ToHost::LoadUrl, id).str(&url));
        }
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |this, _, _| {
            this.send(Message::new(ToHost::Focus, this.id).u8(1))
        })
        .detach();
        cx.on_blur(&focus, window, |this, _, _| {
            this.send(Message::new(ToHost::Focus, this.id).u8(0))
        })
        .detach();
        let engine = engine.downgrade();
        cx.on_release(move |this, cx| {
            this.send(Message::new(ToHost::CloseView, this.id));
            if let Some(host) = &this.host {
                host.forget(this.id);
            }
            let _ = engine.update(cx, |e, _| e.pages.remove(&this.id));
        })
        .detach();
        Self {
            frame: host.as_ref().map(|h| h.frame(id)).unwrap_or_default(),
            id,
            host,
            title: Default::default(),
            url: url.into(),
            error,
            image: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
            area: Rc::new(Cell::new(Bounds::default())),
            asked: Rc::new(Cell::new((0, 0, 0.))),
            scale: Rc::new(Cell::new(1.)),
            focus,
            buttons: 0,
            #[cfg(test)]
            mice: Vec::new(),
            prompt: None,
            visible: true,
            on_screen: true,
            behind: false,
            frames: 0,
            loaded: None,
            hidden_since: None,
            typed: false,
            evaluations: HashMap::new(),
            next_evaluation: 1,
            back: false,
            forward: false,
            loading: false,
            favicon: None,
            hovered: SharedString::default(),
            zoom: 1.,
            agent_may_use: false,
            acting: false,
            console: VecDeque::new(),
            dialog: None,
            closed_dialogs: Vec::new(),
            muted: false,
            audible: false,
            loads: Vec::new(),
            refused: None,
            at_load: None,
            scrolled: (0., 0.),
            scroll_to: None,
            left_at: HashMap::new(),
            scroll_check: None,
            cover: Cover::Off,
            cover_lift: None,
            forced: None,
            found: None,
            sign_in: Default::default(),
            stop_at_sign_in: false,
            held: std::cell::Cell::new(false),
            cookies: HashMap::new(),
        }
    }

    /// What's shown in place of the page, if something went wrong.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Whether its host ended: it answers nothing more, and only a page made
    /// in its place can load.
    pub fn ended(&self) -> bool {
        self.host.is_none()
    }

    /// The address of the page whose source it shows, while it shows one.
    pub fn source(&self) -> Option<&str> {
        self.url.strip_prefix(SOURCE)
    }

    /// Whether it's a page with a source to view: not a blank one, a source
    /// itself, or one not to be seen, held at a sign-in.
    pub fn has_source(&self) -> bool {
        self.host.is_some()
            && self.error.is_none()
            && !self.held.get()
            && !self.url.is_empty()
            && self.url != "about:blank"
            && self.source().is_none()
    }

    /// Shows its source in its place, if it has one: the next page in its
    /// history, so `back` returns to it.
    pub fn show_source(&mut self, cx: &mut Context<Self>) {
        if !self.has_source() {
            return;
        }
        let page = self.url.to_string();
        let at = self.ask_scrolled();
        self.send(Message::new(ToHost::Source, self.id));
        cx.spawn(async move |this, cx| {
            let at = at.await;
            let _ = this.update(cx, |p, _| p.left_at.insert(page, at));
        })
        .detach();
    }

    /// Finds `query` in the page, through Ladybird's own find, and shows
    /// the first match; an empty one ends the find.
    pub fn find(&mut self, query: &str, match_case: bool, cx: &mut Context<Self>) {
        if query.is_empty() {
            return self.end_find(cx);
        }
        self.send(
            Message::new(ToHost::Find, self.id)
                .u8(0)
                .u8(match_case as u8)
                .str(query),
        );
    }

    /// The next match, or the one before, going round.
    pub fn find_step(&mut self, forward: bool) {
        self.send(Message::new(ToHost::Find, self.id).u8(if forward { 1 } else { 2 }));
    }

    /// Ends the find, taking its highlights away.
    pub fn end_find(&mut self, cx: &mut Context<Self>) {
        self.send(Message::new(ToHost::Find, self.id).u8(3));
        if self.found.take().is_some() {
            cx.emit(PageEvent::Changed);
        }
    }

    /// Where the find is: the current match from 0, and the count once
    /// Ladybird knows it; none before an answer.
    pub fn found(&self) -> Option<(u64, Option<u64>)> {
        self.found
    }

    /// The box it was last drawn in, and the window's scale; none if it
    /// never was.
    pub fn drawn_in(&self) -> Option<(gpui::Size<Pixels>, f32)> {
        let area = self.area.get().size;
        (area.width > px(0.)).then(|| (area, self.scale.get()))
    }

    /// Lays out a page never drawn as in a box of that size, so one the
    /// agent works in with its tab not shown yet looks as it will in it.
    pub fn lay_out_in(&mut self, (area, scale): (gpui::Size<Pixels>, f32)) {
        if self.drawn_in().is_some() || self.forced.is_some() {
            return;
        }
        let area = Bounds::new(gpui::point(px(0.), px(0.)), area);
        self.area.set(area);
        self.scale.set(scale);
        let (bounds, ask) = layout(area, scale, None);
        self.bounds.set(bounds);
        self.asked.set(ask);
        self.send(resize(self.id, ask));
    }

    /// The size forced on it, in CSS pixels; none while it fits its box.
    pub fn forced_size(&self) -> Option<(u32, u32)> {
        self.forced
    }

    /// Forces a size on it, laid out at that size and drawn smaller when it
    /// doesn't fit; none to fit its box again.
    pub fn set_forced_size(&mut self, size: Option<(u32, u32)>, cx: &mut Context<Self>) {
        let size = size.map(|(w, h)| {
            (
                w.clamp(MIN_FORCED, MAX_FORCED),
                h.clamp(MIN_FORCED, MAX_FORCED),
            )
        });
        if size != self.forced {
            self.forced = size;
            // At once, from the box it was last drawn in, so a page not on
            // screen, such as the agent's while another tab is shown, takes
            // the size too.
            // A page never drawn, such as the agent's before its tab was
            // shown, has no box yet: at the size asked, at full scale.
            let mut area = self.area.get();
            if let (Some((w, h)), true) = (size, area.size.width <= px(0.)) {
                let room = 2. * FORCED_MARGIN + 1.;
                area = Bounds::new(
                    gpui::point(px(0.), px(0.)),
                    gpui::size(px(w as f32 + room), px(h as f32 + room)),
                );
            }
            if area.size.width > px(0.) {
                let (bounds, ask) = layout(area, self.scale.get(), size);
                self.bounds.set(bounds);
                if self.asked.get() != ask {
                    self.asked.set(ask);
                    self.send(resize(self.id, ask));
                }
            }
            cx.emit(PageEvent::Changed);
            cx.notify();
        }
    }

    /// The size the page is laid out at, in CSS pixels before its zoom, once
    /// a frame of that size has come; none before.
    pub fn laid_out(&self) -> Option<(u32, u32)> {
        let (width, height, ratio) = self.asked.get();
        // The newest frame's, copied or not: off screen, frames aren't.
        let frame = self.frame.lock().unwrap();
        let (_, store) = frame.front.as_ref()?;
        let fits = store.width == width && store.height == height;
        (fits && ratio > 0.).then(|| {
            let css = |d: u32| (d as f64 / ratio).floor() as u32;
            (css(width), css(height))
        })
    }

    /// The scale a forced size is drawn at in its tab: 1 when it fits.
    pub fn drawn_at(&self) -> f32 {
        match self.forced {
            Some((w, _)) => f32::from(self.bounds.get().size.width) / w as f32,
            None => 1.,
        }
    }

    /// Puts back how the user left it before a restart: its zoom, its forced
    /// size, whether the agent may use it, whether it's muted, and, once it
    /// loads, where it was scrolled. `title` is its last, empty if it had
    /// none, until it gives its own.
    #[allow(clippy::too_many_arguments)] // each a part of what's kept
    pub fn restore(
        &mut self,
        title: &str,
        zoom: f64,
        scrolled: Option<(f64, f64)>,
        forced: Option<(u32, u32)>,
        agent_may_use: bool,
        muted: bool,
        cx: &mut Context<Self>,
    ) {
        let url = self.page_url().to_string();
        self.title.restore(title, &url);
        self.set_zoom(zoom, cx);
        self.set_forced_size(forced, cx);
        self.set_agent_may_use(agent_may_use, cx);
        self.set_muted(muted, cx);
        self.scroll_to = scrolled.filter(|s| *s != (0., 0.));
    }

    /// Where it's scrolled to, in CSS pixels, as last asked.
    pub fn scrolled(&self) -> (f64, f64) {
        self.scroll_to.unwrap_or(self.scrolled)
    }

    /// Where it's scrolled to, asked of the page now rather than as last
    /// asked, for a page about to be dropped: what the wheel moved in the
    /// last moment included. Until its page has loaded and been scrolled
    /// where it was, or with no host, it's where it was to go.
    pub fn ask_scrolled(&mut self) -> impl Future<Output = (f64, f64)> + use<> {
        let known = self.scrolled();
        let settled = self.scroll_to.is_none() && self.cover == Cover::Off;
        let answer = (settled && self.host.is_some()).then(|| self.evaluate(SCROLLED));
        async move {
            let json = match answer {
                Some(rx) => rx.await.ok().and_then(Result::ok),
                None => None,
            };
            match json.and_then(|j| serde_json::from_str::<[f64; 2]>(&j).ok()) {
                Some([x, y]) => (x, y),
                None => known,
            }
        }
    }

    /// Covers it with the window's background until its page has loaded
    /// and been scrolled to `scroll_to`, so neither the engine's blank
    /// frames before the page's own colors apply nor a jump from the top
    /// are seen: for a page made again in place of one dropped.
    pub fn cover_until_loaded(&mut self, scroll_to: Option<(f64, f64)>, cx: &mut Context<Self>) {
        self.scroll_to = scroll_to.filter(|s| *s != (0., 0.));
        self.cover = Cover::Loading;
        self.lift_cover_in(COVER_LOAD, cx);
        cx.notify();
    }

    /// Whether the window's background covers it, hiding its frames.
    pub fn covered(&self) -> bool {
        self.cover != Cover::Off
    }

    fn lift_cover_in(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.cover_lift = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |p, cx| p.lift_cover(cx));
        }));
    }

    fn lift_cover(&mut self, cx: &mut Context<Self>) {
        if self.cover != Cover::Off {
            self.cover = Cover::Off;
            self.cover_lift = None;
            cx.notify();
        }
    }

    /// Covered, its page loaded and scrolled where it was: shown with the
    /// second frame after, or soon if it doesn't come. The first can have
    /// been drawn before the scroll, and been on its way as it was made;
    /// with none on its way, the first is the last a still page sends.
    fn scrolled_under_cover(&mut self, cx: &mut Context<Self>) {
        if self.cover == Cover::Loading {
            self.cover = Cover::After(self.frames + 1);
            self.lift_cover_in(COVER_FRAME, cx);
        }
    }

    /// Asks the page where it's scrolled, a moment after the wheel, a key or
    /// the agent moved it, so a burst asks once.
    pub fn check_scroll_soon(&mut self, cx: &mut Context<Self>) {
        if self.scroll_check.is_some() || self.host.is_none() {
            return;
        }
        self.scroll_check = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SCROLL_CHECK).await;
            let answer = this.update(cx, |p, _| p.evaluate(SCROLLED));
            let json = match answer {
                Ok(rx) => rx.await.ok().and_then(Result::ok),
                Err(_) => return,
            };
            let _ = this.update(cx, |p, cx| {
                p.scroll_check = None;
                let at = json.and_then(|j| serde_json::from_str::<[f64; 2]>(&j).ok());
                if let Some([x, y]) = at
                    && (x, y) != p.scrolled
                {
                    p.scrolled = (x, y);
                    cx.emit(PageEvent::Changed);
                }
            });
        }));
    }

    /// Whether the user lets the agent click, type and look in the page.
    pub fn agent_may_use(&self) -> bool {
        self.agent_may_use
    }

    pub fn set_agent_may_use(&mut self, may: bool, cx: &mut Context<Self>) {
        if self.agent_may_use != may {
            self.agent_may_use = may;
            self.send(Message::new(ToHost::Console, self.id).u8(may as u8));
            if !may {
                self.console.clear();
                self.closed_dialogs.clear();
            }
            self.close_dialog();
            cx.emit(PageEvent::Changed);
            cx.notify();
        }
    }

    /// Whether the page's sound is muted.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Mutes or unmutes the page's sound. The page goes on playing, and
    /// isn't told: Ladybird leaves it out of what it plays.
    pub fn set_muted(&mut self, muted: bool, cx: &mut Context<Self>) {
        if self.muted != muted {
            self.muted = muted;
            self.send(Message::new(ToHost::Mute, self.id).u8(muted as u8));
            cx.emit(PageEvent::Changed);
            cx.notify();
        }
    }

    /// Whether the page is playing sound, muted or not, as Ladybird hears
    /// it: true until a few seconds after the sound stops.
    pub fn audible(&self) -> bool {
        self.audible
    }

    /// Whether the agent is acting in the page now.
    pub fn acting(&self) -> bool {
        self.acting
    }

    pub fn set_acting(&mut self, acting: bool, cx: &mut Context<Self>) {
        if self.acting != acting {
            self.acting = acting;
            cx.emit(PageEvent::Changed);
            cx.notify();
        }
    }

    /// Answered when the next navigation to begin finishes loading, so not
    /// by one under way; dropped unanswered if its host ends first.
    pub fn next_load(&mut self) -> oneshot::Receiver<()> {
        let (tx, rx) = oneshot::channel();
        self.loads.push((false, tx));
        rx
    }

    /// Runs `script` in each page it loads from now on, once loaded and,
    /// while covered, before it's shown.
    pub fn at_load(&mut self, script: &'static str) {
        self.at_load = Some(script);
    }

    /// A left click at `(x, y)` in the page's device pixels, as the mouse
    /// would make it.
    pub fn click_at(&mut self, x: f64, y: f64) {
        let modifiers = gpui::Modifiers::default();
        let at = |kind: u8, button: u8, buttons: u8, clicks: u8| {
            Message::new(ToHost::Mouse, self.id)
                .u8(kind)
                .f64(x)
                .f64(y)
                .u8(button)
                .u8(buttons)
                .u8(keys::modifiers(&modifiers))
                .u8(clicks)
        };
        self.send(at(MOUSE_MOVE, 0, 0, 0));
        self.send(at(MOUSE_DOWN, 1, 1, 1));
        self.send(at(MOUSE_UP, 1, 0, 1));
    }

    /// Types `text` as keys, one character at a time; `\n` is Enter.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let keystroke = match c {
                '\n' => gpui::Keystroke::parse("enter").expect("a key"),
                c => gpui::Keystroke {
                    modifiers: gpui::Modifiers::default(),
                    key: c.to_lowercase().to_string(),
                    key_char: Some(c.to_string()),
                },
            };
            let (code, character) = keys::code(&keystroke);
            let key = |kind: u8, character: u32| {
                Message::new(ToHost::Key, self.id)
                    .u8(kind)
                    .u32(code)
                    .u8(0)
                    .u32(character)
                    .u8(0)
            };
            self.send(key(KEY_DOWN, character));
            self.send(key(KEY_UP, 0));
        }
        self.typed = true;
    }

    /// What the page logged since this was last asked, while the agent may
    /// use it: from before too, as far back as Ladybird keeps it.
    pub fn take_console(&mut self) -> Vec<String> {
        self.console.drain(..).collect()
    }

    /// The dialogs closed since this was last asked, while the agent may
    /// use the page.
    pub fn take_dialogs(&mut self) -> Vec<Dialog> {
        std::mem::take(&mut self.closed_dialogs)
    }

    /// Closes the page's open dialog, if the agent may use the page, so its
    /// script goes on: OK for an `alert`, Cancel for the others, as nobody
    /// was asked.
    fn close_dialog(&mut self) {
        if !self.agent_may_use {
            return;
        }
        if let Some(dialog) = self.dialog.take() {
            let ok = dialog.kind == "alert";
            self.send(Message::new(ToHost::DialogAnswer, self.id).u8(ok as u8));
            self.closed_dialogs.push(dialog);
        }
    }

    /// The newest frame, as RGBA pixels: its width, height and bytes.
    pub fn frame_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        // Off screen, the newest may not have been copied.
        let newest = if self.behind {
            let front = self.frame.lock().unwrap().front.clone();
            front.map(|(_, store)| Arc::new(bgra_image(&store)))
        } else {
            None
        };
        let image = newest.as_ref().or(self.image.as_ref())?;
        let size = image.size(0);
        let mut bytes = image.as_bytes(0)?.to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Some((size.width.0 as u32, size.height.0 as u32, bytes))
    }

    /// Whether its history has a page before this one.
    pub fn can_go_back(&self) -> bool {
        self.back
    }

    /// Whether its history has a page after this one.
    pub fn can_go_forward(&self) -> bool {
        self.forward
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    /// The page's icon, once it has one.
    pub fn favicon(&self) -> Option<Arc<RenderImage>> {
        self.favicon.clone()
    }

    pub fn back(&self) {
        self.held.set(false);
        self.send(Message::new(ToHost::Traverse, self.id).i32(-1));
    }

    pub fn forward(&self) {
        self.held.set(false);
        self.send(Message::new(ToHost::Traverse, self.id).i32(1));
    }

    pub fn reload(&self) {
        // Held at a sign-in, Ladybird's page is the sign-in: the page it was
        // for is the one to load again.
        if self.held.get() {
            return self.load(&self.url);
        }
        self.send(Message::new(ToHost::Reload, self.id));
    }

    /// Reloads it, fetching everything again rather than from the cache.
    pub fn reload_without_cache(&self) {
        self.send(Message::new(ToHost::ReloadIgnoringCache, self.id));
    }

    pub fn stop(&self) {
        self.send(Message::new(ToHost::Stop, self.id));
    }

    /// The zoom: 1 is 100%.
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f64, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]);
        if zoom != self.zoom {
            self.zoom = zoom;
            self.send(Message::new(ToHost::Zoom, self.id).f64(zoom));
            cx.emit(PageEvent::Changed);
            cx.notify();
        }
    }

    /// The next zoom in or out from this one; `steps` is 1 or -1.
    pub fn step_zoom(&mut self, steps: i32, cx: &mut Context<Self>) {
        let next = if steps > 0 {
            ZOOMS.iter().find(|z| **z > self.zoom + 0.001)
        } else {
            ZOOMS.iter().rev().find(|z| **z < self.zoom - 0.001)
        };
        if let Some(zoom) = next {
            self.set_zoom(*zoom, cx);
        }
    }

    /// Tells the page whether it's on screen. A hidden page stays loaded, and
    /// Ladybird treats it as a hidden document: `visibilityState` says so,
    /// and its timers and drawing slow.
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.hidden_since = (!visible).then(Instant::now);
            self.send(Message::new(ToHost::Visible, self.id).u8(visible as u8));
        }
    }

    /// Whether it's on screen, apart from what the page is told: off screen,
    /// its frames aren't copied, which for a page that draws all the time
    /// is a tenth of a core or more.
    pub fn set_on_screen(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.on_screen != on {
            self.on_screen = on;
            if on && self.behind {
                self.take_frame(cx);
            }
        }
    }

    /// Whether the page was last told it's on screen.
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// How many times a new frame has come: a higher count, a newer frame.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Whether its newest frame shows it as it is: at the size it's laid out
    /// at, and drawn since its page loaded. The first frame after can have
    /// been on its way as it did, and a still page may send no second, so
    /// it's taken after a while.
    pub fn drawn(&self) -> bool {
        let loaded = (self.loaded)
            .is_none_or(|(at, frames)| self.frames > frames + 1 || at.elapsed() > COVER_FRAME);
        loaded && (self.asked.get().0 == 0 || self.laid_out().is_some())
    }

    fn frame_came(&mut self, cx: &mut Context<Self>) {
        self.frames += 1;
        if let Cover::After(n) = self.cover
            && self.frames > n
        {
            self.lift_cover(cx);
        }
        self.take_frame(cx);
    }

    /// How long it's been hidden; `None` while it's on screen.
    pub fn hidden_for(&self) -> Option<Duration> {
        self.hidden_since.map(|since| since.elapsed())
    }

    /// Whether something was typed or pasted into it since its page last
    /// loaded, which a reload would lose.
    pub fn typed(&self) -> bool {
        self.typed
    }

    /// The page's URL, as it last said.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The address to load the page by again elsewhere: of a source, its
    /// page's, as the source is only in this page's history.
    pub fn page_url(&self) -> &str {
        self.source().unwrap_or(&self.url)
    }

    /// The title of the page at its address, as last known: while it loads
    /// again, the one it had. Empty before it has one.
    pub fn title(&self) -> &str {
        self.title.at(self.page_url())
    }

    /// Runs `script` in the page.
    pub fn run_script(&self, script: &str) {
        self.send(Message::new(ToHost::RunScript, self.id).str(script));
    }

    /// Evaluates `script`, an expression, in the page, as its console
    /// would, for the string it gives; an error if it gives anything else,
    /// or throws. Its answer is dropped, unanswered, if the host ends first.
    pub fn evaluate(&mut self, script: &str) -> oneshot::Receiver<Result<String, String>> {
        let (tx, rx) = oneshot::channel();
        if self.host.is_none() {
            let _ = tx.send(Err("The page's browser isn't running.".into()));
            return rx;
        }
        let request = self.next_evaluation;
        self.next_evaluation += 1;
        self.evaluations.insert(request, tx);
        self.send(
            Message::new(ToHost::Evaluate, self.id)
                .u64(request)
                .str(script),
        );
        rx
    }

    /// The last download refused since this was last asked, for the agent:
    /// its address, if that alone gets it.
    pub fn take_refused_download(&mut self) -> Option<Option<String>> {
        self.refused.take()
    }

    /// What `take_refused_download` has to give, left there.
    pub fn refused_download(&self) -> Option<&Option<String>> {
        self.refused.as_ref()
    }

    pub fn load(&self, url: &str) {
        self.held.set(false);
        // The address of the source shown, which Ladybird can't load: it's in
        // the history as a page of its own.
        if self.source().is_some() && self.url == url {
            return self.reload();
        }
        self.title.sent(self.page_url(), url);
        self.send(Message::new(ToHost::LoadUrl, self.id).str(url));
    }

    /// Whether the page stops at a sign-in that refuses this browser, and
    /// says so with `PageEvent::SignIn`.
    pub fn set_stop_at_sign_in(&mut self, stop: bool) {
        self.stop_at_sign_in = stop;
    }

    /// Asks the page its status, to say `NotFound` if it's a 404 and the
    /// page is still the one finished when it answers.
    fn offer_on_not_found(&mut self, cx: &mut Context<Self>) {
        let on_web =
            url::Url::parse(&self.url).is_ok_and(|u| matches!(u.scheme(), "https" | "http"));
        if !on_web {
            return;
        }
        let finished = self.url.clone();
        let status = self.evaluate(STATUS);
        cx.spawn(async move |this, cx| {
            if status.await.ok().and_then(Result::ok).as_deref() != Some("404") {
                return;
            }
            let _ = this.update(cx, |p, cx| {
                if p.url == finished && !p.held.get() {
                    cx.emit(PageEvent::NotFound);
                }
            });
        })
        .detach();
    }

    /// A handoff for the site on screen, started by hand.
    pub fn handoff_by_hand(&self) -> Option<crate::sign_in::Handoff> {
        self.sign_in.by_hand(&self.url)
    }

    /// Gives the jar every page uses these cookies: each one's URL and its
    /// `Set-Cookie` line. They're set in order, before anything sent after.
    pub fn set_cookies(&self, cookies: &[(String, String)]) {
        let mut message = Message::new(ToHost::SetCookies, self.id).u32(cookies.len() as u32);
        for (url, line) in cookies {
            message = message.str(url).str(line);
        }
        self.send(message);
    }

    /// The value of the cookie `name` that a request to `url` carries, if the
    /// jar has one. Dropped, unanswered, if the host ends first.
    pub fn get_cookie(&mut self, url: &str, name: &str) -> oneshot::Receiver<Option<String>> {
        let (tx, rx) = oneshot::channel();
        if self.host.is_none() {
            let _ = tx.send(None);
            return rx;
        }
        let request = NEXT_COOKIE_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.cookies.insert(request, tx);
        self.send(
            Message::new(ToHost::GetCookie, self.id)
                .u64(request)
                .str(url)
                .str(name),
        );
        rx
    }

    fn cookie_came(&mut self, request: u64, value: Option<String>) {
        if let Some(tx) = self.cookies.remove(&request) {
            let _ = tx.send(value);
        }
    }

    fn send(&self, message: Message) {
        if let Some(host) = &self.host {
            host.send(message);
        }
    }

    fn gone(&mut self, cx: &mut Context<Self>) {
        self.host = None;
        self.loading = false;
        self.evaluations.clear();
        self.cookies.clear();
        self.error = Some("The browser's host process ended. Open the page again.".into());
        cx.notify();
    }

    fn deliver(&mut self, message: FromHost, cx: &mut Context<Self>) {
        match message {
            FromHost::Title { .. } if self.held.get() => {}
            FromHost::Title { title, .. } => {
                let url = self.page_url().to_string();
                self.title.said(title, &url);
                cx.emit(PageEvent::Title);
                cx.notify();
            }
            FromHost::LoadStart { url, .. } => {
                // A page left takes its dialog with it.
                self.dialog = None;
                for load in &mut self.loads {
                    load.0 = true;
                }
                self.title.load_started();
                self.sign_in.load_start(&url);
                if self.held.replace(false) {
                    cx.notify();
                }
            }
            FromHost::Url { .. } if self.held.get() => {}
            FromHost::Url { url, .. } => {
                let handoff = self.sign_in.committed(&url);
                if let Some(handoff) = handoff.filter(|_| self.stop_at_sign_in) {
                    // Entra has had the request and refused it: nothing more
                    // of its page is wanted, and the page it was for is shown
                    // while the handoff runs.
                    self.send(Message::new(ToHost::Stop, self.id));
                    self.held.set(true);
                    self.url = handoff.wanted.clone().into();
                    cx.emit(PageEvent::SignIn(handoff));
                    cx.emit(PageEvent::Title);
                } else {
                    // Back at the page from its source.
                    if self.source() == Some(url.as_str()) {
                        let at = self.left_at.get(&url).copied();
                        self.scroll_to = at.filter(|s| *s != (0., 0.));
                    }
                    self.url = url.into();
                    let url = self.page_url().to_string();
                    self.title.moved(&url);
                }
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            FromHost::Loading { loading, .. } => {
                self.loading = loading;
                match loading {
                    true => cx.emit(PageEvent::LoadStarted),
                    false => self.title.load_ended(),
                }
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            FromHost::History { back, forward, .. } => {
                (self.back, self.forward) = (back, forward);
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            FromHost::Favicon { image, .. } => {
                let image = image.map(|(width, height, pitch, format, _, bytes)| {
                    Arc::new(bgra(width, height, pitch, format, &bytes))
                });
                self.favicon = image;
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            FromHost::LinkHovered { url, .. } => {
                self.hovered = url.into();
                cx.notify();
            }
            FromHost::Audible { audible, .. } => {
                self.audible = audible;
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            FromHost::Found { current, total, .. } => {
                self.found = Some((current, total));
                cx.emit(PageEvent::Changed);
            }
            FromHost::Evaluated {
                request, result, ..
            } => {
                if let Some(tx) = self.evaluations.remove(&request) {
                    let _ = tx.send(result);
                }
            }
            FromHost::LoadFinished { url, .. } => {
                // Held at a sign-in, the page finished is the sign-in's.
                if !self.held.get() {
                    self.url = url.into();
                }
                self.typed = false;
                self.loaded = Some((Instant::now(), self.frames));
                // Ladybird can take a zoom kept for the site in its place.
                if self.zoom != 1. {
                    self.send(Message::new(ToHost::Zoom, self.id).f64(self.zoom));
                }
                if let Some(script) = self.at_load {
                    self.run_script(script);
                }
                if self.stop_at_sign_in && !self.held.get() {
                    self.offer_on_not_found(cx);
                }
                // A new page starts at the top, or where it was left, as
                // near as it now goes: a covered one is shown once there.
                self.scrolled = (0., 0.);
                match self.scroll_to.take() {
                    Some((x, y)) => {
                        self.scrolled = (x, y);
                        let answer = self.evaluate(&format!("(scrollTo({x}, {y}), {SCROLLED})"));
                        cx.spawn(async move |this, cx| {
                            let json = answer.await.ok().and_then(Result::ok);
                            let at = json.and_then(|j| serde_json::from_str::<[f64; 2]>(&j).ok());
                            let _ = this.update(cx, |p, cx| {
                                if let Some([x, y]) = at {
                                    p.scrolled = (x, y);
                                }
                                p.scrolled_under_cover(cx);
                            });
                        })
                        .detach();
                    }
                    None => self.scrolled_under_cover(cx),
                }
                for (_, load) in self.loads.extract_if(.., |(started, _)| *started) {
                    let _ = load.send(());
                }
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            FromHost::NewWindow { url, popup, .. } => cx.emit(PageEvent::NewWindow { url, popup }),
            FromHost::WindowUnshown { .. } => cx.emit(PageEvent::WindowUnshown),
            // Covered or held, what was clicked isn't what's seen.
            FromHost::ContextMenu { .. } if self.covered() || self.held.get() => {}
            FromHost::ContextMenu { at, .. } => cx.emit(PageEvent::ContextMenu(self.in_window(at))),
            FromHost::DownloadRefused { url, .. } => {
                self.refused = Some(url.clone());
                cx.emit(PageEvent::DownloadRefused { url });
            }
            // One on its way as the page was taken back isn't kept.
            FromHost::Console { level, values, .. } if self.agent_may_use => {
                if self.console.len() == CONSOLE_KEPT {
                    self.console.pop_front();
                }
                self.console
                    .push_back(crate::console::line(&level, &values));
            }
            FromHost::Dialog { kind, text, .. } => {
                let kind = match kind {
                    0 => "alert",
                    1 => "confirm",
                    _ => "prompt",
                };
                self.dialog = Some(Dialog { kind, text });
                self.close_dialog();
            }
            FromHost::Crashed { reason, .. } => {
                self.error = Some(format!("The page's process ended ({reason})."));
                cx.notify();
            }
            FromHost::PasskeyChoice {
                request,
                kind,
                rp_id,
                options,
                ..
            } => self.show_prompt(passkey::Prompt::choice(request, kind, &rp_id, options), cx),
            FromHost::Pin {
                request,
                reason,
                rp_id,
                ..
            } => self.show_prompt(passkey::Prompt::pin(request, reason, &rp_id), cx),
            FromHost::SecurityKeyPrompt {
                request,
                kind,
                rp_id,
                ..
            } => self.show_prompt(passkey::Prompt::security_key(request, kind, &rp_id), cx),
            FromHost::PasskeyMessage { message, rp_id, .. } => {
                self.show_prompt(passkey::Prompt::message(message, &rp_id), cx)
            }
            FromHost::PasskeyDismiss { .. }
                if self.prompt.as_ref().is_some_and(|p| p.is_question()) =>
            {
                self.prompt = None;
                cx.notify();
            }
            _ => {}
        }
    }

    /// Copies the newest frame out of shared memory into an image GPUI can
    /// draw, and gives the store back to the host; off screen, gives it back
    /// uncopied.
    fn take_frame(&mut self, cx: &mut Context<Self>) {
        let (store_id, image) = {
            let mut frame = self.frame.lock().unwrap();
            frame.told = false;
            frame.damage = None;
            let Some((store_id, store)) = frame.front.clone() else {
                return;
            };
            (store_id, self.on_screen.then(|| bgra_image(&store)))
        };
        self.send(Message::new(ToHost::Done, self.id).i32(store_id));
        self.behind = image.is_none();
        let Some(image) = image else {
            return;
        };
        self.image = Some(Arc::new(image));
        cx.notify();
    }

    /// A point in the window as a point in the page, in device pixels.
    fn local(&self, position: gpui::Point<Pixels>) -> (f64, f64) {
        let origin = self.bounds.get().origin;
        let scale = self.scale.get() as f64;
        (
            f64::from(position.x - origin.x) * scale,
            f64::from(position.y - origin.y) * scale,
        )
    }

    /// A point in the page, in device pixels, as one in the window: what
    /// `local` undoes.
    fn in_window(&self, (x, y): (i32, i32)) -> gpui::Point<Pixels> {
        let scale = self.scale.get();
        self.bounds.get().origin + gpui::point(px(x as f32 / scale), px(y as f32 / scale))
    }

    fn mouse(
        &mut self,
        kind: u8,
        position: gpui::Point<Pixels>,
        button: u8,
        modifiers: &gpui::Modifiers,
        clicks: u8,
    ) {
        let (x, y) = self.local(position);
        #[cfg(test)]
        self.mice.push((kind, (x, y), button, self.buttons));
        self.send(
            Message::new(ToHost::Mouse, self.id)
                .u8(kind)
                .f64(x)
                .f64(y)
                .u8(button)
                .u8(self.buttons)
                .u8(keys::modifiers(modifiers))
                .u8(clicks),
        );
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let bit = button_bit(event.button);
        self.buttons |= bit;
        self.mouse(
            MOUSE_DOWN,
            event.position,
            bit,
            &event.modifiers,
            event.click_count as u8,
        );
    }

    /// A button released anywhere in the window. Only one pressed in the
    /// page comes up in it, and once.
    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let bit = button_bit(event.button);
        if self.buttons & bit == 0 {
            return;
        }
        self.buttons &= !bit;
        self.mouse(
            MOUSE_UP,
            event.position,
            bit,
            &event.modifiers,
            event.click_count as u8,
        );
    }

    /// The pointer moving over the page with no button pressed in it: with
    /// one, `drag_move` has it.
    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        if self.buttons == 0 {
            self.mouse(MOUSE_MOVE, event.position, 0, &event.modifiers, 0);
        }
    }

    /// The pointer moving anywhere in the window while a button pressed in
    /// the page is held: Ladybird gets it outside the page's box too, so a
    /// selection follows it there. With no button held now, the release
    /// came where the window didn't hear it, outside it or after another
    /// app took the pointer, and the drag ends here.
    fn drag_move(&mut self, event: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        if event.pressed_button.is_some() {
            self.mouse(MOUSE_MOVE, event.position, 0, &event.modifiers, 0);
            return;
        }
        for bit in [1, 2, 4, 8, 16] {
            if self.buttons & bit != 0 {
                self.buttons &= !bit;
                self.mouse(MOUSE_UP, event.position, bit, &event.modifiers, 1);
            }
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.check_scroll_soon(cx);
        let (x, y) = self.local(event.position);
        let scale = window.scale_factor() as f64;
        // GPUI's deltas are positive away from the user; Ladybird's toward.
        let (dx, dy, precise) = match event.delta {
            ScrollDelta::Pixels(p) => (-f64::from(p.x) * scale, -f64::from(p.y) * scale, 1),
            ScrollDelta::Lines(l) => (-l.x as f64 * 40. * scale, -l.y as f64 * 40. * scale, 0),
        };
        self.send(
            Message::new(ToHost::Wheel, self.id)
                .f64(x)
                .f64(y)
                .f64(dx)
                .f64(dy)
                .u8(precise)
                .u8(keys::modifiers(&event.modifiers)),
        );
    }

    fn show_prompt(&mut self, prompt: passkey::Prompt, cx: &mut Context<Self>) {
        self.prompt = Some(prompt);
        cx.notify();
    }

    fn prompt_outcome(&mut self, outcome: passkey::Outcome, cx: &mut Context<Self>) {
        if let passkey::Outcome::Close(answer) = outcome {
            self.prompt = None;
            if let Some(answer) = answer {
                self.send(answer);
            }
        }
        cx.notify();
    }

    /// The link under the pointer, in the page's bottom-left corner, as
    /// browsers show it.
    /// A forced size, and the scale it's drawn at when smaller, under it.
    fn render_forced_size(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (w, h) = self.forced?;
        let shrink = self.drawn_at();
        let mut label = format!("{w} × {h}");
        if shrink < 0.995 {
            label.push_str(&format!(" · drawn at {}%", (shrink * 100.).round()));
        }
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(6.))
                .flex()
                .justify_center()
                .text_size(px(12.))
                .text_color(Palette::get(cx).text.opacity(0.6))
                .child(label)
                .into_any_element(),
        )
    }

    fn render_hovered(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.hovered.is_empty() {
            return None;
        }
        let p = Palette::get(cx);
        Some(
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .max_w(gpui::relative(0.6))
                .px_2()
                .py(px(2.))
                .bg(p.raised)
                .border_t_1()
                .border_r_1()
                .border_color(p.border)
                .rounded_tr_md()
                .text_size(px(12.))
                .text_color(p.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(self.hovered.clone())
                .into_any_element(),
        )
    }

    fn render_prompt(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let prompt = self.prompt.as_ref()?;
        let p = Palette::get(cx);
        let button = |label: &'static str| {
            div()
                .px_3()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .hover(|s| s.bg(p.hover))
                .cursor_pointer()
                .child(label)
        };
        let mut card = div()
            .w(px(420.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .bg(p.raised)
            .text_color(p.text)
            .border_1()
            .border_color(p.border)
            .child(div().text_color(p.bright).child(prompt.title().to_string()));
        match prompt {
            passkey::Prompt::Choice {
                options, selected, ..
            } => {
                for (index, option) in options.iter().enumerate() {
                    card = card.child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .when(index == *selected, |d| d.bg(p.select))
                            .child(option.clone())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(prompt) = &this.prompt {
                                        let outcome = prompt.choose(Some(index));
                                        this.prompt_outcome(outcome, cx);
                                    }
                                }),
                            ),
                    );
                }
            }
            passkey::Prompt::Pin { pin, .. } => {
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.accent)
                        .child("•".repeat(pin.chars().count()))
                        .child(div().w(px(7.)).h(px(16.)).ml(px(1.)).bg(p.cursor)),
                );
            }
            _ => {}
        }
        let ok = button(if prompt.is_question() { "OK" } else { "Close" }).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if let Some(prompt) = &this.prompt {
                    let outcome = prompt.confirm();
                    this.prompt_outcome(outcome, cx);
                }
            }),
        );
        let cancel = button("Cancel").on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if let Some(prompt) = &this.prompt {
                    let outcome = prompt.cancel();
                    this.prompt_outcome(outcome, cx);
                }
            }),
        );
        let buttons = div().flex().justify_end().gap_2();
        let buttons = match prompt {
            passkey::Prompt::Message { .. } => buttons.child(ok),
            passkey::Prompt::SecurityKey { .. } => buttons.child(cancel),
            _ => buttons.child(cancel).child(ok),
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .items_start()
                .pt_10()
                .bg(gpui::rgba(0x00000080))
                .occlude()
                .child(card.child(buttons))
                .into_any_element(),
        )
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        // An open passkey prompt takes the keys.
        if let Some(prompt) = &mut self.prompt {
            let outcome = prompt.key(&keystroke.key, keystroke.key_char.as_deref());
            self.prompt_outcome(outcome, cx);
            return cx.stop_propagation();
        }
        // Back, forward and reload are the app's shortcuts, caught by the
        // page's tab before they get here.
        let m = &keystroke.modifiers;
        self.check_scroll_soon(cx);
        let (code, character) = keys::code(keystroke);
        // A chord types nothing (Ctrl+A selects all).
        let types = character != 0 && !m.control && !m.platform;
        let pastes = keystroke.key == "v" && (m.control || m.platform);
        self.typed |= types || pastes;
        self.send(
            Message::new(ToHost::Key, self.id)
                .u8(KEY_DOWN)
                .u32(code)
                .u8(keys::modifiers(m))
                .u32(if types { character } else { 0 })
                .u8(u8::from(event.is_held)),
        );
        cx.stop_propagation();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let (code, _) = keys::code(&event.keystroke);
        self.send(
            Message::new(ToHost::Key, self.id)
                .u8(KEY_UP)
                .u32(code)
                .u8(keys::modifiers(&event.keystroke.modifiers))
                .u32(0)
                .u8(0),
        );
    }
}

impl Focusable for PageView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A drag that starts in the page goes on outside it. The page's own
/// listeners hear the mouse only over it, so these, the window's, take its
/// buttons' releases and, while one is held, its moves, wherever they are.
/// They run first, in the capture phase, and the page's `mouse_move` lets a
/// move they took go.
fn follow_drag(page: WeakEntity<PageView>, window: &mut Window) {
    fn held(page: &WeakEntity<PageView>, cx: &App) -> bool {
        page.upgrade().is_some_and(|p| p.read(cx).buttons != 0)
    }
    window.on_mouse_event({
        let page = page.clone();
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && held(&page, cx) {
                let _ = page.update(cx, |p, cx| p.drag_move(event, window, cx));
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture && held(&page, cx) {
            let _ = page.update(cx, |p, cx| p.mouse_up(event, window, cx));
        }
    });
}

/// Ladybird's mouse button bits.
fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
        MouseButton::Navigate(gpui::NavigationDirection::Back) => 8,
        MouseButton::Navigate(gpui::NavigationDirection::Forward) => 16,
    }
}

/// A store's pixels as the BGRA image GPUI draws.
fn bgra_image(store: &host::Mapping) -> RenderImage {
    bgra(
        store.width,
        store.height,
        store.pitch,
        store.format,
        store.bytes(),
    )
}

/// Ladybird's pixels as the BGRA image GPUI draws: its BGR ones copied, its
/// RGB ones swapped, and those without alpha made opaque.
fn bgra(width: u32, height: u32, pitch: u32, format: u8, bytes: &[u8]) -> RenderImage {
    let (width, height, pitch) = (width as usize, height as usize, pitch as usize);
    let mut out = vec![0u8; width * height * 4];
    let swap = matches!(format, 3 | 4);
    let opaque = matches!(format, 1 | 3);
    for row in 0..height {
        let from = &bytes[row * pitch..row * pitch + width * 4];
        let to = &mut out[row * width * 4..(row + 1) * width * 4];
        to.copy_from_slice(from);
        if swap || opaque {
            for pixel in to.as_chunks_mut::<4>().0 {
                if swap {
                    pixel.swap(0, 2);
                }
                if opaque {
                    pixel[3] = 255;
                }
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, out).expect("frame size");
    RenderImage::new(vec![image::Frame::new(buffer)])
}

/// The colors of what the view draws itself, its passkey prompt and its
/// errors: the app's theme, which the app sets.
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: gpui::Hsla,
    pub raised: gpui::Hsla,
    pub hover: gpui::Hsla,
    pub border: gpui::Hsla,
    pub text: gpui::Hsla,
    pub bright: gpui::Hsla,
    pub accent: gpui::Hsla,
    pub select: gpui::Hsla,
    pub error: gpui::Hsla,
    /// A prompt's cursor.
    pub cursor: gpui::Hsla,
}

impl gpui::Global for Palette {}

impl Palette {
    fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or(Self {
            bg: rgb(0x1e1e1e).into(),
            raised: rgb(0x252526).into(),
            hover: rgb(0x3a3d41).into(),
            border: rgb(0x454545).into(),
            text: rgb(0xcccccc).into(),
            bright: rgb(0xeeeeee).into(),
            accent: rgb(0x007acc).into(),
            select: rgb(0x094771).into(),
            error: rgb(0xcc6666).into(),
            cursor: rgb(0xeeeeee).into(),
        })
    }
}

impl Render for PageView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(error) = &self.error {
            return div()
                .size_full()
                .p(px(24.))
                .text_color(Palette::get(cx).error)
                .child(error.clone())
                .into_any_element();
        }
        // Covered, or held at a sign-in, its frames aren't drawn, and the
        // window's background is.
        let covered = self.covered() || self.held.get();
        let image = self.image.clone().filter(|_| !covered);
        let (bounds_cell, area_cell, asked, scale_cell, host, id) = (
            self.bounds.clone(),
            self.area.clone(),
            self.asked.clone(),
            self.scale.clone(),
            self.host.clone(),
            self.id,
        );
        let forced = self.forced;
        let page = cx.entity().downgrade();
        let p = Palette::get(cx);
        let edge = p.border;
        div()
            .id("page")
            .relative()
            .size_full()
            // Around a forced size: the window's own color, not the page's.
            .when(forced.is_some() || covered, |d| d.bg(p.bg))
            .key_context(crate::KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .child(
                canvas(
                    move |area, window, _| {
                        let scale = window.scale_factor();
                        scale_cell.set(scale);
                        area_cell.set(area);
                        let (bounds, ask) = layout(area, scale, forced);
                        bounds_cell.set(bounds);
                        if asked.get() != ask {
                            asked.set(ask);
                            if let Some(host) = &host {
                                host.send(resize(id, ask));
                            }
                        }
                        bounds
                    },
                    move |_, bounds, window, _| {
                        follow_drag(page, window);
                        if forced.is_some() {
                            window.paint_quad(gpui::outline(
                                bounds.dilate(px(1.)),
                                edge,
                                gpui::BorderStyle::Solid,
                            ));
                        }
                        if let Some(image) = image {
                            // The image is in device pixels: draw it at its
                            // own size from the box's corner.
                            let scale = window.scale_factor();
                            let frame = image.size(0);
                            let shown = Bounds::new(
                                bounds.origin,
                                size(
                                    px(frame.width.0 as f32 / scale),
                                    px(frame.height.0 as f32 / scale),
                                ),
                            );
                            let _ = window.paint_image(
                                bounds,
                                shown,
                                Corners::default(),
                                image,
                                0,
                                false,
                            );
                        }
                    },
                )
                .size_full(),
            )
            .children(self.render_forced_size(cx))
            .children(self.render_hovered(cx))
            .children(self.render_prompt(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, sync::Weak};

    /// A window that draws `page` in its right half while `shown`, as a
    /// tab beside another does.
    struct Tab {
        page: Entity<PageView>,
        shown: bool,
    }

    impl Render for Tab {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .child(div().w_1_2().h_full())
                .when(self.shown, |d| {
                    d.child(div().w_1_2().h_full().child(self.page.clone()))
                })
        }
    }

    /// A page with no host, as if the host had sent it frames.
    fn page(cx: &mut gpui::TestAppContext) -> (Entity<Tab>, &mut gpui::VisualTestContext) {
        let engine = cx.new(|_| Engine {
            profile: Profile::Missing,
            host: None,
            pages: HashMap::new(),
            next: 1,
            dark: false,
            _router: None,
        });
        let (tab, cx) = cx.add_window_view(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = PageView::new(&engine, "about:blank".into(), window, cx);
                // Drawn as a page, not the error a missing host gives.
                page.error = None;
                page
            });
            Tab { page, shown: true }
        });
        cx.simulate_resize(size(px(320.), px(240.)));
        cx.run_until_parked();
        (tab, cx)
    }

    /// A frame the host presents, `n` in its first byte, and the page
    /// told of it.
    fn present(tab: &Entity<Tab>, n: u8, cx: &mut gpui::VisualTestContext) -> Weak<RenderImage> {
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| {
            let store = host::Mapping::filled(64, 48, [n, 0, 0, 255]);
            p.frame.lock().unwrap().front = Some((n as i32, Arc::new(store)));
            p.take_frame(cx);
            Arc::downgrade(p.image.as_ref().unwrap())
        })
    }

    fn show(tab: &Entity<Tab>, shown: bool, cx: &mut gpui::VisualTestContext) {
        tab.update(cx, |t, cx| {
            t.shown = shown;
            t.page.update(cx, |p, _| p.set_visible(shown));
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// The first red byte of the frame the page would draw now.
    fn drawn(tab: &Entity<Tab>, cx: &mut gpui::VisualTestContext) -> u8 {
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.read_with(cx, |p, _| p.frame_rgba().unwrap().2[2])
    }

    /// A page not drawn, as in a tab not shown, holds its newest frame and
    /// no other, the one last drawn included, however many come; shown
    /// again, it draws the newest at once.
    #[gpui::test]
    fn a_hidden_page_keeps_only_its_newest_frame(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let painted = present(&tab, 1, cx);
        cx.run_until_parked();
        assert_eq!(drawn(&tab, cx), 1);

        show(&tab, false, cx);
        let mut frames = vec![painted];
        for n in 2..=100 {
            frames.push(present(&tab, n, cx));
            cx.run_until_parked();
        }
        let (newest, older) = frames.split_last().unwrap();
        let kept = older.iter().filter(|f| f.strong_count() > 0).count();
        assert_eq!(kept, 0, "older frames still held while hidden");
        assert_eq!(newest.strong_count(), 1);

        show(&tab, true, cx);
        assert_eq!(drawn(&tab, cx), 100);
        assert!(newest.strong_count() > 0);
    }

    /// While the agent may use a page, its console is kept, its newest
    /// lines, and its dialogs are closed; what it logs and asks otherwise
    /// isn't the agent's.
    #[gpui::test]
    fn the_agent_has_the_console_and_dialogs_of_a_page_it_may_use(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| {
            let logs = |p: &mut PageView, text: String, cx: &mut _| {
                p.deliver(
                    FromHost::Console {
                        view: 1,
                        level: "log".into(),
                        values: format!("[\"{text}\"]"),
                    },
                    cx,
                )
            };
            let asks = |p: &mut PageView, kind, cx: &mut _| {
                let text = "Sure?".to_string();
                p.deliver(
                    FromHost::Dialog {
                        view: 1,
                        kind,
                        text,
                    },
                    cx,
                )
            };
            logs(p, "before".into(), cx);
            asks(p, 0, cx);
            assert!(p.take_console().is_empty() && p.take_dialogs().is_empty());

            // Handed over, the dialog that was up is closed.
            p.set_agent_may_use(true, cx);
            assert_eq!(p.take_dialogs()[0].kind, "alert");
            for n in 0..CONSOLE_KEPT + 2 {
                logs(p, n.to_string(), cx);
            }
            let kept = p.take_console();
            assert_eq!((kept.len(), kept[0].as_str()), (CONSOLE_KEPT, "log: 2"));
            assert!(p.take_console().is_empty(), "read once");
            asks(p, 1, cx);
            let dialog = Dialog {
                kind: "confirm",
                text: "Sure?".into(),
            };
            assert_eq!(p.take_dialogs(), [dialog]);

            logs(p, "unread".into(), cx);
            p.set_agent_may_use(false, cx);
            p.set_agent_may_use(true, cx);
            assert!(p.take_console().is_empty(), "taken back with the page");
        });
    }

    /// A load waited for is the one that begins next, not one under way.
    #[gpui::test]
    fn a_load_under_way_is_not_the_next_one(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let mut load = page.update(cx, |p, _| p.next_load());
        load_finishes(&tab, cx);
        assert_eq!(load.try_recv(), Ok(None), "the one before it");
        page.update(cx, |p, cx| {
            let url = "https://a.test/".to_string();
            p.deliver(FromHost::LoadStart { view: 1, url }, cx)
        });
        load_finishes(&tab, cx);
        assert_eq!(load.try_recv(), Ok(Some(())));
    }

    /// Muting changes what the page says and tells its tab; the sound it
    /// plays is Ladybird's to report, muted or not.
    #[gpui::test]
    fn a_page_is_muted_and_says_when_it_plays_sound(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let changes = Rc::new(Cell::new(0));
        let counted = changes.clone();
        let _watch = cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                if matches!(event, PageEvent::Changed) {
                    counted.set(counted.get() + 1);
                }
            })
        });
        assert!(!page.read_with(cx, |p, _| p.muted() || p.audible()));

        page.update(cx, |p, cx| {
            p.set_muted(true, cx);
            p.set_muted(true, cx);
        });
        assert!(page.read_with(cx, |p, _| p.muted()));
        assert_eq!(changes.get(), 1, "muting again changes nothing");

        let audible = |audible| FromHost::Audible { view: 1, audible };
        page.update(cx, |p, cx| p.deliver(audible(true), cx));
        assert!(page.read_with(cx, |p, _| p.audible() && p.muted()));
        page.update(cx, |p, cx| p.deliver(audible(false), cx));
        assert!(!page.read_with(cx, |p, _| p.audible()));
        assert_eq!(changes.get(), 3);
    }

    /// A link that asks for a new window reaches the page's tab by its
    /// address, and the page stays where it is.
    #[gpui::test]
    fn a_new_window_is_told_by_its_address(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let asked = Rc::new(RefCell::new(Vec::new()));
        let told = asked.clone();
        let _watch = cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                if let PageEvent::NewWindow { url, popup } = event {
                    told.borrow_mut().push((url.clone(), *popup));
                }
            })
        });
        let url = "https://a.test/".to_string();
        page.update(cx, |p, cx| {
            let popup = true;
            p.deliver(
                FromHost::NewWindow {
                    view: 1,
                    url,
                    popup,
                },
                cx,
            )
        });
        assert_eq!(*asked.borrow(), [("https://a.test/".to_string(), true)]);
        assert_eq!(
            page.read_with(cx, |p, _| p.url().to_string()),
            "about:blank"
        );
    }

    /// A right click the page leaves to the browser asks for a menu where it
    /// was, in the window: the page's box starts at x 160, and the window's
    /// scale is 2. One in a page covered while it loads asks for none.
    #[gpui::test]
    fn a_right_click_asks_for_a_menu_where_it_was(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let asked = Rc::new(RefCell::new(Vec::new()));
        let told = asked.clone();
        let _watch = cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                if let PageEvent::ContextMenu(at) = event {
                    told.borrow_mut().push(*at);
                }
            })
        });
        let menu = || FromHost::ContextMenu {
            view: 1,
            at: (80, 100),
        };
        page.update(cx, |p, cx| p.deliver(menu(), cx));
        assert_eq!(*asked.borrow(), [at(200., 50.)]);
        page.update(cx, |p, cx| {
            p.cover_until_loaded(None, cx);
            p.deliver(menu(), cx);
        });
        assert_eq!(asked.borrow().len(), 1);
    }

    /// A page's source is the next page in its history: it has no source of
    /// its own, its address loaded again reloads it, and Back returns to the
    /// page, scrolled where it was, whose source can be asked for again.
    #[gpui::test]
    fn a_source_is_gone_back_from_to_its_page(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let wait = Some(Duration::from_secs(5));
        theirs.set_read_timeout(wait).unwrap();
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        // What the host is asked for next, as the app sends it.
        let mut asked = |wanted: Message| {
            let wanted = wanted.finish();
            let mut sent = vec![0; wanted.len()];
            std::io::Read::read_exact(&mut theirs, &mut sent).unwrap();
            assert_eq!(sent, wanted);
        };
        let id = page.update(cx, |p, cx| {
            p.host = Host::connected(ours, tx, || {}).ok();
            // Asks for nothing: a blank page has none.
            p.show_source(cx);
            p.id
        });
        let at = |url: &str, cx: &mut gpui::VisualTestContext| {
            page.update(cx, |p, cx| {
                let url = url.to_string();
                p.deliver(FromHost::Url { view: id, url }, cx);
                (p.source().map(str::to_string), p.has_source())
            })
        };
        let (url, source) = ("https://a.test/", "view-source:https://a.test/");
        for request in 1..3 {
            assert_eq!(at(url, cx), (None, true));
            let to = page.read_with(cx, |p, _| p.scroll_to);
            assert_eq!(to, (request > 1).then_some((0., 900.)), "{request}");
            page.update(cx, |p, cx| {
                p.scroll_to = None;
                p.show_source(cx);
            });
            asked(
                Message::new(ToHost::Evaluate, id)
                    .u64(request)
                    .str(SCROLLED),
            );
            asked(Message::new(ToHost::Source, id));
            page.update(cx, |p, cx| {
                let result = Ok("[0, 900]".to_string());
                p.deliver(
                    FromHost::Evaluated {
                        view: id,
                        request,
                        result,
                    },
                    cx,
                );
            });
            cx.run_until_parked();

            assert_eq!(at(source, cx), (Some(url.to_string()), false));
            page.update(cx, |p, cx| {
                assert_eq!((p.url(), p.page_url()), (source, url));
                p.show_source(cx);
                p.load(source);
                p.back();
            });
            asked(Message::new(ToHost::Reload, id));
            asked(Message::new(ToHost::Traverse, id).i32(-1));
        }
    }

    const LEFT: MouseButton = MouseButton::Left;

    /// The mouse events sent to the page so far, and forgets them.
    fn mice(tab: &Entity<Tab>, cx: &mut gpui::VisualTestContext) -> Vec<(u8, (f64, f64), u8, u8)> {
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, _| std::mem::take(&mut p.mice))
    }

    fn at(x: f32, y: f32) -> gpui::Point<Pixels> {
        gpui::point(px(x), px(y))
    }

    /// A drag from the page released outside it, in the window's other
    /// half, follows the pointer there and ends there, once, in the page's
    /// device pixels (its box starts at x 160, and the window's scale is 2).
    #[gpui::test]
    fn a_drag_released_outside_the_page_ends_there(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let none = gpui::Modifiers::none();
        cx.simulate_mouse_down(at(200., 50.), LEFT, none);
        cx.simulate_mouse_move(at(170., 60.), LEFT, none);
        cx.simulate_mouse_move(at(40., 70.), LEFT, none);
        cx.simulate_mouse_up(at(30., 80.), LEFT, none);
        assert_eq!(
            mice(&tab, cx),
            [
                (MOUSE_DOWN, (80., 100.), 1, 1),
                (MOUSE_MOVE, (20., 120.), 0, 1),
                (MOUSE_MOVE, (-240., 140.), 0, 1),
                (MOUSE_UP, (-260., 160.), 1, 0),
            ]
        );

        // Ended: back over the page, the pointer only moves, and outside
        // it the page hears nothing.
        cx.simulate_mouse_move(at(200., 90.), None, none);
        cx.simulate_mouse_move(at(40., 90.), None, none);
        cx.simulate_mouse_up(at(200., 90.), LEFT, none);
        assert_eq!(mice(&tab, cx), [(MOUSE_MOVE, (80., 180.), 0, 0)]);
    }

    /// A drag whose release the window never heard, as when it came
    /// outside the window or another app took the pointer, ends at the
    /// next move with no button held.
    #[gpui::test]
    fn a_drag_ends_when_the_button_is_found_up(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let none = gpui::Modifiers::none();
        cx.simulate_mouse_down(at(200., 50.), LEFT, none);
        cx.simulate_mouse_move(at(40., 60.), LEFT, none);
        mice(&tab, cx);
        cx.simulate_mouse_move(at(30., 70.), None, none);
        assert_eq!(mice(&tab, cx), [(MOUSE_UP, (-260., 140.), 1, 0)]);
        cx.simulate_mouse_move(at(20., 70.), None, none);
        assert_eq!(mice(&tab, cx), []);
    }

    /// Stopped at an Entra sign-in, a page shows the page it was for, draws
    /// none of the sign-in, and says so once; the next navigation ends that.
    #[gpui::test]
    fn a_page_stopped_at_a_sign_in_holds_the_page_it_was_for(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let view = page.read_with(cx, |p, _| p.id);
        let signed_in = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = signed_in.clone();
        let _watch = cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                if let PageEvent::SignIn(h) = event {
                    seen.borrow_mut().push(h.wanted.clone());
                }
            })
        });
        let wanted = "https://app.example.com/report";
        let entra = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=x\
                     &redirect_uri=https%3A%2F%2Fapp.example.com%2Fcallback";
        page.update(cx, |p, cx| {
            p.set_stop_at_sign_in(true);
            let url = |url: &str| url.to_string();
            p.deliver(
                FromHost::LoadStart {
                    view,
                    url: url(wanted),
                },
                cx,
            );
            p.deliver(
                FromHost::Url {
                    view,
                    url: url(entra),
                },
                cx,
            );
            p.deliver(
                FromHost::Title {
                    view,
                    title: url("Sign in to your account"),
                },
                cx,
            );
            p.deliver(
                FromHost::Url {
                    view,
                    url: url(entra),
                },
                cx,
            );
            p.deliver(
                FromHost::LoadFinished {
                    view,
                    url: url(entra),
                },
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(*signed_in.borrow(), [wanted.to_string()], "said once");
        page.read_with(cx, |p, _| {
            assert_eq!(p.url(), wanted);
            assert_eq!(p.title(), "");
            assert!(p.held.get());
        });
        // The cookies in, the page it was for loads.
        page.update(cx, |p, cx| {
            p.load(wanted);
            p.deliver(
                FromHost::LoadStart {
                    view,
                    url: wanted.into(),
                },
                cx,
            );
            p.deliver(
                FromHost::Title {
                    view,
                    title: "Report".into(),
                },
                cx,
            );
        });
        page.read_with(cx, |p, _| {
            assert!(!p.held.get());
            assert_eq!(p.title(), "Report");
        });
    }

    /// A page restored shows the title it was kept with while it loads, and
    /// one gone on to another address doesn't, though Ladybird says the
    /// address for a title until the new page gives its own.
    #[gpui::test]
    fn a_kept_title_shows_only_at_its_address(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| {
            let view = p.id;
            let (a, b) = ("https://a.test/", "https://b.test/");
            let start = |url: &str| FromHost::LoadStart {
                view,
                url: url.into(),
            };
            let at = |url: &str| FromHost::Url {
                view,
                url: url.into(),
            };
            let title = |title: &str| FromHost::Title {
                view,
                title: title.into(),
            };
            p.url = a.into();
            p.restore("Page A", 1., None, None, false, false, cx);
            for message in [at(a), start(a), title(a)] {
                assert_eq!(p.title(), "Page A");
                p.deliver(message, cx);
            }
            assert_eq!(p.title(), "Page A");
            p.deliver(title("New A"), cx);
            assert_eq!(p.title(), "New A");

            p.load(b);
            for message in [at(b), start(b), title(b)] {
                p.deliver(message, cx);
                assert_eq!(p.title(), "");
            }
            p.deliver(title("Page B"), cx);
            assert_eq!(p.title(), "Page B");
        });
    }

    /// With the handoff on, a page that loaded as a 404 says so, unless it
    /// has moved on by the time the page answers.
    #[gpui::test]
    fn a_page_found_missing_says_so_with_the_handoff_on(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let view = page.read_with(cx, |p, _| p.id);
        // A host on a socket nothing answers, for the page to ask.
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        page.update(cx, |p, _| p.host = Host::connected(ours, tx, || {}).ok());
        let missing = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = missing.clone();
        let _watch = cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                if matches!(event, PageEvent::NotFound) {
                    seen.set(seen.get() + 1);
                }
            })
        });
        let finish = |status: &str, moved: bool, cx: &mut gpui::VisualTestContext| {
            page.update(cx, |p, cx| {
                p.set_stop_at_sign_in(true);
                let request = p.next_evaluation;
                let url = "https://github.com/example/api".to_string();
                p.deliver(FromHost::LoadFinished { view, url }, cx);
                if moved {
                    p.url = "https://github.com/example".into();
                }
                p.deliver(
                    FromHost::Evaluated {
                        view,
                        request,
                        result: Ok(status.into()),
                    },
                    cx,
                );
            });
            cx.run_until_parked();
        };
        finish("200", false, cx);
        assert_eq!(missing.get(), 0);
        finish("404", false, cx);
        assert_eq!(missing.get(), 1);
        finish("404", true, cx);
        assert_eq!(missing.get(), 1, "not for a page since left");
    }

    /// With the handoff off, the sign-in is shown as any page is.
    #[gpui::test]
    fn a_sign_in_is_a_page_like_any_with_the_handoff_off(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        let view = page.read_with(cx, |p, _| p.id);
        let entra = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=x";
        page.update(cx, |p, cx| {
            p.deliver(
                FromHost::Url {
                    view,
                    url: entra.into(),
                },
                cx,
            );
        });
        page.read_with(cx, |p, _| {
            assert_eq!(p.url(), entra);
            assert!(!p.held.get());
        });
    }

    /// A button pressed outside the page and released over it isn't the
    /// page's: it hears no release, and moves stay moves.
    #[gpui::test]
    fn a_release_of_a_press_elsewhere_is_not_the_pages(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let none = gpui::Modifiers::none();
        cx.simulate_mouse_down(at(40., 50.), LEFT, none);
        cx.simulate_mouse_move(at(200., 50.), LEFT, none);
        cx.simulate_mouse_up(at(200., 50.), LEFT, none);
        assert_eq!(mice(&tab, cx), [(MOUSE_MOVE, (80., 100.), 0, 0)]);
    }

    /// A frame the host presents, as it tells the page of one.
    fn frame_comes(tab: &Entity<Tab>, n: u8, cx: &mut gpui::VisualTestContext) {
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| {
            let store = host::Mapping::filled(64, 48, [n, 0, 0, 255]);
            p.frame.lock().unwrap().front = Some((n as i32, Arc::new(store)));
            p.frame_came(cx);
        });
        cx.run_until_parked();
    }

    fn load_finishes(tab: &Entity<Tab>, cx: &mut gpui::VisualTestContext) {
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| {
            let (view, url) = (p.id, "file:///page.html".to_string());
            p.deliver(FromHost::LoadFinished { view, url }, cx);
        });
        cx.run_until_parked();
    }

    fn covered(tab: &Entity<Tab>, cx: &mut gpui::VisualTestContext) -> bool {
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.read_with(cx, |p, _| p.covered())
    }

    /// A page made again in place of one dropped shows none of its frames
    /// until its page has loaded and been scrolled where it was, then the
    /// second frame after: the first can have been drawn before the scroll.
    #[gpui::test]
    fn a_covered_page_is_shown_once_a_frame_drawn_after_its_scroll_comes(
        cx: &mut gpui::TestAppContext,
    ) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| p.cover_until_loaded(Some((0., 900.)), cx));
        frame_comes(&tab, 1, cx);
        frame_comes(&tab, 2, cx);
        assert!(covered(&tab, cx), "shown before it loaded");

        load_finishes(&tab, cx);
        assert!(covered(&tab, cx), "shown before a frame after the scroll");
        // Where it went, though the page, with no host, didn't say.
        assert_eq!(page.read_with(cx, |p, _| p.scrolled()), (0., 900.));

        frame_comes(&tab, 3, cx);
        assert!(
            covered(&tab, cx),
            "shown with a frame on its way as it scrolled"
        );
        frame_comes(&tab, 4, cx);
        assert!(!covered(&tab, cx));
        assert_eq!(drawn(&tab, cx), 4);
    }

    /// A covered page is shown at last though no frame comes after its
    /// scroll, as when it was already there, or though it never loads.
    #[gpui::test]
    fn a_covered_page_is_shown_at_last(cx: &mut gpui::TestAppContext) {
        let (tab, cx) = page(cx);
        let page = tab.read_with(cx, |t, _| t.page.clone());
        page.update(cx, |p, cx| p.cover_until_loaded(None, cx));
        frame_comes(&tab, 1, cx);
        load_finishes(&tab, cx);
        assert!(covered(&tab, cx));
        cx.executor().advance_clock(COVER_FRAME);
        cx.run_until_parked();
        assert!(
            !covered(&tab, cx),
            "kept covered with no frame after the load"
        );

        page.update(cx, |p, cx| p.cover_until_loaded(None, cx));
        cx.executor().advance_clock(COVER_LOAD - COVER_FRAME);
        cx.run_until_parked();
        assert!(covered(&tab, cx));
        cx.executor().advance_clock(COVER_FRAME);
        cx.run_until_parked();
        assert!(!covered(&tab, cx), "kept covered though it never loaded");
    }

    #[test]
    fn a_forced_size_that_fits_is_drawn_at_its_size_in_the_middle() {
        let (corner, scale) = fit(size(px(800.), px(1000.)), (390, 844));
        assert_eq!(scale, 1.);
        assert_eq!(f32::from(corner.x), 205.);
        assert_eq!(f32::from(corner.y), 70.);
    }

    #[test]
    fn a_forced_size_too_big_is_drawn_smaller_never_cropped() {
        let area = size(px(600.), px(900.));
        let (corner, scale) = fit(area, (1920, 1080));
        assert!((scale - (600. - 56.) / 1920.).abs() < 1e-6, "{scale}");
        let right = f32::from(corner.x) + 1920. * scale;
        let bottom = f32::from(corner.y) + 1080. * scale;
        assert!(f32::from(corner.x) >= 0. && right <= 600.);
        assert!(f32::from(corner.y) >= 0. && bottom <= 900.);
    }

    #[test]
    fn a_forced_size_is_laid_out_at_the_size_asked_never_a_pixel_short() {
        for (area, scale) in [
            ((450., 805.), 1.25),
            ((562., 1010.), 1.25),
            ((900., 700.), 2.),
            ((300., 300.), 1.),
        ] {
            for size in [
                (390, 844),
                (820, 1180),
                (1280, 800),
                (1920, 1080),
                (1024, 768),
            ] {
                let area = Bounds::new(
                    gpui::point(px(0.), px(0.)),
                    gpui::size(px(area.0), px(area.1)),
                );
                let (_, (width, height, ratio)) = layout(area, scale, Some(size));
                let css = |d: u32| (d as f64 / ratio).floor() as u32;
                let (cw, ch) = (css(width), css(height));
                // Exact where it's drawn at a fifth or more; never short.
                if ratio / scale as f64 >= 0.2 {
                    assert_eq!((cw, ch), size, "{size:?} in {area:?} at {scale}");
                } else {
                    assert!(cw >= size.0 && ch >= size.1, "{size:?}: {cw} × {ch}");
                }
            }
        }
    }
}
