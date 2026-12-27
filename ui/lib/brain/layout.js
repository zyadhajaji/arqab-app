// Where everything hangs. Pure functions: the same things in always give the same wall out, so a cell
// is found in the same place on every visit. Nothing here touches the page; layout.test runs it in node.
//
// The wall is a set of columns, like pages pinned side by side. Each area of the company gets a run of columns.
// Projects go up first and never depend on notes, so a new memory cannot push a project somewhere else.
import { ADV, CHARS } from "./metrics.js";

const INDEX = new Map([...CHARS].map((c, i) => [c, i]));
const TRACK = 0; // the letter-spacing the names are set with, in em

// The same text always gives the same number between 0 and 1.
export function hash(s) {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  h ^= h >>> 15; h = Math.imul(h, 2246822507); h ^= h >>> 13;
  return (h >>> 0) / 4294967296;
}
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

// ---------- type ----------
const ems = new Map();
export function measure(text, size) {
  let em = ems.get(text);
  if (em === undefined) {
    em = 0;
    for (const c of text) if (c !== GLUE) em += (ADV[INDEX.get(c)] ?? 640) / 1000 + TRACK;
    if (ems.size > 6000) ems.clear();
    ems.set(text, em);
  }
  return em * size;
}
// "Care portal (Studio + Client)" is too much for a cover; the full name is in the panel.
export const cover = (name) => String(name || "").replace(/\s*[([][^)\]]*[)\]]\s*/g, " ").trim() || String(name || "Untitled");
// A name may also break after a slash or a hyphen. GLUE marks those places: no space is printed there.
const GLUE = "\u2060";
const words = (text) => text.replace(/([/\-_])(?=[^\s/\-_])/g, `$1${GLUE} `).split(/\s+/).filter(Boolean);
const join = (a, b) => (!a ? b : a.endsWith(GLUE) ? a.slice(0, -1) + b : `${a} ${b}`);
const bare = (lines) => lines.map((l) => l.replaceAll(GLUE, ""));
function wrap(list, size, w) {
  const lines = [];
  let line = "";
  for (const word of list) {
    if (measure(word, size) > w) return null;
    const next = join(line, word);
    if (line && measure(next, size) > w) { lines.push(line); line = word; } else line = next;
  }
  if (line) lines.push(line);
  return bare(lines);
}
function clip(text, size, w) {
  let t = text.replaceAll(GLUE, "");
  while (t.length > 1 && measure(`${t}…`, size) > w) t = t.slice(0, -1);
  return `${t.trimEnd()}…`;
}
// "R&D / experiments" where only "R&D" fits. Names are set at 14 px, semibold: a little wider than the letters measured here.
const shortArea = (name, w) => { const wide = (t) => measure(t, 14) * 1.06 > w; if (!wide(name)) return name; const first = name.split(/\s*[/,(]\s*|\s+(?:&|and)\s+/)[0]; return wide(first) ? name : first; };
export const LEAD = 1.2; // line height of a name
// Set a name as large as its cell allows, within a size or two: nothing on this wall shouts.
export function fitTitle(name, w, h, { min = 12, max = 17, lines: most = 4 } = {}) {
  const list = words(cover(name));
  for (let size = max; size >= min; size -= 0.5) {
    const lines = wrap(list, size, w);
    if (lines && lines.length <= most && lines.length * size * LEAD <= h) return { lines, size, cutShort: false };
  }
  // Nothing fits even at the smallest size: keep the first lines and say there is more.
  const keep = Math.max(1, Math.min(most, Math.floor(h / (min * LEAD))));
  const lines = [];
  for (const word of list) {
    const at = lines.length - 1, next = join(lines[at] || "", word);
    if (at >= 0 && measure(next, min) <= w) lines[at] = next;
    else lines.push(measure(word, min) > w ? clip(word, min, w) : word);
  }
  const short = lines.length > keep;
  if (short) { lines.length = keep; lines[keep - 1] = clip(lines[keep - 1], min, w); }
  return { lines: bare(lines), size: min, cutShort: short || lines.some((l) => l.endsWith("…")) };
}
// A note is reading text: one size, up to `most` lines.
export function fitNote(text, w, size, most) {
  const lines = [];
  for (let word of words(String(text || "Untitled"))) {
    if (measure(word, size) > w) word = clip(word, size, w);
    const at = lines.length - 1, next = join(lines[at] || "", word);
    if (at >= 0 && measure(next, size) <= w) lines[at] = next; else lines.push(word);
  }
  const cutShort = lines.length > most;
  if (cutShort) { lines.length = most; lines[most - 1] = clip(lines[most - 1], size, w); }
  return { lines: bare(lines), cutShort };
}

// ---------- how fresh, how heavy ----------
// 0: work in the last 48 hours. 1: two weeks. 2: two months. 3: older, or never seen.
export function fresh(at, now) {
  if (!at) return 3;
  const d = (now - at) / 86400;
  return d <= 2 ? 0 : d <= 14 ? 1 : d <= 60 ? 2 : 3;
}
export const THREAD = [ // slack is extra length over the straight line
  { slack: 0.012, width: 1.5, alpha: 0.95 },
  { slack: 0.05, width: 1.15, alpha: 0.8 },
  { slack: 0.11, width: 0.95, alpha: 0.62 },
  { slack: 0.19, width: 0.75, alpha: 0.5 },
];
// The biggest names are a size larger than the rest, and no more than that. What has no area yet is the quietest.
function tiers(projects) {
  const order = [...projects].sort((a, b) => b.weight - a.weight || (a.id < b.id ? -1 : 1));
  const n = order.length, out = new Map();
  order.forEach((p, i) => out.set(p.id, p.done || !p.area || p.area === "none" ? 3 : i < n * 0.32 ? 1 : i < n * 0.62 ? 2 : 3));
  return out;
}
const COVER = [ // max and min type size, title height allowed, room for the body, by tier
  { max: 17, min: 15, title: 62, body: 0, pad: 13, meta: 19 }, // not used now: no name spans two columns
  { max: 17, min: 14, title: 62, body: 0, pad: 13, meta: 19 },
  { max: 16, min: 13.5, title: 58, body: 0, pad: 12, meta: 19 },
  { max: 15, min: 13, title: 54, body: 0, pad: 11, meta: 18 },
];
// Whose it is and how it stands: "Products, 3 at work", "Crumbledesk, yesterday". Neither half is ever cut or left out: too wide for one
// line, they stand on two.
export const META = 15;
const twoLines = (meta, room) => !!meta && meta.includes(", ") && measure(meta, 12.5) * 1.06 > room;
const papers = new Map();
function paper(p, tier, w, s) {
  const key = `${p.label}|${tier}|${w}|${s.toFixed(2)}|${p.id}|${p.meta || ""}`;
  if (!papers.has(key)) { if (papers.size > 8000) papers.clear(); papers.set(key, sizeUp(p, tier, w, s)); }
  return papers.get(key);
}
function sizeUp(p, tier, w, s) {
  const c = COVER[tier], pad = c.pad;
  const opts = { min: c.min, max: clamp(c.max * s, c.min, c.max), lines: tier === 2 || tier === 1 ? 4 : 3 };
  let title = fitTitle(p.label, w - pad * 2, c.title * s, opts);
  // A long name gets more paper rather than fewer letters.
  if (title.cutShort) title = fitTitle(p.label, w - pad * 2, 60, { ...opts, min: 12, max: c.min, lines: 5 });
  const two = twoLines(p.meta, w - pad * 2), h = pad * 2 + title.lines.length * title.size * LEAD + c.meta + (two ? META : 0) + c.body * s * (0.7 + hash(`${p.id}b`) * 0.6);
  return { w, h: Math.round(h), title, pad, two };
}
export const NOTE = { size: 12.5, lead: 15, pad: 9, meta: 15, lines: 3 };
// A note that is new is what the Mind is looked at for: the size of a name, and as many lines as its title needs.
export const NEWS = { size: 14, lead: 17, pad: 12, meta: 17, lines: 7 };
export function note(m, w, as = NOTE) {
  const mark = m.kind === "question" ? 22 : 0; // a question carries a big question mark beside its text
  const t = fitNote(m.label, (w - as.pad * 2 - mark) / (as === NEWS ? 1.05 : 1), as.size, as.lines);
  const two = as === NEWS && twoLines(m.meta, w - as.pad * 2);
  return { w, two, h: Math.round(as.pad * 2 + t.lines.length * as.lead + as.meta + (two ? META : 0)), title: { ...t, size: as.size }, pad: as.pad, lead: as.lead };
}

// ---------- what the threads lead to ----------
// On the map it is the seated figure, in the Mind's own view the brain itself. Both stand clear of the talk bar.
export const FIGURE = { w: 440, h: 400, head: { x: 220, y: 74 }, r: 46 }; // the drawing's own units
export const WIDE = 1.3; // a brain is wider than it is tall: `r` is half its height, r * WIDE half its width
const STEM = 1.27;
const TALK = 118; // the talk bar along the bottom of the window
export function figurePlace(w, h, compact, person = null) {
  // The picture has air under the feet, so it sits lower and larger than the drawing.
  const tall = compact ? clamp(h * (person ? 0.46 : 0.4), 180, person ? 290 : 230) : clamp(h * (person ? 0.48 : 0.36), 236, person ? 500 : 400), k = tall / FIGURE.h, at = person?.head || { ...FIGURE.head, r: FIGURE.r }, r = at.r * k;
  // A person sits on the floor above the talk bar, whole: the ground of the picture is measured, not guessed.
  const x = w / 2 - (FIGURE.w * k) / 2, y = person ? h - (compact ? 16 : TALK + 8) - (person.ground.y + 14) * k : h - tall - (compact ? 2 : TALK - 14);
  return { x, y, k, w: FIGURE.w * k, h: tall, head: { x: x + at.x * k, y: y + at.y * k, r, rx: r * 0.92, ry: r * 0.92 } };
}
export function mindPlace(w, h, compact) {
  // The stem hangs a quarter of `r` below the brain, and has to end above the talk bar too.
  const r = compact ? clamp(Math.min((h - 236) * 0.4, w * 0.245), 56, 128) : clamp(Math.min(h * 0.175, w * 0.125, (h - 430) * 0.4), 80, 230), y = h - r * STEM - (compact ? 6 : TALK);
  return { x: w / 2 - r * WIDE, y: y - r, w: r * WIDE * 2, h: r * 2, head: { x: w / 2, y, r, rx: r * WIDE * 0.86, ry: r * 0.8 } };
}

// ---------- the wall ----------
// areas: [{ id, name }] in order. projects: [{ id, label, area, weight, at, done }].
// memories: [{ id, label, kind, area, project, at, created, pinned, near }]; `near` = shown before zooming in.
// Type never drops below 11 px to make room. Instead each area's smallest projects go under one cell, "and 9 more":
// first the parked ones with a chat or less, and only as many more as it takes for the rest to hang comfortably.
export function layout(args) {
  if (args.compact) {
    // What is new hangs first, the projects under it, and with news only a few of those: the fewer cells, the softer the threads.
    // One or two fewer still on a short phone, so the cell that says how many are missing is always there.
    const news = (args.memories || []).filter((m) => m.near).sort((a, b) => (b.at || 0) - (a.at || 0) || (a.id < b.id ? -1 : 1)).slice(0, NEW_MOST).map((m) => ({ ...m, note: true }));
    const all = args.w > 560 ? PHONE * 2 + 1 : news.length ? Math.max(1, 4 - news.length) : !args.mind && args.projects.length <= FULL ? FULL : PHONE;
    for (let n = all; ; n--) { const projects = [...news, ...few(args, n)], wall = hangAll({ ...args, projects, memories: [], tucked: new Map() }, true); if (n <= 1 || wall.clips.length === projects.length) return wall; }
  }
  let wall = null;
  // The calm wall: only what is alive hangs on its own. Each area's quiet projects wait under one cell, and hang small
  // beside it for whoever zooms in. When even that does not fit, the wall is hung as if everything were asked for.
  if (args.quiet?.size) {
    wall = hangAll({ ...args, tucked: tuck(args.projects, "quiet", args.quiet), least: 0.6, most: 1.15 });
    if (wall) return wall;
  }
  for (const [level, least] of [[0, 0.85], [1, 0.85], [2, 0.8], [3, 0.6], [4, 0.6]]) {
    wall = hangAll({ ...args, tucked: tuck(args.projects, level), least }, level === 4);
    if (wall) return wall;
  }
}
// A phone shows five projects in two columns, wide enough to say whose colour it is: agents at work first, then Now, then
// the heaviest. The rest wait under one cell, so the brain has the other half of the picture.
const PHONE = 5, FULL = 8;
export const NEW_MOST = 4; // new notes on a phone, two rows; a wide wall takes twice as many. The line above says how many there are
// up to eight are all shown on the Map where they fit: "and 2 more" would take the place of one of the two
// The opening between the columns of a phone, row by row: it widens on the way down and sways, so the threads fall like hair.
const OPEN = [[20, 0], [40, 9], [84, -9], [104, 7]];
function few({ projects, quiet, areas = [] }, n) {
  const order = [...projects].sort((a, b) => !!b.keep - !!a.keep || !!quiet?.has(a.id) - !!quiet?.has(b.id) || (b.status === "now") - (a.status === "now") || b.weight - a.weight || (a.id < b.id ? -1 : 1));
  // Which five can change; where they hang does not: area by area, the way the areas lie on the brain, then by name.
  const at = (p) => { const i = areas.findIndex((a) => a.id === p.area); return i < 0 ? 99 : i; }, still = (l) => [...l].sort((a, b) => at(a) - at(b) || a.label.localeCompare(b.label) || (a.id < b.id ? -1 : 1));
  const own = order.slice(n); if (own.length < 2) return still(order);
  return [...still(order.slice(0, n)), { id: stackId("all"), label: `and ${own.length} more`, area: null, weight: -1, at: null, done: true, stack: own.map((p) => p.id) }];
}
export const stackId = (area) => `s:${area}`;
function tuck(projects, level, quiet) {
  const out = new Map(), by = new Map();
  for (const p of projects) { if (!by.has(p.area)) by.set(p.area, []); by.get(p.area).push(p); }
  for (const [area, own] of [...by].sort((a, b) => (a[0] < b[0] ? -1 : 1))) {
    if (level === "quiet") { const rest = own.filter((p) => quiet.has(p.id) && !p.keep); if (rest.length) out.set(area, rest.sort((a, b) => b.weight - a.weight || (a.id < b.id ? -1 : 1))); continue; }
    own.sort((a, b) => b.weight - a.weight || (a.id < b.id ? -1 : 1));
    const small = own.filter((p, i) => i > 0 && !p.keep && (p.done || ((p.chats || 0) <= [1, 3, 8, 1e9, 1e9][level] && (level === 4 || (p.status !== "now" && p.status !== "next")))));
    if (small.length > 1) out.set(area, small);
  }
  return out;
}
function hangAll({ areas, projects: every, tucked, memories = [], w, h, now, mind = false, compact = false, person = null, top = 0, floor = 0, least = 0.6, most = 1.5 }, anyway) {
  const under = new Set([...tucked.values()].flat().map((p) => p.id));
  const projects = every.filter((p) => !under.has(p.id)).concat([...tucked].map(([area, own]) => ({ id: stackId(area), label: every.some((p) => p.area === area && !under.has(p.id)) ? `and ${own.length} more` : `${own.length} project${own.length === 1 ? "" : "s"}`, area, weight: -1, at: null, done: true, stack: own.map((p) => p.id) })));
  const fig = mind ? mindPlace(w, h, compact) : figurePlace(w, h, compact, person);
  const gap = 7, mx = compact ? 12 : 26;
  const tier = tiers(projects.filter((p) => !p.note));
  const y0 = top + (compact ? 6 : 28);
  // How low paper may hang at x: over the Mind it follows its curve, beside it lower and lower, never into the text on the floor.
  // Mind and Map keep every cell in the same place, so both leave room for the brain and for the figure.
  const heads = [[figurePlace(w, h, compact, person).head, false], [mindPlace(w, h, compact).head, true]];
  const low = (a, b) => Math.min(...heads.map(([head, brain]) => clear(a, b, head, brain)));
  const clear = (a, b, head, brain) => {
    const near = a <= head.x && b >= head.x ? 0 : Math.min(Math.abs(a - head.x), Math.abs(b - head.x)), headTop = head.y - head.r * 1.25;
    const { y, r } = head, inner = r * WIDE * 1.08, side = h - floor - (compact ? 60 : 70), top = y - r * 1.08 - 12;
    if (!brain) return near < r * 1.5 ? headTop - 16 : Math.max(headTop - 16, headTop + (side - headTop) * clamp((near - r * 1.5) / (w * 0.3), 0, 1));
    if (near < inner) return Math.min(side, y - Math.sqrt(1 - (near / inner) ** 2) * (y - top));
    return Math.max(Math.min(side, y), y + (side - y) * clamp((near - inner) / (w * 0.12), 0, 1));
  };

  // Which areas are here, in order, with anything that has no area last.
  const known = new Set(areas.map((a) => a.id));
  const list = [...areas, { id: "none", name: "Unsorted" }].map((a) => ({ ...a, own: projects.filter((p) => (known.has(p.area) ? p.area : "none") === a.id) })).filter((a) => a.own.length);
  let clips = [], cols = [], labels = [], spill = [];

  const build = (s) => {
    clips = []; cols = []; labels = []; spill = [];
    const target = clamp(w * 0.082, 108, 152);
    let K = Math.max(4, Math.floor((w - mx * 2 + gap) / (target + gap)));
    const sheet = (p, w) => paper(p, tier.get(p.id), w, s);
    const need = (a) => a.own.reduce((t, p) => t + (sheet(p, target).h + gap) * (tier.get(p.id) === 0 ? 1.5 : 1), 0);
    // Small neighbours share a column, one above the other.
    let groups = list.length ? list.map((a) => ({ areas: [a] })) : [{ areas: [] }];
    for (const g of groups) g.need = g.areas.reduce((t, a) => t + need(a), 0);
    const tall = h * 0.4;
    for (;;) {
      if (groups.length <= K / 2) break; // room for every area to have its own
      let at = -1, least = groups.length > K - 2 ? Infinity : tall * 0.62;
      for (let i = 0; i + 1 < groups.length; i++) { const sum = groups[i].need + groups[i + 1].need; if (sum < least) { least = sum; at = i; } }
      if (at < 0) break;
      groups.splice(at, 2, { areas: [...groups[at].areas, ...groups[at + 1].areas], need: least });
    }
    // Hand out the columns one at a time to whoever is most crowded.
    for (const g of groups) g.k = 1;
    // With room for all, every area has its own equal stretch of the wall, so it is in the same place on every visit.
    const even = groups.length > 0 && groups.length <= K / 2 && groups.every((g) => g.areas.length <= 1), slot = (w - mx * 2 + 2 * gap) / groups.length, cwEven = Math.floor((w - mx * 2 - (K - 1) * gap) / K), fits = even ? Math.max(1, Math.floor(slot / (cwEven + gap))) : Infinity;
    for (let left = K - groups.length; left > 0; left--) {
      // Never more columns than cells, or a cell could hang far from the name of its area.
      const open = groups.filter((g) => g.k < fits && g.k < g.areas.reduce((t, a) => t + a.own.length, 0)); if (!open.length) break;
      open.reduce((a, b) => (b.need / b.k > a.need / a.k ? b : a)).k++;
    }
    const least = even ? 0 : clamp(w * 0.012, 8, 24), cw = Math.floor((w - mx * 2 - (K - 1) * gap - (groups.length - 1) * least) / K);
    const used = groups.reduce((t, g) => t + g.k, 0), between = least + (groups.length < 2 ? 0 : ((K - used) * (cw + gap)) / (groups.length - 1));
    let x = mx, ok = true;
    for (const [gi, g] of groups.entries()) {
      const mine = []; if (even) x = mx + gi * slot;
      for (let i = 0; i < g.k; i++, x += cw + gap) {
        const drop = 0;
        const c = { x, w: cw, y: y0 + drop, low: low(x, x + cw), group: gi };
        mine.push(c); cols.push(c);
      }
      x += between;
      for (const a of g.areas) {
        // By name, so a project stays where it was when it is worked on. How fresh it is shows in how near it hangs.
        const items = [...a.own].sort((p, q) => !!p.stack - !!q.stack || (tier.get(p.id) !== 0) - (tier.get(q.id) !== 0) || p.label.localeCompare(q.label) || hash(p.id) - hash(q.id));
        const start = Math.min(...mine.map((c) => c.y)), own = mine.find((c) => c.y === start), startX = own.x; // the column under its name
        {
          const shared = g.areas.length > 1 && a !== g.areas[0];
          if (shared) for (const c of mine) c.y += 24;
          // A name may run on into the gap before the next area. One that is still too long is said shorter, never cut in a word.
          const room = shared ? cw + gap : g.k * (cw + gap) - gap + (even ? slot - g.k * (cw + gap) - gap : gi < groups.length - 1 ? gap + between - 8 : 0);
          labels.push({ id: a.id, name: a.name, short: shortArea(a.name, room), x: shared ? startX : mine[0].x, y: shared ? start + 3 : top + 8, w: Math.ceil(room) });
        }
        for (const p of items) {
          const t = tier.get(p.id);
          const turn = mine[items.indexOf(p) % mine.length];
          let c = even && turn.low - turn.y > 92 ? turn : p === items[0] || (g.areas.length > 1 && own.low - own.y > 84) ? own : mine.reduce((m, n) => (n.low - n.y > m.low - m.y + 1 ? n : m)), wide = cw, pair = null;
          if (t === 0 && mine.length > 1) {
            let i = 0, bestY = Infinity;
            for (let j = 0; j + 1 < mine.length; j++) { const y = Math.max(mine[j].y, mine[j + 1].y); if (y < bestY - 20) { bestY = y; i = j; } }
            c = mine[i]; pair = mine[i + 1]; wide = cw * 2 + gap;
          }
          const inset = 0;
          const box = sheet(p, wide - inset), y = Math.round(pair ? Math.max(c.y, pair.y) : c.y);
          if (y + box.h > (pair ? Math.min(c.low, pair.low) : c.low)) { ok = false; spill.push(p); continue; }
          const f = fresh(p.at, now);
          clips.push({ id: p.id, type: p.stack ? "stack" : "project", area: known.has(p.area) ? p.area : "none", tier: t, fresh: f, ...box, x: c.x + Math.round(hash(`${p.id}x`) * inset), y, scale: 1, near: true, rot: 0, ref: p });
          c.y = y + box.h + gap;
          if (pair) pair.y = c.y + hash(`${p.id}q`) * 5;
        }
      }
    }
    return ok;
  };
  // A phone: rows of cells, the opening between them wider in every row. `row` and `side` say where each thread may go (fan).
  const buildPhone = () => {
    clips = []; spill = []; labels = [];
    const K = Math.max(2, Math.floor((w - mx * 2 + 30) / 180)), S = (w - mx * 2) / K, most = K > 2 ? S * 0.26 : 999;
    cols = Array.from({ length: K }, (_, i) => ({ x: mx + i * S, w: S, y: y0, low: low(mx + i * S, mx + (i + 1) * S), group: 0 }));
    let y = y0;
    for (let row = 0; row * K < projects.length; row++) {
      const [g, sway] = OPEN[Math.min(row, OPEN.length - 1)], open = Math.min(g, most), edge = (i) => (i === 0 || i === K ? mx + i * S : mx + i * S + sway * (i % 2 ? 1 : -1)); let foot = y;
      projects.slice(row * K, row * K + K).forEach((p, i) => {
        const x = Math.round(edge(i) + (i ? open / 2 : 0)), wide = Math.round(edge(i + 1) - (i < K - 1 ? open / 2 : 0)) - x, t = tier.get(p.id), box = p.note ? note(p, wide, NEWS) : paper(p, t, wide, 0.8);
        if (y + box.h > low(x, x + wide)) { spill.push(p); return; }
        clips.push({ id: p.id, type: p.note ? "memory" : p.stack ? "stack" : "project", area: known.has(p.area) ? p.area : "none", tier: p.note ? 4 : t, fresh: fresh(p.at, now), ...box, x, y, row, side: i < K / 2 ? 1 : -1, col: i, scale: 1, near: true, rot: 0, ref: p });
        cols[i].y = y + box.h + gap; foot = Math.max(foot, y + box.h);
      });
      y = foot + gap;
    }
    return !spill.length;
  };
  // The largest type that still leaves paper-room for the notes, up to a sixth of the wall.
  const roomFor = (count) => (count ? 0.14 : 0.03); // not by how many, so one more note cannot resize the projects
  const spare = () => cols.reduce((t, c) => t + Math.max(0, c.low - c.y), 0) / cols.reduce((t, c) => t + c.low - y0, 0);
  const room = roomFor(mind ? 0 : memories.filter((m) => m.near).length);
  let s = most;
  const tightest = least;
  if (compact) { s = 0.8; buildPhone(); } // a phone shows what fits
  else for (; s > tightest; s -= 0.05) if (build(s) && spare() >= room) break;
  if (!compact && s <= tightest) for (s = 1.1; s > tightest; s -= 0.05) if (build(s)) break;
  if (spill.length && !anyway) return null;

  // In the Mind what is new hangs beside the brain, not in the wall: no project moves for it.
  if (mind && !compact) {
    // The areas that hang on the left keep the left side, those on the right the right side, and both sides hold the same number.
    const middle = (m) => { const mine = clips.filter((c) => c.area === m.area); return mine.length ? mine.reduce((t, c) => t + c.x + c.w / 2, 0) / mine.length : fig.head.x; };
    const news = memories.filter((m) => m.near).sort(oldest).reverse().slice(0, NEW_MOST * 2).map((m) => ({ m, at: middle(m) })).sort((a, b) => a.at - b.at), lean = news.filter((n) => n.at < fig.head.x).length * 2 >= news.length, half = lean ? Math.ceil(news.length / 2) : Math.floor(news.length / 2);
    news.forEach(({ m }, i) => { const left = i < half, k = left ? half : news.length - half, j = left ? i : i - half, c = beside({ w, h, fig, clips, floor }, m, now, known, { side: left ? -1 : 1, y: fig.head.y + (j - (k - 1) / 2) * 92 }); if (c) clips.push(c); });
  }
  hangNotes({ clips, cols, spill: [...spill, ...[...tucked.values()].flat()], memories: mind && !compact ? memories.filter((m) => !clips.some((c) => c.id === m.id)).map((m) => ({ ...m, near: false })) : memories, known, now, fig, w, h, y0, gap, compact });
  return { w, h, mind, fig, clips, labels, floor, scale: s, columns: cols.length, zoom: 1 };
}

const oldest = (a, b) => (a.created || 0) - (b.created || 0) || (a.id < b.id ? -1 : 1);
// Where a new note hangs on a wide screen: left or right of the brain, in the empty room there, on the side of its own area and
// evenly on both. Wide enough for two or three lines. It covers no cell and no project's thread, and its own thread, which goes
// straight inwards, passes behind no other cell. Null when there is no room.
const DESK = 26;
function beside(wall, m, now, known, want = null) {
  // Narrower before not at all; in the end it may hang over the hair-thin thread of a cell that only counts quiet projects.
  for (const [wide, all] of [[268, true], [220, true], [190, true], [268, false], [190, false]]) { const c = besideAt(wall, m, now, known, want, wide, all); if (c) return c; }
  return null;
}
function besideAt({ w, h, fig, clips, floor }, m, now, known, want, wide, all) {
  const { x: bx, y: by, r } = fig.head, half = r * WIDE + 34, near = clips.filter((c) => c.near), beside = near.filter((c) => c.beside), room = Math.min(bx, w - bx) - half - DESK;
  if (room < 150) return null;
  const box = note(m, Math.min(wide, Math.round(room)), NEWS), mine = near.filter((c) => c.area === m.area && c.type !== "memory"), middle = mine.length ? mine.reduce((t, c) => t + c.x + c.w / 2, 0) / mine.length : bx;
  // A project's thread ends somewhere on the brain; its way to the near side, the middle and the far side all stay free.
  const lines = near.filter((c) => c.type !== "memory" && (all || c.type !== "stack")).flatMap((c) => [-0.75, 0, 0.75].flatMap((e) => hang(knot(c), { x: bx + e * r * WIDE, y: by }, THREAD[c.fresh].slack, h - floor)));
  const taken = near.map(bounds), hits = (t, p, g = 10) => t.some(([x, y]) => x > p.x - g && x < p.r + g && y > p.y - g && y < p.b + g);
  let best = null, cost = Infinity;
  for (const side of [-1, 1]) {
    const there = beside.filter((c) => c.beside === side).length, other = beside.length - there, sway = Math.round(hash(`${m.id}s`) * 26);
    for (let out = 0; out + box.w <= room + 1; out += 12) {
      const x = side < 0 ? bx - half - box.w - out : bx + half + out;
      for (let y = Math.round(by - r * 2.2); y + box.h <= h - Math.max(floor, x + box.w > w / 2 - 312 && x < w / 2 + 312 ? TALK : 0) - 6; y += 8) {
        const c = Math.abs(y + box.h / 2 - (want?.y ?? by)) + Math.abs(out - sway) * 0.7 + (want ? (side === want.side ? 0 : 400) : (there - other) * 110 + ((middle - bx) * side < 0 ? 60 : 0));
        if (c >= cost) continue;
        const b = { x, y, r: x + box.w, b: y + box.h };
        if (taken.some((t) => b.x - 14 < t.r && b.r + 14 > t.x && b.y - 14 < t.b && b.b + 14 > t.y) || hits(lines, b)) continue;
        const here = { ...box, x, y, scale: 1, beside: side }, own = inward(here, { x: bx, y: by });
        if (taken.some((t) => hits(own, t, 4)) || beside.some((o) => hits(inward(o, { x: bx, y: by }), b, 4))) continue;
        cost = c; best = here;
      }
    }
  }
  return best && { id: m.id, type: "memory", area: !known || known.has(m.area) ? m.area || "none" : "none", tier: 4, fresh: fresh(m.at, now), ...best, near: true, rot: 0, ref: m };
}
// The short thread of such a note: out at the side that looks at the brain, a soft bow, and down into its light.
export function inward(c, to) {
  const a = { x: c.beside < 0 ? c.x + c.w - 3 : c.x + 3, y: c.y + c.h * 0.5 }, dx = to.x - a.x, dy = to.y - a.y, p = { x: a.x + dx * 0.42, y: a.y + 10 }, q = { x: to.x - dx * 0.3, y: to.y - Math.max(16, Math.abs(dy) * 0.25) };
  return Array.from({ length: 27 }, (_, i) => { const t = i / 26, u = 1 - t; return ["x", "y"].map((k) => u ** 3 * a[k] + 3 * u * u * t * p[k] + 3 * u * t * t * q[k] + t ** 3 * to[k]); });
}

export const SMALL = 0.55; // notes that only show up close are pinned at about half size
function hangNotes({ clips, cols, spill, memories, known, now, fig, w, h, y0, gap, compact }) {
  const home = new Map(clips.map((c) => [c.id, c]));
  const areaX = new Map();
  for (const c of clips) if (!areaX.has(c.area)) areaX.set(c.area, c.x + c.w / 2);
  const wants = (m) => { const p = home.get(m.project) || (m.project === undefined && home.get(stackId(m.area))); return p ? p.x + p.w / 2 : areaX.get(m.area) ?? w * (0.1 + 0.8 * hash(`${m.id}w`)); };
  const order = [...memories].sort((a, b) => (a.created || 0) - (b.created || 0) || (a.id < b.id ? -1 : 1));
  const put = (m, box, x, y, scale, near) => {
    const f = fresh(m.at, now);
    clips.push({ id: m.id, type: "memory", area: known.has(m.area) ? m.area : "none", tier: 4, fresh: f, ...box, x: Math.round(x * 10) / 10, y: Math.round(y * 10) / 10, scale, near, rot: 0, ref: m });
  };
  const later = [];
  for (const m of order) {
    if (!m.near) { later.push(m); continue; }
    const want = wants(m), inset = Math.round(hash(`${m.id}i`) * 10);
    let best = null, cost = Infinity;
    for (const c of cols) {
      const box = note(m, c.w - inset, NEWS);
      if (c.y + box.h > c.low) continue;
      const away = Math.abs(c.x + c.w / 2 - want) + (c.y - y0) * 0.12;
      if (away < cost) { cost = away; best = { c, box }; }
    }
    if (!best) { later.push(m); continue; }
    put(m, best.box, best.c.x + hash(`${m.id}x`) * inset, best.c.y, 1, true);
    best.c.y += best.box.h + gap + hash(`${m.id}g`) * 3;
  }
  if (compact) return; // a phone shows the nearest cells; the rest are in the list below
  // The rest: half-size notes in two narrow columns under each column, then further out past both ends of the wall.
  const aside = clips.filter((c) => c.beside).sort((a, b) => a.y - b.y);
  const slim = [], cw = cols[0].w, sw = (cw - 6) / 2;
  const body = { a: fig.x - 10, b: fig.x + fig.w + 10 };
  for (const c of cols) for (const x of [c.x, c.x + sw + 6]) slim.push({ x, y: c.y + 6, low: x + sw > body.a && x < body.b ? c.low : h - 14 });
  const outer = (i) => { const n = Math.floor(i / 2) + 1; return { x: i % 2 ? w + 10 + (n - 1) * (sw + 8) : -10 - n * (sw + 8) + 8, y: y0, low: h - 14 }; };
  for (let i = 0; i < Math.ceil((later.length + spill.length) / 5) + 4; i++) slim.push(outer(i));
  for (const m of [...spill, ...later]) {
    const isP = spill.includes(m), box = isP ? paper(m, 3, sw / SMALL, 1) : note(m, sw / SMALL), tall = box.h * SMALL, want = wants(m);
    let best = null, cost = Infinity;
    for (const c of slim) {
      for (const o of aside) if (o.x < c.x + sw + 4 && o.x + o.w + 4 > c.x && o.y < c.y + tall + 4 && o.y + o.h + 4 > c.y) c.y = o.y + o.h + 6; // past a new note
      if (c.y + tall > c.low) continue;
      const away = Math.abs(c.x + sw / 2 - want) + (c.y - y0) * 0.2;
      if (away < cost) { cost = away; best = c; }
    }
    if (!best) continue;
    put(m, box, best.x, best.y, SMALL, false);
    if (isP) Object.assign(clips[clips.length - 1], { type: "project", tier: 3 });
    best.y += tall + 5;
  }
}
// One more note on a wall that is already up: the nearest free spot, with nothing else moving.
export function placeOne(wall, m, now) {
  const side = wall.mind && beside(wall, m, now); if (side) { wall.clips.push(side); return side; }
  const p = wall.clips.find((c) => c.id === m.project && c.near) || wall.clips.filter((c) => c.near && c.area === m.area).sort((a, b) => b.y - a.y)[0];
  const cw = Math.min(150, ...wall.clips.filter((c) => c.type === "project" && c.tier).map((c) => c.w + 8)), box = note(m, Math.max(96, cw - 6), NEWS);
  const want = p ? { x: p.x + p.w / 2, y: p.y + p.h } : { x: wall.w / 2 - wall.fig.w * 0.7, y: wall.h * 0.5 };
  const taken = wall.clips.filter((c) => c.near).map(bounds);
  const f = wall.fig, y1 = wall.h * 0.78;
  taken.push({ x: f.head.x - f.head.r * 2, y: f.y - 10, r: f.head.x + f.head.r * 2, b: wall.h }, { x: f.x, y: f.y + f.h * 0.3, r: f.x + f.w, b: wall.h });
  let best = null, cost = Infinity;
  const y1st = Math.min(wall.h * 0.3, ...taken.map((t) => t.y)); // never up among the area names
  for (let y = y1st; y + box.h < y1; y += 6) for (let x = 12; x + box.w < wall.w - 12; x += 8) {
    const c = Math.hypot(x + box.w / 2 - want.x, y - want.y);
    if (c >= cost) continue;
    if (taken.some((t) => x - 5 < t.r && x + box.w + 5 > t.x && y - 5 < t.b && y + box.h + 5 > t.y)) continue;
    cost = c; best = { x, y };
  }
  best ||= { x: clamp(want.x - box.w / 2, 12, wall.w - box.w - 12), y: Math.min(want.y + 6, y1 - box.h) }; // a full wall: pinned over its neighbour
  const clip = { id: m.id, type: "memory", area: m.area || "none", tier: 4, fresh: fresh(m.at, now), ...box, ...best, scale: 1, near: true, rot: 0, ref: m };
  wall.clips.push(clip);
  return clip;
}

// ---------- geometry ----------
export function corners(c, grow = 0) {
  const w = c.w * c.scale, h = c.h * c.scale, cx = c.x + w / 2, cy = c.y + h / 2, a = (c.rot * Math.PI) / 180, cos = Math.cos(a), sin = Math.sin(a);
  return [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([i, j]) => { const x = i * (w / 2 + grow), y = j * (h / 2 + grow); return [cx + x * cos - y * sin, cy + x * sin + y * cos]; });
}
export function bounds(c) {
  const p = corners(c), xs = p.map((q) => q[0]), ys = p.map((q) => q[1]);
  return { x: Math.min(...xs), y: Math.min(...ys), r: Math.max(...xs), b: Math.max(...ys) };
}
// Do two tilted papers touch? Separating-axis test.
export function overlap(a, b) {
  const A = corners(a), B = corners(b);
  for (const P of [A, B]) for (let i = 0; i < 2; i++) {
    const nx = P[i + 1][1] - P[i][1], ny = P[i][0] - P[i + 1][0];
    const span = (Q) => { const d = Q.map((q) => q[0] * nx + q[1] * ny); return [Math.min(...d), Math.max(...d)]; };
    const [a0, a1] = span(A), [b0, b1] = span(B);
    if (a1 <= b0 || b1 <= a0) return false;
  }
  return true;
}
// Where a thread leaves its paper, and where it reaches the head.
export function knot(c) { return { x: c.x + c.w * c.scale * (0.5 + (hash(`${c.id}k`) - 0.5) * 0.3), y: c.y + c.h * c.scale - 4 * c.scale }; }
// On a phone the cells stand in columns with cells below them. A thread that ran straight to the brain would pass behind those and
// seem to belong to them. So it leaves softly at the side of its cell, falls through the opening between the columns, which widens
// in every row, and spreads out as soon as it is below the cells; the lowest cell of a column lets it go at its foot.
// Gives each cell the places its thread passes (`path`, for `flow`), its place among all of them from left to right, and among
// those of its own area. In an opening the higher cells keep the middle: that way no two cross on the way down.
export function fan(clips) {
  const near = clips.filter((c) => c.near), out = new Map(); if (!near.length) return out;
  const cell = (row, col) => near.find((c) => c.row === row && c.col === col), rows = Math.max(...near.map((c) => c.row)) + 1, columns = Math.max(...near.map((c) => c.col)) + 1;
  const foot = (row) => Math.max(...near.filter((c) => c.row === row).map((c) => c.y + c.h)), last = (c) => !near.some((o) => o.col === c.col && o.row > c.row), end = foot(rows - 1);
  // The opening beside column `i` in a row: between that cell and the next one. Where a cell is missing it is as wide as in the row above.
  const open = (row, i) => { const a = cell(row, i), b = cell(row, i + 1); return [a ? a.x + a.w : row ? open(row - 1, i)[0] - 24 : 0, b ? b.x : row ? open(row - 1, i)[1] + 24 : 0]; };
  for (const c of near) {
    const sway = (hash(`${c.id}t`) - 0.5) * 8;
    if (last(c)) { const x = c.x + c.w * (c.side > 0 ? 0.56 : 0.44) + sway; out.set(c.id, { area: c.area, path: [[x, c.y + c.h - 4]] }); continue; }
    const i = c.side > 0 ? c.col : c.col - 1, path = [[c.side > 0 ? c.x + c.w - 4 : c.x + 4, c.y + c.h * 0.55]];
    for (let row = c.row; row < rows; row++) {
      // Everyone who is in the opening here, from left to right.
      const all = near.filter((o) => !last(o) && o.row <= row && (o.side > 0 ? o.col : o.col - 1) === i).sort((p, q) => q.side - p.side || (p.side > 0 ? q.row - p.row : p.row - q.row)), k = (all.indexOf(c) + 0.5) / all.length;
      const [a, b] = open(row, i), [a2, b2] = row + 1 < rows ? open(row + 1, i) : [a - 6, b + 6], l = Math.max(a, a2) + 3, r = Math.min(b, b2) - 3;
      // Half of where its place is, half of where it comes from: it drifts there and does not swing.
      const x = l + (r - l) * k, from = path.length > 1 ? path.at(-1)[0] : x; path.push([Math.min(r, Math.max(l, (x + from) / 2)), foot(row) + 3.5]);
    }
    out.set(c.id, { area: c.area, path });
  }
  const at = (p) => p.path.at(-1)[0], row = [...out.values()].sort((p, q) => at(p) - at(q));
  row.forEach((p, i) => { const kin = row.filter((q) => q.area === p.area); p.at = row.length > 1 ? i / (row.length - 1) : 0.5; p.kin = kin.indexOf(p) - (kin.length - 1) / 2; });
  return out;
}
// One soft line through all these places: a curve that never turns a corner (centripetal Catmull-Rom).
export function flow(way, steps = 14) {
  if (way.length < 3) return hang({ x: way[0][0], y: way[0][1] }, { x: way.at(-1)[0], y: way.at(-1)[1] }, 0.03);
  const P = [[2 * way[0][0] - way[1][0], 2 * way[0][1] - way[1][1]], ...way, [2 * way.at(-1)[0] - way.at(-2)[0], 2 * way.at(-1)[1] - way.at(-2)[1]]], out = [way[0]];
  for (let i = 1; i + 2 < P.length; i++) {
    const [a, b, c, d] = [P[i - 1], P[i], P[i + 1], P[i + 2]], k = (p, q) => Math.sqrt(Math.hypot(q[0] - p[0], q[1] - p[1])) || 1e-3, t1 = k(a, b), t2 = t1 + k(b, c), t3 = t2 + k(c, d);
    const mix = (p, q, u, v, t) => [0, 1].map((n) => ((v - t) * p[n] + (t - u) * q[n]) / (v - u));
    for (let s = 1; s <= steps; s++) { const t = t1 + ((t2 - t1) * s) / steps, A = mix(a, b, 0, t1, t), B = mix(b, c, t1, t2, t), C = mix(c, d, t2, t3, t); out.push(mix(mix(A, B, 0, t2, t), mix(B, C, t1, t3, t), t1, t2, t)); }
  }
  return out;
}
export function landing(from, head) {
  // Threads come in over the top half of the head, left ones on the left, so they fan and do not tangle.
  const t = clamp((from.x - head.x) / (head.x * 0.85), -1, 1), a = -Math.PI / 2 + Math.sign(t) * Math.abs(t) ** 0.6 * 1.85;
  return { x: head.x + Math.cos(a) * head.rx, y: head.y + Math.sin(a) * head.ry };
}
// The figure's picture has places in the hair where a thread may end. The nearest to where it would land, or null without a picture.
// Behind the hair the thread runs on to the point; in front it stops at the hair's edge and the picture draws the rest.
// `at`: its place among all threads, 0 to 1 from left to right, where each is to have a point of its own.
export function pin(from, fig, points, at = null) {
  if (!points?.length) return null;
  const to = landing(from, fig.head), place = ([x, y]) => ({ x: fig.x + x * fig.k, y: fig.y + y * fig.k });
  let i = 0, best = Infinity;
  points.forEach((p, k) => { const q = place([p.x, p.y]), d = Math.hypot(q.x - to.x, q.y - to.y); if (d < best) { best = d; i = k; } });
  if (at !== null) i = points.map((p, k) => k).sort((a, b) => points[a].x - points[b].x || a - b)[Math.round(at * (points.length - 1))];
  const p = points[i], front = p.side === "front";
  return { i, front, ...place(front ? p.edge : [p.x, p.y]) };
}
// ---------- depth ----------
// Fresh work hangs nearest to you, stale work furthest back. Numbers are how far each plane moves for one step of yours.
export const DEPTH = [1, 0.55, 0.2, -0.15];
// The wall curves round the Mind: papers lean the way they would on the inside of a drum. In degrees.
export function lean(c, w, h) {
  const dx = (c.x + (c.w * c.scale) / 2 - w / 2) / (w / 2), dy = (c.y + (c.h * c.scale) / 2 - h * 0.46) / (h * 0.46);
  return +(clamp(dx, -1.3, 1.3) * clamp(dy, -1.2, 1.2) * 3.4).toFixed(2);
}
// Away from the Mind, as a unit vector: its light falls on the near edge, the shadow on the other side.
export function lit(c, head) {
  const x = c.x + (c.w * c.scale) / 2 - head.x, y = c.y + (c.h * c.scale) / 2 - head.y, d = Math.hypot(x, y) || 1;
  return { x: +(x / d).toFixed(2), y: +(y / d).toFixed(2) };
}
// A real hanging thread between two points, `slack` longer than the straight line: y = a·cosh(x/a).
// Returns points from a to b. `floor` is the lowest it may hang; a longer thread is taken in until it clears it.
export function hang(a, b, slack, floor = Infinity, steps = 26) {
  const dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy), flip = dx < 0, H = Math.abs(dx);
  const straight = () => Array.from({ length: steps + 1 }, (_, i) => [a.x + (dx * i) / steps, a.y + (dy * i) / steps]);
  if (d < 1 || H < d * 0.04) { // almost straight down: only a slight bow
    const bow = Math.min(14, d * slack * 0.5) * (flip ? -1 : 1);
    return straight().map(([x, y], i) => [x + Math.sin((i / steps) * Math.PI) * bow, y]);
  }
  const L = d * (1 + Math.max(0.002, slack)), want = Math.sqrt(L * L - dy * dy) / H; // sinh(u)/u with u = H/2a
  let lo = 1e-4, hi = 40;
  for (let i = 0; i < 60; i++) { const u = (lo + hi) / 2; if (Math.sinh(u) / u < want) lo = u; else hi = u; }
  const u = (lo + hi) / 2, k = H / (2 * u);
  // Work left to right, y up; mirror at the end if the thread runs the other way.
  const v = flip ? dy : -dy; // rise from the left end to the right end
  const left = flip ? b : a, x0 = H / 2 - k * Math.asinh(v / (2 * k * Math.sinh(u)));
  const base = k * Math.cosh(-x0 / k);
  const pts = Array.from({ length: steps + 1 }, (_, i) => { const x = (H * i) / steps; return [left.x + x, left.y - (k * Math.cosh((x - x0) / k) - base)]; });
  if (flip) pts.reverse();
  if (Math.max(...pts.map((p) => p[1])) > Math.max(floor, a.y + 2, b.y + 2) && slack > 0.004) return hang(a, b, slack * 0.75, floor, steps);
  return pts;
}
