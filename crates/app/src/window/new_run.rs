//! What the new-run dialog and `start_run` can start a run in: a new branch,
//! a branch that exists, a worktree that exists, or the checkout as it is;
//! and the list each picks from.

use crate::host::Branches;

/// What a new run starts in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Setup {
    /// A new worktree on a new branch, from a base.
    NewBranch,
    /// A new worktree on a branch that exists: a local one in no worktree,
    /// or a remote's, which gets a local branch tracking it.
    Branch,
    /// A worktree of the repository's that exists, open in no run.
    Worktree,
    /// The workspace's checkout as it is.
    Checkout,
}

impl Setup {
    /// In the dialog's order, which Tab goes through.
    pub const ALL: [Setup; 4] = [
        Setup::NewBranch,
        Setup::Branch,
        Setup::Worktree,
        Setup::Checkout,
    ];

    /// The one after it: not the checkout, where that's a `lookout`'s.
    pub fn next(self, lookout: bool) -> Self {
        let all = &Self::ALL[..Self::ALL.len() - usize::from(lookout)];
        let at = all.iter().position(|s| *s == self).unwrap_or(0);
        all[(at + 1) % all.len()]
    }

    /// It makes or opens a worktree, so a devcontainer workspace gives it a
    /// container of its own.
    pub fn worktree(self) -> bool {
        self != Setup::Checkout
    }
}

/// One of the list's lines: what it starts from, and how it reads.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choice {
    /// A branch, or a worktree's folder.
    pub value: String,
    pub label: String,
}

/// The remotes are fetched once a dialog first lists the branches that
/// exist, so a remote's new branch is there to pick.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Fetch {
    NotYet,
    Running,
    Done,
    Failed(String),
}

/// What `setup` picks from, given the repository's branches and worktrees,
/// and the folders runs have open already.
pub(super) fn choices(setup: Setup, branches: &Branches, open: &[&str]) -> Vec<Choice> {
    let plain = |b: &String| Choice {
        value: b.clone(),
        label: b.clone(),
    };
    let checked_out = |b: &str| (branches.worktrees.iter()).any(|w| w.branch.as_deref() == Some(b));
    match setup {
        Setup::NewBranch => branches
            .list
            .iter()
            .chain(&branches.remote)
            .map(plain)
            .collect(),
        Setup::Branch => {
            let local = (branches.list.iter())
                .filter(|b| !checked_out(b))
                .map(plain);
            // A remote's branch with a local one of its name is the local one.
            let remote = (branches.remote.iter())
                .filter(|r| {
                    let name = r.split_once('/').map_or(r.as_str(), |(_, name)| name);
                    !branches.list.iter().any(|b| b == name)
                })
                .map(plain);
            local.chain(remote).collect()
        }
        Setup::Worktree => (branches.worktrees.iter())
            .filter(|w| !w.main && !open.contains(&w.path.as_str()))
            .map(|w| Choice {
                value: w.path.clone(),
                label: format!(
                    "{} · {}",
                    w.branch.as_deref().unwrap_or("no branch"),
                    w.path
                ),
            })
            .collect(),
        Setup::Checkout => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::Worktree;

    fn branches() -> Branches {
        let w = |path: &str, branch: &str, main| Worktree {
            path: path.into(),
            branch: Some(branch.into()),
            main,
        };
        Branches {
            current: Some("main".into()),
            list: vec!["main".into(), "feat/a".into(), "fix/b".into()],
            remote: vec![
                "origin/main".into(),
                "origin/fix/b".into(),
                "origin/theirs".into(),
            ],
            worktrees: vec![
                w("/r", "main", true),
                w("/r.worktrees/feat-a", "feat/a", false),
                w("/r.worktrees/old", "old", false),
            ],
        }
    }

    fn values(setup: Setup, open: &[&str]) -> Vec<String> {
        (choices(setup, &branches(), open).into_iter())
            .map(|c| c.value)
            .collect()
    }

    #[test]
    fn a_new_branch_starts_from_any_branch_local_or_remote() {
        assert_eq!(
            values(Setup::NewBranch, &[]),
            [
                "main",
                "feat/a",
                "fix/b",
                "origin/main",
                "origin/fix/b",
                "origin/theirs"
            ]
        );
    }

    #[test]
    fn a_branch_that_exists_is_one_in_no_worktree_or_only_on_a_remote() {
        assert_eq!(values(Setup::Branch, &[]), ["fix/b", "origin/theirs"]);
    }

    #[test]
    fn a_worktree_that_exists_is_one_no_run_has_open() {
        assert_eq!(
            values(Setup::Worktree, &["/r.worktrees/feat-a"]),
            ["/r.worktrees/old"]
        );
        let label = &choices(Setup::Worktree, &branches(), &[])[0].label;
        assert_eq!(label, "feat/a · /r.worktrees/feat-a");
        assert!(values(Setup::Checkout, &[]).is_empty());
    }

    #[test]
    fn tab_goes_through_the_setups_and_round() {
        assert_eq!(Setup::NewBranch.next(true), Setup::Branch);
        assert_eq!(Setup::Checkout.next(false), Setup::NewBranch);
        assert_eq!(Setup::Worktree.next(false), Setup::Checkout);
        assert_eq!(Setup::Worktree.next(true), Setup::NewBranch);
        assert!(!Setup::Checkout.worktree() && Setup::Worktree.worktree());
    }
}
