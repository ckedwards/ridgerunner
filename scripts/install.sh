#!/bin/sh
# Installs or updates Ridgerunner from its latest GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/ckedwards/ridgerunner/master/scripts/install.sh | sh
#
# It downloads the release for this machine (macOS on Apple silicon, Linux
# x86_64 or aarch64), checks it against the release's SHA256SUMS and, when gh
# is installed, against its attestation, and puts it in place:
#
#   macOS   ~/Applications/Ridgerunner.app, and ~/.local/bin/ridge linked to it
#   Linux   ~/.local/opt/ridgerunner, ~/.local/bin/ridge linked to it, and the
#           launcher entry and icons in ~/.local/share
#
# Run it again to update. RIDGERUNNER_VERSION picks a release by its tag
# (v0.1.0); RIDGERUNNER_APPS (macOS), RIDGERUNNER_HOME (Linux), XDG_BIN_HOME
# and XDG_DATA_HOME move what it installs. docs/install.md says more, and how
# to remove it.
set -eu

repository=ckedwards/ridgerunner
say() { printf 'ridgerunner: %s\n' "$*" >&2; }
fail() { say "$*"; exit 1; }

case "$(uname -sm)" in
"Darwin arm64") platform=macos-aarch64 ;;
"Linux x86_64") platform=linux-x86_64 ;;
"Linux aarch64" | "Linux arm64") platform=linux-aarch64 ;;
*) fail "no release for $(uname -sm): there are releases for macOS on Apple silicon and Linux x86_64 and aarch64" ;;
esac

if [ -n "${RIDGERUNNER_VERSION:-}" ]; then
    base=https://github.com/$repository/releases/download/$RIDGERUNNER_VERSION
else
    base=https://github.com/$repository/releases/latest/download
fi
archive=ridgerunner-$platform.tar.gz

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
say "downloading $archive from ${RIDGERUNNER_VERSION:-the latest release}"
curl -fsSL --retry 3 -o "$work/$archive" "$base/$archive" || fail "couldn't download $base/$archive"
curl -fsSL --retry 3 -o "$work/SHA256SUMS" "$base/SHA256SUMS" || fail "couldn't download $base/SHA256SUMS"

expected=$(awk -v name="$archive" '$2 == name { print $1 }' "$work/SHA256SUMS")
[ -n "$expected" ] || fail "SHA256SUMS has no line for $archive"
if command -v sha256sum >/dev/null; then
    actual=$(sha256sum "$work/$archive" | cut -d' ' -f1)
else
    actual=$(shasum -a 256 "$work/$archive" | cut -d' ' -f1)
fi
[ "$actual" = "$expected" ] || fail "$archive doesn't match its checksum: not installing it"

# The checksum, from the same release, shows only that the download arrived
# whole. The attestation shows this repository's release.yml built it from a
# v* tag; gh checks it, signed in or not, and signed out reads it with jq.
attestation() {
    set -- "$work/$archive" --repo "$repository" --deny-self-hosted-runners \
        --cert-identity-regex "^https://github\.com/$repository/\.github/workflows/release\.yml@refs/tags/v"
    [ -z "${RIDGERUNNER_VERSION:-}" ] || set -- "$@" --source-ref "refs/tags/$RIDGERUNNER_VERSION"
    if gh auth status >/dev/null 2>&1; then
        signed_in=1
    elif command -v jq >/dev/null; then
        signed_in=0
    else
        return 2
    fi
    # Only the build provenance release.yml makes: GitHub adds a release
    # record of its own to each asset, which says nothing of who built it. A
    # 404 means there's none, so it's told apart from one that doesn't verify.
    status=$(curl -sSL --retry 3 -o "$work/attestations.json" -w '%{http_code}' \
        "https://api.github.com/repos/$repository/attestations/sha256:$actual?predicate_type=https%3A%2F%2Fslsa.dev%2Fprovenance%2Fv1") || return 3
    case $status in
    200) ;;
    404) return 4 ;;
    *) return 3 ;;
    esac
    if [ "$signed_in" = 1 ]; then
        gh attestation verify "$@" >/dev/null || return 1
    else
        jq -c '.attestations[].bundle' "$work/attestations.json" >"$work/attestations.jsonl" || return 3
        gh attestation verify "$@" --bundle "$work/attestations.jsonl" >/dev/null || return 1
    fi
}
by_hand="docs/install.md says how to check it by hand"
if command -v gh >/dev/null; then
    checked=0
    attestation || checked=$?
    case $checked in
    0) say "checked $archive's attestation: release.yml built it from a tag" ;;
    2) say "gh isn't signed in and jq isn't installed, so only the checksum was checked; $by_hand" ;;
    3) fail "couldn't get $archive's attestation from GitHub; try again later, or $by_hand" ;;
    4) fail "$archive has no attestation that release.yml built it (releases before v0.1.3 have none): not installing it" ;;
    *) fail "$archive's attestation doesn't verify: not installing it" ;;
    esac
else
    say "gh isn't installed, so only the checksum was checked, not that release.yml built it; $by_hand"
fi

mkdir "$work/unpacked"
tar -xzf "$work/$archive" -C "$work/unpacked"

bin=${XDG_BIN_HOME:-$HOME/.local/bin}
mkdir -p "$bin"

# Moves the new copy in beside the old, then swaps them, so a failure leaves
# the old one; an app still running keeps the files it opened.
swap() { # swap <new> <place>
    rm -rf "$2.new" "$2.old"
    mv "$1" "$2.new"
    if [ -e "$2" ]; then mv "$2" "$2.old"; fi
    mv "$2.new" "$2"
    rm -rf "$2.old"
}

case "$platform" in
macos-*)
    apps=${RIDGERUNNER_APPS:-$HOME/Applications}
    mkdir -p "$apps"
    app=$apps/Ridgerunner.app
    swap "$work/unpacked/Ridgerunner.app" "$app"
    ln -sf "$app/Contents/MacOS/ridge" "$bin/ridge"
    # it's signed ad hoc, which is enough to run without a quarantine mark;
    # this only checks the bundle arrived whole
    codesign --verify --deep --strict "$app" 2>/dev/null || say "warning: $app doesn't verify with codesign"
    say "installed $(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist" 2>/dev/null || echo Ridgerunner) in $app"
    say "open it from Finder or Spotlight, or run \`ridge\` (a link in $bin)"
    ;;
linux-*)
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    dest=${RIDGERUNNER_HOME:-$HOME/.local/opt/ridgerunner}
    mkdir -p "$(dirname "$dest")"
    unpacked=$work/unpacked/ridgerunner
    swap "$unpacked" "$dest"
    ln -sf "$dest/bin/ridge" "$bin/ridge"
    (cd "$dest/share/icons" && find . -type f) | while read -r icon; do
        mkdir -p "$(dirname "$data/icons/$icon")"
        cp "$dest/share/icons/$icon" "$data/icons/$icon"
    done
    mkdir -p "$data/applications"
    sed "s|^Exec=.*|Exec=$dest/bin/ridge|" "$dest/share/applications/ridgerunner.desktop" \
        >"$data/applications/ridgerunner.desktop"
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$data/applications" || true
    fi
    say "installed $(cat "$dest/VERSION") in $dest"
    say "start it from the launcher, or run \`ridge\` (a link in $bin)"
    ;;
esac

case ":$PATH:" in
*":$bin:"*) ;;
*) say "$bin isn't on your PATH; add it to run \`ridge\` from a terminal" ;;
esac
