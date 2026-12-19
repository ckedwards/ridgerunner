//! `ridged`, the daemon: files, git status, a watcher and terminal
//! sessions, for one user on one host or in one container.
//!
//! - `ridged connect` is what the app runs over `ssh` or `docker exec`: it
//!   passes its stdin and stdout through to the server's socket, starting the
//!   server first if none is running. A dropped link ends only this process.
//! - `ridged serve` is the server: it outlives connections, so terminal
//!   sessions do too, and a client that connects again attaches to them.
//!
//! - `ridged hook <state>` is what an agent's hooks run, in a session: it
//!   tells the server the agent's state, from the session named in
//!   `RIDGE_SESSION`. It never fails the hook.
//!
//! Each build runs a server of its own, on a socket named by its build id, so
//! the app's copy always talks to a server of the same build.

use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use proto::{AgentState, Entry, Event, GitEntry, Kind, Place, Request, read_frame, write_frame};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    time::{Duration, Instant},
};

/// How much of a session's output is kept, to replay to a client that
/// attaches.
const REPLAY_BYTES: usize = 1024 * 1024;

fn main() {
    let build = proto::build_id(&std::fs::read("/proc/self/exe").expect("read own executable"));
    match std::env::args().nth(1).as_deref() {
        Some("serve") => serve(&build),
        Some("connect") | None => connect(&build),
        Some("build") => println!("{build}"),
        Some("hook") => hook(&build, std::env::args().nth(2).as_deref().unwrap_or("")),
        Some(other) => {
            eprintln!("ridged: unknown command {other}; use connect, serve, hook or build");
            std::process::exit(2);
        }
    }
}

/// Where the server's socket and log live: `/tmp/ridgerunner-<uid>`, not
/// `XDG_RUNTIME_DIR`, which logind deletes when the user's last session on
/// the host ends, taking the socket of a server that outlives it. Refused
/// unless it is ours and private.
fn runtime_dir() -> PathBuf {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let uid = unsafe { libc::getuid() };
    let dir = PathBuf::from(format!("/tmp/ridgerunner-{uid}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() && m.uid() == uid && m.permissions().mode() & 0o077 == 0 => dir,
        _ => {
            eprintln!("ridged: {} isn't a private folder of ours", dir.display());
            std::process::exit(1);
        }
    }
}

fn socket_path(build: &str) -> PathBuf {
    runtime_dir().join(format!("ridged-{build}.sock"))
}

// ---------------------------------------------------------------------------
// connect
// ---------------------------------------------------------------------------

fn connect(build: &str) {
    let socket = socket_path(build);
    let stream = UnixStream::connect(&socket).or_else(|_| {
        start_server(build);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => return Ok(stream),
                Err(e) if Instant::now() > deadline => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let stream = match stream {
        Ok(stream) => stream,
        Err(e) => {
            eprintln!(
                "ridged: can't reach the server at {}: {e}",
                socket.display()
            );
            std::process::exit(1);
        }
    };
    let mut to_server = stream.try_clone().expect("clone socket");
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if to_server.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        // The app went away: so does this connection, and the server
        // detaches its sessions.
        let _ = to_server.shutdown(std::net::Shutdown::Both);
    });
    let mut from_server = stream;
    let mut stdout = std::io::stdout().lock();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match from_server.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if stdout
                    .write_all(&buffer[..n])
                    .and_then(|_| stdout.flush())
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}

/// Reports an agent's state for its session. Quiet whatever happens, and
/// always a success, so a hook never gets in the agent's way.
fn hook(build: &str, word: &str) {
    // The hook's input, read in full so the agent never blocks writing it.
    let mut input = String::new();
    let _ = std::io::stdin().lock().read_to_string(&mut input);
    let state = match word {
        "tool" => Some(tool_state(&input)),
        word => AgentState::from_word(word),
    };
    let (Ok(session), Some(state)) = (std::env::var("RIDGE_SESSION"), state) else {
        return;
    };
    let uid = unsafe { libc::getuid() };
    let socket = PathBuf::from(format!("/tmp/ridgerunner-{uid}/ridged-{build}.sock"));
    if let Ok(mut stream) = UnixStream::connect(socket) {
        let _ = write_frame(&mut stream, &Request::AgentState { session, state });
    }
}

/// A tool about to run means work, except the tools that wait on the user:
/// a question for them, or a plan to approve. Read from Claude Code's
/// PreToolUse input, which names the tool as `"tool_name":"…"`.
fn tool_state(input: &str) -> AgentState {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let waits = ["AskUserQuestion", "ExitPlanMode"]
        .iter()
        .any(|tool| compact.contains(&format!(r#""tool_name":"{tool}""#)));
    if waits {
        AgentState::NeedsYou
    } else {
        AgentState::Working
    }
}

/// Starts `ridged serve` in a session of its own, so it outlives this
/// process, the SSH connection and the `docker exec` that started it.
fn start_server(build: &str) {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(runtime_dir().join(format!("ridged-{build}.log")))
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());
    let exe = std::env::current_exe().unwrap_or_else(|_| "/proc/self/exe".into());
    let mut command = Command::new(exe);
    command
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    // SAFETY: setsid only, between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if let Err(e) = command.spawn() {
        eprintln!("ridged: can't start the server: {e}");
    }
}

// ---------------------------------------------------------------------------
// serve
// ---------------------------------------------------------------------------

struct Server {
    build: String,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    next_client: AtomicU64,
}

struct Session {
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    state: Mutex<SessionState>,
}

#[derive(Default)]
struct SessionState {
    replay: VecDeque<u8>,
    /// The agent's last reported state, and when.
    agent: Option<(AgentState, Instant)>,
    /// The client the output goes to, if one is attached.
    attached: Option<(u64, Sender<Event>)>,
}

fn serve(build: &str) {
    let socket = socket_path(build);
    if UnixStream::connect(&socket).is_ok() {
        return; // Another server of this build is running.
    }
    let _ = std::fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("ridged: can't listen on {}: {e}", socket.display());
            std::process::exit(1);
        }
    };
    eprintln!(
        "ridged {build}: serving on {} (pid {})",
        socket.display(),
        std::process::id()
    );
    let server = Arc::new(Server {
        build: build.to_string(),
        sessions: Mutex::default(),
        next_client: AtomicU64::new(1),
    });
    for stream in listener.incoming().flatten() {
        let server = server.clone();
        std::thread::spawn(move || client(&server, stream));
    }
}

