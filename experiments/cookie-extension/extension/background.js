// The extension's background: keeps a native messaging port to the helper,
// sends a site's cookies to it, and watches a sign-in tab until the sign-in
// has finished. Chrome runs it as a service worker, Firefox as an event page.

"use strict";

if (typeof importScripts === "function" && typeof appliesTo === "undefined") {
  importScripts("sites.js");
}

const api = globalThis.browser ?? globalThis.chrome;
const HOST = "ridgerunner.cookie_handoff";
const HEARTBEAT_SECS = 20;
const startedAt = Date.now();

let port = null;
let hello = null;
let lastError = null;
const events = [];
// Sign-in tabs the extension opened, by tab ID.
const pending = new Map();
// The popup's request, run once its permission is granted.
let queued = null;

function record(text) {
  events.push({ t: Date.now(), text });
  if (events.length > 30) events.shift();
  console.log(`[cookie-handoff] ${text}`);
  if (port) port.postMessage({ type: "log", text });
}

async function browserName() {
  if (api.runtime.getBrowserInfo) {
    const i = await api.runtime.getBrowserInfo();
    return `${i.name} ${i.version}`;
  }
  const brands = (globalThis.navigator?.userAgentData?.brands ?? []).filter(
    (b) => !/not.a.brand/i.test(b.brand),
  );
  const b = brands.find((b) => b.brand !== "Chromium") ?? brands[0];
  return b ? `${b.brand} ${b.version}` : "a Chromium browser";
}

async function connect() {
  if (port) return port;
  const { heartbeat } = await api.storage.local.get("heartbeat");
  if (port) return port;
  try {
    port = api.runtime.connectNative(HOST);
  } catch (e) {
    lastError = String(e?.message ?? e);
    record(`couldn't start the helper: ${lastError}`);
    return null;
  }
  lastError = null;
  port.onMessage.addListener(onHelperMessage);
  port.onDisconnect.addListener((p) => {
    lastError =
      p.error?.message ?? api.runtime.lastError?.message ?? "the helper exited";
    const wasUp = !!hello;
    port = null;
    hello = null;
    record(`helper disconnected: ${lastError}`);
    // A helper that had answered and went away (killed, rebuilt) comes back;
    // one that never started (not installed) isn't retried in a loop.
    if (wasUp) setTimeout(connect, 2000);
  });
  port.postMessage({
    type: "hello",
    browser: await browserName(),
    version: api.runtime.getManifest().version,
    heartbeat_secs: heartbeat ? HEARTBEAT_SECS : 0,
  });
  return port;
}

function onHelperMessage(m) {
  switch (m.type) {
    case "hello":
      hello = m;
      record(
        `connected to the helper (pid ${m.pid}); background up ${Math.round(
          (Date.now() - startedAt) / 1000,
        )} s`,
      );
      break;
    case "written":
      if (m.ok) {
        record(
          `${m.dry_run ? "would write" : "wrote"} ${m.written.length} cookies for ${m.sites.join(
            ", ",
          )} into the pane (${m.written.join(", ")}; replaced ${m.removed})`,
        );
      } else {
        record(`the helper couldn't write ${m.sites?.join(", ")}: ${m.error}`);
      }
      break;
    case "handoff":
      handoffAsked(m);
      break;
    case "ping":
      port?.postMessage({ type: "pong" });
      break;
  }
}

async function cookiesFor(sites, storeId) {
  const found = new Map();
  for (const site of sites) {
    const query = { domain: baseDomain(site) };
    if (storeId) query.storeId = storeId;
    for (const c of await api.cookies.getAll(query)) {
      if (!appliesTo(c, site)) continue;
      found.set(`${c.name}\t${c.domain}\t${c.hostOnly}\t${c.path}`, {
        name: c.name,
        value: c.value,
        domain: c.domain,
        hostOnly: c.hostOnly,
        path: c.path,
        secure: c.secure,
        httpOnly: c.httpOnly,
        sameSite: c.sameSite,
        session: c.session,
        expirationDate: c.expirationDate,
      });
    }
  }
  return [...found.values()];
}

async function sendCookies(sites, storeId, id, dryRun) {
  const cookies = await cookiesFor(sites, storeId);
  record(
    `read ${cookies.length} cookies for ${sites.join(", ")} (HttpOnly: ${
      cookies.filter((c) => c.httpOnly).length
    }): ${cookies.map((c) => c.name).join(", ")}`,
  );
  const p = await connect();
  if (!p) {
    record("not sent: no helper");
    return;
  }
  p.postMessage({ type: "cookies", id, sites, store: storeId ?? null, cookies, dry_run: !!dryRun });
}

function failed(id, error) {
  record(error);
  if (id != null) port?.postMessage({ type: "failed", id, error });
}

async function permitted(sites) {
  return api.permissions.contains({ origins: sites.flatMap(originsFor) });
}

// How long the tab sits on the address opened before the extension asks
// whether it's signed in.
const SETTLE_MS = 3000;
// How long a page that looks like the end of the sign-in must stay before the
// extension believes it: a "Redirecting…" page (GitHub's, after "Continue")
// moves on within it, and loading another page cancels the finish.
const FINISH_SETTLE_MS = 2500;

