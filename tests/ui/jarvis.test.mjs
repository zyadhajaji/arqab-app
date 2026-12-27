// Talking to Arqab, without a microphone or a server: a clock, a recogniser, a voice and a server that do as told.
import test from "node:test";
import assert from "node:assert/strict";
const { createJarvis, maker } = await import("../../ui/lib/jarvis/client.js");
const { createGate, isNo, isStop, isYes, rankVoices, sse, voiceName, wake, withoutEcho } = await import("../../ui/lib/jarvis/words.js");

const EDGE = { userAgentData: { brands: [{ brand: "Microsoft Edge" }] }, language: "en-US", userAgent: "Edg" };
const VOICES = [["Microsoft Zira - English (United States)", "en-US", true], ["Microsoft Ana Online (Natural) - English (United States)", "en-US", false], ["Microsoft Ava Online (Natural) - English (United States)", "en-US", false], ["Microsoft Denise Online (Natural) - French (France)", "fr-FR", false]].map(([name, lang, localService]) => ({ name, lang, localService }));

function world({ prefs = { ears: "online" }, mics = 1, nav = EDGE, Rec, local = "unavailable", noStart = false, boundaries = true } = {}) {
  const w = { t: 0, timers: [], log: [], posts: [], cancels: [], recs: [], loud: 0, streams: [], actReply: {}, spoken: [] };
  const later = (f, ms) => { const o = { f, at: w.t + (ms || 0) }; w.timers.push(o); return o; };
  const clear = (o) => { w.timers = w.timers.filter((x) => x !== o); };
  const settle = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setImmediate(r)); };
  w.run = async (ms) => {
    const end = w.t + ms;
    await settle();
    for (;;) {
      const next = w.timers.filter((x) => x.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      w.t = Math.max(w.t, next.at);
      clear(next);
      next.f();
      await settle();
    }
    w.t = end;
    await settle();
  };
  class FakeRec {
    static async available() { return local; }
    static async install() { local = "available"; return true; }
    constructor() { w.recs.push(this); this.n = 0; this.on = false; }
    start() { this.on = true; later(() => this.on && this.onaudiostart?.(), 10); }
    stop() { later(() => { if (!this.on) return; this.on = false; this.last?.(); this.onend?.(); }, 100); }
    abort() { this.on = false; this.onend?.(); }
  }
  w.Rec = Rec === undefined ? FakeRec : Rec;
  w.hear = (text, final = true, index) => {
    const r = w.recs.at(-1);
    if (!r?.on) return false;
    const i = index ?? r.n, results = [];
    results[i] = Object.assign([{ transcript: text }], { isFinal: final });
    r.onresult({ resultIndex: i, results: Object.assign(results, { length: i + 1 }) });
    if (final) r.n = i + 1;
    return true;
  };
  let now = null;
  const synth = {
    getVoices: () => VOICES,
    speak(u) {
      now = u;
      w.spoken.push({ text: u.text, voice: u.voice?.name, at: w.t });
      if (noStart) return;
      const words = [...u.text.matchAll(/\S+/g)];
      later(() => now === u && u.onstart?.(), 50);
      if (boundaries) words.forEach((m, i) => later(() => now === u && u.onboundary?.({ name: "word", charIndex: m.index, charLength: m[0].length }), 60 + i * 200));
      later(() => { if (now === u) { now = null; u.onend?.(); } }, 60 + words.length * 200);
    },
    cancel() { w.cancels.push(w.t); const u = now; now = null; u?.onerror?.({ error: "interrupted" }); },
  };
  w.sounding = () => !!now;
  const enc = new TextEncoder();
  const fetch = async (url, { body, signal }) => {
    const b = JSON.parse(body);
    w.posts.push([url.replace("/api/jarvis", ""), b, w.t]);
    if (!url.endsWith("/say")) return w.actFail && url.endsWith("/act") ? Response.json({ error: w.actFail }, { status: 500 }) : Response.json(url.endsWith("/act") ? w.actReply : {});
    let c;
    const s = { send: (name, d) => { try { c.enqueue(enc.encode(`event: ${name}\ndata: ${JSON.stringify(d)}\n\n`)); } catch { /* aborted */ } }, end: () => c.close(), aborted: false };
    signal.addEventListener("abort", () => { s.aborted = true; try { c.error(new DOMException("x", "AbortError")); } catch { /* closed */ } });
    w.streams.push(s);
    return new Response(new ReadableStream({ start: (x) => { c = x; } }));
  };
  const saved = { arqab_voice: JSON.stringify({ muted: false, ...prefs }) };
  w.store = { getItem: (k) => saved[k] ?? null, setItem: (k, v) => { saved[k] = v; }, saved };
  const AudioCtx = class { createAnalyser() { return { getFloatTimeDomainData: (d) => d.fill(w.loud) }; } createMediaStreamSource() { return { connect() {} }; } close() {} };
  const mediaDevices = { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }), enumerateDevices: async () => Array(mics).fill({ kind: "audioinput" }) };
  w.j = createJarvis({ Rec: w.Rec, synth, Utterance: class { constructor(t) { this.text = t; } }, fetch, store: w.store, now: () => w.t, later, clear, nav: { mediaDevices, ...nav }, secure: true, AudioCtx });
  for (const t of ["state", "hint", "card", "act", "error", "heard", "ask", "notice", "done", "delta", "source"]) w.j.addEventListener(t, (e) => w.log.push([t, e.detail]));
  w.of = (t) => w.log.filter((x) => x[0] === t).map((x) => x[1]);
  w.states = () => w.of("state").map((s) => s.state);
  w.to = (p) => w.posts.filter((x) => x[0] === p).map((x) => x[1]);
  w.reply = async (says = [], { act, end = true, turn = `t${w.streams.length}` } = {}) => {
    const s = w.streams.at(-1);
    s.send("start", { turn, thread: "th", engine: "claude" });
    for (const x of says) { s.send("delta", { text: x }); s.send("say", { text: x }); }
    if (act) s.send("act", act);
    if (end) { s.send("done", { ms: 900, first_ms: 300, engine: "claude", cost: null }); s.end(); }
    await w.run(0);
  };
  return w;
}
const MISSION = { id: "a1", kind: "mission", label: "Start two agents", args: { title: "Ten workshops", goal: "Find ten", agents: ["Finder"] }, needs_ok: true };

