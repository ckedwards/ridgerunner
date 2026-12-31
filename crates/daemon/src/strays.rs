//! What still runs in a worktree about to be removed, and ending it.
//!
//! [`tree`](crate::tree) ends what a run's sessions started, except what had
//! left both its session and its tree by then, such as an agent's background
//! build whose shell had exited. That still writes into the worktree, so it's
//! found by where it works instead: its folder is in the worktree, or it has a
//! file there open for writing. Not one open for reading, as a viewer has: it
//! doesn't get in the way.
//!
//! What such a process started counts too when its command names the worktree,
//! with all it started in turn, as cargo runs rustc for a dependency in the
//! dependency's own folder, with the worktree's `target/` as the place for what
//! it makes.
//!
//! Left alone, though they work there:
//! - every `ridged`, as a server runs in the folder its app was started in, and
//!   the programs of a server's sessions, which are other runs' by then;
//! - the app that asked, and what it was started from;
//! - what has something outside the worktree running under it, and writes
//!   nothing here: a tmux server stays in the folder it was first started in,
//!   and ending it would end the shells it has elsewhere.

use crate::tree::{self, Process};
use libc::pid_t;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

/// How a process works in a folder.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Works {
    /// It has a file there open for writing.
    Writing,
    /// It was started by one that works there, and its command names the
    /// folder, or it was started by one of these.
    Named,
    /// Its current folder is there, and no more.
    There,
}

/// Ends what works in `folder`, a full path with no links in it, as
/// [`tree::end`] ends a session. Returns once all of it has exited, or about
/// a second after SIGKILL to what wouldn't.
pub(crate) fn end_in(folder: &Path, grace: Duration) {
    let spared = Spared::among(&tree::processes());
    tree::end_found(
        HashMap::new(),
        |members, table| {
            tree::keep_running(members, table);
            let works = works_in(folder, members, table);
            let mut new = to_end(&works, &spared, table);
            new.retain(|p| !members.contains_key(&p.pid));
            members.extend(new.iter().map(|p| (p.pid, p.start)));
            new.iter().map(|p| p.pid).collect()
        },
        grace,
    );
}

/// How much of a command the notice of a folder that wasn't removed shows.
const IN_NOTICE: usize = 60;

/// How much of one the close dialog shows, a row each: a compiler's runs to
/// thousands of characters, and its start says what it is.
const IN_DIALOG: usize = 160;

/// The commands of what works in `folder`, oldest first, for saying what may
/// have kept it from being removed: what [`end_in`] leaves alone too, but no
/// `ridged`, which is the app's own.
pub(crate) fn commands_in(folder: &Path) -> Vec<String> {
    let table = tree::processes();
    let works = works_in(folder, &HashMap::new(), &table);
    let found: Vec<Process> = (table.iter())
        .filter(|p| works.contains_key(&p.pid))
        .copied()
        .collect();
    let mut commands = Vec::new();
    for command in commands_of(&found, &table, IN_NOTICE) {
        if !commands.contains(&command) {
            commands.push(command);
        }
    }
    commands
}

/// The commands of what [`end_in`] would end in `folder`, oldest first, once
/// the sessions led by `leaders`, and the processes `left` of others, as
/// [`tree::end`] takes them, have ended with all they started.
///
/// Nor what runs in another build's server's sessions, as the run's own are
/// there after an update, and end too.
pub(crate) fn still_running(
    folder: &Path,
    leaders: &[pid_t],
    left: &[(pid_t, u64)],
) -> Vec<String> {
    let table = tree::processes();
    let ending = tree::would_end(leaders, left, &table);
    let spared = Spared::among(&table);
    let parents = parents(&table);
    let own = std::process::id() as pid_t;
    let elsewhere = |p: &Process| {
        (ancestors(p.pid, &parents).into_iter())
            .find(|up| *up == own || spared.servers.contains(up))
            .is_some_and(|server| server != own)
    };
    let works = works_in(folder, &HashMap::new(), &table);
    let mut found = to_end(&works, &spared, &table);
    found.retain(|p| !ending.contains_key(&p.pid) && !elsewhere(p));
    commands_of(&found, &table, IN_DIALOG)
}

