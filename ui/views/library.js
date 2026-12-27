// Library: one box that finds a chat, a file or a result; the chat reader; the week's review.
import { agentsLine, apart, chatName } from "../lib/brain/sense.js";
import { AuthError, api, areaLabel, core, pile, post, store, summary } from "../lib/api.js";
import { ago, cut, day, daysSince, enc, esc, md, moveBtn, n, paged, short, sourceName, statusTag, weekFromId, weekOf, when, whole } from "../lib/util.js";
import { askHtml, fillDrafts, grownHtml, grownOf, mayOf, needsOf, setWay, sinceWords, stale, toldCard, toldOf, wayHtml, wayOf, wireNeeds } from "../lib/needs.js";
import { linked, stopState, watch } from "../lib/agents/link.js";
import { doing, jobsAtWork, stateOf, stopWay } from "../lib/agents/model.js";
import { stopIt } from "../lib/stop.js";
import { press } from "../lib/save.js";
import { pulse, silent } from "../lib/pulse.js";
import { closeSheet, confirmDialog, openSheet, toast } from "../lib/ui.js";
import { tissue } from "../lib/cells.js";
import { threadVar } from "../lib/threads.js";
import { fold as gyrus } from "../lib/fold.js";
import { chatsFound, lineWith, mark, titleOf, wordsOf } from "../lib/words.js";

const num = (v) => Number(v).toLocaleString("en-US");
const many = (v, word) => `${num(v)} ${word}${v === 1 ? "" : "s"}`;
const changed = () => document.dispatchEvent(new Event("arqab:changed"));
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
// Rewrites the address without a new history entry and without the router noticing.
const setHash = (h) => { if (location.hash !== h) history.replaceState(history.state, "", h); };
const hashQuery = () => new URLSearchParams(location.hash.split("?").slice(1).join("?"));
// For the parts a screen can do without. Being signed out or offline still stops the screen.
const soft = (p, other = null) => p.catch((e) => { if (e instanceof AuthError || e.offline) throw e; return other; });
const typing = (el) => !!el?.matches?.("input, textarea, select, [contenteditable]");

// A listener on the window or document that goes away with the screen it was added for.
function whileOn(root, target, type, fn, opts) {
  const run = (e) => { if (root.isConnected) fn(e); else target.removeEventListener(type, run, opts); };
  target.addEventListener(type, run, opts);
}

// ---------- projects ----------
const projectAt = (path) => (path ? (store.projects || []).find((p) => p.path === path || (p.aliases || []).some((a) => a.path === path)) : null) || null;
const projectOf = (slug) => (slug ? (store.projects || []).find((p) => p.slug === slug) : null) || null;
const thread = (p) => `<span class="thread" style="--th:${p ? threadVar(p.category) : "var(--line-2)"}" aria-hidden="true"></span>`;
// A chat without a project says nothing here: the folder it ran in is under "About this chat".
const brief = (name) => name.replace(/\s*\([^)]*\)\s*$/, "") || name; // "Ploverbell (ploverbell.example)" is Ploverbell in a row
const where = (p) => (p ? `<span>${esc(brief(p.name))}</span>` : "");
// Every project as options, grouped by area, unsorted last.
function projectOptions(picked, label = (p) => p.name, keep = () => true) {
  const groups = new Map();
  for (const p of [...(store.projects || [])].filter((x) => x.slug && (x.slug === picked || (!x.hidden && keep(x)))).sort((a, b) => a.name.localeCompare(b.name))) {
    const area = areaLabel(p.category);
    if (!groups.has(area)) groups.set(area, []);
    groups.get(area).push(p);
  }
  return [...groups.keys()].sort((a, b) => (a === "Unsorted") - (b === "Unsorted") || a.localeCompare(b))
    .map((a) => `<optgroup label="${esc(a)}">${groups.get(a).map((p) => `<option value="${esc(p.slug)}"${p.slug === picked ? " selected" : ""}>${esc(label(p))}</option>`).join("")}</optgroup>`).join("");
}

