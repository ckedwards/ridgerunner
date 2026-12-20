#!/bin/sh
# Builds and runs this checkout's app apart from any other Ridgerunner on the
# machine, such as the one scripts/install.sh put in ~/.local or another
# worktree's: `scripts/dev.sh`, or `scripts/dev.sh ~/code/app`.
#
# Each checkout gets, in target/dev/:
#   state/   its own state file, so its workspaces and settings aren't yours
#   data/    its own browser profile
#   ridged   a copy of its ridged with the checkout's path added at the end,
#            which gives it a build of its own, so it starts its own server
#            rather than attaching to the terminals of an app on the same
#            build
#
# It runs with the checkout's own Ladybird install, built if its host changed,
# rather than a LADYBIRD_DIR it was started with: the installed app sets one
# in its terminals, and its host would lack what this checkout added.
#
# The first two are set as XDG_STATE_HOME and XDG_DATA_HOME, which its
# terminals inherit too. gh keeps its extensions, such as gh stack, in its
# folder under XDG_DATA_HOME, so data/gh links to the user's own. Delete
# target/dev to start afresh.
set -eu

[ "$(uname -s)" = Linux ] || { echo "dev.sh: Linux only for now" >&2; exit 1; }
cd "$(git rev-parse --show-toplevel)"
dev=$PWD/target/dev

# Zig, which builds libghostty, comes from mise.
run() { if command -v mise >/dev/null; then mise exec -- "$@"; else "$@"; fi; }

run cargo build --release -p daemon --target x86_64-unknown-linux-musl
run cargo build --release -p ridgerunner
ladybird=$(python3 crates/browser/engine/ladybird/build.py --print-install-dir | tail -n 1)
[ -f "$ladybird/.complete" ] || { echo "dev.sh: no Ladybird install at $ladybird" >&2; exit 1; }

mkdir -p "$dev/state" "$dev/data"
gh_data=${XDG_DATA_HOME:-$HOME/.local/share}/gh
if [ -d "$gh_data" ] && [ ! -e "$dev/data/gh" ]; then
    ln -s "$gh_data" "$dev/data/gh"
fi
cp target/x86_64-unknown-linux-musl/release/ridged "$dev/ridged.new"
printf '\nridgerunner dev build: %s\n' "$PWD" >>"$dev/ridged.new"
mv -f "$dev/ridged.new" "$dev/ridged"

# A relative folder is from where this was run, not the checkout.
cd "$OLDPWD"
XDG_STATE_HOME="$dev/state" XDG_DATA_HOME="$dev/data" RIDGED="$dev/ridged" \
    LADYBIRD_DIR="$ladybird" exec "$dev/../release/ridge" "$@"
