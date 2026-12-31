//! How a lookout's default branch stands beside the remote's, and pulling what
//! landed there when the user asks, or always if they chose that. A fetch,
//! then a fast-forward and nothing more: never a merge or a rebase, and never
//! over a change.

use crate::{changes, git};
use proto::Current;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Instant,
};

/// When each repository was last fetched here without trouble, by the folder
/// asked about. Held while it is, as two fetches at once get in each other's
/// way.
static FETCHED: Mutex<BTreeMap<String, Arc<LastFetch>>> = Mutex::new(BTreeMap::new());

/// When a repository's last good fetch here began.
type LastFetch = Mutex<Option<Instant>>;

/// Fetches the repository holding `path`, unless a fetch begun since this was
/// asked has just done it.
fn fetch_once(path: &str) -> Result<(), String> {
    let asked = Instant::now();
    let last = (FETCHED.lock().unwrap())
        .entry(path.to_string())
        .or_default()
        .clone();
    let mut last = last.lock().unwrap();
    if last.is_some_and(|began| began >= asked) {
        return Ok(());
    }
    let began = Instant::now();
    crate::fetch(path)?;
    *last = Some(began);
    Ok(())
}

fn exists(path: &str, name: &str) -> bool {
    git(path, &["rev-parse", "--verify", "-q", name]).is_ok()
}

/// How the default branch of the checkout at `path` stands beside the
/// remote's, just fetched; with `forward`, once it's been fast-forwarded to it
/// if it's checked out and can be.
pub fn bring(path: &str, forward: bool) -> Result<Current, String> {
    let mut now = Current::default();
    let has_origin = git(path, &["remote"])?.lines().any(|r| r == "origin");
    if has_origin {
        now.unfetched = fetch_once(path).err();
    }
    let Some(trunk) = changes::base_branch(path, None) else {
        return Ok(now);
    };
    now.trunk = Some(trunk.clone());
    let (local, remote) = (
        format!("refs/heads/{trunk}"),
        format!("refs/remotes/origin/{trunk}"),
    );
    now.remote = exists(path, &remote);
    if !now.remote || !exists(path, &local) {
        return Ok(now);
    }
    let counts = |now: &mut Current| -> Result<(), String> {
        let range = format!("{local}...{remote}");
        let out = git(path, &["rev-list", "--left-right", "--count", &range])?;
        let mut counts = out.split_whitespace().map(|n| n.parse().unwrap_or(0));
        now.ahead = counts.next().unwrap_or(0);
        now.behind = counts.next().unwrap_or(0);
        Ok(())
    };
    counts(&mut now)?;
    let mut new = format!("{local}..{remote}");
    let on = git(path, &["symbolic-ref", "-q", "--short", "HEAD"]);
    if forward && now.behind > 0 && now.ahead == 0 && on.as_deref() == Ok(&trunk) {
        let behind = now.behind;
        let before = git(path, &["rev-parse", &local])?;
        now.stuck = git(path, &["merge", "--ff-only", "--quiet", &remote])
            .err()
            .map(|e| in_the_way(&e));
        counts(&mut now)?;
        now.came = behind.saturating_sub(now.behind);
        if now.came > 0 {
            new = format!("{}..{local}", before.trim());
        }
    }
    if now.came > 0 || now.behind > 0 {
        let most = format!("-{}", proto::TITLES_MOST);
        let titles = git(path, &["log", "--format=%s", &most, &new])?;
        now.titles = titles.lines().map(str::to_string).collect();
    }
    Ok(now)
}

/// Why a fast-forward was refused, in a line: the files git lists, each after
/// a tab, or else what it said.
fn in_the_way(said: &str) -> String {
    let files: Vec<&str> = (said.lines())
        .filter_map(|l| l.strip_prefix('\t'))
        .collect();
    match files.is_empty() {
        true => said.lines().next().unwrap_or("git merge failed").into(),
        false => format!("{} changed here too", files.join(", ")),
    }
}

