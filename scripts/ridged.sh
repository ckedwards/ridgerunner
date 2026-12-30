#!/bin/sh
# Builds ridged, in release, for each platform this machine can build it for,
# and puts the builds in a folder as ridged-<platform>, with waxwing-<platform>
# beside each (scripts/waxwing.sh): the folder the app reads from RIDGED_DIR,
# and carries in an install.
#
#   scripts/ridged.sh <folder>
#
# Linux builds the two Linux builds, static with musl, linked by rustup's
# rust-lld (.cargo/config.toml); a Mac builds those and its own. The platforms
# are PLATFORMS in crates/app/src/link.rs.
set -eu

[ $# -eq 1 ] || { sed -n '2,11p' "$0"; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(git rev-parse --show-toplevel)"

build() { # build <platform> <rust target>
    cargo build --release --locked -p daemon --target "$2"
    cp "target/$2/release/ridged" "$out/ridged-$1.new"
    mv -f "$out/ridged-$1.new" "$out/ridged-$1"
}

build linux-x86_64 x86_64-unknown-linux-musl
build linux-aarch64 aarch64-unknown-linux-musl
if [ "$(uname -sm)" = "Darwin arm64" ]; then
    build macos-aarch64 aarch64-apple-darwin
fi

scripts/waxwing.sh "$out"
