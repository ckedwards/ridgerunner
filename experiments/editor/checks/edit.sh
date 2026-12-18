#!/usr/bin/env bash
# Typing, undo, redo, find, replace all and save, driven in-process by
# gpui-kit's driver: no window manager or input tools needed. Works on a copy
# of the file and checks the saved result against sed.
#
# Usage: checks/edit.sh <file.rs> [output dir]
# No screenshots: GPUI 0.3.0 can't render a window to an image on Linux.
# Needs the driven build: cargo build --profile driven
set -euo pipefail
src=$1 out=${2:-$(mktemp -d)}
bin=$(dirname "$0")/../target/driven/editor-spike
work=$out/work.rs
mkdir -p "$out"
cp "$src" "$work"

GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=900x700 "$bin" "$work" > "$out/replies.jsonl" 2> "$out/stderr.log" <<SCRIPT || true
frame 3
# Type a function at the end, undo it, redo it.
key ctrl-end
key enter
type "fn typed_by_the_driver() -> u32 { 42 }"
frame 2
key ctrl-z
frame 2
key ctrl-y
frame 2
# Replace every "decoration", in any case, with "Ornament".
key ctrl-h
type Decoration
key tab
type Ornament
wait 300
key ctrl-alt-enter
wait 300
key escape
key ctrl-s
frame 2
quit
SCRIPT

if grep -q '"ok":false' "$out/replies.jsonl"; then
  echo "driver command failed:"; grep '"ok":false' "$out/replies.jsonl"; exit 1
fi
expected=$(mktemp)
{ sed 's/decoration/Ornament/gI' "$src"; printf '\nfn typed_by_the_driver() -> u32 { 42 }'; } > "$expected"
if cmp -s "$expected" "$work"; then
  echo "ok: saved file is the original with the replace and the typed line"
else
  echo "FAIL: saved file differs from expected"; diff <(tail -3 "$expected") <(tail -3 "$work") || true; exit 1
fi
echo "driver replies in $out"