test("yes, no and stop are whole utterances", () => {
  for (const t of ["Yes.", "yeah", "Do it!", "Arqab, yes", "go ahead"]) assert.ok(isYes(t), t);
  for (const t of ["yes but not that one", "yesterday", "ok", "sure", "is it yes", "yes yes and delete it", ""]) assert.ok(!isYes(t), t);
  assert.ok(isNo("Not now") && isNo("don't") && !isNo("no idea what that is"));
  assert.ok(isStop("Stop.") && isStop("Arqab stop") && !isStop("stop the link checker"));
});
test("its name, however the recogniser spells it, and only at the start", () => {
  for (const [t, rest] of [["Arqab what needs me", "what needs me"], ["hey arcab, open Crumbledesk", "open Crumbledesk"], ["our cab what's next", "what's next"], ["Arkab", ""], ["ark ab stop", "stop"]]) assert.deepEqual(wake(t), { woke: true, rest }, t);
  for (const t of ["the arab market", "I told Arqab that", "archive this", "a cab please", "our car"]) assert.ok(!wake(t).woke, t);
});
test("its own words are taken out of what it hears", () => {
  const spoken = "Three things need you. The first is an unpaid invoice for Crumbledesk.";
  assert.equal(withoutEcho("the first is an unpaid invoice", spoken), "");
  assert.equal(withoutEcho("first is an unpayed invoice", spoken), "");
  assert.equal(withoutEcho("the first is an unpaid no wait show me the other one", spoken), "no wait show me the other one");
  assert.equal(withoutEcho("what about tomorrow", spoken), "what about tomorrow");
});
test("server events survive being cut anywhere", () => {
  const text = 'event: delta\r\ndata: {"text":"Grüße"}\r\n\r\n: ping\n\nevent: done\ndata: {"ms":3}\n\n';
  for (let i = 1; i < 9; i++) { const f = sse(), out = []; for (let k = 0; k < text.length; k += i) out.push(...f(text.slice(k, k + i))); assert.deepEqual(out, [["delta", { text: "Grüße" }], ["done", { ms: 3 }]], `cut every ${i}`); }
});
test("natural voices first, in your language, and online ones only when allowed", () => {
  assert.match(rankVoices(VOICES, "en-US")[0].name, /Ava/);
  assert.match(rankVoices(VOICES, "en-US", { online: false })[0].name, /Zira/);
  assert.ok(!rankVoices(VOICES, "en-US").some((v) => v.lang === "fr-FR"));
  assert.equal(voiceName(VOICES[2]), "Ava, United States, natural");
});
test("the gate learns the echo and fires within three looks at something louder", () => {
  const g = createGate(); g.start(0);
  let t = 0; for (; t < 500; t += 25) assert.ok(!g.feed(0.4, t));
  for (; t < 1500; t += 25) assert.ok(!g.feed(0.45, t), "echo alone");
  assert.ok(!g.feed(0.9, t) && !g.feed(0.9, t + 25) && g.feed(0.9, t + 50));
});

