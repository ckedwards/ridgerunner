# The extension in the browser stores

What each store is given, ready to paste. The extension is in `../browser/`, its privacy policy in
[`docs/extension-privacy.md`](../../docs/extension-privacy.md), and why it's published this way in
[`docs/design/pages.md`](../../docs/design/pages.md), "Cookie handoff".

| | Chrome Web Store | addons.mozilla.org |
| --- | --- | --- |
| Listing | Unlisted | Listed |
| Package | `ridgerunner-chrome-<version>.zip` | `ridgerunner-firefox-<version>.zip` |
| Its ID | `opibgbacneebabndpjpkijcgjpbhfjcg` | `extension@ridgerunner.local`, for good |
| Serves | Chrome, Edge, Brave, Chromium | Firefox |

Edge adds it from the Chrome Web Store, once its user allows other stores there. It isn't in Edge
Add-ons, which asks an individual publisher for a contact address that customers can see.

## Publishing

1. **Release the extension:** its packages come from a GitHub release of its own, apart from the
   app's. With `version` in `../browser/manifest.json` raised and merged, push an annotated tag for
   it from `master`:

   ```sh
   git tag -a extension-v<version> -m "Browser extension <version>"
   git push origin extension-v<version>
   ```

   `.github/workflows/extension-release.yml` packs it, runs Mozilla's checks and publishes
   "Browser extension 0.1.0": download the zips from there. The checks' one warning, on Firefox
   for Android's version, is expected: the extension isn't offered there.
2. **Give the helper the ID:** the Chrome Web Store gives an item its ID at the first upload. It's
   in that store's `id` in `crates/extension/src/install.rs`, and the app has to be released with
   it: the helper answers only the IDs it knows. For Firefox, `id` is the listing's slug, for the
   link alone.
3. **Submit** once that release of the app is out, as a reviewer needs it to try the extension.
4. **Link to it:** once the store approves it, set its `live` to true. "How to add it" then gives
   the listing, with the folder's steps under it for development.

For a new version, repeat steps 1 and 3: a store takes each `version` once. A store's extension
updates apart from the app, so for a while either may be the older one.

To try a package before it's released, `scripts/extension-packages.py` writes the zips to
`target/extension-packages/`, `extensions/checks/e2e.sh chrome` tries Chrome's end to end, and
`npx web-ext lint --source-dir <the Firefox zip, unpacked>` runs Mozilla's checks. A pull request
that changes the extension does all three, and has the zips as an artifact.

The images are in `images/`, drawn by `images.py`: run it again when a page of the extension
changes.

## Listing

**Name:** Ridgerunner

**Summary** (the manifest's `description`, and Firefox's summary):

> Ridgerunner's link to this browser: signs its browser pane in with this browser's session for a site you allow.

**Description** (both stores; it names no browser):

> Ridgerunner is a desktop app for running and supervising coding agents, with a browser pane for pull requests and the pages around them. Some sites won't let that pane sign in: a company sign-in may accept only a browser it knows on a device it trusts. This extension signs the pane in with the session this browser already has.
>
> It needs the Ridgerunner app, on macOS or Linux, and does nothing without it.
>
> How it works:
> • When Ridgerunner's pane can't sign in to a site, the app asks the extension for that site's session.
> • The first time, the extension tells you which site and what it will send, and asks you to allow it.
> • If this browser is signed in there, the pane is signed in at once. If not, a tab opens for you to sign in, in a tab group named Ridgerunner, and closes when you're through.
>
> What it reads and where it goes:
> • Only the cookies of sites you've allowed, and only when Ridgerunner asks.
> • They go to the Ridgerunner app on this computer and nowhere else. There's no server, account, analytics or advertising.
> • The extension's button shows whether the app is connected and which sites you've allowed. Take one away at any time in the browser's settings for the extension.
>
> To set it up, open Settings in Ridgerunner, then Advanced, and turn on "Sign in through your own browser".
>
> Ridgerunner and this extension are open to read at https://github.com/ckedwards/ridgerunner