// ---------- looking for new chats ----------
let indexRun = null; // the refresh this window started, so moving between screens doesn't lose it
function describeIndex(r) {
  if (!r || r.read == null) return { text: "Up to date." };
  const bad = r.errors?.length || 0;
  return { text: `${r.read ? `${many(r.read, "new or changed chat file")} read.` : "Nothing new."}${bad ? ` ${many(bad, "file")} couldn't be read.` : ""}`, bad: bad > 0 };
}
// `onNew` runs when a run has finished and there may be new chats to show.
function wireRefresh(root, onNew) {
  const btn = root.querySelector("[data-refresh]"), said = root.querySelector("[data-said]");
  const say = (text, bad) => { said.textContent = text; said.classList.toggle("red", !!bad); };
  let watching = false;
  async function watch() {
    if (watching) return;
    watching = true;
    btn.disabled = true;
    const asked = !!indexRun; // Arqab also looks by itself every few minutes; that is nobody's news
    if (asked) say("Looking for new chats…");
    let result = null, failed = null, s = null;
    const mine = indexRun;
    mine?.then((r) => { result = r; }, (e) => { failed = e; });
    let settled = !mine;
    mine?.finally(() => { settled = true; }).catch(() => {});
    try {
      do {
        await Promise.race([sleep(document.hidden ? 6000 : 1500), ...(settled || !mine ? [] : [mine.catch(() => {})])]);
        if (!root.isConnected) return;
        s = await summary(true);
        if (asked && s.indexing && s.sessions != null) say(`Looking for new chats… ${num(s.sessions)} so far`);
      } while (s.indexing || !settled);
      if (failed) throw failed;
      const d = describeIndex(result);
      if (asked) say(d.text, d.bad);
      await core(true);
      if (root.isConnected) await onNew?.();
    } catch (e) {
      if (e instanceof AuthError) { location.href = "/login"; return; }
      if (asked) say(e.offline ? e.message : `Couldn't finish: ${e.message}`, true);
    } finally {
      watching = false;
      btn.disabled = false;
    }
  }
  btn.addEventListener("click", () => {
    indexRun = post("/reindex", {});
    const mine = indexRun;
    mine.catch(() => {}).finally(() => { if (indexRun === mine) indexRun = null; });
    watch();
  });
  if (indexRun || store.summary?.indexing) watch();
}

// Up and down through a list of links; Home and End for the ends. Up from the first goes back to `before`.
function arrows(root, selector, before) {
  const go = (e, from) => {
    const all = [...root.querySelectorAll(selector)].filter((a) => a.checkVisibility()), i = all.indexOf(from);
    const to = { ArrowDown: all[i + 1], ArrowUp: all[i - 1] || before, Home: all[0], End: all[all.length - 1] }[e.key];
    if (!to) return;
    e.preventDefault();
    to.focus();
  };
  root.addEventListener("keydown", (e) => {
    const from = e.target.closest?.(selector);
    if (from && !e.ctrlKey && !e.metaKey && !e.altKey) go(e, from);
  });
  // Fresh on the page with nothing focused: the first press of Down picks up the first row in view.
  whileOn(root, document, "keydown", (e) => {
    if (e.key !== "ArrowDown" || e.defaultPrevented || document.querySelector("dialog[open]") || !(document.activeElement === document.body || document.activeElement?.id === "view")) return;
    const first = [...root.querySelectorAll(selector)].find((a) => a.checkVisibility() && a.getBoundingClientRect().top > 60);
    if (first) { e.preventDefault(); first.focus(); }
  });
}

// ---------- days ----------
const WEEKDAY = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const dayKey = (secs) => (secs ? new Date(secs * 1000).toDateString() : "");
function dayName(secs) {
  if (!secs) return "No date";
  const d = new Date(secs * 1000), t = new Date();
  const gone = Math.round((new Date(t.getFullYear(), t.getMonth(), t.getDate()) - new Date(d.getFullYear(), d.getMonth(), d.getDate())) / 864e5);
  if (gone === 0) return "Today";
  if (gone === 1) return "Yesterday";
  return gone > 1 && gone < 7 ? WEEKDAY[d.getDay()] : `${day(d)}${d.getFullYear() === t.getFullYear() ? "" : ` ${d.getFullYear()}`}`;
}
const clock = (secs) => { if (!secs) return ""; const d = new Date(secs * 1000); return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`; };
const stamp = (secs) => (secs ? `<time datetime="${new Date(secs * 1000).toISOString()}">${clock(secs)}</time>` : "");

// ---------- the library: one box, three kinds, one list ----------
const PAGE = 30, LIMIT = 200;
const KINDS = [["chats", "Chats"], ["files", "Pages"], ["results", "Results"]];
const FILE_KIND = { brief: "Project page", memory: "Note", decision: "Decision" };
let left = null; // and what was on the page then
let was = { hash: "#/library", count: 0, id: null }; // where the owner was, for coming back from a chat
const marked = (t) => esc(t).replace(/\u0001/g, "<mark>").replace(/\u0002/g, "</mark>");
// The words around a match, without the marks they were written with.
const around = (t) => marked(String(t || "").replace(/`+/g, "").replace(/(^|\s)(?:[-*+•]|#{1,6}|\|)(?=\s)/g, "$1").replace(/\s+/g, " ").trim());
// Where every word stands in the text: the line around the first one, without the marks it was written with.
const lineOf = (text, q) => lineWith(plain(String(text ?? "").replace(/^\s*(?:#{1,6}|[-*+]|>)\s+/gm, "").replace(/`+/g, "")), q);

const row = ({ href, title, text = "", side = "", time = "", id = "", idx = "", p = null, words = null, lit = false }) => `<li><a class="lib-row${gyrus(p) ? " has-gy" : ""}" href="${esc(href)}" data-id="${esc(id)}" data-idx="${esc(idx)}"${p?.category ? ` style="--th:${threadVar(p.category)}"` : ""}>${gyrus(p, { lit })}
  <span class="l-title">${words ? marked(mark(title, words)) : esc(title)}</span>${text ? `<span class="l-text">${text}</span>` : ""}<span class="l-side">${side}</span><span class="l-time num">${time}</span></a></li>`;
const chatLine = (s, busy) => row({ href: `#/c/${enc(s.id)}`, id: s.id, title: chatName(s.title), p: projectAt(s.project_path), side: where(projectAt(s.project_path)), lit: !!busy?.has(s.id), time: busy?.has(s.id) ? `<span class="l-busy">At work</span>` : stamp(s.updated_at) });
// The same thing done again is one line: the newest, and the others under it, told apart by when they ran.
export function folded(items, keyOf, line, again, keep = "") {
  const groups = new Map();
  for (const x of items) { const k = keyOf(x); (groups.get(k) || groups.set(k, []).get(k)).push(x); }
  return [...groups].map(([k, [top, ...more]]) => (more.length ? line(top).replace(/<\/li>$/, `<details class="more lib-again" data-keep="${esc(`again ${keep} ${k}`)}"><summary>${num(more.length)} more like this</summary><ul>${more.map(again).join("")}</ul></details></li>`) : line(top)));
}
const chatKey = (s) => `${chatName(s.title)} ${s.project_path || ""}`;
const chatAgain = (s) => row({ href: `#/c/${enc(s.id)}`, id: s.id, title: `At ${clock(s.updated_at)}`, p: projectAt(s.project_path), side: many(s.message_count, "message") });
// `theirs`: the chats Arqab started for you, wherever they ran. They fold away with the other agents' chats.
function mineAnd(rows, theirs) {
  const { own, agents } = apart(rows);
  return { own: own.filter((s) => !theirs.has(s.id)), agents: rows.filter((s) => agents.includes(s) || theirs.has(s.id)) };
}
function chatDays(rows, theirs, busy) {
  const days = [];
  for (const s of rows) {
    const key = dayKey(s.updated_at);
    if (days.at(-1)?.key !== key) days.push({ key, at: s.updated_at, rows: [] });
    days.at(-1).rows.push(s);
  }
  const line = (s) => chatLine(s, busy);
  return days.map((d) => {
    const { own, agents } = mineAnd(d.rows, theirs), said = agentsLine(agents);
    return `<section class="day"><h2>${dayName(d.at)}</h2>${own.length ? `<ul>${folded(own, chatKey, line, chatAgain, d.key).join("")}</ul>` : ""}${agents.length ? `<details class="more lib-agents" data-keep="agents ${esc(d.key)}"><summary><span>${said.count}</span><span class="meta">${esc(said.names)}</span></summary><ul>${agents.map(line).join("")}</ul></details>` : ""}</section>`;
  }).join("");
}

// The files Arqab can open: a brief per project, and the weeks written up.
async function allFiles() {
  const [briefs, weeks] = await Promise.all([api("/briefs"), api("/reviews")]);
  const secs = (d) => (d ? Date.parse(`${d}T12:00:00`) / 1000 || 0 : 0);
  return [
    ...weeks.map((r) => { const w = weekFromId(r.week); return { href: `#/library/review?week=${r.week}`, title: `Week ${w.week}, from ${day(w.from)}`, kind: "Weekly review", at: secs(r.refreshed) || w.to / 1000, week: r.week }; }),
    ...briefs.map((b) => { const p = projectOf(b.slug); return { href: p ? `#/p/${enc(b.slug)}` : "", title: p?.name || b.title || b.slug, kind: "Project page", at: secs(b.refreshed), slug: b.slug }; }).filter((b) => b.href),
  ].sort((a, b) => b.at - a.at);
}
const allResults = async () => ((await api("/swarm")).missions || []).filter((m) => m.result).sort((a, b) => (b.ended || b.created || 0) - (a.ended || a.created || 0));
const lastWork = (f) => { const at = projectOf(f.slug)?.active_at; return at ? ago(at) : ""; };
const fileLine = (f) => row({ href: f.href, title: f.title, text: f.text ? marked(f.text) : "", p: projectOf(f.slug), side: f.kind === "Project page" ? "" : esc(f.kind), time: f.at ? ago(f.at) : f.kind === "Project page" ? lastWork(f) : "" });
// What an answer says, from its first real sentence: no headline, no "What the files say:", no list marks, no "(README.md, line 3)".
export function gist(text, max) {
  const lines = String(text ?? "").replace(/```[\s\S]*?(?:```|$)/g, "").split("\n").map((l) => l.trim());
  const said = lines.filter((l) => l && !/^#{1,6}\s|^\*\*[^*]+\*\*:?$|^[|]|^([-*_])(?:\s*\1){2,}$/.test(l) && !/^[^.!?]{0,80}:$/.test(l));
  const clean = (l) => l.replace(/^(?:[-*+•]|\d{1,3}[.)]|>)\s+/, "").replace(/\s*\((?:`[^`]+`|[\w./\\-]+\.\w{1,5})(?:,?\s*lines?\s*[\d-]+)?\)/g, "").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1").trim();
  const t = whole((said.length ? said.map(clean).map((l) => (/[.!?:;,…]["”)]?$/.test(l) ? l : `${l}.`)).join(" ") : lines.map((l) => l.replace(/^#+\s*/, "")).join(" ")), Infinity);
  let out = "";
  for (const x of t.split(/(?<=[.!?]["”)]?)\s+/)) { if (out && `${out} ${x}`.length > max) break; out += `${out ? " " : ""}${x}`; }
  return cut(out, max);
}
// A title the server had to cut is told by what was asked, whole.
const asked = (m) => (/(?:…|\.\.\.)$/.test(m.title || "") ? cut(plain(m.goal || m.title).replace(/^goal:\s*/i, "").split(/(?<=[.!?])\s|, (?:each|with|and)\b/)[0], 110).replace(/\.$/, "") : m.title) || "Untitled task";
const resultLine = (m) => row({ href: `#/agents/m/${enc(m.id)}`, title: asked(m), text: marked(m.text || m.outcome || ""), p: projectOf(m.project), side: where(projectOf(m.project)), time: ago(m.ended || m.created) });

async function findFiles(q) {
  const files = await allFiles();
  const [asked, weeks] = await Promise.all([
    q.length > 2 ? api(`/brain/ask?q=${enc(q)}&limit=50`) : { answers: [] },
    Promise.all(files.filter((f) => f.week).map((f) => api(`/review?week=${f.week}`).then((r) => ({ ...f, text: lineOf(r.markdown, q) }), () => ({ ...f, text: null })))),
  ]);
  // One row a file: its closest line. A brief whose name matches comes along even when its text doesn't.
  const seen = new Map(), names = new Map(files.map((f) => [f.href, f.title]));
  const add = (f) => {
    const isBrief = f.kind === "Project page", k = isBrief ? f.href : `${f.href} ${f.title}`, had = seen.get(k);
    if (had) had.text ||= f.text;
    else seen.set(k, { ...f, title: (isBrief && names.get(f.href)) || f.title });
  };
  files.filter((f) => !f.week && lineOf(f.title, q)).forEach(add);
  asked.answers.filter((a) => FILE_KIND[a.kind]).forEach((a) => add({ href: a.href || "#/brain", title: a.title, kind: FILE_KIND[a.kind], at: a.at, text: a.text, slug: a.project }));
  weeks.filter((w) => w.text).forEach(add);
  return [...seen.values()];
}
const findResults = async (q) => (await allResults()).map((m) => ({ ...m, text: lineOf(m.result, q) || lineOf(m.goal, q) || lineOf(m.title, q) || lineOf(`${m.title} ${m.result} ${m.goal}`, q) })).filter((m) => m.text);

// Who is at work, from the one live connection; the page does not wait long for its first word.
const heard = () => new Promise((ok) => { if (pulse.now) return ok(pulse.now); const off = pulse.on((p) => { if (p) { off(); ok(p); } }); setTimeout(() => { off(); ok(null); }, 700); });

async function shelf() {
  // The address is read here rather than from the router, which decodes it before it can be split.
  const q0 = hashQuery(), get = (k) => q0.get(k) || "";
  const f = { q: get("q"), in: KINDS.some(([k]) => k === get("in")) ? get("in") : "chats", source: get("source"), machine: get("machine"), project: get("project") };
  const address = () => {
    const rest = ["in", "source", "machine", "project"].filter((k) => f[k] && !(k === "in" && f.in === "chats")).map((k) => `${k}=${enc(f[k])}`);
    return f.q ? `#/library/search?${[`q=${enc(f.q)}`, ...rest].join("&")}` : `#/library${rest.length ? `?${rest.join("&")}` : ""}`;
  };
  const path = (limit, offset) => `/sessions?limit=${limit}&offset=${offset}${f.source ? `&source=${enc(f.source)}` : ""}${f.machine ? `&machine=${enc(f.machine)}` : ""}${f.project ? `&slug=${enc(f.project)}` : ""}`;
  const back = was.hash === address() ? was : { count: 0, id: null };
  const first = Math.min(500, Math.max(PAGE, back.count));
  // Back from a chat: what stood here is drawn at once, and looked at again behind it.
  const old = back.id && left?.hash === address() ? left : null;
  const plainChats = !f.q && f.in === "chats";
  let failed = "";
  let [sum, rows, ran, live] = old ? [store.summary || await summary(), old.rows, old.ran, pulse.now] : await Promise.all([summary(), plainChats ? soft(api(path(first, 0)).catch((e) => { failed = e.message; throw e; })) : null, soft(api("/swarm")), heard(), core()]);
  // Which chats Arqab started itself, and which are being worked in right now.
  const theirs = new Set((ran?.missions || []).map((m) => m.session).filter(Boolean)), busy = new Set((live?.agents || []).filter((a) => a.state === "working" && !silent(a)).map((a) => a.id));
  let more = rows?.length === first;
  let lists = old?.lists || { files: null, results: null }, found = old?.found || null, open = new Set(), problem = failed;

  const sources = sum.sources || [], machines = sum.machines || [];
  const opt = (v, label, on) => `<option value="${esc(v)}"${on ? " selected" : ""}>${esc(label)}</option>`;
  const html = `<div class="v-library">
    <h1>Library</h1>
    <form class="ask" role="search"><input class="field" id="lib-q" type="search" placeholder="Find a chat, a page or a result" aria-label="Find a chat, a page or a result" autocomplete="off" spellcheck="false" value="${esc(f.q)}"></form>
    <div class="lib-bar">
      <div class="lib-kinds kinds" role="group" aria-label="What to look in">${KINDS.map(([k, label]) => `<button type="button" data-in="${k}">${label}<span class="num" data-n="${k}"></span></button>`).join("")}</div>
      <p class="hint" role="status" data-said></p>
      <button class="lib-clear" type="button" data-clear>Clear filter</button>
      <details class="more lib-filter" data-keep="filter"><summary>Filter</summary><div class="filters">
        <select class="field" data-f="project" aria-label="Project">${opt("", "Every project", !f.project)}${projectOptions(f.project)}</select>
        <select class="field" data-f="source" data-chats aria-label="Made with">${opt("", "Made with any app", !f.source)}${sources.map((s) => opt(s.source, sourceName(s.source), f.source === s.source)).join("")}</select>
        ${machines.length > 1 || f.machine ? `<select class="field" data-f="machine" data-chats aria-label="Computer">${opt("", "Every computer", !f.machine)}${machines.map((m) => opt(m.machine || "local", m.machine || "This computer", f.machine === (m.machine || "local"))).join("")}</select>` : ""}
        <p class="lib-new" data-chats>Missing a chat? <button type="button" data-refresh>Look for new ones</button></p>
      </div></details>
    </div>
    <div id="lib-list"></div></div>`;

  // How many there are in all, when the summary can say so: no filter, or only one it counts.
  function total() {
    const on = ["source", "machine", "project"].filter((k) => f[k]);
    if (!on.length) return sum.sessions;
    if (on.length > 1) return null;
    if (f.source) return sources.find((s) => s.source === f.source)?.chats ?? null;
    if (f.machine) return machines.find((m) => (m.machine || "local") === f.machine)?.chats ?? null;
    return null;
  }
  const inProject = (slug) => !f.project || slug === f.project;
  const nothing = (title, text) => `<div class="empty"><h2>${title}</h2><p>${text}</p></div>`;

  function recentChats() {
    if (!rows.length) return f.source || f.machine || f.project ? nothing("No chats match", "Clear the filter to see every chat.") : nothing("No chats yet", "Work with an agent on this computer. Its chats show up here.");
    const all = total();
    // The chat you were last in is the one you most likely came for, so it stands open at the top.
    // One that is being worked in now is not where you left off: it stands in the list, marked.
    const last = !(f.source || f.machine || f.project) && mineAnd(rows, theirs).own.find((s) => !busy.has(s.id)), p = last && projectAt(last.project_path);
    const top = last ? `<a class="lib-last lib-row" href="#/c/${enc(last.id)}" data-id="${esc(last.id)}" data-idx="" data-area="${esc(p?.category || "none")}">${gyrus(p, { lit: true })}<span class="l-side">Where you left off</span><span class="l-title">${esc(chatName(last.title))}</span><span class="l-side">${[p && esc(brief(p.name)), ago(last.updated_at), sinceWords(last.id)].filter(Boolean).join(", ")}</span></a>` : "";
    return `${top}${chatDays(last ? rows.filter((s) => s !== last) : rows, theirs, busy)}<div class="lib-more">${more ? `<button class="ghost" type="button" data-older>Show older chats</button>` : ""}<span class="hint num">${all != null ? `${num(rows.length)} of ${num(Math.max(all, rows.length))}` : `${num(rows.length)} shown`}</span></div>`;
  }
  const list = (items, line, size = 20) => `<ul class="lib-rows">${paged(items.map(line), size)}</ul>`;
  // The page is up and its list is on the way: the shape of the rows, and what is coming.
  const coming = (what) => `<div class="lib-wait" role="status"><span class="sr">Getting your ${what}</span><i></i><i></i><i></i><i></i></div>`;
  // The matches of one chat are one row; the others open under it.
  const chatGroups = () => chatsFound((found.chats || []).filter((r) => inProject(projectAt(r.project_path)?.slug) && (!f.source || r.source === f.source) && (!f.machine || (r.machine || "local") === f.machine)));
  // What was meant when a word was typed wrong; those are the words that are marked, here and in the chat.
  const right = () => found?.chats?.find((r) => r.meant)?.meant || "";
  // A chat found by its title opens at its start; one found by its words opens at them.
  function foundChat([k, hits]) {
    const r = hits.find((h) => h.id === k) || hits[0], first = hits[0], byName = first.idx == null, rest = hits.slice(1);
    const at = (h) => `#/c/${enc(h.id)}${h.idx == null ? "" : `?m=${enc(h.idx)}`}`, all = open.has(k);
    return `${row({ href: at(first), id: first.id, idx: first.idx ?? "", title: chatName(titleOf([k, hits])), words: byName ? wordsOf(first.meant || f.q) : null, text: byName ? "" : around(first.snippet), p: projectAt(r.project_path), side: where(projectAt(r.project_path)), time: ago(r.updated_at) }).replace("</li>", "")}
      ${rest.length ? `<button class="unfold" type="button" data-all="${esc(k)}" aria-expanded="${all}">${all ? "Show less" : byName ? `Also said ${rest.length === 1 ? "once" : `${num(rest.length)} times`} in this chat` : `${num(rest.length)} more in this chat`}</button>` : ""}
      ${all ? `<ul class="lib-same">${rest.map((h) => `<li><a class="lib-row" href="${esc(at(h))}" data-id="${esc(h.id)}" data-idx="${esc(h.idx)}"><span class="l-text">${around(h.snippet)}</span></a></li>`).join("")}</ul>` : ""}</li>`;
  }
  const chatList = (here, size = 20) => `<ul class="lib-rows">${paged(folded(here, (g) => `${chatName(titleOf(g))} ${g[1][0].project_path || ""} ${g[1][0].snippet}`, foundChat, ([, [h]]) => row({ href: `#/c/${enc(h.id)}${h.idx == null ? "" : `?m=${enc(h.idx)}`}`, id: h.id, idx: h.idx ?? "", title: ago(h.updated_at), p: projectAt(h.project_path) }), "found"), size)}</ul>`;
  // What your agents wrote comes after what you wrote yourself, and a line that was said word for word before stands there once.
  const ownFirst = (all) => { const said = new Set(), once = all.filter(([, [h]]) => { const k = h.idx == null ? null : String(h.snippet).replace(/[\u0001\u0002]/g, ""); if (!k) return true; if (said.has(k)) return false; said.add(k); return true; }), agent = ([k]) => theirs.has(k); return [...once.filter((g) => !agent(g)), ...once.filter(agent)]; };
  const matches = () => ({ chats: found.chats && ownFirst([...chatGroups()]), files: found.files?.filter((x) => inProject(x.slug)), results: found.results?.filter((m) => inProject(m.project)) });
  function body() {
    if (problem) return `<div class="empty" role="alert"><h2>This didn't load</h2><p>${esc(problem)}</p><button class="ghost" type="button" data-again>Try again</button></div>`;
    if (f.q) {
      if (!found) return `<p class="hint">Looking…</p>`;
      const all = matches(), here = all[f.in];
      if (here === undefined) return `<p class="hint" role="status">Looking…</p>`;
      if (!here) return `<p class="error" role="alert">Couldn't look through ${f.in} just now.</p>`;
      const closest = f.in === "chats" && here[0]?.[1][0].close;
      const lines = (k, own, size) => (k === "chats" ? chatList(own, size) : list(own, k === "files" ? fileLine : resultLine, size));
      if (here.length && !closest) return `${lines(f.in, here)}${f.in === "chats" && found.chats.length >= LIMIT ? `<p class="hint">These are the closest ${LIMIT} matches. Add a word to narrow it down.</p>` : ""}`;
      // Nothing here has all of it: then the closest chats, and whatever the other two found, right here instead of an empty page.
      const others = KINDS.filter(([k]) => k !== f.in && all[k]?.length), wait = KINDS.some(([k]) => all[k] === undefined), name = KINDS.find(([k]) => k === f.in)[1].toLowerCase();
      if (!here.length && !others.length) return wait ? `<p class="hint" role="status">Looking…</p>` : nothing("Nothing found", f.project || f.source || f.machine ? "Clear the filter, or try fewer words." : "Try fewer words, or only the start of one.");
      const typo = right();
      return `<p class="hint lib-none" role="status">${typo ? `Did you mean <a href="#/library/search?q=${enc(typo)}${f.in === "chats" ? "" : `&in=${f.in}`}">${esc(typo)}</a>? “${esc(f.q)}” is nowhere in your chats.` : closest ? "No chat has all of these words. These come closest." : `Nothing in ${name}. This was found elsewhere.`}</p>${here.length ? lines("chats", here, 5) : ""}${others.map(([k, label]) => `<section class="day"><h2>${label} <span class="num">${num(all[k].length)}</span></h2>${lines(k, all[k], 5)}</section>`).join("")}`;
    }
    if (f.in === "chats") return rows ? recentChats() : coming("chats");
    const all = lists[f.in];
    if (!all) return coming(f.in === "files" ? "pages" : "results");
    if (f.in === "results") {
      const some = all.filter((m) => inProject(m.project));
      const m = some[0], p = m && projectOf(m.project);
      if (m) return `<a class="lib-last lib-row" href="#/agents/m/${enc(m.id)}" data-id="${esc(m.id)}" data-idx="" data-area="${esc(p?.category || "none")}">${gyrus(p, { lit: true })}<span class="l-side">The newest answer${m.ended ? `, ${ago(m.ended)}` : ""}</span><span class="l-title">${esc(asked(m))}</span><span class="l-ans">${esc((m.outcome || ""))}</span><span class="l-go">Read it all</span></a>${some.length > 1 ? `<ul class="lib-rows">${paged(folded(some.slice(1), (x) => `${asked(x)} ${x.project || ""}`, resultLine, (x) => row({ href: `#/agents/m/${enc(x.id)}`, id: x.id, title: ago(x.ended || x.created), text: marked((x.outcome || "")), p: projectOf(x.project) }), "results"), 20)}</ul>` : `<p class="hint">What your agents finish lands here, newest first. <a href="#/agents/new">Start another</a></p>`}`;
      return nothing("No results yet", `What your agents finish lands here. <a href="#/agents/new">Start an agent</a>.`);
    }
    const some = all.filter((x) => inProject(x.slug));
    // The page of the project worked on last is lit; the week's review is a line of its own above the rest.
    const by = [...some].sort((x, y) => (projectOf(y.slug)?.active_at || 0) - (projectOf(x.slug)?.active_at || 0)), top = by.find((x) => projectOf(x.slug)), tp = top && projectOf(top.slug), w = weekOf();
    const review = `${top ? `<a class="lib-last lib-row" href="${esc(top.href)}" data-id="${esc(top.slug)}" data-idx="" data-area="${esc(tp.category || "none")}">${gyrus(tp, { lit: true })}<span class="l-side">Worked on last</span><span class="l-title">${esc(brief(top.title))}</span><span class="l-side">${lastWork(top)}</span></a>` : ""}${f.project ? "" : `<ul>${row({ href: "#/library/review", title: "This week's review", side: `Week ${w.week}`, time: `from ${day(w.from)}` })}</ul>`}`;
    // Pages of projects stand under the name of their area, like everywhere else.
    const areas = new Map(); for (const x of by) { if (x === top) continue; const p = projectOf(x.slug), k = p ? areaLabel(p.category).split(" / ")[0] : "Written weeks"; (areas.get(k) || areas.set(k, []).get(k)).push(x); }
    return `${review}${some.length ? [...areas].map(([name, own]) => `<section class="day"><h2>${esc(name)}</h2>${list(own, fileLine)}</section>`).join("") : nothing("No files here", "Project briefs and written weeks show up here.")}`;
  }

  return {
    title: "Library", html,
    after(outer) {
      const root = outer.querySelector(".v-library"), box = root.querySelector("#lib-list"), input = root.querySelector("#lib-q"), clear = root.querySelector("[data-clear]");
      let turn = 0, timer;
      const put = () => { setHash(address()); was = { hash: address(), count: rows?.length || 0, id: null }; };
      function draw() {
        const held = box.contains(document.activeElement) ? document.activeElement.closest("[data-id]") : null, key = held && [held.dataset.id, held.dataset.idx];
        const kept = [...box.querySelectorAll("details[open]")].map((d) => d.dataset.keep);
        const old = box.querySelector(".lib-last");
        if (old) tissue(old).remove();
        box.innerHTML = body();
        const top = box.querySelector(".lib-last");
        if (top) tissue(top, { area: top.dataset.area, seed: top.dataset.id, amp: 8 });
        for (const k of kept) box.querySelector(`details[data-keep="${CSS.escape(k)}"]`)?.setAttribute("open", "");
        box.removeAttribute("aria-busy");
        const all = f.q && found && !problem ? matches() : null;
        root.querySelectorAll(".lib-kinds [data-in]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.in === f.in)));
        root.querySelectorAll("[data-n]").forEach((el) => { el.textContent = all?.[el.dataset.n] ? ` ${num(all[el.dataset.n].length)}` : ""; });
        root.querySelectorAll("[data-chats]").forEach((el) => { el.hidden = f.in !== "chats"; });
        clear.hidden = !(f.project || (f.in === "chats" && (f.source || f.machine)));
        if (key) box.querySelector(`[data-id="${CSS.escape(key[0])}"][data-idx="${CSS.escape(key[1])}"]`)?.focus({ preventScroll: true });
      }
      const sorry = (e) => { if (e instanceof AuthError) location.href = "/login"; else { problem = e.message; draw(); } };
      // Gets whatever the box, the kind and the filter now ask for, then draws it.
      async function fetchIt(limit = PAGE) {
        const mine = ++turn, q = f.q;
        put();
        problem = "";
        box.setAttribute("aria-busy", "true");
        try {
          if (q) {
            // With a project chosen, ask for its own best matches too, so a busy project can't crowd it out.
            const chats = Promise.all([api(`/search?q=${enc(q)}&limit=${LIMIT}`), f.project ? api(`/search?q=${enc(q)}&project=${enc(f.project)}&limit=${LIMIT}`) : []])
              .then(([all, own]) => { const had = new Set(all.map((h) => `${h.id}#${h.idx}`)); return [...all, ...own.filter((h) => !had.has(`${h.id}#${h.idx}`))]; });
            // Pages and results are looked through for what was meant too, when nobody wrote it the way it was typed.
            const either = async (look) => { const l = await look(q); if (l.length) return l; const typo = (await chats.catch(() => [])).find((r) => r.meant)?.meant; return typo ? look(typo) : l; };
            // Each kind is shown as soon as it is found: pages and results take longer than chats.
            const next = { q }, one = (k, p) => soft(p).then((l) => { next[k] = l; if (mine !== turn || !root.isConnected) return; if (found !== next) { if (k !== f.in) return; found = next; open = new Set(); } draw(); });
            await Promise.all([one("chats", chats), one("files", either(findFiles)), one("results", either(findResults))]);
            if (mine !== turn) return;
          } else if (f.in === "chats") {
            const next = await api(path(limit, 0));
            if (mine !== turn) return;
            rows = next;
            more = rows.length === limit;
          } else {
            const next = await (f.in === "files" ? allFiles() : allResults());
            if (mine !== turn) return;
            lists[f.in] = next;
          }
          if (!root.isConnected) return;
          put();
          draw();
        } catch (e) { if (mine === turn && root.isConnected) sorry(e); }
      }
      const pick = (k) => { f.in = k; put(); if (f.q ? found?.q === f.q : k === "chats" ? rows && !more0() : lists[k]) draw(); else { if (!f.q) draw(); fetchIt(); } };
      // The chats on hand belong to the filter they were fetched with; after a change they are fetched again.
      let rowsFor = plainChats ? path(0, 0) : null;
      const more0 = () => { const now = path(0, 0), stale = rowsFor !== now; rowsFor = now; if (stale) rows = null; return stale; };
      const search = () => { f.q = input.value.trim(); if (!f.q) found = null; more0(); return fetchIt(); };

      root.querySelector(".lib-kinds").addEventListener("click", (e) => { const b = e.target.closest("[data-in]"); if (b) pick(b.dataset.in); });
      root.querySelector(".filters").addEventListener("change", (e) => { f[e.target.dataset.f] = e.target.value; more0(); if (f.q && !f.project) { put(); draw(); } else fetchIt(); });
      clear.addEventListener("click", () => {
        f.source = f.machine = f.project = "";
        root.querySelectorAll("[data-f]").forEach((s) => { s.value = ""; });
        root.querySelector("summary").focus();
        more0();
        fetchIt();
      });
      input.addEventListener("input", () => { clearTimeout(timer); timer = setTimeout(search, 160); });
      // Enter opens the first match, as it does in the box behind Ctrl K.
      root.querySelector(".ask").addEventListener("submit", async (e) => {
        e.preventDefault();
        clearTimeout(timer);
        if (input.value.trim() !== f.q || (f.q && found?.q !== f.q)) await search();
        if (f.q && root.isConnected) box.querySelector("a.lib-row")?.click();
      });
      input.addEventListener("keydown", (e) => { if (e.key === "ArrowDown") { const a = box.querySelector("a.lib-row"); if (a) { e.preventDefault(); a.focus(); } } });
      box.addEventListener("click", async (e) => {
        const a = e.target.closest("a.lib-row"), all = e.target.closest("[data-all]"), kind = e.target.closest("[data-in]"), btn = e.target.closest("[data-older]");
        if (a) { was = { hash: address(), count: rows?.length || 0, id: a.dataset.id }; left = { hash: address(), rows, ran, lists, found }; if (a.dataset.idx) came = { id: a.dataset.id, idx: a.dataset.idx, words: wordsOf(right() || f.q) }; return; }
        if (kind) { pick(kind.dataset.in); return; }
        if (e.target.closest("[data-again]")) { fetchIt(); return; }
        if (all) {
          const k = all.dataset.all;
          if (!open.delete(k)) open.add(k);
          const shown = box.querySelectorAll(".lib-rows > li:not([hidden])").length;
          draw();
          [...box.querySelectorAll(".lib-rows > li[hidden]")].slice(0, Math.max(0, shown - 21)).forEach((li) => { li.hidden = false; });
          box.querySelector(`[data-all="${CSS.escape(k)}"]`)?.focus({ preventScroll: true });
          return;
        }
        if (!btn) return;
        btn.disabled = true;
        const mine = ++turn;
        try {
          const next = await api(path(PAGE, rows.length));
          if (mine !== turn) return;
          // A chat that was active meanwhile moves up and pushes others onto this page; show each once.
          const have = new Set(rows.map((r) => r.id)), fresh = next.filter((r) => !have.has(r.id));
          rows = rows.concat(fresh);
          more = next.length === PAGE;
          put();
          draw();
          if (fresh[0]) box.querySelector(`[data-id="${CSS.escape(fresh[0].id)}"]`)?.focus({ preventScroll: true });
        } catch (err) { btn.disabled = false; if (mine === turn) { if (err instanceof AuthError) location.href = "/login"; else toast(err.message, { error: true }); } }
      });
      arrows(root, "a.lib-row", input);
      wireRefresh(root, async () => { sum = store.summary || sum; await fetchIt(Math.min(500, Math.max(PAGE, rows?.length || 0))); });
      // Back from a chat: land on its row again, after the router has scrolled to the top.
      const land = () => { const last = back.id ? box.querySelector(`[data-id="${CSS.escape(back.id)}"]`) : null; last?.closest("details")?.setAttribute("open", ""); if (last) setTimeout(() => { if (last.isConnected && scrollY < 40) { last.focus({ preventScroll: true }); last.scrollIntoView({ block: "center", behavior: "instant" }); } }, 60); };
      const asked = /^#\/library\/search/.test(location.hash) && !f.q;
      draw();
      if (old) { was = { ...was, id: back.id }; land(); fetchIt(first); } else if (plainChats) { put(); land(); } else fetchIt().then(land);
      // Sent here to search, with nothing typed yet: the box is ready.
      if (asked && !matchMedia("(pointer: coarse)").matches) setTimeout(() => { if (root.isConnected && !typing(document.activeElement)) input.focus({ preventScroll: true }); }, 60);
    },
  };
}
export const library = () => shelf();
export const search = () => shelf();

// ---------- message text ----------
// Escaped first, then a few marks become tags. Unlike a brief, a message keeps its first heading and its line breaks.
function inline(s) {
  const code = [];
  return s.replace(/\u0003/g, "").replace(/`([^`]+)`/g, (_, c) => `\u0003${code.push(c) - 1}\u0003`)
    .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|https?:\/\/(?:(?!&quot;|&#39;|&lt;|&gt;)[^\s<)\]*\u0003])+/g, (all, text, url) => {
      const tail = url ? "" : /[.,;:!?]*$/.exec(all)[0], to = url || all.slice(0, all.length - tail.length);
      return `<a href="${to}" target="_blank" rel="noopener noreferrer">${text || to}</a>${tail}`;
    })
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/\u0003(\d+)\u0003/g, (_, i) => `<code>${code[i] ?? ""}</code>`);
}
export function rich(text, keepLines) {
  const lines = esc(String(text ?? "").replace(/\r/g, "").trim()).split("\n"), out = [];
  let para = [], list = [], quote = [];
  const cells = (l) => l.trim().replace(/^\||\|$/g, "").split("|").map((c) => inline(c.trim()));
  const flush = () => {
    if (para.length) out.push(`<p>${para.map(inline).join(keepLines ? "<br>" : " ")}</p>`);
    if (list.length) out.push(`<ol>${list.map((i) => `<li class="d${i.depth}${i.no ? "" : " b"}"${i.no ? ` value="${i.no}"` : ""}>${inline(i.text)}</li>`).join("")}</ol>`);
    if (quote.length) out.push(`<blockquote>${quote.map(inline).join("<br>")}</blockquote>`);
    para = []; list = []; quote = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    let m;
    if ((m = /^\s*(```+|~~~+)(.*)$/.exec(l))) {
      flush();
      const code = [], end = new RegExp(`^\\s*${m[1]}`);
      while (++i < lines.length && !end.test(lines[i])) code.push(lines[i]);
      out.push(`<pre tabindex="0"><code>${code.join("\n")}</code></pre>`);
    } else if (!l.trim()) flush();
    else if ((m = /^(#{1,6})\s+(.*)$/.exec(l))) { flush(); const h = m[1].length < 3 ? 3 : 4; out.push(`<h${h}>${inline(m[2])}</h${h}>`); }
    else if (/^\s*([-*_])(?:\s*\1){2,}\s*$/.test(l)) { flush(); out.push("<hr>"); }
    else if (l.includes("|") && /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(lines[i + 1] || "") && lines[i + 1].includes("|")) {
      flush();
      const top = cells(l), rows = [];
      for (i++; lines[i + 1]?.includes("|"); i++) rows.push(cells(lines[i + 1]));
      out.push(`<div class="tbl" tabindex="0"><table><thead><tr>${top.map((c) => `<th>${c}</th>`).join("")}</tr></thead><tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`);
    } else if ((m = /^\s*&gt;\s?(.*)$/.exec(l))) { if (para.length || list.length) flush(); quote.push(m[1]); }
    else if ((m = /^(\s*)(?:[-*•]|(\d{1,6})[.)])\s+(.*)$/.exec(l))) {
      if (para.length || quote.length) flush();
      list.push({ depth: Math.min(3, Math.floor(m[1].replace(/\t/g, "  ").length / 2)), no: m[2], text: m[3] });
    } else if (list.length && /^\s+\S/.test(l)) list.at(-1).text += ` ${l.trim()}`;
    else { if (list.length || quote.length) flush(); para.push(l.trim()); }
  }
  flush();
  return out.join("");
}
// A long message is cut at a line end. Returns null when it is short enough, or nearly.
const FOLD = { app: { chars: 160, lines: 2 }, user: globalThis.innerWidth <= 860 ? { chars: 320, lines: 7 } : { chars: 900, lines: 14 }, assistant: { chars: 6000, lines: 90 } };
export function foldAt(text, role) {
  const max = FOLD[role] || FOLD.assistant, lines = text.split("\n");
  if (text.length <= max.chars * 1.25 && lines.length <= max.lines * 1.25) return null;
  let head = lines.slice(0, max.lines).join("\n");
  if (head.length > max.chars) { const at = head.lastIndexOf("\n", max.chars); head = head.slice(0, at > max.chars / 2 ? at : max.chars); }
  return { head, lines: lines.length };
}
const plain = (t) => String(t || "").replace(/^\s*>+/gm, "").replace(/[`*#|]+/g, "").replace(/\s+/g, " ").trim();
const firstWords = (t, max = 90) => cut(plain(String(t || "").split("\n").find((l) => plain(l) && !/^\s*```/.test(l)) || ""), max);
const firstSentence = (t) => { const s = firstWords(t, 400); return cut(/^.{12,}?[.!?](?=\s|$)/.exec(s)?.[0].replace(/\.$/, "") || s, 100); };

// ---------- one chat ----------
const STEP = 40; // messages drawn at a time
let reader = null; // the chat on screen, so a quiet redraw can put the owner back where they were
let came = null; // the search words behind the link just followed: { id, idx, words }
// A chat opens at its newest message. Only when you come back from a page you opened out of it does it stand where you left it.
let spot = null, from = ""; // spot: { id, lo, hi, idx, top, to }; from: the address before this one
globalThis.addEventListener?.("hashchange", (e) => { from = new URL(e.oldURL).hash; if (spot && from.startsWith(`#/c/${enc(spot.id)}`)) spot.to = new URL(e.newURL).hash; });

function markWords(el, words) {
  if (!words.length) return null;
  const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT), nodes = [];
  while (walk.nextNode()) nodes.push(walk.currentNode);
  for (const node of nodes) {
    const text = mark(node.data, words);
    if (!text.includes("\u0001")) continue;
    const frag = document.createDocumentFragment();
    for (const [i, bit] of text.split(/[\u0001\u0002]/).entries()) if (bit) frag.append(i % 2 ? Object.assign(document.createElement("mark"), { textContent: bit }) : bit);
    node.replaceWith(frag);
  }
  return el.querySelector("mark");
}

export async function chat(id, hit) {
  const held = reader && reader.id === id && reader.hit === (hit || "") && reader.root.isConnected ? reader.where() : null;
  let data;
  try { [data] = await Promise.all([api(`/session?id=${enc(id)}`), core()]); } catch (e) {
    if (e.status !== 404) throw e;
    return { title: "Chat not found", html: `<div class="v-library"><a class="back" href="#/library">← Library</a><div class="empty"><h1>This chat isn't here yet</h1><p>It may be very new. In the Library, open Filter and press “Look for new ones”.</p></div></div>` };
  }
  const { session: s, subagents = [] } = data, messages = data.messages || [];
  let moved = !!data.moved, project = projectAt(s.project_path);
  const sub = s.kind === "subagent" || !!s.parent_id;
  const title = s.title || (sub ? "An agent's work" : "Untitled chat");
  const agent = sourceName(s.source), owner = sub ? "The agent that asked" : "You";
  // Claude Code writes some notes in the owner's name. They stay readable, but are not "you".
  const byApp = (m) => /^\s*(?:<(?:task-notification|system-reminder|local-command)|This session is being continued from a previous conversation)/.test(m.text || "");
  const mine = messages.map((m, i) => (m.role === "user" && !byApp(m) ? i : -1)).filter((i) => i >= 0);
  const at = new Map(messages.map((m, i) => [String(m.idx), i]));
  const link = (m) => `#/c/${enc(s.id)}?m=${m.idx}`;
  const mapTitle = sub ? "What it was asked" : "Your messages";
  const mapList = () => `<ol class="map-list">${mine.map((i) => `<li><a href="${esc(link(messages[i]))}" data-to="${i}">${esc(firstWords(messages[i].text) || "(empty)")}</a></li>`).join("")}</ol>`;

  const lastSaid = messages.findLastIndex((m) => m.role !== "user" && plain(m.text)), lastText = String(messages[lastSaid]?.text || "").trim();
  const outcome = !data.need && lastSaid > 0 && lastSaid === messages.length - 1 && lastText.length <= 420 && !/^\s*(?:```|~~~|\|)/m.test(lastText) ? lastSaid : -1;
  const article = (m, i) => {
    const text = String(m.text || "").trim(), app = byApp(m), user = m.role === "user" && !app, before = messages[i - 1];
    const isHit = String(m.idx) === String(hit), fold = isHit ? null : foldAt(text, app ? "app" : user ? "user" : "assistant");
    const newDay = m.ts && dayKey(m.ts) !== dayKey(before?.ts) && (before?.ts || i === 0) ? dayName(m.ts) : null;
    const same = before && before.role === m.role && byApp(before) === app && !newDay, at = same && clock(before.ts) === clock(m.ts) ? "" : stamp(m.ts);
    // What it said last is what you came for. Short enough to take in at once, it is the lit one.
    const lit = i === outcome;
    return `${newDay ? `<p class="daymark">${newDay}</p>` : ""}<article class="msg ${user ? "own" : "agent"}${same ? " same" : ""}${isHit ? " hit" : ""}" id="m${esc(m.idx)}" data-i="${i}" tabindex="0">
      <div class="said"${lit ? " data-lit" : ""}><p class="who${same && !at && !lit ? " sr" : ""}"><span>${esc(app ? "Automatic note" : user ? owner : agent)}${lit ? ", newest" : ""}</span>${at}</p><div class="body">${rich(fold ? fold.head : text, user)}</div>
        ${fold ? `<button class="unfold" type="button" data-unfold aria-expanded="false">Show all ${many(fold.lines, "line")}</button>` : ""}</div></article>`;
  };

  const about = [
    ["Messages", num(s.message_count ?? messages.length)], ["Written with", esc(agent)], sub && s.agent ? ["Kind of agent", esc(s.agent)] : null,
    s.machine ? ["Computer", `${esc(s.machine)}, a copy you can only read`] : null, s.cwd ? ["Folder", `<span class="mono">${esc(short(s.cwd))}</span>`] : null,
  ].filter(Boolean).map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join("");
  const moveHint = () => `${moved ? "You put this chat here." : "Set by the folder it ran in."}${subagents.length ? " What its agents did moves with it." : ""}`;
  const picker = () => `<option value="">${moved ? "Back to its folder's project" : "No project"}</option>${projectOptions(project?.slug)}`;
  const html = `<div class="v-library reader" data-chat>
    <header class="r-head">
      ${sub && s.parent_id ? `<a class="back" href="#/c/${enc(s.parent_id)}">← The chat that started this</a>` : `<a class="back" href="${esc(was.hash)}">← Library</a>`}
      <h1>${esc(title)}</h1>
      <p class="facts"><span data-where>${gyrus(project, { lit: true, cls: "gy-s" })}${where(project)}</span>${when(s.updated_at)}</p>
      <button class="r-out" type="button" data-out aria-expanded="false"><span></span></button>
      <button class="btn danger r-stop" type="button" data-stop hidden>Stop</button>
    </header>
    <div class="msgs">${messages.length ? `<div data-edge="up"><button class="ghost" type="button">Show earlier messages</button></div><div data-edge="down"><button class="ghost" type="button">Show later messages</button></div>` : `<p class="hint">This chat has no messages.</p>`}</div>
    <section class="r-end">
      <section class="asks sheetlet" data-ask style="--th:${threadVar(project?.category)}" hidden></section>
      <section class="asks sheetlet r-grown" data-grown aria-live="polite" hidden></section>
      <form class="asks sheetlet r-on" data-on hidden></form>
      <p class="acts r-go"><button class="btn" id="chat-go" type="button">Carry on</button>${mine.length > 1 ? `<button class="ghost" type="button" data-map>${mapTitle}</button>` : ""}</p>
      <details class="more r-about" data-keep="about"><summary>About this chat</summary><div>
        ${sub ? "" : `<div class="r-project"><label class="lab" for="chat-project">Project</label><select class="field" id="chat-project">${picker()}</select><p class="hint" id="chat-hint">${moveHint()}</p></div>`}
        <dl>${about}</dl>
        ${subagents.length ? `<h2>${many(subagents.length, "agent")} worked on this</h2><ul class="runs">${subagents.map((r) => `<li><a href="#/c/${enc(r.id)}">${esc(r.title || r.agent || "An agent's work")}</a></li>`).join("")}</ul>` : ""}
      </div></details>
    </section>
    ${messages.length ? `<div class="r-foot" data-near><button class="ghost" type="button" data-newest>Jump to the end</button></div>` : ""}
  </div>`;

  return {
    html, title,
    after(outer) {
      const root = outer.querySelector("[data-chat]"), box = root.querySelector(".msgs");
      // It is waiting for you: the same question and the same way to answer as on Home, and nothing that starts someone else.
      // The header is as tall as its words; what is scrolled to stops under it.
      const bar = root.querySelector(".r-head"); if ("ResizeObserver" in globalThis) new ResizeObserver(() => root.style.setProperty("--bar", `${bar.offsetHeight}px`)).observe(bar);
      root.querySelector("[data-out]").addEventListener("click", (e) => { const o = e.currentTarget; o.setAttribute("aria-expanded", String(o.getAttribute("aria-expanded") !== "true")); });
      const ask = root.querySelector("[data-ask]"), grew = root.querySelector("[data-grown]"), go = root.querySelector("#chat-go"), on = root.querySelector("[data-on]"); let live = null, asked = null, stops = null;
      // Who goes on from here: the newest agent whose answer was not taken back.
      const next = () => grownOf(pulse.now, s.id).find((g) => !g.undone) || null, runs = (g) => !!g && ["queued", "running"].includes(g.state);
      const WENT = { queued: "An agent goes on from here as soon as there is a free place.", running: "An agent went on from here and is at work.", done: "An agent went on from here and finished.", failed: "The agent that went on from here failed.", killed: "The agent that went on from here was stopped." };
      // How it stands, in one line under its name, and one main button that fits: Stop, the answers, or carry on.
      const state = () => {
        const g = next(), line = asked ? "It waits for your answer." : live ? `At work: ${doing(live, "working").replace(/^(Thinking) after .*/, "$1")}` : g ? WENT[g.state] || "An agent went on from here." : data.outcome || "";
        const o = root.querySelector("[data-out]"); if (o.textContent !== line) o.firstElementChild.textContent = line; o.hidden = !line;
        // Once somebody went on from here, doing it again is a second step and not the bright one.
        const again = !!wayOf(s.id)?.already || (!!g && !["failed", "killed"].includes(g.state)); go.className = again ? "ghost" : "btn"; go.textContent = again ? "Carry on again" : "Carry on";
        if (live) on.hidden = true; go.hidden = !!live || !!asked || !on.hidden; root.querySelector("[data-stop]").hidden = !stops;
      };
      // Stop stands beside its name only while something runs that Arqab can stop: this chat, or the agent that went on from it.
      const halt = root.querySelector("[data-stop]");
      const running = () => {
        const p = pulse.now, own = p?.agents?.find((a) => a.id === s.id), g = next();
        live = own && (stateOf(own) === "working" || jobsAtWork(p).some((j) => j.id === own.id)) ? own : null;
        stops = live && (live.mission || stopWay(live, linked())) ? live : !live && runs(g) ? p?.agents?.find((a) => a.mission === g.mission && a.kind !== "subagent") || { id: g.mission, mission: g.mission, title: g.title || title } : null;
        const stop = stops && stopState(stops);
        if (stop) { halt.disabled = stop.wait; if (halt.textContent !== stop.word) halt.textContent = stop.word; }
        state();
      };
      let shown = "", atEnd = false, showEnd = () => {}; // atEnd: you were brought to the end and have not moved since
      const asking = (p) => {
        const need = (p ? needsOf(p) : [data.need]).find((x) => x?.id === s.id && ["question", "reply"].includes(x.kind)), told = !need && p && toldOf(p, s.id), h = need ? `<h2>It asks you</h2>${askHtml(need)}` : told && !told.next ? toldCard(told) : "";
        // Everything that grew from this chat stays here for good, under what it said itself.
        const g = grownHtml(grownOf(p, s.id)); if (grew.innerHTML && !g ? true : grew._html !== g) { const open = grew.querySelector("details")?.open; grew._html = g; grew.innerHTML = g; if (open) { const d = grew.querySelector("details"); if (d) d.open = true; } grew.hidden = !g; if (atEnd) showEnd(); }
        ask.hidden = !h; asked = need || null; running();
        if (h !== shown) { shown = h; ask.innerHTML = h; if (need) ask.querySelector("a.ghost")?.remove(); fillDrafts(ask); if (atEnd) showEnd(); }
      };
      if (!pulse.now) asking(null); pulse.on(asking, root); wireNeeds(root.querySelector(".r-end")); whileOn(root, document, "arqab:needs", () => asking(pulse.now));
      pulse.on(running, root); watch(running, root); running();
      halt.addEventListener("click", () => stops && stopIt(stops));
      // Carrying on: an agent that knows this whole chat. Where none can (another program, its folder gone) it says why and offers a new one.
      const goal = () => { const last = mine.length ? cut(plain(messages[mine.at(-1)].text), 300) : ""; return `#/agents/new?goal=${enc(`Continue the chat “${title}”.${last ? ` The last thing asked was: “${last}”` : ""} Chat id: ${s.id}.${s.cwd ? ` It ran in ${s.cwd}.` : ""}`)}&project=${enc(project?.slug || "")}`; };
      const drawOn = () => {
        const w = wayOf(s.id), words = on.querySelector("textarea")?.value || "", held = on.contains(document.activeElement);
        const h = !w || w.asking && w.can == null ? `<p class="need-at">Looking whether an agent can go on from here…</p>` : w.can === false ? `<h2>Nobody can carry on from here</h2><p>${esc(w.why)}</p><p class="acts"><a class="btn" href="${esc(goal())}">Start a new agent</a><button class="ghost" type="button" data-off>Close</button></p>`
          : `<h2>${w.already ? "Carry on a second time?" : "Carry on"}</h2>${wayHtml(s.id, w)}<label class="lab need-l">What should it do next?<textarea class="field" rows="2" maxlength="3000"></textarea></label><p class="acts"><button class="btn" type="submit">${w.already ? "Start a second one" : w.busy ? "Start anyway" : "Start"}</button><button class="ghost" type="button" data-off>Close</button></p>`;
        if (on._html === h) return;
        on._html = h; on.innerHTML = h; const t = on.querySelector("textarea"); if (t) { t.value = words; if (held || !words) t.focus({ preventScroll: true }); }
        on.scrollIntoView({ block: "nearest", behavior: "instant" });
      };
      go.addEventListener("click", () => { on.hidden = false; drawOn(); state(); on.scrollIntoView({ block: "nearest", behavior: "instant" }); });
      whileOn(root, document, "arqab:needs", () => { if (!on.hidden) drawOn(); });
      on.addEventListener("click", (e) => { if (e.target.closest("[data-off]")) { on.hidden = true; state(); go.focus({ preventScroll: true }); } });
      on.addEventListener("submit", async (e) => {
        e.preventDefault();
        const t = on.querySelector("textarea"), b = on.querySelector("[type=submit]"), text = t.value.trim();
        if (!text) return t.focus();
        b.disabled = true;
        try {
          const w = wayOf(s.id);
          await press("/swarm/carry", { id: s.id, title, text, project: project?.slug || null, anyway: !!w?.busy, again: !!w?.already, mode: mayOf(s.id, w?.change) }, { what: `Carry on with “${title}”` });
          // The chat remembers it: what stands here now is what stands here tomorrow.
          setWay(s.id, await api(`/swarm/carry?id=${enc(s.id)}`)); on._html = ""; on.innerHTML = ""; on.hidden = true; asking(pulse.now); grew.scrollIntoView({ block: "nearest", behavior: "instant" });
        } catch (x) { b.disabled = false; stale(s.id); toast(`Nothing was started. ${x.message}`, { error: true, ms: 9000 }); }
      });
      const tint = () => { root.style.setProperty("--th", project ? threadVar(project.category) : "var(--line-2)"); root.querySelector("[data-where]").innerHTML = gyrus(project, { lit: true, cls: "gy-s" }) + where(project); };
      tint();

      // ---------- moving it to another project ----------
      const select = root.querySelector("#chat-project");
      if (select) select.value = project?.slug || "";
      const settle = (r, slug) => {
        moved = r.moved ?? !!slug;
        if (r.session) s.project_path = r.session.project_path;
        project = projectAt(s.project_path);
        if (!root.isConnected) return changed();
        select.innerHTML = picker();
        select.value = project?.slug || "";
        root.querySelector("#chat-hint").textContent = moveHint();
        tint();
      };
      const send = async (slug) => { const r = await post("/chat", { id: s.id, slug }); await core(true); settle(r, slug); };
      select?.addEventListener("change", async () => {
        const slug = select.value || null, was = moved ? project?.slug || null : null;
        select.disabled = true;
        try {
          await send(slug);
          toast(slug ? `Chat moved to ${project?.name || slug}.` : `Chat went back to ${project ? project.name : "its folder, which has no project"}.`, {
            action: "Undo", onAction: () => send(was).catch((e) => toast(e.message, { error: true })),
          });
        } catch (e) {
          select.value = project?.slug || "";
          toast(e.offline ? e.message : `Couldn't move the chat: ${e.message}`, { error: true });
        } finally { select.disabled = false; }
      });
      if (!messages.length) { reader = null; return; }

      // ---------- drawing the messages a stretch at a time ----------
      const up = box.querySelector('[data-edge="up"]'), down = box.querySelector('[data-edge="down"]'), drawn = box.getElementsByClassName("msg");
      let lo = 0, hi = 0;
      const light = () => { const el = box.querySelector("[data-lit]:not(.cell)"); if (el) tissue(el, { area: project?.category || "none", seed: s.id }); };
      const stretch = (a, b) => messages.slice(a, b).map((m, k) => article(m, a + k)).join("");
      const edges = () => { up.hidden = lo === 0; down.hidden = hi === messages.length; };
      function later(count = STEP) {
        const to = Math.min(messages.length, hi + count);
        down.insertAdjacentHTML("beforebegin", stretch(hi, to));
        hi = to; light();
        edges();
      }
      // Drawing above keeps what is on screen exactly where it is (the box has scroll anchoring off, so this is the only correction).
      function earlier(count = STEP) {
        const first = Math.max(0, lo - count), mark = drawn[0], y = mark.getBoundingClientRect().top;
        up.insertAdjacentHTML("afterend", stretch(first, lo));
        lo = first; light();
        edges();
        scrollBy({ top: mark.getBoundingClientRect().top - y, behavior: "instant" });
      }
      function startAt(i) {
        for (let el = up.nextElementSibling; el !== down; el = up.nextElementSibling) el.remove();
        lo = hi = Math.max(0, i - 6);
        later();
      }
      const byIndex = (i) => box.querySelector(`.msg[data-i="${i}"]`);
      function goTo(i, focus) {
        if (i < lo - 3 * STEP || i >= hi + 3 * STEP) startAt(i);
        else if (i < lo) earlier(lo - i + 6);
        else if (i >= hi) later(i - hi + STEP);
        const el = byIndex(i);
        el.scrollIntoView({ block: "start", behavior: "instant" });
        if (focus) el.focus({ preventScroll: true });
        pinned = i;
        track();
        return el;
      }
      const watcher = new IntersectionObserver((seen) => {
        if (!root.isConnected) return watcher.disconnect();
        for (const e of seen) {
          if (!e.isIntersecting) continue;
          if (e.target === up && lo > 0) earlier();
          if (e.target === down && hi < messages.length) later();
          // Watch it afresh: if the edge is still near, that reports again.
          watcher.unobserve(e.target);
          watcher.observe(e.target);
        }
      }, { rootMargin: "1400px 0px" });

      // ---------- where the reader is ----------
      const foot = root.querySelector(".r-foot"), tail = root.querySelector(".r-end");
      let cur = -1, queued = false, pinned = null;
      // At the very bottom the last messages can't reach the top, so the one jumped to counts instead.
      const line = () => root.querySelector(".r-head").getBoundingClientRect().bottom + 24; // the message under the bar with the title
      function topIndex() {
        const bottom = hi === messages.length && scrollY + innerHeight >= document.documentElement.scrollHeight - 4;
        if (!bottom) pinned = null;
        else if (pinned != null) return pinned;
        else if (scrollY > 4) return messages.length - 1;
        let a = 0, b = drawn.length - 1;
        while (a < b) { const mid = (a + b + 1) >> 1; if (drawn[mid].getBoundingClientRect().top <= line()) a = mid; else b = mid - 1; }
        return +drawn[a].dataset.i;
      }
      // The owner's message that `i` answers: the last one at or before it.
      const askOf = (i) => { let a = 0, b = mine.length - 1, r = -1; while (a <= b) { const mid = (a + b) >> 1; if (mine[mid] <= i) { r = mid; a = mid + 1; } else b = mid - 1; } return r; };
      function track() {
        queued = false;
        const i = topIndex(), ask = askOf(i);
        cur = ask;
        foot.toggleAttribute("data-near", hi === messages.length && tail.getBoundingClientRect().top < innerHeight * 1.5);
        const el = byIndex(i); if (el) spot = { id: s.id, lo, hi, idx: messages[i].idx, top: el.getBoundingClientRect().top };
      }
      whileOn(root, window, "scroll", () => { if (!queued) { queued = true; requestAnimationFrame(() => (root.isConnected ? track() : null)); } }, { passive: true });

      const jump = (i) => { goTo(i, true); setHash(link(messages[i])); hit = String(messages[i].idx); reader.hit = hit; };
      root.addEventListener("click", (e) => {
        if (e.ctrlKey || e.metaKey || e.shiftKey) return;
        const edge = e.target.closest("[data-edge] button"), fold = e.target.closest("[data-unfold]"), keep = e.target.closest("[data-remember]");
        if (edge) (edge.parentElement === up ? earlier : later)();
        else if (fold) {
          const el = fold.closest(".msg"), m = messages[+el.dataset.i], app = byApp(m), user = m.role === "user" && !app, text = String(m.text || "").trim(), open = fold.getAttribute("aria-expanded") === "true", f = foldAt(text, app ? "app" : user ? "user" : "assistant");
          el.querySelector(".body").innerHTML = rich(open ? f.head : text, user);
          fold.setAttribute("aria-expanded", String(!open));
          fold.textContent = open ? `Show all ${many(f.lines, "line")}` : "Fold it again";
          if (open) el.scrollIntoView({ block: "nearest", behavior: "instant" });
        } else if (keep) rememberSheet(s, title, project, messages[+keep.closest(".msg").dataset.i], keep.closest(".msg"));
        else if (e.target.closest("[data-newest]")) { startAt(messages.length - 1); showEnd(); byIndex(messages.length - 1).focus({ preventScroll: true }); }
        else if (e.target.closest("[data-map]")) {
          let pick = null;
          const d = openSheet({ title: mapTitle, body: `<div class="v-library map-sheet">${mapList()}</div>`, foot: `<button class="ghost" type="button" data-end="first">The first message</button><button class="ghost" type="button" data-end="last">The newest</button>`,
            // Closing steps back in history, and the browser then puts the old scroll place back; jump after that.
            onClose: () => { if (pick != null) setTimeout(() => { if (root.isConnected) jump(pick); }, 80); } });
          const now = d.querySelectorAll("[data-to]")[cur];
          now?.setAttribute("aria-current", "true");
          now?.scrollIntoView({ block: "center" });
          d.querySelector("form").addEventListener("click", (ev) => {
            const a = ev.target.closest("[data-to]"), b = ev.target.closest("[data-end]");
            if (!a && !b) return;
            ev.preventDefault();
            pick = a ? +a.dataset.to : b.dataset.end === "first" ? 0 : messages.length - 1;
            closeSheet();
          });
        }
      });
      // One "Remember this" for the whole chat. It stands at the message you point at, tap or reach with the keys.
      const keep = Object.assign(document.createElement("button"), { type: "button", className: "keep", textContent: "Remember this" });
      keep.dataset.remember = "";
      const offer = (e) => { const m = e.target.closest?.(".msg"); if (m && keep.parentElement !== m && !(e.type === "pointerover" && e.pointerType !== "mouse")) m.append(keep); };
      for (const type of ["pointerover", "focusin", "click"]) box.addEventListener(type, offer);
      // Pressing Remember must not drop the words the owner has selected.
      box.addEventListener("mousedown", (e) => { if (e.target.closest("[data-remember]")) e.preventDefault(); });
      // J and K step through the owner's own messages.
      whileOn(root, document, "keydown", (e) => {
        const k = e.key.toLowerCase();
        if ((k !== "j" && k !== "k") || e.ctrlKey || e.metaKey || e.altKey || typing(e.target) || document.querySelector("dialog[open]")) return;
        const i = topIndex(), ask = askOf(i), to = k === "j" ? mine[ask + 1] : mine[ask] < i ? mine[ask] : mine[ask - 1];
        if (to != null) { e.preventDefault(); jump(to); }
      });

      // The end of the chat: its last message with what you can do next. One that is longer than the screen shows its first line.
      showEnd = () => {
        const head = root.querySelector(".r-head").getBoundingClientRect().bottom, last = byIndex(Math.max(0, lastSaid)) || drawn[drawn.length - 1], top = last.getBoundingClientRect().top;
        const under = document.querySelector(".jarvis")?.getBoundingClientRect().top || innerHeight - 110, low = (ask.hidden ? root.querySelector(".r-go") : ask).getBoundingClientRect().bottom + 16;
        scrollBy({ top: ask.hidden ? Math.min(low - under, top - head - 16) : low - under, behavior: "instant" });
        atEnd = true;
        track();
      };
      for (const type of ["wheel", "touchmove", "pointerdown", "keydown"]) whileOn(root, window, type, () => { atEnd = false; }, { passive: true });

      reader = { id, hit: hit || "", root, where: () => { const i = topIndex(), el = byIndex(i); return { idx: messages[i].idx, top: el.getBoundingClientRect().top }; } };
      const back = held && at.get(String(held.idx)), target = hit ? at.get(String(hit)) : undefined, left = !held && spot?.id === s.id && spot.to && spot.to === from && !from.startsWith("#/library") && at.has(String(spot.idx)) ? spot : null;
      // The router scrolls to the top once a new page stands; the next frame comes after that and before anything is shown.
      const settled = (fn) => { fn(); requestAnimationFrame(() => { if (!root.isConnected) return; fn(); requestAnimationFrame(() => document.documentElement.removeAttribute("data-away")); }); };
      if (back !== null && back !== undefined) {
        startAt(back);
        scrollBy({ top: byIndex(back).getBoundingClientRect().top - held.top, behavior: "instant" });
      } else if (left) {
        const put = () => scrollBy({ top: byIndex(at.get(String(left.idx))).getBoundingClientRect().top - left.top, behavior: "instant" });
        startAt(left.lo + 6); if (hi < left.hi) later(left.hi - hi);
        settled(put);
      } else if (target !== undefined) {
        startAt(target);
        const el = goTo(target);
        if (came && came.id === s.id && String(came.idx) === String(hit)) markWords(el.querySelector(".body"), came.words)?.scrollIntoView({ block: "center", behavior: "instant" });
      } else { startAt(messages.length - 1); settled(() => showEnd()); }
      track();
      watcher.observe(up);
      watcher.observe(down);
    },
  };
}

const NOTE_KINDS = [["fact", "A fact"], ["decision", "A decision"], ["idea", "An idea"], ["lesson", "A lesson"], ["question", "An open question"], ["goal", "A goal"]];
function rememberSheet(s, title, project, m, el) {
  const sel = getSelection(), part = sel && !sel.isCollapsed && el.contains(sel.anchorNode) && el.contains(sel.focusNode) ? String(sel).trim() : "";
  const text = part || String(m.text || "").trim(), href = `#/c/${enc(s.id)}?m=${m.idx}`;
  const d = openSheet({
    title: "Remember this",
    body: `<label class="lab">Title<input class="field" name="title" maxlength="200" required autocomplete="off" value="${esc(firstSentence(text))}"></label>
      <label class="lab">What it is<select class="field" name="kind">${NOTE_KINDS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}</select></label>
      <label class="lab">Project<select class="field" name="project"><option value="">The whole company</option>${projectOptions(project?.slug)}</select></label>
      <label class="lab">What to keep<textarea class="field" name="body" rows="12">${esc(text)}</textarea></label>
      <p class="hint">Kept with a link back to this message in “${esc(title)}”.</p><p class="error" role="alert" data-err hidden></p>`,
    foot: `<button class="ghost" type="button" data-close>Cancel</button><button class="btn" type="submit">Remember</button>`,
  });
  const form = d.querySelector("form"), field = form.elements.title, err = form.querySelector("[data-err]"), go = form.querySelector("[type=submit]");
  form.elements.project.value = project?.slug || "";
  field.focus();
  field.select();
  const bad = (t) => { err.textContent = t; err.hidden = false; };
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = field.value.trim();
    if (!name) { bad("Give it a title."); field.focus(); return; }
    go.disabled = true;
    err.hidden = true;
    try {
      // The contract has no `source` on writes, so the link travels in the body; `source` is there for a server that takes it.
      await post("/brain/memory", {
        kind: form.elements.kind.value, title: name, body: `${form.elements.body.value.trim()}\n\nFrom the chat “${title}”: ${href}`.trim(),
        project: form.elements.project.value || null, tags: [], pinned: false, source: { type: "chat", title, href },
      });
      if (form.isConnected) closeSheet();
      toast("Remembered.", { action: "Open brain", onAction: () => { location.hash = "#/brain"; } });
      document.dispatchEvent(new Event("arqab:memory"));
    } catch (e2) {
      go.disabled = false;
      bad(e2.status === 404 || e2.status === 405 ? "The brain can't take memories yet. Nothing was saved." : e2.message);
    }
  });
}

// ---------- weekly review ----------
const NOW_IDLE = 7, NEXT_IDLE = 14;
const OUTLINE = "## What moved\n\n\n## By project\n\n\n## Stuck or dropped\n\n\n## Next week\n\n";
// A review being written survives redraws and reloads until it is saved or thrown away.
const draftKey = (week) => `arqab_review_${week}`;
const draft = {
  get: (w) => { try { return sessionStorage.getItem(draftKey(w)); } catch { return null; } },
  set: (w, t) => { try { if (t == null) sessionStorage.removeItem(draftKey(w)); else sessionStorage.setItem(draftKey(w), t); } catch { /* private mode */ } },
};

async function promptSheet(week) {
  let p;
  try { p = await api(`/review/prompt?week=${week}`); } catch (e) { return toast(e.offline ? e.message : "Couldn't get the week ready.", { error: true }); }
  const d = openSheet({
    title: "Have an agent write it",
    body: `<p>An agent reads every chat and project of the week and writes it up. It shows here when it is done.</p><details class="more lib-ask"><summary>What the agent is told</summary><pre class="lib-prompt" tabindex="0">${esc(p.prompt)}</pre></details>`,
    foot: `<button class="ghost" type="button" data-copy="${esc(p.prompt)}">Copy the instructions</button><button class="btn" type="submit">Start an agent</button>`,
    onClose: () => { if (go) location.hash = `#/agents/new?goal=${enc(p.prompt)}&project=`; },
  });
  let go = false;
  d.querySelector("form").addEventListener("submit", (e) => { e.preventDefault(); go = true; closeSheet(); });
}

export async function review(weekId) {
  const cur = weekOf(), w = weekId ? weekFromId(weekId) : cur, isCur = w.id === cur.id;
  const [, written, list] = await Promise.all([core(), api(`/review?week=${w.id}`).catch((e) => (e.status === 404 ? null : Promise.reject(e))), soft(api("/reviews"), [])]);
  const all = store.projects.filter((p) => !p.hidden), from = w.from / 1000;
  const last = new Date(w.to - 432e5), prev = weekOf(new Date(w.from - 432e5)), next = weekOf(new Date(+w.to + 432e5));
  const recent = (a, b) => (b.active_at || 0) - (a.active_at || 0);
  const touched = isCur ? all.filter((p) => p.active_at >= from).sort(recent) : [];
  const stalled = isCur ? all.filter((p) => p.active_at && ((p.status === "now" && daysSince(p.active_at) >= NOW_IDLE) || (p.status === "next" && daysSince(p.active_at) >= NEXT_IDLE))).sort(recent) : [];
  const loose = isCur ? all.filter((p) => p.dirty && p.active_at < from).sort((a, b) => b.dirty - a.dirty) : [];

  const name = (p) => `<a class="p-name" href="#/p/${enc(p.slug)}">${thread(p)} ${esc(p.name)}</a>`;
  const row2 = (p, facts, acts = "") => `<li data-slug="${esc(p.slug)}">${name(p)}<p class="facts">${facts}</p>${acts ? `<div class="acts">${acts}</div>` : ""}</li>`;
  const off = (p) => !["now", "done"].includes(pile(p));
  const touchedRow = (p) => row2(p, `${when(p.active_at)}${p.dirty ? `<span>${many(p.dirty, "unfinished change")}</span>` : ""}${off(p) ? `<span>${p.status ? `It is in ${p.status === "next" ? "Next" : "Parked"}` : "It has no status"}, but you worked on it</span>` : statusTag(p)}`, off(p) ? moveBtn(p) : "");
  const stalledRow = (p) => row2(p, `<span>Quiet for ${n(daysSince(p.active_at), "day")}</span>${p.dirty ? `<span>${many(p.dirty, "unfinished change")}</span>` : ""}`, `<button class="chip" type="button" data-park="${esc(p.slug)}">Park it</button>${moveBtn(p)}`);
  const part = (h, rows, note = "") => (rows.length ? `<details class="more" data-keep="${h}"><summary>${h} <span class="num">${rows.length}</span></summary>${note}<ul>${paged(rows, 6)}</ul></details>` : "");

  const span = `${day(w.from)} to ${day(last)}`, shelf = list.map((r) => r.week).filter(Boolean).sort().reverse();
  const canWrite = +w.from <= Date.now();
  const col = written
    ? `<div class="col">${md(written.markdown)}</div><p class="r-by"><span class="hint">${written.meta?.refreshed ? `Written ${day(written.meta.refreshed)}.` : ""}</span><button class="ghost" type="button" data-write>Edit</button><button class="ghost" type="button" data-prompt>Have an agent rewrite it</button></p>`
    : `<div class="col none"><h3>${isCur ? "This week isn't written up yet" : "Nobody wrote this week up"}</h3><p>${canWrite ? "An agent can read the week's chats and write it for you." : "It hasn't happened yet."}</p></div>${canWrite ? `<p class="r-by"><button class="btn" type="button" data-prompt>Have an agent write it</button><button class="ghost" type="button" data-write>Write it yourself</button></p>` : ""}`;
  const year = w.from.getFullYear() === cur.from.getFullYear() ? "" : ` ${last.getFullYear()}`;
  const html = `<div class="v-library week">
      <a class="back" href="#/library?in=files">← Library</a>
      <header class="w-head"><h1>${isCur ? "This week" : `Week ${w.week}`}</h1><p class="hint">${span}${year}</p>
        <nav class="w-nav" aria-label="Weeks"><a class="ghost" href="#/library/review?week=${prev.id}">Week before</a>${isCur ? "" : `<a class="ghost" href="${next.id === cur.id ? "#/library/review" : `#/library/review?week=${next.id}`}">Week after</a>${next.id === cur.id ? "" : `<a class="ghost" href="#/library/review">This week</a>`}`}</nav></header>
      <div class="w-text">${col}</div>
      <div class="w-side">
        ${isCur ? `${part("Worked on", touched.map(touchedRow))}
          ${part("Gone quiet", stalled.map(stalledRow))}
          ${part("Unfinished changes", loose.map((p) => row2(p, `<span>${many(p.dirty, "changed file")}</span>${when(p.active_at)}`)), `<p class="hint">Changed files in projects you didn't touch this week.</p>`)}` : ""}
        ${part("Written weeks", shelf.map((id) => { const k = weekFromId(id); return `<li><a href="#/library/review?week=${esc(id)}"${id === w.id ? ' aria-current="page"' : ""}>Week ${k.week} <span class="dim">${day(k.from)}${k.from.getFullYear() === cur.from.getFullYear() ? "" : ` ${k.from.getFullYear()}`}</span></a></li>`; }))}
      </div>
    </div>`;
  return {
    title: `Week ${w.week}`, html,
    after(outer) {
      const root = outer.querySelector(".v-library"), text = root.querySelector(".w-text"), before = text.innerHTML;
      function write(start, focus) {
        text.innerHTML = `<form class="w-form"><label class="lab" for="w-md">Week ${w.week}, in your words</label><textarea class="field" id="w-md" spellcheck="true">${esc(start)}</textarea><p class="hint">Lines that start with ## are headings.</p><p class="error" role="alert" data-err hidden></p><div class="acts"><button class="btn" type="submit">Save review</button><button class="ghost" type="button" data-cancel>${written ? "Keep the old one" : "Throw it away"}</button></div></form>`;
        const form = text.querySelector("form"), area = form.querySelector("textarea"), err = form.querySelector("[data-err]"), go = form.querySelector("[type=submit]");
        if (focus) area.focus();
        area.addEventListener("input", () => draft.set(w.id, area.value));
        form.querySelector("[data-cancel]").addEventListener("click", async () => {
          if (area.value.trim() !== (written?.markdown || OUTLINE).trim() && !(await confirmDialog({ title: "Throw away what you wrote?", text: "It isn't saved anywhere else.", yes: "Throw it away", danger: true }))) return;
          draft.set(w.id, null);
          text.innerHTML = before;
          text.querySelector("[data-write]")?.focus();
        });
        form.addEventListener("submit", async (e) => {
          e.preventDefault();
          const markdown = area.value.trim();
          if (!markdown || markdown === OUTLINE.trim()) { err.textContent = "There is nothing to save yet."; err.hidden = false; area.focus(); return; }
          go.disabled = true;
          try { await post("/review", { week: w.id, markdown }); draft.set(w.id, null); toast("Review saved."); if (root.isConnected) changed(); } catch (e2) { go.disabled = false; err.textContent = e2.message; err.hidden = false; }
        });
      }
      text.addEventListener("click", (e) => {
        if (e.target.closest("[data-prompt]")) promptSheet(w.id);
        else if (e.target.closest("[data-write]")) write(written?.markdown || OUTLINE, true);
      });
      const kept = draft.get(w.id);
      if (kept != null) write(kept, false);
    },
  };
}
