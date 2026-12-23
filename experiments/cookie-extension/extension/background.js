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

// How long a page on the site must stay, with no other page starting to load,
// before the extension tests the sign-in: "Redirecting…" pages move on
// within it.
const SETTLE_MS = 1500;

function pathOf(url) {
  try {
    return new URL(url).pathname.replace(/\/$/, "");
  } catch {
    return "";
  }
}

function shown(url) {
  try {
    const u = new URL(url);
    return u.origin + u.pathname;
  } catch {
    return url;
  }
}

// Whether the browser is signed in to the page `check`, asked of the site
// itself: the extension fetches the page with the browser's cookies,
// following redirects. Signed in if it ends on that page (or under it), on
// the site. Not signed in if it ends on a sign-in page of the site's own
// (GitHub's /orgs/<org>/sso?return_to=…), or goes to the identity provider,
// which the extension can't fetch from, so the fetch fails.
async function signedIn(check, sites) {
  try {
    const res = await fetch(check, { credentials: "include", cache: "no-store", redirect: "follow" });
    const ok = res.ok && onSite(hostOf(res.url), sites) && pathOf(res.url).startsWith(pathOf(check));
    return { ok, end: `${shown(res.url)} (${res.status})` };
  } catch {
    return { ok: false, end: "a site the extension can't reach: the identity provider, most likely" };
  }
}

// Gets the pane signed in to `check`, a page of the site. If the browser is
// signed in already, it sends the cookies with no tab. Otherwise it opens
// `url`, the site's sign-in start (or `check` itself), and tests `check` each
// time a page on the site settles: "Continue", "Redirecting…" and the
// identity provider's pages fail the test, so nothing is sent early. When
// the test passes, it sends and closes the tab.
async function handOff(url, check, sites, storeId, id, dryRun) {
  const first = await signedIn(check, sites);
  if (first.ok) {
    record(`signed in already (${first.end}): sending without a tab`);
    return sendCookies(sites, storeId, id, dryRun);
  }
  record(`not signed in (${shown(check)} goes to ${first.end}): opening the sign-in`);
  const options = { url, active: true };
  if (storeId && api.runtime.getBrowserInfo) options.cookieStoreId = storeId;
  const tab = await api.tabs.create(options);
  pending.set(tab.id, {
    id,
    sites,
    check,
    storeId: storeId ?? tab.cookieStoreId ?? null,
    dryRun,
    lastEnd: first.end,
    timer: null,
    finishing: false,
    opened: Date.now(),
  });
  record(`opened ${shown(url)} in tab ${tab.id}; testing ${shown(check)} as pages settle`);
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
  handOff(m.url, m.check ?? m.url, sites, null, m.id, m.dry_run);
}

function check(tabId, tab) {
  const p = pending.get(tabId);
  if (!p || p.finishing) return;
  clearTimeout(p.timer);
  if (!onSite(hostOf(tab.url ?? ""), p.sites)) return;
  p.timer = setTimeout(async () => {
    if (pending.get(tabId) !== p || p.finishing) return;
    const t = await signedIn(p.check, p.sites);
    if (pending.get(tabId) !== p || p.finishing) return;
    if (t.ok) return finish(tabId, p, `${shown(p.check)} answers: ${t.end}`);
    if (t.end !== p.lastEnd) record(`not yet: ${shown(p.check)} goes to ${t.end}`);
    p.lastEnd = t.end;
  }, SETTLE_MS);
}

function finish(tabId, p, why) {
  clearTimeout(p.timer);
  p.finishing = true;
  record(`tab ${tabId}: signed in (${why}, ${Math.round((Date.now() - p.opened) / 1000)} s)`);
  sendCookies(p.sites, p.storeId, p.id, p.dryRun).finally(() => {
    pending.delete(tabId);
    api.tabs.remove(tabId).catch(() => {});
  });
}

api.tabs.onUpdated.addListener((tabId, info, tab) => {
  const p = pending.get(tabId);
  if (!p) return;
  if (info.status === "loading") clearTimeout(p.timer);
  if (info.status === "complete") check(tabId, tab);
});

api.tabs.onRemoved.addListener((tabId) => {
  const p = pending.get(tabId);
  if (p && !p.finishing) {
    clearTimeout(p.timer);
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
  else handOff(job.url, job.check ?? job.url, job.sites, job.storeId, null, job.dryRun);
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
    case "connect":
      connect().then(() => reply({}));
      return true;
  }
});

api.runtime.onStartup.addListener(() => {});
api.runtime.onInstalled.addListener(() => {});

record(`background started (${typeof window === "undefined" ? "service worker" : "event page"})`);
connect();
