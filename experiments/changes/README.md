# Changes view spike

The sixth spike in `docs/design.md`: the changes view, with its three modes and the "changed
only" filter, on a large repository. A GPUI window shows a worktree's files as a tree with each
mode's changes on it, and a file's diff beside it. `measure` times the same work without the
window.

- `src/git.rs` holds the queries `ridged` would run, free of GPUI.
- `src/tree.rs` builds the tree: every tracked and untracked file, deleted files as ghost
  entries, and a count of changes below each folder. "Changed only" filters the same tree.
- `checks/scenario.sh` makes a trail as an agent leaves it, in a worktree of a large repository.

## Running it

```sh
cargo build --release
./target/release/changes-spike <repo> [--base <branch>] [--mode unstaged|uncommitted|branch] [--all] [--select <path>]
./target/release/measure <repo> [--base <branch>] [--runs <n>]
```

The window opens in Branch mode, showing changed files only. Keys:

- 1, 2 and 3: Unstaged, Uncommitted and Branch.
- C: changed only.
- Up and Down: the previous and next changed file.
- F5: look again.

A click opens a folder or shows a file's diff. The options set how it starts, so each state can
be captured without typing into it.

## What it shows

On 2026-12-18, on Linux, on this machine's NVMe disk, with git 2.56.1.

### The repositories

- **Linux:** a shallow clone with history since October 2024. It has 97,401 tracked files, a
  1.6 GB `.git`, and 200,152 commits.
- **Linux, the full history:** a bare clone without file contents. It has 1,510,922 commits,
  used to time the merge-base on deep history.
- **This repository:** 87 files, as the small case.

### The scenario

`checks/scenario.sh` makes a worktree of Linux whose branch starts 50 commits behind
`origin/master`. Its three commits change 20 files, add 5, delete 3 and rename 2. On top of
those it leaves 5 files staged, 5 changed but unstaged, and 3 untracked.

Each mode counts its changes correctly:

| Mode | Changes |
|---|---|
| Unstaged | 8 (5 unstaged, 3 untracked) |
| Uncommitted | 13 (adds the 5 staged) |
| Branch | 43 (adds the 3 commits' 30) |

Deleted files appear as ghosts. Renames show the old name, or the old folder when only the
folder changed.

The huge range is the same worktree with the base set to `v6.12`, so Branch mode covers two
years of Linux: 64,649 changed files.

### Times

Medians of 5 runs, warm. Each mode's git commands run in parallel:
- the mode's diff, after the merge-base in Branch mode;
- the untracked files;
- every tracked file, for the tree.

| | Linux, scenario | Linux, base `v6.12` | This repository |
|---|---|---|---|
| Unstaged | 72 ms | 72 ms | 2 ms |
| Uncommitted | 75 ms | 75 ms | 3 ms |
| Branch | 82 ms | 1.9 s | 4 ms |
| Building the tree | 54 ms, 103,745 nodes | 76 ms, 108,452 nodes | 0.1 ms |
| Rows, changed only | 51, in 0.01 ms | 70,399, in 1.4 ms | 12 |
| Rows, every folder open | 103,744, in 2.5 ms | 108,451, in 2.8 ms | 132 |
| One file's diff | 13 ms | 12 ms; 38 ms for 67,292 lines | 1 ms |

- **The floor is the untracked files:** `git ls-files --others --exclude-standard` takes 65 to
  75 ms on Linux, whatever the mode, as it walks the worktree. The untracked cache didn't
  change that; `git status` took 80 ms with it on. Run in turn rather than in parallel, Branch
  mode took 143 ms, plus 21 ms for the tracked files.
- **A far base costs the merge-base:** 1.6 s of the 1.9 s against `v6.12`. On the full
  history it took:

  | Merge-base with HEAD | No commit-graph | Commit-graph |
  |---|---|---|
  | 50 commits back | 55 ms | 4 ms |
  | `v6.12`, two years back | 1.7 s | 98 ms |
  | `v4.0`, eleven years back | 8.2 s | 0.6 s |

  Writing the commit-graph took 14 s. Git writes one during `gc` and `git maintenance`, but a
  fresh clone has none, and git ignores one in a shallow clone. A trail's branch is close to its
  base, so the near case is the usual one.
- **Past the rename limit, renames go unseen:** against `v6.12`, git skipped exhaustive rename
  detection, as there were more candidates than `diff.renameLimit`. Some renames then show as an
  add and a delete. That's right enough for a range this size.
- **The window keeps up:** both lists draw only the rows on screen, so 70,399 rows and a
  67,292-line diff scroll like 50. The tree is rebuilt off the UI thread, and folders opened or
  closed are kept by path across refreshes.

### What crosses the link

The spike runs git in the app's own process. Through `ridged` these are the bytes each answer
would be:

| On Linux | Raw | gzip |
|---|---|---|
| Every tracked file's path | 3.9 MB | 536 KB |
| The scenario's changes, Branch mode | 1.9 KB | 303 B |
| The changes against `v6.12` | 2.7 MB | 389 KB |
| A folder's listing (the top level) | 368 B | 271 B |

So the whole file list is too big to send on each refresh. `ridged` builds the tree and keeps
it, as it already watches the worktree. The app gets the changed paths, with the counts, and a
folder's children as it opens. A typical branch's changes are then a couple of kilobytes, and
only a range like the one against `v6.12` is big.

## Still open

- **When to look again:** the watcher's events, run together over a short delay, would set off
  the 80 ms refresh. How short a delay keeps up with an agent writing many files without
  refreshing for each one is still to measure.
- **A very large file's diff:** 67,292 lines were fine. A diff of millions of lines, or of a
  minified file on one line, belongs with the editor's long-line and large-file question.
- **The base branch for a stack:** detection here takes `origin/HEAD`, then `main` or `master`.
  A pull request's base, when it's another branch, comes with the pull requests work.
