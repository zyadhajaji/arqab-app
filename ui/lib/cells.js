// Living cells behind any element: solid tissue, lit like something round, bright at the edge and in the folds. No WebGL: the brain keeps the only context.
//
//   import { tissue, cells, lookOf } from "./cells.js";          (cells.css goes with it)
//
//   const t = tissue(el, { state, area, live, seed })            puts a cell behind el and keeps it the size of el
//     state  "reading"   light takes the lines one by one        "writing"   one line grows
//            "testing"   folds light up one by one, a count      "running"   light wanders through the folds
//            "waiting"   dim, breathing                          "needs"     open and bright: the only one
//            "finished"  smooth and settled                      "none"      a plain cell, for anything else
//     area   an area id ("clients"), any CSS colour, or "none"    the light
//     live   true while work is really happening                 only then does the light move
//     lit    0..1, how bright the edge is (1)
//     solid  0..1, how much light lies on the whole body (1)
//     seed   anything that stays the same for this thing, such as its id: same id, same folds
//   t.set({ state: "writing" })    t.surge()  one flash, for a step that just ended    t.remove()
//
//   cells(box, list, { onOpen, size })                           a whole wall; call it again with a new list to update it
//     size = what pack() takes      list = [{ id, title, doing, note?, state, area, live, href?, steps?: [], actions?: html, mark?: html (its project's fold) }]
//   pack(box, { min, most, high, low })                         packs the children of any grid like that (cells() does it itself)
//   lookOf(state, kind)                                          the words of agents/model.js to one of the states above
//
// Side by side in a packed box they share their walls. One under the other, or alone, each keeps its own outline inside its
// element, whatever comes or goes above it.
// Pictures are baked in workers and kept; the page only copies them. Nothing is drawn while nothing works, while the tab is
// hidden, or for a cell off screen. Reduced motion: one still picture. No worker or canvas: cells.css paints it.
import { threadHex } from "./threads.js";

const SECS = { reading: 4.5, writing: 6, testing: 5, running: 6, waiting: 5 }, REST = { reading: .5, writing: .7, testing: .6, running: .3, waiting: 0 };
const root = document.documentElement, still = () => root.dataset.motion === "off" || matchMedia("(prefers-reduced-motion: reduce)").matches;

// The brain keeps a dark room by day, so the nearest theme counts, not the page's.
const dayAt = (el) => el.closest("[data-theme]")?.dataset.theme === "day";

// ---------- colour: any CSS colour as light ----------
const lights = new Map(); let pen;
const cssOf = (area) => /^(#|rgb|hsl|okl|color)/.test(area || "") ? area : area?.startsWith("var(") ? getComputedStyle(root).getPropertyValue(area.slice(4, -1)).trim() : (area && area !== "none" && threadHex(area)) || "#b9a49a";
// Read from its hex. Asking a canvas for one pixel wakes the graphics card, and that stopped a cold page for up to a second.
function rgbOf(css) {
  const h = /^#([\da-f]{3}|[\da-f]{6})$/i.exec(css)?.[1]; if (h) return h.length === 3 ? [...h].map((c) => parseInt(c + c, 16)) : [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16));
  pen ||= Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  pen.fillStyle = css; pen.fillRect(0, 0, 1, 1); return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3);
}
function tintOf(area) {
  const css = cssOf(area), got = lights.get(css); if (got) return got;
  const c = rgbOf(css).map((v) => (v / 255) ** 2.2), lo = Math.min(...c) * .6, hi = Math.max(...c) - lo || 1;
  const out = c.map((v) => +((v - lo) / hi * .9 + .02).toFixed(3)); lights.set(css, out); return out;
}
const IN = 24; // --pad of base.css, the one inner margin: no word stands closer to the edge of a cell
const seedOf = (s) => { let h = 7; for (const c of String(s ?? "")) h = Math.imul(h ^ c.charCodeAt(0), 16777619); return ((h >>> 0) % 997) / 100; };

// ---------- the bakery: a few workers, nearest first ----------
const kept = new Map(), KEEP = 60, line = []; let crew = null;
function drop() { for (const [k, v] of kept) { if (kept.size <= KEEP) return; if ([...all].some((t) => t.pic === v)) continue; kept.delete(k); v.base.close(); v.frames.forEach((f) => f.close()); } }
function hands() {
  if (crew) return crew;
  crew = [];
  try {
    for (let i = Math.max(1, Math.min(3, (navigator.hardwareConcurrency || 4) - 2)); i; i--) {
      const h = { w: new Worker(new URL("./cells-worker.js", import.meta.url), { type: "module" }), busy: null };
      h.w.onmessage = ({ data }) => { const j = h.busy; h.busy = null; if (j) { kept.set(j.key, data); j.done.forEach((f) => f(data)); drop(); } next(); };
      h.w.onerror = () => { h.dead = true; h.busy = null; next(); };
      crew.push(h);
    }
  } catch { /* no workers: cells.css paints it */ }
  return crew;
}
function next() { for (const h of hands()) if (!h.busy && !h.dead && line.length) { line.sort((a, b) => a.rank - b.rank); h.busy = line.shift(); h.w.postMessage({ job: h.busy.job }); } }
function order(job, rank, done) {
  const key = JSON.stringify(job), had = kept.get(key); if (had) { kept.delete(key); kept.set(key, had); return done(had); }
  const same = line.find((j) => j.key === key) || hands().map((h) => h.busy).find((j) => j?.key === key);
  if (same) same.done.push(done); else { line.push({ key, job, rank, done: [done] }); next(); }
}

