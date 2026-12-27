// The climb: where the money is, where it has to be, and the line between, as one deterministic SVG.
// plan() does the maths, draw() turns it into markup. Neither touches the page, so node can test both.
import { cash, cashShort, dateLong, dateShort, dayNum, isoOf, known, monthName } from "./format.js";

const x1 = (n) => +n.toFixed(1);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

// Clean history: real numbers on real days, not in the future, in order, the last one of a day wins.
export function cleanHistory(list, today) {
  const by = new Map();
  for (const p of list || []) {
    const d = dayNum(p?.at);
    if (d != null && d <= today && known(p.mrr)) by.set(d, Math.max(0, p.mrr));
  }
  return [...by].sort((a, b) => a[0] - b[0]).map(([d, v]) => ({ d, v }));
}
// MRR holds until it changes, so the value on a day is the last one before it.
export function valueAt(hist, d) {
  let v = 0;
  for (const p of hist) { if (p.d > d) break; v = p.v; }
  return v;
}

// state: "nogoal" | "climb" | "reached" | "late" (the date has passed, the goal has not been met)
export function where(m, todayIso) {
  const today = dayNum(todayIso), goal = known(m?.goal?.mrr) && m.goal.mrr > 0 ? m.goal.mrr : null, end = dayNum(m?.goal?.by);
  const current = known(m?.mrr?.current) ? m.mrr.current : null;
  const state = goal == null || end == null ? "nogoal" : current != null && current >= goal ? "reached" : end <= today ? "late" : "climb";
  const days = end == null ? null : Math.max(0, end - today);
  const short = goal == null || current == null ? null : Math.max(0, goal - current);
  // From nothing when nothing is logged: that is the steepest it can be, and the screen says so.
  const needed = state === "climb" ? (goal - (current ?? 0)) / (days / 7) : null;
  return { state, today, goal, end, current, days, weeks: days == null ? null : days / 7, short, needed };
}

export function plan(m, { w, h, today, pegs = [] }) {
  const at = where(m, today);
  if (at.state === "nogoal") return { ...at, w, h };
  const { today: now, goal, end, current } = at;
  const wide = w >= 720;
  const hist = cleanHistory(m.mrr?.history, now);
  if (current != null) {
    const last = hist[hist.length - 1];
    if (last?.d === now) last.v = Math.max(0, current); else hist.push({ d: now, v: Math.max(0, current) });
  }
  const cleanPegs = pegs.filter((p) => known(p.d)).map((p) => ({ ...p, d: Math.min(p.d, now) }));
  const d0 = Math.min(now, end, ...hist.map((p) => p.d), ...cleanPegs.map((p) => p.d));
  const d1 = Math.max(now, end, d0 + 1);
  const L = wide ? 44 : 28, face = wide ? 92 : 34, top = wide ? 66 : 54, base = h - 54, xs = w - face - 4;
  const ymax = Math.max(goal, ...hist.map((p) => p.v));
  const X = (d) => L + ((d - d0) / (d1 - d0)) * (xs - L);
  const Y = (v) => base - (v / ymax) * (base - top);
  const here = { x: X(now), y: Y(Math.max(0, current ?? 0)) };
  const summit = { x: X(end), y: Y(goal) };
  const need = (d) => (at.state !== "climb" || d < now || d > end ? null : (current ?? 0) + ((goal - (current ?? 0)) * (d - now)) / (end - now));
  const months = [];
  const first = new Date(d0 * 864e5);
  for (let i = 0, y = first.getUTCFullYear(), k = first.getUTCMonth(); i < 600; i++) {
    const d = Date.UTC(y, k + i, 1) / 864e5;
    if (d > d1) break;
    if (d > d0) months.push({ d, x: X(d), name: monthName(d), year: new Date(d * 864e5).getUTCFullYear() });
  }
  // One thread for each week left, as tall as the MRR that week asks for.
  const weeks = [];
  if (at.state === "climb") for (let d = now + 7; d < end; d += 7) weeks.push({ d, x: X(d), y: Y(need(d)) });
  const camps = [];
  if (at.state === "climb") for (const k of wide ? [0.25, 0.5, 0.75] : [0.5, 0.75]) {
    const v = goal * k, from = current ?? 0;
    if (v <= from + goal * 0.06) continue;
    const d = now + ((v - from) / (goal - from)) * (end - now);
    camps.push({ d, v, x: X(d), y: Y(v) });
  }
  return {
    ...at, w, h, wide, L, face, top, base, hist, d0, d1, X, Y, here, summit, need, months, weeks, camps,
    dayAt: (x) => Math.max(d0, Math.min(d1, Math.round(d0 + ((x - L) / (xs - L)) * (d1 - d0)))),
    pegs: cleanPegs.map((p) => ({ ...p, x: X(p.d), y: Y(valueAt(hist, p.d)) })),
  };
}

