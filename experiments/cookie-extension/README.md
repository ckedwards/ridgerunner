# Cookie handoff extension spike

Can a browser extension hand any site's session from the user's own browser to the browser
pane? The case behind it: Entra ID's Conditional Access refuses a sign-in in Ladybird
(AADSTS53000) but lets one in the user's browser through. A cookie handoff carries the session
that comes out into the pane.

- **Which browsers:** Firefox and the Chromium family (Chrome, Edge, Brave), not Safari.
- **Which sites:** nothing in it is tied to a particular site; GitHub is the worked example.
- **What it is:** a feasibility probe for macOS, not the feature. It isn't in
  `docs/design.md`'s list.

## Where it starts

- PR #64 (`experiments/entra-handoff/`): a sign-in handed to the system browser passes
  Conditional Access on the work Mac.
- PR #65 (`experiments/github-cookie-handoff/`): copying a site's cookies from Firefox's files
  into the pane's Ladybird profile, with the app closed, opens sites behind the work sign-in in
  the pane, a GitHub Enterprise Managed Users pull request among them. This spike reuses its
  `ladybird.rs`, `cookie.rs` and `github.rs` as they were, less what went unused.

Reading cookie files works for Firefox but not well beyond it, since Chrome and Edge encrypt
theirs with a key in the Keychain. An extension gets the cookies the same way in every browser,
through the `cookies` API, HttpOnly ones included. It can also watch a sign-in and send the
cookies once it has finished.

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
    #65's `copy` does.
  - For github.com, it keeps the pane's accounts in `saved_user_sessions` after the
    browser's. This is the one place that knows a site, kept from #65 so the pane's personal
    GitHub account stays in the account switcher.
  - It refuses to write while Ladybird's host (`zgx-ladybird-host`) holds the jar, going by
    `lsof`: the app is running, or its host was left behind. Any other process with the file
    open (Spotlight, a backup) gets a note, not a refusal.
  - It backs the jar up once, before the first handoff or `clear`, to
    `Ladybird.db.before-cookie-extension`; `cookie-host restore` puts that back.
  - It listens on a Unix socket so that a command, standing in for the app, can ask the
    extension for a handoff.

The extension's ID is fixed:

- In Chromium, the manifest's public `key` makes it `pgkinanpddpmpjchakblondkadccccko` in
  every browser, loaded unpacked.
- In Firefox, `browser_specific_settings.gecko.id` makes it `cookie-handoff@ridgerunner.local`.

The helper's manifests name those IDs, so only this extension can start it.

### When a sign-in counts as finished: a test page

The extension asks the site itself. A handoff names the **page wanted**, the test page: in
the spike `ask`'s argument, in the feature the page the pane was opening when it was sent to
the identity provider.

- **The test:** the extension fetches the page in the background with the browser's cookies,
  following redirects.
  - **Signed in:** the fetch ends on that page (or under it), on the site.
  - **Not signed in:** it ends on a sign-in page of the site's own (GitHub's
    `/orgs/<org>/sso?return_to=…`), or goes to the identity provider. The extension has no
    access to the identity provider, so that fetch fails.
- **Before any tab:** if the test passes, the browser is signed in. The extension sends the
  cookies at once, with no tab.
- **Otherwise:** it opens the site's sign-in start (`ask --sign-in`, else the page itself).
  Each time a page on the site settles (1.5 s with no other page loading), it tests again.
  - *Continue*, "Redirecting…" and the identity provider's pages fail the test, so nothing is
    sent early.
  - When the test passes, it sends and closes the tab.
- **The popup's *Send its cookies to the pane*** on the sign-in tab sends at once, as a way
  out if the test never passes.

Nothing here knows a site. In the feature, the sign-in start comes from the request Ladybird
was sent to the identity provider with (SAML's `AssertionConsumerServiceURL`, OIDC's
`redirect_uri`), as #65's README sketches. For a GitHub organization it is
`https://github.com/orgs/<org>/sso`. Opening the page itself works too: a site sends it on to
its sign-in.

**How it got there.** Four versions came before, and each failed on the work Mac.

1. The first two knew each site's session cookie and finished when it was there. Both sent
   too early, on GitHub's *Continue* page. A GitHub session (`user_session`) outlives the
   organization's Entra sign-in. When that lapses, `/sso` asks you to *Continue* while
   `user_session` stays, so a session cookie being there doesn't mean signed in.
2. The third read the tab's moves: away to the identity provider and back, or a redirect
   within the site. It needed you to say *Send now* when a page just stayed. On a site
   already signed in in the browser, the page stayed and it asked you.
