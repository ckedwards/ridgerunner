//! Spike 3: a page in a Ladybird host process, drawn in a GPUI window, and
//! driven by an agent over WebDriver.
//!
//! `cargo run --release -- [--webdriver <port>] [<url>]`
//!
//! The page runs in zgx's Ladybird host (built by `engine/ladybird/build.py`,
//! found in `LADYBIRD_DIR` or the newest complete install in its cache), with
//! a profile of its own in `~/.local/share/ridgerunner-browser-spike`, so a
//! sign-in survives a restart.
//!
//! With `--webdriver`, the app also starts Ladybird's WebDriver on that port.
//! WebDriver starts a browser for each session: `engine/webdriver-shim.py`,
//! installed as WebDriver's `Ladybird`, connects to this app instead, and the
//! session's page opens in a window of its own, with WebDriver's temporary
//! profile: no sign-in.
//!
//! Keys: Alt+Left and Alt+Right go back and forward, F5 reloads, Ctrl+L
//! prints the URL. `SPIKE_STATS=1` prints frame statistics.

mod host;
mod keys;
mod passkey;
mod protocol;

use std::{
    cell::Cell,
    os::unix::{net::UnixListener, process::CommandExt},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, Bounds, ClipboardItem, Context, Corners, FocusHandle, Focusable, KeyDownEvent, KeyUpEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, RenderImage, ScrollDelta,
    ScrollEvent, SharedString, Task, Window, WindowBounds, WindowOptions, canvas, div,
    prelude::FluentBuilder, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use host::{Delivery, Frame, Host};
use protocol::{FromHost, Message, ToHost};

const MOUSE_DOWN: u8 = 0;
const MOUSE_UP: u8 = 1;
const MOUSE_MOVE: u8 = 2;
const KEY_DOWN: u8 = 0;
const KEY_UP: u8 = 1;
/// The one view each host has here.
const VIEW: u64 = 1;

fn main() {
    let mut url = "https://github.com".to_string();
    let mut webdriver = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--webdriver" => webdriver = args.next().and_then(|p| p.parse::<u16>().ok()),
            _ => url = arg,
        }
    }
    let install = install_dir()
        .expect("no Ladybird install: run engine/ladybird/build.py, or set LADYBIRD_DIR");
    let host_path = install.join("bin/zgx-ladybird-host");
    let profile = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap()
        .join(".local/share/ridgerunner-browser-spike/profile");
    std::fs::create_dir_all(&profile).expect("profile directory");

    application().run(move |cx: &mut App| {
        let (tx, rx) = mpsc::unbounded();
        let host = Host::start(
            &host_path,
            &[format!("--profile-path={}", profile.display())],
            tx,
        )
        .expect("start the Ladybird host");
        open_page(host, rx, "you", Some(url), cx);

        if let Some(port) = webdriver {
            start_webdriver(port, &host_path, cx);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
    });
}

/// The Ladybird install: `LADYBIRD_DIR`, else the newest complete one in the
/// build cache.
fn install_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LADYBIRD_DIR") {
        return Some(dir.into());
    }
    let cache = PathBuf::from(std::env::var_os("HOME")?).join(".cache/ridgerunner-ladybird");
    let mut installs: Vec<_> = std::fs::read_dir(cache)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(".complete").exists())
        .collect();
    installs.sort_by_key(|p| {
        std::fs::metadata(p.join(".complete"))
            .and_then(|m| m.modified())
            .ok()
    });
    installs.pop()
}

/// Starts Ladybird's WebDriver, and opens a window for each browser it starts.
fn start_webdriver(port: u16, host_path: &Path, cx: &mut App) {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or("/tmp".into());
    let socket = runtime.join(format!(
        "ridgerunner-browser-spike-{}.sock",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).expect("bind the shim's socket");
    let webdriver = std::env::var_os("LADYBIRD_WEBDRIVER")
        .map(PathBuf::from)
        .expect(
            "set LADYBIRD_WEBDRIVER to the WebDriver binary, with the shim beside it as Ladybird",
        );
    let mut command = std::process::Command::new(&webdriver);
    command
        .arg(format!("--port={port}"))
        .env("RIDGE_SPIKE_SOCKET", &socket)
        .env("RIDGE_SPIKE_HOST", host_path);
    // SAFETY: prctl only, between fork and exec: WebDriver ends with the app.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let child = command.spawn().expect("start WebDriver");
    eprintln!("WebDriver on http://127.0.0.1:{port} (pid {})", child.id());
    std::mem::forget(child);

    let (accepted_tx, mut accepted_rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if accepted_tx.unbounded_send(stream).is_err() {
                break;
            }
        }
    });
    cx.spawn(async move |cx| {
        while let Some(stream) = accepted_rx.next().await {
            let (tx, rx) = mpsc::unbounded();
            let Ok(host) = Host::connected(stream, tx, || {}) else {
                continue;
            };
            let _ = cx.update(|cx| open_page(host, rx, "agent", None, cx));
        }
    })
    .detach();
}

