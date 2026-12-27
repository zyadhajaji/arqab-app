// One next step: what the plan says is next, and finishing it on the plan and on Money together. A pretend server, no page.
import test from "node:test"; import a from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } }); globalThis.location ??= { hash: "" };
document.getElementById ??= () => ({ addEventListener() {} }); globalThis.addEventListener ??= () => {};
const L = "../../ui/lib/", { boxes, moveIn, nextInPlan, readLine, saveTick, stepsLeft } = await import(L + "next.js"), { md, mdLine, plain } = await import(L + "util.js"), { cutUp, ticker } = await import(L + "plan.js"), { jobsOf, toStep } = await import(L + "job.js");

const LINE = "- [ ] **Look for a reply from Fig & Co** in your inbox. C$900, sent 20 November. (10 min) <!-- move:fig-reply -->";
const PAGE = `# Now\n\nIn order.\n\n## Today, Saturday (about 75 minutes)\n- [x] Water the plants\n${LINE}\n- [ ] Second\n\n## Monday\n- [ ] Third <!-- move:third -->`;
const at = PAGE.split("\n").indexOf(LINE);

test("a line reads as a headline, the rest and its minutes; its note is never shown", () => {
  a.deepEqual(readLine(LINE), { title: "Look for a reply from Fig & Co", rest: "in your inbox. C$900, sent 20 November.", minutes: 10, move: "fig-reply" });
  a.deepEqual(readLine("- [ ] **Change the passwords.** The list is below. (1.5 h)"), { title: "Change the passwords", rest: "The list is below.", minutes: 90, move: null });
  a.deepEqual(readLine("- [ ] Send the follow-up: the text is on the Messages page, under number one, ready to paste. (15 min)"), { title: "Send the follow-up", rest: "the text is on the Messages page, under number one, ready to paste.", minutes: 15, move: null });
  a.equal(readLine("- [ ] Pay C$1.50 to Mr. fig").title, "Pay C$1.50 to Mr. fig"); a.equal(readLine("* [ ] See [the page](https://a.example) `now`").title, "See the page now");
  a.equal(moveIn("- [ ] x <!--move: a-b -->"), "a-b"); a.equal(moveIn("- [ ] x <!-- moved -->"), null);
  for (const out of [md(LINE, { ticks: true }), mdLine(LINE), plain(LINE)]) { a.doesNotMatch(out, /move:|--/); a.match(out, /Fig/); }
  a.match(md("```\n<!-- kept -->\n```"), /kept/); // inside code it is only text
});
test("the plan leads with the first open line of its first page, in order", () => {
  const n = nextInPlan([{ id: "1", text: PAGE }, { id: "2", text: "- [ ] Not this" }]);
  a.deepEqual([n.title, n.line, n.raw, n.part, n.left, n.of], ["Look for a reply from Fig & Co", at, LINE, "Today, Saturday", 2, 3]); // the whole line, note included, is what the server checks
  a.equal(nextInPlan([{ id: "1", text: PAGE.replaceAll("[ ]", "[x]") }, { id: "2", text: "- [ ] Not this" }]), null);
  for (const none of [null, [], [{ id: "1", text: "Only words" }]]) a.equal(nextInPlan(none), null);
  a.deepEqual(boxes("```\n- [ ] in code\n```\n- [ ] real").map((b) => b.line), [3]);
});

