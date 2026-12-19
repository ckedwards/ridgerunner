#!/usr/bin/env node
// Writes the marks to logos/ as standalone SVG, and PNG where rsvg-convert is
// installed. The lettering is outlines, so no font is needed.
//
//     node scripts/export.cjs

const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

require("../assets/themes.js");
require("../assets/wordmarks.js");
require("../assets/marks.js");

const M = globalThis.RRMarks;
const out = path.join(__dirname, "..", "logos");
const INK = globalThis.RRBrand.ink;
const PALE = "#eef3f7"; // for dark grounds

let rsvg = true;
try {
  execFileSync("rsvg-convert", ["--version"], { stdio: "ignore" });
} catch {
  rsvg = false;
}

let count = 0;
function write(name, svg, pngSizes = []) {
  const file = path.join(out, name);
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(file, svg + "\n");
  count++;
  if (!rsvg) return;
  for (const size of pngSizes) execFileSync("rsvg-convert", ["-w", String(size), "-o", file.replace(/\.svg$/, `-${size}.png`), file]);
}

// A one-color drawing takes its color from the page; a file needs one of its own.
const inked = (svg, color) => svg.replace(/currentColor/g, color);

// The icon at the sizes an app's icon is asked for.
write("icon.svg", M.icon(), [1024, 512, 256, 128, 64, 48, 32, 24, 16]);
write("lockup.svg", inked(M.lockup(), INK), [960]);
write("lockup-on-dark.svg", inked(M.lockup(), PALE), [960]);
write("wordmark.svg", inked(M.wordmark(), INK));
write("wordmark-on-dark.svg", inked(M.wordmark(), PALE));
write("mark.svg", inked(M.mark(), INK), [64, 32, 16]);
write("mark-white.svg", inked(M.mark(), "#ffffff"));
write("shield.svg", M.shield(), [1024, 512, 256]);
write("shield-plain.svg", M.shieldPlain(), [128, 64, 48, 32]);
write("shield-mono.svg", inked(M.shieldMono(true), INK));
write("shield-mono-white.svg", inked(M.shieldMono(true), "#ffffff"));
write("shield-mono-plain.svg", inked(M.shieldMono(false), INK));

console.log(`wrote ${count} drawings to ${out}${rsvg ? "" : " (no rsvg-convert, so no PNGs)"}`);