**Category:** Developer Tools in Chrome; "Other" in Firefox, unless a closer one is offered.
**Language:** English (United States).
**Website and support:** https://github.com/ckedwards/ridgerunner and its `/issues`.
**Privacy policy:** https://github.com/ckedwards/ridgerunner/blob/master/docs/extension-privacy.md

## Privacy answers (Chrome)

**Single purpose:**

> Signs the Ridgerunner desktop app's browser pane in to a site the user allows, using this browser's session for that site.

**Why each permission:**

- `cookies`:

  > The session is held in the site's cookies. The extension reads the cookies of a site the user has allowed, when the Ridgerunner app asks for it, and hands them to the app on the same computer so its browser pane is signed in. It reads no other site's cookies and changes none.

- `nativeMessaging`:

  > The extension's only counterpart is the Ridgerunner desktop app. Native messaging carries the app's request for a site, and the site's cookies back, on the same computer. Nothing is sent over the network.

- `tabGroups`:

  > When the user has to sign in first, the extension opens a tab and puts it in a tab group named "Ridgerunner", so it's clear which tab the extension opened and will close.

- Host access (`*://*/*`, optional):

  > Which site needs signing in to depends on the user's work, so it can't be listed ahead. The access is optional: nothing is granted when the extension is installed. The extension asks for one site's domain at a time, from its own page, after the user clicks Allow. It needs it to read that site's cookies and to test whether the browser is signed in there. It runs no script in any page.

**Remote code:** No, I am not using remote code.

**Data use.** Tick **Authentication information**: the cookies hold the user's session. Leave the
others: it sends no page's contents, addresses visited or activity. All three certifications hold:
nothing is sold or passed to third parties, used for anything but the single purpose, or used
for creditworthiness or lending.

## Notes for the reviewer (both stores)

A reviewer needs the app, so submit only once a release has the store's ID. Set `<browser>` to the
store's own.

> This extension works with the Ridgerunner desktop app (macOS on Apple silicon, or Linux), which is free and needs no account. No test account is needed.
>
> To try it:
> 1. Install the app from Terminal: curl -fsSL https://raw.githubusercontent.com/ckedwards/ridgerunner/master/scripts/install.sh | sh
> 2. Start it with <browser> already installed, open any folder as a workspace, then open Settings, Advanced, and turn on "Sign in through your own browser". This registers the extension's native messaging host.
> 3. Install the extension. Its button shows "connected".
> 4. In this browser, sign in to any site, such as github.com.
> 5. In Ridgerunner, open a page tab at that site, then choose "Sign in through <browser>" in the page's "⋯" menu.
> 6. The extension opens a tab that names the site and what will be sent. Click Allow, then allow the browser's own prompt. The pane reloads, signed in.
>
> What is sent: the cookies of that site, to the native host on the same computer, only after the user allows the site and only when the app asks. The native host answers only the Ridgerunner app's own executable. Nothing is sent over the network, there is no remote code, and the files are the source as written, with no build step or minification. The native host's source is in crates/extension in https://github.com/ckedwards/ridgerunner

## Firefox alone

- **Data collection** is declared in the manifest, and Firefox shows it when the extension is added:
  `authenticationInfo` and `websiteContent`, which covers cookies. Mozilla counts what goes to a native
  app as sent, though it stays on the computer, so "none" would be wrong.
- **Platforms:** desktop only, not Android.
- **Does it use minified or generated code?** No, so there's no source to upload.
- **License:** the publisher's to pick; Ridgerunner is to be MIT-licensed.
- **Privacy policy:** the address above, or the text pasted in.

## Images

| Image | For |
| --- | --- |
| `images/icon-128.png` | Chrome's store icon |
| `images/logo-300.png` | Firefox's icon |
| `images/tile-440x280.png` | Chrome's small promotional tile |
| `images/screenshot-1-allow.png`, `-2-sign-in.png`, `-3-sites.png` | Screenshots, 1280 × 800, both stores |
