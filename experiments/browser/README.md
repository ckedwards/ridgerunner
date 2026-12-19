# Spike 3: a page in Ladybird, in a GPUI window, driven by an agent

The third spike in [the design](../../docs/design.md#risks-and-the-order-of-work): a trail's pull
request, signed in, as a Ladybird page in a GPUI window, and the agent driving a page through
Ladybird's WebDriver. Throwaway code: the aim is an answer, not code to keep.

Status: on Linux, the spike works, on Ladybird's latest release, 2026.51.1. You can sign in to
GitHub, with an authenticator code or a passkey, the session survives a restart, and the agent
can drive a page of its own. macOS is skipped for now, to be tried later on a Mac.

## Running it

Needs Rust 1.100 (pinned in `rust-toolchain.toml`, for GPUI 0.3), and Ladybird built once with
zgx's script, which takes about an hour the first time (see `engine/README.md`):

```
python3 engine/ladybird/build.py --print-install-dir
cargo run --release -- [<url>]
```

- **The page:** one per window, in a Ladybird host process the app starts. Its profile is in
  `~/.local/share/ridgerunner-browser-spike/profile`, so a sign-in survives a restart.
- **Keys:** Alt+Left and Alt+Right go back and forward, F5 reloads, Ctrl+L prints the URL. The
  rest go to the page.
- **Passkey prompts:** drawn over the page when Ladybird asks (`src/passkey.rs`). The arrows and
  Enter or a click choose, Escape cancels.
- **The agent:** `engine/webdriver.sh` builds Ladybird's WebDriver, which zgx's script leaves out,
  and prints where it put it. Then
  `LADYBIRD_WEBDRIVER=<that> cargo run --release -- --webdriver 4444` serves WebDriver on port
  4444, and each session opens an "agent" window. `checks/webdriver.py` and `checks/console.py`
  drive it.
- **Statistics:** with `SPIKE_STATS=1`, frame copy and input-to-frame times go to stderr when a
  window closes. `checks/cost.py <pid>` adds up the memory and CPU of the app and everything
  under it.

## What it's made of

| Piece | Choice |
|---|---|
| Engine | Ladybird at its latest release, 2026.51.1, built unmodified by zgx's script, with zgx's host process in place of Ladybird's Qt browser. Copied from zgx, with the changes listed in `engine/README.md` |
| Window and drawing | GPUI 0.3.0, as in the other spikes |
| Talking to the host | zgx's protocol, `src/protocol.rs` copied from zgx: one Unix socket, frames in shared memory passed as file descriptors |
| The client | `src/host.rs`, adapted from zgx's client: a reader thread that maps the frames and hands the rest to the UI |
| The agent | Ladybird's own WebDriver (`ladybird-driver`), unmodified, with `webdriver-shim.py` in place of the browser it starts |
| Passkey prompts | Added to zgx's protocol and host for the spike: the host forwards Ladybird's prompts, and the app draws them |

## Findings

Measured on 2026-12-18, on Linux, under Hyprland on Wayland, at 1.25 scale, with a 22-thread
CPU. The spike started on Ladybird 2026.47.8, the release zgx pins, and moved to 2026.51.1, the
latest; the measurements below are from 2026.47.8 unless they say otherwise.

### The page works

- **Drawing:** GitHub's pages draw correctly and sharply, at the display's scale: the front page,
  the sign-in page, and a large pull request (`LadybirdBrowser/ladybird#1`, 5,634 files changed),
  scrolled from the keyboard with its sticky header in place.
- **Keys:** typing, shifted characters and symbols, Tab and Shift+Tab between fields, Backspace,
  Ctrl+A, and Page Down and the arrows to scroll, all sent through the compositor with `wtype`.
- **Clipboard:** pasting from the desktop into the page, and copying from the page to the
  desktop, both work.
- **The mouse and the wheel:** this machine has no tool to send pointer events, so they were
  checked by hand, by signing in and using a pull request (below).
- **Processes:** closing the window ends the host and all of Ladybird's helpers with it.

### The cost

| Page | Memory (PSS, all processes) | Idle CPU, focused |
|---|---|---|
| Blank | 218 MiB | 0.05% of a core |
| A large pull request | 543–560 MiB, of which the page's WebContent is 303 | 0.03–0.07% |
| One of your own pull requests, signed in, on Files changed | 710 MiB | 6.7–8.8% |

A blank page is the app (77 MiB, GPUI included) and Ladybird's processes: the host (30), the
Compositor (55), a spare WebContent (37), RequestServer and ImageDecoder. In 2026.51.1 the same
processes are named `ladybird-gpu`, `ladybird-render`, `ladybird-net` and so on. The pull request adds
about 340 MiB, nearly all in its WebContent.

- **A signed-in page is busier:** on your own pull request, the page's WebContent stays at 5.3%
  of a core and the Compositor at 0.65%, while the app and the host stay at 0%. So it is
  GitHub's scripts on a signed-in page, running in Ladybird, not the embedding. Whether Ladybird
  slows the timers of a page that isn't shown wasn't checked; the design discards hidden tabs
  anyway.
- **Frames:** the spike copies the whole frame out of shared memory into a new image each time,
  as GPUI 0.3 has no way to update part of an image. A 1250×950 frame takes 0.58 ms at the
  median, 1 ms at p95, not counting GPUI then uploading the whole image to the GPU, which wasn't
  measured. zgx uploads only the damaged region to a texture of its own. Doing that here would
  need a way to update part of a texture in GPUI, which 0.3 doesn't offer for images; whether
  some other route exists on Linux hasn't been looked into. At this size it doesn't matter yet;
  at 4K, every frame of a scroll or animation moves 33 MB twice.
- **Input to frame:** 10.7 ms at the median, 23 ms at p95, from sending a key or the wheel to the
  host until its next frame arrives.

### The agent can drive a page

Ladybird's WebDriver works with the embedding unchanged: every view a host makes is a WebDriver
window, as Ladybird's `ViewImplementation` announces it to WebDriver itself.

- **How it's wired:** WebDriver starts a browser for each session, an executable named
  `ladybird` beside it (`Ladybird` before 2026.51.1). Here that is `webdriver-shim.py`, which connects to the app over a Unix
  socket and starts the host with WebDriver's arguments on that socket. The app opens a window
  for it and makes the view; WebDriver sees a browser start and a window appear.
- **What works,** all in `checks/webdriver.py`, each step in milliseconds: a new session (70 ms),
  loading a page (44 ms), its title, finding elements, reading their text, typing into a field,
  clicking a button, reading what the page's script did, running a script, a screenshot (23 ms),
  and loading a real site (264 ms). On 2026.51.1 all of it still passes, but some steps are
  slower: a new session 290 ms, typing 244 ms against 3, a click 126 ms against 11. Not looked
  into.
- **The console:** classic WebDriver can't read it, but WebDriver BiDi can, and Ladybird's
  WebDriver has it. `checks/console.py` subscribes to `log.entryAdded` and gets `console.log`,
  `console.warn` and an uncaught exception, with their levels. So every tool the design lists
  (open, read, screenshot, click, type, read the console) has a WebDriver command behind it.
- **A separate profile, for free:** WebDriver gives its browsers a temporary profile unless told
  otherwise, so the agent's pages have no GitHub session, as the design asks. It also has to be
  a separate host process: every view in a host becomes a WebDriver window, so the user's signed
  in pages can't share a host with WebDriver.
- **The user sees it:** the agent's page is drawn in its window as it is driven.

### Building it

- **About an hour the first time,** most of it vcpkg building Ladybird's dependencies, then about
  20 minutes for Ladybird itself on 22 threads. The install is 353 MiB: 270 of libraries, 47 of
  helper processes.
- **Fixes to zgx's script** were needed on this machine (`engine/README.md`): a system cpptrace
  broke vcpkg's zstd, and a newer Rust than Ladybird pins failed its `-Dwarnings` build. A
  download from GitHub also failed mid-build and had to be fetched by hand. The build is fragile
  to the machine it runs on, which matters for building it in CI.
- **Moving to a new release costs something each time.** From 2026.47.8 to 2026.51.1: a new
  vcpkg baseline rebuilt all 71 dependencies (about 50 minutes), Ladybird's own `-Dwarnings`
  failed on a lint in its Rust code, six LibWebView calls the host uses had changed, FFmpeg had
  become a library loaded at runtime that the host's install missed, and the helper processes
  and WebDriver were renamed. Each was small; with the builds, the move took about two hours.
- **The license caveat holds:** FFmpeg comes as LGPL shared libraries, with its license in the
  install's `LICENSES.txt`.

### Signed in

- **Signing in works,** by hand in the spike's window, with the mouse and keys, and a code from
  an authenticator app as the second factor.
- **Passkeys work, on 2026.51.1:** you signed out and signed in to GitHub with a passkey in the
  spike's window. 2026.47.8 has no WebAuthn at all (no `PublicKeyCredential` in its source); it
  arrived by 2026.49.1.
- **The embedder draws the passkey prompts.** Ladybird keeps passkeys in the Secret Service
  keyring, each private key encrypted under a PIN of Ladybird's own, as Linux has no way to
  verify the user for a program. But choosing an account, entering that PIN, touching a security
  key and its messages are callbacks on the view (`on_request_passkey_choice`, `on_request_pin`,
  `on_request_security_key_prompt`, `on_show_passkey_message`, `on_dismiss_passkey_prompt`),
  which zgx's host didn't implement. The spike adds them to the protocol and the host, and draws
  a plain prompt over the page. The passkey made in Ladybird's own browser worked in the spike,
  as both read the same keyring.
- **Not drawn:** the QR code for signing in with a phone, and the phone's progress. A security key
  prompt shows its words and a Cancel button.
- **The session survives a restart:** reopened, the window went straight to your pull request
  inbox, signed in, from the profile in `~/.local/share/ridgerunner-browser-spike`.
- **Your pull requests work:** the inbox, and a pull request's Files changed page with its diff
  and Submit review.

### macOS

Skipped for now, to be tried later on a Mac. zgx's build script and host have a macOS path: there
the Compositor's frames are IOSurfaces, and the host copies what changed of each into shared
memory, so the app's side stays the same. Nothing here has run on a Mac.
