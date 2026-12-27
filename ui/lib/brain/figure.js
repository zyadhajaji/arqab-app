// The person under the wall: a 3D person made in Blender, drawn from 25 angles, a degree apart, one set for day and one for night.
// You see the front view at once; with motion on, the other angles load afterwards and the person turns with you and breathes.
// assets/figure/person.json says which files there are ({ "ready": false }: none, so the flat drawing at the end of this file).
// Units: a 440 × 400 box (see FIGURE in layout.js). The box is the same with or without the picture.
import { calm } from "../motion.js";
const BASE = new URL("../../assets/figure/", import.meta.url).href;
let person = null, settled = false;

// person() -> null (no picture) or { head: {x, y, r}, ground: {x, y, w}, points: [{ x, y, side, edge: [x, y] }] }, in box units.
//   side "back":  the thread runs to x, y and is hidden by the hair from `edge` on, because threads are drawn behind the picture.
//   side "front": the thread runs to `edge`; from there wear() lays the last stretch over the hair, to x, y.
export const personNow = () => person;
export const personReady = fetch(`${BASE}person.json`).then((r) => (r.ok ? r.json() : null)).then((j) => { person = j?.ready ? j : null; }, () => {}).then(() => {
  settled = true;
  for (const el of document.querySelectorAll(".fg:not([data-at])")) el.outerHTML = box();
  return person;
});

const pc = (n, of) => `${+((n / of) * 100).toFixed(3)}%`;
const CSS = `
.fg, .fg > * { position: absolute; inset: 0; width: 100%; height: 100%; }
.fg img { display: block; opacity: 0; } .fg[data-at="photo"] img { opacity: 1; }
.fg .fg-line { opacity: 0; } .fg[data-at="line"] .fg-line { opacity: 1; }
.fg .fg-ground { inset: auto; opacity: 0; translate: -50% -50%; background: radial-gradient(closest-side, rgb(0 0 0 / .34), rgb(0 0 0 / .15) 55%, #0000); } .fg[data-at="photo"] .fg-ground { opacity: 1; }
.fg-air { position: absolute; inset: -20% -40%; opacity: 0; background: radial-gradient(closest-side at 38% 50%, rgb(104 62 255 / .20), rgb(104 62 255 / .07) 55%, #0000), radial-gradient(closest-side at 62% 50%, rgb(28 200 170 / .14), rgb(28 200 170 / .05) 55%, #0000); }
[data-theme="night"] .fg[data-at="photo"] .fg-air { opacity: 1; width: auto; height: auto; }
.fg .fg-touch { background: radial-gradient(closest-side, rgb(0 0 0 / .5), #0000); }
.fg-night, [data-theme="night"] .fg-day { display: none !important; } [data-theme="night"] .fg-night { display: block !important; }
.fg svg { display: block; } .fg .fg-over { opacity: 0; } .fg[data-at="photo"] .fg-over { opacity: 1; }
.fg-turn { opacity: 0; } .fg[data-turn] .fg-turn { opacity: 1; } .fg[data-turn] img { visibility: hidden; }
.fg-body { position: absolute; inset: 0; transform-origin: 50% 97%; } .fg-body > * { position: absolute; inset: 0; width: 100%; height: 100%; }
@keyframes fg-breath { 0%, 100% { transform: none; } 45% { transform: scale(1.004, 1.009); } }
:root:not([data-motion="off"]) .fg[data-at="photo"] .fg-body { animation: fg-breath 5.2s ease-in-out infinite; }
.fg-over { overflow: visible; fill: none; stroke-linecap: round; }
`;

// A picture says when it is there; if none can be loaded the drawing takes its place. The box never changes size.
const at = (e, how) => { const f = e.target?.closest?.(".fg"); if (f && e.target.tagName === "IMG") { f.dataset.at = how; if (how === "photo" && person?.turn) sway(); } };
document.addEventListener("load", (e) => at(e, "photo"), true);
document.addEventListener("error", (e) => at(e, "line"), true);

const pic = (mode) => { const [a, b] = person.files[mode].map((f) => BASE + f); return `<img class="fg-${mode}" src="${a}" srcset="${a} 1x, ${b} 2x" alt="" width="440" height="400" loading="lazy" decoding="async" draggable="false">`; };
const shade = (cls, { x, y, w }, wide, tall, dy) => `<i class="fg-ground ${cls}" style="left:${pc(x, 440)};top:${pc(y + dy, 400)};width:${pc(w * wide, 440)};height:${pc(tall, 400)}"></i>`;
function box() {
  if (!settled) return `<div class="fg" aria-hidden="true"></div>`;
  if (!person) return `<div class="fg" data-at="line" aria-hidden="true"><div class="fg-line">${line()}</div></div>`;
  return `<div class="fg" data-at="wait" aria-hidden="true"><div class="fg-line">${line()}</div><i class="fg-air"></i>${shade("", person.ground, 1.16, 34, 1)}${shade("fg-touch", person.ground, 0.94, 13, -1)}<div class="fg-body">${pic("day")}${pic("night")}<canvas class="fg-turn" width="880" height="800"></canvas></div><svg class="fg-over" viewBox="0 0 440 400"></svg></div>`;
}
export const figure = () => `<style>${CSS}</style>${box()}`;

