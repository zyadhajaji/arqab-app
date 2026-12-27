// The help under a job. In a page of the plan the indented lines under "- [ ] A job" belong to that job: words, links, "To: " and
// "Subject: " lines, and a > quote or a ``` block, which is text to copy. They are never jobs themselves. No DOM, so node can test it.
import { BOX, inCode } from "./plan.js";
import { blanks } from "./copy.js";
import { esc, md, mdLine, unmark } from "./util.js";

// { end, text } for the job on `line` (from 0), or null. `end` is its last line of help; `text` has the indent taken off.
export function helpAt(lines, line, code = inCode(lines)) {
  if (code[line] || !BOX.test(lines[line] ?? "")) return null;
  let end = line;
  for (let i = line + 1; i < lines.length && !/^\S/.test(lines[i]); i++) if (lines[i].trim()) end = i;
  if (end === line) return null;
  const own = lines.slice(line + 1, end + 1).map((l) => l.replace(/\t/g, "  ")), dent = Math.min(...own.filter((l) => l.trim()).map((l) => /^ */.exec(l)[0].length));
  return { end, text: own.map((l) => l.slice(dent)).join("\n").replace(/^\n+/, "") };
}

// Whether the mail a job is about stands ready: a job of sending, an address, words, and nothing left in [BRACKETS]. Then its time says
// nothing any more, for that counted the writing. src/plan.rs keeps the same rule; tests/ui/mail-cases.json holds both to it.
export const readyMail = (title, help) => /^(?:send|mail|email|answer|reply|forward)\b/i.test(String(title || "").trim()) && !blanks(help || "").length && helpParts(help).some((p, i, all) => p.kind === "copy" && all.slice(0, i).some((x) => x.kind === "to"));

const LINK = /\[([^\]]+)\]\(((?:https?:\/\/|#\/|mailto:|tel:)[^\s)]+)\)/g, ONLY = /^\s*(https?:\/\/\S+)\s*$/;
// A line of nothing but links ("[Stripe](…) · [Netlify](…)") is a row of places to open. Otherwise null.
export function linksIn(line) {
  const bare = ONLY.exec(line); if (bare) return [{ text: bare[1].replace(/^https?:\/\/(?:www\.)?|\/$/g, ""), href: bare[1] }];
  const all = [...line.matchAll(LINK)].map((m) => ({ text: m[1], href: m[2] }));
  return all.length && !line.replace(LINK, "").replace(/[\s·|,;•.-]+/g, "") ? all : null;
}
// The help cut into its parts, in order: { kind: "text" | "links" | "to" | "subject" | "copy", … }. What is copied keeps its line breaks.
export function helpParts(text) {
  const out = [], lines = String(text ?? "").replace(/\r/g, "").split("\n"); let words = [];
  const flush = () => { const t = words.join("\n").replace(/^\n+|\s+$/g, ""); words = []; if (t) out.push({ kind: "text", text: t }); };
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i], field = /^\s*(?:\*\*)?(To|Subject):(?:\*\*)?\s+(\S.*?)\s*$/.exec(l), links = linksIn(l);
    if (/^\s*```/.test(l)) {
      const body = []; for (i++; i < lines.length && !/^\s*```/.test(lines[i]); i++) body.push(lines[i]);
      flush(); if (body.join("").trim()) out.push({ kind: "copy", text: body.join("\n").replace(/^\n+|\s+$/g, "") });
    } else if (/^\s*>/.test(l)) {
      const body = []; for (; i < lines.length && /^\s*>/.test(lines[i]); i++) body.push(unmark(lines[i].replace(/\s*<!--.*?-->/g, "").replace(/^\s*> ?/, "")));
      i--; flush(); const t = body.join("\n").replace(/^\n+|\s+$/g, ""); if (t) out.push({ kind: "copy", text: t });
    } else if (field && (field[1] === "Subject" || /^\S+@\S+\.\w+$/.test(field[2]))) { flush(); out.push({ kind: field[1].toLowerCase(), text: unmark(field[2]) }); }
    else if (links) { flush(); out.push({ kind: "links", links }); }
    else words.push(l);
  }
  flush(); return out;
}
// A subject or an address with the message after it is a mail, ready to open. A mail program cuts a long address, so then the text is pasted by hand.
export function mailOf(parts, at) {
  let to = "", subject = "";
  for (let i = at - 1; i >= 0 && parts[i].kind !== "copy"; i--) { if (parts[i].kind === "to") to ||= parts[i].text; else if (parts[i].kind === "subject") subject ||= parts[i].text; }
  if (!to && !subject) return null;
  return { ...mailto(to, subject, parts[at].text), to, subject };
}
function mailto(to, subject, text) {
  const q = (body) => `mailto:${encodeURIComponent(to).replace(/%40/g, "@")}?${[subject && `subject=${encodeURIComponent(subject)}`, body && `body=${encodeURIComponent(body.replace(/\n/g, "\r\n"))}`].filter(Boolean).join("&")}`;
  const all = q(text), whole = all.length <= 1900;
  return { href: (whole ? all : q("")).replace(/\?$/, ""), whole };
}

