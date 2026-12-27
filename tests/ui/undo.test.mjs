// An Undo that can't be lost, answers that arrive, and what follows a yes. Invented data and a pretend server; no page, no file.
import test from "node:test"; import a from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } }); globalThis.location ??= { hash: "", href: "" };
const said = [], node = () => ({ addEventListener() {}, append() {}, remove() {}, isConnected: true, querySelector: () => null, set innerHTML(h) { said.push(h.replace(/<[^>]+>/g, " ").trim()); }, get firstElementChild() { return node(); }, parentNode: null });
document.getElementById ??= node; document.querySelectorAll ??= () => []; document.body ??= node();
const bus = new EventTarget(); globalThis.addEventListener = bus.addEventListener.bind(bus);
const box = new Map(); globalThis.localStorage = { getItem: (k) => box.get(k) ?? null, setItem: (k, v) => box.set(k, v), removeItem: (k) => box.delete(k) };
const L = "../../ui/lib/", { leftover, press } = await import(L + "save.js"), { ticker } = await import(L + "plan.js"), { lineup, saveTick } = await import(L + "next.js"), { readyFor } = await import(L + "money/ready.js"), { describe, plan, plainWeeks } = await import(L + "money/climb.js");
const { askHtml, answeredHtml } = await import(L + "needs.js"), { link } = await import(L + "agents/link.js"), { helpParts, mailOf } = await import(L + "help.js"), { logLine, tryAgain } = await import(L + "agents/mission.js"), { named, usual } = await import(L + "agents/launch.js");
const rest = (ms = 5) => new Promise((ok) => setTimeout(ok, ms)), kept = () => JSON.parse(box.get("arqab_unsent") || "[]");
// Every request waits until it is let go, so what was sent before an answer came is what is seen.
function slow() {
  const asked = [];
  globalThis.fetch = (url, o = {}) => new Promise((ok, no) => asked.push({ url, body: o.body && JSON.parse(o.body), id: o.headers["x-arqab-change"], undoes: o.headers["x-arqab-undoes"], keepalive: o.keepalive, answer: (v = {}, status = 200) => ok(new Response(JSON.stringify(v), { status, headers: { "Content-Type": "application/json" } })), fail: () => no(new Error("no line")) }));
  return asked;
}

