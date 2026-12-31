//! Ending a session and everything it started.
//!
//! A session's program is its pty's session leader, and what it starts
//! lives on when only the leader is signaled: a build, a test run, a dev
//! server. Some leave its process group or its session, as Claude Code's
//! commands do with a session of their own. So a session's processes are
//! those in its session and everything descended from them, found by walking
//! the process table by parent, as each is found.
//!
//! Not made `ridged` a subreaper (`PR_SET_CHILD_SUBREAPER`) to find
//! orphans by: it would then have to reap what it adopts, and reaping
//! any child it didn't start races the waits of the ones it did, git's
//! and the sessions' own. What has left the session and the tree both by
//! the time of the close, a daemon such as `gpg-agent` or an ssh
//! ControlMaster, outlives the session by its own choice and is left be,
//! unless it works in a worktree being removed: see `strays`.

use libc::pid_t;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long what a session started has after SIGHUP and SIGTERM to exit,
/// before SIGKILL.
pub(crate) const GRACE: Duration = Duration::from_secs(2);

/// How often a session's processes are looked at again while ending.
const POLL: Duration = Duration::from_millis(20);

/// One process, as the process table gives it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Process {
    pub(crate) pid: pid_t,
    pub(crate) ppid: pid_t,
    pub(crate) sid: pid_t,
    /// When it started, in the kernel's units: a pid reused by a new
    /// process starts at another time.
    pub(crate) start: u64,
    /// Exited, waiting for its parent to reap it.
    pub(crate) zombie: bool,
}

/// Ends the sessions led by `leaders` and everything they started, and the
/// processes `left` and what they started: stops them all, so nothing new is
/// started meanwhile, then sends SIGHUP and SIGTERM and lets them go on, and
/// SIGKILL after `grace` to what's left. Returns once all of it has exited,
/// or about a second after SIGKILL to what wouldn't, such as a process stuck
/// on a dead mount.
///
/// `left` is a session whose leader has been reaped, as [`in_session`] found
/// it: by pid and start time, as the leader's pid may be another process's.
pub(crate) fn end(leaders: &[pid_t], left: &[(pid_t, u64)], grace: Duration) {
    if leaders.is_empty() && left.is_empty() {
        return;
    }
    // The leaders and their sessions count only in the first look: once a
    // leader is reaped, its pid may be another process's. Whatever joins a
    // session later is started by one of its members, and so is a member's
    // child.
    let mut from = leaders;
    let find = |members: &mut HashMap<pid_t, u64>, table: &[Process]| {
        gather(std::mem::take(&mut from), members, table)
    };
    end_found(left.iter().copied().collect(), find, grace);
}

/// Ends `members`, by pid and start time, and what `find` adds to them each
/// time it's given the process table, as [`end`] says. `find` also takes out
/// of them what has exited, and returns what it added.
pub(crate) fn end_found(
    mut members: HashMap<pid_t, u64>,
    mut find: impl FnMut(&mut HashMap<pid_t, u64>, &[Process]) -> Vec<pid_t>,
    grace: Duration,
) {
    // Stopped, it can't start anything more: look again until nothing new
    // has been started since the last look.
    for look in 0..50 {
        let new = find(&mut members, &processes());
        // The first look stops what was left too, as still there.
        let stop = match look {
            0 => members.keys().copied().collect(),
            _ => new,
        };
        if stop.is_empty() {
            break;
        }
        signal(&stop, libc::SIGSTOP);
    }
    let all: Vec<pid_t> = members.keys().copied().collect();
    for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGCONT] {
        signal(&all, sig);
    }
    let until = Instant::now() + grace;
    loop {
        let new = find(&mut members, &processes());
        for sig in [libc::SIGHUP, libc::SIGTERM, libc::SIGCONT] {
            signal(&new, sig);
        }
        if members.is_empty() {
            return;
        }
        if Instant::now() >= until {
            break;
        }
        std::thread::sleep(POLL);
    }
    let until = Instant::now() + Duration::from_secs(1);
    loop {
        find(&mut members, &processes());
        let all: Vec<pid_t> = members.keys().copied().collect();
        signal(&all, libc::SIGKILL);
        if members.is_empty() || Instant::now() >= until {
            return;
        }
        std::thread::sleep(POLL);
    }
}

/// What's in the session `leader` led, and hasn't exited, by pid and start
/// time, for [`end`] once the leader is reaped. Asked while the leader is
/// unreaped, so its pid is still its own and names its session.
pub(crate) fn in_session(leader: pid_t) -> Vec<(pid_t, u64)> {
    (processes().iter())
        .filter(|p| p.sid == leader && !p.zombie)
        .map(|p| (p.pid, p.start))
        .collect()
}

/// What ending the sessions led by `leaders`, and the processes `left`, as
/// [`end`] takes them, would end: by pid, with the time each started.
pub(crate) fn would_end(
    leaders: &[pid_t],
    left: &[(pid_t, u64)],
    table: &[Process],
) -> HashMap<pid_t, u64> {
    let mut members = left.iter().copied().collect();
    gather(leaders, &mut members, table);
    members
}

