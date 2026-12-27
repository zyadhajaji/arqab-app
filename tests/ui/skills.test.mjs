import test from "node:test"; import a from "node:assert/strict";
globalThis.location = { search: "", hash: "#/skills" }; globalThis.localStorage = { getItem: () => null }; globalThis.document = { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, hidden: false }; globalThis.addEventListener = () => {};
const K = await import("../../ui/views/skills.js");
const T = Math.floor(Date.now() / 1000), DAY = 86400;
const S = (id, o = {}) => ({ id, name: id.split(":").pop(), folder: id.split(":").pop(), source: "yours", tokens: 100, find: id, grade: { stars: 3, verdict: "improve", why: "Because." }, ...o, uses: { total: 0, last: null, ...o.uses } });
const G = (stars, verdict, o) => ({ stars, verdict, why: "Because.", ...o });
const data = (skills, o = {}) => { const d = K.normal({ skills, usage: { ready: true }, ...o }); d.skills.forEach((s) => { s.find ||= s.id; }); return d; };
const used = (days, total = 2) => ({ uses: { total, last: T - days * DAY } });

test("what earns its place", () => {
  const e = (o) => K.earns(data([S("x", o)]).skills[0], T);
  a.ok(e({ grade: G(4, "keep") })); a.ok(!e({ grade: G(3, "improve") })); a.ok(e({ grade: G(1, "off"), ...used(3) })); a.ok(!e({ grade: G(1, "off"), ...used(60) }));
  a.ok(!e({ grade: G(5, "keep"), stars: 1, ...used(1) }), "your stars win"); a.ok(e({ grade: G(1, "off"), stars: 4 })); a.ok(!e({ grade: G(5, "keep"), off: true })); a.ok(!e({ grade: null }));
});
test("a low grade on a skill in use is a conflict, never a tick", () => {
  const p = K.proposal(data([S("debug", { grade: G(2, "off"), ...used(2) }), S("slides", { grade: G(1.5, "off") }), S("old", { grade: G(2, "off"), ...used(90) }), S("good", { grade: G(4, "keep") }), S("mine", { grade: G(1, "off"), stars: 4 })]), T);
  const by = Object.fromEntries(p.mine.map((x) => [x.id, x]));
  a.deepEqual(Object.keys(by).sort(), ["debug", "old", "slides"]); a.equal(by.debug.tick, false); a.match(by.debug.clash, /2 times/); a.equal(by.slides.tick, true); a.equal(by.old.tick, true); a.match(by.old.uses, /used 2 times/);
});
test("nothing is ticked before the logs are read", () => { a.ok(K.proposal(data([S("x", { grade: G(1, "off") })], { usage: { ready: false } }), T).mine.every((x) => !x.tick)); });
test("plugins go as a whole, and only without losses are they ticked", () => {
  const P = (id, o) => S(id, { source: "plugin", group: id.split(":")[0], ...o }), g = (n) => ({ id: `${n}@synced`, name: n, source: "plugin", can: true, off: false });
  const d = data([...["a", "b", "c"].map((x) => P(`zoom:${x}`, { grade: G(1, "off") })), P("eng:x", { grade: G(4, "keep") }), P("eng:y", { grade: G(1, "off") }), P("eng:z", { grade: G(1, "off") }), P("good:x", { grade: G(4, "keep") }), P("acc:x", { source: "claude", group: null, grade: G(1, "off") }), P("zoom:a/in", { inner: true, grade: G(1, "off") })], { groups: [g("zoom"), g("eng"), g("good")] });
  const p = K.proposal(d, T); a.deepEqual(p.plugins.map((x) => [x.id, x.tick]), [["zoom@synced", true], ["eng@synced", false]]); a.match(p.plugins[1].clash, /lose x/); a.equal(p.plugins[0].tokens, 300); a.equal(p.account.length, 1); a.equal(p.mine.length, 0);
});
test("one row per plugin, however many skills", () => {
  const d = data([...Array.from({ length: 57 }, (_, i) => S(`zoom:${i}`, { source: "plugin", group: "zoom" })), S("pdf"), S("top", { grade: G(5, "keep") })], { groups: [{ id: "zoom@synced", name: "zoom", source: "plugin", can: true }] });
  const r = K.rows(d, "all"); a.equal(r.length, 3); a.equal(r[0].skill.id, "top"); a.equal(r.find((x) => x.group).list.length, 57); a.equal(K.rows(d, "all", ["pdf"]).length, 1); a.equal(K.rows(d, "off").length, 0); a.equal(K.rows(d, "all", [], "name")[0].skill.name, "pdf");
});
test("same_as leads somewhere only when it means one skill", () => {
  const d = data([S("a", { grade: G(2, "off", { same_as: "seo" }) }), S("m:seo"), S("s:seo"), S("b", { grade: G(2, "off", { same_as: "m:seo" }) }), S("c", { grade: G(2, "off", { same_as: "dataviz" }) })]);
  a.equal(K.twin(d, d.skills[0]), null); a.equal(K.twin(d, d.skills[3]).id, "m:seo"); a.equal(K.twin(d, d.skills[4]), null);
});
test("totals leave out parts, and Codex from Claude's cost", () => {
  const n = K.totals(data([S("k", { grade: G(4, "keep"), cut: true }), S("r"), S("o", { off: true, tokens: 0 }), S("p/in", { inner: true, tokens: 0 }), S("c", { source: "codex" })]), T);
  a.deepEqual([n.have, n.inner, n.off, n.good, n.rest, n.cost, n.restCost, n.cutGood], [4, 1, 1, 1, 2, 200, 100, 1]);
});
test("old answers still draw", () => { const d = K.normal({ dir: "x", skills: [{ name: "a", linked_in: [] }] }); a.equal(d.skills[0].uses.total, 0); a.equal(d.usage.ready, false); a.equal(K.rows({ ...d, skills: d.skills.map((s) => ({ ...s, find: "a" })) }, "all").length, 1); });
test("the opening sentence counts what is worth switching off, and what can go in one step", () => {
  const P = (id) => S(id, { source: "plugin", group: "zoom", grade: G(1, "off") });
  const n = K.headline(data([P("zoom:a"), P("zoom:b"), S("mine", { grade: G(1, "off") }), S("busy", { grade: G(1, "off"), ...used(1) }), S("acc", { source: "claude", grade: G(1, "off") }), S("good", { grade: G(4, "keep") }), S("gone", { off: true, grade: G(1, "off") })], { groups: [{ id: "zoom@synced", name: "zoom", source: "plugin", can: true, off: false }] }), T);
  a.deepEqual(n, { have: 7, low: 4, off: 1, ready: 3 });
});
test("every skill lies in exactly one part, and what is off or ungraded says so", () => {
  const b = (o) => K.bandOf(data([S("x", o)]).skills[0], T);
  a.deepEqual([b({ grade: G(4, "keep") }), b({ grade: G(3, "improve") }), b({ grade: G(1, "off") }), b({ grade: G(1, "off"), ...used(2) }), b({ grade: null, ...used(2) }), b({ grade: G(5, "keep"), off: true }), b({ grade: G(1, "off"), stars: 5 })], ["keep", "mid", "low", "keep", "none", "off", "keep"]);
});
test("a plugin shows its average, never its best", () => { a.equal(K.average([S("a", { grade: G(5, "keep") }), S("b", { grade: G(1, "off") }), S("c", { grade: null })].map((s) => ({ inner: false, stars: null, ...s }))), 3); a.equal(K.average([]), null); });
test("an open skill says whether it was ever used and what to do with it", () => {
  const since = T - 60 * DAY, ad = (o, usage = {}) => { const d = data([S("x", { grade: null, ...o })], { usage: { ready: true, since, ...usage } }); return K.advice(d, d.skills[0], T); };
  a.match(ad({}).say, /Can go: never used in your chats since/); a.equal(ad({}).off, true); a.match(ad(used(2, 5)).say, /^Keep it: /); a.equal(ad(used(2, 5)).off, false);
  a.match(ad({ grade: G(5, "keep") }).say, /Good, but never used/); a.match(ad({ off: true }).say, /^Off/); a.match(ad({}, { ready: false }).say, /isn’t counted yet/); a.equal(ad({}, { ready: false }).off, false);
  a.match(ad({}, { since: T - DAY }).say, /Too early to say/);
});

