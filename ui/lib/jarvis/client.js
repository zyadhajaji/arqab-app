// Talking to Arqab. One conversation, one state: idle, listening, thinking, speaking or error.
//
//   jarvis.ask(text)  jarvis.listen()  jarvis.hush()  jarvis.level()  jarvis.state
//   events: state {state, prev} · heard {text, final} · ask {text} · delta {text} · sentence {text} (being said now)
//           source {title, href} · act {…, needs_ok} · card {act|null, status} · done {ms, first_ms, engine} · error {message, fix}
//           hint {text} · notice (the owner must choose before the first use of the microphone) · prefs
//
// Two rules hold everywhere below:
//   1. It never answers itself. Words heard while it speaks, or just after, first lose everything it said itself.
//   2. A yes only counts for the one card on screen, said after that card appeared and while Arqab was silent.
import { createEars } from "./ears.js";
import { createVoice } from "./voice.js";
import { createGate, isNo, isStop, isYes, rankVoices, saysName, sse, wake, withoutEcho } from "./words.js";

const FOLLOW = 8000, FOLLOW_CARD = 20000; // how long the microphone stays open for your next words
const SETTLE = 450;                       // silence after a finished phrase before it counts as said
const INSTANT = new Set(["open", "find", "remember"]);

// Who gets the audio when the browser turns speech into text online. No name: no working recogniser.
export function maker(nav = globalThis.navigator) {
  const brands = nav?.userAgentData?.brands?.map((b) => b.brand);
  if (brands) return brands.includes("Microsoft Edge") ? { browser: "Edge", company: "Microsoft" } : brands.includes("Google Chrome") ? { browser: "Chrome", company: "Google" } : null;
  return /Version\/[\d.]+.*Safari/.test(nav?.userAgent || "") ? { browser: "Safari", company: "Apple" } : null;
}

