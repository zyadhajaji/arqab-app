// An agent's result: the change to read and take over, the mail to send, and what Start and Help say about work that is done already.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
Object.assign(globalThis, { document: Object.assign(new EventTarget(), { documentElement: { dataset: {} }, getElementById: () => ({ addEventListener() {} }), querySelector: () => null }), location: { hash: "" }, addEventListener() {} });
const { changeHtml, linesOf, sumOf } = await import("../../ui/lib/agents/change.js");
const { endsInSend, mailFor, mailText, ownMail } = await import("../../ui/lib/agents/send.js");
const { meansChange, sameWork, writtenFor } = await import("../../ui/lib/agents/launch.js");
const { fillIn, helpHtml, readyMail } = await import("../../ui/lib/help.js");
const { askedAbout } = await import("../../ui/lib/question.js");
const { readyFor, startDay } = await import("../../ui/lib/money/ready.js");
const { jobsOf } = await import("../../ui/lib/job.js");
const { checkHtml } = await import("../../ui/lib/agents/mission.js");

const PATCH = "@@ -1,3 +1,4 @@\n one\n-two\n+two <b>\n+more\n three\n@@ -20 +21,2 @@ fn\n x\n+y\n\\ No newline at end of file";
test("a patch reads as lines with their numbers", () => {
  assert.deepEqual(linesOf(PATCH).map((l) => [l.k, l.n, l.text]), [["at", 1, ""], ["same", 1, "one"], ["old", 2, "two"], ["new", 2, "two <b>"], ["new", 3, "more"], ["same", 4, "three"], ["at", 21, ""], ["same", 21, "x"], ["new", 22, "y"]]);
  assert.equal(sumOf({ how: "changed", patch: PATCH }), "3 lines added, 1 taken out");
  assert.equal(sumOf({ how: "new", patch: "@@ -0,0 +1 @@\n+a" }), "New file, 1 line");
  assert.equal(sumOf({ how: "changed", patch: "@@ -1 +0,0 @@\n-a" }), "1 line taken out");
  assert.equal(sumOf({ how: "changed", patch: "" }), "Not a text file");
  assert.equal(sumOf({ how: "new", hidden: true, patch: "" }), "Not shown, it may hold passwords");
});
test("one button takes it over, and when it can't be the page says why", () => {
  const c = { files: [{ path: "a&b.md", how: "changed", patch: PATCH }], more: 0, project: "Crumbledesk", can: true, taken: null };
  const can = changeHtml(c);
  assert.match(can, /data-do="take">Put it into Crumbledesk</); assert.match(can, /a&amp;b\.md/); assert.match(can, /two &lt;b&gt;/); assert.match(can, /without a commit/);
  const no = changeHtml({ ...c, can: false, why_not: "You have changes of your own in x." });
  assert.ok(!no.includes('data-do="take"') && no.includes("You have changes of your own in x.") && no.includes('data-do="look"'));
  const done = changeHtml({ ...c, can: false, taken: 5 });
  assert.ok(done.includes("It is in Crumbledesk now") && done.includes('data-do="untake"') && !done.includes('data-do="take"'));
  assert.equal(changeHtml({ files: [] }), ""); assert.equal(changeHtml(null), "");
  // The files are named once.
  const m = { state: "done", check: { verdict: "passed", why: "ok", files: ["a.md"] } };
  assert.ok(checkHtml(m).includes("a.md") && !checkHtml(m, true).includes("a.md"));
});

const week = { id: "this-week", text: readFileSync(new URL("../../demo/seed/library/plan/this-week.md", import.meta.url), "utf8").replace(/^---[\s\S]*?---\r?\n/, "") };
const money = { moves: [{ id: "guild-price", deal: "g", status: "todo" }, { id: "harbour-call", deal: "h", status: "todo" }], deals: [{ id: "g", name: "Flourwhisk Guild, 40 bakeries", project: "crumbledesk" }, { id: "h", name: "Tandemoose, harbour shop", project: "tandemoose" }] };
test("a result that ends in send it has its mail and its deal beside it", () => {
  const offer = { title: "Offer for the Flourwhisk Guild", project: "crumbledesk", result: "## Offer\n\n40 bakeries.\n\n## Next move\n\nRead it once out loud, then send it." };
  const x = mailFor(offer, [week], money);
  assert.deepEqual([x.to, x.subject, x.deal.id], ["hello@flourwhisk.example", "One invoice for all 40 bakeries", "g"]);
  const h = helpHtml(mailText(x));
  assert.match(h, /href="mailto:hello@flourwhisk\.example\?subject=One%20invoice/); assert.match(h, /data-copy="Hi,/);
  // Another project, another subject, or nothing to send: no mail is better than a wrong one.
  assert.equal(mailFor({ ...offer, project: "ploverbell" }, [week], money), null);
  assert.equal(mailFor({ ...offer, title: "Offer for the zoo" }, [week], money), null);
  assert.equal(mailFor({ ...offer, result: "Ask how many shops would start." }, [week], money), null);
  assert.equal(mailFor(offer, [{ ...week, text: week.text.replace("- [ ] **Send the Flour", "- [x] **Send the Flour") }], money), null, "sent already");
  assert.ok(!endsInSend("I can send it to nobody.\n\nThe price is per month."));
});
test("a mail the agent wrote is the mail, with the address from the plan", () => {
  const m = { title: "Mail to Odalie about the harbour shop", project: "tandemoose", result: "It is written.\n\nGood morning Odalie,\nThe shop can use the site.\nMay I call you?\n\n## Next move\n\nRead it once, then send it." };
  const x = mailFor(m, [week], money);
  assert.deepEqual([x.to, x.subject, x.deal.id, x.text], ["odalie@tandemoose.example", "[SUBJECT]", "h", "Good morning Odalie,\nThe shop can use the site.\nMay I call you?"]);
  assert.match(helpHtml(mailText(x)), /data-gap="\[SUBJECT\]"/);
  assert.equal(ownMail("Nothing here."), null);
});