test("an Undo is sent while the first press still waits for its answer, names it, and outlives the page", async () => {
  const asked = slow(), page = { id: "1", text: "- [ ] one" }, tells = [];
  const mark = ticker(page, { draw() {}, tell: (text, o) => tells.push({ text, ...o }), save: saveTick, reread: async () => [{ id: "1", text: "- [ ] one" }] });
  const done = mark(0, true); await rest(); a.equal(asked.length, 1); a.equal(tells[0].action, "Undo");
  const back = tells[0].onAction(); await rest();
  a.equal(asked.length, 2); a.equal(asked[1].undoes, asked[0].id); a.equal(asked[1].keepalive, true); a.equal(asked[1].body.done, false); a.equal(page.text, "- [ ] one");
  a.equal(kept().length, 2); asked[1].answer({ id: "1", text: "- [ ] one" }); asked[0].answer({ id: "1", text: "- [x] one" }); await Promise.all([done, back]);
  a.equal(page.text, "- [ ] one"); a.equal(kept().length, 0); a.equal(tells.length, 1); // answers that crossed don't tick it again
});
test("an Undo that could not be saved says so and can be pressed again", async () => {
  const asked = slow(), page = { id: "1", text: "- [ ] one" }, tells = [];
  const mark = ticker(page, { draw() {}, tell: (text, o) => tells.push({ text, ...o }), save: saveTick, reread: async () => { throw new Error("off"); } });
  const done = mark(0, true); await rest(); asked[0].answer({ id: "1", text: "- [x] one" }); await done;
  const back = tells[0].onAction(); await rest(); asked[1].fail(); await back;
  a.equal(page.text, "- [x] one"); a.match(tells.at(-1).text, /^Not undone\./); a.equal(tells.at(-1).action, "Try again");
});
test("leaving the page sends what still stood in line", async () => {
  const asked = slow(); let free; const before = new Promise((ok) => { free = ok; });
  const job = press("/money/deal", { id: "x" }, { after: before }); await rest(); a.equal(asked.length, 0);
  bus.dispatchEvent(new Event("pagehide")); await rest(); a.equal(asked.length, 1); asked[0].answer(); await job; free();
});
test("what the last page left behind is sent again with the same number, and said when it is old or fails", async () => {
  const asked = slow(), now = Date.now(), old = (o) => ({ id: "a".repeat(24), path: "/money/deal", body: { id: "x", stage: "call" }, undoes: "b".repeat(24), what: "Undo of “Won”", at: now - 5000, ...o });
  box.set("arqab_unsent", JSON.stringify([old()])); let job = leftover(now); await rest(); a.equal(asked[0].id, "a".repeat(24)); a.equal(asked[0].undoes, "b".repeat(24)); asked[0].answer(); await job; await rest(); a.equal(kept().length, 0); a.match(said.at(-1), /^Saved: Undo of “Won”/);
  box.set("arqab_unsent", JSON.stringify([old({ at: now - 3600e3 })])); await leftover(now); await rest(); a.equal(asked.length, 1); a.match(said.at(-1), /not confirmed as saved: Undo of “Won”/);
  box.set("arqab_unsent", JSON.stringify([old()])); job = leftover(now); await rest(); asked[1].fail(); await job; await rest(); a.match(said.at(-1), /^Not saved: Undo of “Won”/); a.equal(kept().length, 1); box.clear();
});

const N = { id: "claude:c1", kind: "reply", title: "Winter hours", reason: "From when?", choices: ["From today", "From November"], mission: false, since: 5 };
test("only a chat that waits right now gets the choice itself; every other one gets an agent that goes on from it", () => {
  link.control = { linked: true, away: true, waiting: ["claude:c1"] };
  const on = askHtml(N); a.match(on, /data-n="say"[^>]*data-text="From today">From today</); a.match(on, /goes straight into it/); a.doesNotMatch(on, /Copy|can’t send/);
  link.control = { linked: true, away: false, waiting: [] };
  const off = askHtml(N); a.match(off, /An agent goes on with this whole chat/); a.match(off, /data-n="carry"[^>]*data-text="From today"/); a.doesNotMatch(off, /data-n="say"|Copy/);
});
test("“It arrived” is said of an answer only when it did, and then there is no Undo", () => {
  const X = (o) => ({ id: "claude:c1", since: 5, title: "Winter hours", answer: "From today", ...o }), html = (o) => answeredHtml({ agents: [], answers: [X(o)] });
  a.match(html({ arrived: true }), /It arrived/); a.doesNotMatch(html({ arrived: true }), /data-n="undo"/); a.doesNotMatch(html({}), /It arrived/); a.match(html({}), /not sent/); a.match(html({ answer: null }), /data-n="undo"/);
});

