"use strict";

const api = globalThis.browser ?? globalThis.chrome;
const id = Number(new URLSearchParams(location.search).get("id"));

async function init() {
  const job = await api.runtime.sendMessage({ cmd: "job", id });
  if (!job) {
    document.querySelector("main").textContent = "This request has ended. You can close the tab.";
    return;
  }
  for (const s of document.querySelectorAll(".site")) s.textContent = job.sites.join(", ");
  document.getElementById("allow").onclick = () => {
    // In the click itself: Firefox drops the user's gesture after an await.
    api.permissions
      .request({ origins: job.sites.flatMap(originsFor) })
      .then((granted) => api.runtime.sendMessage({ cmd: granted ? "allowed" : "denied", id }));
  };
  document.getElementById("deny").onclick = () => api.runtime.sendMessage({ cmd: "denied", id });
}

init();