/// One connection, until it closes.
fn client(server: &Arc<Server>, stream: UnixStream) {
    let id = server.next_client.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<Event>();
    let mut writer = stream.try_clone().expect("clone socket");
    let writing = std::thread::spawn(move || {
        for event in rx {
            if write_frame(&mut writer, &event).is_err() {
                break;
            }
        }
    });
    let mut reader = std::io::BufReader::new(stream);
    let mut watchers = Vec::new();
    while let Ok(Some(request)) = read_frame::<Request>(&mut reader) {
        handle(server, id, &tx, &mut watchers, request);
    }
    // Gone: its sessions go on, detached.
    for session in server.sessions.lock().unwrap().values() {
        let mut state = session.state.lock().unwrap();
        if state
            .attached
            .as_ref()
            .is_some_and(|(client, _)| *client == id)
        {
            state.attached = None;
        }
    }
    drop(tx);
    let _ = writing.join();
}

fn handle(
    server: &Arc<Server>,
    client: u64,
    tx: &Sender<Event>,
    watchers: &mut Vec<Arc<Mutex<notify::RecommendedWatcher>>>,
    request: Request,
) {
    let send = |event: Event| {
        let _ = tx.send(event);
    };
    match request {
        Request::Hello { .. } => send(Event::Hello {
            build: server.build.clone(),
            server_pid: std::process::id(),
        }),
        Request::Ping { sent } => send(Event::Pong { sent }),
        Request::ListDir { path } => send(list_dir(&path)),
        Request::GitStatus { path } => {
            // git can take a while: pings and terminal input go on meanwhile.
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(git_status(&path));
            });
        }
        Request::Watch { path, all } => match watch(&path, all, tx.clone()) {
            Ok(watcher) => watchers.push(watcher),
            Err(e) => send(Event::Error {
                message: format!("can't watch {path}: {e}"),
            }),
        },
        Request::PtyOpen {
            session,
            cwd,
            command,
            term,
            cols,
            rows,
        } => {
            if let Err(e) = pty_open(
                server, client, tx, &session, &cwd, command, &term, cols, rows,
            ) {
                send(Event::Error {
                    message: format!("can't start the terminal: {e}"),
                });
            }
        }
        Request::PtyInput { session, bytes } => {
            if let Some(s) = server.sessions.lock().unwrap().get(&session).cloned() {
                let _ = s.writer.lock().unwrap().write_all(&bytes);
            }
        }
        Request::PtyResize {
            session,
            cols,
            rows,
        } => {
            if let Some(s) = server.sessions.lock().unwrap().get(&session).cloned() {
                let _ = s.master.lock().unwrap().resize(size(cols, rows));
            }
        }
        Request::PtyClose { session } => {
            if let Some(s) = server.sessions.lock().unwrap().get(&session).cloned() {
                let _ = s.killer.lock().unwrap().kill();
            }
        }
        Request::Probe { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = probe(&path);
                let _ = tx.send(Event::Probed { path, result });
            });
        }
        Request::Branches { path } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(branches(&path));
            });
        }
        Request::WorktreeAdd { path, branch, base } => {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let result = worktree_add(&path, &branch, &base);
                let _ = tx.send(Event::WorktreeAdded {
                    path,
                    branch,
                    result,
                });
            });
        }
        Request::AgentState { session, state } => {
            if let Some(s) = server.sessions.lock().unwrap().get(&session).cloned() {
                let mut s = s.state.lock().unwrap();
                s.agent = Some((state, Instant::now()));
                if let Some((_, tx)) = &s.attached {
                    let _ = tx.send(Event::AgentState { session, state });
                }
            }
        }
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[allow(clippy::too_many_arguments)]
fn pty_open(
    server: &Arc<Server>,
    client: u64,
    tx: &Sender<Event>,
    name: &str,
    cwd: &str,
    line: Option<String>,
    term: &str,
    cols: u16,
    rows: u16,
) -> Result<(), Box<dyn std::error::Error>> {
    // Attach to it if it exists: its replay first, under the lock, so no
    // output is lost or sent twice.
    if let Some(session) = server.sessions.lock().unwrap().get(name).cloned() {
        {
            let mut state = session.state.lock().unwrap();
            let _ = tx.send(Event::PtyOpened {
                session: name.into(),
                attached: true,
                replay: state.replay.iter().copied().collect(),
                agent: state
                    .agent
                    .map(|(agent, at)| (agent, at.elapsed().as_secs())),
            });
            state.attached = Some((client, tx.clone()));
        }
        session.master.lock().unwrap().resize(size(cols, rows))?;
        return Ok(());
    }

    let pty = native_pty_system().openpty(size(cols, rows))?;
    // The user's login shell, for the environment a login gives, running
    // the command if there is one.
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(passwd_shell)
        .filter(|s| Path::new(s).exists())
        .unwrap_or_else(|| "/bin/sh".into());
    let mut command = CommandBuilder::new(shell);
    command.arg("-l");
    if let Some(line) = line {
        command.arg("-c");
        command.arg(format!("exec {line}"));
    }
    command.env("TERM", term);
    // For the agent's hooks: which session this is, and how to report.
    command.env("RIDGE_SESSION", name);
    if let Ok(exe) = std::env::current_exe() {
        command.env("RIDGED", exe);
    }
    command.env("COLORTERM", "truecolor");
    command.cwd(if Path::new(cwd).is_dir() { cwd } else { "/" });
    let mut child = pty.slave.spawn_command(command)?;
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader()?;
    let session = Arc::new(Session {
        writer: Mutex::new(pty.master.take_writer()?),
        killer: Mutex::new(child.clone_killer()),
        master: Mutex::new(pty.master),
        state: Mutex::new(SessionState {
            replay: VecDeque::new(),
            agent: None,
            attached: Some((client, tx.clone())),
        }),
    });
    server
        .sessions
        .lock()
        .unwrap()
        .insert(name.into(), session.clone());
    let _ = tx.send(Event::PtyOpened {
        session: name.into(),
        attached: false,
        replay: Vec::new(),
        agent: None,
    });

    let server = server.clone();
    let name = name.to_string();
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut state = session.state.lock().unwrap();
                    state.replay.extend(&buffer[..n]);
                    let excess = state.replay.len().saturating_sub(REPLAY_BYTES);
                    state.replay.drain(..excess);
                    if let Some((_, tx)) = &state.attached {
                        let _ = tx.send(Event::PtyOutput {
                            session: name.clone(),
                            bytes: buffer[..n].to_vec(),
                        });
                    }
                }
            }
        }
        let code = child.wait().ok().map(|status| status.exit_code());
        server.sessions.lock().unwrap().remove(&name);
        if let Some((_, tx)) = &session.state.lock().unwrap().attached {
            let _ = tx.send(Event::PtyExit {
                session: name.clone(),
                code,
            });
        }
    });
    Ok(())
}