/// The commands of `found`, oldest first, as a person would name them: only
/// the first of those that started each other, as `cargo build` rather than
/// its compilers, and what a shell runs rather than the shell. No `ridged`.
fn commands_of(found: &[Process], table: &[Process], length: usize) -> Vec<String> {
    let args: HashMap<pid_t, Vec<String>> = (found.iter())
        .map(|p| (p.pid, arguments(p.pid)))
        .filter(|(_, args)| !args.is_empty() && ridged_does(args).is_none())
        .collect();
    let mut named = first_of(&args, table);
    named.sort_by_key(|p| p.start);
    (named.iter())
        .map(|p| shown(&args[&p.pid], length))
        .collect()
}

/// Those of `args`, processes by pid with their arguments, that none of the
/// others started, passing over the shells that started one.
fn first_of(args: &HashMap<pid_t, Vec<String>>, table: &[Process]) -> Vec<Process> {
    let parents = parents(table);
    let started: HashSet<pid_t> = (args.keys())
        .flat_map(|pid| ancestors(*pid, &parents))
        .collect();
    let passed_over = |pid: &pid_t| started.contains(pid) && is_shell(&args[pid]);
    (table.iter())
        .filter(|p| args.contains_key(&p.pid) && !passed_over(&p.pid))
        .filter(|p| {
            !(ancestors(p.pid, &parents).iter()).any(|up| args.contains_key(up) && !passed_over(up))
        })
        .copied()
        .collect()
}

fn is_shell(args: &[String]) -> bool {
    let name = args
        .first()
        .and_then(|a| Path::new(a).file_name()?.to_str());
    // A login shell's name starts with a dash.
    name.is_some_and(|n| {
        matches!(
            n.trim_start_matches('-'),
            "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh"
        )
    })
}

fn parents(table: &[Process]) -> HashMap<pid_t, pid_t> {
    table.iter().map(|p| (p.pid, p.ppid)).collect()
}

/// The processes in `table` that work in `folder`, and how: this user's, and
/// not this one. `members` are ones found before, whose children count as
/// theirs do.
fn works_in(
    folder: &Path,
    members: &HashMap<pid_t, u64>,
    table: &[Process],
) -> HashMap<pid_t, Works> {
    let own = std::process::id() as pid_t;
    // SAFETY: getuid only reads.
    let uid = unsafe { libc::getuid() };
    let candidates: Vec<&Process> = (table.iter())
        .filter(|p| !p.zombie && p.pid != own && owner(p.pid) == Some(uid))
        .collect();
    let mut works: HashMap<pid_t, Works> = (candidates.iter())
        .filter_map(|p| {
            if writes_in(p.pid, folder) {
                return Some((p.pid, Works::Writing));
            }
            let cwd = crate::process_cwd(p.pid)?;
            is_in(&cwd, folder).then_some((p.pid, Works::There))
        })
        .collect();
    let named = folder.to_string_lossy();
    loop {
        let before = works.len();
        for p in &candidates {
            let parent = works.get(&p.ppid);
            let started = parent.is_some() || members.contains_key(&p.ppid);
            if !started || works.contains_key(&p.pid) {
                continue;
            }
            if parent == Some(&Works::Named) || arguments(p.pid).iter().any(|a| a.contains(&*named))
            {
                works.insert(p.pid, Works::Named);
            }
        }
        if works.len() == before {
            return works;
        }
    }
}

/// Those of `works` to end: all but the `spared`, and those that only have
/// their folder there while something that doesn't work there runs under them.
fn to_end(works: &HashMap<pid_t, Works>, spared: &Spared, table: &[Process]) -> Vec<Process> {
    let parents = parents(table);
    let mut over_others = HashSet::new();
    for p in table {
        if p.zombie || works.contains_key(&p.pid) {
            continue;
        }
        // Under one that writes there, it's part of that one's work.
        over_others.extend(
            (ancestors(p.pid, &parents).into_iter())
                .take_while(|up| matches!(works.get(up), None | Some(Works::There))),
        );
    }
    (table.iter())
        .filter(|p| match works.get(&p.pid) {
            Some(Works::Writing | Works::Named) => true,
            Some(Works::There) => !over_others.contains(&p.pid),
            None => false,
        })
        .filter(|p| !spared.has(p))
        .copied()
        .collect()
}

