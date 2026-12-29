# To check by hand

What's been built but couldn't be checked without a person at the machine: things to hear,
or keys and clicks that tests stood in for. Check an item off when it's tried, and say what
was wrong, if anything.

## Getting your attention

- [ ] **The needs-you sound:** two rising plucked notes, when a run off screen needs you. Is
      it clear without being harsh?
- [ ] **The done sound:** one softer note, when a run off screen finishes.
- [ ] **No sound for the run on screen,** with the window in front.
- [ ] **`"sounds": false`** in the state file silences both.
- [ ] **The speakers can sleep between sounds:** a few seconds after a sound, `pw-top` no
      longer lists the app's playback node, and the speaker sink goes idle or suspends when
      nothing else plays. A burst of sounds plays in full, without clicks.
- [ ] **A notification** when a run needs you and the window is behind; none when it's in
      front, and none for a run that finishes.
- [ ] **Ctrl+Shift+J** goes to the oldest run that needs you, with its agent focused. A test
      trigger stood in for the key.
- [ ] **Clicking "N need you ›"** does the same.
- [ ] **A declined question leaves "Needs you":** in the installed app, have Claude ask a
      question (`AskUserQuestion`) and press Esc. The run's dot goes to done, then idle once
      looked at. Tests fed `ridged` the hooks' reports; a real Claude Code in a terminal sent
      `Interrupt` each time.
- [ ] **"Chat about this"** on a question, and "No, and tell Claude what to do differently" on
      a permission prompt, put the dot on working while Claude replies, not needs you.
- [ ] **Copilot stopped at a permission prompt** (Esc), or with Ctrl+C while a command runs,
      goes to done within a second; allowing a prompt goes to working while the command runs.
      Seen with a real Copilot in `ridged`'s own sessions, not in the app.

## The status bar

Seen in the dev build on Linux on 2026-12-23: the bar, a startup notice tagged "Ridgerunner"
and cut short with its ×, "This computer" at the right end, and, with the dev `ridged` paused
(`kill -STOP`), "This computer isn't answering · 5 s" then "Reconnecting to this computer…".
The log had the link replaced at 15 s, not 3, and back on the same server once it went on
(`kill -CONT`). Clicks and the overview are untried.

- [ ] **The seconds count up** every second on the bar while the host isn't answering, with
      the window shown, and clear by themselves when it answers again.
- [ ] **This Mac:** on macOS the bar, its tooltip and the overview say "This Mac".
- [ ] **A dead ssh** (`pkill -f "ssh devbox"`) shows "Reconnecting to devbox…" at once, not
      after 3 or 15 s.
- [ ] **The notice's tooltip** shows only when the notice is cut short.
- [ ] **The list:** a click on the notice, or on "1 of N", opens every notice in full, newest
      first, each with where it's from and when on its top line; × on one removes it; Close
      all empties it; a click outside, a click on the notice again, or Esc closes it. With a
      dozen notices it scrolls.
- [ ] **The wheel over the list** scrolls only the list, not the page or terminal under it,
      with your own mouse and touchpad, at the list's ends too. A virtual wheel did, in the dev
      build on Linux on 2026-12-28; no touchpad was tried.
- [ ] **× on the bar** dismisses the newest; the one before it shows next.
- [ ] **Where it's from:** a close that keeps a branch says "run <its name>"; a container that
      wasn't removed says "container <its name>".
- [ ] **A run in a container:** the bar shows "<host> · <container>", and the container's
      trouble by its name when it has some.
- [ ] **The overview:** no link on its bar; the Connections card under the runs, a row per
      machine with what's there and its state, amber in trouble, with the same hover; the
      runs' rows name a machine as the bar does, not "local"; the content centered.
- [ ] **Nothing moves** as a notice or the link's trouble comes and goes.

## The overview

- [ ] **The Working list holds its order** with several agents working: a run moves only when
      its state changes, and its time counts from when it started working.

## Settings

Opened by a test hack; the keys and clicks are untried.

- [ ] **Ctrl+,** and the gear open the dialog; ↑↓ move, ←→ and Space change, Tab switches
      through General, Themes, Shortcuts and Advanced, Esc closes.
- [ ] **The themes' grid:** clicking a cell uses that theme at once and rings it, whatever the
      system's setting, and Reset to system appears; Reset goes back to Dark or Light, as
      the desktop's set, hides, and leaves no theme ringed or marked. A hack clicked; real clicks are
      untried.
- [ ] **The grid's keys:** ↑↓←→ move through the cells, ↑ from the top row reaches Reset when
      it shows, Space or Enter uses a cell or resets, and the grid scrolls to keep the cell in
      view.
- [ ] **The grid's scrollbar** drags, and its thumb follows the wheel; the dialog keeps its
      size between the tabs. A hack scrolled it; a drag is untried.
- [ ] **Scrollback:** a new shell after a change keeps that many lines.
- [ ] **New containers get:** the new-run dialog's second page starts from them.

## Shortcuts in Settings

Tests covered the table, overrides, conflicts, the terminal warning, saving them and Save's
binding following its keys; the page itself wasn't seen, and no key was recorded by hand.

- [ ] **The tab:** Tab from Themes reaches Shortcuts; every shortcut is listed under its place,
      with its keys, and the list scrolls with its scrollbar; the dialog keeps its size.
- [ ] **Recording:** a click on a shortcut's keys, or Enter on its row, shows "Press the new
      keys…"; the next key press becomes its keys at once, and they work: try New shell on
      Ctrl+Alt+T. Esc cancels and leaves the keys as they were. Ctrl+S, Ctrl+Shift+Enter and
      the like are recorded even with a file open behind the dialog, not acted on.
- [ ] **A swap after a conflict:** giving New shell Ctrl+Shift+B says it's New page's and asks;
      Enter or Swap gives New shell Ctrl+Shift+B and New page Ctrl+Shift+T, and both work;
      Esc or Cancel changes nothing.
- [ ] **The terminal warning:** giving a shortcut Ctrl+R says a terminal won't get it and asks;
      once used, Ctrl+R in a shell no longer searches its history.
- [ ] **A reset:** Reset beside a changed shortcut puts back its keys and hides; Reset all puts
      back every one and hides.
- [ ] **After a restart:** a changed shortcut keeps its keys, Save's among them, in a file; the
      state file has only the changed ones under `shortcuts`.
- [ ] **Menus and tooltips** follow: the "+" menu, a tab's menu, the page bar's buttons and its
      ⋯ menu show the new keys.
- [ ] **A page's Back, Forward and Reload keys** (Alt+←, Alt+→, F5, Ctrl+Shift+R) still work
      in a page, now caught by its tab, and not while typing in its address or find field.
- [ ] **A terminal's copy and paste** on Ctrl+Shift+C and Ctrl+Shift+V still work, and follow
      a change.
- [ ] **Moving the tab** left and right are listed under Everywhere on Ctrl+Alt+PageUp and
      Ctrl+Alt+PageDown; after a change, the new keys move the tab shown and the old ones don't.

## Restoring after a restart

- [ ] **A real reboot:** after a conversation with an agent, restart the machine and open the
      app. The run shown resumes the conversation; the others resume when first opened. Tested
      by stopping `ridged`, with a stand-in transcript.
- [ ] **After `/clear`**, a restart resumes the new conversation, not the one before it.
- [ ] **A page tab comes back as left:** scroll a page with the wheel, zoom it and hand it to
      the agent, then restart: it opens at the same address, scrolled there, at that zoom and
      still handed over. Checked with a scroll made by the agent's click; the wheel is untried.
- [x] **The agent's tabs come back** at their addresses, and load when shown or when the agent
      next uses them. Tried in the dev build on Linux.
- [ ] **A run that finished and was looked at** shows no green dot after the app is opened
      again.
- [ ] **The agent starts under fish**, if fish is the login shell on some host. Untested: fish
      isn't installed here.

## After an update

Tested by `ridged`'s and the host's tests, with servers of two builds in one process; the app's
bar and its button are untried. The first update onto this build is still the old way, as the
server before it has no `ridged-<build>.ctl`: stop that one by hand once.

- [ ] **The old screen:** update the installed app (`scripts/install-from-source.sh`, then
      reopen it) with an agent working in a run and a shell running something. The run doesn't
      start a second agent: its pane shows the old screen, moving along, with no
      bar over it, its header saying "Working", and its dot follows the old agent, with the
      done sound when it finishes off screen. A shell tab in it shows its old screen the same
      way. The only word of it is the bar across the window.
- [ ] **Typing into it,** after an update from a build with this check or later: type into the
      old agent's pane and a shell in it, paste, click and scroll in a program that takes the
      mouse, and resize the window. Each goes through, the echo as prompt as in a new session,
      and the bar doesn't say "read only". After the first update onto this build, from one
      without it, the same sessions stay read only and the bar says so.
- [ ] **Restart all** across the window restarts every such run, and the bar goes: the agent
      resumes its conversation, with no "Claude was interrupted" when it had finished its turn,
      and each shell starts afresh, the old one's program ended.
- [ ] **Closing a run** still in the old server ends its sessions there (`pgrep -fa claude`
      shows no copy left for it).
- [ ] **No old server left:** once every run is restarted or closed, no old `ridged-* serve` is
      still running 11 minutes later (`pgrep -fa "ridged-.* serve"`), and
      `/tmp/ridgerunner-$(id -u)` has no socket left for it.
- [ ] **A dev build beside the installed app** (`scripts/dev.sh`, with the installed app
      quit) shows none of the installed app's sessions as its own.
- [ ] **Over SSH and in a container:** the same, for a workspace on a remote host.

## Editing

Tested with a hack that typed and saved for the test, so the keys themselves are untried.

- [ ] **Typing, undo and redo, selection with the mouse,** and input methods if you use any.
- [ ] **Ctrl+S** saves, and the tab's dot goes.
- [ ] **Find and replace:** Ctrl+F, then Ctrl+Shift+Enter replaces the next match and
      Ctrl+Alt+Enter replaces all.
- [ ] **An agent edits a file you're editing:** the bar shows; "Show diff", "Reload" (then an
      undo brings your edits back) and "Keep mine" each do what they say.
- [ ] **Closing a tab with unsaved edits** asks; closing its run names the file.
- [ ] **Quitting with unsaved edits,** by closing the window: they're back on reopening.
      Tested by killing the app after the half-second pause, not by closing it.

## Files and markdown

- [ ] **A double click** on a file in the changes view opens it in a tab; a click on a deleted
      file's ghost does nothing. A test trigger stood in for the click.
- [ ] **"Open ›"** over a diff opens the file.
- [ ] **"Source" and "Rendered"** switch a markdown tab between its text and its rendering,
      and edits made in Source show when you switch back.
- [ ] **Markdown's links:** a `#` link scrolls to its heading, a link to another file in the
      run opens it in a tab, and a web link opens a page tab.
- [ ] **Live reload keeps your place:** scrolled down a long file, an agent's edit updates the
      page without jumping to the top.
- [ ] **Selecting and copying** text from rendered markdown.
- [ ] **Light theme:** markdown, its code and its mermaid diagrams turn light with the app.
- [ ] **A README on a remote host or in a container** renders, with its web images but not its
      relative ones.
- [ ] **A click on a picture** shows it at its own size, around the point clicked; another
      click fits it again.
- [ ] **A picture wider than the tab, at actual size,** scrolls sideways with two fingers on a
      touchpad, with Shift and the wheel, and by its scrollbar along the bottom. A unit test
      covers its layout and a sideways scroll event.
- [ ] **Pinching a picture** on a touchpad zooms it smoothly around the fingers, on Linux and
      macOS. Unit tests cover the math and a pinch event; nothing was pinched by hand.
- [ ] **Ctrl and the wheel, or two fingers,** (Cmd on macOS) zoom around the pointer at a
      comfortable speed, and don't scroll the picture.
- [ ] **Ctrl+=, Ctrl+- and Ctrl+0** zoom a picture in its own tab and in Files, also
      right after opening it, with no click first. An SVG's Source, and a text file, don't
      take them.
- [ ] **The zoom chip's menu:** its buttons keep it open, its sizes close it, and so do Esc, a
      click elsewhere and a click on the chip. The menu and the chip were seen in the dev build
      on Linux on 2026-12-26, but not clicked.
