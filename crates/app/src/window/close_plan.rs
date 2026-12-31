//! What closing a run or a workspace offers to delete, apart from how the
//! dialog draws it: each run's worktree, then its branches from the top of
//! its stack down, each with whether it's safe to delete. Only what's safe
//! starts checked: a worktree with no uncommitted changes, and a branch
//! merged into the default branch or with no commits of its own.

use std::collections::HashSet;

/// The remembered choice, in the dialog's box and in Settings alike. With
/// it, a close that's all merged, clean and saved deletes without asking;
/// anything else still asks.
pub(super) const QUIETLY: &str = "Don't ask again";

/// A branch to delete, after its run's worktree goes if that's removed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Deleting {
    pub name: String,
    /// Delete it though it isn't known safe to, as the user ticked it by
    /// hand.
    pub force: bool,
    /// The notice says so if it's kept. Off for the stack's other branches
    /// the agent's `close_run` deletes only if merged: one kept is what was
    /// asked, and its answer says so.
    pub tell: bool,
}

/// One run that closes, and what of it can go.
pub(super) struct Group {
    /// The run's folder.
    pub path: String,
    /// Its worktree; None for a run in the workspace's checkout, which
    /// isn't one.
    pub tree: Option<Tree>,
    /// Its branches, from the top of its stack down.
    pub branches: Vec<Branch>,
}

#[derive(Default)]
pub(super) struct Tree {
    /// Its uncommitted changes, once counted.
    pub changes: Option<Result<usize, String>>,
    /// The commands still running in it that removing it stops, once found,
    /// apart from the run's own agent and terminals. It says so and no more:
    /// a close doesn't wait to hear, nor ask because of them.
    pub running: Vec<String>,
    /// Ticked or unticked by hand.
    pub chosen: Option<bool>,
}

pub(super) struct Branch {
    pub name: String,
    /// Checked out in the run's own worktree, so it can go only once that's
    /// removed.
    pub here: bool,
    /// Whether it's merged, once asked.
    pub merge: Option<Result<proto::BranchMerge, String>>,
    pub chosen: Option<bool>,
}

/// The repository's worktrees, by folder and the branch checked out in
/// each, and its local branches.
pub(super) struct Repo {
    pub worktrees: Vec<(String, Option<String>)>,
    pub local: Vec<String>,
}

