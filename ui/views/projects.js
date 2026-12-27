// Projects: the few that matter now and the next step of each; the rest behind search, areas and folds. Also one project's page, its brief, and the areas.
import { tissue } from "../lib/cells.js";
import { AuthError, api, areaLabel, bySlug, cat, copyTree, core, guessed, inArea, isHere, machinesOf, NOW_LIMIT, pile, post, restore, saveTree, setProjects, STATUSES, STATUS_LABEL, store, summary } from "../lib/api.js";
import { ago, day, empty, enc, esc, firstSentence, gist, guessMark, machineTag, md, mdLine, moveBtn, n, nextActions, paged, plain, sections, short, sourceName, when } from "../lib/util.js";
import { closeSheet, confirmDialog, openSheet, toast } from "../lib/ui.js";
import { changed, landed, moveMany, moveTo, openMove } from "../lib/move.js";
import { dur, pulse, stateTag } from "../lib/pulse.js";
import { needHref, needsOf, needWords, stepReady } from "../lib/needs.js";
import { stepOf as stepOf$ } from "../lib/ready.js";
import { link as agentLink, refresh as readAgents, watch as watchAgents } from "../lib/agents/link.js";
import { dealNext, finished, lineup, projectSteps, sameJob, saveTick, stepsLeft } from "../lib/next.js";
import { openJob, openStep } from "../lib/job.js";
import { newId, press } from "../lib/save.js";
import { factsFor } from "./plan.js";
import { noTitle } from "../lib/question.js";
import { ticker } from "../lib/plan.js";
import { agentsLine, apart, chatName } from "../lib/brain/sense.js";
import { agentGroups, newestWork, withCurrency } from "../lib/brain/work.js";
import { afterWords, atWorkWords, crewOf, jobsOn, kidsWords, nameOf, stateOf } from "../lib/agents/model.js";
import { askSlips, dueWords, quietDays } from "../lib/brain/slips.js";
import { remember, switchHtml } from "./brain.js";
import { threadVar, top } from "../lib/threads.js";
import { fold as gyrus, lightFold } from "../lib/fold.js";
import { todayIso } from "../lib/money/format.js";
import { dealBrings, projectBrings } from "../lib/money/worth.js";

const visible = () => store.projects.filter((p) => !p.hidden);
const thread = (id) => `<i class="thread" style="--th:${id ? threadVar(id) : "var(--line-2)"}" aria-hidden="true"></i>`;
const phref = (slug) => `#/p/${enc(slug)}`;
const back = (to = "#/projects", label = "Projects") => `<a class="back" href="${to}">← ${esc(label)}</a>`;
// Something that may fail without taking the page with it. Being signed out still does.
const soft = (job) => job.catch((e) => { if (e instanceof AuthError) throw e; return { failed: e }; });
const days = (p) => quietDays(p.active_at, Date.now() / 1000);
const getBrief = (slug) => api(`/brief?slug=${enc(slug)}`).catch((e) => (e.status === 404 ? null : Promise.reject(e)));