test("typing: thinking, speaking, idle; the microphone stays off", async () => {
  const w = world(); await w.j.start();
  w.j.ask("What needs me?"); await w.run(0);
  assert.deepEqual(w.states(), ["thinking"]);
  await w.reply(["Three things need you."]); await w.run(60);
  assert.equal(w.j.state, "speaking"); assert.ok(w.j.level() > 0);
  await w.run(3000);
  assert.deepEqual(w.states(), ["thinking", "speaking", "idle"]);
  assert.equal(w.recs.length, 0); assert.equal(w.j.level(), 0);
  w.j.ask("And then?"); await w.run(0); assert.equal(w.to("/say")[1].thread, "th");
});
test("sentences are said in order, one at a time, as they arrive", async () => {
  const w = world(); w.j.ask("x"); await w.run(0);
  await w.reply(["One two three.", "Four five."], { end: false }); await w.run(100);
  assert.equal(w.spoken.length, 1, "the second waits for the first");
  await w.run(5000); assert.equal(w.j.state, "thinking", "silent, but not finished");
  w.streams[0].send("say", { text: "Six." }); await w.run(100);
  assert.deepEqual(w.spoken.map((s) => s.text), ["One two three.", "Four five.", "Six."]);
});
test("talking: said, sent, answered, and the follow-up needs no click", async () => {
  const w = world(); await w.j.start(); await w.j.listen(); await w.run(50);
  assert.equal(w.j.state, "listening"); w.loud = 0.1; assert.ok(w.j.level() > 0.5, "the real microphone");
  w.loud = 0; w.hear("what needs", false); w.hear("what needs me", true); await w.run(500);
  assert.equal(w.to("/say")[0].text, "what needs me");
  await w.reply(["You have mail."]); await w.run(2000);
  assert.equal(w.j.state, "listening");
  w.hear("open it"); await w.run(500); assert.equal(w.to("/say")[1].text, "open it");
  await w.reply(["Open."]); await w.run(12000);
  assert.equal(w.j.state, "idle"); assert.equal(w.j.hears, false, "microphone off after the wait");
});
test("holding the key: nothing is sent before it is released, then at once", async () => {
  const w = world(); await w.j.start(); await w.j.listen({ hold: true }); await w.run(50);
  w.hear("tell me", true); await w.run(3000); assert.equal(w.to("/say").length, 0);
  const r = w.recs.at(-1); r.last = () => r.onresult({ resultIndex: 1, results: [0, Object.assign([{ transcript: "about Crumbledesk" }], { isFinal: true })] });
  w.j.finish(); await w.run(150); assert.equal(w.to("/say")[0].text, "tell me about Crumbledesk");
});

