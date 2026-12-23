# Cookie handoff extension spike

Can a browser extension hand a site's session from the user's own browser to the browser
pane? Conditional Access refuses a sign-in in Ladybird (AADSTS53000) but lets one in the
user's browser through. The extension would copy the session that comes out, in Firefox and in
Chromium browsers (Chrome, Edge, Brave), but not Safari. This is a feasibility probe for macOS,
not the feature, and it isn't in `docs/design.md`'s list.

## Where it starts

- PR #64 (`experiments/entra-handoff/`): a sign-in handed to the system browser passes
  Conditional Access on the work Mac.
- PR #65 (`experiments/github-cookie-handoff/`): copying a site's cookies from Firefox's files
  into the pane's Ladybird profile, with the app closed, opens a work GitHub EMU pull request
  and the work tenant's SharePoint site in the pane. Its `ladybird.rs`, `cookie.rs` and
  `github.rs` are reused here as they were, less what went unused.

Reading cookie files works for Firefox but not well beyond it, since Chrome and Edge encrypt
theirs with a key in the Keychain. An extension gets the cookies the same way in every browser,
through the `cookies` API, HttpOnly ones included. It also sees when a sign-in has finished, so
nobody has to press "Done".

## How it fits together

```
extension ⇄ native messaging (stdin/stdout) ⇄ cookie-host ⇄ local socket ⇄ app (here: `cookie-host ask`)
                                                  │
                                                  └─ writes <pane profile>/data/Ladybird.db
```

- **`extension/`** is one Manifest V3 extension for both families. Firefox runs
  `background.scripts` as an event page; Chromium runs `background.service_worker`. Each
  ignores the other key.
  - It holds a native messaging port to the helper from the moment its background starts.
  - It reads a site's cookies with `cookies.getAll`: those a request to the site carries,
    host-only ones of the host and domain ones of its parent.
  - It sends them as they come from the API.
  - It can open a sign-in in a tab, watch for it to finish and close the tab.
- **`cookie-host`** (Rust) is the native messaging host.
  - It writes the cookies into the pane's jar in place of the pane's own for that site, as
    #65's `copy` does. That includes keeping the pane's GitHub accounts in
    `saved_user_sessions`, after the browser's.
  - It refuses to write while Ladybird's host (`zgx-ladybird-host`) holds the jar, going by
    `lsof`: the app is running, or its host was left behind. Any other process with the file
    open (Spotlight, a backup) gets a note, not a refusal.
  - It backs the jar up once, before the first handoff, to
    `Ladybird.db.before-cookie-extension`; `cookie-host restore` puts that back.
  - It listens on a Unix socket so that a command, standing in for the app, can ask the
    extension for a handoff.

The extension's ID is fixed:

- In Chromium, the manifest's public `key` makes it `pgkinanpddpmpjchakblondkadccccko` in
  every browser, loaded unpacked.
- In Firefox, `browser_specific_settings.gecko.id` makes it `cookie-handoff@ridgerunner.local`.

The helper's manifests name those IDs, so only this extension can start it.

### When a sign-in counts as finished

The extension opens the URL it was given in a new tab. It sends the cookies, and closes the
tab, once that tab has finished loading a page on the site that isn't a sign-in page (GitHub's
`/sso` and `/saml/` pages, SharePoint's `/_forms/`), with the site's session cookie
(`user_session` for github.com, `FedAuth` for SharePoint) there, **and** with some sign of a
sign-in in that tab:

- **new session cookie:** the cookie's value differs from the one it had when the tab opened.
  GitHub renews `user_session` as it's used, with the same value, so a set alone says
  nothing;