/// Brings `members` up to date with `table`, by pid with the time each
/// started: what has exited or whose pid is another process's now goes,
/// and in come the processes in a leader's session and the children of
/// any member. Returns those that came in.
fn gather(leaders: &[pid_t], members: &mut HashMap<pid_t, u64>, table: &[Process]) -> Vec<pid_t> {
    keep_running(members, table);
    let own = std::process::id() as pid_t;
    let mut new = Vec::new();
    loop {
        let before = new.len();
        for p in table {
            if p.zombie || p.pid == own || members.contains_key(&p.pid) {
                continue;
            }
            let ours = leaders.contains(&p.pid)
                || leaders.contains(&p.sid)
                || members.contains_key(&p.ppid);
            if ours {
                members.insert(p.pid, p.start);
                new.push(p.pid);
            }
        }
        if new.len() == before {
            return new;
        }
    }
}

/// Takes out of `members` what has exited, or whose pid is another process's
/// now.
pub(crate) fn keep_running(members: &mut HashMap<pid_t, u64>, table: &[Process]) {
    let by_pid: HashMap<pid_t, &Process> = table.iter().map(|p| (p.pid, p)).collect();
    members.retain(|pid, start| {
        by_pid
            .get(pid)
            .is_some_and(|p| p.start == *start && !p.zombie)
    });
}

fn signal(pids: &[pid_t], sig: libc::c_int) {
    for &pid in pids {
        // SAFETY: kill only, on a positive pid: never a group or every process.
        if pid > 0 {
            unsafe { libc::kill(pid, sig) };
        }
    }
}

/// Every process there is, from `/proc`.
#[cfg(target_os = "linux")]
pub(crate) fn processes() -> Vec<Process> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    (dir.flatten())
        .filter_map(|entry| {
            let pid: pid_t = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            parse_stat(pid, &stat)
        })
        .collect()
}

/// `/proc/<pid>/stat`'s fields after the program's name, which is in
/// parentheses and may hold spaces and parentheses of its own: the state
/// first, then the parent, the group and the session, and the start time
/// twentieth.
#[cfg(target_os = "linux")]
fn parse_stat(pid: pid_t, stat: &str) -> Option<Process> {
    let (_, rest) = stat.rsplit_once(')')?;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some(Process {
        pid,
        ppid: fields.get(1)?.parse().ok()?,
        sid: fields.get(3)?.parse().ok()?,
        start: fields.get(19)?.parse().ok()?,
        zombie: matches!(*fields.first()?, "Z" | "X"),
    })
}

/// Every process there is that this user may look at, from the kernel's
/// BSD info for each.
#[cfg(target_os = "macos")]
pub(crate) fn processes() -> Vec<Process> {
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return Vec::new();
    }
    // Room for what starts between the two calls.
    let mut pids = vec![0 as pid_t; count as usize + 64];
    let bytes = (pids.len() * std::mem::size_of::<pid_t>()) as libc::c_int;
    // SAFETY: the buffer holds `bytes` bytes of pids.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if count <= 0 {
        return Vec::new();
    }
    pids.truncate(count as usize);
    (pids.into_iter())
        .filter(|&pid| pid > 0)
        .filter_map(|pid| {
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
            if got != size {
                return None;
            }
            // SAFETY: proc_pidinfo filled all of it.
            let info = unsafe { info.assume_init() };
            // SAFETY: getsid only.
            let sid = unsafe { libc::getsid(pid) };
            Some(Process {
                pid,
                ppid: info.pbi_ppid as pid_t,
                sid,
                start: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
                zombie: info.pbi_status == libc::SZOMB,
            })
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn processes() -> Vec<Process> {
    Vec::new()
}

/// Whether `pid` names a process that hasn't exited.
#[cfg(test)]
pub(crate) fn alive(pid: pid_t) -> bool {
    processes().iter().any(|p| p.pid == pid && !p.zombie)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: pid_t, ppid: pid_t, sid: pid_t) -> Process {
        Process {
            pid,
            ppid,
            sid,
            start: 1,
            zombie: false,
        }
    }

    #[test]
    fn a_session_is_its_leader_its_session_and_their_descendants() {
        let table = [
            process(10, 1, 10),  // the leader
            process(11, 10, 10), // its child
            process(12, 1, 10),  // orphaned, still in the session
            process(13, 11, 13), // in a session of its own, under a member
            process(14, 13, 13), // and its child
            process(15, 12, 15), // under an orphan
            process(20, 1, 20),  // another session
            process(21, 20, 20), // and its child
        ];
        let mut members = HashMap::new();
        let mut new = gather(&[10], &mut members, &table);
        new.sort();
        assert_eq!(new, [10, 11, 12, 13, 14, 15]);
        assert!(gather(&[10], &mut members, &table).is_empty());
    }

    #[test]
    fn a_member_that_exits_or_whose_pid_is_reused_goes() {
        let mut members = HashMap::new();
        gather(
            &[10],
            &mut members,
            &[process(10, 1, 10), process(11, 10, 10)],
        );
        let reused = Process {
            start: 2,
            ..process(11, 1, 30)
        };
        let zombie = Process {
            zombie: true,
            ..process(10, 1, 10)
        };
        assert!(gather(&[10], &mut members, &[zombie, reused]).is_empty());
        assert!(members.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stat_line_is_read_past_a_name_with_parentheses() {
        let stat = "42 (a) (b c) S 7 42 40 0 -1 4194560 0 0 0 0 0 0 0 0 20 0 1 0 98765 0 0";
        let p = parse_stat(42, stat).unwrap();
        assert_eq!((p.ppid, p.sid, p.start, p.zombie), (7, 40, 98765, false));
    }
}
