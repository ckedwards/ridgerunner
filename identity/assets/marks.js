// The marks, drawn in code so the page and the exported files are the same
// drawing. Everything is on a 512 square.
//
//   RRMarks.icon()             the app's icon, in color
//   RRMarks.shield()           the badge, with the name
//   RRMarks.shieldPlain()      the badge without it, for small sizes
//   RRMarks.mark()             the letters, in one color (currentColor)
//   RRMarks.shieldMono(words)  the badge in one color, with or without the name
//   RRMarks.lockup(drawing)    a drawing and the wordmark side by side
//   RRMarks.wordmark()         the wordmark alone
//
// Loaded as a plain script by index.html and by scripts/export.cjs.

(function (root) {
  const B = root.RRBrand;
  const W = root.RRWordmarks;
  let uid = 0;

  const f = (n) => Math.round(n * 10) / 10;

  // A smooth line through the points (Catmull-Rom, as cubic Béziers).
  function smooth(pts) {
    const at = (i) => pts[Math.max(0, Math.min(pts.length - 1, i))];
    let d = `M${f(pts[0][0])} ${f(pts[0][1])}`;
    for (let i = 0; i < pts.length - 1; i++) {
      const [p0, p1, p2, p3] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
      d += `C${f(p1[0] + (p2[0] - p0[0]) / 6)} ${f(p1[1] + (p2[1] - p0[1]) / 6)} ${f(p2[0] - (p3[0] - p1[0]) / 6)} ${f(p2[1] - (p3[1] - p1[1]) / 6)} ${f(p2[0])} ${f(p2[1])}`;
    }
    return d;
  }

  const inner = (s) => s.replace(/^<svg[^>]*>/, "").replace(/<\/svg>$/, "");
  const svg = (body, attrs = "") => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" ${attrs}>${body}</svg>`;

  // The icon's shape: a rounded square, with the drawing clipped to it.
  function tile(body) {
    const id = `rr-clip-${++uid}`;
    return svg(`<defs><clipPath id="${id}"><rect width="512" height="512" rx="116"/></clipPath></defs><g clip-path="url(#${id})">${body}</g>`);
  }

  // ------------------------------------------------------------- the ridges
  // The view from any overlook in the morning: ridge behind ridge, each paler
  // in the haze, climbing nearly to the top so the letters have blue behind
  // them. The Appalachians are old and worn, so the crests roll; nothing is
  // pointed. There is no sun.

  // From the far ridge to the near one.
  const MORNING = ["#9dbbd0", "#84a7c1", "#6c93b0", "#567f9f", "#426c8e", "#31597b", "#224767", "#173651"];
  function ridges() {
    const id = `rr-sky-${++uid}`;
    let body = `<defs><linearGradient id="${id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#e3edf2"/><stop offset=".2" stop-color="#fbf4e6"/></linearGradient></defs><rect width="512" height="512" fill="url(#${id})"/>`;
    MORNING.forEach((fill, i) => {
      const pts = [];
      for (let x = -24; x <= 536; x += 56) {
        const u = x / 512;
        // spurs from the left and the right in turn, each with one long swell and a shorter one
        pts.push([x, 66 + i * 57 + (i % 2 ? 62 : -62) * (u - 0.5) + (13 + i * 1.2) * (0.7 * Math.sin(2 * Math.PI * u * (0.62 + 0.09 * i) + 0.4 + i * 2.4) + 0.3 * Math.sin(2 * Math.PI * u * (1.7 + 0.21 * i) + 2.2 + i * 1.3))]);
      }
      const line = smooth(pts);
      body += `<path d="${line}V540H-24Z" fill="${fill}"/><path d="${line}" fill="none" stroke="#ffffff" stroke-width="2" opacity=".3"/>`;
    });
    return body;
  }

  // -------------------------------------------------------- the trail shield
  // After the National Scenic Trails' markers: a triangle with bowed sides
  // and round corners, the name lettered up one side, over the point and
  // down the other, and the letters in the middle.

  // Everything is a parallel of one bowed triangle with sharp corners: the
  // curve `d` outside it has the same three sides, each further out, joined by
  // corners of radius d. So the outer edge is round and the field is nearly sharp.
  const SHIELD = (() => {
    const [cx, cy, r, sag] = [256, 291, 201, 30];
    const V = [-90, 30, 150].map((a) => [cx + r * Math.cos((a * Math.PI) / 180), cy + r * Math.sin((a * Math.PI) / 180)]);
    const sides = V.map((a, i) => {
      const b = V[(i + 1) % 3];
      const mid = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
      const len = Math.hypot(b[0] - a[0], b[1] - a[1]);
      const R = (len * len) / 4 / (2 * sag) + sag / 2;
      const inward = Math.hypot(cx - mid[0], cy - mid[1]);
      const O = [mid[0] + ((cx - mid[0]) / inward) * (R - sag), mid[1] + ((cy - mid[1]) / inward) * (R - sag)];
      return { O, R, from: Math.atan2(a[1] - O[1], a[0] - O[0]), to: Math.atan2(b[1] - O[1], b[0] - O[0]) };
    });
    return { V, sides };
  })();

  // The pieces of the curve at distance d, clockwise from the top: right side,
  // bottom right corner, bottom side, bottom left corner, left side, top corner.
  function shieldArcs(d) {
    const { V, sides } = SHIELD;
    const wrap = (from, to) => (to < from ? to + 2 * Math.PI : to);
    return sides.flatMap((side, i) => {
      const next = sides[(i + 1) % 3];
      return [
        { c: side.O, r: side.R + d, from: side.from, to: wrap(side.from, side.to) },
        { c: V[(i + 1) % 3], r: d, from: side.to, to: wrap(side.to, next.from) },
      ];
    });
  }
  const arcPoint = (arc, a) => [arc.c[0] + arc.r * Math.cos(a), arc.c[1] + arc.r * Math.sin(a)];

  function shieldPath(d) {
    const arcs = shieldArcs(d);
    const start = arcPoint(arcs[0], arcs[0].from);
    return `M${f(start[0])} ${f(start[1])}` + arcs.map((arc) => { const [x, y] = arcPoint(arc, arc.to); return `A${f(arc.r)} ${f(arc.r)} 0 0 1 ${f(x)} ${f(y)}`; }).join("") + "Z";
  }

  // Points a unit or so apart along some of those pieces, in order.
  function shieldLine(d, which) {
    const arcs = shieldArcs(d);
    const pts = [];
    for (const i of which) {
      const arc = arcs[i];
      const n = Math.max(2, Math.ceil((arc.r * (arc.to - arc.from)) / 1.5));
      for (let k = 0; k <= n; k++) pts.push(arcPoint(arc, arc.from + ((arc.to - arc.from) * k) / n));
    }
    return pts;
  }

  // Lettering along a line of points, centered on its middle, with its head to
  // the left of the way the line runs. The line runs through the middle of the
  // letters' height, so they keep their spacing round a corner.
  function textAlong(pts, text, size, track) {
    const set = W.shield;
    const s = size / set.cap;
    const gap = track * set.cap;
    const lens = [0];
    for (let i = 1; i < pts.length; i++) lens.push(lens[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
    const total = [...text].reduce((sum, ch) => sum + set.glyphs[ch].adv + gap, -gap) * s;
    let along = lens[lens.length - 1] / 2 - total / 2;
    let i = 1;
    let out = "";
    for (const ch of text) {
      const g = set.glyphs[ch];
      const at = along + (g.adv * s) / 2;
      while (i < pts.length - 1 && lens[i] < at) i++;
      const k = (at - lens[i - 1]) / (lens[i] - lens[i - 1]);
      const [x, y] = [pts[i - 1][0] + (pts[i][0] - pts[i - 1][0]) * k, pts[i - 1][1] + (pts[i][1] - pts[i - 1][1]) * k];
      const turn = (Math.atan2(pts[i][1] - pts[i - 1][1], pts[i][0] - pts[i - 1][0]) * 180) / Math.PI;
      if (g.d) out += `<path transform="translate(${f(x)} ${f(y)}) rotate(${f(turn)}) translate(${f((-g.adv * s) / 2)} ${f(size / 2)}) scale(${f(s * 1000) / 1000})" d="${g.d}"/>`;
      along += (g.adv + gap) * s;
    }
    return out;
  }

  const FIELD = 22; // how far out the field's edge is

  // The lettering in the band: the name up one side, over the point and down
  // the other, centered, so its middle letter stands on the point. The band
  // along the bottom is left empty: the app has no second line yet.
  const [EDGE, BAND_OUT, BAND_IN] = [78, 68, FIELD + 7];
  const shieldWords = () => textAlong(shieldLine((BAND_OUT + BAND_IN) / 2, [4, 5, 0]), "RIDGERUNNER", 30, 0.34);

  // Two R's back to back, one forward and one backward, cut to the shield's
  // field: the bowls' outer strokes run along its sides, the legs kick out to
  // its bottom corners, and the feet follow its bottom edge.
  function letters(fill) {
    const [inset, w, gap, y1, y2] = [FIELD - 13, 34, 14, 200, 266];
    const [clip, rows] = [`rr-shield-${++uid}`, `rr-shield-${++uid}`];
    const cx = 256;
    const top = y1 - w;
    const half = (m) => {
      const x = (v) => f(cx + m * v);
      const [s0, s1] = [gap / 2, gap / 2 + w];
      return (
        `<path d="M${x(s0)} ${top}H${x(s1)}V512H${x(s0)}Z"/>` + // stem
        `<path d="M${x(s0)} ${top}H${x(300)}V${y1}H${x(s0)}Z"/>` + // top of the bowl
        `<path d="M${x(s0)} ${y2}H${x(300)}V${y2 + w}H${x(s0)}Z"/>` + // bottom of the bowl
        `<path d="M${x(s1 + 8)} ${y2 + w - 1}H${x(s1 + 8 + 46)}L${x(214)} 470H${x(214 - 46)}Z"/>` // leg
      );
    };
    return (
      `<defs><clipPath id="${clip}"><path d="${shieldPath(inset)}"/></clipPath><clipPath id="${rows}"><rect x="0" y="${top}" width="512" height="${y2 + w - top}"/></clipPath></defs>` +
      `<g clip-path="url(#${clip})" fill="${fill}"><g clip-path="url(#${rows})"><path d="${shieldPath(inset)}" fill="none" stroke="${fill}" stroke-width="${w * 2}"/></g>${half(1)}${half(-1)}</g>`
    );
  }

  // The same letters out of the shield, on the square: they keep the shape
  // the field gave them, with the feet cut flat on one line.
  function squareLetters(fill) {
    const id = `rr-foot-${++uid}`;
    return `<g transform="translate(256 262) scale(1.16) translate(-256 -280)"><defs><clipPath id="${id}"><rect width="512" height="394"/></clipPath></defs><g clip-path="url(#${id})">${letters(fill)}</g></g>`;
  }

  // The ridges for the shield's field, set a little lower so some sky is left in the point.
  const shieldRidges = () => `<rect width="512" height="512" fill="#eef1ee"/><g transform="translate(0 40)">${ridges().replace(/<rect[^>]*>/, "")}</g>`;

  // ---------------------------------------------------------------- the marks

  // The app's icon: the letters in white, on the ridges, in a rounded square.
  const icon = () => tile(ridges() + squareLetters("#ffffff"));

  // The letters alone, in one color.
  const mark = () => svg(squareLetters("currentColor"));

  // The badge: ink edge, cream band with the name, ink line, and the field.
  function shield() {
    const id = `rr-shield-${++uid}`;
    return svg(
      `<defs><clipPath id="${id}"><path d="${shieldPath(FIELD)}"/></clipPath></defs>` +
        `<path d="${shieldPath(EDGE)}" fill="${B.ink}"/><path d="${shieldPath(BAND_OUT)}" fill="${B.blaze}"/><path d="${shieldPath(BAND_IN)}" fill="${B.ink}"/>` +
        `<g clip-path="url(#${id})">${shieldRidges() + letters("#ffffff")}</g>` +
        `<g fill="${B.ink}">${shieldWords()}</g>`
    );
  }

  const PLAIN = 1.09; // how much the plain badge is enlarged to fill the square

  // The badge for small sizes: no band, a heavier edge, the same field.
  function shieldPlain() {
    const id = `rr-shield-${++uid}`;
    return svg(
      `<defs><clipPath id="${id}"><path d="${shieldPath(FIELD)}"/></clipPath></defs>` +
        `<g transform="translate(256 256) scale(${PLAIN}) translate(-256 -256)"><path d="${shieldPath(FIELD + 34)}" fill="${B.ink}"/><path d="${shieldPath(FIELD + 22)}" fill="${B.blaze}"/><path d="${shieldPath(FIELD + 7)}" fill="${B.ink}"/><g clip-path="url(#${id})">${shieldRidges() + letters("#ffffff")}</g></g>`
    );
  }

  // The badge in one color: its lines, the letters, and the name if asked for.
  function shieldMono(words) {
    const ringed = (outer, inner) => `<path fill-rule="evenodd" d="${shieldPath(outer)}${shieldPath(inner)}"/>`;
    return words
      ? svg(`<g fill="currentColor">${ringed(EDGE, BAND_OUT)}${ringed(BAND_IN, FIELD)}${letters("currentColor")}${shieldWords()}</g>`)
      : svg(`<g fill="currentColor" transform="translate(256 256) scale(${PLAIN}) translate(-256 -256)">${ringed(FIELD + 34, FIELD + 16)}${letters("currentColor")}</g>`);
  }

  // ------------------------------------------------------------- the wordmark
  // The name in JetBrains Mono 700, ending in a cursor: a blaze, half a
  // letter's cell wide, a little clear of the last letter, and as tall as the
  // line. JetBrains Mono's measures, in thousandths of an em: a cell is 600
  // wide, the d rises 730 above the baseline and the g drops 180 below it.
  const [CELL, UP, DOWN, WIDE, SIZE] = [600, 730, 180, 0.5, 78];
  const cursorAdvance = CELL * (0.12 + WIDE + 0.04);
  const cursor = (x, baseline, s) => `<rect x="${f(x + CELL * 0.12 * s)}" y="${f(baseline - UP * s)}" width="${f(CELL * WIDE * s)}" height="${f((UP + DOWN) * s)}" rx="${f(30 * s)}" fill="${B.azalea}"/>`;

  // A drawing at 120 on the left, the wordmark set on its center line.
  function lockup(drawing = icon()) {
    const w = W.mono;
    const s = SIZE / 1000;
    // the wordmark is optically centered on its x-height
    const baseline = 60 + (w.xHeight * s) / 2;
    const x = 148;
    const width = x + (w.width + cursorAdvance) * s;
    return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${Math.ceil(width)} 120"><svg x="0" y="0" width="120" height="120" viewBox="0 0 512 512">${inner(drawing)}</svg><path transform="translate(${x} ${f(baseline)}) scale(${s})" d="${w.d}" fill="currentColor"/>${cursor(x + w.width * s, baseline, s)}</svg>`;
  }

  // Just the lettering, for where the icon is already there (a title bar).
  function wordmark() {
    const w = W.mono;
    const tall = Math.max(w.cap, 740);
    return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 ${-tall - 20} ${w.width + cursorAdvance} ${tall + 220 + 40}"><path d="${w.d}" fill="currentColor"/>${cursor(w.width, 0, 1)}</svg>`;
  }

  root.RRMarks = { smooth, morning: MORNING, icon, mark, shield, shieldPlain, shieldMono, lockup, wordmark };
})(globalThis);
