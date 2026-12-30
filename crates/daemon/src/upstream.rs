//! The upstreams of a run's branches, so a plain `git pull` and `git push`
//! work on each once it's pushed: `gh stack` sets none, whoever runs it.

use crate::{changes, git};
use std::collections::HashSet;
use std::sync::Mutex;

/// One at a time: the runs of a repository hear the same push, and git
/// refuses to write a config another is writing.
static SETTING: Mutex<()> = Mutex::new(());

/// Sets the upstream of the branch checked out in `path`, and of its stack's
/// branches, to `origin`'s branch of the same name, for each that `origin`
/// has. Only where there's none, or it's the trunk's, which git sets by
/// itself on a branch made from it: any other was someone's choice. Never the
/// trunk's own, so nothing where it isn't known which that is.
///
/// Not when a branch is made: one tracking its own name counts as pushed
/// work, in [`crate::never_committed`].
pub fn track_pushed(path: &str) -> Result<(), String> {
    // On no branch, as midway through a rebase: its push comes after.
    let Ok(branch) = git(path, &["symbolic-ref", "--short", "-q", "HEAD"]) else {
        return Ok(());
    };
    let mut trunks: Vec<String> = changes::base_branch(path, None).into_iter().collect();
    let stack = crate::stack_file(path).and_then(|file| crate::find_stack(&file, &branch));
    let mut branches = match stack {
        Some((trunk, branches)) => {
            trunks.push(trunk);
            branches
        }
        None => vec![branch],
    };
    if trunks.is_empty() {
        return Ok(());
    }
    branches.retain(|b| !trunks.contains(b));

    let _setting = SETTING.lock().unwrap();
    let refs = pairs(path, &branches)?;
    let upstreams = Upstreams::read(path);
    let mut failed = Vec::new();
    for branch in &branches {
        let (local, remote) = pair(branch);
        if !refs.contains(&local) || !refs.contains(&remote) || upstreams.chosen(branch, &trunks) {
            continue;
        }
        let to = format!("--set-upstream-to={remote}");
        if let Err(e) = git(path, &["branch", "-q", &to, branch]) {
            failed.push(format!("{branch}: {e}"));
        }
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; ")),
    }
}

/// `branch` here, and as last seen on `origin`.
fn pair(branch: &str) -> (String, String) {
    (
        format!("refs/heads/{branch}"),
        format!("refs/remotes/origin/{branch}"),
    )
}

/// Which of the `branches`' refs there are, here and on `origin`.
fn pairs(path: &str, branches: &[String]) -> Result<HashSet<String>, String> {
    if branches.is_empty() {
        // With no pattern, git would list them all.
        return Ok(HashSet::new());
    }
    let wanted: Vec<String> = (branches.iter().map(|b| pair(b)))
        .flat_map(|(local, remote)| [local, remote])
        .collect();
    let mut args = vec!["for-each-ref", "--format=%(refname)"];
    args.extend(wanted.iter().map(String::as_str));
    Ok(git(path, &args)?.lines().map(String::from).collect())
}

/// Each branch's `remote` and `merge` in git's config, as `(key, value)`.
/// Not `%(upstream)`: it's empty for a remote given by its address, as
/// `gh pr checkout` sets one for a fork's pull request.
struct Upstreams(Vec<(String, String)>);

impl Upstreams {
    fn read(path: &str) -> Self {
        // It fails when there are none.
        let keys = r"^branch\..*\.(remote|merge)$";
        let out = git(path, &["config", "--null", "--get-regexp", keys]).unwrap_or_default();
        Self(
            out.split('\0')
                .filter_map(|entry| entry.split_once('\n'))
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        )
    }

