// Your plan: the page for the first minute of the day. What is next stands open, the rest is one line each.
// The server keeps the pages (GET /plan); only the boxes can be changed here.
import { AuthError, api, core, store } from "../lib/api.js";
import { tissue } from "../lib/cells.js";
import { calm } from "../lib/motion.js";
import { countOf, cutUp, folds, groups, isScript, onlyOrder, planPages, shortName, stand, ticker } from "../lib/plan.js";
import { foldName, lightFold, projectIn } from "../lib/fold.js";
import { lineup, projectOf, readLine, saveTick } from "../lib/next.js";
import { leftover, newId, press } from "../lib/save.js";
import { dayNum, dueText, todayIso } from "../lib/money/format.js";
import { dealWorth, stepStands } from "../lib/money/worth.js";
import { helpFold } from "../lib/job.js";
import { helpAt, helpHtml } from "../lib/help.js";
import { readyHtml } from "../lib/ready.js";
import { stepReady } from "../lib/needs.js";
import { pulse } from "../lib/pulse.js";
import { readyFor } from "../lib/money/ready.js";
import { ago, day, empty, enc, esc, md, mdLine, plain } from "../lib/util.js";
import { toast } from "../lib/ui.js";

export async function plan(qs) {
  const id = new URLSearchParams(qs || "").get("f");
  await leftover();
  const [list, money] = await Promise.all([planPages(true), api("/money").catch(() => null), core().catch((e) => { if (e instanceof AuthError || e.offline) throw e; })]);
  const page = list.find((p) => p.id === id) || (id ? null : list[0]);
  if (!page) return { title: "Your plan", html: `<div class="v-plan"><a class="back" href="#/">← Home</a>${list.failed ? empty("unread", "Your plan can't be read right now", "Nothing in it has changed.", `<button class="btn" type="button" data-retry>Try again</button>`) : list.length ? empty("no-page", "That page isn't in your plan", `<a href="#/plan">Open your plan</a>`) : empty("no-plan", "Your plan isn't written yet", "When it is, today and this week stand here.")}</div>` };
  const name = (p) => `<a href="#/plan${p === list[0] ? "" : `?f=${enc(p.id)}`}"${p === page ? ' aria-current="page"' : ""}>${esc(shortName(p))}</a>`;
  const names = list.length > 1 ? `<nav class="names kinds" aria-label="Pages of your plan">${groups(list).map((g, _, all) => `<span role="group" aria-label="${g.name}"${g.includes(page) ? " data-on" : ""}><a class="grp"${all.length > 1 ? "" : " hidden"} href="#/plan${g[0] === list[0] ? "" : `?f=${enc(g[0].id)}`}">${g.name}</a>${g.map(name).join("")}</span>`).join("")}</nav>` : "";
  return {
    title: page === list[0] ? "Your plan" : page.title,
    html: `<article class="v-plan${isScript(page.text) ? " aloud" : ""}"><a class="back" href="#/" data-fixed>← Home</a>${names}<h1${names && page.kind === "week" ? ' class="sr"' : ""}>${mdLine(cutUp(page.text, page.skipped).heading || page.title)}</h1><div class="text"></div><p class="hint">${page.cut ? "This page is longer than Arqab shows. The rest is in its file. " : ""}${page.updated ? `Written ${ago(page.updated)}` : ""}</p></article>`,
    after: (root) => wire(root, page, money, page === list[0], list),
  };
}

// The area a line belongs to, when it names one of your projects (projectIn, lib/fold.js).
const areaIn = (text) => projectIn(text)?.category || "none";