// ---------- turning ----------
// turnTo(-1 … 1): where you look from. Two neighbouring angles are blended, so a degree apart reads as one movement.
const sets = {}; // mode -> [ImageBitmap] once all are there, or a promise
let at01 = 0, drawn = "", idle = 0;
const mode = () => (document.documentElement.dataset.theme === "night" ? "night" : "day");
function load(m) {
  sets[m] ??= Promise.all(person.turn[m].map((f) => fetch(BASE + f).then((r) => { if (!r.ok) throw new Error(f); return r.blob(); }).then((b) => createImageBitmap(b)))).then((all) => { sets[m] = all; paint(); }, () => { sets[m] = []; });
}
function paint() {
  const el = document.querySelector(".fg"), cv = el?.querySelector(".fg-turn"), m = mode();
  if (!cv || !person?.turn) return;
  if (calm()) { el.removeAttribute("data-turn"); drawn = ""; return; }
  if (!sets[m]) return load(m);
  const all = sets[m];
  if (!all.length) return el.removeAttribute("data-turn"); // still loading, or the angles are missing: the front view stays
  const t = ((Math.max(-1, Math.min(1, at01)) + 1) / 2) * (all.length - 1), i = Math.min(all.length - 2, Math.floor(t)), f = Math.round((t - i) * 24) / 24, key = `${m}${i}/${f}`;
  if (key === drawn && el.dataset.turn === m) return;
  drawn = key;
  const c = cv.getContext("2d");
  // "lighter" adds the two weighted pictures, so the edges keep their full strength while they blend.
  c.globalCompositeOperation = "copy"; c.globalAlpha = 1 - f; c.drawImage(all[i], 0, 0, cv.width, cv.height);
  if (f) { c.globalCompositeOperation = "lighter"; c.globalAlpha = f; c.drawImage(all[i + 1], 0, 0, cv.width, cv.height); }
  el.dataset.turn = m;
}
// Left alone the person sways a little: slow, small, and only while you can see it. The loop ends when the figure leaves the page.
let from = 0;
export const turnTo = (x) => { from = x; };
function sway() {
  cancelAnimationFrame(idle);
  let was = 0;
  const step = (now) => {
    if (!document.querySelector(".fg-turn")) { idle = 0; return; }
    idle = requestAnimationFrame(step);
    if (now - was < 32 || document.hidden) return;
    was = now;
    at01 = from + Math.sin(now / 3400) * 0.22;
    paint();
  };
  idle = requestAnimationFrame(step);
}

// The last stretch of the threads that end on the front of the hair. ends: [{ i, colour, width, from: [x, y] }]
// i: which point. from: any earlier place on the thread, in box units, so the line carries on in the same direction.
export function wear(root, ends = []) {
  const over = root.querySelector(".fg-over");
  if (!over || !person) return;
  const s = document.createElementNS("http://www.w3.org/2000/svg", "g");
  for (const { i, colour, width = 1.2, from } of ends) {
    const p = person.points[i];
    if (p?.side !== "front") continue;
    const [ex, ey] = p.edge, far = Math.hypot(p.x - ex, p.y - ey), [fx, fy] = from || [2 * ex - p.x, 2 * ey - p.y], d = Math.hypot(ex - fx, ey - fy) || 1;
    const path = document.createElementNS(s.namespaceURI, "path"), knot = document.createElementNS(s.namespaceURI, "circle");
    path.setAttribute("d", `M${ex} ${ey} Q${(ex + ((ex - fx) / d) * far * 0.5).toFixed(1)} ${(ey + ((ey - fy) / d) * far * 0.5).toFixed(1)} ${p.x} ${p.y}`);
    path.style.stroke = colour; path.style.strokeWidth = width;
    knot.setAttribute("cx", p.x); knot.setAttribute("cy", p.y); knot.setAttribute("r", width * 1.1); knot.style.fill = colour;
    s.append(path, knot);
  }
  over.replaceChildren(s);
}

// ---------- the drawing: an original, in flat shapes and one line weight. Its colours are the --fig-* properties in css/brain.css ----------
const L = "line", S = "skin", C = "cloth", D = "dark", N = "none";
const both = (d) => [d, d.replace(/(-?[\d.]+) (-?[\d.]+)/g, (_, x, y) => `${+(440 - x).toFixed(1)} ${y}`)]; // the same path, mirrored