export function createJarvis(env = {}) {
  const g = globalThis, nav = env.nav || g.navigator || {};
  const get = (k, d) => (k in env ? env[k] : d());
  const Rec = get("Rec", () => g.SpeechRecognition || g.webkitSpeechRecognition);
  const synth = get("synth", () => g.speechSynthesis), Utterance = get("Utterance", () => g.SpeechSynthesisUtterance);
  const request = get("fetch", () => (...a) => g.fetch(...a)), store = get("store", () => { try { return g.localStorage; } catch { return null; } });
  const now = get("now", () => () => performance.now()), later = get("later", () => (f, ms) => setTimeout(f, ms)), clear = get("clear", () => (t) => clearTimeout(t));
  const secure = get("secure", () => g.isSecureContext !== false);
  const who = maker(nav), phone = /Android|iPhone|iPad/.test(nav.userAgent || "");

  const J = new EventTarget();
  const emit = (type, detail = {}) => J.dispatchEvent(new CustomEvent(type, { detail }));

  // ---------- choices that last ----------
  const prefs = { muted: true, voice: null, engine: null, ears: null, handsfree: false, follow: true, lang: nav.language || "en-US" };
  try { Object.assign(prefs, JSON.parse(store?.getItem("arqab_voice") || "{}")); } catch { /* start fresh */ }
  function set(key, value) {
    prefs[key] = value;
    try { store?.setItem("arqab_voice", JSON.stringify(prefs)); } catch { /* private window: lasts until it closes */ }
    if (key === "muted" && value) { voice.stop(); refresh(); }
    if (key === "handsfree") value ? handsFree() : (release?.(), mode === "wait" && closeEars());
    if (key === "lang") checkLocal();
    emit("prefs", { key, value });
  }

  // ---------- state ----------
  let state = "idle", run = null, thread = null, broken = false;
  let mode = null; // the microphone: null (off) · "talk" (your words count) · "wait" (only "Arqab" counts) · "over" (an answer is running, you may talk over it)
  let conv = false, held = false, windowT = null, settleT = null, holdT = null, endT = null, tick = null, gate = null, holds = 0;
  let said = null, card = null, micCount = null, local = "unknown", release = null;
  const segs = new Map();

  function refresh() {
    const next = voice.talking || (!asking() && !voice.idle) ? "speaking" : busy() ? "thinking" : mode === "talk" ? "listening" : broken ? "error" : "idle";
    if (next === state) return;
    const prev = state;
    state = next;
    emit("state", { state, prev });
  }
  const failWith = (message, fix = null, kind = "answer") => { broken = true; refresh(); emit("error", { message, fix, kind }); };

  // ---------- voice ----------
  const voices = (o) => rankVoices(synth?.getVoices?.() || [], prefs.lang, o);
  // A natural voice in Edge or Chrome is an online one. It is only picked for you once you agreed to send things online.
  function choose(localOnly) {
    const all = synth?.getVoices?.() || [], mine = !localOnly && all.find((v) => v.name === prefs.voice);
    return mine || voices({ online: !localOnly && prefs.ears === "online" })[0] || null;
  }
  const voice = createVoice({
    synth, Utterance, now, later, clear, choose,
    on: {
      sound() {
        if (run && !run.spokeAt) run.spokeAt = now() - run.at;
        gate = createGate();
        gate.start(now());
        holds = 0;
        if (ears.open) { clear(tick); tick = later(listenOver, 25); }
        refresh();
      },
      sentence: (text) => emit("sentence", { text }),
      quiet() { clear(tick); refresh(); settle(); },
      fail(why) {
        emit("hint", { text: why === "not-allowed" ? "Click anywhere once, then the browser lets Arqab speak." : "The voice did not start. The answer is on screen." });
        refresh();
        settle();
      },
    },
  });
  // Runs only while it speaks with the microphone open: somebody clearly louder than its own echo makes it stop at once.
  // If no words follow, it was a door or a cough, and it goes on where it was.
  function listenOver() {
    if (!voice.talking) return;
    if (!voice.held && holds < 2 && ears.metered && gate.feed(ears.level(), now()) && voice.hold()) {
      holds++;
      clear(holdT);
      holdT = later(() => { if (!voice.held) return; gate.harder(); gate.start(now()); voice.resume(); }, 1600);
    }
    tick = later(listenOver, 25);
  }

  // ---------- microphone ----------
  const WHY = {
    "not-allowed": "The microphone is blocked for this page. Allow it from the icon next to the address, then try again.",
    "service-not-allowed": "This browser doesn't allow speech recognition here. Typing works the same.",
    "audio-capture": "No microphone was found. Plug one in, or type.",
    network: `${who?.browser || "The browser"} couldn't reach its speech service. Typing still works.`,
    "language-not-supported": "This browser can't recognise your language yet. Typing still works.",
    dropped: "The microphone keeps closing. Another tab or program may be using it.",
  };
  const ears = createEars({
    Rec, media: nav.mediaDevices, AudioCtx: get("AudioCtx", () => g.AudioContext), now, later, clear, phone,
    on: {
      live: () => emit("mic", { live: true }),
      result: onResult,
      blank: () => emit("hint", { text: `${who?.browser || "The browser"} hears sound but sends back no words. Try again, or type.` }),
      end() { clear(endT); submit(); },
      error(why) { stopListening(); if (prefs.handsfree) set("handsfree", false); const m = WHY[why] || WHY.dropped; run && !run.done ? emit("hint", { text: m }) : failWith(m, null, "mic"); },
    },
  });

  // Why the microphone can't be used here, in words for the owner; `ok` when it can.
  function support() {
    if (!Rec || !who) return { ok: false, why: "This browser can't turn speech into text. Open Arqab in Edge or Chrome to talk. Typing works just as well here." };
    if (!secure) return { ok: false, why: "Browsers only allow the microphone on this computer's own address or over https. Typing works just as well." };
    if (micCount === 0) return { ok: false, why: "No microphone is connected. Plug one in and it works right away. Until then, type." };
    return { ok: true, why: "" };
  }
  async function countMics() {
    try { micCount = (await nav.mediaDevices.enumerateDevices()).filter((d) => d.kind === "audioinput").length; } catch { micCount = null; }
    emit("prefs", { key: "mic" });
  }
  async function checkLocal() {
    try { local = await Rec.available({ langs: [prefs.lang], processLocally: true }); } catch { local = "unavailable"; }
    emit("prefs", { key: "local" });
  }
  // "local", "online", or null while the owner has not chosen yet.
  const path = () => (local === "available" && prefs.ears !== "online" ? "local" : prefs.ears === "online" ? "online" : null);
  // The one sentence shown before the first use and in the settings.
  const notice = () => ({
    text: `${who?.browser} turns your speech into text, and answers into a natural voice, by sending both to ${who?.company}.`,
    local, // "downloadable": the browser offers to do the listening on this computer instead
  });
  async function allow(how) {
    if (how === "local" && local !== "available") {
      emit("hint", { text: "Downloading the speech pack. The browser doesn't say how big it is or how far it got." });
      let ok = false;
      try { ok = await Rec.install({ langs: [prefs.lang], processLocally: true }); } catch { /* told below */ }
      await checkLocal();
      if (!ok || local !== "available") { emit("hint", { text: "The speech pack could not be installed. You can use the online one, or type." }); return false; }
      emit("hint", { text: "Speech is now recognised on this computer." });
    }
    set("ears", how);
    return true;
  }

  async function openEars(next) {
    const p = path();
    if (!support().ok || !p) return false;
    mode = next;
    if (ears.open) return true;
    let asks = false;
    try { asks = (await nav.permissions.query({ name: "microphone" })).state === "prompt"; } catch { /* the browser will ask when it has to */ }
    if (mode === null) return false; // closed again while we were asking
    ears.start({ lang: prefs.lang, local: p === "local", asks, Phrase: g.SpeechRecognitionPhrase });
    if (voice.talking) { clear(tick); tick = later(listenOver, 25); }
    return true;
  }
  function closeEars() { clear(endT); mode = null; ears.close(); refresh(); }
  function stopListening() { clear(windowT); clear(settleT); clear(endT); said = null; held = false; conv = false; closeEars(); }

  // hold: the key is down, so nothing is sent until it is released.
  async function listen({ hold = false } = {}) {
    const s = support();
    if (!s.ok) { emit("hint", { text: s.why }); return false; }
    if (local === "unknown") await checkLocal();
    if (!path()) { emit("notice", notice()); return false; }
    if (busy()) silence();
    broken = false;
    held = hold;
    conv = true;
    said = null;
    openWindow(hold ? 0 : FOLLOW);
    return openEars("talk");
  }
  // The key was released, or the microphone clicked again: what was said so far is the message.
  function finish() {
    if (mode !== "talk") return;
    held = false;
    clear(settleT);
    clear(windowT);
    clear(endT);
    if (!ears.open) { submit(); return; }
    endT = later(() => { ears.close(); submit(); }, 1500);
    ears.finish();
  }
  function openWindow(ms) {
    mode = "talk";
    clear(windowT);
    if (ms) windowT = later(() => { said = null; rest(); }, ms);
    refresh();
  }
  // Nothing more to say or hear: back to waiting for the name, or microphone off.
  function rest() {
    clear(windowT);
    conv = false;
    if (prefs.handsfree && support().ok && path()) { mode = "wait"; openEars("wait"); refresh(); } else closeEars();
  }
  async function handsFree() {
    if (!support().ok) return;
    if (local === "unknown") await checkLocal();
    if (!path()) { emit("notice", notice()); return; }
    // One tab listens; two would both answer.
    if (nav.locks && !release) {
      const mine = await new Promise((done) => nav.locks.request("arqab-ears", { ifAvailable: true }, (lock) => {
        done(!!lock);
        return lock && new Promise((free) => { release = () => { release = null; free(); }; });
      }).catch(() => done(true)));
      if (!mine) { set("handsfree", false); emit("hint", { text: "Another Arqab window is already listening for its name." }); return; }
    }
    if (mode === null && !busy()) rest();
  }

  // ---------- what was heard ----------
  function onResult({ key, text, final }) {
    let seg = segs.get(key);
    if (!seg) {
      const quiet = voice.sinceQuiet();
      if (segs.size > 40) segs.delete(segs.keys().next().value);
      segs.set(key, seg = { at: now(), over: quiet < 300 || voice.held, echo: quiet < 700 || voice.held, card: card?.shown ? card.act.id : null });
    }
    const words = seg.echo ? withoutEcho(text, voice.recent()) : text;
    if (!words || seg.dead) return;
    // If it just said its own name, hearing the name proves nothing.
    const called = wake(words), woke = called.woke && !(seg.echo && saysName(voice.recent()));

    if (mode === "wait") {
      if (!woke) return;
      if (busy()) silence();
      conv = true;
      broken = false;
      seg.woke = true;
      openWindow(FOLLOW);
      if (!called.rest) { if (final) seg.dead = true; emit("heard", { text: "Arqab", final: false }); return; }
    } else if (mode === "over") {
      // An answer to the open card is not an interruption: the rest of the answer goes on.
      if (card?.shown && (isYes(words) || isNo(words))) {
        if (!final) return;
        seg.dead = true;
        if (isNo(words)) answer(card.act.id, false);
        else if (fair([seg])) answer(card.act.id, true);
        else emit("hint", { text: "I was still talking. Say it again, or use the buttons." });
        return;
      }
      const many = words.split(/\s+/).length > 1, meant = isStop(words) || woke;
      if (voice.talking ? !(many || meant || voice.held) : !(final && (many || meant))) return;
      silence();
      conv = true;
      openWindow(FOLLOW);
    } else if (mode !== "talk") return;

    said ||= { parts: new Map(), segs: new Set(), at: seg.at };
    said.parts.set(key, seg.woke ? wake(words).rest : words);
    said.segs.add(seg);
    if (final) said.done = true;
    emit("heard", { text: spokenSoFar(), final: false });
    clear(settleT);
    if (held) return;
    openWindow(FOLLOW);
    if (final) settleT = later(submit, SETTLE);
  }
  const spokenSoFar = () => (said ? [...said.parts.values()].filter(Boolean).join(" ") : "");
  // Said for this card, after it was on screen (recognition itself takes a moment), and not over Arqab's own voice.
  const fair = (list) => list.length > 0 && list.every((x) => x.card === card.act.id && !x.over && x.at - card.shownAt > 600);
  function submit() {
    clear(settleT);
    const s = said, text = spokenSoFar();
    said = null;
    held = false;
    // These words are used up: a late correction of them must not start a second message.
    s?.segs.forEach((x) => { x.dead = true; });
    if (!text) { if (mode === "talk") rest(); return; }
    emit("heard", { text, final: true });
    if (isStop(text)) { hush(); return; }
    if (card?.shown) {
      if (isNo(text)) { answer(card.act.id, false); return; }
      if (isYes(text)) {
        if (fair([...s.segs])) { answer(card.act.id, true); return; }
        emit("hint", { text: "That came too early to count. Say it again, or use the buttons." });
        openWindow(FOLLOW_CARD);
        openEars("talk");
        return;
      }
    }
    ask(wake(text).woke ? wake(text).rest || text : text, { voice: true });
  }

  // ---------- acts ----------
  // The panel calls this when a card is really on screen, and with null when it no longer is.
  function shown(id) {
    if (!card) return;
    const on = card.act.id === id;
    if (on && !card.shown) card.shownAt = now();
    card.shown = on;
  }
  const waiting = [];
  function offer(act) {
    if (card) { waiting.push(act); return; }
    card = { act, shown: false, shownAt: 0 };
    emit("card", { act, status: "asking" });
  }
  function nextCard() { card = null; const a = waiting.shift(); if (a) offer(a); else emit("card", { act: null }); }
  // Once you talk about something else, an open question no longer hears your yes. Its buttons are gone too: nothing was done.
  function setAside() {
    const open = card ? [card.act, ...waiting] : [];
    waiting.length = 0;
    if (card) emit("card", { act: card.act, status: "aside" });
    card = null;
    for (const a of open) send("/act", { id: a.id, ok: false }).catch(() => {});
  }
  async function answer(id, ok) {
    if (!card || card.act.id !== id || card.busy) return;
    const mine = card, act = card.act;
    mine.busy = true;
    emit("card", { act, status: "sending" });
    clear(windowT);
    if (mode === "talk") mode = "over";
    refresh();
    try {
      const r = await send("/act", { id, ok });
      const message = ok ? r.message || r.said || { mission: "The agents are starting.", stop_agent: "The agent is stopped.", move_done: "Moved to Done.", deal_won: "Won." }[act.kind] || "Done." : "Not done. Nothing was changed.";
      emit("card", { act, status: ok ? "done" : "no", message, result: r.result });
      if (ok && (act.kind === "deal_won" || act.kind === "move_done")) globalThis.document?.dispatchEvent(new Event("arqab:saved")); // the screen behind it reads again
      if (card === mine) nextCard();
      if (ok && conv && !prefs.muted && !voice.talking) voice.say(message);
    } catch (e) {
      mine.busy = false;
      emit("card", { act, status: "failed", message: e.message });
    }
    settle();
  }
  function onAct(act) {
    // The kind decides, not the message: anything that is not known to be harmless waits for the owner.
    const needs_ok = !INSTANT.has(act.kind) || act.needs_ok === true;
    const a = { ...act, args: act.args || {}, needs_ok };
    emit("act", a);
    if (needs_ok) offer(a);
    else if (a.kind === "open" && /^#\/[\w\-./?=&%:]*$/.test(a.args.hash || "")) g.location && (g.location.hash = a.args.hash);
    else if (a.kind === "find" && a.args.q) g.location && (g.location.hash = `#/library/search?q=${encodeURIComponent(a.args.q)}`);
  }

  // ---------- server ----------
  function headers() {
    let t = null;
    try { t = store?.getItem("arqab_token"); } catch { /* private window */ }
    return { "Content-Type": "application/json", ...(t ? { Authorization: `Bearer ${t}` } : {}) };
  }
  async function call(path, body, signal) {
    let res;
    try { res = await request(`/api/jarvis${path}`, { method: "POST", headers: headers(), body: JSON.stringify(body), signal }); }
    catch (e) { if (e?.name === "AbortError") throw e; throw new Error("Can't reach your computer. It needs to be on and connected."); }
    if (res.status === 401 && g.location) { g.location.href = "/login"; throw new Error("Sign in again."); }
    if (!res.ok) { const b = await res.json().catch(() => ({})); throw new Error(b.error || `The request failed (${res.status}).`); }
    return res;
  }
  const send = async (path, body) => (await call(path, body)).json().catch(() => ({}));

  const asking = () => !!run && !run.done; // an answer is still coming; after that only the voice can be busy
  const busy = () => asking() || !voice.idle;
  // Voice first, then the server. Nothing between the call and cancel() waits for anything.
  function silence() {
    voice.stop();
    clear(tick);
    clear(holdT);
    const r = run;
    if (r && !r.done) {
      r.done = r.dead = true;
      r.stopped = r.turn ? send("/stop", { turn: r.turn }).catch(() => {}).finally(() => r.ctrl.abort()) : null;
      if (!r.turn) r.giveUp = later(() => r.ctrl.abort(), 10000); // its number arrives first, then it is stopped
      emit("done", { stopped: true, engine: r.engine });
    }
    refresh();
    return r?.stopped;
  }
  function hush() {
    const was = busy();
    silence();
    said = null;
    held = false;
    clear(settleT);
    broken = false;
    // Stopping an answer by voice or button usually comes with something to say. Stopping while listening means off.
    if (was && conv && prefs.follow && mode) openWindow(FOLLOW); else rest();
    refresh();
  }

  async function ask(text, { voice: byVoice = false } = {}) {
    text = String(text || "").trim();
    if (!text) return;
    if (!byVoice) {
      if (card?.shown && isYes(text)) return answer(card.act.id, true);
      if (card?.shown && isNo(text)) return answer(card.act.id, false);
      conv = false;
      clear(windowT);
      said = null;
      if (mode && mode !== "wait") prefs.handsfree ? (mode = "wait") : closeEars();
    }
    const stopping = busy() ? silence() : null;
    setAside();
    broken = false;
    clear(windowT);
    clear(settleT);
    const me = run = { at: now(), ctrl: new AbortController(), done: false, turn: null, engine: null, voice: byVoice };
    if (byVoice && prefs.follow) openEars("over"); else if (byVoice) prefs.handsfree ? (mode = "wait") : closeEars();
    refresh();
    emit("ask", { text, voice: byVoice });
    // The server hears "stop" before the next question, but is not waited for longer than this.
    if (stopping) await Promise.race([stopping, new Promise((r) => later(r, 250))]);
    if (me.dead) return;
    let ended = false;
    try {
      const res = await call("/say", { text, ...(thread ? { thread } : {}), ...(prefs.engine ? { engine: prefs.engine } : {}), view: g.location?.hash || "#/" }, me.ctrl.signal);
      const read = sse(), dec = new TextDecoder(), body = res.body.getReader();
      for (;;) {
        const { value, done } = await body.read();
        for (const [name, d] of read(done ? "\n\n" : dec.decode(value, { stream: true }))) {
          if (name === "start") {
            me.turn = d.turn;
            me.engine = d.engine;
            if (run === me) thread = d.thread || thread;
            if (me.dead) { clear(me.giveUp); send("/stop", { turn: d.turn }).catch(() => {}); me.ctrl.abort(); return; }
          }
          if (me.dead) continue;
          if (name === "delta") { me.first ??= now() - me.at; emit("delta", d); }
          else if (name === "say") { if (!prefs.muted) voice.say(d.text); }
          else if (name === "source") emit("source", d);
          else if (name === "act") onAct(d);
          else if (name === "done") { ended = true; me.done = true; emit("done", { ...d, engine: d.engine || me.engine, first_ms: d.first_ms ?? me.first, spoke_ms: me.spokeAt }); }
          else if (name === "error") { ended = true; me.done = true; fail(me, d.message || "Something went wrong.", d.fix); return; }
        }
        if (done || ended) break;
      }
      if (me.dead) return;
      if (!ended) { me.done = true; fail(me, "The answer broke off before it was finished."); return; }
      refresh();
      settle();
    } catch (e) {
      if (me.dead || e?.name === "AbortError") return;
      me.done = true;
      fail(me, e.message);
    }
  }
  function fail(me, message, fix = null) {
    if (run !== me) return;
    clear(windowT);
    failWith(message, fix);
    if (me.voice && !prefs.muted) voice.say(message);
    settle();
  }
  // The answer is complete and has been said: open the microphone for a follow-up, or rest.
  function settle() {
    if (busy() || (card?.busy)) return;
    if (mode === "talk") return;
    if (conv && prefs.follow && !broken && support().ok) { openWindow(card ? FOLLOW_CARD : FOLLOW); openEars("talk"); } else rest();
    refresh();
  }

  Object.assign(J, {
    ask: (text) => ask(text), listen, finish, hush, answer, shown, set, allow, notice, support, voices, voiceNow: () => choose(false),
    level: () => (voice.talking ? voice.level() : mode === "talk" ? ears.level() : 0),
    // Hear a voice before choosing it. Asking for an online one sends this one sentence to its maker.
    sample(v) {
      hush();
      rest();
      if (!synth) return;
      synth.cancel();
      later(() => { const u = J._sample = new Utterance("Good evening. Three things need you, and one of them is money."); u.voice = v; u.lang = v.lang; synth.speak(u); }, 60);
    },
    fresh() { hush(); setAside(); thread = null; },
    // Called once by the panel: look at the microphones and languages, and take up hands-free where it was left.
    async start() {
      synth?.getVoices?.();
      synth?.addEventListener?.("voiceschanged", () => emit("prefs", { key: "voices" }));
      nav.mediaDevices?.addEventListener?.("devicechange", countMics);
      await countMics();
      if (Rec && who) await checkLocal();
      if (prefs.handsfree) handsFree();
    },
  });
  Object.defineProperties(J, {
    state: { get: () => state }, prefs: { get: () => ({ ...prefs }) }, mic: { get: () => mode }, card: { get: () => card?.act || null },
    talking: { get: () => busy() }, where: { get: path }, hears: { get: () => ears.open }, maker: { value: who },
  });
  return J;
}

export const jarvis = createJarvis();
