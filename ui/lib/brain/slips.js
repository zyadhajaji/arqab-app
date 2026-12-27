// What slips: the one question the Map answers, and the order in which Projects lights its one cell. The server works it out
// (`slips` in src/jarvis/own.rs), money first, and the ask bar reads the same: { line, rows, deals }. No page draws its own.
import { api } from "../api.js";
import { dueText } from "../money/format.js";
import { pulse } from "../pulse.js";
const DAY = 86400;
export const quietDays = (at, now) => (at ? Math.max(0, Math.floor((now - at) / DAY)) : null);
export const shortWork = (at, now) => { const d = quietDays(at, now); return d === null ? "No work yet" : d === 0 ? "Today" : d === 1 ? "Yesterday" : `${d} days ago`; }; // in a small cell
export const lastWork = (at, now) => { const d = quietDays(at, now); return d === null ? "No work seen yet" : d === 0 ? "Worked on today" : d === 1 ? "Worked on yesterday" : `Last work ${d} days ago`; };
// The day in the app's one wording, where it stands first in a line: "Due tomorrow", "Was due 25 Dec".
export const dueWords = (iso, today) => dueText(iso, today).replace(/^./, (c) => c.toUpperCase());

// Asked while an answer is on its way, it is asked once more after that, so the last word is never an old one.
let on = null, again = false;
export function askSlips() {
  if (on) { again = true; return on; }
  const go = () => api("/slips").then((v) => { if (!again) return v; again = false; return go(); });
  on = go().finally(() => { on = null; again = false; });
  return on;
}
// `fn(slips)` now, whenever what waits for you changes, and once a minute, for as long as `root` is on the page.
export function watchSlips(fn, root) {
  let was = null;
  const ask = () => askSlips().then((v) => { if (root.isConnected) fn(v); }, () => {}), seen = (p) => { const k = JSON.stringify([p?.needs_you, p?.replies, p?.changes].map((l) => (l || []).map((n) => `${n.id}@${n.since}`))); if (p && k !== was) { was = k; ask(); } };
  pulse.on(seen, root); ask();
  const each = setInterval(() => { if (!root.isConnected) clearInterval(each); else if (!document.hidden) ask(); }, 60000);
  return ask;
}
