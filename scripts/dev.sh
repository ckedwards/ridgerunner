#!/bin/sh
# Builds and runs this checkout's app apart from any other Ridgerunner on the
# machine, such as the one scripts/install-from-source.sh put in ~/.local or
# another worktree's: `scripts/dev.sh`, or `scripts/dev.sh ~/code/app`.
#
#   scripts/dev.sh [--keep] [place…]
#
# When the app exits, however it does, its ridged server on this machine is
# ended, with the terminals and agents in it, which would otherwise go on with
# no app to show them, even once the worktree is deleted. One left by a run
# that couldn't, as when this script was killed, is ended by the next. A
# server it started on an SSH host or in a container is left as it is.
#
# --keep leaves the server and its sessions running, to test that they're
# there when the app starts again. The next run finds them, and ends them when
# it exits, unless it has --keep too.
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
keep=
[ "${1:-}" != --keep ] || { keep=1; shift; }
cd "$(git rev-parse --show-toplevel)"
dev=$PWD/target/dev
# The line that makes a ridged this checkout's own.
mark="ridgerunner dev build: $PWD"

# Zig, which builds libghostty, comes from mise.
run() { if command -v mise >/dev/null; then mise exec -- "$@"; else "$@"; fi; }

scripts/ridged.sh target/dev/built
run cargo build --release -p ridgerunner -p extension
ladybird=$(python3 crates/browser/engine/ladybird/build.py --print-install-dir | tail -n 1)
[ -f "$ladybird/.complete" ] || { echo "dev.sh: no Ladybird install at $ladybird" >&2; exit 1; }

# Ends the servers of this checkout's dev builds, each through its own build of
# ridged, in the folder the app copies them to. An earlier build's may be
# running too, so they're found by the mark rather than by the last build.
end_servers() {
    for ridged in "${XDG_CACHE_HOME:-$HOME/.cache}"/ridgerunner/ridged-*; do
        [ -S "/tmp/ridgerunner-$(id -u)/$(basename "$ridged").sock" ] || continue
        tail -n 1 "$ridged" | grep -aqxF -- "$mark" || continue
        "$ridged" stop || echo "dev.sh: couldn't end the server of $ridged" >&2
    done
}

mkdir -p "$dev/state" "$dev/data"

# Each run holds the lock, shared, while its app runs, so one that can have it
# alone knows that no other app of this checkout is using the servers.
exec 9>"$dev/lock"
if flock -n -x 9 && [ ! -e "$dev/kept" ]; then end_servers; fi
flock -s 9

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
    printf '\n%s\n' "$mark" >>"$dev/ridged/$name.new"
    mv -f "$dev/ridged/$name.new" "$dev/ridged/$name"
done
# waxwing, beside each, as built: the app names its copies by their own build.
for built in "$dev"/built/waxwing-*; do
    name=$(basename "$built")
    cp "$built" "$dev/ridged/$name.new"
    mv -f "$dev/ridged/$name.new" "$dev/ridged/$name"
done

# Left for the next run to find, even if this script is killed.
if [ -n "$keep" ]; then touch "$dev/kept"; else rm -f "$dev/kept"; fi

app=
finish() {
    status=$?
    trap - EXIT
    trap '' HUP INT TERM
    if [ -n "$app" ]; then
        kill "$app" 2>/dev/null || :
        wait "$app" || :
    fi
    if [ -z "$keep" ] && flock -n -x 9; then end_servers; fi
    exit "$status"
}
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

# A relative folder is from where this was run, not the checkout.
cd "$OLDPWD"
# In the background, as a trap waits for a program in the foreground to end.
# The shell has a background program ignore Ctrl+C, and all it starts would
# too, so env undoes that. The lock isn't passed on: the server would hold it.
# The installed app's RIDGERUNNER_EXTENSION_DIR, in its terminals, is left
# out too, so this checkout's extension and helper are the ones placed.
XDG_STATE_HOME="$dev/state" XDG_DATA_HOME="$dev/data" RIDGED_DIR="$dev/ridged" \
    LADYBIRD_DIR="$ladybird" env --default-signal=INT,QUIT -u RIDGERUNNER_EXTENSION_DIR \
    "$dev/../release/ridge" "$@" 9>&- &
app=$!
status=0
wait "$app" || status=$?
app=
exit "$status"
