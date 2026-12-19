// Ridgerunner's markdown page: highlights code, draws mermaid diagrams in the
// app's color scheme, follows links within the page, and takes the app's
// updates in place (`ridgeShow`), so the scroll position is kept.
(function () {
  "use strict";
  const dark = matchMedia("(prefers-color-scheme: dark)");

  function diagrams() {
    if (!window.mermaid) return;
    const blocks = document.querySelectorAll("pre.mermaid");
    blocks.forEach((block) => {
      // Drawing replaces the source, so it's kept to draw again.
      if (block.dataset.source === undefined) block.dataset.source = block.textContent;
      block.textContent = block.dataset.source;
      block.removeAttribute("data-processed");
    });
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      theme: dark.matches ? "dark" : "default",
    });
    mermaid.run({ nodes: blocks }).catch(() => {});
  }

  function draw() {
    if (window.hljs) {
      document.querySelectorAll('pre > code[class*="language-"]').forEach((code) => {
        hljs.highlightElement(code);
      });
    }
    diagrams();
  }

  window.ridgeShow = function (html) {
    document.getElementById("md").innerHTML = html;
    draw();
  };

  // Every other link opens a tab in the run (`<base target="_blank">`).
  document.addEventListener("click", (event) => {
    const link = event.target.closest('a[href^="#"]');
    if (!link) return;
    event.preventDefault();
    const target = document.getElementById(decodeURIComponent(link.getAttribute("href").slice(1)));
    if (target) target.scrollIntoView();
  });

  dark.addEventListener("change", diagrams);
  document.addEventListener("DOMContentLoaded", draw);
})();
