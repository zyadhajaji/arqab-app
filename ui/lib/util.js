// Small helpers shared by every view: escaping, dates, tags, rows and Markdown.
import { areaLabel, guessed, machinesOf, pile, STATUS_LABEL, store } from "./api.js";
import { threadVar } from "./threads.js";

export const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
export const enc = encodeURIComponent;
export const n = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
export const short = (p) => String(p || "").replace(/^(?:[A-Za-z]:)?[\\/](?:Users|home)[\\/][^\\/]+/, "~");
export const $ = (sel, root = document) => root.querySelector(sel);

// ---------- time ----------
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
export const now = () => Date.now() / 1000;
export const daysSince = (secs) => (secs ? Math.floor((now() - secs) / 86400) : Infinity);
export function ago(secs) {
  if (!secs) return "";
  const d = now() - secs;
  if (d < 60) return "just now";
  if (d < 3600) return `${Math.floor(d / 60)} min ago`;
  if (d < 86400) return `${Math.floor(d / 3600)}h ago`;
  if (d < 86400 * 30) return `${Math.floor(d / 86400)}d ago`;
  if (d < 86400 * 365) return `${Math.floor(d / (86400 * 30))}mo ago`;
  return `${Math.floor(d / (86400 * 365))}y ago`;
}
// "4 Dec" from Unix seconds, a Date, or "2026-12-04".
export function day(v) {
  const d = v instanceof Date ? v : typeof v === "number" ? new Date(v * 1000) : new Date(`${v}T12:00:00`);
  return Number.isNaN(+d) ? String(v ?? "") : `${d.getDate()} ${MONTHS[d.getMonth()]}`;
}
export const when = (secs) => (secs ? `<time datetime="${new Date(secs * 1000).toISOString()}">${ago(secs)}</time>` : "");

// ISO weeks. { id: "2026-W49", week: 49, from: Monday 00:00, to: next Monday 00:00 } in local time.
export function weekOf(date = new Date()) {
  const from = new Date(date.getFullYear(), date.getMonth(), date.getDate());
  from.setDate(from.getDate() - ((from.getDay() || 7) - 1));
  const thu = new Date(from);
  thu.setDate(from.getDate() + 3);
  const first = new Date(thu.getFullYear(), 0, 4); // 4 Jan is always in week 1
  first.setDate(first.getDate() - ((first.getDay() || 7) - 1));
  const week = Math.round((from - first) / 6048e5) + 1;
  const to = new Date(from);
  to.setDate(from.getDate() + 7);
  return { id: `${thu.getFullYear()}-W${String(week).padStart(2, "0")}`, week, from, to };
}
export function weekFromId(id) {
  const m = /^(\d{4})-W(\d{2})$/.exec(id || "");
  if (!m) return weekOf();
  const first = new Date(+m[1], 0, 4);
  first.setDate(first.getDate() - ((first.getDay() || 7) - 1) + (+m[2] - 1) * 7);
  return weekOf(first);
}

// ---------- tags ----------
// The index calls the Claude app's own chats "desktop".
export const SOURCE = { claude: "Claude Code", codex: "Codex", t3: "T3 Code", desktop: "Claude app", "claude-desktop": "Claude app" };
export const sourceName = (s) => SOURCE[s] || s || "Agent";
// Plain text on purpose: coloured threads mean areas of the company, never which program wrote the chat.
export const src = (s) => `<span class="src">${esc(sourceName(s))}</span>`;
export const machineTag = (m) => (m ? `<span class="machine" title="Copied from another computer">on ${esc(m)}</span>` : "");
export const statusTag = (p) => `<span class="tag st-${pile(p)}">${p.status ? STATUS_LABEL[p.status] : "No status"}</span>`;
export const guessMark = (p) => (p.category && guessed(p) ? `<span class="guess" title="Sorted automatically, not checked yet">not checked</span>` : "");
export const moveBtn = (p) => `<button class="chip move" type="button" data-move="${esc(p.slug)}" aria-label="Move or park ${esc(p.name)}" aria-keyshortcuts="M">Move or park</button>`;
export const agentsOf = (p) => (p.agent_counts ? Object.entries(p.agent_counts).sort((a, b) => b[1] - a[1]).map((a) => a[0]) : (p.agents || "").split(",").filter(Boolean));

