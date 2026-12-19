//! What a network outage does, through `checks/slow-link.py`: a link cut
//! outright, and a link that stalls, as when a laptop changes networks or
//! sleeps. Measures how long each takes to notice and to come back from,
//! and whether the terminal kept running and nothing it printed was lost.
//!
//! outage <target through the proxy> <proxy pid>
//!
//! The client pings every 500 ms and gives up on a link after 3 s without
//! an answer, as the app would; ssh's own keepalives take about 10 s.

use client::link::{Daemon, Delivery, Link, Sender, Target};
use proto::{Event, Request};
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

const SESSION: &str = "outage";
const PING: Duration = Duration::from_millis(500);
const DEAD: Duration = Duration::from_secs(3);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let target = Target::parse(&args[0]).unwrap();
    let proxy: i32 = args[1].parse().unwrap();
    let daemon = Daemon::load(&std::env::var("RIDGED").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/x86_64-unknown-linux-musl/release/ridged"
        )
        .into()
    }))
    .unwrap();

    let (mut link, mut events) = connect(&target, &daemon);
    // A counter, one line every 100 ms, to show whether anything is lost.
    open(
        &link.sender(),
        &[
            "sh",
            "-c",
            "i=0; while :; do i=$((i+1)); echo n=$i; sleep 0.1; done",
        ],
    );
    wait_for(&events, |e| matches!(e, Event::PtyOpened { .. }));
    let mut seen = Counter::default();

    for (what, signal) in [("cut", libc::SIGUSR2), ("stall", libc::SIGUSR1)] {
        run(&link.sender(), &events, &mut seen, Duration::from_secs(2));
        let started = Instant::now();
        unsafe { libc::kill(proxy, signal) };
        let why = run(&link.sender(), &events, &mut seen, Duration::from_secs(60));
        let noticed = started.elapsed();
        link.kill();
        drop(link);
        if what == "stall" {
            // The network comes back 5 s after it stalled.
            std::thread::sleep(Duration::from_secs(5).saturating_sub(started.elapsed()));
            unsafe { libc::kill(proxy, libc::SIGUSR1) };
        }
        let reconnecting = Instant::now();
        (link, events) = connect(&target, &daemon);
        open(&link.sender(), &[]);
        let Event::PtyOpened {
            attached, replay, ..
        } = wait_for(&events, |e| matches!(e, Event::PtyOpened { .. }))
        else {
            unreachable!()
        };
        seen.take(&String::from_utf8_lossy(&replay));
        let reconnected = reconnecting.elapsed();
        let before = seen.last;
        run(
            &link.sender(),
            &events,
            &mut seen,
            Duration::from_millis(500),
        );
        println!(
            "{what:5}  noticed in {:.1} s ({why}); reconnected in {} ms; attached {attached}; counter {} -> {}, {} gaps",
            noticed.as_secs_f64(),
            reconnected.as_millis(),
            before,
            seen.last,
            seen.gaps,
        );
    }
    link.sender()
        .send(&Request::PtyClose {
            session: SESSION.into(),
        })
        .unwrap();
}

/// Tracks the counter's lines, across reconnects, through the replay.
#[derive(Default)]
struct Counter {
    partial: String,
    last: u64,
    gaps: u64,
}

impl Counter {
    fn take(&mut self, text: &str) {
        self.partial.push_str(text);
        while let Some(end) = self.partial.find('\n') {
            let line: String = self.partial.drain(..=end).collect();
            if let Some(n) = line
                .trim()
                .strip_prefix("n=")
                .and_then(|n| n.parse::<u64>().ok())
            {
                // The replay repeats lines already seen: skip those.
                if n > self.last {
                    if self.last != 0 && n != self.last + 1 {
                        self.gaps += 1;
                    }
                    self.last = n;
                }
            }
        }
    }
}

/// Pumps the link for `for_`, pinging; returns why it ended early, if it did.
fn run(send: &Sender, events: &Receiver<Delivery>, seen: &mut Counter, for_: Duration) -> String {
    let started = Instant::now();
    let mut last_pong = Instant::now();
    let mut next_ping = Instant::now();
    loop {
        let now = Instant::now();
        if now - started >= for_ {
            return "ran out".into();
        }
        if now - last_pong >= DEAD {
            return "no pong for 3 s".into();
        }
        if now >= next_ping {
            let _ = send.send(&Request::Ping { sent: 0 });
            next_ping = now + PING;
        }
        match events.recv_timeout(Duration::from_millis(50)) {
            Ok(Delivery::Event(Event::Pong { .. })) => last_pong = Instant::now(),
            Ok(Delivery::Event(Event::PtyOutput { bytes, .. })) => {
                seen.take(&String::from_utf8_lossy(&bytes))
            }
            Ok(Delivery::Event(_)) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Delivery::Closed(why)) => {
                return format!(
                    "link closed{}",
                    if why.is_empty() {
                        String::new()
                    } else {
                        format!(": {why}")
                    }
                );
            }
            Err(RecvTimeoutError::Disconnected) => return "reader gone".into(),
        }
    }
}

fn open(send: &Sender, program: &[&str]) {
    send.send(&Request::PtyOpen {
        session: SESSION.into(),
        cwd: "/".into(),
        program: program.iter().map(|s| s.to_string()).collect(),
        term: "xterm-256color".into(),
        cols: 80,
        rows: 24,
    })
    .unwrap();
}

fn connect(target: &Target, daemon: &Daemon) -> (Link, Receiver<Delivery>) {
    // Retry until the network is back.
    loop {
        let (tx, rx) = mpsc::channel();
        match Link::connect(target, daemon, move |d| {
            let _ = tx.send(d);
        }) {
            Ok(link) => return (link, rx),
            Err(e) => {
                eprintln!("connect failed, retrying: {e}");
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}

fn wait_for(events: &Receiver<Delivery>, want: impl Fn(&Event) -> bool) -> Event {
    loop {
        match events.recv_timeout(Duration::from_secs(10)) {
            Ok(Delivery::Event(e)) if want(&e) => return e,
            Ok(Delivery::Event(_)) => {}
            other => panic!("waiting: {}", matches!(other, Ok(Delivery::Closed(_)))),
        }
    }
}
