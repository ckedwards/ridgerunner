# Spike 4: `ridged` over SSH and container stdio

The fourth spike in [the design](../../docs/design.md#risks-and-the-order-of-work): a trail on
an SSH host or in a container, through `ridged`, with a file tree, git status and one terminal,
to see whether a remote trail feels local, and how latency and a dropped link behave. Throwaway
code: the aim is an answer, not code to keep.

Status: on Linux, a remote trail feels local. The daemon works over SSH, Docker and Podman,
chained; typing at a 50 ms round trip felt fine; and a dropped link comes back with the terminal
as it was, Claude Code still running in it.

## Running it

Needs Rust 1.100 with the musl target (both pinned in `rust-toolchain.toml`), and Zig for the
terminal, as in the terminal spike (`mise.toml`).

```
cargo build --release -p ridged --target x86_64-unknown-linux-musl
cargo build --release -p client                      # check and outage
mise exec -- cargo build --release -p app            # the window
./target/release/remote-spike <target> <folder on the target> [session]
```

- **Targets:** `local`, `ssh:<host>`, `docker:[<user>@]<container>`, `podman:[<user>@]<container>`, chained with
  `/`: `ssh:devbox/docker:web` is a container on an SSH host. SSH is the system `ssh`, with
  `~/.ssh/config`; `SPIKE_SSH_CONFIG` points it at another config file instead.
- **The window:** the folder as a tree, coloured by git status, and a terminal in the user's
  login shell on the target. The status line shows the round trip and the link's state.
  Ctrl+Shift+D drops the link, as a network would. Closing the window leaves the terminal
  running; opening it again with the same session name attaches to it.
- **Checks:** `target/release/check <target> <repo on the target> [--fresh]` measures deploying,
  connecting, round trips, a listing, git status, keystroke echo, the watcher and a reconnect.
  `target/release/outage <target> <proxy pid>` cuts and stalls a link through
  `checks/slow-link.py`, a TCP proxy that adds latency.

## What it's made of

| Piece | Choice |
|---|---|
| `ridged` | One static binary, 1 MB, built for `x86_64-unknown-linux-musl`. `ridged connect` passes stdin and stdout to the server's Unix socket, starting the server if none is running; `ridged serve` is the server, in a session of its own, so it outlives the connection that started it |
| Protocol | `proto`: serde enums in postcard, each framed by a u32 length. No versioning: the app only talks to its own build |
| Transport | A command that runs `ridged connect` on the target: `ssh -T host -- …`, `docker exec -i …`, `podman exec -i …`, nested for a chain |
| Deploying | The app names its build of `ridged` by a hash of its bytes. Connecting runs `ridged-<build>` from the target's `~/.cache/ridgerunner`; if it's missing (exit 113), the app copies it over the same transport with `cat`, then connects again |
| Terminals | `portable-pty` in the server. Each session keeps its last 1 MiB of output, replayed to a client that attaches |
| The window | GPUI 0.3, with the terminal spike's libghostty view, its PTY swapped for a session in `ridged` |

## Findings

Measured on 2026-12-18, on Linux, with a 22-thread CPU. SSH went to a user-run `sshd` on
localhost, directly or through `checks/slow-link.py` adding 25 ms each way (a 50 ms round trip).
The containers are Alpine 3.24 under Docker 29 and 3.25 under rootless Podman 6.2, with this
repository mounted.

### Every request costs one round trip, and nothing else

| | Local | SSH | SSH, 50 ms | Docker | Podman | SSH, then Docker | SSH 50 ms, then Podman |
|---|---|---|---|---|---|---|---|
| Deploy (1 MB) | 11 ms | 151 ms | 506 ms | 111 ms | 131 ms | 261 ms | 648 ms |
| Connect, to `ridged`'s hello | 20 ms | 158 ms | 497 ms | 109 ms | 96 ms | 259 ms | 621 ms |
| Round trip | 0.1 ms | 0.1 ms | 52 ms | 0.1 ms | 0.1 ms | 0.3 ms | 52.5 ms |
| Listing a folder | 0.2 ms | 0.2 ms | 52 ms | 0.3 ms | 0.2 ms | 0.6 ms | 52.5 ms |
| git status (git itself) | 4.3 (4.1) ms | 4.9 (4.7) ms | 57 (5) ms | 3.3 (3.0) ms | 9.0 (8.8) ms | 4.7 (4.1) ms | 64 (11) ms |
| A key's echo, median | 0.2 ms | 0.2 ms | 52 ms | 0.1 ms | 0.2 ms | 0.4 ms | 52 ms |
| Reconnect, to the terminal attached | 7 ms | 152 ms | 543 ms | 101 ms | 149 ms | 213 ms | 650 ms |

- **The protocol adds nothing you can measure:** each request is the link's round trip plus
  the work. A key echoes in one round trip, as in plain `ssh`.
- **Connecting costs about ten round trips over SSH,** the SSH handshake, so 500 ms at 50 ms.
  A container adds about 100 ms for `docker exec` or `podman exec`.
- **Deploying is one more connection** and the copy: 1 MB at a few hundred milliseconds.

### A dropped link loses nothing

`outage`, through the proxy at 50 ms round trip, with the terminal printing a counter every
100 ms throughout:

| | Noticed | Back, terminal attached | Terminal |
|---|---|---|---|
| Link cut (TCP reset) | at once: ssh exits | 546 ms | kept running; the replay filled the gap, no lines lost |
| Link stalled, back after 5 s | 3.0 s, by the client's ping | 547 ms after the network returned | the same |
| The same, with ControlMaster | | cut: 550 ms; stall: 219 ms | the same |

- **The server and its sessions outlive the link:** after every drop, the reconnect found the
  same server process, the same shell (same pid), and its output since, from the replay.
- **A stall needs the client's own ping:** ssh's keepalives (`ServerAliveInterval=5`, two
  misses) take about 10 s; a 1 s ping with a 3 s limit notices in 3.
- **ControlMaster helps only when the master survives.** It halves a reconnect when only the
  client end went, but a cut takes the master with it. On a laptop that changed networks, a
  stale master would also hang new connections until its own keepalives give up.
- **The replay is raw output, which has a limit:** an attach starts a fresh terminal and feeds
  it the session's last 1 MiB. A program that set its screen up longer ago than that, a
  full-screen program that switched to the alternate screen and then drew a lot, comes back
  without that setup. The way round it is a terminal emulator in `ridged` itself, libghostty
  as in the app, sending the screen's state on attach rather than the bytes that made it.
- **A request queue of its own:** sends go through a writer thread, so a stalled link, with the
  pipe to `ssh` full, never blocks the window.

### Watching a worktree: only what git doesn't ignore

The design has the daemon watch the worktree and push changes. Watching it all, recursively,
means an inotify watch per folder, and build output is most of the folders:

| This repository | Folders | Setting up the watch |
|---|---|---|
| Everything | 15,491 (15,320 of them in the spikes' `target/`) | 784 ms |
| What git doesn't ignore, and the git directory | 29 | 22 ms |

`ridged` walks the tree a level at a time, asks `git check-ignore` which folders to skip, and
watches the rest without recursion, adding folders as they're made. A change arrives about
50 ms after it happens, the time changes are gathered for, plus the round trip.

### The server outlives everything but the host

- **One server per user and build,** on `/tmp/ridgerunner-<uid>/ridged-<build>.sock`. Not
  `XDG_RUNTIME_DIR`: logind deletes it when the user's last session on the host ends, which
  would take the socket from a server that is still running.
- **Containers:** the server survives each `docker exec` ending, as Docker and Podman only end
  an exec's own process. It ends when the container stops, and its sessions with it.
- **Not checked:** a host with logind's `KillUserProcesses=yes` would end the server with the
  SSH session; the user-run `sshd` here has no logind session. Running it under
  `systemd-run --user`, or with lingering, would be the way around that.
- **Upgrades leave the old server running:** each build has its own server, so a new app's
  `ridged` starts fresh, without the old one's terminals, and the old server stays until
  something stops it.

### The window feels local

You used it over SSH at a 50 ms round trip, with your shell and Claude Code in its terminal.

- **Typing feels fine** at 50 ms, by your judgement.
- **The tree and git status follow changes:** a file made in the terminal appears in the tree,
  marked untracked, and the count of changes goes up, about 50 ms plus a round trip later.
- **A dropped link is a pause:** Ctrl+Shift+D, or the proxy cutting or stalling the link, shows
  "reconnecting" in the status line, and the terminal comes back as it was, with Claude Code
  still running in it. Closing the window and opening it again does the same.
- **A replayed terminal mustn't answer:** the first try typed garbage into the shell after a
  reconnect. Programs query the terminal (Claude Code asks for its version, keyboard mode and
  cell size), and the queries are in the replay, so the fresh terminal answered them again, and
  the answers reached the program as typing. Now the replay comes in the attach message, and
  the terminal is fed it with its answers dropped.
