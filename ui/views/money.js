// Money: where you stand and the climb to the goal, the next step for money (the one lit cell), what is coming in. The rest is behind two folds.
// The whole screen reads one body (GET /money). Each section repaints itself in place when its own words change.
import { AuthError, api, core, store } from "../lib/api.js";
import { tissue } from "../lib/cells.js";
import { openJob, openStep } from "../lib/job.js";
import { calm } from "../lib/motion.js";
import { byUse, dealNext, isOpenStep, lineup, nextForMoney, projectOf, saveTick } from "../lib/next.js";
import { planPages, ticker } from "../lib/plan.js";
import { threadVar } from "../lib/threads.js";
import { areaFor, dealShort, dealWorth, reachWords, stepStands } from "../lib/money/worth.js";
import { foldName } from "../lib/fold.js";
import { stepReady } from "../lib/needs.js";
import { readyHtml, stepOf } from "../lib/ready.js";
import { pulse } from "../lib/pulse.js";
import { leftover, newId, press } from "../lib/save.js";
import { closeSheet, toast } from "../lib/ui.js";
import { enc, esc } from "../lib/util.js";
import { cash, customers, dateLong, dateShort, dayNum, dueText, inside, isoFromUnix, isoOf, known, parseCash, plural, symbol, todayIso } from "../lib/money/format.js";
import { describe, draw, plainWeeks, plan, where } from "../lib/money/climb.js";
import { openForm } from "../lib/money/forms.js";

const STAGES = [["lead", "Lead"], ["contacted", "Contacted"], ["call", "Call"], ["proposal", "Proposal"], ["won", "Won"], ["lost", "Lost"]];
const STAGE = Object.fromEntries(STAGES);
const DOING = [["todo", "To do"], ["doing", "Doing it now"], ["done", "Done"], ["skipped", "Skipped"]];
const LIVE = { live: "Earning now", building: "Being built", idea: "Idea", paused: "Paused" };
const KINDS = [["services", "Services"], ["offers", "Offers"], ["product", "Product"], ["content", "Content"], ["client", "One client"]];
// What the owner can change. Ids and server-kept times stay out of what gets sent.
const OWN = {
  deal: ["name", "stream", "stage", "mrr", "once", "next", "due", "project", "note", "source"],
  move: ["title", "why", "stream", "deal", "minutes", "impact", "status", "due", "source"],
  entry: ["date", "amount", "kind", "note", "stream"],
  stream: ["name", "kind", "project", "price_note", "status", "mrr", "note", "source"],
  question: ["text", "stream", "answer"],
};
const LIST = { deal: "deals", move: "moves", stream: "streams", question: "questions" };
const listOf = (m, kind) => (kind === "entry" ? m.cash.entries : m[LIST[kind]]);

// A body with gaps still draws: missing lists are empty, missing numbers stay unknown.
function tidy(b) {
  const m = { ...b, goal: { mrr: null, by: null, currency: null, ...b.goal }, mrr: { current: null, ...b.mrr }, gap: { ...b.gap }, pipeline: { ...b.pipeline }, cash: { total_once: null, ...b.cash } };
  for (const k of Object.values(LIST)) m[k] = Array.isArray(b[k]) ? b[k] : [];
  m.mrr.history = Array.isArray(m.mrr.history) ? m.mrr.history : [];
  m.cash.entries = Array.isArray(m.cash.entries) ? m.cash.entries : [];
  return m;
}
const isBody = (b) => !!b && (b.goal !== undefined || Array.isArray(b.deals));

let S = null; // the latest body
let pages = []; // the plan, which decides what is next
let win = null; // the income that just came in, said until the page is opened again, with its Undo beside it, so no notice covers the next step: { add, undo }
const cur = () => S.goal.currency;
const money$ = (v) => cash(v, cur());
const find = (kind, id) => (kind === "entry" || LIST[kind] ? listOf(S, kind).find((x) => x.id === id) : undefined);
const streamOf = (id) => S.streams.find((s) => s.id === id);
// A deal, a step or a stream, in the colour of its area (lib/money/worth.js).
const colour = (x) => threadVar(areaFor(x, S));
const thread = (id) => { const s = streamOf(id); return s ? `<span class="tie" style="--th:${colour(s)}"><i class="thread" aria-hidden="true"></i>${esc(s.name)}</span>` : ""; };
const isOpen = (d) => d.stage !== "won" && d.stage !== "lost";
const sum = (list, key) => { const v = list.map((x) => x[key]).filter(known); return v.length ? v.reduce((a, b) => a + b, 0) : null; };
const worth = (d) => dealWorth(d, cur());
const pair = (d) => worth(d).split(" + ").filter(Boolean).map((w, i) => `<span>${i ? "+ " : ""}${w}</span>`).join(" "); // breaks between the two, never inside one
function dueTag(iso, on) {
  const d = dayNum(iso);
  if (d == null) return "";
  const today = dayNum(todayIso());
  return `<span class="${on && d < today ? "red " : ""}due">${dueText(iso)}</span>`;
}