/// Where a branch stands, for the dialog and for what starts checked.
#[derive(Debug, PartialEq)]
pub(super) enum State<'a> {
    Checking,
    /// Nothing was ever committed to it, so deleting it loses nothing.
    NoCommits,
    /// Merged, into what as said to the user: `main`, `origin/main` or
    /// `pull request #12`.
    Merged(&'a str),
    /// Not merged, with its commits in no copy of the trunk.
    Unmerged(usize),
    /// Whether it's merged couldn't be told.
    Unknown(&'a str),
    /// Checked out in another worktree, which stays.
    Held(&'a str),
    /// Checked out in the run's worktree, which stays.
    Stays,
}

impl State<'_> {
    /// It can be ticked: git can delete it.
    pub fn deletable(&self) -> bool {
        !matches!(self, State::Held(_) | State::Stays)
    }

    /// Deleting it loses nothing: it's merged, or has nothing to merge.
    pub fn safe(&self) -> bool {
        matches!(self, State::Merged(_) | State::NoCommits)
    }
}

/// Whether the close can go ahead without asking.
#[derive(Debug, PartialEq)]
pub(super) enum Settled {
    /// Everything is known, and every worktree is clean and every branch
    /// safe to delete.
    Safe,
    /// Something would be lost, or couldn't be checked.
    Unsafe,
    /// Still counting or checking.
    Waiting,
}

/// An answer a close waits on, as it comes.
pub(super) enum Heard {
    /// A worktree's uncommitted changes, by its folder.
    Counted(String, Result<usize, String>),
    /// The commands still running in a worktree, by its folder.
    Running(String, Vec<String>),
    /// The repository's worktrees and local branches.
    Listed(Result<Repo, String>),
    /// Whether a branch is merged, by its name.
    Merged(String, Result<proto::BranchMerge, String>),
}

/// Everything a close offers.
pub(super) struct Plan {
    pub groups: Vec<Group>,
    /// The repository's worktrees and local branches, once listed.
    pub repo: Option<Result<Repo, String>>,
}

/// A run's branches as the close lists them, from the top of its stack
/// down: the stack's, or only the one checked out when it's in none. The
/// trunk is never among them.
pub(super) fn run_branches(checked_out: Option<&str>, stack: Option<&proto::Stack>) -> Vec<String> {
    match stack {
        Some(stack) if checked_out.is_none_or(|b| stack.branches.iter().any(|s| s == b)) => {
            stack.branches.iter().rev().cloned().collect()
        }
        _ => checked_out.into_iter().map(String::from).collect(),
    }
}

impl Group {
    /// A run's group: `worktree` when its folder is a worktree rather than
    /// the workspace's checkout, whose branch checked out stays and so
    /// isn't listed.
    pub fn new(
        path: String,
        worktree: bool,
        checked_out: Option<&str>,
        branches: Vec<String>,
    ) -> Group {
        let branches = branches
            .into_iter()
            .filter(|b| worktree || Some(b.as_str()) != checked_out)
            .map(|name| Branch {
                here: Some(name.as_str()) == checked_out,
                name,
                merge: None,
                chosen: None,
            })
            .collect();
        Group {
            path,
            tree: worktree.then(Tree::default),
            branches,
        }
    }
}

impl Tree {
    pub fn safe(&self) -> bool {
        matches!(self.changes, Some(Ok(0)))
    }

    pub fn checked(&self) -> bool {
        self.chosen.unwrap_or(self.safe())
    }
}

impl Plan {
    /// The groups, with a branch listed by more than one run kept only in
    /// the one that has it checked out, else the first.
    pub fn new(mut groups: Vec<Group>) -> Plan {
        let here: HashSet<String> = (groups.iter())
            .flat_map(|g| g.branches.iter().filter(|b| b.here).map(|b| b.name.clone()))
            .collect();
        let mut seen = HashSet::new();
        for group in &mut groups {
            group
                .branches
                .retain(|b| (b.here || !here.contains(&b.name)) && seen.insert(b.name.clone()));
        }
        Plan { groups, repo: None }
    }

    /// Nothing to offer: no worktree and no branch.
    pub fn is_empty(&self) -> bool {
        (self.groups.iter()).all(|g| g.tree.is_none() && g.branches.is_empty())
    }

    /// The branches to ask about, once each.
    pub fn branch_names(&self) -> Vec<String> {
        (self.groups.iter())
            .flat_map(|g| g.branches.iter().map(|b| b.name.clone()))
            .collect()
    }

    /// The worktrees whose changes to count.
    pub fn tree_paths(&self) -> Vec<String> {
        (self.groups.iter())
            .filter(|g| g.tree.is_some())
            .map(|g| g.path.clone())
            .collect()
    }

    pub fn counted(&mut self, path: &str, result: Result<usize, String>) {
        for group in self.groups.iter_mut().filter(|g| g.path == path) {
            if let Some(tree) = &mut group.tree {
                tree.changes = Some(result.clone());
            }
        }
    }

    fn running(&mut self, path: &str, commands: Vec<String>) {
        for group in self.groups.iter_mut().filter(|g| g.path == path) {
            if let Some(tree) = &mut group.tree {
                tree.running = commands.clone();
            }
        }
    }

    pub fn merged(&mut self, branch: &str, result: Result<proto::BranchMerge, String>) {
        for b in (self.groups.iter_mut())
            .flat_map(|g| g.branches.iter_mut())
            .filter(|b| b.name == branch)
        {
            b.merge = Some(result.clone());
        }
    }

    pub fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Counted(path, result) => self.counted(&path, result),
            Heard::Running(path, commands) => self.running(&path, commands),
            Heard::Listed(repo) => self.listed(repo),
            Heard::Merged(branch, result) => self.merged(&branch, result),
        }
    }

    /// The repository listed: a branch no longer there, deleted outside the
    /// app, is dropped.
    pub fn listed(&mut self, repo: Result<Repo, String>) {
        if let Ok(repo) = &repo {
            for group in &mut self.groups {
                group
                    .branches
                    .retain(|b| b.here || repo.local.contains(&b.name));
            }
        }
        self.repo = Some(repo);
    }

    pub fn state<'a>(&'a self, group: &'a Group, branch: &'a Branch) -> State<'a> {
        if branch.here {
            if group.tree.as_ref().is_some_and(|t| !t.checked()) {
                return State::Stays;
            }
        } else {
            match &self.repo {
                None => return State::Checking,
                Some(Err(e)) => return State::Unknown(e),
                Some(Ok(repo)) => {
                    let held = (repo.worktrees.iter()).find(|(path, b)| {
                        *path != group.path && b.as_deref() == Some(&branch.name)
                    });
                    if let Some((path, _)) = held {
                        return State::Held(path);
                    }
                }
            }
        }
        match &branch.merge {
            None => State::Checking,
            Some(Err(e)) => State::Unknown(e),
            Some(Ok(m)) => match &m.merge {
                proto::Merge::NoCommits => State::NoCommits,
                proto::Merge::Into(into) => State::Merged(into),
                proto::Merge::Ahead(n) => State::Unmerged(*n),
            },
        }
    }

    /// Ticked: as chosen by hand, else when deleting it loses nothing.
    pub fn checked(&self, group: &Group, branch: &Branch) -> bool {
        let state = self.state(group, branch);
        state.deletable() && branch.chosen.unwrap_or(state.safe())
    }

    /// Whether it's all safe to delete without asking. A branch held by a
    /// worktree that stays isn't offered, so it doesn't count.
    pub fn settled(&self) -> Settled {
        let mut waiting = false;
        for group in &self.groups {
            match group.tree.as_ref().map(|t| &t.changes) {
                Some(None) => waiting = true,
                Some(Some(Ok(0))) | None => {}
                Some(Some(_)) => return Settled::Unsafe,
            }
            for branch in &group.branches {
                match self.state(group, branch) {
                    State::Checking => waiting = true,
                    State::Unmerged(_) | State::Unknown(_) => return Settled::Unsafe,
                    State::NoCommits | State::Merged(_) | State::Held(_) | State::Stays => {}
                }
            }
        }
        match waiting {
            true => Settled::Waiting,
            false => Settled::Safe,
        }
    }

    /// Why it isn't all safe to delete, in a few words, as a run set to
    /// close when merged says it didn't: the first thing that would be
    /// lost, or couldn't be checked. None while it's all safe or still
    /// being found out.
    pub fn blocker(&self) -> Option<String> {
        for group in &self.groups {
            match group.tree.as_ref().and_then(|t| t.changes.as_ref()) {
                Some(Ok(0)) | None => {}
                Some(Ok(n)) => return Some(plural(*n, "uncommitted change")),
                Some(Err(_)) => return Some("its changes couldn't be counted".into()),
            }
            for branch in &group.branches {
                match self.state(group, branch) {
                    State::Unmerged(n) => {
                        let commits = plural(n, "commit");
                        let verb = if n == 1 { "isn't" } else { "aren't" };
                        return Some(format!("{commits} on {} {verb} merged", branch.name));
                    }
                    State::Unknown(_) => {
                        return Some(format!("couldn't tell whether {} is merged", branch.name));
                    }
                    _ => {}
                }
            }
        }
        None
    }

    /// What goes with the run in `path`, as ticked: its worktree, and the
    /// branches to delete after. One not known safe is forced, as the user
    /// ticked it by hand; one merged or with no commits isn't, so `ridged`
    /// checks again.
    pub fn going(&self, path: &str) -> (bool, Vec<Deleting>) {
        let Some(group) = self.groups.iter().find(|g| g.path == path) else {
            return (false, Vec::new());
        };
        let worktree = group.tree.as_ref().is_some_and(Tree::checked);
        let branches = (group.branches.iter())
            .filter(|b| self.checked(group, b))
            .map(|b| Deleting {
                name: b.name.clone(),
                force: !self.state(group, b).safe(),
                tell: true,
            })
            .collect();
        (worktree, branches)
    }

    /// The things a click or the keys can tick, in the dialog's order: a
    /// group's worktree, then its branches that can be deleted.
    pub fn toggles(&self) -> Vec<Toggle> {
        let mut out = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            if group.tree.is_some() {
                out.push(Toggle::Tree(g));
            }
            for (b, branch) in group.branches.iter().enumerate() {
                if self.state(group, branch).deletable() {
                    out.push(Toggle::Branch(g, b));
                }
            }
        }
        out
    }

    /// Ticks or unticks one by hand.
    pub fn toggle(&mut self, toggle: Toggle) {
        match toggle {
            Toggle::Tree(g) => {
                if let Some(tree) = self.groups.get_mut(g).and_then(|g| g.tree.as_mut()) {
                    tree.chosen = Some(!tree.checked());
                }
            }
            Toggle::Branch(g, b) => {
                let Some(group) = self.groups.get(g) else {
                    return;
                };
                let Some(branch) = group.branches.get(b) else {
                    return;
                };
                if !self.state(group, branch).deletable() {
                    return;
                }
                let on = !self.checked(group, branch);
                self.groups[g].branches[b].chosen = Some(on);
            }
        }
    }
}

