//! The Commands tab's side on the host: each command's output kept as plain
//! text with how it ended, a run's last ended ones; the project files its
//! commands are found in; and free ports for those given one.

use proto::{CommandEntry, KEPT_COMMANDS, MAX_OUTPUT, ProjectFiles, Record};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The most of one command's output written; past it, a line saying so.
const MOST_WRITTEN: u64 = 16 * 1024 * 1024;
/// The most of a project file read.
const MOST_READ: u64 = 512 * 1024;
/// The folders a folder down that aren't looked in.
const SKIPPED: [&str; 7] = [
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "out",
    "coverage",
];
/// The files commands are found in, and lockfiles, which only say which
/// package manager a `package.json` takes.
const FOUND_IN: [&str; 10] = [
    "package.json",
    "Cargo.toml",
    "Makefile",
    "makefile",
    "GNUmakefile",
    "justfile",
    "Justfile",
    ".justfile",
    "mise.toml",
    ".mise.toml",
];
const LOCKFILES: [&str; 5] = [
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lockb",
    "bun.lock",
];

/// Where `ridged` keeps what outlives it: `$XDG_STATE_HOME/ridged`, or
/// `~/.local/state/ridged`.
fn state_dir() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(state.join("ridged"))
}

/// A run's folder of kept commands.
fn run_dir(run: &str) -> Option<PathBuf> {
    Some(state_dir()?.join("commands").join(folder_name(run)))
}

/// A folder's name for a run's `<workspace>#<run>`: readable, and told apart
/// by a hash of the whole.
fn folder_name(run: &str) -> String {
    let readable: String = (run
        .chars()
        .rev()
        .take(48)
        .collect::<Vec<_>>()
        .into_iter()
        .rev())
    .map(
        |c| match c.is_ascii_alphanumeric() || c == '-' || c == '.' {
            true => c,
            false => '_',
        },
    )
    .collect();
    // FNV-1a.
    let hash = run.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    format!("{}-{hash:016x}", readable.trim_start_matches(['_', '.']))
}

fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_secs())
}

/// A command being kept: its output written as it comes, as plain text.
pub struct Keeper {
    dir: PathBuf,
    json: PathBuf,
    log: File,
    entry: CommandEntry,
    plain: Plain,
    written: u64,
}

impl Keeper {
    pub fn start(record: &Record, session: &str) -> io::Result<Keeper> {
        let dir = run_dir(&record.run).ok_or_else(|| io::Error::other("no home folder"))?;
        Self::start_in(dir, record, session)
    }

    fn start_in(dir: PathBuf, record: &Record, session: &str) -> io::Result<Keeper> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(&dir)?;
        let millis = (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_millis());
        let id = format!("{millis}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let json = dir.join(format!("{id}.json"));
        let output = dir.join(format!("{id}.log"));
        let log = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&output)?;
        let entry = CommandEntry {
            session: session.into(),
            key: record.key.clone(),
            name: record.name.clone(),
            line: record.line.clone(),
            port: record.port,
            started: now(),
            ended: None,
            code: None,
            stopped: false,
            running: true,
            output: output.to_string_lossy().into(),
        };
        let keeper = Keeper {
            dir,
            json,
            log,
            entry,
            plain: Plain::default(),
            written: 0,
        };
        keeper.save()?;
        Ok(keeper)
    }

    fn save(&self) -> io::Result<()> {
        let text = serde_json::to_vec(&self.entry).map_err(io::Error::other)?;
        let partial = self.json.with_extension("json.partial");
        fs::write(&partial, text)?;
        fs::rename(&partial, &self.json)
    }

    pub fn output(&mut self, bytes: &[u8]) {
        let text = self.plain.feed(bytes);
        self.write(&text);
    }

    fn write(&mut self, text: &str) {
        if self.written >= MOST_WRITTEN || text.is_empty() {
            return;
        }
        let _ = self.log.write_all(text.as_bytes());
        self.written += text.len() as u64;
        if self.written >= MOST_WRITTEN {
            let _ = self
                .log
                .write_all(b"\n[the rest of its output wasn't kept]\n");
        }
    }

    /// It ended: with `code`, if it had one, and `stopped` from the app. The
    /// run's oldest beyond its last ended ones are removed, but those whose
    /// sessions `live` says are still there.
    pub fn end(mut self, code: Option<u32>, stopped: bool, live: impl Fn(&str) -> bool) {
        let rest = self.plain.finish();
        self.write(&rest);
        self.entry.ended = Some(now());
        self.entry.code = code;
        self.entry.stopped = stopped;
        self.entry.running = false;
        let _ = self.save();
        prune(&self.dir, live);
    }
}

