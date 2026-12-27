// The listening rules, as plain functions: what counts as yes, as "Arqab", as its own echo; and which voice is best.

const fold = (s) => String(s ?? "").normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/['’]/g, "");
export const tokens = (s) => fold(s).match(/[\p{L}\p{N}]+/gu) || [];
const phrase = (s) => tokens(s).join(" ");

const YES = new Set(["yes", "yeah", "yep", "yup", "yes please", "yes do it", "yes do that", "yeah do it", "do it", "go ahead", "yes go ahead", "yeah go ahead", "go for it", "yes go for it", "yes confirm", "confirm", "ok do it", "okay do it", "please do it"]);
const NO = new Set(["no", "nope", "no thanks", "no thank you", "not now", "no not now", "cancel", "cancel it", "cancel that", "dont", "dont do it", "no dont", "no dont do it", "do not do it", "never mind", "nevermind"]);
const STOP = new Set(["stop", "stop it", "stop talking", "stop stop", "ok stop", "okay stop", "quiet", "be quiet", "hush", "shut up", "enough", "thats enough", "ok enough", "wait", "pause", "silence"]);

// The whole utterance has to be the word: "yes but not that one" is a sentence for the assistant, not a yes.
const whole = (set) => (text) => { const w = wake(text); return set.has(phrase(w.woke ? w.rest : text)); };
export const isYes = whole(YES), isNo = whole(NO), isStop = whole(STOP);

// Speech engines don't know the word "Arqab"; these are the ways they write it down (after c, ck and q become k).
const NAMES = new Set(["arkab", "arkabb", "arkap", "arkob", "arkub", "arkeb", "arkup", "arkabs", "erkab", "orkab", "ourkab", "arekab", "rkab", "aarkab", "arkaab"]);
const sound = (w) => w.replace(/ck|c|q/g, "k");
const HEY = new Set(["hey", "hi", "hello", "ok", "okay", "yo"]);
// The name only counts at the start of what was said. `rest` keeps the original spelling.
export function wake(text) {
  const s = String(text ?? ""), words = [...s.matchAll(/[\p{L}\p{N}'’]+/gu)].slice(0, 3);
  const at = words.length && HEY.has(fold(words[0][0])) ? 1 : 0;
  for (const n of [1, 2]) {
    const part = words.slice(at, at + n);
    if (part.length < n || !NAMES.has(sound(part.map((m) => fold(m[0])).join("")))) continue;
    const last = part[n - 1];
    return { woke: true, rest: s.slice(last.index + last[0].length).replace(/^[\s,.!?:;–-]+/, "").trim() };
  }
  return { woke: false, rest: s.trim() };
}

export const saysName = (text) => tokens(text).some((w) => NAMES.has(sound(w)));

// One letter apart is close enough for a microphone hearing a loudspeaker.
function near(a, b) {
  if (a === b) return true;
  if (Math.min(a.length, b.length) < 4 || Math.abs(a.length - b.length) > 1) return false;
  let i = 0, j = a.length - 1, k = b.length - 1;
  while (i < a.length && a[i] === b[i]) i++;
  while (j >= i && k >= i && a[j] === b[k]) { j--; k--; }
  return j - i < 1 && k - i < 1;
}
// Takes its own voice out of what the microphone heard. `spoken` is what it just said out loud.
// Returns the words that are left, "" when all of it was echo.
export function withoutEcho(text, spoken) {
  const own = [...new Set(tokens(spoken))], s = String(text ?? "");
  if (!own.length) return s.trim();
  const words = [...s.matchAll(/[\p{L}\p{N}'’]+/gu)];
  const heard = words.map((m) => fold(m[0])), isName = (w) => NAMES.has(sound(w));
  const mine = (w) => own.some((o) => near(o, w) || (isName(o) && isName(w)));
  // "Crumbledesk" comes back as "crumble desk", "Arqab" as "our cab": two words may be one of its own.
  const echo = heard.map((w) => mine(w));
  for (let i = 1; i < heard.length; i++) if (mine(heard[i - 1] + heard[i])) echo[i - 1] = echo[i] = true;
  let hits = 0, cut = 0;
  echo.forEach((e, i) => { if (e && ++hits / (i + 1) >= 0.7) cut = i + 1; });
  if (cut >= words.length) return "";
  const rest = s.slice(words[cut].index).trim();
  // One or two misheard words at the end of a long echo are still echo, unless they are an order.
  const few = words.length - cut < 3 && hits / words.length >= 0.8;
  return few && !isStop(rest) && !isYes(rest) && !isNo(rest) ? "" : rest;
}

// Server-sent events from a fetch body: feed it text, get [name, data] pairs back.
export function sse() {
  let buf = "";
  return (chunk) => {
    buf = (buf + chunk).replace(/\r\n/g, "\n");
    const out = [], parts = buf.split("\n\n");
    buf = parts.pop();
    for (const p of parts) {
      let name = "", data = [];
      for (const line of p.split("\n")) {
        if (line.startsWith("event:")) name = line.slice(6).trim();
        else if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
      }
      if (!data.length) continue;
      try { const d = JSON.parse(data.join("\n")); out.push([name || d.type || "", d]); } catch { /* a broken line is not worth the rest of the answer */ }
    }
    return out;
  };
}

// ---------- voices ----------
const base = (l) => String(l || "").toLowerCase().split(/[-_]/)[0];
const isNatural = (v) => /natural|neural|premium|enhanced|siri/i.test(v.name);
function score(v, lang) {
  let s = isNatural(v) ? 100 : /google/i.test(v.name) ? 40 : 10;
  if (String(v.lang).replace("_", "-").toLowerCase() === String(lang).toLowerCase()) s += 20;
  if (/\b(ana|maisie)\b/i.test(v.name)) s -= 60; // children's voices
  if (/espeak|compact/i.test(v.name)) s -= 30;
  return s + (v.default ? 1 : 0);
}
// Best first. An online voice sends the words it reads to its maker, so callers can leave those out.
export function rankVoices(voices, lang = "en-US", { online = true } = {}) {
  const all = [...voices].filter((v) => online || v.localService);
  const mine = all.filter((v) => base(v.lang) === base(lang));
  return (mine.length ? mine : all).sort((a, b) => score(b, lang) - score(a, lang) || a.name.localeCompare(b.name));
}
// "Microsoft Ava Online (Natural) - English (United States)" -> "Ava, United States, natural"
export function voiceName(v) {
  const m = /^(?:Microsoft |Google )?(.+?)(?: Online)?(?: \(Natural\))?(?: - [^(]+(?:\((.+)\))?)?$/.exec(v.name);
  return [m?.[1] || v.name, m?.[2], isNatural(v) ? "natural" : ""].filter(Boolean).join(", ");
}

// ---------- "somebody is talking over me" ----------
// Listens to loudness alone, so it can react before a single word is recognised.
// The first moments of its own voice teach it how loud the echo is; only something clearly louder, and lasting, counts.
export function createGate({ learn = 500, need = 3, over = 1.5, floor = 0.22 } = {}) {
  let from = null, echo = 0, run = 0;
  return {
    start(now) { from = now; echo = 0; run = 0; },
    harder() { floor *= 1.4; run = 0; },
    feed(level, now) {
      if (from === null) return false;
      if (now - from < learn) { echo = Math.max(echo, level); return false; }
      if (level > Math.max(floor, echo * over)) return ++run >= need;
      run = 0;
      echo = Math.max(echo * 0.999, level);
      return false;
    },
  };
}
