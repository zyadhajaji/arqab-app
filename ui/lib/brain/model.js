// Turns what the server knows into things that can hang on the wall. No page access, so node can test it.
export const KIND = { decision: "Decision", idea: "Idea", fact: "Fact", lesson: "Lesson", question: "Question", goal: "Goal" };
export const KINDS = Object.keys(KIND);
export const pid = (slug) => `p:${slug}`;
export const mid = (id) => `m:${id}`;
const DAY = 86400;
const plural = (c, w) => `${c} ${w}${c === 1 ? "" : "s"}`;
export const areaOf = (cat) => (cat || "").split("/")[0] || "none";

export function since(at, now) {
  if (!at) return "not seen";
  const d = Math.floor((now - at) / DAY);
  return d < 1 ? "today" : d === 1 ? "yesterday" : `${d}d ago`;
}
// The slug a graph node stands for, whichever way it is written.
export function slugOf(node) {
  const m = /^#\/p\/([^/?]+)/.exec(node.href || "");
  return m ? decodeURIComponent(m[1]) : node.type === "project" ? node.project || String(node.id).replace(/^\w+:/, "") : null;
}
export const memoryIdOf = (href) => new URLSearchParams(/^#\/brain\?(.*)$/.exec(href || "")?.[1] || "").get("m");

const NEAR_MOST = 24, RECENT = 7 * DAY;
// Notes shown before zooming in: pinned ones, then decisions, then this week's, up to a wall's worth.
export function nearNotes(memories, now) {
  const rank = (m) => (m.pinned ? 0 : m.kind === "decision" ? 1 : now - (m.updated || m.created || 0) < RECENT ? 2 : 9);
  return new Set(memories.filter((m) => rank(m) < 9).sort((a, b) => rank(a) - rank(b) || (b.updated || b.created || 0) - (a.updated || a.created || 0) || (a.id < b.id ? -1 : 1)).slice(0, NEAR_MOST).map((m) => m.id));
}

export function buildItems({ projects, memories, graph, now, statusLabel }) {
  const items = new Map(), hang = { projects: [], memories: [] };
  const weights = new Map(), byNode = new Map();
  for (const n of graph?.nodes || []) {
    if (n.type === "project") { const s = slugOf(n); byNode.set(n.id, pid(s)); if (Number.isFinite(n.weight)) weights.set(s, n.weight); }
    if (n.type === "memory") byNode.set(n.id, mid(memoryIdOf(n.href) || String(n.id).replace(/^\w+:/, "")));
  }
  const seen = projects.filter((p) => !p.hidden);
  const known = seen.length > 0 && seen.every((p) => weights.has(p.slug)); // never mix two scales
  for (const p of seen) {
    const status = p.status || "parked", at = p.active_at || null, chats = p.chats || 0;
    const weight = known ? weights.get(p.slug) : Math.log2(2 + chats) + (status === "now" ? 3 : status === "next" ? 1.2 : 0) + (at && now - at < 2 * DAY ? 2 : at && now - at < 14 * DAY ? 1 : 0) + (p.pinned ? 2 : 0);
    const word = p.status ? statusLabel[p.status] : "No status";
    const it = { id: pid(p.slug), type: "project", slug: p.slug, label: p.name, cat: p.category, chats, at, p,
      word: p.status ? word : "", meta: [p.status ? word : "", chats ? plural(chats, "chat") : at ? since(at, now) : p.status ? "" : "No chats"].filter(Boolean).join(", "),
      say: `Project ${p.name}. ${word}. ${plural(chats, "chat")}. ${at ? `Last work ${since(at, now)}` : "No work seen yet"}.` };
    items.set(it.id, it);
    hang.projects.push({ id: it.id, label: p.name, area: areaOf(p.category), weight, chats, at, done: status === "done", status });
  }
  const near = nearNotes(memories, now);
  for (const m of memories) { const it = noteItem(m, items, now); items.set(it.id, it); hang.memories.push(hangNote(m, it, near.has(m.id))); }
  const mentions = (graph?.threads || []).filter((t) => t.kind === "mentions").map((t) => ({ a: byNode.get(t.a), b: byNode.get(t.b), w: t.w })).filter((t) => t.a && t.b);
  return { items, hang, mentions };
}
export function noteItem(m, items, now) {
  const p = m.project ? items.get(pid(m.project)) : null, at = m.updated || m.created || null;
  return { id: mid(m.id), type: "memory", label: m.title || (m.body || "").split("\n")[0] || "Untitled", cat: p?.cat ?? null, kind: m.kind, at, m, look: `k-${KIND[m.kind] ? m.kind : "fact"}`,
    meta: `${KIND[m.kind] || "Note"}${at ? `, ${since(at, now).replace(" ago", "")}` : ""}`, say: `${KIND[m.kind] || "Note"}: ${m.title || ""}${p ? `. About ${p.label}` : ""}.` };
}
// What stands under each line of a list so that no two read the same: what is known of it, its day, and the time only where
// the day is not enough. rows: [{ label, facts: [..], at }], at in seconds.
export function tellApart(rows) {
  const on = (at, o) => (at ? new Date(at * 1000).toLocaleString("en-GB", o) : ""), said = rows.map((r) => [...r.facts, on(r.at, { day: "numeric", month: "short" })].filter(Boolean).join(", "));
  const key = (i) => `${rows[i].label.trim().toLowerCase()} ${said[i]}`, seen = new Map(); rows.forEach((_, i) => seen.set(key(i), (seen.get(key(i)) || 0) + 1));
  return said.map((t, i) => (seen.get(key(i)) > 1 ? `${t}, ${on(rows[i].at, { hour: "2-digit", minute: "2-digit" })}` : t));
}
// A note: its kind, its project and its day.
export const notesSaid = (list, items) => tellApart(list.map((it) => ({ label: it.label, facts: [KIND[it.kind] || "Note", it.m.project && (items.get(pid(it.m.project))?.label || it.m.project)], at: it.at })));
// Chats that were found, as lines. The same job done several times in one project is one line: the newest, and how often.
// rows: [{ id, title, project, at, href }]
export function chatLines(rows) {
  const by = new Map();
  for (const r of rows) { const k = `${r.title.trim().toLowerCase()} ${r.project}`, o = by.get(k); if (!o) by.set(k, { ...r, times: 1 }); else { o.times++; if ((r.at || 0) > (o.at || 0)) Object.assign(o, r); } }
  const list = [...by.values()], said = tellApart(list.map((r) => ({ label: r.title, facts: [r.project], at: r.at })));
  return list.map((r, i) => ({ ...r, meta: `${said[i]}${r.times > 1 ? `, ${r.times} times` : ""}` }));
}
// How well a thing answers the words you typed: its name, how it begins, a word that begins so, any part, or only its text.
export function closeness(label, words) {
  const l = label.toLowerCase(), w = words.trim().toLowerCase();
  return l === w ? 0 : l.startsWith(w) ? 1 : l.split(/[^\p{L}\p{N}]+/u).some((x) => x.startsWith(w)) ? 2 : l.includes(w) ? 3 : 4;
}

// ---------- what the brain learned since you last looked ----------
const WEEK = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
export function sinceWords(since, now) {
  const a = new Date(since * 1000), b = new Date(now * 1000), gone = Math.round((new Date(b.getFullYear(), b.getMonth(), b.getDate()) - new Date(a.getFullYear(), a.getMonth(), a.getDate())) / 864e5);
  return gone <= 0 ? a.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) : gone === 1 ? "yesterday" : gone < 7 ? WEEK[a.getDay()] : a.toLocaleDateString("en-GB", { day: "numeric", month: "short" });
}
// The Mind's one line. With news it says how many; without any it says so, and names the last thing it learned.
export function newsLine(count, since, now, last) {
  const when = sinceWords(since, now);
  if (count) return { text: `${count} new since ${when}`, last: null };
  return { text: `Nothing new since ${when}.`, last: last ? { id: last.id, text: last.label, when: sinceWords(last.at, now) } : null };
}
// The notes to light: those the server calls new, or, from a server that cannot say, those written since yesterday.
export const newsOf = (news, memories, now) => (news ? { since: news.since, ids: new Set(news.ids) } : { since: now - DAY, ids: new Set(memories.filter((m) => m.created && m.created >= now - DAY).map((m) => m.id)) });

