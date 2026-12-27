// The help under a job: what belongs to it, what can be copied or opened, and that it never becomes a job. Invented data, no page.
import test from "node:test"; import a from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } }); globalThis.location ??= { hash: "" };
document.getElementById ??= () => ({ addEventListener() {} }); globalThis.addEventListener ??= () => {};
const L = "../../ui/lib/", { helpAt, helpHtml, helpParts, linksIn, mailOf } = await import(L + "help.js"), { boxes, nextInPlan, saveTick } = await import(L + "next.js"), { cutUp, isScript, ticker } = await import(L + "plan.js"), { md } = await import(L + "util.js"), { helpFold, jobsOf } = await import(L + "job.js");

const PAGE = `# Now

## Today
- [ ] **Write to the bakery.** Short. (15 min) <!-- move:bakery -->

  Each one gets its own mail.

  To: anna@bakery.example
  Subject: Did the "oven list" work?

  > Hi [NAME],
  >
  > Line one
  > line two & more
  >
  > [our page](https://shop.example)

  - [ ] not a job, only a step
  - She answers: write it down.

  [The bakery](https://bakery.example) · [Read this](#/plan?f=script)

- [ ] Send a text (5 min)
  \`\`\`
  Hi,
    - [ ] kept as it is
  \`\`\`
- [x] No help here

## Later
- [ ] Last`;
const un = (s) => s.replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&"), copies = (h) => [...h.matchAll(/data-copy="([^"]*)"/g)].map((m) => un(m[1]));

