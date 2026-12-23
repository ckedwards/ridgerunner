# Entra external-browser handoff spike

Can a Microsoft Entra ID sign-in that Conditional Access refuses in the browser pane get
through when Ridgerunner hands it to the system browser? Can Ridgerunner then catch the
result on a loopback redirect? This is a feasibility probe on macOS, not the feature, and it
isn't in `docs/design.md`'s list.

## Why this path

Ladybird can't show Entra that the device is compliant, so Conditional Access blocks a sign-in
in the pane with "device not compliant" (AADSTS53000). Edge, Firefox and Safari pass because
they ask the OS for a signed device token: on macOS through Apple's single sign-on framework
and Microsoft's Enterprise SSO extension.

Having Ridgerunner ask the broker itself, as Firefox's "Allow Microsoft Entra SSO" does, is ruled
out on the work Mac. The extension's profile has none of the keys that let it serve other apps
(`AppAllowList`, `AppPrefixAllowList`, `Enable_SSO_On_All_ManagedApps`,
`browser_sso_interaction_enabled`), so it won't answer an app it doesn't know. The other way is
to hand the sign-in to a browser the broker already serves.

## What it does

- **`check <url>`** says whether the pane would hand a page to the system browser:
  `src/detect.rs`, Entra's sign-in hosts (public, US government and China clouds) with an
  authorize, SAML or WS-Federation path. With `--open` it opens the page in the system
  browser.
- **`login`** does the whole round trip, as a native app's sign-in would:
  1. listens on `127.0.0.1` at a free port (`src/loopback.rs`);
  2. builds an authorization-code sign-in URL with PKCE whose redirect is that port, and runs
     it through the same check;
  3. opens it in the system browser, with `open`;
  4. waits for the browser to come back to the port with a code, or with an error;
  5. checks the `state`, then redeems the code for tokens. Its output shows the tokens' claims
     but never the tokens themselves, and nothing is written to disk.

`checks/round-trip.sh` runs `login` against a fake Entra (`checks/fake-entra.py`) on
`127.0.0.1`, with curl as the browser: once where the sign-in passes, once where it comes back
with AADSTS53000. It passes on Linux. Everything before Microsoft's real endpoints is checked
by that; the endpoints themselves are what the Mac run is for.

## The client ID it needs

A sign-in that redirects to a loopback address has to name an app registration (a client ID)
that lists that redirect. There are two honest ways to get one:

- **An app registration in your organization's tenant**, yours or from IT: platform "Mobile and desktop
  applications", redirect URI `http://127.0.0.1` (the default) or `http://localhost` (then
  pass `--redirect-host localhost`), delegated permissions `openid`, `profile` and
  `offline_access`. Entra ignores the port of a loopback redirect, so one registration covers
  any port.
- **A multi-tenant registration of your own**, in a free personal Entra tenant, set to
  "Accounts in any organizational directory", with the same platform and redirect. This is how
  the feature would ship, with one Ridgerunner client ID. Whether it works depends on the tenant's
  consent settings: if users can't consent to an unverified app, the browser shows "Need admin
  approval" (AADSTS90094 or AADSTS65001). That is an answer in itself, as it means the feature
  needs IT to approve the app.

Don't borrow a Microsoft first-party client ID, such as Azure CLI's, without IT's go-ahead.
They allow loopback redirects, but using them from an unknown tool is a known token-theft
pattern, and security monitoring may flag it.

## Running it on a Mac

Rust is pinned by `rust-toolchain.toml`, and rustup installs it on the first build. Nothing
else is needed.

```sh
cd experiments/entra-handoff
cargo build --release
cargo test --release            # the URL check's tests
checks/round-trip.sh            # the round trip against the fake Entra; ends "round trip: ok"

# The real thing: <client-id> as above, <tenant> as your organization's domain or its tenant id.
./target/release/entra-handoff login --client-id <client-id> --tenant <tenant> \
    --redirect-host localhost --login-hint you@contoso.com
```

Use `--redirect-host localhost` if the registration lists `http://localhost`. It listens on
`[::1]` too, as the browser may try IPv6 first.

If the default browser isn't one the broker serves (Chrome without Microsoft's Single Sign On
extension, say), add `--app "Microsoft Edge"`. To try a page the pane was blocked on:
`./target/release/entra-handoff check '<url>' --open`.

### What to watch for

