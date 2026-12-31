# Pages

A page tab is a browser page of the run's: a page the app or the agent opened, or one typed in.
The pull request has a view of its own, without this bar: see [Pull requests](pull-requests.md). A page
tab has a bar over it, after VS Code's integrated browser, kept to what checking a page needs. Markdown rendered through Ladybird has no bar.

```
 ←  →  ⟳  │ ▣ http://localhost:5173/dashboard          │ 390 × 844   ▭▯  🤖  ⋯
```

- **Back, forward and reload:** gray when there's nowhere to go. Reload turns into Stop while
  the page loads, with a thin moving line under the bar. Alt+← and Alt+→, the mouse's own back
  and forward buttons, and F5 work too; Ctrl+Shift+R and Shift-clicking reload without the
  cache.
- **The address:** the page's favicon and address, in the app's text field. Ctrl+L selects it,
  Enter loads what's typed, Esc puts the page's address back. An address with no scheme gets
  `http://` for this machine (`localhost`, `127.0.0.1`, `[::1]`, `0.0.0.0`) and `https://`
  otherwise. No searching from it: it isn't a general-purpose browser.
- **Zoom:** Ctrl+=, Ctrl+- and Ctrl+0, through Ladybird's own zoom. A chip on the bar shows the
  zoom while it isn't 100%, and clicking it goes back.
- **Page size:** the page fits its tab, or is forced to a size: Phone 390 × 844, Tablet 820 ×
  1180, Laptop 1280 × 800, Desktop 1920 × 1080, or one typed, with Rotate to swap them. A forced
  size is centered in the tab and, when bigger than it, drawn smaller to fit, never cropped,
  with its size and scale under it. Ladybird lays the page out at that size and draws it at the
  smaller scale, so it stays sharp. A chip shows the size while forced, and clicking it goes
  back to fitting. Only the size changes: the user agent and touch input stay a desktop
  browser's. The agent sets it too, with its `size` tool, in its own pages or one handed to it.
- **Its title** is its tab's. A tab keeps its page's last title while the page isn't loaded, after
  a restart or once dropped to free memory, and while it loads again. Sent to another address, it
  shows that address until the new page gives its title, and a page with no title keeps showing
  its address.