/// How a note reads beside what it's about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tone {
    /// Safe, or still being found out.
    Fine,
    /// Not safe, so it's kept unless ticked.
    Kept,
    /// Not safe, and ticked: it's lost.
    Lost,
}

fn plural(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

/// What the dialog says beside a worktree.
pub(super) fn tree_note(tree: &Tree) -> (String, Tone) {
    match &tree.changes {
        None => ("counting changes…".into(), Tone::Fine),
        Some(Ok(0)) => ("no uncommitted changes".into(), Tone::Fine),
        Some(Ok(n)) if tree.checked() => (
            format!("{}, lost with it", plural(*n, "uncommitted change")),
            Tone::Lost,
        ),
        Some(Ok(n)) => (
            format!("{}, so it's kept", plural(*n, "uncommitted change")),
            Tone::Kept,
        ),
        Some(Err(e)) if tree.checked() => (format!("changes unknown ({e})"), Tone::Lost),
        Some(Err(e)) => (format!("changes unknown ({e}), so it's kept"), Tone::Kept),
    }
}

/// How many commands the tooltip of what's still running lists.
const RUNNING_SHOWN: usize = 6;

/// What's still running in a worktree, for the dialog: how many beside it,
/// and what the tooltip on that says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Running {
    pub count: String,
    /// They're stopped, as the worktree goes.
    pub stopped: bool,
    pub heading: &'static str,
    pub commands: Vec<String>,
    /// Said under the commands, when there are more.
    pub more: Option<String>,
}

