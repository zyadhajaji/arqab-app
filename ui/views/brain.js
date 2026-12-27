// Brain: everything the company knows, pinned to one wall and tied to one mind by thread. Two views of the same wall, one key
// (V) apart. "Mind", round the 3D brain: what it learned since you last looked, each new note a light on the brain. "Map", over the person: which project slips, and why
// (lib/brain/slips.js). There the cells that slip are lit and say the reason; a tap on the person lists them.
// What is found, filtered and open stays when you switch. The third view, "List", is the Projects page.
// This file is the screen: data, filters, the reading panel and what the brain thinks. New notes come from the box below.
// lib/brain/layout.js decides where things hang, scene.js draws and moves them, model.js reads the server's answers.
import { api, areaLabel, AuthError, core, post, STATUS_LABEL, store } from "../lib/api.js";
import { needHref, needsOf } from "../lib/needs.js";
import { layer, unlayer } from "../lib/back.js";
import { dealNext, finished, lineup, projectSteps, stepsLeft } from "../lib/next.js";
import { planPages } from "../lib/plan.js";
import { ago, cut, day, enc, esc, firstSentence, md, n, nextActions, now, paged, sections } from "../lib/util.js";
import { toast } from "../lib/ui.js";
import { pulse, stateTag } from "../lib/pulse.js";
import { act as actNow, asks, crewOf, jobsAtWork, kidsWords, nameOf } from "../lib/agents/model.js";
import { threadVar } from "../lib/threads.js";
import { layout, NEW_MOST, placeOne, stackId } from "../lib/brain/layout.js";
import { makeScene } from "../lib/brain/scene.js";
import { host } from "../lib/brain/host.js";
import { personNow, personReady } from "../lib/brain/figure.js";
import { dealBrings, projectBrings } from "../lib/money/worth.js";
import { transition } from "../lib/motion.js";
import { chatName, cited } from "../lib/brain/sense.js";
import { askSlips, lastWork, shortWork, watchSlips } from "../lib/brain/slips.js";
import { chatsFound, titleOf } from "../lib/words.js";
import { todayIso } from "../lib/money/format.js";
import { jarvis } from "../lib/jarvis/client.js";
import { areaOf, buildItems, chatLines, closeness, hangNote, KIND, KINDS, look, mid, newsLine, newsOf, noteItem, notesSaid, passing, pid, readAsk, sinceWords, stackItem, working } from "../lib/brain/model.js";

const VIEW = "arqab_brain_view", MODES = [["mind", "Mind"], ["map", "Map"]];
// The switch over the wall and over the list. Shared with views/projects.js.
export const remember = (v) => { try { localStorage.setItem(VIEW, v); } catch { /* private mode */ } };
export const switchHtml = (on) => `<span class="modes switch" role="group" aria-label="View"${on === "list" ? "" : ' title="Press V to switch between Mind and Map"'}>${MODES.map(([k, t]) => (on === "list" ? `<a class="chip" href="#/brain?view=${k}">${t}</a>` : `<button type="button" class="chip" data-mode="${k}" aria-pressed="false">${t}</button>`)).join("")}<a class="chip" href="#/projects"${on === "list" ? ' aria-current="page"' : " data-list"}>Projects</a></span>`;
const saved = () => { try { return localStorage.getItem(VIEW); } catch { return null; } };
const options = (list, on) => list.map(([v, t]) => `<option value="${esc(v)}"${v === on ? " selected" : ""}>${esc(t)}</option>`).join("");
const kindOptions = (on) => options(KINDS.map((k) => [k, KIND[k]]), on);
const byName = () => [...(store.projects || [])].filter((p) => !p.hidden).sort((a, b) => a.name.localeCompare(b.name));
const projectOptions = (on) => options([["", "No project"], ...byName().map((p) => [p.slug, p.name])], on || "");
// A part of the brain that isn't answering yet must not take the whole wall down.
const soft = (e) => { if (e instanceof AuthError) throw e; return {}; };