- [ ] **"Source" and "Image"** switch an SVG tab between its text and its picture, and edits
      made in Source show in the picture when you switch back.
- [ ] **An animated GIF** plays, and stops when the window isn't in front.
- [ ] **A picture on a remote host or in a container** shows, and follows the file as an agent
      changes it.

PDFs, seen in the dev build on Linux on 2026-12-26, with scripts run in the viewer standing in
for clicks and keys: one in the worktree shows in Files and one outside it in a file tab;
one changed on disk shows again on the same page, zoom and place, after a half-written version
too; the viewer dropped and made again opens where it was; one over 32 MiB says so; Ctrl+S,
Ctrl+P and Ctrl+O do nothing in the viewer, and Ctrl+F opens its find.

- [ ] **Ctrl+click on a PDF's path** in a terminal opens it, in Files from the worktree
      and in a file tab from elsewhere.
- [ ] **The viewer's own controls:** pages, zoom, find, thumbnails and outline, by mouse and by
      keyboard, and selecting and copying text.
- [ ] **A web link in a PDF** opens a page tab. It didn't on 2026-12-26: the browser host never
      says that a link asked for a new window, on any page. The fix is on its own branch,
      `fix/links-open-new-tab`.
- [ ] **Light theme:** the viewer's toolbar turns light with the app.
- [ ] **A PDF on a remote host or in a container** shows, and follows the file.
- [ ] **"Save as…"** isn't in the menu of a file tab showing an image or a PDF, and its keys do
      nothing there: neither has text to save.

## Browser pages and pull requests

Tested against a page served on this machine, with `gh`'s answer faked and a test trigger in
place of the click on the pull request.

- [ ] **A real pull request:** in a run whose branch has one, the tab row shows its number,
      review and checks within a minute of showing the run, and they match GitHub.
- [x] **A click on its number** in the chip's panel opens the page in the pull request view.
- [ ] **A checkout** in a run's shell changes its branch in the run strip, and its pull request
      in the tab row (or takes it away, for a branch with none), within a second or two.
- [ ] **Signing in to GitHub** in a page tab, passkey prompts included, and still signed in
      after the app is restarted.
- [ ] **Clicking, scrolling, typing and copying and pasting** in a page.
- [ ] **A link that opens a new window** (`target="_blank"`) opens another tab in the run, as
      does any link clicked with the middle button or with Ctrl held. Seen in a dev build with a
      click sent to the page, in a page tab and in rendered markdown; what's left is a click
      with a real mouse, and sites that open their own windows, such as a sign-in. A window
      that has to talk to the page that opened it can't, as its tab is a page of its own.
- [ ] **A site's sign-in pop-up** shows the bar that says it may not finish, and an ordinary link
      to a new tab doesn't. Seen with test pages only; whether real sign-ins ask for a pop-up in
      the way the bar looks for is what's left.
- [ ] **A download** on a real site, such as a release's `.zip` on GitHub or a file a web app
      makes, shows the bar that says downloads aren't supported, leaves the page where it was
      and saves nothing; "Open in your browser" downloads it there. Seen with test pages only,
      with a stand-in for the system's browser.
- [ ] **Switching away from a page tab and back** keeps it as it was: same scroll, anything
      typed in a form, no reload. Likewise after switching to another run or workspace and back.
- [ ] **A hidden page is told so:** a video or animation in a page tab pauses or slows while
      another tab is shown, and the app's CPU drops back once it is.
- [ ] **A page left hidden half an hour** loads again when shown; one typed into first, or the
      page last shown, doesn't.
- [ ] **Low memory** drops hidden pages, longest hidden first, and the app stays usable.
- [ ] **The light theme:** a page that follows `prefers-color-scheme` turns light when the
      app does. Dark was checked.
- [ ] **A stacked branch:** with its pull request open against the branch below, the changes
      view's Branch mode shows only its own commits.
- [ ] **A narrow window:** a long page title ends in "…", the pull request's words go before
      "+ run" and "close run", and nothing hides under the agent sidebar.
- [ ] **On a Mac, Back to another site** shows the new page, with no frame of the old one left
      on screen or flashing between them. On Linux, a new web process's buffers were taken for
      the old ones and the old page stayed; that's fixed. The Mac's host copies frames into
      buffers of its own, so it shouldn't have that bug, but it copies only what changed, so a
      new page whose first frame doesn't redraw all of it could leave parts of the old one.
- [ ] **On a Mac, the caret in a text field:** type in a sign-in page's field and watch the
      caret blink for a while; no garbled pixels around it, and none elsewhere on the page.
      The host copied frames out of the Compositor's surfaces without locking them, so it
      could copy one the GPU hadn't finished; it locks them now. Built only on Linux, where
      that code isn't compiled.
- [ ] **On a Mac, boxes and borders hold still,** for the same fix: on a page that doesn't
      change, such as a sign-in "approve" page with a number in a bordered box, the box, its
      border and the rest of the page don't flicker. Before, that box flickered.

## Muting a page

Tried in the dev app with a test page playing a quiet tone: muted, Ladybird's stream gave
nothing, and unmuted it played the tone. Mute was kept with the tabs through a restart, those
not loaded included. The dev app was on a workspace not shown, so its window didn't redraw, and
the tab's speaker and menu weren't seen.

- [ ] **The speaker** shows on a page tab while it plays sound (Perilous Peter, say), after the
      title and before the ×, and goes about 3 s after the sound stops.
- [ ] **Clicking it** mutes the page: the sound stops, the game goes on, and the speaker turns
      into a bright crossed one. Clicking that unmutes it. The click neither selects nor drags
      the tab, and the tooltip says "Mute page" or "Unmute page".
- [ ] **A muted page that goes quiet** keeps a faint crossed speaker, and loses it once
      unmuted.
- [ ] **The tab's right-click menu** has "Mute page" or "Unmute page" between Rename and Close
      on a page tab, and the agent's, but not on a shell or file tab.
- [ ] **A page the agent opens starts muted:** ask the agent to open a page with sound (a video); its
      tab shows a bright crossed speaker and nothing is heard. Not tried: it needs a real agent.
- [ ] **The agent's page, quiet,** shows no speaker while its mute hasn't been touched, and its
      right-click menu still has "Unmute page". Unmuted and muted again, it keeps the faint
      crossed speaker, after a restart too.
- [ ] **A restart** brings a muted tab back muted, and an unmuted agent's page back unmuted.

## The agent's browser

Tried in the dev build on Linux on 2026-12-28 by running `ridged mcp` by hand in a run's agent
session, against a page served on this machine, with real clicks on a display of its own: tabs and
hidden pages opened, read, clicked, typed in, sized and closed; screenshots of tabs never shown,
hidden pages and ones that had slept; a covered button, a `confirm`, and pages opened by clicks
and by a script later; the toggle off and on; Open as you; the last page closed by hand, which
ended the browser and removed its profile; the browser killed, and started again by the next call;
and a restart. No real agent has used it, and nothing was tried on macOS.

- [ ] **A real agent:** ask Claude in a run to open a page and take a screenshot. Claude Code
      asks to use `mcp__ridgerunner__open`; the tab appears at the end of the run's row, not
      shown, and the screenshot is what the tab shows.
- [ ] **A real agent and hidden pages:** it opens one with `hidden` when it only wants a
      screenshot, a tab when you'd want to look, and closes what it opened when it's done.
- [ ] **An agent over SSH and in a container** uses the tools the same way, with the page on
      this machine.
- [ ] **Clicking and typing in the agent's tab yourself,** beside the agent.
- [ ] **Two runs' agents at once,** each with pages of its own: signing in to a site in one
      doesn't sign in the other.
- [ ] **A hidden page left for 30 minutes** is gone from `run`, and with the agent's last page so
      is its `zgx-ladybird-host --temporary-profile`.
- [ ] **On macOS,** closing the agent's last page ends its browser and removes its profile.
- [ ] **The agent's tab shown after it slept:** with an animated page in it, leave the agent
      idle a minute on another tab, then show the agent's tab. It shows the page as it is
      now, moving, not a frame from before it slept. Tested through `ridged mcp` with the tab
      off screen: the page was told it was hidden 30 seconds after the last call, and woken by
      the next.

## The agent closes runs

Tried in the dev build on Linux on 2026-12-28 by calling `close_run` through `ridged mcp` by hand,
from a stand-in agent, on runs with a page, a shell and a file open. No real agent has made the
calls since the fix.

- [ ] **In the installed app,** ask Claude in one run to close another whose branch isn't
      merged, with its worktree and branch. The first call is refused, and once you agree, the
      forced one closes it: the run, its worktree and its branch go, and the app stays up. The
      same for a run on screen, and for Claude's own.

## The agent shows a file or a page

Tried in the dev build by running `ridged mcp` by hand in a run's agent session, with typing
going on: files in the worktree and outside it, at a line and without one, a markdown file, an
HTML page, a missing file, a run off screen, and an agent filling the run. What was typed stayed
with the agent, or, typed in the tab the file replaced, went nowhere. A file of a type the app
doesn't know opened as its source, and one that's binary, too large or not readable was refused
with the reason, with no tab opened.

Web pages tried in the dev build on Linux on 2026-12-28, the same way: one opened, shown again in
its tab, and refused to `page` until handed over, as was a page opened by a link in one; and a
page the user had open already, still readable.

- [ ] **A real agent:** ask Claude in a run to "open" a file outside the worktree, such as
      `~/notes/plan.md`, without naming the tool. It uses `show`, not `open`, and the file
      shows in a tab of its own, rendered, with the keys still in the agent.
- [ ] **A real agent and web pages:** asked to open a page for you, it uses `show`, and the page
      has your sign-ins; asked to test one, it uses `open`.
- [ ] **On a remote host or in a container,** a file of the worktree and one outside it open.

## The agent starts a run

Tests covered the tool's arguments and refusals, and a stand-in `claude` given the prompt; no real
agent has called it.

- [ ] **A real agent:** ask Claude in a run to start a run for a follow-up. Claude Code asks to
      use `mcp__ridgerunner__start_run`, showing the branch, base and prompt; the answer gives
      the new branch and worktree.
- [ ] **It doesn't take the screen:** the new run appears in the strip, with the strip showing
      if the workspace had one run, and the run on screen stays shown, its agent keeping focus.
      The new run's dot shows it working.
- [ ] **The prompt arrives:** opening the new run shows its agent working on the prompt as its
      first message, a long one with quotes and several lines among them. Restarting the app
      afterwards resumes that conversation, without sending the prompt again.
- [ ] **In a devcontainer workspace:** the new run gets its container with the settings'
      defaults, and the answer comes once it's up; a container that fails comes back as the
      tool's error, naming the worktree made.
- [ ] **Refusals:** in a plain container's workspace, and with a branch that already exists,
      the agent gets an error that says why.
- [ ] **"Here" doesn't keep it in the run:** a fresh agent in a run, asked to "fix X here" for
      something unrelated to its branch, starts a run for it with `start_run` rather than
      editing in its own worktree, from the server's instructions alone, with no CLAUDE.md
      saying so. Try it in Claude Code and in Copilot.

## A new run and Tab

A test pressed Tab and Shift+Tab in a terminal under the editor's root; the real keys, the new
run and pages weren't tried.

