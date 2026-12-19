// Fills in index.html: the marks, the themes and their mock windows, the color
// tables and the specimens. The text that isn't generated is in index.html.

(function () {
  const THEMES = globalThis.RRThemes;
  const BRAND = globalThis.RRBrand;
  const M = globalThis.RRMarks;
  const $ = (id) => document.getElementById(id);
  const W = globalThis.RRWordmarks.mono;
  const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");

  const FIELDS = ["bg", "chrome", "raised", "hover", "border", "text", "bright", "muted", "faint", "accent", "working", "input", "done", "idle", "error"];
  const USES = {
    bg: "behind terminals, files",
    chrome: "title bar, strips",
    raised: "selected tab",
    hover: "hovered row",
    border: "lines",
    text: "text",
    bright: "headings, selected",
    muted: "secondary text",
    faint: "line numbers",
    accent: "where you are",
    working: "run: working",
    input: "run: needs you",
    done: "run: done",
    idle: "run: idle",
    error: "errors",
  };
  // The changes view's, which themes.js works out from the others.
  const CHANGES = ["added", "modified", "deleted", "renamed", "folder", "select"];
  const CHANGE_USES = {
    added: "A, and a diff's +",
    modified: "M",
    deleted: "D, and a diff's −",
    renamed: "R",
    folder: "a folder with changes",
    select: "the selected row",
  };

  function applyTheme(t, el) {
    for (const k of [...FIELDS, ...CHANGES]) el.style.setProperty(`--${k}`, t[k]);
    el.style.setProperty("--tint", `${t.tint * 100}%`);
    t.ansi.forEach((c, i) => el.style.setProperty(`--a${i}`, c));
    el.style.colorScheme = t.dark ? "dark" : "light";
  }

  // A wide view of ridges, in whatever the theme's accent is.
  function scene(seed, W = 1600, H = 300) {
    let body = "";
    for (let i = 0; i < 6; i++) {
      const base = H * (0.2 + 0.135 * i);
      const tilt = (i % 2 ? 1 : -1) * H * 0.11;
      const amp = H * (0.05 + 0.012 * i);
      const pts = [];
      for (let x = -40; x <= W + 40; x += W / 26) {
        const u = x / W;
        pts.push([x, base + tilt * (u - 0.5) + amp * (0.6 * Math.sin(2 * Math.PI * u * (1.6 + 0.5 * i) + seed + i * 1.9) + 0.4 * Math.sin(2 * Math.PI * u * (3.1 + 0.7 * i) + seed * 2 + i * 0.7))]);
      }
      body += `<path d="${M.smooth(pts)}V${H + 20}H-40Z" fill="var(--ridge-${i + 1})"/>`;
    }
    return `<svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMax slice">${body}</svg>`;
  }

  // ------------------------------------------------------------ the mock window

  const line = (cls, n, html) => `<span class="l ${cls}"><i>${n}</i>${html}</span>`;
  const hex = (c) => `<span class="n">0x${c.slice(1)}</span>`;

  function mock(t) {
    const code = [
      line("hunk", "", "crates/app/src/theme.rs · impl Theme"),
      line("", 54, `    <span class="k">pub fn</span> <span class="f">${t.id.replace(/-/g, "_")}</span>() -> <span class="t">Self</span> {`),
      line("", 55, `        <span class="t">Self</span> {`),
      line("", 56, `            dark: <span class="n">${t.dark}</span>,`),
      line("del", 57, `-           bg: <span class="f">c</span>(<span class="n">0x${t.dark ? "16181c" : "ffffff"}</span>),`),
      line("del", 58, `-           chrome: <span class="f">c</span>(<span class="n">0x${t.dark ? "111317" : "f3f4f6"}</span>),`),
      line("add", 57, `+           bg: <span class="f">c</span>(${hex(t.bg)}),`),
      line("add", 58, `+           chrome: <span class="f">c</span>(${hex(t.chrome)}),`),
      line("", 59, `            raised: <span class="f">c</span>(${hex(t.raised)}),`),
      line("", 60, `            text: <span class="f">c</span>(${hex(t.text)}),`),
      line("del", 61, `-           accent: <span class="f">c</span>(<span class="n">0x${t.dark ? "5b9cff" : "2f6fdb"}</span>),`),
      line("add", 61, `+           accent: <span class="f">c</span>(${hex(t.accent)}), <span class="c">// ${esc(t.from.toLowerCase())}</span>`),
      line("", 62, `            <span class="c">// Run states, as small still dots.</span>`),
      line("", 63, `            working: <span class="f">c</span>(${hex(t.working)}),`),
      line("hunk", "", "crates/app/src/window.rs · fn run_strip"),
      line("", 118, `    <span class="k">for</span> run <span class="k">in</span> &amp;workspace.runs {`),
      line("", 119, `        <span class="k">let</span> dot = <span class="k">match</span> run.state {`),
      line("add", 120, `+           <span class="t">State</span>::NeedsYou =&gt; theme.input,`),
      line("", 121, `            <span class="t">State</span>::Working =&gt; theme.working,`),
      line("", 122, `            <span class="t">State</span>::Done =&gt; theme.done,`),
      line("", 123, `            <span class="t">State</span>::Idle =&gt; theme.idle,`),
      line("", 124, `        };`),
      line("", 125, `        strip = strip.<span class="f">child</span>(<span class="f">run_chip</span>(run, dot, <span class="s">"branch"</span>));`),
    ].join("");

    const term =
      `<span class="hi">›</span> the run strip is too loud, calm it down\n\n` +
      `<span class="a4">●</span> Read crates/app/src/window.rs\n` +
      `<span class="a4">●</span> Edit crates/app/src/theme.rs\n  <span class="a2">+12</span> <span class="a1">−4</span>\n` +
      `<span class="a4">●</span> Run cargo test --workspace\n  <span class="a2">test result: ok.</span> 42 passed\n\n` +
      `The dots are still now, and only\n<span class="a3">needs you</span> stands out.\n\n` +
      `<span class="a5">?</span> Push and open a pull request?\n  <span class="hi">❯ yes</span>   <span class="a8">no</span>\n\n` +
      `<span class="hi">›</span> <span class="cur"></span>`;

    return (
      `<div class="app">` +
      `<div class="title"><span class="logo">${M.mark()}</span>` +
      `<span class="ws">overview</span>` +
      `<span class="ws on">ridgerunner</span>` +
      `<span class="ws">api · devbox <span class="n">2</span></span>` +
      `<span class="ws">docs <span class="dot" style="background:var(--done)"></span></span>` +
      `<span class="need">2 need you ›</span></div>` +
      `<div class="runs">` +
      `<span class="run on"><span class="dot" style="background:var(--working)"></span>feat/app-skeleton</span>` +
      `<span class="run needs"><span class="dot" style="background:var(--input);box-shadow:0 0 0 3px color-mix(in oklab, var(--input) 28%, transparent)"></span>fix/ssh-reconnect</span>` +
      `<span class="run"><span class="dot" style="background:var(--done)"></span>docs/themes</span>` +
      `<span class="run"><span class="dot" style="background:var(--idle)"></span>spike/diff-tree</span>` +
      `</div>` +
      `<div class="body"><div class="main">` +
      `<div class="tabs"><span class="tab on">changes</span><span class="tab">shell</span><span class="tab">README.md</span><span class="tab">PR #42</span><span class="tab">+</span></div>` +
      `<div class="panes"><div class="tree">` +
      `<div class="d">▾ crates/app/src</div>` +
      `<div class="on"><s style="color:var(--modified)">M</s>theme.rs</div>` +
      `<div><s style="color:var(--modified)">M</s>window.rs</div>` +
      `<div><s style="color:var(--added)">A</s>icon.rs</div>` +
      `<div><s style="color:var(--deleted)">D</s>palette.rs</div>` +
      `<div><s style="color:var(--renamed)">R</s>colors.rs</div>` +
      `<div class="d" style="color:var(--folder)">▸ crates/term</div><div class="d">▸ docs</div>` +
      `</div><pre class="code">${code}</pre></div></div>` +
      `<div class="agent"><div class="agent-head"><span>agent</span><span>⇥</span></div><pre class="term">${term}</pre></div>` +
      `</div></div>`
    );
  }

  // The mock is drawn at 960 wide and scaled to whatever holds it.
  const scaler = new ResizeObserver((entries) => {
    for (const e of entries) e.target.firstElementChild.style.transform = `scale(${e.contentRect.width / 960})`;
  });
  function scaled(t) {
    const el = document.createElement("div");
    el.className = "scaled themed";
    applyTheme(t, el);
    el.innerHTML = mock(t);
    scaler.observe(el);
    return el;
  }

  // ------------------------------------------------------------------- themes

  // Starts in the dark or the light theme, as the system asks; index.html?theme=roan starts in that one.
  const asked = new URLSearchParams(location.search).get("theme");
  let current = THEMES.find((t) => t.id === asked) || THEMES.find((t) => t.id === (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark"));

  function rust(t) {
    const h = (c) => `0x${c.slice(1)}`;
    const rows = [t.ansi.slice(0, 8), t.ansi.slice(8)].map((r) => "                    " + r.map(h).join(", ") + ",").join("\n");
    return (
      `    /// ${t.name}: ${t.from.toLowerCase()}.\n    pub fn ${t.id.replace(/-/g, "_")}() -> Self {\n        Self {\n            dark: ${t.dark},\n` +
      [...FIELDS, ...CHANGES.slice(0, 5)].map((k) => `            ${k}: c(${h(t[k])}),`).join("\n") +
      `\n            added_bg: c(${h(t.added)}).opacity(${t.tint}),\n            deleted_bg: c(${h(t.deleted)}).opacity(${t.tint}),\n            select: c(${h(t.select)}),` +
      `\n            terminal: Colors {\n                foreground: rgb8(${h(t.text)}),\n                background: rgb8(${h(t.bg)}),\n                cursor: rgb8(${h(t.text)}),\n                ansi: ansi([\n${rows}\n                ]),\n                dark: ${t.dark},\n            },\n        }\n    }\n`
    );
  }

  function toast(msg) {
    let el = document.querySelector(".toast");
    if (!el) document.body.append((el = Object.assign(document.createElement("div"), { className: "toast" })));
    el.textContent = msg;
    el.classList.add("show");
    clearTimeout(toast.t);
    toast.t = setTimeout(() => el.classList.remove("show"), 1600);
  }
  async function copy(text, what) {
    try {
      await navigator.clipboard.writeText(text);
      toast(`Copied ${what}`);
    } catch {
      toast("Couldn't copy from this page");
    }
  }

  function showCurrent() {
    applyTheme(current, document.body);
    for (const b of document.querySelectorAll("[data-theme]")) b.setAttribute("aria-pressed", String(b.dataset.theme === current.id));
    $("current-name").textContent = current.name;
    $("current-from").textContent = `${current.from}. ${current.note}`;
    const big = $("big-mock");
    big.replaceChildren(scaled(current));
    const token = (uses) => (k) => `<button class="token" type="button" data-copy="${current[k]}" title="Copy ${current[k]}"><i style="background:${current[k]}"></i><span><b>${k}</b>${current[k]}<br>${uses[k]}</span></button>`;
    $("tokens").innerHTML = FIELDS.map(token(USES)).join("");
    $("change-tokens").innerHTML = CHANGES.map(token(CHANGE_USES)).join("");
    const names = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
    $("ansi").innerHTML = current.ansi.map((c, i) => `<div><i style="background:${c}"></i><span style="color:${i % 8 === 0 || (i === 15 && !current.dark) ? "var(--muted)" : c}">${i < 8 ? names[i] : "bright"}</span></div>`).join("");
  }

  function pick(id) {
    current = THEMES.find((t) => t.id === id);
    showCurrent();
  }

  function buildThemes() {
    const pairs = [...new Set(THEMES.map((t) => t.pair))];
    $("chips").innerHTML = pairs
      .map((p) => `<span class="pair">${THEMES.filter((t) => t.pair === p).map((t) => `<button class="chip" type="button" data-theme="${t.id}" style="--c1:${t.bg};--c2:${t.accent}"><i></i>${t.name}</button>`).join("")}</span>`)
      .join("");

    const grid = $("theme-grid");
    for (const t of THEMES) {
      const card = document.createElement("button");
      card.type = "button";
      card.className = "theme-card themed";
      card.dataset.theme = t.id;
      applyTheme(t, card);
      const meta = document.createElement("div");
      meta.className = "meta";
      meta.innerHTML = `<b>${t.name}</b><small>${t.from}</small><span class="strip">${["accent", "working", "input", "done", "error", ...[4, 5, 6].map((i) => i)].map((k) => `<i style="background:${typeof k === "number" ? t.ansi[k] : t[k]}"></i>`).join("")}</span>`;
      card.append(scaled(t), meta);
      grid.append(card);
    }
    document.addEventListener("click", (e) => {
      const themed = e.target.closest("[data-theme]");
      if (themed) pick(themed.dataset.theme);
      const token = e.target.closest("[data-copy]");
      if (token) copy(token.dataset.copy, token.dataset.copy);
    });
    $("copy-rust").addEventListener("click", () => copy(rust(current), `${current.name} as Rust`));
  }

  // -------------------------------------------------------------------- parts

  function buildParts() {
    $("parts-list").innerHTML =
      `<div class="part"><h3>Run states</h3><p>Small, still dots. Only one of them is allowed to be loud.</p><div class="demo states">` +
      `<div><span class="dot" style="background:var(--input);box-shadow:0 0 0 3px color-mix(in oklab, var(--input) 28%, transparent)"></span>fix/ssh-reconnect<em>needs you</em></div>` +
      `<div><span class="dot" style="background:var(--working)"></span>feat/app-skeleton<em>working</em></div>` +
      `<div><span class="dot" style="background:var(--done)"></span>docs/themes<em>done, until you look</em></div>` +
      `<div><span class="dot" style="background:var(--idle)"></span>spike/diff-tree<em>idle</em></div></div></div>` +
      `<div class="part"><h3>The cursor is a blaze</h3><p>Blaze orange in the wordmark and wherever the app shows a prompt of its own. In a terminal the cursor stays the theme's, because the terminal is yours.</p><div class="demo term-demo"><span style="color:var(--muted)">$</span> ridgerunner ssh:devbox:/srv/api <span class="cur blaze"></span></div></div>` +
      `<div class="part"><h3>Layers, where there's nothing</h3><p>The ridges, mixed from the theme's own accent and background, for an empty overview.</p><div class="demo scene">${scene(0.7, 600, 120)}<span>No runs yet</span></div></div>` +
      `<div class="part"><h3>One accent</h3><p>It marks where you are and what you'd press: the selected tab, focus, the one main button.</p><div class="demo ctl"><button class="btn primary" type="button">Start a run</button><button class="btn" type="button">Cancel</button><span class="field">fix/ssh-reconnect</span></div></div>`;
  }

  const sized = (svg, px, cap = px) => `<figure><span style="width:${px}px">${svg}</span><figcaption>${cap}</figcaption></figure>`;
  // The same drawing on a light ground and a dark one, whatever the page's theme is.
  const grounds = (svg, px) => [["#f7f8f9", "on light"], ["#c9c7c1", "on gray"], ["#131a21", "on dark"]].map(([bg, cap]) => `<figure><span class="ground" style="background:${bg}"><span style="width:${px}px">${svg}</span></span><figcaption>${cap}</figcaption></figure>`).join("");

  // ---------------------------------------------------------------- the icon
  const icon = M.icon();
  $("icon-big").innerHTML = icon;
  $("icon-sizes").innerHTML = [128, 64, 48, 32, 24, 16].map((px) => sized(icon, px)).join("");
  $("icon-grounds").innerHTML = grounds(icon, 72);

  // -------------------------------------------------------------- the shield
  const shield = M.shield();
  const plain = M.shieldPlain();
  $("shield-big").innerHTML = shield;
  $("shield-sizes").innerHTML = sized(shield, 128, "128, with the name") + [64, 48, 32, 16].map((px) => sized(plain, px, px === 64 ? "64, plain" : px)).join("");
  $("shield-grounds").innerHTML = grounds(shield, 96);

  // ------------------------------------------------------------ in one color
  const monos = [
    ["The letters", "The title bar, the tray, a favicon. The one to use when in doubt.", M.mark(), "mark.svg"],
    ["The shield", "A stamp or a sticker, at 128 pixels and up.", M.shieldMono(true), "shield-mono.svg"],
    ["The plain shield", "The shield where it has to be small.", M.shieldMono(false), "shield-mono-plain.svg"],
  ];
  $("monos").innerHTML = monos
    .map(
      ([name, use, svg, file]) =>
        `<div class="id-mono"><div class="id-mono-row"><span class="m">${svg}</span><span class="m inv">${svg}</span><span class="m acc">${svg}</span></div>` +
        `<h3>${name}</h3><p>${use}</p><code>${file}</code></div>`
    )
    .join("");
  $("mono-bar").innerHTML =
    `<span class="titlebar">${M.mark()}<span class="w">${M.wordmark()}</span></span>` +
    `<span class="titlebar">${M.shieldMono(false)}<span class="w">${M.wordmark()}</span></span>` +
    `<span class="cap">at 16 pixels in a title bar: the letters, and the plain shield</span>`;

  // ------------------------------------------------------------ the wordmark
  $("lockups").innerHTML =
    `<figure><div class="lock">${M.lockup()}</div><figcaption>with the icon</figcaption></figure>` +
    `<figure><div class="lock">${M.lockup(plain)}</div><figcaption>with the plain shield</figcaption></figure>` +
    `<figure><div class="lock word">${M.wordmark()}</div><figcaption>alone</figcaption></figure>`;

  // The wordmark with the lines the cursor is measured from. The
  // numbers are JetBrains Mono's, in thousandths of an em, as in marks.js.
  const [x0, x1, pad] = [-80, W.width + 600 * 0.66 + 200, 170];
  const guide = (y, label) => `<line x1="${x0}" x2="${x1}" y1="${y}" y2="${y}"/><text x="${x1 + 30}" y="${y + 28}">${label}</text>`;
  $("cursor-spec").innerHTML =
    `<svg viewBox="${x0} ${-730 - pad} ${x1 - x0 + 1500} ${730 + 180 + pad * 2}" role="img" aria-label="The cursor's size against the letters">` +
    `<g class="guides">${guide(-730, "top of the d")}${guide(0, "baseline")}${guide(180, "bottom of the g")}</g>` +
    `<g fill="currentColor">${M.wordmark().replace(/^<svg[^>]*>/, "").replace(/<\/svg>$/, "")}</g></svg>`;

  // -------------------------------------------------------------- the colors
  const sw = [["Ink", BRAND.ink], ["Blaze white", BRAND.blaze], ["Letters", "#ffffff"], ["Blaze orange", BRAND.azalea], ...M.morning.map((c, i) => [`Ridge ${i + 1}`, c])];
  $("id-swatches").innerHTML = sw.map(([n, c]) => `<div class="swatch"><i style="background:${c}"></i><b>${n}</b><span>${c}</span></div>`).join("");

  // ---------------------------------------------------------------- the type
  const families = [
    ["National Park", "800 and 600", "Headings", "Overview", "Drawn from the router-cut letters on Park Service trail signs, so it carries the place by itself. For headings only, in capitals; never for the interface or for running text.", "id-display"],
    ["Atkinson Hyperlegible Next", "400 and 600", "The interface", "changes &nbsp; shell &nbsp; README.md &nbsp; PR #42 &nbsp; <b>2 need you ›</b><br>A run is an agent in a workspace, in its checkout or a new worktree. Il1 O0 rn m", "Made so that no letter is mistaken for another, which is what a tab strip full of branch names needs. For everything outside the terminal.", "id-ui"],
    ["JetBrains Mono", "400, 400 italic and 700", "Terminals, code, the wordmark", `<span class="k">let</span> place = <span class="s">"ssh:devbox:/srv/api"</span>; <span class="c">// 0O 1lI |! -> => !=</span>`, "For terminals, files and diffs, and for the name. Its ligatures are off, so that two characters stay two characters.", "id-code"],
  ];
  $("id-type").innerHTML = families
    .map(([name, weights, job, sample, why, cls]) => `<div class="id-family"><div class="tag">${job}</div><div class="sample ${cls}">${sample}</div><h3>${name} <small>${weights}</small></h3><p>${why}</p></div>`)
    .join("");

  // --------------------------------------------------------------- the files
  const files = [
    ["icon.svg", "The app's icon. PNGs beside it at 1024, 512, 256, 128, 64, 48, 32, 24 and 16."],
    ["shield.svg", "The shield with the name. PNGs at 1024, 512 and 256."],
    ["shield-plain.svg", "The shield without the name. PNGs at 128, 64, 48 and 32."],
    ["mark.svg, mark-white.svg", "The letters in one color: ink, and white. PNGs of the ink one at 64, 32 and 16."],
    ["shield-mono.svg, shield-mono-white.svg", "The shield in one color, with the name."],
    ["shield-mono-plain.svg", "The plain shield in one color."],
    ["lockup.svg, lockup-on-dark.svg", "The icon and the wordmark side by side. PNGs at 960 wide."],
    ["wordmark.svg, wordmark-on-dark.svg", "The wordmark alone."],
  ];
  $("id-files").innerHTML = `<tr><th>In logos/</th><th>What it is</th></tr>` + files.map(([f, what]) => `<tr><td><code>${f.split(", ").join("</code> <code>")}</code></td><td>${what}</td></tr>`).join("");

  // ---------------------------------------------------------------------- go

  $("bar-mark").innerHTML = icon;
  $("bar-word").innerHTML = M.wordmark();
  $("hero-scene").innerHTML = scene(1.3);
  buildThemes();
  buildParts();
  showCurrent();
})();