/// The user's shell from the password database: `docker exec` sets no
/// `SHELL`.
fn passwd_shell() -> Option<String> {
    // SAFETY: getpwuid's result is read before any other call could reuse it.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr((*entry).pw_shell)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

fn list_dir(path: &str) -> Event {
    let read = match std::fs::read_dir(path) {
        Ok(read) => read,
        Err(e) => {
            return Event::DirListing {
                path: path.into(),
                entries: Vec::new(),
                error: Some(e.to_string()),
            };
        }
    };
    let mut entries: Vec<Entry> = read
        .flatten()
        .map(|entry| {
            let file_type = entry.file_type().ok();
            let kind = match file_type {
                Some(t) if t.is_symlink() => Kind::Symlink,
                Some(t) if t.is_dir() => Kind::Dir,
                Some(t) if t.is_file() => Kind::File,
                _ => Kind::Other,
            };
            Entry {
                name: entry.file_name().to_string_lossy().into_owned(),
                kind,
                size: entry.metadata().map(|m| m.len()).unwrap_or(0),
            }
        })
        .collect();
    entries.sort_by(|a, b| (a.kind != Kind::Dir, &a.name).cmp(&(b.kind != Kind::Dir, &b.name)));
    Event::DirListing {
        path: path.into(),
        entries,
        error: None,
    }
}

/// What is at a path that may become a workspace.
fn probe(path: &str) -> Result<Place, String> {
    let expanded = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = std::env::var("HOME").map_err(|_| "no home folder here".to_string())?;
            format!("{home}{rest}")
        }
        _ => path.to_string(),
    };
    if !expanded.starts_with('/') {
        return Err(format!("{path} isn't a full path"));
    }
    let resolved = std::fs::canonicalize(&expanded).map_err(|e| format!("{path}: {e}"))?;
    if !resolved.is_dir() {
        return Err(format!("{path} isn't a folder"));
    }
    let resolved = resolved.to_string_lossy().into_owned();
    let git = git(&resolved, &["rev-parse", "--show-toplevel"]).is_ok();
    let devcontainer = Path::new(&resolved)
        .join(".devcontainer/devcontainer.json")
        .is_file()
        || Path::new(&resolved).join(".devcontainer.json").is_file();
    Ok(Place {
        path: resolved,
        git,
        devcontainer,
    })
}

