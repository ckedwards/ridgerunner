//! Spike 4: a remote trail in a GPUI window, through `ridged`: a file tree
//! with git status, and one terminal, kept live by the watcher, and kept
//! going through a dropped link.
//!
//! remote-spike <target> <folder on the target> [session]
//!
//! Targets as in `client::link::Target`: `local`, `ssh:<host>`,
//! `docker:<name>`, `podman:<name>`, chained with `/`. Ctrl+Shift+D drops
//! the link, as a network would, to try reconnecting.

mod keys;
mod remote;
mod terminal;

use client::link::{Daemon, Delivery, Link, Target};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, Bounds, Context, Entity, FontWeight, Hsla, KeyDownEvent, SharedString, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use proto::{Entry, Event, Kind, Request};
use remote::Remote;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use terminal::TerminalView;

/// How often the link is pinged, and how long without an answer before it
/// is given up as dead and replaced.
const PING: Duration = Duration::from_secs(1);
const DEAD: Duration = Duration::from_secs(3);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(target), Some(root)) = (args.first(), args.get(1)) else {
        eprintln!("remote-spike <target> <folder on the target> [session]");
        std::process::exit(2);
    };
    let target = Target::parse(target).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let label = args[0].clone();
    let root = root.trim_end_matches('/').to_string();
    let session = args.get(2).cloned().unwrap_or_else(|| "main".into());
    let daemon = Daemon::load(&std::env::var("RIDGED").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/x86_64-unknown-linux-musl/release/ridged"
        )
        .into()
    }))
    .unwrap_or_else(|e| {
        eprintln!("ridged: {e}");
        std::process::exit(1);
    });

    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some("ridgerunner-remote-spike".into()),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|cx| Trail::new(target, label, root, session, daemon, cx));
                let focus = view.read(cx).terminal.read(cx).focus.clone();
                window.focus(&focus, cx);
                view
            },
        )
        .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}

/// What arrives from the threads that connect and read links. Each link has
/// a generation, so a late word from a replaced one is ignored.
enum Message {
    Connected(u64, Link),
    Failed(u64, String),
    Delivery(u64, Delivery),
}

enum LinkState {
    Connecting {
        attempt: u32,
        since: Instant,
        last_error: Option<String>,
    },
    Up {
        link: Link,
        last_pong: Instant,
        rtt: Option<Duration>,
        connected_in: Duration,
    },
}

struct Trail {
    target: Target,
    label: String,
    root: String,
    daemon: std::sync::Arc<Daemon>,
    tx: mpsc::UnboundedSender<Message>,
    generation: u64,
    link: LinkState,
    remote: Remote,
    terminal: Entity<TerminalView>,
    exited: Option<Option<u32>>,
    listings: HashMap<String, Vec<Entry>>,
    expanded: HashSet<String>,
    branch: Option<String>,
    /// Git's status letters by absolute path.
    status: HashMap<String, String>,
    git_micros: u64,
    git_in_flight: bool,
    git_again: bool,
    watching: Option<(usize, u64)>,
}

