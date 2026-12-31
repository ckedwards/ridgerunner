# Workspaces and runs

A workspace is a host and a path: a folder on this machine or an SSH host, opened plain or in
its devcontainer, or a running container. A run is an agent working in it, in a worktree on a
branch of its own, with its terminals, files and browser pages. A repository's main checkout is
the [lookout](#the-lookout)'s, which starts the runs. A folder that can't have worktrees has one
run, in the folder itself. A run follows the
worktree its agent is working in, and walks its branch's stack, as in [Stacks](pull-requests.md#stacks).

## Adding a workspace

A dialog in steps, which ends in a Create button:

1. **Where:** Local, Remote or Container, over the recent places on every machine, to add
   again in one go.
2. **Which host or container:** for Remote, an SSH host, typed or picked from those of the
   recent places and `~/.ssh/config`; for Container, one of those running on this machine, in
   docker or podman. Local has no such step.
3. **The folder:** typed, or found with Browse. Locally, Browse is the system's folder
   picker; an SSH host or a container, which it can't see, gets a small browser of the app's
   own over the dialog, listing folders through the host's `ridged`, from the folder typed or
   else the home folder or a container's root. Create adds the folder.

The app looks at what is there:

- **A folder with a devcontainer** asks whether to open in its devcontainer or as a plain
  folder.
- **A git repository without one** opens as a plain folder. A folder that isn't a repository
  opens as it is, with no worktrees.
- **A running container** opens as it is.

Adding a repository shows its lookout. Any other folder goes on to starting its first run, as a
workspace without one is empty.

## The lookout

The run in a repository's main checkout: named after the fire lookouts on the mountains, which
sit up high, report what they see and send a crew, and never fight the fire themselves. Its
agent reads, answers and starts runs; no code is written there. Each line of work has a worktree
of its own, to try, review and land by itself. Decided on 2026-12-30.

- **Every repository has one,** in its main checkout, made when it's added, or from the first run
  open in its checkout. A folder that isn't a repository, a container opened as it is, and a
  worktree opened as a workspace have none, and work as they did.
- **In the strip** it's first and stays there, with a line after it, and the strip shows even
  with no other run: its agent's state, binoculars, "Lookout" and a padlock. It has no "×" and no
  other name, isn't dragged, and closes only with its workspace.
- **Its views** are Runs, on which it opens, Files and Bench; Changes only once something changed
  or while it's unlocked, and no pull request, as its branch has none. Ctrl+5 shows Runs, and the
  others' keys are the same as in any run.
- **Runs** has a field over a list, and the lookout stays shown as a run starts from it:
  - **The field** takes a run's first prompt; Enter starts it, and Shift+Enter is a new line.
    Under it are "branch name (optional)", the branch it starts from, and the agent. In a
    devcontainer workspace its container gets the default credentials. What went wrong shows
    under the field, which keeps its text. A run on a branch or worktree that exists is started
    from "+ New run", as [anywhere](#starting-a-run).
  - **A branch not named by the user is named by the run's agent** as the run starts, by the kind
    of work, such as `fix/readme-typo`: one question to a small model, with the prompt, no tools
    and no session. When it gives no name in 5 seconds, the branch gets the prompt's first words
    instead, and so does a Waxwing run's until Waxwing can be asked one question. A name that's
    taken gets a number. Start pulses, saying "Naming…" and then "Starting…", once a start has
    taken 0.4 seconds.
  - **The list** has the workspace's runs in the strip's order: each one's state and since when,
    its name, what its agent is doing, and its pull request with its review and checks. A click
    shows the run. What the agent is doing is one line: what it was asked, then each tool as it's
    used or its question, then what it said at the end. It comes from the
    hooks that report its [state](layout.md), and Waxwing's from its transcript. A
    run whose agent hasn't said anything since its terminal started has no line.
- **What its agent is refused,** and only that: editing the checkout's own files, committing
  there, and switching it to another branch. Ignored files, as a build's, are fine, and so is
  everything elsewhere: going into other folders, other worktrees, and cloning a repository
  somewhere temporary to try things in. The user wants the agent held to little: the rule is
  there for slips, not as a wall, and what can't be told beforehand goes through. The refusal
  says to start a run instead. How is in
  [The lookout's guard](architecture.md#the-lookouts-guard).
- **In the app** its files are read only, with a padlock by the file's name. A key that would
  change one opens a line over it: Edit it in a new run, or Unlock…. New file is gone there, and
  Save As doesn't write into it. Its branch menu doesn't offer Create stack, which would switch it.
- **Unlocking** is the way out. The padlock, or its item in the lookout's right-click menu, asks
  first, offering a run instead; then all of it is allowed at once, for the user and the agent,
  until the user locks it again. The padlock is amber meanwhile. Only the user unlocks it: no
  tool does. A timer would end in the middle of something.
- **Its default branch is checked, and the user pulls.** The app fetches, which changes no file:
  when the lookout is shown, its window comes to the front or its chip's panel opens, at most
  once a minute; every 5 minutes while it stays on screen, in the window in front; when a run's
  pull request is seen to merge; and as a run starts.
  - **The chip** says how it stands: "up to date", or "3 to pull". It's amber when something's in
    the way: "2 not pushed", for commits the remote doesn't have, or "can't check", for a fetch
    that failed. With no remote it says nothing.
  - **Its panel** says that in words, with the titles of up to five commits, when it was checked,
    and Pull. That only fast-forwards, never merges or rebases, and leaves a file changed here as
    it is, saying which one is in the way. There's no line on a pull request, as the default
    branch has none.
  - **Pulling automatically** is a setting under [Advanced](layout.md), off to begin with, as the user
    may be in the middle of something there. On, what's new is pulled at each check, and what
    waited while the lookout was unlocked once it's locked again: never while it's unlocked.
- **What changes there anyway,** by a command or outside the app, shows in an amber bar over the
  locked lookout, once it's been there for half a second or so:
  - **"2 files changed here, where nothing is written",** with their names: Move to a new run asks
    for a branch's name, and takes them, uncommitted as they are, to a worktree on it. Show opens
    Changes. Discard… lists every file first, and discards only those, as they were when listed.
  - **"This checkout is on old-idea, not master":** Move it to a run takes the branch, and what's
    changed, to a worktree of its own. Back to master switches, and git carries the changes along
    or refuses. On no branch, Move to a new run makes one, so its commits aren't lost.
  - Midway through a merge or a rebase, with conflicts, or with a repository inside the checkout
    among the changes, nothing is moved, and it says why.
- **A repository added on another branch** than its default one is asked about once: move that
  branch to a run, the first choice, or leave it as it is, with the lookout unlocked.
- **It stays on its checkout** wherever its agent goes: it doesn't
  [follow its agent](pull-requests.md#the-run-follows-its-agent), as other runs do.
- **It's on the workspace's host,** never in a container, in a devcontainer workspace too: each
  run's worktree has a container, and the lookout is outside them all.
- **The user's own shells there** aren't guarded.
- **One way of working, for now.** What a workspace's checkout is for is decided in one place in
  the code, `Flow` in `crates/app/src/workspace.rs`, so another way of working can be added later
  without looking for this one everywhere.

## Starting a run

A run starts in the workspace whose tab is open, from the "+" at the end of the run strip,
"+ New run" while the lookout is shown, or, with one run and so no strip, "+ run" at the end of the run's tabs; Ctrl+Shift+N from anywhere.
It opens a dialog of two pages. The agent can start one too, as in
[The agent starts a run](architecture.md#the-agent-starts-a-run).

1. **Setup:** one of these, each with the list it picks from:
   - **New branch:** a new worktree on a new branch, named in a field, from a branch, local or
     a remote's. From the default branch it starts from the remote's copy, fetched just then, so
     an old checkout is never an old start. The same goes for a run an agent starts, and one from
     the lookout's Runs.
   - **A branch that exists:** a new worktree on a local branch in no worktree, or on a
     remote's branch, which gets a local branch of its name tracking it. The remotes are
     fetched when this is first picked, so a branch just pushed is there. A branch of a
     stack on GitHub brings the whole stack, as in [Stacks](pull-requests.md#stacks).
   - **A worktree that exists:** one of the repository's worktrees that no run has open.
   - **The checkout as it is,** only in a folder that isn't a repository: a repository's is the
     lookout's.

   And the agent, Claude Code or GitHub Copilot, starting from the default in settings.
2. **Credentials,** only when the run gets a new container, that is a worktree in a
   devcontainer workspace: whether Claude Code there uses the sign-in its containers share or
   signs in itself, and whether to forward the host's SSH agent and share its `gh` sign-in. The answers
   start from the defaults in settings: sign-in shared, the SSH agent on, `gh` off.

A new run opens on Changes, with its agent and no shell; the "+" at the end of its Bench's tabs
opens a menu of a shell (Ctrl+Shift+T), a page ([Pages](pages.md)) or a scratchpad (Ctrl+Shift+E).

- **A scratchpad** is a tab of text in no file, titled "Untitled", then "Untitled 2", with the
  lowest number free, in italic until it's saved. It's plain text, with no highlighting, until
  then. Ctrl+S, Ctrl+Shift+S or "Save as…" in its menu opens [Save As](editing.md), and once saved
  it's that file's tab, its undo and the name it was given kept. Its text is kept across a
  quit, as a file's unsaved edits are, and closing one with text asks first, as closing a file
  with unsaved edits does.

- **A new worktree in a devcontainer workspace** gets a container of its own, as in
  [Containers](architecture.md#containers).
- **A plain container's workspace has one run,** as it is, and no lookout. A worktree made inside it would
  share the container with the run it came from, and the design keeps one container per
  worktree.

## Closing a run or a workspace

A run closes from the "×" on its place in the run strip, or, with one run and so no strip,
"close run" beside "+ run"; a workspace from the "×" on its tab, which closes every run in it.

- **What ends:** the run's agent and terminals, with everything they started, and its
  container, unless another run shares it, as the runs in a devcontainer workspace's checkout
  do. Its worktree is removed only once all of that has exited.
- **What can go, ticked when it's safe:** the dialog lists, top to bottom, the run's worktree
  with how many uncommitted changes it has, then each of its branches from the top of its
  stack down: every branch of the run's stack, not only the one checked out, as a run walks
  its stack. Removing the worktree starts ticked when it has no uncommitted changes, and a
  branch when it's merged into the default branch: into its local copy or the remote's, or
  by its pull request, merged on GitHub with the branch at the same commit, as a squash merge
  leaves it. A branch nothing was ever committed to, still at the commit of the default
  branch it was made at, starts ticked too, as deleting it loses nothing, and is shown as
  having no commits of its own, not as merged. What isn't safe starts unticked, with why beside it: the worktree's change
  count, or how many of a branch's commits are in no copy of the trunk, or that it couldn't
  be checked. Ticking it by hand deletes it anyway. Nothing is ticked while it's still being
  counted or checked.
- **What stays:** a branch checked out in another worktree is listed without a box, with
  which; the branch checked out in the run's worktree goes only with the worktree. The run
  in the workspace's checkout isn't a worktree, so nothing is removed: its stack's other
  branches are offered, ticked when merged, and the branch it's on isn't listed. A branch
  already gone, deleted outside the app, isn't listed, and one gone by the time the close
  deletes it counts as deleted.
- **Two buttons:** "Close and delete", which Enter presses, closes the run and deletes
  what's ticked, the container before the worktree, as it holds the folder, and the branches
  after; "Close only" closes it and keeps the worktree and every branch.
  Esc cancels. ↑ and ↓ move through the list and Space ticks.
- **A whole workspace** lists each run's worktree and branches the same way, a branch once,
  under the run that has it checked out.
- **The notice:** a close that does what the user chose says nothing. Its notices on the
  status bar speak only of what wasn't done: a branch kept, with why, and a container or
  worktree that couldn't be removed, with git's or the engine's error. Each says it's from the
  run closed, or from its container.
- **Don't ask again:** a box in the same dialog, and the setting "Closing a run" in
  Settings. With it, a close where everything listed is safe (every
  worktree clean, every branch merged, and no unsaved edits) closes and deletes it all
  without asking; otherwise the dialog shows, as it does when the checks take more than a
  few seconds. Nothing is drawn while they run.
- **Closing the last workspace** opens the add-workspace dialog, as at a first launch.

## Closing a run once it's merged

A run can be set to close itself once its work is merged: when its pull request merges, or
for a stack, every one of its pull requests. It then closes as a close without asking does,
removing its worktree and deleting its branches. The flow in mind: turn on GitHub's
auto-merge, from the run's chip panel, set the run to close, and walk away.

- **Auto-merge from the app:** a switch "Auto-merge" in the run's chip panel, the branch
  menu, above Close when merged, for the pull request of the branch checked out, and not
  there while it has no open one. It shows GitHub's own state, read with the pull request
  (`autoMergeRequest`), so auto-merge turned on from GitHub's page shows too; while it's on,
  the chip says "auto-merge" in the ◷'s purple. It merges by a method the repository and the
  rulesets on the base branch allow, squash, then rebase, then a merge commit only when it's
  the one allowed, named in its tooltip; no setting. It's disabled, with why in its tooltip,
  for a draft, a repository that doesn't allow auto-merge, a GitHub account that can't merge
  there, or no method allowed. What `gh` couldn't do is said under it in a few words. What's
  allowed is asked, read only, as the chip panel opens.
- **Never a merge by surprise:** `gh pr merge --auto` merges at once, rather than turning
  auto-merge on, a pull request that can already merge (GitHub's merge state clean, unstable
  or has hooks). So the switch asks for the merge state first, then has GitHub turn
  auto-merge on itself (`enablePullRequestAutoMerge`), which refuses such a pull request,
  rather than merging it, should its checks finish in between. Either way it then asks
  "Checks have passed: merge now?", with Merge now, which merges the commit that was seen
  (`gh pr merge --match-head-commit`), and Not now. Through a merge queue it offers to add it
  to the queue instead. Off is `gh pr merge --disable-auto`. All through `gh` on the run's
  host.
- **A stack's auto-merge** is each pull request's own: the switch is for the branch checked
  out, so the run moves along the stack to turn on the others'.

- **Where it's set:** "Close when merged" in the run's right-click menu in the run strip, an
  empty box beside it while unset and a ticked one, in purple, while set, and a switch of the
  same name in the run's chip panel, the branch menu, under its branches. Either sets or unsets it.
- **How a set run looks:** a purple ◷ after its name in the run strip and in the overview,
  and, with one run and so no strip, at the start of its chip. Hovered, it says "Closes when
  merged" and that its worktree and branches are deleted then. There's no count of how much of
  a stack has merged: the branch menu shows each pull request's state.
- **All or nothing:** it closes only once every pull request is merged, not as a stack
  shrinks, and only if all of it is safe to delete, by the same checks as "Don't ask again":
  the worktree clean, every branch merged, and no unsaved edits. If anything isn't, it's no
  longer set to close and nothing is deleted.
- **When it didn't close:** its ◷ turns amber until the run is next shown. Hovered, it says
  "Didn't close when merged" and why in a few words, as "2 uncommitted changes" or "1 commit
  on feat/receipt isn't merged"; with one run, the branch menu says the same under its
  switch. No notice.
- **On screen as it merges:** a bar over the run's view, as slim as the status bar, counts
  down 10 s, "Merged. Closing in 10 s.", with Keep open, which unsets it, and Close now.
  Leaving the run before the end closes it then. A run not on screen closes at once.
- **Once it's closed:** a notice on the status bar from the run, "Closed when merged:
  worktree and 3 branches deleted.", which goes by itself, as news does (see
  [The status bar](layout.md#the-status-bar)). What a close couldn't do is told as for any close.
- **Noticing the merge:** the app asks `gh` for the pull requests of each set run's branches
  once a minute, on screen or not, an exception to the first resource rule. A run whose host
  is out of reach, or with the app closed, is looked at again once it's back. Whether it's
  set, and why one didn't close, are kept with the run in the state file.

## The agent

- **One agent per run.** More agents means more runs, each in its own worktree.
- **A sidebar, not a tab:** the agent's terminal, or [Waxwing](#waxwing)'s own view, is on the
  right of every tab, beside the sidebar's [Commands](#commands), and collapses,
  resizes from its edge, and widens to fill the run.
- **The app starts the agent** itself, rather than it being typed into a shell, so it knows how
  to resume it. Claude Code came first; GitHub Copilot's CLI is the second, as in
  [Copilot](#copilot); Waxwing, Ridgerunner's own, is the third, as in [Waxwing](#waxwing).
- **The default agent** is asked at the first launch, over everything else (1, 2 or 3 answers), and kept in the
  state file; settings change it. The new-run dialog picks the agent for one run; a run the
  agent starts gets the same agent as the one that asked.
- **Switching a run's agent** is from its name on the agent's bar, after a question, which
  offers the next agent and the others beside it: the conversation it had ends and the other
  agent starts fresh in the same folder, as there's no handing a conversation over.
- **Each agent shows its mark** beside its name: in the first launch's question, the new-run
  dialog and the agent's bar. Claude's is in its orange, Copilot's in the theme's text,
  Waxwing's, a bird (Lucide's `bird`), in the theme's accent.
- **An agent that isn't installed is grayed out** and can't be picked: `ridged` asks the
  user's login shell, which starts the agents, with `command -v`, at each connection. The
  first launch's question asks this machine; the new-run dialog asks the workspace's host,
  but not a devcontainer's, whose container isn't up yet; a switch asks where the run's
  agent works. Until a host answers, or when it has neither agent, both can be picked.
  Waxwing is there wherever the app carries a `waxwing` for the host's system, as it does
  `ridged`.

### Waxwing

Ridgerunner's own agent, on goose's loop library behind an engine of its own, as in
[Architecture](architecture.md)'s "Runs Waxwing's sessions" and the decisions in
`docs/decisions/2026-12-29-waxwing-*.md`.

- **Drawn by the app,** not in a terminal: the transcript, and a prompt box under it.
- **The transcript:** the user's prompts on a shade of their own, with no outline; the agent's
  text as markdown, its links followed as a file's are; its thinking folded under "Thought"; and
  its tool calls, after VS Code's chat (chosen from a mockup, 2026-12-30):
  - **Grouped:** the calls between two pieces of the agent's text fold into one line that says
    what they did, "Read 3 files, searched 1 time", with "N failed" if any did. It opens to a
    line a call, and stays open while one of them runs. A call on its own is just its line.
    Waxwing answers a reply's calls together, once they've all run, so which of a group's is
    running isn't known: the group's line says "running…", and a call's line says it only on
    its own.
  - **A call's line:** an icon for what it did, then Read, Searched for, Edited, Ran or Planned;
    its files as quiet chips with their type's icon, which show the file in Files, or what it
    ran or looked for; and on the right what came of it: "running…", a read's lines or its files
    and folders, a search's matches, an edit's lines added and taken out, a command's exit status
    when it failed.
  - **Chips:** a chip's name is the file's, with as many folders before it as tell it from the
    call's others of that name (`api/src`, `server/src`). A folder's chip has a folder and a `/`,
    and shows the folder in Files' tree, opened. A line shows three chips and counts the rest,
    "+9 more".
  - **Opened,** a call shows all it gave back, readably, in a box that grows to 280 px and
    then scrolls, with its scrollbar: a read's files and folders, each under a header with its
    icon, which shows it in Files, and its length; one file is open at once, and of several each
    starts as its header and opens with a click on it, its lines numbered in a gutter, a long one
    wrapping beside it. A search's matches, an edit's diff in the change colors, a command's
    output, scrolled to its end, with "terminal ↗", which shows its terminal in Commands.
  - **As sent:** with Advanced's "Tool calls as sent" on, an opened call shows instead the input
    the model sent, as JSON, and the answer it got back, whole and as they are, each in a box
    that scrolls.
  - **The fold mark,** after a line that opens, shows on hover and stays while it's open, at
    every level: a group, a call in it, the thinking.

  What compaction hid isn't shown. A reply shows as it's written, and the saved entry takes its
  place. Scrolled up from the end, a round ↓ at the bottom right goes back to it, with a dot
  once something has come in below; at the end, the transcript follows what comes. The text
  keeps clear of the scrollbar.
- **The prompt box:** Enter sends, Shift+Enter starts a new line. While a turn runs it doesn't
  send: Send becomes Cancel, and the shortcut "Cancel the turn" (Esc, in Waxwing) cancels too.
  A message of the app's, such as Fix CI's or Ask Waxwing's, waits under the transcript, "Sent
  once the turn ends", and goes then.
- **Under the box:** what it's doing ("Working…", or the loop's note, as when compacting), and
  the model, the context's size and what the session has cost, as Waxwing's log keeps it. What went
  wrong shows above the box in the error color, plainly, until the next prompt: the provider's
  error, a turn that took as many steps as one may, or the key.
- **The key** is read on the user's machine when a session starts, from where Waxwing's config
  (`~/.config/waxwing/config.toml`, or `$WAXWING_CONFIG`) says: an environment variable, by
  default `ANTHROPIC_API_KEY`, a command, or the keychain. Settings' Waxwing tab sets it up, a
  key typed there kept in the keychain (see [Layout](layout.md#settings)). It's kept in the
  app's memory only, to start the session again on a new link, and sent in the message that
  starts it. With none, the view says what's missing and that Settings sets it up. The
  new-run dialog's and the first launch's note says where the key comes from. The model,
  effort and compaction come from the same config. After Settings changes it, a session reads
  it again, and one running starts again with it before its next prompt, keeping its
  conversation.
- **Edits** show in Changes as any change to the worktree does. **Commands** run each in a
  plain terminal of the run, in the Commands tab's history as "Waxwing", and the agent is
  answered with its output once it ends.
- **Approval is by policy:** every call is allowed for now; a call waiting on the user would
  show Allow and Deny on its line.
- **Restoring:** a session is kept in `ridged` as a terminal is, and in Waxwing's log by the
  agent's conversation, so a restart of the app attaches to it, and one `ridged` lost starts again
  from its log when its run is shown. A turn cut short when `waxwing` stopped offers Resume. A
  prompt not taken yet when the session opens again, as after the link dropped, goes again with
  its ID, which Waxwing takes once.
- **A separate agent,** as Fix CI's option and Sync stack's conflicts start, is Claude Code for a
  Waxwing run, as Waxwing has no command line for one yet.
- **Left out for now:** the app's tools (browser pages, showing a file, starting and closing
  runs), review in the diff view, a terminal per command beyond the plain one, context chips,
  the model and effort pickers and `/compact`, steering, edits shown as they're written, plan
  mode and undo. They come in later runs, as the decisions say.

### Copilot

- **Started as** `copilot --additional-mcp-config <the app's tools>`, with `--interactive=<prompt>`
  for a first prompt, and resumed with `--resume=<id>` when its config folder
  (`$COPILOT_HOME`, else `~/.copilot`) has `session-state/<id>/`.
- **No session id of the app's choosing:** Copilot picks it, its `sessionStart` hook reports
  it, and the app keeps that to resume by.
- **Hooks only from files:** the command writes the app's to `hooks/ridgerunner.json` in its
  config folder before it starts. As Claude Code's, they do nothing outside a session. The
  file is global, so every Copilot on the machine runs them, but only the run's own Copilot
  is heard, as in [Layout](layout.md)'s "Only the run's own agent counts".
  `userPromptSubmitted`, the tools and `agentStop` give working and done; a `notification`
  that's a permission prompt or a question gives needs you.
- **A stopped turn has no hook:** Copilot runs none when the user stops it, with Esc at a
  permission prompt or Ctrl+C while it works, `agentStop` included, nor when a permission is
  allowed, or denied with what to do instead. Its record says each, and is read as in
  [Layout](layout.md)'s "What the hooks leave out": `session-state/<id>/events.jsonl` in its
  config folder, which `ridged hook` finds, as the hooks' input doesn't name it. A question
  answered, declined or cancelled ends its tool (`postToolUse`), so that one has a hook.
- **Left out for now:** the run following Copilot into another worktree, as it has no hook
  for a change of folder; and a shared sign-in for containers, where Copilot signs in itself.
- **The agent can work in browser pages of its own,** and in one the user hands it, as in
  [The agent and the browser](architecture.md#the-agent-and-the-browser).
- **The agent can see its run:** its tabs, terminals and pages, and what the user is looking at,
  as in [The agent sees its run](architecture.md#the-agent-sees-its-run).
- **The agent can show the user a file or a web page** in a tab of its run, as in
  [The agent shows the user something](architecture.md#the-agent-shows-the-user-something).
- **The agent can start a run** in its workspace, on a new branch, a branch that exists or a
  worktree that exists, with a first prompt for its agent, as in
  [The agent starts a run](architecture.md#the-agent-starts-a-run).
- **The agent can close a run** of its workspace, its own among them, with its worktree and
  branch, as in [The agent closes a run](architecture.md#the-agent-closes-a-run).
- **How far the agent reaches** into the workspace's runs is a setting, "Runs by the agent":
  Off, Start, or Start and close, the default.

## Commands

The agent's sidebar has two tabs, always there, in this order, never moved or closed: the
agent, named for it ("Claude", "Copilot"), and Commands, which starts the project's commands,
such as a dev server or the tests, with their output below.

A command's execution is never called a run, the app's word for a worktree and its agent: a
command is started, is running, or has ended.

- **The tabs** sit in the sidebar's bar, drawn as the run's tabs: the agent's, with its state,
  mark, name and ⇄ to switch it, and Commands, with its dot: blue while a command runs, red for
  one that failed since it was looked at. The agent's state and time follow the tabs. Showing a
  tab changes only its colors, so nothing in the bar moves. Collapsed, the strip shows both as icons with their dots, and a click
  opens the sidebar on that tab. Ctrl+Shift+K shows Commands; Ctrl+Shift+A stays the agent's.
- **The list,** at the top, in groups of rows: Built in; From the repository
  (`.ridgerunner.yaml`); Yours (`~/.config/ridgerunner/repos/`); then a group for each file the
  commands were found in. No chips. A row shows its name and command line; one that stays up
  is marked so; one whose last attempt failed says so at its end (✗ exit 101 · 2 min ago). A
  click on a row starts it; Sync stack's opens its options first.
- **The output,** below, under an edge that drags: the command last started, live while it runs
  (a terminal, which takes keys), and once it ends, its text. Its header names it, with its
  exit, time and length, ■ Stop and ↻ Restart while it runs, ↻ Again once it's ended, and a ▾
  listing the earlier ones, newest first by when they were started, those running on top.
- **Kept, 20 a run:** the last 20 ended commands of a run are kept across restarts. Each one's
  output is a file on the workspace's host, written by `ridged` in its state folder, a folder
  for each run, with its command, start, end and exit: so it outlives the app, and the agent
  can read it where it works. A command running when `ridged` restarts shows as ended.
- **Ask Claude,** on a command that ended with an error code: sends the run's agent the
  command, its code and where its output is (`` `cargo test` exited with code 101. Its output:
  <file> ``), at once, and shows its tab. The agent takes it after its current step if it's
  working. Pressing it is the consent: nothing is typed for the user to send.
- **Running on the host:** a command is a `ridged` session, as a terminal is, run by the user's
  login shell in the run's worktree, so it works alike on this computer, an SSH host and in a
  container.
- **A command that stays up,** as a dev server (`long_running`), isn't ended when another starts.
- **Ports:** a command's `port` is checked free before it starts and passed to it as `$PORT`.
  With `next_free_port`, a taken port moves on to the next free one. Either way the app knows
  the port without reading the output, and the output's header opens it in a page tab. Without
  `next_free_port`, a taken port isn't started, with Stop that one and start this when the port
  is another of the app's commands, and Start anyway.
- **An empty list,** with nothing found and nothing configured, says where commands come from,
  with the built-ins still there.

### Where commands come from

- **Found in the project,** with no config at all, read on the host by `ridged` at the
  worktree's top and one folder down: `package.json` scripts, run with the package manager its
  lockfile names (npm, pnpm, yarn or bun); `Cargo.toml` (build, test, clippy); `Makefile` and
  `justfile` targets; `mise` tasks.
- **`.ridgerunner.yaml`,** at the repository's top, for everyone who clones it:

  ```yaml
  commands:
    dev:
      name: Start dev server
      run: just dev $PORT
      long_running: true
      port: 5173
      next_free_port: true
    seed:
      name: Seed database
      run: cargo run -p seed -- --fresh
      folder: backend            # from the repository's top
      env:
        DATABASE_URL: postgres://localhost/shop_dev
  hide:                          # found commands to leave out
    - npm:lint
  ```

  A command has `name` and `run`, and may have `folder`, `env`, `long_running`, `port` and
  `next_free_port`. Its key names it for `hide:`, which also takes found commands
  (`npm:lint`, `just:release`, and `web/npm:lint` for one a folder down) and built-ins
  (`builtin:sync`).
- **Yours,** for a repository that can't carry the file: a file per repository in
  `~/.config/ridgerunner/repos/`, any name, read on this computer, with a `match:` at its top:
  a remote's URL (any protocol), or the path of the repository's main checkout on the
  workspace's host, where `*` matches. Either takes in every worktree of the repository,
  wherever it is: `ridged` finds the main checkout from git's common directory.
- **The repository's wins:** when both define a command of the same key, the repository's is
  used and yours is set aside. Yours adds commands; it doesn't change the repository's.

### The built-ins

Each says on its row whether it has anything to do, dimmed when not, worked out from what the
app knows or can find without touching the worktree. Sync stack shows only its name. Each
starts from its row.

- **Sync stack** (Sync branch for a branch in no stack), tagged AI: `gh stack sync`, which
  fetches, rebases each branch onto its updated parent and updates the pull requests, then
  `gh stack push`, as `gh stack sync`'s own push doesn't force: after a rebase that moved a
  branch it fails, and still exits 0;
  for a branch, a fetch, a rebase onto its base and a push. Its options, opened from its row or
  the chip's rebase note: whether it's needed, and whether it will conflict, from a trial merge
  (`git merge-tree --write-tree`), a hint as a rebase applies one commit at a time; the whole
  stack or this branch; the model for a conflict; Push after, on; and Check a clean rebase
  too, off.
  - **On a conflict,** which `gh stack sync` backs out of, the app runs `gh stack rebase`, which
    stops on it, and a separate agent resolves it in this worktree: `claude -p`, or
    `copilot -p`, with `--model`. Not the run's conversation, and not a new run. It may edit,
    `git add` and continue the rebase. Its progress shows as its steps, from its stream of
    events, not its terminal. The model defaults to the run's agent's: Claude Code writes each
    reply's model into its transcript (`message.model`), Copilot into its session's
    `events.jsonl`; before a first reply, the agent's settings.
  - **Then it checks the result,** as each side can be fine alone and break together, as when
    one adds a field to a struct the other's new code builds. Once the rebase is done (for a
    stack, on each branch it resolved a conflict on, from the bottom), it runs the project's
    checks and fixes what the rebase broke, each fix a commit of its own after the rebased
    commits, following the repository's commit rules; on a stack's lower branch, `gh stack
    rebase --no-trunk` then carries it up. Failures already there on either side it reports
    and leaves. It still never pushes. The checks are the project's build, lint and test
    commands, from those the Commands tab lists: by their names (`build`, `check`, `lint`,
    `clippy`, `test` and the like), one of each for each folder, the repository's and yours
    before those found, and none that stays up or takes a port. The prompt names them, and
    they are all it may run beside git and `gh stack`: `Bash(cargo clippy:*)` for Claude, and
    for Copilot, whose rules stop at a subcommand, `shell(cargo clippy)`. Claude Code reads the
    repository's `CLAUDE.md` and `AGENTS.md` itself; Copilot's prompt points it at them. With
    no such commands, it says it couldn't check, and Done shows that. While a check runs, its
    step says so, as one can take minutes.
  - **A clean rebase** isn't checked unless Check a clean rebase too is ticked, so a sync
    stays quick: one with no conflict can break the build the same way. Ticked, with checks to
    run, the whole stack with Push after starts with `gh stack rebase` rather than `gh stack
    sync`, which would push at once. Once the rebase is through, the script itself runs the
    checks, no agent and no model, on the top branch it moved, which holds the others, each a
    step of its own with its output live below, up to the first that fails. All passing, it
    pushes. One failing, the separate agent is started to fix what the rebase broke, told
    which failed first, and the push waits on its report as after a conflict.
  - **Done,** it says what was resolved, a line for each file from the agent, which its
    prompt asks for; what it changed beyond the conflicts; each check, passed or failing
    before the rebase too, or why none ran; then the branches, the push and the command to
    undo. No review button.
  - **When that agent fails too,** it says why and what's left, mid-rebase or aborted, with
    Hand to Claude, Abort and a shell. Hand to Claude sends the run's agent the conflict, the
    files, what was tried, why it stopped and the worktree's state, and shows its tab; with the
    agent working, it waits for its turn to end.
  - **When the checks still fail,** with the rebase done, as what the rebase broke the agent
    couldn't fix with confidence, or it didn't say how they went, nothing is pushed. It says
    what fails, from the agent's report, with Hand to Claude, the command to undo and a shell;
    Hand to Claude asks the run's agent to get the checks passing and push.
- **Fix CI,** tagged AI, while the pull request's checks fail: the failing jobs' logs
  (`gh run view --log-failed`), cut to their last lines, with the checks' names. Its options ask
  who takes it: the run's agent, the default, or a separate agent in this worktree. The agent is
  given the project's checks, picked as Sync stack's are: it runs the failing check's command
  first, to see it fail, then gets them all passing before it commits and pushes, or says
  plainly that it couldn't, and why, and doesn't push. A separate agent may run them and
  nothing else beside git and the `gh` commands it reads with, as `claude -p` refuses what
  isn't allowed rather than asking.
- **Address review comments,** tagged AI, while the pull request has unresolved threads. Its
  options give their count, a link to read them on GitHub's page, and who takes them, as Fix
  CI's do. The comments aren't shown in the app, as threads run long and need their code around
  them; the agent reads them with `gh`. Replying and resolving stay on GitHub's page. The agent
  runs the project's checks before it commits and pushes, as Fix CI's does.

## Restoring after a restart

Closing the app loses nothing, because the daemon keeps terminals and agents running. After the
machine or the daemon restarts, the app reopens everything as it was:

- **Layout:** the workspaces, their runs and tabs (shells, and files by their path, with the
  names given them), the files open in Files and the one shown, the view and which tab
  is shown, when each run was last looked at, the agent's pane (collapsed, sidebar or wide), the panes' sizes, and each
  browser tab's page, with its last title, where it was scrolled, its zoom and size and whether
  the agent may use it, the agent's pages among them. They are kept in a state file (`$XDG_STATE_HOME/ridgerunner/state.json`, or under
  `~/Library/Application Support/Ridgerunner` on macOS), with the places added before. A run
  keeps the id that names its sessions, so a launch attaches to the sessions `ridged` kept. A
  shell moved to another run is kept with the id of the run it began in, which still names its
  session, and that run's new shells never take its number.
- **Saving:** the state file is written half a second after any change, and when the window
  closes or the app quits, so a logout or a crash loses at most the last moment. A shell
  opened or closed is written at once, as `ridged` has already started or ended it. A state
  file that doesn't read is moved aside, as `state.json.bad-<seconds since the epoch>`, before
  the app writes a new one. A saved workspace that doesn't read, or whose target doesn't, is
  left closed and kept in the file as it was, and the app says so.
- **Waxwing's sessions** are named as the agent's terminal is, and their log in Waxwing by the
  agent's conversation, as Claude Code's are: a launch only attaches to one `ridged` kept, and
  one it lost starts from its log when its run is shown, as in [Waxwing](#waxwing).
- **Agent conversations:** the app starts Claude Code with a session ID of its own choosing
  (`--session-id <uuid>`) and keeps it, and a restore runs `claude --resume <uuid>`. Both flags
  are in Claude Code 2.1.337. `sh` picks between them by whether the conversation's transcript
  exists, as `--resume` fails before the first prompt and `--session-id` after it. Each hook
  reports the conversation in use, so after `/clear` the app keeps the new one. `--resume`
  doesn't follow a conversation moved to the background into the one it went on in, so `sh`
  does, by the `continued-in` records, to the last; and if that one is still running in the
  background, which Claude Code won't open with the app's flags, `sh` stops it first
  (`claude stop`, found by `claude agents --json`), so it goes on in the pane. Only then does
  `sh` turn agent view off, for the agent itself: with it off, Claude Code refuses both of
  those.
- **Shells** start fresh in the run's folder, not the one they had moved to. The old scrollback can show above them, if
  libghostty's snapshots can save and restore it.
- **Commands that were running,** such as a dev server or a test run, can't be resumed: they show
  as ended, with a way to run them again.
- **When:** a run resumes when it is first shown, by the first of the
  [resource rules](resource-rules.md). A launch only attaches to the sessions `ridged` kept;
  those it lost start when their run is shown. A file tab reads its file when first shown.

### After an update

An update that changes `ridged` starts a server of the new build, and the app's sessions are
still in the old one, which the new app can't attach to. They aren't started a second time:
the user restarts them at a stopping place.

- **A run still in the old server** shows each of its sessions there as it is: the agent's pane
  and each shell tab show the old screen, kept up to date, with no bar or mark of their own.
  The agent's pane header shows its state, as for any run, and the run's state follows the old
  agent's, with its sound when it's done or needs you.
- **They take input until restarted,** when the old server's build can: keys, pastes, mouse
  reports, focus and resizes go through to the old session as to one of the new server's, so
  the user can bring it to a stopping place first. The new server passes them on to the old
  one (`Write` and `Resize` on `ridged-<build>.ctl`), and while the user types, looks at the
  old session often, so what they type echoes at once; left alone, it looks once a second.
  A server of a build from before this takes no input, as it doesn't know those asks: its
  sessions stay read only, so the first update onto this build still leaves them so.
- **A bar across the window** is the one place that says so: it counts the runs still in
  another version, with Restart all, and says they're read only when any of them is.
- **Restart all** ends each old session and starts it in the new server, as after a restart:
  the agent resumes its conversation, and a shell starts afresh.
- **Closing a run** ends its sessions in the old server too.
- **The old server** exits once it has no sessions left, by the idle rule.