test("indented lines never become jobs, whatever they look like", () => {
  a.deepEqual(boxes(PAGE).map((b) => b.raw.slice(6, 14)), ["**Write ", "Send a t", "No help ", "Last"]);
  a.deepEqual(cutUp(PAGE).parts.map((p) => [p.total, p.left]), [[3, 2], [1, 1]]);
  a.equal(nextInPlan([{ id: "1", text: PAGE }]).title, "Write to the bakery");
  a.deepEqual(boxes("- [ ] a\n  ```\n  never closed\n- [ ] b").map((b) => b.line), [0, 3]); // a forgotten fence does not eat the rest of the page
});
test("a job has the lines under it, and only those", () => {
  const [one, two, three, four] = jobsOf({ text: PAGE });
  a.match(one.help, /^Each one gets/); a.match(one.help, /Read this\]\(#\/plan\?f=script\)$/); a.equal(one.minutes, 15); a.match(two.help, /^```\nHi,\n {2}- \[ \] kept/);
  a.equal(three.help, ""); a.equal(four.help, ""); a.equal(helpAt(["words", "  more"], 0), null);
  a.deepEqual(jobsOf({ text: PAGE.replace(/\n/g, "\r\n") }).map((j) => j.help), [one, two, three, four].map((j) => j.help)); // written on Windows
});
test("what is copied is the text itself, every line break kept", () => {
  const [one, two] = jobsOf({ text: PAGE });
  a.deepEqual(copies(helpHtml(one.help)), ["anna@bakery.example", 'Did the "oven list" work?', "Hi [NAME],\n\nLine one\nline two & more\n\nour page"]);
  a.deepEqual(copies(helpHtml(two.help)), ["Hi,\n  - [ ] kept as it is"]);
});
test("a mail opens with its address, subject and text; a very long one says to paste it", () => {
  const parts = helpParts(jobsOf({ text: PAGE })[0].help), at = parts.findIndex((p) => p.kind === "copy"), u = new URL(mailOf(parts, at).href);
  a.equal(u.protocol + u.pathname, "mailto:anna@bakery.example"); a.equal(u.searchParams.get("subject"), 'Did the "oven list" work?'); a.match(u.searchParams.get("body"), /Line one\r\nline two & more/);
  const long = helpParts(`Subject: Hello\n\n> ${"word ".repeat(900)}`), m = mailOf(long, 1); a.equal(m.whole, false); a.equal(m.href, "mailto:?subject=Hello"); a.match(helpHtml(`Subject: Hello\n\n> ${"word ".repeat(900)}`), /copy the text and paste it/);
  a.equal(mailOf(helpParts("Send it as a text.\n\n> Hi"), 1), null); a.doesNotMatch(helpHtml("> Hi"), /mailto/); // no address, no subject: no mail is promised
});
test("what you do with a message stands over it", () => {
  const h = helpHtml("To: anna@bakery.example\nSubject: Hello\n\n> Hi Anna"); // The mail is one sheet: To, Subject and its text on the paper, the button to open it right under the sheet, nothing of it outside.
  a.match(h, /^<div class="paste mail"[^>]*><div class="paper"><p class="fill"><strong>To:<\/strong>.*<p class="fill"><strong>Subject:<\/strong>.*<blockquote>.*Hi Anna.*<\/blockquote><\/div><p class="acts"><a class="ghost" href="mailto:[^"]+">Open as an email<\/a><button type="button" class="ghost" data-copy="Hi Anna">Copy<\/button><\/p><\/div>$/s);
  a.equal(h.match(/class="fill"/g).length, 2);
  // An address beside words that are no mail stays a line of its own, and a text to copy without a subject is no sheet.
  a.doesNotMatch(helpHtml("To: anna@bakery.example\n\nCall her first."), /paper/); a.doesNotMatch(helpHtml("> Say this on the phone"), /paper|Open as an email/);
});
test("links open beside the page, a page of Arqab opens here", () => {
  a.deepEqual(linksIn("[A](https://a.example) · [B](#/plan?f=b)").map((l) => l.href), ["https://a.example", "#/plan?f=b"]); a.equal(linksIn("[A](https://a.example). Use your own name."), null);
  a.match(helpHtml("Call (905) 555-0142 or see [905 555 0143](https://a.example)."), /^<p>Call <a href="tel:9055550142">\(905\) 555-0142<\/a> or see <a href="https/);
  const h = helpHtml("[A](https://a.example) · [B](#/plan?f=b)\n\nSee [B](#/plan?f=b) and [A](https://a.example). [x](javascript:alert)");
  a.equal((h.match(/target="_blank"/g) || []).length, 2); a.equal((h.match(/href="#\/plan\?f=b">/g) || []).length, 2); a.doesNotMatch(h, /href="javascript/);
});
test("on the plan the help folds under its job, and only jobs can be ticked", () => {
  const h = md(PAGE, { ticks: true, copy: true, help: helpFold(0, (line) => line === 3) });
  a.deepEqual([...h.matchAll(/data-line="(\d+)"/g)].map((m) => +m[1]), boxes(PAGE).map((b) => b.line)); a.equal((h.match(/<details class="aid"/g) || []).length, 2); a.match(h, /data-aid="3" open/); a.doesNotMatch(h, /move:/);
  const part = cutUp(PAGE).parts[0]; a.match(md(part.text, { ticks: true, at: part.from, help: helpFold(part.from) }), /data-line="3"[\s\S]*data-aid="3"/);
  a.doesNotMatch(md("- [ ] a\n  - [ ] b", { ticks: true }), /b<\/span>/); // without the fold it is still no job
});
test("ticking a job with help sends exactly its own line", async () => {
  const sent = []; globalThis.fetch = async (url, o = {}) => { if (o.body) sent.push([url, JSON.parse(o.body)]); return { ok: true, status: 200, headers: { get: () => "application/json" }, json: async () => ({ moves: [] }), text: async () => "{}" }; };
  const page = { id: "1", text: PAGE }, line = jobsOf(page)[1].line; await ticker(page, { draw() {}, tell() {}, save: saveTick })(line, true);
  a.deepEqual(sent[0][1], { id: "1", line: line + 1, text: "- [ ] Send a text (5 min)", done: true }); a.match(page.text, /- \[x\] Send a text/); a.match(page.text, /- \[ \] not a job/);
});
test("a page to read aloud keeps its lines, and what to click is told apart", () => {
  const t = "# Script\n\n[Open the shop]\n\nFirst breath.\nSecond breath.\n\n[Click Book]\n\nThird.\n\n[Stars]\n\nEnd.";
  a.equal(isScript(t), true); a.equal(isScript(PAGE), false); const h = md(t, { lines: true }); a.match(h, /First breath\.<br>Second/); a.equal((h.match(/class="cue"/g) || []).length, 3);
});
