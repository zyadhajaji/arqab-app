// One fact, one source: what two pages say about the same thing comes from the same function. Everything here is invented.
import test from "node:test";
import assert from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } });
globalThis.location ??= { hash: "" };
document.getElementById ??= () => ({ addEventListener() {} }); globalThis.addEventListener ??= () => {};
const M = await import("../../ui/lib/agents/model.js");
const { working } = await import("../../ui/lib/brain/model.js");
const N = await import("../../ui/lib/needs.js");
const W = await import("../../ui/lib/money/worth.js");
const { store } = await import("../../ui/lib/api.js");
const { freeSpot } = await import("../../ui/lib/spot.js");
const L = await import("../../ui/lib/brain/layout.js");

const NOW = 1_800_000_000, A = (id, x) => ({ id, title: id, state: "working", project: "desk", kind: "chat", age: 5, updated: NOW - 5, started: NOW - 600, speed: 100, ...x });
const pulse = { now: NOW, needs_you: [], replies: [], answers: [{ id: "ask", since: NOW - 300, at: NOW - 60, answer: "From today", question: "When?", next: "m1" }], agents: [
  A("lead"), A("h1", { kind: "subagent", parent: "lead" }), A("h2", { kind: "subagent", parent: "lead", project: "elsewhere" }), A("h3", { kind: "subagent", parent: "lead", state: "done" }),
  A("ask", { project: "bikes", state: "waiting", age: 300, updated: NOW - 300, doing: { since: NOW - 300 } }), A("open", { project: "bikes", state: "waiting", age: 30, updated: NOW - 30 }),
] };

test("agents at work: the header, Projects, the Mind and a project count the same ones", () => {
  assert.deepEqual(M.jobsAtWork(pulse).map((j) => [j.id, j.kids]), [["lead", 2]]);
  assert.equal(M.jobsOn(pulse, "desk").length, 1);
  assert.equal(M.jobsOn(pulse, "elsewhere").length, 0, "a helper counts where its sender is");
  assert.equal(working(M.jobsAtWork(pulse)).get("p:desk").n, 1);
  assert.equal(M.crewOf(pulse, "desk").filter((g) => g.state === "working").length, 1);
});
test("helpers fold under the agent that sent them", () => {
  const [g, ...more] = M.crewOf(pulse, "desk");
  assert.equal(more.length, 0);
  assert.deepEqual([g.id, g.kids.map((k) => k.id), M.kidsWords(g)], ["lead", ["h1", "h2", "h3"], "3 helpers, 2 at work"]);
});
test("answered is answered everywhere", () => {
  N.needsOf(pulse);
  const by = Object.fromEntries(pulse.agents.map((a) => [a.id, M.stateOf(a)]));
  assert.deepEqual([by.ask, by.open], ["answered", "waiting"]);
  assert.deepEqual(M.crewOf(pulse, "bikes").map((g) => g.state), ["answered", "waiting"]);
  const f = M.families(pulse);
  assert.ok(!f.running.some((a) => a.id === "ask") && f.turn.some((a) => a.id === "ask"));
  // Taken back, the question is open again on every page.
  N.needsOf({ ...pulse, answers: [] });
  assert.equal(M.stateOf(pulse.agents[4]), "waiting");
});