// One project as a two-line row on the wall. `bits` are extra pieces for the second line.
export function rowItem(p, { area = true, status = false, extra = "", buttons = "" } = {}) {
  const meta = [
    status ? statusTag(p) : "",
    area ? `<span class="area"><i class="thread" style="--th:${threadVar(p.category)}"></i> ${esc(areaLabel(p.category))}</span>` : "",
    guessMark(p),
    p.branch ? `<span>${esc(p.branch)}</span>` : "",
    p.dirty ? `<span class="dirty">${p.dirty} changed</span>` : "",
    when(p.active_at),
    ...machinesOf(p).map(machineTag),
  ].filter(Boolean).join("");
  return `<li class="proj rowitem" data-slug="${esc(p.slug)}">
    <a class="rowlink" href="#/p/${enc(p.slug)}"><span class="name">${esc(p.name)}</span><span class="meta">${meta}</span>${extra}</a>
    <span class="rowbtns">${buttons}${moveBtn(p)}</span></li>`;
}

export function chatRow(s, { where = true } = {}) {
  const runs = s.subagents ? `<span>${n(s.subagents, "agent")}</span>` : "";
  // The project's name where it is known; a folder means more than "organize:<slug>".
  const proj = s.project_path && store.projects?.find((p) => p.path === s.project_path);
  const path = !where ? "" : proj ? `<span>${esc(proj.name)}</span>` : s.project_path ? `<span class="path">${esc(short(s.project_path))}</span>` : `<span>No project</span>`;
  return `<li class="rowitem"><a class="rowlink" href="#/c/${enc(s.id)}">
    <span class="name">${esc(s.title || "Untitled chat")}</span>
    <span class="meta">${src(s.source)}${when(s.updated_at)}<span>${n(s.message_count, "message")}</span>${runs}${machineTag(s.machine)}${path}</span></a></li>`;
}

// Lists longer than `size` show the rest behind a "Show n more" button (see the click handler in app.js).
export function paged(items, size, word = "") {
  if (items.length <= size) return items.join("");
  const rest = items.length - size;
  return items.map((html, i) => (i < size ? html : html.replace("<li", "<li hidden"))).join("")
    + `<li class="morerow"><button class="ghost more" type="button" data-more="${size}">Show ${Math.min(size, rest)} more${word}</button></li>`;
}