// What the owner typed or ticked on the index. It outlives a redraw, not a visit to another section.
let find = "", picked = null; // picked: a Set of slugs while choosing several
let showNow = false; // all of Now, not only the first few
let form = null, refocus = null; // the open name field on the areas page, and what to focus after a redraw
addEventListener("hashchange", () => {
  form = null;
  if (/^#\/projects(\?|$)/.test(location.hash)) return;
  picked = null;
  showNow = false;
  if (!location.hash.startsWith("#/p/")) find = "";
});

// M moves the project under the keyboard (app.js does that). With nothing focused it takes the one `pick` names.
function moveKey(root, pick) {
  const on = (e) => {
    if (!root.isConnected) return document.removeEventListener("keydown", on);
    if (e.key.toLowerCase() !== "m" || e.ctrlKey || e.metaKey || e.altKey || document.querySelector("dialog[open]")) return;
    if (e.target.closest?.("[data-slug], input, textarea, select, [contenteditable]")) return;
    const slug = pick();
    if (slug) { e.preventDefault(); openMove(slug); }
  };
  document.addEventListener("keydown", on);
}

// ---------- the index ----------
const firstStep = new Map(); // slug -> { text }: what stood there last, until it is read again
const stepOf = (p) => { const s = firstStep.get(p.slug); return s ? s.text : null; };

// The one order of the app first (lib/next.js), in its words, then what the project's own page says.
const order = (fin) => lineup(fin.pages, fin.money, todayIso());
const stepsOf = (fin, slug, left) => projectSteps(slug, order(fin), left, fin.pages);

const pickBox = (p) => `<input class="pick" type="checkbox" data-pick="${esc(p.slug)}" aria-label="Choose ${esc(p.name)}">`;
const rowAttrs = (p, cls) => `class="${cls}" data-slug="${esc(p.slug)}" data-find="${esc([p.name, p.path, areaLabel(p.category), p.brief?.monetization].filter(Boolean).join(" ").toLowerCase())}"`;
function stepText(p) {
  const known = stepOf(p);
  if (known) return `<span title="${esc(known)}">${esc(gist(known.replace(AGENT, "")))}</span>`;
  return known === null ? "…" : `<span class="dim">No next step written yet</span>`;
}
// Short names in lists: "Ploverbell (ploverbell.example)" reads as "Ploverbell". The project's page has the whole name.
const shortName = (p) => p.name.replace(/\s+\([^()]*\)$/, "") || p.name;
const since = (p) => { const d = days(p); return d === null ? "" : d === 0 ? "today" : d === 1 ? "yesterday" : `${d} days ago`; };

const FEW = 6; // how many of Now show before "Show more"
function entry(p, i) {
  return `<li ${rowAttrs(p, i >= FEW ? "entry extra" : "entry")}>${pickBox(p)}
    <a href="${phref(p.slug)}" draggable="false">${gyrus(p) || thread(p.category)}<span class="nm">${esc(shortName(p))}</span>
      <span class="step" data-step="${esc(p.slug)}">${stepText(p)}</span>
      <span class="onit" data-live="${esc(p.slug)}" hidden></span><span class="when">${quiet(p)}</span><span class="worth" data-worth="${esc(p.slug)}"></span></a>${moveBtn(p)}</li>`;
}
// Worked on today says nothing; a project nobody touched for a week does.
const quiet = (p) => { const d = days(p); return d === null || d < 2 ? "" : d < 7 ? since(p) : `Quiet for ${d} days`; };
const line = (p) => `<li ${rowAttrs(p, "line")}>${pickBox(p)}<a href="${phref(p.slug)}" draggable="false">${gyrus(p, { cls: "gy-s" })}<span class="nm">${esc(shortName(p))}</span><span class="onit" data-live="${esc(p.slug)}" hidden></span><span class="br" data-brings="${esc(p.slug)}"></span><span class="when">${since(p)}</span></a>${moveBtn(p)}</li>`;
// Grouped by area in the order the owner keeps them; inside one area, by its sub-areas.
function grouped(list, area) {
  const keyOf = (p) => (cat(p.category) ? (area ? p.category : top(p.category)) : "");
  const order = [...store.cats.map((c) => c.id), ""];
  return order.map((id) => {
    const mine = list.filter((p) => keyOf(p) === id);
    if (!mine.length) return "";
    const name = id ? cat(id).name : "Unsorted";
    return `<section class="group"><h3>${thread(id)} ${esc(name)} <span class="dim num">${mine.length}</span></h3><ul>${mine.map(line).join("")}</ul></section>`;
  }).join("");
}

const fold = (status, name, list, body, open) => `<details class="fold pile p-${status}" data-keep="pile-${status}" data-drop="${status}"${open ? " open" : ""}><summary>${name} <span class="num">${list.length}</span></summary><div class="fold-in">${body}</div></details>`;

const STARTER = ["Products", "Client work", "Internal tools", "Brand & marketing", "R&D", "Learning"];

export async function projects(qs) {
  await core();
  if (!qs) remember("list");
  const q = new URLSearchParams(qs || ""), area = q.get("area") || "", onlyDone = q.get("show") === "done";
  const all = visible();
  const known = !area || area === "none" || cat(area);
  const here = area ? all.filter((p) => inArea(p, area)) : all;
  const by = Object.fromEntries(STATUSES.map((s) => [s, here.filter((p) => pile(p) === s)]));
  const nowAll = all.filter((p) => pile(p) === "now");
  const unchecked = all.filter(guessed).length;
  const url = (a, done = onlyDone) => { const s = [a && `area=${enc(a)}`, done && "show=done"].filter(Boolean).join("&"); return `#/projects${s ? `?${s}` : ""}`; };

  if (!all.length) return {
    title: "Projects",
    html: `<div class="v-projects">${empty("first-run", "No projects yet", "Add your code folders to <code>project_roots</code> in Arqab's config, then run <code>arqab index</code>. They show up here.")}</div>`,
  };

  // One list of areas with their counts, sub-areas under their parent.
  const inPlay = onlyDone ? all.filter((p) => pile(p) === "done") : all;
  const option = (id, name, deep) => {
    const k = inPlay.filter((p) => !id || inArea(p, id)).length;
    return k || id === area ? `<option value="${esc(id)}"${id === area ? " selected" : ""}>${deep ? "\u2003" : ""}${esc(name)} (${k})</option>` : "";
  };
  const nav = store.cats.length ? `<select class="field" id="area" aria-label="Area">${option("", "All areas")}${store.cats.map((c) => option(c.id, c.name, c.depth)).join("")}${option("none", "Unsorted")}</select>` : "";
  const noAreas = store.cats.length ? "" : `<div class="noareas"><p>Projects aren't grouped yet. Areas are the parts of your company.</p><button class="btn" type="button" data-act="starter">Use six usual areas</button><a class="ghost" href="#/projects/areas">Make my own</a></div>`;

  const over = nowAll.length > NOW_LIMIT, where = area ? " in this area" : "";
  const none = (text) => `<p class="none dim">${text}</p>`;
  // The ones worked on last come first.
  by.now.sort((a, b) => (b.active_at || 0) - (a.active_at || 0));
  const more = area ? 0 : by.now.length - FEW;
  const now = `<section class="pile p-now${showNow || more <= 0 ? " all" : ""}" data-drop="now" aria-labelledby="pile-now"><h2 id="pile-now">Now${over ? ` <span class="dim">${nowAll.length - NOW_LIMIT} over your limit of ${NOW_LIMIT}</span>` : ""}</h2>
    ${by.now.length ? `<ul data-slot="now">${by.now.map((p, i) => entry(p, area ? 0 : i)).join("")}</ul>` : none(area ? "Nothing in Now in this area." : `Nothing in Now. Choose up to ${NOW_LIMIT}: press “Move projects” at the bottom.`)}
    ${more > 0 || over ? `<p class="under">${more > 0 && !showNow ? `<button class="link" type="button" data-act="more">Show ${more} more</button>` : ""}${over ? `<button class="link" type="button" data-act="park">Park one</button>` : ""}</p>` : ""}</section>`;
  const piles = onlyDone ? "" : `${now}<div class="folds">
    ${fold("next", "Next", by.next, by.next.length ? `<ul>${by.next.map((p) => entry(p, 0)).join("")}</ul>` : none(`Nothing queued${where}.`), !!area && by.next.length)}
    ${fold("parked", "Parked", by.parked, by.parked.length ? `<div class="index">${grouped(by.parked, area)}</div>` : none(`Nothing parked${where}.`), !!area && by.parked.length)}`;
  const done = fold("done", "Finished", by.done, by.done.length ? `<div class="index">${grouped(by.done, area)}</div>` : none(`Nothing finished${where}. A project you move to Done shows up here.`), onlyDone);
  const tidy = `<details class="fold tidy" data-keep="tidy"><summary>Tidy up</summary><div class="fold-in"><p class="acts">
      <button class="ghost" type="button" data-act="pick" aria-pressed="false">Move projects</button>
      <a class="ghost" href="#/projects/areas">Edit areas</a>
      ${unchecked ? `<a class="ghost" href="#/projects/check">Check the sorting of ${unchecked}</a>` : ""}</p>
      <p class="keys small dim">You can also drag a project to another pile, or point at it and press <kbd>M</kbd>.</p></div></details>`;

  const html = `<div class="v-projects v-index">
    ${onlyDone ? back(url(area, false), "All projects") : ""}
    <header class="top-line">
      <h1>${onlyDone ? "Finished projects" : "Projects"}</h1>
      ${switchHtml("list")}
      <input class="field" id="find" type="search" placeholder="Find a project" aria-label="Find a project by name, folder, area or money" autocomplete="off" value="${esc(find)}">
      ${nav}
    </header>
    ${store.orgError ? `<p class="error" role="alert">There is a mistake in organize.toml, the file that keeps your statuses and areas: ${esc(store.orgError)}</p>` : ""}
    ${noAreas}
    ${known ? "" : `<p class="none">That area no longer exists. <a href="#/projects">Show all projects</a></p>`}
    <p class="none" id="nohit" role="status" hidden></p>
    ${!known ? "" : onlyDone ? `<div class="folds">${done}${tidy}</div>` : `${piles}${done}${tidy}</div>`}
    <div class="dropbar" aria-hidden="true">${STATUSES.map((s) => `<div data-drop="${s}">${STATUS_LABEL[s]}</div>`).join("")}</div>
    <form class="pickbar" hidden>
      <p role="status"><b class="num" id="pick-n">0</b> chosen</p>
      <div class="to">${STATUSES.map((s) => `<button class="ghost" type="button" data-to="${s}">${STATUS_LABEL[s]}</button>`).join("")}</div>
      ${store.cats.length ? `<div class="to"><select class="field" name="area" aria-label="Area">${store.cats.map((c) => `<option value="${esc(c.id)}">${c.depth ? "\u2003" : ""}${esc(c.name)}</option>`).join("")}<option value="">Unsorted</option></select><button class="ghost" type="submit">Set area</button></div>` : ""}
      <button class="link" type="button" data-act="unpick">Cancel</button>
    </form>
  </div>`;
  return { html: html.replace('v-index"', 'v-index page"'), title: onlyDone ? "Finished projects" : "Projects", after: (root) => wireIndex(root.querySelector(".v-index"), nowAll) };
}

function wireIndex(root, nowAll) {
  // One lit cell: the project your next job is in, the job Home and Money name too. When that job is in none of these, the one that
  // slips most (lib/brain/slips.js, as on the Map), else the one worked on last. It says why, and is chosen once, so nothing jumps.
  const wall = root.querySelector('[data-slot="now"]');
  let lit = null;
  const WHY = { needs: ["It needs you"], late: ["Its next step is late"], due: ["Its next step is due"], quiet: ["Quiet the longest"] };
  let deals = null, all = null, slipped = null; const isHere$ = (slug) => [...wall.children].find((li) => li.dataset.slug === slug);
  // Until it is known which, the first one already takes the room of the lit cell, so nothing below drops when it comes.
  const hold = (li) => { wall?.querySelector(".lead")?.classList.remove("lead"); wall?.querySelector(".why")?.remove(); if (li) { li.classList.add("lead"); li.querySelector("a").insertAdjacentHTML("afterbegin", `<span class="why" aria-hidden="true">&nbsp;</span>`); } };
  hold(wall?.firstElementChild);
  const choose = (p, now = false) => {
    if (lit || !wall || (!now && !all)) return;
    const up = all?.[0], next = up?.project && isHere$(up.project);
    if (next) return light(next, up.kind === "collect" ? "Your next job, for the deal you won" : "Your next job");
    if (!slipped && !now) return;
    const here = (slipped?.rows || []).filter((r) => isHere$(r.slug)), x = here[0], slug = x?.slug, same = x ? here.filter((y) => y.kind === x.kind).length : 0;
    const ask = x?.kind === "needs" && needsOf(p).find((y) => y.project === slug);
    light(slug ? isHere$(slug) : wall.firstElementChild, ask ? `It needs you: ${esc(ask.title)}` : x ? WHY[x.kind][same > 1 ? 1 : 0] || WHY[x.kind][0] : "Worked on last");
  };
  const light = (li, why) => { if (lit || !li) return; lit = li; hold(null); li.querySelector("a").insertAdjacentHTML("afterbegin", `<span class="why">${why}</span>`); li.classList.add("lead"); lightFold(li.querySelector(".gy"), true); if (wall.firstElementChild !== li) wall.prepend(li); tissue(li, { area: bySlug(li.dataset.slug)?.category || "none", seed: li.dataset.slug }); };
  if (wall) askSlips().then((v) => { slipped = v; choose(pulse.now); }, () => {});
  const rows = [...root.querySelectorAll("li[data-slug]")];
  const $ = (sel) => root.querySelector(sel);

  // ---------- find ----------
  const input = $("#find"), nohit = $("#nohit"), piles = [...root.querySelectorAll("details.pile")];
  let before = null; // which folds were open before a search opened them all
  function filter() {
    find = input.value;
    const words = find.trim().toLowerCase().split(/\s+/).filter(Boolean), on = words.length > 0;
    let hits = 0;
    for (const li of rows) {
      li.hidden = !words.every((w) => li.dataset.find.includes(w));
      if (!li.hidden) hits++;
    }
    root.classList.toggle("finding", on);
    root.querySelectorAll(".group").forEach((g) => { g.hidden = !g.querySelector("li:not([hidden])"); });
    root.querySelectorAll(".pile").forEach((s) => { s.hidden = on && !s.querySelector("li:not([hidden])"); });
    if (on) { before ||= piles.map((d) => d.open); piles.forEach((d) => { d.open = true; }); }
    else if (before) { piles.forEach((d, i) => { d.open = before[i]; }); before = null; }
    nohit.hidden = !on || hits > 0;
    nohit.textContent = nohit.hidden ? "" : `No project here matches “${find.trim()}”.`;
  }
  input.addEventListener("input", filter);
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") rows.find((li) => li.offsetParent)?.querySelector("a").click();
  });
  $("#area")?.addEventListener("change", (e) => { const q = new URLSearchParams(location.hash.split("?")[1] || ""); if (e.target.value) q.set("area", e.target.value); else q.delete("area"); location.hash = `#/projects${q.size ? `?${q}` : ""}`; });
  filter();

  // ---------- next actions, read from the briefs once the page is up ----------
  // Two at a time, and none once you have left: a browser opens only six lines to Arqab, and the page you go to needs one.
  const fin = finished(), waiting = [...root.querySelectorAll("[data-step]")], fill = async (el) => {
    const p = bySlug(el.dataset.step), b = p.brief ? await getBrief(p.slug).catch(() => undefined) : null;
    if (b === undefined) { el.innerHTML = `<span class="dim">Couldn't read its page</span>`; return; }
    firstStep.set(p.slug, { text: stepsOf(await fin, p.slug, stepsLeft(nextActions(b?.markdown), await fin, p, b?.meta?.refreshed).filter((s) => !s.done).map((s) => s.text))[0]?.title || "" });
    el.innerHTML = stepText(p);
  }, take = async () => { for (let el; root.isConnected && (el = waiting.shift());) await fill(el); };
  take(); take();

  // ---------- what is due on it, or what it brings in ----------
  fin.then((f) => {
    const m = f.money || {}; all = order(f); deals = (m.deals || []).map((d) => { const n = dealNext(d, all); return { ...d, next: n.text, due: n.due, led: !!n.text }; }); choose(pulse.now);
    const now = todayIso(), cur = m.goal?.currency || "";
    for (const el of root.querySelectorAll("[data-brings]")) el.textContent = projectBrings(el.dataset.brings, m) || (bySlug(el.dataset.brings)?.status === "next" ? "No income yet" : "");
    const worths = () => { for (const el of root.querySelectorAll("[data-worth]")) {
      const slug = el.dataset.worth, mine = deals.filter((d) => d.project === slug), due = mine.filter((d) => d.due).sort((a, b) => (a.due < b.due ? -1 : 1))[0], fresh = mine.find((d) => d.stage === "won" && d.won_at && Date.parse(now) - Date.parse(d.won_at) < 7 * 864e5);
      // What its next step brings: the deal that step belongs to. A row says that in place of what the project brings already; the lit one says both.
      const up = all.find((x) => x.project === slug), led = lit?.dataset.slug === slug, job = up?.move?.deal && dealBrings(m.deals.find((d) => d.id === up.move.deal), cur), brings = projectBrings(slug, m);
      const word = due ? `<b class="${due.due < now ? "red" : ""}">${dueWords(due.due, now)}</b>` : fresh ? `<b>Won: ${esc(fresh.name)}</b>` : "";
      // Where its next step stands, when there is more to say of it than its day.
      const nx = all.find((x) => x.project === slug), own = firstStep.get(slug)?.text, r = nx ? stepReady(stepOf$(nx)) : own ? stepReady({ title: gist(own.replace(AGENT, "")), project: slug }) : null;
      const h = `${word}${r ? `<span class="jobw">${r.words}</span>` : ""}${job ? `<span class="jobw">${esc(job)}</span>` : ""}${job && (job === brings || !led) ? "" : `<span class="br">${esc(brings || "No income yet")}</span>`}`;
      if (el.dataset.was !== h) { el.dataset.was = h; el.innerHTML = h; }
    } };
    worths(); pulse.on(worths, root);
  }, () => {});

  // ---------- agents at work on a project, live ----------
  const spots = [...root.querySelectorAll("[data-live]")];
  if (wall) setTimeout(() => choose(pulse.now, true), 1500); // no live feed or no money: with what is known
  const onIt = (p) => {
    for (const el of spots) {
      const work = jobsOn(p, el.dataset.live).length, need = needsOf(p).filter((x) => x.project === el.dataset.live).length;
      const li = el.closest("li"); lightFold(li?.querySelector(".gy"), work > 0 || li?.classList.contains("lead"));
      const text = [work && `<span class="s-working">${atWorkWords(work)}</span>`, need && `<span class="red">${needWords(need)}</span>`].filter(Boolean).join(", ");
      if (el.dataset.was === text) continue;
      el.dataset.was = text;
      el.innerHTML = text;
      el.hidden = !text;
    }
  };
  pulse.on((p) => { if (p && deals) choose(p); onIt(p); }, root);
  watchAgents(() => onIt(pulse.now), root); if (!agentLink.swarm) readAgents().catch(() => {});

  // ---------- what just moved ----------
  for (const li of rows) if (landed.has(li.dataset.slug)) li.classList.add("landed");
  landed.clear();

  // ---------- choosing several ----------
  const bar = $(".pickbar"), pickBtn = $('.tidy [data-act="pick"]');
  function drawPick() {
    root.classList.toggle("picking", !!picked);
    pickBtn.setAttribute("aria-pressed", String(!!picked));
    bar.hidden = !picked;
    if (!picked) return;
    root.querySelectorAll("[data-pick]").forEach((c) => { c.checked = picked.has(c.dataset.pick); c.closest("li").classList.toggle("on", c.checked); });
    $("#pick-n").textContent = picked.size;
    bar.querySelectorAll("[data-to], [type=submit]").forEach((b) => { b.disabled = !picked.size; });
  }
  // Only what is on this page can be chosen, so nothing unseen is ever moved.
  if (picked) picked = new Set([...picked].filter((s) => rows.some((li) => li.dataset.slug === s)));
  drawPick();
  const toggle = (slug) => { if (!picked.delete(slug)) picked.add(slug); drawPick(); };
  const send = (set) => { const slugs = [...picked]; picked = null; moveMany(slugs, set); };
  bar.addEventListener("submit", (e) => { e.preventDefault(); if (picked?.size) send({ category: bar.elements.area.value || null }); });
  root.addEventListener("change", (e) => { if (e.target.dataset.pick && picked) toggle(e.target.dataset.pick); });

  root.addEventListener("click", async (e) => {
    const link = picked && e.target.closest("li[data-slug] a");
    if (link && !e.ctrlKey && !e.metaKey) { e.preventDefault(); toggle(link.closest("li").dataset.slug); return; }
    const to = e.target.closest("[data-to]")?.dataset.to;
    if (to && picked?.size) { send({ status: to }); return; }
    const btn = e.target.closest("[data-act]"), act = btn?.dataset.act;
    if (act === "more") { showNow = true; $(".p-now").classList.add("all"); btn.remove(); $(".p-now .extra a")?.focus(); }
    if (act === "pick" && !picked) { showNow = true; $(".p-now")?.classList.add("all"); piles.forEach((d) => { d.open = true; }); }
    if (act === "pick" || act === "unpick") { picked = act === "pick" && !picked ? new Set() : null; drawPick(); if (!picked) [...root.querySelectorAll('[data-act="pick"]')].find((b) => b.offsetParent)?.focus(); }
    if (act === "park") {
      const d = openSheet({
        title: "Park one", cls: "move",
        body: `<p>It leaves Now and waits in Parked. Nothing is deleted.</p><ul class="swap">${nowAll.map((p) => `<li><span>${esc(p.name)}</span><button class="ghost" type="button" data-park="${esc(p.slug)}">Park</button></li>`).join("")}</ul>`,
      });
      d.querySelector(".swap").addEventListener("click", (ev) => { if (ev.target.closest("[data-park]")) closeSheet(); });
    }
    if (act === "starter") {
      btn.disabled = true;
      try { await saveTree(STARTER.map((name) => ({ name, children: [] }))); changed(); } catch (err) { toast(err.offline ? err.message : "Couldn't save. Nothing changed.", { error: true }); btn.disabled = false; }
    }
  });

  moveKey(root, () => root.querySelector("li[data-slug]:hover")?.dataset.slug);
  if (matchMedia("(pointer: fine)").matches) wireDrag(root, rows);
}