const money = { goal: { currency: "EUR" }, deals: [
  { id: "second", stage: "won", mrr: 300, once: 7500, project: "bikes", stream: "builds" }, { id: "care", stage: "won", mrr: 650, project: "bikes", stream: "care" },
  { id: "guild", stage: "proposal", mrr: 1200, project: "desk", stream: "desk" }, { id: "tea", stage: "lead", once: 6000, mrr: 420, stream: "builds" },
], streams: [{ id: "builds", kind: "services" }, { id: "care", kind: "client" }, { id: "desk", kind: "product", project: "desk" }], moves: [{ id: "agree", deal: "second", stream: "builds" }] };
test("a deal's money has one wording, once first", () => {
  assert.equal(W.dealWorth(money.deals[0], "EUR"), "€7,500 once + €300 a month");
  assert.equal(W.dealBrings(money.deals[0], "EUR"), "€7,500 once + €300 a month");
  assert.equal(W.dealBrings(money.deals[2], "EUR"), "€1,200 a month if won");
  assert.equal(W.dealWorth({ mrr: null, once: null }, "EUR"), "");
});
test("the plan and a project's page say it in those words", async () => {
  const { factsFor } = await import("../../ui/views/plan.js");
  assert.match(factsFor(15, null, money.deals[0], money, "2027-01-01"), /€7,500 once \+ €300 a month/);
});
test("what a project brings", () => {
  assert.equal(W.projectBrings("bikes", money), "Brings €950 a month");
  assert.equal(W.projectBrings("desk", money), "€1,200 a month if won");
  assert.equal(W.projectBrings("nothing", money), "");
  assert.equal(W.projectBrings("nothing", null), "");
});
test("one colour per area: a project's own area comes before the kind of work", () => {
  store.projects = [{ slug: "bikes", category: "clients" }, { slug: "desk", category: "products" }];
  assert.equal(W.areaFor(money.deals[0], money), "clients");
  assert.equal(W.areaFor(money.moves[0], money), "clients");
  assert.equal(W.areaFor(money.deals[2], money), "products");
  assert.equal(W.areaFor(money.deals[3], money), "services");
  assert.equal(W.areaFor(money.streams[1], money), "clients");
  assert.equal(W.areaFor(null, money), "none");
});

test("a message stands where nothing can be pressed", () => {
  const at = (boxes) => freeSpot({ h: 48, low: 700, top: 60, boxes });
  assert.equal(at([]), 652);
  assert.equal(at([[640, 690]]), 60, "the bottom is taken: under the header");
  assert.equal(at([[640, 690], [70, 114]]), 586, "both are taken: the gap nearest to the bottom");
  assert.equal(at([[60, 700]]), null);
});
test("on a phone whose it is and how it stands both fit, on two lines when one is too short", () => {
  const one = L.note({ label: "Frost dates", kind: "fact", meta: "Desk, today" }, 170, L.NEWS), two = L.note({ label: "Frost dates", kind: "fact", meta: "The Gribbleplum garden planner, yesterday" }, 170, L.NEWS);
  assert.ok(!one.two && two.two);
  assert.equal(two.h - one.h, L.META);
});

test("a question of an agent that left the pulse still counts as waiting for you", async () => {
  const { gone } = await import("../../ui/lib/agents/list.js"), agents = [{ id: "claude:a", mission: "m1" }, { id: "claude:b" }];
  assert.equal(gone(agents, new Set(["m1", "claude:a", "claude:b"])), 0); assert.equal(gone(agents, new Set(["claude:b", "m2"])), 1); assert.equal(gone(undefined, new Set(["m2"])), 1);
});

test("an answer can be taken back also when the agent that went on has finished", async () => {
  const { toldCard } = await import("../../ui/lib/needs.js"), x = { id: "m1", mission: true, next: "m2", since: 5, answer: "Both" };
  assert.match(toldCard(x), /data-n="undo"/); assert.doesNotMatch(toldCard({ ...x, arrived: true }), /data-n="undo"/); assert.doesNotMatch(toldCard({ ...x, since: undefined }), /data-n="undo"/);
});

