# Stack

| Piece | Choice | Why |
|---|---|---|
| Language | Rust | One language for the app and the remote daemon; small static binaries |
| UI toolkit | GPUI | Cross-platform, GPU text rendering, and Zed's terminal is a working reference for drawing a grid in it |
| Terminal | libghostty-vt + our own grid renderer | Stable C ABI since 1.0 (2026-11-06); gives screen state, scrollback, input encoding, selection, search, Kitty graphics. It has no renderer, fonts or PTY handling, so those are ours |
| Browser | Ladybird in a separate host process, rendered to a texture | No child window, so it works under Wayland in any toolkit; an engine crash ends the page, not the app |
| Markdown | Rendered to HTML, shown in a Ladybird view | Avoids drawing markdown natively, which is where Zed's rendering falls short |
| Code view, editor and diff | The code editor from gpui-component, with tree-sitter highlighting | Fast, no web engine needed for the most-used view, and no editor of our own to write. Chosen by the second spike |
| Remote | Our own daemon over stdio | See [Architecture](architecture.md) |

Choices we ruled out:

- **GTK4 + VTE + WebKitGTK:** light and solid on Linux, but poor on macOS.
- **The whole app in Tauri:** quick to build, and markdown, the editor and browser tabs all
  become easy, but the terminal becomes a web terminal in a system webview. Ruled out twice.
- **Electron or embedded Chromium:** too heavy.
- **kitty as the terminal:** it is a standalone app, not an embeddable library.
- **Zed's editor crate:** GPL-licensed, which conflicts with the MIT preference below.

## License

The preference is MIT for Ridgerunner itself, without reinventing what already exists.

| Dependency | License | Fits MIT? |
|---|---|---|
| GPUI | Apache-2.0 | Yes |
| libghostty-vt | MIT | Yes |
| gpui-component | Apache-2.0 | Yes |
| Ladybird | BSD 2-Clause | Yes, with a caveat |
| Zed's editor crate | GPL | No |

The Ladybird caveat: a Ladybird build pulls in LGPL and MPL libraries such as FFmpeg. The zgx
project ships these as shared libraries with a license audit. That affects how binaries are
distributed, not the license of our own code.