/// What a new branch from `base` starts from: the default branch's copy on the
/// remote, just fetched, so an old checkout is never an old start. Another
/// branch, and one with no copy there, are as they are. With the remote out of
/// reach it's the copy last fetched.
pub fn start_from(path: &str, base: &str) -> String {
    let remote = format!("origin/{base}");
    if changes::base_branch(path, None).as_deref() != Some(base)
        || !exists(path, &format!("refs/remotes/{remote}"))
    {
        return base.to_string();
    }
    if let Err(e) = fetch_once(path) {
        eprintln!("ridged: {path}: fetching before a run starts: {e}");
    }
    remote
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Repo;

    /// A checkout with a remote, and another clone that pushes to it.
    fn shared(name: &str) -> (Repo, Repo, Repo) {
        let origin = Repo::bare(&format!("{name}-origin"));
        let (here, there) = (Repo::new(name), Repo::new(&format!("{name}-there")));
        std::fs::write(here.0.join("a.txt"), "one\n").unwrap();
        here.git(&["add", "-A"]);
        here.commit("a file");
        here.git(&["remote", "add", "origin", origin.path()]);
        here.git(&["push", "-q", "-u", "origin", "main"]);
        there.git(&["remote", "add", "origin", origin.path()]);
        there.git(&["fetch", "-q", "origin"]);
        there.git(&["reset", "-q", "--hard", "origin/main"]);
        (origin, here, there)
    }

    fn land(there: &Repo, text: &str) {
        std::fs::write(there.0.join("a.txt"), text).unwrap();
        there.git(&["commit", "-q", "-am", text]);
        there.git(&["push", "-q", "origin", "HEAD:main"]);
    }

    #[test]
    fn what_lands_is_pulled_by_fast_forward_only() {
        let (_origin, here, there) = shared("current");
        let now = bring(here.path(), true).unwrap();
        assert_eq!(now.trunk.as_deref(), Some("main"));
        assert!(now.remote && now.unfetched.is_none());
        assert_eq!((now.came, now.behind, now.ahead), (0, 0, 0));

        land(&there, "two");
        // Not asked to pull, it's only told of.
        let tip = here.git(&["rev-parse", "HEAD"]);
        let now = bring(here.path(), false).unwrap();
        assert_eq!((now.came, now.behind), (0, 1));
        assert_eq!(now.titles, ["two"]);
        assert_eq!(here.git(&["rev-parse", "HEAD"]), tip);
        // A change elsewhere in the checkout stays, and isn't in the way.
        std::fs::write(here.0.join("mine.txt"), "mine").unwrap();
        let now = bring(here.path(), true).unwrap();
        assert_eq!((now.came, now.behind, now.stuck), (1, 0, None));
        assert_eq!(now.titles, ["two"]);
        assert!(bring(here.path(), true).unwrap().titles.is_empty());
        assert!(here.0.join("mine.txt").exists());

        // One to the same file is, and is kept.
        land(&there, "three");
        std::fs::write(here.0.join("a.txt"), "mine").unwrap();
        let now = bring(here.path(), true).unwrap();
        assert_eq!((now.came, now.behind), (0, 1));
        assert_eq!(now.stuck.as_deref(), Some("a.txt changed here too"));
        assert_eq!(
            std::fs::read_to_string(here.0.join("a.txt")).unwrap(),
            "mine"
        );
        here.git(&["checkout", "-q", "a.txt"]);

        // A commit only here: nothing is merged.
        here.commit("only here");
        let now = bring(here.path(), true).unwrap();
        assert_eq!((now.came, now.behind, now.ahead), (0, 1, 1));
        assert_eq!(now.stuck, None);
    }

    #[test]
    fn another_branch_checked_out_stays_as_it_is() {
        let (_origin, here, there) = shared("current-other");
        here.git(&["switch", "-q", "-c", "old-idea"]);
        let tip = here.git(&["rev-parse", "HEAD"]);
        land(&there, "two");
        let now = bring(here.path(), true).unwrap();
        assert_eq!((now.came, now.behind), (0, 1));
        assert_eq!(here.git(&["rev-parse", "HEAD"]), tip);
        assert_eq!(here.git(&["rev-parse", "main"]), tip);
    }

    #[test]
    fn a_new_branch_starts_from_what_was_just_fetched() {
        let (origin, here, there) = shared("current-start");
        here.git(&["branch", "feat"]);
        land(&there, "two");
        assert_eq!(start_from(here.path(), "main"), "origin/main");
        assert_eq!(
            here.git(&["rev-parse", "origin/main"]),
            there.git(&["rev-parse", "HEAD"])
        );
        assert_eq!(start_from(here.path(), "feat"), "feat");
        // Out of reach: the copy it has, and why is said.
        std::fs::remove_dir_all(&origin.0).unwrap();
        assert_eq!(start_from(here.path(), "main"), "origin/main");
        assert!(bring(here.path(), true).unwrap().unfetched.is_some());
        // With no remote, there's nothing to say.
        let alone = Repo::new("current-alone");
        assert_eq!(start_from(alone.path(), "main"), "main");
        let now = bring(alone.path(), true).unwrap();
        assert!(!now.remote && now.unfetched.is_none());
    }
}
