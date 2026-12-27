// What a builder changed, to read on a phone, and the one press that takes it into the project (src/swarm/take.rs).
// Nothing is taken without that press, and the server says why when it can't be. The rules up here have no DOM, so node can test them.
import { enc, esc, n } from "../util.js";

// The lines of a patch: { k: "new" | "old" | "same" | "at", n, text }. `n` is the line's number in the file as it will be, or was.
export function linesOf(patch) {
  const out = []; let was = 0, is = 0, on = false;
  for (const l of String(patch || "").split("\n")) {
    const at = /^@@+ -(\d+)(?:,\d+)? \+(\d+)/.exec(l);
    if (at) { was = +at[1]; is = +at[2]; on = true; out.push({ k: "at", n: is || was, text: "" }); }
    else if (!on || l.startsWith("\\")) continue; // "\ No newline at end of file"
    else if (l[0] === "+") out.push({ k: "new", n: is++, text: l.slice(1) });
    else if (l[0] === "-") out.push({ k: "old", n: was++, text: l.slice(1) });
    else { out.push({ k: "same", n: is++, text: l.slice(1) }); was++; }
  }
  while (out.length && out.at(-1).k === "same" && !out.at(-1).text) out.pop(); // the patch's own last line end
  return out;
}
const HOW = { new: "New file", removed: "Removed" }, SIGN = { new: "+", old: "−" }, SAID = { new: "added", old: "taken out" };
export function sumOf(f) {
  if (f.hidden) return "Not shown, it may hold passwords";
  const all = linesOf(f.patch), more = all.filter((l) => l.k === "new").length, less = all.filter((l) => l.k === "old").length;
  if (!more && !less) return HOW[f.how] || "Not a text file";
  const what = [more && `${n(more, "line")} added`, less && `${less}${more ? "" : ` ${less === 1 ? "line" : "lines"}`} taken out`].filter(Boolean).join(", ");
  return f.how === "new" ? `New file, ${n(more, "line")}` : f.how === "removed" ? `Removed, ${n(less, "line")}` : what;
}
const lineHtml = (l, i) => (l.k === "at" ? (i ? `<li class="at">Further down, line ${l.n}</li>` : "") : `<li class="${l.k}"><i aria-hidden="true">${SIGN[l.k] || ""}</i><code>${SAID[l.k] ? `<span class="sr">${SAID[l.k]}: </span>` : ""}${esc(l.text) || " "}</code></li>`);
export const fileHtml = (f, open) => `<details class="fold chg-f"${open ? " open" : ""}><summary><b>${esc(f.path)}</b> <span class="meta">${sumOf(f)}</span></summary>${f.patch ? `<ol class="chg-l sheetlet" tabindex="0" aria-label="The change in ${esc(f.path)}">${linesOf(f.patch).map(lineHtml).join("")}</ol>${f.cut ? `<p class="hint">Only the beginning is shown.</p>` : ""}` : ""}</details>`;

// Whether the page itself says this refusal already.
export const saysIt = (c, why) => !!c?.why_not && c.why_not === why;
// `c` is the body of GET /swarm/change. Nothing to say for an agent that changed no file.
export function changeHtml(c, { busy = "", open = true } = {}) {
  if (!c?.files?.length) return "";
  const all = c.files.length + (c.more || 0), to = c.project || "your project";
  const by = c.by?.[0], off = busy ? " disabled" : "", again = `<button class="ghost" type="button" data-do="look"${off}>Look again</button>`;
  // Lines of another agent in the way come out first; your own never do.
  const first = by ? `<button class="btn" type="button" data-do="first" data-id="${esc(by.id)}" data-title="${esc(by.title)}"${off}>${busy ? "Taking it out" : `Take the ${c.taken ? "later" : "earlier"} change out first`}</button><a class="ghost" href="#/agents/m/${enc(by.id)}">See that change</a>` : "";
  const act = c.taken ? `<p class="chg-in" role="status"><b>It is in ${esc(to)} now.</b> Nothing was committed.</p>${c.why_not ? `<p class="chg-no"><b>It can’t be taken back yet.</b> ${esc(c.why_not)}</p><p class="acts">${first}${again}</p>` : `<p class="acts"><button class="ghost" type="button" data-do="untake"${off}>${busy ? "Taking it back" : "Undo"}</button></p>`}`
    : c.can ? `<p class="acts"><button class="btn" type="button" data-do="take"${off}>${busy ? "Putting it in" : `Put it into ${esc(to)}`}</button>${c.left_out ? "" : `<button class="ghost" type="button" data-do="leave"${off}>Leave it out</button>`}</p><p class="hint">${c.left_out ? "You left it out. You can still put it in. " : ""}Read it below first. It changes your own files, without a commit, and you can take it back.</p>`
    : `<p class="chg-no" role="status"><b>It can’t go into ${esc(to)} yet.</b> ${esc(c.why_not || "")}</p><p class="acts">${first}${again}</p>`;
  return `<h2>${n(all, "file")} changed</h2>${act}${c.files.map((f, i) => fileHtml(f, open && !i && all < 4)).join("")}${c.more ? `<p class="hint">And ${n(c.more, "more file")}.</p>` : ""}`;
}
