// One mission: what it was asked, what it is doing line by line, and what came out.
import { api, post } from "../api.js";
import { dur, kilo } from "../pulse.js";
import { threadVar } from "../threads.js";
import { fold as gyrus } from "../fold.js";
import { closeSheet, openSheet, toast } from "../ui.js";
import { enc, esc, md, unmark } from "../util.js";
import { attr, el, every, html, off, show, text } from "./dom.js";
import { act, killMission, link, refresh } from "./link.js";
import { areaOf, money, projectOf, stepOf } from "./model.js";
import { lookOf, tissue } from "../cells.js";
import { askHtml, fillDrafts, leaveChange, needsOf, takeOut, toldCard, toldOf, wireNeeds } from "../needs.js";
import { MAX_GOAL, answerTo, beforeQuestion, noTitle } from "../question.js";
import { pulse } from "../pulse.js";
import { missionWord } from "./godfather.js";
import { changeHtml, saysIt } from "./change.js";
import { mailFor, mailText } from "./send.js";
import { helpHtml } from "../help.js";
import { planPages } from "../plan.js";
import { checkedWord, going as isGoing, lineOf, failHtml, wireBoard } from "./swarms.js";

export const getMission = (id) => api(`/swarm/mission?id=${enc(id)}`);
// Its log in the words of the rest of the page. "ok", the attempt number and the model say nothing to a reader; a failure does.
export function logLine(l) {
  const t = String(l.text || "").split("\n").map((x) => unmark(x.replace(/^\s*(?:#{1,6}|>)\s+/, "").replace(/^(\s*)[-*+]\s+/, "$1"))).join("\n").replace(/^```.*$/gm, "").replace(/`/g, "").trim();
  if (l.kind === "tool") return { kind: "tool", text: stepOf({ kind: "tool", text: t }).text };
  if (l.kind === "result") return /^(?:ok|done)?$/i.test(t) ? null : { kind: "result", text: t };
  if (l.kind === "system") { const again = /^Attempt (\d+) started/.exec(t); return again ? { kind: "system", text: +again[1] > 1 ? "Started again" : "Started" } : /^Claude is ready/.test(t) ? null : { kind: "system", text: t }; }
  return t ? { kind: l.kind, text: t } : null;
}
// Another try that knows what was wrong. It is a new agent, so the first answer stays where it is.
export function tryAgain(m, wrong) {
  const head = `Do this job again. An earlier answer was wrong, and this is what was wrong with it:\n\n${wrong.trim()}\n\nThe job “${m.title}” was:\n`, room = MAX_GOAL - head.length - 80, cut = (t, n) => (t.length > n ? `${t.slice(0, n)}\n\n(cut here)` : t), goal = cut(String(m.goal || ""), Math.floor(room / 2));
  return { title: `${m.title.slice(0, 90)}, again`, goal: `${head}${goal}\n\nThe wrong answer:\n${cut(String(m.result || ""), room - goal.length - 20)}`.slice(0, MAX_GOAL), ...(m.done_when ? { done_when: m.done_when } : {}), ...(m.role ? { role: m.role } : {}), ...(m.project ? { project: m.project } : {}), ...(m.mode ? { mode: m.mode } : {}), ...(m.model ? { model: m.model } : {}) };
}
const reviewer = () => link.swarm?.roles?.find((r) => /review/i.test(`${r.id} ${r.name}`));
const clip = (s, max) => (s.length > max ? `${s.slice(0, max)}\n\n(cut here, the rest is on its page)` : s);

export const missionHtml = (m) => `<div class="v-agents"><article class="one" style="--th:${threadVar(areaOf(m))}">
  <a class="back" href="#/agents">← Agents</a>
  <header><span data-m="gy"></span><h1>${esc(m.title)}</h1><div class="det-cell" data-m="cell"><div><p class="det-do" data-m="st"></p><p class="det-st" data-m="where"></p></div></div><p class="one-wait" data-m="wait" hidden></p></header>
  <section class="asks sheetlet" data-m="ask" hidden></section>
  <p class="acts" data-m="now"><button class="ghost danger" type="button" data-do="stop">Stop</button><a class="ghost" data-m="chat">Open its chat</a></p>
  <section class="one-res" data-m="res" hidden><h2 class="sr">Result</h2><div class="one-md sheetlet" data-m="md"></div><p class="one-all" data-m="all" hidden><button class="link" type="button" data-do="all">Read all of it</button></p></section>
  <section class="one-ck" data-m="ck" hidden></section>
  <section class="one-chg" data-m="chg" hidden></section>
  <section class="one-send" data-m="send" hidden></section>
  <p class="acts" data-m="judge" hidden><button class="btn" type="button" data-do="keep">Good, keep it</button><button class="ghost" type="button" data-do="wrong">Wrong, try again</button></p>
  <p class="one-why" data-m="why" hidden></p>
  <details class="more one-more" data-m="more"><summary>More</summary><p class="acts"><button class="ghost" type="button" data-do="again">Run it again</button><button class="ghost" type="button" data-do="review" hidden>Have an agent check it</button><button class="ghost" type="button" data-do="check" hidden>Check it again</button></p></details>
  <div class="folds">
    <details class="fold" data-m="logf"><summary><h2>What it did</h2></summary><div class="fold-in"><ol class="one-log" data-m="log" tabindex="0" aria-label="What it did, step by step"></ol><p class="hint" data-m="quiet"></p></div></details>
    <details class="fold"><summary><h2>What you asked</h2></summary><div class="fold-in"><div class="one-goal">${esc(m.goal)}</div>${m.done_when ? `<h3>Done when</h3><div class="one-goal">${esc(m.done_when)}</div>` : ""}</div></details>
    <details class="fold"><summary><h2>Details</h2></summary><div class="fold-in"><dl class="det-n" data-m="num"></dl></div></details>
  </div></article></div>`;

// What Arqab found out about the answer, with the evidence.
// `shown`: the change itself stands on the page, so its files are not named here again.
export function checkHtml(m, shown = false) {
  const c = m.check, r = m.review;
  if (!c || m.checking) return "";
  const k = m.accepted ? "ok" : { passed: "ok", failed: "bad" }[c.verdict] || "ask";
  const word = m.accepted ? "Accepted by you" : { ok: checkedWord(m), bad: "Did not pass its check", ask: "Nobody checked this one" }[k];
  const bad = c.quotes?.bad || [];
  return `<h2 class="mk-${k}"><span class="mi-m"><i aria-hidden="true">${{ ok: "✓", bad: "!", ask: "?" }[k]}</i></span> ${k === "ok" && !m.accepted ? `Checked: ${word.charAt(0).toLowerCase()}${word.slice(1)}` : word}</h2>${m.needs_you ? failHtml(m) : `<p>${k === "ok" && !m.accepted && !r?.pass && !(c.runs || []).length ? "Whether the answer is right is for you to say." : esc(c.why)}</p>`}
    ${bad.length ? `<p class="ag-part">Not found in the files</p><ul class="one-bad">${bad.map((b) => `<li>${esc(b)}</li>`).join("")}</ul>` : ""}
    ${r ? `<p><b>${r.pass ? "The reviewer agrees" : "The reviewer says no"}</b> <span class="meta">${esc(r.model)}${m.escalated ? `, after a retry on ${esc(m.model)}` : ""}</span></p>${r.reasons.length ? `<ul class="one-bad">${r.reasons.map((x) => `<li>${esc(x)}</li>`).join("")}</ul>` : ""}` : ""}
    ${(c.runs || []).map((x) => `<details class="more"${x.ok ? "" : " open"}><summary><code>${esc(x.command)}</code> ${x.ok == null ? "did not finish" : x.ok ? "passes" : "fails"}</summary><pre class="ag-pre" tabindex="0">${esc(x.tail || "It wrote nothing.")}</pre></details>`).join("")}
    ${c.files?.length && !shown ? `<details class="more"><summary>${c.files.length === 1 ? "1 file" : `${c.files.length} files`} changed</summary><ul class="one-bad mono">${c.files.map((f) => `<li>${esc(f)}</li>`).join("")}</ul></details>` : ""}`;
}

export function mountMission(root, m) {
  wireBoard(root); wireNeeds(root);
  const g = (k) => root.querySelector(`[data-m="${k}"]`), btn = (k) => root.querySelector(`[data-do="${k}"]`);
  let opened = false, kept = false, sent = false, asking = false, lost = "", change = null, reading = false, changeOf = "", moving = "", know = null, whole = false, mailed = "";
  const question = () => needsOf(pulse.now || { agents: [], now: Date.now() / 1000 }).find((n) => n.kind === "reply" && n.id === m.id);
  // Answered longer ago than the pulse carries: the agent that goes on still has the answer in what it was asked.
  const said = (x) => x && { id: m.id, mission: true, next: x.id, answer: (/this is my answer:\n\n([\s\S]*?)\n\nThe question was:/.exec(x.goal) || [])[1] || "" };
  // What a builder changed: read once it has finished, and again when that could be another change.
  async function readChange(fresh) {
    const key = `${m.ended}|${m.accepted}|${m.check?.verdict}|${m.change_in}|${m.change_waits}`;
    if (m.mode !== "builder" || isGoing(m) || m.state !== "done" || (!fresh && changeOf === key)) return;
    changeOf = key; reading = !change;
    try { change = await api(`/swarm/change?id=${enc(m.id)}`); } catch { change = null; } finally { reading = false; } // an older Arqab only knows the names; then the check names the files
    if (root.isConnected) draw();
  }
  // Your plan and Money are only asked when the result says "send it".
  const readMail = () => { know ||= Promise.all([planPages(true).catch(() => []), api("/money").catch(() => null)]).then(([pages, money]) => { know = { pages, money }; if (root.isConnected) draw(); }); return know.pages ? mailFor(m, know.pages, know.money) : null; };
  // A long answer shows its beginning, so that what it rests on and what to do next stand on the same screen.
  function fold() { const md$ = g("md"); md$.classList.toggle("cut", !whole && !question()); const next = !!(reading || change?.files?.length || mailed); md$.classList.toggle("short", next); const over = md$.scrollHeight > md$.clientHeight + (next ? 60 : 120); if (!over) md$.classList.remove("cut"); show(g("all"), over || whole); text(btn("all"), whole ? "Show less of it" : "Read all of it"); }
  function draw() {
    const going = isGoing(m), byId = new Map((link.swarm?.missions || []).map((x) => [x.id, x])), proj = projectOf(m), since = m.started && (m.ended || Date.now() / 1000) - m.started;
    const bad = m.state === "failed", steps = (m.log || []).map((l) => [l, logLine(l)]).filter((x) => x[1]), on = steps.filter((x) => x[0].kind === "tool").at(-1), step = on && stepOf({ kind: "tool", text: on[0].text }), area = bad ? "var(--red)" : areaOf(m) || "none", work = m.state === "running";
    text(g("st"), work && step ? step.text : question() ? "Waiting for your reply" : m.state === "done" && !m.checking && !m.needs_you ? "Finished" : missionWord(m));
    html(g("gy"), gyrus(proj?.slug, { big: true }));
    html(g("where"), `${since ? `<span class="num">${dur(since)}</span>` : ""}${proj ? `<span><i class="thread"></i> <a href="#/p/${enc(proj.slug)}">${esc(proj.name)}</a></span>` : ""}${lost ? `<span>Not live: ${esc(lost)}</span>` : ""}`);
    tissue(g("cell")).set({ state: work ? lookOf("working", step?.kind) : m.state === "done" && !m.checking && !m.needs_you ? "finished" : m.checking ? "reading" : "waiting", area, live: work || !!m.checking, seed: m.id }); g("cell").classList.toggle("flat", !(work || m.checking));
    const rows = [["Time", since ? dur(since) : "not started"], ["Cost", money(m.cost_usd) || "not logged yet"], ["Tokens used", m.tokens_used == null ? "not logged yet" : kilo(m.tokens_used)], ["Written", m.tokens_out == null ? "not logged yet" : `${kilo(m.tokens_out)} tokens`], ...(m.tokens_cached ? [["Read again from cache", `${kilo(m.tokens_cached)} tokens`]] : []), ["Turns", m.turns ?? "not logged yet"], ["Model", m.model || "usual model"], ["May change files", m.mode === "builder" ? "yes" : "no"], ...(m.branch ? [["Branch", m.branch]] : []), ...(m.cwd ? [["Folder", m.cwd]] : []), ...(m.attempt > 1 ? [["Attempt", m.attempt]] : [])];
    html(g("num"), rows.map(([k, v]) => `<div><dt>${k}</dt><dd class="num${k === "Branch" || k === "Folder" ? " mono" : ""}">${esc(v)}</dd></div>`).join(""));
    show(g("wait"), m.after?.length);
    if (m.after?.length) html(g("wait"), `Builds on ${m.after.map((id) => `<a href="#/agents/m/${enc(id)}">${esc(byId.get(id)?.title || "one that was cleared")}</a>`).join(" and ")}${m.state === "queued" ? `. ${esc(lineOf(m, byId, link.swarm?.paused))}` : ""}`);
    // It ended with a question: that comes first, with the place to answer it.
    const ask = question();
    const next = !ask && (toldOf(pulse.now, m.id) || said(answerTo(m.id, link.swarm?.missions)));
    show(g("ask"), ask || next);
    html(g("ask"), ask ? `<h2>It asks you</h2>${askHtml(ask)}` : next ? toldCard(next) : ""); fillDrafts(g("ask"));
    readChange();
    const chg = !going && change ? changeHtml(change, { busy: moving }) : reading ? `<p class="hint" role="status">Reading what it changed</p>` : "", send = !going && !ask && !next && m.state === "done" && m.result ? readMail() : null;
    show(g("chg"), chg);
    if (g("chg")._was !== chg) { g("chg")._was = chg; const open = [...g("chg").querySelectorAll("details")].map((d) => d.open); g("chg").innerHTML = chg; if (open.length) [...g("chg").querySelectorAll("details")].forEach((d, i) => { d.open = !!open[i]; }); }
    show(g("send"), send);
    const post$ = send ? `<h2>The mail</h2><div class="help">${helpHtml(mailText(send))}</div>${send.deal ? `<p class="opens"><a class="ghost" href="#/money?deal=${enc(send.deal.id)}">See the deal: ${esc(send.deal.name)}</a></p>` : ""}` : "";
    // Drawn once: what you typed into it stays.
    if (mailed !== post$) { mailed = post$; g("send").innerHTML = post$; }
    const ck = checkHtml(m, !!chg);
    show(g("ck"), ck);
    html(g("ck"), ck);
    const log = g("log"), items = steps, low = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
    // The log only grows; a retry starts it over.
    if (log._first !== items[0]?.[0].at || items.length < log.children.length) { log.replaceChildren(); log._first = items[0]?.[0].at; }
    for (const [l, w] of items.slice(log.children.length)) log.append(el(`<li class="lg-${esc(w.kind)}"><time>${new Date(l.at * 1000).toTimeString().slice(0, 5)}</time><span>${esc(w.text)}</span></li>`));
    if (low) log.scrollTop = log.scrollHeight;
    show(log, items.length);
    text(g("quiet"), !items.length ? (m.state === "queued" ? "It has not started yet." : m.result ? "It wrote its result without other steps." : going ? (since > 60 ? `Nothing has come in for ${dur(since)}. If that goes on, stop it and start it again.` : "Its first step shows up here.") : "No steps were kept.") : m.state === "running" && m.idle > 60 ? `Quiet for ${dur(m.idle)}.` : "");
    show(g("res"), m.result); show(g("judge"), m.result && !going && !m.needs_you && !ask && !next);
    // Without a result yet, the steps are what there is to read.
    if (!opened) { opened = true; g("logf").open = !m.result && (going || items.length > 0); }
    if (m.result) { const t = noTitle(m.result, m.title); html(g("md"), md(ask || next ? beforeQuestion(t) : t)); }
    show(g("why"), (m.state === "failed" || m.state === "killed") && m.reason);
    text(g("why"), m.reason || "");
    show(btn("stop"), going); show(btn("again"), !going && !m.needs_you && !m.result); show(btn("check"), !going && m.state === "done"); text(btn("stop"), m.checking ? "Skip check" : "Stop");
    // One filled button on the page: the change that can go in, or the mail, comes before keeping the answer.
    btn("keep").className = reading || (change?.can && chg) || send ? "ghost" : "btn";
    // Without a result, running it again is the thing to do.
    const again = btn("again"), first = !m.result && !going; again.className = first ? "btn" : "ghost"; if (first !== (again.parentElement.parentElement !== g("more"))) (first ? g("now") : g("more").querySelector(".acts")).prepend(again);
    // The chat is a side road once there is a result: it waits under More.
    const side = !going && !first ? g("more").querySelector(".acts") : g("now"); if (g("chat").parentElement !== side) side.append(g("chat")); show(g("now"), going || first);
    show(g("more"), !going && !first);
    show(btn("review"), m.result && reviewer() && reviewer().id !== m.role);
    off(btn("keep"), kept); text(btn("keep"), kept ? "Kept in the brain" : "Good, keep it");
    off(btn("review"), sent);
    show(g("chat"), m.session);
    if (m.session) attr(g("chat"), "href", `#/c/${enc(m.session)}`);
    if (m.result) fold();
  }
  async function poll() {
    if (asking) return;
    asking = true;
    try { m = await getMission(m.id); lost = ""; } catch (e) { lost = e.message; } finally { asking = false; }
    if (root.isConnected) draw();
  }
  root.addEventListener("click", async (e) => {
    const what = e.target.closest("[data-do]")?.dataset.do;
    if (what === "all") { whole = !whole; draw(); if (!whole) g("res").scrollIntoView({ block: "nearest" }); }
    else if (what === "take" || what === "untake") {
      if (moving) return;
      moving = what; draw();
      try { change = await post(`/swarm/${what}`, { id: m.id, tree: change.tree }); refresh().catch(() => {}); if (what === "untake") toast("Taken back. Your files are as they were before."); }
      catch (err) { await readChange(true); if (!saysIt(change, err.message)) toast(err.message, { error: true, ms: 12000 }); } // why it can't is said once: on the page when it stands there
      moving = ""; if (root.isConnected) draw();
    } else if (what === "look") readChange(true);
    else if (what === "first") {
      if (moving) return;
      const by = e.target.closest("[data-id]").dataset;
      moving = what; draw(); if (await takeOut(by)) toast(`“${by.title}” is out of ${change.project} again.`);
      await readChange(true); moving = ""; if (root.isConnected) draw();
    } else if (what === "leave") { if (await leaveChange(m.id)) await readChange(true); }
    else if (what === "stop") { if (await killMission(m)) poll(); }
    else if (what === "check") { if (await act(() => post("/swarm/check", { id: m.id }), "Looking at it again.")) poll(); }
    else if (what === "wrong") askWrong();
    else if (what === "again" || e.target.closest("[data-again]")) {
      const r = await act(() => post("/swarm/retry", { id: m.id }), "Running again."), next = r?.missions?.[0]?.id || r?.id;
      if (next && next !== m.id) location.hash = `#/agents/m/${enc(next)}`; else if (r) poll();
    } else if (what === "keep") {
      try {
        await post("/brain/memory", { kind: "fact", title: m.title.slice(0, 120), body: m.result, project: m.project || null, tags: ["mission"], pinned: false, source: { type: "mission", title: m.title, href: `#/agents/m/${m.id}` } });
        kept = true; draw();
        document.dispatchEvent(new Event("arqab:memory"));
        toast("In the brain now.", { action: "Open brain", onAction: () => { location.hash = "#/brain"; } });
      } catch (err) { toast(err.message, { error: true }); }
    } else if (what === "review") {
      sent = true; draw();
      const r = await act(() => post("/swarm/launch", { title: `Review: ${m.title}`.slice(0, 80), role: reviewer().id, ...(m.project ? { project: m.project } : {}), goal: `Check this result before it is trusted. Say what is right, what is wrong or unproven, and what is missing.\n\nThe goal was:\n${m.goal}\n\nThe result:\n${clip(m.result, 12000)}` }));
      if (!r) { sent = false; draw(); } else toast("An agent is checking it.", { action: "Watch", onAction: () => { location.hash = r.missions?.[0] ? `#/agents/m/${enc(r.missions[0].id)}` : "#/agents"; } });
    }
  });
  function askWrong() {
    const d = openSheet({ title: "What was wrong?", cls: "job", body: `<label class="lab" for="wrong-t">Say it in a sentence<textarea class="field" id="wrong-t" rows="3" maxlength="1500" placeholder="For example: the prices are per year, not per month"></textarea></label><p class="hint">A new agent gets the job, this answer and your words. This answer stays here.</p><p class="error" role="alert" hidden></p>`, foot: `<button class="btn" type="submit">Try again</button>` }), t = d.querySelector("textarea"), go = d.querySelector("[type=submit]");
    t.focus();
    d.querySelector("form").addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!t.value.trim()) return t.focus();
      go.disabled = true;
      try {
        const r = await post("/swarm/launch", tryAgain(m, t.value)), next = r.missions?.[0]?.id;
        closeSheet(); toast("A new agent tries again with your words.", next ? { action: "Watch", ms: 9000, onAction: () => { location.hash = `#/agents/m/${enc(next)}`; } } : {}); refresh().catch(() => {});
      } catch (x) { go.disabled = false; const bad = d.querySelector(".error"); bad.textContent = x.message; bad.hidden = false; }
    });
  }
  draw();
  const log = g("log");
  log.scrollTop = log.scrollHeight;
  g("logf").addEventListener("toggle", () => { log.scrollTop = log.scrollHeight; });
  document.addEventListener("arqab:needs", function again() { if (root.isConnected) draw(); else document.removeEventListener("arqab:needs", again); });
  pulse.on(() => draw(), root);
  let beat = 0;
  every(1000, root, () => { const going = isGoing(m); if (going ? ++beat % 2 === 0 : ++beat % 10 === 0) poll(); else if (going) draw(); });
  refresh().then(() => root.isConnected && draw()).catch(() => {});
}
