# Ridgerunner: initial design

Status: first spike done (`experiments/terminal/`), nothing else built yet · Started 2026-12-18

A ridgerunner walks a stretch of the Appalachian Trail, keeps watch over it, and helps hikers along.
This app does the same for coding agents working in their own worktrees.

## What it is

A lightweight desktop app for running and supervising coding agents across many workspaces.
It is inspired by Herdr, but shaped around one person's workflow: terminals for agents, a fast
read-first code and diff viewer, good markdown rendering, and a browser for pull requests, all in
one window.

## Goals

- **Works anywhere the code lives:** local folders, SSH hosts, and containers behave the same.
- **Agent terminals:** real terminals good enough to live in all day.
- **Workspace viewer and editor:** folder explorer, syntax highlighting, a clear view of what
  changed, and modest editing by 1.0.
- **Markdown that looks right:** GitHub-flavoured markdown, tables, task lists, mermaid, live reload.
- **The pull request in the app:** each workspace's pushed code, reviewed on GitHub's own page
  in a browser tab.
- **Worktrees as a first-class action:** opening a new worktree creates a new workspace.
- **Light on resources:** an idle app with ten workspaces should cost close to nothing.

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
┌────────────┬──────────────────────────────────────────────────┐
│ Workspaces │ [ agent ] [ shell ] [ changes ] [ PR #42 ] [ + ]  │
│            ├───────────────┬──────────────────────────────────┤
│ ▸ api      │ Files         │                                  │
│ ▾ web      │ ▾ src         │   active tab content:            │
│   feat/x ● │   M app.rs    │   terminal · file · diff ·       │
│   fix/y    │   A new.rs    │   markdown · browser             │
│ ▸ infra    │   D old.rs    │                                  │
│            │ [changed only]│                                  │
└────────────┴───────────────┴──────────────────────────────────┘
```

- **Vertical tabs** on the left: one per workspace, grouped by repository.
- **Horizontal tabs** inside a workspace: terminals, files, the changes view, browser pages.
- **Workspace:** a host plus a path, usually one git worktree. The host is local, an SSH target,
  or a container.

## Stack

| Piece | Choice | Why |
|---|---|---|
| Language | Rust | One language for the app and the remote daemon; small static binaries |
| UI toolkit | GPUI | Cross-platform, GPU text rendering, and Zed's terminal is a working reference for drawing a grid in it |
| Terminal | libghostty-vt + our own grid renderer | Stable C ABI since 1.0 (2026-11-06); gives screen state, scrollback, input encoding, selection, search, Kitty graphics. It has no renderer, fonts or PTY handling, so those are ours |
| Browser | Ladybird in a separate host process, rendered to a texture | No child window, so it works under Wayland in any toolkit; an engine crash ends the page, not the app |
| Markdown | Rendered to HTML, shown in a Ladybird view | Avoids drawing markdown natively, which is where Zed's rendering falls short |
| Code view, editor and diff | Native, tree-sitter highlighting, on an existing permissively licensed editor component if one fits | Fast, no web engine needed for the most-used view. Choosing the component is an early spike |
| Remote | Our own daemon over stdio | See below |

Choices we ruled out:

- **GTK4 + VTE + WebKitGTK:** light and solid on Linux, but poor on macOS.
- **The whole app in Tauri:** quick to build, and markdown, the editor and browser tabs all
  become easy, but the terminal becomes a web terminal in a system webview. Ruled out twice.
- **Electron or embedded Chromium:** too heavy.
- **kitty as the terminal:** it is a standalone app, not an embeddable library.
- **Zed's editor crate:** GPL-licensed, which conflicts with the MIT preference below.

### Licence

The preference is MIT for Ridgerunner itself, without reinventing what already exists.

| Dependency | Licence | Fits MIT? |
|---|---|---|
| GPUI | Apache-2.0 | Yes |
| libghostty-vt | MIT | Yes |
| Ladybird | BSD 2-Clause | Yes, with a caveat |
| Zed's editor crate | GPL | No |

The Ladybird caveat: a Ladybird build pulls in LGPL and MPL libraries such as FFmpeg. The zgx
project ships these as shared libraries with a licence audit. That affects how binaries are
distributed, not the licence of our own code.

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

One small static binary runs wherever a workspace lives. The app never touches a workspace
directly, so local and remote share a single code path.

- **Owns:** file reads, writes and listings, file watching, git queries, PTYs, and later
  language servers.
- **Transports:** a local socket, `ssh` stdio, and `docker exec` / `podman exec` stdio. They
  chain, so a container on an SSH host is `ssh` then `docker exec`.
- **Builds:** static binaries for x86-64 and ARM64 Linux, so one build runs in any container
  image regardless of its C library.
- **Uses the system `ssh`:** so `~/.ssh/config`, jump hosts and ControlMaster just work.
- **Keeps sessions alive:** terminals and agents survive the app closing or the link dropping.
- **Deploys itself:** on first connect the app copies the matching binary to the host.

### Containers

Devcontainers are the main case; plain docker and podman containers are also supported.

- **Devcontainers:** the plan is to shell out to the reference `devcontainer` CLI to build and
  start the container, so features and lifecycle hooks behave exactly as they do elsewhere. The
  app then starts `ridged` inside it with `docker exec`.
- **Plain containers:** pick a running container and a path; the app execs `ridged` into it.
- **Remote hosts:** the same steps run over `ssh` on the machine that owns the container.
- **Cost of this approach:** the `devcontainer` CLI needs Node on whichever machine runs it.
- **SSH is the fallback:** anything the container integration does not handle can still be
  reached as an SSH workspace.

Worktrees and containers: **one container per worktree.**

- **How:** the worktree is created on the host, then a container is started with that worktree
  as its workspace folder. Coder's Mux and the devcontainer-wt project work the same way.
- **Why:** isolating each agent is the point of worktrees, and a devcontainer is built around
  one checkout. A shared container would mean shared ports, processes and dependencies.
- **Keeping it light:** a container stops when its workspace is idle, and build caches are
  shared through volumes.
- **Git inside the container:** a worktree's `.git` file points at the main repository by
  absolute path. The main repository's git directory, found with
  `git rev-parse --git-common-dir`, is mounted at that same path so git resolves it.

### The browser host

A separate process links Ladybird's LibWebView and starts Ladybird's own helper processes.
It sends damaged regions of each frame over shared memory, and the app uploads them to a GPU
texture. The zgx project merged this exact approach on 2026-11-27 and is our reference.

The browser sits behind a small interface so a second engine (the system webview, or "open in
my normal browser") can stand in on any platform where Ladybird is not ready.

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

## Changes view

One toggle, three comparisons:

| Mode | Compares | Use |
|---|---|---|
| Unstaged | Working tree against the index | What changed since I last staged |
| Uncommitted | Working tree against `HEAD` | Everything not yet committed |
| Branch | Working tree against the merge-base with the base branch | Everything this worktree has done; the default |

- **Tree badges:** added, modified, deleted and renamed, for whichever mode is active.
- **Deleted files:** shown as ghost entries so they are not invisible.
- **Untracked files:** count as added.
- **Changed only:** a filter on the same tree, not a separate panel.
- **Base branch:** detected from the remote's default branch, overridable per repository.
- **Freshness:** the daemon watches the worktree and the git directory and pushes updates.

## Pull requests

The aim is to review a workspace's pushed code as GitHub shows it: the diff, review comments,
checks and, for a stack, its place in the stack.

- **GitHub's page, not a copy of it:** the pull request opens in a browser tab. Review threads,
  suggestions and stack controls are GitHub's, so they stay current without work here.
- **One page per tab:** a browser tab is one of the workspace's tabs, beside its terminals and
  files. Following a link stays in that tab; a link that asks for a new window opens another
  workspace tab.
- **What the app adds:** it finds the pull request for the workspace's branch, shows its review
  and check state in the sidebar, and opens it with one action.
- **Right base for local changes:** the changes view's Branch mode compares against the pull
  request's base, which in a stack is the branch below, not the trunk.
- **Hands off the branches:** the app never rebases, restacks or merges. That stays with
  `gh stack` or whichever stacking tool is in use, run in a terminal.
- **Sign-in:** the pull request is looked up through `gh`, so the app stores no tokens. The
  browser tab keeps its own GitHub session.

## Editing

Editing is required for 1.0. The viewer comes first and editing is layered on it.

- **In for 1.0:** typing, undo and redo, find and replace, indentation, save, and syntax
  highlighting while editing.
- **Not in 1.0:** completion, refactoring, debugger, project-wide rename.
- **Agents edit the same files:** this is the case that makes editing here different from a
  normal editor. A clean buffer reloads silently when the file changes on disk. A buffer with
  unsaved edits never gets overwritten; the app shows that the file changed underneath and
  offers a diff against the new contents.
- **Saves are checked:** the daemon refuses a save if the file changed since it was read, so an
  agent's work is never silently lost.
- **Language servers get harder:** with editing, hover and jump-to-definition need the buffer
  kept in sync with the server. That stays after 1.0.

### Choosing the editor component

This is an early spike, because the answer decides a large dependency and how much we build.
The aim is to reuse an existing component rather than write an editor. It must:

1. Carry an MIT, Apache-2.0 or similarly permissive licence.
2. Work inside GPUI without pulling in the rest of an application.
3. Stay smooth on large files, with tree-sitter highlighting.
4. Provide undo and redo, selection, and find and replace.
5. Let us replace the buffer contents from outside, for the reload-on-change case.
6. Be actively maintained.

First candidate to try: the code editor in the gpui-component library. Its licence and fitness
are not yet checked. If nothing fits, the fallback is our own editor on a rope data structure,
kept to the 1.0 list above.

## Resource rules

The shell itself will be cheap. The real costs are browser pages, language servers and the
agents, so the rules target those:

1. Nothing loads for a workspace that is not on screen.
2. Hidden browser tabs are discarded and reloaded on return.
3. Language servers are opt-in and shut down when idle.
4. File trees and diffs are fetched lazily and virtualised.
5. We measure idle memory and CPU from the first spike onward, and treat regressions as bugs.

## Risks, and the order of work

The three pieces that could change the design come first. Everything after them is
known-quantity work.

| # | Spike | Proves | Main risk |
|---|---|---|---|
| 1 | GPUI window with a libghostty-vt terminal running a coding agent | The terminal is good enough to live in | Our renderer: font shaping, wide characters, emoji, input methods, images |
| 2 | Open, highlight and edit a large file in a candidate editor component | We can reuse an editor under a permissive licence | Nothing fits, and we write our own |
| 3 | A workspace's pull request, signed in, as a Ladybird tab, Linux then macOS | The browser is viable on both platforms | Alpha engine, no stable embedding API, roughly an hour to build, macOS path untested by zgx |
| 4 | `ridged` over SSH and container stdio: file tree, git status, one PTY | Remote workspaces feel local | Latency and reconnect behaviour |
| 5 | Open a devcontainer project in a new worktree and run an agent inside it | The main container case works end to end | Git resolving the worktree inside the container |
| 6 | Changes view with the three modes and the "changed only" filter | The core review loop | Large repositories |
| 7 | Markdown view, workspace and tab layout, new-worktree action | The app is usable day to day | — |
| 8 | Full editing, with reload and conflict handling | 1.0 | Agents changing files mid-edit |

After 1.0: hover docs and jump-to-definition through language servers run by the daemon, port
forwarding for remote previews, and whatever the first weeks of daily use show is missing.

### The first spike

A GPUI window with one libghostty-vt terminal, running a coding agent on this machine. It lives
in `experiments/` as a project of its own, and it is throwaway: the aim is an answer, not code
to keep.

It is in `experiments/terminal/`, and its README has the measurements. It answers the question
once a coding agent can be used in it for real work. Where it stands, on 2026-12-18:

- **Drawing: correct.** Colours, every text style, wide characters, combining marks and emoji,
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

## Open questions

1. **GitHub sign-in in Ladybird:** does two-factor or passkey login work in the embedded view?
   The browser spike answers this.
2. **Ladybird on macOS too, or the system webview there?** Ladybird is the engine on Linux,
   since it is the only way to make a page a tab in a GPUI window under Wayland. On macOS the
   system webview can also be a tab, with less risk but a second engine to support. The browser
   spike decides: Ladybird on both if its macOS path works, the system webview on macOS if not.

## Names

| Thing | Name |
|---|---|
| Project and crate | `ridgerunner` |
| App command | `ridge` |
| Daemon | `ridged` |

The existing `ridge` crate on crates.io does not get in the way: it is a parked placeholder with
one 908-byte version from January 2021, a library only, with no command and no repository.
`rr` is avoided as a short form because it is Mozilla's debugger.

## To verify

- The name is free on GitHub. On crates.io, `ridgerunner` is free; only `ridge` and `ridge-core`
  exist (checked 2026-12-18). A web search found no dev tool called Ridgerunner. RidgeRun is an
  unrelated embedded-Linux company.
- The licence and fitness of the gpui-component code editor.
- Whether the `devcontainer` CLI has its own option for mounting a worktree's shared git
  directory. A search found none documented, and the CLI is not installed here to check.
- Who draws the JetBrains terminal. Their post announcing the move to Ghostty could not be
  fetched, so the claim that they render it themselves is inferred from the library having no renderer.
- How much memory a Ladybird page costs in practice. Not yet measured.
- What a full scrollback costs in memory per terminal, to set its default. Not yet measured.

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
| 2026-12-18 | MIT is the preferred licence; Zed's GPL editor crate is ruled out |
| 2026-12-18 | Choosing an editor component is an early spike, second in the order of work |
| 2026-12-18 | Terminals have search, on Ctrl+Shift+F rather than Ctrl+F |
| 2026-12-18 | The scrollback size is a setting |
| 2026-12-18 | Trackpad scrolling moves three lines of scrollback per line of movement |

## References

- [libghostty-vt 1.0 write-up](https://dev.to/alanwest/your-jetbrains-terminal-runs-on-ghostty-now-heres-how-to-embed-libghostty-357a)
- [JetBrains: the terminal now uses Ghostty](https://blog.jetbrains.com/platform/2026/10/jetbrains-terminal-now-uses-ghostty/)
- [Ghostling: a minimal terminal on the libghostty C API](https://github.com/ghostty-org/ghostling)
- [zgx PR #2523: embedding Ladybird in a host process](https://github.com/zeronsh/zgx/pull/2523)
- [Ladybird process architecture](https://github.com/LadybirdBrowser/ladybird/blob/master/Documentation/ProcessArchitecture.md)
