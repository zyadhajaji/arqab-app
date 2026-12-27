// One next step, the same words in every place, before a win, after it and after its undo. src/plan.rs holds the ask bar to the same cases.
import { readFileSync } from "node:fs";
import { test } from "node:test";
import a from "node:assert/strict";
import { dealNext, lineup, nextForMoney, projectSteps } from "../../ui/lib/next.js";
import { helpParts, mailOf, fillIn } from "../../ui/lib/help.js";
import { readyFor } from "../../ui/lib/money/ready.js";
const cases = JSON.parse(readFileSync(new URL("./next-cases.json", import.meta.url), "utf8")), page = (c) => [{ id: "week", text: c.plan, skipped: (c.skipped || []).map((line) => ({ line, until: null })) }];
const read = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), "utf8");

for (const c of cases) test(`the one order: ${c.what}`, () => {
  const pages = page(c), all = lineup(pages, c.money, c.today); a.deepEqual(all.map((x) => [x.kind, x.title, x.project]), c.next);
  const first = all[0]; // Home, the plan and the ask bar
  if (first.move) a.equal(nextForMoney(all), first); // Money
  if (first.project) a.equal(projectSteps(first.project, all, ["Something else on its page"], pages)[0].title, first.title); // Projects and a project's page
  if (first.move?.deal) { const n = dealNext({ id: first.move.deal, stage: first.kind === "collect" ? "won" : "offer", next: "Old words", due: first.due }, all); a.equal(n.text, first.title); } // the Map
});
test("no screen and not the ask bar keeps an order of its own", () => {
  for (const f of ["today", "money", "plan", "projects", "brain"]) a.match(read(`ui/views/${f}.js`), /\blineup\(/, f);
  a.match(read("src/jarvis.rs"), /plan::next_up\(/); a.doesNotMatch(read("src/jarvis.rs").split("Wish::Next | Wish::NextFor")[1].split("Wish::Won(who) =>")[0], /open_steps/);
});
test("the mail after a yes says what Arqab knows, and only asks for the rest", () => {
  const pages = [{ id: "week", text: "- [x] **Send the price** <!-- move:p -->\n\n  To: odalie@shop.example\n  Subject: Your price\n\n  > Hi Odalie,\n  >\n  > We build the second shop for €300 a month.\n  >\n  > Shall we start on 4 January?\n  >\n  > Robin, Quibblewick\n" }];
  const deal = { id: "d", name: "Tandem, second shop", stage: "won", mrr: 300 }, money = { goal: { currency: "EUR" }, moves: [{ id: "p", deal: "d", status: "done" }], streams: [] };
  const parts = helpParts(readyFor({ collect: "agreement", title: "x" }, deal, "EUR", { pages, money })), at = parts.findIndex((p) => p.kind === "copy"), text = parts[at].text;
  a.equal(mailOf(parts, at).to, "odalie@shop.example"); for (const w of ["Hi Odalie,", "We build the second shop", "4 January", "Robin, Quibblewick"]) a.ok(text.includes(w), `${w}\n${text}`);
  a.doesNotMatch(text, /\[[A-Z]/); a.match(readyFor({ collect: "agreement", title: "x" }, { id: "n", name: "New" }, "EUR", { pages, money }), /\[FIRST NAME\]/);
  a.equal(fillIn("Hi [FIRST NAME], [DAY]", { "[FIRST NAME]": "Ann", "[DAY]": "" }), "Hi Ann, [DAY]");
});
test("a number says what it opens onto", async () => {
  const { inside } = await import("../../ui/lib/money/format.js"); a.equal(inside(5, 7), "4 more steps, 7 deals"); a.equal(inside(2, 1), "1 more step, 1 deal"); a.equal(inside(1, 7), "7 deals"); a.equal(inside(0, 0), "0 deals");
  a.match(read("ui/views/money.js"), /inside\(todo\(\)\.length, S\.deals\.length\)/); a.match(read("ui/views/projects.js"), /chats\.length < 200 \? chats\.length : count/);
});
