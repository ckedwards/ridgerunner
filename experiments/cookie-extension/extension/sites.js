// What the extension knows about sites, shared by the background script and
// the popup. Firefox loads it beside background.js; Chrome's service worker
// imports it.

"use strict";

// The cookie that carries each site's session, by domain. A sign-in has
// finished when the tab is back on the site and this cookie is there. For
// SharePoint it's FedAuth, the tenant's own: rtFa sits on .sharepoint.com and
// may be left from another tenant.
const SESSION_COOKIES = {
  "github.com": ["user_session"],
  "sharepoint.com": ["FedAuth"],
};

// Pages that are part of a site's sign-in, never its end: GitHub's SSO page
// (with its "Continue" button) and SAML endpoints, SharePoint's sign-in form.
const SIGN_IN_PAGES = {
  "github.com": [/\/sso(\/|\?|$)/, /\/saml\//],
  "sharepoint.com": [/^\/_forms\//, /^\/_layouts\/15\/Authenticate/i],
};

function isSignInPage(url) {
  let u;
  try {
    u = new URL(url);
  } catch {
    return false;
  }
  const host = u.hostname.toLowerCase();
  for (const [domain, patterns] of Object.entries(SIGN_IN_PAGES)) {
    if (host === domain || host.endsWith(`.${domain}`)) {
      return patterns.some((re) => re.test(u.pathname));
    }
  }
  return false;
}

function hostOf(url) {
  try {
    const u = new URL(url);
    return u.protocol === "https:" || u.protocol === "http:" ? u.hostname.toLowerCase() : null;
  } catch {
    return null;
  }
}

// The domain whose cookies a handoff for `host` may need: its parent, for a
// host of three labels or more (contoso.sharepoint.com → sharepoint.com,
// where rtFa lives), else the host itself. Without the public suffix list
// this is a guess, but it covers the sites this spike is for.
function baseDomain(host) {
  const labels = host.split(".");
  return labels.length > 2 ? labels.slice(1).join(".") : host;
}

// The host permission the extension asks for to read a site's cookies. A
// cookie's domain must match one (Chrome checks `http://` for a cookie
// without Secure), and `*.base` matches the base itself too.
function originsFor(host) {
  return [`*://*.${baseDomain(host)}/*`];
}

function sessionCookieNames(host) {
  for (const [domain, names] of Object.entries(SESSION_COOKIES)) {
    if (host === domain || host.endsWith(`.${domain}`)) return names;
  }
  return [];
}

// Whether a request to `host` carries the cookie (cookie.rs's applies_to).
function appliesTo(cookie, host) {
  const domain = cookie.domain.replace(/^\./, "").toLowerCase();
  if (host === domain) return true;
  return !cookie.hostOnly && domain.includes(".") && host.endsWith(`.${domain}`);
}

function onSite(host, sites) {
  return !!host && sites.some((s) => host === s || host.endsWith(`.${s}`));
}
