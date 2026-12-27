import assert from "node:assert/strict"; import test from "node:test"; import fs from "node:fs";
globalThis.location = { search: "", hash: "" }; globalThis.localStorage = { getItem: () => null }; globalThis.document = { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, hidden: false }; globalThis.addEventListener = () => {}; globalThis.matchMedia = () => ({ matches: false });
const L = new URL("../../ui/lib/agents/", import.meta.url).href;
const M = await import(L + "model.js"), m = M, la = await import(L + "launch.js"), li = await import(L + "list.js"), de = await import(L + "detail.js"), bo = await import(new URL("../../ui/lib/cells-bake.js", import.meta.url).href), { world, swarm, chain } = await import("./fake.mjs"), sw = await import(L + "swarms.js"), mi = await import(L + "mission.js"), N = await import(new URL("../../ui/lib/needs.js", import.meta.url).href);
test("families", () => {
  const f = m.families(world(38), { swarm: swarm() });
  const main = f.live.find((x) => x.id === "claude:main");
  assert.equal(main.rows.length, 39); assert.equal(main.rows[0].id, "claude:main"); assert.equal(main.done.length, 1);
  assert.equal(f.waiting.length, 2); assert.equal(f.live[0].rank, 0); assert.equal(f.turn.length, 1); assert.equal(f.idle.length, 1); assert.equal(f.folded.length, 1);
  assert.equal(f.live.find((x) => x.id === "swarm:g").rows.length, 2); assert.ok(f.live.find((x) => x.id === "claude:lost").head.missing);
});
test("empty and null", () => { for (const p of [null, {}, { agents: [], events: [] }]) assert.equal(m.families(p).live.length, 0); });
test("stopped, resumed, lost", () => {
  const p = world(6), t = p.now, id = "claude:main/agent-1", a = p.agents.find((x) => x.id === id);
  p.events.unshift({ at: t - 10, agent: id, kind: "stopped" }); a.updated = t - 10; a.state = "stuck";
  let f = m.families(p); assert.ok(f.stopped.has(id)); assert.ok(!f.running.some((x) => x.id === id)); assert.ok(m.families(p, { keep: new Set([id]) }).live[0] && m.families(p, { keep: new Set([id]) }).live.some((x) => x.rows.some((r) => r.id === id)));
  a.state = "working"; a.updated = t; assert.ok(!m.families(p).stopped.has(id));
  a.state = "stuck"; a.age = 4000; p.events = []; assert.equal(m.stateOf(a), "lost");
});
test("one job for each thing you asked for, helpers folded in, and whoever waits for you is not at work", () => {
  const A = (id, state, parent) => ({ id, state, kind: parent ? "subagent" : "chat", title: id, ...(parent ? { parent } : {}) }), p = { agents: [A("a", "working"), A("a1", "working", "a"), A("a2", "working", "a1"), A("q", "waiting"), A("w", "waiting"), A("w1", "working", "w"), A("d", "done"), A("x1", "working", "gone")], events: [] };
  assert.deepEqual(m.jobsAtWork(p).map((j) => [j.id, j.a.id, j.kids]), [["a", "a", 2], ["w", "w", 1], ["gone", "x1", 1]]);
  assert.ok(!li.pick(p.agents, new Set(), { show: "live" }, 0).some((a) => a.state === "waiting")); assert.deepEqual(li.pick(p.agents, new Set(), { show: "ask" }, 0).map((a) => a.id), ["q", "w"]);
  const by = new Map(p.agents.map((a) => [a.id, a])); assert.equal(li.fold(li.pick(p.agents, new Set(), { show: "live" }, 0), by).length, m.jobsAtWork(p).length); // the tab says what the title says
  const parts = li.sorted(p.agents, { stopped: new Set(), byId: by }), n = (k) => parts[k].length; assert.equal(n("live"), m.jobsAtWork(p).length); assert.equal(n("live") + n("ask") + n("slow") + n("done"), n("all"));
});
test("Stop all names everything it stops, also what stands in line, and what it can't reach", async () => {
  const { allAtWork } = await import("../../ui/lib/agents/link.js"), p = { agents: [{ id: "s", state: "working", kind: "chat", mission: "m1", title: "Prices" }, { id: "s1", state: "working", kind: "subagent", parent: "s", mission: "m1" }, { id: "c", state: "working", kind: "chat", title: "Mine" }, { id: "q", state: "waiting", kind: "chat", title: "Asks" }], events: [] }, sw = { missions: [{ id: "m1", title: "Prices", state: "running" }, { id: "m2", title: "Next", state: "queued" }, { id: "m0", title: "Old", state: "done" }] };
  const off = allAtWork(p, sw, false); assert.deepEqual(off.can.map((x) => [x.name, x.how, x.kids]), [["Next", "waits", 0], ["Prices", "now", 1]]); assert.deepEqual(off.cant.map((x) => x.name), ["Mine"]);
  const on = allAtWork(p, sw, true); assert.deepEqual(on.can.map((x) => x.how), ["waits", "now", "asked"]); assert.equal(on.cant.length, 0);
});
test("stopWay", () => { assert.equal(m.stopWay({ mission: "a", kind: "chat" }, false), "mission"); assert.equal(m.stopWay({ mission: "a", kind: "subagent" }, false), null); assert.equal(m.stopWay({ kind: "chat" }, true), "hook"); });
test("sentences", () => {
  const p = world(8), s = m.stream(p.events, p.agents).map((l) => `${l.who} ${l.rest}`);
  console.log(s.join("\n"));
  assert.ok(s.includes("Fonts and tokens finished in 6m 12s")); assert.equal(m.stream(p.events, p.agents)[0].more, 1);
  assert.equal(new Set(m.stream(p.events, p.agents).map((l) => l.key)).size, s.length);
});
test("launch", () => {
  assert.deepEqual(la.lines("- a\n\n2. b\n c "), ["a", "b", "c"]);
  assert.equal(la.payload({ kind: "swarm", goal: "a\nb", role: "r", mode: "scout" }).tasks.length, 2);
  assert.deepEqual(la.payload({ kind: "one", goal: " Find ten. More ", mode: "scout" }), { title: "Find ten", goal: "Find ten. More", mode: "scout" });
  assert.deepEqual(m.plan(5, { max_parallel: 4 }, 1), { now: 3, queued: 2, max: 4, running: 1 }); assert.equal(m.plan(5, null, 1), null);
});
test("seats: everybody fits, nobody is unreadable", () => {
  for (const [W, H, top] of [[1344, 540, 36], [870, 520, 24], [1820, 860, 36]]) for (const n of [1, 2, 3, 5, 8, 12, 19, 24, 30, 36].filter((n) => n <= top)) {
    const g = m.seats(n, W, H), used = g.rows.reduce((s, r) => Math.max(s, r.y + r.s * g.h), 0);
    assert.equal(g.rows.reduce((s, r) => s + r.n, 0), n); assert.ok(used <= H + 1, `${n} in ${W}x${H}: ${used}`);
    for (const r of g.rows) assert.ok(r.n * g.w * r.s <= W + 1);
    assert.ok(g.w * g.rows[0].s >= 110, `${n} in ${W}x${H}: ${g.w}`);
  }
  assert.equal(m.seats(0, 900, 500).rows.length, 0);
});
test("cast: leads in front, the waiting step out, places don't depend on the state", () => {
  const p = world(12), needs = N.byRule(p, swarm()), c = m.cast(m.families(p, { swarm: swarm() }), needs), main = c.leads.find((l) => l.a?.id === "claude:main");
  assert.equal(main.kids, 12); assert.deepEqual(c.forward.map((x) => x.id).sort(), ["claude:q", "claude:w"]);
  const before = c.posts.map((x) => x.id); p.agents.find((a) => a.id === "claude:main/agent-7").state = "stuck";
  assert.deepEqual(m.cast(m.families(p, { swarm: swarm() }), needs).posts.map((x) => x.id), before);
  assert.deepEqual(m.cast(m.families(world(6)), [{ id: "b", mission: true }]).forward[0].id, "m:b");
});
test("a command, in words", () => {
  const w = (c) => m.shellWords(c).text;
  assert.equal(w("cat > src/shot.mjs <<'E' import"), "Writing shot.mjs"); assert.equal(w("cargo test -j 4 pulse::"), "Running the tests"); assert.equal(w("node --test tests/ui/agents.test.mjs"), "Testing with agents.test.mjs");
  assert.equal(w("until grep -q Finished build.log; do sleep 2; done"), "Waiting for a job to finish"); assert.equal(w("sed -i 's/a/b/' ui/css/base.css"), "Changing base.css"); assert.equal(w("grep -rn foo src"), "Searching the files");
  assert.equal(w("sed -n 1,40p src/pulse.rs"), "Reading pulse.rs"); assert.equal(w("ls -la 2>/dev/null"), "Looking through folders"); assert.equal(w("frobnicate"), "Running a command"); assert.equal(w(""), "Running a command");
});
test("doing: the server's words first, today's fields without them", () => {
  const a = { last_tool: "Bash", last_target: "cargo test", state: "working", reason: "running Bash" };
  assert.equal(m.doing(a), "Running the tests"); assert.equal(m.act({ ...a, reason: "thinking" }).kind, "think"); assert.equal(m.act({ ...a, last_tool: "Read", last_target: "a.png" }).kind, "look");
  const d = m.act({ ...a, doing: { verb: "Looking at", object: "home.png", kind: "look", since: 5, image: "https://evil.example/x.png" } }); assert.deepEqual([d.text, d.kind, d.image, d.since], ["Looking at home.png", "look", null, 5]);
  assert.equal(m.act({ ...a, doing: { text: "reading x", kind: "look", image: "/api/pic?id=1" } }).image, "/api/pic?id=1"); assert.equal(m.ownImage("//evil.example/x"), null); assert.equal(m.ownImage("data:image/svg+xml;,<svg>"), null);
  assert.equal(m.act({ ...a, doing: { kind: "nonsense", text: "x" } }).kind, "test");
});
test("the list: filter, search, sort", () => {
  const p = world(12), s = m.stoppedIds(p), ids = (v) => li.pick(p.agents, s, v, p.now).map((a) => a.id);
  assert.ok(ids({ show: "live" }).every((i) => p.agents.find((a) => a.id === i).state === "working")); assert.deepEqual(ids({ show: "ask" }).sort(), ["claude:q", "claude:w"]);
  assert.deepEqual(ids({ show: "slow" }).sort(), ["claude:main/agent-2", "claude:main/agent-4"]); assert.deepEqual(ids({ show: "all", q: "price pages" }), ["claude:m2"]);
  const t = ids({ sort: "time" }); assert.equal(t[0], "claude:main"); assert.equal(ids({ sort: "time", up: true }).at(-1), "claude:main");
});
test("the story of one agent", () => {
  const chat = { messages: [{ role: "user", text: "Do it", ts: 1 }, { role: "assistant", text: "On it", ts: 5 }, { role: "user", text: "[Request interrupted by user]", ts: 6 }, { role: "assistant", text: "All done", ts: 9 }] }, seen = [{ at: 5, kind: "text", text: "On it" }, { at: 7, kind: "tool", text: "Read a.rs" }, { at: 8, kind: "tool", text: "Read a.rs" }];
  const s = de.story({ kind: "subagent", state: "done" }, chat, null, seen);
  assert.equal(s.ask, "Do it"); assert.equal(s.result, "All done"); assert.deepEqual(s.steps.map((x) => [x.text, x.times]), [["Reading a.rs", 2], ["On it", 1]]);
  assert.equal(de.story({ kind: "subagent", state: "working" }, chat, null, seen).result, ""); assert.equal(de.story({ kind: "chat", state: "working" }, null, null, []).ask, "");
  assert.deepEqual(m.filesOf([{ kind: "tool", text: "Read a.rs" }, { kind: "tool", text: "Edit a.rs" }, { kind: "tool", text: "Reading b.css" }]), [{ name: "b.css", how: "read" }, { name: "a.rs", how: "write" }]);
});
test("a chain is written, not clicked", () => {
  const t = la.steps("find offers\n- find prices\n> compare, done when: a table is there\n> pick one\n>> write the email");
  assert.deepEqual(t.map((x) => x.after), [[], [], [0, 1], [0, 1], [2, 3]]);
  assert.deepEqual([t[2].goal, t[2].done_when], ["compare", "a table is there"]);
  assert.deepEqual(la.steps("a\n>>> b\n>c\nd\n> e").map((x) => x.after), [[], [0], [0], [], [3]]);
  assert.ok(la.isChain("a\n > b")); assert.ok(!la.isChain("> quoted\nb")); assert.ok(!la.isChain("a\nb > c"));
  assert.deepEqual(la.payload({ kind: "swarm", goal: "a\n> b", mode: "scout" }).tasks, [{ title: "a", goal: "a", mode: "scout" }, { title: "b", goal: "b", after: [0], mode: "scout" }]);
  assert.equal(la.payload({ kind: "one", goal: "a", done_when: " it works " }).done_when, "it works");
});
test("the board: who waits, what passed, what needs you", () => {
  const s = chain(), [g, alone] = sw.board(s), by = new Map(s.missions.map((m) => [m.id, m])), row = (id) => g.rows.find((r) => r.m.id === id);
  assert.equal(alone.id, ""); assert.equal(g.title, "Win one offer");
  assert.deepEqual(g.rows.map((r) => [r.m.id, r.depth]), [["a", 0], ["c", 1], ["d", 2], ["b", 0], ["e", 1]]);
  assert.equal(sw.lineOf(row("c").m, by), "Waiting on Find open offers"); assert.equal(sw.lineOf(row("d").m, by), "Waiting on Compare them");
  assert.equal(sw.markOf(row("b").m).k, "bad"); assert.equal(sw.markOf({ state: "done", check: { verdict: "unverified" } }).k, "ask"); assert.equal(sw.markOf({ state: "done" }).k, "ask");
  assert.equal(sw.markOf({ state: "done", accepted: true, check: { verdict: "failed" } }).k, "ok"); assert.equal(sw.markOf({ state: "done", checking: "tests" }).word, "Running its tests");
  assert.equal(sw.sumOf(g), "1 at work, 2 waiting, 2 failed"); assert.deepEqual(N.byRule({ now: s.missions[0].created, agents: [] }, s).filter((n) => n.kind === "check").map((n) => n.id), ["b"]);
  assert.match(sw.pauseLine(s.paused), /^Paused: your Claude plan's limit is reached\. Resumes .*\d\d:\d\d\.$/);
  assert.equal(sw.order([{ id: "x", after: ["y"] }, { id: "y", after: ["x"] }]).length, 0);
});
test("what agents wrote stays text", () => {
  const evil = "<img src=x onerror=alert(1)>", m = { id: "z", title: evil, needs_you: true, state: "done", model: evil, escalated: true, check: { verdict: "failed", why: evil, quotes: { bad: [evil] }, runs: [{ command: evil, ok: false, tail: evil }], files: [evil] }, review: { pass: false, reasons: [evil], model: evil } };
  assert.ok(!mi.checkHtml(m).includes("<img")); assert.ok(!sw.failHtml(m).includes("<img"));
  const l = sw.lessonOf(m); assert.equal(l.pinned, true); assert.deepEqual(l.tags, ["agents"]);
  assert.ok(sw.scoreHtml({ sample: 8, rows: [{ role: null, model: "haiku", runs: 9, passed: 1, failed: 1, pass_rate: null, median_tokens: null }] }).includes("unknown"));
});
test("what needs you: one rule, most urgent first, and the server's list wins", () => {
  const now = 100000, A = (id, state, o = {}) => ({ id, state, title: id, kind: "chat", parent: null, mission: null, age: 5, updated: now - 5, ...o });
  const p = { now, agents: [A("cut", "stuck"), A("cut-old", "stuck", { age: 4000 }), A("helper", "stuck", { parent: "x" }), A("asks", "waiting", { reason: "question", last_text: "Which one?" }), A("asked-long-ago", "waiting", { reason: "question", age: 8000 }), A("allow", "waiting", { reason: "approval?" }), A("turn", "your_turn"), A("m", "waiting", { mission: "m1" })] };
  const sw = { missions: [{ id: "f", title: "f", state: "failed", ended: now - 50, reason: "It hit an error" }, { id: "old", title: "old", state: "failed", ended: now - 90000 }, { id: "blocked", title: "b", state: "failed", ended: now - 5, reason: "waiting on f, which failed" }, { id: "c", title: "c", state: "done", ended: now - 9, needs_you: true, check: { why: "2 tests failed" } }] };
  assert.deepEqual(N.byRule(p, sw).map((n) => `${n.kind} ${n.id}`), ["approval allow", "question asks", "check c", "stuck f", "stuck cut"]);
  assert.deepEqual(N.needsOf({ ...p, needs_you: [] }, sw), []); assert.deepEqual(N.needsOf(null), []); assert.equal(N.needWords(1), "1 needs you");
});
test("a group in order is written as a chain", () => assert.deepEqual(la.payload({ kind: "swarm", order: "1", goal: "a\nb\nc", mode: "scout" }).tasks.map((x) => x.after), [undefined, [0], [1]]));
const { local } = await import("../../ui/lib/jarvis/find.js");
test("the one box: a name opens, a question asks", () => {
  const all = { projects: [{ slug: "elf", name: "Elf letters", chats: 3 }], chats: [{ id: "c1", title: "Price for Elf" }], skills: ["pdf"] };
  assert.deepEqual(local("elf", all).rows.map((r) => r.href), ["#/p/elf", "#/c/c1"]); assert.ok(local("elf", all).sure); assert.ok(local("mon", all).sure);
  const twice = [{ id: "c3", title: "Find the cheapest plan" }, { id: "c2", title: "Find the cheapest plan" }, { id: "c1", title: "Cheapest host" }]; // the same name once, the newest
  assert.deepEqual(local("cheapest", { chats: twice }).rows.map((r) => r.href), ["#/c/c3", "#/c/c1"]);
  assert.ok(!local("what does elf pay?", all).sure); assert.ok(!local("price", all).sure); assert.deepEqual(local(" ", all).rows, []); assert.equal(local("pdf", all).rows[0].href, "#/skills?q=pdf");
});

test("a cell's body is lit from the upper left, inside its outline only", () => {
  const job = { w: 240, h: 140, m: 20, x: 0, y: 0, left: true, right: true, top: true, bottom: true, state: "finished", tint: [.3, .1, .8], seed: 1, amp: 6, lit: 1, ox: 120, oy: 70, or: 0, oh: 0 };
  for (const day of [0, 1]) for (const s of [1, 2]) {
    const p = bo.bake({ ...job, day, s }), flat = bo.bake({ ...job, day, s, solid: 0 }), at = (q, x, y) => { const i = (Math.round(y * s) * p.W + Math.round(x * s)) * 4; return [...q.base.slice(i, i + 4)]; }, sum = (c) => c[0] + c[1] + c[2];
    assert.deepEqual([p.W, p.H], [240 * s, 140 * s]); assert.equal(at(p, 1, 1)[3], 0); assert.equal(at(p, 120, 70)[3], 255);
    assert.ok(sum(at(p, 60, 45)) > sum(at(p, 175, 92)) + 8); assert.ok(day ? sum(at(p, 120, 70)) < sum(at(flat, 120, 70)) : sum(at(p, 120, 70)) > sum(at(flat, 120, 70)));
  }
});
test("a mission's log speaks like the rest of the page", () => {
  const w = (kind, text) => mi.logLine({ kind, text })?.text ?? null;
  assert.equal(w("tool", "Read a.rs"), "Reading a.rs"); assert.equal(w("result", "ok"), null); assert.equal(w("result", "No such file"), "No such file"); assert.equal(w("system", "Attempt 1 started with sonnet"), "Started"); assert.equal(w("system", "Attempt 2 started with opus"), "Started again"); assert.equal(w("text", "First, the folder."), "First, the folder.");
});

test("a chat that was only asked to stop is not called stopped while it still stands", () => {
  const p = (state, text) => ({ agents: [{ id: "c", kind: "chat", state, updated: 90 }], events: [{ at: 100, agent: "c", kind: "stopped", text }] });
  for (const s of ["waiting", "working", "stuck"]) assert.equal(m.stoppedIds(p(s, "You pressed stop")).has("c"), false, s);
  assert.equal(m.stoppedIds(p("done", "You pressed stop")).has("c"), true); assert.equal(m.stoppedIds(p("stuck", "Stopped before it finished")).has("c"), true);
});
