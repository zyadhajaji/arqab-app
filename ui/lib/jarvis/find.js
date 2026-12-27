// The one box finds as you type: screens, projects, chats and skills from what the page already holds, then what the
// notes and chats say, from the server. The first line is what Enter does. Nothing here changes anything by itself,
// except "Remember this", which says so and can be undone.
import { api, core, post, store } from "../api.js";
import { planPages } from "../plan.js";
import { chatName, places } from "../brain/sense.js";
import { ago, enc, esc } from "../util.js";
import { toast } from "../ui.js";

const KIND = { memory: "Note", decision: "Decision", brief: "Project page", chat: "Chat", money: "Money", plan: "Plan" };
const marked = (t) => esc(String(t ?? "").replace(/\s*<!--[\s\S]*?(?:-->|$)/g, "")).replace(/\u0001/g, "<mark>").replace(/\u0002/g, "</mark>");
export const SCREENS = [["Home", "#/"], ["Agents", "#/agents"], ["Money", "#/money"], ["Brain", "#/brain"], ["Library", "#/library"], ["Projects", "#/projects"], ["Skills", "#/skills"], ["Start an agent", "#/agents/new"], ["Weekly review", "#/library/review"]].map(([name, href]) => ({ name, href }));

// What can be told at once. `sure`: a short text that begins the name of a place means that place, so Enter goes there.
export function local(text, { projects = [], chats = [], skills = [], plan = [] } = {}) {
  const t = text.trim().toLowerCase();
  if (!t) return { rows: [], sure: false };
  const part = (name) => { const s = name.toLowerCase(); return s.startsWith(t) || (t.length > 2 && s.includes(t)); };
  const go = places(text, plan.length ? [...SCREENS, { name: "Your plan", href: "#/plan" }, ...plan.slice(1).map((p) => ({ name: p.title, href: `#/plan?f=${enc(p.id)}` }))] : SCREENS, projects, 4).map((x) => ({ ...x, kind: x.kind === "Section" ? "Screen" : x.kind }));
  const rows = [...go,
    ...chats.filter((c) => c.title && part(c.title)).filter((c, i, all) => all.findIndex((x) => chatName(x.title) === chatName(c.title)) === i).slice(0, 3).map((c) => ({ name: chatName(c.title), href: `#/c/${enc(c.id)}`, kind: "Chat", at: c.updated_at })),
    ...skills.filter((s) => part(s)).slice(0, 2).map((s) => ({ name: s, href: `#/skills?q=${enc(s)}`, kind: "Skill" }))];
  return { rows, sure: !!go[0] && t.length > 1 && t.split(/\s+/).length < 4 && !t.endsWith("?") && go[0].name.toLowerCase().startsWith(t) };
}
const ACTS = [["ask", "Ask Arqab"], ["keep", "Remember this"], ["agent", "Start an agent on this"], ["chats", "Search every chat"]];

