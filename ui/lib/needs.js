// What needs you: one rule, one count, one kind of row. The header, Home and Agents all read it here and add nothing.
//
// THE RULE. A thing needs you when it cannot go on without you, or ended badly and nobody has looked yet:
//   approval  an agent wants your permission for a step
//   question  an agent asked you something, less than two hours ago
//   reply     an agent that finished ended with a question: a chat in the last two hours, one Arqab started in the last day,
//             until you answer it, go on with it, or say that it needs no answer
//   check     a finished job did not pass its check: take it or try again
//   stuck     a chat of yours broke off within the last hour, or a job failed within the last day
//   change    an agent changed files in a copy, and they wait to go into your project or to be left out
// Not in it: a chat that finished its turn without asking, a helper that went quiet (that is its chat's business), late deals (Money).
// The server decides it (`needs_you`, `replies` and `changes` in /pulse) and keeps what you answered or waved away (`answers`), so every browser
// agrees. `byRule` and `replies` say the same for a server that is too old to send the lists.
import { api, post } from "./api.js";
import { dur, pulse } from "./pulse.js";
import { threadVar } from "./threads.js";
import { fold as gyrus } from "./fold.js";
import { ago, cut, enc, esc, plain, unmark } from "./util.js";
import { answered, followUp, isCut, needsChange, questionIn } from "./question.js";
import { copyText } from "./copy.js";
import { newId, press } from "./save.js";
import { choose, confirmDialog, toast } from "./ui.js";
import { readyOf } from "./ready.js";
import { permHtml, readAll } from "./agents/ask.js";
import { attr, el, html, text } from "./agents/dom.js";
import { act, link, permFor, refresh, stopping } from "./agents/link.js";
import { stopIt } from "./stop.js";
import { areaOf, asks, nameOf, projectOf, told } from "./agents/model.js";

const ORDER = ["approval", "question", "reply", "check", "stuck", "change"], ASKED_FOR = 2 * 3600, SILENT = 3600, DAY = 86400;
export function byRule(p, swarm) {
  const now = p?.now || Date.now() / 1000, out = [];
  for (const m of swarm?.missions || []) {
    const ended = m.ended || m.created || now, base = { id: m.id, title: m.title, project: m.project || null, mission: true, since: ended };
    if (m.needs_you) out.push({ ...base, kind: "check", reason: m.check?.why || "It did not pass its check" });
    else if (m.state === "failed" && now - ended < DAY && !/^waiting on/i.test(m.reason || "")) out.push({ ...base, kind: "stuck", reason: m.reason || "It failed without saying why" });
  }
  for (const a of p?.agents || []) {
    if (a.mission) continue;
    const base = { id: a.id, title: nameOf(a), project: a.project || null, mission: false, since: a.updated }, asks = /question/i.test(a.reason || "");
    if (a.state === "waiting" && !asks) out.push({ ...base, kind: "approval", reason: "It wants your permission for its next step" });
    else if (a.state === "waiting" && (a.age ?? 0) < ASKED_FOR) out.push({ ...base, kind: "question", reason: a.last_text || "It has a question for you" });
    else if (a.state === "stuck" && !a.parent && (a.age ?? 0) <= SILENT) out.push({ ...base, kind: "stuck", reason: "It broke off in the middle of its work" });
  }
  return out.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || (a.since || 0) - (b.since || 0));
}
export function needsOf(p, swarm = link.swarm) {
  const all = Array.isArray(p?.needs_you) ? p.needs_you.filter((n) => n.mission || !["question", "stuck"].includes(n.kind) || (!said(p, n)?.arrived && !said(p, n)?.next && !hiding(p, n))) : p ? byRule(p, swarm) : [], had = new Set(all.map((n) => n.id));
  const more = !p ? [] : Array.isArray(p.replies) ? p.replies.filter((n) => !had.has(n.id) && !hiding(p, n)) : replies(p, swarm, had);
  // What you answered is answered on every page: `stateOf` in lib/agents/model.js reads it from here.
  told.clear();
  for (const a of p?.agents || []) if (a.state === "waiting") { const x = said(p, { id: a.id, since: a.doing?.since ?? a.updated }); if (x?.answer && (x.pending || x.next || x.arrived)) told.add(a.id); }
  asks.clear();
  for (const n of more) { asks.add(n.id); for (const a of p.agents || []) if (n.mission && a.mission === n.id && a.kind !== "subagent") asks.add(a.id); }
  const chg = (p?.changes || []).filter((n) => !had.has(n.id) && !asks.has(n.id) && !hiding(p, n));
  return more.length || chg.length ? [...all, ...more, ...chg].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || (a.since || 0) - (b.since || 0)) : all;
}

// Where a next step stands (lib/ready.js), with what this browser knows of your answers.
export const stepReady = (step, p = pulse.now) => readyOf(step, p, needsOf(p));