fn open_page(
    host: Arc<Host>,
    rx: mpsc::UnboundedReceiver<Delivery>,
    label: &'static str,
    url: Option<String>,
    cx: &mut App,
) {
    let bounds = Bounds::centered(None, size(px(1000.), px(720.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("ridgerunner-browser-spike".into()),
            ..Default::default()
        },
        move |window, cx| {
            let page = cx.new(|cx| Page::new(host, rx, label, url, window, cx));
            let focus = page.read(cx).focus.clone();
            window.focus(&focus, cx);
            page
        },
    )
    .detach_and_log_err(cx);
}

// ---------------------------------------------------------------------------
// Measurements
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Stats {
    print: bool,
    frames: u64,
    copy: Vec<Duration>,
    /// When the last input went to the host, until the next frame arrives.
    input_sent: Option<Instant>,
    input_to_frame: Vec<Duration>,
}

impl Stats {
    fn report(&self) {
        fn summary(name: &str, samples: &[Duration]) {
            if samples.is_empty() {
                return;
            }
            let mut sorted = samples.to_vec();
            sorted.sort();
            let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q).round() as usize];
            eprintln!(
                "{name}: n={} median={:.2?} p95={:.2?} max={:.2?}",
                sorted.len(),
                at(0.5),
                at(0.95),
                sorted[sorted.len() - 1]
            );
        }
        eprintln!("frames: {}", self.frames);
        summary("frame copy", &self.copy);
        summary("input→frame", &self.input_to_frame);
    }
}

// ---------------------------------------------------------------------------
// A page
// ---------------------------------------------------------------------------

struct Page {
    host: Arc<Host>,
    frame: Arc<Mutex<Frame>>,
    label: &'static str,
    title: SharedString,
    url: SharedString,
    /// The frame to draw, and frames drawn before it, to free from the atlas.
    image: Option<Arc<RenderImage>>,
    stale: Rc<std::cell::RefCell<Vec<Arc<RenderImage>>>>,
    /// The page's box, and the size and scale last asked of the host.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    asked: Rc<Cell<(u32, u32, f32)>>,
    scale: Rc<Cell<f32>>,
    focus: FocusHandle,
    buttons: u8,
    /// A passkey prompt Ladybird asked the app to show.
    prompt: Option<passkey::Prompt>,
    stats: Stats,
    _task: Task<()>,
}