pub(super) fn running(tree: &Tree) -> Option<Running> {
    let n = tree.running.len();
    let stopped = tree.checked();
    (n > 0).then(|| Running {
        count: format!("{n} still running"),
        stopped,
        heading: match (stopped, n) {
            (true, _) => "Stopped when closed",
            (false, 1) => "It keeps running",
            (false, _) => "They keep running",
        },
        commands: tree.running.iter().take(RUNNING_SHOWN).cloned().collect(),
        more: (n > RUNNING_SHOWN).then(|| format!("and {} more", n - RUNNING_SHOWN)),
    })
}

/// What the dialog says beside a branch.
pub(super) fn branch_note(state: &State, checked: bool) -> (String, Tone) {
    let not_safe = |text: String| match checked {
        true => (text, Tone::Lost),
        false => (format!("{text}, so it's kept"), Tone::Kept),
    };
    match state {
        State::Checking => ("checking whether it's merged…".into(), Tone::Fine),
        State::NoCommits => ("no commits of its own".into(), Tone::Fine),
        State::Merged(into) if into.starts_with("pull request") => {
            (format!("merged by {into}"), Tone::Fine)
        }
        State::Merged(into) => (format!("merged into {into}"), Tone::Fine),
        State::Unmerged(n) => not_safe(format!(
            "not merged: {} in no copy of the trunk",
            plural(*n, "commit")
        )),
        State::Unknown(e) => not_safe(format!("couldn't tell whether it's merged ({e})")),
        State::Held(path) => (
            format!(
                "checked out in {}, so it stays",
                path.trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or(path)
            ),
            Tone::Fine,
        ),
        State::Stays => (
            "checked out in the worktree, so it stays with it".into(),
            Tone::Fine,
        ),
    }
}

