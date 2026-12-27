// What the next step brings and what still lacks to the goal: counted from the deals, never written by hand. Everything here is invented.
import test from "node:test";
import assert from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } });
globalThis.location ??= { hash: "" };
document.getElementById ??= () => ({ addEventListener() {} }); globalThis.addEventListener ??= () => {};
const { dealShort, nextBrings, reachWords } = await import("../../ui/lib/money/worth.js");
const { sameJob } = await import("../../ui/lib/next.js");

const money = { goal: { mrr: 12000, currency: "EUR" }, mrr: { current: 2930 }, deals: [
  { id: "won", name: "62 bakeries", stage: "won", mrr: 1860, project: "crumbledesk" },
  { id: "guild", name: "Flourwhisk Guild, 40 bakeries at once", stage: "proposal", mrr: 1200, project: "crumbledesk" },
  { id: "second", name: "Tandemoose, second shop", stage: "call", mrr: 300, once: 7500, project: "tandemoose" },
  { id: "tea", name: "Kettlemoss Tea Rooms", stage: "contacted", mrr: 420, once: 6000 },
  { id: "pots", name: "Snailwick Pottery", stage: "lead", once: 6500 },
  { id: "gone", name: "Lost one", stage: "lost", mrr: 9000 }] };

test("the one line about the goal adds up the open deals that bring a monthly amount", () => {
  assert.equal(reachWords(money), "All 3 open deals won: €4,850, still €7,150 short.");
  const one = { ...money, deals: money.deals.slice(0, 2) };
  assert.equal(reachWords(one), "Flourwhisk Guild won: €4,130, still €7,870 short.");
  assert.equal(reachWords({ ...money, deals: [money.deals[0], money.deals[4]] }), "No open deal brings a monthly amount: €9,070 short.");
  assert.equal(reachWords({ ...money, goal: { mrr: 4000, currency: "EUR" } }), "All 3 open deals won: the goal is reached.");
  // Nothing to count from, or already there: nothing is said, never a zero.
  assert.equal(reachWords({ ...money, mrr: { current: null } }), ""); assert.equal(reachWords({ ...money, goal: {} }), ""); assert.equal(reachWords({ ...money, mrr: { current: 12000 } }), ""); assert.equal(reachWords(null), "");
});

test("a deal's name fits a sentence", () => {
  assert.equal(dealShort(money.deals[1]), "Flourwhisk Guild"); assert.equal(dealShort(money.deals[3]), "Kettlemoss Tea Rooms"); assert.equal(dealShort({ name: "" }), ""); assert.equal(dealShort(null), "");
});

test("a row says what its project's next step would bring, and only of that very step", () => {
  const all = [{ project: "crumbledesk", title: "Send the Flourwhisk Guild their group price", move: { deal: "guild" } }, { project: "tandemoose", title: "Call Odalie about the harbour shop", move: { deal: "second" } }, { project: "ploverbell", title: "Send a reminder", move: { deal: null } }];
  assert.equal(nextBrings("tandemoose", money, all), "€7,500 once + €300 a month if won");
  assert.equal(nextBrings("crumbledesk", money, all), "€1,200 a month if won");
  assert.equal(nextBrings("ploverbell", money, all), ""); assert.equal(nextBrings("nobody", money, all), ""); assert.equal(nextBrings("tandemoose", null, all), "");
  // Start shows a step from the project's own page: when that is another job than Money's, its worth is not claimed for it.
  assert.equal(nextBrings("tandemoose", money, all, "Call Odalie about the harbour shop", sameJob), "€7,500 once + €300 a month if won");
  assert.equal(nextBrings("crumbledesk", money, all, "Let a bakery copy last week's standing orders", sameJob), "");
});

test("where you left off says what happened since: you answered, and the agent that went on is on it or finished", async () => {
  const { sinceWords } = await import("../../ui/lib/needs.js");
  const a = { id: "claude:q1", since: 10, answer: "From today", title: "Winter hours", question: "From today?", mission: false, next: "m9", at: 20 };
  assert.equal(sinceWords("claude:q1", { now: 30, answers: [a], work: [{ id: "m9", state: "done", ended: 25 }] }), "You answered, the agent finished");
  assert.equal(sinceWords("claude:q1", { now: 30, answers: [a], work: [{ id: "m9", state: "running" }] }), "You answered, an agent is on it");
  assert.equal(sinceWords("claude:q1", { now: 30, answers: [{ ...a, next: null }] }), "You answered");
  assert.equal(sinceWords("claude:q1", { now: 30, answers: [{ ...a, answer: null, next: null }] }), "You said it needs no answer");
  assert.equal(sinceWords("claude:other", { now: 30, answers: [a] }), ""); assert.equal(sinceWords("claude:q1", null), "");
});

test("the undo question never says more than its buttons do: Close takes nothing back, in words", async () => {
  const { undoAsk, UNDO_CLOSED } = await import("../../ui/lib/needs.js");
  const q = undoAsk({ project: "Tandemoose", files: ["README.md"] });
  assert.equal(q.title, "Its change is in Tandemoose. Take that out too?");
  assert.equal(q.text, "README.md changed there. Both buttons take your answer back. Close takes nothing back.");
  assert.deepEqual(q.ways.map((w) => w.text), ["Keep the change", "Take it out too"]);
  assert.match(undoAsk({ project: "T", files: ["a", "b", "c", "d", "e", "f"] }).text, /^6 files changed there\./);
  assert.doesNotMatch(q.text, /either way/); assert.equal(UNDO_CLOSED, "Nothing was taken back. Your answer stands.");
});

test("an agent that goes on with your answer is named after it, never like the job it goes on from", async () => {
  const { followUp } = await import("../../ui/lib/question.js");
  const m = { id: "job-1", title: "Winter hours on the front page?", goal: "g", result: "From today, or every year?", mode: "scout" }, q = { text: "From today, or every year?", choices: [] };
  const f = followUp(m, q, "  From today. ");
  assert.equal(f.title, "Winter hours on the front page, with your answer: From today");
  assert.equal(followUp({ ...m, title: f.title }, q, "Every year from 1 November, and say so on the page too").title, "Winter hours on the front page, with your answer: Every year from 1 November, and say so o…");
});

test("a note becomes a job: the link carries its words and its project, and nothing else is believed", async () => {
  const { store } = await import("../../ui/lib/api.js");
  const { stepFrom } = await import("../../ui/views/money.js");
  store.projects = [{ slug: "tandemoose", name: "Tandemoose" }];
  assert.deepEqual(stepFrom(new URLSearchParams("add=step&title=Ask%20Odalie%20\n%20for%20photos&project=tandemoose&status=done"), {}), { title: "Ask Odalie for photos", project: "tandemoose" });
  assert.deepEqual(stepFrom(new URLSearchParams("add=step&project=somebody-else"), {}), {});
  assert.equal(stepFrom(new URLSearchParams(`title=${"x".repeat(900)}`), {}).title.length, 160);
});