3. The fourth sent on GitHub's "Redirecting…" page, after *Continue*, which looked like a
   redirect within the site. It needed a wait for the page to settle, and then it worked in
   Chrome.

The test page replaces all that guessing with the question that matters.

## On the work Mac

The run is under way; what it has shown so far:

- **Firefox, GitHub, from a tab (2026-12-22): it works.** With the pane signed out (`clear`),
  the popup's *Send its cookies to the pane* on the work pull request wrote Firefox's
  github.com cookies into the pane's jar. Ridgerunner had to be closed, as designed. Started
  again, **the pane opened the work pull request.** The extension carries the session as
  #65's file copy did, through the `cookies` API instead of Firefox's files.
- **Firefox, GitHub, a watched sign-in (`ask`): it works.**
  - `cookie-host ask` on the enterprise's `/sso` opened the tab, and the extension waited
    through *Continue* and the Entra sign-in. Then it sent the session and closed the tab, and
    the pane opened the work pull request.
  - So the app's side of the design works as far as the socket: something outside the
    browser asks, and the extension carries out the sign-in and hands the session over.
  - Two earlier tries had sent too early (see "How it got there").
- **Another site behind the work sign-in, already signed in in Firefox:** the tab loaded at
  the address opened and stayed. The first try waited forever. The third version asked, and
  *Send now* sent the session. With the test page it sends with no tab (below).
- **Setup:** `cookie-host install` didn't find Firefox at first, and `install --browser firefox`
  registered it. `install` now also looks for each browser's app in `/Applications`.
- **Chrome, GitHub, a watched sign-in (2026-12-23): it works.** The fourth version, which
  waits for the page to settle, waited through *Continue*, "Redirecting…" and the Entra
  sign-in, sent, and the pane opened the organization's private repository. The first try,
  without the wait, had sent on "Redirecting…".
- **Firefox, keeping alive: it holds.** Left alone, the extension's helper was still
  connected after 1,500 s: an open native port keeps the event page running.
- **The test page, in Chrome and Firefox (2026-12-23): it works.**
  - Signed in to the GitHub organization in the browser, `ask` on a private pull request sent
    with no tab.
  - Signed out, it opened the sign-in, waited through *Continue*, "Redirecting…" and Entra,
    and sent once the page opened. The pane opened it.
  - The other site behind the work sign-in, already signed in, sent with no tab.
  - So the background fetch carries the site's cookies in Firefox as in Chrome.
- **Not recorded:** the permission prompts' exact wording.

## What it showed here

Linux, Chromium 158 headless, with a throwaway `--user-data-dir` and the helper registered in it.

**The setup:**
- A local HTTPS server played `github.com` and an identity provider, `login.example` (via
  `--host-resolver-rules`).
- The fake GitHub's `/sso` shows a *Continue* page that clicks itself after 1.5 s, with a
  session or without, renewing the session cookie unchanged, as GitHub does. *Continue* leads
  to a "Redirecting…" page of the site's own, which goes on to the identity provider after
  0.8 s.
- The fake identity provider answers with a form that posts itself back to `/saml/consume`,
  which sets GitHub's cookies with a new token, as SAML does.
- `/private` opens only with a token from a sign-in that hasn't lapsed. Otherwise it redirects
  to `/sso?return_to=/private`, as GitHub does for an organization's private repository.
  `/lapse` lapses every token, as an organization's SSO lapses.
- The pane was a fixture jar holding a personal `user_session`.

**What happened:**
- **Reading:** all six cookies were read, all HttpOnly:
  - `user_session`;
  - `__Host-user_session_same_site`, with SameSite Strict;
  - `saved_user_sessions`;
  - `logged_in` and `dotcom_user`, on `.github.com`;
  - `_gh_sess`, a session cookie.
- **Writing:** they reached the helper over native messaging, and it wrote them with their
  flags, SameSite and expiry. `_gh_sess` went in the way Ladybird stores a session cookie.
  `saved_user_sessions` held both accounts, the EMU one first. Another site's cookie stayed put.
- **The test page (`ask https://github.com/private`):** the extension's background fetch
  carried the site's cookies, `SameSite=Lax` and HttpOnly ones included.

  | Case | What the extension did |
  |---|---|
  | not signed in (`--sign-in https://github.com/sso`) | the test went to `/sso`; opened the tab; the tests on *Continue* and "Redirecting…" failed; sent once `/private` answered, 4 s |
  | signed in | the test passed: sent with no tab |
  | lapsed, the page itself opened | it redirected to *Continue*; through the sign-in; sent once the test passed, 4 s |