// What a link to a new step brings along: its words, and its project when that is one of yours. Nothing else is taken from a link.
export const stepFrom = (params, money) => { const t = (params.get("title") || "").replace(/\s+/g, " ").trim().slice(0, 160), p = params.get("project"); return { ...(t ? { title: t } : {}), ...(p && (store.projects || []).some((x) => x.slug === p) ? { project: p } : {}) }; };
// ---------- the four answers ----------
// Every step in the one order of the app (lib/next.js); those that are on Money.
const steps = () => lineup(pages, S, todayIso());
const todo = () => byUse(S.moves.filter((m) => isOpenStep(m, todayIso())), todayIso());
const past = () => S.moves.filter((m) => m.status === "done" || m.status === "skipped");
const status = (m, to, word, cls) => `<button class="${cls}" type="button" data-act="status" data-to="${to}" data-id="${esc(m.id)}" data-k="${esc(m.id)}:${to}" aria-label="${word}: ${esc(m.title)}">${word}</button>`;
// `x`: the step as the one order has it. Where it stands (lib/ready.js), or else how long it takes.
const facts = (x) => { const m = x.move, r = stepReady(stepOf(x)); return [!r && stepStands(m) && `<b class="now-on">${stepStands(m)}</b>`, readyHtml(r, x.minutes), dueTag(m.due, true)].filter(Boolean).join(""); };
// 1. How far am I from the goal? This section is filled from goalFacts() alone, so another drawing can take its place.
export const goalFacts = () => { const w = where(S, todayIso()); return { have: S.mrr.current, want: S.goal.mrr, by: S.goal.by, currency: cur(), short: known(S.mrr.current) ? w.short : null, state: w.state, weeks: w.weeks }; };
// One deal a few days ago says little about a pace, so after a win the way is counted in deals of that size.
function pace(w) {
  const last = S.deals.filter((d) => d.stage === "won" && known(d.mrr) && d.mrr > 0).sort((a, b) => ((a.won_at || "") < (b.won_at || "") ? -1 : 1)).at(-1), fresh = last?.won_at && dayNum(todayIso()) - dayNum(last.won_at) < 7, n = last && w.short ? Math.ceil(w.short / last.mrr) : 0;
  if ((win || fresh) && n) return `. That is ${n} more like ${esc(last.name.split(/[,:]/)[0])}`;
  return known(S.gap.actual_per_week) ? `; so far it grew by about ${money$(Math.round(S.gap.actual_per_week))} a week` : "";
}
const unpriced = () => S.deals.find((d) => d.stage === "won" && !known(d.mrr) && !known(d.once));
// Said where the income stands, never in a message that lies over the page.
const winHtml = (short) => { if (!win) return ""; const w = dealWorth({ mrr: win.add || null, once: win.once }, cur()); return `<p class="win" role="status">${win.name ? `Won: ${esc(win.name)}. ` : ""}${w ? `+${w}` : ""}${win.add && short ? `, ${money$(short)} to go` : ""}${win.undo ? ` <button class="link" type="button" data-act="unwin" data-k="unwin">${win.word || "Undo"}</button>` : ""}</p>`; };
function goal() {
  const w = where(S, todayIso()), c = S.mrr.current, set = known(S.goal.mrr) && dayNum(S.goal.by) != null, d = unpriced();
  if (!set) return `<p class="ask">Where you stand</p><h2 tabindex="-1">No goal is set</h2><p class="say">${known(c) ? `You make ${money$(c)} a month.` : "Your monthly income isn't logged yet."}</p>${winHtml(0)}<p class="acts"><button class="ghost" type="button" data-act="goal" data-k="hero">Set the goal</button></p>`;
  const say = known(c) ? { reached: "You are there.", late: `The date has passed, short by ${money$(w.short)} a month.` }[w.state] || `${plainWeeks(w.weeks)} left. It has to grow by ${money$(Math.ceil(known(S.gap.needed_per_week) ? S.gap.needed_per_week : w.needed))} each week${pace(w)}.`
    : d ? `${esc(d.name)} is won but has no amount.` : "No monthly income is logged yet.";
  return `<div class="stand"><h2 tabindex="-1" aria-label="Where you stand: ${known(c) ? `${money$(c)} of ` : ""}${money$(S.goal.mrr)} a month">${known(c) ? `<span data-have>${money$(c)}</span> of ` : ""}${money$(S.goal.mrr)} a month</h2><button class="link" type="button" data-act="goal" data-k="goal" aria-label="${w.state === "climb" ? "Change the goal" : "Set a new goal"}">${w.state === "climb" ? "Change" : "New goal"}</button></div>
    ${winHtml(w.short)}
    <p class="say">${say}${w.state === "climb" && reachWords(S) ? ` ${esc(reachWords(S))}` : ""}</p>
    ${!known(c) && d ? `<p class="acts"><button class="ghost" type="button" data-act="deal" data-k="hero" data-id="${esc(d.id)}" data-focus="mrr">Add the amount</button></p>` : ""}`;
}
function light(box) { const b = box?.querySelector(".best"); if (b) tissue(b, { area: b.dataset.area, seed: b.dataset.seed }); }
// 2. What do I do for it now? The first step of the app's one order that is a step here.
const nextUp = () => nextForMoney(steps());
function step() {
  const up = nextUp();
  if (!up) return `<p class="ask">Your next step for money</p><h2 tabindex="-1">Nothing is lined up</h2><p class="acts"><button class="ghost" type="button" data-act="add-move" data-k="add-step">Write the next step</button></p>`;
  const { move: m } = up, d = find("deal", m.deal), id = esc(m.id), whose = foldName(projectOf(m, S), { lit: true });
  return `<p class="ask" id="m-next">Your next step for money</p><div class="best" role="group" aria-labelledby="m-next" data-area="${esc(areaFor(m, S))}" data-seed="${id}">
    ${whose}<h2 tabindex="-1"><button class="link name" type="button" data-act="move" data-id="${id}" data-k="${id}:next">${esc(up.title)}</button></h2>
    ${d && isOpen(d) && worth(d) ? `<p class="todo">Brings ${worth(d)} if ${esc(dealShort(d))} says yes</p>` : m.collect && d ? `<p class="todo">${{ agreement: "They said yes. This makes it certain", invoice: "This brings the money in", payment: "Then the money is there" }[m.collect] || ""}${worth(d) ? `: ${worth(d)}` : ""}</p>` : ""}<p class="bits small">${facts(up)}</p>
    <p class="acts"><button class="btn" type="button" data-act="help" data-k="help">Help me do it</button>${status(m, "done", "Done", "ghost")}</p></div>`;
}
// 3. What is coming in? Late ones first, then the open deals nearest to paying.
const near = (d) => -["lead", "contacted", "call", "proposal"].indexOf(d.stage);
// What comes next for a deal, as the app's one order has it.
const nextOf = (d) => dealNext(d, steps());
const isLate = (d) => dayNum(nextOf(d).due) != null && dayNum(nextOf(d).due) < dayNum(todayIso());
const nearest = () => S.deals.filter(isOpen).sort((a, b) => isLate(b) - isLate(a) || near(a) - near(b) || (dayNum(nextOf(a).due) ?? 1e9) - (dayNum(nextOf(b).due) ?? 1e9) || (b.mrr || 0) - (a.mrr || 0));
function coming() {
  const open = nearest(), sums = worth({ mrr: sum(open, "mrr"), once: sum(open, "once") }), once = known(sum(open, "once")) && !known(sum(open, "mrr"));
  return `<p class="ask">What is coming in</p><h2 tabindex="-1">${!open.length ? "No open deals" : sums ? once ? `${sums.replace(/ once$/, "")} if won, paid once` : `${sums} if won` : "No amounts yet"}</h2>
    ${open.length ? `<ul class="near">${open.slice(0, 3).map((d) => `<li><button class="link" type="button" data-act="deal" data-id="${esc(d.id)}" data-k="near:${esc(d.id)}"><span>${esc(d.name)}</span><b>${pair(d) || "No amount yet"}</b></button><span class="meta bits"><span>${STAGE[d.stage] || STAGE.lead}</span>${dueTag(nextOf(d).due, true)}</span></li>`).join("")}</ul>${open.length > 3 ? `<p class="meta">and ${open.length - 3} more under All steps and deals</p>` : ""}` : `<p class="say">Add the last person who asked about your work.</p>`}
    <p class="acts"><button class="ghost" type="button" data-act="add-won" data-k="won">Someone said yes</button><button class="ghost" type="button" data-act="add-deal" data-k="add-near">Add someone who asked</button></p>`;
}