- [ ] **A new run** opens on Changes, with no shell tab on its Bench; "+" and Ctrl+Shift+T open one.
- [ ] **Tab completes** in a shell and in the agent, and Shift+Tab reaches programs that use it
      (Claude Code's mode switch).
- [ ] **Tab and Shift+Tab in a page** move between its fields, not out of the page.

## A run's tabs

Built and type-checked, with a test for the state file; the clicks and keys are untried, and
the tabs weren't seen.

- [ ] **The ×** shows on the selected tab and the one under the mouse, and closes it; a file
      with unsaved edits still asks first.
- [ ] **A double click** on a tab opens its name for editing, with the blaze cursor: Enter keeps
      it, Esc drops it, an emptied name goes back to the title, and a click elsewhere keeps it.
- [ ] **A right click** opens the menu by the mouse, with Rename and Close; Esc or a click
      elsewhere shuts it.
- [ ] **Names come back** after quitting and starting the app again.
- [ ] **The selected tab's accent** runs along its top, as in the identity's window.
- [ ] **Dragging a tab** moves it, as the next section has it, and shows it from the moment
      the mouse goes down; a drag doesn't also rename it.
- [ ] **More tabs than fit** scroll sideways by the wheel or touchpad; a thin scrollbar shows
      along the row's bottom while the mouse is over it, and dragging its thumb scrolls the
      row. A tab dragged to an end scrolls the row that way.
- [ ] **Renaming a tab with a long name** keeps the field within the tab's width, with no "…",
      the name scrolling in it; a click in it moves the cursor without selecting or dragging
      the tab.

## A run's name

Built, with tests for naming once, renaming, the state file and the agent's tools finding a
run by name; the strip wasn't seen, and the clicks and keys are untried.

- [ ] **Walking a stack leaves the run's label as it was:** in a run of a stack, move up or
      down it from the chip's panel, or have the agent `git checkout` another branch; the
      run strip and the overview keep the branch the run started on, and the chip shows the
      new one.
- [ ] **Renaming from the strip:** a double click on a run's place opens its name for editing:
      Enter keeps it, Esc drops it, a click elsewhere keeps it, and an emptied name goes back
      to the branch the run started on, not the one it's on. A drag doesn't also rename it.
- [ ] **The name kept after a restart:** a renamed run, and one whose branch changed since it
      started, show the same names after quitting and starting the app again.
- [ ] **A run from before names** shows the branch it's on at the first launch with this, and
      keeps it after.

## Every row of tabs

The workspace tabs, the run strip and a run's tabs share one implementation. Tests drove a
drag through GPUI with simulated mouse events. The app was seen in a headless sway with nine
workspaces and eight runs: the workspace tabs stop at 140 pixels and overflow, the strip
scrolled to the run shown, and the runs' order was read and saved as left. A headless seat
has no pointer, so a real mouse and touchpad are untried.

- [ ] **Wheel and touchpad scrolling** on each of the three rows, with more workspaces, runs
      or tabs than fit; the thin scrollbar shows along each row's bottom while the mouse is
      over it, and its thumb drags.
- [ ] **The one shown is kept in view** on each row: choosing a workspace or run that's out of
      sight, by Ctrl+Shift+J or the overview, scrolls it in.
- [ ] **The fixed items stay put:** the overview's tab and the title bar's "+", the strip's
      "+", and the run's "+" and controls.
- [ ] **The feel of a drag:** the tab follows the mouse along its row only, at the row's
      height, however far the mouse wanders up or down; the others slide aside, smoothly at
      60 Hz, as it passes their middles; let go, it settles into place without a jump. A
      press that barely moves is still a click.
- [ ] **A press shows a tab** on each row, the overview's tab too, before the mouse comes up;
      a double click on a run's tab still renames it.
- [ ] **A clicked tab has the keys** on each row, with a real mouse: typing goes to the shell,
      file, scratchpad or page shown, the arrows move in Files, and Page Down scrolls
      rendered markdown, on a tab's first click after a restart too. Seen in the dev build on
      Linux, in a headless sway with simulated clicks, on 2026-12-28.
- [ ] **A press on a ×** closes on release without showing or dragging its tab, on each row.
- [ ] **Ctrl+Alt+PageUp and PageDown** move the run's tab shown one place, sliding, from a
      terminal and a page, and stop at the ends. A test call stood in for the keys.
- [ ] **A dragged tab held near an end** scrolls the row that way, the others still making
      room as new ones pass under it.
- [ ] **The order after a restart:** reorder workspaces, a workspace's runs and a run's tabs,
      quit and start the app again; all three come back as left.

## Moving between runs

A test checked the wrapping; the keys themselves are untried.

- [ ] **Ctrl+Shift+PageDown** goes to the workspace's next run and **Ctrl+Shift+PageUp** to the
      one before, from the last back to the first and the other way, as a click in the run
      strip does, with the run's tab focused.
- [ ] **In a terminal running a full-screen program** (vim, less, htop, Claude Code), the keys
      still change runs, and the program doesn't get them.
- [ ] **With one run,** and **in the overview,** they do nothing.

## Files and Changes

Built and type-checked, with tests for the gutter's marks and the state file. Split into two views
on 2026-12-28, when both, "Diff" and "File" between them, an edit in Changes, the menus and
the new file's field were tried in the dev build on Linux, on a display of its own.

- [ ] **One click** shows a file and puts it in the open list in italics; the next click
      replaces it; a double click keeps it and puts the cursor in its editor.
- [ ] **An edit** keeps a previewed file, and its dot shows in the list, over the file and on
      the icon of Files in the run's bar.
- [x] **A modified file** is its diff in Changes and itself in Files, with its changed lines
      marked in the gutter: green added, yellow changed, red where lines went. "Diff" and "File"
      go between the two, on that file.
- [x] **An added file** is itself in Changes too, every line marked green in the gutter. An
      edit there opens it in Files, kept, with the dot on the icon of Files.
- [ ] **A renamed file** has its old name in the list, its diff in Changes, and "Diff" in Files.
- [ ] **The marks keep up** when an agent edits the file while it's shown.
- [ ] **Closing** from the ×, a middle click or the right-click menu; a file with unsaved edits
      asks first, and closing its run names it.
- [ ] **"Open in a tab"** in the right-click menu opens the file in a tab of its own.
- [ ] **A link** to a file in rendered markdown opens it in Files.
- [ ] **Keys in the editor** don't reach the tree: typing j, k or 1 to 3 in a file edits it.
- [ ] **After a restart** the view, the open files and the file shown in each view come back; the file
      tabs you had before stay tabs.
- [ ] **The modes** in Changes change the badges and the gutter marks in Files too; 1, 2 and 3
      do nothing in Files.
- [ ] **↑ and ↓** go through every file the tree shows in Files, and the changed ones in Changes.
- [ ] **No flashing** while an agent works: the tree, in Files and in Changes, keeps its rows while it
      updates, and changing modes keeps the last mode's files until the new ones are in.
- [ ] **The edges drag:** between the tree and the shown file, and over the Open header,
      with the resize cursor and the accent on hover; a click on an edge doesn't fold or select
      anything.
- [ ] **The sizes** are the same in every run and come back after a restart.
- [ ] **The Diff view's scrollbar** looks and behaves like the source view's: as wide, in the
      same colors, shown at the same times; its thumb drags, a click on the track moves it, and
      a diff wider than the pane has the sideways one too, the pinned `@@` line following it.
- [ ] **A branch with no shared history** with its base: Changes in Branch mode says so in a
      sentence, with Show Uncommitted and Show Unstaged buttons that switch modes, and the run's
      icon has no count; Files still has every file, unbadged. Check a shallow clone's note too.

## Sticky lines

Built and type-checked, with tests for which lines are pinned; none was seen.

- [ ] **Scrolling a long file** (Rust, a big HTML page) pins its enclosing lines at the top, as
      VS Code does, highlighted like the editor, with their numbers right over the editor's
      (not moved up against the code), and only a soft shadow under them, no rule.
- [ ] **A scope's first line scrolling up** stops under the pinned lines and stays there,
      without hopping onto them as it's pinned.
- [ ] **A scope's end coming up** pushes its pinned line up smoothly, sliding under the line
      over it, rather than it vanishing a line at a time; in a diff, the next `@@` line pushes
      the pinned one out the same way.
- [ ] **Code with braces on their own lines** (`crates/browser/engine/host/main.cpp`) pins
      the function's line, not the lone `{` under it, leaving room for the `if` inside.
- [ ] **Scrolling sideways** moves the pinned lines' text with the editor's.
- [ ] **A click on a pinned line** scrolls to it, just under the lines pinned over it.
- [ ] **A diff scrolled into a hunk** pins that hunk's `@@` line, with the function git names;
      a click on it goes to the hunk's top.
- [ ] **Markdown shown rendered,** and the unsaved-edits comparison, have none.

## The agent sidebar

- [ ] **⇥ closes it** whatever has the focus, and ⇤ opens it with the agent focused.
      Ctrl+Shift+A still opens it, focuses the agent, or closes it from the agent.
- [ ] **Its left edge drags** to resize it, over the agent's terminal, and the width comes back
      after a restart.
- [ ] **⇤ in its header** widens it to fill the run, the tabs hidden; ⇥ there brings back the
      sidebar at its width. Ctrl+Tab or Ctrl+Shift+T while wide shows the tabs again.
- [ ] **After a restart** the agent comes back as it was left: collapsed, a sidebar or wide.

## Text fields

All five are now gpui-component's input; built and type-checked, but none was typed in. The
keys were the risk: the input takes some before the app, so the app takes back those its
dialogs use.

- [ ] **In each field** (a tab's name, the new branch, the SSH host, the folder, the folder
      browser's filter): typing, ← →, Home and End, Shift to select, double click a word,
      Ctrl+A, Ctrl+C, Ctrl+V, Ctrl+Z, and Backspace and Delete.
- [ ] **The cursor** is a blaze-orange bar, and opens after text already in the field (a tab's
      name, a host gone back to).
- [ ] **Enter and Esc** still go on and back in each dialog, and keep or drop a tab's name.
- [ ] **↑ ↓** still pick in the host list, the browser's folders and the new run's branches;
      **Tab** still switches the new run between a worktree and the checkout, and types no tab
      in any field.
- [ ] **In the browser:** → goes into the folder picked, and ← or Backspace with nothing typed
      goes up; with text typed, ← moves the cursor.
- [ ] **A branch name** refuses a space or other characters git won't take.
- [ ] **Browse…** on this machine puts the folder picked in the field; Choose in the browser
      does too, and the field then has the keys again.
- [ ] **The editor in Files** still takes ↑ ↓ ← → and Tab as before, with no dialog
      open, and its cursor is now blaze orange too.

## The identity in the window

Seen in the house, warm, green, bloom, wool and high-contrast themes from state files and a
test trigger that stepped the pair; the desktop's own light and dark weren't switched.

- [ ] **Reading all day** in the theme you'd pick: the interface in Atkinson Hyperlegible
      Next, terminals and code in JetBrains Mono.
- [ ] **Mermaid diagrams in a light theme** and in high contrast; only the dark ones were seen.
- [ ] **A passkey prompt in a page** is drawn in the theme, with the blaze cursor in its PIN
      field.
- [ ] **When the app is packaged:** the fonts' licenses go with it: `identity/fonts/OFL-*.txt`,
      as the OFL asks of a program that bundles them, and `crates/term/fonts/`'s license and
      list of icon sets, which credits the CC BY ones.

## Stacks and the run following its agent

Tried in the app on a local `gh stack` with no remote: the chip's place ("2/3"), "needs rebase", Branch
mode against the branch below, following a `gh stack up` run outside the app, the branch below
moving in another checkout, and the run following a `CwdChanged` sent by hand to another
worktree and back, also across a restart. The rest needs clicks, GitHub or a real agent.

- [ ] **The chip's panel:** a click on the chip opens it under the chip; the stack runs
      from the top branch down to the trunk, the run's branch marked; Esc, a click outside or
      the chip again closes it.
- [ ] **The panel lines up with the chip:** clicked at the chip's left end, its middle and
      its right end, the panel's right edge is on the chip's every time, just below the tab
      row; and the ⋯ menu's right edge is on the ⋯'s. Resizing the window with the panel
      open, it stays on the chip, and in a window narrower than the panel it stays in the
      window. A test checks the placement; real clicks and the look are untried.
- [ ] **The chip fits its branch:** on "master", and on a branch of a letter or two, the ▾
      ends the chip with no empty room after it or after the branch. On a long branch in a
      narrowing window the tabs go first, then the branch shortens to "…", and the ▾, the
      place in the stack and the pull request stay whole. A test checks the sizes; the look
      is untried.
- [ ] **A branch in the panel** moves the run there through `gh stack checkout`; the run's own
      branch doesn't take a click.
- [ ] **Add to stack** opens a field in the panel: Enter adds the branch on top through
      `gh stack add`, Esc drops it. What `gh stack` refuses shows as a notice, such as adding
      from a branch that isn't the top, if it does refuse that.
- [ ] **Create stack,** on a branch in no stack with gh stack installed: the same field, and
      Enter makes the branch the bottom of a new stack with the new one on top, checked out;
      the chip then shows "2/2" and the panel the stack. On the trunk itself the new branch
      alone is the stack ("1/1").
- [ ] **Create stack without gh stack,** on a branch in no stack, in a repository on GitHub: the
      row is grayed out and takes no click, with "Needs gh stack, which isn't installed.", the
      command, Copy and Fix with AI, and the chip has no amber. Seen in the dev build on Linux,
      on a headless display: Fix with AI had Claude install it, and the row worked when the
      turn ended. In a repository elsewhere the row isn't there. Light themes and a Mac are
      untried.
- [ ] **A stack made on another machine:** with a stack of two or more pull requests pushed
      from elsewhere and none of it here, start a run on one of its branches ("A branch that
      exists", or `start_run`'s `existing_branch`, such as `origin/<branch>`). A moment after
      the run opens, its other branches are local, the chip shows "n/m" for the branch the run
      opened on, and the panel lists the whole stack. The run stays on that branch, and a
      branch of the stack checked out in another worktree doesn't stop it. A branch in no
      stack opens as before, with no notice.
- [ ] **Get the whole stack** on a run opened before this change, on a branch of a stack
      made elsewhere: opening the chip's panel shows "Get the whole stack" with how many
      branches the stack has, in place of Create stack; a click brings the stack, and the
      chip then shows "n/m". Without gh stack the chip says "no gh stack" instead.
- [ ] **The ⋯ menu,** with one run: New run opens the new-run dialog, Close run asks to close
      it. With two runs or more it isn't there, as the run strip has both.
- [ ] **A pull request's number** in the panel opens its page in a tab, or shows its tab.
- [ ] **The panel's pull request is current:** with the panel closed, let a check finish or a
      review land on GitHub; clicking the chip shows it in the panel and the chip within a few
      seconds, without waiting out the minute.
- [ ] **gh's problems,** on a repository on GitHub: with gh off the PATH the chip says "no
      gh" and the panel has Open, for cli.github.com, and Fix with AI; signed out, "gh signed
      out" and `gh auth login` to copy, with no Fix with AI; without gh stack on a branch in a
      stack, "no gh stack". A folder with no remote on GitHub says nothing of gh.
- [ ] **Fix with AI** puts the request in the agent's prompt and sends it, as if typed, and
      shows the agent; when the agent's turn ends with gh installed, the warning goes.
- [ ] **The pull request tab follows the run:** on a stack pushed to GitHub, ↑ with the pull
      request's page open takes that tab to the next branch's pull request, its Files tab
      included.
- [ ] **GitHub's stack menu** in that tab, and Shift+J and Shift+K, go to the other pull
      requests and leave the run on its branch.
- [ ] **The agent's own `cd`** into a stack sibling's worktree moves the run there, in a real
      Claude Code session on a run in a stack: have the agent `cd` into the worktree of another
      branch of its stack, and the run's tab shows that branch and its files. A subagent
      working there doesn't move it.
- [ ] **A `cd` into an unrelated worktree** leaves the run where it is: have the agent run
      `cd <repo>.worktrees/<another run's worktree> && ls`, on a branch in neither the run's
      stack nor its own, and the run's tab keeps its branch and files. The same for a run in
      no stack, with any other worktree, the checkout on the default branch included.
- [ ] **A stack made with plain git:** with a run on a branch made with `git checkout -b` on
      top of another branch that has a worktree of its own, and no `gh stack`, have the agent
      `cd` into that other worktree: the run moves there.
- [ ] **An unsaved edit** in the run when its agent moves: the run stays, and a notice says
      the agent moved.
- [ ] **A worktree outside `<repo>.worktrees/`:** in a real Claude Code session, have the
      agent make one elsewhere (`git worktree add /tmp/… <commit>`) and `cd` into it: the run
      stays where it is, its tab's branch and files unchanged.
- [ ] **Back where it began:** with the run moved to another worktree, close that worktree
      (close the run it belongs to, removing it, or `git worktree remove` it): the run goes
      back to the worktree it began in, its tab showing that branch and its files, within a
      second or two, and stays there after a restart.
- [ ] **Removed while the app was closed:** move the run, close the app, remove the worktree
      it moved to, and open the app again: the run comes back where it began.
- [x] **A new shell after the run moved** starts in the run's new worktree, and where the run
      began when that worktree has been removed since, rather than in `/`.
- [ ] **The agent after a restart,** once its run has moved: its terminal still resumes where
      the run began.
- [x] **A shell left behind:** with a shell open in the run's worktree and the agent moving to
      another, a bar across the shell says "This shell is still in … ; the run moved to …"
      within a second or two. Follow types the `cd` into the shell and the bar goes; × hides it
      until the run moves again.
- [x] **A shell whose worktree was removed:** remove the worktree a shell is in with
      `git worktree remove` while the run is in another; the bar says "This shell's folder
      was removed; the run is in …", and Follow takes it there.
- [x] **No bar when it makes no sense:** after a `cd` of your own out of the worktree, and
      while a program runs in the shell (`less`).
- [ ] **No bar in a container:** a run in a container shows no bar on its shells, and its new
      shells start where it began.

## Restoring after a restart

- [ ] **A closed shell stays closed:** close a shell tab and close the window at once; after
      reopening, the shell isn't back.
- [ ] **A new shell is kept through a crash:** open a shell, wait a second, `kill -9` the app;
      after reopening, the shell's tab is there with its output, and the next new shell is
      a fresh one.
- [ ] **Files through a crash:** show a file from the tree, edit it so it's kept,
      then `kill -9` the app a second later; after reopening, the run is on Files, and the file
      is in the open list with its edits.
- [ ] **A logout:** make a change (a tab chosen, a shell closed), wait a second and log out;
      after logging in again, the change is there.
- [ ] **A state file that doesn't read:** with the app closed, break `state.json` (a stray
      character); the app opens empty, says the file was moved aside and where, and
      `state.json.bad-<time>` holds what was there.
- [ ] **A workspace that doesn't read:** with the app closed, rename `path` in one saved
      workspace; the others open, the app says one was left closed, and after a quit that
      workspace is still in `state.json` as edited.

## The page bar

Built and drawn in the app; a keyboard test couldn't put the focus in the page, so the clicks
and keys are untried.

- [ ] **Back, forward and reload:** gray when there's nowhere to go; reload turns into Stop,
      with a moving line under the bar, while a page loads. Shift-click reloads without the
      cache, as Ctrl+Shift+R does.
- [ ] **The address:** shows the page's address and favicon, and follows links clicked in the
      page. Ctrl+L selects it, Enter loads what's typed (`localhost:5173` gets `http://`,
      `github.com` gets `https://`), Esc puts the address back. Words with spaces load nothing.
- [ ] **Zoom:** Ctrl+=, Ctrl+- and Ctrl+0, and the ⋯ menu's − and +. The chip shows the zoom
      while it isn't 100%, and clicking it resets. The zoom holds when following a link to
      another site.
- [ ] **The ⋯ menu:** reload without the cache, Copy address, and Open in your browser, which
      opens the system's browser. A click outside closes it, as Esc does.
- [ ] **Find in page:** Ctrl+F, or Find in page in the ⋯ menu, opens a box at the page's top
      right with its text selected; typing finds as you go, with "2 of 3" or "No results",
      Enter and Shift+Enter (or the arrows) go to the next and previous match, and Esc or ×
      closes it and takes the highlights away. A click in the page takes the highlights away
      but leaves the box and its count, and Enter brings them back, as in Ladybird's browser.
      Checked that a find answers with its count and highlights; the keys are untried.
- [ ] **The link under the pointer** shows in the page's bottom-left corner, and goes when the
      pointer leaves it.
- [ ] **An agent's page** has the bar too, with "agent's profile" before its address; clicking
      that says what it means and has Open as you, and it leaves the address readable in a
      narrow tab.
- [x] **The "+" menu:** "+" at the end of the run's tabs opens Shell and Page. Shell opens a
      shell as "+" did; Page opens a blank page tab with the keys in its address field, so
      typing an address and Enter loads it. Tried in the dev app: it works.
- [ ] **Page size:** the size button's menu forces Phone, Tablet, Laptop or Desktop; the page
      lays out at that width (a site's phone layout shows) and is centered, drawn smaller when
      it doesn't fit, with its size and scale under it; the button lights and a chip shows the
      size, and clicking the chip or Fit the tab goes back. Custom takes a typed width and height
      (Enter in either field), and Rotate swaps them. Seeded from the state file and checked
      drawn at 21% and 89%, the page reporting the size asked; the menu itself is untried.
- [ ] **Clicking in a page drawn smaller** lands where the pointer is, and the wheel scrolls
      it. The agent's clicks and typing were checked at 89%; the mouse is untried.
- [ ] **A narrow page tab** with the zoom and size chips both showing still leaves the address
      readable enough. In a 450-pixel tab the address shows only about 15 characters.

## Handing a page to the agent

Built; the tools in a handed-over page are untried against a real page.

- [ ] **The robot on the bar** lights when clicked, the tab gets a robot mark, and the page an
      accent edge; clicking it again takes all three away. A page the agent opened starts with it on.
- [ ] **Refused until handed over:** ask the agent to click in one of your pages; it's told the
      tab isn't shared with it, and that you can turn on "Let the agent use this page".
- [ ] **`run`** marks a handed-over page as handed to the agent.
- [ ] **In a handed-over page,** with `tab`: `open` loads and waits, `read` gives the text or an
      element's, `click` hits the element (scrolled into view first, and at a zoom other than
      100%), `type` types into a field and `submit` presses Enter, `screenshot` is what the tab
      shows, and `console` gives what was logged, while loading too.
- [ ] **What a click says there:** a button under an open dialog of the page's isn't clicked, and
      the agent is told what covers it; clicking an option chooses it; and opening an address
      nothing answers at is an error saying so.
- [ ] **A dialog in a handed-over page:** the agent clicks a button that calls `confirm()`; it's
      told what the dialog said and that it was canceled, and the page goes on.
- [ ] **The tab's mark pulses** while the agent acts there, and stops after.
- [x] **The agent's `size`:** asked for a tablet size, the agent sets it, the page's bar shows
      the chip and the lit size button, and a screenshot after is at that size. Tried by asking
      the agent in the dev app: it worked.
- [ ] **Shrinking a page redraws late:** Ladybird lays a page out at a smaller size at once but
      draws it about three seconds later, so a smaller forced size, or a narrower window, shows
      the old frame until then. Whether that's bad enough to look into.
- [ ] **On GitHub,** in the pull request's tab handed over, the agent can write a comment as
      you, and can't once you take the page back.


## Opening paths and addresses from a terminal

Tests moved the pointer and clicked with Ctrl held over a terminal's text; opening what was
clicked in the real app is untried.

- [x] **Ctrl over a path** in the agent's output, such as `crates/app/src/main.rs:12`,
      underlines it and shows a hand; letting go of Ctrl takes them away. A word that names no
      file, such as `e.g`, isn't underlined.
- [x] **Ctrl+click on a file of the worktree** shows it in Files, its cursor on the
      line given and that line about a quarter of the way down, both for a file not open yet
      and for one already open. Tried: a file not open didn't scroll to its line, and one
      open left the line on the bottom edge; both fixed, with tests, and then both worked.
- [x] **Ctrl+click on a file outside the worktree,** such as `~/.bashrc`, opens a file tab of
      its own, named by the file, at the line given. Tried: a tab restored after a restart, not
      shown since, didn't go to its line; fixed, and still didn't. A file read before its
      editor was first drawn waited a frame, and the frame's callback couldn't reach the window;
      fixed again, and then it worked.
- [x] **Ctrl+click on an image,** such as `/tmp/shot.png`, opens a file tab of its own showing
      the picture, and one in the worktree, a PNG or an SVG, shows in Files.
- [ ] **Ctrl+click on an image on a remote host or in a container** opens it in a file tab the
      same way, where it used to say "Can't show a remote host's image".
- [x] **Ctrl+click on an HTML file,** such as a report under `target/`, opens a page tab showing
      it.
- [x] **Ctrl+click on a web address** opens a page tab, or shows the one already on it. Tried:
      it worked, then stopped after a change that opened it from within the click's update of
      the window, as a program's own hyperlink did too; fixed, and then both worked.
- [x] **In Claude Code,** which takes the mouse, Ctrl+click opens the link and Claude Code
      doesn't react to the click; a plain click still reaches it.
- [x] **In a shell after `cd`,** a relative path opens from the new folder, in any shell: from
      what the shell reports (OSC 7), else from the folder `ridged` reads for it. Tried in bash:
      it looked in the run's folder; fixed, and then it worked.
- [x] **A file tab of a file outside the worktree** comes back after a restart.
- [ ] **Ctrl+click on a path that isn't there,** such as a branch name or a deleted file, shows
      "No file at" and the full path in a note just above the pointer, which fades after about
      two seconds; on the top lines it shows below the pointer, and in the narrow agent sidebar
      the path gives up its middle folders to fit. Moving the pointer well away fades it at once.
      Tried: near the sidebar's right edge it ran off it; fixed, and then that worked. Scrolling,
      in Claude Code, left the note where it was over other text; it now keeps to its row and
      fades once the row is gone, and that's not yet tried.

## Choosing the agent

Built as a prototype: Copilot's CLI wasn't installed where it was built, so its flags and hooks
are from GitHub's docs, untried.

- [x] **The first launch's question:** with no `default_agent` in the state file, "Which
      agent?" opens over everything; a click or 1 or 2 answers it, and it doesn't come back.
- [x] **Settings' "New runs' agent"** changes it, by click and by ←→.
- [x] **The new-run dialog's Agent** starts from the default, and the run gets the one picked.
- [x] **A run on Copilot:** `copilot` starts in the agent's sidebar, with the app's tools
      (`/mcp` lists `ridgerunner`), and `~/.copilot/hooks/ridgerunner.json` is written.
- [x] **Copilot's dot:** working while it works, needs you at a permission prompt, done when
      it stops. Does `notification` fire for permission prompts, and does `ask_user` name its
      question tool?
- [x] **Copilot resumes after a restart:** kill `ridged`, relaunch; the run shows the same
      conversation, by the id its `sessionStart` hook reported.
- [x] **A first prompt for Copilot,** from another agent's `start_run`, arrives whole.
- [ ] **The marks:** Claude's orange sparkle and Copilot's goggles, sharp at their sizes, in
      the question, the new-run dialog, the agent's bar and the switch question, in a dark
      theme and a light one.
- [ ] **Grayed out when not installed:** with one agent missing (disable it in mise, or
      rename it on the path), it's grayed out and can't be clicked or keyed in the question,
      the new-run dialog says it isn't installed there and starts on the other, and the
      switch question says so and won't switch. Install it again: a reconnect, or a
      relaunch, ungrays it.
- [ ] **The first launch's question stands alone:** nothing of the add-workspace dialog
      shows round its edges.
- [x] **Switching from the bar:** clicking the agent's name asks; Enter switches, Esc cancels;
      the old agent's process ends (`ps`), the new one starts fresh, and the switch survives a
      restart.

## Closing runs, their worktrees and branches

- [ ] **A stacked run whose lower pull requests are merged on GitHub:** in a scratch
      `gh stack` repository, merge the bottom pull requests (a squash merge), then close the
      run. The dialog lists the worktree, then each branch from the top of the stack down;
      the merged ones are ticked ("merged by pull request #N"), the open one isn't, with its
      commit count. "Close and delete" removes the worktree and deletes the ticked
      branches, with no notice, and `git branch` no longer lists them.
- [ ] **A worktree with changes starts unticked,** with "N uncommitted changes, so it's
      kept", and the branch checked out in it has no box ("stays with it") until the
      worktree is ticked by hand, when the note turns red.
- [ ] **Ticking an unmerged branch by hand** deletes it anyway; unticking a merged one keeps
      it; "Close only" keeps the worktree and every branch.
- [ ] **The keys:** ↑↓ move through the list and the box, Space ticks, Enter closes and
      deletes, Esc cancels.
- [ ] **"Don't ask again":** tick it and close; the next close of a run whose worktree is
      clean and whose branches are all merged closes with nothing shown, and one with a
      change or an unmerged branch shows the dialog. Settings show it as "Closing a run",
      with "Still asks when something isn't merged or clean" beside it, and unticking it
      there brings the dialog back.
- [ ] **The buttons fit in a narrow window:** close a run on a long branch name in the
      default window, then in a window a little over 400 px wide. "Close only" and "Close and
      delete" stay inside the dialog, each on one line, on the right; the key hint wraps
      beside them, and in the narrow window moves to a line of its own above them. The
      dialog itself stays inside the window, and a long branch name in the list wraps
      rather than pushing its note out.
- [ ] **The run in the workspace's checkout,** on a stack branch: the dialog offers the
      stack's other branches, not the one checked out.
- [ ] **The notice** after a close names each branch kept that was ticked, with why, and
      nothing for what was unticked.
- [ ] **A branch gone already:** open the close dialog, then from a terminal outside the app
      run `git -C <worktree> switch --detach` and `git branch -D` the branch; close and delete:
      no notice, not "Kept the branch".
- [ ] **A squash-merged pull request** counts as merged: the branch's tip is the pull request's
      head on GitHub. Untried: the tests have no GitHub remote.
- [ ] **Settings' rows,** "Closing a run" with its box and "Runs by the agent" with its three
      choices, fit the dialog and work with the keys.
- [ ] **The agent closing its own run** with `close_run`: Claude Code shows the answer before
      its session ends, and no notice follows when the worktree and branch go as asked.
- [ ] **The agent closing another run** by its branch or folder, and each refusal: uncommitted
      changes, unsaved edits, an unmerged branch, the checkout's worktree, and the setting at
      Start or Off. Its answer gives the deleted branch's commit and the `git branch` command,
      which works, while the window shows no notice.
- [ ] **The agent closing a stacked run** with `delete_branch`: the stack's other merged
      branches go too, an unmerged one is kept and named in the answer, and the window shows
      no notice for it.
- [ ] **A run closed while its agent builds:** have the run's agent start `cargo build
      --release` in its worktree, then close the run with its worktree ticked while the build
      runs. The worktree's folder goes, with no notice, its ticked branches are deleted, and
      `pgrep -af cargo` lists no cargo or rustc of that worktree. The same with the build run
      by `scripts/dev.sh` in one of the run's terminals.
- [ ] **What a closed terminal tab or a switched agent started ends with it:** run
      `sleep 600 &` and `setsid sleep 600` in a terminal tab, then close the tab: `pgrep -af
      "sleep 600"` lists neither. The same for a command the agent left running in the
      background, after switching the run's agent, and after closing the workspace.

## Starting a run on what exists

- [ ] **The new-run dialog's four setups:** Tab goes through them; ↑↓ pick in each list; the
      field shows only for New branch.
- [ ] **A branch that exists:** picking it first fetches the remotes ("fetching…" by the
      heading), then lists local branches in no worktree and remotes' branches without a local
      one; a remote's branch starts a run on a local branch tracking it.
- [ ] **A fetch that would ask for a password** fails and says so, rather than hanging.
- [ ] **A worktree that exists:** only those no run has open are listed; starting one opens a
      run there. In a devcontainer workspace, both setups go to the credentials page.
- [ ] **`start_run` with `existing_branch` and `worktree`,** and its refusals: a worktree open
      in a run, a path that isn't one of the repository's worktrees, and the setting at Off.

## A `ridged` for each platform

- [ ] **A Linux aarch64 host** over SSH, such as a Raspberry Pi or an ARM cloud machine: the
      app copies `ridged-linux-aarch64` there (`~/.cache/ridgerunner/ridged-<build>` is an
      aarch64 ELF) and its files, terminals and git work.
- [ ] **An x86_64 host and an aarch64 one open at once,** each with its own build.
- [ ] **A host the app has no build for,** such as an Intel Mac over SSH: the workspace says
      "this app has no ridged for Darwin x86_64" and names the builds it has.

## Releases and installing them

Built by `.github/workflows/release.yml`; tried only as far as CI builds them.

- [ ] **The Mac install on a managed Mac:** the `curl … install.sh | sh` line in docs/install.md puts
      `Ridgerunner.app` in `~/Applications`, and it opens from Finder and Spotlight with its
      icon, with no Gatekeeper prompt. `xattr -l ~/Applications/Ridgerunner.app` shows no
      `com.apple.quarantine`.
- [ ] **What allowlisting does:** `santactl status` on a managed Mac, and whether Santa or another
      tool blocks the app or `ridged` as it starts.
- [ ] **`ridge` in Terminal** on the Mac, through the `~/.local/bin` link, finds the bundle's
      `ridged` and Ladybird, and opens a folder given to it.
- [ ] **A local workspace on the Mac:** the app copies `ridged-macos-aarch64` to
      `~/.cache/ridgerunner`, and terminals, files and git work; a shell's folder follows `cd`
      (`proc_pidinfo`), and a shell left in a removed worktree gets the left-behind bar.
- [ ] **The Mac reaching a Linux host** over SSH, which gets the Linux build of `ridged`.
- [ ] **Cmd+click** opens a path in a Mac terminal, where Linux uses Ctrl+click.
- [ ] **A page tab on the Mac:** Ladybird starts from the bundle, a page loads and draws, and
      GitHub signs in.
- [ ] **The Linux install** from the same line: Ridgerunner in the launcher with its icon, and
      `ridge` on the PATH; run again, it updates in place.
- [ ] **A Linux tarball unpacked anywhere** runs as `./ridgerunner/bin/ridge`, finding its
      `ridged` and Ladybird beside it, on x86_64 and on aarch64.
- [ ] **Ladybird built for a baseline CPU** runs on an older x86_64 machine without AVX-512.
- [x] **The extension's first release:** pushing `extension-v0.1.0` publishes "Browser extension
      0.1.0" with two zips and `SHA256SUMS`, and `gh attestation verify` passes on each zip, as the
      top of `extension-release.yml` has it. Tried with the release itself: the checksums match
      too.
- [x] **The app stays the latest release** after it: `gh release view -R ckedwards/ridgerunner`
      names a `v*` tag. It gave v0.1.5, and the app's `releases/latest/download` address answers.
- [ ] **The install line after it:** the one in docs/install.md still installs the app.
- [ ] **The app's next release after the extension's** has notes that start from the app's last
      release, not from the extension's.

## The link to a big worktree on a Mac

`ridged` now sets up a watch, writes to a terminal and lists folders off the loop that answers
the app's pings, and adds a worktree's folders to the watch in one batch. Tests show a ping
answered during a slow watch and a stuck terminal, on Linux; the Mac's FSEvents, where adding
folders one at a time was slow, is untried.

- [ ] **On a Mac, in the large work repository,** "Can't reach local, trying again" no longer
      flashes under the workspace tabs, while the workspace opens or after.
- [ ] **Changes still show there:** an edit, a new file in a new folder, and a commit reach
      Files.

## ridged looking at a folder without changing it

Tested: a `git status` from `ridged` no longer rewrites the index, and a file git only opens or
reads isn't heard as a change.

- [ ] **No loop in a quiet folder:** with `u1-stuff` open in the installed app, after updating
      it, `ridged` stays near idle, and no `git diff` runs over and over in that folder
      (`pgrep -fa "git -C .*u1-stuff"` stays empty between looks).

## ridged keeping its files over a day

Tested: the same git or gh read asked hundreds of times at once runs one at a time, with one
more run after it, so threads and open files stay flat rather than one each per request.

- [ ] **A flat count over a day:** with the installed app updated and used as usual for a day,
      its `ridged serve` holds about as many files at the end as an hour in
      (`ls /proc/<pid>/fd | wc -l`, the pid from `pgrep -f "ridged-.* serve"`), and run tabs
      keep their branch names rather than flickering to "worktree".

## The app's memory with pages hidden

Tested: a page not drawn holds its newest frame and no other, however many come, and draws
the newest when shown. Measured in the dev app: a hidden page repainting at 60 frames a second
left it flat at 135 MB for 3 minutes, where it had grown 2.4 GB in 5 seconds.

- [ ] **Flat over an hour:** with the installed app updated, a few pages open in tabs not shown
      (in other runs and workspaces too, one of them animating or with a clock), its memory stays
      about where it was after the first few minutes (`grep VmRSS /proc/$(pgrep -x ridge)/status`).
- [ ] **Shown again at once:** going back to one of those pages shows what it shows now, not an
      old frame or a blank.

## ridged letting go of folders

Tested: `ridged` keeps one watch per folder for each connection, and its files and threads go
when the app unwatches the folder or the folder is removed. The app unwatches a folder once
nothing open shows it: no run's files tab, and no file tab from it.

- [ ] **Closing runs frees their watches:** in the installed app, after updating it, open a few
      runs in new worktrees, then close them and remove their worktrees. `ridged` then holds no
      more inotify files than the folders still open (`ls -l /proc/<pid>/fd | grep -c inotify`,
      with `<pid>` from `pgrep -f "ridged.* serve"`).
- [ ] **A run moved to another worktree** stops watching the one it left, and its files tab
      still shows changes in the new one.

## Full text on hover

Tested: whether text is cut off, from its shaped width against its box's, and where a path or
branch name breaks in the tooltip. The hovering itself is untried.

- [ ] **Cut-off text shows whole on hover,** after a moment, in a narrow window: the stack
      panel's pull request titles and branches, the chip's branch, a long workspace name, a
      tab's title, the files tree's names, an open file's name or folder (its whole path), the
      file header over a diff, and a long command in the chip panel's note.
- [ ] **Text that fits shows no tooltip,** in the same places with the window wide.
- [ ] **The tooltip looks like the app's:** the raised color and border, small text, at most
      about 420 px wide with long text wrapping, a path or branch breaking after a `/`, `-` or
      `_`, and kept inside the window near its right edge.
- [ ] **Rows still work under it:** a click on a stack panel row moves along the stack, a click
      on its `#number` opens the pull request, the files tree's and open files' rows open and
      close as before, with their hover color, and tabs still show, drag and close.

## Shells reaped when they exit

`ridged` now reaps a terminal's shell as soon as it exits, rather than when the last process
holding the terminal lets it go, as a job started with `&` does. A test shows it on Linux; a
day of use, and the Mac, are untried.

- [ ] **After a day of use,** the installed app's `ridged` has no zombie children:
      `for p in $(pgrep -f 'ridged-[0-9a-f]+ serve$'); do ps --ppid $p -o stat= | grep -c Z; done`
      prints only 0s. On a Mac, where `ps` has no `--ppid`, the same with
      `ps -A -o ppid=,stat= | awk -v p=$p '$1 == p && $2 ~ /Z/' | wc -l`.
- [ ] **Closing a terminal whose shell has exited** still ends what it left running: in a
      terminal, `sleep 1000 &` then `exit`, close the tab, and `pgrep -f 'sleep 1000'` finds
      nothing.

## Scrollbars everywhere

Built and type-checked; no scrollbar was dragged by a test.

- [ ] **Each scrollbar shows and drags,** with more than fits, in: the files tree, the open
      files (with more than seven, or the Open part dragged small), the overview (with enough
      runs), the new-run dialog's list of bases, branches or worktrees, a long error in the
      new-run dialog on either page, the add-workspace dialog's containers (with more than
      fit), a picture at actual size larger than the tab (both ways), and a file changed on
      disk while edited, shown against its edits. Its thumb drags, and a click on the track
      moves there.
