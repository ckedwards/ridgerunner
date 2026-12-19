//! Measures a target end to end: deploying `ridged`, connecting, round trips,
//! listing a folder, git status, keystroke echo in a terminal, the watcher,
//! and a dropped link: reconnecting and finding the terminal as it was.
//!
//! check <target> <repo path on the target> [--fresh]

use client::link::{Daemon, Delivery, Link, Target, undeploy};
use proto::{Event, Request};
use std::{
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SESSION: &str = "check";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(target), Some(repo)) = (args.first(), args.get(1)) else {
        eprintln!("check <target> <repo path on the target> [--fresh]");
        std::process::exit(2);
    };
    let fresh = args.iter().any(|a| a == "--fresh");
    let target = Target::parse(target).unwrap_or_else(|e| fail(&e));
    let daemon = Daemon::load(&daemon_path()).unwrap_or_else(|e| fail(&format!("ridged: {e}")));
    println!("target {target:?}, ridged build {}", daemon.build);

    if fresh {
        undeploy(&target, &daemon).unwrap_or_else(|e| fail(&e.to_string()));
    }
    let (mut link, events) = connect(&target, &daemon);
    let t = &link.timings;
    if let Some(deploy) = t.deploy {
        println!(
            "deploy      {} (copying {} KiB)",
            ms(deploy),
            daemon.bytes.len() / 1024
        );
    }
    println!(
        "hello       {}  (server pid {})",
        ms(t.hello),
        link.server_pid
    );
    let send = link.sender();

    // Round trips.
    let mut trips = Vec::new();
    for _ in 0..50 {
        let sent = now_micros();
        send.send(&Request::Ping { sent }).unwrap();
        wait(
            &events,
            |e| matches!(e, Event::Pong { sent: s } if *s == sent),
        );
        trips.push(Duration::from_micros(now_micros() - sent));
    }
    println!("round trip  {}", spread(&mut trips));

    // A folder and git status.
    let started = Instant::now();
    send.send(&Request::ListDir { path: repo.clone() }).unwrap();
    let listing = wait(&events, |e| matches!(e, Event::DirListing { .. }));
    if let Event::DirListing { entries, error, .. } = listing {
        println!(
            "list dir    {}  ({} entries{})",
            ms(started.elapsed()),
            entries.len(),
            error.map(|e| format!(", {e}")).unwrap_or_default()
        );
    }
    let started = Instant::now();
    send.send(&Request::GitStatus { path: repo.clone() })
        .unwrap();
    let status = wait(&events, |e| matches!(e, Event::GitStatus { .. }));
    if let Event::GitStatus {
        branch,
        entries,
        error,
        micros,
        ..
    } = status
    {
        println!(
            "git status  {}  (git itself {}; branch {}, {} changed{})",
            ms(started.elapsed()),
            ms(Duration::from_micros(micros)),
            branch.unwrap_or("-".into()),
            entries.len(),
            error.map(|e| format!(", {e}")).unwrap_or_default()
        );
    }

    // A terminal: keystroke echo.
    send.send(&Request::PtyClose {
        session: SESSION.into(),
    })
    .ok();
    send.send(&Request::PtyOpen {
        session: SESSION.into(),
        cwd: repo.clone(),
        program: vec!["sh".into()],
        term: "xterm-256color".into(),
        cols: 80,
        rows: 24,
    })
    .unwrap();
    wait(&events, |e| {
        matches!(
            e,
            Event::PtyOpened {
                attached: false,
                ..
            }
        )
    });
    drain(&events, Duration::from_millis(300));
    let mut echoes = Vec::new();
    for _ in 0..30 {
        let started = Instant::now();
        input(&send, "x");
        wait(&events, |e| output(e).contains('x'));
        echoes.push(started.elapsed());
    }
    input(&send, "\x15"); // Ctrl+U: clear the line.
    println!("key echo    {}", spread(&mut echoes));

    // The watcher.
    let dir = format!("/tmp/ridge-spike-watch-{}", std::process::id());
    input(&send, &format!("mkdir -p {dir}\n"));
    drain(&events, Duration::from_millis(300));
    send.send(&Request::Watch {
        path: dir.clone(),
        all: false,
    })
    .unwrap();
    drain(&events, Duration::from_millis(200));
    let started = Instant::now();
    input(&send, &format!("touch {dir}/a\n"));
    wait(
        &events,
        |e| matches!(e, Event::Changed { paths } if paths.iter().any(|p| p.ends_with("/a"))),
    );
    println!(
        "watch       {}  (typing the touch to the change arriving)",
        ms(started.elapsed())
    );
    input(&send, &format!("rm -r {dir}\n"));
    for all in [false, true] {
        send.send(&Request::Watch {
            path: repo.clone(),
            all,
        })
        .unwrap();
        if let Event::Watching { dirs, micros, .. } =
            wait(&events, |e| matches!(e, Event::Watching { .. }))
        {
            println!(
                "watch repo  {} for {dirs} folders ({})",
                ms(Duration::from_micros(micros)),
                if all {
                    "everything"
                } else {
                    "what git doesn't ignore"
                }
            );
        }
    }

    // The shell's pid, then drop the link.
    let before = shell_pid(&send, &events);
    let first_server = link.server_pid;
    link.kill();
    wait_closed(&events);
    drop(link);

    // Reconnect: the server, the session and the shell are the same, and
    // the replay holds what came before.
    let started = Instant::now();
    let (link, events) = connect(&target, &daemon);
    let send = link.sender();
    send.send(&Request::PtyOpen {
        session: SESSION.into(),
        cwd: repo.clone(),
        program: vec!["sh".into()],
        term: "xterm-256color".into(),
        cols: 80,
        rows: 24,
    })
    .unwrap();
    let Event::PtyOpened {
        attached, replay, ..
    } = wait(&events, |e| matches!(e, Event::PtyOpened { .. }))
    else {
        unreachable!()
    };
    let replay = String::from_utf8_lossy(&replay).into_owned();
    let reconnect = started.elapsed();
    let after = shell_pid(&send, &events);
    println!(
        "reconnect   {}  (same server: {}, attached: {attached}, replay {} bytes with the old output: {}, same shell: {})",
        ms(reconnect),
        link.server_pid == first_server,
        replay.len(),
        replay.contains(&format!("pid={before}")),
        before == after,
    );
    send.send(&Request::PtyClose {
        session: SESSION.into(),
    })
    .unwrap();
    wait(&events, |e| matches!(e, Event::PtyExit { .. }));
    println!("ok");
}

