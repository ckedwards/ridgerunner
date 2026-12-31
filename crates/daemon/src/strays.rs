//! What changed in a lookout's checkout anyway, where nothing is to be
//! written: moved to a worktree of its own, or discarded, and the checkout
//! back on its default branch.
//!
//! Nothing is lost on the way: the changes are copied and the copy compared
//! with them before the checkout is cleaned, and it's cleaned only of what
//! was copied, or of what the user was shown. Whatever fails before that
//! leaves the checkout as it was.

use crate::{changes, git, git_command};
use proto::Strays;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};

/// What's changed in the checkout at `path`: git's name for all of it as it
/// is now, and its files.
pub fn look(path: &str) -> Result<Strays, String> {
    let tree = snapshot(path)?;
    let out = git(
        path,
        &["diff-tree", "-r", "-z", "--no-renames", "HEAD", &tree],
    )?;
    let mut files = Vec::new();
    let mut parts = out.split('\0');
    while let (Some(meta), Some(file)) = (parts.next(), parts.next()) {
        // A repository inside this one is only named by the snapshot, not
        // copied: what's in it can't be moved, or put back.
        if meta.split(' ').take(2).any(|mode| mode.ends_with("160000")) {
            return Err(format!(
                "{file} is a repository of its own: see to that one by hand first."
            ));
        }
        files.push(file.to_string());
    }
    Ok(Strays { tree, files })
}

/// Moves the changes in the checkout at `path` to a new worktree, uncommitted
/// as they are here: on the new branch `branch`, or, when it's not `new`, on
/// `branch`, the one checked out here. The checkout is then clean, on its
/// default branch. Answers with the worktree's folder.
pub fn move_out(path: &str, branch: &str, new: bool) -> Result<String, String> {
    settled(path)?;
    let trunk = trunk(path)?;
    if !new && (branch == trunk || on(path).as_deref() != Some(branch)) {
        return Err(format!("{branch} isn't checked out here any more."));
    }
    let strays = look(path)?;
    let folder = match new {
        true => crate::worktree_add(path, branch, "HEAD")?,
        false => {
            let repo = git(path, &["rev-parse", "--show-toplevel"])?;
            let folder = format!("{repo}.worktrees/{}", crate::worktree_folder(branch));
            // Forced, as it's checked out here too until the move is done.
            let add = ["worktree", "add", "--lock", "--force", &folder, branch];
            git(&repo, &add)?;
            folder
        }
    };
    let moved = copy(&folder, &strays).and_then(|()| clear(path, &strays.tree));
    if let Err(e) = moved {
        // Forced twice, as it's locked. The branch goes only if it was made.
        let _ = git(path, &["worktree", "remove", "--force", "--force", &folder]);
        if new {
            let _ = git(path, &["branch", "-D", branch]);
        }
        return Err(e);
    }
    // The work is safe in its worktree: what fails now is only said.
    to_trunk(path, &trunk).map_err(|e| {
        format!("The changes are in {folder}, but the checkout stays as it is: {e}")
    })?;
    Ok(folder)
}

/// Puts the checkout at `path` back on its default branch, once its changes
/// are discarded if `discard` names them, as [`look`] did: only while they're
/// still those.
pub fn put_back(path: &str, discard: Option<&str>) -> Result<(), String> {
    settled(path)?;
    let trunk = trunk(path)?;
    if on(path).is_none() {
        let named = ["for-each-ref", "--count=1", "--contains", "HEAD"];
        if git(path, &named)?.is_empty() {
            return Err("Its commits are on no branch, and would be lost.".into());
        }
    }
    if let Some(tree) = discard {
        clear(path, tree)?;
    }
    to_trunk(path, &trunk)
}

fn trunk(path: &str) -> Result<String, String> {
    changes::base_branch(path, None).ok_or_else(|| "It has no default branch.".to_string())
}

fn on(path: &str) -> Option<String> {
    git(path, &["symbolic-ref", "-q", "--short", "HEAD"]).ok()
}

fn to_trunk(path: &str, trunk: &str) -> Result<(), String> {
    match on(path).as_deref() == Some(trunk) {
        true => Ok(()),
        false => git(path, &["switch", "--quiet", trunk]).map(drop),
    }
}

/// Not midway through something of git's own, whose state isn't in the files.
fn settled(path: &str) -> Result<(), String> {
    for (name, what) in [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
    ] {
        if in_git(path, name)?.exists() {
            return Err(format!(
                "A {what} is under way here: finish or abort it first."
            ));
        }
    }
    match git(path, &["ls-files", "--unmerged"])?.is_empty() {
        true => Ok(()),
        false => Err("It has conflicts: settle them first.".into()),
    }
}

