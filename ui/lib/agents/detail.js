// One agent in full: what it was asked, what it did step by step, the files, what came out, and what you can do.
// Built once per agent, then patched, so a half-written message is never lost to an update.
import { api, post } from "../api.js";
import { kilo } from "../pulse.js";
import { threadVar } from "../threads.js";
import { ago, enc, esc, md } from "../util.js";
import { answer, askHtml, fillDrafts, needsOf, toldCard, toldOf, wireNeeds } from "../needs.js";
import { beforeQuestion, noTitle } from "../question.js";
import { permHtml } from "./ask.js";
import { attr, el, html, keyed, off, show, text } from "./dom.js";
import { stopIt } from "../stop.js";
import { act, linked, missionOf, permFor, stopState } from "./link.js";
import { act as now, areaOf, asks, doing, filesOf, money, nameOf, projectOf, slowWhy, stateOf, stepOf, stepsOf } from "./model.js";
import { lookOf, tissue } from "../cells.js";

export function makeDetail(id) {
  const node = el(`<div class="det" data-id="${esc(id)}">
    <div class="det-top"><div class="det-cell"><div><p class="det-do"></p><p class="det-st"></p></div></div><p class="det-slow" hidden></p></div>
    <div class="det-perm" hidden></div>
    <section class="det-q asks" hidden></section>
    <section class="det-res" hidden><h3>Result</h3><div class="one-md"></div></section>
    <div class="det-top"><div class="det-act"><button class="ghost danger" type="button" data-stop>Stop</button><a class="ghost" data-chat>Open chat</a><a class="ghost" data-mis hidden>Open its page</a></div><p class="hint det-why" hidden></p></div>
    <section><h3 class="det-ah">What it was asked</h3><div class="det-ask"></div><button class="det-all" type="button" data-all hidden>Read all of it</button></section>
    <form class="det-msg" hidden><label class="lab" for="det-t">Message this chat<textarea class="field" id="det-t" maxlength="4000" rows="2"></textarea></label><div><span class="hint"></span><button class="btn" type="submit">Send</button></div></form>
    <section><h3>What it did, newest first</h3><ol class="det-ev"></ol><button class="det-all" type="button" data-steps hidden>Show every step</button><p class="hint det-evn"></p></section>
    <section class="det-files" hidden><h3>Files</h3><ul></ul></section>
    <details class="more det-more"><summary>Details</summary><div class="det-g"></div><dl class="det-n"></dl></details></div>`);
  node.addEventListener("click", (e) => {
    const allow = e.target.closest("[data-allow]");
    if (e.target.closest("[data-stop]")) stopIt(node._agent);
    else if (allow) answer(allow);
    else if (e.target.closest("[data-all]")) { node.querySelector(".det-ask").classList.add("open"); show(e.target.closest("[data-all]"), false); }
    else if (e.target.closest("[data-steps]")) { node._every = true; node._again?.(); }
  });
  wireNeeds(node);
  node.querySelector("form").addEventListener("submit", async (e) => {
    e.preventDefault();
    e.stopPropagation();
    const box = node.querySelector("textarea"), t = box.value.trim();
    if (t && await act(() => post("/control/send", { session: node._agent.id, text: t }), "It reads your message when it finishes this turn.")) box.value = "";
  });
  return node;
}
// What was said to it and what it said back, from the index; and its mission, when Arqab started it.
async function load(node, a, m) {
  const t = Date.now();
  if (node._asked && t - node._asked < (a.ended ? 30000 : 12000)) return;
  node._asked = t;
  const [chat, mis] = await Promise.all([api(`/session?id=${enc(a.id)}`).catch((e) => ({ error: e.status === 404 ? "missing" : e.message })), m ? api(`/swarm/mission?id=${enc(m.id)}`).catch(() => null) : null]);
  if (!chat.error) node._chat = chat; else node._chatError = chat.error;
  if (mis) node._mission = mis;
  if (node.isConnected) node._again?.();
}
// The last half hour, one bar a minute.
export function strip(list) {
  const v = list?.length ? list : Array(30).fill(0), top = Math.max(4, ...v);
  const d = v.map((n, i) => { const h = n ? Math.max(0.12, n / top) * 10 : 0.6; return `M${(i * 4 + 1).toFixed(0)} ${(10 - h).toFixed(1)}h2.4V10h-2.4z`; });
  return `<svg viewBox="0 0 120 10" preserveAspectRatio="none" aria-hidden="true"><path d="${d.join("")}"/></svg>`;
}
const real = (t) => t && !/^\s*(?:<(?:system-reminder|command-|local-command|task-notification)|\[Request interrupted)/.test(t);
const EVENT = { started: "Started", finished: "Finished", stopped: "Stopped", stuck: "Went quiet", needs_you: "Needed you" };
// Its story, from its log and the steps we saw. No DOM, so node can test it.
export function story(a, chat, mission, seen) {
  const msgs = chat?.messages || [], asks = msgs.filter((x) => x.role === "user" && real(x.text)), said = msgs.filter((x) => x.role === "assistant" && x.text?.trim());
  const ask = mission?.goal || (a.kind === "subagent" || a.mission ? asks[0] : asks[asks.length - 1])?.text || "";
  const over = !["working", "waiting", "stuck"].includes(a.state), result = mission?.result || (over ? said[said.length - 1]?.text || a.last_text : "") || "";
  const steps = [
    ...seen.filter((e) => e.kind !== "text" || !said.some((m) => Math.abs((m.ts || 0) - e.at) < 3)).map((e) => (e.kind === "tool" ? { at: e.at, ...stepOf(e) } : e.kind === "text" ? { at: e.at, kind: "said", text: e.text } : { at: e.at, kind: e.kind, text: EVENT[e.kind] || e.text })),
    ...said.filter((x) => !(over && x.text === result)).map((x) => ({ at: x.ts, kind: "said", text: x.text })),
  ].filter((x) => x.text).sort((x, y) => (y.at || 0) - (x.at || 0));
  // The same step several times in a row is one line with a count.
  const out = [];
  for (const s of steps) { const last = out[out.length - 1]; if (last && last.kind === s.kind && last.text === s.text) last.times++; else out.push({ ...s, times: 1 }); }
  return { ask, result, steps: out };
}

export function patchDetail(node, a, p, ctx) {
  const q = (s) => node.querySelector(s), st = stateOf(a, ctx.stopped), perm = permFor(a), proj = projectOf(a), m = missionOf(a), lead = a.parent && ctx.byId?.get(a.parent);
  node._agent = a;
  node._again = () => patchDetail(node, node._agent, ctx.p || p, ctx);
  load(node, a, m);
  node.style.setProperty("--th", threadVar(areaOf(a)));
  html(q(".det-st"), [a.started ? `<span class="num"${a.ended || !["working", "waiting", "stuck"].includes(st) ? "" : ` data-since="${a.started}"`}>${ctx.clock(a)}</span>` : "", proj ? `<span><i class="thread"></i> <a href="#/p/${enc(proj.slug)}">${esc(proj.name)}</a></span>` : "", lead ? `<span class="meta">sent by <a href="#/c/${enc(lead.id)}">${esc(nameOf(lead))}</a></span>` : ""].filter(Boolean).join(""));
  // The same cell as on the page you came from.
  const slow = a.slow && st === "working", area = areaOf(a) || "none";
  // Once it has ended, its state is one small line: the answer is what you came for.
  q(".det-cell").classList.toggle("flat", !["working", "waiting", "stuck"].includes(st));
  tissue(q(".det-cell")).set({ state: ["stuck", "stopped"].includes(st) || st === "waiting" ? "waiting" : lookOf(st, now(a, st).kind), area, live: st === "working", seed: a.id });
  text(q(".det-do"), st === "waiting" && !perm && toldOf(p, a.id) ? "You answered it" : ["done", "your_turn"].includes(st) && !asks.has(a.id) ? `${doing(a, st)} ${ago(a.updated)}` : doing(a, st, perm));
  show(q(".det-slow"), slow);
  if (slow) html(q(".det-slow"), `<b class="red">Slow</b>, ${esc(slowWhy(a))}`);
  show(q(".det-perm"), perm);
  if (perm) html(q(".det-perm"), permHtml(perm));

  const q1 = needsOf(p).find((n) => (n.kind === "reply" || n.kind === "question") && (n.id === a.id || (n.mission && n.id === a.mission)));
  const told = !q1 && (toldOf(p, a.id) || (a.mission && a.kind !== "subagent" && toldOf(p, a.mission)));
  show(q(".det-q"), q1 || told); html(q(".det-q"), q1 ? `<h3>It asks you</h3>${askHtml(q1)}` : told ? toldCard(told) : ""); fillDrafts(q(".det-q"));

  const s = story({ ...a, state: st }, node._chat, node._mission, stepsOf(a.id));
  show(q(".det-res"), s.result);
  if (s.result) html(q(".det-res .one-md"), md(((t) => (q1 || told ? beforeQuestion(t) : t))(noTitle(s.result, a.title, nameOf(a), m?.title))));
  text(q(".det-ah"), a.kind === "subagent" || a.mission ? "What it was asked" : "What you last asked");
  const ask = q(".det-ask");
  html(ask, s.ask ? md(s.ask) : `<p class="hint">${node._chat || node._chatError === "missing" ? "Not read yet. It shows up here within a few minutes." : node._chatError ? esc(node._chatError) : "Reading its log."}</p>`);
  if (!ask.classList.contains("open")) show(q("[data-all]"), ask.scrollHeight > ask.clientHeight + 6);
  const max = node._every ? 200 : 8;
  keyed(q(".det-ev"), s.steps.slice(0, max), (x) => `${x.at}|${x.kind}|${x.text.slice(0, 60)}`, () => el(`<li><time></time><div></div></li>`), (li, x) => {
    li.className = `ds-${x.kind}`;
    text(li.querySelector("time"), x.at ? new Date(x.at * 1000).toTimeString().slice(0, 5) : "");
    html(li.querySelector("div"), x.kind === "said" ? md(x.text) : `<p>${esc(x.text)}${x.times > 1 ? ` <span class="meta">${x.times} times</span>` : ""}</p>`);
  });
  show(q("[data-steps]"), s.steps.length > max);
  text(q(".det-evn"), !s.steps.length ? (["working", "waiting", "stuck"].includes(st) ? (a.started && Date.now() / 1000 - a.started > 60 ? "Nothing to show yet. It is running, but it has not written a step." : "Its next step shows up here.") : s.result ? "It finished before this page was open, so only its result is here. The chat has the rest." : "No steps were kept.") : node._every ? "Tools it used before you opened this page may be missing." : "");

  html(q(".det-g"), strip(a.blades));
  const cost = money(m?.cost_usd);
  const rows = [
    ["Speed", a.speed == null ? "not known yet" : `${kilo(a.speed)} tokens a minute`], ["Tools used", a.tools ?? "unknown"],
    ["Written", a.tokens_out == null ? "unknown" : `${kilo(a.tokens_out)} tokens`], ["Reading at once", a.context_tokens == null ? "unknown" : `${kilo(a.context_tokens)} tokens`],
    ["Model", esc(a.model || "unknown")], ...(a.agent_type ? [["Kind", esc(a.agent_type)]] : []), ...(a.children ? [["Helpers", a.children]] : []), ...(cost ? [["Cost so far", cost]] : []),
  ];
  html(q(".det-n"), rows.map(([k, v]) => `<div><dt>${k}</dt><dd class="num">${v}</dd></div>`).join(""));
  const files = [...(node._mission?.check?.files || []).map((name) => ({ name: name.split(/[\\/]/).pop(), how: "write" })), ...filesOf(stepsOf(a.id))];
  show(q(".det-files"), files.length);
  html(q(".det-files ul"), files.slice(0, 24).map((f) => `<li>${esc(f.name)} <span class="meta">${{ write: "changed", look: "looked at", read: "read" }[f.how]}</span></li>`).join(""));

  attr(q("[data-chat]"), "href", `#/c/${enc(a.id)}`);
  show(q("[data-mis]"), m);
  if (m) attr(q("[data-mis]"), "href", `#/agents/m/${enc(m.id)}`);
  const going = ["working", "waiting", "stuck"].includes(st), stop = stopState(a);
  show(q("[data-stop]"), going);
  off(q("[data-stop]"), stop.wait);
  text(q("[data-stop]"), stop.word);
  show(q(".det-why"), going && stop.deaf); text(q(".det-why"), "It may not have heard. Press Esc in its own window.");
  // A message is handed over when a turn ends, so it only makes sense while one is going.
  show(q(".det-msg"), a.kind !== "subagent" && going && linked());
  const queued = ctx.control?.queued?.filter((x) => x.session === a.id).length || 0;
  text(q(".det-msg .hint"), queued ? `${queued} waiting to be read.` : "Read when this turn ends.");
}