fn connect(target: &Target, daemon: &Daemon) -> (Link, Receiver<Delivery>) {
    let (tx, rx) = mpsc::channel();
    let link = Link::connect(target, daemon, move |d| {
        let _ = tx.send(d);
    })
    .unwrap_or_else(|e| fail(&e.to_string()));
    (link, rx)
}

fn daemon_path() -> String {
    std::env::var("RIDGED").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/x86_64-unknown-linux-musl/release/ridged"
        )
        .into()
    })
}

fn input(send: &client::link::Sender, text: &str) {
    send.send(&Request::PtyInput {
        session: SESSION.into(),
        bytes: text.as_bytes().to_vec(),
    })
    .unwrap();
}

fn shell_pid(send: &client::link::Sender, events: &Receiver<Delivery>) -> String {
    input(send, "echo pid=$$\n");
    let mut seen = String::new();
    loop {
        seen.push_str(&output(&wait(events, |e| {
            matches!(e, Event::PtyOutput { .. })
        })));
        // The echo of the typed line has `$$`; the shell's answer has digits.
        if let Some(i) = seen.find("pid=") {
            let digits: String = seen[i + 4..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if !digits.is_empty() && seen[i + 4 + digits.len()..].contains('\n') {
                return digits;
            }
            if seen[i + 4..].starts_with("$$") {
                seen.replace_range(..i + 6, "");
            }
        }
    }
}

fn output(event: &Event) -> String {
    match event {
        Event::PtyOutput { bytes, .. } => String::from_utf8_lossy(bytes).into_owned(),
        _ => String::new(),
    }
}

fn wait(events: &Receiver<Delivery>, want: impl Fn(&Event) -> bool) -> Event {
    loop {
        match events.recv_timeout(Duration::from_secs(10)) {
            Ok(Delivery::Event(Event::Error { message })) => fail(&message),
            Ok(Delivery::Event(event)) if want(&event) => return event,
            Ok(Delivery::Event(_)) => {}
            Ok(Delivery::Closed(why)) => fail(&format!("link closed: {why}")),
            Err(_) => fail("timed out"),
        }
    }
}

fn wait_closed(events: &Receiver<Delivery>) {
    while let Ok(delivery) = events.recv_timeout(Duration::from_secs(10)) {
        if matches!(delivery, Delivery::Closed(_)) {
            return;
        }
    }
    fail("the link didn't close");
}

fn drain(events: &Receiver<Delivery>, for_: Duration) {
    let until = Instant::now() + for_;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if events.recv_timeout(left).is_err() {
            break;
        }
    }
}

fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros() as u64
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

fn spread(samples: &mut [Duration]) -> String {
    samples.sort();
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q).round() as usize];
    format!("median {}, p95 {}", ms(at(0.5)), ms(at(0.95)))
}

fn fail(why: &str) -> ! {
    eprintln!("check: {why}");
    std::process::exit(1);
}
