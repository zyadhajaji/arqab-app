// Everybody at work, each a living cell (lib/cells.js): its folds show what it does this second, its colour is its area.
// Beside them (on a phone under them) stands who needs you: one open and bright, the others closed until you press them.
// More than fits stays in the list below.
import { cells, lookOf, tissue } from "../cells.js";
import { fold as gyrus } from "../fold.js";
import { calm } from "../motion.js";
import { dur } from "../pulse.js";
import { esc, n } from "../util.js";
import { attr, flip, html, keyed, show } from "./dom.js";
import { noTitle } from "../question.js";
import { act, areaOf, asks, cast, doing, jobsAtWork, nameOf, slowWhy, stateOf } from "./model.js";
import { permFor, stopping } from "./link.js";

const SHOWN = 8, SHOWN_PHONE = 5, SETTLE = 20000;
export const stageHtml = `<div class="ag-stage"><div class="ag-now"><ul class="ag-cells" data-s="cells" aria-label="At work"></ul>
  <p class="ag-more" data-s="more" hidden></p><section class="ag-idle" data-s="idle" hidden></section></div>
  <section data-s="need" hidden><div class="ag-told" data-g="told-now" aria-live="polite" hidden></div><div data-s="need-o" hidden></div><ul class="ag-need" data-s="need-l" aria-label="Needs you"></ul><div class="ag-told" data-g="told" hidden></div></section></div>`;

// From across the room minutes are enough: "10m 01s" → "10m".
const brief = (s) => s.replace(/(m) \d+s$/, "$1");
// A cell has room for one short line: what it thinks after stands in the list and in its sheet.
const terse = (s) => s.replace(/^(Thinking) after .*/, "$1");

