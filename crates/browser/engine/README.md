# The engine side: zgx's Ladybird host, copied and changed

The `host/` and `ladybird/` folders and `LICENSE-zgx` are copied from
[zgx](https://github.com/zeronsh/zgx), `crates/zgx-ladybird-sys/`, at commit `c968d019a086`,
under zgx's MIT license. `ladybird/rustc-cap-lints.sh` and this README are Ridgerunner's own.

- `ladybird/build.py` fetches Ladybird at a pinned release and vcpkg at Ladybird's baseline,
  and builds them unmodified, with the host in place of Ladybird's Qt browser. It leaves out
  what would bring a copyleft license.
- `host/main.cpp` is the host process: it links Ladybird's LibWebView, starts Ladybird's helper
  processes, and talks to the app over one socket, with the protocol in `host/Protocol.h`.

```
python3 crates/browser/engine/ladybird/build.py --print-install-dir
```

CI builds the install for each release platform, and a push to master publishes it to GitHub's
container registry, as `ghcr.io/ckedwards/ridgerunner-ladybird:<platform>-<install name>`
(`.github/workflows/ladybird.yml`), and attests it. The name changes with the release and the
host's source, so when `build.py` finds the one its checkout names there, it downloads that,
checks its digest and its attestation, and builds nothing; `--build` builds anyway.

The attestation has to say master's run of `ladybird.yml` built that platform's archive: a pull
request's run could push to the registry too, as it runs the workflow its branch has. One that
doesn't verify counts as missing, and `build.py` builds the install. `gh attestation verify`
checks it, so `build.py` needs [gh](https://cli.github.com), though not signed in, and stops
before downloading without it. `--skip-attestation` uses the download checked only against the
registry's digest.

## Changes from zgx

In `ladybird/build.py`:

- **The release:** Ladybird's latest, 2026.51.1, where zgx pins 2026.47.8. To move to a newer
  one, change `RELEASE` and `COMMIT` (the commit the release's tag points to).
- **The cache:** in `~/.cache/ridgerunner-ladybird` rather than `~/.cache/zgx-ladybird`.
- **CI's install:** it downloads the install CI published for its name before building one,
  if its attestation says master built it.
- **A baseline CPU:** it passes `-DLADYBIRD_BASELINE_CPU_TARGET=ON`, so an install built on one
  machine runs on another of its architecture, not only on CPUs like the builder's.
- **No cpptrace:** it passes `-DCMAKE_DISABLE_FIND_PACKAGE_cpptrace=ON`. Ladybird looks for
  cpptrace even with it off, and a cpptrace installed on the system (Arch's, here) brings a
  `Findzstd.cmake` that defines `zstd::libzstd_shared`, which stops vcpkg's zstd config loading.
- **Ladybird's Rust:** it sets `RUSTUP_TOOLCHAIN` to the Rust Ladybird pins. The build directory
  isn't under Ladybird's source, so rustup otherwise picks whatever Rust is active where the
  script runs.
- **Lints don't fail the build:** it runs Ladybird's rustc through `rustc-cap-lints.sh`, which
  caps lints at warnings. Ladybird builds its crates with `-Dwarnings`, and 2026.51.1 fails on
  constants only its JIT uses, when LibWeb's bindings build LibJS without the JIT.

In `host/`:

- **LibWebView's API at 2026.51.1:** `load_from_browser_ui` for a URL, `cut_selection`,
  `request_screenshot_of_page` and its `did_receive_screenshot`, the favicon callback's icon URL,
  and `initialize_tab` returning an error.
- **FFmpeg in the install:** since about 2026.49, Ladybird loads FFmpeg at runtime, so no binary
  names it and the install missed it. `CMakeLists.txt` adds it as Ladybird's own install rules
  do.
- **Passkey prompts:** Ladybird asks the embedder to draw them. The host forwards the account
  choice, the PIN, the security key prompt, its messages and their dismissal to the app, and
  takes the answers back: eight messages added to `Protocol.h`, five from the host and three to
  it.
- **The color scheme:** `ColorScheme` tells every page whether the app is light or dark
  (`prefers-color-scheme`), through Ladybird's own appearance setting.
- **Scripts for the agent:** `Evaluate` runs a script in a page as Ladybird's console would,
  and `Evaluated` answers with the string it gave, or what it threw, so the agent can read and
  click in the pages it may use. Ladybird's answers don't say which script they're for, and
  one that throws gets none, so the host wraps each script in one that says both.
- **Find in page:** `Find` passes a query, the next or previous match, or the end to
  Ladybird's own find, and `Found` answers with the current match and the count.
- **New windows:** `NewWindow` tells the app the address of a window a page opens, or of a link
  clicked with the middle button or Ctrl. Ladybird makes the window before it has an address,
  so the host keeps it, hidden and muted, until its first load starts, then sends the address
  and closes it, which takes its request back. A form's POST goes through there first, and the
  address is the one it leads to. It says too whether the window was a pop-up its opener could
  talk to, which a page of its own can't. A window with no address after 3 seconds is told to
  the app as `WindowUnshown`, and closes after 30.
- **A right click in a page:** `ContextMenu` tells the app where, once the page has had the
  click and left it to the browser. A page that cancels its `contextmenu` event sends none.
- **A page's source:** `Source` shows it in the page's own view, as a new entry in its history.
  Ladybird has a new tab show it, highlighted, which it asks the application for, so the host
  gives it the page's own view. Ladybird calls every source `about:srcdoc`: the host remembers
  which entries of the history are sources, and of what, and tells the app `view-source:` and
  the page's address, and the page's title.
- **Downloads:** Ladybird saves a download itself, without asking its embedder. The host gives it
  an error for a path instead, so it saves nothing, and takes the error it then reports as
  `DownloadRefused`, with the file's address unless that alone wouldn't get it again. Ladybird
  doesn't say which page a download is from: the host finds the one navigating there or that
  just started fetching it, or else the one last clicked or typed in.
- **The console:** `Console` turns on what Ladybird sends its own developer tools: first what
  the page logged before, which Ladybird keeps, then each message as it comes, errors nothing
  caught among them, for each page the view goes on to load. The host sends each on with its
  level and the values logged, in Ladybird's JSON, which the app writes out as text.
- **Dialogs:** `Dialog` tells the app that a page put up an `alert`, a `confirm` or a `prompt`,
  which its script waits on, and `DialogAnswer` closes it. Ladybird's headless view keeps which
  is open and nothing more.
- **Retired stores:** Ladybird doesn't tell its embedder when it lets go of a backing store,
  after a resize, a new WebContent process, a burst of frames or with a page hidden for a while.
  So before each frame and every two seconds, each view compares the stores it sent the app with
  the buffers Ladybird still holds. It names the gone ones in `Retire` and forgets them, so the
  app unmaps them and a store sent later under the same id is sent anew.