/// A file of the checkout's own git folder.
fn in_git(path: &str, name: &str) -> Result<PathBuf, String> {
    Ok(Path::new(path).join(git(path, &["rev-parse", "--git-path", name])?))
}

/// Git's name for everything in the checkout as it is now, untracked files
/// too and ignored ones not, made through a copy of the index: nothing of
/// the checkout's changes.
fn snapshot(path: &str) -> Result<String, String> {
    // One for each look, as there may be two at once.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let own = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("ridgerunner-index-{}-{own}", std::process::id());
    let (index, copy) = (in_git(path, "index")?, in_git(path, &name)?);
    if index.exists() {
        std::fs::copy(&index, &copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    }
    let run = |args: &[&str]| -> Result<String, String> {
        let out = (git_command().arg("-C").arg(path).args(args))
            .env("GIT_INDEX_FILE", &copy)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("can't run git: {e}"))?;
        match out.status.success() {
            true => Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string()),
            false => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        }
    };
    let tree = run(&["add", "--all"]).and_then(|_| run(&["write-tree"]));
    let _ = std::fs::remove_file(&copy);
    tree
}

/// Writes the changes in the new worktree at `folder`, and checks they're
/// all there.
fn copy(folder: &str, strays: &Strays) -> Result<(), String> {
    git(folder, &["read-tree", "-m", "-u", "HEAD", &strays.tree])?;
    git(folder, &["reset", "--quiet"])?;
    match snapshot(folder)? == strays.tree {
        true => Ok(()),
        false => Err("The changes didn't copy whole, so nothing was moved.".into()),
    }
}

