// Speech in: the browser's recogniser, kept open for as long as it is wanted, and a real loudness meter beside it.

// A recogniser ends on its own after a while. Quick ends in a row mean something is wrong, not that nobody spoke.
const FATAL = new Set(["not-allowed", "service-not-allowed", "audio-capture", "network", "language-not-supported"]);

export function createEars({ Rec, media, AudioCtx, now, later, clear, phone, on }) {
  let rec = null, want = false, opt = {}, session = 0, bad = 0, again = null, blank = 0;
  let meter = null, metering = false;

  // Loudness comes from the microphone itself. On phones the recogniser needs the microphone alone, so there is no meter there.
  async function openMeter() {
    if (meter || metering || phone || !media?.getUserMedia || !AudioCtx) return;
    metering = true;
    try {
      const stream = await media.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: false } });
      if (!want) { stream.getTracks().forEach((t) => t.stop()); return; }
      const ctx = new AudioCtx(), node = ctx.createAnalyser();
      node.fftSize = 1024;
      ctx.createMediaStreamSource(stream).connect(node);
      ctx.resume?.();
      meter = { stream, ctx, node, data: new Float32Array(node.fftSize) };
    } catch (e) {
      if (e?.name === "NotFoundError" && want) fatal("audio-capture");
      else if (e?.name === "NotAllowedError" && want) fatal("not-allowed");
    } finally { metering = false; }
  }
  function closeMeter() {
    if (!meter) return;
    meter.stream.getTracks().forEach((t) => t.stop());
    meter.ctx.close?.();
    meter = null;
  }
  function fatal(why) { close(); on.error(why); }

  function start() {
    again = null;
    if (rec || !want) return;
    const me = rec = new Rec(), id = ++session, began = now(), seen = new Set();
    let ok = false;
    me.lang = opt.lang;
    me.continuous = !phone; // Android repeats itself in continuous mode
    me.interimResults = true;
    if (opt.local) {
      me.processLocally = true;
      // Only the on-device recogniser takes hints; the online one refuses to start with them.
      try { if (opt.Phrase && "phrases" in me) me.phrases = [new opt.Phrase("Arqab", 6)]; } catch { /* not on this version */ }
    }
    me.onaudiostart = () => { if (rec === me) { ok = true; on.live(); } };
    me.onresult = (e) => {
      if (rec !== me) return;
      ok = true;
      for (let i = e.resultIndex; i < e.results.length; i++) {
        const r = e.results[i], text = (r[0]?.transcript || "").trim();
        if (text) { blank = 0; on.result({ key: `${id}:${i}`, text, final: r.isFinal }); }
        // Some services answer a sound with an empty result, again and again. Say so instead of looking deaf.
        else if (r.isFinal && !seen.has(i)) { seen.add(i); if (++blank === 4) on.blank?.(); }
      }
    };
    me.onerror = (e) => {
      if (rec !== me) return;
      if (e.error === "phrases-not-supported") { opt.Phrase = null; return; }
      if (FATAL.has(e.error)) fatal(e.error);
    };
    me.onend = () => {
      if (rec !== me) return;
      rec = null;
      if (!want) { closeMeter(); on.end(); return; }
      bad = !ok || now() - began < 700 ? bad + 1 : 0;
      if (bad >= 4) return fatal("dropped");
      again = later(start, bad ? 300 * bad : 0);
    };
    try { me.start(); } catch { rec = null; again = later(start, 200); }
  }
  function close() {
    want = false;
    bad = 0;
    clear(again);
    const r = rec;
    rec = null;
    try { r?.abort(); } catch { /* it was not running */ }
    closeMeter();
  }

  return {
    get open() { return want; },
    get metered() { return !!meter; },
    async start(o) {
      Object.assign(opt, o);
      if (want) return;
      want = true;
      bad = blank = 0;
      // The meter first when the browser still has to ask: two questions at once would hide each other.
      if (o.asks) await openMeter(); else openMeter();
      start();
    },
    // Stop taking sound, but let the last words come through; `on.end` follows.
    finish() {
      want = false;
      clear(again);
      if (rec) { try { rec.stop(); return; } catch { rec = null; } }
      closeMeter();
      on.end();
    },
    close,
    // Real loudness, 0..1: -55 dB is silence, -10 dB is a raised voice.
    level() {
      if (!meter) return 0;
      meter.node.getFloatTimeDomainData(meter.data);
      let sum = 0;
      for (const v of meter.data) sum += v * v;
      const db = 10 * Math.log10(sum / meter.data.length + 1e-12);
      return Math.max(0, Math.min(1, (db + 55) / 45));
    },
  };
}
