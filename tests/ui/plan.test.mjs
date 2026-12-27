// Your plan: short names, folding, ticking with Undo and 409, and copying. Nothing here touches a page or a file.
import test from "node:test"; import a from "node:assert/strict";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } });
globalThis.location ??= { hash: "" };
const L = "../../ui/lib/", { cutUp, folds, groups, shortName, stand, countOf, ticker } = await import(L + "plan.js"), { blanks, press } = await import(L + "copy.js"), { md } = await import(L + "util.js"), { AuthError } = await import(L + "api.js");

const P = (id, kind, title) => ({ id, kind, title });
test("eight pages get short names in two groups", () => {
  const all = [P("1", "week", "What to do now"), P("2", "vision", "The vision"), P("3", "goals", "The goals"), P("4", "projects", "The projects"), P("5", "growth", "The daily hour"), P("6", "growth", "Messages ready to send"), P("7", "growth", "Posts for January"), P("8", "growth", "Newsletter, issue one")];
  a.deepEqual(groups(all).map((g) => g.map(shortName)), [["Now", "Vision", "Goals", "Projects"], ["Daily hour", "Messages", "Posts", "Newsletter"]]);
  a.equal(shortName({ id: "x" }), "X"); a.equal(groups([P("1", "", "One")]).length, 1);
});

const six = ["# Things to send", "Read first.", ...[1, 2, 3, 4, 5, 6].flatMap((n) => [`## ${n}. Shop ${n} (${n} min)`, `Words ${n}`, `- [${n < 3 ? "x" : " "}] Sent`])].join("\n");
test("a long page shows only what is next", () => {
  const c = cutUp(six);
  a.equal(c.heading, "Things to send"); a.match(c.intro.text, /Read first/); a.equal(c.parts.length, 6);
  a.equal(folds(c.parts), true); a.deepEqual(stand(c.parts), ["done", "done", "next", "later", "later", "later"]);
  a.equal(c.parts[2].title, "3. Shop 3"); a.equal(countOf(c.parts[2]), "3 min");
  const line = c.parts[2].ticks[0].line; a.equal(six.split("\n")[line], "- [ ] Sent"); // the line the server is told
  a.equal(folds(c.parts.slice(0, 5)), false); a.equal(folds(cutUp(six.replace(/- \[.\] /g, "- ")).parts), false); // short, or only to read: whole
  a.deepEqual(stand(cutUp(six.replace(/\[ \]/g, "[x]")).parts), Array(6).fill("done"));
});
test("a heading or a box inside code is only text", () => {
  const c = cutUp("Hi\n```\n## not a part\n```\n## Part\n- [ ] one\n- [x] two");
  a.deepEqual([c.parts.length, c.parts[0].total, c.parts[0].left], [1, 2, 1]); a.equal(countOf(c.parts[0]), "1 left");
});

function room(save) {
  const page = { id: "p", text: "- [ ] one\n- [ ] two" }, said = [], drawn = [];
  const mark = ticker(page, { draw: () => drawn.push(page.text), tell: (text, o) => said.push({ text, ...o }), save, reread: async () => [{ id: "p", text: "- [ ] new" }] });
  return { page, said, drawn, mark };
}
test("a tick shows at once, is saved as it stood, and can be undone", async () => {
  const sent = [], r = room(async (p, line, was, on) => { sent.push([line, was, on]); }), job = r.mark(1, true);
  a.equal(r.page.text, "- [ ] one\n- [x] two"); a.equal(r.said[0].action, "Undo"); // before the server answered, so an Undo is there at once
  await job; a.deepEqual(sent, [[1, "- [ ] two", true]]); a.equal(r.said.length, 1);
  await r.said[0].onAction(); a.equal(r.page.text, "- [ ] one\n- [ ] two"); a.deepEqual(sent[1], [1, "- [x] two", false]); a.equal(r.said.length, 1);
});
test("a page changed meanwhile (409) wins, and says so", async () => {
  const r = room(async () => { throw Object.assign(new Error("changed"), { status: 409 }); });
  await r.mark(0, true); a.equal(r.page.text, "- [ ] new"); a.match(r.said.at(-1).text, /changed meanwhile/); a.equal(r.said.at(-1).error, true);
});
test("a tick that could not be saved is taken back; signed out leaves", async () => {
  const page = { id: "p", text: "- [ ] one" }, said = []; let out = 0;
  await ticker(page, { draw() {}, tell: (t) => said.push(t), save: async () => { throw new Error("No connection"); }, reread: async () => { throw new Error("no"); } })(0, true);
  a.equal(page.text, "- [ ] one"); a.match(said.at(-1), /Not saved\. No connection/); const before = said.length;
  await ticker(page, { draw() {}, tell: (t) => said.push(t), signedOut: () => out++, save: async () => { throw new AuthError(); } })(0, true); a.equal(out, 1); a.equal(said.length, before + 1);
});

const un = (s) => s.replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
test("a quote copies as plain text: no marks, its lines kept", () => {
  const html = md('**To:** a@shop.example\n**Subject:** Your "Call" button\n\n> Hi there,\n>\n> Line one <b>\n> line two\n>\n> [FIRST NAME]', { copy: true });
  const all = [...html.matchAll(/data-copy="([^"]*)"/g)].map((m) => un(m[1]));
  a.deepEqual(all, ["a@shop.example", 'Your "Call" button', "Hi there,\n\nLine one <b>\nline two\n\n[FIRST NAME]"]);
  a.equal((html.match(/data-copy/g) || []).length, 3); a.doesNotMatch(html, /<b>\n|&gt; Hi/); a.doesNotMatch(md("> quoted"), /data-copy/); // only where asked
  a.deepEqual(blanks("Hi [FIRST NAME], [FOOTER] [FIRST NAME] [x] [link](y)"), ["[FIRST NAME]", "[FOOTER]"]);
});
test("web addresses open beside the page, folders on this computer are only text", () => {
  const html = md("See https://shop.example/a. Notes: `D:\\Work\\notes`");
  a.match(html, /<a href="https:\/\/shop\.example\/a" target="_blank" rel="noopener[^"]*">/); a.match(html, /class="path"/); a.equal((html.match(/<a /g) || []).length, 1);
});
test("the button says Copied, then is itself again", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const got = []; Object.defineProperty(globalThis, "navigator", { configurable: true, value: { clipboard: { writeText: async (x) => got.push(x) } } });
  const b = { dataset: { copy: "Hi [FOOTER]" }, textContent: "Copy", querySelector: () => null, toggleAttribute() {}, removeAttribute() {} };
  a.deepEqual(await press(b), { ok: true, open: ["[FOOTER]"] }); a.equal(b.textContent, "Copied"); a.deepEqual(got, ["Hi [FOOTER]"]);
  t.mock.timers.tick(1900); a.equal(b.textContent, "Copy");
});