// ---------- one clock for all of them ----------
const all = new Set(), owner = new WeakMap(); let raf = 0;
const wake = () => { raf ||= requestAnimationFrame(tick); };
function tick(now) { raf = 0; let more = false; if (!document.hidden) for (const t of all) if (t.seen && t.draw(now)) more = true; if (more) wake(); }
const eye = "IntersectionObserver" in globalThis ? new IntersectionObserver((es) => { for (const e of es) { const t = owner.get(e.target); if (t) { t.seen = e.isIntersecting; if (t.seen) { t.fit(); wake(); } } } }, { rootMargin: "160px" }) : null;
const rule = "ResizeObserver" in globalThis ? new ResizeObserver((es) => { for (const e of es) owner.get(e.target)?.fit(); }) : null;
const again = () => { for (const t of all) t.refit(); };
document.addEventListener("visibilitychange", wake); document.addEventListener("arqab:theme", again); document.addEventListener("arqab:motion", again);

const due = new Set();
function measure() {
  const list = [...due].filter((t) => t.el.isConnected), boxes = new Map(); due.clear();
  const seen = list.map(({ el }) => { const p = el.parentElement; if (!boxes.has(p)) boxes.set(p, p.getBoundingClientRect()); return [el.offsetWidth, el.offsetHeight, el.getBoundingClientRect(), boxes.get(p)]; });
  list.forEach((t, i) => { if (seen[i][0] && seen[i][1]) t.place(...seen[i]); });
}

