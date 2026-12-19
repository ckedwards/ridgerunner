# Spike 5: a devcontainer project in a new worktree, with an agent inside

The fifth spike in [the design](../../docs/design.md#risks-and-the-order-of-work): open a
devcontainer project in a new worktree, with a container of its own, and run an agent inside
it. The risk was git resolving the worktree inside the container. Throwaway code: the aim is an
answer, not code to keep.

Status: on Linux, it works end to end. Claude Code, inside a worktree's container, changed a
file and committed, and the commit was on the host's branch, with the repository intact.

## Running it

Needs the reference `devcontainer` CLI (`npm install -g @devcontainers/cli`, 0.93.0 here, MIT),
Docker or Podman, and the remote spike built (`../remote`), for the window and its checks.

```
python3 trail.py project <dir>                        # a sample project, from sample/
python3 trail.py new <repo> <name> [--git same-path|cli|none] [--config …] [--docker-path podman]
python3 trail.py check <repo> <name>                  # git inside, then on the host
../remote/target/release/remote-spike docker:<remoteUser>@<container> <workspace>
python3 trail.py down <repo> <name>
```

`trail.py new` does what the app would: a new worktree on a branch of its name, in
`<repo>.worktrees/<name>`, locked; then `devcontainer up` with the worktree as the workspace,
and the main repository's git directory mounted at its host path. It prints the container, the
workspace path inside it and the remote user, as JSON.

`sample/` is the project: a devcontainer on Microsoft's Debian base image with the Node and
Claude Code features, and a second one, `.devcontainer/rust/`, on the official `rust:1` image.

## Findings

Measured on 2026-12-18, on Linux, with Docker 29 (rootful) and rootless Podman 6.2, and the
`devcontainer` CLI 0.93.0.

### Git inside: the main repository's git directory, at its host path

A worktree's `.git` file names the main repository's git directory by absolute path, so in a
container with only the worktree mounted, git fails: `gitdir file does not point to a valid
repository`. Three ways round it, on two images:

| | Base image (Debian 13, git 2.56) | `rust:1` (Debian 13, git 2.47) |
|---|---|---|
| Nothing more | fails | fails |
| Git directory mounted at its host path (`--mount type=bind,…`) | works | works, but see root below |
| The CLI's `--mount-git-worktree-common-dir` | works | fails, and breaks the repository for every old git |

- **Mounted at its host path works with any git:** status, log and commits inside, the commit on
  the host's branch, the host's worktree clean afterwards.
- **The CLI's own option is out.** It needs a worktree made with `git worktree add
  --relative-paths`, which sets `extensions.relativeWorktrees` in the shared repository's
  config. Git before 2.48 then refuses the whole repository, every worktree and the main
  checkout, in any container: `unknown repository extension found: relativeworktrees`. The
  official `node`, `python`, `rust` and `golang` images all have git 2.47.3; Microsoft's base
  images build git 2.56 from source.

### Worktrees must be locked

In a container, every other trail's worktree isn't mounted, so git there sees them as missing:
`git worktree prune -n` inside offered to remove every other worktree's metadata from the shared
repository. An agent running `git worktree prune`, or `git gc` after three months, would break
the other trails. `git worktree add --lock`, git's own answer for worktrees on a drive that isn't
always there, stops it: locked, nothing is prunable.

### A root user under rootful Docker breaks the repository

The base images run as `vscode`, which the CLI gives the host user's uid, so what it writes in
the mounted repository is the user's. `rust:1` runs as root:

- **Git refuses first:** `detected dubious ownership`, as the repository isn't root's. Passing
  `safe.directory=*` in the environment (`GIT_CONFIG_COUNT`) gets past it without changing the
  container.
- **Then a commit as root writes root-owned files into the shared `.git`:** 8 of them, among
  them two object folders. Committing on the host failed after: `Permission denied`. Every
  worktree shares those folders, so it breaks them all.
- **Rootless Podman doesn't have the problem:** root in the container is the user on the host.
  The same image and commit there left nothing that wasn't the user's, and the host committed
  after.

So the app can't let a root user write the shared repository under rootful Docker: it has to
refuse, or warn, and point at Podman or a non-root `remoteUser`.

### Running things as the remote user

- **`docker exec` runs as the image's user,** root for the base image too, not the
  devcontainer's `remoteUser`. `ridged` and its terminals must run as `remoteUser`, or they are
  the root case above.
- **`docker exec -u <remoteUser>` costs 50 ms; `devcontainer exec` 450 ms,** as it starts Node
  each time. Its environment is the same but for paths a login shell adds, and the terminal runs
  a login shell. So the app reads `remoteUser` from `devcontainer up`'s result and uses
  `docker exec -u`. The remote spike's targets now take a user: `docker:vscode@<container>`.
- **`docker exec` sets no `SHELL`,** so `ridged` started `/bin/sh` for terminals. It now takes
  the shell from the user's passwd entry: bash for `vscode`.
- **No git identity:** the CLI doesn't copy the host's `~/.gitconfig`, as VS Code's extension
  does, so git in the container has no name or email. Claude Code committed by reusing the
  previous commit's author. The app has to pass the user's identity in, as environment.

### The CLI otherwise does its job

- **`--no-lockfile`:** without it, the CLI writes `.devcontainer/devcontainer-lock.json` into the
  user's worktree whenever features are used, a file git doesn't know.
- **Parent folders appear as root:** mounting the git directory at its host path makes the
  engine create its parents in the container, owned by root: `/home/<user>` for a repository in
  the user's home. Harmless unless something in the container wants that path: here, a test
  repository under `/tmp/claude-1000` made Claude Code refuse its own temp folder of that name.
- **One container per worktree comes free:** the CLI labels each container with its workspace
  folder, so each worktree gets its own.

### The cost

| | Time |
|---|---|
| New worktree | under 0.1 s |
| `devcontainer up`, first, image and features built | 48 s |
| `devcontainer up`, a new worktree once they are | 3 s |
| The same under Podman, first, image pulled | 18 s |
| Stopping a trail's container | 0.17 s |
| `devcontainer up` on a stopped one | 0.5 s (`docker start`: 0.2 s) |
| `ridged` deployed and connected inside | 0.18 s |

Inside the container, everything through `ridged` was under a few milliseconds: round trips
0.1 ms, git status 2 ms.

### Idle containers: pausing saves almost nothing

Stopping a container takes `ridged` and every terminal with it; starting it again doesn't run the
post-create command again, but the terminals are gone. Pausing it (`docker pause`) freezes every
process instead: paused for 6 s, a counter in the container stopped and went on from where it
was, and `ridged` was the same process after. Pausing took 31 ms and resuming 17 ms, with no CPU
used while paused but the memory still held. The remote window's link went quiet, failed to
reconnect while the container was paused ("unpause the container before exec"), and attached to
the same server once it was resumed. Rootless Podman pauses the same way.

But an idle trail's container hardly costs CPU to begin with: with `ridged`, a login shell and
Claude Code at its prompt, 0.25% of a core and 80 MB. So pausing saves next to nothing, and
stopping, which would free the memory, ends the terminals. The design keeps containers running
while their trail is open.

### The agent

Claude Code, from the devcontainer feature, ran in the trail's terminal as `vscode`. Signed in by
hand, it changed `hello.txt` and committed. On the host: the commit on the trail's branch, every
file in `.git` and the worktree still the user's, the worktree clean and locked, a commit from
the host after, and `git fsck` clean.

- **Signing in is per container:** a new trail's container has no Claude Code sign-in. Sharing
  one with every container is a decision still to make.
- **Pushing wasn't tried:** the container has none of the host's credentials for a remote.
