// The Agents screen: everybody at work as living cells and one main action, the list, and the rest folded away.
import { dur, pulse } from "../pulse.js";
import { closeSheet, openSheet } from "../ui.js";
import { ago, enc, esc, n, now } from "../util.js";
import { answeredHtml, mayOnce, needRow, needWords, needsOf, patchNeed, wireNeeds } from "../needs.js";
import { makeDetail, patchDetail } from "./detail.js";
import { el, every, html, keyed, show, text } from "./dom.js";
import { limitsHtml, patchGod, scoreboardHtml, stoppedHtml, wireGod } from "./godfather.js";
import { allAtWork, hooksNote, link, linked, refresh, watch } from "./link.js";
import { SHOW, drawList, finishedOf, listHtml, wireList } from "./list.js";
import { atWorkWords, families, jobsAtWork, nameOf, remember, stateOf, stream } from "./model.js";
import { mountStage, stageHtml } from "./stage.js";
import { board, boardHtml, patchBoard, sumOf, wireBoard } from "./swarms.js";

const CUT_MS = 2600;
export const headHtml = (go) => `<header class="rm-head"><div><h1 data-g="say">Agents</h1><p class="rm-sum" data-g="sum"></p><p class="rm-lost" data-g="lost" role="status" hidden></p></div><div class="ag-go">${go}</div></header>`;
const fold = (k, title, body) => `<details class="fold" data-fold="${k}"><summary><h2>${title}</h2><span class="meta" data-g="f-${k}"></span></summary><div class="fold-in">${body}</div></details>`;
export const wallHtml = `<div class="v-agents">
  ${headHtml(`<a class="ghost" href="#/skills">Skills</a><a class="btn" href="#/agents/new" aria-label="Start an agent"><span>Start an agent</span><span>Start</span></a>`)}${stageHtml}
  <p class="sr" data-g="tell" role="status"></p>
  <details class="fold ag-far" data-fold="rest"><summary><h2>Everyone else</h2><span class="meta" data-g="f-rest"></span></summary><div class="ag-rest">${listHtml}
    <div class="folds">${fold("missions", "Started from Arqab", boardHtml)}${fold("past", "As it happens", `<ol class="feed" data-g="feed" tabindex="0" aria-label="Live events"></ol>${stoppedHtml}`)}${fold("score", "How well they did", scoreboardHtml)}${fold("limits", "Limits", limitsHtml)}<div data-g="hooks" hidden>${hooksNote()}</div></div>
  </div></details></div>`;

// The headline and the facts under it. It counts what you asked for; the helpers are a word beside it.
export function headline(g, p, fams, needs) {
  const jobs = jobsAtWork(p, fams.stopped), run = jobs.length, kids = jobs.reduce((k, j) => k + j.kids, 0), all = allAtWork(p), slow = p.agents.filter((a) => SHOW.slow[1](a, stateOf(a, fams.stopped))).length;
  text(g("say"), run ? atWorkWords(run) : "Nobody is working");
  html(g("sum"), [needs.length ? `<button type="button" class="red" data-needs>${needWords(needs.length)}</button>` : "Nothing needs you", run && kids ? `${n(kids, "helper")}` : "", slow ? `<button type="button" data-show="slow">${slow} slow or quiet</button>` : "", all.can.length + all.cant.length > 1 ? `<button type="button" data-stop-all>Stop all</button>` : ""].filter(Boolean).map((s) => `<span>${s}</span>`).join(""));
}