/// What `pid` was started from, its parent first.
fn ancestors(pid: pid_t, parents: &HashMap<pid_t, pid_t>) -> Vec<pid_t> {
    let mut up = Vec::new();
    let mut at = pid;
    while let Some(&parent) = parents.get(&at) {
        // A pid reused while the table was read could make a loop.
        if parent <= 1 || parent == pid || up.contains(&parent) {
            break;
        }
        up.push(parent);
        at = parent;
    }
    up
}

/// What's never ended, wherever it works.
#[derive(Default)]
struct Spared {
    /// The `ridged` servers, whose children, their sessions' programs, are
    /// spared too.
    servers: HashSet<pid_t>,
    /// The other `ridged`: links to them, and agents' tools and hooks, which
    /// end with their agent. And the app linked to this server, with what it
    /// was started from.
    others: HashSet<pid_t>,
}

impl Spared {
    fn among(table: &[Process]) -> Self {
        let parents = parents(table);
        // Each build's copy has its own path, so this names its own links.
        let own = std::env::args().next();
        let mut spared = Self::default();
        for p in table {
            let args = arguments(p.pid);
            match ridged_does(&args) {
                Some("serve") => {
                    spared.servers.insert(p.pid);
                }
                Some(does) => {
                    spared.others.insert(p.pid);
                    if does == "connect" && args.first() == own.as_ref() {
                        spared.others.extend(ancestors(p.pid, &parents));
                    }
                }
                None => {}
            }
        }
        spared
    }

    fn has(&self, p: &Process) -> bool {
        self.servers.contains(&p.pid)
            || self.servers.contains(&p.ppid)
            || self.others.contains(&p.pid)
    }
}

/// What a `ridged` with these `args` does, as `serve`. None for another
/// program, one only named like it too, as its own tests are.
fn ridged_does(args: &[String]) -> Option<&str> {
    let [program, does, ..] = args else {
        return None;
    };
    let name = Path::new(program).file_name()?.to_str()?;
    (name.starts_with("ridged") && matches!(does.as_str(), "serve" | "connect" | "mcp" | "hook"))
        .then_some(does.as_str())
}

/// A command as a person knows it: its program by name, and its arguments,
/// cut to `length` characters.
fn shown(args: &[String], length: usize) -> String {
    let program = args.first().map_or("", String::as_str);
    let name = Path::new(program)
        .file_name()
        .map_or(program.into(), |n| n.to_string_lossy());
    let words: Vec<&str> = std::iter::once(&*name)
        .chain(args.iter().skip(1).map(String::as_str))
        .collect();
    // One line, whatever a script given as an argument holds.
    let command = words.join(" ");
    let command = command.split_whitespace().collect::<Vec<_>>().join(" ");
    match command.char_indices().nth(length) {
        Some((end, _)) => format!("{}…", command[..end].trim_end()),
        None => command,
    }
}

/// Whether `path`, as the system names a process's folder or file, is
/// `folder` or in it. Linux adds " (deleted)" to one that's been removed.
fn is_in(path: &str, folder: &Path) -> bool {
    let path = path.strip_suffix(" (deleted)").unwrap_or(path);
    Path::new(path).starts_with(folder)
}

/// Whose process it is.
#[cfg(target_os = "linux")]
fn owner(pid: pid_t) -> Option<libc::uid_t> {
    use std::os::unix::fs::MetadataExt;
    Some(std::fs::metadata(format!("/proc/{pid}")).ok()?.uid())
}

/// Whether a process has a file in `folder` open for writing: the links in
/// `/proc/<pid>/fd` have the owner's write bit for those that are.
#[cfg(target_os = "linux")]
fn writes_in(pid: pid_t, folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(files) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    files.flatten().any(|file| {
        std::fs::read_link(file.path()).is_ok_and(|to| is_in(&to.to_string_lossy(), folder))
            && (file.metadata()).is_ok_and(|link| link.mode() & 0o200 != 0)
    })
}

