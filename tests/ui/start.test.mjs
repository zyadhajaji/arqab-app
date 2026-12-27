// Start an agent opens with what is waiting: the next step of each project in Now.
import test from "node:test"; import a from "node:assert/strict";
Object.assign(globalThis, { document: Object.assign(new EventTarget(), { documentElement: { dataset: {} }, getElementById: () => ({ addEventListener() {} }), querySelector: () => null }), location: { hash: "" }, addEventListener() {} });
const { waiting, plainly, payload } = await import("../../ui/lib/agents/launch.js");
const P = (slug, over = {}) => ({ slug, name: slug.toUpperCase(), status: "now", category: "lab", brief: {}, active_at: 1, ...over });
const brief = (step) => ({ markdown: `# X\n## Next 3 actions\n1. ${step}\n2. Later` });
test("only projects in Now with a next step, worked on last first", async () => {
  const seen = [], all = [P("old"), P("new", { active_at: 9, name: "Fig (fig.example)" }), P("next", { status: "next" }), P("gone", { hidden: true }), P("bare", { brief: null }), P("fails", { active_at: 5 }), P("empty", { active_at: 4 })];
  const got = await waiting(all, async (s) => { seen.push(s); if (s === "fails") throw new Error("x"); return s === "empty" ? { markdown: "# X" } : brief(`**Ship** ${s}`); });
  a.deepEqual(got, [{ slug: "new", name: "Fig", area: "lab", step: "Ship new" }, { slug: "old", name: "OLD", area: "lab", step: "Ship old" }]);
  a.deepEqual(seen, ["new", "fails", "empty", "old"]); a.deepEqual(await waiting([], brief), []);
});
test("never more than two pages are read at once", async () => {
  let on = 0, most = 0; await waiting(Array.from({ length: 9 }, (_, i) => P(`p${i}`)), async () => { most = Math.max(most, ++on); await new Promise((r) => setTimeout(r, 2)); on--; return brief("Go"); }); a.equal(most, 2);
});
test("a step starts as one agent with its words and its project", () => {
  const p = payload({ kind: "one", goal: "Ship new", project: "new", mode: "scout" }); a.equal(p.goal, "Ship new"); a.equal(p.project, "new");
});
test("another Arqab running the agents is said plainly, with what to do", () => {
  const t = plainly("Another Arqab is running the missions of this library. Use that one, or close it first."); a.match(t, /close that window/); a.doesNotMatch(t, /mission/); a.equal(plainly("Disk full"), "Disk full");
});

test("once a page marks a step as one for an agent, only those are offered", async () => {
  const pages = { a: "# A\n## Next 3 actions\n1. Call Mira\n2. Agent: Check the links\n", b: "# B\n## Next 3 actions\n1. Sign the lease\n" };
  const now = ["a", "b"].map((slug) => ({ slug, name: slug, status: "now", brief: true }));
  a.deepEqual((await waiting(now, async (s) => ({ markdown: pages[s] }))).map((x) => [x.slug, x.step]), [["a", "Check the links"]]);
  a.deepEqual((await waiting(now.slice(1), async (s) => ({ markdown: pages[s] }))).map((x) => x.step), ["Sign the lease"]);
});