impl Trail {
    fn new(
        target: Target,
        label: String,
        root: String,
        session: String,
        daemon: Daemon,
        cx: &mut Context<Self>,
    ) -> Self {
        let remote = Remote::new(session);
        let terminal = cx.new(|cx| TerminalView::new(remote.clone(), cx).expect("terminal"));
        let (tx, mut rx) = mpsc::unbounded::<Message>();
        cx.spawn(async move |this, cx| {
            while let Some(message) = rx.next().await {
                if this
                    .update(cx, |trail, cx| trail.handle(message, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        // The pinger, which also notices a link that has gone quiet.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PING).await;
                if this.update(cx, |trail, cx| trail.tick(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        let mut trail = Self {
            target,
            label,
            expanded: HashSet::from([root.clone()]),
            root,
            daemon: std::sync::Arc::new(daemon),
            tx,
            generation: 0,
            link: LinkState::Connecting {
                attempt: 0,
                since: Instant::now(),
                last_error: None,
            },
            remote,
            terminal,
            exited: None,
            listings: HashMap::new(),
            branch: None,
            status: HashMap::new(),
            git_micros: 0,
            git_in_flight: false,
            git_again: false,
            watching: None,
        };
        trail.connect(Duration::ZERO);
        trail
    }

    /// Starts a connection on a thread of its own, after `delay`.
    fn connect(&mut self, delay: Duration) {
        self.generation += 1;
        let generation = self.generation;
        let (target, daemon, tx) = (self.target.clone(), self.daemon.clone(), self.tx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let reader_tx = tx.clone();
            let result = Link::connect(&target, &daemon, move |delivery| {
                let _ = reader_tx.unbounded_send(Message::Delivery(generation, delivery));
            });
            let _ = tx.unbounded_send(match result {
                Ok(link) => Message::Connected(generation, link),
                Err(e) => Message::Failed(generation, e.to_string()),
            });
        });
    }

    /// The link is gone: try again, backing off to every 5 s.
    fn reconnect(&mut self, why: String) {
        let attempt = match &self.link {
            LinkState::Connecting { attempt, .. } => attempt + 1,
            LinkState::Up { .. } => 0,
        };
        let since = match &self.link {
            LinkState::Connecting { since, .. } => *since,
            LinkState::Up { .. } => Instant::now(),
        };
        eprintln!("link down: {why}");
        self.remote.set_sender(None);
        self.link = LinkState::Connecting {
            attempt,
            since,
            last_error: Some(why),
        };
        let delay = match attempt {
            0 => Duration::ZERO,
            n => Duration::from_millis(500 * 2u64.pow(n.min(4) - 1)).min(Duration::from_secs(5)),
        };
        self.connect(delay);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if let LinkState::Up {
            link, last_pong, ..
        } = &self.link
        {
            if last_pong.elapsed() > DEAD {
                self.reconnect(format!("no answer for {} s", DEAD.as_secs()));
                cx.notify();
                return;
            }
            let _ = link.sender().send(&Request::Ping { sent: now_micros() });
        }
        cx.notify();
    }

    fn send(&self, request: Request) {
        if let LinkState::Up { link, .. } = &self.link {
            let _ = link.sender().send(&request);
        }
    }

    fn handle(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Connected(generation, link) if generation == self.generation => {
                let connected_in = match &self.link {
                    LinkState::Connecting { since, .. } => since.elapsed(),
                    _ => Duration::ZERO,
                };
                eprintln!(
                    "connected in {} ms (deploy {:?}, hello {} ms), server pid {}",
                    connected_in.as_millis(),
                    link.timings.deploy.map(|d| d.as_millis()),
                    link.timings.hello.as_millis(),
                    link.server_pid
                );
                self.remote.set_sender(Some(link.sender()));
                self.link = LinkState::Up {
                    link,
                    last_pong: Instant::now(),
                    rtt: None,
                    connected_in,
                };
                let (cols, rows) = self.remote.size();
                self.send(Request::PtyOpen {
                    session: self.remote.session(),
                    cwd: self.root.clone(),
                    program: Vec::new(),
                    term: terminal::TERM.into(),
                    cols,
                    rows,
                });
                self.send(Request::Watch {
                    path: self.root.clone(),
                    all: false,
                });
                for dir in self.expanded.clone() {
                    self.send(Request::ListDir { path: dir });
                }
                self.git_in_flight = false;
                self.refresh_git();
            }
            Message::Failed(generation, why) if generation == self.generation => {
                self.reconnect(why);
            }
            Message::Delivery(generation, delivery) if generation == self.generation => {
                match delivery {
                    Delivery::Event(event) => self.event(event, cx),
                    Delivery::Closed(why) => self.reconnect(if why.is_empty() {
                        "link closed".into()
                    } else {
                        why
                    }),
                }
            }
            // From a link already replaced.
            _ => return,
        }
        cx.notify();
    }

    fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Pong { sent } => {
                if let LinkState::Up { last_pong, rtt, .. } = &mut self.link {
                    *last_pong = Instant::now();
                    *rtt = Some(Duration::from_micros(now_micros().saturating_sub(sent)));
                }
            }
            Event::PtyOpened { replay, .. } => {
                // Attached or new, the screen starts over, from the
                // session's recent output if it has any.
                self.exited = None;
                self.terminal.update(cx, |t, cx| {
                    t.reset(cx);
                    t.replay(&replay, cx);
                });
            }
            Event::PtyOutput { bytes, .. } => self.terminal.update(cx, |t, cx| t.feed(&bytes, cx)),
            Event::PtyExit { code, .. } => self.exited = Some(code),
            Event::DirListing {
                path,
                entries,
                error,
            } => {
                if let Some(error) = error {
                    eprintln!("{path}: {error}");
                }
                self.listings.insert(path, entries);
            }
            Event::GitStatus {
                branch,
                entries,
                error,
                micros,
                ..
            } => {
                self.git_in_flight = false;
                if let Some(error) = error {
                    eprintln!("git status: {error}");
                }
                self.branch = branch;
                self.git_micros = micros;
                self.status = entries
                    .into_iter()
                    .map(|e| {
                        (
                            format!("{}/{}", self.root, e.path.trim_end_matches('/')),
                            e.status,
                        )
                    })
                    .collect();
                if std::mem::take(&mut self.git_again) {
                    self.refresh_git();
                }
            }
            Event::Watching { dirs, micros, .. } => self.watching = Some((dirs, micros)),
            Event::Changed { paths } => {
                let mut dirs = HashSet::new();
                for path in &paths {
                    if let Some((parent, _)) = path.rsplit_once('/')
                        && self.listings.contains_key(parent)
                        && self.expanded.contains(parent)
                    {
                        dirs.insert(parent.to_string());
                    }
                }
                for dir in dirs {
                    self.send(Request::ListDir { path: dir });
                }
                self.refresh_git();
            }
            Event::Error { message } => eprintln!("ridged: {message}"),
            Event::Hello { .. } => {}
        }
    }

    /// One git status at a time; changes during one ask for another after.
    fn refresh_git(&mut self) {
        if self.git_in_flight {
            self.git_again = true;
            return;
        }
        self.git_in_flight = true;
        self.send(Request::GitStatus {
            path: self.root.clone(),
        });
    }

    fn toggle(&mut self, path: String, cx: &mut Context<Self>) {
        if !self.expanded.remove(&path) {
            self.expanded.insert(path.clone());
            self.send(Request::ListDir { path });
        }
        cx.notify();
    }

    fn capture_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        if m.control && m.shift && ev.keystroke.key == "d" {
            if let LinkState::Up { link, .. } = &mut self.link {
                eprintln!("dropping the link (Ctrl+Shift+D)");
                link.kill();
            }
            cx.stop_propagation();
        }
    }

    /// The status of a path, or of the changes under a folder.
    fn status_of(&self, path: &str, kind: Kind) -> Option<&str> {
        if let Some(status) = self.status.get(path) {
            return Some(status);
        }
        if kind == Kind::Dir {
            let prefix = format!("{path}/");
            if self.status.keys().any(|p| p.starts_with(&prefix)) {
                return Some("•");
            }
        }
        None
    }

    fn tree_rows(
        &self,
        dir: &str,
        depth: usize,
        cx: &mut Context<Self>,
        rows: &mut Vec<gpui::AnyElement>,
    ) {
        let Some(entries) = self.listings.get(dir) else {
            return;
        };
        for entry in entries {
            let path = format!("{dir}/{}", entry.name);
            let open = self.expanded.contains(&path);
            let status = self.status_of(&path, entry.kind);
            let color: Hsla = match status {
                Some("??") => rgb(0x98c379).into(),
                Some(s) if s.contains('D') => rgb(0xe06c75).into(),
                Some(s) if s.contains('A') => rgb(0x98c379).into(),
                Some(_) => rgb(0xe5c07b).into(),
                None => rgb(0xabb2bf).into(),
            };
            let icon = match (entry.kind, open) {
                (Kind::Dir, true) => "▾ ",
                (Kind::Dir, false) => "▸ ",
                _ => "  ",
            };
            let letters = match status {
                Some("•") | None => String::new(),
                Some(s) => s.trim().to_string(),
            };
            let mut row = div()
                .id(SharedString::from(path.clone()))
                .flex()
                .justify_between()
                .pl(px(8. + 12. * depth as f32))
                .pr(px(8.))
                .text_color(color)
                .hover(|s| s.bg(rgb(0x2c313a)))
                .child(
                    div()
                        .whitespace_nowrap()
                        .child(format!("{icon}{}", entry.name)),
                )
                .child(div().child(letters));
            if entry.kind == Kind::Dir {
                let target = path.clone();
                row = row
                    .on_click(cx.listener(move |trail, _, _, cx| trail.toggle(target.clone(), cx)));
            }
            rows.push(row.into_any_element());
            if entry.kind == Kind::Dir && open {
                self.tree_rows(&path, depth + 1, cx, rows);
            }
        }
    }

    fn status_line(&self) -> (String, Hsla) {
        match &self.link {
            LinkState::Up {
                rtt, connected_in, ..
            } => (
                format!(
                    "connected · round trip {} · connected in {} ms",
                    rtt.map(|r| format!("{:.1} ms", r.as_secs_f64() * 1000.0))
                        .unwrap_or("…".into()),
                    connected_in.as_millis()
                ),
                rgb(0x98c379).into(),
            ),
            LinkState::Connecting {
                attempt,
                since,
                last_error,
            } => (
                format!(
                    "{} for {:.0} s{}",
                    if *attempt == 0 && last_error.is_none() {
                        "connecting"
                    } else {
                        "reconnecting"
                    },
                    since.elapsed().as_secs_f64(),
                    last_error
                        .as_ref()
                        .map(|e| format!(" · {}", e.lines().next().unwrap_or("")))
                        .unwrap_or_default()
                ),
                rgb(0xe5c07b).into(),
            ),
        }
    }
}

impl Render for Trail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = Vec::new();
        self.tree_rows(&self.root.clone(), 0, cx, &mut rows);
        let (status, status_color) = self.status_line();
        let changed = self.status.len();
        let watching = self
            .watching
            .map(|(dirs, micros)| format!("watching {dirs} folders ({} ms)", micros / 1000))
            .unwrap_or_default();
        let exited = self.exited.map(|code| {
            format!(
                " · shell exited ({})",
                code.map(|c| c.to_string()).unwrap_or("?".into())
            )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1e2127))
            .text_color(rgb(0xabb2bf))
            .font_family("JetBrainsMono Nerd Font")
            .text_size(px(12.))
            .capture_key_down(cx.listener(Self::capture_key))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(280.))
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(rgb(0x333842))
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(6.))
                                    .border_b_1()
                                    .border_color(rgb(0x333842))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .child(self.label.clone()),
                                    )
                                    .child(self.root.clone())
                                    .child(format!(
                                        " {} · {changed} changed · git {} ms",
                                        self.branch.clone().unwrap_or("-".into()),
                                        self.git_micros / 1000
                                    )),
                            )
                            .child(
                                div()
                                    .id("tree")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .py(px(4.))
                                    .children(rows),
                            ),
                    )
                    .child(div().flex_1().min_w_0().child(self.terminal.clone())),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px(px(8.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(rgb(0x333842))
                    .child(
                        div()
                            .text_color(status_color)
                            .child(format!("{status}{}", exited.unwrap_or_default())),
                    )
                    .child(format!("{watching} · Ctrl+Shift+D drops the link")),
            )
    }
}

fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64
}
