# GitHub EMU cookie handoff spike

Can the browser pane open a pull request of a GitHub Enterprise Managed Users (EMU)
enterprise whose sign-in goes through Microsoft Entra ID with Conditional Access? The sign-in
is finished in the system browser, and GitHub's session cookies are copied into Ladybird's
jar. This is a feasibility probe on macOS, not the feature, and it isn't in `docs/design.md`'s
list.

## Why this path

Conditional Access refuses Ladybird at Entra with AADSTS53000, "device not compliant",
because Ladybird can't present the device token that the OS broker gives real browsers. The
previous spike (`experiments/entra-handoff/`, PR #64) showed that a sign-in handed to the
system browser passes on the work Mac, through Firefox. It caught the result on a loopback
redirect, which works for a client Ridgerunner owns. GitHub's sign-in ends on github.com, though,
so the session lands in the system browser's cookies. Copying those cookies is the way to get
it into the pane.

## What it does

`cookie-handoff` reads one site's cookies from Firefox and writes them into the pane's
Ladybird profile, with the app closed. That is the cheapest proof: no change to the app or
the host.

- **`inspect`** shows what each browser holds for the site: every cookie's name, domain,
  flags, SameSite and expiry, with its value's length but never the value. For GitHub it adds
  who is signed in (the user name masked, `m***_c***`), whether `user_session` is there, and
  how many accounts GitHub's account switcher holds.
- **`copy`** replaces the pane's cookies for the site with Firefox's. First it backs up the
  pane's whole database beside it, and it refuses while a process holds the database open
  (the app running), as `lsof` shows.
- **`restore <backup>`** puts that backup back.

Where it reads and writes:

- **Firefox:** the profile Firefox opens (the `[Install…]` section of `profiles.ini`, else
  `Default=1`), or `--firefox-profile`.
  - Persistent cookies come from `cookies.sqlite`. Firefox holds it while it runs, so the file
    and its `-wal` are copied to a private temporary folder, read and deleted, and Firefox
    can stay open.
  - Session cookies come from the session store, `sessionstore-backups/recovery.jsonlz4`
    (Mozilla's LZ4 framing), since Firefox never writes them to `cookies.sqlite`. Firefox
    rewrites that file about every 15 seconds.
  - It reads the default cookie jar, or a Multi-Account Containers jar with
    `--container <userContextId>`. Partitioned cookies and private windows' cookies are left
    out.
- **The pane:** `<profile>/data/Ladybird.db`, table `Cookies`
  (`LibWebView/CookieJar.cpp` at Ladybird 2026.51.1). The profile is
  `~/Library/Application Support/Ridgerunner/browser` on macOS, and
  `$XDG_DATA_HOME/ridgerunner/browser` elsewhere (`crates/app/src/state.rs`), or
  `--ladybird-profile`. Ladybird reads the whole table once at startup and writes its changes
  back on a timer. That's why the app must be closed: a write while it runs would go unseen,
  and could be overwritten. Times are in milliseconds. A session cookie is stored with
  `persistent` 0 and an expiry of year 3000, as Ladybird stores its own.
- **Which cookies:** those a request to the site carries. `--site` picks the site (default
  `github.com`; give it more than once for more sites). That is host-only cookies of that host
  and domain cookies of a parent domain, so `--site contoso.sharepoint.com` takes `FedAuth`
  on the host and `rtFa` on `.sharepoint.com`.
- **GitHub's other accounts:** for github.com, `copy` keeps the pane's accounts in
  `saved_user_sessions`, the account switcher's list, after Firefox's. The account in use
  becomes Firefox's, and the pane's personal account should stay one switch away.
  `--no-merge` copies Firefox's list as it is.

The tests (`cargo test`) run each piece against fixtures made the way each browser makes its
files:

- Firefox's `cookies.sqlite`, with expiry in seconds (older versions) and in milliseconds
  (newer), containers and partitioned cookies, and the copy with its write-ahead log;
- the session store, compressed as Firefox compresses it;
- Ladybird's table as its migrations leave it, with a host-only and a domain cookie of the
  same name;
- the whole copy into the pane, with and without the merge, from a container, for SharePoint
  as well as GitHub, a dry run, and a backup put back.

It has also read the real pane profile on Linux.

## GitHub's session cookies

From a GitHub session in the pane on Linux (names and flags only):

| Cookie | Flags | What it is |
|---|---|---|
| `user_session` | host-only, Secure, HttpOnly, Lax, two weeks, renewed on use | the session token: what signs you in |
| `__Host-user_session_same_site` | host-only, Secure, HttpOnly, **Strict** | the same token, for requests GitHub only accepts same-site |
| `saved_user_sessions` | host-only, Secure, HttpOnly, Lax, three months | the account switcher: `<user id>:<token>` for each account, percent-encoded |
| `logged_in`, `dotcom_user` | `.github.com`, HttpOnly, a year | `yes` and the account's name: shown, not checked |
| `_gh_sess` | host-only, session cookie | the Rails session (CSRF, flash); GitHub makes a new one if it's missing |
| `_device_id` | host-only, a year | the device GitHub knows, for its new-device sign-in checks |
| `_octo`, `tz`, `color_mode`, `cpu_bucket`… | | analytics and preferences |

Bound to the browser? Nothing in them names the browser, and Firefox implements no
device-bound session credentials (DBSC), so a session Firefox holds can't be bound to a key
that Ladybird lacks. The copy runs on the same Mac, so the IP is the same too. The user agent
differs (Ladybird's own). Whether GitHub minds is what the Mac run shows.

## Running it on the work Mac

Rust is pinned by `rust-toolchain.toml`, and rustup installs it on the first build. SQLite is
built in. Nothing else is needed for this tool. The app itself builds as `AGENTS.md` says.

```sh
cd experiments/github-cookie-handoff
cargo test --release
cargo build --release
```

1. **In Firefox**, sign in to the work enterprise as you normally do (the go-link), and open
   the pull request. Firefox can stay open.
2. **In Ridgerunner**, open the same pull request in a browser tab: it should end on
   AADSTS53000, as before. Then **quit Ridgerunner** (⌘Q, not just close the window).
3. **Look before changing anything:**
   ```sh
   ./target/release/cookie-handoff inspect
   ```
   Firefox's default jar should show `user_session` and the line
   `account in use: …_… (an Enterprise Managed User's name…)`. If the work account is in a
   container, it shows under `container <n>` instead: add `--container <n>` to the commands
   below. The pane's part shows your personal account.
4. **Copy**, first as a dry run:
   ```sh
   ./target/release/cookie-handoff copy --dry-run
   ./target/release/cookie-handoff copy
   ```
   It prints the backup's path and the `restore` command: keep them.
5. **Start Ridgerunner** and open the pull request in a browser tab.
6. **The other account:** open the avatar menu → *Switch account*. Is the personal account
   offered? Switch to it, check that a personal page works (your own repository's pull
   request, say), then switch back to the work account.
7. **To undo:** quit Ridgerunner, then run the `restore` command `copy` printed.

### What to watch for

| Step | Good | Bad |
|---|---|---|
| `inspect`, Firefox | `user_session: present` and an EMU-style account in use | no `user_session`: Firefox isn't signed in to GitHub in that jar |
| `copy` | `Done.` and a backup path | "is open in …": Ridgerunner is still running |
| the PR in the pane | it opens, with the work account's avatar | GitHub's sign-in page, a 404 (GitHub doesn't see the session), or a redirect to Entra and AADSTS53000 (GitHub wants to check the EMU sign-in again) |
| *Switch account* | the personal account is listed and switching works both ways | the personal account is missing, or switching signs you out |
| later | note when the pane next sends you to Entra | |

Worth noting from a run: whether the PR opened; whether the account switcher kept both
accounts; any error page and its text; the `user_session` expiry `inspect` showed; and, over
the following days, when GitHub next asked for the Entra sign-in. That last one says how often a
handoff would repeat. `user_session` lasts two weeks from the last visit, but GitHub can end
an EMU session sooner to make you sign in through Entra again; this run measures it.

`inspect`'s output names no account and holds no tokens, so it can be pasted for review, but
check it first.

### SharePoint Online

The same copy tests a second site. The work tenant's SharePoint Online site loops forever in
the pane rather than showing AADSTS53000, and why isn't known.

1. **Before copying, see what the pane kept:** open the site in the pane, let it loop for a
   few seconds, quit Ridgerunner, then
   ```sh
   ./target/release/cookie-handoff inspect --site <tenant>.sharepoint.com --site login.microsoftonline.com
   ```
   - The pane has `FedAuth` and `rtFa` → Ladybird kept SharePoint's session, so the loop
     isn't a dropped cookie: SharePoint itself sends it back to sign in (an unmanaged-device
     restriction, most likely).
   - Neither, but `ESTSAUTH`/`ESTSAUTHPERSISTENT` for login.microsoftonline.com → Entra
     signed the pane in, and SharePoint's session never stuck. Either Ladybird dropped the
     cookies set by the response to Entra's cross-site POST to `/_forms/default.aspx`, or
     that POST never happened. That would be a Ladybird bug, and a run of its own.
   - Neither → Entra never let the pane through, and the loop is its refusal going round.
2. **Then copy** SharePoint's cookies from Firefox (signed in to the site there first), and open
   the site in the pane:
   ```sh
   ./target/release/cookie-handoff copy --site <tenant>.sharepoint.com
   ```
   If it opens, the session is all the pane was missing.

## What it shows

**It works.** On 2026-12-22, on the work Mac, with the work enterprise signed in in Firefox
(the user's default browser) through Entra:

- `copy` wrote Firefox's github.com cookies into the pane's profile, and `inspect` then showed
  `user_session` present in the pane's jar.
- With Ridgerunner started again, **the work pull request opened in the pane.** Nothing sent
  it to Entra, and GitHub showed no error. So GitHub accepts a session Firefox got through
  Entra when Ladybird presents it: it isn't bound to Firefox's user agent or to anything
  Ladybird lacks. The device check happens once, at the sign-in, and the session that comes
  out of it can be copied.

What it leaves open:

- **Beside a personal account:** the pane had no personal GitHub session at the time, so the
  account switcher had nothing to switch to. Whether `saved_user_sessions`, merged as `copy`
  does, keeps both accounts usable is still to try. Sign in to the personal account in the
  pane, then copy again and use *Switch account*.
- **How long it lasts:** `user_session` expires two weeks after the last visit, and the user
  understands that to be how long the work enterprise's session lasts too. It hasn't been
  measured yet: the next time GitHub sends the pane to Entra tells, and so how often a handoff
  would repeat.
- **SharePoint Online works the same way.** The work tenant's SharePoint site loops forever in
  the pane, rather than showing an error. After a loop, the pane held no cookies for the site's
  host or for `sharepoint.com`, and none of Entra's (`ESTSAUTH`, `ESTSAUTHPERSISTENT`), while
  Firefox held `FedAuth` on the site's host and `rtFa` on `sharepoint.com`. `copy --site
  <tenant>.sharepoint.com` brought those two over, and **the site opened in the pane.** So the
  pane never got a session at all. With no Entra session either, the likeliest reading is that
  Entra refused the pane and the refusal went back to SharePoint, which started the sign-in
  again. It is not a cookie the pane dropped, as far as this shows. One copy covers both sites,
  and the live handoff's `--site` comes from the sign-in's redirect address, as below.

## The live path, sketched

If the copy works, the app can do the same while it runs, in four steps. None is built here.

1. **Notice the sign-in.** Ladybird 2026.51.1 gives an embedder no way to cancel a navigation
   before it's sent. `ViewImplementation::on_load_start` and the navigation listeners only
   report, and `on_request_external_url_confirmation` only covers schemes other than HTTP.
   There are three ways in:
   - **After the fact (the cheapest):** the app already gets `FromHost::Url` for each page.
     When one is an Entra sign-in (`experiments/entra-handoff/src/detect.rs`), it stops the
     page and goes back. By then Ladybird has sent the sign-in request once and Entra has
     refused it, which does no harm. No host change is needed.
   - **Before it's sent:** Ladybird 2026.51.1 runs WebExtensions with *blocking* webRequest
     (`LibWebView/ExtensionWebRequests.h`: RequestServer waits for the UI process's decision
     before each request starts). A bundled extension could cancel main-frame requests to
     Entra's hosts and tell the host by redirecting to a `ridgerunner:` URL, which reaches the
     host through `on_request_external_url_confirmation`. It has more moving parts, for little
     gain over the first.
   - Patching Ladybird is out: the engine is built unmodified.
2. **Open the site's sign-in in the system browser, not Entra's URL.** The SAML request's ID
   (`InResponseTo`) and OIDC's `state` and `nonce` are kept in the session of the browser that
   started the sign-in, Ladybird's, so a response delivered to Firefox would fail the site's
   checks. Open the start of the sign-in instead. The Entra URL names the site:
   - a SAML redirect's `SAMLRequest` (deflated, base64) carries the
     `AssertionConsumerServiceURL`. For GitHub EMU that is
     `https://github.com/enterprises/<slug>/saml/consume`, and `…/sso` beside it starts the
     sign-in;
   - an OIDC request's `redirect_uri` names the site, as SharePoint's
     `https://<tenant>.sharepoint.com/_forms/default.aspx` does.

   That host is also the `--site` whose cookies to copy. Open it with `open` on macOS. A
   sign-in by SAML POST carries its request in the form's body, but the site's start page
   still works.
3. **The user says when they're done:** a button over the page ("Signed in in Firefox"),
   since no redirect can tell the app.
4. **Copy and reload.** The app reads the cookies as `copy` does, merging GitHub's account
   list, and sends them to the host in a new message (a URL and `Set-Cookie` lines, say).
   The host gives each to the jar that pages use:
   `WebView::Application::default_session().cookie_jar->set_cookie(url,
   *HTTP::Cookie::parse_cookie(url, line), HTTP::Cookie::Source::Http, {},
   HTTP::Cookie::SameSiteContext::same_site())`. HttpOnly and `__Host-` cookies are allowed
   from an HTTP source. Then the page reloads. Ladybird writes the cookies to its database
   itself, so they outlive a restart.

The reader is per browser: Firefox here, the user's default. Safari's
`Cookies.binarycookies` needs Full Disk Access, and is worth adding only if a sign-in in Safari
passes Conditional Access, which needs Microsoft's Enterprise SSO extension and hasn't been
tried. Chrome's and Edge's cookies are encrypted with a key in the Keychain, and are left for
later, as are the device-bound session credentials those two are bringing in.

If it graduates to a feature, the same pull request adds a row to the decisions table in
`docs/design.md`.
