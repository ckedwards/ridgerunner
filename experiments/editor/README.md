# Spike 2: a large file in gpui-component's code editor

The second spike in [the design](../../docs/design.md#choosing-the-editor-component): open,
highlight and edit a large file in an existing editor component, here the code editor in
gpui-component, and check it against the design's six criteria. Throwaway code: the aim is an
answer, not code to keep.

Status: the editor meets all six criteria, with two weak spots, very long lines and the memory
taken by highlighting a very large file. Not yet checked by hand: the mouse, the trackpad and an
input method (see the end).

## Running it

Needs Rust 1.100 (pinned in `rust-toolchain.toml`, for GPUI 0.3).

```
cargo run --release -- <file>
```

- **Keys:** Ctrl+S saves, Ctrl+Shift+R reloads from disk and drops unsaved edits. The editor's
  own keys do the rest: Ctrl+F finds, Ctrl+H replaces, Ctrl+Z and Ctrl+Y undo and redo. In the
  replace bar, Ctrl+Shift+Enter replaces one match and Ctrl+Alt+Enter all of them; the spike
  binds those, as the component gives its buttons no keys.
- **Watching the file:** a change on disk reloads a clean buffer in place. A buffer with unsaved
  edits gets a banner instead, and a save is refused until it is reloaded.
- **Reloading:** by default the change on disk is applied as edits, from a line diff.
  `SPIKE_RELOAD=whole` replaces the whole buffer instead, for comparison.
- **Other settings:** `SPIKE_FONT` sets the font family (default `JetBrainsMono Nerd Font`, at
  9pt as in the terminal spike), `SPIKE_WRAP=1` turns on soft wrap.
- **Statistics:** with `SPIKE_STATS=1`, keypress-to-frame and frame times go to stderr as it
  runs, and on quit.

## What it's made of

| Piece | Choice |
|---|---|
| Editor | `EditorState` and `Editor` from gpui-component 1.0.0, through `gpui-kit` 1.0.0 with its `tree-sitter-languages` feature (36 grammars) |
| Window and drawing | GPUI 0.3.0, the version gpui-kit pins, the same as the terminal spike |
| Watching the file | A poll of its modification time and size every 250 ms |
| Reloading | A line diff from `similar` 2.7, already in gpui-kit's tree, applied hunk by hunk with the editor's public `set_selected_range` and `replace` |

## Findings

Measured on 2026-12-18, on Linux, under Hyprland on Wayland, at 1.25 scale, with a 22-thread
CPU. The test files: 200,000 lines (7 MB) and 1,000,000 lines (32 MB) of real Rust, cut from the
crates in Cargo's registry, and 5 MB of JSON on one line.

### The six criteria

| Criterion | Result |
|---|---|
| 1. Permissive licence | Yes: Apache-2.0. All 672 crates in the build are permissive. One, `option-ext`, is MPL-2.0, and GPUI already brings it in; `self_cell` is Apache-2.0 or GPL-2.0, and we take Apache-2.0 |
| 2. Works in GPUI on its own | Yes, with GPUI 0.3.0, the version the terminal uses. It needs `gpui_kit::init`, a theme, and its root view around the window's view, which `gpui_kit::open_window` adds. It brings the whole component library along: 727 crates against the terminal's 574 |
| 3. Smooth on large files, with tree-sitter | Yes up to a million lines. Not on very long lines (below) |
| 4. Undo and redo, selection, find and replace | Yes. Replace has no keys of its own, but exports actions the app can bind |
| 5. Replace the contents from outside | Yes, in two ways: the whole buffer, or a range at a time. Applying only what changed works best (below) |
| 6. Actively maintained | Yes: a release every week since November, 1.0.0 on 14 December, commits daily, over 100 contributors, and used in Longbridge's own trading app |

### Speed: fast up to a million lines

| | 200,000 lines | 1,000,000 lines |
|---|---|---|
| Launch to first highlighted frame | 150 ms | 250 ms |
| Keypress to frame, typing | median 1.8–4.9 ms, p95 6.7–8.4 ms | median 3.3–3.8 ms, p95 17 ms |
| Keypress to frame, Page Down | median 2.1 ms, p95 3.4 ms | — |
| Replace all, 8,257 matches | 130 ms | — |
| Search as you type in the find bar | about 21–28 ms a key | — |

- **Highlighting is designed for this.** An edit gets a 2 ms budget for a synchronous
  incremental reparse. A file over 256 KB is parsed in the background 150 ms after the last
  edit, and until then the old syntax tree is adjusted to the edit, so the colours stay put. A
  full parse runs at about 12 MB/s: 550 ms for the 200,000-line file (`examples/parse.rs`).
- **Typing on a syntax error is fine.** A line that doesn't parse, such as a `let` inside a
  `match` arm, just stays uncoloured.

### Very long lines: slow

Opening a file and each edit on a long line cost about 0.5 ms per KB of that line, with or
without highlighting:

| One line of | Opening | Each keystroke on it |
|---|---|---|
| 250 KB | 220 ms | 110 ms |
| 1 MB | 600 ms | 500 ms |
| 5 MB | 2.7 s | 2.6 s: the window stops responding |

Moving the cursor along the line stays fast. Soft wrap makes it worse: 2.8 s to open the 1 MB
line. The component already shapes only the visible part of a long line, so the cost is
somewhere else. Minified bundles, source maps and generated JSON have lines like these.

### Memory: highlighting a very large file costs a lot

| File | Resident | First frame |
|---|---|---|
| A 50-line Rust file | 94 MiB | 140 ms |
| 7 MB as plain text | 121 MiB | 127 ms |
| 7 MB of Rust, highlighted | 375 MiB | 137 ms |
| 32 MB as plain text | 235 MiB | 239 ms |
| 32 MB of Rust, highlighted | 1,443 MiB | 251 ms |
| 5 MB of JSON on one line | 536 MiB | 2.7 s |

- **The base is GPUI:** 94 MiB, against the terminal spike's 101.
- **Text costs about four bytes per byte of file, highlighting about 36 more.** That is about
  40 MiB for a 1 MB source file, and over 1 GiB for 32 MB. The syntax tree is most of it: the
  32 MB file has 8.8 million nodes.

### Idle: nothing when unfocused

- **Unfocused:** no frames drawn, 0.1% CPU (the spike's own 250 ms poll of the file).
- **Focused:** the blinking cursor draws two frames a second, about 0.5% CPU.

### Changes on disk: apply only what changed

The design's case: an agent edits a file that is open, without unsaved edits.

- **Replacing the whole buffer** (`set_value`) takes about 100 ms on the 200,000-line file, but
  it throws away the syntax tree and the undo history. The colours go for up to 0.7 s on that
  file while it is parsed again, and the view and cursor stay on the same line numbers, so they
  drift off the text when lines are added above.
- **Applying a line diff as edits** takes 15–45 ms on the same file, the diff included. The
  colours stay, except on the changed lines until the next background parse. The view stays on
  the same text when lines are added above, and the cursor moves with the text.
- **What that costs:** each changed run of lines is a separate step in the undo history, since a
  batch of edits isn't public. Ctrl+Z then undoes the agent's change, line run by line run. A
  cursor inside a changed line goes to the end of the change; a character diff inside the line
  would keep its column.
- **Unsaved edits:** the buffer is left alone, a banner says the file changed, and a save is
  refused until the user reloads. The spike's first version recorded the new file as the one the
  buffer came from, which let the save through and overwrote the agent's change: keeping "what
  the buffer is based on" apart from "what is on disk now" is the whole check.

### Size: half of it is grammars

The binary is 93 MiB stripped, against the terminal spike's 30. About 47 MiB of that is the 36
tree-sitter grammars; the component's own code is about 6 MiB. A clean release build takes
2 min 24 s here.

### Smaller things

- **Matches in the find bar are highlighted with gaps:** on every match but the current one,
  the highlight skips the part of the match coloured differently by the syntax.
- **Search ignores case by default,** with a toggle, as in VS Code.
- **There is no Ctrl+Shift+Z for redo on Linux,** only Ctrl+Y.
- **gpui-kit's in-process driver** sends keys and text to the real window from a script, with
  no window manager or input tool (`checks/edit.sh`), which makes it a candidate for the app's
  own checks. In 1.0.0 it starts only in builds with debug assertions; a later version adds a
  feature for release builds. Its screenshots fail on Linux: GPUI 0.3.0 can't render a window
  to an image there.

## Checks

- `checks/edit.sh <file.rs>`: types, undoes, redoes, replaces all and saves through gpui-kit's
  driver, then compares the saved file with what `sed` makes of the original. Needs
  `cargo build --profile driven`. Undo and redo are only checked together: if neither did
  anything, the file would still match.
- `examples/parse.rs`: how long a full tree-sitter parse of a file takes.

## Not checked yet

- By hand: selecting with the mouse, double- and triple-click, trackpad scrolling, and an input
  method.
- Files that aren't UTF-8: the spike opens them empty.
- Folding, indent guides and the language server hooks, which the component has but 1.0 doesn't
  need.

## Left out on purpose

- Telling the user what changed on disk with a diff, as the design asks: the spike only shows a
  banner.
- Saving through the daemon: the spike checks the file's modification time and size itself.