| Step | Where | Good | Bad |
|---|---|---|---|
| `[1] listening on …` | terminal | a port is printed | "can't listen": something holds `--port` |
| `[3] opening it in the system browser` | the browser | a new tab at login.microsoftonline.com, signing in with no password, or one prompt | no browser: copy the URL printed under `[3]` into Edge by hand |
| the sign-in | the browser | it ends on a page saying **"Ridgerunner got the sign-in. You can close this tab."** | "You can't get there from here" or another Entra error page: note its AADSTS code |
| `[5] redirect received from 127.0.0.1…` | terminal | appears as soon as the browser shows the page above | nothing until the timeout: the browser never came back |
| `[6]` claims | terminal | `tid` is your organization's tenant, `preferred_username` is you, and `deviceid` in the access token | `deviceid: (absent)`: the sign-in passed without Entra seeing the device |
| `RESULT:` | terminal | `PASS` | anything else, with its reason |

Worth noting from a run: the browser used, whether it asked for anything, the `RESULT` line,
whether `deviceid` was present, and any AADSTS code. `deviceid` is only a hint: an access
token for Microsoft Graph carries it when Entra identified the device, but a policy that
doesn't require a compliant device can let a sign-in through without it.

## What it shows

**It works.** On 2026-12-22, on the work Mac, against the work tenant's Entra, with a
single-tenant app registration the user made in that tenant (its users may register apps):

- `login --redirect-host localhost` opened the sign-in in the default browser, Firefox, with
  no `--app`. Firefox's own Entra single sign-on got the device token from the broker.
- The only prompt was a consent screen for the new app, once. There was no password, and no
  MFA prompt.
- The browser came back to the loopback port on `127.0.0.1`. The code redeemed for an ID
  token, an access token for Microsoft Graph and a refresh token: `RESULT: PASS`.
- **Entra knew the device:** the access token carries a `deviceid`, and its `amr` is
  `["rsa", "mfa"]`, a device-bound key plus MFA. The broker's single sign-on did the sign-in
  through the browser, and Conditional Access passed it.

So a sign-in handed to the system browser gets past Conditional Access on the work Mac, and
Ridgerunner catches the result. The tenant, client and device IDs from the run are left out
here, as the repository is to be public.

Before that, on Linux, on 2026-12-22, against the fake:

- The loopback listener catches the redirect, on `127.0.0.1` and on `[::1]` for `localhost`;
  it answers anything else (a favicon request) with a 404 and keeps waiting.
- A wrong `state` is refused, and the code isn't redeemed.
- The code redeems with the PKCE verifier, and the claims show.
- An error redirect is read, and AADSTS53000 is named.

## What it doesn't show, and the next step

The pass proves Conditional Access lets the sign-in through in the system browser **for a client
Ridgerunner owns**, and that Ridgerunner gets the result back. It doesn't sign the pane in to
anything. A website's own sign-in redirects to that website, not to a loopback port, so its
session cookies end up in the system browser. Getting the pane signed in needs one of these,
each a spike of its own:

1. **The site's cookies, from the system browser.** The pane stops the sign-in and opens it in
   the system browser. Once the user is through, they say so (a button; no redirect can tell
   us), and Ridgerunner copies the site's session cookies into Ladybird's jar. On macOS:
   Firefox's `cookies.sqlite` is plain; Chrome's and Edge's are encrypted with a key in the
   Keychain ("Microsoft Edge Safe Storage"), which prompts; Safari's
   `Cookies.binarycookies` needs Full Disk Access. Device-bound session credentials, which
   Edge and Chrome are bringing in, would make copied cookies useless on sites that use them.
2. **Entra's own session cookies** (`ESTSAUTH`, `ESTSAUTHPERSISTENT`), copied the same way, so
   the pane's later sign-ins pass without a handoff. This is less likely to work: Conditional
   Access checks the device at each sign-in, and without the broker's token Ladybird is likely
   to be refused again. It's cheap to try once (1) exists.

Either way, the pane needs to stop the load before Ladybird sends it. Today the host only
reports a page's address once loading has begun (`FromHost::Url` in
`crates/browser/src/protocol.rs`). A handoff wants a "navigation about to start" message that
the app can cancel. A SAML sign-in by POST (`check` names it) can't be handed off as a URL at
all, as its request is in the form's body.

If it graduates to a feature, the same pull request adds a row to the decisions table in
`docs/design.md`.