/// A run's kept commands, newest first: those whose sessions `live` says are
/// still there are running.
pub fn history(run: &str, live: impl Fn(&str) -> bool) -> Vec<CommandEntry> {
    run_dir(run).map_or_else(Vec::new, |dir| read_dir_entries(&dir, &live))
}

fn read_dir_entries(dir: &Path, live: &impl Fn(&str) -> bool) -> Vec<CommandEntry> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<CommandEntry> = read
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let mut entry: CommandEntry = serde_json::from_slice(&fs::read(e.path()).ok()?).ok()?;
            entry.running = entry.ended.is_none() && live(&entry.session);
            entry.output = e.path().with_extension("log").to_string_lossy().into();
            Some(entry)
        })
        .collect();
    entries.sort_by(|a, b| (b.started, &b.output).cmp(&(a.started, &a.output)));
    entries
}

/// Removes all but a run's newest `KEPT_COMMANDS` ended commands.
fn prune(dir: &Path, live: impl Fn(&str) -> bool) {
    let ended = read_dir_entries(dir, &live)
        .into_iter()
        .filter(|e| !e.running);
    for old in ended.skip(KEPT_COMMANDS) {
        let log = PathBuf::from(&old.output);
        let _ = fs::remove_file(log.with_extension("json"));
        let _ = fs::remove_file(log);
    }
}

/// The last `MAX_OUTPUT` bytes of an ended command's output, from its first
/// whole line when cut.
pub fn read_output(path: &str) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let cut = len > MAX_OUTPUT;
    if cut {
        (file.seek(SeekFrom::Start(len - MAX_OUTPUT))).map_err(|e| e.to_string())?;
    }
    let mut bytes = Vec::new();
    (file.read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(match cut {
        true => match text.split_once('\n') {
            Some((_, rest)) => rest.to_string(),
            None => text.into_owned(),
        },
        false => text.into_owned(),
    })
}

/// Whether `port` is free here, else with `next` the first free one after.
pub fn free_port(port: u16, next: bool) -> Result<u16, String> {
    let last = if next { port.saturating_add(100) } else { port };
    (port..=last)
        .find(|&p| is_free(p))
        .ok_or_else(|| match next {
            true => format!("no free port from {port} to {last}"),
            false => format!("port {port} is taken"),
        })
}

/// Nothing listens on the port, on any address: a bind to each of the
/// wildcards and loopbacks works, but where the host has no such address.
fn is_free(port: u16) -> bool {
    let addresses: [SocketAddr; 4] = [
        (Ipv4Addr::UNSPECIFIED, port).into(),
        (Ipv4Addr::LOCALHOST, port).into(),
        (Ipv6Addr::UNSPECIFIED, port).into(),
        (Ipv6Addr::LOCALHOST, port).into(),
    ];
    addresses.iter().all(|a| match TcpListener::bind(a) {
        Ok(_) => true,
        Err(e) => e.kind() == io::ErrorKind::AddrNotAvailable,
    })
}

/// What a worktree's commands are made from.
pub fn project_files(path: &str) -> Result<ProjectFiles, String> {
    let top = Path::new(path);
    if !top.is_dir() {
        return Err(format!("{path} isn't a folder"));
    }
    let config = read_capped(&top.join(".ridgerunner.yaml"));
    let mut folders = vec![String::new()];
    if let Ok(read) = fs::read_dir(top) {
        let mut below: Vec<String> = read
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && !SKIPPED.contains(&n.as_str()))
            .collect();
        below.sort();
        below.truncate(64);
        folders.extend(below);
    }
    let mut files = Vec::new();
    for folder in &folders {
        let at = |name: &str| match folder.is_empty() {
            true => name.to_string(),
            false => format!("{folder}/{name}"),
        };
        for name in FOUND_IN {
            if let Some(text) = read_capped(&top.join(at(name))) {
                files.push((at(name), text));
            }
        }
        for name in LOCKFILES {
            if top.join(at(name)).is_file() {
                files.push((at(name), String::new()));
            }
        }
    }
    Ok(ProjectFiles {
        config,
        files,
        remotes: remotes(path),
        checkout: checkout(path),
    })
}

fn read_capped(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(MOST_READ).read_to_string(&mut text).ok()?;
    Some(text)
}

