// A question an agent ended with, the answer to it, Back, and a project's finished steps. Invented data, a pretend server, no page.
import test from "node:test"; import a from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } }); globalThis.location ??= { hash: "#/brain", href: "http://x/#/brain" };
document.getElementById ??= () => ({ addEventListener() {} });
const bus = new EventTarget(); globalThis.addEventListener = bus.addEventListener.bind(bus);
const box = new Map(); globalThis.localStorage = { getItem: (k) => box.get(k) ?? null, setItem: (k, v) => box.set(k, v) };
const L = "../../ui/lib/", { answered, followUp, MAX_GOAL, noTitle, questionIn } = await import(L + "question.js"), { answeredHtml, askHtml, needsOf, setWay, toldHtml } = await import(L + "needs.js"), { asks, doing } = await import(L + "agents/model.js"), { SHOW, fold, pick } = await import(L + "agents/list.js"), { checkedWord } = await import(L + "agents/swarms.js"), { finished, nextInPlan, sameJob, stepsLeft } = await import(L + "next.js");
const NOW = 1_800_000_000;

test("only what is asked last is a question, whole, with its choices", () => {
  a.deepEqual(questionIn("Done, it is in notes.md.\n\nWhich day should it name?\n\n- Tuesday 22\n- **Wednesday** 23"), { text: "Which day should it name?", choices: ["Tuesday 22", "Wednesday 23"] });
  a.equal(questionIn("It is ready. Do you want to\nread it first?").text, "It is ready. Do you want to read it first?");
  a.deepEqual(questionIn("Two things:\n\n1. Which day?\n2. Which shop?"), { text: "Two things:\n1. Which day?\n2. Which shop?", choices: [] });
  for (const no of ["All done.", "Why? Because it broke.", "Is it safe?\n\nYes, I checked it.", "", null, "```\nreally?\n```"]) a.equal(questionIn(no), null);
});
const M = (o) => ({ id: "job-1", title: "Write the notice", goal: "Write a notice.", project: "crumble", role: "writer", mode: "scout", model: "sonnet", state: "done", ended: NOW - 300, result: "## Write the notice\n\nReady.\n\nWhich day?\n- Monday\n- Tuesday", ...o });
const P = (agents = [], needs_you = []) => ({ now: NOW, agents, needs_you });
test("a finished agent that asks needs you, until it is answered or waved away", () => {
  const p = P([{ id: "s1", mission: "job-1", kind: "chat", state: "done" }]), one = needsOf(p, { missions: [M()] });
  a.deepEqual(one.map((n) => [n.kind, n.id, n.reason, n.choices.length]), [["reply", "job-1", "Which day?", 2]]); a.deepEqual([...asks], ["job-1", "s1"]);
  const f = followUp(M(), questionIn(M().result), "Monday"); a.equal(needsOf(p, { missions: [M(), { ...M({ id: "job-2", state: "running" }), goal: f.goal, result: null }] }).length, 0);
  a.equal(needsOf(p, { missions: [M({ ended: NOW - 90000 })] }).length, 0); a.equal(needsOf(p, { missions: [M({ checking: "review" })] }).length, 0);
  a.equal(needsOf(P([], [{ id: "job-1", kind: "check", title: "x", reason: "failed", mission: true }]), { missions: [M()] }).length, 1); // once, not twice
  box.set("arqab_no_answer", JSON.stringify([`job-1@${NOW - 300}`])); a.equal(needsOf(p, { missions: [M()] }).length, 0); box.clear();
});
test("a chat in your own terminal that ended with a question counts too, a helper and an old one do not", () => {
  const C = (o) => ({ id: "c1", kind: "chat", title: "Reminder mails", cwd: "D:/shop/mails", state: "your_turn", age: 60, updated: NOW - 60, last_text: "The text is ready. Send it now?", ...o });
  a.equal(needsOf(P([C()]), null)[0].reason, "The text is ready. Send it now?");
  for (const o of [{ age: 8000 }, { kind: "subagent" }, { last_text: "All done." }, { state: "working" }]) a.equal(needsOf(P([C(o)]), null).length, 0);
});
test("the follow-up keeps project, role and rights, and carries the answer, the question and the result", () => {
  const f = followUp(M(), questionIn(M().result), "  Monday, please ");
  a.deepEqual([f.project, f.role, f.mode, f.model], ["crumble", "writer", "scout", "sonnet"]); for (const has of ["Monday, please", "Which day?", "- Tuesday", "Write a notice.", "Ready."]) a.ok(f.goal.includes(has), has);
  a.equal(answered("job-1", [{ goal: f.goal }]), true); a.equal(answered("job-1", [{ goal: "job-1" }]), false);
  const big = followUp(M({ goal: "g ".repeat(5000), result: `${"r ".repeat(9000)}Which day?` }), { text: "Which day?", choices: [] }, "x".repeat(3000)); a.ok(big.goal.length <= MAX_GOAL); a.match(big.goal, /Which day\?$/); a.ok(big.title.length <= 120);
});
test("the card promises only what it can do", () => {
  const mine = askHtml({ id: "c1", kind: "question", title: "Winter hours", reason: "From today, or from November?", mission: false }), its = askHtml({ id: "job-1", kind: "reply", title: "Notice", reason: "Which day?", choices: ["Monday"], mission: true });
  a.match(mine, /An agent goes on with this whole chat; your terminal stays as it is/); a.match(mine, /reads files and changes none/); a.match(mine, /data-n="carry"/); a.doesNotMatch(mine, /data-n="send"|Copy/);
  const pickable = askHtml({ id: "c1", kind: "question", title: "Winter hours", reason: "Which?", choices: ["From today"], mission: false }); a.match(pickable, /data-n="carry"[^>]*data-text="From today"/); // one tap answers it
  a.ok(pickable.indexOf("An agent goes on") < pickable.indexOf('data-n="carry"'), "said before the tap");
  a.match(its, /data-n="send"/); a.match(its, /new agent/); a.match(its, /data-n="send"[^>]*data-text="Monday"/); a.doesNotMatch(its, /data-n="pick"/); a.doesNotMatch(its, /terminal/);
});
test("a button that only copies says so, and what can't be sent is said before it", () => {
  setWay("c1", { can: false, why: "Its folder is not there any more." });
  const h = askHtml({ id: "c1", kind: "question", title: "Winter hours", reason: "Which?", choices: ["From today"], mission: false, since: 1 });
  a.match(h, />Copy: From today</); a.ok(h.includes("folder is not there") && h.indexOf("folder is not there") < h.indexOf("data-copy")); a.doesNotMatch(h, /data-n="carry"/); a.match(h, /window called “Winter hours”/); a.match(h, /data-n="keep"/);
  const its = askHtml({ id: "job-1", kind: "reply", title: "Notice", reason: "Which day?", choices: ["Monday"], mission: true, since: 1 }); a.doesNotMatch(its, /Copy/); a.ok(its.indexOf("A new agent goes on") < its.indexOf('data-n="send"'));
});
test("a chat that still works is said before the tap, and only then is the tap sent as “anyway”", () => {
  const n = { id: "c9", kind: "question", title: "Hours", reason: "Which?", choices: ["Now"], mission: false, since: 1 };
  setWay("c9", { can: true, busy: true }); const h = askHtml(n); a.match(h, /still working[\s\S]*Two would then work in one folder/); a.ok(h.indexOf("still working") < h.indexOf('data-n="carry"')); a.match(h, /data-text="Now" data-anyway/); a.match(h, />Start anyway</);
  setWay("c9", { can: true, busy: false }); a.doesNotMatch(askHtml(n), /data-anyway|still working/);
});
test("carried on: it leaves every count, says what happened, and leads to the agent", () => {
  const need = { id: "c1", kind: "question", title: "Hours", reason: "Which?", choices: [], mission: false, since: 7 }, x = { id: "c1", since: 7, at: NOW, title: "Hours", question: "Which?", answer: "Now", mission: false, next: "job-9" };
  const p = { ...P([{ id: "c1", kind: "chat", state: "waiting", updated: NOW - 9 }], [need]), replies: [], answers: [] };
  a.equal(needsOf(p, null).length, 1); a.equal(toldHtml(p, "c1"), "");
  const q = { ...p, answers: [x] }; a.equal(needsOf(q, null).length, 0);
  for (const h of [toldHtml(q, "c1"), answeredHtml(q)]) { a.match(h, /Now/); a.match(h, /An agent goes on with it/); a.match(h, /#\/agents\/m\/job-9/); a.match(h, /data-n="undo"/); }
  a.equal(needsOf({ ...q, answers: [{ ...x, next: null }] }, null).length, 1); // undone, or its agent stopped: open again
  const later = (o) => toldHtml({ ...q, answers: [{ ...x, ...o }], agents: [{ id: "c1", updated: NOW + 60 }] }, "c1"); a.match(later({}), /job-9/); a.equal(later({ next: null, arrived: true }), ""); // it took the answer itself and went on
});
test("the server says what still needs an answer, and what was answered can be undone", () => {
  const n = { id: "job-1", kind: "reply", title: "Notice", reason: "Which day?", choices: [], mission: true, since: 5 }, base = { ...P([M()].slice(1)), replies: [n], answers: [] };
  a.equal(needsOf(base, { missions: [M()] }).length, 1); a.equal(answeredHtml(base), "");
  const waved = { ...base, replies: [], answers: [{ id: "job-1", since: 5, title: "Notice", answer: null, mission: true, next: null }] };
  a.equal(needsOf(waved, { missions: [M()] }).length, 0); // the server's word, not a second guess made here
  a.match(answeredHtml(waved), /No answer needed[\s\S]*data-n="undo" data-id="job-1" data-asked="5"/);
  a.match(answeredHtml({ ...waved, answers: [{ ...waved.answers[0], answer: "Mon<day>", next: "job-2" }] }), /You answered: <b>Mon&lt;day&gt;[\s\S]*#\/agents\/m\/job-2/);
  const chat = { id: "c1", since: 7, title: "Hours", answer: "Yes", mission: false, next: null }; a.equal(answeredHtml({ ...base, replies: [{ ...n, id: "c1", since: 7 }], answers: [chat] }), ""); // its card shows it
  a.doesNotMatch(answeredHtml({ ...base, replies: [], answers: [chat] }), /undo/); // that chat has gone on: nothing left to take back
});
test("Stop always has a way, and says what it will do", async () => {
  const { stopWords } = await import(L + "stop.js"); a.match(stopWords(false).yes, /Turn on and ask it/); a.match(stopWords(false).more, /Claude Code’s settings/);
  for (const on of [true, false]) { a.match(stopWords(on).text, /can’t stop this chat/); a.match(stopWords(on).text, /press Esc in its own window/); } // never a stop it can't keep
  const { stopWay } = await import(L + "agents/model.js"); a.equal(stopWay({ mission: "a", kind: "subagent" }, true), null); // a mission's helper hears no hook
});
test("finished and waiting for you are never the same thing", () => {
  const agents = [{ id: "s1", mission: "job-1", kind: "chat", title: "Notice", state: "done", updated: 2 }, { id: "s2", kind: "chat", title: "Else", state: "done", updated: 1 }]; needsOf(P(agents), { missions: [M()] });
  a.equal(doing(agents[0], "done"), "Waiting for your reply"); a.equal(doing(agents[1], "done"), "Finished");
  a.deepEqual(pick(agents, null, { show: "done" }, NOW).map((x) => x.id), ["s2"]); a.equal(SHOW.done[1](agents[0], "done"), false); a.equal(SHOW.all[1](agents[0], "done"), true); needsOf(P(), null); a.equal(asks.size, 0);
  a.equal(checkedWord({ check: { quotes: { ok: 2 } } }), "The quotes are in the files"); a.equal(checkedWord({ check: { quotes: { ok: 1 }, runs: [{ ok: true }] } }), "Its tests pass and the quote is in the files"); a.equal(checkedWord({ check: {} }), "Its check passed");
});
test("a result does not begin with its own title", () => {
  a.equal(noTitle("## Write the notice\n\nReady.", "Write the notice"), "Ready."); a.equal(noTitle("Write the notice The notice is ready", "Write the notice"), "The notice is ready");
  a.equal(noTitle("Write the notice before noon.", "Write the notice"), "Write the notice before noon."); a.equal(noTitle("## Findings\nTwo.", "Write the notice"), "## Findings\nTwo.");
});
test("helpers fold under who sent them, with one line for a sender that is elsewhere", () => {
  const A = (id, parent) => ({ id, parent }), all = [A("top"), A("k1", "top"), A("k2", "k1"), A("x1", "away"), A("x2", "away"), A("lone", "gone")], by = new Map([...all, { id: "away", title: "At work" }].map((x) => [x.id, x])), g = fold(all, by);
  a.deepEqual(g.map((x) => [x.a?.id || `of ${x.of.id}`, x.kids.map((k) => k.id)]), [["top", ["k1", "k2"]], ["lone", []], ["of away", ["x1", "x2"]]]);
});

const PLAN = { id: "1", text: "- [x] **Send the Guild their group price.** <!-- move:guild -->\n- [ ] Write the day-10 mail" };
test("a finished job moves a project's next step on", async () => {
  const CLOSED = { closed: [{ id: "guild", title: "Send the Flourwhisk Guild their group price", state: "done", project: "crumble", at: NOW }, { id: "old", title: "Ring the Guild", state: "skipped", project: "crumble", at: NOW }] };
  const MONEY = { moves: [{ id: "guild", title: "Send the Flourwhisk Guild their group price", status: "done", project: "crumble", done_at: NOW }, { id: "mail", title: "Write the mail", status: "todo" }] };
  globalThis.fetch = async (url) => { const v = /plan/.test(url) ? [PLAN] : /closed/.test(url) ? CLOSED : MONEY; return { ok: true, status: 200, headers: { get: () => "application/json" }, json: async () => v, text: async () => JSON.stringify(v) }; };
  const done = await finished(), steps = ["Send the Flourwhisk Guild a group price for 40 shops.", "Write the day-10 mail for bakeries.", "Anything <!-- move:guild -->", "Send the Guild an invoice", "Send the Flourwhisk Guild their group price", "Ring them <!-- move:old -->"];
  a.deepEqual(stepsLeft(steps, done, "crumble").map((s) => s.done), [false, false, true, false, true]); // by its note, or the very same words; words that are only alike never close a step
  a.equal(stepsLeft(["Send the Flourwhisk Guild their group price"], done, "other")[0].done, false); // another project's job says nothing here
  a.equal(stepsLeft(steps, done, "crumble", "2199-01-01")[4].done, false); // the page was written after it, so it means a new one
  a.equal(sameJob("Copy last week's standing orders", "Agent: Let a bakery copy last week's standing orders."), true); a.equal(sameJob("Copy orders", "Copy orders"), false); a.equal(sameJob("Check the bank holidays", "Copy last week's orders"), false);
  a.equal(nextInPlan([PLAN]).title, "Write the day-10 mail"); globalThis.fetch = async () => { throw new Error("off"); }; a.equal((await finished()).length, 0);
});

test("Back closes the panel first and leaves the page after; a link inside is a new page", async () => {
  const stack = [{ state: null, hash: "#/brain" }]; const now = () => stack.at(-1);
  Object.defineProperty(globalThis, "location", { configurable: true, value: { get hash() { return now().hash; }, get href() { return `http://x/${now().hash}`; } } });
  globalThis.history = { get state() { return now().state; }, pushState: (state, _, h) => stack.push({ state, hash: h ?? now().hash }), replaceState: (state, _, h) => { stack[stack.length - 1] = { state, hash: h ?? now().hash }; }, back: () => { stack.pop(); bus.dispatchEvent(new Event("popstate")); } };
  const { layer, onlyClosed, unlayer } = await import(L + "back.js"); let closed = 0;
  layer("#/brain", () => closed++); history.replaceState(history.state, "", "#/brain?project=a"); a.equal(stack.length, 2);
  history.back(); a.deepEqual([closed, stack.length, location.hash], [1, 1, "#/brain"]); a.equal(onlyClosed("http://x/#/brain"), true); // the page stays, nothing is drawn again
  layer("#/brain", () => closed++); a.equal(unlayer(), true); a.deepEqual([closed, stack.length], [2, 1]); a.equal(unlayer(), false); // the Close button leaves no dead step
  stack[0] = { state: null, hash: "#/brain?project=a" }; layer("#/brain", () => closed++); a.deepEqual(stack.map((x) => x.hash), ["#/brain", "#/brain"]); // opened from a link: the page is put under it
  stack.push({ state: null, hash: "#/p/a" }); bus.dispatchEvent(new Event("popstate")); a.equal(closed, 2); a.equal(unlayer(), false);
});
test("what came out is worked out in one place, and every page shows that line as it is", async () => {
  const { readFileSync } = await import("node:fs"), read = (f) => readFileSync(new URL(`../../${f}`, import.meta.url), "utf8");
  for (const f of ["ui/views/library.js", "ui/lib/brain/work.js", "ui/lib/needs.js"]) { a.match(read(f), /\.outcome/, f); a.doesNotMatch(read(f), /function (?:outcomeOf|cameOut)/, f); }
  for (const f of ["src/swarm.rs", "src/web.rs", "src/jarvis/own.rs"]) a.match(read(f), /outcome::line\(/, f);
});
