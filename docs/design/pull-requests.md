# Pull requests

The aim is to review a run's pushed code as GitHub shows it: the diff, review comments,
checks and, for a stack, its place in the stack.

- **GitHub's page, not a copy of it:** the pull request view is GitHub's page for the run's branch. Review threads,
  suggestions and stack controls are GitHub's, so they stay current without work here.
- **One row over it, and no address bar,** as the view has one place to be:
  - **On the pull request,** its state: how many checks failed, with the first one's name, and Fix CI; how many were
    cancelled, with no Fix CI, as they need running again; the
    unresolved comments, whose button opens Address review comments; or that checks are running or
    passed, with the review's state. Both buttons open the command's options in
    [Commands](workspaces-and-runs.md#commands), and start nothing by themselves.
  - **Anywhere else,** "‹ Return to #42" in its place, with the page's title and site, whose
    tooltip gives the title and the full address. The pull request's own tabs (Commits, Checks, Files changed) aren't
    elsewhere; another pull request is, one of the stack's too, as the run stays on its branch.
  - **At its end,** reload and a ⋯ menu with the rest of a page tab's bar: back, forward, find, page size, "Let the
    agent use this page", copy the address, and open in the system's browser. The keys for them
    work as in any page.
- **With no pull request** for the branch, the view says so, over the ridges.
- **Links:** following one stays in the view; a link that asks for a new window, or is clicked with the
  middle button or with Ctrl held, opens a page tab on the Bench, with its bar.
- **What opens there:** any pull request of the run's stack, from the chip's panel, a terminal's
  Ctrl+click or the agent's `show`. Any other is a page tab.
- **What the app adds:** it finds the pull request for the run's branch, shows its review
  and check state on the run, and opens it with one action. It looks when the run is shown, at
  most once a minute, through `gh pr view` on the run's host, and at once when the folder's
  branch changes, as after a checkout, which moves `HEAD`, or when the run's chip opens its
  panel, unless a look is already waiting for its answer; one branch's pull request isn't
  shown on another. The run's chip, at the end of each view's top row, shows the number, draft,
  merged or closed, the review decision, the checks: ✓ all passed, ✗ how many failed or, with none failed, were cancelled, ●
  how many are still running, and "auto-merge" while GitHub's auto-merge is on. A pull request's number in the chip's panel opens it in the
  pull request view.
- **Right base for local changes:** Changes' Branch mode compares against the pull
  request's base, which in a stack is the branch below, not the trunk; before there is a pull
  request, against the branch below in its stack. Of the base's local branch and the
  remote's, it compares from the nearer merge-base: the branch below is often ahead of what
  was pushed, and the trunk behind what was fetched.
- **The history only through Sync stack:** the app moves along a stack, adds to it and starts
  one, as in [Stacks](#stacks), and rebases and pushes only when asked, through the Sync stack
  command, as in [Commands](workspaces-and-runs.md#commands). It merges only at the user's word: their switch for
  GitHub's auto-merge, and Merge now when it asks, as in
  [Closing a run once it's merged](workspaces-and-runs.md#closing-a-run-once-its-merged).
- **Sign-in:** the pull request is looked up through `gh`, so the app stores no tokens. The
  browser keeps its own GitHub session.

## Stacks

A stack is a chain of branches, each a pull request on the one below, as `gh stack` makes
them and GitHub's stacked pull requests show them: a "1/2" on the page, and a list from the
top branch down to the trunk.

- **One run per stack:** the run's worktree walks the stack, checking out the branch above or
  below in place, rather than a run for each branch. Its files, Branch mode's base and
  pull request follow the branch checked out, as they already do after a checkout.
- **Moving and a new branch, from the app or the agent:** in the chip's panel, a click on a
  branch moves the run there (`gh stack checkout <branch>`), and Add to stack makes a branch
  on top (`gh stack add <name>`), in the run's worktree. A branch in no stack has Create stack
  in its place, which makes the branch the bottom of a new stack and the new one above it
  (`gh stack init --base <trunk> <branch> <name>`); its trunk is the one Branch mode compares
  with, and on the trunk itself the new branch is the stack. The agent runs `gh stack` in its
  terminal as it likes, and the app follows wherever it leaves the worktree.
- **A stack made elsewhere comes whole:** a run on one branch of a stack made on another
  machine, or by someone else, gets the stack's other branches too, so it can move along
  it. A new run on a branch that exists, from the "+" dialog or `start_run`, runs
  `gh stack checkout <branch>` in its worktree once it's made, which asks GitHub for the
  branch's stack, fetches its branches and records it in `gh stack`'s file, and leaves the
  worktree on its branch. A branch in no stack, a host without `gh` or `gh stack`, or
  GitHub out of reach leave the run as it was, without a notice. For a run already open
  on such a branch, opening the chip's panel asks GitHub whether the branch's pull request
  is in a stack, read only (`gh api repos/{owner}/{repo}/stacks?pull_request=<n>`); if it
  is, the panel offers Get the whole stack, the same command, in place of Create stack.
  Neither runs for a branch `gh stack` already tracks, as a stack's trunk among others,
  nor for one named by digits alone, which it reads as a number: both would move the
  worktree to another branch.
- **One chip for where the run is,** at the end of each view's top row: the branch, its place in the
  stack counted from the bottom as GitHub counts it ("2/3"), and its pull request, with an
  amber ⚠ when the branch needs a rebase or gh has a problem. The Bench's row holds only the
  tabs, the chip and the run's ⋯ menu.
- **The chip's panel,** drawn after GitHub's stack panel: the stack's branches from the top
  down to the trunk, each with its pull request's title, number and checks, and the run's
  marked; Add to stack; the rebase note, with Sync stack and `gh stack rebase` to copy; and
  gh's problems, as
  in [gh on the host](#gh-on-the-host). A branch in no stack gets the panel with its pull
  request and Create stack. At its foot, the switches Auto-merge, for the open pull request
  of the branch checked out, and Close when merged, as in
  [Closing a run once it's merged](workspaces-and-runs.md#closing-a-run-once-its-merged).
- **The run's actions in a ⋯ menu** at the end of the row, New run and Close run, in place of
  the "+ run" and "close run" there with one run.
- **The pull request view follows the run:** when the run's branch changes, up or down the
  stack or a new branch, from the app or the agent, the view goes to the new
  branch's pull request. Until that's known the page it had stays, and through a rebase too, when
  the run is on no branch, so the view is only empty when there's no pull request.
- **The page doesn't move the run:** going to another pull request of the stack on GitHub's
  page, from its stack menu or Shift+J and Shift+K, only changes the page. The run stays on
  its branch.
- **Sync stack never deletes commits that are only on GitHub,** such as a suggestion accepted
  there, which `gh stack sync` and `gh stack push` overwrite without a word
  ([gh-stack #380](https://github.com/github/gh-stack/issues/380)). With Push after on, it
  asks the remote for its branches before the rebase and again before the push, and stops,
  naming the branch and the commits, with the command that brings them in, when the push would
  delete any: when the remote's tip was never in the local branch, by its reflog. So a commit
  amended or rebased here is replaced as before, and a branch without a reflog stops it where
  it can't tell. Before the rebase, a branch that's only behind is fine, as `gh stack` brings
  it up first. One that's merged or queued isn't pushed, so it's left out. Sync branch stops
  the same way, also when the branch is only behind, as nothing brings that one up.
- **Needs rebase:** a branch that doesn't hold the tip of the branch below, because the
  branch below moved or was merged, is marked on the run, so its changes aren't mistaken for
  the branch's own. The chip's note starts Sync stack, as in [Commands](workspaces-and-runs.md#commands).
- **Read from `gh stack`'s own file:** `ridged` reads `.git/gh-stack` in the repository's git
  directory, which lists each stack's trunk and its branches from the bottom, and watches it
  with the branches. It works out "needs rebase" itself with git, rather than running
  `gh stack view --json`, which costs a process and can reach GitHub, on every look. A host
  without `gh stack` has no controls, only Create stack grayed out for a branch in no stack, as
  in [gh on the host](#gh-on-the-host), and a branch in no stack has only Create stack; their
  base is the pull request's or the default branch, as before. A branch added to the stack only on GitHub
  ("Add to stack") reaches the file with `gh stack sync`; until then the pull request's base
  still gives Branch mode the branch below.

## gh on the host

Pull requests and stacks go through `gh` and `gh stack` on the workspace's host, so the app
says when they're missing, rather than leaving the chip's parts out without a word.

- **What's asked,** on the workspace's host, when the run is first shown, when its chip's
  panel opens, and when its agent finishes a turn: whether `gh` is installed, whether it's
  signed in (`gh auth status`), and whether `gh stack` is installed.
- **Said only where it matters:** a missing or signed-out `gh` for a repository with a remote
  on GitHub, and a missing `gh stack` for a branch in a stack. A folder elsewhere never hears
  of them.
- **Create stack without `gh stack`,** for a branch in no stack: where `gh` is otherwise ready
  and the repository is on GitHub, the panel has Create stack grayed out, "Needs gh stack,
  which isn't installed", with the command to copy and Fix with AI. The chip says nothing of
  it, so whoever doesn't use stacks isn't nagged. It works as soon as `gh stack` is found.
- **On the chip and in its panel:** the chip turns amber with a short word ("no gh", "gh
  signed out", "no gh stack"), and its panel says what's off and the fix, with the command to
  copy. Never a popup or a system notification.
- **Fix with AI,** for `gh` or `gh stack` not installed: the note's button sends the run's
  agent a request to install it, which it works through in its own terminal, and shows the
  agent. Signing in isn't offered: `gh auth login` is the user's to run, and the note gives it
  to copy.

## The run follows its agent

A run points at the worktree its agent is working in. When the agent moves into the worktree
of another of the run's own branches, the run moves with it: its files, its watch and its
pull request. Its open files stay behind, as they were the other worktree's. That's for one agent working in one worktree; subagents and edits across
many worktrees don't move it.

- **From Claude Code's hooks:** the app's hooks include `CwdChanged`, which fires when a
  command in the main conversation changes its folder, never for a subagent's, and gives the
  new one. `ridged hook` passes it on, with the branch checked out there and whether that's
  in line with the run's history, and the app moves the run when the new folder is in another
  of the workspace's own worktrees, on one of the run's own branches, at that worktree's top.
- **Only onto the run's own branches:** its branch, or, for a run in a stack, any branch of
  that stack, here or on GitHub. A run is one line of work, and those are the only branches
  it works on: a worktree on any other branch is another line of work, such as an unrelated
  fix, and the run has no business there, whatever the agent went there for. So a move into
  a worktree on any other branch, or with a detached HEAD, is ignored and the run stays where
  it is. That covers the workspace's checkout too, which is usually on the trunk, not one of
  the stack's branches.
- **Its stack, by `gh stack` or by history:** a branch counts as the stack's when `gh stack`
  lists it, here or on GitHub, or when it's in line with the branch the agent started on:
  one holds the other, as a stack's branches do, and both have commits of their own off the
  trunk. `ridged` checks the history when the agent moves. That finds a stack made with plain
  git, and a stack's branches before `gh stack`'s answer is in, as just after the app
  starts. A fix made from the trunk beside the run isn't in line with it, nor is a branch
  just made from the trunk, with nothing of its own yet, nor the trunk. A branch someone
  built on top of the run's counts, as part of its line of work. A sibling whose line is
  broken, as after the branch below was amended and before a rebase, counts only while
  `gh stack` lists it. Until either knows, only the run's own branch counts, and until its
  branch is known, none.
- **Only into the workspace's own places:** its checkout, and the worktrees in the
  `<repo>.worktrees/` folder beside it, where the app makes them. A worktree of the repository
  anywhere else, such as a scratch one an agent makes in `/tmp` to run tests on an old commit,
  doesn't move the run, nor does a folder outside every worktree. The worktree the run began
  in counts too, wherever it is and whatever's known of its branch, so the run follows its
  agent back there.
- **Back where it began when its worktree goes:** when the worktree the run has moved to is
  removed, by its agent or by closing another run, the run goes back to the worktree it began
  in, with its files, watch and pull request, rather than pointing at a folder that's
  gone. `ridged` says so when a folder the run watches is removed, or isn't there when
  the watch is asked for, as after a restart. A run that began in the worktree removed is left
  as it is; one with unsaved edits stays, as when its agent moves, and a notice says so.
- **Kept with the layout,** so a restart reopens the run on the worktree it had moved to.
- **The agent's terminal starts where the run began:** Claude Code keeps a conversation by the
  folder it began in, and the agent is resumed there.
- **New shells start in the run's worktree,** where it's gone since it began, or where it began
  if that worktree has been removed since; in a container, where the run began, as its
  folders are the container's.
- **A shell left behind says so:** a shell belongs to the worktree it started in, or the one it
  last followed the run to. While it's at its prompt in that worktree and the run is in
  another, a bar across the top of its tab says so ("This shell is still in feat-a; the run
  moved to feat-b."), with Follow, which types `cd` to the run's worktree and Enter into the
  shell, and × to hide it until the run moves again. No bar once the user has taken the
  shell somewhere else, while a program runs in it, where typing would go to the program, or
  in a container. A shell whose worktree was removed under it, as when a worktree is closed,
  is left behind too, and its bar says its folder was removed.
- **Not for a run in a container yet:** its agent's folders are the container's, and the run's
  files are read on the workspace's host.
- **Not with unsaved edits:** a file the run has open with unsaved edits belongs to the
  worktree it was opened in, so the run stays, and a notice says the agent moved.
- **Isn't designed yet:** which worktree closing the run asks about once it has moved, the one
  it was started in or the one it's in, and whether the app's own new worktree is kept; and
  whether a run that began in a worktree outside the workspace's own places, one that existed
  when it started, follows its agent back there, as it does for now.