export function mountWall(root, qs) {
  const g = (k) => root.querySelector(`[data-g="${k}"]`);
  const ctx = { sel: new URLSearchParams(qs).get("sel"), keep: new Map(), stopped: new Set(), byId: new Map(), control: null, clock: () => "" };
  const born = Date.now();
  let p = null, arrived = 0, skew = 0, det = null, asked = null, fams = null, painted = false;
  // The server's clock, so elapsed times are right on a phone whose clock is not.
  const clock = () => now() + skew;
  ctx.clock = (a) => dur((a.ended || (["working", "waiting", "stuck"].includes(a.state) ? clock() : a.updated || clock())) - a.started);
  const stage = mountStage(root, { clock: ctx.clock, needRow, patchNeed, mayOnce, onOpen: select });

  function select(id) { ctx.sel = id; det = null; drawDetail(); }
  function drawDetail() {
    // The sheet it was in is gone (closed, or a question took its place).
    if (det && !det.isConnected) { det = null; ctx.sel = null; return; }
    const a = ctx.sel && ctx.byId.get(ctx.sel);
    if (!a) return;
    if (!det) {
      det = makeDetail(a.id);
      let go = "";
      const mine = det, d = openSheet({ title: nameOf(a), body: "", cls: "v-agents agents-sheet", onClose: () => { if (det === mine) { det = null; ctx.sel = null; } if (go) location.hash = go; } });
      // The sheet's own form would swallow the message form, so it is swapped out.
      const form = d.querySelector("form"), box = document.createElement("div");
      box.className = form.className;
      box.append(...form.childNodes);
      form.replaceWith(box); box.querySelector("[data-close]")?.focus();
      d.querySelector(".sheet-body").append(det);
      // Closing the sheet steps back in history, so a link inside it waits until that is done.
      det.addEventListener("click", (e) => { const to = e.target.closest('a[href^="#"]'); if (to) { e.preventDefault(); go = to.getAttribute("href"); closeSheet(); } });
    }
    patchDetail(det, a, p, ctx);
  }

  function draw() {
    if (!root.isConnected) return;
    const lost = p ? pulse.link === "off" && Date.now() - arrived > 4000 : Date.now() - born > 2500;
    show(g("lost"), lost);
    if (lost) text(g("lost"), p ? `Not live. This is how it looked ${ago(p.now) || "a moment ago"}; trying again.` : "The live feed isn’t answering yet. Trying again.");
    patchBoard(root);
    patchGod(root, p);
    folds();
    show(g("hooks"), link.control && !linked());
    if (!p) return;
    remember(p);
    ctx.p = p;
    ctx.control = link.control;
    ctx.byId = new Map(p.agents.map((a) => [a.id, a]));
    const needs = needsOf(p), need = needs.length; // first: it says which questions are answered
    const seen = families(p, { swarm: link.swarm });
    ctx.stopped = seen.stopped;
    // Someone who was at work a moment ago and is stopped now stays long enough to see the cable go.
    if (fams) for (const f of fams.live) for (const a of f.rows) if (seen.stopped.has(a.id) && !ctx.keep.has(a.id) && !fams.stopped.has(a.id)) { ctx.keep.set(a.id, 1); setTimeout(() => { ctx.keep.delete(a.id); draw(); }, CUT_MS); }
    fams = families(p, { swarm: link.swarm, keep: ctx.keep });
    ctx.needs = new Set(needs.map((x) => x.id));
    headline(g, p, fams, needs);
    // Said aloud only when the count of people waiting for you changes.
    const say = need ? `${needWords(need)}: ${needs.map((x) => x.title).join(", ")}` : "";
    if (asked !== null || need) text(g("tell"), say);
    asked = need;
    { const box = g("told"), open = box.querySelector("details")?.open; html(g("told-now"), answeredHtml(p, "now")); show(g("told-now"), g("told-now")._html); html(box, answeredHtml(p, "rest")); show(box, box._html); if (open) { const d = box.querySelector("details"); if (d) d.open = true; } }
    ctx.extra = stage.draw(fams, p, needs, ctx);
    { const k = finishedOf(p, ctx); text(g("f-rest"), k ? `${k} finished` : ""); }
    drawList(root, p, ctx);
    past();
    drawDetail();
    painted = true;
  }

  // What each folded part would say, in a few words, so it only has to be opened when it matters.
  function folds() {
    const s = link.swarm, all = board(s), sum = sumOf(["run", "wait", "ok", "ask", "bad", "off"].reduce((o, k) => ({ ...o, [k]: all.reduce((t, x) => t + x[k], 0) }), {})), c = s?.score, l = s?.limits;
    html(g("f-missions"), s?.paused ? `<b class="red">Paused by your plan’s limit</b>` : esc(sum || (s ? "None yet" : link.swarmError === "missing" ? "Not in this version" : "")));
    text(g("f-score"), c && c.done + c.failed + c.killed ? `${c.done} done, ${c.failed} failed` : s ? "Nothing finished yet" : "");
    // Nothing in it, nothing to open.
    show(fold("missions"), s?.paused || all.length); show(fold("score"), c && c.done + c.failed + c.killed);
    text(g("f-limits"), l ? `At most ${l.max_parallel} at once${l.auto_kill ? ", slow ones are stopped" : ""}` : "");
  }
  const fold = (k) => root.querySelector(`[data-fold="${k}"]`);
  function past() {
    const lines = stream(p.events, p.agents);
    text(g("f-past"), lines[0] ? `${lines[0].who} ${lines[0].rest}` : "Nothing yet");
    if (lines.length) keyed(g("feed"), lines, (l) => l.key, () => el(`<li><time></time><p><b></b> <span></span></p></li>`), (li, l, fresh) => {
      li.className = `ev-${l.e.kind}${fresh && painted ? " new" : ""}`;
      text(li.querySelector("time"), new Date(l.e.at * 1000).toTimeString().slice(0, 5));
      text(li.querySelector("b"), l.who);
      text(li.querySelector("span"), `${l.rest}${l.more ? `, after ${l.more} other step${l.more === 1 ? "" : "s"}` : ""}`);
    });
    show(fold("past"), lines.length);
  }

  wireGod(root, () => p);
  wireBoard(root);
  wireNeeds(root);
  wireList(root, ctx, draw);
  root.addEventListener("stage:size", () => p && draw());
  root.addEventListener("click", (e) => {
    const page = e.target.closest("[data-open]");
    if (page) { location.hash = `#/agents/m/${enc(page.dataset.open)}`; return; }
    const s = e.target.closest("[data-sel]");
    if (s?.dataset.sel) select(s.dataset.sel);
  });
  root.addEventListener("keydown", (e) => {
    const row = e.target.closest?.(".ag-b, .ag-cells .cell-hit"), step = { ArrowDown: 1, ArrowUp: -1, ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!row || !step) return;
    const all = [...root.querySelectorAll(row.matches(".ag-b") ? ".ag-b" : ".ag-cells .cell-hit[href]")];
    e.preventDefault();
    all[all.indexOf(row) + step]?.focus();
  });
  every(1000, root, () => { for (const node of document.querySelectorAll("[data-since]")) text(node, dur(clock() - +node.dataset.since)); });
  watch(draw, root);
  refresh().catch(() => {});
  { const k = new URLSearchParams(qs).get("show"), d = k && fold(k); if (d) { root.querySelector(".ag-far").open = d.open = true; setTimeout(() => d.scrollIntoView({ block: "start" }), 300); } }
  draw();
  pulse.on((next) => { if (next && next !== p) arrived = Date.now(); p = next; if (p?.now) skew = p.now - now(); draw(); }, root);
}
