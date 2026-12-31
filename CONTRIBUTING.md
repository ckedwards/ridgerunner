# Contributing

## Setting up

After cloning, turn the git hooks on:

```
scripts/setup.sh
```

It points git at `.githooks` (`git config core.hooksPath .githooks`). The setting belongs to the clone, so it's run once, and every worktree of that clone has the hooks. They need bash, git and curl, and rustfmt once there's Rust to check.

| Hook | Checks |
|---|---|
| `commit-msg` | The message, against the rules below (`scripts/commit-lint.sh`) |
| `pre-commit` | What's staged: no secrets, pinned workflow actions, and the Rust's layout |
| `pre-push` | The whole history of each branch pushed: no secrets, as CI checks |
| `post-checkout` | Nothing: it seeds a new worktree's `target/` with a copy-on-write clone of the main checkout's (leaving out `target/dev/`), so its first build reuses the dependencies. It does nothing on a filesystem without clones |

CI (`.github/workflows/`) checks the same on each pull request, and builds and tests it, so it should only catch what was committed or pushed without the hooks.

## Code style

[rustfmt](https://github.com/rust-lang/rustfmt) decides the layout, with its defaults. The pre-commit hook checks the staged Rust files, and `cargo fmt` fixes what it reports.

## Dependencies

Ridgerunner is to be MIT-licensed, so a dependency has to allow that: MIT, Apache-2.0 and BSD are fine, and the GPL and AGPL aren't. Of Zed's crates only GPUI is Apache-2.0; the rest, its editor among them, are GPL.

## Secrets

No secrets go in the repository, and it's to be public. [Betterleaks](https://github.com/betterleaks/betterleaks) checks for them with its own rules (`scripts/secrets.sh`, which downloads one pinned release and checks it against its checksum before running it): the pre-commit hook over what's staged, and the pre-push hook over every commit in the history of each branch pushed, as CI does (`scripts/secrets.sh history` runs it on the branch checked out). If it finds one, remove it, and if it was ever pushed, revoke it: the history keeps it. If what it found only looks like a secret (a test fixture, a placeholder), add an exception to `.betterleaks.toml`, limited to that rule and file, and say why. When the file moves, keep its old path in the exception too: the earlier commits still have it there.

Personal details stay out too, in files, commits, branches and pull requests: whose machine something ran on, where they work, their accounts and email. Write generically: "a Mac", "another machine", `example.com` in an example (`contoso` only where it needs a company), and no corporate site that isn't needed.

## Workflows

Every action a workflow in `.github/workflows/` uses is pinned to a commit in `.github/workflows/actions.lock`, written by [gh actions-lock](https://github.com/github/gh-actions-lock) (`gh extension install github/gh-actions-lock`). When you add or change a workflow, or the version of an action it uses, run `gh actions-lock` and commit the lockfile with it. The pre-commit hook checks that every action has an entry.

## Branches

A branch is named for the type of its change and what it's about: `feat/changes-view`, `fix/cursor-shape`, `build/commit-lint`, `docs/design`.

A spike's branch is `spike/<name>`, for its folder in `experiments/<name>/`. It stays unpushed, and its README carries the findings to the real implementation: see Spikes in `AGENTS.md`.

## Commit messages

Commits follow rules adapted from [Angular's commit message guidelines](https://github.com/angular/angular/blob/main/contributing-docs/commit-message-guidelines.md). The `commit-msg` hook checks every commit (`scripts/setup.sh` turns it on). To check a message yourself: `scripts/commit-lint.sh --message "…"`, and a range of commits: `scripts/commit-lint.sh --range master..HEAD`.

Pull requests are merged by squashing or rebasing, never with a merge commit. A squash merge makes the pull request's title the first line of its commit, so the title follows the same rules as a commit's first line, with a `!` when any of its commits has a breaking change. To check one before opening the pull request: `scripts/commit-lint.sh --title "…" master..HEAD`.

```
<type>(<scope>): <summary>
                                      ← blank line
<body: why the change was made>
                                      ← blank line
<footers: BREAKING CHANGE, DEPRECATED, Fixes #123, …>
```

### Type

| Type | For |
|---|---|
| `build` | The build system, dependencies and developer tooling (`build(dev-infra)` for `scripts/` and the hooks) |
| `ci` | CI configuration (`.github/`) |
| `docs` | Documentation only |
| `feat` | A new feature |
| `fix` | A bug fix |
| `perf` | A change that improves performance |
| `refactor` | A change that neither fixes a bug nor adds a feature |
| `test` | Adding or correcting tests, test infrastructure, and spikes (`experiments/`) |
| `revert` | Undoing an earlier commit |

There's no `chore`: pick the type that says what changed.

### Scope

The crate the commit changes, or `dev-infra` for `scripts/` and other developer tooling. Leave the scope out when a change spans several crates, for `docs` commits, and for spikes.

| Scope | For |
|---|---|
| `app` | The desktop app: windows, tabs, the file tree, the viewer, the editor and the changes view |
| `daemon` | `ridged`: files, git, watching and terminals on the machine a trail is on |
| `proto` | What the app and `ridged` say to each other |
| `term` | The terminal: libghostty-vt and drawing its grid |
| `browser` | The browser host and its view in the app |
| `extension` | The Ridgerunner browser extension (`extensions/`) and its native messaging helper |
| `waxwing` | Waxwing, the native agent: its loop, store and tools, the `waxwing` binary, and the messages on its pipes (`crates/waxwing*`) |
| `testing` | What the crates' tests share (`crates/testing`) |
| `dev-infra` | `scripts/`, the hooks and other developer tooling |

The list is `SCOPES` in `scripts/commit-lint.sh`: a new crate's name is added there, and here.

### Summary

- In the imperative: "add the watcher", not "added" or "adds".
- Starting with a lowercase letter, with no full stop at the end.
- The whole first line within 100 characters.

### Body

Required for every type except `docs`, and at least 20 characters. Say why the change was made: the motivation, and how behavior differs from before.

### Breaking changes

A breaking change has **both**:
- a `!` before the colon in the title, so it's visible in `git log --oneline` and pull request titles: `feat(proto)!: send file changes as one batch`;
- a `BREAKING CHANGE:` footer saying what breaks, then a blank line and how to migrate.

```
feat(proto)!: send file changes as one batch

An agent saving forty files sent forty messages, and the tree redrew
for each one.

BREAKING CHANGE: `changes` carries a `batch` of paths, not one `change`.

Read `batch` wherever a client read `change`.
```

Deprecations use a `DEPRECATED:` footer in the same way, with the recommended replacement.

### Reverts

The title is `revert:` followed by the reverted commit's title, and the body says `This reverts commit <sha>.` and why.

### Examples

```
feat(daemon): keep a terminal running when the app disconnects

Closing the app ended every agent it had started, so a dropped SSH
connection lost whatever they were in the middle of.
```

```
build(dev-infra): check commit messages without Bun

The linter was TypeScript run by Bun, which a Rust project has no other
use for.
```

```
docs: describe the changes view
```
