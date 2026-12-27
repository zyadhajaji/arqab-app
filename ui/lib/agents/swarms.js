// The missions Arqab started, as a board: what waits for what, what passed, what failed and why,
// tokens used, and whether the plan's limit has paused everything. The rules in here have no DOM, so node can test them.
import { post } from "../api.js";
import { dur, kilo } from "../pulse.js";
import { threadVar } from "../threads.js";
import { toast } from "../ui.js";
import { enc, esc, n } from "../util.js";
import { attr, el, html, keyed, show, text } from "./dom.js";
import { act, link } from "./link.js";
import { areaOf } from "./model.js";
import { noTitle } from "../question.js";

export const going = (m) => m.state === "running" || m.state === "queued" || !!m.checking;
const STAGE = { checks: "Being checked", tests: "Running its tests", review: "Being read by a second agent" };
const RETRIED = (m) => (m.escalated ? `, retried on ${m.model}` : "");

// What was looked at, in words: "Checked" alone promises more than there is.
export function checkedWord(m) {
  const c = m.check || {}, ran = (c.runs || []).filter((r) => r.ok).length, q = c.quotes?.ok || 0, said = [];
  if (m.review?.pass) said.push("a second agent agrees");
  if (ran) said.push("its tests pass");
  if (q) said.push(q === 1 ? "the quote is in the files" : "the quotes are in the files");
  const s = said.length > 1 ? `${said.slice(0, -1).join(", ")} and ${said.at(-1)}` : said[0] || "its check passed";
  return s.charAt(0).toUpperCase() + s.slice(1);
}
// One mark per mission: green only when something real vouched for it.
export function markOf(m) {
  if (m.checking) return { k: "run", mark: "…", word: STAGE[m.checking] || "Being checked" };
  if (m.state === "running") return { k: "run", mark: "●", word: m.escalated ? `Trying again on ${m.model}` : "Running" };
  if (m.state === "queued") return { k: "wait", mark: "○", word: "Waiting" };
  if (m.state === "failed") return { k: "bad", mark: "!", word: "Failed" };
  if (m.state === "killed") return { k: "off", mark: "×", word: "Stopped" };
  if (m.accepted) return { k: "ok", mark: "✓", word: "Accepted by you" };
  const v = m.check?.verdict;
  if (v === "passed") return { k: "ok", mark: "✓", word: `${checkedWord(m)}${RETRIED(m)}` };
  if (v === "failed") return { k: "bad", mark: "!", word: `Did not pass its check${RETRIED(m)}` };
  return { k: "ask", mark: "?", word: `Done, not checked${RETRIED(m)}` };
}

// The titles a waiting mission still waits for.
export const waitsFor = (m, byId) => (m.after || []).map((id) => byId.get(id)).filter((p) => p && (p.state !== "done" || p.checking || p.needs_you)).map((p) => p.title);