/// The main checkout of the repository holding `path`: the folder of the git
/// directory its worktrees share, or that directory, for a bare repository.
fn checkout(path: &str) -> Option<String> {
    let output = std::process::Command::new("git")
        .args([
            "-C",
            path,
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let common = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let top = match common.file_name().is_some_and(|n| n == ".git") {
        true => common.parent()?.to_path_buf(),
        false => common,
    };
    Some(top.to_string_lossy().into_owned())
}

fn remotes(path: &str) -> Vec<String> {
    let output = std::process::Command::new("git")
        .args(["-C", path, "config", "--get-regexp", r"^remote\..*\.url$"])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(_, url)| url.trim().to_string()))
        .collect()
}

/// Text kept within a limit as it comes: its start, and its end so far,
/// with what was cut between them marked when it's taken. A command says
/// how it went last.
pub struct Ends {
    head: String,
    tail: String,
    limit: usize,
    cut: usize,
}

impl Ends {
    pub fn new(limit: usize) -> Ends {
        Ends {
            head: String::new(),
            tail: String::new(),
            limit,
            cut: 0,
        }
    }

    pub fn push(&mut self, mut text: &str) {
        let head = self.limit / 4;
        if self.cut == 0 && self.tail.is_empty() && self.head.len() < head {
            let mut take = (head - self.head.len()).min(text.len());
            while !text.is_char_boundary(take) {
                take -= 1;
            }
            self.head.push_str(&text[..take]);
            text = &text[take..];
        }
        self.tail.push_str(text);
        // Drained in halves, so a long output isn't moved for every piece.
        let keep = self.limit - head;
        if self.tail.len() > 2 * keep {
            let mut drop = self.tail.len() - keep;
            while !self.tail.is_char_boundary(drop) {
                drop += 1;
            }
            self.tail.drain(..drop);
            self.cut += drop;
        }
    }

    pub fn take(mut self) -> String {
        let keep = self.limit - self.limit / 4;
        if self.tail.len() > keep {
            let mut drop = self.tail.len() - keep;
            while !self.tail.is_char_boundary(drop) {
                drop += 1;
            }
            self.tail.drain(..drop);
            self.cut += drop;
        }
        match self.cut {
            0 => self.head + &self.tail,
            cut => format!("{}\n[… {cut} bytes cut …]\n{}", self.head, self.tail),
        }
    }
}

