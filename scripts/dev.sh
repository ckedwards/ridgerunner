#!/bin/sh
# Builds and runs this checkout's app apart from any other Ridgerunner on the
# machine, such as the one scripts/install-from-source.sh put in ~/.local or
# another worktree's: `scripts/dev.sh`, or `scripts/dev.sh ~/code/app`.
#
# Each checkout gets, in target/dev/:
#   state/   its own state file, so its workspaces and settings aren't yours
#   data/    its own browser profile
#   ridged/  copies of its ridged builds with the checkout's path added at
#            the end, which gives them builds of their own, so they start
#            their own servers rather than attaching to the terminals of an
#            app on the same build
#
# It runs with the checkout's own Ladybird install, built if its host changed,
# rather than a LADYBIRD_DIR it was started with: the installed app sets one
# in its terminals, and its host would lack what this checkout added.
#
# With the cookie handoff on, turning it on or starting it registers this
# checkout's extension helper with the browsers, in place of any other's, as
# the browsers keep one per user, and the helper answers only this app:
# restart the other app, or turn the handoff on again in it, to give it back.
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

scripts/ridged.sh target/dev/built
run cargo build --release -p ridgerunner -p extension
ladybird=$(python3 crates/browser/engine/ladybird/build.py --print-install-dir | tail -n 1)
[ -f "$ladybird/.complete" ] || { echo "dev.sh: no Ladybird install at $ladybird" >&2; exit 1; }

mkdir -p "$dev/state" "$dev/data"
gh_data=${XDG_DATA_HOME:-$HOME/.local/share}/gh
if [ -d "$gh_data" ] && [ ! -e "$dev/data/gh" ]; then
    ln -s "$gh_data" "$dev/data/gh"
fi
# ridged was one file before it had a build for each platform
[ -f "$dev/ridged" ] && rm -f "$dev/ridged"
mkdir -p "$dev/ridged"
for built in "$dev"/built/ridged-*; do
    name=$(basename "$built")
    cp "$built" "$dev/ridged/$name.new"
    printf '\nridgerunner dev build: %s\n' "$PWD" >>"$dev/ridged/$name.new"
    mv -f "$dev/ridged/$name.new" "$dev/ridged/$name"
done

# A relative folder is from where this was run, not the checkout.
cd "$OLDPWD"
# The installed app's RIDGERUNNER_EXTENSION_DIR, in its terminals, is left
# out, so this checkout's extension and helper are the ones placed.
XDG_STATE_HOME="$dev/state" XDG_DATA_HOME="$dev/data" RIDGED_DIR="$dev/ridged" \
    LADYBIRD_DIR="$ladybird" exec env -u RIDGERUNNER_EXTENSION_DIR "$dev/../release/ridge" "$@"