test("Start turns changing files on for words that mean it, and only for those", () => {
  for (const [t, want] of [["Fix the footer on my site", "fix"], ["Please add a line to README.md", "add"], ["Find the typo and fix it on the page", "fix"], ["Write a test for cutoff.js", "write"], ["Create a page for the harbour shop", "create"],
    ["Write to Odalie about the harbour shop", ""], ["Write a mail to the guild", ""], ["Check every link on my site and list the broken ones", ""], ["Read the code, do not change any file", ""], ["Find birding clubs that still use paper", ""], ["Update me on the guild", ""], ["", ""]]) assert.equal(meansChange(t), want, t);
});
test("Start does not offer what is written already", () => {
  const x = { slug: "ploverbell", step: "Send a reminder the evening before a walk.", since: "2026-12-24" }, at = Date.parse("2026-12-27T10:00:00") / 1000;
  const chat = { id: "claude:1", title: "Remind people the evening before a walk", project: "ploverbell", state: "your_turn", updated: at };
  assert.ok(sameWork(chat.title, x.step)); assert.ok(!sameWork("Let a guide close a walk", x.step));
  assert.deepEqual(writtenFor(x, { agents: [chat] }, []), { href: "#/c/claude%3A1" });
  for (const other of [{ project: "crumbledesk" }, { state: "working" }, { updated: at - 9 * 86400 }, { title: "Close a walk for the weather" }]) assert.equal(writtenFor(x, { agents: [{ ...chat, ...other }] }, []), null, JSON.stringify(other));
  assert.deepEqual(writtenFor(x, null, [{ id: "m1", state: "done", project: "ploverbell", ended: at, title: chat.title }]), { href: "#/agents/m/m1" });
});

test("a ready mail is told from one to write, by the server's own cases", () => {
  for (const c of JSON.parse(readFileSync(new URL("./mail-cases.json", import.meta.url)))) { const [j] = jobsOf({ text: c.text }); assert.equal(readyMail(j.title, j.help), c.ready, c.what); }
});
test("a mail without an address says so and asks for it", () => {
  const h = helpHtml("Subject: Ten days\n\n> Good morning");
  assert.match(h, /No address is written down for this mail\./); assert.match(h, /data-gap="@to"/);
  assert.ok(!helpHtml("To: a@b.example\nSubject: x\n\n> Hi").includes("@to\""));
  assert.equal(fillIn("Write me @to", { "@to": "a@b.example" }), "Write me @to", "the address never goes into the words");
});
test("a job waits on the open question that is about it", () => {
  const q = { id: "m", kind: "reply", title: "Which mail goes out on day 10?", reason: "Which one should go to the bakeries on trial?" };
  assert.equal(askedAbout("Write the day-10 mail", [q]), q);
  assert.equal(askedAbout("Send the Flourwhisk Guild their group price", [q]), null);
  assert.equal(askedAbout("Write the day-10 mail", [{ ...q, kind: "stuck" }]), null);
});
test("an agreement names the day, not the first of the month", () => {
  assert.equal(startDay("the first of the month", "2026-12-27"), "1 January 2027"); assert.equal(startDay("the first of next month", "2026-03-31"), "1 April 2026");
  assert.equal(startDay("Monday", "2026-12-27"), "Monday"); assert.equal(startDay("", "2026-12-27"), "");
  const t = readyFor({ title: "Send the agreement", collect: "agreement" }, { ...money.deals[0], mrr: 1200 }, "EUR", { pages: [week], money, today: "2026-12-27" });
  assert.match(t, /The start: 1 January 2027\./);
});

test("why it can't go in is said once, and a day is worded in one way", async () => {
  const { saysIt } = await import("../../ui/lib/agents/change.js"), { dueText } = await import("../../ui/lib/money/format.js"), T = "2026-12-27";
  assert.ok(saysIt({ why_not: "No.", taken: null }, "No.")); assert.ok(!saysIt({ why_not: null, taken: 5 }, "No.") && !saysIt(null, "No.") && !saysIt({ why_not: "Other." }, "No."));
  assert.deepEqual(["2026-12-27", "2026-12-28", "2026-12-30", "2027-01-01", "2026-12-26", "2026-12-20", null].map((d) => dueText(d, T)), ["due today", "due tomorrow", "due 30 Dec", "due 1 Jan 2027", "was due yesterday", "was due 20 Dec", ""]);
});