- [ ] **They look like the source view's:** as wide, in the same colors, shown at the same
      times; none where everything fits.
- [ ] **A click on a scrollbar does only that:** in the files tree it doesn't open or select
      a row, and on a picture at actual size it doesn't fit the picture again.
- [ ] **The files tree's scrollbar and the edge beside it** both work: the thumb drags, and
      the edge between the tree and the shown file still resizes.
- [ ] **Settings' themes and the folder browser keep theirs:** the themes' always shows, the
      folders' on hover.

## Drags that leave a page or a terminal

Tested with simulated events: a drag that starts in a page or a terminal follows the pointer
outside it and ends where the button comes up, once, and one whose release the window never
heard ends at the next move with no button held.

- [ ] **Out of a page:** drag-select in a long page, such as an Actions log, into the
      terminal beside it, and let go there. The page stops scrolling and selecting, and the
      selection keeps the text it had when you let go.
- [ ] **Out of a terminal:** the same from a terminal into the pane beside it; moving back over
      the terminal leaves the selection as it was.
- [ ] **A program with the mouse:** in `vim` with `:set mouse=a`, drag-select out of the
      terminal and let go outside it. Vim ends the selection there, and moving back over the
      terminal doesn't extend it.
- [ ] **Let go outside the window,** and, mid-drag, switch to another app with the keyboard and
      back: the drag ends once the pointer moves over the window again.

