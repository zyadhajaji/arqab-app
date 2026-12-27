// One way to answer, everywhere; what a chat remembers; and what an agent may do. Invented data, a pretend server and page.
import test from "node:test"; import a from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: null, activeElement: null }); globalThis.location ??= { hash: "", href: "" };
const node = () => ({ addEventListener() {}, append() {}, remove() {}, isConnected: true, querySelector: () => null, querySelectorAll: () => [], set innerHTML(h) {}, get firstElementChild() { return node(); }, parentNode: null });
document.getElementById ??= node; document.querySelectorAll ??= () => []; document.body ??= node(); globalThis.addEventListener ??= () => {};
const box = new Map(); globalThis.localStorage = { getItem: (k) => box.get(k) ?? null, setItem: (k, v) => box.set(k, v), removeItem: (k) => box.delete(k) };
const L = "../../ui/lib/", { answeredHtml, askHtml, grownHtml, grownOf, mayOf, needsOf, setWay, toldHtml, wayOf, wireNeeds } = await import(L + "needs.js"), { link } = await import(L + "agents/link.js"), { pulse } = await import(L + "pulse.js"), { beforeQuestion } = await import(L + "question.js");
const rest = (ms = 8) => new Promise((ok) => setTimeout(ok, ms)), NOW = Math.floor(Date.now() / 1000);
let asked = [], reply = () => ({});
globalThis.fetch = async (url, o = {}) => { const path = String(url).replace(/^.*\/api/, ""), body = o.body ? JSON.parse(o.body) : null; if (body) asked.push({ path, body }); const r = await reply(path, body); return new Response(JSON.stringify(r?.error ? { error: r.error } : r || {}), { status: r?.status || 200, headers: { "Content-Type": "application/json" } }); };
// A page that only knows how to be pressed.
const press = (() => { const on = {}; wireNeeds({ addEventListener: (k, f) => { on[k] = f; }, querySelectorAll: () => [], contains: () => true }); return (data) => { const b = { dataset: data, closest: (s) => (s === "[data-n]" ? b : null) }; return on.click({ target: b }); }; })();
const job = { id: "job-1", title: "Which mail?", goal: "Draft it.", project: "crumble", mode: "scout", model: "sonnet", state: "done", ended: NOW - 60, result: "Two drafts.\n\nWhich one goes out?\n\n- The first\n- The second" };
const ask = (o) => ({ id: "claude:c1", kind: "question", title: "Hours", reason: "From when?", choices: ["From today"], mission: false, project: "shop", since: 5, ...o });
const world = (needs_you, replies = [], answers = []) => { pulse.now = { now: NOW, agents: [], needs_you, replies, answers }; asked = []; };

test("a choice sends at once, to an agent's question as to a chat's, and the question is your answer before the server has spoken", async () => {
  link.swarm = { missions: [job] };
  const its = ask({ id: "job-1", kind: "reply", title: job.title, reason: "Which one goes out?", choices: ["The first", "The second"], mission: true });
  world([], [its]); a.match(askHtml(its), /data-n="send"[^>]*data-text="The first"/);
  let free; const wait = new Promise((ok) => { free = ok; });
  reply = async (p, b) => { if (p.startsWith("/swarm/mission")) return job; if (p === "/swarm/launch") { await wait; return { missions: [{ id: "job-2" }] }; } return p === "/swarm" ? link.swarm : b ? { ...b, arrived: false } : {}; };
  const done = press({ n: "send", id: "job-1", text: "The first" });
  a.equal(needsOf(pulse.now).length, 0); a.match(toldHtml(pulse.now, "job-1"), /You answered: <b>The first<\/b>/); a.match(answeredHtml(pulse.now), /You answered: <b>The first/);
  free(); await done;
  const [go, note] = asked; a.equal(go.path, "/swarm/launch"); a.match(go.body.goal, /this is my answer:\n\nThe first/); a.equal(go.body.mode, "scout"); a.equal(note.path, "/needs/answer"); a.equal(note.body.next, "job-2");
  a.match(toldHtml(pulse.now, "job-1"), /#\/agents\/m\/job-2/); a.match(toldHtml(pulse.now, "job-1"), /data-n="undo"/);
  // Undo opens it again everywhere, at once.
  press({ n: "undo", id: "job-1", asked: "5" }); a.equal(needsOf(pulse.now).length, 1); a.equal(toldHtml(pulse.now, "job-1"), ""); await rest();
});
test("what was not sent is a question again", async () => {
  setWay("claude:c1", { can: true, busy: false, change: true }); world([ask()]);
  reply = (p) => (p === "/needs/answer" ? { status: 409, error: "Its folder is gone." } : {});
  const done = press({ n: "carry", id: "claude:c1", text: "From today" }); a.equal(needsOf(pulse.now).length, 0); await done;
  a.equal(needsOf(pulse.now).length, 1); a.equal(toldHtml(pulse.now, "claude:c1"), "");
});
test("an agent only looks until you say otherwise, and changing files is offered only where it can be", async () => {
  setWay("claude:c1", { can: true, busy: false, change: true }); world([ask()]); reply = (p, b) => (b ? { next: "job-3" } : {});
  a.match(askHtml(ask()), /aria-pressed="true">Only look/); a.match(askHtml(ask()), /reads files and changes none/); a.equal(mayOf("claude:c1", true), "scout");
  await press({ n: "may", id: "claude:c1", may: "builder" }); a.match(askHtml(ask()), /aria-pressed="true">May change files/); a.match(askHtml(ask()), /copy made from your last commit/);
  await press({ n: "carry", id: "claude:c1", text: "From today" }); a.equal(asked[0].body.mode, "builder"); a.equal(asked[0].body.again, false); a.equal(mayOf("claude:c1", true), "scout"); // for this one only
  setWay("claude:c2", { can: true, busy: true, change: false, why_not: "Not while this chat is still working in that folder." }); await press({ n: "may", id: "claude:c2", may: "builder", why: "x" });
  const h = askHtml(ask({ id: "claude:c2" })); a.match(h, /aria-disabled="true" data-why="Not while this chat is still working/); a.match(h, /aria-pressed="true">Only look/); a.equal(mayOf("claude:c2", false), "scout");
});
test("a chat keeps what grew from it, with how it ended, from its record", () => {
  link.swarm = { missions: [] };
  const G = (o) => ({ chat: "claude:c4", mission: "job-7", words: "Now the <footer>", question: "", at: NOW - 9 * 86400, state: "done", outcome: "The footer is written.", secs: 32, tokens: 2640, changes: false, undone: false, ...o });
  setWay("claude:c4", { can: true, already: "job-7", grown: [G()] }); const h = grownHtml(grownOf({ answers: [], agents: [] }, "claude:c4"));
  a.match(h, /Carried on: <b>Now the &lt;footer&gt;/); a.match(h, /It finished in 32s\./); a.match(h, /The footer is written/); a.match(h, /#\/agents\/m\/job-7/);
  a.doesNotMatch(grownHtml([G({ secs: null })]), / in /); a.match(grownHtml([G({ state: "running", outcome: "" })]), /An agent goes on with it/); a.equal(grownHtml([]), "");
  a.match(askHtml(ask({ id: "claude:c4" })), /An agent already goes on from this chat/); a.equal(wayOf("claude:c4").already, "job-7");
});
test("a result does not repeat the question that stands above it", () => {
  a.equal(beforeQuestion(job.result), "Two drafts."); a.equal(beforeQuestion("Which day?\n- Monday\n- Tuesday"), "Which day?\n- Monday\n- Tuesday"); a.equal(beforeQuestion("All done."), "All done.");
});
