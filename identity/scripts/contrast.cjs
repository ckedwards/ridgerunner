#!/usr/bin/env node
// Checks every theme's contrast (WCAG 2 ratios) and exits 1 if one is too low.
//
//     node scripts/contrast.cjs

require("../assets/themes.js");

const lum = (hex) => {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

// field, against, the least ratio allowed, and the least in a high-contrast theme
const RULES = [
  ["text", "bg", 9, 15],
  ["text", "chrome", 9, 15],
  ["text", "raised", 7, 12],
  ["text", "select", 7, 9],
  ["bright", "bg", 13, 18],
  ["muted", "bg", 4.5, 7],
  ["muted", "chrome", 4.5, 7],
  ["faint", "bg", 2.5, 4.5],
  ["accent", "bg", 4.5, 7],
  ["accent", "chrome", 4.5, 7],
  ["working", "chrome", 3, 4.5],
  ["input", "chrome", 3, 4.5],
  ["done", "chrome", 3, 4.5],
  ["idle", "chrome", 1.5, 4.5],
  ["error", "bg", 4.5, 7],
  ["added", "bg", 4.5, 7],
  ["modified", "bg", 4.5, 7],
  ["deleted", "bg", 4.5, 7],
  ["renamed", "bg", 4.5, 7],
  ["folder", "bg", 4.5, 7],
  // lines: enough to be there, and in a high-contrast theme enough to be seen by anyone
  ["border", "bg", 1.15, 3],
  ["select", "bg", 1.1, 1.5],
];
// ANSI colors a terminal writes text in: all but black and, on light, the whites.
const ANSI_TEXT = { dark: [1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15], light: [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14] };

let failed = 0;
for (const t of globalThis.RRThemes) {
  const lows = [];
  const check = (label, fg, bg, min) => {
    const r = ratio(fg, bg);
    if (r < min) lows.push(`${label} ${r.toFixed(2)} < ${min}`);
  };
  for (const [field, against, min, high] of RULES) check(`${field}/${against}`, t[field], t[against], t.high ? high : min);
  for (const i of ANSI_TEXT[t.dark ? "dark" : "light"]) check(`ansi${i}/bg`, t.ansi[i], t.bg, t.high ? 7 : 4.5);
  // the two grays a terminal has for dim text
  check("ansi8/bg", t.ansi[8], t.bg, t.high ? 4.5 : 3);
  check(`ansi${t.dark ? 7 : 15}/bg`, t.ansi[t.dark ? 7 : 15], t.bg, t.high ? 4.5 : 2.8);
  failed += lows.length;
  const show = (field) => `${field} ${ratio(t[field], t.bg).toFixed(1).padStart(4)}`;
  console.log(`${lows.length ? "FAIL" : "ok  "} ${t.name.padEnd(19)} ${["text", "muted", "faint", "accent", "border"].map(show).join("  ")}${lows.length ? "\n       " + lows.join("\n       ") : ""}`);
}
process.exit(failed ? 1 : 0);
