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
  const names = cookies.map((c) => c.name);
  const session = sites.flatMap(sessionCookieNames).filter((n) => names.includes(n));
  record(
    `read ${cookies.length} cookies for ${sites.join(", ")} (${
      session.length ? `session: ${session.join(", ")}` : "no session cookie"
    }; HttpOnly: ${cookies.filter((c) => c.httpOnly).length})`,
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

// Opens `url` in a tab and hands the site off once the sign-in there has
// finished: the tab has finished loading a page on the site, and the site's
// session cookie is there. Pages before it (GitHub's "Continue" page, Entra's)
// are waited through. For a site whose session cookie isn't known, the tab
// coming back to the site after a page elsewhere is taken instead.
async function openSignIn(url, sites, storeId, id, dryRun) {
  // The session cookies as they are before the sign-in: one whose value
  // changes says the sign-in happened. (GitHub renews user_session as it's
  // used, with the same value, so a set alone says nothing.)
  const names = sites.flatMap(sessionCookieNames);
  const before = new Map(
    (await cookiesFor(sites, storeId)).filter((c) => names.includes(c.name)).map((c) => [c.name, c.value]),
  );
  const options = { url, active: true };
  if (storeId && api.runtime.getBrowserInfo) options.cookieStoreId = storeId;
  const tab = await api.tabs.create(options);
  pending.set(tab.id, {
    id,
    sites,
    url,
    before,
    storeId: storeId ?? tab.cookieStoreId ?? null,
    dryRun,
    seenOnSite: false,
    leftSite: false,
    waitingSaid: false,
    finishing: false,
    opened: Date.now(),
  });
  record(
    `opened ${url} in tab ${tab.id}; waiting for the sign-in to finish (${
      before.size ? `${[...before.keys()].join(", ")} there already` : "no session cookie yet"
    })`,
  );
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

function withoutHash(url) {
  return url.split("#")[0].replace(/\/$/, "");
}

async function check(tabId, tab) {
  const p = pending.get(tabId);
  if (!p || p.finishing || tab.status !== "complete") return;
  const host = hostOf(tab.url ?? "");
  if (!onSite(host, p.sites)) {
    // A page elsewhere: Entra's, most likely, whose URL is hidden without
    // access to it. Before the tab has been on the site it's the new tab's
    // blank page, which doesn't count.
    if (p.seenOnSite && !p.leftSite) {
      record(`tab ${tabId} left the site (${host ?? "a page it can't see"})`);
      p.leftSite = true;
    }
    return;
  }
  p.seenOnSite = true;
  const names = p.sites.flatMap(sessionCookieNames);
  // Whether the site sent the tab on from the address opened, as GitHub's
  // /sso does when the enterprise's sign-in is still good. A page that shows
  // itself there (GitHub's "Continue") is one to click through.
  const moved = !!tab.url && withoutHash(tab.url) !== withoutHash(p.url);
  const signInPage = !!tab.url && isSignInPage(tab.url);
  let why = null;
  let have = false;
  if (names.length) {
    const cookies = (await cookiesFor(p.sites, p.storeId)).filter((c) => names.includes(c.name));
    have = cookies.length > 0;
    const changed = cookies.some((c) => p.before.get(c.name) !== c.value);
    if (have && !signInPage) {
      why = changed
        ? "new session cookie"
        : p.leftSite
          ? "back on the site"
          : moved
            ? "already signed in"
            : null;
    }
  } else if (p.leftSite && !signInPage) {
    why = "back on the site";
  }
  if (!why) {
    if (!p.waitingSaid) {
      const where = signInPage ? "a sign-in page" : have ? "the site, nothing signed in yet" : "the site, no session cookie";
      record(`tab ${tabId} is on ${where} (${withoutHash(tab.url ?? "")}): waiting for the sign-in`);
      p.waitingSaid = true;
    }
    return;
  }
  if (!why) return;
  p.finishing = true;
  record(`tab ${tabId}: sign-in finished (${why}, ${Math.round((Date.now() - p.opened) / 1000)} s)`);
  // Let the last Set-Cookie headers of the redirect chain land.
  setTimeout(async () => {
    await sendCookies(p.sites, p.storeId, p.id, p.dryRun);
    pending.delete(tabId);
    api.tabs.remove(tabId).catch(() => {});
  }, 1000);
}

api.tabs.onUpdated.addListener((tabId, info, tab) => {
  if (pending.has(tabId) && info.status === "complete") check(tabId, tab);
});

api.tabs.onRemoved.addListener((tabId) => {
  const p = pending.get(tabId);
  if (p && !p.finishing) {
    pending.delete(tabId);
    failed(p.id, `the sign-in tab for ${p.sites.join(", ")} was closed before it finished`);
  }
});

api.cookies.onChanged.addListener(({ removed, cookie }) => {
  if (removed) return;
  for (const [tabId, p] of pending) {
    if (p.storeId && cookie.storeId !== p.storeId) continue;
    const site = p.sites.find((s) => appliesTo(cookie, s));
    if (!site || !sessionCookieNames(site).includes(cookie.name)) continue;
    api.tabs.get(tabId).then((tab) => check(tabId, tab), () => {});
  }
});

function runQueued() {
  const job = queued;
  queued = null;
  if (!job) return;
  if (job.kind === "send") sendCookies(job.sites, job.storeId, null, job.dryRun);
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
