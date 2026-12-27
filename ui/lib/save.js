// Saving that outlives the page. Every press has a number of its own, and an Undo names the press it takes back, so an Undo never
// waits for the answer to the first one: whichever reaches the server first, what was undone is not done (src/answers.rs, Turn).
// It is sent even when you leave right after pressing. What was on its way when the page closed is noted in this browser and settled
// when Arqab is opened next: sent again if it is fresh, and otherwise said to you, never dropped without a word.
import { AuthError, post } from "./api.js";

// The toast needs a page; this file is also read where there is none.
const toast = (...a) => import("./ui.js").then((m) => m.toast(...a), () => {});

const KEY = "arqab_unsent", FRESH = 10 * 60e3, OLD = 7 * 864e5, own = new Set(), line = new Set();
export const newId = () => [...crypto.getRandomValues(new Uint8Array(12))].map((x) => x.toString(16).padStart(2, "0")).join("");
const read = () => { try { const l = JSON.parse(localStorage.getItem(KEY)); return Array.isArray(l) ? l : []; } catch { return []; } };
const write = (l) => { try { if (l.length) localStorage.setItem(KEY, JSON.stringify(l.slice(-40))); else localStorage.removeItem(KEY); } catch { /* private mode: it is still sent */ } };
const forget = (id) => write(read().filter((x) => x.id !== id));

// A browser lets a request outlive its page only while it is small.
const go = (r) => { const body = JSON.stringify(r.body); return post(r.path, r.body, { headers: { "x-arqab-change": r.id, ...(r.undoes ? { "x-arqab-undoes": r.undoes } : {}) }, ...(body.length < 50000 ? { keepalive: true } : {}) }); };

// `what` is how it is named if it could not be saved: "Undo: Won: Tandemoose". `after`: a promise it waits for, so changes arrive in
// order; leaving the page ends the wait.
export function press(path, body, { id = newId(), undoes = null, what = "", after = null } = {}) {
  const r = { id, path, body, undoes, what, at: Date.now() };
  own.add(id); write([...read(), r]);
  const wait = after && new Promise((ok) => { const now = () => { line.delete(now); ok(); }; line.add(now); after.then(now, now); });
  // The page is here to say what became of it, so the note is no longer needed either way.
  return (wait ? wait.then(() => go(r)) : go(r)).finally(() => forget(id));
}
const leave = () => { for (const now of [...line]) now(); };
globalThis.addEventListener?.("pagehide", leave);
globalThis.document?.addEventListener?.("visibilitychange", () => { if (document.hidden) leave(); });

// What an earlier page left behind. Ask before reading what it may change.
let busy = null;
export const leftover = (now = Date.now()) => (busy ||= settle(now).finally(() => { busy = null; }));
async function settle(now) {
  for (const r of read().filter((x) => !own.has(x.id))) {
    if (!r.path || now - r.at > OLD) { forget(r.id); continue; }
    const what = r.what || "your last change", again = () => press(r.path, r.body, r).then(() => { toast(`Saved now: ${what}`); document.dispatchEvent(new Event("arqab:saved")); }, (e) => { if (e instanceof AuthError) location.href = "/login"; else toast(`Not saved: ${what}. ${e.message}`, { error: true }); });
    // Much may have changed since: then it is yours to say.
    if (now - r.at > FRESH) { forget(r.id); toast(`This was not confirmed as saved: ${what}`, { action: "Save it now", ms: 20000, onAction: again }); continue; }
    try { await go(r); forget(r.id); if (r.undoes) toast(`Saved: ${what}`); }
    catch (e) {
      if (e instanceof AuthError) return; // it stays until you are signed in
      if (!e.offline) forget(r.id);
      toast(`Not saved: ${what}. ${e.message}`, { error: true, ms: 20000, action: "Try again", onAction: again });
      if (e.offline) return;
    }
  }
}
