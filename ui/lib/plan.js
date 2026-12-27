// The plan's pages, in the owner's order, and how a page is cut into parts. An older server has none: then there is no
// link to it anywhere.
import { AuthError, api } from "./api.js";
import { newId } from "./save.js";

let job = null;
export function planPages(fresh) {
  if (fresh || !job) job = api("/plan").then((l) => (Array.isArray(l) ? l.filter((p) => p?.id && typeof p.text === "string").sort((a, b) => (a.order ?? 1e6) - (b.order ?? 1e6)) : []), (e) => { job = null; if (e instanceof AuthError || e.offline) throw e; return Object.assign([], { failed: e.status !== 404 }); }); // an older Arqab has no plan: that is not a failure
  return job;
}
// ---------- names ----------
// One short word or two for the row of names. The four that make the plan have fixed ones; the rest shorten their title.
const NAMES = { week: "Now", vision: "Vision", goals: "Goals", projects: "Projects" };
export function shortName(page) {
  if (NAMES[page.kind]) return NAMES[page.kind];
  const t = String(page.title || page.id).replace(/^the\s+/i, "").split(/,|:|\s+(?:for|ready|to|of)\s+/i)[0].trim();
  return t.charAt(0).toUpperCase() + t.slice(1);
}
// The plan itself first, then what helps it grow: two groups, told apart by `kind`.
export function groups(pages) {
  const plan = pages.filter((p) => p.kind !== "growth"), growth = pages.filter((p) => p.kind === "growth");
  plan.name = "The plan"; growth.name = "Finding clients";
  return [plan, growth].filter((g) => g.length);
}