/// One thing to tick: a group's worktree, or one of its branches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Toggle {
    Tree(usize),
    Branch(usize, usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(into: &str) -> Result<proto::BranchMerge, String> {
        Ok(proto::BranchMerge {
            merge: proto::Merge::Into(into.into()),
            tip: "abc".into(),
        })
    }

    fn no_commits() -> Result<proto::BranchMerge, String> {
        Ok(proto::BranchMerge {
            merge: proto::Merge::NoCommits,
            tip: "abc".into(),
        })
    }

    fn unmerged(ahead: usize) -> Result<proto::BranchMerge, String> {
        Ok(proto::BranchMerge {
            merge: proto::Merge::Ahead(ahead),
            tip: "def".into(),
        })
    }

    fn stack(branches: &[&str], at: usize) -> proto::Stack {
        proto::Stack {
            trunk: "main".into(),
            branches: branches.iter().map(|b| b.to_string()).collect(),
            at,
            needs_rebase: false,
            can_move: true,
        }
    }

    fn repo(worktrees: &[(&str, &str)], local: &[&str]) -> Repo {
        Repo {
            worktrees: (worktrees.iter())
                .map(|(p, b)| (p.to_string(), Some(b.to_string())))
                .collect(),
            local: local.iter().map(|b| b.to_string()).collect(),
        }
    }

    /// A run in a worktree on the middle of a stack of three.
    fn stacked() -> Plan {
        let s = stack(&["a", "b", "c"], 1);
        let branches = run_branches(Some("b"), Some(&s));
        let mut plan = Plan::new(vec![Group::new("/w/b".into(), true, Some("b"), branches)]);
        plan.listed(Ok(repo(
            &[("/repo", "main"), ("/w/b", "b")],
            &["main", "a", "b", "c"],
        )));
        plan
    }

    fn names(plan: &Plan) -> Vec<&str> {
        (plan.groups.iter())
            .flat_map(|g| g.branches.iter().map(|b| b.name.as_str()))
            .collect()
    }

    #[test]
    fn a_stacked_run_offers_every_branch_of_its_stack_from_the_top_down() {
        let s = stack(&["a", "b", "c"], 0);
        assert_eq!(run_branches(Some("a"), Some(&s)), ["c", "b", "a"]);
        assert_eq!(run_branches(Some("solo"), None), ["solo"]);
        assert_eq!(run_branches(None, None), Vec::<String>::new());
        // A stack that doesn't hold the branch checked out isn't the run's.
        assert_eq!(run_branches(Some("other"), Some(&s)), ["other"]);
    }

    #[test]
    fn only_what_is_safe_starts_checked() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(0));
        plan.merged("a", merged("pull request #3"));
        plan.merged("b", merged("origin/main"));
        plan.merged("c", unmerged(2));
        let g = &plan.groups[0];
        assert!(g.tree.as_ref().unwrap().checked());
        let checked: Vec<bool> = g.branches.iter().map(|b| plan.checked(g, b)).collect();
        // c, b, a: the top isn't merged.
        assert_eq!(checked, [false, true, true]);
        assert_eq!(plan.state(g, &g.branches[0]), State::Unmerged(2));
        assert_eq!(plan.settled(), Settled::Unsafe);
    }

    #[test]
    fn a_branch_with_no_commits_says_so_and_goes_as_a_merged_one_does() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(0));
        plan.merged("a", merged("main"));
        plan.merged("b", no_commits());
        plan.merged("c", merged("pull request #9"));
        let g = &plan.groups[0];
        let b = &g.branches[1];
        assert_eq!(plan.state(g, b), State::NoCommits);
        assert!(plan.checked(g, b));
        assert_eq!(
            branch_note(&plan.state(g, b), true),
            ("no commits of its own".into(), Tone::Fine)
        );
        assert_eq!(plan.settled(), Settled::Safe);
        let (_, branches) = plan.going("/w/b");
        assert!(branches.iter().all(|d| !d.force));
        // Its worktree with changes ticked by hand, it still goes unforced.
        plan.counted("/w/b", Ok(1));
        plan.toggle(Toggle::Tree(0));
        let (worktree, branches) = plan.going("/w/b");
        assert!(worktree);
        let forced: Vec<(&str, bool)> = (branches.iter())
            .map(|d| (d.name.as_str(), d.force))
            .collect();
        assert_eq!(forced, [("c", false), ("b", false), ("a", false)]);
    }

    #[test]
    fn a_worktree_with_changes_starts_unchecked_and_keeps_its_branch() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(3));
        for b in ["a", "b", "c"] {
            plan.merged(b, merged("main"));
        }
        let g = &plan.groups[0];
        assert!(!g.tree.as_ref().unwrap().checked());
        // The branch checked out in it stays with it; the others can go.
        assert_eq!(plan.state(g, &g.branches[1]), State::Stays);
        let (worktree, branches) = plan.going("/w/b");
        assert!(!worktree);
        let gone: Vec<&str> = branches.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(gone, ["c", "a"]);
        assert_eq!(plan.settled(), Settled::Unsafe);
    }

    #[test]
    fn ticking_by_hand_deletes_anyway_and_forces_what_is_not_merged() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(3));
        plan.merged("a", merged("main"));
        plan.merged("b", merged("main"));
        plan.merged("c", unmerged(2));
        plan.toggle(Toggle::Tree(0));
        plan.toggle(Toggle::Branch(0, 0));
        let (worktree, branches) = plan.going("/w/b");
        assert!(worktree);
        let forced: Vec<(&str, bool)> = (branches.iter())
            .map(|d| (d.name.as_str(), d.force))
            .collect();
        assert_eq!(forced, [("c", true), ("b", false), ("a", false)]);
        // And unticking a merged one keeps it.
        plan.toggle(Toggle::Branch(0, 2));
        assert_eq!(plan.going("/w/b").1.len(), 2);
    }

    #[test]
    fn nothing_starts_checked_while_it_is_still_being_checked() {
        let plan = stacked();
        let g = &plan.groups[0];
        assert!(!g.tree.as_ref().unwrap().checked());
        assert!(g.branches.iter().all(|b| !plan.checked(g, b)));
        assert_eq!(plan.settled(), Settled::Waiting);
        assert_eq!(plan.going("/w/b"), (false, Vec::new()));
    }

    #[test]
    fn a_branch_that_cannot_be_checked_starts_unchecked() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(0));
        plan.merged("a", Err("gh failed".into()));
        plan.merged("b", merged("main"));
        plan.merged("c", merged("main"));
        let g = &plan.groups[0];
        assert_eq!(plan.state(g, &g.branches[2]), State::Unknown("gh failed"));
        assert!(!plan.checked(g, &g.branches[2]));
        assert_eq!(plan.settled(), Settled::Unsafe);
    }

    #[test]
    fn everything_clean_and_merged_closes_without_asking() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(0));
        plan.merged("a", merged("main"));
        plan.merged("b", merged("main"));
        assert_eq!(plan.settled(), Settled::Waiting);
        plan.merged("c", merged("pull request #9"));
        assert_eq!(plan.settled(), Settled::Safe);
        let (worktree, branches) = plan.going("/w/b");
        assert!(worktree);
        assert_eq!(branches.len(), 3);
        assert!(branches.iter().all(|d| !d.force && d.tell));
    }

    #[test]
    fn what_still_runs_is_counted_and_never_makes_a_close_ask() {
        let mut plan = stacked();
        plan.counted("/w/b", Ok(0));
        for b in ["a", "b", "c"] {
            plan.merged(b, merged("main"));
        }
        let tree = |plan: &Plan| running(plan.groups[0].tree.as_ref().unwrap());
        assert_eq!(tree(&plan), None);
        let commands = |n: usize| (0..n).map(|i| format!("sleep {i}")).collect::<Vec<_>>();
        plan.hear(Heard::Running("/w/b".into(), commands(1)));
        let one = tree(&plan).unwrap();
        assert_eq!(
            (one.count.as_str(), one.heading, one.more),
            ("1 still running", "Stopped when closed", None)
        );
        assert_eq!(plan.settled(), Settled::Safe);
        assert_eq!(plan.blocker(), None);

        plan.hear(Heard::Running("/w/b".into(), commands(9)));
        let nine = tree(&plan).unwrap();
        assert_eq!(nine.commands, commands(6));
        assert_eq!(nine.more.as_deref(), Some("and 3 more"));
        // Its worktree kept, they go on.
        plan.toggle(Toggle::Tree(0));
        let kept = tree(&plan).unwrap();
        assert_eq!((kept.stopped, kept.heading), (false, "They keep running"));
    }

    #[test]
    fn what_stops_a_close_when_merged_is_said_in_a_few_words() {
        let mut plan = stacked();
        assert_eq!(plan.blocker(), None);
        plan.counted("/w/b", Ok(2));
        plan.merged("a", merged("main"));
        plan.merged("b", merged("main"));
        plan.merged("c", unmerged(1));
        assert_eq!(plan.blocker().as_deref(), Some("2 uncommitted changes"));
        plan.counted("/w/b", Ok(0));
        assert_eq!(
            plan.blocker().as_deref(),
            Some("1 commit on c isn't merged")
        );
        plan.merged("c", Err("gh failed".into()));
        assert_eq!(
            plan.blocker().as_deref(),
            Some("couldn't tell whether c is merged")
        );
        plan.hear(Heard::Merged("c".into(), merged("pull request #9")));
        assert_eq!(plan.blocker(), None);
        assert_eq!(plan.settled(), Settled::Safe);
    }

    #[test]
    fn a_branch_in_another_worktree_is_kept_with_why() {
        let s = stack(&["a", "b"], 1);
        let mut plan = Plan::new(vec![Group::new(
            "/w/b".into(),
            true,
            Some("b"),
            run_branches(Some("b"), Some(&s)),
        )]);
        plan.listed(Ok(repo(
            &[("/repo", "main"), ("/w/a", "a"), ("/w/b", "b")],
            &["a", "b"],
        )));
        plan.counted("/w/b", Ok(0));
        plan.merged("a", merged("main"));
        plan.merged("b", merged("main"));
        let g = &plan.groups[0];
        assert_eq!(plan.state(g, &g.branches[1]), State::Held("/w/a"));
        assert!(!plan.checked(g, &g.branches[1]));
        assert_eq!(plan.toggles(), [Toggle::Tree(0), Toggle::Branch(0, 0)]);
        // Held, it isn't offered, so it doesn't stop a close without asking.
        assert_eq!(plan.settled(), Settled::Safe);
        let gone: Vec<String> = plan.going("/w/b").1.into_iter().map(|d| d.name).collect();
        assert_eq!(gone, ["b"]);
    }

    #[test]
    fn a_branch_already_deleted_is_not_listed() {
        let mut plan = stacked();
        plan.listed(Ok(repo(&[("/w/b", "b")], &["b", "c"])));
        assert_eq!(names(&plan), ["c", "b"]);
    }

    #[test]
    fn the_checkout_offers_its_stack_but_not_the_branch_it_stays_on() {
        let s = stack(&["a", "b", "c"], 2);
        let group = Group::new(
            "/repo".into(),
            false,
            Some("c"),
            run_branches(Some("c"), Some(&s)),
        );
        assert!(group.tree.is_none());
        let mut plan = Plan::new(vec![group]);
        assert_eq!(names(&plan), ["b", "a"]);
        plan.listed(Ok(repo(&[("/repo", "c")], &["a", "b", "c"])));
        plan.merged("a", merged("main"));
        plan.merged("b", unmerged(1));
        let g = &plan.groups[0];
        assert!(plan.checked(g, &g.branches[1]));
        assert!(!plan.checked(g, &g.branches[0]));
        // A checkout on a branch in no stack has nothing to offer.
        let plain = Plan::new(vec![Group::new(
            "/repo".into(),
            false,
            Some("main"),
            vec!["main".into()],
        )]);
        assert!(plain.is_empty());
        assert_eq!(plain.settled(), Settled::Safe);
    }

    #[test]
    fn a_workspace_lists_each_branch_once_under_the_run_that_has_it() {
        // Two runs on one stack: the branch checked out in a worktree stays
        // under that run.
        let s = stack(&["a", "b"], 0);
        let plan = Plan::new(vec![
            Group::new(
                "/w/b".into(),
                true,
                Some("b"),
                run_branches(Some("b"), Some(&s)),
            ),
            Group::new(
                "/w/a".into(),
                true,
                Some("a"),
                run_branches(Some("a"), Some(&s)),
            ),
        ]);
        let per: Vec<Vec<&str>> = (plan.groups.iter())
            .map(|g| g.branches.iter().map(|b| b.name.as_str()).collect())
            .collect();
        assert_eq!(per, [vec!["b"], vec!["a"]]);
        assert_eq!(plan.tree_paths(), ["/w/b", "/w/a"]);
    }

    #[test]
    fn each_note_says_why_what_is_unchecked_is_kept() {
        let tree = |changes, chosen| Tree {
            changes: Some(changes),
            chosen,
            running: Vec::new(),
        };
        assert_eq!(tree_note(&tree(Ok(0), None)).1, Tone::Fine);
        assert_eq!(
            tree_note(&tree(Ok(1), None)),
            ("1 uncommitted change, so it's kept".into(), Tone::Kept)
        );
        assert_eq!(
            tree_note(&tree(Ok(3), Some(true))),
            ("3 uncommitted changes, lost with it".into(), Tone::Lost)
        );
        assert_eq!(
            branch_note(&State::Unmerged(2), false),
            (
                "not merged: 2 commits in no copy of the trunk, so it's kept".into(),
                Tone::Kept
            )
        );
        assert_eq!(branch_note(&State::Unmerged(1), true).1, Tone::Lost);
        assert_eq!(
            branch_note(&State::Merged("pull request #4"), true).0,
            "merged by pull request #4"
        );
        assert_eq!(
            branch_note(&State::Merged("origin/main"), true).0,
            "merged into origin/main"
        );
        assert_eq!(
            branch_note(&State::Held("/src/repo.worktrees/a/"), false).0,
            "checked out in a, so it stays"
        );
    }

    #[test]
    fn a_listing_that_fails_leaves_other_branches_unchecked() {
        let mut plan = stacked();
        plan.listed(Err("git failed".into()));
        plan.counted("/w/b", Ok(0));
        for b in ["a", "b", "c"] {
            plan.merged(b, merged("main"));
        }
        let g = &plan.groups[0];
        assert!(plan.checked(g, &g.branches[1]), "its own branch still goes");
        assert_eq!(plan.state(g, &g.branches[0]), State::Unknown("git failed"));
        assert_eq!(plan.settled(), Settled::Unsafe);
    }
}