// Opens `url` in a tab and hands the site off once the sign-in there has
// finished. Nothing here knows the site; it goes by what a sign-in does:
//
// - the tab went to another site (the identity provider) and came back:
//   signed in;
// - the site sent the tab on from the address opened without leaving: signed
//   in already;
// - the tab sits on the address opened: either a page to click through (such
//   as GitHub's "Continue") or the site signed in already, which nothing
//   tells apart without knowing the site. The extension asks: a badge on its
//   button, and "Signed in: send now" in the popup.
async function openSignIn(url, sites, storeId, id, dryRun) {
  const options = { url, active: true };
  if (storeId && api.runtime.getBrowserInfo) options.cookieStoreId = storeId;
  const tab = await api.tabs.create(options);
  pending.set(tab.id, {
    id,
    sites,
    url,
    storeId: storeId ?? tab.cookieStoreId ?? null,
    dryRun,
    loadingSeen: false,
    leftSite: false,
    asking: false,
    timer: null,
    finishing: false,
    opened: Date.now(),
  });
  record(`opened ${url} in tab ${tab.id}; waiting for the sign-in to finish`);
}

async function handoffAsked(m) {
  const sites = m.sites?.length ? m.sites : [hostOf(m.url)].filter(Boolean);
  if (!sites.length) return failed(m.id, `${m.url} has no host`);
  if (!(await permitted(sites))) {
    return failed(
      m.id,
      `no access to ${sites.join(", ")}: open the extension's popup on the site and allow it once`,
    );
  }
  openSignIn(m.url, sites, null, m.id, m.dry_run);
}

function stopAsking(tabId, p) {
  clearTimeout(p.timer);
  p.timer = null;
  if (p.asking) {
    p.asking = false;
    api.action.setBadgeText({ tabId, text: "" }).catch(() => {});
  }
}

function check(tabId, tab) {
  const p = pending.get(tabId);
  if (!p || p.finishing) return;
  stopAsking(tabId, p);
  // The new tab's own blank page may report itself loaded before the
  // address opened starts loading; it doesn't count.
  if (!p.loadingSeen) return;
  const url = tab.url;
  const host = hostOf(url ?? "");
  if (!onSite(host, p.sites)) {
    // A visible page that isn't on the web (about:) doesn't count. A hidden
    // address is a site the extension has no access to: the identity
    // provider, most likely.
    if (url && !host) return;
    if (!p.leftSite) record(`tab ${tabId} left the site (${host ?? "for a site it can't see"})`);
    p.leftSite = true;
    return;
  }
  const why = p.leftSite
    ? "back on the site from the sign-in"
    : url && withoutHash(url) !== withoutHash(p.url)
      ? "sent on from the address opened: signed in already"
      : null;
  if (why) {
    p.timer = setTimeout(() => {
      if (pending.get(tabId) === p && !p.finishing) finish(tabId, p, why);
    }, FINISH_SETTLE_MS);
    return;
  }
  p.timer = setTimeout(() => {
    if (pending.get(tabId) !== p || p.finishing) return;
    p.asking = true;
    api.action.setBadgeText({ tabId, text: "send" }).catch(() => {});
    record(
      `tab ${tabId} stays on the address opened: sign in there, or if it's signed in already, ` +
        `click the extension's button and "Signed in: send now"`,
    );
  }, SETTLE_MS);
}

function finish(tabId, p, why) {
  stopAsking(tabId, p);
  p.finishing = true;
  record(`tab ${tabId}: sign-in finished (${why}, ${Math.round((Date.now() - p.opened) / 1000)} s)`);
  // The page has settled, so the cookies have landed; a moment more for any
  // set by its scripts.
  setTimeout(async () => {
    await sendCookies(p.sites, p.storeId, p.id, p.dryRun);
    pending.delete(tabId);
    api.tabs.remove(tabId).catch(() => {});
  }, 300);
}

api.tabs.onUpdated.addListener((tabId, info, tab) => {
  const p = pending.get(tabId);
  if (!p) return;
  if (info.status === "loading") {
    p.loadingSeen = true;
    stopAsking(tabId, p);
  }
  if (info.status === "complete") check(tabId, tab);
});

api.tabs.onRemoved.addListener((tabId) => {
  const p = pending.get(tabId);
  if (p && !p.finishing) {
    stopAsking(tabId, p);
    pending.delete(tabId);
    failed(p.id, `the sign-in tab for ${p.sites.join(", ")} was closed before it finished`);
  }
});

function runQueued() {
  const job = queued;
  queued = null;
  if (!job) return;
  // Sending from a tab the extension opened for a sign-in finishes that.
  const p = job.tabId != null ? pending.get(job.tabId) : null;
  if (job.kind === "send" && p && !p.finishing) finish(job.tabId, p, "you sent it");
  else if (job.kind === "send") sendCookies(job.sites, job.storeId, null, job.dryRun);
  else openSignIn(job.url, job.sites, job.storeId, null, job.dryRun);
}

// Firefox may close the popup while it asks for the permission, so the
// background runs the request when the permission arrives, too.
api.permissions.onAdded.addListener(() => runQueued());

api.runtime.onMessage.addListener((m, _sender, reply) => {
  switch (m.cmd) {
    case "state":
      reply({
        connected: !!port,
        hello,
        lastError,
        events,
        pending: pending.size,
        asking: [...pending].filter(([, p]) => p.asking && !p.finishing).map(([id]) => id),
        backgroundUpSecs: Math.round((Date.now() - startedAt) / 1000),
      });
      return;
    case "queue":
      queued = m.job;
      reply({});
      return;
    case "run":
      runQueued();
      reply({});
      return;
    case "drop":
      queued = null;
      record("access not granted: nothing sent");
      reply({});
      return;
    case "sendnow": {
      const p = pending.get(m.tabId);
      if (p && !p.finishing) finish(m.tabId, p, "you said it's signed in");
      reply({});
      return;
    }
    case "connect":
      connect().then(() => reply({}));
      return true;
  }
});

api.runtime.onStartup.addListener(() => {});
api.runtime.onInstalled.addListener(() => {});

record(`background started (${typeof window === "undefined" ? "service worker" : "event page"})`);
connect();