// ---------- parts ----------
// A job starts at the edge of the page. Whatever is indented under it is its help (lib/help.js), never a job of its own.
export const BOX = /^[-*+] \[([ xX])\](?:\s|$)/;
// Which lines are inside a code block, its fences included. An indented block that was never closed ends where the indent does.
export function inCode(lines) {
  let on = false, dent = false;
  return lines.map((l) => {
    const f = /^\s*```/.test(l); if (on && dent && /^\S/.test(l) && !f) on = false;
    const was = on; if (f) { on = !on; if (on) dent = /^\s/.test(l); } return was || f;
  });
}
// A page to read aloud: lines alone in [brackets] say what to click. It is set large, one line a breath.
export const isScript = (text) => (String(text ?? "").match(/^\[[^\]\n]+\]\s*$/gm) || []).length >= 3 && !/^[-*+] \[[ xX]\]/m.test(text);
// `skipped` is the server's list for the page: those lines are neither done nor open.
// { heading, intro: { from, text }, parts: [{ title, note, from, text, total, left, ticks }] }. `from` is the line `text` starts at.
export function cutUp(text, skipped) {
  const lines = String(text ?? "").replace(/\r/g, "").split("\n"), out = { heading: "", intro: null, parts: [] };
  const code = inCode(lines); let start = 0, cur = null;
  const close = (end) => {
    const own = lines.slice(start, end), piece = { ...(cur || {}), from: start, text: own.join("\n") };
    piece.ticks = own.flatMap((l, i) => { const m = !code[start + i] && BOX.exec(l); return m ? [{ line: start + i, done: m[1] !== " " || !!skipped?.some((x) => x.line === start + i + 1) }] : []; });
    piece.total = piece.ticks.length; piece.left = piece.ticks.filter((t) => !t.done).length;
    if (cur) out.parts.push(piece); else out.intro = piece;
  };
  lines.forEach((l, i) => {
    if (code[i]) return;
    if (!out.heading && !cur && /^# /.test(l)) { out.heading = l.slice(2).trim(); return; }
    const m = /^##\s+(.*)$/.exec(l);
    if (!m) return;
    close(i);
    const [, title, note = ""] = /^(.*?)\s*(?:\(([^()]*)\))?\s*$/.exec(m[1]);
    cur = { title: title || m[1], note: title ? note : "" };
    start = i + 1;
  });
  close(lines.length);
  return out;
}
// A page with many parts and things to tick shows only the next one open. Short pages and pages to read stay whole.
export const folds = (parts) => parts.length >= 6 && parts.some((p) => p.total);
// Where each part stands: "done" (all of it ticked), "next" (the first with something open), or "later".
export function stand(parts) {
  const next = parts.findIndex((p) => p.left);
  return parts.map((p, i) => (p.total && !p.left ? "done" : i === next ? "next" : "later"));
}
export const countOf = (p) => (p.left && p.left < p.total ? `${p.left} left` : p.note || (p.total > 1 ? `${p.total} to do` : ""));

// ---------- ticking ----------
// The box is ticked at once, with Undo, and saved after; what could not be saved is taken back and said. An Undo does not wait for the
// answer to the tick, so it can't be lost by leaving. `line` counts from 0. `save(page, line, was, on, { id, undoes, what })` is
// saveTick of next.js: `was` is that whole line as it was shown, and if the file says something else by now nothing is changed.
// What save returns is the page as the server has it now: a step on Money may have changed other lines of it too.
//   draw() shows page.text again      tell(text, options) is the toast      signedOut() leaves for the sign-in page
export function ticker(page, { draw, tell, signedOut = () => {}, save, reread = () => planPages(true) }) {
  let chain = Promise.resolve(), waiting = 0, crossed = false; // crossed: a tick and its Undo were on the way at once
  function put(line, on) {
    const lines = page.text.split("\n"), was = lines[line];
    lines[line] = was.replace(/\[[ xX]\]/, on ? "[x]" : "[ ]");
    page.text = lines.join("\n");
    draw();
    return was;
  }
  const taken = new Set(); // what was undone
  return function mark(line, on, undoes = null, what = "") {
    const was = put(line, on), id = newId();
    if (undoes) { taken.add(undoes); crossed ||= waiting > 0; }
    waiting++;
    if (!undoes) tell(on ? "Done." : "Open again.", { action: "Undo", onAction: () => mark(line, !on, id, what) });
    const sent = undoes ? Promise.resolve().then(() => save(page, line, was, on, { id, undoes, what: `Undo${what ? `: ${what}` : ""}` })) : chain.then(() => save(page, line, was, on, { id, what }));
    const job = sent.finally(() => waiting--).then(async (now) => {
      // Two answers that crossed say different things: the page as it is now has the word.
      if (!waiting && crossed) { crossed = false; now = (await Promise.resolve().then(reread).catch(() => [])).find((p) => p.id === page.id); }
      // A later tick is still on its way: its own answer will have all of them.
      if (!waiting && now?.id === page.id && typeof now.text === "string") { const other = now.text !== page.text; Object.assign(page, { text: now.text, skipped: now.skipped }); if (other) draw(); }
    }, async (e) => {
      if (e instanceof AuthError) return signedOut();
      if (taken.has(id)) return; // undone already, so there is nothing to put back
      put(line, !on);
      const now = (await Promise.resolve().then(reread).catch(() => [])).find((p) => p.id === page.id); // it may have been rewritten meanwhile
      if (now) { page.text = now.text; page.skipped = now.skipped; draw(); }
      tell(e.status === 409 ? "Not saved: this page was changed meanwhile. The new one is here now, tick it again." : `${undoes ? "Not undone" : "Not saved"}. ${e.message}`, { error: true, ...(e.status === 409 ? {} : { action: "Try again", onAction: () => mark(line, on, undoes, what) }) });
    });
    chain = Promise.allSettled([chain, job]);
    return job;
  };
}
// A heading that only says that something comes now, or after it.
export const onlyOrder = (t) => /^(?:first|now|today|next|then|after that|later|this week|start here|do this first)[.:]?$/i.test(String(t || "").trim());