test("Esc or the button: silent in the same instant, and the server is told", async () => {
  const w = world(); w.j.ask("x"); await w.run(0);
  await w.reply(["A long sentence that goes on and on.", "Another."], { end: false, turn: "t9" }); await w.run(300);
  assert.ok(w.sounding()); const at = w.t; w.j.hush();
  assert.ok(!w.sounding()); assert.equal(w.cancels.at(-1), at); assert.equal(w.j.level(), 0);
  await w.run(50); assert.deepEqual(w.to("/stop"), [{ turn: "t9" }]); assert.ok(w.streams[0].aborted);
  const n = w.spoken.length; await w.run(5000); assert.equal(w.spoken.length, n, "nothing more is said"); assert.equal(w.j.state, "idle");
});
test("stopping before the server gave the turn a number still stops it", async () => {
  const w = world(); w.j.ask("x"); await w.run(0); w.j.hush(); await w.run(0); assert.equal(w.to("/stop").length, 0);
  await w.reply(["Too late."], { end: false, turn: "late" }); await w.run(100);
  assert.deepEqual(w.to("/stop"), [{ turn: "late" }]); assert.equal(w.spoken.length, 0);
});
async function speaking(o) {
  const w = world(o); await w.j.start(); await w.j.listen(); await w.run(50); w.hear("what needs me"); await w.run(500);
  await w.reply(["The first is an unpaid invoice for Crumbledesk and it is late."], { end: false, turn: "t1" }); await w.run(700);
  assert.equal(w.j.state, "speaking"); return w;
}
test("a loud voice over it: silent within 100 ms, then the server stops and the new words are the question", async () => {
  const w = await speaking(); const at = w.t; w.loud = 0.2; await w.run(100);
  assert.ok(!w.sounding()); assert.ok(w.cancels.at(-1) - at <= 100, `${w.cancels.at(-1) - at} ms`); assert.equal(w.to("/stop").length, 0, "not sure yet");
  w.loud = 0; w.hear("no", false); await w.run(10); assert.deepEqual(w.to("/stop"), [{ turn: "t1" }]);
  w.hear("no show me the other one"); await w.run(800); assert.equal(w.to("/say")[1].text, "no show me the other one");
});
test("a cough is not a question: it goes on from the word it had reached", async () => {
  const w = await speaking(); w.loud = 0.2; await w.run(100); w.loud = 0; await w.run(2000);
  assert.equal(w.to("/stop").length, 0); assert.ok(w.sounding());
  assert.match(w.spoken.at(-1).text, /^(?!The first).*it is late\.$/);
});
test("it never answers itself", async () => {
  const w = await speaking(); w.hear("the first is an", false); w.hear("the first is an unpaid invoice for crumble desk", true); await w.run(3000);
  assert.equal(w.to("/say").length, 1); assert.equal(w.to("/stop").length, 0);
  // The tail of the echo, arriving just after it fell silent.
  w.streams[0].send("done", { ms: 1 }); await w.run(100); assert.equal(w.j.state, "listening");
});
test("quiet words over it stop it too, once they are recognised", async () => {
  const w = await speaking(); w.hear("the first is an unpaid stop talking", false); assert.ok(!w.sounding());
  w.hear("the first is an unpaid stop talking"); await w.run(600); assert.equal(w.to("/say").length, 1); assert.deepEqual(w.to("/stop"), [{ turn: "t1" }]);
});