- **back on the site:** the tab was on the site, went elsewhere (Entra, whose URL the extension
  can't see), and came back;
- **already signed in:** the site sent the tab on from the address opened, as GitHub's `/sso`
  does when the enterprise's sign-in is still good.

A site whose session cookie isn't known (not GitHub or SharePoint) finishes when the tab comes
back to it after a page elsewhere.

How it got there, on the work Mac:

1. The first version counted "back on the site" without the cookie. Firefox finished on
   GitHub's *Continue* page and sent cookies without a session, most likely because the new
   tab's blank page counted as "elsewhere".
2. The second waited for the session cookie, and finished on the *Continue* page again.
   `user_session` was there already: an EMU session outlives the enterprise's Entra sign-in,
   and when that lapses `/sso` asks to *Continue* while `user_session` stays. A session cookie
   being there doesn't mean signed in.

The fake GitHub plays both:

- its `/sso` shows a self-clicking *Continue* page even with a session, renewing the
  session's cookie unchanged;
- each sign-in gives a new token;
- `/go` redirects on when there's a session.

The extension waits through *Continue* with no session and with a lapsed one, and finishes at
once when `/go` redirects.

Where it should start: for GitHub EMU, `https://github.com/enterprises/<slug>/sso`; for
SharePoint, the site's address. That is the *site's* sign-in start, not Entra's URL, as #65's
README explains.

A known gap: a personal GitHub account signed in in the browser has a `user_session` too. If
the address opened redirects, "already signed in" would hand that one over. The log names what
was sent, and `cookie-host pane` shows which account the pane got.

## On the work Mac

The run is under way; what it has shown so far:

- **Firefox, GitHub, from a tab (2026-12-22): it works.** With the pane signed out (`clear`),
  the popup's *Send its cookies to the pane* on the work pull request wrote Firefox's
  github.com cookies into the pane's jar. Ridgerunner had to be closed, as designed. Started
  again, **the pane opened the work pull request.** The extension carries the session as
  #65's file copy did, through the `cookies` API instead of Firefox's files.
- **Setup:** `cookie-host install` didn't find Firefox at first, and `install --browser firefox`
  registered it. `install` now also looks for each browser's app in `/Applications`.
- **Firefox, GitHub, a watched sign-in (`ask`): it works.** `cookie-host ask` on the
  enterprise's `/sso` opened the tab. The extension waited through *Continue* and the Entra
  sign-in, then sent the session and closed the tab, and the pane opened the work pull
  request. Two earlier tries had sent too early, on the *Continue* page; how that was fixed is
  in "When a sign-in counts as finished". So the app's side of the design works as far as the
  socket: something outside the browser asks, and the extension carries out the sign-in and
  hands the session over.
- **Still to try:** SharePoint, keeping alive, the prompts' wording, and Chrome or Edge.

## What it showed here

Linux, Chromium 158 headless, with a throwaway `--user-data-dir` and the helper registered in it.
A local HTTPS server played `github.com` and an Entra-like `login.example` (via
`--host-resolver-rules`). The fake Entra page answers with a form that posts itself back to
`/saml/consume`, which sets GitHub's cookies, as SAML does. The pane was a fixture jar holding
a personal `user_session`.

- **Reading:** all six cookies were read, all HttpOnly:
  - `user_session`;
  - `__Host-user_session_same_site`, with SameSite Strict;
  - `saved_user_sessions`;
  - `logged_in` and `dotcom_user`, on `.github.com`;
  - `_gh_sess`, a session cookie.
- **Writing:** they reached the helper over native messaging, and it wrote them with their
  flags, SameSite and expiry. `_gh_sess` went in the way Ladybird stores a session cookie.
  `saved_user_sessions` held both accounts, the EMU one first. Another site's cookie stayed put.
- **Finished:** `cookie-host ask https://github.com/sso` opened the tab, which went to the fake
  Entra page and came back. The extension saw it leave the site and `user_session` set, then
  sent the cookies and closed the tab, a second after it opened. Asked again with the session
  in place, it finished at once (already signed in).
- **App open:** with another process holding the jar, the write was refused and the refusal
  reached both the extension and the command.
- **Coming back:** killed, the helper was started again by the extension 2 s later. A
  rebuilt helper takes over the same way.
- **Keeping alive:** see below.

The popup, opened as a page, showed the helper connected and the list of what happened. What
wasn't tried here: its buttons with their permission prompts, which need a person, and
Firefox, which this machine doesn't have. The Mac run covers both.

## Keeping the background alive (MV3)

The helper is useful only while the extension keeps its port open, since only the extension can
start the helper. If the browser stops the background, the port closes, the helper exits, and
the helper's log says when (`the browser closed the port after N s`).

- **Chrome/Edge:** since Chrome 105, an open `connectNative` port keeps the service worker
  alive ([Chrome docs](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle);
  native messaging gives a "strong keep-alive",
  [blog](https://developer.chrome.com/blog/longer-esw-lifetimes)). Here, in Chromium 158:
  confirmed. The helper the service worker started was the same process 234 s later, after
  211 s with no message either way, seven times the 30 s idle limit. A handoff asked then went
  through at once, with the worker's in-memory state intact.
- **Firefox:** MV3 event pages dropped native ports after 30 s idle until Firefox 104
  ([bug 1770696](https://bugzilla.mozilla.org/show_bug.cgi?id=1770696)). Since then an open
  native port is meant to keep the page alive. The idle timer has had quirks
  ([bug 1905504](https://bugzilla.mozilla.org/show_bug.cgi?id=1905504),
  [bug 1874406](https://bugzilla.mozilla.org/show_bug.cgi?id=1874406)). Not tried here: the
  Mac run's step 6 measures it.
- **Fallback:** if a browser drops the port, the popup's *Heartbeat* checkbox has the helper
  send a message every 20 s, which counts as activity. Whether that's needed is part of
  the same test.
- **Browser startup:** the background has a `runtime.onStartup` listener, so it starts with
  the browser and connects.

## Running it on the work Mac

Rust is pinned by `rust-toolchain.toml`, and rustup installs it on the first build. SQLite is
built in.

```sh
cd experiments/cookie-extension
cargo test --release
cargo build --release
./target/release/cookie-host install
```

`install` registers the helper with each browser it finds, by writing
`ridgerunner.cookie_handoff.json` into:

| Browser | Folder |
|---|---|
| Firefox | `~/Library/Application Support/Mozilla/NativeMessagingHosts/` |
| Chrome | `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/` |
| Edge | `~/Library/Application Support/Microsoft Edge/NativeMessagingHosts/` |
| Chromium, Brave | their own, likewise |

The manifest names `target/release/cookie-host` by its absolute path: rebuild in place and
don't move it. `cookie-host uninstall` takes them away. If `install` misses a browser you use, name it: `install --browser firefox` (on the work Mac it missed Firefox at first).

### Load the extension

- **Firefox:** `about:debugging#/runtime/this-firefox` → *Load Temporary Add-on…* → pick
  `experiments/cookie-extension/extension/manifest.json`. It lasts until Firefox quits. Pin its
  toolbar button from the puzzle-piece menu.
- **Chrome:** `chrome://extensions` → turn on *Developer mode* → *Load unpacked* → pick the
  `extension` folder. Check that the ID shown is `pgkinanpddpmpjchakblondkadccccko`.
- **Edge:** `edge://extensions` → *Developer mode* → *Load unpacked*, likewise, with the
  same ID.

Then the helper should be running: `./target/release/cookie-host status` lists one line per
browser with the extension loaded. Its log is `~/Library/Logs/Ridgerunner/cookie-host.log`,
which holds names, counts and times, never a cookie's value.

### The runs

Do these in Firefox first (the default browser), then in Chrome or Edge.

0. **Start the pane signed out.** #65's copy left the work GitHub and SharePoint sessions in
   the pane's jar, and with them the pane opens both sites whatever the extension does. Quit
   Ridgerunner, then:
   ```sh
   ./target/release/cookie-host clear --site github.com --site <tenant>.sharepoint.com
   ```
   That takes out only those sites' cookies (`.github.com` and `.sharepoint.com` ones
   included), after backing the whole jar up once. Start Ridgerunner and check that the pane
   fails as before: AADSTS53000 for the PR, the loop for SharePoint. Then quit it again. Run
   `clear` again before each browser's turn, so each run starts from nothing.
1. **The popup:** click the extension's button. It should say *Helper connected (pid …)*,
   naming the pane profile `~/Library/Application Support/Ridgerunner/browser`.
2. **GitHub, from a tab:** sign in to the work enterprise in the browser as usual and open the
   work pull request. **Quit Ridgerunner** (⌘Q). Open the popup on the PR's tab:
   1. Tick *Dry run*, click *Send its cookies to the pane*, and allow access when the browser
      asks. The list should end with `read N cookies for github.com (session: user_session;
      HttpOnly: …)` and `would write …`.
   2. Untick *Dry run* and send again: `wrote N cookies for github.com into the pane`.
   3. Start Ridgerunner and open the PR in the pane. Then quit Ridgerunner again.
3. **SharePoint, from a tab:** the same on the work tenant's SharePoint site. The site is
   `<tenant>.sharepoint.com`, and the list should show `session: FedAuth`.
4. **A sign-in the extension watches:** with Ridgerunner quit, sign out of the site in the
   browser, or use a site you're not signed in to in that browser. Then run:
   ```sh
   ./target/release/cookie-host ask 'https://github.com/enterprises/<slug>/sso'
   ./target/release/cookie-host ask 'https://<tenant>.sharepoint.com/'
   ```
   The browser opens a tab, goes through Entra, and should close the tab by itself once back
   on the site. The command prints what it wrote. Start Ridgerunner and open the page.
   (`--browser firefox` or `--browser edge` picks one when several have the extension.)
5. **The permission prompts:** note each prompt's exact wording, in both browsers (see below).
6. **Keeping alive:** leave the browser alone for 10 minutes or more, with the popup closed and
   no devtools open (a toolbox keeps Firefox's event page alive). Then run
   `cookie-host status`.
   - Still listed, with a large `last message … s ago`: the port keeps the background alive.
   - Gone: the log's `the browser closed the port after N s` says when. Then tick
     *Heartbeat* in the popup and repeat.

   Do this in each browser.

To undo: quit Ridgerunner, then `./target/release/cookie-host restore`. That puts the jar back
as it was before the first `clear` or handoff (with #65's sessions in it), and removes the
backup.

### What to look for

| Step | Good | Bad |
|---|---|---|
| `status` / popup | *Helper connected* | *Specified native messaging host not found* (`install` not run, or for another browser); *Access to the specified native messaging host is forbidden* (the extension's ID isn't the one the manifest names) |
| send | `wrote N cookies`, with `user_session` (GitHub) or `FedAuth` (SharePoint) | `no session cookie` (not signed in in that cookie store, or a Firefox container: open the popup on a tab in that container); `Ridgerunner's browser pane holds its cookie jar (pid …)` (quit it, or kill a host left behind) |
| the page in the pane | opens signed in | sign-in page, AADSTS53000 or a loop |
| `ask` | the tab closes by itself and the command prints `Wrote …` | the tab stays open: say which page it rests on |
| keeping alive | still listed after 10 min | gone: the log line, per browser |

Worth pasting back: the popup's list, `cookie-host status`, and the log's lines. Check them
first: they name sites and cookie names, never values.

## Permissions and prompts

- **Required:**
  - `cookies` and `nativeMessaging`;
  - `activeTab`, for the popup to see the current tab's address;
  - `storage`, for the heartbeat setting.
- **Optional:** host access, `optional_host_permissions: ["*://*/*"]`, granted per site when
  the popup is used on it. The popup asks for `*://*.<parent>/*`: `*://*.github.com/*`, and
  for a SharePoint site `*://*.sharepoint.com/*`, because `rtFa` lives on `.sharepoint.com`.
  That covers every tenant's host, though only the asked site's cookies are sent.
- **Expected wording, to be confirmed on the Mac:**
  - **Chrome/Edge:** an unpacked extension installs without a prompt; its details page lists
    *Communicate with cooperating native applications*. Access to a site prompts with
    something like *Read and change all your data on all github.com sites*.
  - **Firefox:** a temporary add-on installs without a prompt. Access to a site prompts with
    something like *Access your data for sites in the github.com domain*. Firefox may close the
    popup when it shows the prompt. The background then does the send when the permission
    arrives (`permissions.onAdded`), so it still happens; reopen the popup to see it.
- **A handoff asked by the app** (`ask`) can't prompt, since there's no click to prompt from. If
  the site hasn't been allowed, it fails with *no access to …: open the extension's popup on
  the site and allow it once*.

## Security model

- **Who can start the helper:** only the extension named in its manifests.
  - Firefox checks `allowed_extensions`; Chromium checks `allowed_origins`, with the ID fixed
    by the public key.
  - A Chrome extension with that ID needs the matching private key to be published, and this
    spike doesn't keep one.
  - The manifests live in the user's own Library, so a process running as the user could
    rewrite them; such a process could read the browser's cookies anyway.
- **What the extension can read:** only the sites the user allowed.
- **Where values go:** cookie values pass in memory, from the extension to the helper. They
  are written only to the pane's own jar, and once to its backup, beside it in the same
  profile. The log and the command's output hold names, counts and flags.
- **The socket:** it sits in a private folder (`0700`, under `$TMPDIR`, which macOS makes per
  user). A process there can ask for a handoff, which opens a tab and writes the pane's jar. It
  can't get a cookie back.

## A permanent install

- **Firefox:** release Firefox installs only signed add-ons. Signing through
  addons.mozilla.org as *unlisted* (self-distributed) is enough. `web-ext sign` uploads it, it
  passes automatic review, and the signed `.xpi` installs from a file and updates from a URL
  the manifest names. The `gecko.id` stays, so the helper's manifest stays valid.
- **Chrome/Edge:** stay unpacked in developer mode, or publish, unlisted, in the Chrome Web
  Store and Edge Add-ons, with the same key so the ID stays. A self-hosted `.crx` installs
  only through enterprise policy on macOS.
- **The helper:** would ship inside the app, and the app would write the manifests on first
  run, pointing at its bundled binary.

## The live path

Not built: setting cookies in the running pane needs a change to the Ladybird host
(`crates/browser/engine/host/main.cpp`), and building the host means building Ladybird. It
would go like this, with the pieces above unchanged.

1. **The app notices the sign-in:** it watches `FromHost::Url` for an Entra URL
   (`experiments/entra-handoff/src/detect.rs`), stops the page, and takes the site's sign-in
   start from the request (SAML's `AssertionConsumerServiceURL`, OIDC's `redirect_uri`), as
   #65's README sketches.
2. **The app asks the extension, through the helper:** it connects to the helper's socket and
   sends what `cookie-host ask` sends, `{"type":"ask","url":…,"sites":[…]}`.
   - The difference: the helper answers with the cookies themselves, rather than writing the
     jar. Cookie values then reach the app, which is no worse: the app owns the pane's jar
     anyway.
   - The helper would sit in the app bundle, and the app would write the browsers'
     manifests.
   - Either side could listen. The helper listening, as here, lets the app find it the way
     `status` does.
   - If no helper is running, no browser has the extension, and the app falls back to opening
     the URL in the default browser, with #65's file copy for Firefox.
3. **The app gives them to the pane:** a new message, `ToHost::SetCookies = 30`, carries the
   site's URL and one `Set-Cookie` line per cookie in `protocol.rs`'s encoding (a `u32` count,
   then strings). It goes to no view in particular, as `ColorScheme` does. The app writes each
   line from the cookie's fields:
   - `Domain=` only for a domain cookie;
   - `Expires=` only for a persistent one;
   - `Secure`, `HttpOnly`, `SameSite=` as they were.

   The host does, for each line:
   ```cpp
   auto url = URL::Parser::basic_parse(site);
   if (auto cookie = HTTP::Cookie::parse_cookie(*url, line); cookie.has_value())
       WebView::Application::default_session().cookie_jar->set_cookie(
           *url, *cookie, HTTP::Cookie::Source::Http, {}, HTTP::Cookie::SameSiteContext::same_site());
   ```
   An HTTP source may set HttpOnly and `__Host-` cookies. Then `ToHost::Reload` reloads the
   page. Ladybird writes the jar to its database on its own timer, so the cookies outlive a
   restart, and nothing touches the file while the app runs.
4. **GitHub's accounts:** the merge of `saved_user_sessions` needs the pane's current value.
   The host would answer a `GetCookie` for it, as `Evaluate` answers with `Evaluated`. The
   alternative, letting the browser's account list replace the pane's, loses the pane's
   personal account from the switcher.
5. **Renewals** would then be cheap: the extension forwards changes to the site's session
   cookies (`cookies.onChanged`), and the app sets them the same way.

## Another use, later

The user sees a second use for the same extension: driving the user's own browser from
Ridgerunner, as browser-control extensions for coding agents do. The path built here would
carry it: an extension holding a native port, a helper, and a local socket the app talks to. It
would need far broader permissions, though: `tabs`, `scripting` or `debugger`, and access to
every site. That means heavier prompts, and a closer review for a signed Firefox add-on. Not
part of this spike.

## Left open

- The rest of the Mac run: SharePoint, keeping alive, the prompts, Chrome or Edge.
- Renewals: the extension could forward later changes of a site's session cookies
  (`cookies.onChanged`) to keep the pane's session fresh. That only makes sense with the live
  path, since the jar can't be written while the app runs. Not built.
- Firefox containers: the popup sends from the current tab's container, which is untested.
  `ask` uses the default store.
- Chrome's device-bound session credentials (DBSC): a session bound to a key in Chrome would
  not work when copied. Neither GitHub nor SharePoint was seen using it in #65's run, but that
  run read Firefox.
