# Architecture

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

## The daemon (`ridged`)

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
  its stdio to that server, and starts it if it isn't running. Two links opening at once, as
  from two apps, may each start one: a server locks the folder while it looks for another and
  begins to listen, so only one stays.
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
- **Exits when idle:** a server with no client connected and no session, a terminal or
  Waxwing's, for 10 minutes removes its socket and exits. No app of a later build connects to
  it, and an app of its own build opened again within that time finds it still there.
- **Talks to other builds:** each server also listens on `ridged-<build>.ctl`, whose few
  messages stay the same in every build, unlike the app's protocol: servers of different builds
  ask them of each other, as in [After an update](workspaces-and-runs.md#after-an-update). Each session is kept with
  the id of the app that started it, from its state file, and a server speaks only of that
  app's sessions, and only of those no app is attached to.
- **Runs Waxwing's sessions:** for a run whose agent is Waxwing, `ridged` starts `waxwing serve`,
  one process a session, and talks to it over pipes in JSON lines, not a PTY. `ridged` speaks
  only Waxwing's messages (`waxwing-wire`, serde alone), so it gains no network code, TLS or C,
  and a crash in the loop takes down only its own session. The app carries `waxwing-<platform>`
  beside `ridged-<platform>` and puts it on each host the same way, named by a hash of its own
  bytes, as it changes apart from `ridged`.
  - **The key** comes in the app's message that opens the session, and goes to `waxwing` in its
    start line on the pipe. It's never written down, never in an environment, a log or `ps`, and
    `ridged` keeps no copy: after `ridged` restarts, a session waits for the app to open it
    again. An open that asks to restart, sent after Waxwing's settings change, ends the
    session's `waxwing` and starts it again with the new key and choices, the same
    conversation from its log, unless a turn runs or waits; the app isn't told it ended.
  - **Kept while no app is attached:** the session goes on, and `ridged` keeps its transcript,
    its state and the reply streaming now. An app that attaches gets that, then each change.
  - **One app at a time** is shown a session. Another that opens it, as a second app on the
    same state would, takes it, and the first is told the session no longer shows there, so it
    doesn't wait on a turn whose events go elsewhere; it takes the session back when it's sent
    something or its run is shown again.
  - **As its host,** `ridged` approves each tool call by policy (all, until review comes), and
    runs each command in a terminal of the run, `<workspace>#<run>/cmd-<call>`, kept as a
    Commands tab's command is, which the app can attach to. The command's output goes back to
    the agent as plain text: its start and its end, when it's long.
  - **The log** is named by the run agent's conversation, a UUID, as Claude Code's are, not by
    the session name: a later run takes a closed run's number, and a new agent starts fresh.
  - **One writer:** `waxwing` locks the session's log, and after an update `ridged` first asks
    other builds' servers to end the session there, with the `End` they already take.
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

## Containers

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

Worktrees and containers: **one container per worktree,** and none for the
[lookout](workspaces-and-runs.md#the-lookout), which works on the host.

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
  and the app never handles the sign-in. The second page of [starting a run](workspaces-and-runs.md#starting-a-run)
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
  token are worked out again each time. In a devcontainer folder that isn't a repository, the
  runs share the folder's own container, with the default answers.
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

## The browser host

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

## The agent and the browser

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
  start muted, as in [Pages](pages.md). Until a page has been shown, it's laid out as large as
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
  the agent use this page" is on ([Pages](pages.md)); otherwise they refuse, saying the user can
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

## The agent sees its run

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

## The agent shows the user something

Asked to "open that file" or "show me the plan", the agent can put it on the user's screen, as
they could by Ctrl+clicking its path or address.

- **A tool, `show`,** in `ridged mcp` beside the others, takes a path, from the run's
  worktree, full or from `~`, and a line and column if wanted; or a web page's address. The file
  opens where Ctrl+click on its path would open it, as in [Terminals](terminals.md): the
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

## The agent starts a run

An agent often finds work that belongs on a branch of its own: a bug beside the one it's fixing,
or a follow-up. It can start a run for it, rather than writing a prompt for the user to paste
into a run they started from the "+".

- **A tool, `start_run`,** in `ridged mcp` beside the others, so agents on any host get it. It
  takes one of three, as the "+" dialog's first page has them: `branch`, a new branch's name,
  with `from`, the branch to start it from, by default the branch of the agent's run;
  `existing_branch`, a branch that exists and is in no worktree, a local one or a remote's as
  fetched, which gets a local branch tracking it, and its whole stack if it's in one on
  GitHub, as in [Stacks](pull-requests.md#stacks); or `worktree`, the full path of a worktree of
  the workspace's repository that no run has open. And `prompt`, the new agent's first message,
  and `why`, a sentence on why the work was split out. No title: the run is named after the
  branch it starts on.
- **What it starts:** in the agent's workspace, a run in that worktree, as the "+" dialog makes
  one, its agent given the prompt. Never the main checkout, which is the lookout's, nor in another workspace.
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
  `gh` off.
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
  run; a stack is the exception, its next pull request staying in the run on a branch added to the
  stack as it's created, before a commit or push, or, without `gh stack`, made with git, its
  pull request based on the branch below; work that doesn't depend on the run's branch
  or stack starts a run also when another agent asks for it; and other worktrees are reached
  with `git -C`, since a `cd` can move the run. The tool's description says how, the
  instructions when. The [lookout](workspaces-and-runs.md#the-lookout)'s agent gets a text of its
  own in place of the exceptions, as it starts a run for everything: what it is, what's refused
  there, and that the rest, cloning somewhere temporary included, is its to do.
- **Advice on stacks is in the instructions too, not tools for them:** run the project's checks
  on the top branch after a rebase, bring in commits added on the remote before a push, and set
  titles and auto-merge right after `gh stack submit`. The user decided this on 2026-12-30, to be
  looked at again if a restack breaks a branch with this advice in place.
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

## The lookout's guard

What keeps the [lookout](workspaces-and-runs.md#the-lookout)'s checkout as it is:

- **The agent's own hook, before each tool.** `ridged hook tool` already runs then, for its
  state, in Claude Code (`PreToolUse`) and Copilot (`preToolUse`). In a locked lookout it also
  answers: a refusal, with the reason the agent reads. No other process and no new setting. It
  asks `ridged` how the lookout stands each time, so unlocking works at once. Waxwing's calls are
  refused the same way where `ridged` reviews them (`crates/daemon/src/guard.rs`).
- **What it refuses:** an edit of a file in the checkout that git doesn't ignore, by the agent's
  own tools or by a shell line that plainly writes one, as a redirect, `sed -i`, `cp`, `mv` or
  `rm`; `git commit` there; and `git switch` or `checkout` to a branch that isn't the default
  one. The shell line is read word by word, following `cd` and `git -C`; a word whose value isn't
  known, as `$D/file`, is let through.
- **What gets by:** files another program writes, as `cargo fmt` or a script. It isn't a security
  boundary, and an agent set on getting round it can.
- **What got by is moved without a loss** (`crates/daemon/src/strays.rs`). `ridged` names the
  whole checkout as it is with a tree, made through a copy of the index; writes that in the new
  worktree; and compares the two trees. Only then does it clean the checkout, if that's still the
  same tree. What fails before leaves the checkout as it was, and the new worktree and branch are
  removed. It's asked for once, and never again on a new connection.
- **Tried and dropped:** allowing only a list of git's commands, which refused `git clone` to a
  temporary folder and `git pull`; git's own hooks set through the environment, which reached
  every repository the agent touched, temporary clones included; a check of the checkout after
  each command, which costs a `git status` and a diff each time; and Claude Code's sandbox and
  deny rules, which stopped `git fetch`, builds and commits in other worktrees.
- **Tried on Linux with Claude Code** on 2026-12-30, in the app: its edit and its switch were
  refused, a clone in `/tmp` and a commit in it weren't, and asked to fix something "here, now",
  it went straight to `start_run`.

## The agent closes a run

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
  merged, as in [Closing a run or a workspace](workspaces-and-runs.md#closing-a-run-or-a-workspace).
- **Refused unless `force`,** with nothing closed and the answer saying which: when the
  worktree to remove has uncommitted changes, when the user has unsaved edits in the run, and
  when the branch to delete isn't merged. The tool's description says to use `force` only when
  the user said so.
- **Refused,** with what to do instead: the lookout, which closes only with its workspace;
  `remove_worktree` for a run in the workspace's own folder, which isn't a worktree, and `delete_branch` for a run whose branch isn't known, as one not up
  since a restart.
- **Its own run:** the answer comes first, then the run closes a moment later, as the agent's
  session ends with it; only what isn't done then shows in the status bar's notices, as for
  the close dialog. Another run's answer waits until its worktree and branch are gone, and gives
  a deleted branch's commit and the `git branch` command that makes it again, for the agent
  to tell the user if need be, though the notice says nothing of it.