/// A terminal's output made plain text: escape sequences dropped, a line
/// written over after a carriage return kept as it was last written, as a
/// progress bar leaves it. Fed in pieces, as it comes.
#[derive(Default)]
pub struct Plain {
    line: Vec<char>,
    column: usize,
    state: Escape,
    /// The bytes of a character split between pieces.
    partial: Vec<u8>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Escape {
    #[default]
    None,
    /// After ESC.
    Started,
    /// In a control sequence, ESC [.
    Csi,
    /// In a string, as ESC ] or ESC P, until BEL or ESC \.
    String,
    /// ESC in a string: the start of its end.
    StringEnd,
    /// The one character after ESC ( and its kind.
    Charset,
}

impl Plain {
    /// The whole lines the bytes end.
    pub fn feed(&mut self, bytes: &[u8]) -> String {
        let mut out = String::new();
        let mut bytes = bytes.to_vec();
        if !self.partial.is_empty() {
            bytes.splice(0..0, std::mem::take(&mut self.partial));
        }
        let mut text = &bytes[..];
        loop {
            match std::str::from_utf8(text) {
                Ok(s) => {
                    s.chars().for_each(|c| self.char(c, &mut out));
                    break;
                }
                Err(e) => {
                    let (good, rest) = text.split_at(e.valid_up_to());
                    let good = std::str::from_utf8(good).unwrap_or_default();
                    good.chars().for_each(|c| self.char(c, &mut out));
                    match e.error_len() {
                        Some(n) => {
                            self.char('\u{fffd}', &mut out);
                            text = &rest[n..];
                        }
                        None => {
                            self.partial = rest.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// The line it was in the middle of, if any.
    pub fn finish(&mut self) -> String {
        let mut out = String::new();
        if !self.line.is_empty() {
            self.end_line(&mut out);
        }
        out
    }

    fn char(&mut self, c: char, out: &mut String) {
        match self.state {
            Escape::Started => {
                self.state = match c {
                    '[' => Escape::Csi,
                    ']' | 'P' | '_' | '^' | 'X' => Escape::String,
                    '(' | ')' | '*' | '+' | '#' | '%' => Escape::Charset,
                    _ => Escape::None,
                };
                return;
            }
            Escape::Csi => {
                if ('@'..='~').contains(&c) {
                    self.state = Escape::None;
                    // Erase in line, from the cursor.
                    if c == 'K' {
                        self.line.truncate(self.column);
                    }
                }
                return;
            }
            Escape::String => {
                match c {
                    '\u{7}' => self.state = Escape::None,
                    '\u{1b}' => self.state = Escape::StringEnd,
                    _ => {}
                }
                return;
            }
            Escape::StringEnd => {
                self.state = match c {
                    '\\' => Escape::None,
                    _ => Escape::String,
                };
                return;
            }
            Escape::Charset => {
                self.state = Escape::None;
                return;
            }
            Escape::None => {}
        }
        match c {
            '\u{1b}' => self.state = Escape::Started,
            '\n' => self.end_line(out),
            '\r' => self.column = 0,
            '\u{8}' => self.column = self.column.saturating_sub(1),
            '\t' => self.put('\t'),
            c if c.is_control() => {}
            c => self.put(c),
        }
    }

    fn put(&mut self, c: char) {
        match self.line.get_mut(self.column) {
            Some(at) => *at = c,
            None => self.line.push(c),
        }
        self.column += 1;
    }

    fn end_line(&mut self, out: &mut String) {
        let line: String = self.line.drain(..).collect();
        out.push_str(line.trim_end());
        out.push('\n');
        self.column = 0;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_capture_keeps_its_start_and_end() {
        let mut ends = Ends::new(1_000);
        for n in 0..10_000 {
            ends.push(&format!("{n}é\n"));
        }
        let kept = ends.take();
        assert!(kept.len() <= 1_100, "{}", kept.len());
        assert!(kept.starts_with("0é\n1é\n"));
        assert!(kept.ends_with("9999é\n"));
        assert!(kept.contains(" bytes cut …]"));
        let mut short = Ends::new(1_000);
        short.push("all of it");
        assert_eq!(short.take(), "all of it");
    }

    use super::*;

    fn plain(pieces: &[&[u8]]) -> String {
        let mut p = Plain::default();
        let mut out: String = pieces.iter().map(|b| p.feed(b)).collect();
        out.push_str(&p.finish());
        out
    }

    #[test]
    fn colors_and_titles_are_dropped_from_the_text() {
        let out = plain(&[b"\x1b[1;32mok\x1b[0m done\r\n\x1b]0;title\x07next\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\\n"]);
        assert_eq!(out, "ok done\nnextlink\n");
    }

    #[test]
    fn a_line_written_over_keeps_what_was_written_last() {
        let out = plain(&[b"10%\r50%\r100% done\n", b"abcdef\rxy\x1b[K\n"]);
        assert_eq!(out, "100% done\nxy\n");
    }

    #[test]
    fn a_character_split_between_pieces_comes_through_whole() {
        let bytes = "caf\u{e9} \u{2713}\n".as_bytes();
        let (a, b) = bytes.split_at(4);
        assert_eq!(plain(&[a, b]), "caf\u{e9} \u{2713}\n");
        let (a, b) = bytes.split_at(7);
        assert_eq!(plain(&[a, b]), "caf\u{e9} \u{2713}\n");
    }

    #[test]
    fn an_escape_split_between_pieces_is_still_dropped() {
        assert_eq!(plain(&[b"a\x1b[3", b"1mb\n"]), "ab\n");
    }

    #[test]
    fn the_last_line_without_a_newline_is_kept_at_the_end() {
        assert_eq!(plain(&[b"one\ntwo"]), "one\ntwo\n");
    }

    fn record(key: &str) -> Record {
        Record {
            run: "/srv/shop#2".into(),
            key: key.into(),
            name: key.into(),
            line: format!("echo {key}"),
            port: None,
        }
    }

    #[test]
    fn a_command_kept_has_its_text_and_how_it_ended() {
        let dir = std::env::temp_dir().join(format!("ridged-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut keeper = Keeper::start_in(dir.clone(), &record("test"), "s1").unwrap();
        keeper.output(b"\x1b[31mFAILED\x1b[0m 2 tests\r\n");
        keeper.output(b"exit");
        keeper.end(Some(101), false, |_| false);
        let entries = read_dir_entries(&dir, &|_| false);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(
            (e.key.as_str(), e.code, e.stopped, e.running),
            ("test", Some(101), false, false)
        );
        assert!(e.ended.is_some());
        assert_eq!(read_output(&e.output).unwrap(), "FAILED 2 tests\nexit\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_keeps_its_newest_ended_commands_and_those_running() {
        let dir = std::env::temp_dir().join(format!("ridged-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let running = Keeper::start_in(dir.clone(), &record("dev"), "live").unwrap();
        for n in 0..KEPT_COMMANDS + 3 {
            let k = Keeper::start_in(dir.clone(), &record(&format!("c{n}")), "gone").unwrap();
            k.end(Some(0), false, |s| s == "live");
        }
        let entries = read_dir_entries(&dir, &|s| s == "live");
        assert_eq!(entries.iter().filter(|e| !e.running).count(), KEPT_COMMANDS);
        assert!(entries.iter().any(|e| e.running && e.key == "dev"));
        let logs = fs::read_dir(&dir).unwrap().flatten();
        let logs = logs.filter(|e| e.path().extension().is_some_and(|x| x == "log"));
        assert_eq!(logs.count(), KEPT_COMMANDS + 1);
        drop(running);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_command_running_when_ridged_ended_reads_as_ended() {
        let dir = std::env::temp_dir().join(format!("ridged-orphan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let k = Keeper::start_in(dir.clone(), &record("dev"), "old").unwrap();
        drop(k);
        let entries = read_dir_entries(&dir, &|_| false);
        assert_eq!((entries[0].running, entries[0].ended), (false, None));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn output_past_the_most_read_starts_at_a_whole_line() {
        let path = std::env::temp_dir().join(format!("ridged-long-{}.log", std::process::id()));
        let line = "0123456789abcdef\n".repeat((MAX_OUTPUT as usize / 17) + 10);
        fs::write(&path, &line).unwrap();
        let read = read_output(&path.to_string_lossy()).unwrap();
        assert!(read.len() as u64 <= MAX_OUTPUT);
        assert!(read.starts_with("0123456789abcdef\n"));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_taken_port_is_refused_or_moved_past() {
        let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(free_port(port, false).is_err());
        let next = free_port(port, true).unwrap();
        assert!(next > port);
    }

    #[test]
    fn project_files_are_read_at_the_top_and_a_folder_down() {
        let dir = std::env::temp_dir().join(format!("ridged-project-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("web")).unwrap();
        fs::create_dir_all(dir.join("node_modules/x")).unwrap();
        fs::write(dir.join(".ridgerunner.yaml"), "commands: {}\n").unwrap();
        fs::write(dir.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(dir.join("web/package.json"), "{}").unwrap();
        fs::write(dir.join("web/pnpm-lock.yaml"), "lockfileVersion: 9").unwrap();
        fs::write(dir.join("node_modules/x/package.json"), "{}").unwrap();
        let found = project_files(&dir.to_string_lossy()).unwrap();
        assert_eq!(found.config.as_deref(), Some("commands: {}\n"));
        let names: Vec<_> = found.files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["Cargo.toml", "web/package.json", "web/pnpm-lock.yaml"]
        );
        assert_eq!(found.files[2].1, "");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_worktree_names_its_main_checkout() {
        let dir = std::env::temp_dir().join(format!("ridged-checkout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let main = dir.join("shop");
        fs::create_dir_all(&main).unwrap();
        let git = |args: &[&str], at: &Path| {
            let ok = std::process::Command::new("git")
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(at)
                .output()
                .unwrap();
            assert!(ok.status.success(), "{args:?}");
        };
        git(&["init", "-q", "-b", "main"], &main);
        git(&["commit", "-q", "--allow-empty", "-m", "first"], &main);
        git(
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat",
                "../shop.worktrees/feat",
            ],
            &main,
        );
        let main = main.canonicalize().unwrap().to_string_lossy().into_owned();
        let worktree = dir.join("shop.worktrees/feat");
        assert_eq!(
            checkout(&worktree.to_string_lossy()).as_deref(),
            Some(main.as_str())
        );
        assert_eq!(checkout(&main).as_deref(), Some(main.as_str()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_runs_folder_name_is_readable_and_its_own() {
        let a = folder_name("/home/me/shop#2");
        let b = folder_name("/home/me/shop#3");
        assert!(a.starts_with("home_me_shop_2-"), "{a}");
        assert_ne!(a, b);
    }
}