// A server with one plan page and one step on Money. It changes both or neither, as the real one does (its own tests are in src/plan.rs and src/money.rs).
function server({ text = PAGE, status = "todo", fail = false } = {}) {
  const s = { page: { id: "1", text, skipped: [] }, move: { id: "fig-reply", status }, was: null, calls: [], sent: [] };
  globalThis.fetch = async (url, o = {}) => {
    const path = url.replace("/api", ""), body = o.body && JSON.parse(o.body); s.calls.push(path); if (body) s.sent.push(body);
    const say = (code, v) => new Response(JSON.stringify(v), { status: code, headers: { "Content-Type": "application/json" } });
    if (fail) return say(409, { error: "The disk is full. This line belongs to a step on Money, so both stay as they were." });
    const l = s.page.text.split("\n"); if (l[body.line - 1] !== body.text) return say(409, { error: "changed" });
    l[body.line - 1] = body.text.replace(/\[[ xX]\]/, body.done ? "[x]" : "[ ]"); s.page = { ...s.page, text: l.join("\n") };
    if (moveIn(body.text) === s.move.id) { if (body.done) { s.was = s.move.status; s.move.status = "done"; } else s.move.status = s.was || "todo"; }
    return say(200, s.page);
  };
  s.state = () => [boxes(s.page.text).find((b) => b.line === at).done, s.move.status]; return s;
}
const page = () => ({ id: "1", text: PAGE });
test("finishing a line is one call that closes its step on Money too; Undo is one call back", async () => {
  const s = server({ status: "doing" }), said = [], own = page(), mark = ticker(own, { draw() {}, tell: (text, o) => said.push({ text, ...o }), save: saveTick });
  await mark(at, true); a.deepEqual(s.state(), [true, "done"]); a.equal(said[0].text, "Done."); a.deepEqual(s.sent, [{ id: "1", line: at + 1, text: LINE, done: true }]);
  await said[0].onAction(); a.deepEqual(s.state(), [false, "doing"]); a.equal(own.text, PAGE); a.deepEqual(s.calls, ["/plan/check", "/plan/check"]);
});
test("a tick that is not saved is taken back, and the server's words are shown", async () => {
  const s = server({ fail: true }), said = [], own = page();
  await ticker(own, { draw() {}, tell: (text, o) => said.push({ text, ...o }), save: saveTick, reread: async () => [{ id: "1", text: s.page.text }] })(at, true);
  a.deepEqual(s.state(), [false, "todo"]); a.equal(own.text, PAGE); a.match(said.at(-1).text, /Not saved/); a.equal(said.at(-1).error, true);
  a.match((await saveTick(page(), at, LINE, true).catch((e) => e)).message, /both stay as they were/);
});
test("the page the server sends back is shown, but never over a tick that is still on its way", async () => {
  const own = { id: "p", text: "- [ ] one\n- [ ] two\n- [ ] one again" }, seen = [], draw = () => seen.push(own.text);
  // The first answer also ticks the third line: the same step on Money stands there.
  const save = async (_, line) => ({ id: "p", skipped: [], text: line === 0 ? "- [x] one\n- [ ] two\n- [x] one again" : "- [x] one\n- [x] two\n- [x] one again" });
  const mark = ticker(own, { draw, tell() {}, save }), first = mark(0, true), second = mark(1, true); await first; a.match(own.text, /\[x\] two/); await second;
  a.equal(own.text, "- [x] one\n- [x] two\n- [x] one again"); a.equal(seen.at(-1), own.text);
});
test("a step skipped on Money is not next, not open and not done", () => {
  const p = { id: "1", text: PAGE, skipped: [{ line: at + 1, until: null }] };
  a.equal(nextInPlan([p]).title, "Second"); a.equal(nextInPlan([p]).left, 1); a.deepEqual(jobsOf(p).map((j) => [j.done, j.skipped]), [[true, false], [false, true], [false, false], [false, false]]);
  a.deepEqual(cutUp(p.text, p.skipped).parts.map((x) => x.left), [1, 1]); a.deepEqual(cutUp(p.text).parts.map((x) => x.left), [2, 1]);
  a.deepEqual(stepsLeft(["Ask them <!-- move:x -->", "Next"], [{ id: "x", state: "skipped", title: "", project: null }], "p").map((s) => [s.text, s.done]), [["Next", false]]);
});
test("a link to Money under a step opens that step", () => {
  a.equal(toStep('<a href="#/money">Open the step on Money</a>', "a b"), '<a href="#/money?move=a%20b">Open the step on Money</a>'); a.equal(toStep('<a href="#/money">x</a>', null), '<a href="#/money">x</a>');
});