// ---------- Markdown (small and safe: everything is escaped first, then a few marks are turned into tags) ----------
// Takes escaped text. Code and links are set aside first, so a mark inside them is never read as one.
function inline(s) {
  const kept = [];
  const keep = (html) => `\u0000${kept.push(html) - 1}\u0000`;
  let out = s
    // A folder or file of this computer is small plain text: nothing opens when you press it.
    .replace(/`([^`]+)`/g, (_, code) => keep(/^[A-Za-z]:\\|^[\w.-]+\\/.test(code) ? `<span class="path">${code}</span>` : `<code>${code}</code>`))
    .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)\u0000]+)\)/g, (_, text, url) => `${keep(`<a href="${url}" target="_blank" rel="noopener noreferrer">`)}${text}${keep("</a>")}`)
    .replace(/\[([^\]]+)\]\(((?:#\/|mailto:|tel:)[^\s)\u0000]+)\)/g, (_, text, url) => `${keep(`<a href="${url}">`)}${text}${keep("</a>")}`)
    .replace(/https?:\/\/(?:(?!&quot;|&#39;|&lt;|&gt;)[^\s<)\]*\u0000])+/g, (all) => { const tail = /[.,;:!?]*$/.exec(all)[0], to = all.slice(0, all.length - tail.length); return `${keep(`<a href="${to}" target="_blank" rel="noopener noreferrer">${to.replace(/^https?:\/\/(?:www\.)?/, "").replace(/\/$/, "")}</a>`)}${tail}`; })
    .replace(/\*\*(\S(?:[^*]*[^\s*])?)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[\s(])\*([^\s*](?:[^*]*[^\s*])?)\*(?=$|[\s).,;:!?])/g, "$1<em>$2</em>");
  return out.replace(/\u0000(\d+)\u0000/g, (_, i) => kept[+i] ?? "");
}
// One line of Markdown, for list items and captions.
export const mdLine = (text) => inline(esc(String(text ?? "").replace(/\s*<!--[\s\S]*?-->/g, "").replace(/\u0000/g, "").replace(/\s+/g, " ").trim()));
// The same line with its marks taken off, for places that show plain text (escape it as usual).
export const plain = (text) => String(text ?? "").replace(/\s*<!--[\s\S]*?-->/g, "")
  .replace(/\[([^\]]+)\]\([^)\s]*\)/g, "$1").replace(/\*\*([^*]+)\*\*/g, "$1").replace(/`([^`]+)`/g, "$1").replace(/\s+/g, " ").trim();
export const unmark = (l) => l.replace(/\[([^\]]+)\]\((?:https?:|#\/|mailto:|tel:)[^)\s]*\)/g, "$1").replace(/\*\*([^*]+)\*\*/g, "$1").replace(/(^|[\s(])\*([^\s*][^*]*)\*(?=$|[\s).,;:!?])/g, "$1$2").replace(/`([^`]+)`/g, "$1").trimEnd();
// ["First sentence.", "the rest"]. A dot inside a name or a version ("v0.1.1", "web.rs") does not end a sentence.
export function firstSentence(text) {
  const t = String(text ?? "").trim(), para = t.split(/\n\s*\n/)[0];
  const m = /^[\s\S]+?[.!?](?=\s+["'(`*[]*[A-Z0-9])/.exec(para);
  const head = m ? m[0] : para;
  return [head.trim(), t.slice(head.length).trim()];
}
const cells = (row) => row.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => inline(c.trim()));
// With `ticks`, "- [ ] this" is a box to tick; data-line is its line in `text`, counted from 0 (or from `at`).
// With `copy`, a quote is a message to paste: its line breaks stay and it has a Copy button, and so do "To:" and "Subject:".
const copyBtn = (text, label, cls) => `<button type="button" class="${cls}" data-copy="${text}">${label}</button>`;
// `help(lines, i)` gives what stands under the job on line i as { end, html } (lib/help.js); `lines` keeps every line break, for a page read aloud.
export function md(text, { ticks = false, copy = false, at: base = 0, help = null, lines: breath = false } = {}) {
  const out = []; let past = -1; // the last line that was help
  let list = null, para = [], code = null, table = null, quote = [];
  const flush = () => {
    if (table) out.push(`<div class="tablewrap"><table><thead><tr>${table.head.map((c) => `<th>${c}</th>`).join("")}</tr></thead><tbody>${table.rows.map((r) => `<tr>${table.head.map((_, i) => `<td>${r[i] ?? ""}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`);
    if (quote.length) {
      const paras = quote.join("\n").trim().split(/\n\s*\n/).map((p) => `<p>${copy ? p.split("\n").map(inline).join("<br>") : inline(p.replace(/\n/g, " "))}</p>`).join("");
      // `quote` is escaped already; plain() only takes the marks off, line by line.
      out.push(copy ? `<div class="paste">${copyBtn(quote.map((l) => unmark(l)).join("\n").trim(), "Copy", "ghost")}<blockquote>${paras}</blockquote></div>` : `<blockquote>${paras}</blockquote>`);
    }
    table = null;
    quote = [];
    if (para.length) {
      const one = para.join(breath ? "\n" : " "), f = copy && /^\*\*(To|Subject):\*\*\s+(\S.*)$/.exec(one);
      out.push(f && (f[1] === "Subject" || /^\S+@\S+\.\w+$/.test(f[2])) ? `<p class="fill"><strong>${f[1]}:</strong> ${copyBtn(unmark(f[2]), `<span>${inline(f[2])}</span><small data-lab>Copy</small>`, "tapcopy")}</p>` : `<p${breath && /^\[[^\]]+\]$/.test(one) ? ' class="cue"' : ""}>${inline(one).replace(/\n/g, "<br>")}</p>`);
    }
    if (list) out.push(`<${list.tag}>${list.items.map((i) => { const t = i.job && /^\[([ xX])\]\s+([\s\S]*)$/.exec(i.text); return t ? `<li class="tick"><label><input type="checkbox" data-line="${i.line + base}"${t[1] === " " ? "" : " checked"}><span>${inline(t[2])}</span></label>${i.help || ""}</li>` : `<li>${inline(i.text.replace(/^\[[ xX]\]\s+/, ""))}</li>`; }).join("")}</${list.tag}>`);
    para = [];
    list = null;
  };
  // The page shows its own title, so a "# Title" first line would only repeat it.
  const all = String(text ?? "").replace(/[\r\u0000]/g, ""), body = all.replace(/^\s*# [^\n]*\n?/, ""), above = all.slice(0, all.length - body.length).split("\n").length - 1;
  const lines = esc(body).split("\n"), bare = help && all.split("\n");
  for (const [at, whole] of lines.entries()) {
    if (at <= past) continue;
    const raw = code ? whole : whole.replace(/\s*&lt;!--.*?--&gt;/g, ""); // a note to Arqab, not to you
    if (table && !code) {
      if (raw.includes("|")) { if (at > table.at + 1) table.rows.push(cells(raw)); continue; }
      flush();
    }
    if (code) {
      if (/^\s*```/.test(raw)) { out.push(`<pre><code>${code.join("\n")}</code></pre>`); code = null; } else code.push(raw);
      continue;
    }
    let m;
    if (/^\s*```/.test(raw)) { flush(); code = []; }
    else if ((m = /^(#{1,4})\s+(.*)$/.exec(raw))) { flush(); const h = Math.max(2, Math.min(4, m[1].length)); out.push(`<h${h}>${inline(m[2])}</h${h}>`); }
    else if ((m = /^\s*(?:[-*+]|(\d+)[.)])\s+(.*)$/.exec(raw))) {
      const tag = m[1] ? "ol" : "ul";
      if (para.length || (list && list.tag !== tag)) flush();
      list ||= { tag, items: [] };
      const item = { text: m[2], line: at + above, job: ticks && /^[-*+]/.test(raw) }, more = item.job && help?.(bare, item.line);
      if (more) { item.help = more.html; past = more.end - above; }
      list.items.push(item);
    }
    else if (raw.includes("|") && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)+\|?\s*$/.test(lines[at + 1] || "")) { flush(); table = { at, head: cells(raw), rows: [] }; }
    else if (/^\s*(-{3,}|\*{3,})\s*$/.test(raw)) { flush(); out.push("<hr>"); }
    else if ((m = /^\s*&gt;\s?(.*)$/.exec(raw))) { if (!quote.length) flush(); quote.push(m[1]); }
    else if (!raw.trim()) flush();
    else if (list && /^\s+\S/.test(raw)) list.items[list.items.length - 1].text += ` ${raw.trim()}`;
    // A line that starts with a bold label ("**Status:** ...") is its own paragraph.
    else { if (list || quote.length || (para.length && raw.trimStart().startsWith("**"))) flush(); para.push(raw.trim()); }
  }
  if (code) out.push(`<pre><code>${code.join("\n")}</code></pre>`);
  flush();
  return out.join("");
}
// Split a brief into its "## " sections. The text before the first heading comes back with title "".
export function sections(text) {
  const out = [{ title: "", body: [] }];
  for (const line of String(text ?? "").replace(/\r/g, "").split("\n")) {
    const m = /^##\s+(.*)$/.exec(line);
    if (m) out.push({ title: m[1].trim(), body: [] });
    else out[out.length - 1].body.push(line);
  }
  return out.map((s) => ({ title: s.title, body: s.body.join("\n").trim() })).filter((s) => s.title || s.body);
}
// The numbered items under a brief's "Next 3 actions" heading, at most three.
export function nextActions(markdown) {
  const s = sections(markdown).find((x) => /^next\b/i.test(x.title));
  if (!s) return [];
  return s.body.split("\n").map((l) => /^\s*(?:[-*]|\d+[.)])\s+(.*)$/.exec(l)?.[1]).filter(Boolean).slice(0, 3);
}

// A list shows the first thing to do in plain words: no asides, no folder paths. The project's page has all of it.
export function gist(text) {
  const base = (m) => m.split(/[\\/]/).filter(Boolean).pop();
  const t = String(text).replace(/\s*\([^()]*\)/g, "").replace(/(?:\b[A-Za-z]:|~)?[\w.-]*(?:\\[\w.-]+)+|(?:\b[A-Za-z]:|~)(?:\/[\w.-]+)+/g, base);
  return t.split(/;|\s[—–]\s/)[0].replace(/\s+/g, " ").replace(/[.,:\s]+$/, "") || String(text);
}
// An empty state: what is missing, and the one thing to do about it. `text` and `extra` are HTML.
export const empty = (key, cap, text, extra = "") => `<div class="empty" data-empty="${esc(key)}"><h1>${esc(cap)}</h1><p class="lede">${text}</p>${extra}</div>`;

export const cut = (t, max) => (t.length <= max ? t : `${t.slice(0, max).replace(/\s+\S*$/, "")}…`);
// The first whole sentences that fit, without the marks, numbers and folders an agent puts around them. Never half a sentence if one fits.
export function whole(text, max) {
  const t = plain(String(text ?? "").replace(/^\s*(?:#{1,6}|>+)\s*/gm, "")).replace(/[*`|]+/g, "").replace(/\b(?:Source|File|Path):\s*\S+/gi, "").replace(/(?:\b[A-Za-z]:|~)?(?:[\w.-]*\\)+([\w.-]+)/g, "$1").replace(/^(?:Result|Answer)\s*\d*\s*[.:]\s*/i, "").replace(/\s[-–—]+\s*(?=$|\s)/g, " ").replace(/\s+/g, " ").trim();
  if (t.length <= max) return t;
  let out = ""; for (const s of t.split(/(?<=[.!?]["”)]?)\s+/)) { if (out && (out + s).length > max) break; out += `${out ? " " : ""}${s}`; }
  out = out.replace(/\s+\d+[.)]$/, ""); return out.length > max ? cut(out, max) : out;
}
