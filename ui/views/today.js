// Home: the room, and nothing below it. The Mind in the middle, one true sentence, the one thing to do now (the first open line
// of the plan, or without one the next step from Money: lib/next.js),
// what needs you on the left and who is at work on the right. Everything else lives on its own screen.
// Printed fresh on every visit; after that only the parts that change are patched.
import { AuthError, api, areaLabel, bySlug, core, store } from "../lib/api.js";
import { ago, enc, esc, n } from "../lib/util.js";
import { pulse } from "../lib/pulse.js";
import { answeredHtml, mayOnce, needRow, needWords, needsOf, patchNeed, stepReady, wireNeeds } from "../lib/needs.js";
import { keyed } from "../lib/agents/dom.js";
import { watch } from "../lib/agents/link.js";
import { act, jobsAtWork, nameOf } from "../lib/agents/model.js";
import { threadVar } from "../lib/threads.js";
import { calm } from "../lib/motion.js";
import { host } from "../lib/brain/host.js";
import { greeting } from "../lib/brain/greeting.js";
import { toast } from "../lib/ui.js";
import { planPages, ticker } from "../lib/plan.js";
import { lineup, nextInPlan, projectOf, saveTick } from "../lib/next.js";
import { mailedAt, openJob, openStep, setMailed } from "../lib/job.js";
import { readyHtml, stepOf } from "../lib/ready.js";
import { leftover, newId, press } from "../lib/save.js";
import { dueText, todayIso } from "../lib/money/format.js";
import { areaFor, dealBrings, dealWorth, projectBrings } from "../lib/money/worth.js";
import { layer, unlayer } from "../lib/back.js";
import { foldName, projectIn } from "../lib/fold.js";

