# Layout

```
┌────────────────────────────────────────────────────────────────────────┐
│ Overview ② │ ridgerunner ① │   api ①   │    web    │ dotfiles │   +    │
├────────────────────────────────────────────────────────────────────────┤
│ ○ Lookout ⚿ │ ● feat/changes-tree   ● fix/term-resize   ● docs/api   + │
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
- **The run strip** under the workspace tabs: the [lookout](workspaces-and-runs.md#the-lookout),
  which stays first, then each run's state and name. A workspace with one
  run and no lookout has no strip. A run is named once, with the branch it started on and keeps that name as its branch changes, as it walks its
  stack or its agent checks out another; the chip at the end of each view's top row shows the
  branch it's on. A run renames from a double click on its place in the strip, as a tab does: Enter keeps
  the name, Esc drops it, and an empty name goes back to the one it started with. Its runs scroll and move as the run's tabs do; the "+" stays put after them. A right click on a run opens its menu: Close, as its × does, Bring to front and Move to back, the end it's already at left out; it doesn't change the run shown. When a move from the menu takes the run out of sight, the strip scrolls smoothly with its slide, a little longer for a long way, so the run stays in view as it travels and ends in view at its end of the strip; with its new place in sight, the strip stays where it is. Ctrl+Shift+PageDown goes to the workspace's next run and Ctrl+Shift+PageUp to
  the one before, wrapping around, as Ctrl+PageDown and Ctrl+PageUp go through the workspaces;
  they do nothing with one run, or in the overview.
- **The run's bar:** a column of icons down the run's left edge, 40 pixels wide, under the run
  strip. Each switches the run to one of its four views, in this order (the lookout has
  [its own](workspaces-and-runs.md#the-lookout), Runs first):
  - **Bench:** the run's tabs, its terminals, pages and files in tabs of their own. A workbench,
    and in the southern Appalachians the level shelf on a mountainside.
  - **Files:** every file, and the files open, as in [Files](files.md).
  - **Changes:** what the run changed, as in [Changes](changes.md).
  - **Pull request:** GitHub's page for the run's branch, as in [Pull requests](pull-requests.md).

  The one shown is filled, as the run shown is in the run strip. Ctrl+1 to Ctrl+4 show them, in
  order, and each icon's tooltip has its name, what its mark means in words, and its keys. Each
  run keeps the view it was on, across a restart too, and a new run opens on Changes. The bar
  is always there with a run, in a narrow window too: with the agent filling the run no icon is
  filled, and a click on one brings its view back. The overview has no bar, as it has no run.
- **The bar's marks** are small and still, one at most on an icon: a dot on the Bench while the
  agent works in one of its pages, in the accent; a dot on Files while a file in it has unsaved edits; on
  Changes how many files changed, in the comparison chosen there; and on the pull request the
  worst of its state: ✗ checks failed or cancelled, or changes asked for, ● checks running, ✓ passed, and a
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
  [Commands](workspaces-and-runs.md#commands).
- **Run states are small, still dots,** as in Herdr: needs you, the only one that stands out;
  working; done, until you look; and idle. No spinner, and no failed state: an agent stops or
  waits, and failing tests show on the pull request's checks.
- **States come from the agent's hooks,** not from guessing at its terminal's output. The app
  starts Claude Code with hooks of its own (`--settings`, added to the user's hooks), which run
  `ridged hook <state>`: a prompt or a tool means working; a permission prompt, a question
  (`AskUserQuestion`) or a plan to approve means needs you; the end of a turn means done.
  `ridged` keeps each session's state and when it entered it, so an app that attaches later
  has them; a repeated report of the same state keeps that time. With it goes a line on what the
  agent is doing, from the same input, for the lookout's [Runs](workspaces-and-runs.md#the-lookout).
- **Waxwing's states come from its session,** not hooks: a turn running is working; one
  waiting on an approval, or cut short when `waxwing` stopped, needs you; its end is done. The
  state a session is found in when the app attaches, idle, is nothing new.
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

## Getting your attention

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

## The status bar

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
  [The daemon](architecture.md#the-daemon-ridged). One never reached says "Can't connect to devbox, trying
  again".
- **Not on the overview:** the overview shows runs on every machine, so it has no one host; its
  Connections card says how each link is.
- **Not here:** a shell left behind, which keeps its bar on its terminal tab, and runs still in
  another build's `ridged`, which keep theirs across the window, each with its button.

## Themes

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

## The look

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
  yet: see [the open questions](history.md#open-questions).
  An area that scrolls inside another, such as an opened tool call's box in Waxwing's
  transcript, keeps the wheel while it can still move that way, and the area it's in stays
  put; at its end, the wheel scrolls the area it's in again. One that fits lets the wheel
  through.

## Settings

One dialog, opened with Ctrl+, or the gear at the end of the title bar, with every setting the
design names and no others, in five tabs: General, Themes, Shortcuts, Waxwing and Advanced. A change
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
  page, in a file, in the lists of Files and Changes, and in Waxwing, each with its name and
  its keys. They come from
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

Waxwing: Waxwing's own config file (`~/.config/waxwing/config.toml`, or `$WAXWING_CONFIG`),
which the `waxwing` command reads too, set here so it needn't be edited by hand. A choice is
written when it's picked, a field when Enter is pressed in it or it's left, and only what
changed: the file's comments and the rest stay as they were. A file that doesn't read is left
alone, and the tab says what's wrong with it. ↑ and ↓ move between the rows; ← and → change a
choice; Enter or Space puts the keys in a field, and Esc or Tab leaves it.

- **API key from:** Keychain, Environment variable or Command.
- **Key,** with Keychain: a field that hides what's typed, Save (or Enter) and, once one is
  there, Remove. The key goes into the system keychain (the Secret Service on Linux, the
  Keychain on macOS), never into the file, which names the entry; the field empties at once.
  Under it, whether the keychain has one.
- **Variable,** with Environment variable: its name, `ANTHROPIC_API_KEY` to begin with, and
  whether it's set where Ridgerunner started.
- **Command,** with Command: run with `sh`, its output the key, as from a password manager.
- **Where sessions get the key now,** under it, while what's picked isn't written yet, as a
  command not typed.
- **Model:** blank for Waxwing's default. **Effort:** Low, Medium, High, Extra high or Max.
  **Compact at:** a number of tokens, from 10,000, blank for the model's own. **Proxy
  address:** blank for Anthropic's API.
- **After a change,** each session uses it from its next prompt: one running starts again
  with it then, keeping its conversation, as `waxwing` reopens it from its log. A turn running
  isn't cut short.

Advanced:

- **Cookie handoff:** "Sign in through your own browser", a box, off to begin with, with a
  note on what it's for. Under it, each browser found on the machine, with whether the
  Ridgerunner extension is connected in it, and for one where it isn't, "How to add it", which
  opens a page of steps in a page tab: from its store, or from a folder until it's listed
  there. As in [Cookie handoff](pages.md#cookie-handoff).
- **Sign-in pages:** shown while the handoff is on: each start set, the start of the pages'
  address → the page to sign in from, with Remove, and two fields and Add for a new one, which
  says under them when either isn't a web address. Esc leaves a field and Tab goes to the
  other. As in [Cookie handoff](pages.md#cookie-handoff)'s "Where the sign-in starts".
- **Pages not found:** shown while the handoff is on: the sites the 404 strip's "Don't show
  again" was picked on, which offer no handoff, with Reset, which offers it on all of them
  again, and a note that some sites answer a page they show only signed in as not found.
- **Waxwing:** "Tool calls as sent", a box, off to begin with: Waxwing's opened tool calls show
  the input the model sent and the answer it got back, whole and as they are, as in
  [Workspaces and runs](workspaces-and-runs.md).
- **Lookout:** "Pull automatically", a box, off to begin with: what lands on a lookout's default
  branch is pulled without asking, as in [Workspaces and runs](workspaces-and-runs.md).