// ---------- behind the folds ----------
// The drawing in sentences, for who can't see it.
const words = () => describe(plan(S, { w: 1000, h: 600, today: todayIso() }), cur()).map((t) => `<p>${esc(t)}</p>`).join("");
function logged() {
  const hist = S.mrr.history.filter((x) => known(x.mrr));
  return hist.length ? `<h3>Your monthly income over time</h3><ul class="log">${hist.map((x) => `<li><span class="meta">${dateLong(x.at)}</span> ${money$(x.mrr)} a month</li>`).join("")}</ul>` : "";
}

const agentHref = (m) => {
  const slug = streamOf(m.stream)?.project || find("deal", m.deal)?.project;
  return `#/agents/new?goal=${enc([m.title, m.why].filter(Boolean).join(". "))}${slug ? `&project=${enc(slug)}` : ""}`;
};
const moveRow = (x, m = x.move) => `<li class="mv"><button class="link" type="button" data-act="move" data-id="${esc(m.id)}" data-k="${esc(m.id)}:open">${esc(x.title)}</button><span class="meta bits">${facts(x)}</span>${status(m, "done", "Done", "chip")}</li>`;
function moves() {
  const up = nextUp()?.move, rest = steps().filter((x) => x.move && x.move !== up);
  return `<h3>${up ? "After that" : "Next steps"}</h3>${rest.length ? `<ul class="rows">${rest.map((x) => moveRow(x)).join("")}</ul>` : `<p class="hint" tabindex="-1">Nothing else is lined up.</p>`}
    <p class="acts"><button class="ghost" type="button" data-act="add-move" data-k="add-move">Add a next step</button></p>`;
}
const at$ = (m) => (typeof m.done_at === "number" ? m.done_at : Date.parse(m.done_at) / 1000 || 0);
function finished() {
  const old = past().sort((a, b) => at$(b) - at$(a));
  const when = (m) => (m.status === "done" ? `Done${m.done_at ? ` ${dateShort(typeof m.done_at === "number" ? isoFromUnix(m.done_at) : m.done_at)}` : ""}` : "Skipped");
  return old.length ? `<h3>Finished and skipped</h3><ul class="rows">${old.map((m) => `<li class="mv"><span>${esc(m.title)}</span><span class="meta">${when(m)}</span><button class="chip" type="button" data-act="status" data-to="todo" data-id="${esc(m.id)}" data-k="${esc(m.id)}:back" aria-label="Put back: ${esc(m.title)}">Put back</button></li>`).join("")}</ul>` : "";
}
function questions() {
  const open = S.questions.filter((q) => !q.answer), got = S.questions.filter((q) => q.answer);
  if (!S.questions.length) return "";
  const form = (q) => `<li><form data-q="${esc(q.id)}"><label for="q-${esc(q.id)}">${esc(q.text)}</label>${q.stream ? `<p class="meta">${thread(q.stream)}</p>` : ""}<textarea class="field" id="q-${esc(q.id)}" data-keep="q-${esc(q.id)}" data-k="q-${esc(q.id)}" rows="2">${esc(q.answer || "")}</textarea><button class="ghost" type="submit" data-k="qs-${esc(q.id)}">Save answer</button></form></li>`;
  return `<h3>Questions only you can answer</h3>${open.length ? `<ul class="qs">${open.map(form).join("")}</ul>` : `<p class="hint">All answered. Agents can use what you wrote.</p>`}
    ${got.length ? `<p class="lab">Answered</p><ul class="qs">${got.map(form).join("")}</ul>` : ""}`;
}
// One line for each deal: who, what it is worth, and its day when that is near. The rest, its stage too, is in its sheet.
const dealRow = (d) => `<li class="dl" draggable="true" data-deal="${esc(d.id)}" style="--th:${colour(d)}"><button class="link" type="button" data-act="deal" data-id="${esc(d.id)}" data-k="${esc(d.id)}:open"><i class="thread" aria-hidden="true"></i><span class="name">${esc(d.name)}</span>${isOpen(d) ? dueTag(nextOf(d).due, true) : ""}<b class="amt">${pair(d) || `<span class="hint">No amount yet</span>`}</b></button></li>`;
function deals() {
  // A stage this screen does not know still shows, at the start.
  const at = (s) => S.deals.filter((d) => (STAGE[d.stage] ? d.stage : "lead") === s), soon = (a, b) => (dayNum(nextOf(a).due) ?? 1e9) - (dayNum(nextOf(b).due) ?? 1e9);
  // The nearest to paying first, what is over last.
  return `<h3>All deals</h3>${S.deals.length ? "" : `<p class="hint">No deals yet.</p>`}
    <div class="pipe"${S.deals.length ? "" : " hidden"}>${["proposal", "call", "contacted", "lead", "won", "lost"].map((s) => {
      const list = at(s); if (s !== "won" && s !== "lost") list.sort(soon);
      return `<section data-drop="${s}" class="${list.length ? "" : "bare"}" aria-label="${STAGE[s]}"><h4>${STAGE[s]}</h4><ul>${list.map(dealRow).join("")}</ul></section>`;
    }).join("")}</div><p class="acts"><button class="ghost" type="button" data-act="add-deal" data-k="add-deal">Add a deal</button></p>`;
}
// Earning first, no status last.
const place = (s) => { const i = Object.keys(LIVE).indexOf(s.status); return i < 0 ? 9 : i; };
const byStatus = (a, b) => place(a) - place(b);
function streams() {
  const row = (s) => {
    const won = S.deals.filter((d) => d.stream === s.id && d.stage === "won"), paid = sum(S.cash.entries.filter((e) => e.stream === s.id), "amount"), monthly = sum(won, "mrr"), need = customers(S.goal.mrr, s.mrr);
    const got = [paid != null && `${money$(paid)} received`, monthly != null && `${money$(monthly)} a month in won deals`].filter(Boolean).join(", ");
    return `<li class="st" style="--th:${colour(s)}"><div><h4><button class="link" type="button" data-act="stream" data-id="${esc(s.id)}" data-k="${esc(s.id)}:open">${esc(s.name)}</button></h4><p class="meta bits"><span class="tie"><i class="thread" aria-hidden="true"></i>${LIVE[s.status] || esc(s.status || "No status")}</span></p></div>
      <div><p>${s.price_note ? esc(s.price_note) : `<span class="hint">No price written down</span>`}</p>${need ? `<p class="meta">${plural(need, "customer")} at ${money$(s.mrr)} a month is the whole goal</p>` : ""}</div>
      <p class="got">${got || `<span class="hint">Nothing logged from this yet</span>`}</p></li>`;
  };
  const list = [...S.streams].sort(byStatus);
  return `<h3>Ways of earning and prices</h3>${list.length ? `<ul class="rows">${list.map(row).join("")}</ul>` : `<p class="hint">Nothing here yet. Add the first thing people pay you for.</p>`}
    <p class="acts"><button class="ghost" type="button" data-act="add-stream" data-k="add-stream">Add a way of earning</button></p>`;
}
const priced = () => S.streams.filter((s) => known(s.mrr) && s.mrr > 0).sort(byStatus);
function calc() {
  const list = priced(), v = list[0]?.mrr;
  return `<h3>How many customers does the goal take?</h3>
    <label class="lab" for="calc">What one customer pays a month</label><input class="field" id="calc" data-keep="calc" data-k="calc" type="text" inputmode="decimal" autocomplete="off" placeholder="Type a price" value="${v ?? ""}">
    ${list.length ? `<p class="fills">${list.slice(0, 4).map((s) => `<button class="chip" type="button" data-act="fill" data-v="${s.mrr}" data-k="fill-${esc(s.id)}">${esc(s.name)}, ${money$(s.mrr)}</button>`).join("")}</p>` : ""}
    <div id="calc-out" aria-live="polite"></div>`;
}
function calcOut(text) {
  const x = parseCash(text);
  if (x === null) return `<p class="hint">Type a price to see how many customers reach the goal.</p>`;
  if (Number.isNaN(x) || x <= 0) return `<p class="hint">Type an amount above zero, like 500 or 1.5k.</p>`;
  if (!known(S.goal.mrr)) return `<p class="hint">Set the goal first, then this can count.</p>`;
  const all = customers(S.goal.mrr, x), w = where(S, todayIso()), left = known(w.current) ? customers(Math.max(0, S.goal.mrr - w.current), x) : null, go = left ?? all;
  const rate = w.state === "climb" && go ? go / w.weeks : null;
  return `<p class="ans">At ${money$(x)} a month you need <b>${plural(all, "customer")}</b> for ${money$(S.goal.mrr)} a month.</p>
    ${left != null && left !== all ? `<p>${left ? `On top of the ${money$(w.current)} you have, that is ${plural(left, "more customer")}.` : "What you have already covers it."}</p>` : ""}
    ${rate ? `<p>That means winning ${rate >= 1 ? `about ${Math.ceil(rate).toLocaleString("en-US")} a week` : `one every ${plainWeeks(1 / rate)}`} until ${dateLong(S.goal.by)}.</p>` : ""}<p class="hint">Counts nobody leaving. Every one who does is one more to find.</p>`;
}
function payments() {
  const list = [...S.cash.entries].sort((a, b) => (dayNum(b.date) ?? 0) - (dayNum(a.date) ?? 0));
  return `<h3>Money received</h3>${list.length ? `${known(S.cash.total_once) && list.some((e) => e.kind === "once") ? `<p class="lede">${money$(S.cash.total_once)} in one-off payments so far.</p>` : ""}<ul class="rows pays">${list.map((e) => `<li><button class="link num" type="button" data-act="entry" data-id="${esc(e.id)}" data-k="${esc(e.id)}:open">${money$(e.amount) || "No amount"}</button><span>${e.note ? esc(e.note) : e.kind === "mrr" ? "Monthly payment" : "One-off payment"}</span><span class="meta bits">${thread(e.stream)}<span>${dateShort(e.date)}</span></span></li>`).join("")}</ul>` : `<p class="hint">No payment is logged yet.</p>`}
    <p class="acts"><button class="ghost" type="button" data-act="add-entry" data-k="add-entry">Log a payment</button></p>`;
}
const PARTS = { goal, step, coming, words, moves, deals, finished, questions, streams, calc, payments, logged };
// The fold says only what is inside it. "Need you" is the count of agents and chats (lib/needs.js), and none of those are here.
export const blanks = (list) => { const k = list.filter((q) => !q.answer).length; return k ? `${plural(k, "answer")} still empty` : ""; };
// Two folds and no more: a plain name, what is waiting in it, and which sections it holds.
const FOLDS = {
  work: ["All steps and deals", () => inside(todo().length, S.deals.length), ["moves", "deals", "finished"]],
  books: ["Prices, payments and questions", () => blanks(S.questions), ["questions", "streams", "calc", "payments", "logged"]],
};
// Older links name a section: its fold opens there.
const foldOf = (k) => (k in FOLDS ? k : Object.keys(FOLDS).find((f) => FOLDS[f][2].includes(k)));