// The path you have walked: flat until the number changes, then straight up or down.
export function walked(p) {
  if (!p.hist?.length) return "";
  let d = `M${x1(p.X(p.hist[0].d))} ${x1(p.Y(p.hist[0].v))}`;
  for (const q of p.hist.slice(1)) d += `H${x1(p.X(q.d))}V${x1(p.Y(q.v))}`;
  return d;
}

const SIT = `<circle cx="0" cy="-28" r="5.5" class="fig-head"/><path d="M0 -22V-9M0 -18L-10 -7M0 -18L10 -7M-13 -1Q-4 -10 0 -8Q4 -10 13 -1M-11 0H11"/>`;
const STAND = `<circle cx="0" cy="-32" r="5.5" class="fig-head"/><path d="M0 -26V-12L-5 0M0 -12L5 0M0 -22L-7 -14M0 -22L8 -28"/>`;

export function draw(p, currency) {
  if (p.state === "nogoal") return "";
  const { w, h, base, here, summit, wide } = p, f = x1, out = [];
  const foot = p.state === "climb" ? summit : { x: here.x, y: here.y };
  const down = foot.x + p.face;
  const path = walked(p), startX = p.hist.length ? p.X(p.hist[0].d) : here.x;
  const near = Math.abs(summit.x - here.x);
  // You are here: worked out first, so nothing else is written over it.
  const label = p.state === "reached" ? "You made the summit" : "You are here", sub = p.current == null ? wide ? "Base camp, nothing logged" : "Nothing logged yet" : `${cash(p.current, currency)} a month`;
  const lw = Math.max(label.length * 8, sub.length * 6.6), left = here.x > lw + 24;
  const rise = p.state === "climb" && !left ? ((here.y - summit.y) / Math.max(1, near)) * Math.max(0, lw - here.x) : 0;
  const ly = Math.max(16, here.y - Math.max(66, rise + 34)), fx = Math.max(15, here.x - (p.current == null ? 14 : 0));
  const box = { x0: left ? here.x - 14 - lw : 0, x1: left ? here.x : lw, y0: ly - 16, y1: ly + 22 };
  const free = (x0, x1, y) => x1 < box.x0 || x0 > box.x1 || y < box.y0 - 10 || y - 12 > box.y1;
  // A solid mountain, lit from the upper left like everything else here: a bright face, a dark far side, its shadow on the ground.
  out.push(`<defs><linearGradient id="m-face" x1=".35" y1="0" x2=".75" y2="1"><stop offset="0" class="lit"/><stop offset="1" class="mid"/></linearGradient><linearGradient id="m-side" x1="0" y1="0" x2="1" y2="1"><stop offset="0" class="mid"/><stop offset="1" class="dark"/></linearGradient><radialGradient id="m-shade"><stop offset="0" class="shade"/><stop offset="1" class="shade none"/></radialGradient></defs>`);
  if (p.state === "climb") out.push(`<ellipse class="cast" cx="${f((here.x + w) / 2)}" cy="${base + 2}" rx="${f((w - here.x) / 2)}" ry="9"/>`);
  // Ground you have climbed, then the paper mountain still ahead with its shaded far side.
  if (path) out.push(`<path class="done" d="${path}V${base}H${f(startX)}Z"/>`);
  if (p.state === "climb") {
    out.push(`<path class="paper" d="M${f(here.x)} ${f(here.y)}L${f(summit.x)} ${f(summit.y)}V${base}H${f(here.x)}Z"/><path class="edge" d="M${f(here.x)} ${f(here.y + 1.5)}L${f(summit.x)} ${f(summit.y + 1.5)}"/>`);
    out.push(`<path class="weeks" d="${p.weeks.map((k) => `M${f(k.x)} ${f(k.y)}V${base}`).join("")}"/>`);
  }
  const drop = base - foot.y;
  if (p.state !== "late" && drop > 4) out.push(`<path class="far" d="M${f(foot.x)} ${f(foot.y)}L${f(foot.x + p.face * 0.34)} ${f(foot.y + drop * 0.3)}L${f(foot.x + p.face * 0.5)} ${f(foot.y + drop * 0.62)}L${f(down)} ${base}H${f(foot.x)}Z"/>`);
  out.push(`<path class="ground" d="M0 ${base}H${w}"/>`);

  // Real months along the ground. Names thin out before they can touch.
  const gap = p.months.length > 1 ? p.months[1].x - p.months[0].x : 999, every = Math.max(1, Math.ceil(32 / gap));
  p.months.forEach((k, i) => {
    out.push(`<path class="tick" d="M${f(k.x)} ${base}v7"/>`);
    if (i % every === 0 && k.x < w - 26) out.push(`<text class="mon" x="${f(k.x + 4)}" y="${base + 17}">${k.name}${gap > 74 && k.name === "Jan" ? ` ${k.year}` : ""}</text>`);
  });
  if (near > 190) out.push(`<text class="key" x="${f(Math.max(0, here.x - (here.x > 90 ? 40 : here.x)))}" y="${base + 40}">Today, ${dateShort(isoOf(p.today))}</text>`);
  else if (near > 50 && here.x > 110) out.push(`<text class="key" text-anchor="end" x="${f(Math.min(here.x, w - 120))}" y="${base + 40}">Today</text>`);
  // When the date has passed the summit stands in the past, so its date goes under it.
  const endX = p.state === "climb" || summit.x > w - 120 ? w : Math.max(100, summit.x + 40);
  out.push(`<text class="key" text-anchor="end" x="${f(endX)}" y="${base + 40}">${dateShort(isoOf(p.end), "0000")}</text>`);

  if (p.state === "climb") {
    // Never through the little person, a peg, or the name of where you are.
    const mark = (c) => `${cashShort(c.v, currency)} by ${dateShort(isoOf(c.d), isoOf(c.d))}`.length * 7.4 + 14, hits = (c, x, y0, y1) => c.x > x - 16 && c.x - mark(c) < x + 16 && c.y > y0 - 4 && c.y - 14 < y1;
    for (const c of p.camps) if (free(c.x - mark(c), c.x, c.y) && c.x - mark(c) > 0 && !hits(c, fx, here.y - 42, here.y) && !p.pegs.some((g) => hits(c, g.x, g.y - 24, g.y))) out.push(`<path class="tick strong" d="M${f(c.x - 5)} ${f(c.y)}h10"/><text class="camp" text-anchor="end" x="${f(c.x - 12)}" y="${f(c.y)}"><tspan class="camp-v">${cashShort(c.v, currency)}</tspan> by ${dateShort(isoOf(c.d), isoOf(c.d))}</text>`);
    out.push(`<path class="need" d="M${f(here.x)} ${f(here.y)}L${f(summit.x)} ${f(summit.y)}"/>`);
    // How far it still is, written inside the mountain beside the drop it measures.
    const size = wide ? 28 : 21, words = cash(p.short ?? p.goal, currency), tw = words.length * size * 0.66, slope = (here.y - summit.y) / Math.max(1, near);
    const bx = summit.x - (wide ? 18 : 8), right = bx - (wide ? 16 : 8);
    const y0 = Math.min(base - 10, Math.max((summit.y + here.y) / 2 + size / 2, summit.y + slope * (tw + summit.x - right) + size + 26));
    out.push(`<path class="gap" d="M${f(bx - 5)} ${f(summit.y + slope * (summit.x - bx) + 8)}h10M${f(bx)} ${f(summit.y + slope * (summit.x - bx) + 8)}V${f(here.y)}M${f(bx - 5)} ${f(here.y)}h10"/>`);
    out.push(`<rect class="hush" x="${f(right - tw - 6)}" y="${f(y0 - size - 16)}" width="${f(tw + 10)}" height="${f(size + 24)}"/>`);
    out.push(`<text class="gap-t" text-anchor="end" x="${f(right)}" y="${f(y0 - size - 1)}">${p.short == null ? "Still to climb" : "Short by"}</text><text class="gap-n" text-anchor="end" x="${f(right)}" y="${f(y0)}" style="font-size:${size}px">${words}</text>`);
  } else if (p.state === "late") {
    out.push(`<path class="need" d="M${f(summit.x)} ${base}V${f(summit.y)}"/>`);
  } else {
    const gy = p.Y(p.goal);
    out.push(`<path class="need" d="M0 ${f(gy)}H${w}"/><text class="camp" x="0" y="${f(gy - 8)}">Goal, <tspan class="camp-v">${cash(p.goal, currency)}</tspan></text>`);
  }
  if (path) out.push(`<path class="walked" d="${path}"/>`);

  // Won deals are pegs in the rock, in the colour of the stream they came from.
  let lastX = -999;
  for (const g of [...p.pegs].sort((a, b) => a.x - b.x)) {
    out.push(`<g class="peg" style="--th:${esc(g.color || "var(--t-graphite)")}"><title>${esc(g.name)}${known(g.mrr) ? `, ${cash(g.mrr, currency)} a month` : ""}</title><path d="M${f(g.x)} ${f(g.y)}v-15"/><circle cx="${f(g.x)}" cy="${f(g.y - 18)}" r="4.5"/></g>`);
    if (wide && here.x - g.x > 130 && g.x - lastX > 130) { out.push(`<text class="mon" x="${f(g.x + 8)}" y="${f(g.y - 14)}">${esc(g.name.length > 18 ? `${g.name.slice(0, 17)}…` : g.name)}</text>`); lastX = g.x; }
  }

  // Summit flag.
  if (p.state !== "reached") {
    out.push(`<path class="pole" d="M${f(summit.x)} ${f(summit.y)}v-26"/><path class="flag" d="M${f(summit.x)} ${f(summit.y - 26)}l${wide ? 22 : 16} 6l-${wide ? 22 : 16} 6z"/>`);
    const ax = summit.x > w * 0.55 ? { a: "end", x: summit.x - 10 } : { a: "start", x: summit.x + (wide ? 30 : 22) };
    out.push(`<text class="sum" text-anchor="${ax.a}" x="${f(ax.x)}" y="${f(summit.y - 20)}">${cash(p.goal, currency)}</text>`);
  }

  if (left) out.push(`<text class="here" text-anchor="end" x="${f(here.x - 14)}" y="${f(ly)}">${label}</text><text class="mon" text-anchor="end" x="${f(here.x - 14)}" y="${f(ly + 16)}">${sub}</text>`);
  else out.push(`<text class="here" x="0" y="${f(ly)}">${label}</text><text class="mon" x="0" y="${f(ly + 16)}">${sub}</text>`);
  out.push(`<g class="fig" transform="translate(${f(fx)} ${f(here.y - 1.5)})">${p.current == null ? SIT : STAND}</g>`);
  out.push(`<g class="cur" hidden></g>`);
  return `<svg viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" role="img" aria-label="${esc(describe(p, currency)[0])}">${out.join("")}</svg>`;
}

