// Hosts and cookies, shared by the background script and the popup. Firefox
// loads it beside background.js; Chrome's service worker imports it. Nothing
// here knows a particular site.

"use strict";

function hostOf(url) {
  try {
    const u = new URL(url);
    return u.protocol === "https:" || u.protocol === "http:" ? u.hostname.toLowerCase() : null;
  } catch {
    return null;
  }
}

// The domain whose cookies a handoff for `host` may need: its parent, for a
// host of three labels or more (app.example.com → example.com, where a
// sign-in may leave a cookie for all its hosts), else the host itself.
// Without the public suffix list this is a guess.
function baseDomain(host) {
  if (isAddress(host)) return host;
  const labels = host.split(".");
  return labels.length > 2 ? labels.slice(1).join(".") : host;
}

// An IP address, which has no parent domain and can't take a `*.`.
function isAddress(host) {
  return /^[0-9.]+$/.test(host) || host.startsWith("[");
}

// The host permission the extension asks for to read a site's cookies. A
// cookie's domain must match one (Chrome checks `http://` for a cookie
// without Secure), and `*.base` matches the base itself too.
function originsFor(host) {
  return isAddress(host) ? [`*://${host}/*`] : [`*://*.${baseDomain(host)}/*`];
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

function withoutHash(url) {
  return url.split("#")[0].replace(/\/$/, "");
}