## A run's menu in the run strip

Tested: which moves a run's place offers, and the order after each, through the reorder a drag
uses. The app was seen with three runs and a test hack that opened the menu and made the moves
in place of right clicks: the middle run's menu had Close, Bring to front and Move to back,
the first's no Bring to front and the last's no Move to back; both moves slid into place, left
the run shown as it was, and were kept across a restart. The clicks and keys are untried.
The strip scrolling with a move was seen the same way, with 14 runs in a narrow window,
captured about every 50 ms: each run moved out of sight stayed in view as the strip scrolled
under it and ended at its end; one moved with its place in sight didn't scroll it.

- [ ] **A right click on a run** in the strip opens its menu under the mouse, without showing
      that run, as a right click on a run's tab opens the tab's menu.
- [ ] **Esc, or a click outside it,** closes the menu.
- [ ] **Close** asks as the run's × does, with the same dialog.
- [ ] **Bring to front and Move to back** slide the run to the strip's start or end, before
      the "+", and the overview's ties follow the new order.
- [ ] **The strip scrolls with the move:** with enough runs that the strip scrolls, Bring to
      front and Move to back on a run whose new place is out of sight scroll the strip
      smoothly along with its slide, the run in view all the way, ending at its end of the
      strip with the "+" in place, and the run shown still shown. Neither slow nor jumpy,
      and the end of a long scroll doesn't jerk. With the new place in sight, the strip
      doesn't move.