function wireDrag(root, rows) {
  let slug = null, zone = null;
  const light = (z) => { if (z === zone) return; zone?.classList.remove("over"); zone = z; zone?.classList.add("over"); };
  const end = () => { slug = null; light(null); root.classList.remove("dragging"); root.querySelector(".held")?.classList.remove("held"); };
  rows.forEach((li) => { li.draggable = true; });
  root.addEventListener("dragstart", (e) => {
    const li = e.target.closest?.("li[data-slug]");
    if (!li) return;
    slug = li.dataset.slug;
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", bySlug(slug)?.name || slug);
    // Changing the page inside dragstart can cancel the drag, so the targets appear a moment later.
    setTimeout(() => {
      if (!slug) return;
      li.classList.add("held");
      root.classList.add("dragging");
      root.querySelectorAll(".dropbar [data-drop]").forEach((z) => z.classList.toggle("is", z.dataset.drop === pile(bySlug(slug))));
    });
  });
  root.addEventListener("dragover", (e) => {
    const z = slug && e.target.closest?.("[data-drop]");
    light(z && z.dataset.drop !== pile(bySlug(slug)) ? z : null);
    if (zone) { e.preventDefault(); e.dataTransfer.dropEffect = "move"; }
  });
  root.addEventListener("drop", (e) => {
    if (!slug || !zone) return;
    e.preventDefault();
    const what = slug, to = zone.dataset.drop;
    end();
    if (picked?.size > 1 && picked.has(what)) { const all = [...picked]; picked = null; moveMany(all, { status: to }); } else moveTo(what, to);
  });
  root.addEventListener("dragend", end);
}

