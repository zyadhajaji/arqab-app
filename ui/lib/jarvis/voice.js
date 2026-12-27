// Speech out: a queue of sentences, one at a time, that can go silent at once and pick up where it left off.

export function createVoice({ synth, Utterance, now, later, clear, choose, on }) {
  let queue = [], live = null, held = null, talking = false, quietAt = -1e9, cancelAt = -1e9, watch = null, localOnly = false, spoken = [];

  const silence = () => { clear(watch); live = null; cancelAt = now(); synth?.cancel(); };
  function quiet() {
    if (!talking) return;
    talking = false;
    quietAt = now();
    on.quiet?.();
  }
  function next() {
    if (live || held !== null) return;
    if (!queue.length) return quiet();
    // Some browsers drop a sentence handed over in the same breath as cancel().
    const wait = 60 - (now() - cancelAt);
    if (wait > 0) { clear(watch); watch = later(next, wait); return; }
    const text = queue.shift(), u = new Utterance(text), voice = choose(localOnly);
    const me = live = { u, text, voice, started: false, at: 0, word: 0, len: 0, wordAt: null };
    if (voice) { u.voice = voice; u.lang = voice.lang; }
    u.rate = 1.04;
    u.onstart = () => {
      if (live !== me) return;
      Object.assign(me, { started: true, at: now() });
      spoken = spoken.filter((s) => now() - s.at < 15000).concat({ text, at: now() });
      clear(watch);
      watch = later(() => { if (live === me) { silence(); next(); } }, 6000 + text.length * 160); // a voice that never says it finished
      if (!talking) { talking = true; on.sound?.(); }
      on.sentence?.(text);
    };
    u.onboundary = (e) => {
      if (live !== me || (e.name && e.name !== "word")) return;
      me.word = e.charIndex;
      me.len = e.charLength || /^\S*/.exec(text.slice(e.charIndex))[0].length;
      me.wordAt = now();
    };
    u.onend = () => { if (live !== me) return; clear(watch); live = null; next(); };
    u.onerror = (e) => { if (live === me) failed(me, e.error); };
    clear(watch);
    watch = later(() => { if (live === me && !me.started) failed(me, "no-start"); }, 5000);
    if (synth.paused) synth.resume();
    synth.speak(u);
  }
  function failed(me, why) {
    silence();
    // An online voice needs the internet. One from this computer says the same sentence instead.
    if (why !== "not-allowed" && me.voice && !me.voice.localService && !localOnly) { localOnly = true; queue.unshift(me.text); return next(); }
    queue = [];
    quiet();
    on.fail?.(why);
  }

  return {
    get talking() { return talking; },
    get held() { return held !== null; },
    get idle() { return !talking && !live && !queue.length && held === null; },
    // How long ago the last sound left the speakers.
    sinceQuiet: () => (talking && held === null ? 0 : now() - quietAt),
    recent: () => spoken.filter((s) => now() - s.at < 15000).map((s) => s.text).join(" "),
    say(text) { const t = String(text || "").trim(); if (!t || !synth) return; queue.push(t); next(); },
    stop() {
      const was = talking || live || held !== null;
      queue = [];
      held = null;
      if (!was) return;
      silence();
      if (talking) { talking = false; quietAt = now(); }
    },
    // Quiet for a moment, keeping its place, while we find out whether somebody is really talking.
    hold() {
      if (!talking || held !== null) return false;
      held = live ? live.text.slice(live.word) : "";
      silence();
      quietAt = now();
      return true;
    },
    resume() {
      if (held === null) return;
      if (held) queue.unshift(held);
      held = null;
      next();
    },
    // 0..1. The browser gives no sound signal for its own voice, so this is TIMED, NOT MEASURED: each word the voice
    // reports (its boundary events) opens a short pulse, longer for longer words. A voice that reports no words
    // gets a steady middle value, because "it is talking" is then all we know.
    level() {
      if (!live?.started || held !== null) return 0;
      if (live.wordAt === null) return now() - live.at > 600 ? 0.3 : 0.15;
      const t = now() - live.wordAt, len = Math.min(live.len || 1, 10), dur = 90 + len * 55;
      return (0.4 + len * 0.05) * Math.min(1, t / 40 + 0.3) * Math.exp(-Math.max(0, t - dur * 0.4) / (dur * 0.6));
    },
  };
}