/// A process's program and arguments; none if it can't be read.
#[cfg(target_os = "linux")]
fn arguments(pid: pid_t) -> Vec<String> {
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let line = line.strip_suffix(b"\0").unwrap_or(&line);
    if line.is_empty() {
        return Vec::new();
    }
    (line.split(|b| *b == 0))
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect()
}

#[cfg(target_os = "macos")]
fn owner(pid: pid_t) -> Option<libc::uid_t> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo of the size given.
    let got = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    // SAFETY: proc_pidinfo filled all of it.
    (got == size).then(|| unsafe { info.assume_init() }.pbi_uid)
}

/// Whether a process has a file in `folder` open for writing, from the
/// kernel's list of its files and its vnode info for each.
#[cfg(target_os = "macos")]
fn writes_in(pid: pid_t, folder: &Path) -> bool {
    // From <sys/proc_info.h>, as libc has only the calls.
    const PROX_FDTYPE_VNODE: u32 = 1;
    const PROC_PIDFDVNODEPATHINFO: libc::c_int = 2;
    const FWRITE: u32 = 2;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Fd {
        fd: i32,
        kind: u32,
    }
    #[repr(C)]
    struct FileInfo {
        open_flags: u32,
        status: u32,
        offset: libc::off_t,
        kind: i32,
        guard_flags: u32,
    }
    #[repr(C)]
    struct VnodeFd {
        file: FileInfo,
        vnode: libc::vnode_info_path,
    }

    // SAFETY: a null buffer asks only for the size.
    let bytes =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return false;
    }
    let one = std::mem::size_of::<Fd>();
    // Room for what it opens between the two calls.
    let mut fds = vec![Fd { fd: 0, kind: 0 }; bytes as usize / one + 16];
    let size = (fds.len() * one) as libc::c_int;
    // SAFETY: the buffer holds `size` bytes of proc_fdinfo.
    let bytes =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), size) };
    fds.truncate(bytes.max(0) as usize / one);
    fds.iter()
        .filter(|fd| fd.kind == PROX_FDTYPE_VNODE)
        .any(|fd| {
            let mut info = std::mem::MaybeUninit::<VnodeFd>::zeroed();
            let size = std::mem::size_of::<VnodeFd>() as libc::c_int;
            // SAFETY: the buffer is a vnode_fdinfowithpath of the size given.
            let got = unsafe {
                libc::proc_pidfdinfo(
                    pid,
                    fd.fd,
                    PROC_PIDFDVNODEPATHINFO,
                    info.as_mut_ptr().cast(),
                    size,
                )
            };
            if got != size {
                return false;
            }
            // SAFETY: proc_pidfdinfo filled all of it.
            let info = unsafe { info.assume_init() };
            info.file.open_flags & FWRITE != 0
                && crate::vnode_path(&info.vnode).is_some_and(|path| is_in(&path, folder))
        })
}

/// A process's program and arguments, as the kernel keeps them: how many
/// there are, the program's path, zeros to a word's end, then each argument
/// and the environment, ended by a zero.
#[cfg(target_os = "macos")]
fn arguments(pid: pid_t) -> Vec<String> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    let mut read = |buffer: *mut libc::c_void, size: &mut libc::size_t| {
        // SAFETY: `buffer` is null, to ask for the size, or holds `size` bytes.
        unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name.len() as libc::c_uint,
                buffer,
                size,
                std::ptr::null_mut(),
                0,
            ) == 0
        }
    };
    if !read(std::ptr::null_mut(), &mut size) {
        return Vec::new();
    }
    let mut all = vec![0u8; size];
    if !read(all.as_mut_ptr().cast(), &mut size) {
        return Vec::new();
    }
    all.truncate(size);
    parse_procargs(&all)
}