## Only the run's own agent reports

Tested: in `ridged`'s tests, a fake agent's hooks are heard and those of agents it starts
aren't; by hand, with this build's `ridged` and the app's own commands, a Claude Code run
whose agent ran `copilot -p "say hi"`, a Copilot run, and `copilot` typed in a shell tab.

- [ ] **A nested agent stays quiet:** in the installed app, after updating it, in a Claude
      run, have the agent start `copilot -p "say hi"` in its shell. The run's state doesn't
      change, no notification or sound comes, and after a restart the run resumes its own
      conversation.
- [ ] **The run's own agents still report,** Claude Code's and Copilot's: working, needs you
      on a permission prompt, and done.

## An agent moved to the background still reports

Tested: in `ridged`'s tests, a fake agent's continued session is heard, twice moved, and the
spare's, a nested agent's and the old conversation's reports aren't; in the app's tests, the
agent command follows `continued-in` and stops a live background session. By hand, with this
build's `ridged` and the app's command, against Claude Code 2.1.337: ← while the agent works,
then working → done from the background session and the conversation moving; Esc, Enter and
ctrl+c twice; a restart stopping it and resuming the newest; a nested `claude -p` with the
app's hooks dropped.

Since [agent view is off for run agents](#agent-view-off-for-run-agents), ← no longer moves an
agent started by the app: these can only be tried on an agent still running from before that
update, which keeps the view until it's restarted.

- [ ] **Moved while working:** in the installed app, after updating it, give a Claude run a
      task with a few steps and press ← while it works. The pane shows Claude Code's list of
      background sessions; the run stays working until the task ends, then shows done, with
      its notification.
- [ ] **Back to it:** Esc returns to the session; a prompt typed there sets the run working,
      then done.
- [ ] **Restart here** after that resumes the session it was moved to, with the whole
      conversation, and Claude Code's list no longer shows it running in the background.

## Agent view off for run agents

Tested: in the app's tests, the agent command starts `claude` with
`CLAUDE_CODE_DISABLE_AGENT_VIEW=1`, new and resumed, and still finds and stops a session moved
to the background earlier. By hand, on Linux on 2026-12-24, with the app's command run through
a login shell in tmux against Claude Code 2.1.337, in a scratch folder: before the change, ←
after a turn moved the session to the background, with a `continued-in` record in its
transcript; with it, the footer had no "← N agents", ← did nothing in a new session's empty
prompt, after a turn, while the agent worked and after a resume, `/background` answered
"Unknown command: /background", and `claude agents --json --all` listed the session only as
itself, in its terminal. Not tried in the app's own pane, over SSH or in a container.

- [ ] **← does nothing:** in the installed app, after updating it and Restart here on a Claude
      run (an agent left running from before keeps the view), press ← in its empty prompt,
      while it's idle and while it works. The agent stays in its pane, and the footer shows no
      "← N agents".
- [ ] **`/background`** there answers "Unknown command: /background".
- [ ] **On an SSH host and in a container** the same, for a run there.
- [ ] **After quitting the app and starting it again,** a resumed agent still can't be moved.
- [ ] **Your own `claude` keeps the view:** one typed in a shell tab still shows "← N agents",
      and `claude agents` in a shell tab lists the background sessions.
- [ ] **A run moved to the background before the update** comes back to its pane on Restart
      here, with the whole conversation, and can't be moved again.

## Edges a drag passes over

Tested with simulated events in a test window, and in the app with events sent to its window:
a page's scrollbar, a selection in the page and a selection in the agent's terminal, each
dragged onto the agent's edge, leave it unlit; a drag of the edge itself keeps it lit. The
cursor couldn't be seen: a test can't read it and a capture of the window doesn't show it.

- [ ] **No resize cursor mid-drag:** drag a long page's scrollbar thumb, and a selection in the
      page, onto the agent's edge. The cursor stays an arrow and the edge stays unlit, and the
      page keeps scrolling. The same for a terminal's selection dragged onto it.
- [ ] **Files' edges** stay quiet the same way under a drag from the tree, the shown
      file or the open files.
- [ ] **A drag of an edge** still shows the resize cursor the whole way, and the edge stays lit
      until it's let go.

## Markdown coming back where it was

Tried in the dev app in a headless sway, clicked by a virtual pointer and recorded: a long
markdown file scrolled down, then another workspace shown and this one again, Files and
the file's tab again, and a theme picked while it was hidden, in House dark and light and Black
Balsam. No frame showed Ladybird's gray or white, the theme's background showed until the page
was drawn, and the first frame drawn was where it had been. Runs weren't switched, which drops
the page by the same path as a workspace; nor was it seen on a real screen.

- [ ] **No gray flash:** scrolled down a long markdown file, switch to another run and back;
      the preview shows the theme's background, then the page, never a flat gray. In a light
      theme too, with no white flash.
- [ ] **The preview comes back where it was,** with no jump from the top: after switching runs,
      after switching tabs, and after "Source" and back to "Rendered". Files' rendered
      file keeps its own place.
- [ ] **A theme changed while it's hidden:** shown again, the preview is in the new theme
      from the first frame.
- [ ] **Mermaid diagrams or images above the place** draw after the page loads and can move
      it a little; it should still land near where it was.
- [ ] **An SVG or picture at actual size** comes back scrolled where it was after switching
      runs or tabs.

## Closing a run once it's merged

Unit tests cover when a run's pull requests count as merged, why it didn't close, and the
notice's words. Nothing below has been tried with a real merge.

- [ ] **Setting it:** "Close when merged" in a run's right-click menu in the run strip, and
      the switch in its branch menu, each set and unset it, the other following; the ◷ shows
      purple after its name in the strip and the overview, and on the chip with one run.
- [ ] **The hover:** the ◷ says "Closes when merged" and what goes; amber, "Didn't close
      when merged" and why.
- [ ] **A real merge, off screen:** set a run whose pull request has auto-merge on, show
      another run, and merge it on GitHub. Within about a minute the run closes, its worktree
      and branches gone, and "Closed when merged: …" shows on the status bar, going after
      10 s with the window in front, not while it's behind.
- [ ] **A stack:** set a stacked run, merge its pull requests one by one; nothing happens
      until the last.
- [ ] **On screen:** with the run shown as it merges, the bar over its tabs counts down from
      10 s; Keep open unsets it; Close now closes at once; showing another run before the end
      closes it then.
- [ ] **Not safe:** with an uncommitted change in the worktree, or a file's unsaved edits,
      merge it: the run stays, its ◷ amber, saying why; nothing is deleted; showing the run
      clears the amber.
- [ ] **Across a restart:** a set run is still set after quitting and opening the app again.

## The Commands tab

Seen in the app on a sample project, opened on Commands by a test hack that started its
commands: the rows and their headings, a running server's header, a failure, the ▾ list,
the taken-port card, the empty list and the collapsed strip match the mockups. The keys and
clicks are untried.

- [ ] **The tabs:** a click on Claude and on Commands switches between them, and nothing in
      the bar moves: both names, ⇄, Commands' dot and the agent's state and time stay put; ⇄
      still switches the agent from either tab.
- [ ] **Ctrl+Shift+K** opens the sidebar on Commands, and with Commands shown closes it;
      Ctrl+Shift+A shows the agent from Commands.
- [ ] **The collapsed strip:** ⇤, the agent's mark with its dot, and ▶ with a blue dot while
      a command runs and a red one for a failure since you looked; each opens on its tab.
- [ ] **A click on a row** starts it, and its output shows live below, taking keys; a click
      on a running one shows it rather than starting it again.
- [ ] **■ Stop** ends it as "stopped", not marked failed; **↻ Restart** starts it again, and
      one with a port waits for the old one to let it go.
- [ ] **Starting a command** stops the others running but those with `long_running`.
- [ ] **Ask Claude** on a failed command sends "`make test` exited with code 2. Its output:
      <file>" at once and shows the agent, which can read the file.
- [ ] **The ▾ list:** a click on the header's button opens it under the header; running ones
      on top, then the newest; a click shows that one's text and closes it.
- [ ] **A row's ▶** turns blue on hover, and the shown command's row stays selected; a
      running row's red ■ stops it without showing it.
- [ ] **New .ridgerunner.yaml…** in a project with nothing to find makes the file with the
      sample, opens it in a file tab and lists its two commands; with a file there already
      it only opens it.
- [ ] **After quitting and opening the app again,** the ended ones are still in the ▾ list
      with their text, and a dev server still running is attached to, live.
- [ ] **Ports:** with 5173 taken by something else, a command with `next_free_port` starts on
      5174 and its header's ↗ localhost:5174 opens a page tab there; without it, "Port 5173
      is taken" offers Start anyway, and Stop that one and start this when the run's own dev
      server has it.
- [ ] **On an SSH host and in a container,** commands run there, in the worktree, and their
      output is kept there under `~/.local/state/ridged/commands/`.
- [ ] **The edge** between the list and the output drags, and keeps its height.
- [ ] **Scrollbars:** a list of commands taller than its part, and a long ▾ list, have the
      source view's scrollbar, shown as the theme has it; its thumb drags.
- [ ] **Cut-off text shows whole on hover:** in a narrow sidebar, a long command line, a long
      name, the ▾ button's meta, and an earlier run's name.
- [ ] **Editing `.ridgerunner.yaml`** updates the list without reopening; a mistake in it
      shows as a red line naming it, with the rest of the list still there.
- [ ] **With fish or zsh as the login shell,** a command with `&&`, a pipe and `$PORT` runs
      as written: its line goes to `sh` in a variable, with nothing quoted.
- [ ] **Your own file** in `~/.config/ridgerunner/repos/` with `match: remote:` adds its
      commands under Yours; one without `match:` says so.
- [ ] **Closing a run** with a dev server running ends the server before its worktree is
      removed, and the command shows as stopped.


## Sync stack

Seen in the app on a sample branch behind `origin/main` with a conflict in one file, run with
real git and two stand-in agents that print Claude's stream of events: one gives up, one
resolves. The row, the options popover, the steps while the agent works, and the cards for
both endings match the mockups. Not tried with Claude or Copilot themselves, or with `gh
stack`; the clicks are untried.

- [ ] **The row:** Sync stack in a stack, Sync branch otherwise, under Built in: its name, an
      AI tag and ⋯; a failure since says "✗ agent stopped" when its agent stopped; `hide:
      [builtin:sync]` hides it.
- [ ] **Its options:** a click on the row, its ⋯, or Sync stack on the chip's rebase note opens
      the popover under the row: "main moved · will conflict in …" or "Up to date."; Whole
      stack / This branch only in a stack; On a conflict, the run's model named "as the
      run's", and the others in its menu; Push after, on. A click beside it, or Cancel, closes
      it.
- [ ] **Opened right after the app starts,** "Looking…" turns into what it would do within a
      second or two.
- [ ] **With Push after, the whole stack** starts with `gh stack sync`; on a conflict it backs
      out, `gh stack rebase` stops on it, and the steps still read "Sync `gh stack sync` ·
      stopped on a conflict at <branch>, 2 of 3, commit 3 of 5 (…)".
- [ ] **A clean sync:** ✓ Sync · no conflicts, ✓ Push `gh stack push`, and the branches on
      GitHub are the new ones, then "Synced the stack", "No
      conflicts.", and ✓ 3 branches on master, ✓ Pushed, ✓ The pull requests updated, on one
      line; no review button; Undo copies the `git update-ref` lines, which set each branch
      back.
- [ ] **A conflict with Claude:** `claude -p` runs with the chosen model; its row says
      "Claude · Opus 5.5 resolves it" with its time, and its tools show under it as it uses
      them, not its raw stream; once it's done the branches are checked to hold the ones
      below before pushing.
- [ ] **What the agent resolved:** after a conflict, the card says "Claude resolved the
      conflicts in 2 files:", each path as code with the agent's line for it under, its own
      `code` drawn as code; no git commands or branch states in it.
- [ ] **A conflict with Copilot:** the same with `copilot -p`; `shell(git:*)`, `shell(gh
      stack)` and `write` let it edit, `git add` and continue without asking.
- [ ] **When the agent fails:** "Claude couldn't finish the rebase", its last words, where the
      rebase is paused and which files still conflict; Hand to Claude sends the run's agent
      the message (where, resolved and still conflicting, why, its output, how to finish or
      abort) and shows its tab, or, with the agent working, "Hand to Claude when it's done"
      sends it when its turn ends; Abort ends the rebase; Open a shell here opens one.
- [ ] **The checks after a conflict:** in this repository, with a conflict whose two sides
      don't build together (as a branch's new `auto_merge` field and master's `fixes.rs`), the agent
      runs `cargo build`, `cargo clippy` and `cargo test` once the rebase is done, and isn't
      refused; while one runs its row says "resolves it and runs the checks" and the live step
      ends "· checking". It commits the fix on its own, as CONTRIBUTING.md says, and the card
      lists it under "also changed, beyond the conflicts", then ✓ each check that passes.
- [ ] **A check still failing** after the agent: nothing is pushed; "Claude resolved the
      conflicts, but the checks fail", each with what fails, "The rebase is done, and nothing
      was pushed.", Hand to Claude, Undo and Open a shell here, no Abort; Hand to Claude asks
      the run's agent to get them passing and push.
- [ ] **A check failing before the rebase too** shows as "! `cargo test` failed before the
      rebase too, and was left", and the sync still pushes.
- [ ] **A project with no build, lint or test commands:** the card says "Not checked: …" and
      the sync pushes.
- [ ] **With Copilot,** `shell(cargo build)` and the like let it run the checks without
      asking.
- [ ] **Check a clean rebase too,** in the options under Push after, off each time they open,
      with its note under it; with no build, lint or test commands, the note says so.
- [ ] **A clean rebase, ticked:** ✓ Sync · no conflicts, then a "Check `cargo build`" row
      for each, live with "· checking" and the command's own output below while it runs;
      all passing, it pushes, and the card lists ✓ each check under "No conflicts.". In a
      stack it runs on the top branch and ends back on yours; the whole stack starts with
      `gh stack rebase`, not `gh stack sync`.
- [ ] **A clean rebase that breaks a check:** the checks stop at the first that fails, ✗ it,
      and "Claude fixes what the rebase broke" starts; fixed, the card lists what it changed
      and the checks; not fixed, "The rebase broke the checks, and Claude couldn't fix
      them", with Hand to Claude, Undo and a shell, and nothing pushed.
- [ ] **⌄ Its whole output** shows the script's own output in place of the steps and the
      card, filling the area with one scrollbar, the terminal's; "⌃ Hide its whole output",
      at the top, brings them back. Hidden, the steps and card scroll with the source view's
      scrollbar.
- [ ] **The model menu** under "On a conflict" draws over Push after and the buttons.
- [ ] **With rerere on,** a conflict git resolves from a past resolution still stops the
      rebase with no files listed, and the agent goes on.
- [ ] **Offline,** the fetch fails and it says so in a red card, changing nothing.

## Fix CI and Address review comments

Seen in the app on a pull request, with no checks failing and no threads open; the messages, the
separate agent's script and `ridged`'s parsing of `gh` were tested, and the clicks are
untried.

- [ ] **The rows:** "Fix CI" with "1 check failing on #48" in red while its checks fail, else
      dimmed with "Checks pass on #48"; "Address review comments" with "3 unresolved on #48"
      in yellow while threads are open, else dimmed with "No unresolved comments"; with no
      open pull request both are dimmed and say so; `hide:` takes `builtin:ci` and
      `builtin:review`.
- [ ] **Their options** open in a popover under the row: Fix CI lists the failing checks,
      saying which have no log; Address review comments gives "3 unresolved threads on #48 ·
      read them on GitHub ↗", which opens the pull request in a page tab. "Who takes them":
      the run's agent, or a separate agent, with a model menu; Cancel, or a click beside it,
      closes it.
- [ ] **Send to Claude** sends the run's agent the message, with each failing log's last 200
      lines for Fix CI, or the `gh api graphql` line to read the threads, and shows its tab;
      it addresses them without replying or resolving.
- [ ] **A separate agent** (Start) runs as a command with the chosen model, its steps shown;
      it can edit, commit and push, and read the logs and threads with `gh`, and run the
      project's build, lint and test commands, which its message lists, and nothing else. For
      Fix CI it runs the failing check's command first; it pushes only once they pass, or
      says it couldn't and doesn't push. Done, ↻ Again reopens the options.
- [ ] **The count follows GitHub:** resolving a thread there lowers it once the pull request
      is asked again.

## Auto-merge from the chip

Unit tests cover reading `autoMergeRequest`, the merge method, the switch's disabled states
and gh's errors in a few words. Seen in the dev build on Linux on 2026-12-23: a run on a pull
request whose auto-merge was turned on from GitHub's page has "auto-merge" in purple on its
chip. The panel and the switch are untried, and no auto-merge was turned on or off from the
app: try these on a throwaway pull request.

- [ ] **The switch:** "Auto-merge" above Close when merged in the chip's panel for a run with
      an open pull request, none without one; its tooltip names the method ("by squash").
- [ ] **On and off:** turning it on shows "Turning auto-merge on…", then on, with
      "auto-merge" on the chip and auto-merge on GitHub's page; off clears both.
- [ ] **Already mergeable:** with every required check passed, turning it on merges
      nothing and asks "Checks have passed: merge now?"; Not now leaves it as it was, and
      Merge now merges it.
- [ ] **Disabled:** for a draft, in a repository with auto-merge off in its settings, and on
      a repository the account can only read, the switch is dimmed and its tooltip says why.
- [ ] **A failure** from gh, such as with the network off, shows under the switch in a few
      words.

## New files, Save As and the scratchpad

Unit tests cover the new file's path from what was typed, refusing names that leave the
worktree or are there already, Save As's target from the folder and the name, a scratchpad
becoming its file's tab and its saved state, and `ridged` making folders and replacing a file
with its permissions kept. Seen in the dev build on Linux on 2026-12-24: the "+" in the files
tree's header, and two scratchpads put in the state file coming back after a quit as
"Untitled" and "Untitled 2", in italic, with an empty editor. Typing, clicking and the dialog
are untried, and nothing was tried on an SSH host or in a container.

- [ ] **The tree's "+":** a field opens in the tree, in the shown file's folder with that
      folder written in and selected; Enter makes the file and opens it, Esc drops the field.
- [ ] **New file… from a right click** on a folder, a file, or the tree's empty space types
      in that folder, or at the top.
- [ ] **Refused under the field:** a name that's there, `../x`, `/x` and `a/` say why, and
      Enter does nothing.
- [ ] **A path such as `a/b/c.rs`** makes the folders on its way, and the tree shows them.
- [ ] **Save As from Ctrl+Shift+S** (Cmd+Shift+S on macOS) in a file, and from "Save as…" in
      a file tab's menu: the dialog starts in the file's folder with its name written in.
- [ ] **The dialog's folders:** the crumbs and ".." go up, a folder clicked goes in, files show
      dimmed, a click on one takes its name, and hidden ones show once the name starts with a
      dot.
- [ ] **Replace:** a name that's there turns Save into Replace with a note; Replace writes over
      it, and its permissions stay.
- [ ] **After saving,** the tab is named for the new file, its edits and undo kept, and the old
      file is as last saved. From Files, saved inside the worktree it stays there
      under its new name; saved outside it, it moves to a tab of its own.
- [ ] **On an SSH host and in a container:** the dialog lists the host's folders, not this
      machine's, and the file is written there.
- [ ] **A scratchpad from Ctrl+Shift+E** and from "Untitled" in the tabs' "+" menu: titled
      Untitled, then Untitled 2, in italic, with the editor taking the keys.
- [ ] **Its first save:** Ctrl+S opens Save As in the run's worktree with no name; once saved
      it's a file tab, highlighted for its kind, its title no longer italic.
- [ ] **Kept across a quit:** a scratchpad with text comes back with it after a restart.
- [ ] **Closing one with text asks first,** "Its text is in no file, and is lost."; an empty
      one closes without asking. Closing its run lists it among the unsaved edits.

## Menus closing from their own button

Tested with simulated clicks in a test window, and in the dev build on Linux on 2026-12-27
with clicks and Esc sent to it on a display of its own: the page's ⋯ and size menus, the
tabs' "+", the chip's panel, the run's ⋯, the notices and a picture's zoom each close on a
click of their button without the mouse moving, open on the next, and close on Esc and on a
click elsewhere.

- [ ] **With a real mouse or touchpad,** on Linux and macOS: a click on each of those buttons
      while its menu is open closes it, and it stays closed.
- [ ] **From one to another:** with the page's size menu open, a click on its ⋯ opens that
      menu instead; the same from the chip to the run's ⋯.
- [ ] **The "+" menu** hangs below the "+", wherever on it the click was, and stays in the
      window with the tabs scrolled to a narrow window's edge.

## The cookie handoff

Tried on Linux in headless Chromium, with a local site that sends the pane to an Entra sign-in:
the pane was stopped, the strip showed each stage, a sign-in in the extension's tab sent its
cookie, and the page wanted opened signed in. Nothing below was clicked, and Firefox, macOS and
the real sites are untried.

- [ ] **Settings → Advanced:** the box turns it on and off; on, each browser found is listed,
      connected or "Extension not added", and turns connected within a few seconds of adding
      the extension. Turning it on writes `ridgerunner.json` into each browser's
      NativeMessagingHosts folder, and off takes them away.
- [ ] **How to add it** opens the steps in a page tab, with the right folder and, for Edge and
      Brave, their own extensions page. Following them in Chrome gives the ID the page names.
- [ ] **How to add it, from a store,** once a listing is approved: the page gives the store's
      address for Chrome, Edge, Brave and Firefox, and the folder's steps under "From this folder,
      for development". The extension added from there connects, in each browser. In Edge, the
      steps' "Allow extensions from other stores" is what the Chrome Web Store's page shows.
- [ ] **The store's extension beside the unpacked one** in one browser: both connect, and a
      handoff still opens one tab.
- [ ] **What Firefox shows when the add-on is added:** authentication information and website
      content, as the manifest declares.
- [ ] **Private windows:** the extension isn't offered in one, and a handoff with a private window
      in front opens its tab in an ordinary window.
- [ ] **Firefox on a Mac:** the temporary add-on loads from the steps, connects, and a handoff
      for an organization's GitHub and another of its sites, behind Conditional Access, signs the
      pane in.
- [ ] **Site access:** the extension's page says what is read and where it goes, with a privacy
      policy link that opens; the permission prompt's wording in Chrome and Firefox; and the
      sign-in going on in the same tab after Allow.
- [ ] **The tab group** named Ridgerunner, in Chrome and in Firefox 139 or later, and the
      button's count of its tabs.
- [ ] **Show Firefox** brings the browser and its tab to the front, on macOS too.
- [ ] **Cancel** in the strip closes the browser's tab; closing the tab by hand gives the
      strip's "closed" failure.
- [ ] **No extension connected:** the strip's Open in your browser and Set it up, which opens
      Settings at Advanced.
- [ ] **Still sent to sign in** after a handoff gives its failure, not a second handoff.
- [ ] **The ⋯ menu's "Sign in through …"** names the browser that would be used, and hands
      off the page on screen.
- [ ] **GitHub's account switcher** keeps the pane's personal account after a handoff of an
      organization's.
- [ ] **Which browser,** with two connected: the system's default when it's one of them.
- [ ] **The popup** on the extension's tab: what it's signing in to, Cancel and Send now.
- [ ] **Only Ridgerunner is answered on a Mac:** a handoff from the app works, and the
      helper's log (`~/Library/Logs/Ridgerunner/extension-host.log`) says "refused an ask" for
      another program asking, such as `extensions/checks/ask.py` run by hand. Tried on Linux only.
- [ ] **After an update** with the handoff on, the next launch puts the new helper and
      extension in place, and a handoff works without turning the setting off and on.
- [ ] **While a handoff runs,** the bar and the tab show the page wanted, the area behind the
      strip is empty, and Reload loads the page wanted again.
- [ ] **A GitHub enterprise signed out in the browser:** a pull request the pane is sent to
      Entra for opens the enterprise's own `…/sso` in the browser's tab, not a 404, and the
      pane is signed in once you're through. Tried with a made-up request only.
- [x] **Sign-in pages:** a start added in Advanced for the enterprise's pages makes the ⋯
      menu's handoff open its `…/sso`; a field that isn't a web address says so under them
      and adds nothing; Remove takes a start away; Esc leaves a field without closing
      Settings, and typing in one changes no setting.
- [x] **A 404 offers a handoff:** an enterprise's private repository the pane isn't signed in
      to shows the strip's "This page wasn't found. You may need to sign in.", whose Sign
      in through … hands off; it goes on Dismiss or once the page moves on, and isn't shown
      with the setting off. Its "Don't show again" takes it away, and no later 404 of that
      site offers one (another site's still does) until Reset in Advanced's "Pages not
      found", which lists the site.

## A tab's paths, folder and run

Unit tests cover what each kind of tab copies and opens, here and on another host, where each can
move, and a tab moved to another run and kept there across a restart. Tried in the dev build on
Linux on 2026-12-28, by real clicks on a display of its own: the menu on a file, a page showing a
file, a blank page, a shell and a scratchpad; both copies; the folder opened with the file
selected, and the notice for a file that's gone; and an edited file, a scratchpad, a page handed to
the agent and a shell moved to another run, there after a restart, the shell still the same
process. Nothing was tried on an SSH host, in a container or on macOS.

- [ ] **On an SSH host and in a container:** Copy path gives the path there; a file tab has no
      Open containing folder on an SSH host.
- [ ] **A run in a container:** its shell isn't offered the runs outside it, but its files and
      pages are.
- [ ] **On macOS,** Open containing folder shows the file selected in Finder.
- [ ] **A page playing sound** goes on playing as it's moved, without loading again.
- [ ] **Moved, a shell's or a page's links** open in its new run.
- [ ] **Many runs:** the list beside Move to run scrolls, with its scrollbar.
- [ ] **Going to the tab's new run** as it moves is what you want, rather than staying.

## A page's right-click menu and source

Unit tests cover the messages, where the menu goes, the shortcut, and Back from a source to its
page. Tried in the dev build on Linux on 2026-12-28, by real clicks and keys on a display of its
own: the menu at the pointer, at a forced page size too; no menu on a page that cancels
`contextmenu`, but one with Shift held; both themes; and a 2.7 MB page. Then, with the source in
the page's own tab: View page source from the menu and by Ctrl+U on local pages, Wikipedia, GitHub
and BBC News; Back to the page, where it was scrolled, Forward and Reload; several sources in one
tab's history; a link followed in a source and Back; the agent's page, whose tools worked before,
during and after; and a restart. Nothing was tried on macOS.

- [ ] **On macOS,** a right click and a Control-click show the menu, and Cmd+Alt+U opens the
      source.
- [ ] **A page you're signed in to,** such as a pull request: its source is the page as you see
      it signed in, not a sign-in page.
- [ ] **Real sites you use:** the source shows soon after its address does, and Back returns to the
      page. Once in some thirty tries, on BBC News, the page was still drawn under the source's
      address 5 seconds later; it didn't happen again.
- [ ] **A site with its own right-click menu,** such as an online editor, shows only its own.
- [ ] **A page that uses Ctrl+U itself,** as an editor does to underline: the app takes it.
      Other keys for it in Settings, Shortcuts give Ctrl+U back to the page.
- [ ] **A source left hidden for long** comes back as the page it's the source of, once its page
      was dropped to free memory.

## A file from outside the worktree, followed on disk

Unit tests cover saves in place and by rename, links, a folder removed and made again, and the
watch ending with the last tab. Tried in the dev build on Linux on 2026-12-28, on a display of its
own: rendered markdown changed in place, keeping its scroll position; a text file reloaded, and
the "Changed on disk" bar over one being edited; an SVG redrawn; a file deleted and made again; and
the link to `ridged` broken and back. Nothing was tried on an SSH host, in a container or on macOS.

- [ ] **On an SSH host and in a container:** a file open from outside the worktree shows an edit
      made to it there.
- [ ] **On macOS,** one in your home folder does, saved by an editor and by an agent.
- [ ] **A handoff doc an agent is rewriting,** open as rendered markdown, keeps up with it and
      stays where you're reading.

## The run's bar

Unit tests cover dragging tabs to the front of the Bench.

- [ ] **Ctrl+1 to Ctrl+4** show the Bench, Files, Changes and the pull request from a terminal, a page, an editor and the
      agent, and the view shown has the keys.
- [ ] **On macOS,** they do too: the system may have them for switching desktops.
- [ ] **A program that reads Ctrl+1 to Ctrl+4** in a terminal, Ctrl+3 being Esc and Ctrl+4 quit in some, no longer
      gets them; other keys for the views in Settings, Shortcuts give them back.
- [ ] **The dot on the Bench** shows while the agent works in one of its pages, and goes when it
      stops, whichever view is shown. It needs a real agent.
- [ ] **The marks are quiet enough** to leave alone for a day, and still seen when wanted.
- [ ] **The chip** doesn't move as the views are switched.
- [ ] **A light theme:** the filled icon and the marks stand out in each.

The pull request view was seen in a dev build, signed out, on a public repository's stack of
three with a failing check.

- [x] **The row over GitHub's page** has the failed check's name, Fix CI, the review and the
      comments; both buttons open their options in Commands and start nothing.
- [x] **Going elsewhere** in the view, to a pull request of the stack too, puts "‹ Return to
      #…" in the row, and it goes back.
- [x] **Moving the run** along its stack takes the view to that branch's pull request.
- [x] **No flash of the empty view** on a checkout, or with the run on no branch for a moment, as in a
      rebase.
- [x] **A link** clicked with the middle button opens a page tab on the Bench, with its bar.
- [ ] **Signed in to GitHub,** reviewing and commenting in the view work as in a page tab, and
      GitHub's sign-in pages come back to the pull request.
- [ ] **The mark** on the icon goes from ● to ✓ or ✗ as checks finish, and is purple once merged.
- [ ] **"Let the agent use this page"** in the ⋯ menu lets the agent use it, by the number `run`
      gives; a pull request the agent opened itself with `show` it can't read before that.
- [ ] **A narrow window:** the row cuts the checks' words short, and the buttons stay in it.