// ---------- finished, with a question ----------
// What you just answered or waved away is gone at once; from the next pulse on the server says so.
const hidden = new Map(), hiding = (p, n) => (hidden.get(stamp(n)) ?? 0) > Date.now() && (fresh.has(stamp(n)) || !(p.answers || []).some((x) => x.id === n.id && x.since === n.since));
// What you just said, until the pulse carries it; and what you just took back, until the pulse has dropped it.
const fresh = new Map(), dropped = new Map();
// Every answer of the last day, newest first: what the server keeps, with what is still on its way there.
export function answersOf(p) {
  const now = Date.now(), out = new Map();
  for (const [k, x] of fresh) if (x.until < now) fresh.delete(k); else out.set(k, x);
  for (const x of p?.answers || []) { const k = stamp(x), mine = out.get(k); if (!mine || x.next || x.arrived || !(mine.pending || mine.next || mine.arrived)) out.set(k, x); }
  return [...out].filter(([k]) => !(dropped.get(k) > now)).map((x) => x[1]).sort((a, b) => b.at - a.at);
}
// Undo of an answer whose change is in the project already: both buttons take the answer back, and Close takes nothing back.
// The words say exactly that, and closing says it once more.
export const UNDO_CLOSED = "Nothing was taken back. Your answer stands.";
export const undoAsk = (asks) => ({ title: `Its change is in ${asks.project}. Take that out too?`, text: `${asks.files.length > 3 ? `${asks.files.length} files` : asks.files.join(", ")} changed there. Both buttons take your answer back. Close takes nothing back.`, ways: [{ is: "keep", text: "Keep the change" }, { is: "out", text: "Take it out too", main: true }] });
// What happened in a chat since you left it, in a few words for "Where you left off": you answered its question, and the agent
// that went on with your answer is on it or has finished. "" when you said nothing there.
export function sinceWords(id, p = pulse.now) {
  const a = answersOf(p).find((x) => x.id === id); if (!a) return "";
  if (a.answer == null) return "You said it needs no answer";
  const w = a.next && (p?.work || []).find((x) => x.id === a.next);
  return !w ? "You answered" : w.state === "running" ? "You answered, an agent is on it" : "You answered, the agent finished";
}
const said = (p, n) => answersOf(p).find((x) => x.id === n.id && x.since === n.since) || null;
const look = () => { needsOf(pulse.now); document.dispatchEvent(new Event("arqab:needs")); };
async function tell(n, answer, next, turn = {}, more = {}) {
  const { id, since, title, reason, mission } = n;
  return press("/needs/answer", { id, since, title, question: reason, mission: !!mission, answer, next, ...more }, { what: answer ? `Your answer to “${title}”` : `No answer needed: ${title}`, ...turn });
}
// Open again at once; the server hears it behind that. Only when an agent that may change files went on with the answer does it wait for the server: that one
// may have changed your project, and nothing is called undone while that stays without a word. `turn`: the press it takes back, when that
// may still be on its way. `change`: what becomes of a change that is in the project, "out" or "keep"; without it you are asked.
export async function undoAnswer(id, since, turn = null, change = null) {
  const key = `${id}@${since}`, was = hidden.get(key), mine = fresh.get(key), went = said(pulse.now, { id, since })?.next || (ways.get(id)?.grown || []).find((g) => g.mission && g.at >= since)?.mission || null; turn ||= mine?.turn || null;
  // Only one that may change files can have a change there.
  const job = went && link.swarm?.missions?.find((m) => m.id === went), wait = !!went && (!link.swarm || job?.mode === "builder" || !!job?.change_in);
  const again = (how) => undoAnswer(id, since, turn, how);
  if (turn) taken.add(turn);
  if (!wait) { hidden.delete(key); fresh.delete(key); dropped.set(key, Date.now() + 15000); look(); toast("Undone. The question is open again."); }
  try {
    const r = await press("/needs/undo", { id, since, ...(change ? { change } : {}) }, { undoes: turn, what: "Undo of an answer" });
    if (wait || r?.change) { hidden.delete(key); fresh.delete(key); dropped.set(key, Date.now() + 15000); toast(undoneWords(r?.change), { ms: r?.change ? 9000 : undefined }); }
    stale(id); await refresh().catch(() => {}); look();
  } catch (e) {
    dropped.delete(key); if (was) hidden.set(key, was); if (mine) fresh.set(key, mine); if (turn) taken.delete(turn); look();
    const asks = e.body?.asks, by = e.body?.by?.[0];
    if (asks) { const how = await choose(undoAsk(asks)); if (!how) toast(UNDO_CLOSED); return how ? again(how) : undefined; }
    if (by) return toast(`Not undone. ${e.message}`, { error: true, ms: 20000, action: "Take the later change out first", onAction: async () => { if (await takeOut(by)) await again(change); } });
    toast(`Not undone. ${e.message}`, { error: true, ...(e.status === 409 ? { ms: 12000 } : { ms: 20000, action: "Try again", onAction: () => again(change) }) });
  }
}
// What an Undo did, never more than it did. `c`: { is: "out" | "kept", project } when the change stood in the project.
export const undoneWords = (c) => (!c ? "Undone. The question is open again." : c.is === "out" ? `Undone. Its change is out of ${c.project} again.` : `Your answer is taken back. Its change stays in ${c.project}.`);
// The change of another agent that is in the way comes out first. True when it did.
export async function takeOut(by) {
  try { await post("/swarm/untake", { id: by.id, tree: "" }); await refresh().catch(() => {}); look(); return true; }
  catch (e) { toast(`${by.title}: ${e.message}`, { error: true, ms: 12000 }); return false; }
}
// A change you don't want now stops waiting for you. It stays with its agent, to read or put in later.
export async function leaveChange(id, out = true) {
  const n = (pulse.now?.changes || []).find((x) => x.id === id), key = n && stamp(n);
  if (key) { if (out) hidden.set(key, Date.now() + 10000); else hidden.delete(key); look(); }
  if (out) toast("Left out. Your project stays as it is.", { action: "Undo", onAction: () => leaveChange(id, false) });
  try { await post("/swarm/leave", { id, out }); await refresh().catch(() => {}); look(); return true; }
  catch (e) { if (key) { if (out) hidden.delete(key); look(); } toast(`Not saved. ${e.message}`, { error: true }); return false; }
}
const taken = new Set();
// A chat that asked and waits right now can take an answer from here (src/control.rs, at_stop). Every other one can't.
export const hears = (n) => !n.mission && !!link.control?.waiting?.includes(n.id);
// ---------- going on from a chat in your own terminal ----------
// Whether an agent can go on from a copy of it, asked once and again now and then: { can, busy, folder, change, why_not, already } or
// { can: false, why }, with `grown`: every agent that went on from it so far (src/swarm.rs, get_carry).
const ways = new Map(), WAY_FOR = 15000;
export function wayOf(id) {
  const w = ways.get(id);
  if (globalThis.document?.documentElement && (!w || (!w.asking && Date.now() - w.at > WAY_FOR))) {
    ways.set(id, { ...w, asking: true, at: Date.now() });
    const plain = (x) => JSON.stringify({ ...x, asking: 0, at: 0 });
    api(`/swarm/carry?id=${enc(id)}`).then((x) => { const same = w && plain(w) === plain(x); ways.set(id, { ...x, at: Date.now() }); if (!same) look(); }, () => ways.set(id, { ...w, at: Date.now() }));
  }
  return w || null;
}
export const setWay = (id, way) => ways.set(id, { ...way, at: Date.now() });
// Ask again at the next look; until then the last answer stands.
export const stale = (id) => { const w = ways.get(id); if (w) ways.set(id, { ...w, asking: false, at: 0 }); };
// What the agent may do. It only looks, unless you say otherwise for this one.
const may = new Map();
export const mayOf = (id, can, usual = "scout", asks = "") => { const m = may.get(id) || (asks ? "builder" : usual); return m === "builder" && can ? "builder" : "scout"; };
export const LOOKS = "It reads files and changes none.", CHANGES = "It changes a copy made from your last commit. Your own files stay as they are.";
// What the two mean, said once: over a list of questions, or in the card when it stands alone.
export const MAY_SAID = `<b>Only look</b> reads files and changes none. <b>May change files</b> changes a copy made from your last commit, never your own files.`;
// `n`: the question, to say so when its answer needs a file changed. The choice is set then, and you still press; `alone`: nothing over it explains the two.
export function mayHtml(id, can, why = "", usual = "scout", n = null, alone = true) {
  const asks = n && needsChange(n, drafts.get(id)), m = mayOf(id, can, usual, asks), b = (k, word, off) => `<button type="button" data-n="may" data-id="${esc(id)}" data-may="${k}" aria-pressed="${m === k}"${off ? ` aria-disabled="true" data-why="${esc(why)}"` : ""}>${word}</button>`;
  return `<div class="need-may" role="group" aria-label="What the agent may do">${b("scout", "Only look")}${b("builder", "May change files", !can)}</div>${asks ? `<p class="need-at need-chg">${m === "builder" ? "Your answer means a file changes, so this is set." : can ? "Your answer means a file changes. Like this it only says what to change." : `Your answer means a file changes, and that can’t be here: ${esc(why)}`}</p>` : ""}${alone ? `<p class="need-at">${m === "builder" ? CHANGES : LOOKS}</p>` : ""}`;
}
// Over a list with more than one card to answer; "" when there is nothing to explain twice.
export function mayOnce(list) {
  const k = (list || []).filter((n) => (n.kind === "reply" || n.kind === "question" || n.kind === "stuck") && (n.mission ? n.kind !== "stuck" && jobOf(n)?.project : !hears(n) && wayOf(n.id) && wayOf(n.id).can !== false)).length;
  return k > 1 ? `<p class="need-at">Your answer goes to a new agent. ${MAY_SAID}</p>` : "";
}
export const wayHtml = (id, w, lead = "An agent goes on with this whole chat; your terminal stays as it is.", n = null, alone = true) => `${w?.busy ? `<p class="need-busy"><b>This chat is still working.</b> Two would then work in one folder.</p>` : ""}${w?.already ? `<p class="need-busy"><b>An agent already goes on from this chat.</b> <a href="#/agents/m/${enc(w.already)}">See it</a></p>` : ""}${lead ? `<p class="need-at">${lead}</p>` : ""}${mayHtml(id, !!w?.change, w?.why_not || "Arqab is still looking whether that can be.", "scout", n, alone)}`;