async function carded({ voice = true, show = true } = {}) {
  const w = world(); await w.j.start();
  if (voice) { await w.j.listen(); await w.run(50); w.hear("find ten workshops"); await w.run(500); } else { w.j.ask("find ten workshops"); await w.run(0); }
  await w.reply(["I can start two agents for that."], { act: MISSION }); if (show) w.j.shown("a1");
  return w;
}
test("yes: only for the card on screen, and once", async () => {
  const w = await carded(); await w.run(4000); assert.equal(w.j.state, "listening"); assert.equal(w.to("/act").length, 0, "nothing happens by itself");
  w.hear("yes"); await w.run(500); assert.deepEqual(w.to("/act"), [{ id: "a1", ok: true }]); assert.equal(w.j.card, null);
  await w.run(4000); w.hear("yes"); await w.run(500);
  assert.equal(w.to("/act").length, 1); assert.equal(w.to("/say").at(-1).text, "yes", "without a card, yes is just a word to the assistant");
});
test("yes counts for nothing when no card is showing", async () => {
  const w = await carded({ show: false }); await w.run(4000); w.hear("yes"); await w.run(500);
  assert.ok(!w.to("/act").some((a) => a.ok));
});
test("yes over its own voice, or before the card could be read, does not count", async () => {
  const w = await carded(); await w.run(200); assert.equal(w.j.state, "speaking"); w.hear("yes"); await w.run(300);
  assert.equal(w.to("/act").length, 0); assert.match(w.of("hint").at(-1).text, /again/); assert.equal(w.j.card.id, "a1");
  // Begun before the card, finished after it.
  const v = world(); await v.j.start(); await v.j.listen(); await v.run(50); v.hear("do that"); await v.run(500);
  v.hear("yes", false); await v.reply([], { act: MISSION }); v.j.shown("a1"); v.hear("yes"); await v.run(700);
  assert.ok(!v.to("/act").some((a) => a.ok));
});
test("a yes never carries over to the next card", async () => {
  const w = await carded(); w.streams[0]; await w.run(4000);
  // Two in a row: the second appears only after the first is answered, and needs its own yes.
  const v = world(); await v.j.start(); await v.j.listen(); await v.run(50); v.hear("do both"); await v.run(500);
  const s = v.streams[0]; s.send("start", { turn: "t", thread: "x" }); s.send("act", MISSION); s.send("act", { ...MISSION, id: "a2" }); s.send("done", { ms: 1 }); s.end(); await v.run(0);
  v.j.shown("a1"); await v.run(1000); v.hear("yes"); await v.run(460); v.j.shown("a2"); assert.deepEqual(v.to("/act").map((a) => a.id), ["a1"]); assert.equal(v.j.card.id, "a2");
  v.hear("yes"); await v.run(500); assert.equal(v.to("/act").length, 1, "too soon after the second card");
});
test("anything else you say sets the card aside; it is declined, not kept waiting", async () => {
  const w = await carded(); await w.run(4000); w.hear("yes but only one agent"); await w.run(500);
  assert.deepEqual(w.to("/act"), [{ id: "a1", ok: false }]); assert.equal(w.j.card, null); assert.equal(w.to("/say").at(-1).text, "yes but only one agent");
});
test("no is always heard; the buttons work without a voice; a failure keeps the card", async () => {
  const w = await carded(); await w.run(4000); w.hear("not now"); await w.run(500); assert.deepEqual(w.to("/act"), [{ id: "a1", ok: false }]);
  const v = await carded({ voice: false }); v.actFail = "The engine is signed out."; v.j.answer("a1", true); v.j.answer("a1", true); await v.run(0);
  assert.equal(v.to("/act").length, 1); assert.equal(v.of("card").at(-1).message, "The engine is signed out."); assert.equal(v.j.card.id, "a1");
});
test("what needs a yes is decided by its kind, not by the message", async () => {
  const w = world(); w.j.ask("x"); await w.run(0); globalThis.location = { hash: "#/" };
  const s = w.streams[0]; s.send("start", { turn: "t" });
  for (const a of [{ id: "1", kind: "open", args: { hash: "javascript:alert(1)" } }, { id: "2", kind: "open", args: { hash: "#/p/crumbledesk" } }, { id: "3", kind: "wipe", args: {}, needs_ok: false }, { id: "4", kind: "stop_agent", args: { id: "z" }, needs_ok: false }]) s.send("act", a);
  await w.run(0); assert.equal(location.hash, "#/p/crumbledesk"); assert.equal(w.j.card.id, "3"); assert.deepEqual(w.of("act").map((a) => a.needs_ok), [false, false, true, true]);
  delete globalThis.location;
});

test("hands-free: only its name wakes it, and it does not wake itself", async () => {
  const w = world({ prefs: { ears: "online", handsfree: true } }); await w.j.start(); await w.run(50);
  assert.equal(w.j.state, "idle"); assert.equal(w.j.mic, "wait");
  w.hear("what a day"); await w.run(1000); assert.equal(w.to("/say").length, 0); assert.equal(w.of("heard").length, 0);
  w.hear("our cab what needs me"); await w.run(500); assert.equal(w.to("/say")[0].text, "what needs me");
  await w.reply(["Arqab is here for you."]); await w.run(300); w.hear("our cab is here for you"); await w.run(12000);
  assert.equal(w.to("/say").length, 1); assert.equal(w.j.mic, "wait");
  w.hear("Arqab"); await w.run(100); assert.equal(w.j.state, "listening"); w.hear("open money"); await w.run(500); assert.equal(w.to("/say")[1].text, "open money");
});
test("the recogniser ending by itself is not the end", async () => {
  const w = world({ prefs: { ears: "online", handsfree: true } }); await w.j.start(); await w.run(5000);
  const r = w.recs.at(-1); r.on = false; r.onend(); await w.run(50); assert.equal(w.recs.length, 2); assert.ok(w.recs[1].on);
});

