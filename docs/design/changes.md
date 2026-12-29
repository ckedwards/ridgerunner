# Changes

Changes is what the run changed, as diffs. Nothing in it is kept open: a click shows a file's
diff, and the next click another's.

One toggle, three comparisons:

| Mode | Compares | Use |
|---|---|---|
| Unstaged | Working tree against the index | What changed since I last staged |
| Uncommitted | Working tree against `HEAD` | Everything not yet committed |
| Branch | Working tree against the merge-base with the base branch | Everything this worktree has done; the default |

- **The list** is a tree of the changed files, with the three modes over it and what the chosen one
  has changed. Each file is badged: added, modified, deleted, struck through, or renamed. Up and
  Down go through them; 1, 2 and 3 switch modes. Its width is the tree's in Files, dragged in either.
- **The shown file** is its diff. An added one is itself, every line marked added, as its diff
  would be all additions; a deleted one is all removals. "File" over a file that's there goes to Files,
  on that file, to read or edit it.
- **Untracked files:** count as added.
- **Base branch:** detected from the remote's default branch, overridable per repository.
- **No shared history:** when the branch has no commit in common with its base, as after the
  base's history was re-made, or for a branch made from an orphan checkout, Branch mode lists
  nothing and says so: "spike/native-agent shares no history with master, so there's nothing
  to compare it with", with buttons for Uncommitted and Unstaged, which still work. In a shallow
  clone it adds that the shared history may not have been fetched. It shows no fallback, such
  as every file as added: that would bury the note under the whole repository, and isn't
  what the branch did.
- **Errors** say what git said, or a sentence when it said nothing: never a bare command.
- **Freshness:** the daemon watches what git doesn't ignore in the worktree, its git
  directory, and the repository's branches, its own and the remote's, and pushes updates. The
  branches are shared by every worktree: in a stack the branch below is often another run's,
  and its commits move what Branch mode compares with.
- **One look is three git commands at once:** the mode's `git diff --name-status`, after
  `git merge-base` in Branch mode; the untracked files; and the tracked files, for the tree.
  `git diff --numstat` runs beside the first, for the lines added and removed.