impl Page {
    fn new(
        host: Arc<Host>,
        mut rx: mpsc::UnboundedReceiver<Delivery>,
        label: &'static str,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Made at a size of its own until its box is laid out.
        host.send(
            Message::new(ToHost::CreateView, VIEW)
                .u32(800)
                .u32(600)
                .f64(1.),
        );
        host.send(Message::new(ToHost::Visible, VIEW).u8(1));
        if let Some(url) = &url {
            host.send(Message::new(ToHost::LoadUrl, VIEW).str(url));
        }
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |this, _, _| {
            this.host.send(Message::new(ToHost::Focus, VIEW).u8(1))
        })
        .detach();
        cx.on_blur(&focus, window, |this, _, _| {
            this.host.send(Message::new(ToHost::Focus, VIEW).u8(0))
        })
        .detach();
        cx.on_release(|this, _| {
            if this.stats.print {
                this.stats.report();
            }
        })
        .detach();

        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(delivery) = rx.next().await {
                if this
                    .update_in(cx, |this, window, cx| this.deliver(delivery, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });

        Self {
            frame: host.frame(VIEW),
            host,
            label,
            title: "".into(),
            url: url.unwrap_or_default().into(),
            image: None,
            stale: Default::default(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            asked: Rc::new(Cell::new((0, 0, 0.))),
            scale: Rc::new(Cell::new(1.)),
            focus,
            buttons: 0,
            prompt: None,
            stats: Stats {
                print: std::env::var_os("SPIKE_STATS").is_some(),
                ..Default::default()
            },
            _task: task,
        }
    }

    fn send(&self, message: Message) {
        self.host.send(message);
    }

    fn deliver(&mut self, delivery: Delivery, window: &mut Window, cx: &mut Context<Self>) {
        match delivery {
            Delivery::Frame(_) => self.take_frame(cx),
            Delivery::Gone => {
                self.title = "the Ladybird host ended".into();
                cx.notify();
            }
            Delivery::Message(message) => match message {
                FromHost::Title { title, .. } => {
                    window.set_window_title(&format!("{} — {}", self.label, title));
                    self.title = title.into();
                    cx.notify();
                }
                FromHost::Url { url, .. } | FromHost::LoadFinished { url, .. } => {
                    self.url = url.into();
                    cx.notify();
                }
                FromHost::NewWindow { url, .. } => {
                    // One page per window in the spike: open it here.
                    self.send(Message::new(ToHost::LoadUrl, VIEW).str(&url));
                }
                FromHost::ClipboardWrite { text, .. } => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text))
                }
                FromHost::ClipboardRead { request } => {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .unwrap_or_default();
                    self.send(
                        Message::new(ToHost::ClipboardData, VIEW)
                            .u64(request)
                            .str(&text)
                            .str(""),
                    );
                }
                FromHost::Crashed { reason, .. } => {
                    self.title = format!("the page's process ended ({reason})").into();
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
                FromHost::PasskeyDismiss { .. } => {
                    if self.prompt.as_ref().is_some_and(|p| p.is_question()) {
                        self.prompt = None;
                        cx.notify();
                    }
                }
                _ => {}
            },
        }
    }

    /// Copies the newest frame out of shared memory into an image GPUI can
    /// draw, and gives the store back to the host.
    fn take_frame(&mut self, cx: &mut Context<Self>) {
        let started = Instant::now();
        let (id, image) = {
            let mut frame = self.frame.lock().unwrap();
            frame.told = false;
            frame.damage = None;
            let Some((id, store)) = frame.front.clone() else {
                return;
            };
            (id, bgra_image(&store))
        };
        self.send(Message::new(ToHost::Done, VIEW).i32(id));
        if let Some(old) = self.image.replace(Arc::new(image)) {
            self.stale.borrow_mut().push(old);
        }
        self.stats.frames += 1;
        self.stats.copy.push(started.elapsed());
        if let Some(sent) = self.stats.input_sent.take() {
            self.stats.input_to_frame.push(sent.elapsed());
        }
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

    fn mouse(
        &mut self,
        kind: u8,
        position: gpui::Point<Pixels>,
        button: u8,
        modifiers: &gpui::Modifiers,
        clicks: u8,
    ) {
        let (x, y) = self.local(position);
        self.send(
            Message::new(ToHost::Mouse, VIEW)
                .u8(kind)
                .f64(x)
                .f64(y)
                .u8(button)
                .u8(self.buttons)
                .u8(keys::modifiers(modifiers))
                .u8(clicks),
        );
        if kind != MOUSE_MOVE {
            self.stats.input_sent.get_or_insert_with(Instant::now);
        }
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

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let bit = button_bit(event.button);
        self.buttons &= !bit;
        self.mouse(
            MOUSE_UP,
            event.position,
            bit,
            &event.modifiers,
            event.click_count as u8,
        );
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        self.mouse(MOUSE_MOVE, event.position, 0, &event.modifiers, 0);
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, _: &mut Context<Self>) {
        let (x, y) = self.local(event.position);
        let scale = window.scale_factor() as f64;
        // GPUI's deltas are positive away from the user; Ladybird's toward.
        let (dx, dy, precise) = match event.delta {
            ScrollDelta::Pixels(p) => (-f64::from(p.x) * scale, -f64::from(p.y) * scale, 1),
            ScrollDelta::Lines(l) => (-l.x as f64 * 40. * scale, -l.y as f64 * 40. * scale, 0),
        };
        self.send(
            Message::new(ToHost::Wheel, VIEW)
                .f64(x)
                .f64(y)
                .f64(dx)
                .f64(dy)
                .u8(precise)
                .u8(keys::modifiers(&event.modifiers)),
        );
        self.stats.input_sent.get_or_insert_with(Instant::now);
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

    fn render_prompt(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let prompt = self.prompt.as_ref()?;
        let button = |label: &'static str| {
            div()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(0x3a3d41))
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
            .bg(rgb(0x252526))
            .border_1()
            .border_color(rgb(0x454545))
            .child(
                div()
                    .text_color(rgb(0xeeeeee))
                    .child(prompt.title().to_string()),
            );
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
                            .when(index == *selected, |d| d.bg(rgb(0x094771)))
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
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(rgb(0x1e1e1e))
                        .border_1()
                        .border_color(rgb(0x007acc))
                        .child(format!("{}▏", "•".repeat(pin.chars().count()))),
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
        let m = &keystroke.modifiers;
        // The spike's own keys.
        match (keystroke.key.as_str(), m.alt, m.control) {
            ("left", true, false) => {
                return self.send(Message::new(ToHost::Traverse, VIEW).i32(-1));
            }
            ("right", true, false) => {
                return self.send(Message::new(ToHost::Traverse, VIEW).i32(1));
            }
            ("f5", false, false) => return self.send(Message::new(ToHost::Reload, VIEW)),
            ("l", false, true) => {
                eprintln!("{}", self.url);
                return cx.stop_propagation();
            }
            _ => {}
        }
        let (code, character) = keys::code(keystroke);
        // A chord types nothing (Ctrl+A selects all).
        let types = character != 0 && !m.control && !m.platform;
        self.send(
            Message::new(ToHost::Key, VIEW)
                .u8(KEY_DOWN)
                .u32(code)
                .u8(keys::modifiers(m))
                .u32(if types { character } else { 0 })
                .u8(u8::from(event.is_held)),
        );
        self.stats.input_sent.get_or_insert_with(Instant::now);
        cx.stop_propagation();
    }

    fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let (code, _) = keys::code(&event.keystroke);
        self.send(
            Message::new(ToHost::Key, VIEW)
                .u8(KEY_UP)
                .u32(code)
                .u8(keys::modifiers(&event.keystroke.modifiers))
                .u32(0)
                .u8(0),
        );
    }
}

