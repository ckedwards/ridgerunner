"use strict";

const api = globalThis.browser ?? globalThis.chrome;
const $ = (id) => document.getElementById(id);
let tab = null;
let host = null;

function job(kind) {
  const sites = [host];
  return {
    kind,
    sites,
    url: $("url").value,
    tabId: tab?.id ?? null,
    storeId: tab?.cookieStoreId ?? null,
    dryRun: $("dry").checked,
  };
}

// The permission request must happen in the click itself (Firefox drops the
// user gesture after an await), so the job goes to the background first and
// runs once access is granted.
function start(kind) {
  const j = job(kind);
  if (kind === "signin") {
    const h = hostOf(j.url);
    if (!h) return;
    j.sites = [h];
  }
  api.runtime.sendMessage({ cmd: "queue", job: j });
  api.permissions
    .request({ origins: j.sites.flatMap(originsFor) })
    .then((granted) => api.runtime.sendMessage({ cmd: granted ? "run" : "drop" }))
    .catch((e) => ($("helper").textContent = String(e.message ?? e)));
}

async function refresh() {
  const s = await api.runtime.sendMessage({ cmd: "state" });
  const h = $("helper");
  if (s.connected && s.hello) {
    h.className = "muted";
    h.textContent = `Helper connected (pid ${s.hello.pid}). Pane profile: ${s.hello.pane_profile}. Background up ${s.backgroundUpSecs} s.`;
  } else if (s.connected) {
    h.className = "muted";
    h.textContent = "Connecting to the helper…";
  } else {
    h.className = "bad";
    h.textContent = `Helper not connected: ${s.lastError ?? "not started"}. `;
    const b = document.createElement("button");
    b.textContent = "Connect";
    b.onclick = () => api.runtime.sendMessage({ cmd: "connect" });
    h.append(b);
  }
  const waiting = tab && s.asking?.includes(tab.id);
  $("asking").hidden = !waiting;
  const list = $("events");
  list.replaceChildren(
    ...s.events.map((e) => {
      const li = document.createElement("li");
      li.textContent = `${new Date(e.t).toLocaleTimeString()} ${e.text}`;
      return li;
    }),
  );
  list.scrollTop = list.scrollHeight;
}

async function init() {
  [tab] = await api.tabs.query({ active: true, currentWindow: true });
  host = hostOf(tab?.url ?? "");
  $("site").textContent = host ?? "(not a web page)";
  if (tab?.cookieStoreId && tab.cookieStoreId !== "firefox-default") {
    $("store").textContent = `(container ${tab.cookieStoreId})`;
  }
  $("send").disabled = !host;
  $("url").value = host ? `https://${host}/` : "";
  $("send").onclick = () => start("send");
  $("signin").onclick = () => start("signin");
  $("sendnow").onclick = () => api.runtime.sendMessage({ cmd: "sendnow", tabId: tab.id });
  const { heartbeat } = await api.storage.local.get("heartbeat");
  $("heartbeat").checked = !!heartbeat;
  $("heartbeat").onchange = async (e) => {
    await api.storage.local.set({ heartbeat: e.target.checked });
    // A new hello carries it: the helper starts again.
    api.runtime.reload();
  };
  // The background tries once when it starts. If the helper wasn't
  // installed then, opening the popup tries again.
  const s = await api.runtime.sendMessage({ cmd: "state" });
  if (!s.connected) await api.runtime.sendMessage({ cmd: "connect" });
  refresh();
  setInterval(refresh, 700);
}

init();
