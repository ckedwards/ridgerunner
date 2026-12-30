//! `ridged stop`, on a real server: a copy of the binary with a line added
//! at its end, as `scripts/dev.sh` does, which makes it a build of its own,
//! so the test never touches a server in use.
#![cfg(target_os = "linux")]

use proto::{Event, Request, read_frame, write_frame};
use std::{
    io::Write,
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

/// A build of its own, and its server, both gone when dropped.
struct Ridged {
    dir: PathBuf,
    build: String,
    server: Option<Child>,
}

impl Ridged {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ridged-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes = std::fs::read(env!("CARGO_BIN_EXE_ridged")).unwrap();
        bytes.extend_from_slice(format!("\ntest build: {}\n", dir.display()).as_bytes());
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o755)
            .open(dir.join("ridged"))
            .unwrap()
            .write_all(&bytes)
            .unwrap();
        Self {
            build: proto::build_id(&bytes),
            dir,
            server: None,
        }
    }

    /// Its server's socket, control socket or log.
    fn file(&self, end: &str) -> PathBuf {
        // SAFETY: getuid only reads.
        let uid = unsafe { libc::getuid() };
        PathBuf::from(format!(
            "/tmp/ridgerunner-{uid}/ridged-{}.{end}",
            self.build
        ))
    }

    fn command(&self, word: &str) -> Command {
        let mut command = Command::new(self.dir.join("ridged"));
        command.arg(word).stderr(Stdio::null());
        command
    }

    fn stop(&self) -> Output {
        self.command("stop").output().unwrap()
    }
}

impl Drop for Ridged {
    fn drop(&mut self) {
        if let Some(server) = &mut self.server {
            let _ = server.kill();
            let _ = server.wait();
        }
        for end in ["sock", "ctl", "log"] {
            let _ = std::fs::remove_file(self.file(end));
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "not in time: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn running(pid: &str) -> bool {
    Path::new("/proc").join(pid).exists()
}

#[test]
fn stop_ends_the_server_its_sessions_and_what_they_started() {
    let mut ridged = Ridged::new("stop");
    ridged.server = Some(ridged.command("serve").spawn().unwrap());
    // Before the app connects: finding none, `connect` would start another,
    // which could come up only after the stop, with sockets of its own.
    until("the server listening", || {
        UnixStream::connect(ridged.file("ctl")).is_ok()
    });

    // An app opens a session, and stays attached to it.
    let mut app = (ridged.command("connect"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut to, mut from) = (app.stdin.take().unwrap(), app.stdout.take().unwrap());
    write_frame(&mut to, &Request::Hello).unwrap();
    let Some(Event::Hello { build, server_pid }) = read_frame(&mut from).unwrap() else {
        panic!("no hello");
    };
    let server = ridged.server.as_mut().unwrap();
    assert_eq!((build, server_pid), (ridged.build.clone(), server.id()));

    // A job in a session of its own, which shrugs off a hangup.
    let pid_file = ridged.dir.join("pid");
    let script = ridged.dir.join("script");
    let job = format!(
        "trap '' HUP\nsetsid sh -c 'echo $$ >{0}.new; mv {0}.new {0}; exec sleep 300' &\nexec cat\n",
        pid_file.display()
    );
    std::fs::write(&script, job).unwrap();
    let open = Request::PtyOpen {
        session: "s".into(),
        cwd: vec!["/".into()],
        command: Some(format!("sh {}", script.display())),
        env: Vec::new(),
        term: "xterm-256color".into(),
        cols: 80,
        rows: 24,
        attach_only: false,
        owner: "app".into(),
        take_over: false,
        record: None,
    };
    write_frame(&mut to, &open).unwrap();
    until("the job started", || pid_file.exists());
    let job = std::fs::read_to_string(&pid_file).unwrap();
    let job = job.trim();
    assert!(running(job));

    assert!(ridged.stop().status.success());
    let server = ridged.server.as_mut().unwrap();
    until("the server gone", || server.try_wait().unwrap().is_some());
    until("the job gone", || !running(job));
    for end in ["sock", "ctl"] {
        assert!(!ridged.file(end).exists(), "its {end} is left");
    }
    until("the app's link gone", || app.try_wait().unwrap().is_some());

    // With no server, there's nothing to do, and none is started.
    assert!(ridged.stop().status.success());
    assert!(!ridged.file("sock").exists());
}
