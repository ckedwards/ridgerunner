"use strict";

const api = globalThis.browser ?? globalThis.chrome;
const $ = (id) => document.getElementById(id);

async function init() {
  const [tab] = await api.tabs.query({ active: true, currentWindow: true });
  let s = await api.runtime.sendMessage({ cmd: "state", tabId: tab?.id });
  // The background tries once when it starts; if the helper wasn't
  // registered then, opening the popup tries again.
  if (!s.connected) {
    await api.runtime.sendMessage({ cmd: "connect" });
    s = await api.runtime.sendMessage({ cmd: "state", tabId: tab?.id });
  }
  const state = $("state");
  state.textContent = s.connected ? "· connected" : "· not connected";
  state.className = `state ${s.connected ? "ok" : "bad"}`;
  if (!s.connected && s.lastError) state.title = s.lastError;
  $("connect").hidden = s.connected;
  if (s.job) {
    $("job").hidden = false;
    $("job-sites").textContent = s.job.sites.join(", ");
    $("cancel").onclick = () => api.runtime.sendMessage({ cmd: "cancel", tabId: tab.id }).then(() => window.close());
    $("send").onclick = () => api.runtime.sendMessage({ cmd: "send", tabId: tab.id }).then(() => window.close());
    return;
  }
  $("idle").hidden = false;
  const { origins = [] } = await api.permissions.getAll();
  const shown = origins.map((o) => o.replace(/^\*:\/\/\*\./, "").replace(/\/\*$/, "")).filter((o) => o !== "*://*");
  $("sites").replaceChildren(
    ...(shown.length ? shown : ["none yet"]).map((o) => Object.assign(document.createElement("li"), { textContent: o })),
  );
}

init();