test("one list of what waits for you: questions and changes, in the header, on Home, the Map, a project and in the ask bar", async () => {
  const { link } = await import("../../ui/lib/agents/link.js"), { newestWork, agentGroups } = await import("../../ui/lib/brain/work.js"), { readFileSync } = await import("node:fs"), read = (f) => readFileSync(new URL(`../../${f}`, import.meta.url), "utf8");
  const swarm = { missions: [{ id: "b1", project: "bikes", title: "Winter hours", state: "done", change_waits: 1, ended: 9, result: "Done." }, { id: "b2", project: "desk", state: "done", change_waits: 0, taken_back: true, title: "Day 10", session: "claude:x", outcome: "Two drafts are ready.", result: "x", ended: 8 }, { id: "b3", change_in: "Desk" }, { id: "b4", change_in: "Desk", taken_back: true }] };
  const chg = { id: "b1", kind: "change", title: "Winter hours", project: "bikes", reason: "It changed a.md in a copy.", choices: [], mission: true, since: 9 }, ask = { id: "q", kind: "reply", title: "Q", reason: "Which?", choices: [], mission: true, since: 1 };
  link.swarm = swarm; const now = { ...pulse, answers: [], agents: [], needs_you: [], replies: [ask], changes: [chg] };
  assert.deepEqual(N.needsOf(now).map((n) => n.id), ["q", "b1"]); assert.equal(N.needsOf({ ...now, replies: [{ ...ask, id: "b1" }] }).length, 1); link.swarm = null;
  // Nobody counts changes beside it.
  for (const f of ["ui/app.js", "ui/views/today.js", "ui/views/brain.js", "ui/views/projects.js", "ui/lib/agents/list.js", "ui/lib/agents/wall.js"]) assert.doesNotMatch(read(f), /change_waits|changesOf/, f);
  assert.match(read("src/jarvis/own.rs"), /\["needs_you", "replies", "changes"\]/); assert.match(read("src/pulse.rs"), /totals\.needs_you \+= snap\.changes\.len\(\)/);
  // An answer you took back never hides that its change is still there.
  assert.deepEqual(["b1", "b2", "b3", "b4", undefined].map((id) => M.afterWords(id, swarm)), ["Its change waits for you", "You took your answer back", "Its change is in Desk", "You took your answer back. Its change is still in Desk", ""]);
  assert.equal(newestWork({ slug: "desk", missions: swarm.missions }).back, true);
  assert.match(agentGroups([{ id: "claude:x", title: "Day 10", updated_at: 8 }], swarm.missions)[0].out, /^You took your answer back\. It wrote: Two drafts/);
});
test("an Undo says what it did and no more", () => {
  assert.equal(N.undoneWords(null), "Undone. The question is open again.");
  assert.equal(N.undoneWords({ is: "out", project: "Desk" }), "Undone. Its change is out of Desk again.");
  assert.doesNotMatch(N.undoneWords({ is: "kept", project: "Desk" }), /Undone/); assert.match(N.undoneWords({ is: "kept", project: "Desk" }), /stays in Desk/);
});
test("a step in hand is said in the same words on Plan and Money", async () => {
  const { factsFor } = await import("../../ui/views/plan.js"), { onlyOrder } = await import("../../ui/lib/plan.js"), m = { status: "doing", due: "2027-01-03" };
  assert.equal(W.stepStands(m), "Doing it now"); assert.equal(W.stepStands({ status: "todo" }), "");
  assert.match(factsFor(60, m, null, money, "2027-01-01"), /Doing it now.*1 hour.*due/);
  // Ready is ready: no time, and nobody is doing it.
  const { readyOf } = await import("../../ui/lib/ready.js"), done = factsFor(60, m, null, money, "2027-01-01", "", readyOf({ title: "Send it", mail: true }, {})); assert.match(done, /The mail is written.*due/); assert.doesNotMatch(done, /Doing it now|hour/);
  assert.deepEqual(["First", "This week", "Then", "First, the guild"].map(onlyOrder), [true, true, true, false]);
});
test("where a step stands is one fact, by the cases the ask bar is held to", async () => {
  const { readFileSync } = await import("node:fs"), read = (f) => readFileSync(new URL(`../../${f}`, import.meta.url), "utf8"), { readyOf, tookWords } = await import("../../ui/lib/ready.js");
  for (const c of JSON.parse(read("tests/ui/ready-cases.json"))) { const r = readyOf({ title: c.title, mail: c.mail, collect: c.collect, project: c.project }, c.pulse); assert.deepEqual([r?.is || "", r?.href || null], [c.is, c.href], c.what); }
  for (const f of ["ui/views/today.js", "ui/lib/job.js", "ui/views/plan.js", "ui/views/money.js", "ui/views/projects.js"]) { assert.match(read(f), /stepReady\(/, f); assert.doesNotMatch(read(f), /readyMail\(|\} minutes`/, f); }
  assert.match(read("src/jarvis.rs"), /ready::of\(/); assert.deepEqual([60, 90, 40, null].map(tookWords), ["1 hour", "1.5 hours", "40 min", ""]);
});
test("after a yes the agreement and the invoice mail are written when their made text is whole, by the cases the ask bar is held to", async () => {
  const { readFileSync } = await import("node:fs"), read = (f) => readFileSync(new URL(`../../${f}`, import.meta.url), "utf8"), { readyOf, readyHtml, stepOf, madeFor } = await import("../../ui/lib/ready.js");
  const { lineup } = await import("../../ui/lib/next.js"), { readyMail } = await import("../../ui/lib/help.js"), cases = JSON.parse(read("tests/ui/made-cases.json"));
  for (const c of cases) {
    const x = lineup(c.pages, c.money, c.today)[0], r = readyOf(stepOf(x), {}), text = madeFor(x.move, x.from); assert.equal(r?.is || "", c.is, c.what);
    // What is called written is the very text the help shows, whole; and then no minutes stand beside it.
    if (c.is) { assert.ok(readyMail("send", text), c.what); assert.doesNotMatch(text, /\[[A-Z]/, c.what); assert.doesNotMatch(readyHtml(r, x.minutes), /min/, c.what); } else assert.match(readyHtml(r, x.minutes), /^<span>\d+ min<\/span>$/, c.what);
    // A page that builds the step by hand says the same, and a question about it still comes first.
    if (x.move) assert.equal(readyOf({ title: x.move.title, project: x.project, move: x.move, from: { pages: c.pages, money: c.money } }, {})?.is || "", c.is, c.what);
    if (c.is) assert.equal(readyOf(stepOf(x), { needs_you: [{ id: "q", kind: "question", title: x.title, reason: "Which one?" }] }).is, "asked", c.what);
  }
  const say = Object.fromEntries(cases.filter((c) => c.is).map((c) => { const x = lineup(c.pages, c.money, c.today)[0]; return [c.is, readyOf(stepOf(x), {}).words]; }));
  assert.deepEqual(say, { agreement: "The agreement is written", invoice: "The invoice mail is written" });
  // Text under the plan's own line leads, and without the plan and Money nothing is claimed.
  const c = cases[0], x = lineup(c.pages, c.money, c.today)[0]; assert.equal(readyOf({ ...stepOf(x), help: "Ask her first." }, {}), null); assert.equal(readyOf({ title: x.title, move: x.move }, {}), null);
  for (const f of ["ui/views/today.js", "ui/lib/job.js", "ui/views/plan.js"]) assert.match(read(f), /move: mv, from: \{ pages/, f);
  assert.match(read("src/plan.rs"), /made-cases\.json/); assert.match(read("src/jarvis.rs"), /Is::Agreement => " The agreement is written/);
});
test("a question whose answer changes a file says so, and what an agent may do is explained once", async () => {
  const { needsChange } = await import("../../ui/lib/question.js"), q = (title, reason) => needsChange({ title, reason });
  assert.equal(q("Winter hours on the front page", "Show the winter hours from today, or from 1 November every year?"), true);
  assert.equal(q("Fix the footer on my site", "Which colour?"), true);
  for (const [t, r] of [["Which mail goes out on day 10?", "Which one should go to the bakeries on trial?"], ["Remind people the evening before a walk", "Do you want to read the text first?"], ["Offer for the site", "Shall I show you the page first?"]]) assert.equal(q(t, r), false, t);
  assert.equal(needsChange(null, "Yes, and fix the footer"), true);
  const n = (id) => ({ id, kind: "reply", title: "Winter hours on the front page", reason: "Show them from today?", choices: [], mission: false, since: 1 });
  N.setWay("w1", { can: true, change: true }); N.setWay("w2", { can: true, change: false, why_not: "Not under git." });
  const list = [n("w1"), n("w2")], once = N.mayOnce(list), row = N.askHtml(list[0], false);
  assert.match(once, /Only look[\s\S]*May change files/); assert.equal(N.mayOnce(list.slice(1)), "");
  assert.doesNotMatch(row, /reads files|last commit/); assert.match(N.askHtml(list[0]), /last commit/);
  assert.match(row, /aria-pressed="true">May change files/); assert.match(row, /means a file changes, so this is set/);
  const no = N.askHtml(list[1], false); assert.match(no, /aria-pressed="true">Only look/); assert.match(no, /that can’t be here: Not under git/);
});
test("the day of a job is worded once", async () => {
  const { dueText } = await import("../../ui/lib/money/format.js"), { dueWords } = await import("../../ui/lib/brain/slips.js"), { factsFor } = await import("../../ui/views/plan.js"), T = "2026-12-27";
  for (const [d, w] of [["2026-12-28", "due tomorrow"], ["2026-12-25", "was due 25 Dec"], ["2026-12-30", "due 30 Dec"]]) { assert.equal(dueText(d, T), w); assert.equal(dueWords(d, T).toLowerCase(), w.toLowerCase()); assert.ok(factsFor(null, { due: d }, null, money, T).includes(`>${w}<`)); }
});