// How long a job takes, when it is due and what it can bring: small, under its words. The last two are Money's, so they are always the same as there.
const BRACKET = /\s*\((?:about\s+)?\d+(?:[.,]\d+)?\s*(?:min|minutes?|h|hours?)\.?\)(?=\s*(?:<!--.*?-->\s*)*$)/i;
export const noTime = (text) => String(text).split("\n").map((l) => (/^[-*+] \[[ xX]\]\s/.test(l) ? l.replace(BRACKET, "") : l)).join("\n");
export function factsOf(raw, money, today, help = "", p = pulse.now) {
  const { title, minutes, move } = readLine(raw), mv = move && money?.moves?.find((m) => m.id === move);
  return factsFor(minutes ?? mv?.minutes, mv, mv?.deal && money.deals?.find((d) => d.id === mv.deal && d.stage !== "won" && d.stage !== "lost"), money, today, " if won", stepReady({ title, help, project: mv ? projectOf(mv, money) : null }, p));
}
// `ready`: where it stands (lib/ready.js). Then neither its time nor "Doing it now" is said.
export function factsFor(minutes, mv, deal, money, today, won = "", ready = null) {
  const worth = dealWorth(deal, money?.goal?.currency);
  const due = dayNum(mv?.due) == null ? "" : `<span${mv.due < today ? ' class="red"' : ""}>${dueText(mv.due, today)}</span>`;
  return [!ready && stepStands(mv) && `<b class="now-on">${stepStands(mv)}</b>`, readyHtml(ready, minutes), due, worth ? `<span>${esc(worth)}${won}</span>` : ""].filter(Boolean).join("");
}

// What brings the money in after a yes stands first in the list, a job like the others: a box, its time, its day, its amount, its help.
export function collectHtml(mv, money, pages, today, open = false) {
  const deal = money.deals?.find((d) => d.id === mv.deal), facts = factsFor(mv.minutes, mv, deal, money, today, "", stepReady({ title: mv.title, project: projectOf(mv, money), move: mv, from: { pages, money } }));
  return `<li class="tick" data-collect="${esc(mv.id)}"><label><input type="checkbox" data-move="${esc(mv.id)}"><span>${esc(mv.title)}.${mv.why ? ` <span class="why">${esc(mv.why)}</span>` : ""}${facts ? `<small class="when">${facts}</small>` : ""}</span></label><details class="aid" data-aid="move"${open ? " open" : ""}><summary>Help me do it</summary><div class="help">${helpHtml(readyFor(mv, deal, money.goal?.currency, { pages, money }))}</div></details></li>`;
}

