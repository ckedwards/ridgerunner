// Ridgerunner's markdown page: highlights code, draws mermaid diagrams in the
// app's theme, follows links within the page, and takes the app's updates in
// place, so the scroll position is kept: the markdown (`ridgeShow`) and the
// theme (`ridgeTheme`).
(function () {
  "use strict";
  const theme = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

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
      theme: "base",
      themeVariables: {
        darkMode: theme("color-scheme") === "dark",
        background: theme("--bg"),
        primaryColor: theme("--subtle"),
        primaryTextColor: theme("--text"),
        primaryBorderColor: theme("--border"),
        lineColor: theme("--muted"),
        secondaryColor: theme("--bg"),
        tertiaryColor: theme("--bg"),
        fontFamily: '"Atkinson Hyperlegible Next", sans-serif',
      },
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

  window.ridgeTheme = function (css) {
    document.getElementById("ridge-theme").textContent = css;
    diagrams();
  };

  // Every other link opens a tab in the run (`<base target="_blank">`).
  document.addEventListener("click", (event) => {
    const link = event.target.closest('a[href^="#"]');
    if (!link) return;
    event.preventDefault();
    const target = document.getElementById(decodeURIComponent(link.getAttribute("href").slice(1)));
    if (target) target.scrollIntoView();
  });

  document.addEventListener("DOMContentLoaded", draw);
})();
