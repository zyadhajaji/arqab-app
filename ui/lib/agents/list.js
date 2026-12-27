// Every agent on one line: what it does this second, for how long, how much it wrote, for which project, and a stop.
import { threadVar } from "../threads.js";
import { fold as gyrus } from "../fold.js";
import { ago, enc, esc, n } from "../util.js";
import { attr, el, html, keyed, off, show, text } from "./dom.js";
import { stopIt } from "../stop.js";
import { link, permFor, stopState } from "./link.js";
import { noTitle } from "../question.js";
import { afterWords, areaOf, asks, doing, nameOf, projectOf, slowWhy, stateOf } from "./model.js";

const LIVE = ["working", "waiting", "stuck"], PAGE = 8;
const WORD = { working: "Working", waiting: "Has a question", stuck: "Went quiet", your_turn: "Finished its turn", answered: "You answered", stopped: "Stopped", done: "Finished", lost: "Went silent", idle: "Idle" };
// Together they are everyone, each agent in one of them. Slow ones that still work stand in two, and only they.
const over = (s) => ["done", "stopped", "your_turn", "answered", "idle", "lost"].includes(s);
export const SHOW = {
  live: ["At work", (a, s) => s === "working"], slow: ["Slow or quiet", (a, s) => s === "stuck" || (a.slow && s === "working")],
  ask: ["Waiting for you", (a, s) => s === "waiting" || (over(s) && asks.has(a.id))], done: ["Finished", (a, s) => over(s) && !asks.has(a.id)], all: ["Everyone", () => true],
};
const took = (a, now) => (a.started ? (a.ended || (LIVE.includes(a.state) ? now : a.updated || now)) - a.started : -1);
const SORT = {
  name: (a, b) => nameOf(a).localeCompare(nameOf(b)), project: (a, b) => (projectOf(a)?.name || "~").localeCompare(projectOf(b)?.name || "~"),
  time: (a, b, now) => took(b, now) - took(a, now),
};
const RANK = { waiting: 0, stuck: 1, working: 2, your_turn: 3, answered: 3, stopped: 4, done: 5, lost: 6, idle: 7 };

// Questions of agents that finished long ago and left the pulse: they count as waiting for you, like at the top of every page.
export const gone = (agents, ids = asks) => { const here = new Set((agents || []).flatMap((a) => [a.id, a.mission])); return [...ids].filter((id) => !here.has(id)).length; };
// Which agents the list shows, in which order. No DOM, so node can test it.
export function pick(agents, stopped, { show: which = "live", q = "", sort = "", up = false, needs = null } = {}, now = Date.now() / 1000) {
  const st = (a) => stateOf(a, stopped), words = q.toLowerCase().split(/\s+/).filter(Boolean), keep = SHOW[which]?.[1] || SHOW.all[1];
  const rows = agents.filter((a) => keep(a, st(a), needs) && (!words.length || words.every((w) => `${nameOf(a)} ${projectOf(a)?.name || ""} ${doing(a, st(a))}`.toLowerCase().includes(w))));
  const by = SORT[sort] || ((a, b) => RANK[st(a)] - RANK[st(b)] || (LIVE.includes(st(a)) ? (a.started || 0) - (b.started || 0) : (b.updated || 0) - (a.updated || 0)));
  return rows.sort((a, b) => (up ? -1 : 1) * by(a, b, now) || (a.id < b.id ? -1 : 1));
}

// Helpers stand under the agent that sent them: { a, kids }. One whose sender is not in this list gets a line of its own for it: { of, kids }.
export function fold(rows, byId) {
  const out = [], at = new Map(), here = new Set(rows.map((a) => a.id));
  for (const a of rows) {
    let top = a, up = null, hops = 0;
    while (top.parent && hops++ < 8) { up = top.parent; const next = byId?.get(top.parent); if (!next) break; top = next; }
    const own = top === a && !a.parent, key = own ? a.id : byId?.has(up) ? top.id : up;
    let g = at.get(key);
    if (!g) { g = { id: key, a: null, of: here.has(key) ? null : byId?.get(key) || { id: key }, kids: [] }; at.set(key, g); out.push(g); }
    if (own) { g.a = a; g.of = null; } else g.kids.push(a);
  }
  // A helper that is alone under a sender who is not here needs no line above it.
  // Helpers of someone who is still at work come after whoever is done.
  out.sort((x, y) => !!(x.of && x.kids.length > 1) - !!(y.of && y.kids.length > 1));
  return out.map((g) => (!g.a && g.kids.length === 1 ? { ...g, a: g.kids[0], of: null, kids: [] } : g));
}