const [armL, armR] = both("M160 149 C141 156 131 180 124 210 C117 237 103 258 84 276 L100 293 C124 276 144 254 154 230 C161 214 168 206 170 190 C172 174 168 160 160 149 Z");
const [palmL, palmR] = both("M85 275 C76 280 66 285 60 293 C58 301 66 307 76 306 C86 306 94 300 101 292 Z");
const [fingersL, fingersR] = both("M68 297 C58 299 49 300 40 299 M71 301 C62 305 54 308 46 309 M76 303 C69 309 63 313 56 316");
const [ringL, ringR] = both("M72 285 C64 279 54 279 51 285 C50 291 57 294 65 293");
const [footL, footR] = both("M118 371 C124 361 142 357 160 360 C172 362 184 368 188 377 C184 387 164 389 146 387 C130 386 116 382 118 371 Z");

// Small squares of paper resting on the hair: [x, y, width, height, tilt].
const PAPERS = [[186, 64, 15, 11, -58], [191, 48, 16, 12, -34], [204, 36, 16, 12, -16], [220, 31, 15, 12, 5], [236, 36, 16, 11, 20], [249, 48, 16, 12, 38], [254, 64, 15, 11, 62], [204, 53, 14, 11, -24], [220, 48, 15, 11, -4], [236, 54, 14, 11, 16]];
const paper = ([x, y, w, h, t]) => {
  const a = (t * Math.PI) / 180, c = Math.cos(a), s = Math.sin(a);
  return `M${[[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([i, j]) => { const u = (i * w) / 2, v = (j * h) / 2; return `${(x + u * c - v * s).toFixed(1)} ${(y + u * s + v * c).toFixed(1)}`; }).join(" L")} Z`;
};

// Back to front: [path, fill, stroke, stroke width].
const SHAPES = [
  ["M40 389 C100 382 340 382 400 389 C340 396 100 396 40 389 Z", "shade", N, 0],
  // neck, then jumper
  ["M206 104 L206 138 C212 148 228 148 234 138 L234 104 Z", S, L, 2.4],
  ["M204 132 C192 139 172 142 158 150 C158 190 170 236 166 300 L274 300 C270 236 282 190 282 150 C268 142 248 139 236 132 C231 146 209 146 204 132 Z", C, L, 2.4],
  // legs: one dark shape, with the two shins drawn on it
  ["M168 286 C126 284 80 298 54 320 C36 336 40 360 64 366 C120 380 172 384 220 384 C268 384 320 380 376 366 C400 360 404 336 386 320 C360 298 314 284 272 286 C240 296 200 296 168 286 Z", D, L, 2.4],
  [footR, C, L, 2.4], [footL, C, L, 2.4],
  ["M82 344 C140 330 214 338 268 362", N, "seam", 2.2],
  ["M358 344 C318 334 272 335 238 346", N, "seam", 2.2],
  // arms over the body, hands resting on the knees
  [armL, C, L, 2.4], [armR, C, L, 2.4],
  [fingersL, N, L, 10.4], [fingersL, N, S, 5.8], [fingersR, N, L, 10.4], [fingersR, N, S, 5.8],
  [palmL, S, L, 2.4], [palmR, S, L, 2.4],
  [ringL, N, L, 9.6], [ringL, N, S, 5], [ringR, N, L, 9.6], [ringR, N, S, 5],
  // folds in the jumper
  ["M178 262 C188 270 198 273 210 273 M262 246 C254 256 246 261 236 263", N, L, 1.8],
  // head
  ["M187 78 C179 74 177 88 184 95 C187 98 190 96 191 93 Z", S, L, 2.2],
  ["M253 78 C261 74 263 88 256 95 C253 98 250 96 249 93 Z", S, L, 2.2],
  ["M188 62 C188 92 194 118 220 121 C246 118 252 92 252 62 C246 40 194 40 188 62 Z", S, L, 2.4],
  ["M186 84 C174 46 192 24 220 24 C248 24 266 46 254 84 C252 74 250 68 245 63 C228 66 212 64 202 58 C196 63 190 72 186 84 Z", D, L, 2.4],
  // eyes closed
  ["M199 85 C203 90 210 90 214 86 M226 86 C230 90 237 90 241 85", N, L, 2.4],
  ...PAPERS.map((p) => [paper(p), C, L, 1.2]),
];
const line = () => `<svg class="figure" viewBox="0 0 440 400" aria-hidden="true" focusable="false">${SHAPES.map(([d, fill, stroke, w]) => `<path d="${d}" fill="${fill === N ? N : `var(--fig-${fill})`}"${stroke === N ? "" : ` stroke="var(--fig-${stroke})" stroke-width="${w}"`}/>`).join("")}</svg>`;