test("one sentence of advice with one button, from use and stars", () => {
  const since = T - 60 * DAY, u = { usage: { ready: true, since } }, tip = (l, o = {}) => K.tip(data(l, { ...u, ...o }), T);
  const mix = tip([S("idle"), S("idle2", { grade: null }), S("poor", { grade: G(1.5, "off"), ...used(50) }), S("good", { grade: G(4, "keep") }), S("daily", used(1))]);
  a.match(mix.say, /^3 of your 5 skills can go: 2 were never used since .+, 1 has few stars\.$/); a.deepEqual([mix.act, mix.label], ["clean", "Switch off 3 together"]);
  a.equal(tip([S("daily", { grade: null, ...used(1) })]).act, "grade");
  const missing = { name: "week numbers", chats: [{ id: "a", title: "x", at: T }, { id: "b", title: "y", at: T - 9 * DAY }, { id: "c", title: "z", at: T - 20 * DAY }] }, m = tip([S("daily", used(1))], { missing });
  a.equal(m.act, "make"); a.match(m.say, /“week numbers”: 3 of your chats/);
  a.equal(tip([S("daily", used(1))]).act, null, "without evidence nothing is said to be missing"); a.equal(tip([S("x")], { usage: { ready: false } }).act, null);
});
test("a plugin with something you use can't go alone, and the advice says so", () => {
  const P = (id, o) => S(id, { source: "plugin", group: "kit", ...o }), d = data([P("kit:a", { grade: G(4, "keep"), ...used(1) }), P("kit:b", { grade: G(1, "off") }), S("idle")], { usage: { ready: true, since: T - 60 * DAY }, groups: [{ id: "kit@synced", name: "kit", source: "plugin", can: true, off: false }] });
  const x = K.tip(d, T); a.equal(x.label, "Switch it off"); a.match(x.say, /1 of them can’t go alone\.$/);
});