/// Runs git in `path`, for its output, or what it said on failing.
fn git(path: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

fn branches(path: &str) -> Event {
    let listed = git(
        path,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)",
            "refs/heads",
        ],
    );
    let current = git(path, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .filter(|b| !b.is_empty());
    match listed {
        Ok(text) => Event::Branches {
            path: path.into(),
            current,
            branches: text.lines().map(str::to_string).collect(),
            error: None,
        },
        Err(e) => Event::Branches {
            path: path.into(),
            current: None,
            branches: Vec::new(),
            error: Some(e),
        },
    }
}

/// `<repo>.worktrees/<branch>`, with the branch's slashes as dashes, made
/// with `--lock` so git in another worktree's container never prunes it.
fn worktree_add(path: &str, branch: &str, base: &str) -> Result<String, String> {
    let repo = git(path, &["rev-parse", "--show-toplevel"])?;
    let folder = format!("{repo}.worktrees/{}", worktree_folder(branch));
    git(
        &repo,
        &["worktree", "add", "--lock", "-b", branch, &folder, base],
    )?;
    Ok(folder)
}

/// A branch's name as one folder name.
fn worktree_folder(branch: &str) -> String {
    branch
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            c => c,
        })
        .collect()
}

fn git_status(path: &str) -> Event {
    let started = Instant::now();
    let output = Command::new("git")
        .args(["-C", path, "status", "--porcelain=v2", "-z", "--branch"])
        .stdin(Stdio::null())
        .output();
    let micros = started.elapsed().as_micros() as u64;
    let output = match output {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            return Event::GitStatus {
                path: path.into(),
                branch: None,
                entries: Vec::new(),
                error: Some(String::from_utf8_lossy(&output.stderr).trim().to_string()),
                micros,
            };
        }
        Err(e) => {
            return Event::GitStatus {
                path: path.into(),
                branch: None,
                entries: Vec::new(),
                error: Some(format!("can't run git: {e}")),
                micros,
            };
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut records = text.split('\0');
    let (mut branch, mut entries) = (None, Vec::new());
    while let Some(record) = records.next() {
        let mut entry = |fields: usize| {
            let parts: Vec<&str> = record.splitn(fields, ' ').collect();
            if parts.len() == fields {
                entries.push(GitEntry {
                    status: parts[1].replace('.', " "),
                    path: parts[fields - 1].to_string(),
                });
            }
        };
        match record.as_bytes().first() {
            Some(b'#') => {
                if let Some(head) = record.strip_prefix("# branch.head ") {
                    branch = Some(head.to_string());
                }
            }
            Some(b'1') => entry(9),
            Some(b'2') => {
                entry(10);
                records.next(); // The path it was renamed or copied from.
            }
            Some(b'u') => entry(11),
            Some(b'?') => entries.push(GitEntry {
                status: "??".into(),
                path: record[2..].to_string(),
            }),
            _ => {}
        }
    }
    Event::GitStatus {
        path: path.into(),
        branch,
        entries,
        error: None,
        micros,
    }
}

/// Watches `path`: every folder under it that git doesn't ignore, each
/// without recursion, and the git directory itself (`HEAD`, the index) so
/// commits and staging show. Folders made later are added as they appear.
/// With `all`, the whole tree, recursively, for comparison. Changes go out
/// in batches gathered over 50 ms.
fn watch(
    path: &str,
    all: bool,
    tx: Sender<Event>,
) -> notify::Result<Arc<Mutex<notify::RecommendedWatcher>>> {
    use notify::{RecursiveMode, Watcher};
    let started = Instant::now();
    let root = PathBuf::from(path);
    let (events_tx, events) = mpsc::channel::<notify::Result<notify::Event>>();
    let watcher = Arc::new(Mutex::new(notify::recommended_watcher(events_tx)?));
    let dirs = if all {
        watcher
            .lock()
            .unwrap()
            .watch(&root, RecursiveMode::Recursive)?;
        count_dirs(&root)
    } else {
        let dirs = unignored_dirs(&root, vec![root.clone()]);
        let mut w = watcher.lock().unwrap();
        for dir in &dirs {
            let _ = w.watch(dir, RecursiveMode::NonRecursive);
        }
        if let Some(git_dir) = git_dir(&root) {
            let _ = w.watch(&git_dir, RecursiveMode::NonRecursive);
        }
        dirs.len()
    };
    let _ = tx.send(Event::Watching {
        path: path.into(),
        dirs,
        micros: started.elapsed().as_micros() as u64,
    });

    let adding = watcher.clone();
    std::thread::spawn(move || {
        while let Ok(first) = events.recv() {
            let mut paths = Vec::new();
            let mut made = Vec::new();
            let mut take = |event: notify::Result<notify::Event>| {
                if let Ok(event) = event {
                    let created = matches!(event.kind, notify::EventKind::Create(_));
                    for path in event.paths {
                        if created && !all && path.is_dir() {
                            made.push(path.clone());
                        }
                        let path = path.to_string_lossy().into_owned();
                        if !paths.contains(&path) {
                            paths.push(path);
                        }
                    }
                }
            };
            take(first);
            let deadline = Instant::now() + Duration::from_millis(50);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match events.recv_timeout(left) {
                    Ok(event) => take(event),
                    Err(_) => break,
                }
            }
            if !made.is_empty() {
                let dirs = unignored_dirs(&root, made);
                let mut w = adding.lock().unwrap();
                for dir in &dirs {
                    let _ = w.watch(dir, RecursiveMode::NonRecursive);
                }
            }
            if !paths.is_empty() && tx.send(Event::Changed { paths }).is_err() {
                break;
            }
        }
    });
    Ok(watcher)
}