function wire(root, page, money, first, pages) {
  const box = root.querySelector(".text"), hand = new Map(); // parts the owner opened or closed: line -> open
  let showDone = false;
  // What to tick stands first in its part, as it is written: on a phone it is on the first screen.
  const aids = new Set(), help = (from) => helpFold(from, (line) => aids.has(line)); // the help that stands open, by its job's line
  // "(1 h)" stays on one line.
  const glue = (t) => noTime(t).replace(/\((\d+(?:[.,]\d+)?) (min|minutes|h|hours?)\)/g, "($1\u00a0$2)"), body = (p) => md(glue(p.text), { ticks: true, copy: true, at: p.from, help: help(p.from) });
  // Under each open job: how long, by when, what it brings. Written again when a question about one of them comes or goes.
  function facts() {
    const raws = page.text.split("\n");
    for (const i of box.querySelectorAll(".tick input[data-line]")) { const at = +i.dataset.line, f = factsOf(raws[at] || "", money, todayIso(), helpAt(raws, at)?.text), w = !i.checked && i.closest("label")?.querySelector("span"), had = w && w.querySelector(":scope > small.when"); if (had) had.innerHTML === f || (f ? (had.innerHTML = f) : had.remove()); else if (f && w) w.insertAdjacentHTML("beforeend", `<small class="when">${f}</small>`); }
  }
  function draw() {
    const held = box.contains(document.activeElement) ? document.activeElement.closest("[data-line], [data-move], [data-part]") : null, key = held && (held.dataset.move ? `[data-move="${CSS.escape(held.dataset.move)}"]` : held.dataset.line ? `[data-line="${held.dataset.line}"]` : `[data-part="${held.dataset.part}"] > summary`);
    const { intro, parts } = cutUp(page.text, page.skipped), all = [intro, ...parts], over = all.some((p) => p.total) && !all.some((p) => p.left), whole = isScript(page.text) || !folds(parts), where = stand(parts), done = where.filter((w) => w === "done").length;
    if (whole) box.innerHTML = `<div class="md">${md(glue(page.text), { ticks: true, copy: true, help: help(0), lines: isScript(page.text) }) || `<p class="dim">Nothing is written here yet.</p>`}</div>`;
    else {
      const row = (p, i) => {
        const w = where[i], open = hand.get(p.from) ?? w === "next", meta = w === "done" ? "Done" : countOf(p);
        return w === "done" && !showDone ? "" : `<details class="fold is-${w}" data-part="${p.from}"${open ? " open" : ""}><summary><h2>${mdLine(p.title)}</h2>${meta ? `<span class="meta">${esc(meta)}</span>` : ""}</summary><div class="md fold-in">${body(p)}</div></details>`;
      };
      // A long introduction would push the next thing to do off the screen: it waits in one line under it, open once you ask.
      const words = md(intro.text, { at: intro.from }), long = !intro.total && plain(intro.text).length > 220;
      box.innerHTML = `${long ? "" : `<div class="md">${words}</div>`}${done ? `<button type="button" class="link past" data-past aria-expanded="${showDone}">${done === parts.length ? "All" : done} done, ${showDone ? "fold them away" : "show them"}</button>` : ""}<div class="folds">${long ? `<details class="fold is-later" data-part="${intro.from}"${hand.get(intro.from) ? " open" : ""}><summary><h2>Read this first</h2></summary><div class="md fold-in">${words}</div></details>` : ""}${parts.map(row).join("")}</div>`;
    }
    // The page of the week begins with its first job. A heading over it that only says "First" says nothing the place doesn't.
    if (page.kind === "week") { const h = box.querySelector("h2"), job = box.querySelector(".tick"); if (h && job && !h.closest("summary") && onlyOrder(h.textContent) && h.compareDocumentPosition(job) & 4) h.classList.add("sr"); }
    facts();
    // What is ticked is one line, not a row of struck-out ones over the job to do.
    const past = whole && !isScript(page.text) ? [...box.querySelectorAll(".tick")].filter((t) => t.querySelector("input")?.checked) : [];
    if (past.length) { for (const t of past) t.hidden = !showDone; box.insertAdjacentHTML("beforeend", `<button type="button" class="link past" data-past aria-expanded="${showDone}">${past.length} done, ${showDone ? "fold them away" : past.length > 1 ? "show them" : "show it"}</button>`); }
    // A deal that said yes comes before the plan, here as on Home and Money.
    const paid = first && lineup(pages, money, todayIso()).filter((x) => x.kind === "collect") || [];
    if (paid.length) {
      const html = paid.map((x) => collectHtml(x.move, money, pages, todayIso(), aids.has("move"))).join(""), at = box.querySelector(whole ? ".tick:has(input:not(:checked))" : ".is-next .tick:has(input:not(:checked))")?.parentElement;
      if (at) at.insertAdjacentHTML("afterbegin", html); else box.insertAdjacentHTML("afterbegin", `<div class="md"><ul>${html}</ul></div>`);
    }
    if (over && !paid.length) box.insertAdjacentHTML("afterbegin", `<p class="lede over">Everything on this page is done. <a href="#/">See what is next</a></p>`);
    // On a phone a table reads as one block per line, so every value carries the name of its column.
    for (const t of box.querySelectorAll("table")) { const heads = [...t.querySelectorAll("th")].map((h) => h.textContent); t.querySelectorAll("tbody tr").forEach((r) => [...r.children].forEach((c, i) => { c.dataset.head = heads[i] || ""; })); }
    // A step that was skipped on Money is neither done nor next, and says so.
    for (const x of page.skipped || []) box.querySelector(`[data-line="${x.line - 1}"]`)?.closest(".tick")?.setAttribute("data-skipped", x.until ? `Back ${day(x.until)}` : "Skipped");
    for (const t of box.querySelectorAll("[data-skipped]")) (t.querySelector("label") || t).insertAdjacentHTML("beforeend", ` <span class="meta">${esc(t.dataset.skipped)}</span>`);
    // A job of one of your projects carries that project's fold; the next one is lit.
    const raws = page.text.split("\n");
    for (const t of box.querySelectorAll(".tick:not([data-skipped])")) {
      const i = t.querySelector("input"), lab = t.querySelector("label"); if (!i || i.checked || !lab || lab.querySelector(":scope > .gy-who")) continue;
      const mv = money?.moves?.find((m) => m.id === (i.dataset.move || readLine(raws[+i.dataset.line] || "").move));
      const whose = (mv && projectOf(mv, money)) || projectIn(lab.textContent)?.slug || ""; t.dataset.project = whose;
      lab.insertAdjacentHTML("beforeend", foldName(whose, { col: true }));
    }
    // The next line is alive: lit in the colour of the project it names.
    const li = box.querySelector(whole ? ".tick:not([data-skipped]) input:not(:checked)" : ".is-next .tick:not([data-skipped]) input:not(:checked)")?.closest(".tick");
    // A message to send is what you came for, so it is the lit thing and the box under its name stays quiet.
    const paste = !whole && [...box.querySelectorAll(".is-next .paste")].find((x) => !x.closest(".aid")), lit = li?.querySelector(".aid") ? li.querySelector("label") : li; // its help stays plain paper under it
    if (paste) { paste.classList.add("lit"); tissue(paste, { state: "none", area: page.kind === "growth" ? "services" : "none", seed: page.id, amp: 5 }); }
    else if (li) { lightFold(li.querySelector("label .gy"), true); lit.classList.add("live"); tissue(lit, { state: "none", area: (store.projects || []).find((p) => p.slug === li.dataset.project)?.category || areaIn(lit.textContent), seed: page.id, amp: 5 }); }
    if (key) box.querySelector(key)?.focus({ preventScroll: true });
  }
  pulse.on((p) => p && facts(), root);
  const next = () => box.querySelector(".is-next");
  const save = ticker(page, { draw: redraw, tell: toast, save: saveTick, signedOut: () => { location.href = "/login"; } });
  // A part that is finished folds away and the next one opens in its place.
  function redraw() {
    const before = next()?.dataset.part;
    draw();
    const now = next();
    if (!before || !now || now.dataset.part === before) return;
    hand.delete(+now.dataset.part); draw();
    const el = next(), y = el.getBoundingClientRect().top;
    el.classList.add("fresh");
    el.firstElementChild.focus({ preventScroll: true });
    if (y < 70 || y > innerHeight * .6) el.scrollIntoView({ block: "start", behavior: calm() ? "auto" : "smooth" });
  }
  // Ticked at once, with Undo; the server's answer brings the step after it.
  async function collected(id, on = true, undoes = null) {
    const mv = money.moves.find((m) => m.id === id), turn = newId(), what = `${on ? "Done" : "Undo"}: ${mv?.title}`;
    if (!mv) return;
    aids.delete("move"); mv.status = on ? "done" : "todo"; draw(); (box.querySelector("[data-move]") || box.querySelector(".tick input:not(:checked)"))?.focus({ preventScroll: true });
    if (on) toast(what, { action: "Undo", onAction: () => collected(id, false, turn) });
    try { await press("/money/move", { id, status: mv.status }, { id: turn, undoes, what }); }
    catch (e) { if (e instanceof AuthError) { location.href = "/login"; return; } toast(`${on ? "Not saved" : "Not undone"}. ${e.message}`, { error: true, ms: 20000, action: "Try again", onAction: () => collected(id, on, undoes) }); }
    await refresh();
  }
  async function refresh() {
    const [list, now] = await Promise.all([planPages(true).catch(() => []), api("/money").catch(() => null)]), own = list.find((p) => p.id === page.id);
    if (!root.isConnected) return;
    if (now) money = now;
    if (own) { Object.assign(page, { text: own.text, skipped: own.skipped }); pages = list.map((p) => (p.id === page.id ? page : p)); }
    draw();
  }
  box.addEventListener("change", (e) => { if (e.target.dataset.move) return collected(e.target.dataset.move); if (e.target.dataset.line) aids.delete(+e.target.dataset.line), save(+e.target.dataset.line, e.target.checked); });
  box.addEventListener("click", (e) => {
    const part = e.target.closest("summary")?.parentElement;
    if (part?.dataset.aid) { const key = part.dataset.aid === "move" ? "move" : +part.dataset.aid; if (part.open) aids.delete(key); else aids.add(key); }
    else if (part?.dataset.part) hand.set(+part.dataset.part, !part.open);
    else if (e.target.closest("[data-past]")) { showDone = !showDone; draw(); box.querySelector("[data-past]").focus({ preventScroll: true }); }
  });
  draw();
  document.addEventListener("arqab:saved", async function saved() {
    if (!root.isConnected) return document.removeEventListener("arqab:saved", saved);
    refresh();
  });
}