export const hangNote = (m, it, near) => ({ id: it.id, label: it.label, kind: m.kind, area: areaOf(it.cat), project: m.project ? pid(m.project) : null, at: it.at, created: m.created, pinned: m.pinned, near });
// How a project's paper is printed. Now: black. Heavy and worked on lately: its area's colour. Otherwise white.
export const look = (clip) => (clip.ref.status === "now" ? "inked" : clip.tier < 2 && clip.fresh < 2 ? "tinted" : "plain");

// The one cell that stands for an area's smallest projects.
export const stackItem = (clip, items) => ({ id: clip.id, type: "stack", label: clip.ref.label, cat: clip.ref.area === null ? null : clip.area, at: null, look: "plain", meta: clip.ref.area === null ? "tap to see them" : "quiet for now", own: clip.ref.stack,
  say: `${clip.ref.stack.length} more quiet for now: ${clip.ref.stack.map((id) => items.get(id)?.label).join(", ")}.` });

// Which things pass the filters. null = no filter at all.
export function passing({ items, area, kind, words, hits }) {
  if (!area && !kind && !words) return null;
  const low = words.toLowerCase(), out = new Set();
  for (const it of items.values()) {
    if (it.type === "stack") continue;
    if (area && areaOf(it.cat) !== area) continue;
    if (kind && (kind === "project" ? it.type !== "project" : it.kind !== kind)) continue;
    if (words && !hits.has(it.id) && !it.label.toLowerCase().includes(low)) continue;
    out.add(it.id);
  }
  return out;
}
// /brain/ask answers sorted into cells on the wall and answers that live elsewhere (chats, money).
export function readAsk(r, items) {
  const hits = new Set();
  let elsewhere = 0;
  for (const a of r.answers || []) {
    const m = memoryIdOf(a.href), s = /^#\/p\/([^/?]+)/.exec(a.href || "")?.[1], id = m ? mid(m) : s ? pid(decodeURIComponent(s)) : null;
    if (id && items.has(id)) hits.add(id); else elsewhere++;
  }
  for (const p of r.projects || []) if (items.has(pid(p.slug))) hits.add(pid(p.slug));
  return { hits, elsewhere };
}
// How busy each project's thread is, from the live snapshot. rate 1 = about one bead a second.
// `jobs` comes from jobsAtWork (lib/agents/model.js), counted as in the header: a helper adds to the pace, never to the number.
export function working(jobs) {
  const out = new Map();
  for (const j of jobs) {
    if (!j.project) continue;
    const o = out.get(pid(j.project)) || { n: 0, speed: 0 };
    o.n++; o.speed += j.speed;
    out.set(pid(j.project), o);
  }
  for (const o of out.values()) o.rate = Math.max(0.5, Math.min(5, o.speed / 500));
  return out;
}
// What you typed, as a title and the rest.
export function splitText(text) {
  const t = text.trim(), nl = t.indexOf("\n"), first = (nl < 0 ? t : t.slice(0, nl)).trim();
  if (first.length <= 120) return { title: first, body: nl < 0 ? "" : t.slice(nl + 1).trim() };
  const cut = first.slice(0, 110);
  return { title: `${cut.slice(0, Math.max(60, cut.lastIndexOf(" ")))}…`, body: t };
}