test("after a yes the agreement and the invoice lead, before the plan; a payment waits for its day", () => {
  const D = "2026-12-26", M = (o) => ({ id: "m", title: "t", status: "todo", ...o }), plan1 = M({ id: "p" }), pages = [{ id: "1", text: "- [ ] Do it <!-- move:p -->" }];
  const agree = M({ id: "ag", collect: "agreement", due: "2026-12-27" }), pay = M({ id: "pay", collect: "payment", due: "2027-01-09" }), ids = (moves, day = D, p = pages) => lineup(p, { moves }, day).map((x) => x.move.id);
  a.deepEqual(ids([plan1, agree]), ["ag", "p"]); a.deepEqual(ids([pay, plan1]), ["p", "pay"]); a.deepEqual(ids([pay, plan1], D, []), ["p", "pay"]); a.deepEqual(ids([pay, plan1], "2027-01-09"), ["pay", "p"]); a.deepEqual(ids([M({ ...agree, status: "done" }), plan1]), ["p"]);
});
test("every job has text that is ready, with the amounts of its deal and never a gap", () => {
  const deal = { name: "Tandemoose, second shop", mrr: 300, once: 7500, due: "2026-12-29" };
  for (const job of [{ collect: "agreement", title: "x" }, { collect: "invoice", title: "x" }, { collect: "payment", title: "x" }, { title: "Call Odalie" }, { title: "Answer the tea rooms" }, { title: "Send the price" }, { title: "Tidy the shed", minutes: 90 }, {}]) for (const d of [deal, { name: "X" }, undefined]) {
    const t = readyFor(job, d, "EUR"); a.ok(t.length > 80); a.doesNotMatch(t, /NaN|undefined|null|Infinity/);
  }
  const t = readyFor({ collect: "agreement", title: "x" }, deal, "EUR"), parts = helpParts(t), at = parts.findIndex((p) => p.kind === "copy"); a.match(t, /€7,500 once, then €300 a month/); a.match(mailOf(parts, at).href, /^mailto:\?subject=Our%20agreement/);
});
test("the climb in words counts its weeks", () => {
  const m = { goal: { mrr: 12000, by: "2027-06-15" }, mrr: { current: 2930, history: [] } };
  for (const v of [m, { ...m, mrr: { current: null } }]) { const t = describe(plan(v, { w: 1000, h: 600, today: "2026-12-26" }), "EUR").join(" "); a.match(t, /a week for 24 weeks/); a.doesNotMatch(t, /NaN|undefined/); }
  a.equal(plainWeeks(NaN), "the time left"); a.equal(plainWeeks(undefined), "the time left"); a.equal(plainWeeks(0.2), "1 week");
});

test("another try carries what was wrong and the old answer", () => {
  const t = tryAgain({ title: "Prices", goal: "List them.", result: "r ".repeat(9000), project: "shop", mode: "scout" }, "They are per year"); a.match(t.goal, /They are per year/); a.match(t.goal, /List them\./); a.match(t.goal, /The wrong answer:/); a.ok(t.goal.length <= 8000); a.equal(t.project, "shop");
});
test("the log has no raw marks", () => { a.equal(logLine({ kind: "text", text: "## What did they ask?\nSee `price.md` for **it**" }).text, "What did they ask?\nSee price.md for it"); });
test("the time promise does not jump with every run", () => {
  const M = (s) => ({ state: "done", started: 100, ended: 100 + s }), few = [40, 50, 70, 90, 200].map(M); a.equal(usual(few), "Most of your agents so far took less than 10 minutes."); a.equal(usual([...few, M(400), M(500)]), usual(few)); a.equal(usual([...few, M(30), M(45)]), usual(few)); a.equal(usual([M(5)]), "");
});
test("a project is found by a word only it has", () => { const P = [{ slug: "a", name: "Tandemoose Shop" }, { slug: "b", name: "Harbour Shop" }]; a.equal(named("check the tandemoose site", P), "a"); a.equal(named("check the shop", P), ""); });
test("Money's fold counts only the empty answers inside it", async () => {
  const { blanks } = await import("../../ui/views/money.js");
  a.equal(blanks([{ answer: "" }, { answer: "yes" }, {}]), "2 answers still empty"); a.equal(blanks([{}]), "1 answer still empty"); a.equal(blanks([{ answer: "yes" }]), ""); a.equal(blanks([]), "");
});
test("a question whose answer arrived no longer needs you; one that is only kept still does", async () => {
  const { needsOf } = await import(L + "needs.js"), q = { ...N, kind: "question" }, p = (o) => ({ now: 10, agents: [], needs_you: [q], replies: [], answers: [{ id: q.id, since: q.since, answer: "From today", ...o }] });
  a.equal(needsOf(p({ arrived: true })).length, 0); a.equal(needsOf(p({})).length, 1);
});