// ---------- pure helpers ----------
const two = (v) => String(v).padStart(2, "0");
export const iso = (d) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
// Where the step stands, or how long it takes (lib/ready.js).
export const stepFact = (step, p, project = null) => readyHtml(stepReady({ ...stepOf({ ...step, job: step }), project }, p), step.minutes);
const known = (v) => typeof v === "number" && Number.isFinite(v);
// The owner's own calendar day, the same date Money shows.
export const today$ = (at = new Date()) => ({ key: iso(at), next: iso(new Date(at.getFullYear(), at.getMonth(), at.getDate() + 1)), start: +new Date(at.getFullYear(), at.getMonth(), at.getDate()) / 1000 });
export const doneToday = (moves, ed) => (moves || []).filter((mv) => mv.status === "done" && mv.done_at >= ed.start).length;
export function lasted(s) {
  if (!known(s) || s < 60) return "under a minute";
  const min = Math.floor(s / 60), h = Math.floor(min / 60);
  return min < 60 ? `${min} min` : h < 48 ? `${h}h ${two(min % 60)}m` : n(Math.floor(h / 24), "day");
}
const safe = (href) => (/^(#\/|https?:\/\/)/.test(href || "") ? esc(href) : "");
const since = (at, f = "for") => (at ? `<time data-at="${Number(at)}" data-f="${f}"></time>` : "");
const agentHref = (a) => (a.mission ? `#/agents/m/${enc(a.mission)}` : `#/c/${enc(a.id)}`);

// ---------- patching ----------
function tick(root) {
  const t = Date.now() / 1000;
  for (const el of root.querySelectorAll("time[data-at]")) {
    const at = +el.dataset.at, text = el.dataset.f === "ago" ? ago(at) : `${el.dataset.f === "for" ? "for " : ""}${lasted(t - at)}`;
    if (el.textContent !== text) el.textContent = text;
  }
}
// Writes a slot only when it really changed, and keeps opened details and the keyboard's place.
const drawn = new WeakMap();
function set(el, html) {
  if (drawn.get(el) === html) return;
  drawn.set(el, html);
  const held = el.contains(document.activeElement) ? [...el.querySelectorAll("a, button, summary")].indexOf(document.activeElement) : -1;
  const open = !!el.querySelector("details[open]");
  el.innerHTML = html;
  el.hidden = !html;
  if (open) el.querySelector("details")?.setAttribute("open", "");
  tick(el);
  if (held >= 0) { const f = el.querySelectorAll("a, button, summary"); f[Math.min(held, f.length - 1)]?.focus({ preventScroll: true }); }
}
// ---------- the page ----------
const good = {
  money: (v) => (v?.goal && Array.isArray(v.moves) ? v : null),
  plan: (v) => (v.length ? v : null),
  insights: (v) => (Array.isArray(v?.insights) ? v.insights : null),
};
const PATHS = { money: "/money", insights: "/brain/insights", plan: planPages };
// A part that cannot be reached is null; the page says so calmly instead of failing whole.
async function read(name) {
  try { return good[name](await (PATHS[name].call ? PATHS[name](true) : api(PATHS[name]))); } catch (e) { if (e instanceof AuthError) throw e; return null; }
}

export async function today() {
  // The words wait for the next step and the plan only. Projects, areas and what the brain noticed fill in behind them.
  await leftover();
  const base = core(true), notes = read("insights"), d = { insights: null };
  base.catch(() => {}); notes.catch(() => {});
  const money = read("money"); money.catch(() => {});
  // After a yes the step that brings the money in comes before the plan, so both are read first.
  [d.plan, d.money] = await Promise.all([read("plan"), money]);
  const led = !!nextInPlan(d.plan);
  if (!led && !d.money) await base.catch((e) => { if (e instanceof AuthError || e.offline) throw e; });
  if (!led && !d.money?.moves.length) d.insights = await notes;
  const rest = Promise.all([base.catch(() => {}), notes.then((x) => { d.insights = x; })]);
  const html = `<div class="v-today" data-mind>
    <section class="room" aria-label="Now">
      <div class="word"><p class="greet" data-s="greet"></p><article class="lead" data-s="lead" aria-labelledby="lead-h"></article></div>
      <section class="corner near-l" data-s="mini" aria-labelledby="mini-h"></section>
      <section class="corner near-r" data-s="crew" aria-labelledby="crew-h"></section>
      <section class="corner near-r region" data-s="region" aria-labelledby="region-h" hidden></section>
    </section>
    <p class="sr" role="status" data-s="say"></p>
  </div>`;
  return { html, title: "Home", bleed: true, room: true, mind: true, after: (root) => run(root, d, rest) };
}

function run(root, d, rest) {
  const s = Object.fromEntries([...root.querySelectorAll("[data-s]")].map((el) => [el.dataset.s, el]));
  let ed = today$(), front = null, leadInsight = null, busy = 0, edits = 0, heard = false, p = null;

  const prize = (mv) => {
    const deal = mv?.deal && d.money.deals?.find((x) => x.id === mv.deal && x.stage !== "won" && x.stage !== "lost");
    const worth = deal && dealBrings(deal, d.money.goal?.currency);
    return worth ? `<b>${esc(worth)}</b>` : "";
  };
  // Where the step on screen stands; it can change while you look.
  let fact = "";
  const stands = () => {
    if (step) return stepFact(step, p, projectOf(step.move && d.money?.moves.find((x) => x.id === step.move) || {}, d.money));
    const mv = front && d.money?.moves.find((x) => x.id === front); return mv ? readyHtml(stepReady({ title: mv.title, project: projectOf(mv, d.money), move: mv, from: { pages: d.plan, money: d.money } }, p), mv.minutes) : "";
  };
  let step = null; // the plan's next open line, when there is one
  // Whose job it is: the project's fold and name, and its place on the brain lit while the job stands here.
  const who = (slug) => { host.lead(slug || null); return slug ? foldName(slug, { lit: true, cls: "gy-s", link: true }) : ""; };
  function leadStep() {
    front = null;
    // On Home nothing stands "below": what the line points to is on the plan's page.
    const rest = esc(step.rest.replace(/^\p{Ll}/u, (c) => c.toUpperCase())).replace(/\bbelow(?=[.,;:!?]|$)/g, "in your plan");
    // What it can bring and when it was due, when the line belongs to a step on Money.
    const mv = step.move && d.money?.moves.find((x) => x.id === step.move);
    const facts = [prize(mv), fact = stands(), mv?.due && mv.due < todayIso() ? `<span class="red">${dueText(mv.due)}</span>` : "", who((mv && projectOf(mv, d.money)) || projectIn(`${step.title} ${step.rest}`)?.slug), `<a href="#/plan">See the plan</a>`].join("");
    set(s.lead, `<h1 id="lead-h" class="${size(step.title)}">${esc(step.title)}</h1>${rest ? `<p class="stand">${rest}</p>` : ""}
      ${facts ? `<p class="facts num">${facts}</p>` : ""}${sent(step.title)}
      <div class="acts"><button class="btn" type="button" data-help>Help me do it</button><button class="ghost" type="button" data-tick>Done</button></div>`);
  }
  // A mail you opened from here: Arqab can't see whether it went out, so it asks.
  const sent = (title) => (mailedAt(title) ? `<p class="stand sent">You opened this mail ${ago(mailedAt(title) / 1000)}. Did you send it? Then press Done. <button type="button" class="link" data-unsent="${esc(title)}">Not sent</button></p>` : "");
  // The deal that said yes: its agreement, its invoice, its first payment.
  function leadMoney(mv) {
    front = mv.id; leadInsight = null;
    const deal = d.money.deals?.find((x) => x.id === mv.deal), worth = dealWorth(deal, d.money.goal?.currency);
    const facts = [worth ? `<b>${esc(worth)}</b>` : "", fact = stands(), mv.due ? `<span${mv.due < ed.key ? ' class="red"' : ""}>${dueText(mv.due, ed.key)}</span>` : "", who(projectOf(mv, d.money)), `<a href="#/money">See Money</a>`].join("");
    set(s.lead, `<h1 id="lead-h" class="${size(mv.title)}">${esc(mv.title)}</h1>${mv.why ? `<p class="stand">${esc(mv.why)}</p>` : ""}<p class="facts num">${facts}</p>${sent(mv.title)}
      <div class="acts"><button class="btn" type="button" data-aid>Help me do it</button><button class="ghost" type="button" data-to="done">Done</button></div>`);
  }
  function lead() {
    step = null; fact = "";
    const all = lineup(d.plan, d.money, ed.key);
    if (all[0]?.kind === "collect") return leadMoney(all[0].move);
    step = all[0]?.kind === "plan" ? nextInPlan(d.plan) : null;
    if (step) return leadStep();
    const list = all.map((x) => x.move), done = doneToday(d.money?.moves, ed);
    // A background refresh never swaps the story under the owner's hand while it is still open.
    const mv = list.find((x) => x.id === front) || list[0];
    front = mv?.id ?? null;
    leadInsight = null;
    const rest = list.filter((x) => x !== mv);
    const tally = done ? `<b>${done} done today.</b> ` : "";
    if (mv) {
      const stream = d.money.streams?.find((x) => x.id === mv.stream), deal = d.money.deals?.find((x) => x.id === mv.deal);
      const project = mv.project || deal?.project || stream?.project;
      const goal = `${mv.title}${mv.why ? `\n\nWhy: ${mv.why}` : ""}`;
      const doing = mv.status === "doing", late = mv.due && mv.due < ed.key;
      const facts = [
        doing && !stepReady({ title: mv.title, project, move: mv, from: { pages: d.plan, money: d.money } }, p) ? "<b>You are on it</b>" : "",
        prize(mv),
        fact = stands(),
        stream ? `<span><i class="thread" style="--th:${threadVar(areaFor(mv, d.money))}"></i> ${esc(stream.name)}</span>` : "",
        mv.due ? `<span${late ? ' class="red"' : ""}>${dueText(mv.due, ed.key)}</span>` : "",
        who(project),
      ].filter(Boolean).map((x) => (x.startsWith("<") ? x : `<span>${x}</span>`)).join("");
      set(s.lead, `<h1 id="lead-h" class="${size(mv.title)}">${esc(mv.title)}</h1>
        ${facts ? `<p class="facts num">${facts}</p>` : ""}
        <div class="acts">
          <button class="btn" type="button" data-aid>Help me do it</button>
          <button class="ghost" type="button" data-to="done">Done</button>
          <details class="why"><summary>More</summary><div><p class="more">${doing ? "" : `<button class="ghost" type="button" data-to="doing">I’m on it</button>`}<button class="ghost" type="button" data-to="skipped">Not today</button><a class="ghost" href="#/agents/new?goal=${enc(goal)}${project ? `&amp;project=${enc(project)}` : ""}">Start an agent</a></p>${mv.why ? `<p class="stand">${esc(mv.why)}</p>` : ""}
        <p class="after">${tally}${rest.length ? `After this: <a href="#/money?show=moves">${esc(rest[0].title)}</a>${rest.length > 1 ? `, then ${rest.length - 1} more` : ""}.` : "Nothing else is lined up after this."}</p></div></details>
        </div>`);
      return;
    }
    // What the brain noticed stands in only when it asks for something, and never as a second count of what needs you.
    leadInsight = (d.money && d.insights?.find((x) => x.level === "act" && x.id !== "open-questions")) || null;
    const foot = `<p class="after">${tally}No next step is lined up. <a href="#/money?add=step">Write one</a>.</p>`;
    if (leadInsight) {
      const href = safe(leadInsight.action?.href);
      set(s.lead, `<h1 id="lead-h" class="${size(leadInsight.title)}">${esc(leadInsight.title)}</h1>${leadInsight.why ? `<p class="stand">${esc(leadInsight.why)}</p>` : ""}
        ${href ? `<div class="acts"><a class="btn" href="${href}">${esc(leadInsight.action.label || "Open")}</a></div>` : ""}${foot}`);
    } else if (d.money) {
      set(s.lead, `<h1 id="lead-h" class="mid">No next step is lined up</h1><p class="stand">Write down the one thing that would bring money closer, and it stands here.</p>
        <div class="acts"><a class="btn" href="#/money?add=step">Write a next step</a></div>${done ? `<p class="after"><b>${done} done today.</b></p>` : ""}`);
    } else {
      set(s.lead, `<h1 id="lead-h" class="mid">Your next step can't be read right now</h1><p class="stand">The plan and Money did not load. Nothing in them has changed.</p>
        <div class="acts"><button class="btn" type="button" data-again>Try again</button></div>`);
    }
  }

  const atWork = () => p && jobsAtWork(p).map((j) => j.a).sort((a, b) => b.updated - a.updated);
  const shut = `<button type="button" class="ghost shut" data-shut>Close</button>`; // on a phone an open corner is a page of its own
  let opened = null; // the corner that stands open: "mini" or "crew"
  function corner(key, line, body) {
    s[key].toggleAttribute("data-open", opened === key);
    set(s[key], `<h2 id="${key}-h"><button type="button" class="foldup" data-fold="${key}" aria-expanded="${opened === key}">${line}</button>${shut}</h2>${opened === key ? body : ""}`);
  }
  function face() {
    const needs = needsOf(p), told = answeredHtml(p), working = atWork(), quiet = p ? "Nothing needs you" : heard ? "The agents can't be checked right now" : "Checking on the agents…";
    set(s.greet, greeting({ needs: p ? needs.length : null, move: !!d.plan && front != null, plan: !!d.plan && !nextInPlan(d.plan) })
      .map((x) => (x.href ? `<a href="${x.href}">${esc(x.text)}</a>` : x.to ? `<button type="button" data-needs class="red">${esc(x.text)}</button>` : esc(x.text))).join("").replace(/^(Good \w+\.)/, "<b>$1</b> "));
    s.mini.hidden = !!p && !needs.length && !told && opened !== "mini"; // nothing to say, nothing there
    const once = mayOnce(needs); corner("mini", needs.length ? `<span class="red">${needWords(needs.length)}</span>` : quiet, `${answeredHtml(p, "now")}${once}<ul class="needs"></ul>${needs.length ? "" : `<p class="calm">${quiet}.</p>`}${answeredHtml(p, "rest")}`);
    if (opened === "mini") keyed(s.mini.querySelector(".needs"), needs, (x) => x.id, needRow, (li, x) => patchNeed(li, x, !once));
    s.crew.hidden = !!shown || !p; // the line on the left already says that nothing is known yet
    corner("crew", working?.length ? "Who is at work" : "Nobody at work", `${working?.length ? `<ul>${working.slice(0, 4).map((a) => `<li style="--th:${threadVar(bySlug(a.project)?.category)}"><a href="${agentHref(a)}">${esc(nameOf(a))}</a><p class="meta"><span class="doing">${esc(act(a).text)}</span></p></li>`).join("")}</ul>` : `<p class="calm">Nobody is at work.</p>`}
      <p class="ends">${working?.length ? `<a class="on" href="#/agents">See them all</a>` : ""}<a class="on" href="#/agents/new">Start an agent</a></p>`);
  }
  // What is going on in a project, in one line each: who is at work, and what it can bring.
  const about = (x) => {
    const on = (atWork() || []).filter((a) => a.project === x.slug), deals = (d.money?.deals || []).filter((y) => y.project === x.slug), brings = projectBrings(x.slug, d.money);
    const open = deals.filter((y) => y.stage !== "won" && y.stage !== "lost"), worth = open.length ? dealBrings(open[0], d.money.goal?.currency) : "";
    return [on.length ? `<p class="doing">${esc(nameOf(on[0]))}: ${esc(act(on[0]).text)}</p>` : "", /^Brings/.test(brings) ? `<p class="doing">${esc(brings)}</p>` : "", open.length ? `<p class="doing">Open: ${esc(open[0].name)}${worth ? `, ${esc(worth)}` : ""}</p>` : ""].join("");
  };
  // A region of the Mind, opened: the projects that live there.
  let shown = null;
  function region(slug) {
    shown = slug;
    const list = slug ? visible().filter((x) => (x.category || "").split("/")[0] === slug).sort((a, b) => (b.active_at || 0) - (a.active_at || 0)) : [];
    s.crew.hidden = !!slug || !p;
    if (!slug) { s.region.hidden = true; drawn.delete(s.region); return; }
    set(s.region, `<h2 id="region-h" tabindex="-1" style="--th:${threadVar(slug)}">${esc(areaLabel(slug))} <span class="num">${list.length}</span>${shut}</h2>
      ${list.length ? `<ul>${list.slice(0, 5).map((x) => `<li style="--th:${threadVar(slug)}"><a href="#/p/${enc(x.slug)}">${esc(x.name)}</a><p class="meta">${since(x.active_at, "ago") || "no work seen yet"}${x.chats ? `<span>${n(x.chats, "chat")}</span>` : ""}</p>${about(x)}</li>`).join("")}</ul>` : `<p class="calm">No projects here yet.</p>`}
      <p class="ends"><a class="on" href="#/projects?area=${enc(slug)}">Open ${list.length > 5 ? `all ${list.length}` : "in Projects"}</a><button type="button" class="on" data-shut>Close</button></p>`);
    cover("region");
    s.say.textContent = `${areaLabel(slug)}: ${n(list.length, "project")}.`;
  }

  // On a phone what you open covers the room, under the header and over the talk bar; Close, Esc and the phone's Back put it away.
  const phone = () => innerWidth <= 860;
  function cover(key) {
    if (!phone()) return;
    s[key].scrollTop = 0;
    layer(location.hash || "#/", () => { if (root.isConnected) away(); });
  }
  function away() {
    const key = opened; opened = null; region(null); host.focus(null); face();
    if (key) (phone() ? s.greet.querySelector("[data-needs]") : s[key].querySelector(".foldup"))?.focus({ preventScroll: true });
  }
  const close = () => unlayer() || away();

  const visible = () => (store.projects || []).filter((x) => !x.hidden);
  const page = () => { ed = today$(); lead(); face(); tick(root); };

  // ---------- the queue ----------
  // Shown at once and sent behind it. An Undo names the press it takes back and does not wait for its answer, so leaving can't lose it.
  async function mark(id, status, undoes = null) {
    const mv = d.money?.moves.find((x) => x.id === id);
    if (!mv) return;
    busy++; edits++; if (undoes) { lost.add(undoes); crossed = true; }
    const before = mv.status, was = mv.until ?? null, title = mv.title, turn = newId();
    // The whole move goes back, so a server that replaces rather than merges loses nothing.
    const { done_at: _, until: __, ...rest } = mv, until = status === "skipped" ? today$().next : null;
    Object.assign(mv, { status, until });
    front = status === "done" || status === "skipped" ? null : id;
    const text = { doing: "You are on it.", done: "Done.", skipped: "Not today. It comes back tomorrow.", todo: "It is your next step again." }[status];
    if (root.isConnected) {
      lead(); face();
      s.say.textContent = `${text} ${s.lead.querySelector("h1")?.textContent || ""}`;
      if (status !== "doing") turnOver();
      s.lead.querySelector(".acts .btn")?.focus({ preventScroll: true });
    }
    if (!undoes) toast({ doing: "You are on it. Press Done when it is.", done: `Done: ${title}`, skipped: `Tomorrow: ${title}`, todo: text }[status], { action: "Undo", onAction: () => mark(id, before === "doing" && status !== "doing" ? "doing" : "todo", turn) });
    try {
      const fresh = good.money(await press("/money/move", { ...rest, status, until }, { id: turn, undoes, what: undoes ? `Undo: ${title}` : `${text} ${title}` }));
      if (busy === 1) d.money = (!crossed && fresh) || (await read("money")) || d.money;
      if (busy === 1) d.plan = merge(await read("plan") || []) || d.plan;
    } catch (e) {
      if (e instanceof AuthError) { location.href = "/login"; return; }
      if (!lost.delete(turn)) { Object.assign(mv, { status: before, until: was }); toast(`${undoes ? "Not undone" : "Not saved"}. ${e.message}`, { error: true, ms: 20000, action: "Try again", onAction: () => mark(id, status, undoes) }); }
    } finally {
      busy--; if (!busy) crossed = false;
      if (root.isConnected) { lead(); face(); } else document.dispatchEvent(new Event("arqab:saved"));
    }
  }
  let crossed = false; // two answers that crossed say different things: then Money is read again
  const lost = new Set(), turnOver = () => { s.lead.classList.remove("turn"); void s.lead.offsetWidth; s.lead.classList.add("turn"); };
  // A step on Money may stand on more than one page of the plan. The same page objects stay: an Undo on screen holds one.
  async function sync() {
    const [money, plan] = await Promise.all([read("money").catch(() => null), read("plan").catch(() => null)]);
    d.money = money || d.money;
    if (plan) d.plan = merge(plan);
  }
  const merge = (list) => { if (!list.length) return d.plan; const old = new Map((d.plan || []).map((x) => [x.id, x])); return list.map((x) => (old.has(x.id) ? Object.assign(old.get(x.id), x) : x)); };
  // A line of the plan: ticked at once, saved after, with Undo. A line that belongs to a step on Money finishes that too.
  async function finish({ line, title, move } = step, own = step.page) {
    busy++; edits++;
    const turn = () => { if (root.isConnected) { lead(); face(); turnOver(); } };
    const after = async () => { if (move) await sync(); if (root.isConnected) { lead(); face(); } else document.dispatchEvent(new Event("arqab:saved")); };
    const mark = ticker(own, { draw: turn, save: saveTick, signedOut: () => { location.href = "/login"; }, tell(text, o) {
      s.say.textContent = `${text} ${s.lead.querySelector("h1")?.textContent || ""}`;
      toast(text === "Done." ? `Done: ${title}` : text, { ...o, ...(o?.onAction ? { onAction: async () => { busy++; edits++; try { await o.onAction(); await after(); } finally { busy--; } } } : {}) });
    } });
    // The step on Money goes with it at once, so it is not offered again while the server answers.
    const saved = mark(line, true, null, title);
    s.lead.querySelector(".acts .btn")?.focus({ preventScroll: true });
    try { await saved; await after(); } finally { busy--; }
  }
  s.lead.addEventListener("click", async (e) => {
    const b = e.target.closest("button");
    if (b && "unsent" in b.dataset) { setMailed(b.dataset.unsent, false); return lead(); }
    if (b && "tick" in b.dataset && step) return finish();
    if (b && "help" in b.dataset && step) { const own = step.page; return openJob(own, step.line, { money: d.money, pages: d.plan, done: (job) => finish(job, own) }); }
    if (b && "aid" in b.dataset && front != null) { const id = front; return openStep(d.money.moves.find((x) => x.id === id), { money: d.money, pages: d.plan, done: () => mark(id, "done") }); }
    if (b?.dataset.to && front != null) mark(front, b.dataset.to);
    else if (b && "again" in b.dataset) refresh(["plan", "money", "insights"]);
  });
  document.addEventListener("arqab:saved", function saved() { if (root.isConnected) refresh(["plan", "money", "insights"]); else document.removeEventListener("arqab:saved", saved); });
  document.addEventListener("click", function mailed(e) { if (!root.isConnected) document.removeEventListener("click", mailed); else if (e.target.closest?.('.sheet a[href^="mailto:"]')) setTimeout(lead, 0); });

  // ---------- keeping it fresh ----------
  let refreshing = false;
  async function refresh(which) {
    if (busy || refreshing) return;
    refreshing = true;
    try {
      const seen = edits;
      const [got] = await Promise.all([Promise.all(which.map(read)), which.length > 1 ? core(true).catch(() => {}) : 0]);
      // A move marked while this was in flight is newer than what came back.
      if (!root.isConnected || busy || seen !== edits) return;
      which.forEach((k, i) => {
        // An Undo that is still on screen holds the page it ticked, so the page stays the same one and only its words change.
        d[k] = k === "plan" && d.plan && got[i] ? merge(got[i]) : got[i] ?? d[k];
      });
      page();
    } catch (e) { if (e instanceof AuthError) location.href = "/login"; } finally { refreshing = false; }
  }
  page();
  rest.then(() => root.isConnected && !busy && page(), (e) => { if (e instanceof AuthError) location.href = "/login"; });

  // ---------- the room ----------
  const room = root.querySelector(".room");
  host.show("home");
  // The Mind stands right under the words, however long they are.
  const word = root.querySelector(".word"), keep = () => {
    const h = word.offsetHeight; if (!h) return;
    document.documentElement.style.setProperty("--word-h", `${h}px`);
    try { localStorage.setItem(innerWidth > 860 ? "arqab_words_d" : "arqab_words_m", h); } catch { /* it is only a head start */ }
  }, tall = new ResizeObserver(() => (root.isConnected ? keep() : tall.disconnect()));
  keep();
  tall.observe(word);
  host.onPick((hit) => {
    if (hit.type === "project") location.hash = `#/p/${enc(hit.slug)}`;
    else region(hit.type === "area" ? hit.slug : null);
  }, root);
  host.onClear(() => shown && close(), root);
  root.addEventListener("click", (e) => {
    const key = e.target.closest("[data-needs]") ? "mini" : e.target.closest("[data-fold]")?.dataset.fold;
    if (key) {
      if (opened === key) return close();
      opened = key; face(); cover(key);
      s[key].querySelector(phone() ? ".shut" : ".foldup").focus({ preventScroll: true });
    } else if (e.target.closest("[data-shut]")) close();
    const why = s.lead.querySelector("details[open]");
    if (why && !why.contains(e.target)) why.open = false;
  });
  root.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    const why = s.lead.querySelector("details[open]");
    if (why) { why.open = false; why.firstElementChild.focus(); } else if (opened || shown) close();
  });
  // The nearer planes give way a little as you look round. --mx and --my ease by themselves (css/today.css).
  document.addEventListener("pointermove", function look(e) {
    if (!root.isConnected) return document.removeEventListener("pointermove", look);
    if (e.pointerType !== "mouse" || calm()) return;
    room.style.setProperty("--mx", (e.clientX / innerWidth - 0.5).toFixed(2));
    room.style.setProperty("--my", (e.clientY / innerHeight - 0.5).toFixed(2));
  }, { passive: true });
  // A question about the next step, or an agent's work for it, can come and go while you look: its line says so.
  const asksToo = () => { if (stands() !== fact) lead(); };
  pulse.on((v) => { p = Array.isArray(v?.agents) ? v : null; heard = true; asksToo(); face(); }, root);
  watch(face, root); // whether a stop or an answer can reach an agent
  wireNeeds(root);
  const timer = setInterval(() => {
    if (!root.isConnected) { clearInterval(timer); document.removeEventListener("visibilitychange", back); return; }
    if (document.hidden) return;
    refresh(Object.keys(PATHS));
  }, 60000);
  const back = () => { if (!document.hidden && root.isConnected) refresh(Object.keys(PATHS)); };
  document.addEventListener("visibilitychange", back);
}
const size = (t) => (String(t).length < 30 ? "big" : String(t).length < 64 ? "mid" : "long");
