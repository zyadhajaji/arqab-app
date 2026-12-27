// One job of the plan, opened: what it is, how long it takes, the help written under it, and Done. The same sheet everywhere.
import { boxes, projectOf, readLine } from "./next.js";
import { readyFor } from "./money/ready.js";
import { inCode, onlyOrder } from "./plan.js";
import { helpAt, helpHtml } from "./help.js";
import { OPENS, tookWords } from "./ready.js";
import { needHref, needsOf, stepReady } from "./needs.js";
import { pulse } from "./pulse.js";
import { askedAbout } from "./question.js";
import { closeSheet, openSheet } from "./ui.js";
import { enc, esc } from "./util.js";
import { foldName, projectIn } from "./fold.js";

// Every job of a page with its help: { line, raw, done, part, title, rest, minutes, move, help }.
export function jobsOf(page) {
  const lines = String(page?.text ?? "").replace(/\r/g, "").split("\n"), code = inCode(lines);
  return boxes(page?.text, page?.skipped).map((b) => ({ ...b, ...readLine(b.raw), help: helpAt(lines, b.line, code)?.text || "" }));
}
// The fold under a job on the plan's own page, for md(): the line it belongs to, so it stays open when the page is drawn again.
export const helpFold = (from = 0, isOpen = () => false) => (lines, i) => {
  const h = helpAt(lines, i);
  const held = h && askedAbout(readLine(String(lines[i]).replace(/^\s*[-*+]\s+\[.\]\s*/, "")).title, needsOf(pulse.now));
  return h && { end: h.end, html: `<details class="aid" data-aid="${i + from}"${isOpen(i + from) ? " open" : ""}><summary>Help me do it</summary><div class="help${held ? " held" : ""}">${helpHtml(h.text)}</div></details>` };
};

// Under a job that is a step on Money, a plain link to Money opens that very step, not the whole page.
export const toStep = (html, move) => (move ? html.replaceAll('href="#/money"', `href="#/money?move=${enc(move)}"`) : html);

// ---------- a mail you opened ----------
// Arqab can't see whether a mail went out, so it asks: in the sheet, and on Home until you press Done or say it did not.
const MAILED = "arqab_mailed", book = () => { try { return JSON.parse(localStorage.getItem(MAILED)) || {}; } catch { return {}; } };
export const mailedAt = (title) => { const at = book()[title]; return at && Date.now() - at < 3 * 864e5 ? at : null; };
export function setMailed(title, on) { const b = book(); if (on) b[title] = Date.now(); else delete b[title]; for (const k in b) if (Date.now() - b[k] > 3 * 864e5) delete b[k]; try { localStorage.setItem(MAILED, JSON.stringify(b)); } catch { /* then it only asks in the sheet */ } }

const agentFor = (j) => `#/agents/new?goal=${enc(`Help me with this job from my plan: ${j.title}${j.rest ? `. ${j.rest}` : ""}\n\nWrite the exact steps and any text I need, ready to copy. Do not send or publish anything.`)}`;
// What stands in the sheet to help: what is written under the job, or text made ready from what Money knows.
const helpOf = (j, money, pages) => {
  if (j.help) return `<div class="help">${toStep(helpHtml(j.help), j.move)}</div>`;
  const mv = j.move && money?.moves?.find((m) => m.id === j.move) || j, deal = money?.deals?.find((d) => d.id === mv.deal);
  return `<div class="help">${helpHtml(readyFor({ ...j, collect: mv.collect }, deal, money?.goal?.currency, { pages, money }))}</div><p class="opens"><a class="ghost" href="${agentFor(j)}">Have an agent prepare it</a></p>`;
};
// A step that is only on Money, in the same sheet.
export function openStep(mv, { done, money, pages }) { const j = { title: mv.title, rest: mv.why || "", minutes: mv.minutes, collect: mv.collect, deal: mv.deal, mv, part: "", line: 0, help: "" }; sheets([j], 0, { done, money, pages }); }