export function tissue(el, opts = {}) {
  const had = owner.get(el); if (had) { had.set(opts); return had; }
  const cv = document.createElement("canvas"), g = cv.getContext?.("2d"); cv.className = "flesh"; cv.hidden = true; cv.setAttribute("aria-hidden", "true"); el.classList.add("cell"); if (opts.area && opts.area !== "none") el.style.setProperty("--tint", cssOf(opts.area)); el.prepend(cv); if (!g) return { set() {}, surge() {}, refit() {}, fit() {}, remove() { cv.remove(); el.classList.remove("cell"); } };
  let o = { state: "none", area: "none", live: false, lit: 1, solid: 1, seed: "", ...opts }, flash = -1e9, settled = false; const t0 = seedOf(o.seed) * 1e3;
  const t = {
    el, seen: !eye, pic: null, key: "",
    fit() { due.add(t); if (due.size === 1) queueMicrotask(measure); },
    // Called with everything already measured, so a wall of cells costs one layout, not one each.
    place(b, c, me, at) {
      const packed = el.parentElement?.hasAttribute("data-packed"), own = seedOf(o.seed), x = Math.round(packed ? me.left - at.left : own * 97), y = Math.round(packed ? me.top - at.top : own * 53), out = { left: !packed || x < 4, right: !packed || x + b > at.width - 4, top: !packed || y < 4, bottom: !packed || y + c > at.height - 4 };
      const bare = ["none", "needs", "finished"].includes(o.state), amp = Math.min(6, o.amp ?? Math.round(Math.max(4, Math.min(b, c) * .04))), m = Math.max(20, Math.ceil(amp * 1.3) + 4), inset = IN;
      const or = bare ? 0 : Math.round(Math.min(b * .13, 84)), oh = Math.round(Math.min(c * .25, or)), ox = b - or - Math.round((out.right ? amp * .8 : amp * 1.1) + 20);
      el.dataset.look = o.state; el.style.setProperty("--inset", `${inset}px`); el.style.setProperty("--words", `${Math.round(bare ? b - inset : ox - or - 12)}px`); if (!t.seen) return;
      const dpr = Math.min(2, Math.max(1, devicePixelRatio || 1)), job = { w: b + 2 * m, h: c + 2 * m, m, x, y, ...out, state: o.state, tint: tintOf(o.area), seed: seedOf(o.seed), day: dayAt(el) ? 1 : 0, amp, lit: o.state === "waiting" ? o.lit * .5 : o.lit, solid: o.solid, ox: ox + m, oy: c / 2 + m, or, oh };
      const key = JSON.stringify(job) + dpr; if (key === t.key) return; t.key = key;
      const rank = Math.max(0, me.top), take = (p) => {
        if (t.key !== key || !all.has(t)) return; const was = t.pic; t.pic = p; settled = false; cv.width = p.W; cv.height = p.H; cv.style.cssText = `width:${job.w}px;height:${job.h}px;left:${-m}px;top:${-m}px`; cv.hidden = false; el.dataset.fleshed = "";
        paint(1); if (!still() && !was) cv.animate?.([{ opacity: 0 }, { opacity: 1 }], 260); wake();
      };
      order({ ...job, s: dpr }, rank, take);
    },
    draw(now) {
      if (!t.pic) return false; const run = o.live && SECS[o.state] && t.pic.frames.length && !still(), lit = now - flash < 900 && t.pic.frames.length;
      if (run || lit) { settled = false; paint(0, now, run, lit ? 1 - (now - flash) / 900 : 0); return true; }
      if (!settled) { settled = true; paint(0); } return false;
    },
    set(p) { const old = o; o = { ...o, ...p }; if (old.area !== o.area) el.style.setProperty("--tint", cssOf(o.area)); if (["state", "area", "lit", "solid", "seed"].some((k) => old[k] !== o[k])) t.fit(); if (old.live !== o.live) wake(); },
    surge() { if (!still()) { flash = performance.now(); wake(); } },
    refit() { t.key = ""; t.fit(); },
    remove() { all.delete(t); eye?.unobserve(el); rule?.unobserve(el); owner.delete(el); cv.remove(); el.classList.remove("cell"); delete el.dataset.fleshed; delete el.dataset.look; },
  };
  // One canvas. The cell is copied whole once; after that only its folds are copied again, with their light laid over.
  function paint(whole, now = 0, run = false, boost = 0) {
    const p = t.pic, F = p.frames, n = F.length; if (whole) { g.clearRect(0, 0, p.W, p.H); g.drawImage(p.base, 0, 0); }
    if (!n) return;
    if (!whole) { g.clearRect(p.fx, p.fy, p.fw, p.fh); g.drawImage(p.base, p.fx, p.fy, p.fw, p.fh, p.fx, p.fy, p.fw, p.fh); }
    const at = run ? (now + t0) / 1000 / SECS[o.state] % 1 : REST[o.state] ?? 0, f = at * n, i = Math.floor(f) % n, snap = o.state === "testing", a = snap ? Math.max(0, (f - i - .75) / .25) : f - Math.floor(f);
    const dim = o.state === "waiting" ? (run ? .12 + .4 * (.5 - .5 * Math.cos(at * Math.PI * 2)) : .3) : o.live ? 1 : .35, put = (im, k) => { if (k > .01) { g.globalAlpha = Math.min(1, k); g.drawImage(im, p.fx, p.fy, p.fw, p.fh); } };
    g.globalCompositeOperation = dayAt(el) ? "source-atop" : "lighter"; put(F[i], (1 - a) * dim); put(F[(i + 1) % n], a * dim); if (boost) put(F[i], boost * .7); g.globalAlpha = 1; g.globalCompositeOperation = "source-over";
  }
  all.add(t); owner.set(el, t); eye?.observe(el); rule?.observe(el); t.fit(); return t;
}

// What the agents page knows, as a state you can see.
const HOW = { read: "reading", look: "reading", search: "reading", browse: "reading", write: "writing", test: "testing", run: "running", think: "running", message: "writing", wait: "waiting" };
export const lookOf = (state, kind) => (state === "working" ? HOW[kind] || "running" : state === "waiting" || state === "stuck" ? "needs" : state === "done" || state === "your_turn" ? "finished" : "waiting");

