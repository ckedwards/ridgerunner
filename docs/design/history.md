# History

What isn't design but is kept for the record: how the work was ordered, the spikes, what's open,
and what's left to verify. To be trimmed.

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

- **A native agent, Waxwing, before 1.0.** Ridgerunner's own agent harness, drawn by the app
  itself where other agents get a terminal: replies as rendered markdown, each tool call linked
  to its file, edits in Changes, and the agent's state known for certain. It's built on goose's
  loop library (`oi-kit-agent`) on the user's own API key, in a `waxwing` binary that is both a
  CLI and what `ridged` runs for each session over pipes; `ridged` itself gains no network code.
  It's a third agent beside Claude Code and GitHub Copilot, which stay in a terminal. The first
  run builds the skeleton (the loop, its session store, the tools, the session in `ridged` and
  the native view); review, a terminal per command, context chips, pickers, plan mode and undo
  come in runs after it. The third agent and its view are in
  [Workspaces and runs](workspaces-and-runs.md#waxwing); the other decisions are in
  `docs/decisions/2026-12-29-waxwing-*.md`, from the spikes `spike/native-agent` and
  `spike/waxwing-loop`. This replaces the earlier note to try
  oh-my-pi's RPC mode, which the first spike weighed against goose and left.

After 1.0:

- Hover docs and jump-to-definition, through language servers run by the daemon.
- Port forwarding, for remote previews.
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
   a Mac.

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

## References

- [libghostty-vt 1.0 write-up](https://dev.to/alanwest/your-jetbrains-terminal-runs-on-ghostty-now-heres-how-to-embed-libghostty-357a)
- [JetBrains: the terminal now uses Ghostty](https://blog.jetbrains.com/platform/2026/10/jetbrains-terminal-now-uses-ghostty/)
- [Ghostling: a minimal terminal on the libghostty C API](https://github.com/ghostty-org/ghostling)
- [zgx PR #2523: embedding Ladybird in a host process](https://github.com/zeronsh/zgx/pull/2523)
- [Ladybird process architecture](https://github.com/LadybirdBrowser/ladybird/blob/master/Documentation/ProcessArchitecture.md)