export async function brain(qs = "") {
  const [, graph, mem, ins, money, pages, slipping] = await Promise.all([
    core(), api("/brain/graph").catch(soft), api("/brain/memories?limit=500").catch(soft), api("/brain/insights").catch(soft), api("/money").catch(soft), planPages(true).catch(() => []), Promise.race([askSlips().catch(() => null), new Promise((ok) => setTimeout(ok, 1200, null))]),
  ]);
  // Every deal says its next step in the words of the app's one order, and a deal that was won says the step that brings the money in.
  const deals = () => { const all = lineup(pages, money, todayIso()); return (money.deals || []).map((d) => { const n = dealNext(d, all); return { ...d, next: n.text, due: n.due, led: !!n.text }; }); };
  const data = { graph, memories: mem.memories || [], readable: Array.isArray(mem.memories), insights: ins.insights || null, deals: deals(), money, news: newsOf(mem.news, mem.memories || [], now()), slipping };
  const areas = [...(store.tree || []).map((c) => [c.id, c.name]), ["none", "Unsorted"]];
  // #/brain?m=<memory id> and #/brain?project=<slug> open with that cell being read.
  const q = new URLSearchParams(qs), wanted = q.get("m") ? mid(q.get("m")) : q.get("project") ? pid(q.get("project")) : null;
  const mode = (q.get("view") || saved()) === "map" ? "map" : "mind", kind = KINDS.includes(q.get("kind")) ? q.get("kind") : ""; // ?kind=question opens with those hung up
  remember(mode);
  const html = `<div class="v-brain" data-mind data-view="wall" data-mode="${mode}">
    <h1 class="sr">Brain</h1>
    <div class="bar" role="group" aria-label="Find things in the brain">
      <input class="field find" type="search" placeholder="Find in the brain" aria-label="Find in the brain" autocomplete="off" spellcheck="false">
      <button type="button" class="chip b-filter" aria-expanded="false"><span class="wide">Filter</span><span class="slim">Find</span></button>
      <select class="field pick-area" aria-label="Area"><option value="">Every area</option>${options(areas)}</select>
      <select class="field pick-kind" aria-label="Kind"><option value="">Every kind</option><option value="project">Projects</option>${options(KINDS.map((k) => [k, `${KIND[k]}s`]))}</select>
      <button type="button" class="chip b-home" hidden>Show everything</button>
      <button type="button" class="chip b-knows"></button><button type="button" class="chip b-thinks">What it thinks</button>
      <span class="zooms"><button type="button" class="iconbtn b-out" aria-label="Zoom out">−</button><button type="button" class="iconbtn b-in" aria-label="Zoom in">+</button></span>
      ${switchHtml(mode)}
    </div>
    <a class="skip jump" href="#/projects">Skip to the list</a>
    <p class="b-line"><button type="button" class="link b-news"></button><button type="button" class="link b-last" hidden></button><button type="button" class="link b-slips"></button></p>
    <section class="stage" tabindex="0" aria-label="The brain. Arrow keys move it, plus and minus zoom, zero shows all of it.">
      <div class="world"></div><canvas aria-hidden="true"></canvas>
      <p class="bare" hidden>Nothing is pinned here yet. Type a decision in the box below, press “Remember this”, and it goes up first.</p>
    </section>
    <section class="found" aria-labelledby="b-found" hidden></section>
    <div class="corners"><button type="button" class="ghost b-thinks">What it thinks</button><button type="button" class="ghost b-knows"></button></div>
    <aside class="b-side" aria-labelledby="b-side-h"><h2 id="b-side-h">What slips</h2><div class="read"></div></aside>
    <aside class="panel" hidden aria-labelledby="b-title"></aside></div>`;
  return { html, title: "Brain", bleed: true, mind: true, after: (root) => mount(root.querySelector(".v-brain"), data, areas, wanted, kind) };
}