// ---------- a wall of them ----------
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`), walls = new WeakMap();
const words = (c) => `${c.mark || ""}<span class="cell-words"><b class="cell-name">${esc(c.title)}</b><span class="cell-doing">${esc(c.doing)}</span>${c.steps?.length ? `<span class="cell-steps">${c.steps.map((s) => `<span>${esc(s)}</span>`).join("")}</span>` : ""}${c.note ? `<span class="cell-note">${esc(c.note)}</span>` : ""}</span>`;
// Cells as they pack in a brain: uneven columns, uneven heights, no line running through. On a narrow page, one under the other.
const spread = (i, n) => { const h = Math.imul(i * 7 + n * 13 + 5, 2654435761) >>> 16; return (h % 1000) / 1000; };
export function pack(box, { min = 330, most = 4, high = 176, low = 144 } = {}) {
  const had = box._pack; box._pack = () => {
    const kids = [...box.children].filter((k) => k.offsetParent), n = kids.length, W = box.clientWidth; if (!n || !W) return;
    const c = n < 3 ? Math.max(1, Math.min(n, Math.floor(W / min))) : Math.max(1, Math.min(Math.floor(W / min), most, Math.max(2, Math.ceil(n / 2.4)))), key = `${W}|${n}|${c}|${kids.map((k) => (k.querySelector(".cell-acts:not(:empty)") ? 1 : 0)).join("")}`; if (key === box._key) return; box._key = key;
    box.toggleAttribute("data-packed", c > 1);
    if (c === 1) { box.style.gridTemplateColumns = box.style.gridTemplateRows = ""; for (const k of kids) k.style.gridArea = ""; }
    else {
      const count = Array(c).fill(Math.floor(n / c)), mid = [...count.keys()].sort((a, b) => Math.abs(a - (c - 1) / 2) - Math.abs(b - (c - 1) / 2) || b - a); for (let i = 0; i < n % c; i++) count[mid[i]]++;
      const tall = Math.max(...count) * high, unit = tall / 60; box.style.gridTemplateColumns = count.map((_, i) => `${(1 + .34 * (spread(i, n) - .5)).toFixed(3)}fr`).join(" "); box.style.gridTemplateRows = `repeat(60, minmax(${unit}px, auto))`;
      let i = 0; count.forEach((q, col) => { const w = Array.from({ length: q }, (_, r) => 1 + .62 * (spread(r + col * 5, n + 3) - .5) + (kids[i + r].querySelector(".cell-acts:not(:empty)") ? .5 : 0) - (kids[i + r].dataset.state === "waiting" ? .35 : 0)), sum = w.reduce((a, b) => a + b, 0), floor = Math.min(Math.ceil(low / unit), Math.floor(60 / q)), span = w.map((v) => Math.max(floor, Math.round(v / sum * 60))); while (span.reduce((a, b) => a + b, 0) !== 60) { const over = span.reduce((a, b) => a + b, 0) > 60, k = span.indexOf(over ? Math.max(...span) : Math.min(...span)); span[k] += over ? -1 : 1; } let at = 1; for (const v of span) { kids[i++].style.gridArea = `${at} / ${col + 1} / span ${v} / auto`; at += v; } });
    }
    for (const k of kids) owner.get(k)?.fit();
  };
  box._key = ""; box._pack(); if (!had && rule) new ResizeObserver(() => box._pack()).observe(box);
}
export function cells(box, list, { onOpen, size } = {}) {
  let wall = walls.get(box);
  if (!wall) {
    wall = { mine: new Map() }; walls.set(box, wall); box.classList.add("cells");
    box.addEventListener("click", (e) => { const li = e.target.closest("[data-cell]"); if (li && wall.onOpen && !e.target.closest(".cell-acts") && !e.ctrlKey && !e.metaKey) { e.preventDefault(); wall.onOpen(li.dataset.cell); } });
  }
  wall.onOpen = onOpen; const { mine } = wall, held = document.activeElement?.closest?.("[data-cell]")?.dataset.cell;
  let moved = false; for (const [id, c] of mine) if (!list.some((x) => x.id === id)) { moved = true; c.t.remove(); c.li.remove(); mine.delete(id); }
  list.forEach((c, i) => {
    let m = mine.get(c.id); const html = words(c);
    if (!m) { const li = document.createElement("li"); li.dataset.cell = c.id; li.innerHTML = `<a class="cell-hit"></a><span class="cell-acts"></span>`; m = { li, hit: li.firstChild, acts: li.lastChild, html: "", doing: c.doing, a: "" }; mine.set(c.id, m); }
    if (c.href) m.hit.href = c.href; else m.hit.removeAttribute("href"); if (m.html !== html) m.hit.innerHTML = m.html = html; if (m.a !== (c.actions || "")) m.acts.innerHTML = m.a = c.actions || "";
    m.li.dataset.state = c.state;
    if (box.children[i] !== m.li && (moved = true)) box.insertBefore(m.li, box.children[i] || null);
    const look = { state: c.state, area: c.area, live: !!c.live, seed: c.id, lit: c.lit ?? 1 }; if (m.t) m.t.set(look); else m.t = tissue(m.li, look);
    if (m.doing !== c.doing) { m.doing = c.doing; m.t.surge(); }
  });
  if (moved) box._key = ""; // new places, even when there are as many as before
  if (wall.box) box._pack(); else { wall.box = true; pack(box, size); }
  if (held && document.activeElement?.closest?.("[data-cell]")?.dataset.cell !== held) mine.get(held)?.hit.focus({ preventScroll: true });
  return { get: (id) => mine.get(id)?.t, clear() { for (const c of mine.values()) { c.t.remove(); c.li.remove(); } mine.clear(); } };
}