test("nothing is recorded before the owner agreed, and the sentence names who gets it", async () => {
  const w = world({ prefs: {}, local: "downloadable" }); await w.j.start(); assert.equal(await w.j.listen(), false);
  assert.equal(w.recs.length, 0); assert.match(w.of("notice")[0].text, /Edge .*Microsoft/); assert.equal(w.of("notice")[0].local, "downloadable");
  assert.match(w.j.voiceNow().name, /Zira/, "until then the voice stays on this computer");
  await w.j.allow("local"); await w.j.listen(); assert.equal(w.recs[0].processLocally, true); assert.match(w.j.voiceNow().name, /Zira/);
  const v = world({ prefs: {}, local: "available" }); await v.j.start(); assert.equal(await v.j.listen(), true, "on-device needs no warning"); assert.equal(v.of("notice").length, 0);
});
test("no recogniser, or no microphone: typing works and the reason is said", async () => {
  const a = world({ Rec: null, nav: { userAgent: "Firefox" } }); await a.j.start(); assert.equal(await a.j.listen(), false); assert.match(a.of("hint")[0].text, /Edge or Chrome/);
  a.j.ask("hello"); await a.run(0); await a.reply(["Hi."]); await a.run(1000); assert.equal(a.j.state, "idle"); assert.equal(a.spoken.length, 1);
  assert.equal(maker({ userAgentData: { brands: [{ brand: "Chromium" }] } }), null, "an app with a built-in browser has the button but no service");
  const b = world({ mics: 0 }); await b.j.start(); await b.j.listen(); assert.match(b.of("hint")[0].text, /No microphone is connected/);
  const c = world(); await c.j.start(); await c.j.listen(); await c.run(20); c.recs[0].onerror({ error: "not-allowed" }); assert.equal(c.j.state, "error"); assert.match(c.of("error")[0].message, /blocked/); assert.equal(c.j.hears, false);
});
test("choices last, mute silences mid-word, a dead online voice is replaced", async () => {
  const w = world(); w.j.set("engine", "codex"); w.j.set("voice", VOICES[0].name); assert.deepEqual(JSON.parse(w.store.saved.arqab_voice).engine, "codex");
  w.j.ask("x"); await w.run(0); assert.equal(w.to("/say")[0].engine, "codex"); await w.reply(["A b c d e f."], { end: false }); await w.run(200); w.j.set("muted", true); assert.ok(!w.sounding()); assert.equal(w.j.state, "thinking");
  const v = world({ noStart: true }); v.j.ask("x"); await v.run(0); await v.reply(["Hello."]); await v.run(5200); assert.deepEqual(v.spoken.map((s) => /Zira/.test(s.voice)), [false, true]);
  await v.run(6000); assert.equal(v.j.state, "idle"); assert.match(v.of("hint").at(-1).text, /on screen/);
});
test("a server error is shown with its fix, and the next question starts clean", async () => {
  const w = world(); w.j.ask("x"); await w.run(0); w.streams[0].send("error", { message: "Codex is signed out.", fix: { label: "Sign in", command: "codex login" } }); await w.run(0);
  assert.equal(w.j.state, "error"); assert.equal(w.of("error")[0].fix.command, "codex login"); w.j.ask("y"); await w.run(0); assert.equal(w.j.state, "thinking");
  w.streams[1].end(); await w.run(0); assert.match(w.of("error")[1].message, /broke off/);
});

test("silent until the owner turns the voice on", () => {
  const j = createJarvis({ fetch: async () => { throw new Error("offline"); }, later: () => 0, clear() {}, nav: {} });
  assert.equal(j.prefs.muted, true);
});