const head = (k, word, cls = "") => `<th scope="col" class="${cls}"><button type="button" data-sort="${k}">${word}<i aria-hidden="true"></i></button></th>`;
export const listHtml = `<section class="ls" aria-labelledby="ls-h">
  <div class="ls-bar"><h2 id="ls-h">All agents</h2><div class="ls-show kinds" role="group" aria-label="Which agents">${Object.entries(SHOW).map(([k, [w]]) => `<button type="button" data-show="${k}">${w} <span class="num"></span></button>`).join("")}</div>
    <input class="field ls-q" type="search" placeholder="Find an agent" aria-label="Find an agent" autocomplete="off" spellcheck="false"></div>
  <table class="ls-t"><thead><tr>${head("name", "Agent")}<th scope="col" data-doing>Doing now</th>${head("project", "Project", "c-p")}${head("time", "Time", "r")}<th scope="col"><span class="sr">Stop</span></th></tr></thead><tbody></tbody></table>
  <p class="hint ls-in" hidden></p><p class="hint ls-none" hidden></p><button class="ghost ls-more" type="button" hidden></button></section>`;

const makeRow = () => el(`<table><tbody><tr class="ag"><td class="c-n"><button class="ag-b" type="button" data-sel></button><button class="ag-kids" type="button" data-kids aria-expanded="false" hidden></button></td><td class="c-d"><span class="ag-do"></span><b class="ag-next" hidden></b><small></small></td><td class="c-p"></td><td class="c-t r num"></td><td class="c-s"><button class="ag-halt" type="button" data-halt>Stop</button></td></tr></tbody></table>`).querySelector("tr");
function patchRow(tr, a, ctx) {
  const st = ctx.keep.has(a.id) ? "stopped" : stateOf(a, ctx.stopped), slow = a.slow && st === "working", f = (s) => tr.querySelector(s), live = LIVE.includes(st), proj = projectOf(a);
  tr.className = `ag is-${st}${slow ? " is-slow" : ""}`;
  tr.classList.toggle("is-kid", !!ctx.kid?.has(a.id));
  const own = ctx.kidsOf?.get(a.id), kb = f(".ag-kids");
  show(kb, own); if (own) { attr(kb, "data-kids", a.id); attr(kb, "aria-expanded", String(ctx.list.open.has(a.id))); text(kb, n(own, "helper")); }
  tr.style.setProperty("--th", threadVar(areaOf(a)));
  attr(f(".ag-b"), "data-sel", a.id);
  text(f(".ag-b"), nameOf(a));
  const what = live ? doing(a, st, permFor(a)) : asks.has(a.id) ? `Waiting for your reply, ${ago(a.updated)}` : `${WORD[st]} ${ago(a.updated)}`;
  text(f(".ag-do"), what); attr(f(".ag-do"), "title", what);
  html(f(".c-d small"), slow || st === "stuck" ? `<b class="red">${slow ? "Slow" : "Quiet"}</b>, ${esc(slowWhy(a))}` : st === "done" || st === "your_turn" ? esc((noTitle(a.last_text, a.title, nameOf(a)) || "").replace(/(^|[\s:])[-*] /g, "$1").replace(/`/g, "").slice(0, 400)) : "");
  { const more = !live && afterWords(a.kind !== "subagent" && a.mission, link.swarm), at = f(".c-d .ag-next"); html(at, more ? (/change/.test(more) ? `<a href="#/agents/m/${enc(a.mission)}">${esc(more)}</a>` : more) : ""); show(at, more); }
  html(f(".c-p"), proj ? `${gyrus(proj.slug, { cls: "gy-s", lit: ["working"].includes(a.state) }) || `<i class="thread"></i>`} <a href="#/p/${enc(proj.slug)}">${esc(proj.name)}</a>` : `<span class="meta">None</span>`);
  const t = f(".c-t");
  attr(t, "data-since", a.started && !a.ended && live ? a.started : null);
  text(t, a.started ? ctx.clock(a) : "unknown");
  const b = f("[data-halt]"), stop = stopState(a);
  show(b, live);
  off(b, stop.wait);
  text(b, stop.word);
  attr(b, "aria-label", `${b.textContent} ${nameOf(a)}`);
}

// "Helpers of X", for helpers whose sender stands somewhere else.
const makeHead = () => el(`<table><tbody><tr class="ag is-of"><td class="c-n" colspan="5"><button class="ag-kids" type="button" data-kids></button></td></tr></tbody></table>`).querySelector("tr");
function patchHead(tr, g, ctx) {
  const b = tr.querySelector("button"), who = g.of?.title || g.of?.cwd ? nameOf(g.of) : "";
  attr(b, "data-kids", g.id); attr(b, "aria-expanded", String(ctx.list.open.has(g.id)));
  text(b, who ? `${n(g.kids.length, "helper")} of “${who}”` : `${n(g.kids.length, "helper")} of a chat that has gone quiet`);
}

export function wireList(root, ctx, redraw) {
  const box = root.querySelector(".ls"), view = (ctx.list = { show: "", q: "", sort: "", up: false, max: PAGE, open: new Set() });
  box.querySelector(".ls-q").addEventListener("input", (e) => { view.q = e.target.value.trim(); view.max = PAGE; redraw(); });
  root.addEventListener("click", (e) => {
    const w = e.target.closest("[data-show]"), s = e.target.closest("[data-sort]"), h = e.target.closest("[data-halt]");
    const k = e.target.closest("[data-kids]");
    if (k) { const id = k.dataset.kids; if (!view.open.delete(id)) view.open.add(id); redraw(); }
    else if (w) { view.show = w.dataset.show; view.max = PAGE; redraw(); const far = box.closest("details"); if (far) far.open = true; if (!box.contains(w)) box.scrollIntoView({ block: "start", behavior: "smooth" }); }
    // One click sorts, the next turns it round, the third goes back to the usual order.
    else if (s) { if (view.sort !== s.dataset.sort) { view.sort = s.dataset.sort; view.up = false; } else if (view.up) { view.sort = ""; view.up = false; } else view.up = true; redraw(); }
    else if (h) { const a = ctx.byId.get(h.closest("tr").dataset.k); if (a) stopIt(a); }
    else if (e.target.closest(".ls-more")) { view.max += 100; redraw(); }
  });
}
// Every job in one place of the list, helpers folded in, so that the parts add up to everyone and "At work" is the number in the title:
// at work when anybody in it is, then waiting for you, then quiet, and finished when nothing of that is so. A slow one stands in two.
export function sorted(agents, ctx) {
  const out = { live: [], slow: [], ask: [], done: [], all: fold(agents, ctx.byId) }, st = (a) => stateOf(a, ctx.stopped);
  for (const g of out.all) {
    const who = [g.a, ...g.kids].filter(Boolean), top = g.a || who[0], has = (k, l = who) => l.some((a) => SHOW[k][1](a, st(a))), at = has("live") ? "live" : has("ask") ? "ask" : st(top) === "stuck" ? "slow" : "done";
    out[at].push(g); if (at === "live" && who.some((a) => a.slow && st(a) === "working")) out.slow.push(g);
  }
  return out;
}
export const finishedOf = (p, ctx) => sorted(p.agents, ctx).done.length;
export function drawList(root, p, ctx) {
  const box = root.querySelector(".ls"), f = (s) => box.querySelector(s), all = p.agents;
  // Everyone at work already stands above as a cell, so the list opens on who has finished, until you choose.
  const parts = sorted(all, ctx), is = (k) => parts[k], v = { ...ctx.list, show: ctx.list.show || (ctx.list.auto ||= ctx.extra || !is("done").length ? "live" : "done") };
  if (!is(v.show).length && !ctx.list.show && is("done").length) v.show = ctx.list.auto = "done";
  show(box, ctx.list.show || ctx.extra || is("live").length < is("all").length); show(f(".ls-q"), all.length > 8 || v.q); text(f("[data-doing]"), v.show === "done" ? "What came out" : "Doing now");
  const left = gone(p.agents);
  // Said once over the list, also for one whose agent has left it: each name leads to its change.
  for (const b of box.querySelectorAll(".ls-show [data-show]")) {
    const k = b.dataset.show, c = is(k).length + (k === "ask" ? left : 0);
    text(b.querySelector(".num"), String(c));
    attr(b, "aria-pressed", String(v.show === k));
    show(b, c || v.show === k);
  }
  for (const b of box.querySelectorAll("[data-sort]")) { const on = v.sort === b.dataset.sort; attr(b.closest("th"), "aria-sort", on ? (v.up !== (v.sort === "name" || v.sort === "project") ? "ascending" : "descending") : null); }
  const mine = new Set(is(v.show).flatMap((g) => [g.a, ...g.kids]).filter(Boolean)), rows = pick(all.filter((a) => mine.has(a)), ctx.stopped, { ...v, show: "all" }, p.now);
  // One line for each agent you know, its helpers folded under it. A search looks through everybody.
  const groups = !v.q ? fold(rows, ctx.byId) : rows.map((a) => ({ id: a.id, a, kids: [] })), lines = groups.slice(0, v.max).flatMap((g) => [g, ...(v.open.has(g.id) ? g.kids.map((a) => ({ id: a.id, a, kids: [], kid: true })) : [])]);
  ctx.kid = new Set(lines.filter((x) => x.kid).map((x) => x.id)); ctx.kidsOf = new Map(groups.filter((g) => g.a && g.kids.length).map((g) => [g.id, g.kids.length]));
  keyed(f("tbody"), lines, (x) => (x.a ? x.id : `of:${x.id}`), (x) => (x.a ? makeRow() : makeHead()), (tr, x) => (x.a ? patchRow(tr, x.a, ctx) : patchHead(tr, x, ctx)));
  show(f(".ls-t"), rows.length);
  const far = !v.q && v.show === "ask" && left; show(f(".ls-none"), !rows.length || far);
  text(f(".ls-none"), far ? `${n(left, "question")} of agents that finished longer ago: open “need you” at the top of the page.` : v.q ? `Nobody here matches “${v.q}”.` : v.show === "live" ? "Nobody is at work." : "Nobody right now.");
  show(f(".ls-more"), groups.length > v.max);
  text(f(".ls-more"), `Show ${Math.min(100, groups.length - v.max)} more`);
  const inside = groups.slice(0, v.max).reduce((k, g) => k + (v.open.has(g.id) ? 0 : g.kids.length), 0); show(f(".ls-in"), inside); text(f(".ls-in"), `${n(inside, "helper")} folded under who sent them.`);
}