#[cfg(any(target_os = "macos", test))]
fn parse_procargs(all: &[u8]) -> Vec<String> {
    let Some((count, rest)) = all.split_first_chunk::<4>() else {
        return Vec::new();
    };
    let count = i32::from_ne_bytes(*count).max(0) as usize;
    let path = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
    let rest = &rest[path..];
    let zeros = rest.iter().position(|b| *b != 0).unwrap_or(rest.len());
    (rest[zeros..].split(|b| *b == 0))
        .take(count)
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn owner(_pid: pid_t) -> Option<libc::uid_t> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn writes_in(_pid: pid_t, _folder: &Path) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn arguments(_pid: pid_t) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::time::Instant;

    /// A folder of its own, and the processes started for the test, all gone
    /// when dropped.
    struct Scene {
        dir: PathBuf,
        children: Vec<Child>,
    }

    impl Scene {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("strays-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self {
                dir: dir.canonicalize().unwrap(),
                children: Vec::new(),
            }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            folder
        }

        /// Runs `script` in `cwd`, returning once it has said it's ready.
        fn run(&mut self, cwd: &Path, script: &str) -> pid_t {
            use std::io::BufRead;
            let mut child = Command::new("sh")
                .args(["-c", script])
                .current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut line = String::new();
            std::io::BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert_eq!(line, "ready\n");
            self.children.push(child);
            self.children.last().unwrap().id() as pid_t
        }
    }

    impl Drop for Scene {
        fn drop(&mut self) {
            for child in &mut self.children {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn what_works_in_a_folder_is_found_and_ended_and_nothing_else() {
        let mut scene = Scene::new("found");
        let (folder, beside) = (scene.folder("w"), scene.folder("w-2"));
        let inside = scene.folder("w/target/debug");
        std::fs::write(folder.join("read"), "").unwrap();
        let wait = "echo ready; exec sleep 60";
        let there = scene.run(&inside, wait);
        let writing = scene.run(&beside, &format!("exec 3>../w/log; {wait}"));
        let reading = scene.run(&beside, &format!("exec 3<../w/read; {wait}"));
        let outside = scene.run(&beside, wait);

        let works = works_in(&folder, &HashMap::new(), &tree::processes());
        assert_eq!(
            works,
            HashMap::from([(there, Works::There), (writing, Works::Writing)])
        );
        assert_eq!(commands_in(&folder), ["sleep 60"]);

        let started = Instant::now();
        end_in(&folder, Duration::from_secs(10));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!tree::alive(there) && !tree::alive(writing));
        assert!(tree::alive(reading) && tree::alive(outside));
        assert!(commands_in(&folder).is_empty());
    }

    #[test]
    fn what_ignores_being_asked_is_killed() {
        let mut scene = Scene::new("killed");
        let folder = scene.folder("w");
        let stubborn = scene.run(
            &folder,
            "trap '' HUP TERM; echo ready; while :; do sleep 1; done",
        );
        end_in(&folder, Duration::from_millis(100));
        assert!(!tree::alive(stubborn));
    }

    /// As cargo's rustc for a dependency, in the dependency's folder.
    #[test]
    fn a_child_elsewhere_whose_command_names_the_folder_ends_with_it() {
        let mut scene = Scene::new("named");
        let (folder, elsewhere) = (scene.folder("w"), scene.folder("registry"));
        let script = format!(
            "(cd {} && exec sh -c 'echo $$ > pid; echo ready; while :; do sleep 1; done' {}/target) & wait",
            elsewhere.display(),
            folder.display()
        );
        let parent = scene.run(&folder, &script);
        let child: pid_t = std::fs::read_to_string(elsewhere.join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        end_in(&folder, Duration::from_secs(5));
        let left = [parent, child].map(tree::alive);
        // SAFETY: kill only, on the test's own child, if it's still there.
        unsafe { libc::kill(child, libc::SIGKILL) };
        assert_eq!(left, [false, false]);
    }

    fn process(pid: pid_t, ppid: pid_t) -> Process {
        Process {
            pid,
            ppid,
            sid: pid,
            start: 1,
            zombie: false,
        }
    }

    fn ended(works: &[(pid_t, Works)], spared: &Spared, table: &[Process]) -> Vec<pid_t> {
        let works = works.iter().copied().collect();
        (to_end(&works, spared, table).iter())
            .map(|p| p.pid)
            .collect()
    }

    #[test]
    fn a_server_with_shells_elsewhere_stays_unless_it_writes_there() {
        let table = [
            process(10, 1),  // tmux's server, started there
            process(11, 10), // a shell of its there
            process(12, 10), // and one elsewhere
            process(13, 12), // running something
            process(20, 1),  // a shell there
            process(21, 20), // its build
            process(22, 21), // and what that runs elsewhere
        ];
        let mut there = [10, 11, 20, 21].map(|pid| (pid, Works::There));
        there[3].1 = Works::Writing;
        assert_eq!(ended(&there, &Spared::default(), &table), [11, 20, 21]);
        let mut writing = there;
        writing[0].1 = Works::Writing;
        assert_eq!(
            ended(&writing, &Spared::default(), &table),
            [10, 11, 20, 21]
        );
    }

    #[test]
    fn servers_their_sessions_and_the_app_are_spared() {
        let table = [
            process(10, 1),  // the app
            process(11, 10), // its link
            process(12, 11), // the server
            process(13, 12), // a session's shell
            process(14, 13), // what it runs
        ];
        let spared = Spared {
            servers: HashSet::from([12]),
            others: HashSet::from([10, 11]),
        };
        let works = [10, 11, 12, 13, 14].map(|pid| (pid, Works::Writing));
        assert_eq!(ended(&works, &spared, &table), [14]);
    }

    #[test]
    fn only_what_started_the_rest_is_named_and_not_its_shell() {
        let table = [
            process(10, 1),  // an agent's background shell
            process(11, 10), // its build
            process(12, 11), // a script of the build's
            process(13, 12), // and a compiler
            process(20, 1),  // a shell running nothing
            process(30, 1),  // a server,
            process(31, 30), // under something not working there,
            process(32, 31), // and a part of it
        ];
        let args = [
            (10, "/usr/bin/bash"),
            (11, "cargo"),
            (12, "sh"),
            (13, "rustc"),
            (20, "-zsh"),
            (30, "npm"),
            (32, "node"),
        ]
        .map(|(pid, name)| (pid, vec![name.to_string()]));
        let first: Vec<pid_t> = (first_of(&HashMap::from(args), &table).iter())
            .map(|p| p.pid)
            .collect();
        assert_eq!(first, [11, 20, 30]);
    }

    #[test]
    fn a_ridged_is_known_by_what_it_does() {
        let does = |line: &str| {
            let args: Vec<String> = line.split(' ').map(String::from).collect();
            ridged_does(&args).map(String::from)
        };
        assert_eq!(does("/c/ridged-2b74 serve").as_deref(), Some("serve"));
        assert_eq!(does("/c/ridged-2b74 connect").as_deref(), Some("connect"));
        assert_eq!(does("/c/ridged-2b74 mcp").as_deref(), Some("mcp"));
        // `cargo test`'s own binary for this crate.
        assert_eq!(does("/w/target/debug/deps/ridged-41c0 serves"), None);
        assert_eq!(does("/w/target/debug/deps/ridged-41c0"), None);
        assert_eq!(does("python3 serve"), None);
    }

    #[test]
    fn a_command_is_shown_short_and_by_its_programs_name() {
        let args = |line: &[&str]| line.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(
            shown(&args(&["/usr/bin/cargo", "build"]), 60),
            "cargo build"
        );
        assert_eq!(shown(&args(&["sh", "-c", "a\n  b"]), 60), "sh -c a b");
        let long = shown(&args(&["rustc", &"é".repeat(100)]), 60);
        assert_eq!(long, format!("rustc {}…", "é".repeat(54)));
    }

    #[test]
    fn the_kernels_arguments_on_macos_are_read() {
        let mut all = 2i32.to_ne_bytes().to_vec();
        all.extend(b"/usr/bin/cargo\0\0\0\0cargo\0build\0HOME=/x\0");
        assert_eq!(parse_procargs(&all), ["cargo", "build"]);
        assert!(parse_procargs(&[1]).is_empty());
    }
}