export function mountFind(box, input, { ask, onChange = () => {} }) {
  let rows = [], know = [], at = -1, turn = 0, timer = 0, looking = false, note = "", got = null, have = { plan: [], chats: [], skills: [] };
  const q = () => input.value.trim();
  const isOpen = () => !box.hidden;
  // Chats and skills by name are read once, the first time the box is used.
  const read = () => (got ||= Promise.all([core().catch(() => {}), api("/sessions?limit=500&offset=0").catch(() => []), api("/skills").catch(() => ({})), planPages().catch(() => [])]).then(([, c, s, plan]) => {
    have = { plan, chats: Array.isArray(c) ? c : [], skills: [...new Set((s.skills || []).map((x) => x.name || x.id).filter(Boolean))] };
    if (isOpen()) draw();
  }));
  function draw() {
    const text = q(), hit = local(text, { projects: store.projects, ...have }), acts = text ? ACTS.map(([act, name]) => ({ act, name })) : [];
    rows = !text ? [...(store.projects || [])].filter((p) => !p.hidden).sort((a, b) => (b.active_at || 0) - (a.active_at || 0)).slice(0, 5).map((p) => ({ name: p.name, href: `#/p/${enc(p.slug)}`, kind: "Project", at: p.active_at }))
      : hit.sure ? [...hit.rows, ...acts, ...know] : [acts[0], ...hit.rows, ...acts.slice(1), ...know];
    at = text ? Math.max(0, Math.min(at, rows.length - 1)) : Math.min(at, rows.length - 1);
    const row = (r, i) => `<a role="option" id="jv-o${i}" data-i="${i}" aria-selected="${i === at}"${r.href ? ` href="${esc(r.href)}"` : ' href="#"'} tabindex="-1"${r.act ? " data-act" : ""}><span>${r.html || esc(r.name)}</span><small>${esc([r.kind, r.from, r.at ? ago(r.at) : ""].filter(Boolean).join(", "))}</small></a>`;
    box.innerHTML = `${text ? "" : `<p class="jv-say">Worked on last</p>`}<div role="listbox" id="jv-opts" aria-label="What Arqab found">${rows.map(row).join("")}</div>${looking || note ? `<p class="jv-say">${looking ? "Looking in your notes and chats…" : esc(note)}</p>` : ""}`;
    input.setAttribute("aria-expanded", "true");
    pick(at, false);
  }
  function pick(i, move = true) {
    at = i;
    box.querySelectorAll("[data-i]").forEach((a) => a.setAttribute("aria-selected", String(+a.dataset.i === at)));
    const on = box.querySelector(`[data-i="${at}"]`);
    if (on) input.setAttribute("aria-activedescendant", on.id); else input.removeAttribute("aria-activedescendant");
    if (move) on?.scrollIntoView({ block: "nearest" });
  }
  function open() { if (box.hidden) { box.hidden = false; onChange(); } read(); draw(); }
  function close() { turn++; clearTimeout(timer); looking = false; if (box.hidden) return; box.hidden = true; at = -1; input.setAttribute("aria-expanded", "false"); input.removeAttribute("aria-activedescendant"); onChange(); }
  const done = () => { input.value = ""; know = []; note = ""; close(); input.dispatchEvent(new Event("change")); };
  async function look() {
    const mine = ++turn, text = q();
    try {
      const r = await api(`/brain/ask?q=${enc(text)}`);
      if (mine !== turn) return;
      know = (r.answers || []).slice(0, 8).map((a) => ({ html: marked(a.text), name: a.title, href: a.href || "#/brain", kind: KIND[a.kind] || a.kind, from: a.title, at: a.at }));
      note = know.length ? "" : "Nothing in your notes or chats says this.";
    } catch (e) { if (mine !== turn) return; note = e.message; }
    looking = false; draw();
  }
  async function run(i) {
    const r = rows[i], text = q();
    if (!r) return;
    if (r.href) { done(); input.blur(); location.hash = r.href; return; }
    if (r.act === "ask") { done(); return ask(text); }
    if (r.act === "chats" || r.act === "agent") { done(); input.blur(); location.hash = r.act === "chats" ? `#/library/search?q=${enc(text)}` : `#/agents/new?goal=${enc(text)}`; return; }
    try {
      const m = await post("/brain/memory", { kind: "idea", title: text.slice(0, 120), body: text.length > 120 ? text : "", tags: [] });
      done();
      const told = () => document.dispatchEvent(new Event("arqab:memory"));
      toast("Remembered.", m?.id ? { action: "Undo", onAction: () => post("/brain/forget", { id: m.id }).then(() => { toast("Forgotten."); told(); }, (e) => toast(e.message, { error: true })) } : {});
      told();
    } catch (e) { toast(`Not remembered. ${e.message}`, { error: true }); }
  }
  input.addEventListener("input", () => {
    clearTimeout(timer); turn++; at = 0; note = "";
    const text = q();
    looking = text.length > 2;
    if (!looking) know = [];
    if (!text) return close();
    open();
    if (looking) timer = setTimeout(look, 140);
  });
  // A click on the empty box offers the projects you were last on, unless an answer is being read there.
  const offer = () => { if (!q() && !document.documentElement.hasAttribute("data-talk")) { know = []; note = ""; at = -1; open(); } else if (q()) open(); };
  input.addEventListener("click", () => { if (box.hidden) offer(); });
  input.addEventListener("keydown", (e) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) { e.preventDefault(); if (box.hidden) offer(); if (isOpen() && rows.length) pick(at < 0 && step < 0 ? rows.length - 1 : (at + step + rows.length) % rows.length); }
    else if (e.key === "Enter" && isOpen() && at >= 0 && !e.isComposing) { e.preventDefault(); run(at); }
    else if (e.key === "Tab") close();
  });
  box.addEventListener("pointerdown", (e) => e.preventDefault()); // the keyboard stays in the box
  box.addEventListener("click", (e) => { const a = e.target.closest("[data-i]"); if (!a || e.ctrlKey || e.metaKey) return; e.preventDefault(); run(+a.dataset.i); });
  return { offer, close, get open() { return isOpen(); } };
}