// Opens the job on `line` of `page`. `done(job)` ticks it, once the sheet has closed. Previous and Next go through what is still open.
// `money`: the body of GET /money when the page has it, and `pages` the whole plan: what they know goes into the ready text.
export function openJob(page, line, { done, money, pages = [page] }) {
  const all = jobsOf(page), list = all.filter((j) => (!j.done && !j.skipped) || j.line === line);
  sheets(list, Math.max(0, list.findIndex((j) => j.line === line)), { done, money, pages });
}
function sheets(list, at, { done, money, pages }) {
  function draw() {
    const j = list[at], rest = j.rest.replace(/^\p{Ll}/u, (c) => c.toUpperCase()).replace(/\bbelow(?=[.,;:!?]|$)/g, "in your plan");
    const ask = !j.done && askedAbout(j.title, needsOf(pulse.now)), held = (h) => (ask || (!j.done && stepReady({ title: j.title, help: j.help, project: j.mv || j.move ? projectOf(j.mv || money?.moves?.find((m) => m.id === j.move) || {}, money) : null, move: mv, from: { pages, money } })?.href) ? h.replaceAll('<div class="help">', '<div class="help held">') : h);
    const mv = j.mv || (j.move && money?.moves?.find((m) => m.id === j.move)) || null, r = j.done ? null : stepReady({ title: j.title, help: j.help, project: mv ? projectOf(mv, money) : null, move: mv, from: { pages, money } });
    const facts = [r ? r.words : tookWords(j.minutes ?? mv?.minutes), onlyOrder(j.part) ? "" : j.part].filter(Boolean);
    // Whose job it is, and where you are among the open ones: a dot each while they fit, else the count in words.
    const whose = foldName((mv && projectOf(mv, money)) || projectIn(`${j.title} ${j.rest}`)?.slug, { lit: true, cls: "gy-s" }), n = list.length;
    const count = n < 2 ? "" : n > 8 ? `<span>${at + 1} of ${n} open</span>` : `<span class="dots" role="img" aria-label="${at + 1} of ${n} open">${list.map((_, i) => `<i${i === at ? " data-on" : ""}></i>`).join("")}</span>`;
    const d = openSheet({
      title: j.title, cls: "job",
      body: `<p class="facts num">${whose}${facts.map((f) => `<span>${esc(f)}</span>`).join("")}${count}</p>${rest ? `<p class="say">${esc(rest)}</p>` : ""}
        ${ask ? `<p class="say"><b>A question about this is still open:</b> ${esc(ask.reason)}</p><p class="acts"><a class="btn" href="${needHref(ask)}">Answer it first</a></p>` : r?.href ? `<p class="acts"><a class="btn" href="${esc(r.href)}">${OPENS[r.is]}</a></p>` : ""}${held(helpOf(j, money, pages))}<p class="sent" role="status"></p>`,
      foot: `${list.length > 1 ? `<span class="steps"><button class="ghost" type="button" data-go="-1"${at ? "" : " disabled"}>Previous</button><button class="ghost" type="button" data-go="1"${at < list.length - 1 ? "" : " disabled"}>Next</button></span>` : ""}${j.done ? "" : `<button class="${ask ? "ghost" : "btn"}" type="submit">Done</button>`}`,
      onClose: () => { if (over) { setMailed(j.title, false); done(j); } },
    });
    const sent = d.querySelector(".sent"), asks = () => { sent.innerHTML = `<b>Did you send it?</b> Then press Done. <button type="button" class="link" data-unsent>Not sent</button>`; };
    if (!j.done && mailedAt(j.title)) asks();
    d.querySelector(".sheet-body").addEventListener("click", (e) => { if (e.target.closest('a[href^="mailto:"]')) { setMailed(j.title, true); asks(); } else if (e.target.closest("[data-unsent]")) { setMailed(j.title, false); sent.textContent = "It stays open."; d.querySelector(".help").classList.remove("mailed"); } });
    const head = d.querySelector("#sheet-title"); head.tabIndex = -1; head.focus({ preventScroll: true });
    d.querySelector("form").addEventListener("submit", (e) => { e.preventDefault(); over = true; closeSheet(); });
    for (const b of d.querySelectorAll("[data-go]")) b.addEventListener("click", () => { at += +b.dataset.go; draw(); });
  }
  let over = false;
  draw();
}
