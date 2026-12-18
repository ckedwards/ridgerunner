# Spike 1: a libghostty-vt terminal in a GPUI window

The first spike in [the design](../../docs/design.md#the-first-spike): one GPUI window with one
libghostty-vt terminal, running a coding agent on this machine. Throwaway code: the aim is an
answer, not code to keep.

Status: the automated checks pass, and so did the scrollback checks by hand. Still open: longer
real work with an agent in it, mouse reporting, an input method, and images (see the end).

## Running it

Needs Zig 0.17 (pinned in `mise.toml`) and Rust 1.100 (pinned in `rust-toolchain.toml`, because
GPUI 0.3 uses `std::mem::DropGuard`). With mise, `mise trust` once, then:

```
mise exec -- cargo run --release                 # your $SHELL
mise exec -- cargo run --release -- claude       # or any command
```

- **Font:** `SPIKE_FONT` sets the family (default `JetBrainsMono Nerd Font`), `SPIKE_FONT_SIZE`
  the size in points (default 9, as in Omarchy's foot). Points become pixels as in foot: at
  96 DPI, then scaled by the display.
- **Trackpad scrolling:** `SPIKE_SCROLL_MULTIPLIER` sets the lines of scrollback per line of
  movement (default 3; Omarchy's foot uses 7). A mouse wheel moves 3 lines a notch.
- **Statistics:** with `SPIKE_STATS=1`, latency, frame-time and parse figures go to stderr as it
  runs and on exit.
- **Copy and paste:** Ctrl+Shift+C and Ctrl+Shift+V. Selecting copies to the primary selection,
  and middle-click pastes from it.
- **Selection in a program that takes the mouse:** hold Shift.

## What it's made of

| Piece | Choice |
|---|---|
| Terminal | libghostty-vt 1.1.0 (Ghostty tag `vt-1.1.0`), through the `libghostty-vt` Rust bindings at commit `6759524` of uzaaft/libghostty-rs, built from source with its `vendored` feature |
| Window and drawing | GPUI 0.3.0 from crates.io, with `gpui_platform` |
| PTY | `portable-pty` 0.9, read on its own thread; the bytes reach the main thread over a channel, since libghostty's types can't leave it |
| Text | One shaped line per row, every glyph snapped to the cell grid by GPUI's `force_width`. A wide character gets a line of its own, because `force_width` would give it one cell |
| Keys | GPUI key names mapped to libghostty keys (`src/keys.rs`), then libghostty's encoder. A key that isn't on the map, and IME text, reach the PTY through GPUI's input handler |
| Mouse | libghostty's mouse encoder; selection through its gesture API (click, double-click, triple-click, drag, and Ctrl+Alt+drag for a rectangle) |

All dependencies are MIT, Apache-2.0 or both. Nothing from Zed but GPUI.

## Findings

Measured on 2026-12-18, on Linux, under Hyprland on Wayland, at 1.25 scale, with a 22-thread CPU.

### Drawing: correct

`checks/render.sh` draws correctly: bold, italic, bold italic, faint, underline, curly underline,
strikethrough and inverse; the 16 and 256 palettes and truecolour; CJK on the grid; combining
marks; box drawing and block elements; Nerd Font glyphs; and emoji, including skin tones, flags
and ZWJ sequences. Claude Code's interface draws correctly too.

- **Grapheme clustering is off by default in libghostty.** Without mode 2027, a flag or a
  skin-toned emoji splits into its codepoints. Ghostty turns it on, and so does the spike; it
  costs nothing measurable.
- **Ligatures are off.** With them on, a ligature would be snapped to the grid like any other
  glyph and could break apart.
- **Emoji and CJK come from fallback fonts, which GPUI finds by itself.** Nothing in the spike
  picks fonts.

### Keys: correct, through the real input path

Checked by sending keys with `wtype` to `checks/keys.py`, which prints the bytes it receives:

- **Legacy encoding:** text, Enter, Tab, Shift+Tab, Backspace, Delete, Home, arrows, Ctrl+letter,
  Alt+letter, F1 and F5, Escape, Ctrl+Left, and é (by the input handler) all send what xterm and
  Ghostty send. Shift+Enter sends `CSI 27;2;13~`, as Ghostty does.
- **Kitty keyboard protocol (flags 1 and 2):** press and release events, Ctrl+I told apart from
  Tab, Escape as `CSI 27u`, Shift+Enter as `CSI 13;2u`, Ctrl+Backspace, Alt combinations.
- **A key the app keeps for itself** (Ctrl+Shift+C) must swallow its release too, or a program
  using the Kitty protocol sees a release with no press. Fixed in the spike.
- **A release of `A` came through without Shift.** Seen only with `wtype`, which may type `A`
  without pressing Shift at all, so not yet checked with a real keyboard. Harmless for agents
  either way.

### Resizing: correct

`checks/size.sh` redraws a ruler on every SIGWINCH. Resizing the window from 66×31 to 41×23 to
85×28 gave the program the new size each time, and the ruler and bottom row fitted.

### Speed: as fast as foot

- **Keypress to drawn frame:** median 2.3 ms, p95 2.8 ms, max 9.1 ms over 86 keys typed into
  `cat`. In Claude Code, which redraws more per key: median 4.2 ms, p95 12.4 ms over 61 keys. The
  time runs from GPUI's key event to the end of building the frame. The compositor adds up to one
  refresh (16.7 ms at 60 Hz) after that, as it does for any terminal.
- **Frame build:** median 0.15 ms for a screen of shell text.
- **Parsing:** libghostty alone parses 172 MiB/s of mixed output (`examples/parse.rs`), and
  634 MiB/s of `yes`. A scrollback limit and grapheme clustering don't change that.
- **Floods, against foot 1.28:**

  | Output | Spike | foot |
  |---|---|---|
  | `seq 1 5000000` (39 MB) | 1.62 s, 71 MiB peak | 1.41 s, 44 MiB peak |
  | 400,000 styled lines with emoji and CJK (46 MB) | 0.40 s, 85 MiB peak | 0.37 s, 42 MiB peak |

- **A flood doesn't freeze the window:** four seconds of `yes` still drew 122 frames.

### Idle cost: no CPU, more memory than foot

Over 30 seconds with a shell at its prompt (`checks/idle.sh`):

| | CPU | RSS | PSS | Threads |
|---|---|---|---|---|
| Spike | 0 ticks | 101.5 MiB | 72.1 MiB | 39 |
| foot | 0 ticks | 22.1 MiB | 10.9 MiB | 1 |

GPUI draws only when something changes, so an idle terminal costs no CPU, as the design needs.
The memory is GPUI's: its thread pool (one worker per core) and the Vulkan stack. That is a cost
per app, not per terminal. How much each further terminal adds is for the app to measure.

### Traps found

- **libghostty-vt-sys builds the library in Zig's Debug mode whenever Cargo's `DEBUG` is
  `true`,** which any debug info in the profile sets. Debug was thousands of times slower:
  20 seconds to parse 64 KiB. The spike's release profile has no debug info for this reason, and
  `LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseFast` overrides it. Worth reporting upstream.
- **The bindings' crates.io release (0.2.2) pins a pre-1.0 Ghostty commit from July 2026.** Their
  `main` pins `vt-1.1.0`, so the spike uses the git dependency, and on `main` building from source
  needs the `vendored` feature.
- **portable-pty looks for a relative program path in `$PATH`,** not the working directory:
  `checks/keys.py` fails to start where `python3 checks/keys.py` works.

### Scrollback and selection: correct, checked by hand

Every step of `checks/scrollback.sh` worked: scrolling back through numbered lines, the
10,000-line limit, staying put while output streams, rewrapping long lines on resize, keeping the
alternate screen out of the scrollback, and selecting, copying and pasting an old line.

## Not yet checked

These need a person:

1. **Longer real work with an agent in it:** Claude Code or another, in a real repository.
2. **Mouse reporting** in a program that asks for it (`python3 checks/keys.py mouse`, btop,
   lazygit, nvim), and double-click and triple-click selection.
3. **An input method,** if you use one (fcitx5 or IBus): composed text should show at the cursor
   and arrive when committed.
4. **Kitty graphics:** the spike doesn't draw images yet. libghostty decodes them; drawing them
   is a known amount of work, done in the bindings' `ghostling_rs` example.

## Ideas from using it

Not in the design's feature list yet; for the app, not the spike.

- **Search in the terminal.** libghostty-vt has search built in, so the app adds only the search
  field and the highlighting. Bound to Ctrl+Shift+F rather than Ctrl+F, which programs use: a
  shell moves forward a character with it, and less and vim page down.
- **A setting for the scrollback size.** libghostty limits scrollback by lines or by bytes. The
  default (10,000 lines here, as in Omarchy's foot) should follow from what a full scrollback
  costs in memory per terminal, which is not yet measured.
- **Trackpad scrolling at 3 lines per line of movement** felt right; 1 felt slow next to Claude
  Code's own scrolling.

## Left out on purpose

A blinking cursor (a timer would cost CPU at idle), window titles from the program, bell, focus
reporting, hyperlinks, and asking before pasting text that could run commands (the spike pastes
it).