// What still stands in [BRACKETS] is asked for right over the mail, and goes into it as you type.
const quoted = (text) => text.split(/\n\s*\n/).map((x) => `<p>${x.split("\n").map(mdLine).join("<br>")}</p>`).join("");
const ask = (gap) => { const t = gap.slice(1, -1).toLowerCase(); return t.charAt(0).toUpperCase() + t.slice(1); };
// A mail nobody wrote an address for says so, with the place to fill it in.
const WHO = "@to", whoHtml = `<label class="lab">Who does it go to?<input class="field" type="text" inputmode="email" autocomplete="off" autocapitalize="none" spellcheck="false" placeholder="name@example.com" data-gap="${WHO}"><span class="hint">No address is written down for this mail.</span></label>`;
const gapsHtml = (gaps, who = false) => (gaps.length || who ? `<div class="gaps">${who ? whoHtml : ""}${gaps.map((g) => `<label class="lab">${esc(ask(g))}<input class="field" type="text" autocomplete="off" data-gap="${esc(g)}"></label>`).join("")}<p class="hint" role="status"></p></div>` : "");
export const fillIn = (text, got) => Object.entries(got).reduce((t, [gap, v]) => (gap !== WHO && v.trim() ? t.replaceAll(gap, v.trim()) : t), String(text));

const open = ({ text, href }) => `<a class="ghost" href="${esc(href)}"${/^http/.test(href) ? ' target="_blank" rel="noopener noreferrer"' : ""}>${esc(text)}</a>`;
// A phone number is one tap to call: 555 014 2233, (555) 014-2233, +1 555 014 2233. Not inside a link that is there already.
const CALL = /\[[^\]]*\]\([^)]*\)|https?:\/\/\S+|(?<![\d(-])(?:\+1[ .-]?)?(?:\(\d{3}\) ?|\d{3}[ .-])\d{3}[ .-]\d{4}(?![\d-])/g;
const calls = (t) => t.replace(CALL, (m) => (/^\[|^http/.test(m) ? m : `[${m}](tel:${m.replace(/[^\d+]/g, "")})`));
export function helpHtml(text) {
  const parts = helpParts(text), head = (k) => k === "to" || k === "subject";
  // A mail is one sheet of paper: its To and Subject stand on the sheet, over its text.
  const onSheet = (i) => { let j = i; while (head(parts[j]?.kind)) j++; return parts[j]?.kind === "copy" && !!mailOf(parts, j); };
  const fill = (p) => `<p class="fill"><strong>${p.kind === "to" ? "To" : "Subject"}:</strong> <button type="button" class="tapcopy" data-copy="${esc(p.text)}"><span>${esc(p.text)}</span><small data-lab>Copy</small></button></p>`;
  return parts.map((p, i) => {
    if (p.kind === "text") return md(calls(p.text));
    if (p.kind === "links") return `<p class="opens">${p.links.map(open).join("")}</p>`;
    if (p.kind !== "copy") return onSheet(i) ? "" : fill(p);
    const mail = mailOf(parts, i);
    if (!mail) return `<div class="paste"><p class="acts"><button type="button" class="ghost" data-copy="${esc(p.text)}">Copy</button></p><blockquote>${quoted(p.text)}</blockquote></div>`;
    let from = i; while (head(parts[from - 1]?.kind)) from--;
    // What the mail still misses is asked over the sheet; the one bright button stands right under it.
    return `<div class="paste mail" data-text="${esc(p.text)}" data-subject="${esc(mail.subject)}" data-to="${esc(mail.to)}">${gapsHtml(blanks(`${mail.subject}\n${p.text}`), !mail.to)}<div class="paper">${parts.slice(from, i).map(fill).join("")}<blockquote>${quoted(p.text)}</blockquote></div><p class="acts"><a class="ghost" href="${esc(mail.href)}">Open as an email</a><button type="button" class="ghost" data-copy="${esc(p.text)}">Copy</button></p>${mail.whole ? "" : `<p class="hint">Too long to fill in by itself: copy the text and paste it.</p>`}</div>`;
  }).join("");
}
if (typeof document !== "undefined") {
  document.addEventListener("input", (e) => {
    const box = e.target.dataset?.gap && e.target.closest(".paste"); if (!box) return;
    const got = Object.fromEntries([...box.querySelectorAll("[data-gap]")].map((i) => [i.dataset.gap, i.value])), text = fillIn(box.dataset.text, got);
    box.querySelector("blockquote").innerHTML = quoted(text); box.querySelector(".acts [data-copy]").dataset.copy = text;
    box.querySelector('a[href^="mailto:"]').href = mailto(box.dataset.to || (got[WHO] || "").trim(), fillIn(box.dataset.subject, got), text).href; box.querySelector(".gaps [role=status]").textContent = "";
  });
  // Enter in such a field goes to the next one, and never presses Done.
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !e.target.dataset?.gap) return;
    e.preventDefault(); const box = e.target.closest(".paste"); ([...box.querySelectorAll("[data-gap]")].find((i) => !i.value.trim()) || box.querySelector('a[href^="mailto:"]')).focus();
  });
  // A mail with a gap in it does not open by accident: the first press shows what is missing, the second opens it as it is.
  document.addEventListener("click", (e) => {
    const box = e.target.closest?.('.paste a[href^="mailto:"]')?.closest(".paste"), gap = box && [...box.querySelectorAll("[data-gap]")].find((i) => !i.value.trim()), hint = box?.querySelector(".gaps [role=status]");
    if (!gap || hint.textContent) return;
    e.preventDefault(); e.stopPropagation(); hint.textContent = "Fill this in first, or press again to open it as it is."; gap.focus();
  }, true);
  // Once the mail was opened, what is left to do is press Done.
  document.addEventListener("click", (e) => { if (!e.defaultPrevented) e.target.closest?.('.help a[href^="mailto:"]')?.closest(".help").classList.add("mailed"); });
}