impl Focusable for Page {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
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

/// A store's pixels as the BGRA image GPUI draws: Ladybird's BGR stores
/// copied, its RGB ones swapped, and those without alpha made opaque.
fn bgra_image(store: &host::Mapping) -> RenderImage {
    let (width, height, pitch) = (
        store.width as usize,
        store.height as usize,
        store.pitch as usize,
    );
    let bytes = store.bytes();
    let mut out = vec![0u8; width * height * 4];
    let swap = matches!(store.format, 3 | 4);
    let opaque = matches!(store.format, 1 | 3);
    for row in 0..height {
        let from = &bytes[row * pitch..row * pitch + width * 4];
        let to = &mut out[row * width * 4..(row + 1) * width * 4];
        to.copy_from_slice(from);
        if swap || opaque {
            for pixel in to.chunks_exact_mut(4) {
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

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let image = self.image.clone();
        let stale = self.stale.clone();
        let (bounds_cell, asked, scale_cell, host) = (
            self.bounds.clone(),
            self.asked.clone(),
            self.scale.clone(),
            self.host.clone(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xcccccc))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .px_2()
                    .py_1()
                    .text_sm()
                    .child(div().text_color(rgb(0x88aaff)).child(self.label))
                    .child(self.url.clone()),
            )
            .child(
                div()
                    .id("page")
                    .relative()
                    .flex_1()
                    .track_focus(&self.focus)
                    .on_any_mouse_down(cx.listener(Self::mouse_down))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                    .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
                    .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
                    .on_mouse_move(cx.listener(Self::mouse_move))
                    .on_scroll(cx.listener(Self::scroll))
                    .on_key_down(cx.listener(Self::key_down))
                    .on_key_up(cx.listener(Self::key_up))
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                bounds_cell.set(bounds);
                                let scale = window.scale_factor();
                                scale_cell.set(scale);
                                let width =
                                    (f32::from(bounds.size.width) * scale).round().max(1.) as u32;
                                let height =
                                    (f32::from(bounds.size.height) * scale).round().max(1.) as u32;
                                if asked.get() != (width, height, scale) {
                                    asked.set((width, height, scale));
                                    host.send(
                                        Message::new(ToHost::Resize, VIEW)
                                            .u32(width)
                                            .u32(height)
                                            .f64(scale as f64),
                                    );
                                }
                            },
                            move |bounds, _, window, _| {
                                for old in stale.borrow_mut().drain(..) {
                                    let _ = window.drop_image(old);
                                }
                                if let Some(image) = image {
                                    // The image is in device pixels: draw it at
                                    // its own size from the box's corner.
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
                    .children(self.render_prompt(cx)),
            )
    }
}