// ---------- the screen ----------
export async function money(qs) {
  let body; win = null;
  await leftover();
  try { body = await api("/money"); }
  catch (e) { if (e instanceof AuthError || e.offline) throw e; body = null; }
  if (!isBody(body)) return { title: "Money", html: `<div class="v-money"><div class="empty"><h1>Money can't be read right now</h1><p class="lede">This Arqab didn't send the money page. If it was just updated, restart it, then try again.</p><p class="acts"><button class="btn" type="button" data-retry>Try again</button></p></div></div>` };
  S = tidy(body);
  pages = await planPages(true).catch(() => []);
  const sec = (k) => `<section data-sec="${k}" class="s-${k}">${PARTS[k]()}</section>`;
  const fold = (k) => `<details class="fold" data-keep="money-${k}" data-fold="${k}"><summary><h2>${FOLDS[k][0]}</h2><span class="meta" data-name="${k}">${FOLDS[k][1]()}</span></summary><div class="fold-in">${FOLDS[k][2].map(sec).join("")}</div></details>`;
  return {
    title: "Money",
    html: `<div class="v-money page"><h1 class="sr">Money</h1><div class="two"><div class="up">${sec("goal")}<figure><div class="draw" data-draw></div><figcaption class="sr" data-sec="words">${words()}</figcaption></figure></div><div class="now">${sec("step")}${sec("coming")}</div></div><div class="folds">${Object.keys(FOLDS).map(fold).join("")}</div></div>`,
    after: (root) => mount(root.querySelector(".v-money") || root, new URLSearchParams(qs || "")),
  };
}

