// Finding words, one count of what needs you, and what slips on the Map.
import test from "node:test"; import a from "node:assert/strict"; import fs from "node:fs";
import { chatsFound, flat, lineWith, mark, titleOf, wordsOf } from "../../ui/lib/words.js";
globalThis.addEventListener ??= () => {}; globalThis.document ??= new EventTarget(); // the live connection listens to a page
const { dueWords, lastWork } = await import("../../ui/lib/brain/slips.js");
import { fan, pin } from "../../ui/lib/brain/layout.js";
const show = (t) => t?.replace(/\u0001/g, "[").replace(/\u0002/g, "]");
test("accents and capitals never matter, and what is marked is the text as it was written", () => {
  a.equal(flat("CAFÉ Ñandú"), "cafe nandu"); a.equal(flat("Straße").length, 6);
  a.deepEqual(wordsOf(" Forty  BAKERIÉS? "), ["forty", "bakeries"]);
  a.equal(show(mark("Café orders before noon", wordsOf("CAFE órd"))), "[Café] [ord]ers before noon");
  a.equal(show(mark("A price at once", ["a"])), "[A] price at once"); // one letter is not the start of "at"
  a.equal(show(lineWith("Send the Café a price.", "cafe price")), "Send the [Café] a [price].");
  a.equal(lineWith("Send the Café a price.", "cafe invoice"), null); a.equal(lineWith("x", ""), null);
});
test("a query is only text: no pattern signs reach the search", () => { for (const q of ["(", "a.b*", "[x", "\\", "?!"]) a.doesNotThrow(() => { mark("a.b (x) [x", wordsOf(q)); lineWith("a.b (x) [x", q); }); });
const T = (id, o = {}) => ({ id, chat_id: id, title: `Chat ${id}`, idx: null, snippet: null, ...o }), M = (id, idx, snippet, o = {}) => T(id, { idx, snippet, ...o });
test("chats found by title stand first, each chat once, the same line once", () => {
  const got = chatsFound([M("b", 1, "x"), M("b", 2, "x"), M("b", 3, "y"), T("a"), M("a", 4, "z")]);
  a.deepEqual(got.map(([id, h]) => [id, h.map((x) => x.idx)]), [["a", [null, 4]], ["b", [1, 3]]]);
  a.equal(titleOf(["b", [M("b/agent", 1, "x", { chat_id: "b", chat_title: "The chat" })]]), "The chat");
  a.deepEqual(chatsFound([T("a", { close: true }), T("b")]).map((g) => g[0]), ["b"]); // a real match leaves the near ones out
  a.equal(chatsFound([T("a", { close: true })]).length, 1); a.deepEqual(chatsFound(null), []);
});

test("what slips is worked out by the server alone: the Map, Projects and the ask bar show the same rows", () => {
  const read = (f) => fs.readFileSync(new URL(`../../${f}`, import.meta.url), "utf8"), NOW = 1798372800;
  a.match(read("ui/lib/brain/slips.js"), /api\("\/slips"\)/); a.match(read("ui/views/brain.js"), /watchSlips\(/); a.match(read("ui/views/projects.js"), /askSlips\(/); a.match(read("src/jarvis.rs"), /"\/slips", get\(own::get_slips\)/);
  a.match(read("src/jarvis/own.rs"), /Own::Slips => read_slips\(/); a.match(read("src/jarvis/own.rs"), /\["late", "due", "needs", "quiet"\]/);
  for (const f of ["ui/views/brain.js", "ui/views/projects.js"]) a.doesNotMatch(read(f), /quietDays\([^)]*\) *>=|dueNow/, f);
  a.equal(dueWords("2026-12-26", "2026-12-26"), "Due today"); a.equal(lastWork(NOW - 86400, NOW), "Worked on yesterday");
});
test("what waits on you is counted in one place: every screen asks needsOf, none counts for itself", () => {
  const read = (f) => fs.readFileSync(new URL(`../../ui/${f}`, import.meta.url), "utf8");
  for (const f of ["app.js", "views/today.js", "views/brain.js", "views/projects.js"]) { a.match(read(f), /needsOf\(/, f); a.doesNotMatch(read(f), /totals\??\.needs_you|\.needs_you\.length|\.replies\.length/, f); }
  a.match(read("views/brain.js"), /open question"\)\} in your notes/);
});
test("on a phone every thread has a point of its own on the head", () => {
  const C = (id, row, col, area) => ({ id, row, col, side: col ? -1 : 1, x: col ? 222 : 12, y: row * 68, w: 156, h: 60, scale: 1, near: true, area }), all = [C("a", 0, 0, "k"), C("b", 0, 1, "k"), C("c", 1, 0, "p"), C("d", 1, 1, "p"), C("e", 2, 0, "s"), C("f", 2, 1, "s"), C("g", 3, 0, "l")];
  const f = fan([...all, { ...C("far", 0, 0, "k"), near: false }]), end = (id) => f.get(id).path.at(-1); a.equal(f.size, 7);
  a.notEqual(f.get("a").kin, f.get("b").kin); a.equal(f.get("g").kin, 0); a.ok(end("e")[0] < end("c")[0] && end("c")[0] < end("a")[0] && end("a")[0] < end("b")[0] && end("b")[0] < end("d")[0], "the higher, the nearer the middle: none cross");
  const hair = Array.from({ length: 15 }, (_, i) => ({ x: 200 + i * 3, y: 40, side: "back" })), fig = { x: 0, y: 0, k: 1, head: { x: 220, y: 55, rx: 26, ry: 26 } };
  a.equal(new Set([...f.values()].map((p) => pin({ x: p.path.at(-1)[0], y: 0 }, fig, hair, p.at).i)).size, 7);
});