function mount(root, data, areas, wanted, kind) {
  const $ = (s) => root.querySelector(s), stage = $(".stage"), panel = $(".panel"), found = $(".found"), find = $(".find");
  let model, wall = null, size = "", open = null, opener = null, turn = 0, timer = 0, crew = "";
  const front = new Set(wanted ? [wanted] : []); // on a phone these come first: what you asked for, and what is being worked on
  const filter = { area: "", kind: kind || "", words: "", hits: new Set(), chats: null };
  const scene = makeScene({ stage, world: $(".world"), canvas: $("canvas"), mind: host.el, onOpen: (id, el) => show(id, el),
    onView: ({ away, max }) => {
      $(".b-home").hidden = !away; $(".b-in").disabled = max;
      root.classList.toggle("away", away);
    } });
  const rebuild = () => {
    model = buildItems({ projects: store.projects || [], memories: data.memories, graph: data.graph, now: now(), statusLabel: STATUS_LABEL });
    for (const it of model.items.values()) freshen(it);
    hangAll(true); drawFound(); drawKnows(); drawNews();
  };

  // ---------- what is new: the Mind's own question ----------
  // A new note says whose it is and when; a project says how much is known of it.
  function freshen(it) {
    if (it.type === "memory") it.fresh = data.news.ids.has(it.m.id) ? [it.m.project && model.items.get(pid(it.m.project))?.label, it.at && sinceWords(it.at, now())].filter(Boolean).join(", ").replace(/^./, (c) => c.toUpperCase()) : "";
    if (it.type === "project") { const k = data.memories.filter((m) => m.project === it.slug).length; it.knows = k ? n(k, "note") : "No notes yet"; }
  }
  const newest = (a, b) => (b.m.created || b.at || 0) - (a.m.created || a.at || 0) || (a.id < b.id ? -1 : 1);
  const newOnes = () => [...model.items.values()].filter((it) => it.fresh).sort(newest);
  function drawNews() {
    const all = [...model.items.values()].filter((it) => it.type === "memory"), dated = all.filter((it) => it.m.created).sort(newest)[0], l = newsLine(newOnes().length, data.news.since, now(), dated && { ...dated, at: dated.m.created });
    const b = $(".b-news"), last = $(".b-last"); b.textContent = l.text; b.disabled = !newOnes().length; b.hidden = !data.readable;
    last.hidden = !l.last || !data.readable; if (l.last) { last.textContent = `Last: ${l.last.text}`; last.dataset.open = l.last.id; }
  }
  $(".b-news").addEventListener("click", (e) => { const list = newOnes(); if (list.length) openPanel("news", newsLine(list.length, data.news.since, now()).text, `<ul class="rows">${paged(rowsOf(list), 30)}</ul>`, e.currentTarget); });
  // Only what was on screen counts as seen. Coming back within half an hour still shows it.
  let looked = false;
  const look = () => { if (looked || !data.readable) return; setTimeout(() => { if (looked || !root.isConnected || document.hidden || root.dataset.mode !== "mind") return; looked = true; post("/brain/looked", {}).catch(() => { /* then it is still new next time */ }); }, 1500); };

  // ---------- folded away until asked for ----------
  const tools = (yes) => { $(".bar").toggleAttribute("data-open", yes); $(".b-filter").setAttribute("aria-expanded", String(yes)); };
  $(".b-filter").addEventListener("click", () => { const yes = !$(".bar").hasAttribute("data-open"); tools(yes); if (yes && innerWidth <= 860) find.focus({ preventScroll: true }); });

  // ---------- the wall ----------
  // What is alive: in Now, worked on in the last two weeks, or being worked on. The rest shows on zoom. Looking for something
  // never moves a cell: what is found stands in a plain list (drawFound).
  const LIVE = 14 * 86400;
  const wantedNow = () => passing({ items: model.items, ...filter });
  // The brain wakes after the wall is up. Then the threads find their folds.
  function settleFolds(tries = 0) { if (!root.isConnected || root.dataset.mode !== "mind") return; const f = host.ready && host.folds(); if (f?.size) { scene.land(f); } else if (tries < 40) setTimeout(() => settleFolds(tries + 1), 300); }
  function hangAll(force) {
    const w = stage.clientWidth, h = stage.clientHeight;
    if (!w || !h) { size = ""; return; } // the list is showing: hang it again when the wall comes back
    if (!force && size === `${w}x${h}`) return;
    size = `${w}x${h}`;
    const compact = w <= 860, floor = compact ? 0 : 76, mind = root.dataset.mode === "mind";
    if (mind) { host.show("brain"); look(); } else host.hide();
    if (compact) stage.dataset.compact = "1"; else delete stage.dataset.compact;
    const live = liveNow();
    readSlips();
    for (const id of [...live.keys(), ...[...slip.keys()].map(pid)]) front.add(id);
    // Where room is short, what slips first keeps its cell. Where a cell hangs is its area, the same as in the Mind.
    const rank = root.dataset.mode === "map" ? new Map([...slip.keys()].map((k, i) => [pid(k), (slip.size - i) * 1e7])) : new Map();
    const projects = front.size ? model.hang.projects.map((p) => (front.has(p.id) ? { ...p, keep: true, done: false, weight: p.weight + (compact ? 1e6 + (rank.get(p.id) || 0) : 0) } : p)) : model.hang.projects;
    const alive = (p) => { const it = model.items.get(p.id); return front.has(p.id) || p.status === "now" || (it?.at && now() - it.at < LIVE); };
    const quiet = new Set(projects.filter((p) => !alive(p)).map((p) => p.id));
    if (quiet.size === projects.length) quiet.clear(); // nothing is alive: then show what there is
    const lit = new Set(mind ? newOnes().slice(0, compact ? NEW_MOST : NEW_MOST * 2).map((it) => it.id) : []);
    const memories = model.hang.memories.map((m) => ({ ...m, near: lit.has(m.id), meta: model.items.get(m.id)?.fresh || "" }));
    // On a phone a cell also says its area. Where that and its state don't fit on one line they get two, at the widest state it can have.
    if (compact && mind) for (const p of projects) { const it = model.items.get(p.id); p.meta = `${areas.find((a) => a[0] === p.area)?.[1] || "Unsorted"}, ${[it.knows || "", "10 at work"].sort((a, b) => b.length - a.length)[0]}`; } else for (const p of projects) p.meta = "";
    wall = layout({ quiet, areas: (store.tree || []).map((c) => ({ id: c.id, name: c.name })), projects, memories, w, h, now: now(), mind, person: personNow(), compact, top: compact ? 0 : 92, floor });
    if (compact) { wall.whose = true; for (const it of model.items.values()) if (it.type === "project") it.area = areas.find((a) => a[0] === areaOf(it.cat))?.[1] || ""; } // no area names over the columns: each cell says its own
    for (const id of [...model.items.keys()]) if (id.startsWith("s:")) model.items.delete(id);
    for (const c of wall.clips) if (c.type === "stack") model.items.set(c.id, stackItem(c, model.items)); else if (c.type === "project") model.items.get(c.id).look = look(c);
    wall.slip = root.dataset.mode === "map" ? slipOf : null;
    scene.set({ wall, items: model.items, mentions: model.mentions, w, h, low: wall.h - (floor + 14) / wall.zoom });
    if (wall.mind) settleFolds();
    scene.live(live);
    $(".bare").hidden = wall.clips.length > 0;
    apply(false);
  }
  // ---------- what slips: the Map's own question ----------
  let slipped = data.slipping, slip = new Map(), told = ""; // what the server says of it (lib/brain/slips.js), and its rows by project
  function readSlips() {
    const need = needsOf(pulse.now);
    slip = new Map((slipped?.rows || []).map((r) => [r.slug, r]));
    $(".b-slips").textContent = `What slips${slipped ? `: ${slipped.line}` : ""}`;
    const was = told; told = JSON.stringify([slipped, need.map((x) => x.id)]);
    { const side = $(".b-side .read"), h = slipHtml(); if (side._was !== h && !side.contains(document.activeElement)) { side._was = h; side.innerHTML = h; } }
    return was !== told;
  }
  // What a cell says on the Map: why it slips, or when it was last worked on.
  const slipOf = (it) => { const x = it.type === "project" && slip.get(it.slug); return x ? { on: true, text: x.what } : { on: false, text: it.type === "project" ? shortWork(it.at, now()) : it.meta }; };
  function slipHtml() {
    const need = needsOf(pulse.now), name = (slug) => store.projects.find((p) => p.slug === slug)?.name || "", link = (href, t, m, say = "", worth = "") => `<li><a class="rowbtn slip" href="${esc(href)}"><span class="nm">${esc(t)}</span>${say ? `<span class="say">${esc(say)}</span>` : ""}${worth ? `<b class="worth">${esc(worth)}</b>` : ""}<span class="meta">${esc(m)}</span></a></li>`;
    const due = slipped?.deals || [], cur = data.money?.goal?.currency, brings = (d) => { const own = data.deals?.find((x) => x.id === d.id); return own ? dealBrings(own, cur) : d.worth; };
    const part = (title, rows) => (rows.length ? `<h3>${title} <span class="num dim">${rows.length}</span></h3><ul class="rows">${rows.join("")}</ul>` : "");
    if (!slipped) return `<p class="hint">Looking…</p>`;
    return part("Late or due", due.map((d) => link(`#/money?deal=${enc(d.id)}`, d.text || d.name, [d.day, name(d.project)].filter(Boolean).join(", "), "", brings(d))))
      + part("Needs you", need.map((x) => link(needHref(x), x.title, [name(x.project), x.since ? ago(x.since) : ""].filter(Boolean).join(", "), cut(x.reason, 160))))
      + part("Gone quiet", [...slip].filter(([, x]) => x.kind === "quiet").map(([slug, x]) => link(`#/p/${enc(slug)}`, name(slug), x.text, "", projectBrings(slug, data.money))))
      || `<p class="hint">Nothing slips. Nothing waits for you, no deal is late, and every project in Now was worked on this week.</p>`;
  }
  const openSlips = (from) => openPanel("slips", "What slips", slipHtml(), from);
  $(".b-slips").addEventListener("click", (e) => openSlips(e.currentTarget));
  const liveNow = () => {
    const out = new Map();
    for (const [id, o] of working(jobsAtWork(pulse.now))) { const it = model.items.get(id); if (it) { it.busy = o.n === 1 ? "At work" : `${o.n} at work`; out.set(id, o.rate); } }
    // Who waits for you is the Map's to say, not the Mind's; without beads, because nobody is working for it.
    if (root.dataset.mode === "map") for (const x of needsOf(pulse.now)) { const id = x.project && pid(x.project), it = id && model.items.get(id); if (it) { it.busy = slip.get(it.slug)?.what || "Needs you"; out.set(id, out.get(id) || 0); } }
    return out;
  };

  // ---------- filters ----------
  function apply(move = true) {
    const set = passing({ items: model.items, ...filter });
    scene.match(set, move && !!wall && root.dataset.view === "wall");
    root.querySelectorAll(".arealabel").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.area === filter.area)));
  }
  const refilter = () => { if (filter.kind) tools(true); apply(false); drawFound(); host.focus(filter.area || lies()); };
  // While you type, the brain lights the area where the best answer lies.
  const lies = () => { const top = filter.words && best(wantedNow())[0], at = top && areaOf(top.cat); return at && at !== "none" ? at : null; };
  async function ask() {
    const mine = ++turn, q = filter.words;
    if (q.length < 3) return;
    // Chats come from the Library's own search, so both places find the same ones and count them the same way.
    const add = (job, put) => job.then((r) => { if (mine === turn && root.isConnected) { put(r); refilter(); } }, () => { /* matching by name still works */ });
    await Promise.all([add(api(`/brain/ask?q=${enc(q)}`), (r) => { filter.hits = readAsk(r, model.items).hits; }), add(api(`/search?q=${enc(q)}&limit=200`), (r) => { filter.chats = chatsFound(r); })]);
  }
  find.addEventListener("input", () => {
    Object.assign(filter, { words: find.value.trim(), hits: new Set(), chats: null }); turn++;
    clearTimeout(timer); timer = setTimeout(() => { if (root.isConnected) { refilter(); ask(); } }, 160);
  });
  find.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && find.value) { e.preventDefault(); e.stopPropagation(); find.value = ""; find.dispatchEvent(new Event("input")); }
    if (e.key === "Enter") { const first = found.querySelector(".rows [data-open], .rows a"); if (first) first.click(); }
  });
  $(".pick-area").addEventListener("change", (e) => { filter.area = e.target.value; refilter(); });
  $(".pick-kind").addEventListener("change", (e) => { filter.kind = e.target.value; refilter(); });
  $(".world").addEventListener("click", (e) => {
    const b = e.target.closest(".arealabel");
    if (b) pickArea(b.dataset.area);
  });
  const pickArea = (id) => { filter.area = filter.area === id ? "" : id; $(".pick-area").value = filter.area; refilter(); };
  // The Mind lies behind the wall: a click that hits no paper goes through to it.
  stage.addEventListener("click", (e) => {
    if (e.target.closest("button") || scene.dragged()) return;
    if (root.dataset.mode !== "mind") { if (overPerson(e)) openSlips(stage); return; } // the person is you: what hangs on you
    const hit = host.at(e.clientX, e.clientY);
    if (hit?.type === "area") pickArea(hit.slug); else if (hit?.type === "project" && model.items.has(pid(hit.slug))) show(pid(hit.slug), stage); else if (filter.area) pickArea(filter.area);
  });
  // An answer that names a project lights its cell while you listen.
  const cite = (e) => {
    if (!root.isConnected) return jarvis.removeEventListener("source", cite);
    const slug = cited(e.detail.href);
    if (slug && panel.hidden && model.items.has(pid(slug))) scene.pick(pid(slug));
  };
  jarvis.addEventListener("source", cite);
  $(".b-home").addEventListener("click", () => { scene.home(); stage.focus({ preventScroll: true }); });
  $(".b-in").addEventListener("click", () => scene.zoom(1.5));
  $(".b-out").addEventListener("click", () => scene.zoom(1 / 1.5));
  function setView(v) {
    const other = v !== root.dataset.mode;
    root.dataset.mode = v;
    marks(); remember(v);
    hangAll(true);
    if (!other) return;
    host.focus(filter.area || null);
    if (open && model.items.has(open)) { scene.pick(open); if (innerWidth > 860) scene.reveal(open, panel.offsetWidth); }
  }
  const marks = () => root.querySelectorAll(".modes button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.mode === root.dataset.mode)));
  // The two views change places in one movement where the browser can; the cells keep their names, not their spots.
  const go = (v) => transition(() => setView(v));
  $(".modes").addEventListener("click", (e) => { const v = e.target.closest("button")?.dataset.mode; if (v) go(v); else if (e.target.closest("[data-list]")) remember("list"); });
  document.addEventListener("keydown", function flip(e) {
    if (!root.isConnected) return document.removeEventListener("keydown", flip);
    if (e.key.toLowerCase() !== "v" || e.ctrlKey || e.metaKey || e.altKey || e.target.matches?.("input, textarea, select, [contenteditable]") || document.querySelector("dialog[open]")) return;
    e.preventDefault(); go(root.dataset.mode === "mind" ? "map" : "mind");
  });

  // ---------- what was found: a plain list right under the box, where the cells stood ----------
  const row = (it) => `<li><button type="button" class="rowbtn" data-open="${esc(it.id)}"><span class="nm">${esc(it.label)}</span><span class="meta">${esc(it.meta)}</span></button></li>`;
  // Notes say their project and day, so two that look alike can be told apart.
  const rowsOf = (list) => { const notes = list.filter((it) => it.type === "memory"), said = notesSaid(notes, model.items); return list.map((it) => { const i = notes.indexOf(it); return i < 0 ? row(it) : row({ ...it, meta: said[i] }).replace('"rowbtn"', '"rowbtn slip"'); }); };
  // The best answer first: by its name, then by its text; among equals the newest.
  const best = (set) => { const w = filter.words; return [...(set || [])].map((id) => model.items.get(id)).filter((it) => it && it.type !== "stack").sort(w ? (a, b) => closeness(a.label, w) - closeness(b.label, w) || (b.at || 0) - (a.at || 0) : latest); };
  const projectAt = (path) => (store.projects || []).find((p) => path && [p.path, ...(p.paths || [])].includes(path))?.name || "";
  const latest = (a, b) => (a.type === "memory") - (b.type === "memory") || (b.at || 0) - (a.at || 0);
  function drawFound() {
    const set = wantedNow(), was = !found.hidden;
    root.toggleAttribute("data-finding", !!set); root.toggleAttribute("data-area", !!filter.area && !filter.words); found.hidden = !set;
    if (!set) { found.innerHTML = ""; return; }
    const list = best(set), name = filter.area ? areas.find((a) => a[0] === filter.area)?.[1] || "Unsorted" : filter.kind ? { project: "Projects" }[filter.kind] || `${KIND[filter.kind]}s` : "Found";
    const own = chatLines(((filter.words && filter.chats) || []).map((g) => { const h = g[1][0]; return { id: g[0], close: h.close, title: chatName(titleOf(g)), project: projectAt(h.project_path), at: h.updated_at, href: `#/c/${enc(h.id)}${h.idx == null ? "" : `?m=${enc(h.idx)}`}` }; })), all = `#/library/search?q=${enc(filter.words)}`;
    const more = own.length ? `<h3>${own[0].close ? "The closest chats" : "Chats"} <span class="num dim">${own.length}</span></h3><ul class="rows">${own.slice(0, 3).map((c) => `<li><a class="rowbtn slip" href="${c.href}"><span class="nm">${esc(c.title)}</span><span class="meta">${esc(c.meta)}</span></a></li>`).join("")}</ul>${own.length > 3 ? `<p class="meta"><a href="${all}">All in the Library</a></p>` : ""}` : "";
    found.innerHTML = `<header${filter.area ? ` style="--th:${threadVar(filter.area)}"` : ""}><h2 id="b-found" role="status">${filter.area ? `<span class="thread" aria-hidden="true"></span> ` : ""}${esc(name)} <span class="num dim">${list.length}</span></h2><button type="button" class="ghost b-back">Show all</button></header>
      ${list.length ? `<ul class="rows">${paged(rowsOf(list), 12)}</ul>` : own.length ? "" : `<p class="hint">Nothing here matches.</p>`}${more}`;
    if (!was) found.scrollTop = 0;
  }
  const clearFind = () => { Object.assign(filter, { area: "", kind: "", words: "", hits: new Set(), chats: null }); turn++; find.value = ""; $(".pick-area").value = ""; $(".pick-kind").value = ""; tools(false); refilter(); };
  found.addEventListener("click", (e) => { if (e.target.closest(".b-back")) { clearFind(); stage.focus({ preventScroll: true }); } });
  root.addEventListener("click", (e) => { const b = e.target.closest("[data-open]"); if (b) show(b.dataset.open, b); });

  // ---------- what it knows, and what it thinks of it ----------
  const drawKnows = () => { const k = data.memories.length; for (const b of root.querySelectorAll(".b-knows")) { b.hidden = !k && data.readable; b.innerHTML = data.readable ? `What it knows <span class="num">${k}</span>` : "Notes can't be read yet"; b.disabled = !data.readable; } };
  for (const b of root.querySelectorAll(".b-knows")) b.addEventListener("click", (e) => {
    const all = [...model.items.values()].filter((it) => it.type === "memory").sort(latest), known = new Set(areas.map((a) => a[0])), of = (it) => (known.has(areaOf(it.cat)) ? areaOf(it.cat) : "none");
    openPanel("knows", `What it knows, ${n(all.length, "note")}`, areas.map(([id, name]) => { const own = all.filter((it) => of(it) === id); return own.length ? `<h3><span class="thread" style="--th:${id === "none" ? "var(--ink-3)" : threadVar(id)}" aria-hidden="true"></span> ${esc(id === "none" ? "Everywhere" : name)}</h3><ul class="rows">${paged(rowsOf(own), 12)}</ul>` : ""; }).join(""), e.currentTarget);
  });
  // One line for each thing, and each thing once.
  const once = (list, key) => { const had = new Set(); return list.filter((x) => { const k = key(x).trim().toLowerCase(); return k && !had.has(k) && had.add(k); }); };
  // Open questions in the notes and on Money are not what "needs you" counts: they wait, nobody stands still in front of you.
  const plainly = (i) => (i.id === "open-questions" ? { ...i, title: String(i.title).replace(/^(\d+) questions? (?:is|are) waiting on you$/, (_, k) => `${n(+k, "open question")} in your notes and on Money`) } : i);
  const thoughts = () => once((data.insights || []).map(plainly), (i) => i.title || "");
  const thought = (i) => { const ev = once(i.evidence || [], (v) => v.text || ""); return `<li><p class="say">${esc(i.title)}</p>${i.why ? `<p class="why">${esc(i.why)}</p>` : ""}${ev.length ? `<ul class="ev">${ev.map((v) => `<li>${v.href ? `<a href="${esc(v.href)}">${esc(v.text)}</a>` : esc(v.text)}</li>`).join("")}</ul>` : ""}${i.action ? `<a class="ghost act" href="${esc(i.action.href)}">${esc(i.action.label)}</a>` : ""}</li>`; };
  const openThoughts = (from) => { const list = thoughts(); openPanel("thoughts", "What it thinks", list.length ? `<ul class="thoughtlist">${list.map(thought).join("")}</ul>` : `<p class="hint">${data.insights ? "Nothing stands out right now. Tell it a decision or a goal and it has more to go on." : "Nothing to show yet. This fills in once the brain can read your memories."}</p>`, from); };
  for (const b of root.querySelectorAll(".b-thinks")) b.addEventListener("click", (e) => openThoughts(e.currentTarget));
  const overPerson = (e) => { const r = root.querySelector(".fig")?.getBoundingClientRect(); return !!r && e.clientX > r.left + r.width * .16 && e.clientX < r.right - r.width * .16 && e.clientY > r.top && e.clientY < r.bottom; };
  stage.addEventListener("pointermove", (e) => { if (e.pointerType === "mouse" && root.dataset.mode === "map") stage.style.cursor = overPerson(e) ? "pointer" : ""; });

  // ---------- the reading panel ----------
  function openPanel(id, title, body, from) {
    if (panel.hidden) { opener = from || document.activeElement; layer(/[?&](?:project|m)=/.test(location.hash) ? "#/brain" : location.hash || "#/brain", shut); }
    open = id;
    panel.innerHTML = `<header><h2 id="b-title" tabindex="-1">${esc(title)}</h2><button type="button" class="ghost b-close">Close</button></header><div class="read">${body}</div>`;
    panel.hidden = false; panel.scrollTop = 0;
    root.classList.add("reading");
    panel.querySelector("h2").focus({ preventScroll: true });
  }
  const closePanel = () => { if (!panel.hidden && !unlayer()) shut(); };
  function shut() {
    if (panel.hidden || !root.isConnected) return;
    const back = open;
    panel.hidden = true; panel.innerHTML = ""; open = null; scene.pick(null);
    root.classList.remove("reading");
    if (stale) { stale = false; hangAll(true); }
    (opener?.isConnected ? opener : scene.el(back) || stage).focus({ preventScroll: true });
  }
  function show(id, from, close = false) {
    const it = model.items.get(id);
    if (!it) return;
    if (it.type === "stack") {
      openPanel(id, it.id === stackId("all") ? `${it.own.length} more projects` : `${it.own.length} small projects`, `${it.id === stackId("all") ? "" : `<p class="where">In ${esc(areas.find((a) => a[0] === it.cat)?.[1] || "Unsorted")}. They wait under one cell until there is more work in them.</p>`}<ul class="rows">${it.own.map((x) => row(model.items.get(x))).join("")}</ul>`, from);
      if (innerWidth > 860) scene.show([id, ...it.own], panel.offsetWidth);
      return;
    }
    if (it.type === "project") showProject(it, from); else showMemory(it, from);
    scene.pick(id);
    if (wall && root.dataset.view === "wall") { const right = innerWidth > 860 ? panel.offsetWidth : 0; if (close) scene.focus(id, right); else if (right) scene.reveal(id, right); }
    // The address follows what is open, so it can be copied or reloaded.
    history.replaceState(history.state, "", it.type === "memory" ? `#/brain?m=${enc(it.m.id)}` : `#/brain?project=${enc(it.slug)}`);
  }
  const agentsHtml = (slug) => {
    needsOf(pulse.now); // it says which questions are answered
    const list = crewOf(pulse.now, slug).filter((g) => !["done", "idle", "lost", "stopped"].includes(g.state));
    return list.length ? `<ul class="rows">${list.map(({ a, ...g }) => `<li>${stateTag(asks.has(a.id) ? "reply" : g.state)} <a href="${a.mission ? `#/agents/m/${enc(a.mission)}` : `#/c/${enc(a.id)}`}">${esc(nameOf(a))}</a><p class="meta">${[g.state === "answered" ? "You answered it" : esc(actNow(a).text), kidsWords(g)].filter(Boolean).join(". ")}</p></li>`).join("")}</ul>`
      : `<p class="hint">Nobody is on it right now.</p>`;
  };
  function showProject(it, from) {
    const p = it.p, own = [...model.items.values()].filter((x) => x.type === "memory" && x.m.project === p.slug);
    const linked = [...new Set(model.mentions.filter((m) => m.a === it.id || m.b === it.id).map((m) => (m.a === it.id ? m.b : m.a)))].map((x) => model.items.get(x)).filter((x) => x?.type === "project");
    crew = agentsHtml(p.slug);
    openPanel(it.id, p.name, `<p class="where"><span class="thread" style="--th:${threadVar(p.category)}" aria-hidden="true"></span> ${esc(areaLabel(p.category))}. ${p.status ? STATUS_LABEL[p.status] : "No status"}. ${esc(n(it.chats, "chat"))}. ${esc([slip.get(it.slug)?.text, ...(slip.get(it.slug)?.more || [])].filter(Boolean).join(". ") || lastWork(it.at, now()))}.</p>
      <div class="brief"><p class="hint">Reading its page…</p></div>
      <p class="acts"><a class="btn" href="#/p/${enc(p.slug)}">Open project</a><a class="ghost" href="#/agents/new?project=${enc(p.slug)}">Start an agent</a></p>
      <h3>Agents</h3><div class="crew">${crew}</div>
      <h3>What it remembers</h3>${own.length ? `<ul class="rows">${paged(rowsOf(own), 8)}</ul>` : `<p class="hint">Nothing yet. Name it in the box below and press “Remember this”.</p>`}
      ${linked.length ? `<h3>Named together</h3><ul class="rows">${linked.map(row).join("")}</ul>` : ""}`, from);
    Promise.all([api(`/brief?slug=${enc(p.slug)}`), finished()]).then(([b, fin]) => {
      const s = sections(b.markdown), what = (s.find((x) => /^what/i.test(x.title)) || s.find((x) => x.body))?.body || "", next = projectSteps(p.slug, lineup(fin.pages, fin.money, todayIso()), stepsLeft(nextActions(b.markdown), fin, p, b.meta?.refreshed).filter((x) => !x.done).map((x) => x.text), fin.pages).map((x) => x.title.replace(/^(\**)agent:\s*/i, "$1"));
      return (next.length ? `<h3>Next step</h3>${md(next[0])}` : "") + (what ? `<h3>What it is</h3>${md(firstSentence(what)[0])}` : `<p class="hint">Its page has no summary yet.</p>`);
    }).catch((e) => `<p class="hint">${e.status === 404 ? "Nothing is written about it yet." : esc(e.message)}</p>`).then((h) => { const box = open === it.id && panel.querySelector(".brief"); if (box) box.innerHTML = h; });
  }
  // Opened is read: it is no longer new, here at once and after a reload. Its cell stays where it is until you close it.
  let stale = false;
  function readIt(it) {
    if (!data.news.ids.delete(it.m.id)) return;
    freshen(it); drawNews(); stale = true;
    post("/brain/read", { id: it.m.id }).catch(() => { /* then it is still new next time */ });
  }
  // A note becomes a job: Money's form for a new step opens with the note's words in it, to change before it is added.
  const jobHref = (m) => `#/money?add=step&title=${encodeURIComponent(String(m.title || m.body || "").replace(/\s+/g, " ").trim().slice(0, 160))}${m.project ? `&project=${encodeURIComponent(m.project)}` : ""}`;
  function showMemory(it, from) {
    readIt(it);
    const m = it.m, p = m.project && model.items.get(pid(m.project)), s = m.source || {}, own = m.editable !== false;
    const src = s.type === "you" ? "You wrote this." : s.href ? `From <a href="${esc(s.href)}">${esc(s.title || "its source")}</a>.` : s.title ? `From ${esc(s.title)}.` : "";
    openPanel(it.id, m.title || "Untitled", `<p class="where">${esc(KIND[m.kind] || "Note")}${m.created ? `, ${esc(day(m.created))}` : ""}${m.updated && m.updated - (m.created || 0) > 60 ? `, changed ${esc(ago(m.updated))}` : ""}${m.pinned ? ", pinned" : ""}</p>
      ${m.body ? `<div class="full">${md(m.body)}</div>` : ""}
      ${p ? `<p>About <button type="button" class="textbtn" data-open="${esc(p.id)}">${esc(p.label)}</button></p>` : ""}
      ${m.tags?.length ? `<p class="meta">${m.tags.map(esc).join(", ")}</p>` : ""}
      ${src ? `<p class="meta">${src}</p>` : ""}${s.path ? `<p class="meta"><code>${esc(s.path)}</code></p>` : ""}
      ${own ? `<p class="acts"><button type="button" class="ghost" data-do="edit">Edit</button><button type="button" class="ghost" data-do="pin">${m.pinned ? "Unpin" : "Pin"}</button><button type="button" class="ghost" data-do="forget">Forget</button><a class="ghost" href="${esc(jobHref(m))}">Make it a job</a></p>` : `<p class="hint">This one is kept where it was written, so change it there. <a href="${esc(jobHref(m))}">Make it a job</a></p>`}`, from);
  }
  function editMemory(m) {
    panel.querySelector(".read").innerHTML = `<form class="editform">
      <label class="lab">Title<input class="field" name="title" value="${esc(m.title)}" required></label>
      <label class="lab">Text<textarea class="field" name="body" rows="10">${esc(m.body)}</textarea></label>
      <label class="lab">Kind<select class="field" name="kind">${kindOptions(m.kind)}</select></label>
      <label class="lab">Project<select class="field" name="project">${projectOptions(m.project)}</select></label>
      <p class="acts"><button class="btn" type="submit">Save</button><button class="ghost" type="button" data-do="cancel">Cancel</button></p></form>`;
    panel.querySelector("[name=title]").focus();
  }
  const fields = (m) => ({ kind: m.kind, title: m.title, body: m.body || "", project: m.project || null, tags: m.tags || [], pinned: !!m.pinned });
  async function save(body) {
    const m = await post("/brain/memory", body);
    if (!m?.id) throw new Error("The brain can't save yet.");
    return m;
  }
  function put(m) {
    const at = data.memories.findIndex((x) => x.id === m.id);
    if (at < 0) { data.memories.push(m); pinNew(m); } else { data.memories[at] = m; rebuild(); }
  }
  // A new note finds a free spot; nothing already on the wall moves.
  function pinNew(m) {
    const it = noteItem(m, model.items, now()), h = hangNote(m, it, true);
    data.news.ids.add(m.id); freshen(it); h.meta = it.fresh; // it came in while you were looking
    model.items.set(it.id, it); model.hang.memories.push(h); if (m.project) { const p = model.items.get(pid(m.project)); if (p) freshen(p); }
    drawNews(); if (stage.dataset.compact || !data.news.ids.size) hangAll(true); else if (wall && root.dataset.view === "wall") scene.add(placeOne(wall, h, now()), it);
    $(".bare").hidden = true;
    drawFound(); drawKnows();
  }
  panel.addEventListener("click", async (e) => {
    if (e.target.closest(".b-close")) return closePanel();
    const btn = e.target.closest("[data-do]"), act = btn?.dataset.do, it = model.items.get(open), m = it?.m;
    if (!act || !m) return;
    if (act === "edit") return editMemory(m);
    if (act === "cancel") return showMemory(it);
    btn.disabled = true;
    try {
      if (act === "pin") { put(await save({ id: m.id, ...fields(m), pinned: !m.pinned })); if (open === it.id) show(it.id); }
      if (act === "forget") {
        await post("/brain/forget", { id: m.id });
        data.memories = data.memories.filter((x) => x.id !== m.id);
        if (open === it.id) closePanel();
        rebuild();
        toast("Forgotten.", { action: "Undo", ms: 10000, onAction: async () => { try { const back = await save(fields(m)); if (root.isConnected) put(back); } catch (err) { toast(err.message, { error: true }); } } });
      }
    } catch (err) { btn.disabled = false; toast(err.message, { error: true }); }
  });
  panel.addEventListener("submit", async (e) => {
    e.preventDefault();
    const f = new FormData(e.target), it = model.items.get(open), btn = e.target.querySelector("[type=submit]"), title = f.get("title").trim();
    if (!title) { e.target.title.focus(); return; }
    btn.disabled = true;
    try { put(await save({ id: it.m.id, ...fields(it.m), kind: f.get("kind"), title, body: f.get("body"), project: f.get("project") || null })); if (open === it.id) show(it.id); } catch (err) { btn.disabled = false; toast(err.message, { error: true }); }
  });
  root.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.defaultPrevented || document.querySelector("dialog[open]")) return;
    if (!panel.hidden) { if (panel.querySelector(".editform")) showMemory(model.items.get(open)); else closePanel(); } else if (filter.area || filter.kind || filter.words) {
      clearFind();
    } else if (wall) scene.home();
  });

  // ---------- staying current ----------
  async function refresh() {
    if (!root.isConnected) return document.removeEventListener("arqab:memory", refresh);
    const [mem, ins] = await Promise.all([api("/brain/memories?limit=500").catch(() => ({})), api("/brain/insights").catch(() => ({}))]);
    if (!root.isConnected) return;
    if (ins.insights) { data.insights = ins.insights; }
    if (!mem.memories) return;
    data.readable = true;
    const had = new Set(data.memories.map((m) => m.id)), has = new Set(mem.memories.map((m) => m.id));
    if (data.memories.some((m) => !has.has(m.id))) { data.memories = mem.memories; rebuild(); return; } // one was taken back
    for (const m of mem.memories) if (!had.has(m.id)) { data.memories.push(m); pinNew(m); }
  }
  document.addEventListener("arqab:memory", refresh);

  // The page may still be easing out of its margins; measure the wall at its final width.
  root.closest("main")?.getAnimations?.().forEach((a) => a.finish());
  marks();
  rebuild();
  if (filter.kind) { $(".pick-kind").value = filter.kind; tools(true); }
  const recount = () => {
    if (!root.isConnected) return document.removeEventListener("arqab:needs", recount);
    if (!readSlips()) return;
    if (open === "slips") { const box = panel.querySelector(".read"); if (!box.contains(document.activeElement)) box.innerHTML = slipHtml(); }
    if (wall && root.dataset.mode === "map") scene.say();
  };
  document.addEventListener("arqab:needs", recount);
  // A project that only now slips and is tucked away comes out.
  watchSlips((v) => { slipped = v; recount(); if (wall && root.dataset.mode === "map" && [...slip.keys()].some((k) => !front.has(pid(k)))) hangAll(true); }, root);
  pulse.on(() => {
    recount();
    const live = liveNow();
    // Someone started on a project that is tucked away: bring it out.
    const tucked = (id) => !front.has(id) && !wall?.clips.some((c) => c.id === id && c.near);
    if (wall && root.dataset.view === "wall" && [...live.keys()].some(tucked)) hangAll(true); else scene.live(live);
    const it = model.items.get(open), at = panel.querySelector(".crew");
    if (it?.type !== "project" || !at) return;
    const h = agentsHtml(it.slug);
    if (h !== crew && !at.contains(document.activeElement)) { crew = h; at.innerHTML = h; }
  }, root);
  let settle = 0;
  const ro = new ResizeObserver(() => { if (!root.isConnected) return ro.disconnect(); clearTimeout(settle); settle = setTimeout(() => hangAll(), 120); });
  ro.observe(stage);
  personReady.then((p) => p && root.isConnected && hangAll(true));
  for (const ms of [300, 1200]) setTimeout(() => root.isConnected && hangAll(), ms); // the page can still be settling when the wall first goes up
  addEventListener("resize", function again() { if (!root.isConnected) return removeEventListener("resize", again); clearTimeout(settle); settle = setTimeout(() => hangAll(), 120); });
  // After the router has put the keyboard on the page, so the panel's heading keeps it.
  if (wanted) setTimeout(() => { if (!root.isConnected) return; if (model.items.has(wanted)) show(wanted, stage, true); else toast(wanted.startsWith("p:") ? "That project isn't on the wall." : "That note isn't here any more."); }, 60);
}