function mount(root, params) {
  const el = (k) => root.querySelector(`[data-sec="${k}"]`), seen = {}, holder = root.querySelector("[data-draw]");
  for (const k in PARTS) seen[k] = PARTS[k]();
  light(el("step"));
  let P = null, pending = 0, crossed = false, chain = Promise.resolve(), lastW = 0, hop = null, show$ = false;
  const wins = () => S.deals.filter((d) => d.stage === "won").length;
  let had = S.mrr.current, won = wins();

  // ----- drawing -----
  function drawClimb(fresh) {
    const w = Math.floor(holder.clientWidth);
    if (!w) return;
    lastW = w;
    const h = w >= 720 ? 440 : w >= 420 ? 430 : 256;
    const pegs = S.deals.filter((d) => d.stage === "won").map((d) => ({ name: d.name, mrr: d.mrr, d: dayNum(isoFromUnix(d.won_at ?? d.updated)), color: colour(d) }));
    P = plan(S, { w, h, today: todayIso(), pegs });
    holder.innerHTML = draw(P, cur());
    holder.hidden = P.state === "nogoal";
    if (fresh && !calm()) holder.classList.add("rise");
    leap();
  }
  // A win: the person climbs from where they stood to where they stand now, and the number counts up with them.
  const LEAP = 1500;
  function leap() {
    const fig = hop && holder.querySelector(".fig"), t = hop && performance.now() - hop.at;
    if (!fig || !P?.here || t >= LEAP) { hop = null; return; }
    const to = fig.transform.baseVal[0].matrix, at = (x, y) => `translate(${x}px, ${y}px)`, y0 = hop.y ?? to.f, x0 = hop.x ?? to.e;
    fig.animate([{ transform: at(x0, y0) }, { transform: at(x0, y0), offset: 0.2 }, { transform: at((x0 + to.e) / 2, Math.min(y0, to.f) - 34), offset: 0.55, easing: "ease-in" }, { transform: at(to.e, to.f) }], { duration: LEAP, easing: "ease-out" }).currentTime = Math.max(0, t);
  }
  function countUp() {
    const box = root.querySelector("[data-have]"); if (!hop || !box) return;
    const f = Math.min(1, Math.max(0, (performance.now() - hop.at) / LEAP - 0.2) / 0.8);
    box.textContent = money$(Math.round(hop.n + (S.mrr.current - hop.n) * f));
    if (f < 1 && root.isConnected) requestAnimationFrame(countUp); else box.textContent = money$(S.mrr.current);
  }
  // What came in since the last drawing. `show$`: it was pressed here, so the climb comes into view.
  function risen() {
    const c = S.mrr.current, n = wins(), more = known(c) && c > (had ?? 0) && n > won;
    if (more) { const from = P?.here && holder.querySelector(".fig")?.transform.baseVal[0].matrix; win = { ...win, add: c - (had ?? 0) }; hop = calm() ? null : { at: performance.now(), n: had ?? 0, x: from?.e, y: from?.f }; }
    else if (known(c) && known(had) && c < had) win = hop = null;
    had = c; won = n;
    return more;
  }
  function see() {
    show$ = false;
    // The sheet it was pressed in steps back in history as it closes, and that would undo the scrolling.
    setTimeout(() => {
      const top = root.isConnected && el("goal"), y = top && top.getBoundingClientRect().top;
      if (!top || (y >= 60 && holder.getBoundingClientRect().bottom <= innerHeight)) return;
      if (hop) hop.at = performance.now() + 250;
      top.scrollIntoView({ block: "start", behavior: calm() ? "auto" : "smooth" }); drawClimb();
    }, 160);
  }
  function point(e) {
    const g = holder.querySelector(".cur");
    if (!g || P?.state !== "climb") return;
    const x = e.clientX - holder.getBoundingClientRect().left, d = P.dayAt(x), v = P.need(d);
    if (v == null || x > P.summit.x + 4) { g.setAttribute("hidden", ""); return; }
    const px = P.X(d), y = P.Y(v), end = px > 190;
    g.removeAttribute("hidden");
    g.innerHTML = `<path d="M${px.toFixed(1)} ${y.toFixed(1)}V${P.base}"/><circle cx="${px.toFixed(1)}" cy="${y.toFixed(1)}" r="4"/><text class="cur-t" text-anchor="${end ? "end" : "start"}" x="${(px + (end ? -10 : 10)).toFixed(1)}" y="${Math.max(14, y - 12).toFixed(1)}">${money$(Math.round(v))} needed by ${dateShort(isoOf(d))}</text>`;
  }
  holder.addEventListener("pointermove", point);
  holder.addEventListener("pointerleave", () => holder.querySelector(".cur")?.setAttribute("hidden", ""));

  // ----- repainting: only sections whose markup changed, keeping focus, typed words and open folds -----
  const names = () => { for (const k in FOLDS) { const t = root.querySelector(`[data-name="${k}"]`), html = FOLDS[k][1](); if (t.innerHTML !== html) t.innerHTML = html; } };

  function repaint(force) {
    if (!root.isConnected) return;
    const more = risen();
    for (const k in PARTS) {
      const html = PARTS[k](), box = el(k);
      if (html === seen[k] && force !== k) continue;
      seen[k] = html;
      const f = box.contains(document.activeElement) ? document.activeElement : null, key = f?.dataset.k, sel = f && "selectionStart" in f ? [f.selectionStart, f.selectionEnd] : null;
      const typed = [...box.querySelectorAll("input[data-keep], textarea[data-keep]")].filter((i) => i.value !== i.defaultValue).map((i) => [i.dataset.keep, i.value]);
      const open = [...box.querySelectorAll("details[data-keep][open]")].map((d) => d.dataset.keep);
      box.querySelectorAll(".best").forEach((li) => tissue(li).remove());
      box.innerHTML = html;
      if (k === "step") light(box);
      for (const name of open) box.querySelector(`details[data-keep="${CSS.escape(name)}"]`)?.setAttribute("open", "");
      for (const [name, v] of typed) { const i = box.querySelector(`[data-keep="${CSS.escape(name)}"]`); if (i) i.value = v; }
      if (f) {
        const back = (key && box.querySelector(`[data-k="${CSS.escape(key)}"]`)) || box.querySelector("[tabindex='-1']");
        back?.focus({ preventScroll: true });
        if (sel && back && "selectionStart" in back) try { back.setSelectionRange(...sel); } catch { /* not a text box */ }
      }
    }
    names();
    drawClimb();
    if (more && hop) requestAnimationFrame(countUp);
    if (win && show$) see();
    count();
  }
  // Where a step stands changes with the agents: only a section whose words changed is written again.
  let stood = null; pulse.on((p) => { const k = p && JSON.stringify(steps().map((x) => stepReady(stepOf(x))?.is || "")); if (k && stood !== null && k !== stood && !pending) repaint(); if (k) stood = k; }, root);
  const count = () => { const o = root.querySelector("#calc-out"); const h = calcOut(root.querySelector("#calc").value); if (o.innerHTML !== h) o.innerHTML = h; };

  // ----- saving: shown at once, sent in order, put right by the server's answer -----
  // An Undo (turn.undoes) does not wait for the change it takes back, so it is not lost when you leave right after (lib/save.js).
  async function send(kind, bodyOut, now, turn = {}) {
    now?.();
    if (now) repaint();
    pending++;
    // The server ticks a step's line in the plan with it, and closes the steps of a deal that is won or lost.
    if (turn.undoes && pending > 1) crossed = true;
    const mine = press(`/money/${kind}`, bodyOut, { ...turn, after: turn.undoes ? null : chain });
    chain = Promise.allSettled([chain, mine]);
    let res, failed = null;
    try { res = await mine; } catch (e) { failed = e; }
    pending--;
    if (failed) win = null;
    if (failed instanceof AuthError) { location.href = "/login"; return; }
    // Only the last answer paints: an earlier one doesn't know about the taps after it.
    // Two answers that crossed say different things: then the page is read again.
    if (!pending) try { const again = failed || crossed || !isBody(res); crossed = false; S = tidy(again ? await api("/money") : res); repaint(); pages = await planPages(true).catch(() => pages); repaint(); } catch { /* keep what is on screen */ }
    if (!root.isConnected) document.dispatchEvent(new Event("arqab:saved")); // you went on to another page: it reads again
    if (failed) throw failed;
  }
  const signOf = () => { const s = money$(1).replace(/[\d.,\s\u00a0]/g, ""); return s ? ` (${s})` : ""; };
  const pick = (kind, x) => Object.fromEntries(OWN[kind].filter((k) => x[k] !== undefined).map((k) => [k, x[k]]));
  // Only what changed is sent, so an edit made elsewhere at the same time is not overwritten.
  const diff = (x, v) => Object.fromEntries(Object.entries(v).filter(([k, a]) => (a ?? null) !== (x[k] ?? null)));
  const sorry = (e) => toast(`Not saved. ${e.message}`, { error: true });
  // An Undo that could not be saved says so, and can be pressed again.
  const undo = (fn) => { const go = () => fn().catch((e) => toast(`Not undone. ${e.message}`, { error: true, ms: 20000, action: "Try again", onAction: go })); return { action: "Undo", onAction: go }; };
  // A yes, said where the income stands. What it brings a month is counted by risen() as it comes in.
  function cheer(d, back) { win = { name: d.name.split(/[,:]/)[0], add: 0, once: d.once, undo: back?.onAction, word: back?.action }; }
  // One-tap change with undo. `also(on)`: what else changes on screen with it, before the server has answered.
  async function change(kind, id, set, text, extra, also = () => {}) {
    const x = find(kind, id);
    if (!x) return;
    const before = Object.fromEntries(Object.keys(set).map((k) => [k, x[k] ?? null])), turn = newId(); let taken = false;
    const put = (v, on) => { const y = find(kind, id); if (y) Object.assign(y, v); also(on); };
    const back = extra || undo(async () => {
      taken = true;
      try { await send(kind, { id, ...before }, () => put(before, false), { undoes: turn, what: `Undo of “${text}”` }); }
      catch (e) { if (e.offline) { put(set, true); repaint(); } throw e; }
    });
    if (kind === "deal" && set.stage === "won") cheer(x, back); else toast(text, back);
    try { await send(kind, { id, ...set }, () => put(set, true), { id: turn, what: text }); }
    catch (e) { if (taken) return; if (e.offline) { put(before, false); repaint(); } sorry(e); }
  }
  async function drop(kind, x) {
    const tied = kind === "deal" ? S.moves.filter((m) => m.deal === x.id).map((m) => m.id) : [], ids = new Set(listOf(S, kind).filter((y) => y !== x).map((y) => y.id));
    await send(kind, { id: x.id, delete: true });
    toast("Deleted.", undo(async () => {
      // It comes back under a new id, so the moves that belonged to a deal are tied to it again.
      await send(kind, pick(kind, x), null, { what: `Undo of “Deleted: ${x.name || x.title || "one line"}”` });
      const fresh = tied.length && listOf(S, kind).find((y) => !ids.has(y.id));
      if (fresh) for (const id of tied) await send("move", { id, deal: fresh.id });
    }));
  }
  function setStage(id, stage) {
    const d = find("deal", id);
    if (!d || !STAGE[stage] || d.stage === stage) return;
    const ask = stage === "won" && !known(d.mrr) && !known(d.once), own = isOpen(d) && (stage === "won" || stage === "lost") ? S.moves.filter((m) => m.deal === id && ["todo", "doing"].includes(m.status)).length : 0, with$ = own ? ` ${own === 1 ? "Its open step is" : `Its ${own} open steps are`} ${stage === "won" ? "done" : "closed"} too.` : "";
    // The number and the climb move with the press; the server's answer follows with the rest.
    const gain = known(d.mrr) ? ((stage === "won") - (d.stage === "won")) * d.mrr : 0, steps = own ? S.moves.filter((m) => m.deal === id && ["todo", "doing"].includes(m.status)).map((m) => [m, m.status]) : [];
    const also = (on) => { if (gain && known(S.mrr.current)) { S.mrr.current += on ? gain : -gain; S.gap = {}; } for (const [m, was] of steps) m.status = on ? "done" : was; };
    show$ = stage === "won";
    change("deal", id, { stage }, stage === "won" ? `Won: ${d.name.split(/[,:]/)[0]}.` : `${d.name} moved to ${STAGE[stage]}.${with$}`, ask ? { action: "Add the amount", ms: 9000, onAction: () => editDeal(find("deal", id), {}, "mrr") } : undefined, also);
  }

  // ----- forms -----
  const pickStream = () => [["", "None"], ...S.streams.map((s) => [s.id, s.name])];
  const projects = () => [["", "None"], ...(store.projects || []).map((p) => [p.slug, p.name])];
  // After a sheet closes the button that opened it may have been repainted; put the keyboard back on its new copy.
  function form(kind, x, preset, spec) {
    const key = document.activeElement?.dataset?.k;
    openForm({
      ...spec, values: { ...preset, ...x },
      save: async (v) => {
        if (!x) {
          const had = new Set(listOf(S, kind).map((y) => y.id));
          show$ = kind === "deal" && (v.stage || preset.stage) === "won";
          if (show$) cheer(v);
          await send(kind, { ...preset, ...v });
          const fresh = listOf(S, kind).find((y) => !had.has(y.id));
          const isWin = kind === "deal" && (v.stage || preset.stage) === "won", back = fresh && undo(() => send(kind, { id: fresh.id, delete: true }, null, { what: `Undo of “${spec.saved}”` }));
          if (isWin && win) { Object.assign(win, { undo: back?.onAction, word: back?.action }); return repaint(); }
          return toast(spec.saved, back);
        }
        const set = diff(x, v), before = Object.fromEntries(Object.keys(set).map((k) => [k, x[k] ?? null]));
        if (!Object.keys(set).length) return;
        show$ = kind === "deal" && set.stage === "won";
        if (show$) cheer({ ...x, ...v });
        await send(kind, { id: x.id, ...set });
        const back = undo(() => send(kind, { id: x.id, ...before }, null, { what: "Undo of “Saved”" }));
        if (set.stage === "won" && win) { Object.assign(win, { undo: back.onAction, word: back.action }); repaint(); } else toast("Saved.", back);
      },
      remove: x ? () => drop(kind, x) : undefined,
      onClose: () => { if (key && !root.contains(document.activeElement)) root.querySelector(`[data-k="${CSS.escape(key)}"]`)?.focus({ preventScroll: true }); },
    });
  }
  // A won deal asks for the name and the money; the rest waits under More.
  // After a yes the old next step is over: the sheet names the step that brings the money in instead.
  const isWon = (x) => x?.stage === "won", after = (x) => { const m = isWon(x) && todo().find((y) => y.deal === x.id && y.collect); return isWon(x) ? `<p class="won">${m ? `<span>Next: <b>${esc(m.title)}</b> ${dueTag(m.due, true)}</span><button class="ghost" type="button" data-step="${esc(m.id)}">Help me do it</button>` : `<span>Won. Nothing is open for it.</span>`}</p>` : ""; };
  const editDeal = (x, preset = {}, focus) => form("deal", x, { stage: "lead", ...preset }, {
    top: after(x),
    title: x ? x.name : preset.stage === "won" ? "A deal you won" : "Someone who asked", saved: "Deal added.", yes: x ? "Save" : "Add deal", focus,
    fields: [
      { name: "name", label: "Who is it with", need: true, needText: "Give it a name." },
      { name: "stage", label: "Stage", type: "select", options: STAGES, more: preset.stage === "won" },
      { name: "mrr", label: `Pays each month${symbol(cur()).trim() ? ` (${symbol(cur()).trim()})` : ""}`, type: "cash", hint: "Leave empty if you don't know yet." },
      { name: "once", label: `Pays once${signOf()}`, type: "cash" },
      ...(isWon(x) ? [] : [{ name: "next", label: "Next step", more: preset.stage === "won" }, { name: "due", label: "Next step due", type: "date", more: preset.stage === "won" }]),
      { name: "stream", label: "Way of earning", type: "select", options: pickStream(), more: true },
      { name: "project", label: "Project", type: "select", options: projects(), more: true }, { name: "note", label: "Note", type: "long", more: true }, { name: "source", label: "Where the amount comes from", more: true },
    ],
  });
  root.ownerDocument.addEventListener("click", function step(e) {
    if (!root.isConnected) return document.removeEventListener("click", step);
    const m = e.target.closest?.(".sheet [data-step]") && find("move", e.target.closest("[data-step]").dataset.step);
    if (m) helpWith(m); // in the same sheet, in place of the deal
  });
  // Most deals you win are on the list already: one tap, instead of the same deal twice.
  function logWon() {
    editDeal(null, { stage: "won" });
    const open = nearest(), body = open.length && document.querySelector("dialog[open] .sheet-body");
    if (!body) return;
    body.insertAdjacentHTML("afterbegin", `<div class="known"><p class="lab">One of these said yes</p><ul>${open.slice(0, 5).map((d) => `<li><button type="button" data-won="${esc(d.id)}"><span>${esc(d.name)}</span><b>${pair(d) || "No amount yet"}</b></button></li>`).join("")}</ul><p class="lab">Or a new one</p></div>`);
    document.activeElement?.blur(); // the keyboard would cover the list
    body.querySelector(".known").addEventListener("click", (e) => { const b = e.target.closest("[data-won]"); if (b) { closeSheet(); setStage(b.dataset.won, "won"); } });
  }
  // `pre`: words that stand in a new step's form already, as from a note of the Mind (#/money?add=step&title=...&project=...).
  const editMove = (x, pre = {}) => form("move", x, { status: "todo", ...pre }, {
    title: x ? "Next step" : "New next step", saved: "Added.", yes: x ? "Save" : "Add it", extra: x ? `<p><a href="${esc(agentHref(x))}">Start an agent on it</a></p>` : "",
    fields: [
      { name: "title", label: "What to do", need: true, needText: "Say what to do." }, { name: "why", label: "Why it brings money", type: "long" },
      { name: "status", label: "Where it stands", type: "select", options: DOING }, { name: "minutes", label: "Minutes it takes", type: "count" }, { name: "stream", label: "Way of earning", type: "select", options: pickStream(), more: true },
      { name: "impact", label: "How much it matters", type: "select", number: true, options: [["", "Not set"], [1, "1, small"], [2, "2"], [3, "3"], [4, "4"], [5, "5, big"]], more: true },
      { name: "due", label: "Due", type: "date" }, { name: "deal", label: "For a deal", type: "select", options: [["", "None"], ...S.deals.map((d) => [d.id, d.name])], more: true },
    ],
  });
  const editEntry = (x) => form("entry", x, { date: todayIso(), kind: "once" }, {
    title: x ? "Payment" : "Log a payment", saved: "Payment logged.", yes: x ? "Save" : "Log it",
    fields: [
      { name: "amount", label: "Amount received", type: "cash", need: true, above: true, needText: "Type what landed." }, { name: "date", label: "Date", type: "date", need: true },
      { name: "kind", label: "Kind", type: "select", options: [["once", "One-off"], ["mrr", "Monthly"]] }, { name: "stream", label: "Way of earning", type: "select", options: pickStream() }, { name: "note", label: "Note" },
    ],
  });
  const editStream = (x) => form("stream", x, { kind: "product", status: "idea" }, {
    title: x ? x.name : "New way of earning", saved: "Added.", yes: x ? "Save" : "Add it",
    fields: [
      { name: "name", label: "Name", need: true, needText: "Give it a name." }, { name: "status", label: "Status", type: "select", options: Object.entries(LIVE) }, { name: "kind", label: "Kind", type: "select", options: KINDS },
      { name: "price_note", label: "Price, in words" }, { name: "mrr", label: "What one customer pays a month", type: "cash", hint: "Only a price you really charge or have decided on. Empty is fine." },
      { name: "project", label: "Project", type: "select", options: projects(), more: true }, { name: "note", label: "Note", type: "long", more: true },
    ],
  });
  const editGoal = () => {
    const before = { mrr: S.goal.mrr, by: S.goal.by, currency: S.goal.currency };
    openForm({
      title: "The goal", values: before, yes: "Save goal",
      fields: [{ name: "mrr", label: "Monthly revenue to reach", type: "cash", need: true, above: true }, { name: "by", label: "By", type: "date", need: true }, { name: "currency", label: "Currency", hint: "Like USD, EUR or SAR. Empty shows $." }],
      save: async (v) => { await send("goal", v); toast("Goal saved.", known(before.mrr) && before.by ? undo(() => send("goal", before, null, { what: "Undo of “Goal saved”" })) : {}); },
      onClose: () => { if (!root.contains(document.activeElement)) root.querySelector('[data-k="goal"], [data-k="hero"]')?.focus({ preventScroll: true }); },
    });
  };

  const finish = (m) => change("move", m.id, { status: "done" }, `Done: ${m.title}`);
  const helpWith = (m) => openStep(m, { money: S, pages, done: () => finish(m) });

  // ----- events -----
  root.addEventListener("click", (e) => {
    const t = e.target.closest("[data-act]");
    if (!t) return;
    const { act, id, to } = t.dataset, x = find(act, id);
    if (act === "help") {
      const up = nextUp();
      if (up && !up.job) return helpWith(up.move);
      // The same Done as on Home: the plan's line and the step on Money are finished together.
      if (up?.job) openJob(up.job.page, up.job.line, { money: S, pages, done: (j) => ticker(up.job.page, { draw() {}, save: saveTick, signedOut: () => { location.href = "/login"; }, tell(text, o) { toast(text === "Done." ? `Done: ${j.title}` : text, { ...o, ...(o?.onAction ? { onAction: async () => { await o.onAction(); again(); } } : {}) }); again(); } })(j.line, true) });
    } else if (act === "status") {
      const m = find("move", id);
      if (m) change("move", id, { status: to }, `${{ done: "Done", doing: "Doing", skipped: "Skipped", todo: "Back on the list" }[to]}: ${m.title}`);
    } else if (act === "unwin") { const go = win?.undo; win = null; go?.(); }
    else if (act === "goal") editGoal();
    else if (act === "add-deal") editDeal(null);
    else if (act === "add-won") logWon();
    else if (act === "add-move") editMove(null);
    else if (act === "add-entry") editEntry(null);
    else if (act === "add-stream") editStream(null);
    else if (act === "deal" && x) editDeal(x, {}, t.dataset.focus);
    else if (act === "move" && x) editMove(x);
    else if (act === "entry" && x) editEntry(x);
    else if (act === "stream" && x) editStream(x);
    else if (act === "fill") { root.querySelector("#calc").value = t.dataset.v; count(); }
  });
  root.addEventListener("input", (e) => { if (e.target.id === "calc") count(); });
  root.addEventListener("submit", async (e) => {
    const f = e.target.closest("[data-q]");
    if (!f) return;
    e.preventDefault();
    const q = find("question", f.dataset.q), box = f.querySelector("textarea"), answer = box.value.trim() || null;
    if (!q || answer === (q.answer || null)) return;
    const was = q.answer ?? null, btn = f.querySelector("button");
    btn.disabled = true;
    try {
      await send("question", { id: q.id, answer });
      toast(answer ? "Answer saved." : "Answer cleared.", undo(() => send("question", { id: q.id, answer: was }, null, { what: "Undo of your answer" })));
    } catch (err) { sorry(err); if (btn.isConnected) btn.disabled = false; }
  });
  // Drag a deal to another stage (mouse); its sheet does the same for keyboard and touch.
  let held = null;
  const over = (e) => (held ? e.target.closest?.("[data-drop]") : null);
  const mark = (zone) => root.querySelectorAll("[data-drop].over").forEach((z) => { if (z !== zone) z.classList.remove("over"); });
  root.addEventListener("dragstart", (e) => { const li = e.target.closest?.("[data-deal]"); if (!li) return; held = li.dataset.deal; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", held); li.classList.add("held"); });
  root.addEventListener("dragover", (e) => { const z = over(e); mark(z); if (z) { e.preventDefault(); z.classList.add("over"); } });
  root.addEventListener("drop", (e) => { const z = over(e); if (!z) return; e.preventDefault(); const id = held; held = null; mark(); setStage(id, z.dataset.drop); });
  root.addEventListener("dragend", () => { held = null; mark(); root.querySelector(".held")?.classList.remove("held"); });

  // ----- staying right: width changes, and coming back to the tab after an agent wrote something -----
  const size = new ResizeObserver(() => { if (!root.isConnected) return size.disconnect(); if (Math.abs(holder.clientWidth - lastW) > 1) drawClimb(); });
  size.observe(root);
  async function again() {
    if (pending) return;
    try { const [b, p] = await Promise.all([api("/money"), planPages(true).catch(() => pages)]); if (!pending && isBody(b)) { S = tidy(b); pages = p; repaint(); } } catch { /* the screen keeps what it had */ }
  }
  const back = () => { if (!root.isConnected) document.removeEventListener("visibilitychange", back); else if (!document.hidden) again(); };
  document.addEventListener("visibilitychange", back);
  document.addEventListener("arqab:saved", function saved() { if (root.isConnected) again(); else document.removeEventListener("arqab:saved", saved); });
  drawClimb(true);
  count();
  // Project names and area colours come after: the page never waits for them.
  if (!store.projects) core().then(() => repaint(), () => {});

  // #/money?show=questions opens the fold it is in; ?add=step opens the short form.
  const show = params.get("show"), wantFold = show && root.querySelector(`[data-fold="${foldOf(show)}"]`);
  if (wantFold) { wantFold.open = true; setTimeout(() => { (el(show) || wantFold).scrollIntoView({ block: "start" }); wantFold.querySelector("summary").focus({ preventScroll: true }); }, 60); }
  if (params.get("add") === "step") { history.replaceState(history.state, "", "#/money"); editMove(null, stepFrom(params, S)); }
  if (params.get("add") === "payment") { history.replaceState(history.state, "", "#/money"); editEntry(null); }
  const wantDeal = params.get("deal"), wantMove = params.get("move");
  if (wantDeal || wantMove) {
    // The item opens once; a later redraw of this address must not open it again.
    history.replaceState(history.state, "", "#/money");
    const x = wantDeal ? find("deal", wantDeal) : find("move", wantMove);
    if (x) wantDeal ? editDeal(x) : editMove(x);
    else toast(`That ${wantDeal ? "deal" : "next step"} is no longer here.`);
  }
}