- **The link under the pointer** shows its address in the page's bottom-left corner.
- **Let the agent use this page:** a toggle on the bar, per tab, off at first in a page of the
  user's and on in one the agent opened; as in
  [The agent and the browser](architecture.md#the-agent-and-the-browser). While it's on, the toggle is lit,
  the tab carries the same mark, pulsing while the agent acts there, and the page has an
  accent edge. Clicking the lit toggle takes the page back. Turned off or on, the page keeps its
  profile: "agent's profile" at the start of the address says when it's the agent's, without the
  user's sign-ins. Clicking it opens a menu with what that means, and Open as you, which opens
  the address in a tab with the user's sign-ins.
- **Muting a page:** per tab, through Ladybird's own mute, which leaves the page out of what
  it plays: the page goes on running and can't tell. While a page plays sound, its tab shows a
  speaker after its title; clicking it mutes the page. A muted page's tab shows a crossed
  speaker for as long as it's muted, bright while the page is still making sound and faint once
  it's quiet; clicking it unmutes the page. The speaker comes from Ladybird's own "playing
  audio" indicator, which lingers 3 seconds after the sound stops. A page tab's right-click
  menu has Mute page or Unmute page too. A page the agent opened starts muted, and its
  tab shows no speaker while it's quiet until the user has muted or unmuted it; from then on
  it's as any page's.
  There's no mute for every page at once, and nothing is kept per site.
- **The ⋯ menu:** Find in page (Ctrl+F, Cmd+F on macOS), zoom out and in, reload without the
  cache, copy the address, and open the page in the system's browser, for what Ladybird can't do
  yet.
- **The page's right-click menu:** View page source (Ctrl+U, Cmd+Alt+U on macOS), where the
  pointer is. The page has the click first: one that shows a menu of its own, by cancelling
  `contextmenu`, gets none of the app's, except with Shift held, as in Firefox. There's none on
  a blank page or a source.
- **A page's source** opens in the page's own tab, as the next page in its history: Back returns
  to the page, scrolled where it was, and Forward to the source. Its address is `view-source:`
  and the page's, and its title "source · " and the page's. It's what the server sent, not the
  page as its scripts have changed it, highlighted by Ladybird and read-only. Its links and
  files can be followed, and find, zoom and copy work as in any page. An agent's page has the
  menu too, and shows its source the same way: until the user goes back, or the agent opens
  another page there, the agent's tools see the source. It isn't kept with the layout: a restart,
  or a page dropped to free memory, comes back to the page it's the source of.
- **Find in page:** a box over the page's top right corner, with the matches counted, Enter and
  Shift+Enter for the next and previous, and Esc to close, through Ladybird's own find. It
  works as Ladybird's own find bar does:
  - **Ctrl+F** opens it with the text selected in the page, if there is any.
  - **A click in the page** takes the highlights away and gives the page the keys, and the box
    stays open with its text and count.
  - **Find next and Find previous,** Ctrl+G and Ctrl+Shift+G (Cmd+G and Cmd+Shift+G on macOS),
    work while the page has the keys: they bring the highlights back from where the click was, and
    open a closed box again with the text it had. Enter or the arrows in the box do it too.
  - **The keys are find's in a file too,** in rendered markdown and the source: one row each in
    Settings, "In a page or a file", so they can't drift apart.
- **A pop-up** opens as a tab of its own, so it can't talk to the page that opened it, as some
  sign-ins need. A bar under the tab's own says so, in the pop-up's tab, until it's closed or
  another address is typed. Only a window asked for as a pop-up, by its size or the `popup`
  feature, gets it: a plain new tab seldom reports back. A window with no address, as one a
  script fills, can't be shown at all, and after 3 seconds the bar says so in the tab of the
  page that opened it; it goes if the window is given an address after all.
- **A download** is refused, and nothing is saved: a file the page's server sends as one, one of
  a kind Ladybird can't show, a link that asks for a download, or one a script makes. The page
  stays where it was, and a bar under the tab's own says downloads aren't supported in
  Ridgerunner's browser, until it's closed, the next page loads or another address is typed.
  Its "Open in your browser" opens the file's address in the system's browser. A file with no
  address of its own to open, as one a script makes or a form's answer, has no button: the bar
  says to open the page in your browser. An agent's page has the same bar, and the browser
  tools' answers tell the agent.
- **A new page:** the "+" at the end of the Bench's tabs opens a menu, Shell (Ctrl+Shift+T) or
  Page (Ctrl+Shift+B), which opens a blank page tab with its address field ready.
- **Kept with the layout:** each page tab's address, its last title, where it was scrolled, its
  zoom, its forced size, whether the agent may use it and whether it's muted, and for a page in the
  agent's profile that it is, and whether the user has changed its mute. Not its back and forward, which Ladybird can't
  be given back, nor what was typed into its forms.

Left out: developer tools, which Ladybird serves only to a separate client; a history,
bookmarks, and searching from the address; picking an element to send to the agent, which can
read the page through `viewing` and `page` already; clearing a site's data.

## Cookie handoff

Some sign-ins refuse Ladybird: Entra ID's Conditional Access asks for a device it trusts, and
answers the pane with AADSTS53000, "device not compliant". The user's own browser passes, as
the OS vouches for the device to it. A cookie handoff signs the pane in with that browser's
session for the site: the Ridgerunner extension in the user's browser reads the site's cookies
and gives them to the app, which puts them in the pane's jar. An advanced setting, off unless
turned on, as in [Settings](layout.md#settings). Spikes showed it working on a Mac, in Firefox
and in Chrome.

```
 ←  →  ⟳  │ ▣ github.com/example/api/pull/42                       │ 🤖  ⋯
 ▌Signing in through Firefox. Finish it in the tab Firefox opened.  Show Firefox  Cancel
```

- **The pane notices:** when a page tab is sent to an Entra sign-in (an authorize, SAML or
  WS-Federation address on Entra's hosts), the app stops the page and starts a handoff. Ladybird
  can't be told to cancel a navigation before it's sent, so Entra sees the request once and
  refuses it, which does no harm. Until the next navigation begins, the pane shows the page
  wanted: its address in the bar and on the tab, and nothing of Entra's page behind the
  strip.
- **The page wanted:** the address the pane was asked to open before its redirects (Ladybird's
  navigation listener gives it, through the host), or the site's own `return_to` on a sign-in
  page of the site's, such as GitHub's "Single sign-on" page. Its host is the site whose cookies
  are handed off, with those of its parent domain; when the sign-in names another site (SAML's
  `AssertionConsumerServiceURL`, OIDC's `redirect_uri`, WS-Federation's `wreply`), that site's
  front page stands in.
- **The extension decides when it's done, with a test page:** it fetches the page wanted with
  the browser's cookies. If that ends on the page, the browser is signed in, and it sends the
  cookies at once, with no tab. Otherwise it opens the sign-in's start in a tab, and tests
  again each time a page on the site has settled for 1.5 seconds, sending and closing the tab
  once the test passes. There's no deadline while you sign in.
- **Where the sign-in starts:** the page wanted, which a site sends on to its sign-in; but a
  GitHub enterprise's private page is a 404 to a browser signed out, not a way to its sign-in.
  So when the request comes back to a GitHub enterprise or organization on github.com or a
  GHE.com host (`…/enterprises/<slug>/saml/consume`, `…/orgs/<org>/…`), the tab opens its
  start, `…/enterprises/<slug>/sso` or `…/orgs/<org>/sso`. Where the request doesn't say, as
  for a handoff by hand or one offered on a 404, Advanced's "Sign-in pages" can: the start of
  a page's address and the page to sign in from, the longest that fits winning, such as
  `https://github.com/example-org/` → `https://github.com/enterprises/example/sso`.
- **The strip:** under the page's bar while a handoff runs, with a line down its left edge
  in the accent. "Signing in through Firefox…" while the extension tests; "Finish it in the
  tab Firefox opened", with Show Firefox, once it opens a tab, or "Allow github.com in
  Firefox" when the tab asks for the site; Cancel on all three, which closes the tab. Once the
  cookies are in, the page wanted loads, and the strip goes. A strip in the needs-you color,
  with Dismiss, says what failed: no extension connected, with "Open in your browser" and
  "Set it up", which opens the setting; the tab closed before the sign-in finished; access to
  the site refused; or the page still sent to sign in after a handoff, which a second handoff
  wouldn't mend (a session bound to the browser, say), with "Open in your browser". It never
  hands off twice in a row on its own.
- **By hand:** "Sign in through Firefox" in the ⋯ menu, for a page the pane didn't notice,
  such as one that loops: a handoff for the site on screen, with that page as the test page.
- **Offered on a 404:** a site may answer a page it shows only signed in with a 404, as
  GitHub does a private repository's, so a 404 isn't a sign-out. With the setting on, a page
  that loads as a 404 (its own timing's `responseStatus`) gets a strip, edged in the input
  color: "This page wasn't found. You may need to sign in." over "Sign in here or through
  Firefox using the Ridgerunner browser extension.", with "Sign in through Firefox", which
  starts a handoff as the menu's does, "Don't show again" and Dismiss. Signing in on the page
  itself is all a standard account needs; the handoff is for one whose sign-in the pane is
  refused. It goes once the page moves on, and never starts a handoff on its own. "Don't show
  again" is for the site: its 404s offer no handoff until Reset in Advanced's "Pages not
  found".
- **Which browser:** the one whose extension is connected; with more than one, the system's
  default browser if it's one of them, else the one connected longest. The strip and the menu
  name it.
- **The tab it opens is clearly Ridgerunner's:** in a tab group of its own named Ridgerunner,
  in the user's browser, while the extension's button carries a count of the tabs it's using.
  Its popup says, on such a tab, what it's signing in to and that the tab closes once you're
  through, with Cancel and Send now, the way out if the test never passes. On any other tab it
  says whether the app is connected, and which sites the extension may read.
- **Site access:** the extension reads only the sites the user has allowed. A handoff for a site
  not yet allowed opens the group's tab at the extension's own page, which says what will be
  read and where it goes, and asks for it with a button, as a browser asks for access only
  after a click, and goes on to the sign-in in the same tab. The extension doesn't run in
  private windows.
- **GitHub's accounts:** for github.com, the account switcher's list (`saved_user_sessions`)
  keeps the pane's accounts after the browser's, so a personal account in the pane stays one
  switch away. With GitHub's sign-in start, one of the two places that know a site.

How it's built:

- **The extension:** one Manifest V3 extension for Chrome, Edge and Firefox, named
  Ridgerunner, not for cookies alone, as it may do more later. Its files are in
  `extensions/browser/`, apart from the Rust in `crates/`, with its end-to-end check in
  `extensions/checks/`. Its IDs are fixed: a public `key` for the Chromium family, when it's
  loaded unpacked, a `gecko.id` for Firefox, and the ID the Chrome Web Store gives it, which
  the helper's manifests list too. It holds a native messaging port to
  its helper from the moment its background starts, which keeps the background alive in both
  (211 s idle in Chromium, 1,500 s in Firefox, with no heartbeat).
- **The helper,** `ridgerunner-extension-host`, in the `extension` crate, is the native
  messaging host `ridgerunner`. The browser starts it; it listens on a socket of its own in a
  private folder, through which the app asks for a handoff and gets the cookies back. It
  answers only the Ridgerunner app that placed it, by the program at the other end of the
  socket as the system reports it (`/proc` on Linux, `proc_pidpath` on macOS), named in a
  file beside it, and refuses any other program running as the user. It writes nothing.
- **Shipped with the app:** the extension's folder and the helper are in the release, and
  turning the setting on copies them to the app's data folder, so their paths outlive an
  update, and registers the helper with each browser found, by its manifest in the browser's
  NativeMessagingHosts folder. Each launch with it on copies them again, so an update's
  helper and extension take the old ones' place. Turning it off takes the manifests away.
- **Added from the browser's store,** once by hand, from the page of steps "How to add it" opens:
  the Chrome Web Store for Chrome, Edge, Brave and Chromium, and addons.mozilla.org for Firefox.
  Edge asks its user once to allow other stores. Chrome's listing is out of the store's search.
  Until a store has approved it, and for development, the steps are to load the folder the app
  placed: unpacked, or in Firefox as a temporary add-on. `scripts/extension-packages.py` packs it
  for each store, and `extensions/store/README.md` has the listings' text and images. The store
  updates it apart from the app, so either may be the older one for a while.
- **What the stores ask of it:** a [privacy policy](../extension-privacy.md), and consent in the
  extension's own page before a site's cookies are first read, though they stay on the machine,
  as the stores count a program on the same machine as somewhere data goes. Firefox has the
  manifest declare it (`data_collection_permissions`), from Firefox 140. The helper's log gets
  no address the browser visited.
- **The host:** `SetCookies` gives the jar a site's cookies, as `Set-Cookie` lines, which
  Ladybird keeps in its profile; `GetCookie` reads one, for GitHub's accounts; and
  `LoadStart` tells the app the address each top-level navigation was asked for.

What it can't carry: a session kept outside cookies (a single-page app's tokens in
`localStorage`), one bound to the browser (device-bound session credentials), and a renewal
through Entra, which sends the pane back to the strip once per site session.
