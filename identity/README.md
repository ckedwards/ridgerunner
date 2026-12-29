# The identity

Ridgerunner's look: its icon, its badge, its wordmark, its themes and its type. It
comes from the app's North Carolina Appalachian roots, and is meant to be
semi-professional without being corporate: a tool for developers, by one.

Open `index.html` in a browser. It works from the folder, with no server and no
network, and `?theme=roan` opens it in that theme.

The app draws with all of it: the themes, the type, the mark in its title bar, the
blaze cursor and the ridges. Each theme has the fields of `Theme` in
`crates/app/src/theme.rs`, by the same names, and the page's "Copy as Rust" button
writes one out as an entry of the app's table.

## What was chosen

- **The icon:** two R's back to back, one forward and one backward, in white on
  the morning ridges of the Blue Ridge, in a rounded square. The feet are cut flat on one
  line, and there is no sun.
- **The badge:** the same letters and ridges in a trail shield, after the
  markers of the long trails, with the name centered over the top. The band along the
  bottom is empty: the app has no second line yet.
- **In one color:** the letters alone, and the shield with and without the name.
- **The wordmark:** `ridgerunner` in lower case, in JetBrains Mono 700, ending in
  a blaze-orange cursor half a cell wide, from the top of the d to the bottom of
  the g.
- **Themes:** twelve, in six pairs, a dark and a light each, so the app can keep
  following the system's setting whichever pair it is in.

  | Pair | Dark | Light |
  | --- | --- | --- |
  | House | Dark | Light |
  | Warm | Brown Mountain | Sourwood |
  | Green | Black Balsam | Dogwood |
  | Bloom | Roan | Laurel |
  | Wool | Camp Blanket | Gray Wool |
  | Contrast | High Contrast | High Contrast Light |

- **Type:** National Park for headings, Atkinson Hyperlegible Next for the
  interface, JetBrains Mono for terminals, code and the wordmark.
- **Small parts:** run states as small still dots, the blaze-orange cursor in the
  app's own prompts, layered ridges where there is nothing to show, and one
  accent.

## Not decided

- A second line for the app, for the shield's bottom band.

## What's here

| Path | What it is |
| --- | --- |
| `index.html` | Everything above, on one page |
| `assets/themes.js` | The themes, and the identity's own colors |
| `assets/marks.js` | The icon, the shield, the lockup and the wordmark, drawn in code |
| `assets/wordmarks.js` | The lettering as outlines. Generated; don't edit |
| `assets/page.css`, `assets/page.js` | The page's layout, the themes' cards and the mock of the app's window |
| `logos/` | The marks as standalone SVG, with PNGs of the icon from 16 to 1024 pixels |
| `fonts/` | The typefaces, with their licenses |
| `scripts/` | The contrast check, and what writes `logos/` and `assets/wordmarks.js` |

## Themes

The changes view's colors (`added`, `modified`, `deleted`, `renamed`, `folder`,
`added_bg`, `deleted_bg`, `select`) weren't chosen one by one: `assets/themes.js`
works them out from each theme's terminal colors, its accent and its background,
by a rule at the end of the file. A theme that states one of them keeps its own.

The high-contrast pair is black and white. Its title bar and strips are the
background's color, with lines to mark them off, and its rules are stricter:

| | The others | High contrast |
| --- | --- | --- |
| Text on the background | 9:1 | 15:1 |
| Muted text, the accent, errors, terminal colors | 4.5:1 | 7:1 |
| Faint text | 2.5:1 | 4.5:1 |
| Lines | 1.15:1 | 3:1 |

`scripts/contrast.cjs` has the whole list.

## Changing it

- **A color:** edit `assets/themes.js`, then run `node scripts/contrast.cjs`. It
  fails if a color drops below its contrast ratio. Then change it in
  `crates/app/src/theme.rs` too, by hand or with "Copy as Rust": the app's tests
  fail while the two differ.
- **A mark:** edit `assets/marks.js`, reload the page, then run
  `node scripts/export.cjs` to rewrite `logos/` (PNGs need `rsvg-convert`).
- **The lettering:** edit `scripts/outline.py` and run it (it needs `fonttools`),
  then export.

## Fonts

All four are under the SIL Open Font License 1.1, which allows bundling them
with the app, and the app bundles these files; the licenses are in
`fonts/OFL-*.txt`. They are Fontsource's builds
of the Google Fonts releases. Zilla Slab is only the lettering round the shield,
which is outlines in every file, so the app doesn't need it.

## What was tried

The marks went through eight directions before this one: layered ridges, the trail's
double blaze, a contour map, a quilt block, the ridgerunner as a figure, the
blaze on the ridges, the R's in a ring, and the trail shield with a picture in
it. They aren't kept here.