// ---------- answered ----------
// How the agent that goes on stands, from its record.
const nextState = (id) => { const m = link.swarm?.missions?.find((x) => x.id === id); return m ? (m.checking ? "running" : m.state) : ""; };
const waits = (id) => link.swarm?.missions?.find((x) => x.id === id)?.change_waits > 0;
const standsIn = (id) => link.swarm?.missions?.find((x) => x.id === id)?.change_in || "";
const GOES = { queued: "An agent goes on with it as soon as there is a free place.", done: "The agent has finished with it.", failed: "The agent that went on with it failed.", killed: "The agent that went on with it was stopped." };
// One question you answered, the same on every page: your words, who goes on with them, and the way back.
export function toldCard(x) {
  const st = x.next && nextState(x.next), open = x.pending || x.next || x.arrived;
  const line = x.arrived ? "It arrived, and the chat goes on with it." : x.pending ? "Sending it to an agent." : x.next ? GOES[st] || "An agent goes on with it." : x.answer ? "Kept here, not sent." : "";
  // Also when the agent that went on has finished: the server opens the question again.
  const back = x.since != null && !x.arrived && (open || !x.answer);
  const into = x.next && standsIn(x.next);
  return `<p class="told-w">${x.answer ? (x.question || x.mission ? `You answered: <b>${esc(x.answer)}</b>` : `Carried on: <b>${esc(x.answer)}</b>`) : "No answer needed"}</p>${line ? `<p class="need-at">${line}${into ? ` Its change is in ${esc(into)}.` : ""}</p>` : ""}${x.next || back ? `<p class="acts">${x.next ? `<a class="ghost" href="#/agents/m/${enc(x.next)}">${st !== "done" ? "See the agent" : waits(x.next) ? "See the change that waits for you" : "Read what it wrote"}</a>` : ""}${back ? `<button class="ghost" type="button" data-n="undo" data-id="${esc(x.id)}" data-asked="${x.since}">Undo</button>` : ""}</p>` : ""}`;
}
// What became of the last question of this chat or agent, or nothing. An answer the chat took itself is said until the chat goes on.
export const toldOf = (p, id) => answersOf(p).find((x) => x.id === id && x.answer && (x.pending || x.next || (x.arrived && !((p?.agents || []).find((a) => a.id === id)?.updated > x.at + 5)))) || null;
export const toldHtml = (p, id) => { const x = toldOf(p, id); return x ? toldCard(x) : ""; };
// What was answered in the last day. The newest stand open where the questions stood; the rest is one line until you open it.
const NEWEST = 900;
// `part`: "now" is the newest answer, for two minutes above the open questions, where you pressed; "rest" is every other one, below them.
export function answeredHtml(p, part) {
  const all = answersOf(p).filter((x) => !x.answer || x.pending || x.next || x.arrived || !needsNow(p, x)), now = p?.now || Date.now() / 1000;
  const top = all.filter((x) => x.answer && (x.pending || x.next || x.arrived) && now - x.at < NEWEST).slice(0, 3), first = top.filter((x) => now - x.at < 120).slice(0, 1), rest = all.filter((x) => !top.includes(x));
  const row = (x) => `<p><a href="${needHref(x)}">${esc(x.title || "An agent")}</a></p>${toldCard(x)}`;
  const cards = (l) => l.map((x) => `<div class="told-now">${row(x)}</div>`).join(""); if (part === "now") return cards(first);
  return `${cards(part ? top.filter((x) => !first.includes(x)) : top)}${rest.length ? `<details class="fold told"><summary><h3>Answered in the last day <span class="num">${rest.length}</span></h3></summary><ul class="fold-in">${rest.map((x) => `<li>${row(x)}</li>`).join("")}</ul></details>` : ""}`;
}
// Everything that grew from a chat, newest first, for good: what you said, who went on with it and what came out.
const ENDS = { queued: "It waits for a free place.", running: "An agent goes on with it.", done: "It finished", failed: "It failed", killed: "It was stopped", gone: "How it ended is not known any more." };
export function grownOf(p, id) {
  const out = (ways.get(id)?.grown || []).map((g) => ({ ...g, state: nextState(g.mission) || g.state })), mine = answersOf(p).filter((x) => x.id === id && !x.mission);
  // What the server has not been asked about yet stands there already.
  for (const x of mine) if (x.next && !out.some((g) => g.mission === x.next)) out.push({ chat: id, mission: x.next, words: x.answer, question: x.question, at: x.at, state: nextState(x.next) || "running", outcome: "" });
  // The record is behind what the agents' list says: read it again.
  if ((ways.get(id)?.grown || []).some((g) => ["queued", "running"].includes(g.state) && !["", "queued", "running"].includes(nextState(g.mission)))) stale(id);
  for (const g of out) { const x = mine.find((y) => y.next === g.mission); if (x) g.since = x.since; }
  return out.sort((a, b) => b.at - a.at);
}
export function grownHtml(list) {
  // The outcome of the newest one is what you came for: its button is the bright one of the page.
  const lead = list.find((g) => !g.undone);
  const row = (g) => {
    const over = !["queued", "running"].includes(g.state), used = g.secs != null && over ? `in ${dur(g.secs)}` : "";
    const came = g.state === "done" || g.state === "failed" ? g.outcome : "", known = g.state !== "gone" || !g.outcome;
    return `<li><p class="told-w">${g.question ? "You answered" : "Carried on"}: <b>${esc(g.words)}</b></p><p class="need-at">${known ? ENDS[g.state] || "" : "It has ended"}${over && used ? ` ${used}` : ""}${over && g.state !== "gone" ? "." : ""}${g.changes ? (over ? " It worked in a copy of its own." : " It may change files, in a copy of its own.") : ""}${g.undone ? " You took this answer back." : ""}${standsIn(g.mission) ? ` Its change is ${g.undone ? "still " : ""}in ${esc(standsIn(g.mission))}.` : ""} <span class="meta">${ago(g.at)}</span></p>${came ? `<p class="told-r">${esc(came)}</p>` : ""}
      <p class="acts"><a class="${g === lead && g.state === "done" ? "btn" : "ghost"}" href="#/agents/m/${enc(g.mission)}">${!over ? "See the agent" : waits(g.mission) ? "See the change that waits for you" : "Read all of it"}</a>${g.since != null && !g.undone ? `<button class="ghost" type="button" data-n="undo" data-id="${esc(g.chat)}" data-asked="${g.since}">Undo</button>` : !over ? `<button class="ghost" type="button" data-n="halt" data-id="${esc(g.mission)}">Undo</button>` : ""}</p></li>`;
  };
  // An answer you took back is no outcome: it waits in the fold, under the ones that count.
  const good = list.filter((g) => !g.undone), top = good.slice(0, 3), rest = list.filter((g) => !top.includes(g)), back = rest.length && rest.every((g) => g.undone);
  return list.length ? `${top.length ? `<h2>An agent carried on</h2><ul class="told-l">${top.map(row).join("")}</ul>` : ""}${rest.length ? `<details class="more"><summary>${back ? `${rest.length} you took back` : `${rest.length} earlier`}</summary><ul class="told-l">${rest.map(row).join("")}</ul></details>` : ""}` : "";
}
const needsNow = (p, x) => [...(p.needs_you || []), ...(p.replies || [])].some((n) => n.id === x.id && n.since === x.since);
const KEY = "arqab_no_answer", ends = new Map(); // the whole last words of a chat whose line in the pulse was cut
const waved = () => { try { return JSON.parse(localStorage.getItem(KEY)) || []; } catch { return []; } };
const stamp = (n) => `${n.id}@${n.since}`;
export function replies(p, swarm, had = new Set()) {
  const now = p.now || Date.now() / 1000, out = [], gone = waved(), ms = swarm?.missions || [];
  for (const m of ms) {
    const since = m.ended || m.created || now;
    if (m.state !== "done" || m.checking || !m.result || had.has(m.id) || now - since > DAY || answered(m.id, ms)) continue;
    const q = questionIn(m.result);
    if (q) out.push({ id: m.id, kind: "reply", title: m.title, project: m.project || null, reason: q.text, choices: q.choices, mission: true, since });
  }
  for (const a of p.agents || []) {
    if (a.state !== "your_turn" || a.mission || a.kind === "subagent" || had.has(a.id) || (a.age ?? 0) > ASKED_FOR) continue;
    const key = `${a.id}@${a.updated}`; let said = a.last_text;
    if (isCut(said)) { if (!ends.has(key)) readEnd(a.id, key); said = ends.get(key); }
    const q = questionIn(said);
    if (q) out.push({ id: a.id, kind: "reply", title: nameOf(a), project: a.project || null, reason: q.text, choices: q.choices, mission: false, since: a.updated });
  }
  return out.filter((n) => !gone.includes(stamp(n)));
}
function readEnd(id, key) {
  ends.set(key, "");
  api(`/session?id=${enc(id)}`).then((s) => { ends.set(key, (s.messages || []).filter((m) => m.role === "assistant" && m.text?.trim()).at(-1)?.text || ""); document.dispatchEvent(new Event("arqab:needs")); }, () => {});
}
export const needWords = (n) => `${n} need${n === 1 ? "s" : ""} you`;

