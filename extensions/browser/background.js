// The Ridgerunner extension's background: holds a native messaging port to
// its helper, which relays the app's requests, and carries out a cookie
// handoff: it tests whether this browser is signed in to the page the pane
// wanted and sends the site's cookies, opening a tab for the sign-in when it
// isn't. Chrome runs it as a service worker, Firefox as an event page; an
// open native port keeps either alive.

"use strict";

if (typeof importScripts === "function" && typeof appliesTo === "undefined") {
  importScripts("sites.js");
}

const api = globalThis.browser ?? globalThis.chrome;
const HOST = "ridgerunner";
const GROUP = { title: "Ridgerunner", color: "blue" };
const BADGE_COLOR = "#e8710a";
// How long a page on the site must stay, with no other page loading, before
// the sign-in is tested: "Redirecting…" pages move on within it.
const SETTLE_MS = 1500;

let port = null;
let hello = null;
let lastError = null;
// Handoffs the app asked for, by the helper's ID.
const jobs = new Map();
// The tab group the extension's tabs go in, while it lasts.
let group = null;

function record(text) {
  console.log(`[ridgerunner] ${text}`);
  if (port) port.postMessage({ type: "log", text });
}

// The browser's name, which the app shows: "Sign in through Firefox".
async function browserName() {
  if (api.runtime.getBrowserInfo) return (await api.runtime.getBrowserInfo()).name;
  const brands = (globalThis.navigator?.userAgentData?.brands ?? []).filter(
    (b) => !/not.a.brand/i.test(b.brand),
  );
  const b = brands.find((b) => b.brand !== "Chromium") ?? brands[0];
  return b?.brand ?? "Chromium";
}

async function connect() {
  if (port) return port;
  try {
    port = api.runtime.connectNative(HOST);
  } catch (e) {
    lastError = String(e?.message ?? e);
    return null;
  }
  lastError = null;
  port.onMessage.addListener(onHelperMessage);
  port.onDisconnect.addListener((p) => {
    lastError = p.error?.message ?? api.runtime.lastError?.message ?? "the helper exited";
    const wasUp = !!hello;
    port = null;
    hello = null;
    for (const job of [...jobs.values()]) end(job);
    // A helper that had answered and went away (killed, updated) comes back;
    // one that never started (not registered) isn't retried in a loop.
    if (wasUp) setTimeout(connect, 2000);
  });
  port.postMessage({ type: "hello", version: api.runtime.getManifest().version, browser: await browserName() });
  return port;
}

function onHelperMessage(m) {
  switch (m.type) {
    case "hello":
      hello = m;
      break;
    case "handoff":
      // Whatever goes wrong in it, Ridgerunner is told rather than left
      // waiting.
      start(m).catch((e) => {
        const job = jobs.get(m.id) ?? { id: m.id, tabId: null, timer: null, done: false };
        fail(job, String(e?.message ?? e), "other");
      });
      break;
    case "show":
      show(jobs.get(m.id));
      break;
    case "cancel": {
      const job = jobs.get(m.id);
      if (job) {
        record(`handoff ${job.id}: cancelled by Ridgerunner`);
        end(job);
      }
      break;
    }
  }
}

function tell(job, message) {
  port?.postMessage({ id: job.id, ...message });
}

function permitted(sites) {
  return api.permissions.contains({ origins: sites.flatMap(originsFor) });
}