export function mountStage(root, { clock, needRow, patchNeed, mayOnce, onOpen, size }) {
  const q = (k) => root.querySelector(`[data-s="${k}"]`), phone = matchMedia("(max-width: 860px)"), ended = new Map();
  let shown = new Set(), again = 0, rest = null, open = null, seats = [];
  root.addEventListener("click", (e) => {
    const li = e.target.closest(".ag-need > .shut");
    if (li) { e.preventDefault(); open = li.dataset.k; root.dispatchEvent(new Event("stage:size")); li.scrollIntoView({ block: "nearest", behavior: calm() ? "auto" : "smooth" }); }
    else if (e.target.closest("[data-needs]")) q("need").scrollIntoView({ block: "start", behavior: calm() ? "auto" : "smooth" });
  });

  // `small`: a phone where somebody needs you. Two lines each, so what it does and since when; a group says how many.
  function cellOf(x, ctx, small, helpers) {
    const a = x.a, kids = helpers.get(a?.id || x.fam.id) || 0, st = a ? (ctx.keep?.has(a.id) ? "stopped" : stateOf(a, ctx.stopped)) : "working", slow = a?.slow && st === "working", over = st === "done";
    const what = !a || (st === "waiting" && kids) ? "Its helpers are still at work" : over ? "Finished" : slow ? `Slow: ${slowWhy(a)}` : stopping(a) ? "Stopping at its next step" : st === "stuck" ? `Nothing new for ${dur(a.age)}` : terse(doing(a, st, permFor(a)));
    const team = kids ? `${n(kids, "helper")} at work` : "", time = a?.started ? brief(clock(a)) : "";
    return {
      id: x.id, title: a ? nameOf(a) : "A chat that has gone quiet", doing: small && !a ? team : what, note: [!small && team, time].filter(Boolean).join(", "),
      state: !a || (st === "waiting" && kids) ? "running" : ["stuck", "stopped"].includes(st) || /^Waiting/.test(what) ? "waiting" : lookOf(st, act(a, st).kind), live: !a || kids > 0 || st === "working", lit: slow || st === "stuck" ? 0.4 : 1,
      area: areaOf(a || {}) || areaOf({ project: x.fam.project }) || "none", mark: gyrus(a?.project || x.fam.project, { lit: true }), href: a ? `#/agents?sel=${encodeURIComponent(a.id)}` : null, agent: a?.id,
    };
  }

  // When someone starts or leaves, the others travel to their new places.
  function draw(...all) { let extra = 0; flip(root, ".ag-cells > .cell, .ag-need > .need", () => { extra = place(...all); }); return extra; }
  function place(fams, p, needs, ctx) {
    const c = cast(fams, needs), now = Date.now(), byId = new Map((p.agents || []).map((a) => [a.id, a]));
    // Whoever has just finished settles where it stood for a moment, so you see it end.
    for (const id of shown) { const a = byId.get(id); if (a && !ended.has(id) && !a.parent && stateOf(a, ctx.stopped) === "done") ended.set(id, now); }
    for (const [id, at] of ended) if (now - at > SETTLE || !byId.has(id)) ended.delete(id);
    const settled = [...ended.keys()].filter((id) => ![...c.posts, ...c.leads].some((x) => x.a?.id === id)).map((id) => ({ id, a: byId.get(id), fam: { project: byId.get(id).project } }));
    // One cell for each thing you asked for. Its helpers are a word in it, and stand in its sheet and in the list.
    const jobs = jobsAtWork(p, ctx.stopped), helpers = new Map(jobs.map((j) => [j.id, j.kids]));
    const every = [...c.leads.filter((x) => !x.fam.head.swarm), ...c.posts.filter((x) => !x.a.parent)], top = phone.matches ? SHOWN_PHONE - (needs.length ? 2 : 0) : SHOWN, list = [...every, ...settled].slice(0, every.length === top + 1 ? top + 1 : top), extra = Math.max(0, every.length - list.length);
    // Everyone keeps their place. Whoever comes takes a free one; only when nobody comes does the last one move up.
    const here = new Map(list.map((x) => [x.id, x])), fresh = list.filter((x) => !seats.includes(x.id)).map((x) => x.id);
    seats = seats.map((id) => (here.has(id) ? id : fresh.shift() ?? null)).concat(fresh);
    for (let i; (i = seats.indexOf(null)) >= 0;) { const last = seats.pop(); if (last !== null && i < seats.length) seats[i] = last; }
    list.splice(0, list.length, ...seats.map((id) => here.get(id)));
    shown = new Set(list.map((x) => x.a?.id).filter(Boolean));
    if (settled.length) { clearTimeout(again); again = setTimeout(() => root.isConnected && root.dispatchEvent(new Event("stage:size")), SETTLE); }

    // What you just answered stands where its question stood.
    const told = root.querySelector('[data-g="told"]')?._html || root.querySelector('[data-g="told-now"]')?._html; show(q("need"), c.forward.length || told); show(q("need-l"), c.forward.length);
    const once = mayOnce(c.forward.map((x) => x.need)); html(q("need-o"), once); show(q("need-o"), once);
    keyed(q("need-l"), c.forward, (x) => x.id, needRow, (li, x) => patchNeed(li, x.need, !once));
    if (!c.forward.some((x) => String(x.id) === open)) open = null;
    [...q("need-l").children].forEach((li, i) => {
      const on = open ? li.dataset.k === open : !i; li.classList.toggle("shut", !on); attr(li.querySelector(".need-n"), "aria-expanded", on ? null : "false");
      tissue(li).set({ state: on ? "needs" : "none", area: "var(--red)", seed: li.dataset.k, solid: .4 });
    });
    root.querySelector(".ag-stage").toggleAttribute("data-needs-you", !!(c.forward.length || told));

    show(q("cells"), list.length);
    const drawn = list.map((x) => cellOf(x, ctx, phone.matches && c.forward.length > 0, helpers));
    if (list.length) cells(q("cells"), drawn, { onOpen: (id) => { const a = drawn.find((x) => x.id === id)?.agent; if (a) onOpen(a); }, size });
    show(q("more"), extra);
    if (extra) html(q("more"), `<button class="ghost" type="button" data-show="live">Show all ${jobs.length} at work</button>`);
    idle(!list.length, p, ctx);
    return extra;
  }

  // Nobody at work: the last thing that came in, settled, and one way to start.
  function idle(on, p, ctx) {
    const box = q("idle");
    show(box, on); root.querySelector(".v-agents, .ag-stage").toggleAttribute("data-idle", on);
    if (!on) return;
    const all = (p.agents || []).filter((a) => ["done", "your_turn", "idle"].includes(stateOf(a, ctx.stopped)) && a.updated && !asks.has(a.id)).sort((x, y) => y.updated - x.updated), a = all.find((x) => x.last_text) || all[0];
    html(box, `${a ? `<button class="ag-last" type="button" data-sel="${esc(a.id)}"><b>${esc(nameOf(a))}</b><span>${esc(noTitle(a.last_text, a.title, nameOf(a)) || "It left no words behind.")}</span><small>${stateOf(a, ctx.stopped) === "your_turn" ? "Finished its turn" : "The last one that finished"}</small></button>` : `<div class="ag-last"><b>This is where they work</b><span>Give an agent one goal and watch it here.</span></div>`}
      <div class="ag-start"><p>${a ? "Read what came in, or put someone on the next thing." : "A chat you open in Claude Code shows up by itself, with its helpers."}</p><a class="btn" href="#/agents/new">Start an agent</a></div>`);
    const last = box.querySelector(".ag-last");
    if (last && last !== rest) { rest = last; tissue(last, { state: "finished", area: areaOf(a || {}) || "none", seed: a?.id || "nobody" }); }
  }
  phone.addEventListener("change", function turn() { if (root.isConnected) root.dispatchEvent(new Event("stage:size")); else phone.removeEventListener("change", turn); });
  return { draw };
}