/// The folders under `start` (included) that git doesn't ignore, a level at
/// a time, so an ignored folder is never walked into. `.git` is left out.
fn unignored_dirs(root: &Path, start: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut level = ignored_filter(root, start);
    while !level.is_empty() {
        let mut next = Vec::new();
        for dir in &level {
            if let Ok(read) = std::fs::read_dir(dir) {
                for entry in read.flatten() {
                    if entry.file_type().is_ok_and(|t| t.is_dir()) && entry.file_name() != ".git" {
                        next.push(entry.path());
                    }
                }
            }
        }
        found.append(&mut level);
        level = ignored_filter(root, next);
    }
    found
}

/// `dirs` without those git ignores: one `git check-ignore` for them all.
/// Outside a repository nothing is ignored.
fn ignored_filter(root: &Path, dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    if dirs.is_empty() {
        return dirs;
    }
    let child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return dirs;
    };
    let mut input = Vec::new();
    for dir in &dirs {
        input.extend_from_slice(dir.as_os_str().as_encoded_bytes());
        input.push(b'/');
        input.push(0);
    }
    let mut stdin = child.stdin.take().unwrap();
    let writing = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output();
    let _ = writing.join();
    let Ok(output) = output else {
        return dirs;
    };
    // Exit 1: none ignored; 128: not a repository.
    if output.status.code() != Some(0) {
        return dirs;
    }
    let ignored: std::collections::HashSet<&[u8]> = output
        .stdout
        .split(|b| *b == 0)
        .map(|p| p.strip_suffix(b"/").unwrap_or(p))
        .collect();
    dirs.into_iter()
        .filter(|d| !ignored.contains(d.as_os_str().as_encoded_bytes()))
        .collect()
}

