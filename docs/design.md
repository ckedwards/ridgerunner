# Ridgerunner: initial design

Status: spikes 1 to 6 done (their code isn't kept; the browser on Linux only), the window mocked
up (in mockups kept outside the repository), the app being built in `crates/` · Started 2026-12-18

A ridgerunner walks a stretch of the Appalachian Trail, keeps watch over it, and helps hikers along.
This app does the same for coding agents working in their own worktrees.

## What it is

A lightweight desktop app for running and supervising coding agents across many workspaces,
each with one or more runs: an agent in its own checkout or worktree.
It is inspired by Herdr, but shaped around one person's workflow: terminals for agents, a fast
read-first code and diff viewer, good markdown rendering, and a browser for pull requests, all in
one window.

## Goals

- **Works anywhere the code lives:** local folders, SSH hosts, and containers behave the same.
- **Agent terminals:** real terminals good enough to live in all day.
- **Code viewer and editor:** folder explorer, syntax highlighting, a clear view of what
  changed, and modest editing by 1.0.
- **Markdown that looks right:** GitHub-flavored markdown, tables, task lists, mermaid, live reload.
- **PDFs as documents:** a PDF opens in its file tab, from any host, in the browser's own viewer.
- **The pull request in the app:** each run's pushed code, reviewed on GitHub's own page
  in a view of the run's.
- **Workspaces and runs:** a workspace opens a folder, on this machine or an SSH host, a
  devcontainer or a container; a run is an agent in it, in its checkout or a new worktree.
- **Picks up where it left off:** a restart reopens the workspaces, their runs and tabs and the agents'
  conversations as they were.
- **Light on resources:** an idle app with ten runs should cost close to nothing.
- **Light and dark:** themes in pairs, a dark one and a light one, following the system's setting.

## Principles

These come from what Herdr gets wrong for this workflow: its interface is limited by being a
terminal UI, and the app has grown more features than one person needs.

- **Use what a desktop window can do:** real markdown, images, a browser, proper fonts, and a
  diff you can work with a mouse. If a terminal UI could do it just as well, it is not the reason
  this app exists.
- **Small on purpose:** the feature list in this document is the product. A new feature needs a
  case made from daily use, and "another tool has it" is not one.
- **One way to do each thing:** no overlapping panels or modes for the same job.

Out of scope: scheduled automations, cloud machine management, remote control from a phone,
checkpoints, and notes.

## Non-goals (for now)

- An IDE. Editing is in for 1.0 but stays modest: no debugger, refactoring tools or project-wide
  rename.
- Vim keys or any other modal editing.
- Windows. Linux and macOS are the targets; Windows is "maybe later".
- A general-purpose browser. A browser tab holds one page: there are no tabs inside it, and no
  bookmarks, history or extensions.
- Reviewing in general. Other people's pull requests are a job for a normal browser.
- Hover docs and jump-to-definition in v1. Planned, but after the basics.

## Layout

```
┌────────────────────────────────────────────────────────────────────────┐
│ Overview ② │ ridgerunner ① │   api ①   │    web    │ dotfiles │   +    │
├────────────────────────────────────────────────────────────────────────┤
│ ● feat/changes-tree   ● fix/term-resize   ● docs/mockups   ○ master  + │
├───┬──────────────────────────────────────────────────┬─────────────────┤
│ ▤ │ [ shell ] [ dev ] [ Checkout ] [ + ]   feat/x ▾  │ agent       ⇤ ⇥ │
│ ⎘ ├──────────────────────────────────────────────────┤                 │
│ ± │                                                  │ the run's agent │
│ ⑂ │  the view chosen in the bar: the Bench's tab     │ terminal,       │
│   │  shown (terminal · browser · a file in its own   │ collapsible     │
│   │  tab), or Files, Changes or the pull request     │                 │
├───┴──────────────────────────────────────────────────┴─────────────────┤
│ run feat/x  Kept the branch feat/x: 2 commits… 1 of 2 ×       This Mac │
└────────────────────────────────────────────────────────────────────────┘
```

- **Workspace tabs** in the title bar, one per workspace, as macOS draws a window's native
  tabs: equal widths across it, down to 140 pixels each. A number counts the runs that need
  you; a green dot means one finished since you last looked; a blue dot means one is working.
  The overview's tab shows them for every workspace. Nothing else, to keep it quiet. A
  workspace's × sits at its tab's right edge, away from its name, so it isn't clicked by
  mistake. They scroll and move as the run's tabs do; the overview's tab stays first and in
  place, as does the "+".
- **The overview** is the first tab: every run in every workspace, by its workspace and name,
  sorted into needs you, done, working and idle. Each group is ordered by when its runs entered that state, then by
  workspace and run strip, so a run stays put while it's in the state and moves only when its
  state changes. Its time counts from then too, not from the agent's last report. Under the
  runs, which have a "Runs" heading, a card of its own: Connections, a row for every machine a
  workspace or run is on, with what's there and how its link is ("answering", "48 ms", or "isn't
  answering · 4 s" in amber), and the same hover as the status bar's. Its content is centered
  across the pane.
- **The status bar** along the window's foot: notices on its left, the link to the
  workspace's host at its right end. See [The status bar](#the-status-bar).
- **The run strip** under the workspace tabs: each run's state and name. A workspace with one
  run has no strip. A run is named once, with the branch it started on, the checkout's as it
  was for a run in the checkout, and keeps that name as its branch changes, as it walks its
  stack or its agent checks out another; the chip at the end of each view's top row shows the
  branch it's on. A run renames from a double click on its place in the strip, as a tab does: Enter keeps
  the name, Esc drops it, and an empty name goes back to the one it started with. Its runs scroll and move as the run's tabs do; the "+" stays put after them. A right click on a run opens its menu: Close, as its × does, Bring to front and Move to back, the end it's already at left out; it doesn't change the run shown. When a move from the menu takes the run out of sight, the strip scrolls smoothly with its slide, a little longer for a long way, so the run stays in view as it travels and ends in view at its end of the strip; with its new place in sight, the strip stays where it is. Ctrl+Shift+PageDown goes to the workspace's next run and Ctrl+Shift+PageUp to
  the one before, wrapping around, as Ctrl+PageDown and Ctrl+PageUp go through the workspaces;
  they do nothing with one run, or in the overview.
- **The run's bar:** a column of icons down the run's left edge, 40 pixels wide, under the run
  strip. Each switches the run to one of its four views, in this order:
  - **Bench:** the run's tabs, its terminals, pages and files in tabs of their own. A workbench,
    and in the southern Appalachians the level shelf on a mountainside.
  - **Files:** every file, and the files open, as in [Files](#files).
  - **Changes:** what the run changed, as in [Changes](#changes).
  - **Pull request:** GitHub's page for the run's branch, as in [Pull requests](#pull-requests).

  The one shown is filled, as the run shown is in the run strip. Ctrl+1 to Ctrl+4 show them, in
  order, and each icon's tooltip has its name, what its mark means in words, and its keys. Each
  run keeps the view it was on, across a restart too, and a new run opens on Changes. The bar
  is always there with a run, in a narrow window too: with the agent filling the run no icon is
  filled, and a click on one brings its view back. The overview has no bar, as it has no run.
- **The bar's marks** are small and still, one at most on an icon: a dot on the Bench while the
  agent works in one of its pages, in the accent; a dot on Files while a file in it has unsaved edits; on
  Changes how many files changed, in the comparison chosen there; and on the pull request the
  worst of its state: ✗ checks failed or changes asked for, ● checks running, ✓ passed, and a
  purple ✓ once merged.
- **Each view has one row on top,** as high as the agent's sidebar's, with the run's chip at its
  end, so the branch and its stack stay in the same corner whichever view is shown. The rest of
  the row is the view's own: the Bench's tabs, the file shown, or the pull request's state.
- **The run's tabs** are on the Bench: terminals, browser pages, and files opened in
  a tab of their own. Each closes from its ×, shown on the selected tab and the one under the mouse, from a
  middle click, or from its menu, which a right click opens. Any of them renames from a double
  click or its menu; Enter keeps the name, Esc drops it, and an empty name goes back to the
  tab's own title. The name is edited in a field within the tab's width, where a long name
  scrolls rather than being cut short. A tab is shown as the mouse goes down on it, as in
  Chrome, before it's let go or dragged; a press on its × is the ×'s own, neither showing nor
  dragging the tab. Any of them moves by dragging, as in Chrome: it follows
  the mouse along the row only, at the row's height, and the others slide aside, in about
  150 ms and easing out, as it passes their middles; let go, it settles into its place. A press
  that moves less than 4 pixels is a click. Ctrl+Alt+PageUp and Ctrl+Alt+PageDown move the
  tab shown one place along the row, sliding as a drag's tabs do. Ctrl+Tab and Ctrl+Shift+Tab go
  through them, wrapping around; from another view they show the Bench, on the tab it was on. The keys
  that open a tab do from any view, and the Bench shows it; Ctrl+Shift+W closes one only on the Bench.
  Tabs that don't fit scroll sideways, each keeping its title (cut short past 220 pixels), and the one shown is scrolled into view; the "+" and the run's controls
  stay put. A thin scrollbar along the row's bottom, as in VS Code, shows while the mouse is
  over the tabs and some are out of sight, and its thumb drags; a tab dragged to an end scrolls
  the row that way.
- **A tab's menu** has only what makes sense for the tab, in this order: Rename; Save as…, for
  text; Mute page or Unmute page; Copy path; Copy relative path; Open containing folder; Move
  to run; and Close.
  - **Copy path** is a file's full path on its host, for a file tab and for a page showing a
    file (`file://`). For a shell it's the folder the shell is in as it's clicked, or the
    program in front in it, asked of `ridged`; in a container, the folder there.
  - **Copy relative path** is a file's path from the top of the run's worktree, only when it's
    in it.
  - **Open containing folder** shows the file, selected, in the system's file manager: Finder on
    macOS, and on Linux the desktop's own, through its portal, or else its folder opened as a
    link is. Only for a file on this machine: a file tab in a local workspace, or a page showing
    a file, as the browser is here. A file that's gone gets a notice.
  - **Move to run** lists the workspace's other runs beside the menu, each with its state, as the
    strip has them. The tab goes to the end of that run's tabs and stays on screen, the app
    going to the run with it, as it was the tab being looked at. It goes as it is: a page stays
    loaded, a file keeps its unsaved edits and undo, a scratchpad its text, and a shell its
    session, in the folder it's in, with no bar for being left behind. A file is still the same
    file, outside its new run's worktree. A page the run's agent may use is taken back, as it
    was that agent the user let use it; one in the agent's profile keeps that profile. The other
    run shows its Bench, whichever view it was on. The agent itself doesn't move; a shell moves only to a run on its host or in its container; and a file isn't
    offered a run that has it in a tab already. With no run to go to, the item isn't there.
- **Every row of tabs works alike:** the workspace tabs, the run strip and the run's tabs all
  scroll sideways when they don't fit, by the wheel, a touchpad or the thin scrollbar's thumb;
  keep the one shown in view; keep their fixed items in place (the overview's tab, the "+" and
  the run's controls); show a tab as the mouse goes down on it, the overview's
  tab too, and leave a press on a × to the ×; and move by dragging, as above. The order of
  workspaces, runs and tabs is kept across a restart.
- **The agent sidebar** on the right of every view, collapsible, and resized by dragging its
  edge. Its ⇤ widens it to fill the run beside the bar, the view hidden until its ⇥, the bar or a
  tab's keys bring it back. The agent is not one of the run's tabs: the sidebar has two of its own, the agent and
  [Commands](#commands).
- **Run states are small, still dots,** as in Herdr: needs you, the only one that stands out;
  working; done, until you look; and idle. No spinner, and no failed state: an agent stops or
  waits, and failing tests show on the pull request's checks.
- **States come from the agent's hooks,** not from guessing at its terminal's output. The app
  starts Claude Code with hooks of its own (`--settings`, added to the user's hooks), which run
  `ridged hook <state>`: a prompt or a tool means working; a permission prompt, a question
  (`AskUserQuestion`) or a plan to approve means needs you; the end of a turn means done.
  `ridged` keeps each session's state and when it entered it, so an app that attaches later
  has them; a repeated report of the same state keeps that time.
- **Every way out of needs you reports,** or the run would stay there. A question answered,
  a plan approved or a permission allowed runs the tool, and its end (`PostToolUse`) means
  working. Declined so the turn ends, with Esc or "No", Claude Code sends only `Interrupt`:
  done. Declined so the agent carries on, with a question's "Chat about this" or a prompt's
  "No, and tell Claude what to do differently", it sends only `PostToolBatch`, when the batch
  of tools has its results: working. What it doesn't report: a permission allowed says nothing
  until its tool ends, so a long command shows needs you while it runs.
- **What the hooks leave out is read from the agent's own record.** Copilot runs no hook when
  the user stops a turn, and Claude Code's `Interrupt` may not come. Only a key in the agent's
  terminal does that, so after typing there, while the run needs you or is working, `ridged`
  reads the end of the record the agent keeps of the conversation: 0.3, 1 and 3 seconds after
  the last key, and not again until there's more typing. A stop written since the last hook
  reported means done: `[Request interrupted by user…]` in Claude Code's transcript, `abort` in
  Copilot's `events.jsonl`. In Copilot's, a permission prompt answered, with no other open,
  means working. Claude Code writes nothing for a turn stopped before any of its reply shows,
  so that one has only `Interrupt`.
- **Only the run's own agent counts.** Everything the agent starts has its session in its
  environment, another agent among them: started by a tool command, a script, a test, or
  the user in a shell tab. Each hook `exec`s `ridged hook`, so its parent is the agent that
  ran it, and `ridged` takes a report only when that is the session's own process, the agent
  its command became. Others are dropped quietly: they change neither the run's state nor the
  conversation it resumes.
- **The agent stays in its pane.** Claude Code's agent view moves a session to the background,
  with ← in an empty prompt or `/background`: out of the run's pane and its session, into a
  process of Claude Code's own daemon, with the pane left showing Claude Code's list of every
  background session, from every run and workspace. That works against what Ridgerunner does,
  so the app starts a run's agent with the view off: its command sets
  `CLAUDE_CODE_DISABLE_AGENT_VIEW=1` for the `claude` it becomes, on a new conversation and a
  resume alike, on every host, as the command is what `ridged` runs there. Then ← does nothing,
  the footer's "← N agents" is gone, and `/background` is an unknown command. Only the run's
  agent gets it, and what it starts, which inherits its environment: the user's settings aren't
  touched, and a `claude` they start themselves, in a shell tab or anywhere else, keeps the
  view. Copilot has nothing like it to turn off.
- **Or the session Claude Code moved it to,** for an agent moved before the view was off, or by
  a Claude Code that doesn't read the switch. Moved to the background, the conversation goes
  on in another, with an id of its own, in a process of Claude Code's daemon rather than under
  the agent, and the agent's transcript ends with a `continued-in` record naming it. The
  pane's `claude` stays, showing Claude Code's list of background sessions or, after Enter or
  Esc, the session itself, and reports nothing more; or, as it did after `/background` in
  testing, it exits, and the run's agent shows as ended. `ridged` hears the session the
  agent's transcript says it continued in,
  known by its conversation the first time and by its process after; its conversation becomes
  the run's, and so does the next if it's moved again. Reports naming a conversation that went
  on in another are dropped, and so are those of the spare Claude Code starts beside it and of
  agents the continued session starts: their conversations are their own. While the pane shows
  the list, the run shows what the continued session is doing. The daemon has the environment
  of whichever `claude` started it, perhaps another run's, so the agent's settings carry the
  session's own `RIDGE_SESSION` and `RIDGED` there.

### Getting your attention

When a run that isn't on screen needs you, or finishes:

- **A queue of runs that need you:** while any does, the title bar shows "2 need you ›".
  Clicking it, or Ctrl+Shift+J, goes to the next, oldest first. Not Ctrl+J, which a terminal
  reads as Enter.
- **A system notification** for a run that needs you, only when the window isn't in front; in
  front, the count is enough. A run that finishes never sends one: it waits on its workspace's
  tab and in the overview.
- **Sounds, as in Herdr:** one for a run that needs you, a softer one for a run that finishes,
  none for the run on screen. A setting turns them off. The sounds are the app's own, plucked
  notes made in code rather than shipped as files.

### The status bar

A thin bar along the window's foot, always there, so nothing above it moves as what it says
comes and goes. It holds the window's notices and the link to the workspace's host, and nothing
else.

- **Notices, on its left:** what went wrong out of sight, as a close that kept a branch or
  couldn't remove a worktree, `gh stack`'s errors, the agent moving with unsaved edits left
  behind, or a state file set aside at startup. The newest shows, cut short to fit, with the
  whole of it in a tooltip when it's cut, "1 of 3" when there are more, and × to dismiss it, the
  one before it showing next. A notice stays until dismissed: it never folds into a count.
- **News goes by itself:** a notice that's only news, with nothing left to do, as a run
  closed once merged, goes after 10 s of the window in front, so news that came while the
  user was away waits for them; × takes it sooner. Once gone it isn't in the list. Trouble
  stays until dismissed.
- **Where it's from:** each notice says, in a tag before its text: its run ("run feat/x"), even
  once the run is closed, as a close's results are; its container ("container shop-dev"); or
  "Ridgerunner", for the app's own at startup.
- **The list:** a click on the notice, or on "1 of 3", opens every notice above the bar, newest
  first, each in full with where it's from and when on its top line, its own ×, and Close all.
  It scrolls when long. A click outside it or Esc closes it.
- **The link, at its right end,** so the notices don't move as its words change length. The
  machine by its name, or "This Mac" ("This computer" off macOS) for the one the app runs on;
  never "local", the app's own name for it. A run in a container shows both, "devbox ·
  shop-dev", and the container's trouble when it has some, by its name as any host's. Its
  tooltip says how it is: connected, with the round trip for a remote host; or what goes
  through Ridgerunner's background service there and how long it hasn't answered.
- **Slow isn't gone:** after 3 s without an answer to its pings, "devbox isn't answering ·
  4 s", in amber, the seconds counting up, and nothing torn down; an answer clears it. The link
  is replaced when it breaks, "Reconnecting to devbox…", or after 15 s of silence; see
  [The daemon](#the-daemon-ridged). One never reached says "Can't connect to devbox, trying
  again".
- **Not on the overview:** the overview shows runs on every machine, so it has no one host; its
  Connections card says how each link is.
- **Not here:** a shell left behind, which keeps its bar on its terminal tab, and runs still in
  another build's `ridged`, which keep theirs across the window, each with its button.

### Themes

Twelve themes, in six pairs of a dark one and a light one. The app follows the system's setting
within its pair, and switches when it changes; choosing a theme in the settings uses it instead,
until Reset, which goes back to Dark and Light.

| Dark | Light |
|---|---|
| Dark | Light |
| Brown Mountain | Sourwood |
| Black Balsam | Dogwood |
| Roan | Laurel |
| Camp Blanket | Gray Wool |
| High Contrast | High Contrast Light |

- **Where they come from:** the mountains of North Carolina: places, plants and a wool camp
  blanket. The last pair is high contrast: black and white, with text at 21:1 and lines that
  can be seen where the others have fills.
- **Their colors:** in `identity/assets/themes.js`, under the names `Theme` has in the app, and
  checked for contrast by `identity/scripts/contrast.cjs`.

- **How the app knows:** GPUI reports the window's appearance and its changes: from macOS
  itself, and on Linux from the XDG desktop portal's color scheme. A desktop that states no
  preference gets light.
- **What a theme covers:** the window, the terminals' palette, code and diff highlighting, and
  markdown. Browser pages are told which one is in use (`prefers-color-scheme`), and a page that
  supports it follows.
- **The setting:** the state keeps the pair, and System, Light or Dark. It starts at the first
  pair and System: Dark or Light, as the system's set. Clicking a theme sets its pair and Light
  or Dark, and Reset goes back to the start.
- **How it's built:** the twelve are copied into `crates/app/src/theme.rs`, where a test checks
  them against `themes.js`, and the colors `themes.js` works out (the changes view's, the selected
  row) are worked out there by the same rule. Code is highlighted in the theme's terminal colors,
  in the editor and in markdown alike. A markdown page gets the theme as CSS variables, and an
  open one changes in place.

The mockups the first light and dark themes came from, with the variants not chosen, are kept
outside the repository, with the other UI mockups.

### The look

The app's look comes from its North Carolina Appalachian roots, and is meant to be
semi-professional without being corporate: a tool for developers, by one. It is in `identity/`,
on one page (`identity/index.html`), with the files.

- **Icon:** two R's back to back, one forward and one backward, in white on the morning ridges
  of the Blue Ridge, in a rounded square.
- **Badge:** the same letters and ridges in a trail shield, with the name over the top.
- **Wordmark:** `ridgerunner` in lower case, ending in a blaze-orange cursor.
- **Type:** National Park for headings, Atkinson Hyperlegible Next for the interface, JetBrains
  Mono for terminals and code. All are under the SIL Open Font License 1.1, which allows
  bundling them with the app, and it bundles them from `identity/fonts/`. Terminals fall back
  to Symbols Nerd Font Mono, bundled too, for a prompt's icons. Code is drawn with JetBrains
  Mono's ligatures off. National Park is for the app's own headings: dialog titles and
  the overview's groups. Markdown is the user's own writing, so its headings are in Atkinson.
- **In the window:** the title bar starts with the two R's; run states stay small still dots;
  the cursor in the app's own fields and its editor is blaze orange, and a terminal's is the
  theme's; an empty
  view shows layered ridges; a theme has one accent, for where you are and what you'd press,
  such as the line along the top of the selected tab.
- **Right-click menus:** every item has an icon, at its label's color, in a column of its own
  before the label, so the labels line up; a shortcut, where an item has one, is at its right.
  The icons are Lucide's, as gpui-kit's are. An item that turns something on or off shows an
  empty box while off and a ticked one while on.
- **Text cut off:** text with no room is cut with "…" at its end, and hovering it shows its full
  value in a tooltip after a moment: a whole path where only a file's name and folder were
  shown. The tooltip comes only while the text is cut, as macOS's and Chrome's do, in the
  theme's raised color, at most about 420 px wide, with long text wrapping, and a path or
  branch name breaking after a `/`, `-` or `_`.
- **Scrolling:** whatever scrolls has a scrollbar, the source view's, over the area's edge:
  shown, sized and colored as the theme has the editor's, its thumb dragging, and a click on
  its track moving there. Settings' themes show theirs always, the folder browser's shows on
  hover, and the rows of tabs have a thin one of their own. A terminal's scrollback has none
  yet: see the open questions.

### Settings

One dialog, opened with Ctrl+, or the gear at the end of the title bar, with every setting the
design names and no others, in four tabs: General, Themes, Shortcuts and Advanced. A change
applies at once and is kept in the state file. ↑ and ↓ move between them; ← and → or Space
change one; Tab switches tabs; Esc closes.

The tabs are the same size, so switching doesn't move the dialog.

Themes:

- **The themes:** the twelve in a grid two wide, dark beside light, a pair to a row, scrolled
  with a scrollbar that always shows. Each is shown as a small window drawn in its colors
  (title bar, runs, a terminal's lines and a diff, a button), with its name. The app follows
  the system's light or dark to start; clicking a theme uses it whatever the system's setting.
  The arrows move through the grid; Space or Enter uses one.
- **Reset to system:** over the grid, once a theme has been clicked, with its place kept when
  it's hidden: back to Dark or Light, as the system's set.

Shortcuts:

- **Every keyboard shortcut,** listed by where it applies: everywhere, in a terminal, in a
  page, in a file, and in the lists of Files and Changes, each with its name and its keys. They come from
  one table in the app, `crates/app/src/shortcuts.rs`, which every key handler reads, with
  macOS's own keys where they differ (Cmd+S saves there).
- **Changing one:** a click on its keys, or Enter on its row, records the next key press as its
  new keys; Esc cancels.
- **Keys another shortcut has** where the two meet, in the same place or everywhere, which is
  caught before any place, say which shortcut has them and ask before swapping: that one gets
  the old keys.
- **Keys a terminal program commonly reads,** for a shortcut everywhere or in a terminal, warn
  that a terminal won't get them any more, and ask before they're used: Ctrl+C, Ctrl+D,
  Ctrl+R, Ctrl+W and the like, unshifted. As built, that's Ctrl or Alt with a letter, Ctrl
  with `[`, `]`, `\`, `/`, `_` or Space, and a key with no Ctrl, Alt or Cmd, which types.
- **Reset** beside each changed shortcut, and Reset all over the list.
- **Kept** in the state file beside the other settings, under `shortcuts`: only the changed
  ones, by the shortcut's id, with their keys.
- **Not listed:** the editor's and text fields' own editing keys (copy, paste, undo and the
  like), and a dialog's own Enter, Esc and arrows. They aren't shortcuts.

General:

- **New runs' agent:** Claude Code or GitHub Copilot, as the first launch's question answered.
- **Sounds:** on or off.
- **Scrollback:** 5,000, 10,000, 50,000 or 100,000 lines, for terminals opened after.
- **New containers get:** the shared Claude Code sign-in, the SSH agent, `gh`'s sign-in; the
  new-run dialog's second page starts from these.
- **Closing a run:** "Don't ask again", a box, off to begin with, with a note beside it that
  it still asks when something isn't merged or clean.
- **Runs by the agent:** Off, Start, or Start and close: what the agent may do to its
  workspace's runs through `start_run` and `close_run`. Start and close to begin with.

Advanced:

- **Cookie handoff:** "Sign in through your own browser", a box, off to begin with, with a
  note on what it's for. Under it, each browser found on the machine, with whether the
  Ridgerunner extension is connected in it, and for one where it isn't, "How to add it", which
  opens a page of steps in a page tab: from its store, or from a folder until it's listed
  there. As in [Cookie handoff](#cookie-handoff).
- **Sign-in pages:** shown while the handoff is on: each start set, the start of the pages'
  address → the page to sign in from, with Remove, and two fields and Add for a new one, which
  says under them when either isn't a web address. Esc leaves a field and Tab goes to the
  other. As in [Cookie handoff](#cookie-handoff)'s "Where the sign-in starts".
- **Pages not found:** shown while the handoff is on: the sites the 404 strip's "Don't show
  again" was picked on, which offer no handoff, with Reset, which offers it on all of them
  again, and a note that some sites answer a page they show only signed in as not found.

## Workspaces and runs

A workspace is a host and a path: a folder on this machine or an SSH host, opened plain or in
its devcontainer, or a running container. A run is an agent working in it, in the workspace's
checkout as it is or in a new worktree on a branch of its own, with its terminals, files and
browser pages. A small project has one run; a main project has several. A run follows the
worktree its agent is working in, and walks its branch's stack, as in [Stacks](#stacks).

### Adding a workspace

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

Adding a workspace goes on to starting its first run, as a workspace without one is empty.

### Starting a run

A run starts in the workspace whose tab is open, from the "+" at the end of the run strip, or,
with one run and so no strip, "+ run" at the end of the run's tabs; Ctrl+Shift+N from anywhere.
It opens a dialog of two pages. The agent can start one too, as in
[The agent starts a run](#the-agent-starts-a-run).

1. **Setup:** one of four, each with the list it picks from:
   - **New branch:** a new worktree on a new branch, named in a field, from a branch, local or
     a remote's.
   - **A branch that exists:** a new worktree on a local branch in no worktree, or on a
     remote's branch, which gets a local branch of its name tracking it. The remotes are
     fetched when this is first picked, so a branch just pushed is there. A branch of a
     stack on GitHub brings the whole stack, as in [Stacks](#stacks).
   - **A worktree that exists:** one of the repository's worktrees that no run has open.
   - **The checkout as it is.**

   And the agent, Claude Code or GitHub Copilot, starting from the default in settings.
2. **Credentials,** only when the run gets a new container, that is a worktree in a
   devcontainer workspace: whether Claude Code there uses the sign-in its containers share or
   signs in itself, and whether to forward the host's SSH agent and share its `gh` sign-in. The answers
   start from the defaults in settings: sign-in shared, the SSH agent on, `gh` off.

A new run opens on Changes, with its agent and no shell; the "+" at the end of its Bench's tabs
opens a menu of a shell (Ctrl+Shift+T), a page ([Pages](#pages)) or a scratchpad (Ctrl+Shift+E).

- **A scratchpad** is a tab of text in no file, titled "Untitled", then "Untitled 2", with the
  lowest number free, in italic until it's saved. It's plain text, with no highlighting, until
  then. Ctrl+S, Ctrl+Shift+S or "Save as…" in its menu opens [Save As](#editing), and once saved
  it's that file's tab, its undo and the name it was given kept. Its text is kept across a
  quit, as a file's unsaved edits are, and closing one with text asks first, as closing a file
  with unsaved edits does.

- **A new worktree in a devcontainer workspace** gets a container of its own, as in
  [Containers](#containers).
- **A plain container's workspace has one run,** as it is. A worktree made inside it would
  share the container with the run it came from, and the design keeps one container per
  worktree.

### Closing a run or a workspace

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

### Closing a run once it's merged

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
  [The status bar](#the-status-bar)). What a close couldn't do is told as for any close.
- **Noticing the merge:** the app asks `gh` for the pull requests of each set run's branches
  once a minute, on screen or not, an exception to the first resource rule. A run whose host
  is out of reach, or with the app closed, is looked at again once it's back. Whether it's
  set, and why one didn't close, are kept with the run in the state file.

### The agent

- **One agent per run.** More agents means more runs, each in its own worktree.
- **A sidebar, not a tab:** the agent's terminal is on the right of every tab, beside the
  sidebar's [Commands](#commands), and collapses,
  resizes from its edge, and widens to fill the run.
- **The app starts the agent** itself, rather than it being typed into a shell, so it knows how
  to resume it. Claude Code came first; GitHub Copilot's CLI is the second, as in
  [Copilot](#copilot).
- **The default agent** is asked at the first launch, over everything else, and kept in the
  state file; settings change it. The new-run dialog picks the agent for one run; a run the
  agent starts gets the same agent as the one that asked.
- **Switching a run's agent** is from its name on the agent's bar, after a question: the
  conversation it had ends and the other agent starts fresh in the same folder, as there's
  no handing a conversation over.
- **Each agent shows its mark** beside its name: in the first launch's question, the new-run
  dialog and the agent's bar. Claude's is in its orange, Copilot's in the theme's text.
- **An agent that isn't installed is grayed out** and can't be picked: `ridged` asks the
  user's login shell, which starts the agents, with `command -v`, at each connection. The
  first launch's question asks this machine; the new-run dialog asks the workspace's host,
  but not a devcontainer's, whose container isn't up yet; a switch asks where the run's
  agent works. Until a host answers, or when it has neither agent, both can be picked.

#### Copilot

- **Started as** `copilot --additional-mcp-config <the app's tools>`, with `--interactive=<prompt>`
  for a first prompt, and resumed with `--resume=<id>` when its config folder
  (`$COPILOT_HOME`, else `~/.copilot`) has `session-state/<id>/`.
- **No session id of the app's choosing:** Copilot picks it, its `sessionStart` hook reports
  it, and the app keeps that to resume by.
- **Hooks only from files:** the command writes the app's to `hooks/ridgerunner.json` in its
  config folder before it starts. As Claude Code's, they do nothing outside a session. The
  file is global, so every Copilot on the machine runs them, but only the run's own Copilot
  is heard, as in [Layout](#layout)'s "Only the run's own agent counts".
  `userPromptSubmitted`, the tools and `agentStop` give working and done; a `notification`
  that's a permission prompt or a question gives needs you.
- **A stopped turn has no hook:** Copilot runs none when the user stops it, with Esc at a
  permission prompt or Ctrl+C while it works, `agentStop` included, nor when a permission is
  allowed, or denied with what to do instead. Its record says each, and is read as in
  [Layout](#layout)'s "What the hooks leave out": `session-state/<id>/events.jsonl` in its
  config folder, which `ridged hook` finds, as the hooks' input doesn't name it. A question
  answered, declined or cancelled ends its tool (`postToolUse`), so that one has a hook.
- **Left out for now:** the run following Copilot into another worktree, as it has no hook
  for a change of folder; and a shared sign-in for containers, where Copilot signs in itself.
- **The agent can work in browser pages of its own,** and in one the user hands it, as in
  [The agent and the browser](#the-agent-and-the-browser).
- **The agent can see its run:** its tabs, terminals and pages, and what the user is looking at,
  as in [The agent sees its run](#the-agent-sees-its-run).
- **The agent can show the user a file or a web page** in a tab of its run, as in
  [The agent shows the user something](#the-agent-shows-the-user-something).
- **The agent can start a run** in its workspace, on a new branch, a branch that exists or a
  worktree that exists, with a first prompt for its agent, as in
  [The agent starts a run](#the-agent-starts-a-run).
- **The agent can close a run** of its workspace, its own among them, with its worktree and
  branch, as in [The agent closes a run](#the-agent-closes-a-run).
- **How far the agent reaches** into the workspace's runs is a setting, "Runs by the agent":
  Off, Start, or Start and close, the default.

### Commands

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

#### Where commands come from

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

#### The built-ins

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

### Restoring after a restart

Closing the app loses nothing, because the daemon keeps terminals and agents running. After the
machine or the daemon restarts, the app reopens everything as it was:

- **Layout:** the workspaces, their runs and tabs (shells, and files by their path, with the
  names given them), the files open in Files and the one shown, the view and which tab
  is shown, when each run was last looked at, the agent's pane (collapsed, sidebar or wide), the panes' sizes, and each
  browser tab's page, with where it was scrolled, its zoom and size and whether the agent may
  use it, the agent's pages among them. They are kept in a state file (`$XDG_STATE_HOME/ridgerunner/state.json`, or under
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
  [resource rules](#resource-rules). A launch only attaches to the sessions `ridged` kept;
  those it lost start when their run is shown. A file tab reads its file when first shown.

#### After an update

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

## Stack

| Piece | Choice | Why |
|---|---|---|
| Language | Rust | One language for the app and the remote daemon; small static binaries |
| UI toolkit | GPUI | Cross-platform, GPU text rendering, and Zed's terminal is a working reference for drawing a grid in it |
| Terminal | libghostty-vt + our own grid renderer | Stable C ABI since 1.0 (2026-11-06); gives screen state, scrollback, input encoding, selection, search, Kitty graphics. It has no renderer, fonts or PTY handling, so those are ours |
| Browser | Ladybird in a separate host process, rendered to a texture | No child window, so it works under Wayland in any toolkit; an engine crash ends the page, not the app |
| Markdown | Rendered to HTML, shown in a Ladybird view | Avoids drawing markdown natively, which is where Zed's rendering falls short |
| Code view, editor and diff | The code editor from gpui-component, with tree-sitter highlighting | Fast, no web engine needed for the most-used view, and no editor of our own to write. Chosen by the second spike |
| Remote | Our own daemon over stdio | See below |

Choices we ruled out:

- **GTK4 + VTE + WebKitGTK:** light and solid on Linux, but poor on macOS.
- **The whole app in Tauri:** quick to build, and markdown, the editor and browser tabs all
  become easy, but the terminal becomes a web terminal in a system webview. Ruled out twice.
- **Electron or embedded Chromium:** too heavy.
- **kitty as the terminal:** it is a standalone app, not an embeddable library.
- **Zed's editor crate:** GPL-licensed, which conflicts with the MIT preference below.

### License

The preference is MIT for Ridgerunner itself, without reinventing what already exists.

| Dependency | License | Fits MIT? |
|---|---|---|
| GPUI | Apache-2.0 | Yes |
| libghostty-vt | MIT | Yes |
| gpui-component | Apache-2.0 | Yes |
| Ladybird | BSD 2-Clause | Yes, with a caveat |
| Zed's editor crate | GPL | No |

The Ladybird caveat: a Ladybird build pulls in LGPL and MPL libraries such as FFmpeg. The zgx
project ships these as shared libraries with a license audit. That affects how binaries are
distributed, not the license of our own code.

## Architecture

```mermaid
flowchart LR
    subgraph Desktop
        UI[Ridgerunner app<br/>GPUI]
        BH[Browser host<br/>Ladybird]
        UI <-- frames over shared memory --> BH
    end
    UI <-- local socket --> D1[ridged<br/>local]
    UI <-- ssh stdio --> D2[ridged<br/>SSH host]
    UI <-- docker/podman exec stdio --> D3[ridged<br/>container]
    D2 --- W2[files · git · PTYs · watchers]
    D3 --- W3[files · git · PTYs · watchers]
```

### The daemon (`ridged`)

One small static binary runs wherever a workspace lives. The app never touches a workspace directly, so local and remote share a single code path.

- **Owns:** file reads, writes and listings, file watching, git queries, PTYs, and later
  language servers.
- **Transports:** a local socket, `ssh` stdio, and `docker exec` / `podman exec` stdio. They
  chain, so a container on an SSH host is `ssh` then `docker exec`.
- **Builds:** static binaries for x86-64 and ARM64 Linux, so one build runs in any container
  image regardless of its C library, and one for macOS on Apple silicon. The app carries all
  three, whichever platform it runs on, so a Mac reaches a Linux host and a Linux machine a Mac.
- **Uses the system `ssh`:** so `~/.ssh/config`, jump hosts and ControlMaster just work.
- **Keeps sessions alive:** terminals and agents survive the app closing or the link dropping.
  `ridged` runs as a server, one per user and build, in a session of its own, with its socket in
  `/tmp/ridgerunner-<uid>` rather than `XDG_RUNTIME_DIR`, which logind deletes when the user's
  last session on the host ends. What the app runs over `ssh` or `docker exec` only connects
  its stdio to that server, and starts it if it isn't running.
- **Attaching again:** a terminal session keeps its recent output and sends it on attach, to
  draw the screen again from. The app's terminal is fed it without answering the queries in it:
  answered again, the answers would reach the program as typing.
- **Tells slow from gone:** the link's own stdio says at once when `ridged` or `ssh` ends, and
  ssh's keepalives (`ServerAliveInterval=5`, `ServerAliveCountMax=2`) break a dead network in
  about 10 s, so the link is replaced then. The app also pings every second: after 3 s without
  an answer the status bar says the host isn't answering, and nothing more, as `ridged` is alive
  but busy, and replacing the link would send it every watch and session again. Only after 15 s
  of silence is the link replaced all the same, a last resort for a `ridged` that's stuck: past
  ssh's keepalives, which break a dead link first, with their own error, and catching what they
  can't, as a local `ridged` that hangs.
- **Deploys itself:** on first connect the app copies the matching binary to the host. The
  command that connects picks the build by `uname -sm` there, so choosing costs no round trip,
  and says which build is missing when it isn't there. Each build is named by a hash of its
  bytes, so the app only ever talks to its own builds.
- **Answers a read once at a time:** a git or gh read asked again while the same one is being
  answered, for the same connection, runs once more after it rather than alongside, however
  often it was asked meanwhile, so the last asking still gets an answer from after it. Asked
  faster than git answers, a thread a request piled up until `ridged` had no files left.
- **Exits when idle:** a server with no client connected and no session for 10 minutes removes
  its socket and exits. No app of a later build connects to it, and an app of its own build
  opened again within that time finds it still there.
- **Talks to other builds:** each server also listens on `ridged-<build>.ctl`, whose few
  messages stay the same in every build, unlike the app's protocol: servers of different builds
  ask them of each other, as in [After an update](#after-an-update). Each session is kept with
  the id of the app that started it, from its state file, and a server speaks only of that
  app's sessions, and only of those no app is attached to.
- **Watches what git doesn't ignore:** each folder git doesn't ignore, without recursion, and
  the git directory. Watching a whole worktree takes an inotify watch per folder, and build
  output is most of them: 15,491 folders in this repository, against 29.
- **A watch lasts while it's needed:** one per folder for each connection, however often it's
  asked. The app stops it once nothing open needs the folder, as when a run closes or moves to
  another worktree, and `ridged` drops it itself when the folder is removed. `ridged` runs for
  weeks, and each watch holds three files and two threads.
- **Follows a file outside the worktree on its own:** `ridged` watches the folder the file is in,
  without what's under it, and passes on only changes to the file, so one in `~` costs one
  inotify watch and a busy folder is quiet. Watching the folder rather than the file means a save
  that renames a new file over the old one is heard. A file that's a link is followed where it
  leads too. When its folder is removed, the nearest one above is watched until it's back. One
  watcher does for all of a connection's files, and ends with the last tab on one.

### Containers

Devcontainers are the main case; plain docker and podman containers are also supported.

- **Devcontainers:** the plan is to shell out to the reference `devcontainer` CLI to build and
  start the container, so features and lifecycle hooks behave exactly as they do elsewhere,
  with `--no-lockfile` so it writes nothing into the worktree. The app then starts `ridged`
  inside it with `docker exec -u` as the devcontainer's `remoteUser`, from `devcontainer up`'s
  result: plain `docker exec` runs as the image's user, usually root, and `devcontainer exec`
  costs 450 ms a call to `docker exec`'s 50.
- **Git identity:** the CLI doesn't copy the host's git config, so the app passes the user's name
  and email into the container as environment.
- **Plain containers:** pick a running container and a path; the app execs `ridged` into it. They
  open only as they are, with no new worktrees inside them.
- **Remote hosts:** the same steps run over `ssh` on the machine that owns the container.
- **Cost of this approach:** the `devcontainer` CLI needs Node on whichever machine runs it.
- **SSH is the fallback:** anything the container integration does not handle can still be
  reached as an SSH workspace.

Worktrees and containers: **one container per worktree.**

- **How:** the worktree is created on the host, then a container is started with that worktree
  as its workspace folder. Coder's Mux and the devcontainer-wt project work the same way.
- **Why:** isolating each agent is the point of worktrees, and a devcontainer is built around
  one checkout. A shared container would mean shared ports, processes and dependencies.
- **Keeping it light:** a container runs while its workspace is open, and build caches are shared
  through volumes. Idle containers are neither paused nor stopped: an idle one used about 0.25%
  of a core and 80 MB with `ridged`, a shell and Claude Code in it, so pausing would save almost
  nothing, as a paused container keeps its memory; and stopping one, the only way to free that
  memory, ends its terminals. Revisited if daily use shows memory piling up.
- **Claude Code's sign-in:** a new container has none. Every run's container on a host mounts
  one volume, `ridgerunner-claude`, as Claude Code's config (`CLAUDE_CONFIG_DIR`), as
  Anthropic's reference devcontainer keeps it: signed in once, in any container, they all are,
  and the app never handles the sign-in. The second page of [starting a run](#starting-a-run)
  asks whether to use it, starting from a setting; without it, the container signs in itself.
  What it exposes: every run's container can read the shared sign-in.
- **Pushing:** a new container has no credentials for the repository's remote. The same page
  asks whether to forward the host's SSH agent into it, so git there pushes with the user's
  keys, which stay on the host: on by default. Sharing the host's `gh` sign-in, for `gh` itself
  and HTTPS remotes, is the other option, off by default.
  - The agent's socket is mounted into the container, as the CLI has no option for it, and
    `SSH_AUTH_SOCK` set in its sessions. A host with no agent skips it. Mounts are fixed when
    a container is made, so one made without the agent stays without.
  - The `gh` sign-in goes in as `GH_TOKEN`, from `gh auth token` on the host, with a git
    credential helper for GitHub set through `GIT_CONFIG_*`, so HTTPS pushes work without `gh`
    installed inside. The token is in the container's sessions; the app never stores it.
- **Bringing containers up:** `ridged` runs `devcontainer up` for a run when it starts, and
  again for each saved run at launch, which finds the running container or starts a stopped
  one. The state file keeps only the answers from the second page; the identity, socket and
  token are worked out again each time. A run in the checkout of a devcontainer workspace uses
  the checkout's container, shared by the runs there, with the default answers.
- **Git inside the container:** a worktree's `.git` file points at the main repository by
  absolute path. The main repository's git directory, found with
  `git rev-parse --git-common-dir`, is mounted at that same path so git resolves it. Not the
  CLI's `--mount-git-worktree-common-dir`: it needs worktrees with relative paths, which set a
  repository-wide extension that git before 2.48 refuses, for every worktree. The official
  language images have git 2.47.
- **Worktrees are locked:** in a container, other runs' worktrees aren't mounted and look
  missing to git, so a `git worktree prune` there would delete their metadata. The app makes
  each worktree with `git worktree add --lock`.
- **No root writes to the shared repository:** under rootful Docker, a container running as root
  writes root-owned files into the main repository's `.git`, which breaks git on the host for
  every worktree. The app refuses that case, pointing at a non-root `remoteUser` or rootless
  Podman, where root in the container is the user.

### The browser host

A separate process links Ladybird's LibWebView and starts Ladybird's own helper processes.
It sends damaged regions of each frame over shared memory, and the app uploads them to a GPU
texture. The zgx project merged this exact approach on 2026-11-27 and is our reference.
GPUI 0.3 can't update part of an image, so the third spike copies and uploads whole frames; the
app needs a way to upload only what changed before pages run full screen.

The app builds against Ladybird's latest release, and moves to each new one as it comes out.
The engine is alpha and gains what pages need from one release to the next: WebAuthn, and so
passkeys, arrived between 2026.47.8 and 2026.49.1. Each move costs something: from 2026.47.8 to
2026.51.1, about two hours, most of it building, with small fixes to the host and the build for
LibWebView's changes.

The app draws Ladybird's passkey prompts: choosing an account, the PIN Ladybird keeps passkeys
behind on Linux, touching a security key. Ladybird asks the embedder for each, and keeps the
passkeys themselves in the system keyring.

The browser sits behind a small interface so a second engine (the system webview, or "open in
my normal browser") can stand in on any platform where Ladybird is not ready.

In the app, the `browser` crate holds the host's source and build (`crates/browser/engine`) and
the client:

- **One host for the user's pages,** started when the first page opens and ended with the app.
  Each page tab is a view in it, and what the host sends is routed to its page by view id.
- **One profile,** in `$XDG_DATA_HOME/ridgerunner/browser` (or under `~/.local/share`; on macOS,
  beside the state), so a sign-in survives a restart.
- **The install** is the newest complete one in the build's cache
  (`~/.cache/ridgerunner-ladybird`), or `LADYBIRD_DIR`. Without one, a page tab says how to
  build it.
- **The color scheme:** pages are told light or dark through Ladybird's own appearance
  setting, which applies to every view and each page it goes on to load. The host has a
  message for it, added here.
- **Hidden pages stay loaded:** a page tab that isn't on screen keeps its page, and Ladybird is
  told it's hidden, so its `visibilityState` says so and its timers and drawing slow. The app
  doesn't copy the frames of a page off screen, and copies the newest when it's shown. A page
  restored with a workspace loads when first shown. Rendered markdown not on screen is still
  dropped, and made again from the file, scrolled where it was. The theme's background covers
  it until it has loaded and been scrolled there, so neither a blank page nor a jump from the
  top is seen.
- **Until left a long while:** as browsers drop tabs left unused, a page hidden for 30 minutes
  is dropped, keeping its URL, and loads again when shown. When the machine runs low, under a
  tenth of its memory available (asked on Linux only), the page hidden longest goes at once,
  one every 10 seconds while it stays low. The page most recently shown is kept, and so is one
  typed or pasted into since it last loaded, which a reload would lose.

### The agent and the browser

The agent can use browser pages, as agents in VS Code can use its integrated browser: to check a
page it is building, or read one it needs.

- **Through tools the app provides:** the app runs an MCP server for each run, and starts the
  agent connected to it. Its tools open a page and close it, read it, take a screenshot, click
  and type, and read the console.
- **In pages of its own,** as many as it needs, each a tab of the run or hidden, with no tab,
  for what the user has no need to see. Or in a page of the user's that they hand over.
- **A separate profile:** the agent's own pages have none of the user's sign-ins, GitHub's among
  them, so it cannot approve, comment or merge as the user there. The user's pages keep the
  user's session, and the agent acts in one only when the user hands it over.
- **Remote workspaces:** a page served inside one is out of the browser's reach until port
  forwarding, which comes after 1.0.

How it's built:

- **The MCP server is `ridged mcp`,** which the agent starts over stdio in its session
  (`--mcp-config`, as the server `ridgerunner`). Each call goes to the `ridged` server, which
  hands it to the app attached to the session and routes the answer back. So the tools work
  for agents on this machine, over SSH and in containers alike, while the browser stays with the
  app.
- **The tools:** `open` a URL and wait for it, `close_tab`, `read` the page's text or an element's,
  `screenshot`, `click` and `type` by CSS selector, `size`, which forces the page to a width
  and height or fits it to its tab again, as the size button on its bar does, and `console`,
  what the page logged since the last read. Each takes the page by its number, which `open`
  gives and `run` lists. Claude Code asks before each, as for any MCP tool, unless allowed.
- **The agent's profile** is a Ladybird host for each run, started with the agent's first page,
  with a temporary profile that its pages share. Closing the last ends the host, and the
  sign-ins made there go with it; so do they when the app quits.
- **The agent's tabs** appear at the end of the run's row without taking the screen, and carry
  the robot mark. The page's address says "agent's profile" before it, whatever its toggle
  says. The toggle starts on, and the user can take the page back with it: the agent then can't
  use or close it, and asking for its address again gets another tab. Clicking "agent's
  profile" says what that is and has Open as you, which opens the address in a tab of the
  user's. An address the agent already has open is
  loaded again there, rather than in another tab. A restart brings the tabs back with their
  addresses, loaded when they're shown or the agent next uses them, in a fresh profile. They
  start muted, as in [Pages](#pages). Until a page has been shown, it's laid out as large as
  the run's other pages were drawn, or 1280 × 800.
- **A hidden page** has a number from the same count as the run's tabs, so the tools take it the
  same way, and `run` lists it apart. It's laid out at 1280 × 800 until `size` changes that. It
  closes with `close_tab`, once the agent has left it for 30 minutes, with its run, and with the
  app.
- **`close_tab`** closes only pages the agent opened and still may use, never one of the user's.
- **Out of sight,** a page is told it's hidden once the agent has left it alone for 30 seconds,
  and woken for the agent's next call; while the agent works in it, it runs as on screen.
- **A page a page opens,** by a script or a link for a new tab, has the profile of the page that
  opened it. From the agent's, it's the agent's to use too, and not shown when the agent's click
  opened it; the tool's answer gives its number. From a hidden page, it's hidden. From a page of
  the user's handed over, it isn't handed over.
- **A page the user hands over:** the tools work in one of the user's pages only while its "Let
  the agent use this page" is on ([Pages](#pages)); otherwise they refuse, saying the user can
  turn it on. There the agent
  acts with the user's sign-ins, GitHub's among them: the user chose to hand the page over, and
  can see it's handed over and take it back.
- **Driving a page:** through its host, for the agent's pages and the user's alike, by evaluating
  scripts to find elements, sending the mouse and keys to click and type, and its newest frame
  for a screenshot, waiting for one drawn since the page woke, loaded or changed size. The
  console is Ladybird's own, so it has what the page logged while
  loading, and before it was handed over as far back as Ladybird keeps it. A dialog the page puts
  up, an `alert`, a `confirm` or a `prompt`, holds its script until it's closed, so it's closed
  for the agent, `confirm` and `prompt` with Cancel, and the tool's answer says what it said.
  A click checks what's at the element's middle first: one that's hidden or covered isn't
  clicked, and the answer names what covers it. Clicking an option chooses it, as the list of
  a `<select>` opens outside the page. A page that fails to load is an error, with why.

### The agent sees its run

The agent is always beside the run, so it can see what is going on in it: when the user says
"this" or "that error", it can look at what they mean rather than be told.

- **When it asks, never by itself:** the agent reads the run through tools, so nothing goes into
  its conversation until it calls one, and each call shows in its terminal. Not a summary of the
  run added to every prompt: that adds context the user didn't ask for, and steers the agent
  toward what it saw there, such as a failing check the user meant to leave.
- **The tools,** in `ridged mcp` beside the browser's, so they reach agents on any host the same
  way and any agent that speaks MCP gets them:
  - `run`: the run's folder and branch, its place in its stack, its pull request with its review
    and checks, and its tabs, with the one shown and whether the run is on screen. Each tab has
    a number that stays its own, across a restart too, and isn't used again in the run: by
    place in the row, closing or moving one would have the agent act in another.
  - `viewing`: what the user is looking at in the run: the file, and whether as its diff and
    against what, with the lines on screen and the selection and its text; or a terminal's
    title and selection; or a page's title and URL.
  - `terminal`: a terminal tab's text, its screen and scrollback as plain text, the last 200
    lines unless asked for more.
  - `page`: a browser tab's URL, title and text, the pull request's among them. A tab not
    loaded says so and gives its URL, rather than being loaded for it; nor does it read a web
    page the agent opened for the user with `show`, until they hand it over.
- **When to look is in the server's instructions,** which the agent reads once as it starts:
  that "this", "here" or "that error" most likely mean what's on the user's screen.
- **The agent's own terminal is left out:** it has its conversation already.
- **Claude Code asks before each,** as for the browser's tools, unless allowed.

How it's built:

- **One relay for every tool:** the browser's call and answer become a tool call and its answer,
  and the app answers the run's tools from what it draws: the run, its views and editors,
  and libghostty's terminals, as plain text through its formatter.
- **A page's text** comes from Ladybird's console evaluation
  (`js_console_input`, answered by `on_received_js_console_result`), through two messages added
  to the host: a script to evaluate, and its text back.

### The agent shows the user something

Asked to "open that file" or "show me the plan", the agent can put it on the user's screen, as
they could by Ctrl+clicking its path or address.

- **A tool, `show`,** in `ridged mcp` beside the others, takes a path, from the run's
  worktree, full or from `~`, and a line and column if wanted; or a web page's address. The file
  opens where Ctrl+click on its path would open it, as in [Terminals](#terminals): the
  worktree's in Files, any other in a file tab of its own on the Bench, an HTML page outside the
  worktree in a page tab.
- **A web page opens as the user's,** in a page tab with their sign-ins, as if they had opened
  it; a pull request of the run's stack opens in the pull request view. The agent chose the address and the user's sign-ins are in the page, so it can't read the
  page until they turn on "Let the agent use this page", nor one that led from it. A page the
  user opened stays readable to it, as in [The agent sees its run](#the-agent-sees-its-run), and
  so does a page of a file.
- **Apart from `open`,** which loads an address in a page of the agent's own and is for the
  agent to work in. This one is for the user to look at.
- **In the agent's run, without taking the screen:** the run shows it, and a user looking
  at another run stays there, and finds it when they come back.
- **The keys stay where they are,** so what the user is typing, to the agent most likely, never
  goes into the file. If they were typing in the tab the file takes the place of, the keys go
  nowhere until they click.
- **The answer** says which tab it opened in and what it's shown as (a picture, rendered
  markdown, its source text), and when the user can't see it: they're in another run, or the
  agent fills the run. A path that names no file says so, with the full path.
- **Any type opens that the app can show,** with no list of them: one it doesn't know is text, as
  in the editor. A file it can't show, binary or too large, isn't opened, and the agent is told
  why, so it can say so or try something else. Ctrl+click still opens such a file, as its tab
  tells the user the same.
- **No other app is started** for a file the app can't show: the file may be on another machine,
  and a window opening is more than a tab asked for.
- **When to use it is in the server's instructions,** beside when to look.

### The agent starts a run

An agent often finds work that belongs on a branch of its own: a bug beside the one it's fixing,
or a follow-up. It can start a run for it, rather than writing a prompt for the user to paste
into a run they started from the "+".

- **A tool, `start_run`,** in `ridged mcp` beside the others, so agents on any host get it. It
  takes one of three, as the "+" dialog's first page has them: `branch`, a new branch's name,
  with `from`, the branch to start it from, by default the branch of the agent's run;
  `existing_branch`, a branch that exists and is in no worktree, a local one or a remote's as
  fetched, which gets a local branch tracking it, and its whole stack if it's in one on
  GitHub, as in [Stacks](#stacks); or `worktree`, the full path of a worktree of
  the workspace's repository that no run has open. And `prompt`, the new agent's first message,
  and `why`, a sentence on why the work was split out. No title: the run is named after the
  branch it starts on.
- **What it starts:** in the agent's workspace, a run in that worktree, as the "+" dialog makes
  one, its agent given the prompt. Never the checkout as it is, nor in another workspace.
- **The setting:** with "Runs by the agent" Off, it's refused, saying so.
- **It doesn't take the screen:** the new run is added to the strip and the run shown stays
  shown, as when a run off screen finishes. Its dot shows it working; a workspace that had one
  run now shows its strip.
- **Asking first is Claude Code's,** before each call unless allowed, as for the other tools,
  with the branch, the base and the prompt in the question. The app doesn't ask again: a dialog
  of its own would come up wherever the user is, perhaps in another workspace, and everything
  the tool does is undone by closing the run.
- **In a devcontainer workspace,** the new worktree gets its container with the defaults in
  settings for the second page, which an agent can't answer: sign-in shared, the SSH agent on,
  `gh` off. As the checkout's runs there take them.
- **Refused,** with what to do instead: in a plain container's workspace, which has one run; in a
  folder that isn't a git repository; with no `from` when the agent's run has no branch
  checked out; and with a `worktree` that a run has open, or that isn't one of the
  repository's.
- **The answer** comes once the run has started, its container up in a devcontainer workspace:
  the new run's branch, name and folder, and that its agent has the prompt, so the agent can
  tell the user where to look. A failure, such as a branch that exists, comes back as the tool's error.
- **The prompt stands alone:** the new agent has none of the other's conversation, which the
  tool's description says.
- **The new agent is told who started its run and why,** so it, and the user reading its
  terminal, can tell an agent's run from one the user started. Its first message opens with a
  line the app writes, naming the calling run as `runs` does (its name in the strip, its branch
  when that differs, its pull request when known) and saying an agent started it, not the user,
  then the agent's `why`, refused when missing or empty, then the prompt. The app writes who, so
  it can't be left out or wrong.
- **When to start a run is in the server's instructions,** which every agent gets from
  `ridged mcp` on any host, Claude Code and Copilot alike, so it needs no dotfiles: each line of
  work gets a run of its own, and work that would make its own branch and pull request is one,
  with `start_run` its first change; "here", "now" or "fix this" say what and how soon, not which
  run; a run on the default branch changes nothing itself and starts a run for everything; a
  stack is the exception, its next pull request staying in the run on a branch added to the
  stack as it's created, before a commit or push, or, without `gh stack`, made with git, its
  pull request based on the branch below; work that doesn't depend on the run's branch
  or stack starts a run also when another agent asks for it; and other worktrees are reached
  with `git -C`, since a `cd` can move the run. The tool's description says how, the
  instructions when.
- **Left out:** driving another run's agent once it has started. Closing runs is
  [`close_run`](#the-agent-closes-a-run)'s.

How it's built:

- **Through the same relay** as the other tools: the app answers `start_run` with the steps the
  dialog takes, making the worktree on the workspace's host, then bringing up its container in a
  devcontainer workspace, then adding the run without showing it.
- **The prompt goes to Claude Code as its prompt argument,** after `--` so a prompt starting with
  `-` isn't read as an option, and only on the first start, when `sh` picks `--session-id`. It
  isn't saved: a resume carries on the conversation that began with it.
- **The opening line goes in front of the prompt** in the app, from the calling run it already
  found for the call, before the prompt goes to Claude Code.
- **The answer waits longer for `start_run`,** 15 minutes in place of 2, as a devcontainer's
  first build takes minutes.

### The agent closes a run

Once a run's work is merged, its worktree and branch are left to clear away, often by the
agent that merged it: the agent in the checkout that fast-forwarded the branch, or the run's
own agent.

- **A tool, `close_run`,** in `ridged mcp`, which closes a run of the agent's workspace, any of
  them, its own among them, and never one in another workspace. It takes `run`, the run's
  folder, name or branch, by default the agent's own; `remove_worktree`; `delete_branch`, which
  needs `remove_worktree`, as git won't delete a branch checked out in a worktree that stays,
  and deletes the run's branch and its stack's other branches that are merged, as the close
  dialog starts with them ticked; and `force`.
- **A tool, `runs`,** lists the workspace's runs for it: each one's folder, name, branch, whether
  it's a worktree or the checkout, what its agent is doing and its pull request, and what the
  setting lets the agent do.
- **Asking first is Claude Code's,** before each call unless allowed, with the arguments in
  the question, as for `start_run`. The app doesn't ask again.
- **The setting:** closing is refused unless "Runs by the agent" is Start and close.
- **What it closes,** as the close dialog does: the run's agent and terminals, its container if
  no other run shares it, then its worktree and branch if asked, a branch deleted only when
  merged, as in [Closing a run or a workspace](#closing-a-run-or-a-workspace).
- **Refused unless `force`,** with nothing closed and the answer saying which: when the
  worktree to remove has uncommitted changes, when the user has unsaved edits in the run, and
  when the branch to delete isn't merged. The tool's description says to use `force` only when
  the user said so.
- **Refused,** with what to do instead: `remove_worktree` for a run in the workspace's checkout,
  which isn't a worktree, and `delete_branch` for a run whose branch isn't known, as one not up
  since a restart.
- **Its own run:** the answer comes first, then the run closes a moment later, as the agent's
  session ends with it; only what isn't done then shows in the status bar's notices, as for
  the close dialog. Another run's answer waits until its worktree and branch are gone, and gives
  a deleted branch's commit and the `git branch` command that makes it again, for the agent
  to tell the user if need be, though the notice says nothing of it.

## Terminals

Each terminal is libghostty-vt drawn by GPUI, as the first spike built it. Beyond what any
terminal does:

- **Search:** Ctrl+Shift+F searches the screen and the scrollback, with libghostty's own search.
  Not Ctrl+F, which programs use: a shell moves forward a character with it, and less and vim
  page down.
- **Scrollback size:** a setting. The default starts at 10,000 lines, and is to be checked
  against what a full scrollback costs in memory per terminal.
- **Trackpad scrolling:** three lines of scrollback per line of movement; one felt slow in the
  spike. A mouse wheel moves three lines a notch. In a program that takes the mouse, the program
  decides how far to scroll.
- **Paths and addresses open:** in any terminal, the agent's among them, a path in the text
  (`src/main.rs:12:5`, `/tmp/shot.png`, `~/notes.md`, `@docs/design.md`), a web address, or a
  program's own hyperlink (OSC 8) opens with Ctrl+click (Cmd+click on macOS). Held over one,
  Ctrl underlines it once `ridged` has said the file is there, and the pointer becomes a hand; a
  word that names no file isn't underlined. The click opens it even in a program that takes the
  mouse, as Claude Code does, and the program doesn't see it.
  - **A path that names no file,** Ctrl+clicked, says so in a note by the pointer for two
    seconds: "No file at" and the full path looked for, from `~` on this machine, its middle
    folders given up to fit, and kept inside the terminal. It keeps to the clicked row as the
    text scrolls, the terminal's or a program's own, and fades once the row is out of sight.
    Moving the pointer away from it, or out of the terminal, fades it at once. Only a click says it, as branch names and versions
    look like paths too.
  - **A file of the run's worktree** opens in Files, at the line and column given.
  - **Any other file** opens in a file tab of its own, as a full path. It's followed on disk as
    a worktree's files are, however it was opened.
  - **An image** opens as any file does, and shows as a picture in its file tab, on any host.
  - **A PDF** does too, as a document in the browser's viewer.
  - **An HTML page** outside the worktree opens in a page tab, for workspaces on this machine;
    on a remote host or in a container it opens as its source.
  - **A web address** opens in a page tab of the run, or in the pull request view for a pull
    request of its stack.
  - **A relative path** is from the folder the shell last reported (OSC 7); else from the
    folder of the program in front in the terminal, which `ridged` reads from `/proc` (on macOS,
    `proc_pidinfo`), as bash
    reports none unless set up to; else the folder the run's terminals start in. In a
    container, that folder is the worktree's, and `/proc` isn't read.

## Files

Files is the run's worktree: every file, and the files open.

- **The tree** has every file, the changed ones badged as in [Changes](#changes), by the comparison
  chosen there: added, modified and renamed. A deleted file is only in Changes. When the
  comparison can't be made, as when the branch shares no history with its base, the tree still
  has every file, with no badges and no marks in the gutter.
- **The shown file** is always itself, a changed one with its changed lines marked in the editor's
  gutter: added, changed, and where lines went, in the badges' colors. "Diff" over a modified or
  renamed one goes to Changes, on that file.
- **Beside each other:** the tree is on the left, with the files open in a short list under it, and
  the shown file on the right. Each part's header folds it. The edges between the tree and the shown file,
  and between the tree and the open files, are dragged to resize them. Up and Down go through the
  files the tree shows.
- **The open files:** one click shows a file and puts it in the list in italics, until the next
  click replaces it; a double click, or an edit, keeps it, and a double click puts the cursor in
  it. A file closes from its × or a middle click. A right click on a file offers to keep it, to
  close it, or to open it in a tab of its own on the Bench, the one way a file of the worktree gets a tab. There is no second
  row of tabs for open files: the window has enough rows.
- **A new file:** the "+" at the end of the tree's header opens a
  field at the top of the tree for a path from the worktree's root, with the shown file's folder
  written in and selected, so typing replaces it and → types after it. New file… in a folder's
  right-click menu, a file's (its folder) or the tree's empty space's (the root) opens the field
  first in that folder, for a path from there. A path such as `docs/notes.md` makes the folders
  it needs. The line under the field says what Enter makes, or refuses a name that leaves the
  worktree, names a folder, or names a file or folder the tree knows is there; `ridged` makes a
  file only where there's none, so one the tree hasn't listed is refused too. Enter makes the
  empty file on the workspace's host and opens it, kept, with the cursor in it; Esc drops the
  field.
- **Sticky lines,** as in VS Code: as a file scrolls, the first line of each scope the top is
  inside (a function, a block, an element) stays pinned over it, up to five, outermost first,
  from the editor's own fold ranges; a scope opened by a brace on a line of its own is pinned
  by the line above it, which says what it is. When a scope's last line comes up, its pinned line rides
  up ahead of it and slides away under the one over it, smoothly, as VS Code's do. A click on
  one scrolls to it. A diff pins the line of the hunk the top is in, which carries git's
  context: the function or heading it's in; the next hunk's line pushes it out.
- **The tree lives in `ridged`:** it builds the tree and keeps it. The app gets the mode's
  changed paths, with each folder's count, and a folder's children as it opens. Linux's whole
  file list is 3.9 MB, too much to send on every refresh; a typical branch's changes are a couple
  of kilobytes.
- **On the workspace's host,** even for a run in a container: the worktree is the same folder,
  and git on the host reaches it as quickly.

## Changes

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

## Pages

A page tab is a browser page of the run's: a page the app or the agent opened, or one typed in.
The pull request has a view of its own, without this bar: see [Pull requests](#pull-requests). A page
tab has a bar over it, after VS Code's integrated browser, kept to what checking a page needs. Markdown rendered through Ladybird has no bar.

```
 ←  →  ⟳  │ ▣ http://localhost:5173/dashboard          │ 390 × 844   ▭▯  🤖  ⋯
```

- **Back, forward and reload:** gray when there's nowhere to go. Reload turns into Stop while
  the page loads, with a thin moving line under the bar. Alt+← and Alt+→, the mouse's own back
  and forward buttons, and F5 work too; Ctrl+Shift+R and Shift-clicking reload without the
  cache.
- **The address:** the page's favicon and address, in the app's text field. Ctrl+L selects it,
  Enter loads what's typed, Esc puts the page's address back. An address with no scheme gets
  `http://` for this machine (`localhost`, `127.0.0.1`, `[::1]`, `0.0.0.0`) and `https://`
  otherwise. No searching from it: it isn't a general-purpose browser.
- **Zoom:** Ctrl+=, Ctrl+- and Ctrl+0, through Ladybird's own zoom. A chip on the bar shows the
  zoom while it isn't 100%, and clicking it goes back.
- **Page size:** the page fits its tab, or is forced to a size: Phone 390 × 844, Tablet 820 ×
  1180, Laptop 1280 × 800, Desktop 1920 × 1080, or one typed, with Rotate to swap them. A forced
  size is centered in the tab and, when bigger than it, drawn smaller to fit, never cropped,
  with its size and scale under it. Ladybird lays the page out at that size and draws it at the
  smaller scale, so it stays sharp. A chip shows the size while forced, and clicking it goes
  back to fitting. Only the size changes: the user agent and touch input stay a desktop
  browser's. The agent sets it too, with its `size` tool, in its own pages or one handed to it.
- **The link under the pointer** shows its address in the page's bottom-left corner.
- **Let the agent use this page:** a toggle on the bar, per tab, off at first in a page of the
  user's and on in one the agent opened; as in
  [The agent and the browser](#the-agent-and-the-browser). While it's on, the toggle is lit,
  the tab carries the same mark, pulsing while the agent acts there, and the page has an
  accent edge. Clicking the lit toggle takes the page back. Turned off or on, the page keeps its
  profile: "agent's profile" at the start of the address says when it's the agent's, without the
  user's sign-ins. Clicking it opens a menu with what that means, and Open as you, which opens
  the address in a tab with the user's sign-ins.
- **Muting a page:** per tab, through Ladybird's own mute, which leaves the page out of what
  it plays: the page goes on running and can't tell. While a page plays sound, its tab shows a
  speaker after its title; clicking it mutes the page. A muted page's tab shows a crossed
  speaker for as long as it's muted, bright while the page is still making sound and faint once
  it's quiet; clicking it unmutes the page. The speaker comes from Ladybird's own "playing
  audio" indicator, which lingers 3 seconds after the sound stops. A page tab's right-click
  menu has Mute page or Unmute page too. A page the agent opened starts muted, and its
  tab shows no speaker while it's quiet until the user has muted or unmuted it; from then on
  it's as any page's.
  There's no mute for every page at once, and nothing is kept per site.
- **The ⋯ menu:** Find in page (Ctrl+F), zoom out and in, reload without the cache, copy the
  address, and open the page in the system's browser, for what Ladybird can't do yet.
- **The page's right-click menu:** View page source (Ctrl+U, Cmd+Alt+U on macOS), where the
  pointer is. The page has the click first: one that shows a menu of its own, by cancelling
  `contextmenu`, gets none of the app's, except with Shift held, as in Firefox. There's none on
  a blank page or a source.
- **A page's source** opens in the page's own tab, as the next page in its history: Back returns
  to the page, scrolled where it was, and Forward to the source. Its address is `view-source:`
  and the page's, and its title "source · " and the page's. It's what the server sent, not the
  page as its scripts have changed it, highlighted by Ladybird and read-only. Its links and
  files can be followed, and find, zoom and copy work as in any page. An agent's page has the
  menu too, and shows its source the same way: until the user goes back, or the agent opens
  another page there, the agent's tools see the source. It isn't kept with the layout: a restart,
  or a page dropped to free memory, comes back to the page it's the source of.
- **Find in page:** a box over the page's top right corner, with the matches counted, Enter and
  Shift+Enter for the next and previous, and Esc to close, through Ladybird's own find. As in
  Ladybird's browser, a click in the page takes the highlights away, and the box stays open
  with its text and count; Enter or the arrows bring them back, from where the click was.
- **A pop-up** opens as a tab of its own, so it can't talk to the page that opened it, as some
  sign-ins need. A bar under the tab's own says so, in the pop-up's tab, until it's closed or
  another address is typed. Only a window asked for as a pop-up, by its size or the `popup`
  feature, gets it: a plain new tab seldom reports back. A window with no address, as one a
  script fills, can't be shown at all, and after 3 seconds the bar says so in the tab of the
  page that opened it; it goes if the window is given an address after all.
- **A download** is refused, and nothing is saved: a file the page's server sends as one, one of
  a kind Ladybird can't show, a link that asks for a download, or one a script makes. The page
  stays where it was, and a bar under the tab's own says downloads aren't supported in
  Ridgerunner's browser, until it's closed, the next page loads or another address is typed.
  Its "Open in your browser" opens the file's address in the system's browser. A file with no
  address of its own to open, as one a script makes or a form's answer, has no button: the bar
  says to open the page in your browser. An agent's page has the same bar, and the browser
  tools' answers tell the agent.
- **A new page:** the "+" at the end of the Bench's tabs opens a menu, Shell (Ctrl+Shift+T) or
  Page (Ctrl+Shift+B), which opens a blank page tab with its address field ready.
- **Kept with the layout:** each page tab's address, where it was scrolled, its zoom, its
  forced size, whether the agent may use it and whether it's muted, and for a page in the
  agent's profile that it is, and whether the user has changed its mute. Not its back and forward, which Ladybird can't
  be given back, nor what was typed into its forms.

Left out: developer tools, which Ladybird serves only to a separate client; a history,
bookmarks, and searching from the address; picking an element to send to the agent, which can
read the page through `viewing` and `page` already; clearing a site's data.

### Cookie handoff

Some sign-ins refuse Ladybird: Entra ID's Conditional Access asks for a device it trusts, and
answers the pane with AADSTS53000, "device not compliant". The user's own browser passes, as
the OS vouches for the device to it. A cookie handoff signs the pane in with that browser's
session for the site: the Ridgerunner extension in the user's browser reads the site's cookies
and gives them to the app, which puts them in the pane's jar. An advanced setting, off unless
turned on, as in [Settings](#settings). Spikes showed it working on a Mac, in Firefox
and in Chrome.

```
 ←  →  ⟳  │ ▣ github.com/example/api/pull/42                       │ 🤖  ⋯
 ▌Signing in through Firefox. Finish it in the tab Firefox opened.  Show Firefox  Cancel
```

- **The pane notices:** when a page tab is sent to an Entra sign-in (an authorize, SAML or
  WS-Federation address on Entra's hosts), the app stops the page and starts a handoff. Ladybird
  can't be told to cancel a navigation before it's sent, so Entra sees the request once and
  refuses it, which does no harm. Until the next navigation begins, the pane shows the page
  wanted: its address in the bar and on the tab, and nothing of Entra's page behind the
  strip.
- **The page wanted:** the address the pane was asked to open before its redirects (Ladybird's
  navigation listener gives it, through the host), or the site's own `return_to` on a sign-in
  page of the site's, such as GitHub's "Single sign-on" page. Its host is the site whose cookies
  are handed off, with those of its parent domain; when the sign-in names another site (SAML's
  `AssertionConsumerServiceURL`, OIDC's `redirect_uri`, WS-Federation's `wreply`), that site's
  front page stands in.
- **The extension decides when it's done, with a test page:** it fetches the page wanted with
  the browser's cookies. If that ends on the page, the browser is signed in, and it sends the
  cookies at once, with no tab. Otherwise it opens the sign-in's start in a tab, and tests
  again each time a page on the site has settled for 1.5 seconds, sending and closing the tab
  once the test passes. There's no deadline while you sign in.
- **Where the sign-in starts:** the page wanted, which a site sends on to its sign-in; but a
  GitHub enterprise's private page is a 404 to a browser signed out, not a way to its sign-in.
  So when the request comes back to a GitHub enterprise or organization on github.com or a
  GHE.com host (`…/enterprises/<slug>/saml/consume`, `…/orgs/<org>/…`), the tab opens its
  start, `…/enterprises/<slug>/sso` or `…/orgs/<org>/sso`. Where the request doesn't say, as
  for a handoff by hand or one offered on a 404, Advanced's "Sign-in pages" can: the start of
  a page's address and the page to sign in from, the longest that fits winning, such as
  `https://github.com/example-org/` → `https://github.com/enterprises/example/sso`.
- **The strip:** under the page's bar while a handoff runs, with a line down its left edge
  in the accent. "Signing in through Firefox…" while the extension tests; "Finish it in the
  tab Firefox opened", with Show Firefox, once it opens a tab, or "Allow github.com in
  Firefox" when the tab asks for the site; Cancel on all three, which closes the tab. Once the
  cookies are in, the page wanted loads, and the strip goes. A strip in the needs-you color,
  with Dismiss, says what failed: no extension connected, with "Open in your browser" and
  "Set it up", which opens the setting; the tab closed before the sign-in finished; access to
  the site refused; or the page still sent to sign in after a handoff, which a second handoff
  wouldn't mend (a session bound to the browser, say), with "Open in your browser". It never
  hands off twice in a row on its own.
- **By hand:** "Sign in through Firefox" in the ⋯ menu, for a page the pane didn't notice,
  such as one that loops: a handoff for the site on screen, with that page as the test page.
- **Offered on a 404:** a site may answer a page it shows only signed in with a 404, as
  GitHub does a private repository's, so a 404 isn't a sign-out. With the setting on, a page
  that loads as a 404 (its own timing's `responseStatus`) gets a strip, edged in the input
  color: "This page wasn't found. You may need to sign in." over "Sign in here or through
  Firefox using the Ridgerunner browser extension.", with "Sign in through Firefox", which
  starts a handoff as the menu's does, "Don't show again" and Dismiss. Signing in on the page
  itself is all a standard account needs; the handoff is for one whose sign-in the pane is
  refused. It goes once the page moves on, and never starts a handoff on its own. "Don't show
  again" is for the site: its 404s offer no handoff until Reset in Advanced's "Pages not
  found".
- **Which browser:** the one whose extension is connected; with more than one, the system's
  default browser if it's one of them, else the one connected longest. The strip and the menu
  name it.
- **The tab it opens is clearly Ridgerunner's:** in a tab group of its own named Ridgerunner,
  in the user's browser, while the extension's button carries a count of the tabs it's using.
  Its popup says, on such a tab, what it's signing in to and that the tab closes once you're
  through, with Cancel and Send now, the way out if the test never passes. On any other tab it
  says whether the app is connected, and which sites the extension may read.
- **Site access:** the extension reads only the sites the user has allowed. A handoff for a site
  not yet allowed opens the group's tab at the extension's own page, which says what will be
  read and where it goes, and asks for it with a button, as a browser asks for access only
  after a click, and goes on to the sign-in in the same tab. The extension doesn't run in
  private windows.
- **GitHub's accounts:** for github.com, the account switcher's list (`saved_user_sessions`)
  keeps the pane's accounts after the browser's, so a personal account in the pane stays one
  switch away. With GitHub's sign-in start, one of the two places that know a site.

How it's built:

- **The extension:** one Manifest V3 extension for Chrome, Edge and Firefox, named
  Ridgerunner, not for cookies alone, as it may do more later. Its files are in
  `extensions/browser/`, apart from the Rust in `crates/`, with its end-to-end check in
  `extensions/checks/`. Its IDs are fixed: a public `key` for the Chromium family, when it's
  loaded unpacked, a `gecko.id` for Firefox, and the ID the Chrome Web Store gives it, which
  the helper's manifests list too. It holds a native messaging port to
  its helper from the moment its background starts, which keeps the background alive in both
  (211 s idle in Chromium, 1,500 s in Firefox, with no heartbeat).
- **The helper,** `ridgerunner-extension-host`, in the `extension` crate, is the native
  messaging host `ridgerunner`. The browser starts it; it listens on a socket of its own in a
  private folder, through which the app asks for a handoff and gets the cookies back. It
  answers only the Ridgerunner app that placed it, by the program at the other end of the
  socket as the system reports it (`/proc` on Linux, `proc_pidpath` on macOS), named in a
  file beside it, and refuses any other program running as the user. It writes nothing.
- **Shipped with the app:** the extension's folder and the helper are in the release, and
  turning the setting on copies them to the app's data folder, so their paths outlive an
  update, and registers the helper with each browser found, by its manifest in the browser's
  NativeMessagingHosts folder. Each launch with it on copies them again, so an update's
  helper and extension take the old ones' place. Turning it off takes the manifests away.
- **Added from the browser's store,** once by hand, from the page of steps "How to add it" opens:
  the Chrome Web Store for Chrome, Edge, Brave and Chromium, and addons.mozilla.org for Firefox.
  Edge asks its user once to allow other stores. Chrome's listing is out of the store's search.
  Until a store has approved it, and for development, the steps are to load the folder the app
  placed: unpacked, or in Firefox as a temporary add-on. `scripts/extension-packages.py` packs it
  for each store, and `extensions/store/README.md` has the listings' text and images. The store
  updates it apart from the app, so either may be the older one for a while.
- **What the stores ask of it:** a [privacy policy](extension-privacy.md), and consent in the
  extension's own page before a site's cookies are first read, though they stay on the machine,
  as the stores count a program on the same machine as somewhere data goes. Firefox has the
  manifest declare it (`data_collection_permissions`), from Firefox 140. The helper's log gets
  no address the browser visited.
- **The host:** `SetCookies` gives the jar a site's cookies, as `Set-Cookie` lines, which
  Ladybird keeps in its profile; `GetCookie` reads one, for GitHub's accounts; and
  `LoadStart` tells the app the address each top-level navigation was asked for.

What it can't carry: a session kept outside cookies (a single-page app's tokens in
`localStorage`), one bound to the browser (device-bound session credentials), and a renewal
through Entra, which sends the pane back to the strip once per site session.

## Pull requests

The aim is to review a run's pushed code as GitHub shows it: the diff, review comments,
checks and, for a stack, its place in the stack.

- **GitHub's page, not a copy of it:** the pull request view is GitHub's page for the run's branch. Review threads,
  suggestions and stack controls are GitHub's, so they stay current without work here.
- **One row over it, and no address bar,** as the view has one place to be:
  - **On the pull request,** its state: how many checks failed, with the first one's name, and Fix CI; the
    unresolved comments, whose button opens Address review comments; or that checks are running or
    passed, with the review's state. Both buttons open the command's options in
    [Commands](#commands), and start nothing by themselves.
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
  merged or closed, the review decision, the checks: ✓ all passed, ✗ how many failed, ●
  how many are still running, and "auto-merge" while GitHub's auto-merge is on. A pull request's number in the chip's panel opens it in the
  pull request view.
- **Right base for local changes:** Changes' Branch mode compares against the pull
  request's base, which in a stack is the branch below, not the trunk; before there is a pull
  request, against the branch below in its stack. Of the base's local branch and the
  remote's, it compares from the nearer merge-base: the branch below is often ahead of what
  was pushed, and the trunk behind what was fetched.
- **The history only through Sync stack:** the app moves along a stack, adds to it and starts
  one, as in [Stacks](#stacks), and rebases and pushes only when asked, through the Sync stack
  command, as in [Commands](#commands). It merges only at the user's word: their switch for
  GitHub's auto-merge, and Merge now when it asks, as in
  [Closing a run once it's merged](#closing-a-run-once-its-merged).
- **Sign-in:** the pull request is looked up through `gh`, so the app stores no tokens. The
  browser keeps its own GitHub session.

### Stacks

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
  [Closing a run once it's merged](#closing-a-run-once-its-merged).
- **The run's actions in a ⋯ menu** at the end of the row, New run and Close run, in place of
  the "+ run" and "close run" there with one run.
- **The pull request view follows the run:** when the run's branch changes, up or down the
  stack or a new branch, from the app or the agent, the view goes to the new
  branch's pull request. Until that's known the page it had stays, and through a rebase too, when
  the run is on no branch, so the view is only empty when there's no pull request.
- **The page doesn't move the run:** going to another pull request of the stack on GitHub's
  page, from its stack menu or Shift+J and Shift+K, only changes the page. The run stays on
  its branch.
- **Needs rebase:** a branch that doesn't hold the tip of the branch below, because the
  branch below moved or was merged, is marked on the run, so its changes aren't mistaken for
  the branch's own. The chip's note starts Sync stack, as in [Commands](#commands).
- **Read from `gh stack`'s own file:** `ridged` reads `.git/gh-stack` in the repository's git
  directory, which lists each stack's trunk and its branches from the bottom, and watches it
  with the branches. It works out "needs rebase" itself with git, rather than running
  `gh stack view --json`, which costs a process and can reach GitHub, on every look. A host
  without `gh stack` has no controls, only Create stack grayed out for a branch in no stack, as
  in [gh on the host](#gh-on-the-host), and a branch in no stack has only Create stack; their
  base is the pull request's or the default branch, as before. A branch added to the stack only on GitHub
  ("Add to stack") reaches the file with `gh stack sync`; until then the pull request's base
  still gives Branch mode the branch below.

### gh on the host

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

### The run follows its agent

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

## Editing

Editing is required for 1.0. The viewer came first and editing is layered on it.

- **A file opens in Files,** in its list of open files, or in a tab of its own when
  asked, with highlighting and line numbers and no wrapping. A file with unsaved edits has a dot
  after its name, and the icon of Files has one while one of its files has. Ctrl+S saves
  (Cmd+S on macOS); Ctrl+Shift+Enter and Ctrl+Alt+Enter are the find bar's replace and
  replace all. A file that isn't UTF-8 opens to view only, as saving it would change its bytes.
- **Save As:** Ctrl+Shift+S (Cmd+Shift+S on macOS) in a file, or "Save as…" in a file tab's
  menu, opens a dialog of a folder on the workspace's host and a name. The folder is listed
  through `ridged`, as the add-workspace dialog's browser lists one, so it's alike on this
  machine, an SSH host and in a container, where the system's save dialog can't see. It starts
  in the file's folder with its name written in. The crumbs and ".." go anywhere on the host, a
  folder clicked goes in, and the folder's files show dimmed, so a clash shows; a click on one
  takes its name. A name may hold folders, made if they aren't there, or be a full path. A name
  that's there turns Save into Replace, with a note saying so, and Replace writes over it as a
  save does, keeping its permissions. The file's tab, or its place in Files, becomes the
  new file, its unsaved edits and undo with it, and the old file stays as last saved; one in
  Files saved outside the worktree moves to a tab of its own.
- **Markdown:** a `.md` file opens rendered, as a page in the browser, with "Source" to see and
  edit its text. The page shows the buffer, unsaved edits included, and takes each change in
  place, so it keeps its scroll position.
  - **Rendering:** GitHub-flavored, by pulldown-cmark in the app: tables, task lists,
    strikethrough, footnotes, and headings with GitHub's ids. Code is highlighted by highlight.js
    and diagrams drawn by mermaid, both bundled in the app and written beside the page.
  - **Untrusted:** raw HTML is cleaned to an allowlist by ammonia, as GitHub does, and the page's
    content security policy runs only the app's scripts. The page shares the profile that holds
    the GitHub sign-in.
  - **Links:** a `#` link scrolls the page; a link to a file in the run opens it in Files; a web
    link opens a page tab in the run.
  - **Images:** relative ones show for workspaces on this machine. On a remote host or in a
    container only web images show, until the page can fetch through `ridged`.
  - **A hidden tab drops its page,** which is made again when shown, as the resource rules ask.
- **Images:** PNG, JPEG, GIF (animated too), WebP, BMP, TIFF, ICO and Netpbm open as a picture
  in place of the editor, drawn by GPUI from the file's bytes, which `ridged` reads, so a remote
  host or a container shows them as this machine does. An SVG opens as a picture of its buffer,
  unsaved edits included, with "Source" to see and edit its text, as markdown has.
  - **Fitted:** scaled down to fit the tab, never up, over a checkerboard where it's
    transparent. The bar gives its size in pixels and bytes.
  - **Zoom:** from 10% to 800%, 100% being its own size, scrolled both ways once it's larger
    than the tab. A picture that only fits below 10% zooms out as far as that.
    - **The bar's chip** says how large it is, `Fit · 32%` or `150%`, and opens a menu: zoom
      out and in, Fit, Actual size, 200% and 400%.
    - **Pinching** on a touchpad, and Ctrl+scroll (Cmd on macOS), zoom to anything between,
      around the point under the fingers or the pointer, which stays where it is while the
      picture has room to scroll there.
    - **Keys:** Ctrl+=, Ctrl+- and Ctrl+0, which fits it, around the middle of the tab.
    - **A click** goes between Fit and its own size, around the point clicked. Dragging does
      nothing.
    - **Kept while the tab is open,** as the file changes and while the tab is hidden, but not
      across a restart: it opens fitted.
    - **An SVG** is soft past 200%, as GPUI draws it once, at twice its size.
  - **Live:** it follows the file on disk. A read names the digest of the picture shown, and
    `ridged` sends the bytes only when they differ, so a change elsewhere in the worktree
    doesn't send the picture again. Up to 32 MiB.
  - **A hidden tab lets its decoded picture go,** decoded again when shown, scrolled where it
    was.
- **PDFs:** a PDF opens as a document in its file tab, in pdf.js, the viewer Ladybird bundles
  (Apache-2.0), with its toolbar: pages, thumbnails and outline, find and zoom. The toolbar is
  light or dark with the app; the document keeps its own colors.
  - **From a copy:** `ridged` reads the file's bytes, as it does an image's, and the app writes
    them to a file in its cache folder that only the user can read, which the viewer loads. So a
    remote host or a container shows it as this machine does. The copy goes when the tab closes,
    or at the next launch if the app was killed. Up to 32 MiB.
  - **Live:** it follows the file on disk, as an image does, and loads again on the same page,
    at the same zoom and place.
  - **To read only:** the viewer's tools for editing, Print, Save and Open are left out, with
    their keys. It works on a copy, so an edit saved there would never reach the file.
  - **Links:** one within the document moves in it; a web link opens a page tab in the run.
  - **A hidden tab drops its viewer,** made again when shown, where it was.
  - **A PDF on the web,** or one the agent opens in its page, shows in that page in the same
    viewer, as Ladybird has it, with every tool.

- **In for 1.0:** typing, undo and redo, find and replace, indentation, save, and syntax
  highlighting while editing.
- **Not in 1.0:** completion, refactoring, debugger, project-wide rename.
- **Agents edit the same files:** this is the case that makes editing here different from a
  normal editor. A clean buffer reloads silently when the file changes on disk. A buffer with
  unsaved edits never gets overwritten; the app shows that the file changed underneath and
  offers a diff against the new contents. The bar says "Changed on disk while you were
  editing", with "Show diff" (yours against the disk's), "Reload", which takes the disk's
  version as edits an undo reverses, and "Keep mine", which saves over it. Ctrl+S is refused
  until one is picked.
- **Unsaved edits outlast a quit,** as in VS Code: kept beside the state file half a second
  after typing stops, and as the app quits, with the file they were made on. Opening the tab
  again brings them back, and if the file changed meanwhile, the bar shows it.
- **Closing loses nothing unasked:** closing a file with unsaved edits asks first, and the
  dialog for closing a run or a workspace names the files whose edits would be lost.
- **A reload applies only what changed:** the app diffs the buffer against the file by lines and
  applies each changed run as an edit, rather than replacing the whole buffer. The syntax tree
  is updated rather than rebuilt, so the colors stay, and the view and cursor stay on the same
  text when lines are added above them.
- **Saves are checked:** the daemon refuses a save if the file changed since it was read, so an
  agent's work is never silently lost. A save names the digest of the bytes it is based on;
  `ridged` writes beside the file and renames over it, keeping its permissions, and through a
  link writes the file linked to. A save that finds its own text already there, as one sent
  again after a reconnect, counts as saved.
- **Language servers get harder:** with editing, hover and jump-to-definition need the buffer
  kept in sync with the server. That stays after 1.0.

### Choosing the editor component

This is an early spike, because the answer decides a large dependency and how much we build.
The aim is to reuse an existing component rather than write an editor. It must:

1. Carry an MIT, Apache-2.0 or similarly permissive license.
2. Work inside GPUI without pulling in the rest of an application.
3. Stay smooth on large files, with tree-sitter highlighting.
4. Provide undo and redo, selection, and find and replace.
5. Let us replace the buffer contents from outside, for the reload-on-change case.
6. Be actively maintained.

The choice is the code editor in gpui-component, through gpui-kit 1.0, which meets all six; see
[the second spike](#the-second-spike). The fallback, had nothing fitted, was our own editor on a
rope data structure.

## Resource rules

The shell itself will be cheap. The real costs are browser pages, language servers and the
agents, so the rules target those:

1. Nothing loads for a run that is not on screen, but for a run set to close when merged,
   whose pull requests are asked about once a minute (see
   [Closing a run once it's merged](#closing-a-run-once-its-merged)).
2. Hidden browser tabs are told they're hidden, and dropped after 30 minutes or when memory
   runs low; they load only once shown.
3. Language servers are opt-in and shut down when idle.
4. File trees and diffs are fetched lazily and virtualized.
5. We measure idle memory and CPU from the first spike onward, and treat regressions as bugs.

## Releases

A tag `v*` builds the releases on GitHub's runners and publishes them with their checksums,
each attested as built by `release.yml` from its tag: Linux x86_64 and aarch64, and macOS on
Apple silicon. The install script checks the attestation when gh is installed.

- **What one holds:** the app, `ridged` for all three platforms, so any of them reaches a host
  of any other, and the Ladybird install, built for a baseline CPU rather than the runner's.
- **Linux:** a tarball of a prefix, `bin/ridge` with `libexec/ridgerunner/` and `share/`. The
  app finds `ridged` and Ladybird from its own path, so it runs wherever it's unpacked.
- **macOS:** `Ridgerunner.app` in a tarball, signed ad hoc, not with a Developer ID, and not
  notarized. A browser marks what it downloads as quarantined, and Gatekeeper then refuses an
  app signed so; curl marks nothing, so the Mac's install is from Terminal. A company's binary
  allowlisting (Santa, or Jamf or CrowdStrike rules) can still block it.
- **Ladybird's install:** a push to master that changes the engine builds it for each platform,
  publishes it to GitHub's container registry and attests it. A release, CI's other runs and
  `build.py` use a published install only if its attestation says master's run of
  `ladybird.yml` built it, and otherwise build their own: a pull request runs the workflow as
  its branch has it, with a token that can push to the registry, so pull requests never
  publish, and nor does a run started by hand on a branch. A tag that finds none verified builds its
  own from the tag and ships it, rather than failing, as the release is built from the tag
  anyway; only master publishes.
- **macOS in CI:** its jobs, the app's build and tests and Ladybird's build, run on pushes to
  master, nightly, and by hand on a branch that changes Mac code, not on every pull request, as
  they're slow. They aren't required checks. The nightly Ladybird job builds only when master has
  published no install for its engine.
- **The browser extension's releases** are its own, as it's versioned apart from the app: a tag
  `extension-v<version>`, which has to be the manifest's version, builds the stores' packages in
  `extension-release.yml` and publishes them as, say, "Browser extension 0.1.0", with checksums and
  attested as the app's are. It's never marked the latest release, which is where the install
  script finds the app. Mozilla's checks have to pass first; the end-to-end check in Chromium
  runs beside it. A pull request has to pass all of these to merge, through the required check
  "Browser extension", which passes at once when the extension isn't changed. Uploading to the
  stores is by hand. The app's releases still carry the extension's folder, for loading unpacked.

## Risks, and the order of work

The three pieces that could change the design come first. Everything after them is
known-quantity work.

| # | Spike | Proves | Main risk |
|---|---|---|---|
| 1 | GPUI window with a libghostty-vt terminal running a coding agent | The terminal is good enough to live in | Our renderer: font shaping, wide characters, emoji, input methods, images |
| 2 | Open, highlight and edit a large file in a candidate editor component | We can reuse an editor under a permissive license | Nothing fits, and we write our own |
| 3 | A run's pull request, signed in, as a Ladybird tab, Linux then macOS; the agent driving a tab | The browser is viable on both platforms, and the agent can use it | Alpha engine, no stable embedding API, roughly an hour to build, macOS path untested by zgx; WebDriver with our embedding |
| 4 | `ridged` over SSH and container stdio: file tree, git status, one PTY | Remote workspaces feel local | Latency and reconnect behavior |
| 5 | Open a devcontainer project in a new worktree and run an agent inside it | The main container case works end to end | Git resolving the worktree inside the container |
| 6 | Changes view with the three modes and the "changed only" filter | The core review loop | Large repositories |
| 7 | Markdown view; workspace tabs, the run strip and the agent sidebar; adding workspaces and starting runs; restoring after a restart | The app is usable day to day | — |
| 8 | Full editing, with reload and conflict handling | 1.0 | Agents changing files mid-edit |

From the seventh on the work is the app itself, not a spike to throw away: a Cargo workspace
in `crates/`, with `proto`, `daemon` (`ridged`), `term`, `browser` and `app` (the `ridge`
command), grown from the fourth spike's daemon and link, the first's terminal and the third's
browser. The seventh goes in slices,
each usable: the window, with workspace tabs, the run strip, the agent sidebar and themes;
then adding workspaces and starting runs, with run states and the overview; then the changes
view, files and markdown; then getting your attention, and restoring after a restart. After
editing and settings, the browser comes into the app in slices: page tabs and the run's pull
request; then markdown through Ladybird; then the agent's browser tools, which complete the
browser.

Beyond the spikes:

- **Ladybird gets no security updates by itself.** The install is pinned to one release,
  2026.51.1, a pre-alpha engine, and moves only when someone changes `RELEASE` and `COMMIT` in
  `build.py`, which costs a build of an hour or two and fixes for LibWebView's changes. The
  browser tabs sign in to GitHub and load whatever pages a run opens, so a hole fixed upstream
  stays open in Ridgerunner until the next move, and a release ships whichever engine was
  pinned when it was tagged.

After 1.0:

- Hover docs and jump-to-definition, through language servers run by the daemon.
- Port forwarding, for remote previews.
- **To try: a native agent, without writing an agent harness.** oh-my-pi (`omp`), a fork of pi,
  is built to be embedded: an RPC mode over stdio, JSON lines of commands and events, for custom
  interfaces. The app would draw omp itself in GPUI, rather than in a terminal: replies as
  rendered markdown, edits in the diff view, each tool call linked to its file or browser tab,
  extensions' dialogs as real buttons, and the agent's state known for certain. omp only, as one
  protocol is a bounded amount of work; Claude Code and other agents stay in a terminal. Checked
  against pi 1.8.0's RPC docs, not omp's yet.
- Whatever the first weeks of daily use show is missing.

### The first spike

A GPUI window with one libghostty-vt terminal, running a coding agent on this machine. It was a
project of its own, and throwaway, as the spikes after it: the aim is an answer, not code to
keep, so what they found is here and their code isn't.

It answers the question once a coding agent can be used in it for real work. Where it stands, on 2026-12-18:

- **Drawing: correct.** Colors, every text style, wide characters, combining marks and emoji,
  skin tones, flags and joined emoji included. The emoji need libghostty's grapheme clustering
  (mode 2027) turned on, as Ghostty turns it on.
- **Keys and paste: correct.** Checked byte by byte in the legacy encoding and in the Kitty
  keyboard protocol, which agents use.
- **Resizing, scrollback, selection and copy: correct,** the scrollback and selection checked by
  hand.
- **Measured:**
  - No CPU at idle.
  - About 100 MiB resident, against foot's 22 MiB. Most of it is GPUI's thread pool and graphics
    stack, paid once per app, not per terminal.
  - Keypress to finished frame: median 2.3 ms, or 4.2 ms in Claude Code.
  - Throughput within about 15% of foot.
- **Still open:** longer real work with an agent in it, mouse reporting, input methods, and
  drawing Kitty images.

What it learned about building the terminal:

- **libghostty-vt** is at 1.1.0 (tag `vt-1.1.0`), and building it needs Zig 0.17.
- **The Rust bindings** are uzaaft/libghostty-rs. Their crates.io release still pins a Ghostty
  commit from before 1.0, so the spike uses their git repository, where building from source
  needs the `vendored` feature.
- **A slow-build trap:** the bindings build the library in Zig's Debug mode whenever the Cargo
  profile has debug info, and that is thousands of times slower. A release profile has no debug
  info, or sets `LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseFast`.
- **GPUI 0.3** from crates.io needs Rust 1.100. Its `force_width` snaps a row's glyphs to the
  cell grid; a wide character needs a shaped line of its own.
- **The bindings' `ghostling_rs` example** is the working reference, in Rust, MIT or Apache-2.0.
- **Zed's terminal** stays unread: it is GPL, and the spike needed nothing from it.

Pointers, not yet read: [lib.ghostty.org](https://lib.ghostty.org),
[the 1.0 announcement](https://mitchellh.com/writing/libghostty-1-0) and
[awesome-libghostty](https://github.com/Uzaaft/awesome-libghostty).

### The second spike

Open, highlight and edit a large file in the code editor from gpui-component. On 2026-12-18:

- **The six criteria: all met.**
  - License: Apache-2.0, and every crate under it is permissive.
  - On its own in GPUI: it runs on GPUI 0.3.0, the version the terminal uses. It brings no
    application with it, but it does bring the rest of the component library.
  - Large files: smooth up to a million lines, with tree-sitter highlighting.
  - Editing: undo and redo, selection, find and replace.
  - Contents replaced from outside: either whole or one range at a time.
  - Maintenance: a release every week, with 1.0.0 out on 14 December.
- **Measured, on 200,000 lines (7 MB):**
  - The first highlighted frame 150 ms after launch.
  - Keypress to frame: median 2–5 ms.
  - Replace all of 8,257 matches: 130 ms.
  - Reloading an agent's change: 15–45 ms, the diff included.
  - On 1,000,000 lines, typing stays at a median under 4 ms.
- **Idle:** 0.1% CPU unfocused. Focused, the blinking cursor costs about 0.5%.
- **Weak spots:**
  - **Very long lines:** opening a file and each edit on a long line cost about 0.5 ms per KB
    of that line. A 5 MB line of JSON takes 2.7 s to open and 2.6 s per keystroke. Minified
    bundles and generated files have lines like that.
  - **Highlighting memory:** about 36 bytes per byte of file. That is 40 MiB for a 1 MB file,
    but 1.4 GiB for a 32 MB one.
  - **Size:** the binary is 93 MiB, against the terminal spike's 30. About half of it is the 36
    tree-sitter grammars.
- **Still open:** the mouse, trackpad and input methods by hand, and how to handle very long
  lines and very large files. Both need research before a decision, and long lines matter more:
  they freeze the app, where a large file only costs memory. VS Code is the place to start,
  since it skips highlighting on long lines and has other tricks for them.

What it learned about using the editor:

- **Reload by applying what changed.** Replacing the whole buffer drops the syntax tree and the
  undo history. The colors of a large file then go until it is parsed again, which is 0.7 s for
  7 MB, and the view stays on the same line numbers rather than the same text. Applying a line
  diff as edits avoids both. Each changed run of lines is then a separate step in the undo
  history, since a batch of edits isn't public.
- **A save check needs two file states:** the one the buffer is based on, and the latest one
  seen on disk. The spike's first version kept one, and a save overwrote an agent's change.
- **The replace bar's buttons have no keys.** The component exports `ReplaceNext` and
  `ReplaceAll` actions for the app to bind.
- **gpui-kit's driver** sends keys and text to the real window from a script, which may suit the
  app's own checks. In 1.0.0 it runs only in builds with debug assertions, and on Linux it can't
  take screenshots with GPUI 0.3.0.

### The third spike

A run's pull request, signed in, as a Ladybird page in a GPUI window, and the agent driving a
page. On 2026-12-18, on Linux only; macOS is skipped, to be tried later on a Mac.

- **The engine:** zgx's host process and build script, copied, with Ladybird built unmodified:
  first at 2026.47.8, the release zgx pins, then at 2026.51.1, the latest. About an hour to
  build the first time. The script needed small fixes on this machine, for a system library and
  Ladybird's Rust, so the build is fragile to the machine it runs on. Moving to 2026.51.1 took
  about two hours, most of it building.
- **Pages:** GitHub draws correctly and sharply at the display's scale. Keys, the clipboard both
  ways, the mouse and the wheel all work.
- **Signed in:** signing in to GitHub works in the embedded view, with an authenticator code or
  a passkey, and the session survives a restart, kept in the page's profile. A pull request's
  Files changed page works, with Submit review.
- **Passkeys:** they work on 2026.51.1; 2026.47.8 had no WebAuthn. Ladybird asks the embedder to
  draw every passkey prompt, which zgx's host didn't, so the spike added them to its protocol and
  draws a plain prompt over the page.
- **The agent:** Ladybird's WebDriver works with the embedding unchanged. A shim stands in for
  the browser WebDriver starts and hands the session to the app, which opens a window for it.
  Loading pages, finding elements, typing, clicking, running scripts and screenshots all work,
  most in a few milliseconds, and WebDriver BiDi reads the console. WebDriver's pages get a
  temporary profile, so the agent has no GitHub session.
- **Measured:**
  - Memory: 218 MiB for a blank page, all processes; 550 MiB for a large public pull request;
    710 MiB for one of the user's, signed in.
  - Idle CPU: under 0.1% of a core for a blank page and the public pull request, but 7–9% for the
    signed-in one, nearly all in Ladybird's WebContent, running GitHub's scripts.
  - Input to the next frame: median 10.7 ms. Copying a whole 1250×950 frame: 0.58 ms.
- **Still open:** macOS, uploading only the changed part of a frame, and why a signed-in GitHub
  page stays busy.

### The fourth spike

`ridged` over SSH and container stdio, with a file tree, git status and one terminal in a GPUI
window. On 2026-12-18, on
Linux, over SSH to this machine, directly and through a proxy adding a 50 ms round trip, and in
Alpine containers under Docker and Podman, directly and behind SSH.

- **It feels local:** typing in the terminal at a 50 ms round trip felt fine, with a shell and
  Claude Code. The tree and git status follow changes made anywhere.
- **Every request costs one round trip:** a key's echo, a listing and git status each took the
  round trip plus the work, 52 ms at 50 ms; under a millisecond locally and in containers.
- **Connecting costs the SSH handshake:** about 500 ms at a 50 ms round trip, ten round trips.
  A container hop adds about 100 ms. Copying the 1 MB static binary costs one more connection.
- **A dropped link loses nothing:** cut, it was noticed at once; stalled, in 3 s by the app's
  ping. Either way the app was back in about 550 ms once the network was, with the same server,
  the same shell, and nothing it printed meanwhile lost. Claude Code kept running through it.
- **Containers just work:** the musl binary ran unchanged in Alpine, and the server outlives
  each `docker exec` or `podman exec`, ending only with the container.
- **Still open:** drawing a session's screen on attach from more than its last 1 MiB of output,
  and what an upgrade does to the old build's server and its terminals.

### The fifth spike

A devcontainer project in a new worktree, with a container of its own, and Claude Code inside.
On 2026-12-18, on Linux, with rootful Docker and rootless Podman, and the `devcontainer` CLI 0.93.0.

- **It works end to end:** Claude Code, in the run's terminal inside the container, changed a
  file and committed. On the host the commit was on the run's branch, and the repository was
  intact and still the user's.
- **Git resolves the worktree** with the main repository's git directory mounted at its host
  path, on images with old git and new. The CLI's own option breaks the repository for git
  before 2.48, which the official language images have.
- **Three ways to break the shared repository,** each now avoided: an unlocked worktree pruned
  from another container; a root user under rootful Docker writing root-owned files; and the
  CLI's relative worktrees.
- **Fast once built:** a new worktree's container in 3 s, 48 s the first time while the image
  and features build; a stopped one back in 0.5 s.
- **Still open:** pushing from inside a container, through the forwarded SSH agent.

### The sixth spike

The changes view's three modes and the "changed only" filter. On 2026-12-18, on Linux, with
git 2.56.1, in a worktree of a Linux clone of 97,401 files, left as an agent leaves a run.

- **Large repositories are fine:** a mode's changes and the whole tree in about 80 ms on Linux;
  a file's diff in about 13 ms, 38 ms for 67,292 lines.
- **The floor is the untracked files:** listing them walks the worktree, 65 to 75 ms on Linux in
  every mode. The untracked cache didn't help. Running the three git commands at once rather than
  in turn took Branch mode from 164 ms to 82.
- **A far base costs the merge-base:** two years of Linux behind took 1.6 s without a
  commit-graph and 98 ms with one. A run's branch is usually near its base: 50 commits back
  took 55 ms without one.
- **The window keeps up:** both lists draw only the rows on screen, so 70,399 changed files and
  a 67,292-line diff scroll like a few.
- **Still open:** how long to wait after the watcher's events before looking again.

## Open questions

1. **Ladybird on macOS too, or the system webview there?** Ladybird is the engine on Linux,
   since it is the only way to make a page a tab in a GPUI window under Wayland. On macOS the
   system webview can also be a tab, with less risk but a second engine to support. The browser
   spike decides: Ladybird on both if its macOS path works, the system webview on macOS if not.
   The spike skipped macOS, to be tried later on a Mac. The user chose to try Ladybird there
   first. It now builds for macOS on Apple silicon in CI, host included, and the
   release carries it; whether it runs, draws a page and signs in to GitHub is to be checked on
   a Mac (`docs/to-check.md`).

2. **A scrollbar on the terminals?** Everything else that scrolls has one. A terminal's
   scrollback is scrolled by libghostty rather than by GPUI, so it would need its own handle
   for gpui-kit's scrollbar, reading and moving libghostty's viewport.

GitHub sign-in, once an open question here, works in the embedded view, with an authenticator
code or a passkey: see [the third spike](#the-third-spike).

## Names

| Thing | Name |
|---|---|
| Project and crate | `ridgerunner` |
| App command | `ridge` |
| Daemon | `ridged` |
| The view of a run's tabs | Bench |

The existing `ridge` crate on crates.io does not get in the way: it is a parked placeholder with
one 908-byte version from January 2021, a library only, with no command and no repository.
`rr` is avoided as a short form because it is Mozilla's debugger.

## To verify

- How VS Code and other editors keep very long lines usable: what they stop highlighting,
  drawing or measuring past a length, and which of that could fit gpui-component's editor,
  either as settings it already has or as changes upstream. Then the same for very large files.
- The name is free on GitHub. On crates.io, `ridgerunner` is free; only `ridge` and `ridge-core`
  exist (checked 2026-12-18). A web search found no dev tool called Ridgerunner. RidgeRun is an
  unrelated embedded-Linux company.
- Forwarding the SSH agent into a container on an SSH host: it needs `ssh -A` to that host
  first. Untried; on this machine, the socket is mounted and `SSH_AUTH_SOCK` set.
- Who draws the JetBrains terminal. Their post announcing the move to Ghostty could not be
  fetched, so the claim that they render it themselves is inferred from the library having no renderer.
- What a full scrollback costs in memory per terminal, to set its default. Not yet measured.
- The browser spike on macOS, on a Mac: building zgx's host there, and a page and WebDriver
  working in it.
- How to upload only the changed part of a page's frame to the GPU from GPUI, which 0.3 doesn't
  offer for images.
- Why a signed-in GitHub page keeps Ladybird's WebContent at about 5% of a core when idle, and
  whether Ladybird slows the timers of a page that isn't shown.
- Whether libghostty's snapshots can save a terminal's scrollback and restore it after a restart.
- How `ridged` should give a session's screen on attach. It replays the last 1 MiB of output,
  which loses a full-screen program's setup from before that. A libghostty terminal in `ridged`
  could send the screen's state instead; libghostty's snapshots are the same question.
- What happens to terminals when the app is upgraded: each build of `ridged` runs its own server,
  so a new build starts without the old one's terminals, and the old server keeps running.
- Whether `ridged` survives the SSH session on a host with logind's `KillUserProcesses=yes`, and
  if not, whether `systemd-run --user` or lingering is the way round it.
- How long Files and Changes should wait after the watcher's events before looking again, so it
  keeps up with an agent writing many files without looking again for each one.
- How `gh stack`'s file marks a branch once its pull request is merged and synced, and whether
  the place in the stack should then leave it out, as GitHub's "1/2" may. A merged branch
  that's been deleted here is left out already.
- Whether `CwdChanged` fires when Claude Code moves itself into a worktree it makes (its
  `--worktree`), as well as after a `cd`.
- Whether the app should keep an SSH ControlMaster of its own. It halved reconnects in the
  spike when only the client end died, but a stale master after a network change hangs new
  connections until its keepalives give up.

## Decisions so far

| Date | Decision |
|---|---|
| 2026-12-18 | Targets are Linux and macOS; Windows is maybe later |
| 2026-12-18 | Terminal engine is libghostty-vt |
| 2026-12-18 | Browser engine is Ladybird, behind an interface that allows a fallback |
| 2026-12-18 | UI toolkit is GPUI, in Rust |
| 2026-12-18 | Remote access goes through our own daemon over stdio |
| 2026-12-18 | The project is called Ridgerunner |
| 2026-12-18 | Editing is required for 1.0 |
| 2026-12-18 | Devcontainers are the main container case; plain containers are also supported |
| 2026-12-18 | The app is a desktop GUI with a deliberately small feature set |
| 2026-12-18 | No vim keys or modal editing |
| 2026-12-18 | Out of scope: automations, cloud machines, phone remote control, checkpoints, notes |
| 2026-12-18 | One container per worktree; SSH is the fallback for anything containers do not cover |
| 2026-12-18 | Crate is `ridgerunner`, app command is `ridge`, daemon is `ridged` |
| 2026-12-18 | Pull requests are reviewed on GitHub's own page in a browser tab; no native review threads |
| 2026-12-18 | A browser tab is one page among the workspace's tabs, with no tabs inside it |
| 2026-12-18 | Reviewing other people's pull requests is out of scope |
| 2026-12-18 | The whole app in Tauri is ruled out; Ladybird is the browser engine on Linux |
| 2026-12-18 | MIT is the preferred license; Zed's GPL editor crate is ruled out |
| 2026-12-18 | Choosing an editor component is an early spike, second in the order of work |
| 2026-12-18 | Terminals have search, on Ctrl+Shift+F rather than Ctrl+F |
| 2026-12-18 | The scrollback size is a setting |
| 2026-12-18 | Trackpad scrolling moves three lines of scrollback per line of movement |
| 2026-12-18 | Workspaces are called trails |
| 2026-12-18 | A new trail opens a folder or container as it is, or a new worktree from it; plain containers only open as they are |
| 2026-12-18 | One agent per trail, for now: the first tab, and a collapsible sidebar on every other tab |
| 2026-12-18 | The agent can drive its trail's browser tabs through tools the app provides, in a profile without the user's GitHub sign-in |
| 2026-12-18 | A restart reopens trails, tabs and agent conversations as they were |
| 2026-12-18 | The code editor is gpui-component's, through gpui-kit 1.0 |
| 2026-12-18 | A change on disk reaches a clean buffer as edits from a line diff, not as a whole-buffer replace |
| 2026-12-18 | The browser spike runs on Linux only; macOS is tried later on a Mac |
| 2026-12-18 | The agent drives its browser tabs through Ladybird's own WebDriver, in a host of its own that a shim hands to the app |
| 2026-12-18 | The app builds against Ladybird's latest release, and moves to each new one |
| 2026-12-18 | The app draws Ladybird's passkey prompts; Ladybird keeps the passkeys |
| 2026-12-18 | `ridged` is a server, one per user and build, that outlives connections; the app's command only bridges stdio to it |
| 2026-12-18 | `ridged` watches only what git doesn't ignore, and the git directory |
| 2026-12-18 | The app notices a dead link by its own ping: every second, given up after 3 s |
| 2026-12-18 | Git in a container reaches the main repository through its git directory mounted at the host path, not the CLI's relative worktrees |
| 2026-12-18 | The app makes worktrees locked, so git in another trail's container never prunes them |
| 2026-12-18 | The app runs `ridged` in a devcontainer as its `remoteUser`, through `docker exec -u` |
| 2026-12-18 | Under rootful Docker, the app refuses a devcontainer that would write the shared repository as root |
| 2026-12-18 | A trail's container runs while the trail is open; idle containers are neither paused nor stopped, for now |
| 2026-12-18 | Containers push through the host's SSH agent, forwarded, by default; sharing the `gh` sign-in is the other option |
| 2026-12-18 | Sharing Claude Code's sign-in with a container is asked, yes or no, with "remember this decision", and is a setting |
| 2026-12-18 | `ridged` builds and keeps the changes view's tree; the app gets the changed paths, and a folder's children as it opens |
| 2026-12-19 | Trails are replaced by workspaces and runs: a workspace is a host and a path, a run an agent in its checkout or a new worktree |
| 2026-12-19 | Workspaces are tabs in the title bar, each with a count of runs that need you; an overview of every run is the first tab |
| 2026-12-19 | A workspace's runs are a strip under its tab, hidden when it has one run |
| 2026-12-19 | The agent is a collapsible sidebar on every tab, not a tab of its own |
| 2026-12-19 | Run states are still dots: needs you, working, done until looked at, and idle; no spinner, no failed state |
| 2026-12-19 | A run starts from a dialog in its workspace: setup, then credentials when it gets a new container |
| 2026-12-19 | A new container's credentials are asked on the new run's second page, from defaults in settings, with no "remember this decision" |
| 2026-12-19 | Adding a workspace is one field for the place; the app finds a devcontainer or a container from what is there |
| 2026-12-19 | Runs that need you are a queue: "N need you ›" in the title bar and Ctrl+Shift+J go to the next |
| 2026-12-19 | A run that needs you sends a system notification only when the window is behind; a finished run never does |
| 2026-12-19 | Sounds as in Herdr, one for needs you and one for done, none for the run on screen, with a setting to turn them off |
| 2026-12-19 | A light and a dark theme, following the system's setting, with a setting to choose one instead |
| 2026-12-19 | The seventh spike starts the app itself, a Cargo workspace in `crates/`, grown from the spikes' code |
| 2026-12-19 | A terminal session runs its command through the user's login shell, for the PATH and environment a login gives |
| 2026-12-19 | Run states come from Claude Code's hooks, passed with `--settings` and reported through `ridged hook`; `ridged` keeps them |
| 2026-12-19 | A new run starts from the strip's "+", or "+ run" beside the run's tabs when there is no strip, or Ctrl+Shift+N |
| 2026-12-19 | Workspaces, runs and recent places live in a state file; a run's id names its sessions, so a launch reattaches |
| 2026-12-19 | The SSH agent goes into a container as a mounted socket; the `gh` sign-in as `GH_TOKEN` with a git credential helper, never stored |
| 2026-12-19 | A container run's container is brought up again at each launch; only the second page's answers are saved |
| 2026-12-19 | Checkout runs in a devcontainer workspace share the checkout's container, with the default answers |
| 2026-12-19 | Closing a run asks whether to keep or remove its worktree, with its uncommitted changes shown and a box to remember the answer; a remembered removal still asks for a worktree with changes |
| 2026-12-19 | The changes view is the run's first tab, its tree beside the diff, as in the mockups; git for it runs on the workspace's host |
| 2026-12-19 | Settings are one dialog, on Ctrl+, and a gear in the title bar, applied at once; scrollback is a choice of four sizes |
| 2026-12-19 | Unsaved edits are kept across a quit or a restart, and come back over the file they were made on |
| 2026-12-19 | Editing: a buffer with edits shows a file changed on disk in a bar, with its diff, Reload and Keep mine; `ridged` checks each save against the digest it is based on |
| 2026-12-19 | A launch only attaches to the sessions `ridged` kept; a run's lost sessions start when it is first shown, its agent resuming the conversation its hooks last reported |
| 2026-12-19 | Markdown renders natively, in gpui-component, until the browser host is in the app; then Ladybird, as decided |
| 2026-12-19 | Files open read-only in a tab of their run, in gpui-component's editor, until editing comes with the eighth step |
| 2026-12-19 | Browser pages share one Ladybird host, started with the first page, with one profile in the app's data folder |
| 2026-12-19 | A run's pull request is looked up through `gh pr view` when the run is shown, at most once a minute |
| 2026-12-19 | Pages are told light or dark through Ladybird's own appearance setting, by a message added to the host |
| 2026-12-19 | Branch mode compares with the base of the run's open pull request when there is one, else the default branch |
| 2026-12-19 | Markdown renders in Ladybird: pulldown-cmark to HTML, cleaned by ammonia, with mermaid and highlight.js bundled; relative images only on this machine for now |
| 2026-12-19 | The agent's browser tools are an MCP server in `ridged` (`ridged mcp`), relayed through the server to the app, so agents on any host get them. Rejected: an MCP server in the app on localhost, out of reach of remote and container runs until port forwarding |
| 2026-12-19 | WebDriver and its shim are built into the Ladybird install with the host; the shim is a small C++ program, not the spike's Python |
| 2026-12-19 | The agent's page is a tab of its run, kept while hidden and not restored; closing it ends its WebDriver session |
| 2026-12-19 | Containers share one Claude Code sign-in, in a volume, not the host's: copying its credentials is discouraged, and macOS keeps them in the Keychain. Rejected: a `setup-token` token kept by the app |
| 2026-12-19 | Themes come in pairs of a dark and a light one, named for the mountains of North Carolina, with a high-contrast pair: twelve in all, in place of one light and one dark |
| 2026-12-19 | The app's look is in `identity/`: two R's back to back on the Blue Ridge's morning ridges for the icon, the same in a trail shield for the badge, a wordmark ending in a blaze-orange cursor |
| 2026-12-19 | National Park for headings, Atkinson Hyperlegible Next for the interface, JetBrains Mono for terminals and code |
| 2026-12-19 | The settings offer the themes as a pair, beside System, Light or Dark. Rejected: one list of the twelve, which would end following the system |
| 2026-12-19 | The fonts are bundled with the app, so it looks the same with nothing installed. Rejected: using them only where they are installed |
| 2026-12-19 | The themes have a tab of their own in the settings: the twelve in a grid two wide, each shown by drawing the app's parts in its colors, with its name, and clicking one changes the app's theme. In place of the row of six pairs |
| 2026-12-19 | No System, Light or Dark choice in the settings: the app follows the system until a theme is clicked, and a Reset button, whose place is kept while it's hidden, goes back to following it. The settings' tabs are one size, and the themes' grid has a scrollbar |
| 2026-12-19 | Reset goes back to Dark and Light, as the system's set, not to the pair of the theme last clicked |
| 2026-12-19 | Terminals fall back to a bundled Symbols Nerd Font Mono for icons, so a prompt's icons show with nothing installed and with any `RIDGE_FONT`. Rejected: bundling JetBrains Mono's Nerd Font build, three times the size, in place of the identity's JetBrains Mono |
| 2026-12-19 | A run's tabs close from a × on each, and rename from a double click; a right click opens a menu with both. A name given is kept with the layout |
| 2026-12-19 | The changes tab is the files tab: its tree shows Changes or All files, and a changed file is its diff, or itself with its changed lines in the gutter. Picked from mockups over a separate files tab, a folder column beside every tab, and going to files by name only |
| 2026-12-19 | Files open inside the files tab, in a list under its tree; a file gets a tab of its own only when asked, from its right-click menu. Rejected: a tab for each file opened, and a second row of tabs for open files |
| 2026-12-19 | The three modes are under the files tab's tree header, beside Changes and All files, as they decide what's badged in both. In place of a bar over the whole tab. Rejected: showing them in Changes only |
| 2026-12-19 | The agent sidebar, the files tab's tree and its list of open files are resized by dragging their edges |
| 2026-12-19 | Adding a workspace is a dialog in steps: Local, Remote or Container, then the SSH host or running container, then its folder, typed or browsed for, and a Create button. In place of one field for a typed place |
| 2026-12-19 | Browsing for a local folder uses the system's folder picker; only an SSH host's or a container's folders, which it can't see, are browsed in the app, in a popup over the dialog. Rejected: the app's own browser for every kind |
| 2026-12-19 | A new run opens on its files tab with no shell, in place of a first shell shown |
| 2026-12-19 | A hidden page tab stays loaded, told it's hidden, in place of being dropped and reloaded on return, which lost its scroll, form input and script state each time |
| 2026-12-19 | A hidden page is dropped after 30 minutes hidden, or the longest hidden first when under a tenth of memory is available; never the page last shown or one typed into. As Chrome and Firefox drop unused tabs |
| 2026-12-19 | A run's tabs, but the files tab, reorder by dragging one onto another |
| 2026-12-19 | The agent sidebar widens to fill the run, hiding the tabs: its header's ⇤ and ⇥ step between collapsed, the sidebar and wide |
| 2026-12-19 | A run's tabs that don't fit scroll sideways, the one shown kept in view, in place of every tab shrinking until its title was a letter. Rejected: a second row of tabs, and a menu of the tabs hidden |
| 2026-12-19 | Tabs out of sight show by a thin scrollbar along the row's bottom while the mouse is over it, as VS Code's, its thumb draggable. Rejected after trying: fading the row out at an end with tabs past it. A tab dragged within 48 pixels of an end, or past it, scrolls the row, faster nearer the end |
| 2026-12-19 | The app's text fields (a tab's name, the new branch, the SSH host, the folder and the browser's filter) are gpui-component's single-line input, for selection, the clipboard, undo and input methods, in place of fields drawn by hand. Its cursor is a blaze-orange bar, the editor's with it, in place of the half-cell block |
| 2026-12-19 | A folder's branch is asked again when its `HEAD` changes, and its pull request with it, rather than once a minute; the branch had been asked only when the run opened |
| 2026-12-19 | Files have VS Code's sticky lines, up to five, from the editor's fold ranges, as gpui-component's editor has none; a diff pins its current hunk's line. Breadcrumbs, the other part of VS Code's header, left out |
| 2026-12-19 | A run is one stack: its worktree walks the stack, checking out the branch above or below in place. Rejected: a run for each branch of a stack |
| 2026-12-19 | The app moves a run up and down its stack and adds a branch on top, through `gh stack`, and the agent can do the same and make new stacks in its terminal, the app following. In place of the app keeping its hands off the branches; it still never rebases, restacks or merges |
| 2026-12-19 | A run's pull request tab follows the run up and down its stack; moving along the stack on GitHub's page doesn't move the run |
| 2026-12-19 | A run's branch, place in its stack and pull request are one chip at the end of its tab row, opening a panel after GitHub's stack panel; its actions go in a ⋯ menu. Picked from mockups over the stack as a path on a line of its own, a status bar, and everything on the tab row |
| 2026-12-19 | A missing `gh`, a signed-out `gh` and a missing `gh stack` are said on the run's chip and in its panel, only where they matter; a missing `gh` or `gh stack` has Fix with AI, which asks the run's agent to install it |
| 2026-12-19 | A run follows the worktree its agent is working in, when that's one worktree; subagents and edits across many worktrees don't move it |
| 2026-12-19 | Before a pull request, Branch mode compares with the branch below in its stack; a branch that needs rebasing on the one below is marked on the run, with its place in the stack |
| 2026-12-19 | A workspace's tab, and the overview's, show a blue dot while any of its runs is working, so whether agents are running shows from the title bar; it had shown only runs that need you or finished. A workspace's × moves to its tab's right edge, from beside its name, to be harder to click by mistake |
| 2026-12-19 | A branch in no stack has Create stack in the chip's panel, starting a stack with the branch at the bottom and a new one on top (`gh stack init`), named apart from Add to stack. A stack had been started only by the agent in its terminal, so a run couldn't make its first stacked branch from the panel |
| 2026-12-19 | The agent can see its run through tools in `ridged mcp`: `run`, `viewing`, `terminal` and `page`, which reads any of the run's browser tabs, the pull request's among them, without clicking or typing there. Rejected: a summary of the run added to every prompt, which adds context the user didn't ask for |
| 2026-12-19 | The agent can start a run in its workspace, a new worktree on a branch with a first prompt for its agent, through `start_run` in `ridged mcp`. The run doesn't take the screen; Claude Code's permission prompt is the only confirmation; a devcontainer workspace's new container takes the settings' defaults; a plain container's workspace refuses. Left out: closing runs and driving another run's agent |
| 2026-12-19 | The state file is written half a second after any change, and when the window closes or the app quits, in place of after some actions and when the window lost focus, which missed closing and opening shells and the files tab. A logout's SIGTERM skips gpui's quit handlers, so the save after each change is what covers it |
| 2026-12-19 | A state file that doesn't read is moved aside as `state.json.bad-<time>`, in place of being written over by the launch's save. A saved workspace that doesn't read, or whose target doesn't, is kept in the file as it was, in place of being dropped. The fields that say what a workspace or a run is have no default, so a renamed one fails to read and is kept, where a default would read it as empty and lose it |
| 2026-12-19 | Each run's agent page has a WebDriver of its own, ended with its tab, in place of one WebDriver for every run: Ladybird's WebDriver holds one session at a time, so a second run's agent was refused with "There is already an active HTTP session" |
| 2026-12-19 | The agent's page is restored after a restart, as a tab with its address, loaded when shown or at the agent's next call, in place of being dropped; a restart is to lose as little as it can |
| 2026-12-19 | Page tabs have a bar after VS Code's integrated browser: back, forward, reload or stop, the address, the zoom and forced size as chips, the agent toggle and a ⋯ menu with find, zoom, a reload without the cache, copying the address and opening in the system's browser. Picked from mockups over everything on the bar |
| 2026-12-19 | A page can be forced to a phone's, a tablet's, a laptop's or a desktop's size, or one typed, drawn smaller to fit its tab; only the size changes, not the user agent or touch |
| 2026-12-19 | The user can hand any of the run's pages to the agent, the pull request's among them, by a toggle on its bar; the agent clicks and types there with the user's sign-ins. In place of the agent acting only in its own page. Rejected: the agent driving any page unasked, and sending the page's address to the agent's own page, which has none of its sign-in or state |
| 2026-12-19 | A handed-over page shows it by the lit toggle, a mark on its tab and an accent edge round the page. Rejected after a mockup: a strip under the bar saying so |
| 2026-12-19 | The run's "+" opens a menu of Shell and Page, so a page can be opened by its address; Page is Ctrl+Shift+B, as Ctrl+Shift+N starts a run |
| 2026-12-19 | A page tab keeps its address, scroll, zoom, size and agent toggle across a restart, not its back and forward history |
| 2026-12-19 | The agent can force a page's size, with a `size` tool, in its own page or one handed to it, as the user's size button does; it had no way to see a page at a phone's or tablet's size |
| 2026-12-20 | A click in the page takes find's highlights away and leaves its box open, as Ladybird's own browser does. Rejected: closing the box with them, or finding again after each click, which would clear the click's selection and move the page |
| 2026-12-20 | Images and SVGs open as pictures in their file tab, drawn by GPUI from bytes `ridged` reads; an SVG has "Source" for its text, as markdown has |
| 2026-12-20 | Paths and addresses in a terminal's text open: a file of the run's worktree in the files tab, any other file, an image or an HTML page in a new tab of the run |
| 2026-12-20 | An image Ctrl+clicked in a terminal opens in its file tab, the files tab's in the worktree, now that a file tab shows pictures from any host. Replaces its page tab, which only showed on this machine |
| 2026-12-20 | A Ctrl+click on a path that names no file says so in a note by the pointer, which fades after two seconds. Picked from mockups over the note in the terminal's corner. Rejected: marking every word that looks like a path on hover, which marks branch names and versions, and the window's notice bar, too heavy for a missed click |
| 2026-12-20 | GitHub Copilot's CLI is a second agent beside Claude Code. The default is asked at the first launch and kept in settings; the new-run dialog picks it per run; the agent's bar switches a run's agent, which ends its conversation, as there's no handoff. Each agent shows its mark, and one a host doesn't have is grayed out |
| 2026-12-20 | New shells start in the run's worktree once it has moved, and the agent's terminal where the run began, as only the agent's conversation is kept by its folder; a container run's shells stay where it began. Reverses: all of a run's terminals starting where it began |
| 2026-12-20 | A shell left behind in the worktree it belongs to, the one it started in or last followed to, gets a bar with Follow, which types the `cd`, and ×, which hides it until the run moves again; only while the shell is at its prompt there, so not after the user's own `cd` elsewhere or while a program runs, and not in a container |
| 2026-12-20 | A shell at its prompt in a removed folder of the worktree it belongs to gets the left-behind bar too, saying its folder was removed, with the same Follow and ×; it was the most stranded shell and had no bar, as git can't place a removed folder |
| 2026-12-20 | The agent can close any run of its workspace, its own among them, through `close_run` in `ridged mcp`, removing its worktree and deleting its local branch if asked, with a `runs` tool to list them. Claude Code's permission prompt is the user's approval, as for `start_run`. In place of closing runs being left out. Rejected: the app asking again in a dialog of its own |
| 2026-12-20 | Closing a run can delete the local branch of a worktree it removes, from the close dialog or through `close_run`. A branch merged into the trunk, or by a merged pull request, goes freely; one that isn't goes only when forced: "Delete them anyway" in the dialog, `force` for the agent. Remove + branch joins the remembered answers. Rejected: always deleting with `git branch -D` |
| 2026-12-20 | A close that does what the user chose says nothing: the window's notice speaks only of what wasn't done, a branch kept or a worktree or container not removed, in place of a receipt for each branch deleted. A branch gone already when the close deletes it counts as deleted. The agent's `close_run` answer still gives a deleted branch's commit |
| 2026-12-20 | What the agent may do to its workspace's runs is a setting, "Runs by the agent": Off, Start, or Start and close, the default. Rejected: a box for each action |
| 2026-12-20 | A run can start on a branch that exists, a local one or a remote's, or in a worktree that exists and no run has open, from the new-run dialog and `start_run`, beside a new branch and the checkout as it is |
| 2026-12-20 | An added file, untracked ones among them, is always shown as itself in the editor, in Changes as in All files, with no "Diff" switch, as a deleted one is always its diff: an added file's diff is all additions, and the file itself has syntax highlighting. The gutter marks its lines added. In place of an added file being its diff in Changes, as a modified one is |
| 2026-12-20 | Releases are built for Linux x86_64, Linux aarch64 and macOS arm64; Windows stays maybe later. The user's decision |
| 2026-12-20 | No signing for now: the macOS release is `Ridgerunner.app` signed ad hoc, in a tarball, installed with `curl` from Terminal, as a managed Mac may block an unsigned app downloaded in a browser. Developer ID signing and notarization may come later. The user's decision |
| 2026-12-20 | The app tells a slow link from a gone one. After 3 s without an answer to its pings, the status bar says the host isn't answering, with the seconds counting up, and nothing is torn down; an answer clears it. The link is replaced when it breaks, as its stdio ends or errs, or as a last resort after 15 s of silence: past ssh's keepalives, about 10 s, which break a dead network first with their own error, and catching a `ridged` that hangs. In place of replacing a link that hadn't answered for 3 s, which only ever caught a busy `ridged` and made it busier, each reconnect sending every watch and session again |
| 2026-12-20 | The link is said in plain words: the machine by its name, or "This Mac" ("This computer" off macOS) for the one the app runs on, never "local": "This Mac isn't answering · 4 s", "Reconnecting to devbox…", with a tooltip saying that terminals, agents and files go through Ridgerunner's background service there, and how long it hasn't answered. In place of "Can't reach local, trying again: no answer for 3 s" |
| 2026-12-21 | Opening the run's chip panel looks up its pull request at once, beside the once-a-minute look, so the panel's checks and review are current; asked for by the user |
| 2026-12-21 | `ridged` answers a git or gh read once at a time for each connection: the same read asked again while it's being answered runs once more after it, however often it was asked meanwhile, rather than a thread a request. In place of each request getting a thread of its own, which piled up until `ridged` ran out of files. The user's decision |
| 2026-12-21 | Every row of tabs scrolls and reorders as a run's tab row does: the workspace tabs and the run strip scroll sideways, with the thin scrollbar, keep the one shown in view, keep their fixed items in place (the overview's tab first, the "+") and move by dragging. The order of workspaces and runs is kept across a restart, as a run's tabs' is. The run strip couldn't be scrolled, and neither it nor the workspace tabs could be reordered |
| 2026-12-21 | A dragged tab moves only along its row, at the row's height, the others sliding aside with a short animation as it passes their middles, and it settles into its place when let go, as in Chrome. In place of dragging a preview under the mouse onto another tab, whose place it took |
| 2026-12-21 | A tab, a workspace's, a run's or a run's own, is shown as the mouse goes down on it, as in Chrome, so the tab dragged is the one shown. In place of showing it on a click, when a drag left the one shown as it was |
| 2026-12-21 | A press on a tab's × is the ×'s own: it neither shows nor drags the tab |
| 2026-12-21 | Ctrl+Shift+PageDown and Ctrl+Shift+PageUp go to the next and previous run in the workspace, wrapping around, beside Ctrl+PageDown and Ctrl+PageUp for workspaces; nothing with one run or in the overview. The user's decision |
| 2026-12-21 | Ctrl+Alt+PageUp and Ctrl+Alt+PageDown move the run's tab shown one place along its row. Not Ctrl+Shift+PageUp and PageDown, as in Chrome, which the shortcuts' pull request (#25) gives to moving between runs. The user's decision |
| 2026-12-21 | The overview orders each group by when its runs entered the state, ties by workspace and run strip, in place of each run's last report: the user found the Working list jumping, as an agent reports working at every tool call. A repeated report keeps the time, in the app and in `ridged`, so the times shown and done-until-you-look go by it too |
| 2026-12-21 | A run on a branch of a stack made elsewhere gets the whole stack: a new run on a branch that exists, from the "+" dialog or `start_run`, runs `gh stack checkout <branch>` in its new worktree, which fetches the stack's other branches and records it locally. A branch in no stack, or no `gh stack`, leaves the run as it was, without a notice. A run is one stack, and a run opened on a stacked pull request had only its one branch. The user's decision |
| 2026-12-21 | For a run already open on a branch of a stack on GitHub that isn't tracked here, the chip's panel offers Get the whole stack, which runs the same `gh stack checkout`, once a read-only look at GitHub finds the stack. Follows from the user's request above, for runs opened before it, rather than asked for in so many words |
| 2026-12-21 | The agent's page off screen is told it's hidden once its agent has made no browser call for 30 seconds, and told it's on screen again for the next call. It had never been told, and drew at full rate in a tab nobody saw. Rejected: telling it like any page, as Ladybird's WebDriver then hangs: a hidden page's screenshot never comes back and holds up every call after it, and a page hidden from the start never finishes loading. The user's decision: hide it, and wake it when the agent needs it |
| 2026-12-21 | A page handed to the agent sleeps and wakes as the agent's own page does: told it's on screen for each of the agent's calls in it and 30 seconds after, and hidden after that while its tab is off screen. It was told it was hidden whenever its tab was, calls or not, and a hidden page draws no frames, so a screenshot after a click there showed the page before it. The user's decision |
| 2026-12-21 | The app doesn't copy the frames of a page off screen, and copies the newest when the page is shown. A page the agent is using is drawn by Ladybird even off screen, and copying its frames cost the app 15% of a core for an animated page at 1920 × 1080. The user's decision |
| 2026-12-21 | A run is named once, with the branch it started on, and keeps that name as its branch changes; the run strip, the overview and the agent's `runs` show it. In place of the label following the run's branch, which the user found confusing as it changed whenever the run walked its stack or the agent switched branches. The user's decision |
| 2026-12-21 | The user can rename a run, from a double click on its place in the run strip, as a tab renames; an empty name goes back to the one it started with. The user's decision |
| 2026-12-21 | The close dialog starts from what's safe: removing the worktree is ticked when it has no uncommitted changes, and each branch of the run's stack, every one and not only the one checked out, when it's merged into the default branch. What isn't safe starts unticked with why, its change count or its commits in no copy of the trunk, and ticking it deletes it anyway. In place of keeping the worktree being the default, one box deleting the worktree's one branch, and "Delete them anyway". The user's decision |
| 2026-12-21 | The close dialog has two buttons, "Close and delete selected" and "Close, delete nothing", with Esc to cancel, in place of a Keep or Remove choice and a Close button. The user's decision |
| 2026-12-21 | The only remembered answer is "Don't ask when it's all merged and clean", a box in the dialog and the setting "Closing a run": with it, a close where every worktree is clean, every branch merged and no edit unsaved deletes it all without asking, and anything else asks. In place of "Remember this decision" and the setting's Ask, Keep, Remove or Remove + branch; there's no remembered Keep or Remove. The user's decision |
| 2026-12-21 | The run in the workspace's checkout, which has no worktree to remove, offers its stack's other branches in the close dialog, ticked when merged; the branch it's on stays and isn't listed. A close without asking that's still checking after a few seconds, as `gh` can be slow, asks after all |
| 2026-12-21 | The agent's `close_run` with `delete_branch` deletes the run's stack's other branches that are merged too, as the dialog starts with them ticked; `force` still forces only the run's own branch. In place of `delete_branch` deleting only the branch checked out |
| 2026-12-21 | The close dialog's buttons are "Close and delete", which Enter presses, and "Close only", in place of "Close and delete selected" and "Close, delete nothing", which ran past the dialog's edge: the title asks "Close …?" already, so the labels say only what happens to the worktree and branches. The box is "Don't ask again", in the dialog and in Settings, in place of "Don't ask when it's all merged and clean", and works as before; Settings says beside it that it still asks when something isn't merged or clean. The user's decision: shorter labels and "Don't ask again"; the pair of labels picked from the user's examples |
| 2026-12-21 | A run follows its agent only into the workspace's own places: its checkout and the worktrees in `<repo>.worktrees/` beside it. A worktree of the repository anywhere else doesn't move it. When the worktree a run has moved to is removed, the run goes back to the worktree it began in, through the same move, so its files tab, watch and pull request follow. Both the user's decisions, after an agent's scratch worktree in `/tmp` took its run along and was then removed, leaving the run on a folder that was gone. Reverses: the run following its agent into any worktree of the repository |
| 2026-12-21 | A folder's watch ends when nothing in the app needs it, or when the folder is removed; asked for by the user |
| 2026-12-21 | Text cut off with "…" shows its full value in a tooltip on hover, only while it's cut, at most about 420 px wide and wrapping, everywhere in the app. The user's decision; the width and showing it only when cut were proposed with it |
| 2026-12-21 | After an update, a run's sessions still in the old build's `ridged` aren't started again in the new one: the user restarts them, by Restart here on each or Restart all, at a stopping place, and the old session ends as its new one starts. In place of the agent resuming in the new server beside its old copy, both writing one transcript, and the old server running on for good. Rejected: ending them as the app restores, which leaves no stopping place; handing sessions over to the new server, as each agent's hooks and `ridged mcp` are the old build's and speak its protocol; and leaving them, with only the idle exit. The user's decision |
| 2026-12-21 | While a run waits to be restarted after an update, its sessions show the old screen, read only, with the agent's state, in place of only the state on an empty pane. The user's decision |
| 2026-12-21 | A `ridged` server with no client and no session for 10 minutes exits. The user's decision |
| 2026-12-21 | Whatever scrolls has gpui-kit's scrollbar, as the source view has, shown and colored as the theme has the editor's, everywhere in the app: the files tree, the open files, the overview, the new-run dialog's list and errors, the containers to pick from, a picture at its own size and the comparison with a file changed on disk. Where this document already says how a scrollbar shows, as for Settings' themes and the rows of tabs, it stays so. The user's decision |
| 2026-12-21 | Only a run's own agent reports its state and conversation: `ridged` takes a hook's report only when the hook's parent, which its command `exec`s, is the session's own process. Agents the run's agent starts, with its `RIDGE_SESSION` and, for Copilot, the global hooks file, are dropped. A fix for false "needs you" and "done" notifications the user reported, sent by a research run's Copilot test agents; the rule and the parent-process check are the fix's. Not a parent further up: an agent's tool commands may be its direct children |
| 2026-12-21 | Settings has a third tab, Shortcuts, to view and override every keyboard shortcut: each one's keys change from a click that records the next key press, with a reset for each changed one and Reset all. The user's request |
| 2026-12-21 | The app's shortcuts come from one table of an id, a name, where each applies and its default keys, with macOS's own where they differ, and every key handler reads it. The editor's and text fields' editing keys and a dialog's Enter, Esc and arrows aren't in it |
| 2026-12-21 | Taking keys another shortcut has where the two meet says which one and asks before swapping them; taking keys a terminal program commonly uses (Ctrl+C, Ctrl+D, Ctrl+R, Ctrl+W and the like, unshifted) warns that the terminal won't get them any more |
| 2026-12-21 | Changed shortcuts are kept in the state file beside the other settings, only the changes, by the shortcut's id; with no migration, as before 1.0 |
| 2026-12-22 | A run follows its agent only into a worktree on one of the run's own branches: its branch, or, for a run in a stack, any branch of that stack, by `gh stack`'s list or by the history, when one branch holds the other and both have commits off the trunk. A move into a worktree on any other branch is ignored and the run stays where it is; back into the worktree it began in still moves it. The user's decision: a run only ever works on its own branch or its stack's, and a worktree on any other branch, such as an unrelated fix, is another line of work. Made after the Commands stack's agent ran a `cd` into test/mockups's worktree, a branch in no part of that stack, and the run sat on test/mockups for two hours. Narrows: the run following its agent into any of the workspace's own worktrees |
| 2026-12-22 | A right click on a run in the run strip opens a menu to close it, bring it to the front or move it to the back; the moves it can't make are left out. The user's decision |
| 2026-12-23 | A branch nothing was ever committed to is shown in the close dialog as having no commits of its own, not as merged, and starts ticked as nothing is lost. The user found 'merged into master' misleading for a branch never pushed. The user's decision |
| 2026-12-23 | A status bar along the window's foot, always there, so nothing moves as what it says comes and goes, in place of the link's trouble and the notice as lines under the workspace tabs. Notices on its left: the newest, cut short with the whole of it in a tooltip, "1 of N" and ×; a click opens the list of all of them, each in full with its own ×, and Close all. A notice never folds into a count. Each says where it's from: its run, even once closed; its container; or Ridgerunner, for the app's own at startup; not "system", which is the desktop's notifications. The link to the workspace's host at its right end, so the notices don't move as its words change length; a run's container by its name, as any host. Picked from mockups over the bar taking a message's color and notices folding into a count. A shell left behind and runs in another build's `ridged` keep their own bars |
| 2026-12-23 | The overview shows no link on the status bar. Under its runs, which get a "Runs" heading, a Connections card lists every machine a workspace or run is on, with what's there and how its link is, and its content is centered across the pane. Picked from mockups over one line of machines as chips, above or under the runs, and over the bar showing a host only while in trouble, or every host always |
| 2026-12-23 | A run can be set to close itself once its work is merged, removing its worktree and deleting its branches: from "Close when merged" in its right-click menu in the run strip and a switch in its branch menu, both. A set run has a purple ◷ in the strip, whose hover says what it means; with one run, on its chip; and in the overview. No count of how much of a stack has merged. All or nothing: it closes only once every pull request is merged and all of it is safe to delete; if anything isn't, it's no longer set, its ◷ turns amber until next shown, and its hover, or with one run the branch menu, says why, in a few words; no notice. On screen, a 10 s countdown over its tabs with Keep open and Close now; off screen it closes at once. Once closed, a notice on the status bar that goes after 10 s of the window in front. Picked from mockups over setting it in the close dialog, by the agent, from GitHub's auto-merge or as a default in Settings; over closing a stack's branches as each merges; over a notice line, a system notification or a Closed group in the overview; and over closing at once or waiting until the run is left. The user's decisions, with the 10 s, the countdown's and the notice's, the chip and the overview proposed and accepted. How a merge is noticed, asking `gh` once a minute for each set run, on screen or not, which makes an exception to the first resource rule, is the implementation's, not decided by the user |
| 2026-12-23 | Notices on the status bar are trouble or news: trouble stays until dismissed, and news, with nothing left to do, goes after 10 s of the window in front and isn't kept in the list. The first news is a run closed once merged. Proposed for that, and agreed by the user over every notice expiring, which could hide something left to deal with, as a worktree still on disk |
| 2026-12-23 | After an update, only the bar across the window says runs are still in another version of Ridgerunner, with its count and Restart all. The bar over each session still there, with its Restart here, goes, and nothing takes its place, so the old sessions are restarted together by Restart all. The user found it excessive that a run on screen said the same thing three times, over the window, its shell and its agent, and, shown mockups of a small "old version" tag with Restart in each session's header instead, chose just the window bar. The user's decision |
| 2026-12-23 | Bring to front and Move to back in the run strip's menu scroll the strip smoothly with the run's slide when its new place is out of sight, so it ends in view at its end of the strip, kept in view in place of the run shown; with its new place in sight, the strip doesn't scroll. The user found the run sliding out of sight with the strip left where it was. Drags and the keys that move a run one place are unchanged. The user's decision |
| 2026-12-23 | Every item in a right-click menu has an icon, in a column of its own before its label, so the labels line up: the run strip's (Close ×, Close when merged, Bring to front and Move to back as arrows to a line), the tab's (Rename ✎, Close ×) and a file's (Keep open as a pin, Close ×, Open in a tab as a window). An on-or-off item shows an empty box while off and a ticked one while on, in place of a ✓ beside it and a blank while off, which left its label out of line. The user's decision; which icons, and the file menu having them too, were proposed, not picked by the user |
| 2026-12-23 | A page tab can be muted, through Ladybird's own per-tab mute rather than by suspending the page's audio, which a page can detect. A speaker on the tab shows while the page plays sound and mutes it on a click; a muted page keeps a crossed speaker, bright while it makes sound and faint once quiet, which unmutes it. The tab's right-click menu has Mute page or Unmute page. Per tab only, with no mute for every page; kept with the layout per tab, not per site; the agent's own page starts muted. The user's decision, approving the proposal and its mockup |
| 2026-12-23 | Moving the tab shown left and right, Ctrl+Alt+PageUp and Ctrl+Alt+PageDown, are two shortcuts in the table, so the Shortcuts tab shows them and they can be changed. Asked for by the user |
| 2026-12-23 | A run started by an agent's `start_run` tells its agent who started it and why: the user's decision, after finding a run another agent had started with nothing in its prompt saying so. How, proposed by the agent: the app opens the new agent's first message with a line naming the calling run (its name, its branch when that differs, its pull request) and saying an agent started it, not the user, and `start_run` takes a required `why`, a sentence that goes in that line. Left out: anything in the run strip saying who started a run |
| 2026-12-21 | `ridged mcp`'s instructions carry when an agent starts a run: a run for each line of work, the test of its own branch and pull request, "here" not placing it, a default-branch run starting runs for everything, the stack exception and `git -C`. So it reaches every agent on every device without dotfiles, in place of living only in the user's own CLAUDE.md. The user's decision |
| 2026-12-23 | A run's agent moved to the background by Claude Code is still heard: `ridged` also takes reports from the session the agent's transcript says its conversation continued in (a `continued-in` record), first by that conversation and then by its process, and adopts its conversation, following the chain if it's moved again; reports naming a conversation that went on in another are dropped. The agent's settings carry the session's `RIDGE_SESSION` and `RIDGED`, as Claude Code runs the moved session in a daemon with another `claude`'s environment, often another run's. Starting the agent follows the chain to the newest conversation, and if that one is still running in the background, stops it (`claude stop`) and resumes it in the pane. A fix for a run stuck on working after its agent was moved to the background, asked for by the user; stopping the background session on a start is the user's choice, over opening it in the pane with `claude attach`, a copy with `--fork-session`, or Claude Code's refusal. Not by Claude Code's `CLAUDE_CODE_SESSION_KIND=bg`: the spare has it too, and it doesn't say whose conversation a session carries |
| 2026-12-24 | After an update, a session left in the old server takes input until it's restarted: typing, pastes, mouse, focus and resizes go through, passed on by the new server with two asks added to what servers of different builds say to each other, `Write` and `Resize`. A server says it takes them in its answers to `Look`; one of a build from before, which doesn't know them, leaves its sessions read only, and the window bar then says "read only". While the user types, the new server looks at the old session every 10 ms, for 2 s after the last key, so the echo is prompt. The user's decision: "the point of having the option is that it gives you a chance before restart" |
| 2026-12-21 | The agent's sidebar has two tabs, the agent and Commands, in its bar, drawn as the run's tabs, always there and never moved or closed. Commands lists the project's commands in groups of rows (built in, the repository's, yours, found in the project), no chips, and shows the last one's output below, live while it runs and as text once it ends, with a ▾ of the earlier ones. A row says when its last attempt failed. The user's request and picks, from mockups; rejected: a switch at the bar's end, icon tabs, chips, and each row with its last result |
| 2026-12-23 | The sidebar's bar stays still as its tabs are switched: ⇄, the agent's state and time, and Commands' dot always show, and the shown tab differs only in its colors, not its weight. Reverses: the state and time, ⇄ and the dot only on one tab. Asked for by the user |
| 2026-12-21 | Commands come from `.ridgerunner.yaml` in the repository, from a file of the user's per repository in `~/.config/ridgerunner/repos/` matched by a remote's URL or a path, and from the project's own files (`package.json`, `Cargo.toml`, `Makefile`, `justfile`, `mise`). The repository's command wins over the user's of the same name. The user's decision; rejected: one file of the user's listing repositories, and the user's winning |
| 2026-12-21 | A run keeps its last 20 ended commands across restarts, each one's output a file on the workspace's host written by `ridged`, so the agent can read it. The user's decision |
| 2026-12-21 | Ask Claude, on a command that ended with an error code, sends the run's agent the command, its code and where its output is, at once. The user's decision; rejected: a note typed into the prompt for the user to finish |
| 2026-12-21 | A command's `port` is checked free and passed as `$PORT`; `next_free_port` moves a taken one on to the next free one, so the app knows the port without reading the output. Asked for by the user |
| 2026-12-21 | Sync stack, a built-in, rebases and pushes the stack through `gh stack sync`, and on a conflict hands it to a separate agent in the run's worktree, with the model of the run's agent by default; when that agent fails too, a Hand to Claude button gives the job to the run's agent. Reverses: the app never rebasing, which stayed with `gh stack` in a terminal. The user's request and picks; rejected: separate Sync, Rebase with AI and Submit stack commands, stopping when the agent fails, and handing over without a button |
| 2026-12-21 | Fix CI and Address review comments are built-ins, each asking whether the run's agent, the default, or a separate one takes it; review comments aren't shown in the app, only counted and linked to GitHub's page. The user's picks |
| 2026-12-23 | Sync stack's done card has no review button: the files tab's Branch mode showed the whole branch, not what the sync did. The agent ends with a line for each file it resolved, which the card lists. Reverses: Review the changes opening the files tab in Branch mode. The user's pick from mockups; rejected: `git range-diff` in the output, a Sync mode in the files tab, a tab of each conflict's sides and result, and opening the resolved files |
| 2026-12-23 | GitHub's auto-merge for the run's pull request is turned on and off from the app. The user's decision |
| 2026-12-24 | A new file is made from the files tab, empty, in the run's worktree on its host, and opens like any other: from a "+" in the tree's header, with the shown file's folder written in and selected, and from New file… in a folder's or a file's right-click menu, typed in place in the tree, in that folder. A path makes the folders it needs; a name leaving the worktree or naming one that's there is refused under the field. `ridged`'s `CreateFile` makes the folders. Asked for by the user, who picked both ways from mockups over the "+" alone or the right-click alone |
| 2026-12-24 | Save As is a dialog of the app's own, a folder on the workspace's host listed through `ridged`, as the add-workspace browser lists one, and a name, so it works on SSH hosts and in containers; it starts in the file's folder, its files show dimmed, and a name that's there turns Save into Replace. Ctrl+Shift+S (Cmd+Shift+S on macOS) and "Save as…" in a file tab's menu open it; the tab becomes the new file with its edits. Asked for by the user, who picked it from mockups over one path field with completion and a name field in the files tab's tree |
| 2026-12-24 | A scratchpad is a tab of plain text in no file, "Untitled" then "Untitled 2", italic until its first save, which goes through Save As and makes it that file's tab. Ctrl+Shift+E and "Untitled" in the tabs' "+" menu open one. Its text is kept across a quit and closing one with text asks first. Asked for by the user, who picked it from mockups over a scratchpad named by its first line or highlighted from the start, and chose keeping and asking |
| 2026-12-24 | The app's separate agents check their work before it's pushed. Sync stack's, once it has resolved a conflict and the rebase is done, runs the project's build, lint and test commands, fixes what the rebase broke in commits of their own, reports what was already failing, and ends with a report of each check; the sync pushes only when none it ran still fails. Fix CI's and Address review comments' run the same checks and get them passing before they commit and push, or say they couldn't and don't push; Fix CI's runs the failing check's command first. The checks are picked from the commands the Commands tab lists, passed in the prompt, and are all a separate agent may run beside git and its `gh` commands. The user's decision, after a sync's agent pushed a resolution that didn't build and a Fix CI agent, refused a build, pushed a fix it hadn't checked. Left for the user to decide: checking a rebase with no conflict too, which can break the build the same way but would slow every sync |
| 2026-12-24 | Sync stack's options have Check a clean rebase too, off by default and not kept between syncs. Ticked, a rebase with no conflict is checked before the push: the script runs the project's checks on the top branch it moved, up to the first that fails, with no agent while they pass; a failure starts the separate agent to fix what the rebase broke, and the push waits on its report. The user's decision, settling what the previous row left open: the checkbox, proposed by the user, and the agent fixing a failure, picked over stopping with no agent; the script running the checks itself and checking only the top branch were proposed and accepted. Built as its own pull request, stacked on the previous row's |
| 2026-12-24 | A run's agent starts with Claude Code's agent view off, so it can't be moved out of its pane into Claude Code's background sessions, by ← in an empty prompt or `/background`. The user's decision, after it happened to two runs by accident: "the view works against what Ridgerunner does". How, proposed by the agent: `CLAUDE_CODE_DISABLE_AGENT_VIEW=1` exported by the agent's command just before it becomes `claude`, after the command has looked for a session moved there earlier, as Claude Code refuses `claude agents` and `claude stop` with the view off. Only the run's agent and what it starts get it; the user's settings and their own `claude` keep the view. Not the `disableAgentView` setting or the variable in the `env` of the app's `--settings`, though both worked in 2.1.337: Claude Code's help says the setting is typically set in managed settings, and the environment is read whatever the settings say. `ridged` still follows a session moved to the background, for agents started before this and a Claude Code without the switch. Copilot 1.0.129 has no such view or switch |
| 2026-12-24 | A turn the user stops, which Copilot reports with no hook and Claude Code might not, is read from the end of the agent's own record, after the user types into its terminal while the run needs them or is working: a stop there means done, and a permission answered in Copilot's means working. Hooks still come first: only what's written since the last one reported counts. Rejected: any typing clearing needs you, as moving through a question's options would too; and leaving the state until the next prompt. The user's decision, after a run stayed on "Needs you" |
| 2026-12-26 | The agent's page shows its crossed speaker only while it makes sound, or once the user has changed its mute; the user's decision, what they meant for #76. Its right-click menu has Unmute page either way, and whether the user has changed the mute is kept with the layout |
| 2026-12-26 | A PDF opens as a document in its file tab, on any host, in Ladybird's bundled pdf.js, from a copy the app writes in its cache folder of the bytes `ridged` reads; it reloads where it was as the file changes. The viewer's editing tools, Print and Save are left out there, as they'd work on the copy. Rejected: a page tab, which could show only this machine's files. The user's decision, approving the proposal; leaving out the viewer's Open too is the implementation's |
| 2026-12-26 | A page tab says when a pop-up isn't fully supported, on a bar over the page: one that can't report back to the page that opened it, and one that can't be shown. The user's request |
| 2026-12-26 | An image zooms in its file tab, from 10% to 800%, by a chip on the bar with a menu, by pinching on a touchpad, by Ctrl+scroll and by the pages' keys. The user's request; they picked the chip with a menu from mockups over buttons always on the bar and buttons over the picture. The rest is the implementation's, as drawn in the mockup they picked from: Ctrl+0 goes to Fit rather than 100%, as an image starts fitted; dragging doesn't move the picture; and the zoom isn't kept across a restart |
| 2026-12-27 | The agent can open a file in a tab of its run, in the worktree or not, through `open_file` in `ridged mcp`, the way Ctrl+click on its path does. The user's request: asked to open a file outside the worktree, the agent couldn't. The rest is the implementation's: a tool of its own rather than a path given to `open`, whose page is the agent's to work in; and the user's screen staying on its run, and their keys where they were |
| 2026-12-27 | `open_file` says what the file is shown as, and doesn't open one the app can't show, telling the agent why, where a tab would tell only the user. No list of types, and no other app started for one. The user's decision, approving the proposal; Ctrl+click is unchanged. Rejected: opening it anyway, which the agent took for shown |
| 2026-12-23 | A cookie handoff, as an advanced setting, off unless turned on: a site whose sign-in refuses the pane (Entra ID's Conditional Access, AADSTS53000) signs the pane in with the session from the user's own browser, through a browser extension. After spikes showed it working on a Mac. The user's decision |
| 2026-12-23 | The extension for Chrome and Firefox is a generic Ridgerunner extension, not a cookie-only one, as more features may be added later (none planned now); its native messaging host and helper are named for it. The user's decision |
| 2026-12-23 | The pane's browser tab detects, ideally, that a handoff is needed; when it doesn't, or the check fails, something in the browser UI starts one by hand. The user's decision |
| 2026-12-23 | When Ridgerunner controls a tab in the user's browser, the UI makes it obvious that it's a controlled tab. The user's decision |
| 2026-12-23 | From mockups with several options for each: a strip under the page's bar while a handoff runs, rather than a card over the page or a chip on the bar; "Sign in through …" in the ⋯ menu to start one by hand, rather than a key in the address field or a strip offered when a page loops; the tab in the user's browser in a tab group named Ridgerunner, with the extension's button counting its tabs and its popup saying what it's doing, rather than a window of its own or a strip in the page; and the setting in a third Settings tab, Advanced, rather than at the end of General or with the extension's setup steps in it. The user's picks |
| 2026-12-24 | The extension's helper answers only the Ridgerunner app, by the program the system says is at the other end of its socket, rather than any program running as the user: a site the user allowed and is signed in to hands over its cookies with no tab and no prompt, so the asker has to be the app. The user's decision |
| 2026-12-24 | While a handoff runs, the pane shows the page wanted, its address in the bar and nothing behind the strip, rather than Entra's stopped page and its sign-in address. The user's decision |
| 2026-12-24 | Settings keeps the cookie handoff in a tab of its own, Advanced, the fourth after General, Themes and Shortcuts, rather than at the foot of General: picked again from a mockup once Shortcuts had become the third tab. The user's decision |
| 2026-12-24 | The browser extension's files live in `extensions/` at the repository's top (`extensions/browser/`), not in `crates/`, where its helper and the code the app shares with it stay a Rust crate. The user's decision |
| 2026-12-24 | A GitHub sign-in starts at the enterprise's or organization's own `…/sso`, from the request, not at the page wanted, which is a 404 to a browser signed out; where the request doesn't say, an optional `cookie-handoff.yaml` in the user's config maps pages to a start. The user's decision |
| 2026-12-24 | A page that loads as a 404 with the handoff on gets a strip offering one, not a handoff of its own: a 404 isn't a sign-out, by design. The user's decision |
| 2026-12-28 | The sign-in starts for pages whose request doesn't name one are set in Settings, Advanced's "Sign-in pages", and kept with the other settings, not in a YAML file in the user's config. The user's decision |
| 2026-12-28 | The 404 strip names both ways in, "Sign in here or through … using the Ridgerunner browser extension", with no button for the page's own sign-in, and has "Don't show again", for its site only, with the sites so quieted listed in Advanced under "Pages not found" with a Reset. The user's decision |
| 2026-12-28 | A tab's right-click menu has Copy path, Copy relative path, Open containing folder and Move to run, each only where it makes sense for the tab. The user's request |
| 2026-12-28 | Proposed, the details of those four: a shell copies the folder it's in; Open containing folder is only for files on this machine; the runs are listed beside the menu with their states; a tab moved keeps its state and the app goes to its new run with it; the agent's page doesn't move, a shell moves only within its host or container, and a page handed to the agent is taken back as it moves. Rejected: staying in the run the tab left, where the tab being looked at would vanish, and moving a file as the same path in the other run's worktree, which is another file |
| 2026-12-28 | The extension is published in the browsers' stores, rather than loaded unpacked: unlisted in the Chrome Web Store and hidden in Edge Add-ons, as people come to it from the app's "How to add it" and search would add nothing, and listed on addons.mozilla.org, where Mozilla then hosts and updates it; unlisted there would mean hosting the `.xpi` and its update file. Going public later is only a listing's setting. The user's decision |
| 2026-12-28 | For the stores' rules, the extension needs Firefox 140, whose own prompt shows what it collects, rather than 128 with a consent page of its own; doesn't run in private windows; says on its site-access page that the cookies go to the app and go again without asking; and keeps the addresses a sign-in passes through out of the helper's log. The implementation's |
| 2026-12-28 | The extension isn't put in Edge Add-ons, reversing that part of the stores' row: Edge adds it from the Chrome Web Store's listing, once its user allows other stores. Edge Add-ons asks an individual publisher for a contact address that customers can see. An organization that keeps Edge to its own store can't add it this way. The user's decision |
| 2026-12-28 | The browser extension's packages for the stores come from a release of their own, rather than from a build in a local checkout. The user's request |
| 2026-12-28 | For that release: the tag `extension-v<version>`, checked against the manifest; never marked latest; notes from the commits that touch the extension; and Mozilla's `web-ext lint` holding it up, but not the end-to-end check, as a browser on a runner can fail for reasons of its own. The implementation's |
| 2026-12-28 | A pull request can't merge unless the extension's packaging and checks succeed, and `extension-v*` tags are under the same ruleset as the app's `v*`. The user's decision |
| 2026-12-28 | A page has a right-click menu, with View page source. The user's request |
| 2026-12-28 | Proposed, the details of that: the source is a page tab beside its page, showing Ladybird's own highlighted source, rather than a read-only file tab, as Ladybird gives it only highlighted and to a new tab, and there its links, find and zoom work; Ctrl+U, Cmd+Alt+U on macOS, as in Firefox and Chrome, taken before the page sees it; the page's own menu wins; and a source isn't kept across a restart, as it would have to be fetched again and might differ |
| 2026-12-28 | View page source may open in the page's own tab, as a history entry, so Back returns to the page. The user's decision |
| 2026-12-28 | Proposed, the details of that: it always opens there, in the agent's page too, so there's one way it behaves; and Back scrolls the page to where it was, which the app remembers, as Ladybird forgets it when a page gives way to one of another site, as it takes a source to be |
| 2026-12-28 | Downloads aren't allowed in the browser, and a banner on the page tab says so; the user's decision. Ladybird had been saving them to the downloads folder with nothing shown, so each is now refused. Proposed by the agent: the bar's "Open in your browser" button for a file with an address of its own, the bar going when the next page loads, and the browser tools' answers telling the agent |
| 2026-12-28 | A file open from outside the worktree is followed on disk, as the worktree's files are. The user's decision, reversing "it isn't followed on disk yet": a handoff doc that an agent was rewriting stayed as it was when opened, and they called that unexpected |
| 2026-12-28 | Proposed, the details of that: `ridged` watches only the file's own folder, without what's under it, and the folder a link leads to; the nearest folder above while its own is missing; one watcher for all such files of a connection, and only changes to the files themselves sent to the app. Rejected: a watch on the file itself, which ends when an editor saves by renaming a new file over it |
| 2026-12-28 | Proposed: a handed-over page's console is Ladybird's own, told by the host, rather than a script put in the page once it had loaded, which missed what it logged while loading; and its dialogs are closed for the agent, with Cancel where there's a choice, and told to it, as nothing in Ridgerunner shows them and the page's script waits on them |
| 2026-12-28 | Proposed: in a handed-over page, the tools say what went wrong rather than "Clicked" or "Opened": a click on something hidden or covered isn't made, and a page that didn't load is an error with why. Clicking an option chooses it |
| 2026-12-28 | A tab's number, by which the agent's tools take it, stays with the tab rather than being its place in the row. The user's decision; that it's kept across a restart and not used again is the implementation's |
| 2026-12-28 | The agent opens as many pages to work in as it needs, each a tab of the run at the end of its row that isn't shown to the user, in place of its one page; what it opens to show the user is apart from these. The user's decision |
| 2026-12-28 | The agent may work in a hidden page, with no tab, where that's useful for a task, such as a screenshot. The user's decision |
| 2026-12-28 | A page in the agent's profile says "agent's profile" at the start of its address, picked from mockups; the toggle works there as on any page; and Open as you opens the address in a tab of the user's. The user's decisions |
| 2026-12-28 | Open as you is in a menu that clicking "agent's profile" opens, in place of the ⋯ menu: it's about whose sign-ins the page has, which the label says. The user's decision; that the menu says what the profile is, and the label's arrow, are the implementation's |
| 2026-12-28 | The app drives the agent's pages through their host, as it does those handed over, reversing WebDriver and its shim, which are gone: a WebDriver holds one session at a time, needs its window, and gave the agent's page and the user's pages tools that behaved apart. The user's decision |
| 2026-12-28 | An agent's pages share a temporary profile, a host for each run, and closing the last ends it, with the sign-ins made there. The user's decision |
| 2026-12-28 | Proposed, the details of the agent's pages: a hidden one has a number as tabs do, is 1280 × 800, is listed by `run`, and closes after 30 minutes unused; `open` loads an address the agent has open again rather than opening another; `close_tab` closes only what the agent opened and still may use; the other tools need `tab`, as there's no one page to mean; a page opened by a page has its profile; and a tab in the agent's profile can move to another run, its toggle off |
| 2026-12-28 | Showing the user something is one tool, `show`, for a file or a web page, in place of `open_file`: the page opens in a tab of the user's, with their sign-ins, as the run's shown tab. The user's decision |
| 2026-12-28 | The agent can't read a web page it showed the user until they hand it over: it picks the address, and the page has their sign-ins. The user's decision; that pages led to from it are the same, and that `show` takes only `http` and `https` addresses, is the implementation's |
| 2026-12-28 | A run has a vertical bar of icons for four views: its tabs, Files, Changes and its pull request, in place of one row of tabs with the files tab first. The user's request |
| 2026-12-28 | From mockups, the user's picks: the bar down the run's left edge, the tabs first, then Files, Changes and the pull request, over the files first, today's row turned on its side, and the bar beside the agent; the tabs' view named Bench, over Tabs, Workshop, Camp, Porch and Desk, as "workspace" is taken; a count on Changes and ✓ ✗ ● on the pull request, over dots alone; the icon shown filled, over an accent line at its edge; 40 pixels wide and never hidden; the chip at the end of every view's row, over the pull request's alone; and a new run opening on Changes |
| 2026-12-28 | Files and Changes are views of their own: Files has every file, always as itself, and the files open; Changes has the diffs and the three modes, which decide the badges in both. Reverses: one files tab whose tree shows Changes or All files, with the modes shown in both, of 2026-12-19. Follows from the user's request |
| 2026-12-28 | The pull request is a view, not a tab: GitHub's page with no address bar, and a button back to the pull request once the page is elsewhere. The user's request. One row over it says what's failing and starts Fix CI, their pick from mockups over a panel beside the page and a summary with the page a click away. Reverses: the pull request in one of the run's page tabs. It's still GitHub's own page, with no review threads of the app's |
| 2026-12-28 | Proposed, the details of the views: Ctrl+1 to Ctrl+4 show them; Ctrl+Tab goes through the Bench's tabs only, and Ctrl+Shift+W does nothing elsewhere; "Diff" and "File" cross between Files and Changes; reload and a ⋯ menu stay in the pull request's row; and any pull request of the run's stack opens in the view. Some terminals send Ctrl+3 as Esc and Ctrl+4 as quit, which a program would no longer get |
| 2026-12-28 | `ridged mcp`'s instructions say when and how a stack's next branch joins it: when the agent creates it, before committing or pushing, with `gh stack add` or `gh stack init`. An agent had made and pushed one with plain git, and until `gh stack` knew of it the run looked as if it held an unrelated branch. The user's decision |
| 2026-12-28 | Proposed, the details of that: where `gh stack` isn't installed, the branch is made with git and its pull request takes the branch below as its base; and another agent's request is placed by the same test as the user's, so work that doesn't depend on the run's branch or stack gets `start_run` even when the message asks for it in that run |
| 2026-12-28 | CI's macOS jobs run on pushes to master, nightly and by hand, not on every pull request, and aren't required checks: they were slow, often timed out and held up merging. Whether to require them is decided once they've been green for a week or two. The release's macOS package isn't part of this, and stays paused. The user's decision |
| 2026-12-28 | Without `gh stack`, a branch in no stack has Create stack grayed out in the chip's panel, saying why and how to fix it, in place of leaving it out: the app can make stacks, and nothing said so or what it needs. The chip stays as it is, with no amber and no "no gh stack". The user's decision |
| 2026-12-28 | For that row: the words "Needs gh stack, which isn't installed."; the command, Copy and Fix with AI under it, as in the note for a branch in a stack; only the "+" and "Create stack" grayed, so why and the fix stay readable; and nothing while `gh` hasn't answered. The implementation's |

## References

- [libghostty-vt 1.0 write-up](https://dev.to/alanwest/your-jetbrains-terminal-runs-on-ghostty-now-heres-how-to-embed-libghostty-357a)
- [JetBrains: the terminal now uses Ghostty](https://blog.jetbrains.com/platform/2026/10/jetbrains-terminal-now-uses-ghostty/)
- [Ghostling: a minimal terminal on the libghostty C API](https://github.com/ghostty-org/ghostling)
- [zgx PR #2523: embedding Ladybird in a host process](https://github.com/zeronsh/zgx/pull/2523)
- [Ladybird process architecture](https://github.com/LadybirdBrowser/ladybird/blob/master/Documentation/ProcessArchitecture.md)
