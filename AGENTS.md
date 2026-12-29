# Ridgerunner

Rust, with GPUI for the app. The design, the order of work and the decisions made so far are in `docs/design.md`. The work goes through the spikes listed there, in order; the app is being built in `crates/`, from the seventh on.

## Before 1.0

Nothing has shipped, so there's no backward compatibility to keep.

- The app puts its own matching `ridged` on each host, so the protocol between them changes freely, with no version negotiation or shims.
  The one exception is what servers of different builds say to each other on `ridged-<build>.ctl` (`crates/daemon/src/builds.rs`): those messages stay as they are, and new ones are only added.
- Settings and stored formats change freely too, with no migrations or deprecation paths.

## Scope

The app is small on purpose: the feature list in `docs/design.md` is the product.

- Don't add a feature, setting or panel that isn't there. Say what you'd add and why, and leave it out.
- That limits what you add on your own, not what the user can choose: a feature they ask for goes in, and onto the feature list in `docs/design.md`.
- A change that makes or reverses a design decision updates `docs/design.md` in the same pull request, with a row in its decisions table.

## Commits

Every commit message follows `CONTRIBUTING.md`; a hook checks it, and `scripts/commit-lint.sh --message "…"` checks one before committing.

- Title: `<type>(<scope>): <summary>`, summary in the imperative, lowercase start, no full stop.
- Types: `build`, `ci`, `docs`, `feat`, `fix`, `perf`, `refactor`, `test`, `revert`. Tooling in `scripts/` is `build(dev-infra)`; test infrastructure is `test`.
- Scope: the crate changed (`app`, `daemon`, `proto`, `term`, `browser`, `dev-infra`); none for changes across crates or for `docs`. A new crate's name is added to `SCOPES` in `scripts/commit-lint.sh`.
- Body: why the change was made, at least 20 characters (all types but `docs`).
- Breaking changes: `!` in the title (`feat(proto)!: …`) and a `BREAKING CHANGE:` footer with what breaks and how to migrate.

## Pull requests

Pull requests are squashed or rebased, never merged with a merge commit. A squash merge makes the pull request's title the first line of the commit on `master`, so the title follows the same rules as a commit's first line, with `!` when any of its commits has a `BREAKING CHANGE:` footer. `scripts/commit-lint.sh --title "…" master..HEAD` checks one before opening the pull request.

CI (`.github/workflows/`) checks each pull request: the layout, the build and tests on Linux x86_64, the whole branch for secrets, and its commits and title against these rules. The hooks check the same before a commit, so CI should only catch what was committed without them.

## Code

rustfmt decides the layout, with its defaults. A pre-commit hook checks the staged Rust files; `cargo fmt` fixes what it reports.

Text that can be cut off with "…" is drawn with `Clipped` (`crates/app/src/clipped.rs`), not `.truncate()`, so it shows its full value in a tooltip on hover when it's cut. The user can always read what the window shortened.

An area that scrolls has gpui-kit's `Scrollbar` (`gpui_kit::component::scroll`), over the area's `ScrollHandle`, `UniformListScrollHandle` or `ListState`, as the last child of a `relative()` box around it, so the user can see there's more and drag to it. When it shows, how wide it is and its colors are left to the theme, as the source view's are, unless `docs/design.md` says otherwise for that place.

A keyboard shortcut is a row in `crates/app/src/shortcuts.rs`, so Settings lists it and the user can change it: handlers match keys with `Keys::find`, and menus and tooltips show them with `Keys::label`, never written in. Defaults avoid keys a terminal program reads. A dialog's Enter, Esc and arrows, and text editing keys, aren't shortcuts.

Clippy checks the code in CI on each platform it builds, with warnings as errors. It's too slow for the hook, so run it before pushing: `mise exec -- cargo clippy --workspace --all-targets -- -D warnings` (Zig builds libghostty).

- Fix what it reports rather than allowing it.
- Where a lint doesn't fit, `#[allow(clippy::…)]` on that item, with a comment saying why.
- Ask before turning a lint off for the whole workspace.

## Dependencies

Ridgerunner is to be MIT-licensed. Don't add a dependency under the GPL or AGPL: of Zed's crates only GPUI is Apache-2.0, and the rest, its editor among them, are GPL. MIT, Apache-2.0 and BSD are fine.

## Secrets

No secrets in the repository: it's to be public. Betterleaks (`scripts/secrets.sh`) checks what's staged in the pre-commit hook, and the branch's whole history in the pre-push hook and CI; an exception for a test fixture or placeholder goes in `.betterleaks.toml`, limited to its rule and file, with why. When the file moves, the exception keeps the old path too, as earlier commits have it there.

## Workflows

Actions used in `.github/workflows/` are pinned in `.github/workflows/actions.lock`. After adding or changing a workflow, run `gh actions-lock` and commit the lockfile with it; the pre-commit hook refuses a workflow whose actions aren't pinned.

## Running things

- The hooks: `scripts/setup.sh` turns them on, once per clone. Worktrees of a clone share them.
- The hooks' own tests: `scripts/commit-lint.test.sh`.
- Spikes: each is a project of its own in `experiments/<name>/`, committed as `test:` with no scope.
- The app: Rust and Zig are pinned (`rust-toolchain.toml`, `mise.toml`; Zig builds libghostty). Build `ridged` for each platform the app carries with `cargo build --release -p daemon --target <target>`, for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` (a Mac adds `aarch64-apple-darwin`), then run `mise exec -- cargo run --release -p ridgerunner -- [place…]`. `scripts/ridged.sh <folder>` builds the lot into a folder, the layout `RIDGED_DIR` points the app at: a place is a folder, or `<target>:<folder>` such as `ssh:devbox:/srv/api`.
- The app beside another Ridgerunner, such as the installed one or another worktree's: `scripts/dev.sh [--keep] [place…]` builds and runs this checkout's with its own state, browser profile and `ridged` server, in `target/dev/`, so it touches none of the other's workspaces or terminals. When the app exits, its server on this machine ends too, with the terminals and agents in it; `--keep` leaves them running, to test that they're there when the app starts again.
- Tests: `cargo test --workspace`.
- Everyday use: `scripts/install-from-source.sh` installs the checkout's build in `~/.local`, with its own `ridged` and Ladybird, so building the repository doesn't change it; run it again to update.
