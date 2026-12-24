// What the browser shows, through its DevTools port: `node tabs.mjs <port>`
// prints each page tab's address and, from the extension's service worker,
// the titles of its tab groups and its badge.
const port = process.argv[2];
const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
for (const t of targets.filter((t) => t.type === "page")) console.log(`tab ${t.url}`);
const worker = targets.find((t) => t.type === "service_worker" && t.url === "chrome-extension://obdlgalnlhhdbpfffphpdagodnobofnp/background.js");
if (!worker) {
  console.log("no service worker");
  process.exit(0);
}
const ws = new WebSocket(worker.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { awaitPromise: true, returnByValue: true, expression:
  `Promise.all([chrome.tabGroups.query({}), chrome.action.getBadgeText({})]).then(([g, b]) => ({ groups: g.map((x) => x.title + ":" + x.color), badge: b }))` } }));
const r = await new Promise((res) => (ws.onmessage = (e) => { const m = JSON.parse(e.data); if (m.id === 1) res(m); }));
if (r.result?.exceptionDetails) console.log(`error in ${worker.url}: ${r.result.exceptionDetails.exception?.description}`);
const v = r.result?.result?.value ?? {};
console.log(`groups ${(v.groups ?? []).join(" ") || "none"}`);
console.log(`badge ${v.badge || "none"}`);
process.exit(0);
