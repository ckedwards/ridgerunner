# Terminals

Each terminal is libghostty-vt drawn by GPUI, as the first spike built it. Beyond what any
terminal does:

- **Search:** Ctrl+Shift+F searches the screen and the scrollback, with libghostty's own search.
  Not Ctrl+F, which programs use: a shell moves forward a character with it, and less and vim
  page down.
- **Scrollback size:** a setting. The default starts at 10,000 lines, and is to be checked
  against what a full scrollback costs in memory per terminal.
- **Trackpad scrolling:** three lines of scrollback per line of movement; one felt slow in the
  spike. A mouse wheel moves three lines a notch. In a program that takes the mouse, the program
  decides how far to scroll.
- **Paths and addresses open:** in any terminal, the agent's among them, a path in the text
  (`src/main.rs:12:5`, `/tmp/shot.png`, `~/notes.md`, `@docs/design/README.md`), a web address, or a
  program's own hyperlink (OSC 8) opens with Ctrl+click (Cmd+click on macOS). Held over one,
  Ctrl underlines it once `ridged` has said the file is there, and the pointer becomes a hand; a
  word that names no file isn't underlined. The click opens it even in a program that takes the
  mouse, as Claude Code does, and the program doesn't see it.
  - **A path that names no file,** Ctrl+clicked, says so in a note by the pointer for two
    seconds: "No file at" and the full path looked for, from `~` on this machine, its middle
    folders given up to fit, and kept inside the terminal. It keeps to the clicked row as the
    text scrolls, the terminal's or a program's own, and fades once the row is out of sight.
    Moving the pointer away from it, or out of the terminal, fades it at once. Only a click says it, as branch names and versions
    look like paths too.
  - **A file of the run's worktree** opens in Files, at the line and column given.
  - **Any other file** opens in a file tab of its own, as a full path. It's followed on disk as
    a worktree's files are, however it was opened.
  - **An image** opens as any file does, and shows as a picture in its file tab, on any host.
  - **A PDF** does too, as a document in the browser's viewer.
  - **An HTML page** outside the worktree opens in a page tab, for workspaces on this machine;
    on a remote host or in a container it opens as its source.
  - **A web address** opens in a page tab of the run, or in the pull request view for a pull
    request of its stack.
  - **A relative path** is from the folder the shell last reported (OSC 7); else from the
    folder of the program in front in the terminal, which `ridged` reads from `/proc` (on macOS,
    `proc_pidinfo`), as bash
    reports none unless set up to; else the folder the run's terminals start in. In a
    container, that folder is the worktree's, and `/proc` isn't read.