async function cookiesFor(sites) {
  const found = new Map();
  for (const site of sites) {
    for (const c of await api.cookies.getAll({ domain: baseDomain(site) })) {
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

function pathOf(url) {
  try {
    return new URL(url).pathname.replace(/\/$/, "");
  } catch {
    return "";
  }
}

// Whether this browser is signed in to the page `check`, asked of the site
// itself: a fetch with the browser's cookies, following redirects, that ends
// on that page (or under it), on the site. A sign-in page of the site's own
// fails it, and so does the identity provider, which the extension can't
// fetch from. Where it ended is told in words, for the helper's log: the
// addresses visited stay in the browser.
async function signedIn(check, sites) {
  try {
    const res = await fetch(check, { credentials: "include", cache: "no-store", redirect: "follow" });
    const ok = res.ok && onSite(hostOf(res.url), sites) && pathOf(res.url).startsWith(pathOf(check));
    const where = onSite(hostOf(res.url), sites) ? (ok ? "the page" : "another page of the site") : "another site";
    return { ok, end: `${where} (${res.status})` };
  } catch {
    return { ok: false, end: "a site the extension can't reach: the identity provider, most likely" };
  }
}

async function start(m) {
  const sites = (m.sites ?? []).map((s) => s.toLowerCase());
  const job = { id: m.id, url: m.url, check: m.check ?? m.url, sites, tabId: null, timer: null, done: false };
  if (!sites.length) return fail(job, `${m.url} has no site`, "other");
  jobs.set(job.id, job);
  record(`handoff ${job.id} for ${sites.join(", ")}`);
  if (!(await permitted(sites))) {
    // A browser asks for a site only after a click: the extension's own page
    // asks, in the tab the sign-in would go on in.
    await openTab(job, api.runtime.getURL(`allow.html?id=${job.id}`));
    tell(job, { type: "progress", stage: "access" });
    return;
  }
  return test(job);
}

async function test(job) {
  const first = await signedIn(job.check, job.sites);
  if (job.done) return;
  if (first.ok) {
    record(`handoff ${job.id}: signed in already, sending`);
    return finish(job);
  }
  record(`handoff ${job.id}: not signed in (goes to ${first.end}): opening the sign-in`);
  if (job.tabId != null) await api.tabs.update(job.tabId, { url: job.url });
  else await openTab(job, job.url);
  job.signingIn = true;
  tell(job, { type: "progress", stage: "tab" });
}

// Opens a tab for the job in the Ridgerunner group, in front.
async function openTab(job, url) {
  const win = await api.windows.getLastFocused({ windowTypes: ["normal"] }).catch(() => null);
  const options = { url, active: true };
  if (win?.id != null) options.windowId = win.id;
  const tab = await api.tabs.create(options);
  job.tabId = tab.id;
  await groupTab(tab);
  api.windows.update(tab.windowId, { focused: true }).catch(() => {});
  badge();
}

async function groupTab(tab) {
  if (!api.tabs.group || !api.tabGroups) return;
  try {
    const still = group && group.windowId === tab.windowId && (await api.tabGroups.get(group.id).catch(() => null));
    if (still) {
      await api.tabs.group({ groupId: group.id, tabIds: [tab.id] });
      return;
    }
    const id = await api.tabs.group({ tabIds: [tab.id], createProperties: { windowId: tab.windowId } });
    await api.tabGroups.update(id, GROUP);
    group = { id, windowId: tab.windowId };
  } catch (e) {
    record(`couldn't group the tab: ${e?.message ?? e}`);
  }
}

function badge() {
  const n = [...jobs.values()].filter((j) => j.tabId != null).length;
  api.action.setBadgeText({ text: n ? String(n) : "" });
  api.action.setBadgeBackgroundColor?.({ color: BADGE_COLOR });
}

function show(job) {
  if (job?.tabId == null) return;
  api.tabs
    .update(job.tabId, { active: true })
    .then((tab) => api.windows.update(tab.windowId, { focused: true }))
    .catch(() => {});
}

// Ends the job, closing its tab, and says nothing more of it.
function end(job) {
  job.done = true;
  clearTimeout(job.timer);
  jobs.delete(job.id);
  if (job.tabId != null) api.tabs.remove(job.tabId).catch(() => {});
  badge();
}

function fail(job, error, reason) {
  record(`handoff ${job.id}: ${error}`);
  tell(job, { type: "failed", reason, error });
  end(job);
}

async function finish(job) {
  if (job.done) return;
  job.done = true;
  const cookies = await cookiesFor(job.sites);
  if (!cookies.length) {
    job.done = false;
    return fail(job, `this browser has no cookies for ${job.sites.join(", ")}`, "other");
  }
  record(`handoff ${job.id}: sending ${cookies.length} cookies (${cookies.map((c) => c.name).join(", ")})`);
  tell(job, { type: "cookies", cookies });
  end(job);
}

api.tabs.onUpdated.addListener((tabId, info, tab) => {
  const job = [...jobs.values()].find((j) => j.tabId === tabId);
  if (!job?.signingIn || job.done) return;
  if (info.status === "loading") clearTimeout(job.timer);
  if (info.status !== "complete" || !onSite(hostOf(tab.url ?? ""), job.sites)) return;
  clearTimeout(job.timer);
  job.timer = setTimeout(async () => {
    if (job.done) return;
    const t = await signedIn(job.check, job.sites);
    if (t.ok) finish(job);
    else record(`handoff ${job.id}: not yet: goes to ${t.end}`);
  }, SETTLE_MS);
});

api.tabs.onRemoved.addListener((tabId) => {
  const job = [...jobs.values()].find((j) => j.tabId === tabId);
  if (!job || job.done) return;
  job.tabId = null;
  fail(job, "the sign-in tab was closed before it finished", "closed");
});

api.runtime.onMessage.addListener((m, sender, reply) => {
  const byTab = (tabId) => [...jobs.values()].find((j) => j.tabId === tabId);
  switch (m.cmd) {
    case "state": {
      const job = byTab(m.tabId);
      reply({
        connected: !!port && !!hello,
        lastError,
        job: job ? { id: job.id, sites: job.sites, signingIn: !!job.signingIn } : null,
      });
      return;
    }
    case "job": {
      const job = jobs.get(m.id);
      reply(job ? { sites: job.sites } : null);
      return;
    }
    // From the access page: the user allowed the site, or didn't.
    case "allowed": {
      const job = jobs.get(m.id);
      if (job && !job.done) test(job);
      reply({});
      return;
    }
    case "denied": {
      const job = jobs.get(m.id);
      if (job && !job.done) fail(job, `access to ${job.sites.join(", ")} wasn't allowed`, "access");
      reply({});
      return;
    }
    // From the popup, on the job's tab.
    case "cancel": {
      const job = byTab(m.tabId);
      if (job) {
        tell(job, { type: "failed", reason: "cancelled", error: "cancelled in the browser" });
        end(job);
      }
      reply({});
      return;
    }
    case "send": {
      const job = byTab(m.tabId);
      if (job) finish(job);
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
connect();