// ---------- one project ----------
const missing = { title: "Project not found", html: `<div class="v-projects">${back()}${empty("gone", "Project not found", "It may have been renamed or merged into another project.", `<a class="btn" href="#/projects">See all projects</a>`)}</div>` };

// A git remote as a web address: "git@github.com:me/x.git" too. Anything else is not a link.
function webAddress(remote) {
  const r = String(remote || "").trim();
  const ssh = /^(?:ssh:\/\/)?git@([\w.-]+)[:/](.+?)(?:\.git)?$/.exec(r);
  if (ssh) return `https://${ssh[1]}/${ssh[2]}`;
  if (!/^https?:\/\//i.test(r)) return "";
  try { const u = new URL(r); u.username = u.password = ""; return u.href.replace(/\.git$/, ""); } catch { return ""; }
}

function codeFacts(p) {
  if (!isHere(p)) return `<p class="dim">Its folder isn't on this computer. The chats came from ${esc(machinesOf(p).join(", "))}.</p>`;
  if (!p.is_git) return `<p class="dim">This folder keeps no history, so Arqab can't tell what changed.</p>`;
  return `<dl><div><dt>Branch</dt><dd>${esc(p.branch || "none")}</dd></div>
    <div><dt>Changed files</dt><dd>${p.dirty ? n(p.dirty, "file") : "none"}</dd></div>
    ${p.last_commit ? `<div><dt>Last saved change</dt><dd>${esc(p.last_commit)} <span class="dim">${when(p.last_commit_at)}</span></dd></div>` : ""}</dl>`;
}
function folders(p) {
  const seen = new Set(), list = [];
  for (const a of [{ path: p.path, machine: null }, ...(p.aliases || [])]) {
    const key = String(a.path || "").replace(/\\/g, "/").toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    // The main folder is listed first; an alias may say which computer it is on.
    list.push({ path: a.path, machine: a.machine || (p.aliases || []).find((x) => x.path === a.path)?.machine });
  }
  if (!list.length) return `<p class="dim">No folder known.</p>`;
  return `<ul>${list.map((f) => `<li><span class="mono">${esc(short(f.path))}</span> ${machineTag(f.machine)}<button class="link" type="button" data-copy="${esc(f.path)}">Copy path</button></li>`).join("")}</ul>`;
}

// Arqab never writes a brief itself: it hands an agent the prompt.
async function askForBrief(slug) {
  let prompt;
  try { prompt = await api(`/brief/prompt?slug=${enc(slug)}`); } catch (e) { return toast(e.offline ? e.message : "Couldn't get the prompt.", { error: true }); }
  openSheet({
    title: "Have its page written", cls: "move",
    body: `<p>Give this to an agent on your computer. The page shows up here once the agent saves the file.</p>
      <pre class="prompt">${esc(prompt.prompt)}</pre>
      <p class="hint">On a phone, copy the full context instead and paste it into any agent.</p>`,
    foot: `<button class="ghost" type="button" data-ctx>Copy full context</button><button class="btn" type="button" data-copy="${esc(prompt.prompt)}">Copy prompt</button>`,
  }).querySelector("[data-ctx]").addEventListener("click", (e) => copyContext(slug, e.currentTarget));
}
async function copyContext(slug, btn) {
  const said = btn.textContent;
  try { await navigator.clipboard.writeText((await api(`/brief/context?slug=${enc(slug)}`)).context); btn.textContent = "Copied"; } catch { btn.textContent = "Couldn't copy"; }
  setTimeout(() => { btn.textContent = said; }, 2500);
}

// Send one chat to another project: tap the project and it is done, with Undo.
async function moveChat(s, slug, gone) {
  const data = await api(`/session?id=${enc(s.id)}`).catch(() => ({}));
  const send = async (to) => { await post("/chat", { id: s.id, slug: to }); await core(true); };
  const go = async (to, name) => {
    closeSheet();
    // It leaves the list at once and comes back if the save fails.
    const back = gone();
    toast("Moving the chat…");
    try {
      await send(to);
      toast(to ? `Chat moved to ${name}.` : "Chat went back to its folder's project.", { action: "Undo", onAction: () => send(data.moved ? slug : null).then(changed, (e) => toast(e.message, { error: true })) });
    } catch (e) { back(); toast(e.offline ? e.message : `Couldn't move the chat: ${e.message}`, { error: true }); }
  };
  const list = visible().filter((p) => p.slug !== slug).sort((a, b) => STATUSES.indexOf(pile(a)) - STATUSES.indexOf(pile(b)) || a.name.localeCompare(b.name));
  const d = openSheet({
    title: "Move this chat to", cls: "move",
    body: `<input class="field" type="search" id="mc-find" placeholder="Find a project" aria-label="Find a project" autocomplete="off">
      ${data.moved ? `<button class="ghost" type="button" data-chat-to="">Back to where its folder puts it</button>` : ""}
      <ul class="tolist">${list.map((p) => `<li><button type="button" data-chat-to="${esc(p.slug)}">${thread(p.category)}<span class="nm">${esc(p.name)}</span></button></li>`).join("")}</ul>`,
  });
  d.querySelector("#mc-find").addEventListener("input", (e) => { const q = e.target.value.trim().toLowerCase(); d.querySelectorAll(".tolist li").forEach((li) => { li.hidden = !li.textContent.toLowerCase().includes(q); }); });
  d.querySelector("form").addEventListener("submit", (e) => { e.preventDefault(); d.querySelector(".tolist li:not([hidden]) button")?.focus(); });
  d.querySelector(".sheet-body").addEventListener("click", (e) => { const b = e.target.closest("[data-chat-to]"); if (b) go(b.dataset.chatTo || null, bySlug(b.dataset.chatTo)?.name); });
  d.querySelector("#mc-find").focus();
}
const chatLine = (s) => `<li data-id="${esc(s.id)}"><a href="#/c/${enc(s.id)}"><span class="nm">${esc(chatName(s.title))}</span><span class="last">${esc(lastWords.get(s.id) || "")}</span><span class="meta">${when(s.updated_at)}, ${n(s.message_count || 0, "message")}${s.machine ? `, on ${esc(s.machine)}` : ""}</span></a><button class="chip" type="button" data-chat="${esc(s.id)}" aria-label="Move this chat: ${esc(chatName(s.title))}">Move</button></li>`;

// The same job done several times is one line: what came out of it, how often, and the way to each run.
const groupLine = (g) => `<li class="ran"><a href="${g.runs[0].href}"><span class="nm">${esc(g.title)}</span>${g.out ? `<span class="last">${esc(g.out)}</span>` : ""}<span class="meta">${g.runs.length > 1 ? `${g.runs.length} times, last ` : ""}${when(g.runs[0].at)}</span></a>${g.runs.length > 1 ? `<p class="meta before">Earlier: ${g.runs.slice(1, 5).map((r) => `<a href="${r.href}">${when(r.at)}</a>`).join(" ")}</p>` : ""}</li>`;

// The last thing said in a chat, in one line: names repeat, this does not. Read once for each chat shown, one after the other.
const lastWords = new Map();
async function readLast(root, list) {
  for (const s of list) {
    if (!root.isConnected) return;
    if (!lastWords.has(s.id) && (s.message_count || 0) < 400) {
      const chat = await api(`/session?id=${enc(s.id)}`).catch(() => null), m = chat?.messages?.filter((x) => x.role === "assistant" && x.text?.trim()).at(-1);
      lastWords.set(s.id, m ? plain(noTitle(m.text, s.title, chatName(s.title)).replace(/^\s*(?:#+|[-*]|\d+\.)\s+/gm, "")).replace(/\s+/g, " ").trim().slice(0, 160) : "");
    }
    const el = root.querySelector(`.chatlist li[data-id="${CSS.escape(s.id)}"] .last`);
    if (el) el.textContent = lastWords.get(s.id) || "";
  }
}

// A page written by an agent calls its owner "the user". Where Arqab speaks, that is you; the page itself stays as written.
const AGENT = /^agent:\s*/i; // a step an agent can do is written "Agent: ..."
export const toYou = (t) => t.replace(/^The (?:user|owner)'s (?:own )?(?:\([^)]*\) )?/, (m) => (/own /.test(m) ? "Your own " : "Your "));
const isWhat = (s) => !s.title || /^what it is/i.test(s.title);
const isState = (s) => /^(where i left off|current state|state\b)/i.test(s.title);

// The first word of the live connection, or half a second: then the page stands still from its first frame.
const heard = () => new Promise((ok) => { if (pulse.now) return ok(); const off = pulse.on((p) => { if (p) { off(); ok(); } }); setTimeout(() => { off(); ok(); }, 500); });
const askLine = (slug) => { const ask = pulse.now ? needsOf(pulse.now).filter((x) => x.project === slug) : []; return ask.length ? `<a href="${needHref(ask[0])}"><b class="red">${needWords(ask.length)}</b> ${esc(ask[0].title)}</a>` : ""; };


// Where you left off: the newest real work here, when it was, and the way to it. The page's own words are only for a project nothing was done in.
const WHOSE = { chat: "your chat", agent: "an agent's work", note: "a note" };
function leftLine(w, wrote) {
  if (!w) return wrote ? mdLine(wrote) : "";
  return `<a href="${esc(w.href)}">${esc(w.title)}</a>, ${w.live ? (w.kind === "agent" ? "an agent is on it now" : "still at work") : `${WHOSE[w.kind]}, ${when(w.at)}${w.back ? ". You took your answer back" : ""}`}`;
}
export async function project(slug) {
  await core();
  const p = bySlug(slug);
  if (!p) return missing;
  const notesJob = api(`/brain/memories?project=${enc(slug)}&limit=200`).catch((e) => ({ failed: e })), chatsJob = Promise.all([soft(api(`/sessions?slug=${enc(slug)}&limit=200`)), api("/swarm").catch(() => null), notesJob]), soon = Promise.race([chatsJob, new Promise((ok) => setTimeout(ok, 500))]).catch(() => null), [b, fin, , early] = await Promise.all([soft(getBrief(slug)), finished(), heard(), soon]); // chats that take longer fill in once they are here
  const text = b && !b.failed ? b.markdown : "";
  const parts = sections(text);
  const what = parts.filter(isWhat).map((s) => s.body.replace(/^\s*# [^\n]*\n?/, "").replace(/^\s*\*\*What it is:?\*\*:?\s*/i, "")).filter(Boolean).join("\n\n");
  const [first] = firstSentence(what), colon = first?.indexOf(": ") ?? -1;
  const lead = first?.length > 140 && colon > 30 ? `${first.slice(0, colon)}.` : first; // the rest of a long sentence is in the page below
  const every = stepsLeft(nextActions(text), fin, slug, b?.meta?.refreshed), own = stepsOf(fin, slug, every.filter((s) => !s.done).map((s) => s.text)), steps = own.map((s) => s.text), past = every.filter((s) => s.done).map((s) => s.text);
  // The step may be a job of the plan with its help written, or a step on Money: then that is what the button opens.
  // By its id only: a job that merely sounds alike would open the wrong help.
  const up = own[0], mine = up && !AGENT.test(plain(up.text)) && (up.job || up.move) ? up : null, deal = up?.move && fin.money?.deals?.find((x) => x.id === up.move.deal);
  const factsNow = () => (up ? factsFor(up.minutes, up.move, deal, fin.money, todayIso(), deal?.stage === "won" ? "" : " if won", stepReady({ ...stepOf$(up), project: slug })) : ""), facts = factsNow();
  const brings = projectBrings(slug, fin.money);
  const rest = parts.filter((s) => !isWhat(s) && !/^next\b/i.test(s.title) && !/^how it makes money/i.test(s.title));
  const body = [...rest.filter(isState), ...rest.filter((s) => !isState(s))];
  const moneyBody = parts.find((s) => /^how it makes money/i.test(s.title))?.body;
  const inCash = (t) => withCurrency(t, fin.money?.goal?.currency), money = inCash((b && !b.failed && b.meta?.monetization) || p.brief?.monetization || "");
  const edit = `${phref(slug)}/edit`;
  const d = days(p), repo = webAddress(p.remote), t3 = store.summary?.t3_url;
  const agents = `#/agents/new?project=${enc(slug)}`;

  const age = p.brief?.age_days, [wrote] = firstSentence(parts.find((s) => /^where i left off/i.test(s.title))?.body || ""), newest = (got) => newestWork({ slug, rows: Array.isArray(got?.[0]) ? got[0] : [], missions: got?.[1]?.missions || [], agents: pulse.now?.agents || [], notes: got?.[2]?.memories || [] }), leftOff = early ? leftLine(newest(early), wrote) : "Looking…", asking = askLine(slug);

  const write = `<button class="ghost" type="button" data-act="write">Have it written</button><a class="link" href="${edit}">Write it myself</a>`;
  const step = b?.failed ? `<p class="error" role="alert">Couldn't read its page: ${esc(b.failed.message)}</p>`
    : steps.length ? `<p class="first">${esc(gist(own[0].title.replace(AGENT, "")))}</p>${up ? `<p class="by bits num" data-facts${facts ? "" : " hidden"}>${facts}</p>` : ""}${AGENT.test(plain(steps[0])) ? `<p class="by" data-by>An agent can do this.</p>` : ""}${steps.length > 1 || past.length ? `<details class="more then" data-keep="then"><summary>${[steps.length > 1 ? `Then ${steps.length - 1} more` : "", past.length ? `${past.length} done` : ""].filter(Boolean).join(", ")}</summary>${steps.length > 1 ? `<ol start="2">${own.slice(1).map((s) => `<li>${esc(gist(s.title.replace(AGENT, "")))}</li>`).join("")}</ol>` : ""}${past.length ? `<ul class="did">${past.map((s) => `<li>${esc(gist(plain(s).replace(AGENT, "")))} <span class="meta">Done</span></li>`).join("")}</ul>` : ""}</details>` : ""}`
    : past.length ? `<p class="first">All its next steps are done</p><p class="acts"><button class="ghost" type="button" data-act="write">Have new ones written</button><a class="link" href="${edit}">Write them myself</a></p>`
    : b ? `<p class="dim">None written yet. <a href="${edit}">Add one</a></p>`
    : `<p class="dim">Nothing is written about this project yet. An agent can write it from its chats.</p><p class="acts">${write}</p>`;
  const part = (key, name, body) => `<details class="fold" data-keep="p-${key}"><summary>${name}</summary><div class="fold-in">${body}</div></details>`;
  const whole = b && !b.failed ? part("brief", "The whole page", `<div class="story">${what ? `<section><h3>What it is</h3><div class="md">${md(what)}</div></section>` : ""}
      ${every.length ? `<section><h3>Next steps, in full</h3><ol class="md">${every.map((s) => `<li>${mdLine(s.text)}${s.done ? ` <span class="meta">Done</span>` : ""}</li>`).join("")}</ol></section>` : ""}
      ${body.map((s) => `<section><h3>${esc(plain(s.title))}</h3><div class="md">${md(s.body) || `<p class="dim">Nothing written here.</p>`}</div></section>`).join("")}</div>
      <p class="hint">${b.meta?.refreshed ? `Last refreshed ${esc(day(b.meta.refreshed))}${age != null ? `, ${age === 0 ? "today" : `${n(age, "day")} ago`}` : ""}.` : "This page has no date."}</p>
      <p class="acts"><a class="ghost" href="${edit}">Edit</a><button class="ghost" type="button" data-act="write">Refresh</button><button class="ghost" type="button" data-act="context">Copy everything for an agent</button></p>`) : "";

  const html = `<article class="v-projects v-project page">
    ${back()}
    <header class="mast" data-slug="${esc(slug)}">
      ${gyrus(p, { big: true })}<h1>${esc(p.name)}</h1>
      ${lead ? `<p class="stand">${mdLine(toYou(lead))}</p>` : ""}
      <p class="line-up meta"><span>${p.status ? STATUS_LABEL[p.status] : "No status, so it sits in Parked"}</span><a href="#/projects?area=${enc(cat(p.category) ? p.category : "none")}">${thread(p.category)} ${esc(areaLabel(p.category))}</a>${guessMark(p)}${brings ? `<span>${esc(brings)}</span>` : ""}<span>${d === null ? "No work logged" : `Worked on ${since(p)}`}</span>${moveBtn(p)}</p>
      <p class="left-off"${leftOff ? "" : " hidden"}><b>Where you left off:</b> <span>${leftOff}</span></p>
      <p class="ask-up"${asking ? "" : " hidden"}>${asking}</p>
    </header>
    <section class="steps" data-area="${esc(p.category || "none")}"><h2>Next step</h2>${step}
      <p class="acts">${mine ? `<button class="btn" type="button" data-job>Help me do it</button>` : ""}<a class="${mine ? "ghost" : "btn"}" data-start href="${esc(agents)}${steps.length && AGENT.test(plain(steps[0])) ? `&amp;goal=${enc(plain(steps[0]).replace(AGENT, ""))}` : ""}">Start an agent</a></p></section>
    <div class="two">
      <section aria-labelledby="h-live"><h2 id="h-live">Agents</h2><ul id="live" class="lines"></ul><p class="dim" id="nolive">Checking…</p><p class="under"><a class="link" href="#/agents" id="livemore" hidden></a></p></section>
      <section class="chats"><h2>Chats <span class="num" id="chat-n"></span></h2>
        <div class="filters" hidden></div>
        <ul class="chatlist lines"><li class="none dim">Looking…</li></ul>
        <p class="under"><button class="link" type="button" data-act="chats" hidden>Show all chats</button></p>
        <p class="hint" id="latest" hidden></p></section>
    </div>
    <div class="folds">
      ${part("money", "How it makes money", moneyBody ? `<div class="md">${md(inCash(moneyBody))}</div>` : money ? `<p class="md">${mdLine(money)}</p>` : `<p class="dim">Not written yet. <a href="${edit}">Add it</a></p>`)}
      ${whole}
      ${part("mem", "What the brain knows", `<div id="mem"><p class="dim">Looking…</p></div>`)}
      ${part("code", "Details", `<div class="folders">${folders(p)}</div>${codeFacts(p)}
        <p class="acts">${isHere(p) ? `<a class="ghost" id="t3" href="${esc(t3 || "#")}" target="_blank" rel="noopener"${t3 ? "" : " hidden"}>Open T3 Code</a>` : ""}${repo ? `<a class="ghost" href="${esc(repo)}" target="_blank" rel="noopener noreferrer">Repository</a>` : ""}</p>`)}
    </div>
  </article>`;

  return {
    html, title: p.name,
    after(root) {
      root.querySelector("[data-job]")?.addEventListener("click", () => (!mine.job ? openStep(mine.move, { money: fin.money, pages: fin.pages, done: () => finishStep(mine.move) }) : openJob(mine.job.page, mine.job.line, { money: fin.money, pages: fin.pages, done: (job) => ticker(mine.job.page, { draw() {}, save: saveTick, signedOut: () => { location.href = "/login"; }, tell(text, o) { toast(text === "Done." ? `Done: ${job.title}` : text, { ...o, ...(o?.onAction ? { onAction: async () => { await o.onAction(); changed(); } } : {}) }); changed(); } })(job.line, true) })));
      // Someone is on this step already: say so, and lead there instead of starting a second one.
      const go = root.querySelector("[data-start]"), idle = go && { href: go.getAttribute("href"), text: go.textContent }, by = root.querySelector("[data-by]"), can = by?.textContent;
      if (go && steps.length) pulse.on((v) => {
        const a = jobsOn(v, slug).map((j) => j.a).find((x) => sameJob(nameOf(x), steps[0]));
        go.href = a ? (a.mission ? `#/agents/m/${enc(a.mission)}` : `#/c/${enc(a.id)}`) : idle.href; go.textContent = a ? "See the agent on it" : idle.text; if (by) by.textContent = a ? "An agent is on it now." : can;
      }, root);
      const $ = (sel) => root.querySelector(sel);
      tissue($(".steps"), { area: $(".steps").dataset.area, seed: slug });
      let agent = null, machine = null, every = false, got = null, chats = [], count = p.chats || 0, many = false, theirs = new Set(), missions = [];
      { const el = $("[data-facts]"); let was = facts; if (el) pulse.on(() => { const h = factsNow(); if (h !== was) { was = h; el.innerHTML = h; el.hidden = !h; } }, root); }
      // It follows the work while you read, and never under your finger.
      let all = early; const left = $(".left-off"), follow = () => { if (!all) return; const h = leftLine(newest(all), wrote); if (left.dataset.was === h || left.matches(":hover, :focus-within")) return; left.dataset.was = h; left.lastElementChild.innerHTML = h; left.hidden = !h; };
      pulse.on(follow, root);
      // The chats of agents Arqab started fold away under yours. The number counts both, as on Home, in the brain and in the Library.
      const split = (rows) => { const { own, agents } = apart(rows); return { own: own.filter((s) => !theirs.has(s.id)), agents: rows.filter((s) => agents.includes(s) || theirs.has(s.id)) }; };
      const LATEST = 4;
      const draw = () => {
        if (!got) return;
        const rows = chats.filter((s) => (agent === null || (s.source || "") === agent) && (machine === null || (s.machine || "") === machine));
        const { own, agents } = split(rows), said = agentsLine(agents), was = $(".by-agents")?.open;
        $(".chatlist").innerHTML = rows.length ? (every ? paged(own.map(chatLine), 20) : own.slice(0, LATEST).map(chatLine).join("")) + (agents.length ? `<li><details class="more by-agents"${was ? " open" : ""}><summary><span>${said.count}</span><span class="meta">${esc(said.names)}</span></summary><ul>${agentGroups(agents, missions).map(groupLine).join("")}</ul></details></li>` : "")
          : `<li class="none dim">${got.failed ? `Couldn't load the chats: ${esc(got.failed.message)}` : chats.length ? "No chat matches both choices." : "No chats yet."}</li>`;
        $("#chat-n").textContent = (chats.length < 200 ? chats.length : count) || "";
        $('[data-act="chats"]').hidden = every || split(chats).own.length <= LATEST;
        $(".filters").hidden = !every || !many;
        $("#latest").hidden = !every || count <= chats.length;
        $("#latest").textContent = `These are the latest ${chats.length}.`;
      };
      chatsJob.then((done) => {
        const [r, ran] = done;
        if (!root.isConnected) return;
        all = done; missions = ran?.missions || []; follow();
        theirs = new Set((ran?.missions || []).map((m) => m.session).filter(Boolean));
        got = r;
        chats = Array.isArray(r) ? r : [];
        count = Math.max(count, chats.length);
        const tally = (key) => [...chats.reduce((m, s) => m.set(s[key] || "", (m.get(s[key] || "") || 0) + 1), new Map())].sort((x, y) => y[1] - x[1]);
        const chips = (list, what, name) => (list.length > 1 ? list.map(([v, k]) => `<button class="chip" type="button" data-${what}="${esc(v)}" aria-pressed="false">${esc(name(v))} ${k}</button>`).join("") : "");
        $(".filters").innerHTML = chips(tally("source"), "agent", sourceName) + chips(tally("machine"), "machine", (m) => (m ? `On ${m}` : "This computer"));
        many = !!$(".filters").firstElementChild;
        draw();
        readLast(root, split(chats).own.slice(0, LATEST));
      }, () => { location.href = "/login"; });
      draw();
      root.addEventListener("click", (e) => {
        const a = e.target.closest("[data-agent]"), m = e.target.closest("[data-machine]"), act = e.target.closest("[data-act]");
        if (act?.dataset.act === "write") askForBrief(slug);
        if (act?.dataset.act === "context") copyContext(slug, act);
        if (act?.dataset.act === "chats") { every = true; draw(); $(".chatlist a")?.focus({ preventScroll: true }); }
        const chat = e.target.closest("[data-chat]"), one = chat && chats.find((s) => s.id === chat.dataset.chat);
        if (one) moveChat(one, slug, () => {
          const at = chats.indexOf(one), show = () => { if (root.isConnected) draw(); };
          chats.splice(at, 1); count--; show();
          return () => { chats.splice(at, 0, one); count++; show(); };
        });
        if (a) agent = agent === a.dataset.agent ? null : a.dataset.agent;
        if (m) machine = machine === m.dataset.machine ? null : m.dataset.machine;
        if (!a && !m) return;
        root.querySelectorAll("[data-agent]").forEach((c) => c.setAttribute("aria-pressed", String(c.dataset.agent === agent)));
        root.querySelectorAll("[data-machine]").forEach((c) => c.setAttribute("aria-pressed", String(c.dataset.machine === machine)));
        draw();
      });
      // The T3 Code address comes with the summary; show the link once it is known.
      const link = $("#t3");
      if (link && !t3) summary().then((s) => { if (s.t3_url) { link.href = s.t3_url; link.hidden = false; } }, () => {});
      moveKey(root, () => slug);
      landed.clear();
      liveList(root, slug);
      memories($("#mem"), slug, notesJob);
    },
  };
}

// A step on Money, finished from here: said at once, with Undo.
async function finishStep(mv, on = true, undoes = null) {
  const turn = newId(), what = `${on ? "Done" : "Undo"}: ${mv.title}`;
  if (on) toast(what, { action: "Undo", onAction: () => finishStep(mv, false, turn) });
  try { await press("/money/move", { id: mv.id, status: on ? "done" : mv.status }, { id: turn, undoes, what }); } catch (e) {
    if (e instanceof AuthError) { location.href = "/login"; return; }
    toast(`${on ? "Not saved" : "Not undone"}. ${e.message}`, { error: true, ms: 20000, action: "Try again", onAction: () => finishStep(mv, on, undoes) });
  }
  changed();
}

// Agents on this project: who is on it now, then the last few that finished. Patched row by row so focus and reading place survive.
function liveList(root, slug) {
  const list = root.querySelector("#live"), none = root.querySelector("#nolive"), rest = root.querySelector("#livemore");
  let last = pulse.now;
  watchAgents(() => last && draw(last), root); if (!agentLink.swarm) readAgents().catch(() => {}); // what waits to be taken comes with the agents' records, not with the pulse
  pulse.on((p) => { last = p; draw(p); }, root);
  function draw(p) {
    // Each agent once, its helpers folded under it. What you answered is answered here too (crewOf reads it from lib/needs.js).
    const all = needsOf(p), mine = crewOf(p, slug).map((g) => ({ ...g.a, state: g.state, crew: g })), at = (a) => a.ended || a.updated || 0, over = (a) => ["done", "stopped", "answered", "lost"].includes(a.state);
    const mark = new Set(all.map((x) => x.id)), needs = (a) => (mark.has(a.id) || mark.has(a.mission) ? 0 : 1);
    const live = mine.filter((a) => (!over(a) || !needs(a)) && a.state !== "idle").sort((a, b) => needs(a) - needs(b) || (a.started || 0) - (b.started || 0) || (a.id < b.id ? -1 : 1)), done = mine.filter((a) => over(a) && needs(a)).sort((a, b) => at(b) - at(a));
    // Whoever stands here keeps the place until gone, so no row moves under your thumb. A question still goes first.
    const all4 = [...live, ...done], was = [...list.children].map((li) => all4.find((a) => a.id === li.dataset.id)).filter((a) => a && (!over(a) || needs(a) === 0));
    const on = [...new Set([...all4.filter((a) => !needs(a)), ...was, ...all4])].slice(0, 4), left = live.filter((a) => !on.includes(a)).length;
    rest.hidden = left <= 0;
    rest.textContent = `${left} more`;
    list.style.minHeight = on.length ? `${Math.max(parseFloat(list.style.minHeight) || 0, list.offsetHeight)}px` : "";
    none.hidden = on.length > 0;
    none.textContent = !p || pulse.link === "off" ? "No live connection right now." : "Nobody is on it right now.";
    // What waits for you, a question or a change, comes before the next step: said right under the name.
    const up = root.querySelector(".ask-up"), line = askLine(slug);
    if (up.dataset.was !== line) { up.dataset.was = line; up.innerHTML = line; up.hidden = !line; }
    const keep = new Set(on.map((a) => a.id));
    for (const li of [...list.children]) if (!keep.has(li.dataset.id)) li.remove();
    on.forEach((a, i) => {
      let li = [...list.children].find((x) => x.dataset.id === a.id);
      if (!li) {
        li = document.createElement("li");
        li.dataset.id = a.id;
        li.innerHTML = `<a><span class="nm"></span><span class="meta"></span></a><details class="more kids" hidden><summary></summary><ul></ul></details>`;
      }
      if (list.children[i] !== li) list.insertBefore(li, list.children[i] || null);
      const link = li.firstElementChild, [name, more] = link.children, title = nameOf(a);
      if (name.textContent !== title) name.textContent = title;
      // What it did: a mission's page has its result, any other agent has its chat.
      link.href = a.mission ? `#/agents/m/${enc(a.mission)}` : `#/c/${enc(a.id)}`;
      const html = `${needs(a) ? stateTag(a.state) : `<b class="red">Needs you</b> ${ago(all.find((x) => x.id === a.id || x.id === a.mission).since)}`}${!needs(a) ? "" : over(a) ? (at(a) ? ` ${ago(at(a))}` : "") : a.started && p.now ? ` for ${dur(p.now - a.started).replace(/ \d\ds$/, "")}` : ""}${over(a) && needs(a) && afterWords(a.mission, agentLink.swarm) ? `. <b>${afterWords(a.mission, agentLink.swarm)}</b>` : ""}`;
      if (li.dataset.was !== html) { li.dataset.was = html; more.innerHTML = html; }
      const kids = li.querySelector(".kids"), rank = [...a.crew.kids].sort((x, y) => (stateOf(y) === "working") - (stateOf(x) === "working") || at(y) - at(x)), few = rank.slice(0, Math.max(6, a.crew.on)), low = few.map((k) => `<li><a href="${k.mission ? `#/agents/m/${enc(k.mission)}` : `#/c/${enc(k.id)}`}">${esc(nameOf(k))}</a> <span class="meta">${stateTag(stateOf(k))}</span></li>`).join("") + (rank.length > few.length ? `<li class="meta">and ${rank.length - few.length} more, all over</li>` : ""), said = kidsWords(a.crew);
      kids.hidden = !low;
      if (kids.firstElementChild.textContent !== said) kids.firstElementChild.textContent = said;
      if (kids._was !== low && !kids.lastElementChild.contains(document.activeElement)) { kids._was = low; kids.lastElementChild.innerHTML = low; }
    });
  }
}

async function memories(box, slug, job) {
  const r = await job;
  if (!box.isConnected) return;
  if (r.failed) { box.innerHTML = `<p class="dim">${r.failed.offline ? esc(r.failed.message) : "The brain can't answer right now."}</p>`; return; }
  const list = (r.memories || []).slice(0, 8);
  if (!list.length) { box.innerHTML = `<p class="dim">Nothing yet. Type something about this project in the box below and press “Remember this”.</p>`; return; }
  const safe = (h) => (/^(#\/|https?:\/\/)/.test(h || "") ? h : "");
  box.innerHTML = `<ul>${list.map((m) => {
    const href = safe(m.source?.href), title = esc(plain(m.title));
    return `<li>${href ? `<a href="${esc(href)}">${title}</a>` : title}<span class="meta">${esc(m.kind)}${m.updated ? `, ${esc(day(m.updated))}` : ""}</span></li>`;
  }).join("")}</ul><p><a class="link" href="#/brain?project=${enc(slug)}">Open the brain</a></p>`;
}

// ---------- editing a brief ----------
const TEMPLATE = `## What it is\n\n\n## Next 3 actions\n1. \n\n## Where I left off\n\n\n## Open to-dos\n- \n\n## Current state\n\n\n## Key decisions\n- \n`;

export async function editBrief(slug) {
  await core();
  const p = bySlug(slug);
  if (!p) return missing;
  // A brief that can't be read must not open as an empty one, or saving would wipe it.
  const b = await getBrief(slug);
  const meta = { slug, title: p.name, ...(p.category ? { category: p.category } : {}), ...(p.status ? { status: p.status } : {}), ...(b?.meta || {}) };
  const start = b?.markdown ?? TEMPLATE;
  const html = `<div class="v-projects v-edit">${back(phref(slug), p.name)}
    <h1>${b ? "Edit" : "Write"} the project page</h1>
    <form id="edit-brief">
      <label class="lab" for="money">How it makes money, in one line</label>
      <input class="field" id="money" name="money" value="${esc(meta.monetization || "")}" autocomplete="off" placeholder="Who pays, how much, for what">
      <label class="lab" for="body">Project page</label>
      <p class="hint" id="body-help">Plain Markdown. Each line that starts with <code>##</code> begins a section. The first sentence under “What it is” becomes the line below the name, and the list under “Next 3 actions” is what Projects shows as the next step.</p>
      <textarea class="field" id="body" name="body" rows="24" spellcheck="true" aria-describedby="body-help">${esc(start)}</textarea>
      <div class="savebar"><button class="btn" type="submit">Save</button><a class="ghost" href="${phref(slug)}">Cancel</a><span class="hint">Ctrl S saves too</span></div>
    </form></div>`;
  return {
    html, title: `Edit ${p.name}`,
    after(root) {
      const f = root.querySelector("form"), btn = f.querySelector("[type=submit]");
      f.addEventListener("keydown", (e) => { if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") { e.preventDefault(); f.requestSubmit(); } });
      f.addEventListener("submit", async (e) => {
        e.preventDefault();
        if (btn.disabled) return;
        const t = new Date(), two = (v) => String(v).padStart(2, "0");
        const out = { ...meta, monetization: f.elements.money.value.trim(), refreshed: `${t.getFullYear()}-${two(t.getMonth() + 1)}-${two(t.getDate())}` };
        const front = Object.entries(out).filter(([, v]) => v !== "" && v != null).map(([k, v]) => `${k}: ${String(v).replace(/[\r\n]+/g, " ")}`).join("\n");
        btn.disabled = true;
        btn.textContent = "Saving…";
        try {
          await post("/brief", { slug, markdown: `---\n${front}\n---\n${f.elements.body.value.replace(/\r/g, "")}` });
          firstStep.delete(slug);
          await core(true);
          location.hash = phref(slug);
        } catch (err) {
          toast(err.offline ? err.message : `Couldn't save: ${err.message}`, { error: true });
          btn.disabled = false;
          btn.textContent = "Save";
        }
      });
    },
  };
}

// ---------- checking what was sorted automatically ----------
export async function check() {
  await core();
  const queue = visible().filter(guessed), withGuess = queue.filter((p) => p.category);
  if (!queue.length) return { title: "Check the sorting", html: `<div class="v-projects">${back()}${empty("sorted", "Everything is sorted", "You have checked the area of every project.", `<a class="btn" href="#/projects">Back to projects</a>`)}</div>` };
  const html = `<div class="v-projects v-check">${back()}
    <header class="head"><div><h1>Check the sorting</h1><p class="lede">Arqab guessed where these belong. ${queue.length} left to check.</p></div>
      ${withGuess.length > 1 ? `<button class="ghost" type="button" id="all-ok">All ${withGuess.length} guesses look right</button>` : ""}</header>
    <ul class="rows">${queue.map((p) => `<li data-slug="${esc(p.slug)}"><a href="${phref(p.slug)}">${esc(p.name)}</a>
      <span class="${p.category ? "" : "dim"}">${thread(p.category)} ${p.category ? esc(areaLabel(p.category)) : "No guess"}</span>
      <span class="acts">${p.category ? `<button class="chip" type="button" data-ok="${esc(p.slug)}">Looks right</button>` : ""}${moveBtn(p)}</span></li>`).join("")}</ul></div>`;
  return {
    html, title: "Check the sorting",
    after(root) {
      landed.clear();
      moveKey(root, () => root.querySelector("li[data-slug]:hover")?.dataset.slug);
      root.querySelector("#all-ok")?.addEventListener("click", async () => {
        if (!(await confirmDialog({ title: "Keep them all?", text: `All ${withGuess.length} stay where they are and count as checked.`, yes: "Keep them" }))) return;
        const before = [];
        const undo = { action: "Undo", onAction: async () => { try { await restore(before); } catch { toast("Couldn't undo all of it.", { error: true }); } changed(); } };
        try {
          for (const area of new Set(withGuess.map((p) => p.category))) {
            before.push(...(await setProjects(withGuess.filter((p) => p.category === area).map((p) => p.slug), { category: area })));
          }
          toast(`${withGuess.length} projects checked.`, undo);
        } catch (e) {
          const why = e.offline ? "Can't reach your computer." : "Couldn't save them all.";
          if (before.length) toast(`${why} ${before.length} of ${withGuess.length} were checked.`, { error: true, ...undo });
          else toast(`${why} Nothing changed.`, { error: true });
        }
        changed();
      });
    },
  };
}

// ---------- the areas themselves ----------
export async function editAreas() {
  await core();
  const all = visible(), count = (id) => all.filter((p) => inArea(p, id)).length;
  const field = (kind, id, value = "") => `<form class="inline" data-form="${kind}" data-id="${esc(id)}">
    <input class="field" name="name" maxlength="40" value="${esc(value)}" aria-label="${kind === "rename" ? "Area name" : "New area name"}" placeholder="${kind === "rename" ? "Area name" : "New area name"}" autocomplete="off">
    <button class="btn" type="submit">${kind === "rename" ? "Save" : "Add"}</button>${id ? `<button class="ghost" type="button" data-act="cancel">Cancel</button>` : ""}
    <p class="error small" role="alert"></p></form>`;
  const row = (c, i, len, parent) => {
    const id = parent ? `${parent.id}/${c.id}` : c.id;
    const b = (act, label, off) => `<button class="link" type="button" data-act="${act}" data-id="${esc(id)}" aria-label="${label}: ${esc(c.name)}"${off ? ' aria-disabled="true"' : ""}>${label}</button>`;
    return `<li class="${parent ? "sub" : "whole"}">
      ${form?.kind === "rename" && form.id === id ? field("rename", id, c.name) : `<div class="arow"><span class="nm">${parent ? "" : `${thread(id)} `}${esc(c.name)}</span><a class="dim num" href="#/projects?area=${enc(id)}">${n(count(id), "project")}</a>
        <span class="tools">${b("rename", "Rename")}${b("up", "Up", i === 0)}${b("down", "Down", i === len - 1)}${parent ? "" : b("add", "Add inside")}${b("remove", "Remove")}</span></div>`}
      ${parent || !c.children?.length ? "" : `<ul>${c.children.map((k, j, a) => row(k, j, a.length, c)).join("")}</ul>`}
      ${form?.kind === "add" && form.id === id ? field("add", id) : ""}</li>`;
  };
  const html = `<div class="v-projects v-areas">${back()}
    <h1>Areas</h1>
    <p class="lede">The parts of your company, two levels at most. The order here is the order everywhere. Removing an area moves its projects to Unsorted.</p>
    <ul class="tree">${store.tree.map((c, i, a) => row(c, i, a.length, null)).join("")}
      <li class="whole"><div class="arow"><span class="nm">${thread("")} Unsorted</span><a class="dim num" href="#/projects?area=none">${n(count("none"), "project")}</a><span class="dim small">Always there</span></div></li></ul>
    <h2>Add an area</h2>${field("add", "")}</div>`;

  const spot = (tree, id) => {
    const [a, kid] = id.split("/"), t = tree.find((c) => c.id === a);
    return kid ? { list: t.children, item: t.children.find((k) => k.id === kid) } : { list: tree, item: t };
  };
  const save = async (tree, say) => {
    try { await saveTree(tree); if (say) toast(say); } catch (e) { toast(e.offline ? e.message : "Couldn't save. Nothing changed.", { error: true }); }
    changed();
  };
  const at = (act, id) => `[data-act="${act}"][data-id="${CSS.escape(id)}"]`;

  return {
    html, title: "Areas",
    after(root) {
      if (form) root.querySelector(`form[data-form="${form.kind}"][data-id="${CSS.escape(form.id)}"] input`)?.select();
      else if (refocus) root.querySelector(refocus)?.focus();
      refocus = null;
      const cancel = () => { refocus = at(form.kind, form.id); form = null; changed(); };

      root.addEventListener("click", async (e) => {
        const btn = e.target.closest("[data-act]");
        if (!btn || btn.getAttribute("aria-disabled") === "true") return;
        const { act, id } = btn.dataset;
        if (act === "cancel") return cancel();
        if (act === "rename" || act === "add") { form = { kind: act, id }; return changed(); }
        const tree = copyTree(), { list, item } = spot(tree, id), i = list.indexOf(item);
        if (act === "up" || act === "down") {
          const j = act === "up" ? i - 1 : i + 1;
          [list[i], list[j]] = [list[j], list[i]];
          refocus = at(act, id);
          return save(tree);
        }
        if (act !== "remove") return;
        const k = count(id), subs = item.children?.length || 0;
        if ((k || subs) && !(await confirmDialog({
          title: `Remove ${item.name}?`, danger: true, yes: "Remove area",
          text: `${k ? `Its ${n(k, "project")} ${k === 1 ? "moves" : "move"} to Unsorted.` : "It has no projects."}${subs ? ` Its ${n(subs, "sub-area")} ${subs === 1 ? "is" : "are"} removed too.` : ""} You can make the area again, but the projects won't move back by themselves.`,
        }))) return;
        list.splice(i, 1);
        save(tree, `Removed ${item.name}.`);
      });
      root.addEventListener("submit", (e) => {
        const f = e.target.closest("form[data-form]");
        if (!f) return;
        e.preventDefault();
        const name = f.elements.name.value.trim(), { form: kind, id } = f.dataset, tree = copyTree();
        const own = id ? spot(tree, id) : null;
        const siblings = kind === "rename" ? own.list.filter((c) => c !== own.item) : id ? own.item.children : tree;
        const wrong = !name ? "Give the area a name." : siblings.some((s) => s.name.toLowerCase() === name.toLowerCase()) ? "Another area here already has that name." : "";
        f.querySelector(".error").textContent = wrong;
        if (wrong) { f.elements.name.focus(); return; }
        if (kind === "rename") own.item.name = name;
        else siblings.push({ name, children: [] });
        refocus = id ? at(kind, id) : 'form[data-id=""] input';
        form = null;
        save(tree);
      });
      root.addEventListener("keydown", (e) => { if (e.key === "Escape" && form && e.target.closest("form[data-form]")) cancel(); });
    },
  };
}
