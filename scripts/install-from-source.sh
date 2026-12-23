#!/bin/sh
# Installs Ridgerunner from this checkout for everyday use on this machine,
# away from target/, so building the repository doesn't change the app you
# work in. Run it again to update; restart the app to use the new build.
#
#   ~/.local/opt/ridgerunner/   ridge, ridged for each platform, the
#                               Ladybird install and the browser extension
#   ~/.local/bin/ridge          runs it: `ridge`, or `ridge ~/code/app`
#   ~/.local/share/applications/ridgerunner.desktop, and the icon
#
# RIDGERUNNER_HOME, XDG_BIN_HOME and XDG_DATA_HOME move these. Deleting the
# three removes it; the state is apart, in ~/.local/state/ridgerunner.
#
# An update that changes ridged starts a server of its own. Runs' sessions
# stay in the old one until restarted from the app, at a stopping place: an
# agent then resumes its conversation in the new one, and a shell starts
# afresh.
set -eu

[ "$(uname -s)" = Linux ] || { echo "install-from-source.sh: Linux only for now" >&2; exit 1; }
cd "$(git rev-parse --show-toplevel)"

dest=${RIDGERUNNER_HOME:-$HOME/.local/opt/ridgerunner}
bin=${XDG_BIN_HOME:-$HOME/.local/bin}
data=${XDG_DATA_HOME:-$HOME/.local/share}
version=$(git describe --always --dirty)

# Zig, which builds libghostty, comes from mise.
run() { if command -v mise >/dev/null; then mise exec -- "$@"; else "$@"; fi; }

echo "Building $version…"
run cargo build --release -p ridgerunner -p extension
ladybird=$(python3 crates/browser/engine/ladybird/build.py --print-install-dir | tail -n 1)
[ -f "$ladybird/.complete" ] || { echo "install-from-source.sh: no Ladybird install at $ladybird" >&2; exit 1; }

# Each file is copied beside its place and moved over it, so an app already
# running keeps the build it started with.
mkdir -p "$dest" "$bin"
put() {
    cp "$1" "$2.new"
    mv -f "$2.new" "$2"
}
put target/release/ridge "$dest/ridge"
mkdir -p "$dest/extension"
rm -rf "$dest/extension/web.new"
cp -R crates/extension/web "$dest/extension/web.new"
rm -rf "$dest/extension/web"
mv "$dest/extension/web.new" "$dest/extension/web"
put target/release/ridgerunner-extension-host "$dest/extension/ridgerunner-extension-host"
# ridged was one file before it had a build for each platform
[ -f "$dest/ridged" ] && rm -f "$dest/ridged"
scripts/ridged.sh "$dest/ridged"

# The browser host is pinned too: the app otherwise takes the newest build in
# the cache, which may be one made for a later version of the app. The two
# newest copies are kept, the older one for an app still running.
name=$(basename "$ladybird")
if [ ! -d "$dest/$name" ]; then
    rm -rf "$dest/$name.new"
    cp -a --reflink=auto "$ladybird" "$dest/$name.new"
    mv "$dest/$name.new" "$dest/$name"
fi
touch "$dest/$name"
# shellcheck disable=SC2012 # names are ours: install-<release>-<hash>
ls -dt "$dest"/install-* | tail -n +3 | while read -r old; do rm -rf "$old"; done

cat >"$bin/ridge.new" <<EOF
#!/bin/sh
# Ridgerunner $version, installed by scripts/install-from-source.sh from $(pwd).
export RIDGED_DIR="$dest/ridged"
export LADYBIRD_DIR="$dest/$name"
export RIDGERUNNER_EXTENSION_DIR="$dest/extension"
exec "$dest/ridge" "\$@"
EOF
chmod +x "$bin/ridge.new"
mv -f "$bin/ridge.new" "$bin/ridge"

for size in 16 24 32 48 64 128 256 512; do
    mkdir -p "$data/icons/hicolor/${size}x$size/apps"
    put "identity/logos/icon-$size.png" "$data/icons/hicolor/${size}x$size/apps/ridgerunner.png"
done
mkdir -p "$data/icons/hicolor/scalable/apps" "$data/applications"
put identity/logos/icon.svg "$data/icons/hicolor/scalable/apps/ridgerunner.svg"

# The window's app id is `ridgerunner`, which ties it to this entry.
cat >"$data/applications/ridgerunner.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Ridgerunner
Comment=Run and supervise coding agents across your workspaces
Exec=$bin/ridge
Icon=ridgerunner
Terminal=false
Categories=Development;
StartupWMClass=ridgerunner
EOF
if command -v update-desktop-database >/dev/null; then
    update-desktop-database -q "$data/applications" || true
fi

echo "Installed Ridgerunner $version in $dest."
case ":$PATH:" in
*":$bin:"*) echo "Start it from the launcher, or run \`ridge\`." ;;
*) echo "Start it from the launcher, or run $bin/ridge ($bin isn't on your PATH)." ;;
esac
