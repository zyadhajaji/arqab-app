// The one live connection. Every screen that shows agents subscribes here; nothing else opens a stream or polls /pulse.
//   const off = pulse.on((p) => { ... });   p = the /pulse snapshot, or null before the first one
//   pulse.now  latest snapshot      pulse.link  "live" | "polling" | "off"
// Subscribing inside a view: pass its root element and the listener drops itself when that screen is gone.
import { api } from "./api.js";

const subs = new Set();
let es = null, timer = 0, tries = 0;
export const pulse = {
  now: null, link: "off",
  on(fn, root) { const s = { fn, root }; subs.add(s); if (this.now) fn(this.now); start(); return () => subs.delete(s); },
};
// An hour without a word is not work, whatever the log says: the server leaves it out of its count (SILENT in pulse.rs),
// so every page here does too, and the number in the header is the number you see.
export const silent = (a) => (a.state === "working" || a.state === "waiting") && a.age > 3600;
// One-line quotes read as sentences: no Markdown marks.
const plain = (t) => t && t.replace(/\*\*|__|`+/g, "").replace(/^[#>\s-]+/, "");
function emit(p) {
  if (p && p !== pulse.now) {
    if (!Array.isArray(p.agents)) p = pulse.now; // not a snapshot (a restart, a sign-in page): keep the last one
    else for (const a of p.agents) { a.last_text = plain(a.last_text); if (silent(a)) a.state = "stuck"; }
  }
  pulse.now = p;
  for (const s of subs) {
    if (s.root && !s.root.isConnected) { subs.delete(s); continue; }
    try { s.fn(p); } catch (e) { console.error(e); }
  }
}
async function poll() {
  clearTimeout(timer);
  try { const p = await api("/pulse"); pulse.link = "polling"; emit(p); } catch { pulse.link = "off"; emit(pulse.now); }
  timer = setTimeout(poll, document.hidden ? 15000 : 3000);
}
function start() {
  if (es || timer) return;
  if (!("EventSource" in window)) return void poll();
  es = new EventSource("/api/pulse/stream");
  es.addEventListener("pulse", (e) => { tries = 0; pulse.link = "live"; clearTimeout(timer); timer = 0; emit(JSON.parse(e.data)); });
  es.onerror = () => {
    pulse.link = "off";
    es.close(); es = null;
    // A few retries on the stream, then plain polling.
    if (++tries < 4) timer = setTimeout(() => { timer = 0; start(); }, 1000 * tries);
    else poll();
  };
}

// A browser allows six connections per site, and every open tab holds one here: hand it back when the
// tab closes or has been out of sight for a minute, and pick up again when it is looked at.
function pause() { es?.close(); es = null; clearTimeout(timer); timer = 0; }
let away = 0;
addEventListener("pagehide", pause);
addEventListener("pageshow", (e) => { if (e.persisted && subs.size) start(); });
document.addEventListener("visibilitychange", () => {
  clearTimeout(away);
  if (document.hidden) away = setTimeout(pause, 60000);
  else if (subs.size) { tries = 0; start(); }
});

// ---------- words and shapes shared by every screen ----------
export const STATE = {
  working: { word: "working", mark: "▶" }, waiting: { word: "has a question", mark: "!" }, your_turn: { word: "finished its turn", mark: "✓" }, reply: { word: "waiting for your reply", mark: "!" },
  answered: { word: "answered", mark: "✓" }, stopped: { word: "stopped", mark: "×" }, lost: { word: "went silent", mark: "·" },
  stuck: { word: "went quiet", mark: "×" }, done: { word: "done", mark: "✓" }, idle: { word: "idle", mark: "·" },
};
export const stateTag = (s) => `<span class="state s-${s}"><i aria-hidden="true">${STATE[s]?.mark || "·"}</i>${STATE[s]?.word || s}</span>`;
export function dur(s) {
  if (!Number.isFinite(s) || s < 0) return "";
  if (s < 60) return `${Math.floor(s)}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${String(Math.floor(s % 60)).padStart(2, "0")}s`;
  return `${Math.floor(s / 3600)}h ${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}m`;
}
export const kilo = (v) => (v == null ? "—" : v >= 1e6 ? `${(v / 1e6).toFixed(1)}M` : v >= 1e4 ? `${Math.round(v / 1e3)}K` : v >= 1e3 ? `${(v / 1e3).toFixed(1)}K` : String(Math.round(v)));
// 30 minutes of work as blades of grass: one blade per minute, taller = more going on.
export function blades(list, { w = 120, h = 22, cls = "" } = {}) {
  const v = list?.length ? list : Array(30).fill(0), top = Math.max(4, ...v), step = w / v.length;
  const d = v.map((n, i) => { if (!n) return ""; const x = i * step + step / 2, y = h - Math.max(2, (n / top) * (h - 2)), lean = ((i * 7) % 5 - 2) * 0.5; return `M${x.toFixed(1)} ${h}Q${x.toFixed(1)} ${((h + y) / 2).toFixed(1)} ${(x + lean).toFixed(1)} ${y.toFixed(1)}`; }).join("");
  return `<svg class="blades ${cls}" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" role="img" aria-label="Activity over the last 30 minutes"><path d="M0 ${h - 0.5}H${w}" class="soil"/><path d="${d}"/></svg>`;
}