/// Cleans the checkout at `path` of its changes, if they're still those
/// `tree` names.
fn clear(path: &str, tree: &str) -> Result<(), String> {
    if snapshot(path)? != tree {
        return Err("Its files changed again meanwhile, so nothing was done.".into());
    }
    // Added first, so the untracked ones go too, and only those: compared
    // again, as one may have been written since.
    git(path, &["add", "--all"])?;
    if git(path, &["write-tree"])? != tree {
        git(path, &["reset", "--quiet"])?;
        return Err("Its files changed again meanwhile, so nothing was done.".into());
    }
    git(path, &["reset", "--quiet", "--hard", "HEAD"]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Repo;

    /// A checkout with a file changed, one staged, one deleted, one new in a
    /// new folder, and one ignored.
    fn strayed(name: &str) -> Repo {
        let repo = Repo::new(name);
        for file in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(repo.0.join(file), "was\n").unwrap();
        }
        std::fs::write(repo.0.join(".gitignore"), "out/\n").unwrap();
        repo.git(&["add", "-A"]);
        repo.commit("files");
        std::fs::write(repo.0.join("a.txt"), "now\n").unwrap();
        std::fs::write(repo.0.join("b.txt"), "staged\n").unwrap();
        repo.git(&["add", "b.txt"]);
        std::fs::remove_file(repo.0.join("c.txt")).unwrap();
        for file in ["new/d é.txt", "out/built"] {
            std::fs::create_dir_all(repo.0.join(file).parent().unwrap()).unwrap();
            std::fs::write(repo.0.join(file), "new\n").unwrap();
        }
        repo
    }

    fn status(path: &str) -> String {
        git(
            path,
            &["-c", "core.quotePath=false", "status", "-s", "-uall"],
        )
        .unwrap()
    }

    const FILES: [&str; 4] = ["a.txt", "b.txt", "c.txt", "new/d é.txt"];
    const MOVED: &str = " M a.txt\n M b.txt\n D c.txt\n?? \"new/d é.txt\"";

    #[test]
    fn looking_changes_nothing() {
        let repo = strayed("strays-look");
        let before = status(repo.path());
        let strays = look(repo.path()).unwrap();
        assert_eq!(strays.files, FILES);
        assert_eq!(status(repo.path()), before);
        assert!(before.contains("M  b.txt"), "{before}");
        assert_eq!(look(repo.path()).unwrap(), strays);
    }

    #[test]
    fn changes_move_to_a_worktree_and_leave_the_checkout_clean() {
        let repo = strayed("strays-move");
        let folder = move_out(repo.path(), "fix/total", true).unwrap();
        assert_eq!(status(&folder), MOVED);
        assert_eq!(on(&folder).as_deref(), Some("fix/total"));
        let read = |f: &str| std::fs::read_to_string(Path::new(&folder).join(f)).unwrap();
        assert_eq!(
            (read("a.txt"), read("new/d é.txt")),
            ("now\n".into(), "new\n".into())
        );
        assert_eq!(status(repo.path()), "");
        assert_eq!(on(repo.path()).as_deref(), Some("main"));
        // What git ignores isn't a change, and stays.
        assert!(repo.0.join("out/built").exists());
    }

    #[test]
    fn a_branch_checked_out_moves_with_its_changes() {
        let repo = strayed("strays-branch");
        repo.git(&["switch", "-q", "-c", "old-idea"]);
        repo.git(&["reset", "-q"]);
        repo.commit("an idea");
        assert!(move_out(repo.path(), "main", false).is_err());
        let tip = repo.git(&["rev-parse", "HEAD"]);
        let folder = move_out(repo.path(), "old-idea", false).unwrap();
        assert_eq!(on(&folder).as_deref(), Some("old-idea"));
        assert_eq!(git(&folder, &["rev-parse", "HEAD"]).unwrap(), tip);
        assert_eq!(status(&folder), MOVED);
        assert_eq!(
            (on(repo.path()).as_deref(), status(repo.path())),
            (Some("main"), "".into())
        );
    }

    #[test]
    fn a_move_that_cant_be_made_leaves_it_all_as_it_was() {
        let repo = strayed("strays-refused");
        let before = status(repo.path());
        repo.git(&["branch", "taken"]);
        assert!(move_out(repo.path(), "taken", true).is_err());
        assert_eq!(
            repo.git(&["branch", "--format=%(refname:short)"]),
            "main\ntaken"
        );
        // One changed since the copy was made: the checkout isn't cleaned.
        let tree = look(repo.path()).unwrap().tree;
        std::fs::write(repo.0.join("a.txt"), "again\n").unwrap();
        assert!(clear(repo.path(), &tree).unwrap_err().contains("meanwhile"));
        assert_eq!(status(repo.path()), before);
        assert_eq!(
            std::fs::read_to_string(repo.0.join("a.txt")).unwrap(),
            "again\n"
        );
        // A repository inside can't be copied.
        let inner = repo.0.join("inner");
        std::fs::create_dir(&inner).unwrap();
        let inner = inner.to_str().unwrap();
        git(inner, &["init", "-q"]).unwrap();
        let commit = [
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ];
        git(inner, &commit).unwrap();
        assert!(
            look(repo.path())
                .unwrap_err()
                .starts_with("inner is a repository")
        );
        assert!(move_out(repo.path(), "other", true).is_err());
        assert!(!Path::new(&format!("{}.worktrees/other", repo.path())).exists());
    }

    #[test]
    fn only_what_was_shown_is_discarded() {
        let repo = strayed("strays-discard");
        let shown = look(repo.path()).unwrap().tree;
        std::fs::write(repo.0.join("late.txt"), "late\n").unwrap();
        assert!(put_back(repo.path(), Some(&shown)).is_err());
        assert!(repo.0.join("late.txt").exists() && repo.0.join("new/d é.txt").exists());
        let shown = look(repo.path()).unwrap().tree;
        put_back(repo.path(), Some(&shown)).unwrap();
        assert_eq!(status(repo.path()), "");
        assert!(repo.0.join("out/built").exists() && repo.0.join("c.txt").exists());
    }

    #[test]
    fn it_goes_back_to_its_branch_but_not_from_commits_on_none() {
        let repo = Repo::new("strays-back");
        repo.git(&["switch", "-q", "-c", "old-idea"]);
        put_back(repo.path(), None).unwrap();
        assert_eq!(on(repo.path()).as_deref(), Some("main"));
        repo.git(&["switch", "-q", "--detach"]);
        repo.commit("on no branch");
        assert!(
            put_back(repo.path(), None)
                .unwrap_err()
                .contains("on no branch")
        );
        assert_eq!(on(repo.path()), None);
        // Moved to a branch, they're kept.
        let tip = repo.git(&["rev-parse", "HEAD"]);
        let folder = move_out(repo.path(), "kept", true).unwrap();
        assert_eq!(git(&folder, &["rev-parse", "HEAD"]).unwrap(), tip);
        assert_eq!(on(repo.path()).as_deref(), Some("main"));
        // Midway through a merge, it's left alone.
        std::fs::write(repo.0.join(".git/MERGE_HEAD"), &tip).unwrap();
        assert!(
            put_back(repo.path(), None)
                .unwrap_err()
                .contains("A merge is under way")
        );
    }
}