    fn values(&self, branch: &str, key: &str) -> Vec<&str> {
        let key = format!("branch.{branch}.{key}");
        (self.0.iter())
            .filter(|(k, _)| *k == key)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    /// Whether `branch` has an upstream other than one of the `trunks` on
    /// `origin`.
    fn chosen(&self, branch: &str, trunks: &[String]) -> bool {
        let on_origin = (self.values(branch, "remote").last()).is_none_or(|r| *r == "origin");
        let trunks_own = match self.values(branch, "merge")[..] {
            [] => true,
            [merge] => (merge.strip_prefix("refs/heads/"))
                .is_some_and(|merge| trunks.iter().any(|t| t == merge)),
            _ => false,
        };
        !(on_origin && trunks_own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Repo;

    /// `repo`'s branches and their upstreams, by git's own reading.
    fn upstreams(repo: &Repo) -> Vec<String> {
        let format = "--format=%(refname:short) %(upstream:short)";
        (repo.git(&["for-each-ref", format, "refs/heads"]).lines())
            .map(|line| line.trim_end().to_string())
            .collect()
    }

    /// A clone with `main` pushed to a bare remote of its own.
    fn cloned(name: &str) -> (Repo, Repo) {
        let origin = Repo::bare(&format!("{name}-origin"));
        let repo = Repo::new(name);
        repo.git(&["remote", "add", "origin", origin.path()]);
        repo.git(&["push", "-q", "origin", "main"]);
        (repo, origin)
    }

    /// `gh stack`'s file for `branches`, from the bottom, into `trunk`.
    fn stack(repo: &Repo, trunk: &str, branches: &[&str]) {
        let branches: Vec<_> = (branches.iter())
            .map(|b| serde_json::json!({"branch": b, "head": "x"}))
            .collect();
        let file = serde_json::json!({
            "schemaVersion": 1,
            "stacks": [{"trunk": {"branch": trunk, "head": "x"}, "branches": branches}],
        });
        std::fs::write(repo.0.join(".git/gh-stack"), file.to_string()).unwrap();
    }

    #[test]
    fn a_pushed_branch_tracks_its_own_on_origin() {
        let (repo, _origin) = cloned("track-one");
        // With none, and with the trunk's, as git sets on one made from it.
        for made in [["--no-track", "a"], ["--track", "b"]] {
            let [track, branch] = made;
            repo.git(&["switch", "-q", track, "-c", branch, "origin/main"]);
            repo.commit(branch);
            let before = upstreams(&repo);
            track_pushed(repo.path()).unwrap();
            assert_eq!(upstreams(&repo), before, "{branch} isn't pushed yet");
            repo.git(&["push", "-q", "origin", branch]);
            assert_eq!(upstreams(&repo), before, "the push set it by itself");
            track_pushed(repo.path()).unwrap();
        }
        assert_eq!(upstreams(&repo), ["a origin/a", "b origin/b", "main"]);
    }

    #[test]
    fn an_upstream_someone_chose_stays() {
        let (repo, _origin) = cloned("track-chosen");
        repo.git(&["push", "-q", "origin", "main:shared"]);
        let config = |branch: &str| {
            let keys = format!(r"^branch\.{branch}\.");
            repo.git(&["config", "--get-regexp", &keys])
        };
        for (branch, remote, merge) in [
            ("another", "origin", "refs/heads/shared"),
            // As `gh pr checkout` sets for a fork's pull request.
            ("fork", "https://example.com/fork.git", "refs/heads/main"),
            ("local", ".", "refs/heads/main"),
        ] {
            repo.git(&["switch", "-q", "-c", branch, "main"]);
            repo.git(&["push", "-q", "origin", branch]);
            repo.git(&["config", &format!("branch.{branch}.remote"), remote]);
            repo.git(&["config", &format!("branch.{branch}.merge"), merge]);
            let before = config(branch);
            track_pushed(repo.path()).unwrap();
            assert_eq!(config(branch), before);
        }
    }

    #[test]
    fn the_trunk_is_left_alone() {
        let (repo, _origin) = cloned("track-trunk");
        track_pushed(repo.path()).unwrap();
        assert_eq!(upstreams(&repo), ["main"]);
        // A stack's own trunk is one too, and what tracks it is replaced.
        repo.git(&["switch", "-q", "-c", "release"]);
        repo.git(&["push", "-q", "origin", "release"]);
        repo.git(&["switch", "-q", "--track", "-c", "a", "origin/release"]);
        repo.git(&["push", "-q", "origin", "a"]);
        stack(&repo, "release", &["a"]);
        track_pushed(repo.path()).unwrap();
        assert_eq!(upstreams(&repo), ["a origin/a", "main", "release"]);
    }

    #[test]
    fn a_stacks_pushed_branches_each_track_their_own() {
        let (repo, _origin) = cloned("track-stack");
        repo.git(&["switch", "-q", "--track", "-c", "feat/a", "origin/main"]);
        for branch in ["feat/b", "feat/c", "beside", "feat/d"] {
            repo.git(&["switch", "-q", "-c", branch]);
            repo.commit(branch);
        }
        // One deleted here since is still in the file.
        stack(
            &repo,
            "main",
            &["feat/gone", "feat/a", "feat/b", "feat/c", "feat/d"],
        );
        let pushed = ["push", "-q", "origin", "feat/a", "feat/b", "feat/c"];
        repo.git(&pushed);
        repo.git(&["push", "-q", "origin", "beside", "main:feat/gone"]);
        // As after a `git gc`, with no file for each branch.
        repo.git(&["pack-refs", "--all"]);
        // From a branch in the middle, not pushed or not.
        repo.git(&["switch", "-q", "feat/b"]);
        track_pushed(repo.path()).unwrap();
        let expected = [
            "beside",
            "feat/a origin/feat/a",
            "feat/b origin/feat/b",
            "feat/c origin/feat/c",
            "feat/d",
            "main",
        ];
        assert_eq!(upstreams(&repo), expected);
        // Midway through a rebase, on no branch, nothing is done.
        repo.git(&["branch", "--unset-upstream", "feat/b"]);
        repo.git(&["switch", "-q", "--detach"]);
        track_pushed(repo.path()).unwrap();
        assert!(upstreams(&repo).contains(&"feat/b".to_string()));
    }
}
