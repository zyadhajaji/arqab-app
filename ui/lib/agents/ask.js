// A permission request, shown so that nothing in it can hide: all of the text, wrapped, with anything
// invisible or misleading spelled out. Allow comes after the text and works once all of it was on screen.
import { esc } from "../util.js";

// In this order: Windows line ends, stretches of empty lines, long gaps, piles of accents, and every character
// that draws nothing or changes the direction of the text around it.
const ODD = /\r\n|\n(?:[ \t]*\r?\n){4,}|[ \t]{12,}|\p{M}{3,}|(?![\n\t])\p{Cc}|(?! )\p{Zs}|[\p{Cf}\p{Zl}\p{Zp}\p{Cs}\p{Co}\p{Cn}\p{Default_Ignorable_Code_Point}\u2800]/gu;
const INDENT = 40;
const mark = (s) => `<b class="ag-odd">${s}</b>`;
const code = (c) => `U+${c.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`;

// Known tools in plain words; any other is named exactly as it is.
export const WANTS = Object.assign(Object.create(null), { Bash: "run a command", PowerShell: "run a command", Edit: "change a file", MultiEdit: "change a file", Write: "write a file", WebFetch: "open a web page", WebSearch: "search the web" });
export function reveal(text) {
  const s = String(text ?? "");
  let out = "", at = 0;
  for (const m of s.matchAll(ODD)) {
    const t = m[0], start = m.index === 0 || s[m.index - 1] === "\n";
    out += esc(s.slice(at, m.index));
    at = m.index + t.length;
    if (t === "\r\n") out += "\n";
    else if (t[0] === "\n") out += `\n${mark(`${t.split("\n").length - 2} empty lines`)}\n`;
    else if (t[0] === " " || t[0] === "\t") {
      // Indented code is normal, up to a point.
      const wide = [...t].reduce((w, c) => w + (c === "\t" ? 2 : 1), 0);
      out += start && wide <= INDENT ? t : mark(`${t.length} ${t.includes("\t") ? "spaces and tabs" : "spaces"}`);
    } else out += [...t].map((c) => mark(code(c))).join("");
  }
  return out + esc(s.slice(at));
}

const lines = (t) => { const k = t.split("\n").length; return k > 1 ? `, ${k} lines` : ""; };

export function permHtml(p) {
  // Without `parts` this is an older server or the sample data.
  const parts = p.parts || [{ label: "", text: p.preview || "" }];
  const body = parts.map(({ label, text }) => `${label ? `<p class="ag-part">${reveal(label)}${lines(text)}</p>` : ""}<pre class="ag-pre" tabindex="0" role="region" aria-label="${esc(label || "Request")}">${text ? reveal(text) : "<i>empty</i>"}</pre>`).join("");
  const covered = parts.some((x) => x.text.includes("[hidden]")) ? `<p class="hint">Keys and passwords are shown as [hidden]. What runs is not changed.</p>` : "";
  const allow = p.cut ? "" : `<button class="btn" type="button" data-allow="1" data-id="${p.id}">Allow</button>`;
  const cut = p.cut ? `<p class="ag-cut">Part of this request can’t be shown here, so it can’t be allowed from here. Answer it on the computer.</p>` : "";
  return `<div class="ag-ask"><p>Wants to ${WANTS[p.tool] || `use <b>${reveal(p.tool)}</b>`}</p>${body}${covered}${cut}${p.remote
    ? `<p class="hint" data-unread role="status" hidden>There is more to read. Scroll the marked box to its end, then allow.</p><p class="ag-yn">${allow}<button class="ghost" type="button" data-allow="0" data-id="${p.id}">Deny</button></p>`
    : `<p class="hint">Answer it in the window it runs in.${p.cut ? "" : " To answer from here, turn on “Ask me here” below."}</p>`}</div>`;
}

export const atEnd = (box) => box.scrollTop + box.clientHeight >= box.scrollHeight - 4;

// Whether every box of the request was read to its end. If not, it leads to the first one that wasn't.
export function readAll(button) {
  const ask = button.closest(".ag-ask"), boxes = [...ask.querySelectorAll(".ag-pre")];
  boxes.forEach((b) => { if (atEnd(b)) b.dataset.seen = "1"; });
  const next = boxes.find((b) => !b.dataset.seen);
  boxes.forEach((b) => b.toggleAttribute("data-next", b === next));
  ask.querySelector("[data-unread]").hidden = !next;
  if (next) { next.focus({ preventScroll: true }); next.scrollIntoView({ block: "center" }); }
  return !next;
}
// Scrolling doesn't bubble, so it is caught on the way down.
if (typeof document !== "undefined") {
  document.addEventListener("scroll", (e) => {
    const box = e.target;
    if (!box.classList?.contains("ag-pre") || !atEnd(box)) return;
    box.dataset.seen = "1";
    if (!box.hasAttribute("data-next")) return;
    box.removeAttribute("data-next");
    box.closest(".ag-ask").querySelector("[data-unread]").hidden = true;
  }, true);
}