// The same drawing in sentences. The first one stands alone as the picture's label.
export function describe(p, currency) {
  if (p.state === "nogoal") return ["No goal is set, so there is no climb to draw."];
  const goal = `${cash(p.goal, currency)} a month by ${dateLong(isoOf(p.end))}`, out = [];
  if (p.state === "reached") out.push(`Goal reached: ${cash(p.current, currency)} a month, against a goal of ${goal}.`);
  else if (p.current == null) out.push(`Base camp: no monthly revenue is logged yet. The goal is ${goal}.`);
  else out.push(`You are at ${cash(p.current, currency)} a month, short by ${cash(p.short, currency)}. The goal ${p.state === "late" ? "was" : "is"} ${goal}.`);
  if (p.state === "late") out.push("The date has passed. Set a new one to get a line to follow.");
  if (p.needed != null) out.push(`The required line rises ${cash(Math.ceil(p.needed), currency)} a week for ${plainWeeks(p.days / 7)}${p.current == null ? ", counted from nothing" : ""}.`);
  for (const c of p.camps || []) out.push(`${cash(c.v, currency)} a month by ${dateLong(isoOf(c.d))}.`);
  return out;
}
export const plainWeeks = (w) => { if (!known(w)) return "the time left"; const n = Math.max(1, Math.round(w)); return `${n} week${n === 1 ? "" : "s"}`; };
