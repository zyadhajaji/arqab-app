import test from "node:test"; import a from "node:assert/strict"; import fs from "node:fs";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } }); globalThis.location ??= { hash: "" };
const { gist } = await import("../../ui/lib/util.js");
test("a next step in a list has no folder paths, asides or second thoughts", () => {
  a.equal(gist("Build and run arqab import against `E:\\old\\projects` and E:\\skills, verify counts.".replace(/`/g, "")), "Build and run arqab import against projects and skills, verify counts");
  a.equal(gist("Open invoice-elf\\notes\\latest.html, run it"), "Open latest.html, run it");
  a.equal(gist("Register the site (valid site ID) and set it up; submit a test."), "Register the site and set it up");
});
test("ordinary words survive", () => {
  for (const t of ["Reply and/or call them", "Decide by 24/12/2026", "Ship v0.1.1", "Move to C$40 a month"]) a.equal(gist(t), t);
  a.equal(gist("(all aside)"), "(all aside)");
  a.equal(gist("See https://example.com/a/b today"), "See https://example.com/a/b today");
});

const W = await import("../../ui/lib/brain/work.js");
test("where you left off is the newest real work: a chat, an agent's result or a note", () => {
  const rows = [{ id: "c1", title: "Price page", updated_at: 100, kind: "chat" }, { id: "s1", title: "Look at the labels", updated_at: 300, kind: "chat" }];
  const missions = [{ id: "m1", session: "s1", project: "x", title: "Look at the labels", result: "Three printers work.", ended: 290 }, { id: "m2", session: "s2", project: "x", title: "Lost", ended: 900 }, { id: "m3", session: "s3", project: "other", title: "Elsewhere", result: "Yes.", ended: 950 }];
  const last = (o) => W.newestWork({ slug: "x", rows, missions, ...o });
  a.deepEqual([last().kind, last().href, last().at], ["agent", "#/agents/m/m1", 290], "a job without a result is no work, another project's neither");
  a.equal(last({ missions: [missions[0]], rows: [{ ...rows[0], updated_at: 400 }] }).kind, "chat");
  a.deepEqual([last({ notes: [{ id: "n", project: "x", title: "Keep it", created: 500 }] }).kind, last({ notes: [{ id: "n", project: "x", title: "Open?", updated: 999 }] }).kind], ["note", "agent"], "a file's date is not a note's");
  const live = last({ agents: [{ id: "h", project: "x", state: "working", parent: "c1", title: "Helper", started: 9 }, { id: "s4", project: "x", state: "working", mission: "m4", title: "Check it", started: 5 }] }); a.deepEqual([live.live, live.href], [true, "#/agents/m/m4"]);
  a.equal(W.newestWork({ slug: "x" }), null);
});
test("agents' chats are one line for each title, with what came out", () => {
  const g = W.agentGroups([{ id: "1", title: "Check labels", updated_at: 10 }, { id: "2", title: "check labels", updated_at: 30 }, { id: "3", title: "Read the mail", updated_at: 20 }], [{ id: "m", session: "1", title: "Check labels", outcome: "All three printers work.", ended: 11 }]);
  a.deepEqual(g.map((x) => [x.title, x.runs.length, x.out]), [["Check labels", 2, "All three printers work."], ["Read the mail", 1, ""]]); a.equal(g[0].runs[1].href, "#/agents/m/m");
});
test("an amount says its currency when Money knows it, and nothing else is touched", () => {
  a.equal(W.withCurrency("30 a month per bakery", "EUR"), "€30 a month per bakery"); a.equal(W.withCurrency("420 to 650 a month", "EUR"), "€420 to €650 a month");
  for (const t of ["€30 a month", "EUR 30 a month", "12 people per walk", "30% a month", "v1.30 a month"]) a.equal(W.withCurrency(t, "EUR"), t); a.equal(W.withCurrency("30 a month", ""), "30 a month");
});