export function lineOf(m, byId, paused) {
  const on = waitsFor(m, byId);
  if (m.checking) return m.checking === "tests" ? "Arqab runs the project’s tests" : m.checking === "review" ? "A second reader compares it with “done when”" : "Arqab compares the answer with the files";
  if (m.state === "running") return m.last_line || "Started, nothing said yet";
  if (m.state === "queued") return on.length ? `Waiting on ${on.join(" and ")}` : m.reason || (paused ? "Starts when the pause is over" : "Starts when a place is free");
  if (m.state === "done") return m.accepted ? "You said it is fine as it is" : m.check?.why || noTitle(m.result, m.title).replace(/[#*`]/g, "").replace(/\s+/g, " ").trim() || "Finished without a written result";
  return m.reason || "No reason was logged";
}

// Rows of one group with whoever waits right under the last one it waits for.
export function order(ms) {
  const byId = new Map(ms.map((m) => [m.id, m])), deep = new Map();
  const depth = (m, hops = 0) => {
    if (deep.has(m.id) || hops > ms.length) return deep.get(m.id) || 0;
    const up = (m.after || []).map((id) => byId.get(id)).filter(Boolean), d = up.length ? 1 + Math.max(...up.map((p) => depth(p, hops + 1))) : 0;
    deep.set(m.id, d);
    return d;
  };
  ms.forEach((m) => depth(m));
  const place = new Map(ms.map((m, i) => [m.id, i])), kids = new Map(), out = [];
  const roots = ms.filter((m) => {
    const up = (m.after || []).filter((id) => byId.has(id));
    if (!up.length) return true;
    // Under the deepest one it waits for; of several equally deep, the last.
    const under = up.reduce((a, b) => (deep.get(b) > deep.get(a) || (deep.get(b) === deep.get(a) && place.get(b) > place.get(a)) ? b : a));
    kids.set(under, [...(kids.get(under) || []), m]);
    return false;
  });
  const walk = (m) => { out.push({ m, depth: deep.get(m.id) }); (kids.get(m.id) || []).forEach(walk); };
  roots.forEach(walk);
  return out;
}

// Swarms with something going first, then the newest. Missions started alone share one last group.
export function board(swarm) {
  const groups = new Map();
  for (const m of [...(swarm?.missions || [])].reverse()) {
    const id = m.swarm || "";
    if (!groups.has(id)) groups.set(id, { id, title: id ? m.swarm_title || "Group" : "", ms: [], at: 0 });
    const g = groups.get(id);
    g.ms.push(m);
    g.at = Math.max(g.at, m.created || 0);
  }
  const cap = swarm?.limits?.swarm_tokens || 0;
  const out = [...groups.values()].map((g) => {
    const count = (k) => g.ms.filter((m) => markOf(m).k === k).length;
    if (!g.id) g.ms.sort((a, b) => going(b) - going(a) || (b.created || 0) - (a.created || 0));
    const used = g.ms.reduce((s, m) => s + (m.tokens_used || 0), 0);
    return { id: g.id, title: g.title, rows: order(g.ms), total: g.ms.length, used, cap: g.id ? cap : 0, ok: count("ok"), bad: count("bad"), ask: count("ask"), run: count("run"), wait: count("wait"), off: count("off"), going: g.ms.some(going), at: g.at };
  });
  return out.sort((a, b) => !!b.id - !!a.id || b.going - a.going || b.at - a.at);
}
export const sumOf = (g) => [g.run && `${g.run} at work`, g.wait && `${g.wait} waiting`, g.ok && `${g.ok} checked`, g.ask && `${g.ask} not checked`, g.bad && `${g.bad} failed`, g.off && `${g.off} stopped`].filter(Boolean).join(", ");

const at = (secs) => { const d = new Date(secs * 1000), t = d.toTimeString().slice(0, 5); return d.toDateString() === new Date().toDateString() ? t : `${d.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" })} ${t}`; };
export const pauseLine = (p) => `Paused: ${p.why.charAt(0).toLowerCase()}${p.why.slice(1)}. Resumes ${at(p.until)}.`;

export const boardHtml = `<section class="swb" aria-label="Agents started from Arqab" hidden>
  <p class="swb-pause" role="status" hidden><b></b> <button class="ghost" type="button" data-resume>Go on now</button></p>
  <ul class="swb-over"></ul><div class="swb-gs"></div><button class="chip" type="button" data-clear hidden>Forget finished ones</button></section>`;

const makeRow = () => el(`<li class="mi"><span class="mi-m"><i aria-hidden="true"></i></span><a><b></b><span class="mi-l"></span></a><span class="mi-s"></span><span class="mi-c num"></span><button class="chip" type="button"></button></li>`);
function patchRow(li, { m, depth }, byId, paused) {
  const q = (s) => li.querySelector(s), k = markOf(m), live = going(m);
  li.className = `mi mk-${k.k}`;
  li.style.setProperty("--th", threadVar(areaOf(m)));
  li.style.setProperty("--in", Math.min(depth, 4));
  text(q(".mi-m i"), k.mark);
  attr(q("a"), "href", `#/agents/m/${enc(m.id)}`);
  text(q("a b"), m.title);
  const line = lineOf(m, byId, paused);
  text(q(".mi-l"), line);
  attr(q(".mi-l"), "title", line);
  text(q(".mi-s"), k.word);
  text(q(".mi-c"), m.started ? dur((m.ended || Date.now() / 1000) - m.started) : "");
  const b = q("button"), again = m.state === "failed" || m.state === "killed";
  attr(b, "data-kill", live ? m.id : null);
  attr(b, "data-again", again && !live ? m.id : null);
  show(b, live || again);
  text(b, live ? (m.checking ? "Skip check" : "Stop") : "Try again");
  attr(b, "aria-label", `${b.textContent}: ${m.title}`);
}

export function patchBoard(root) {
  const s = link.swarm, box = root.querySelector(".swb"), q = (x) => box.querySelector(x), ms = s?.missions || [];
  show(box, s);
  if (!s) return;
  const byId = new Map(ms.map((m) => [m.id, m])), groups = board(s);
  show(q("[data-clear]"), ms.some((m) => !going(m)));
  show(q(".swb-pause"), s.paused);
  if (s.paused) text(q(".swb-pause b"), pauseLine(s.paused));
  html(q(".swb-over"), (s.overlaps || []).slice(0, 4).map((o) => `<li><b class="mono">${esc(o.file)}</b> was changed by ${o.missions.map((id) => `<a href="#/agents/m/${enc(id)}">${esc(byId.get(id)?.title || id)}</a>`).join(" and ")}, each in its own copy. Merge one before the other.</li>`).join(""));
  if (!ms.length) return html(q(".swb-gs"), `<p class="hint">None yet. Give one agent a goal and it shows up here.</p>`);
  if (q(".swb-gs")._html) { html(q(".swb-gs"), ""); q(".swb-gs")._html = undefined; }
  keyed(q(".swb-gs"), groups, (g) => g.id || "alone", () => el(`<div class="swb-g"><div class="swb-t"><h3></h3><p class="meta num"></p></div><ul class="mis"></ul></div>`), (node, g) => {
    text(node.querySelector("h3"), g.title || (groups.length > 1 ? "On their own" : "Started one by one"));
    text(node.querySelector(".swb-t p"), sumOf(g));
    keyed(node.querySelector(".mis"), g.rows, (r) => r.m.id, makeRow, (li, r) => patchRow(li, r, byId, s.paused));
  });
}

// ---------- a failed check, on the result's own page ----------
export const failHtml = (m) => `<p>${esc(m.check?.why || "Its check failed")}${m.escalated ? ` <span class="meta">Retried on ${esc(m.model)}.</span>` : ""}</p>
  <p class="ag-yn"><button class="btn" type="button" data-again="${esc(m.id)}">Try again</button><button class="ghost" type="button" data-accept="${esc(m.id)}">Use it anyway</button><button class="ghost" type="button" data-lesson="${esc(m.id)}">Warn the next agents</button></p>`;

// Pinned by your click, so the next agents on this project are told. Nothing gets there without it.
export const lessonOf = (m) => ({
  kind: "lesson", title: `Agents: ${m.title}`.slice(0, 120), project: m.project || null, tags: ["agents"], pinned: true,
  body: `“${m.title}” did not pass its check. ${m.check?.why || ""}${m.done_when ? ` It had to meet: ${m.done_when}.` : ""} Avoid this.`.replace(/\s+/g, " "),
  source: { type: "mission", title: m.title, href: `#/agents/m/${m.id}` },
});

export function wireBoard(root) {
  root.addEventListener("click", async (e) => {
    const b = e.target.closest("[data-accept], [data-lesson], [data-resume]");
    if (!b) return;
    if (b.hasAttribute("data-resume")) return void act(() => post("/swarm/resume", {}), "Going on.");
    const m = link.swarm?.missions.find((x) => x.id === (b.dataset.accept || b.dataset.lesson));
    if (!m) return;
    if (b.dataset.accept) return void act(() => post("/swarm/accept", { id: m.id }), "Accepted. Whoever waited for it may start.");
    b.disabled = true;
    try {
      await post("/brain/memory", lessonOf(m));
      document.dispatchEvent(new Event("arqab:memory"));
      toast("Pinned. The next agents here are told.", { action: "Open brain", onAction: () => { location.hash = "#/brain"; } });
    } catch (err) { b.disabled = false; toast(err.message, { error: true }); }
  });
}

// ---------- the scoreboard ----------
export function scoreHtml(s) {
  if (!s?.rows?.length) return `<p class="hint">No answer has been checked yet.</p>`;
  const rows = [...s.rows].sort((a, b) => b.runs - a.runs);
  return `<table><thead><tr><th>Who</th><th>Model</th><th>Checked runs</th><th>Pass</th><th>Usual tokens</th></tr></thead><tbody>${rows.map((r) => `<tr><td>${esc(r.name || r.role || "No role")}${r.suggestion ? `<small>${esc(r.suggestion)}</small>` : ""}</td><td>${esc(r.model)}</td><td class="num">${r.passed + r.failed} of ${r.runs}</td><td class="num">${r.pass_rate == null ? "unknown" : `${Math.round(r.pass_rate * 100)}%`}</td><td class="num">${r.median_tokens == null ? "unknown" : kilo(r.median_tokens)}</td></tr>`).join("")}</tbody></table>
    <p class="hint">Unknown until ${n(s.sample, "run")} could be checked. A run nobody could verify never counts as a pass.</p>`;
}