fn git_dir(root: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--absolute-git-dir"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
}

fn count_dirs(root: &Path) -> usize {
    let mut count = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        count += 1;
        if let Ok(read) = std::fs::read_dir(&dir) {
            for entry in read.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(entry.path());
                }
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_folders_are_one_name() {
        assert_eq!(worktree_folder("feat/cart-total"), "feat-cart-total");
    }

    #[test]
    fn worktrees_are_added_beside_the_repository() {
        let root = std::env::temp_dir().join(format!("ridged-test-{}", std::process::id()));
        let repo = root.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        let repo = repo.to_str().unwrap();
        let run = |args: &[&str]| git(repo, args).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "start",
        ]);
        let place = probe(repo).unwrap();
        assert!(place.git && !place.devcontainer);
        assert!(probe(&format!("{repo}/missing")).is_err());
        let folder = worktree_add(repo, "feat/cart", "main").unwrap();
        assert_eq!(folder, format!("{repo}.worktrees/feat-cart"));
        assert_eq!(
            git(&folder, &["symbolic-ref", "--short", "HEAD"]).unwrap(),
            "feat/cart"
        );
        assert!(
            git(repo, &["worktree", "list", "--porcelain"])
                .unwrap()
                .contains("locked")
        );
        match branches(repo) {
            Event::Branches {
                current, branches, ..
            } => {
                assert_eq!(current.as_deref(), Some("main"));
                assert_eq!(branches.len(), 2);
            }
            _ => unreachable!(),
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn tools_that_wait_need_you() {
        let ask = r#"{"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion"}"#;
        assert_eq!(tool_state(ask), AgentState::NeedsYou);
        let bash = r#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#;
        assert_eq!(tool_state(bash), AgentState::Working);
    }
}
