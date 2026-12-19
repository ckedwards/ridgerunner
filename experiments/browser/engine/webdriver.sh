#!/usr/bin/env bash
# Builds Ladybird's WebDriver (ladybird-driver), which engine/ladybird/build.py
# leaves out, in its build directory, and puts it in a folder of its own with
# the spike's shim beside it as "ladybird", the browser WebDriver starts for
# each session. Prints the WebDriver to pass as LADYBIRD_WEBDRIVER.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cache=${XDG_CACHE_HOME:-$HOME/.cache}/ridgerunner-ladybird
release=$(sed -n 's/^RELEASE = "\(.*\)"/\1/p' "$here/ladybird/build.py")
build=$cache/work-$release/build
source=$cache/ladybird-$release
pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$source/rust-toolchain.toml")
RUSTUP_TOOLCHAIN=$pin RUSTC_WRAPPER=$here/ladybird/rustc-cap-lints.sh ninja -C "$build" WebDriver >&2
out=$cache/webdriver/bin
mkdir -p "$out"
rm -f "$out/WebDriver" "$out/Ladybird"
cp "$build/bin/ladybird-driver" "$out/ladybird-driver"
ln -sf "$here/../webdriver-shim.py" "$out/ladybird"
echo "$out/ladybird-driver"
