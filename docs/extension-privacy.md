# Privacy policy: the Ridgerunner browser extension

Last changed: 28 December 2026

The Ridgerunner extension does one thing: it signs the browser pane of the Ridgerunner desktop
app in to a site, with your own browser's session for that site, when you allow it. This page
says what it reads to do that, where that goes, and how to stop it. It's the same in every
browser the extension is offered for.

**In short:** it reads the cookies of the sites you allow, and gives them to the Ridgerunner app
on the same computer. It sends nothing to Ridgerunner's developers or to anyone else. There is
no server, no account, no analytics and no advertising.

## What it reads, and when

- **Cookies of a site you've allowed.** Among them are the ones that keep you signed in, so
  whoever holds them can use the site as you. The extension reads them when the Ridgerunner app
  asks for that site. The first time, the extension's own page says what it's about to do and
  asks you, and then the browser asks. After that it answers the app without asking again.
  Your browser's permission is for the site's parent domain and the sites under it, such as
  `example.com` for `app.example.com`, as a sign-in may keep a cookie there; what's sent is only
  the cookies your browser would send to the site asked for.
- **Whether you're signed in there.** It asks the site for the page the app wanted, with your
  browser's cookies, as opening the page would, and looks only at the address it ends on and
  the status. It doesn't read what the page says.
- **The tabs it opens itself.** When you aren't signed in, it opens a tab for the sign-in, and
  follows that tab's address to know when you're through.

It reads no other site, and not your history, your bookmarks, your passwords or what you type.
It doesn't run in private windows.

## Where it goes

- **To the Ridgerunner app on your computer,** through the browser's native messaging and a small
  helper program that comes with the app. The helper answers only the Ridgerunner app that set it
  up. Along with the cookies go the extension's version, your browser's name and how the
  sign-in is going.
- **The app keeps the cookies** in its browser pane's profile, a folder on your computer, as any
  browser keeps its own. It sends them only to the site they belong to, when the pane opens it.
  The pane is then signed in as you, for you and for a coding agent you let use that page.
- **The helper keeps a log** on your computer, to find out what went wrong: the sites asked for,
  the names of the cookies sent and how many, and the times. Never a cookie's value.
- **The extension itself keeps nothing** but the list of sites you've allowed, which your browser
  holds.

Nothing goes anywhere else. Nothing is sold, shared with third parties, used for advertising or
credit, or read by a person.

The use of information received by this extension complies with the Chrome Web Store User Data
Policy, including the Limited Use requirements.

## How to stop it

- **For a site:** take the site away in your browser's settings for the extension.
- **Altogether:** turn off "Sign in through your own browser" in Ridgerunner's Settings, under
  Advanced, or remove the extension.
- **What the app already has:** sign out of the site in Ridgerunner's pane, which ends that
  session, in your browser too on most sites. Or close Ridgerunner and delete its pane's
  profile, which holds the cookies of every site: `~/.local/share/ridgerunner/browser` on Linux,
  `~/Library/Application Support/Ridgerunner/browser` on macOS.
- **The log:** delete `~/.local/state/ridgerunner/extension-host.log` on Linux, or
  `~/Library/Logs/Ridgerunner/extension-host.log` on macOS.

## Changes and questions

A change to this policy is made on this page, whose
[history](https://github.com/ckedwards/ridgerunner/commits/master/docs/extension-privacy.md)
shows every version. If the extension is ever to read or send something more, it will ask you
first.

Ask at [github.com/ckedwards/ridgerunner/issues](https://github.com/ckedwards/ridgerunner/issues).
The extension's source is in the
[same repository](https://github.com/ckedwards/ridgerunner/tree/master/extensions/browser).
