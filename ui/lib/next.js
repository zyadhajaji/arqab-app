// One next step for the whole app. When there is a plan it leads: the first open line of its first page is the next step on
// Home and on the plan alike. A line may belong to a step on Money: it then ends with <!-- move:ID -->, which is never shown.
// Finishing the one finishes the other: the server sees to that, so it is true everywhere at once.
import { api } from "./api.js";
import { press } from "./save.js";
import { BOX, inCode } from "./plan.js";

const NOTE = /\s*<!--[\s\S]*?-->/g;
export const moveIn = (line) => /<!--\s*move:\s*([^\s>]+?)\s*-->/.exec(line || "")?.[1] || null;

// ---------- the next line ----------
const plainly = (t) => t.replace(/\[([^\]]+)\]\([^)\s]*\)/g, "$1").replace(/\*\*([^*]+)\*\*/g, "$1").replace(/`([^`]+)`/g, "$1").replace(/(^|[\s(])\*([^\s*][^*]*)\*(?=$|[\s).,;:!?])/g, "$1$2").replace(/\s+/g, " ").trim();
const TIME = /\s*\((?:about\s+)?(\d+(?:[.,]\d+)?)\s*(min|minutes?|h|hours?)\.?\)\s*\.?\s*$/i;
// "- [ ] **Look for a reply** in your inbox. (10 min)" is a headline, the rest of the sentence, and ten minutes.
export function readLine(raw) {
  let t = raw.replace(BOX, "").replace(NOTE, "").trim(), minutes = null;
  const time = TIME.exec(t);
  if (time) { t = t.slice(0, time.index).trim(); minutes = Math.round(parseFloat(time[1].replace(",", ".")) * (/^h/i.test(time[2]) ? 60 : 1)); }
  const bold = /^\*\*([^*]+)\*\*\s*/.exec(t);
  let title, rest;
  if (bold) { title = bold[1]; rest = t.slice(bold[0].length); }
  else {
    // Without a bold part the first sentence is the headline; a long one that explains itself after a colon stops there.
    const first = /^[\s\S]+?[.!?](?=\s+["'(]*[A-Z0-9])/.exec(t)?.[0] || t, colon = first.length > 60 ? first.indexOf(": ") : -1;
    title = colon > 8 ? first.slice(0, colon) : first; rest = t.slice(colon > 8 ? colon + 1 : first.length);
  }
  return { title: plainly(title).replace(/[.:]$/, ""), rest: plainly(rest).replace(/^[,;:]\s*/, ""), minutes, move: moveIn(raw) };
}
// Every box of a page in order: { line (from 0), raw, done, skipped, part }. A box inside code is only text. `skipped` is what the
// server says of the page: [{ line (from 1), until }], steps on Money that were dropped or put off.
export function boxes(text, skipped) {
  const out = []; let part = "";
  const lines = String(text ?? "").replace(/\r/g, "").split("\n"), code = inCode(lines);
  lines.forEach((raw, line) => {
    if (code[line]) return;
    const h = /^##\s+(.*?)\s*(?:\([^()]*\))?\s*$/.exec(raw), m = BOX.exec(raw);
    if (h) part = h[1]; else if (m) out.push({ line, raw, done: m[1] !== " ", skipped: m[1] === " " && !!skipped?.some((x) => x.line === line + 1), part });
  });
  return out;
}
// The next step of the plan, or null: no plan, or nothing open on its first page.
export function nextInPlan(pages) {
  const page = pages?.[0], all = page ? boxes(page.text, page.skipped) : [], open = (b) => !b.done && !b.skipped, at = all.findIndex(open);
  if (at < 0) return null;
  const here = all.filter((b) => b.part === all[at].part);
  return { page, ...all[at], ...readLine(all[at].raw), left: here.filter(open).length, of: here.length };
}

// ---------- the one order of every next step ----------
// Home, Money, the plan, Projects, a project's page, the Map and the ask bar all take their next step from this one list, in these
// words. The server keeps the same order for the ask bar (`next_up` in src/plan.rs); tests/ui/next-cases.json holds both to it.
//   1 collect  a deal said yes: its agreement, its invoice, and the payment once its day has come
//   2 plan     the open lines of the plan's first page, in the plan's own words
//   3 money    the other open steps on Money, the most useful first; a payment that is not due yet comes last
const waits = (m, today) => m.collect === "payment" && !!m.due && m.due > today;
export const isOpenStep = (m, today) => m.status === "doing" || (m.status === "todo" && !(m.until && m.until > today));
// Started first, then late or due today, then the biggest impact, then the quickest.
const use = (m, today) => [m.status === "doing" ? 0 : 1, m.due && m.due <= today ? 0 : 1, -(m.impact || 0), m.minutes ?? 1e6];
export const byUse = (moves, today) => (moves || []).map((m, i) => ({ m, r: [...use(m, today), i] })).sort((a, b) => a.r.map((v, k) => v - b.r[k]).find((v) => v) || 0).map((x) => x.m);
export const projectOf = (m, money) => m.project || [money?.deals?.find((d) => d.id === m.deal), money?.streams?.find((s) => s.id === m.stream)].find((x) => x?.project)?.project || null;
// `money` is the body of GET /money. [{ kind, title, rest, minutes, due, move, job, project, from }]: `move` is the step on Money, `job` the plan's line,
// `from` what a step after a yes has its text made from, so every page can tell whether that is written (lib/ready.js).
export function lineup(pages, money, today) {
  const page = pages?.[0], open = byUse((money?.moves || []).filter((m) => isOpenStep(m, today)), today), had = new Set(), out = [];
  const put = (kind, move, job) => {
    if (move && had.has(move.id)) return;
    if (move) had.add(move.id);
    out.push({ kind, title: job?.title || move.title, rest: job ? job.rest : move.why || "", minutes: job?.minutes ?? move?.minutes ?? null, due: move?.due || null, move: move || null, job: job || null, project: move ? projectOf(move, money) : null, ...(move?.collect ? { from: { pages, money } } : {}) });
  };
  for (const m of open) if (m.collect && !waits(m, today)) put("collect", m);
  for (const b of page ? boxes(page.text, page.skipped) : []) if (!b.done && !b.skipped) { const j = { ...b, ...readLine(b.raw), page }; put("plan", j.move && (money?.moves || []).find((m) => m.id === j.move), j); }
  for (const late of [false, true]) for (const m of open) if (waits(m, today) === late) put("money", m);
  return out;
}
// The next step for money is the first of them that is a step on Money.
export const nextForMoney = (all) => all.find((x) => x.move) || null;
// What comes next for a deal, said as everywhere else: { text, due }. The server knows when a finished step has overtaken what was written there.
export function dealNext(d, all) {
  const own = d.next_now === undefined ? { text: d.next, due: d.due } : d.next_now || {}, step = d.stage === "lost" ? null : (all || []).find((x) => x.move?.deal === d.id && (x.kind !== "money" || x.move.collect));
  return step ? { text: step.title, due: step.kind === "plan" && own.due || step.due || own.due || null } : d.stage === "won" || d.stage === "lost" ? { text: null, due: null } : { text: own.text || null, due: own.due || null };
}

// ---------- a project's next steps ----------
// The steps on a project's page are words of their own. One is over when it names a step that is over (<!-- move:ID -->). Without that
// note it is only over when a finished step of the very same project has the very same words: a near miss would hide the wrong work.
const SMALL = new Set("the and for with their them they your you our its his her this that from into about all one per via are was has have will can may not but".split(" "));
const words = (t) => [...new Set(plainly(String(t ?? "").replace(NOTE, "")).toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => (w.length > 2 || /\d/.test(w)) && !SMALL.has(w)).map((w) => (w.length > 4 ? w.replace(/s$/, "") : w)))];
const same = (t) => plainly(String(t ?? "").replace(BOX, "").replace(NOTE, "")).toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
// What is done or skipped, on Money and in the plan: [{ id, state, title, project, at }]. What can't be read counts as nothing: then a step just stays.
export async function finished() {
  const old = () => api("/money").then((m) => ({ closed: (m.moves || []).filter((x) => x.status === "done").map((x) => ({ id: x.id, title: x.title, state: "done", at: x.done_at || null, project: x.project || [m.deals?.find((d) => d.id === x.deal), m.streams?.find((d) => d.id === x.stream)].find((d) => d?.project)?.project || null })) }));
  const [money, pages, now] = await Promise.all([api("/money/closed").then((v) => (Array.isArray(v?.closed) ? v : old())).catch(() => old().catch(() => null)), api("/plan").catch(() => null), api("/money").catch(() => null)]);
  const all = [...(money?.closed || [])], list = Array.isArray(pages) ? pages : [];
  for (const p of list) for (const b of boxes(p.text)) { const id = b.done && moveIn(b.raw); if (id && !all.some((x) => x.id === id)) all.push({ id, title: "", state: "done", project: null, at: null }); }
  return Object.assign(all, { pages: list, money: now });
}
// Two ways to say one job: everything the shorter one says is in the other.
export function sameJob(x, y) { const [s, l] = [words(x), words(y)].sort((p, q) => p.length - q.length); return s.length >= 3 && s.every((w) => l.includes(w)); }
// [{ text, done }] in the page's own order; a skipped step is left out. `since` is the day the page was written: what was finished before it says nothing about it.
export function stepsLeft(actions, done, project, since) {
  const from = since ? Date.parse(`${since}T00:00:00`) / 1000 || 0 : 0, slug = project?.slug ?? project;
  return actions.map((text) => {
    const id = moveIn(text), own = same(text);
    const hit = (done || []).find((d) => (id ? d.id === id : own && d.project && d.project === slug && !(d.at && d.at < from) && same(d.title) === own));
    return hit?.state === "skipped" ? null : { text, done: !!hit };
  }).filter(Boolean);
}

// The next steps of one project: what the order above has for it, then what its own page says and is not there yet.
// [{ title, text, move, job, kind }]. `left`: the page's open steps, from stepsLeft; one that names a job of the plan is said in the plan's words.
export function projectSteps(slug, all, left, pages) {
  const jobs = (pages || []).flatMap((page) => boxes(page.text, page.skipped).map((b) => ({ ...b, ...readLine(b.raw), page })));
  const own = all.filter((x) => x.project === slug), lead = own.filter((x) => x.kind !== "money").map((x) => ({ ...x, text: x.title }));
  for (const text of left) {
    const id = moveIn(text), job = id && jobs.find((j) => j.move === id && !j.done && !j.skipped), title = job?.title || plainly(text.replace(NOTE, ""));
    if (!lead.some((x) => (id && x.move?.id === id) || same(x.title) === same(title))) lead.push({ kind: "page", title, text, move: (id && own.find((x) => x.move?.id === id)?.move) || null, job: job || null, minutes: job?.minutes ?? null });
  }
  for (const x of own) if (x.kind === "money" && !lead.some((y) => y.move?.id === x.move.id || same(y.title) === same(x.title))) lead.push({ ...x, text: x.title });
  return lead;
}

// ---------- finishing it ----------
// A box of the plan. When it stands for a step on Money the server changes both, and every other line of that step, or none of them.
// Returns the page as it stands now.
export const saveTick = (page, line, was, on, turn) => press("/plan/check", { id: page.id, line: line + 1, text: was, done: on }, turn);
