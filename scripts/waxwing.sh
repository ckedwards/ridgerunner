#!/bin/sh
# Builds waxwing, in release, for each platform this machine can build it
# for, and puts the builds in a folder as waxwing-<platform>, beside the
# ridged-<platform> builds scripts/ridged.sh makes there; ridged.sh runs it.
#
#   scripts/waxwing.sh <folder>
#
# Linux builds the two Linux builds, static with musl and linked by rust-lld
# as ridged's are; their C (aws-lc-sys, zstd-sys) is compiled by zig cc,
# through scripts/zig-cc.sh. A Mac builds those and its own.
set -eu

[ $# -eq 1 ] || { sed -n '2,11p' "$0"; exit 2; }
# The real zig, not mise's shim, which finds no version in the folders cc-rs
# compiles in.
ZIG=$(mise which zig 2>/dev/null || command -v zig) || {
    echo "waxwing.sh: zig isn't installed (mise install)" >&2
    exit 1
}
export ZIG
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(git rev-parse --show-toplevel)"
scripts=$(pwd)/scripts

build() { # build <platform> <rust target>
    cargo build --release --locked -p waxwing-cli --target "$2"
    cp "target/$2/release/waxwing" "$out/waxwing-$1.new"
    mv -f "$out/waxwing-$1.new" "$out/waxwing-$1"
}

musl() { # musl <platform> <arch>
    t=$2-unknown-linux-musl
    tu=$(echo "$t" | tr - _)
    export "CC_$tu=$scripts/zig-cc.sh" "AR_$tu=$scripts/zig-ar.sh" "ZIG_CC_TARGET=$2-linux-musl"
    build "$1" "$t"
}

musl linux-x86_64 x86_64
musl linux-aarch64 aarch64
if [ "$(uname -sm)" = "Darwin arm64" ]; then
    build macos-aarch64 aarch64-apple-darwin
fi
