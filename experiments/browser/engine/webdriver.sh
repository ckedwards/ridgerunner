#!/usr/bin/env bash
# Builds Ladybird's WebDriver, which engine/ladybird/build.py leaves out, in its
# build directory, and puts it in a folder of its own with the spike's shim
# beside it as "Ladybird", the browser WebDriver starts for each session.
# Prints the WebDriver to pass as LADYBIRD_WEBDRIVER.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cache=${XDG_CACHE_HOME:-$HOME/.cache}/ridgerunner-ladybird
build=$(ls -d "$cache"/work-*/build | tail -1)
source=$(ls -d "$cache"/ladybird-* | tail -1)
pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$source/rust-toolchain.toml")
RUSTUP_TOOLCHAIN=$pin ninja -C "$build" WebDriver >&2
out=$cache/webdriver/bin
mkdir -p "$out"
cp "$build/bin/WebDriver" "$out/WebDriver"
ln -sf "$here/../webdriver-shim.py" "$out/Ladybird"
echo "$out/WebDriver"