- **App open:** with Ladybird's host holding the jar, the write was refused, naming the host's
  pid, and the refusal reached both the extension and the command. Another process holding it
  only got a note.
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
  [bug 1874406](https://bugzilla.mozilla.org/show_bug.cgi?id=1874406)). **On the work Mac:
  confirmed.** Left alone (no browsing, popup closed, no devtools), the helper Firefox
  started was still connected after 1,500 s, far past the 30 s idle limit.
- **Fallback:** if a browser drops the port, the popup's *Heartbeat* checkbox has the helper
  send a message every 20 s, which counts as activity. Neither Chromium nor Firefox needed
  it.
- **Browser startup:** the background has a `runtime.onStartup` listener, so it starts with
  the browser and connects.

## Running it on the work Mac

Rust is pinned by `rust-toolchain.toml`, and rustup installs it on the first build. SQLite is
built in. Ridgerunner itself needs no rebuild: nothing here changes the app.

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

- The manifest names `target/release/cookie-host` by its absolute path: rebuild in place and
  don't move it.
- `cookie-host uninstall` takes the manifests away.
- If `install` misses a browser you use, name it: `install --browser firefox`. On the work Mac
  it missed Firefox at first.

### Load the extension

- **Firefox:** `about:debugging#/runtime/this-firefox` → *Load Temporary Add-on…* → pick
  `experiments/cookie-extension/extension/manifest.json`.
  - It lasts until Firefox quits, and *Reload* there picks up changed files.
  - If it was removed in `about:addons`, close that tab before loading it again.
  - A freshly loaded add-on has lost the sites it was allowed.
  - Pin its toolbar button from the puzzle-piece menu.
- **Chrome:** `chrome://extensions` → turn on *Developer mode* → *Load unpacked* → pick the
  `extension` folder. Check that the ID shown is `pgkinanpddpmpjchakblondkadccccko`.
- **Edge:** `edge://extensions` → *Developer mode* → *Load unpacked*, likewise, with the
  same ID.

Then the helper should be running: `./target/release/cookie-host status` lists one line per
browser with the extension loaded, and the popup says *Helper connected*. The helper's log is
`~/Library/Logs/Ridgerunner/cookie-host.log`, which holds names, counts and times, never a
cookie's value.

### The runs

Do these in Firefox first (the default browser), then in Chrome or Edge. Any site behind the
work sign-in will do; GitHub is the example, and `app.example.com` stands for another site.

0. **Start the pane signed out.** #65's copy left work sessions in the pane's jar, and with
   them the pane opens those sites whatever the extension does. Quit Ridgerunner, then:
   ```sh
   ./target/release/cookie-host clear --site github.com --site app.example.com
   ```
   - That takes out only those sites' cookies, domain ones of their parents included, after
     backing the whole jar up once.
   - Start Ridgerunner and check that the pane fails on them as before. Then quit it again.
   - Run `clear` again before each browser's turn, so each run starts from nothing.
1. **The popup:** click the extension's button. It should say *Helper connected (pid …)*,
   naming the pane profile `~/Library/Application Support/Ridgerunner/browser`.
2. **From a tab:** sign in to the site in the browser as usual and open the page. **Quit
   Ridgerunner** (⌘Q). Open the popup on the page's tab:
   1. Tick *Dry run*, click *Send its cookies to the pane*, and allow access when the browser
      asks. The list should end with `read N cookies for <site> (HttpOnly: …): <names>` and
      `would write …`.
   2. Untick *Dry run* and send again: `wrote N cookies for <site> into the pane`.
   3. Start Ridgerunner and open the page in the pane. Then quit Ridgerunner again.
3. **A sign-in the extension watches:** with Ridgerunner quit, run `ask` with the page you
   want (the test page) and, if you like, the site's sign-in start:
   ```sh
   ./target/release/cookie-host ask 'https://github.com/<org>/<repo>/pull/<n>' --sign-in 'https://github.com/orgs/<org>/sso'
   ./target/release/cookie-host ask 'https://app.example.com/'
   ```
   - If the browser is signed in, it sends with no tab, and the command prints what it wrote.
   - Otherwise the browser opens a tab. Sign in there, *Continue* included. The tab closes by
     itself once the page you want opens with the browser's cookies.
   - Start Ridgerunner and open the page.
   - `--browser firefox` or `--browser edge` picks a browser when several have the extension.
4. **The permission prompts:** note each prompt's exact wording, in both browsers (see below).
5. **Keeping alive:** leave the browser alone for 10 minutes or more, with the popup closed and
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
| send | `wrote N cookies` | `has no cookies for …` (not signed in in that cookie store, or a Firefox container: open the popup on a tab in that container); `Ridgerunner's browser pane holds its cookie jar (pid …)` (quit it, or kill a host left behind) |
| `ask` | `signed in already … sending without a tab`, or the tab closes by itself after the sign-in; the command prints `Wrote …` | *no access to …* (allow the site once from the popup); the tab stays open after you've signed in, with `not yet: … goes to …` in the popup's list (say where it goes) |
| the page in the pane | opens signed in | sign-in page, AADSTS53000 or a loop |
| keeping alive | still listed after 10 min | gone: the log line, per browser |

Worth pasting back: the popup's list, `cookie-host status`, and the log's lines. Check them
first: they name sites and cookie names, never values.

## Permissions and prompts

- **Required:**
  - `cookies` and `nativeMessaging`;
  - `activeTab`, for the popup to see the current tab's address;
  - `storage`, for the heartbeat setting.
- **Optional:** host access, `optional_host_permissions: ["*://*/*"]`, granted per site when
  the popup is used on it.
  - The popup asks for `*://*.<parent>/*`: `*://*.github.com/*` for github.com, and
    `*://*.example.com/*` for `app.example.com`. A sign-in may leave a cookie on the parent
    domain, and reading it needs access there.
  - That covers the parent's other hosts too, though only the asked site's cookies are sent.
  - Without the public suffix list, the parent is a guess: a host of three labels or more
    loses its first one.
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

1. **The app notices the sign-in:** it watches `FromHost::Url` for an identity provider's URL
   (Entra's, `experiments/entra-handoff/src/detect.rs`), stops the page, and takes the site's
   sign-in start from the request (SAML's `AssertionConsumerServiceURL`, OIDC's
   `redirect_uri`), as #65's README sketches.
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
   - **The test page is the page the pane wanted.** The extension's test says the browser's
     session opens it, which is what the pane needs, so most handoffs need no tab at all. If
     the pane is still sent to the identity provider after the handoff, something the test
     can't see is missing, such as a session bound to the browser. Then the app stops and
     says so, rather than looping.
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
5. **Renewals** would then be cheap: the extension forwards changes to the site's cookies
   (`cookies.onChanged`), and the app sets them the same way.

## Another use, later

The user sees a second use for the same extension: driving the user's own browser from
Ridgerunner, as browser-control extensions for coding agents do. The path built here would
carry it: an extension holding a native port, a helper, and a local socket the app talks to. It
would need far broader permissions, though: `tabs`, `scripting` or `debugger`, and access to
every site. That means heavier prompts, and a closer review for a signed Firefox add-on. Not
part of this spike.

## Which sites it can carry

Any site whose session lives in cookies: those the server sets after the sign-in, as GitHub's
do.

- **A GitHub organization with SAML single sign-on** (a regular account in an organization on
  github.com whose sign-in goes through Entra) works like the EMU enterprise. GitHub keeps
  the organization's SSO grant with the session, on its side, so `user_session` carries it.
  The sign-in start is `https://github.com/orgs/<org>/sso`, which shows the same *Continue*
  page. Its SAML `AssertionConsumerServiceURL` is `…/orgs/<org>/saml/consume`, which is how
  the app would find it. The work Mac's GitHub runs above went through this sign-in, from a tab
  and watched.
- **A GitHub Enterprise Server or GHE.com host** is just another site. The github.com account
  merge doesn't apply to it, and nothing else changes.

What it can't carry:

- **Sessions kept outside cookies:** a single-page app that signs in with MSAL.js and keeps
  its tokens in `localStorage` or `sessionStorage`. Copying cookies leaves the pane signed
  out of it.
- **Sessions bound to the browser:** device-bound session credentials, or a session tied to
  the user agent.
- **Renewal through Entra:** when a site sends the pane back to Entra to renew, Conditional
  Access refuses the pane again, so the handoff repeats once per site session. #65 measures
  how often, for GitHub.

A host's parent domain sets how wide the permission prompt is: `github.contoso.com` asks
for all of `contoso.com`, and `contoso.ghe.com` for all of `ghe.com`. If that's too wide, the
extension could ask for the host alone, and miss cookies set on the parent.

## Left open

- The permission prompts' exact wording, and Edge (which loads the same unpacked extension
  as Chrome).
- Renewals: the extension could forward later changes of a site's cookies
  (`cookies.onChanged`) to keep the pane's session fresh. That only makes sense with the live
  path, since the jar can't be written while the app runs. Not built.
- Firefox containers: the popup sends from the current tab's container, which is untested.
  `ask` uses the default store, and the test page's fetch always does.

- Chrome's device-bound session credentials (DBSC): a session bound to a key in Chrome would
  not work when copied. #65's run saw none, but it read Firefox.