// What the agents Arqab started wrote is in another answer, so that one is read too, now and then.
let asked = 0;
// Questions waved away in this browser before the server kept them: told to it once.
function handOver(p) {
  const old = waved(); if (!old.length || !Array.isArray(p.replies)) return;
  for (const n of p.replies) if (old.includes(stamp(n))) tell(n, null).catch(() => {});
  try { localStorage.removeItem(KEY); } catch { /* it was only a head start */ }
}
export const watchNeeds = () => pulse.on((p) => { if (p) handOver(p); if (p && Date.now() - asked > 30000) { asked = Date.now(); refresh().then(() => document.dispatchEvent(new Event("arqab:needs")), () => {}); } });

// ---------- the row ----------
const agentOf = (n) => (pulse.now?.agents || []).find((a) => a.id === n.id);
const jobOf = (n) => link.swarm?.missions?.find((m) => m.id === n.id);
export const needHref = (n) => (n.mission ? `#/agents/m/${enc(n.id)}` : `#/c/${enc(n.id)}`);
const goOn = (n) => `#/agents/new?goal=${enc(`Carry on with the chat “${n.title}”, which broke off. Chat id: ${n.id}.`)}${n.project ? `&project=${enc(n.project)}` : ""}`;
// Answering: one card, and a choice sends at once. An agent Arqab started has ended, so an answer is a follow-up. A chat in your own
// terminal gets it straight when it waits for one; otherwise an agent goes on from a copy of that chat (src/swarm.rs, carry). Where neither can be, the card says why and copies.
const drafts = new Map(), folder = (cwd) => String(cwd || "").split(/[\\/]/).filter(Boolean).pop() || "";
export function askHtml(n, alone = true) {
  const id = esc(n.id), a = !n.mission && agentOf(n), at = a && folder(a.cwd), job = n.mission && jobOf(n), some = n.choices?.length;
  const field = `<textarea class="field" rows="2" maxlength="3000" data-draft="${id}"></textarea>`, q = `<p class="need-q">${esc(n.reason).replace(/\n/g, "<br>")}</p>`;
  const kept = !n.mission && said(pulse.now, n)?.answer, way = n.mission || hears(n) ? null : wayOf(n.id);
  const wave = `<button class="ghost" type="button" data-n="wave" data-id="${id}" data-asked="${n.since}"${n.kind === "reply" ? "" : " hidden"}>No answer needed</button><a class="ghost" href="${needHref(n)}">Open</a>`;
  // Nobody can take it from here: say why, and copy.
  if (way?.can === false) return `${q}<p class="need-at">${esc(way?.why || "")} So answer in the terminal window called “${esc(a?.title || n.title)}”${at ? `, in the folder ${esc(at)}` : ""}.${isCut(n.reason) ? " The whole question stands there too." : ""}</p>${kept ? `<p class="need-kept">You chose: <b>${esc(kept)}</b>. Paste it there. <button class="link" type="button" data-n="undo" data-id="${id}" data-asked="${n.since}">Undo</button></p>` : ""}
    ${some ? `<p class="need-c">${n.choices.map((c) => `<button class="chip" type="button" data-id="${id}" data-n="keep" data-copy="${esc(c)}">Copy: ${esc(c)}</button>`).join("")}</p>` : ""}
    <details class="need-d"><summary>${some ? "Write another answer" : "Write the answer here and copy it"}</summary><div>${field.replace("<textarea", '<textarea aria-label="Your answer"')}<button class="btn" type="button" data-n="copy" data-id="${id}">Copy</button></div></details><p class="acts">${wave}</p>`;
  // Everywhere else a choice sends at once. Only who gets it differs, and that is said.
  const what = hears(n) ? "say" : n.mission ? "send" : "carry", any = way?.busy ? " data-anyway" : "";
  const who = what === "say" ? `<p class="need-at">This chat is waiting for you. What you choose goes straight into it.</p>` : what === "carry" ? wayHtml(n.id, way, alone ? undefined : "", n, alone) : `${alone || !job?.project ? `<p class="need-at">A new agent goes on, told what this one was asked and wrote.</p>` : ""}${job?.project ? mayHtml(n.id, true, "", job.mode, n, alone) : ""}`;
  return `${q}${kept ? `<p class="need-kept">Your last answer was: <b>${esc(kept)}</b>. Nobody works on it.</p>` : ""}${who}
    ${some ? `<p class="need-c">${n.choices.map((c) => `<button class="chip" type="button" data-n="${what}" data-id="${id}" data-text="${esc(c)}"${any}>${esc(c)}</button>`).join("")}</p>` : ""}
    <label class="lab need-l">${some ? "Or your own answer" : "Your answer"}${field}</label>
    <p class="acts"><button class="btn" type="button" data-n="${what}" data-id="${id}"${any}>${way?.busy ? "Start anyway" : "Send"}</button>${what === "say" ? `<a class="ghost" href="${needHref(n)}">Open</a>` : wave}</p>`;
}
// Half-written answers survive every redraw.
export function fillDrafts(root) { for (const t of root.querySelectorAll("[data-draft]")) if (drafts.has(t.dataset.draft) && t.value !== drafts.get(t.dataset.draft)) t.value = drafts.get(t.dataset.draft); }
export const needRow = () => el(`<li class="need"><a class="need-n"></a><p class="need-m meta"></p><div class="need-b"></div></li>`);
export function patchNeed(li, n, alone = true) {
  const a = !n.mission && agentOf(n), proj = projectOf(n), title = a ? nameOf(a) : n.title, id = esc(n.id), perm = a && permFor(a);
  li.dataset.kind = n.kind;
  li.style.setProperty("--th", threadVar(areaOf(n)));
  attr(li.querySelector(".need-n"), "href", needHref(n));
  text(li.querySelector(".need-n"), title);
  html(li.querySelector(".need-m"), [proj ? `<span>${gyrus(proj.slug, { lit: true, cls: "gy-s" }) || `<i class="thread"></i>`} ${esc(proj.name)}</span>` : "", n.since ? `<span>${ago(n.since)}</span>` : ""].join(""));
  const open = `<a class="ghost" href="${needHref(n)}">Open</a>`, stop = a ? `<button class="ghost" type="button" data-n="stop" data-id="${id}"${stopping(a) ? " disabled" : ""}>${stopping(a) ? "Stopping" : "Stop"}</button>` : "";
  const why = `<p class="need-w">${esc(n.reason)}</p>`, acts = (s) => `<p class="acts">${s}</p>`;
  const box = li.querySelector(".need-b"), held = box.contains(document.activeElement) && document.activeElement.matches("textarea"), at = held && [document.activeElement.selectionStart, document.activeElement.selectionEnd];
  html(box,
    n.kind === "approval" && perm ? `${permHtml(perm)}${acts(open + stop)}`
    : n.kind === "reply" || n.kind === "question" ? askHtml(n, alone)
    : n.kind === "approval" ? `${why}<p class="hint">Answer it in the window it runs in.</p>${acts(open + stop)}`
    : n.kind === "change" ? why + acts(`<a class="btn" href="${needHref(n)}">Read the change</a><button class="ghost" type="button" data-n="leave" data-id="${id}">Leave it out</button>`)
    : n.kind === "check" ? why + acts(`<a class="btn" href="${needHref(n)}">Open</a><button class="ghost" type="button" data-n="again" data-id="${id}">Try again</button><button class="ghost" type="button" data-n="accept" data-id="${id}">Use it anyway</button>`)
    : n.mission ? why + acts(`<button class="btn" type="button" data-n="again" data-id="${id}">Try again</button>${open}`)
    : wayOf(n.id)?.can === false ? why + acts(`<a class="btn" href="${esc(goOn(n))}">Start a new agent</a>${open}`)
    : why + wayHtml(n.id, wayOf(n.id), "An agent can go on from here. It knows this whole chat.", null, alone) + acts(`<button class="btn" type="button" data-n="carry" data-id="${id}" data-text="Go on from where you broke off."${wayOf(n.id)?.busy ? " data-anyway" : ""}>Go on</button>${open}`));
  fillDrafts(box); if (held && !box.contains(document.activeElement)) { const t = box.querySelector("textarea"); t?.focus({ preventScroll: true }); if (t && at) t.setSelectionRange(...at); }
}
// Answers a permission request. Nothing is allowed before all of it was on screen.
export function answer(button) {
  const id = +button.dataset.id, allow = button.dataset.allow === "1";
  if (allow && !readAll(button)) return;
  act(() => post("/control/decide", { id, allow }), allow ? "Allowed." : "Denied.");
}
export function wireNeeds(root) {
  root.addEventListener("input", (e) => { const id = e.target.dataset?.draft; if (!id) return; const was = needsChange(null, drafts.get(id)); drafts.set(id, e.target.value); if (needsChange(null, e.target.value) !== was) look(); });
  root.addEventListener("click", async (e) => {
    const yn = e.target.closest(".need [data-allow]"), b = e.target.closest("[data-n]");
    if (yn) return answer(yn);
    if (!b) return;
    const id = b.dataset.id, what = b.dataset.n, m = jobOf({ id }), title = m?.title || "It";
    const t = [...root.querySelectorAll("[data-draft]")].find((x) => x.dataset.draft === id && (x.closest(".need, .asks") || root).contains(b));
    const need = () => needsOf(pulse.now).find((n) => n.id === id && (!b.dataset.asked || n.since === +b.dataset.asked));
    if (what === "undo") return undoAnswer(id, +b.dataset.asked);
    if (what === "leave") return void leaveChange(id);
    if (what === "wave") {
      const n = need(); if (!n) return;
      const turn = newId();
      hidden.set(stamp(n), Date.now() + 10000); look();
      toast("No answer needed.", { action: "Undo", onAction: () => undoAnswer(n.id, n.since, turn) });
      try { await tell(n, null, undefined, { id: turn }); }
      catch (e) { if (taken.has(turn)) return; hidden.delete(stamp(n)); look(); toast(`Not saved. ${e.message}`, { error: true }); }
      return;
    }
    if (what === "may") { if (b.dataset.why) return toast(b.dataset.why, { ms: 7000 }); may.set(id, b.dataset.may); return look(); }
    if (what === "halt") return void act(() => post("/swarm/kill", { id }), "Undone. The agent is stopped.").then(look);
    // One way to answer, whoever takes it: into the chat that waits (say), to an agent that goes on from a copy of the chat (carry),
    // or to a new agent after one Arqab started (send). The question turns into your answer at once, on every page.
    if (["say", "carry", "send"].includes(what)) {
      const n = need(), words = b.dataset.text || t?.value.trim(), way = what === "carry" && ways.get(id), again = !!way?.already;
      if (!n) return;
      if (!words) { t?.focus(); return toast("Write your answer first."); }
      if (again && !(await confirmDialog({ title: "Start a second agent?", text: "An agent already goes on from this chat. This starts another one beside it.", yes: "Start a second one" }))) return;
      const turn = newId(), key = stamp(n), shown = b.closest?.(".need, .asks, [data-ask]")?.querySelector?.('[data-n="may"][aria-pressed="true"]')?.dataset.may, mode = shown || mayOf(id, what === "send" ? !!m?.project : way?.change, what === "send" ? m?.mode : "scout"); // what stood on the screen is what is sent
      const x = { id: n.id, since: n.since, answer: words, title: n.title, question: n.kind === "stuck" ? "" : n.reason, mission: !!n.mission, next: null, arrived: false, at: Date.now() / 1000, turn, pending: true, until: Infinity };
      const back = (msg) => { hidden.delete(key); fresh.delete(key); if (!b.dataset.text) drafts.set(id, words); stale(id); look(); toast(msg, { error: true, ms: 12000 }); };
      drafts.delete(id); dropped.delete(key); hidden.set(key, Infinity); fresh.set(key, x); look();
      try {
        let r;
        if (what === "say") { r = await tell(n, words, undefined, { id: turn }, { send: true }); if (!r?.arrived && !taken.has(turn)) return back("It did not arrive: the chat no longer waits. Choose again, and an agent goes on with your answer."); }
        else if (what === "carry") r = await tell({ ...n, reason: x.question }, words, undefined, { id: turn }, { carry: true, project: n.project, mode, again, ...("anyway" in b.dataset ? { anyway: true } : {}) });
        else {
          const full = (await api(`/swarm/mission?id=${enc(id)}`).catch(() => null)) || m, q = full && questionIn(full.result);
          if (!q) return back("This result is gone, so there is nothing to go on with.");
          if (taken.has(turn)) return;
          const next = (await post("/swarm/launch", followUp(full, q, words, mode))).missions?.[0]?.id;
          if (taken.has(turn)) return void (await post("/swarm/kill", { id: next }).catch(() => {}));
          // It works already; if this can't be noted, the page still knows it by its goal.
          r = await tell(n, words, next, { id: turn }).catch((e) => { toast(`An agent goes on, but your answer was not saved. ${e.message}`, { error: true }); return { next }; });
        }
        if (taken.has(turn)) return;
        may.delete(id); hidden.set(key, Date.now() + 10000); fresh.set(key, { ...x, next: r?.next || null, arrived: !!r?.arrived, pending: false, until: Date.now() + 20000 }); stale(id);
      } catch (e) { if (taken.has(turn)) return; return back(`Not sent. ${e.message}`); }
      look(); await refresh().catch(() => {}); return look();
    }
    // The page copies the words itself (data-copy); here the choice is kept, so every browser shows it.
    if (what === "keep") { const n = need(); return void (n && tell(n, b.dataset.copy).catch((e) => toast(`Copied, but your choice was not saved. ${e.message}`, { error: true }))); }
    if (what === "copy" && !t?.value.trim()) { t?.focus(); return toast("Write your answer first."); }
    if (what === "copy") {
      const n = need(), words = t.value.trim(), ok = await copyText(words), kept = n && await tell(n, words).then(() => true, () => false);
      return toast(!ok ? "Couldn't copy. Select the text by hand." : n && !kept ? "Copied, but your answer was not saved here." : "Copied. Paste it in that terminal window.", { error: !ok });
    }
    if (what === "stop") { const a = agentOf({ id }); if (a) stopIt(a); }
    else if (what === "again") act(() => post("/swarm/retry", { id }), `${title} is running again.`);
    else if (what === "accept") act(() => post("/swarm/accept", { id }), "Accepted. Whoever waited for it may start.");
  });
}
