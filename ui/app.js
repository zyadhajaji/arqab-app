// Arqab web app. No build step: edit a file and reload.
// This file is the router and the page-wide wiring; screens live in views/, shared pieces in lib/.
import { AuthError, areaLabel, bySlug, core } from "./lib/api.js";
import { $, empty, esc } from "./lib/util.js";
import { loading, transition } from "./lib/motion.js";
import { pulse } from "./lib/pulse.js";
import { onlyClosed } from "./lib/back.js";
import { needWords, needsOf, watchNeeds } from "./lib/needs.js";
import { room } from "./lib/brain/room.js";

const view = $("#view");
// Each section: its module and its own stylesheet (css/<name>.css), loaded the first time it is opened.
const load = {
  today: () => import("./views/today.js"),
  brain: () => import("./views/brain.js"),
  agents: () => import("./views/agents.js"),
  money: () => import("./views/money.js"),
  projects: () => import("./views/projects.js"),
  library: () => import("./views/library.js"),
  skills: () => import("./views/skills.js"),
  plan: () => import("./views/plan.js"),
};
// [pattern, module, function, tab, deep]. Five tabs: Projects is the Brain's list, Skills opens from Agents.
// A deep page is one you go back from; the others are places of their own.
const routes = [
  [/^#\/?$/, "today", "today", "today"],
  [/^#\/plan(?:\?(.*))?$/, "plan", "plan", "today", 1],
  [/^#\/brain(?:\?(.*))?$/, "brain", "brain", "brain"],
  [/^#\/agents(?:\?(.*))?$/, "agents", "agents", "agents"],
  [/^#\/agents\/new(?:\?(.*))?$/, "agents", "launch", "agents", 1],
  [/^#\/agents\/m\/([^/?]+)$/, "agents", "mission", "agents", 1],
  [/^#\/money(?:\?(.*))?$/, "money", "money", "money"],
  [/^#\/projects(?:\?(.*))?$/, "projects", "projects", "brain"],
  [/^#\/projects\/check$/, "projects", "check", "brain", 1],
  [/^#\/projects\/areas$/, "projects", "editAreas", "brain", 1],
  [/^#\/p\/([^/]+)\/edit$/, "projects", "editBrief", "brain", 1],
  [/^#\/p\/([^/]+)$/, "projects", "project", "brain", 1],
  [/^#\/library(?:\?(.*))?$/, "library", "library", "library"],
  [/^#\/c\/([^?]+)(?:\?m=(\d+))?$/, "library", "chat", "library", 1],
  [/^#\/library\/search(?:\?q=(.*))?$/, "library", "search", "library"],
  [/^#\/skills(?:\?(.*))?$/, "skills", "skills", "agents", 1],
  [/^#\/library\/review(?:\?week=(\d{4}-W\d{2}))?$/, "library", "review", "library", 1],
];
// Addresses from before the rebuild still work.
const moved = { "#/areas": "#/projects", "#/chats": "#/library", "#/review": "#/library/review", "#/library/skills": "#/skills", "#/search": "#/library/search", "#/game": "#/agents", "#/agents/floor": "#/agents", "#/done": "#/projects?show=done" };
const sheets = new Map([["today", null]]); // Home's own is in index.html
function style(name) {
  if (!sheets.has(name)) sheets.set(name, new Promise((ok) => {
    const l = Object.assign(document.createElement("link"), { rel: "stylesheet", href: `/css/${name}.css` });
    l.onload = l.onerror = ok;
    document.head.append(l);
  }));
  return sheets.get(name);
}

let turn = 0, lit = false;
function setTab(name) {
  document.querySelectorAll(".tabs a").forEach((a) => {
    if (a.dataset.tab === name) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  });
}

function swapIn(out, quiet) {
  // A quiet redraw keeps what the user had open and where the keyboard was.
  const open = quiet ? [...view.querySelectorAll("details[data-keep][open]")].map((d) => d.dataset.keep) : [];
  const held = quiet && view.contains(document.activeElement) ? document.activeElement.dataset.move : null;
  // A room has the Mind in it (home, the brain). Everywhere else the Mind sleeps.
  room(!!out.mind);
  document.documentElement.removeAttribute("data-first"); document.documentElement.removeAttribute("data-away");
  view.classList.toggle("bleed", !!out.bleed);
  if (!out.mind && !document.getElementById("mind-host").hidden) import("./lib/brain/host.js").then(({ host }) => view.querySelector("[data-mind]") || host.hide());
  view.innerHTML = `<div class="${quiet ? "" : "enter"}">${out.html ?? out}</div>`;
  for (const key of open) view.querySelector(`details[data-keep="${CSS.escape(key)}"]`)?.setAttribute("open", "");
  if (held) {
    const btn = view.querySelector(`[data-move="${CSS.escape(held)}"]`);
    (btn?.offsetParent ? btn : view).focus({ preventScroll: true });
  }
  // `after` gets the fresh wrapper, so listeners it adds are dropped with the next paint.
  out.after?.(view.firstElementChild);
}
// A new screen slides in through a view transition; a quiet redraw swaps in place.
const paint = (out, quiet) => (quiet ? swapIn(out, true) : transition(() => swapIn(out, false)));

async function showError(e) {
  if (e instanceof AuthError) { location.href = "/login"; return; }
  if (e.offline) return paint(empty("offline", "No connection", "Can't reach your computer. It needs to be on and connected.", `<button class="ghost" type="button" data-retry>Try again</button>`));
  console.error(e);
  paint(`<p class="error" role="alert">Something went wrong: ${esc(e.message)}</p>`);
}

// ---------- reading on a phone ----------
// Going down the page puts the box and the tabs away; going up, the end of the page, or the keyboard brings them back.
let lastY = 0;
addEventListener("scroll", () => {
  const root = document.documentElement, y = Math.max(0, scrollY), d = y - lastY; if (Math.abs(d) < 8) return; lastY = y;
  const away = innerWidth <= 860 && d > 0 && y > 60 && y + innerHeight < root.scrollHeight - 40 && !root.hasAttribute("data-talk") && !document.activeElement?.closest?.(".jarvis, .tabs");
  root.toggleAttribute("data-away", away);
}, { passive: true });

// ---------- the way back ----------
// "← Name" at the top of a deep page is where you came from, and going back lands on the line you left.
history.scrollRestoration = "manual";
let trail = [], here = null; // pages you can go back to, oldest first: { hash, name, y }
function step(hash, deep) {
  if (here?.hash === hash) return null;
  const at = trail.findIndex((x) => x.hash === hash), from = here;
  if (at >= 0) { const [to] = trail.splice(at); if (!deep) trail = []; return { ...to, left: from?.hash }; }
  // Coming back without the stack (the browser's own Forward, a tab): the place itself starts a new one.
  trail = deep && from ? [...trail, { ...from, y: from.y ?? scrollY }].slice(-12) : [];
  return null;
}
function land(back) {
  const until = performance.now() + 1600;
  (function find() {
    // Lists fill in after the page is up; try again for a moment, unless the owner has moved on.
    if (here?.hash !== location.hash) return;
    const row = back.left && [...view.querySelectorAll("a[href]")].find((x) => x.getAttribute("href") === back.left);
    for (let d = row?.closest("details:not([open])"); d; d = d.parentElement.closest("details:not([open])")) d.open = true;
    if (row?.offsetParent || performance.now() > until) {
      scrollTo(0, back.y || 0);
      if (scrollY < (back.y || 0) - 2 && performance.now() < until) { setTimeout(find, 80); return; } // the page is still growing
      if (row) { row.focus({ preventScroll: true }); row.scrollIntoView({ block: "nearest" }); } return; }
    setTimeout(find, 80);
  })();
}

// While a slow page is on its way: a few cells breathing where it will be, so the screen is never blank.
// Home and Brain already show the brain itself while they load.
const OPENING = `<div class="opening" role="status"><span class="sr">Opening</span><i></i><i></i><i></i></div>`;

// `quiet` redraws the current screen in place after a change: no entrance animation, scroll kept.
async function route(quiet = false) {
  const hash = location.hash || "#/";
  if (moved[hash]) { location.replace(moved[hash]); return; }
  const hit = routes.find((r) => r[0].test(hash));
  if (!hit) { location.replace("#/"); return; }
  // The Brain opens the way you left it: its list is the Projects page.
  if (hash === "#/brain" && localStorage.getItem("arqab_brain_view") === "list") { location.replace("#/projects"); return; }
  const [re, mod, fn, tab, deep] = hit;
  const mine = ++turn;
  const back = quiet ? null : step(hash, deep);
  // A project opened from the Library belongs to the Library: the tab you came from stays lit.
  setTab(tab === "brain" && deep && trail.some((x) => x.hash.startsWith("#/library")) ? "library" : tab);
  if (!quiet) here = { hash, name: "" };
  const slow = quiet ? 0 : setTimeout(() => { if (mine !== turn) return; if (mod === "today" || mod === "brain") { view.innerHTML = `<p class="sr" role="status">Opening</p>`; return; } room(false); document.getElementById("mind-host").hidden = true; view.innerHTML = OPENING; }, 300);
  loading(true);
  if (!lit) { lit = true; room(mod === "today"); if (mod === "today") import("./lib/brain/host.js").then(({ host }) => mine === turn && host.show("home"), () => {}); } // the first screen opens in its own light
  try {
    // A whole query string ("?a=1&b=2") reaches the view as written, for URLSearchParams; single values arrive decoded.
    const [m] = await Promise.all([load[mod](), style(mod)]);
    const out = await m[fn](...hash.match(re).slice(1).map((v) => (v == null ? "" : re.source.includes("\\?(.*)") ? v : decodeURIComponent(v))));
    if (mine !== turn) return;
    clearTimeout(slow);
    document.title = out.title ? `${out.title} · Arqab` : "Arqab";
    here.name = out.title || "Arqab";
    await paint(out, quiet);
    const from = trail.at(-1);
    if (deep && from) for (const b of view.querySelectorAll("a.back:not([data-fixed])")) { b.href = from.hash; b.textContent = `← ${from.name}`; }
  } catch (e) {
    if (mine === turn) await showError(e);
  } finally {
    clearTimeout(slow);
    loading(false);
  }
  if (mine !== turn) return;
  if (!quiet) {
    view.focus({ preventScroll: true });
    if (back) land(back); else if (!hash.includes("?m=")) scrollTo(0, 0);
  }
}

// ---------- page-wide clicks ----------
let talk = null; // the one box, once it is up
const move = () => import("./lib/move.js");
document.addEventListener("click", async (e) => {
  const t = e.target.closest("[data-move], [data-park], [data-ok], [data-more], [data-copy], [data-retry]");
  if (!t) return;
  if (t.dataset.move) (await move()).openMove(t.dataset.move);
  else if (t.dataset.park) {
    const p = bySlug(t.dataset.park);
    (await move()).quick(p.slug, { status: "parked" }, `${p.name} moved to Parked.`, "Parked");
  } else if (t.dataset.ok) {
    const p = bySlug(t.dataset.ok);
    (await move()).quick(p.slug, { category: p.category }, `${p.name} stays in ${areaLabel(p.category)}.`, areaLabel(p.category));
  } else if (t.dataset.more) {
    const hidden = [...t.closest("ul").querySelectorAll(":scope > li[hidden]")];
    hidden.slice(0, +t.dataset.more).forEach((li) => { li.hidden = false; });
    const left = hidden.length - +t.dataset.more;
    if (left > 0) t.textContent = `Show ${Math.min(+t.dataset.more, left)} more`;
    else t.closest("li").remove();
    hidden[0]?.querySelector("a, button")?.focus();
  } else if (t.dataset.copy != null) {
    const { press } = await import("./lib/copy.js"), { ok, open } = await press(t);
    if (!ok || open.length) (await import("./lib/ui.js")).toast(ok ? `Copied. Still to fill in: ${open.join(" and ")}.` : "Couldn't copy. Select the text by hand.", { error: !ok });
  } else if ("retry" in t.dataset) route();
});

document.addEventListener("keydown", async (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); talk?.focus(); return; }
  if (e.ctrlKey || e.metaKey || e.altKey || document.querySelector("dialog[open]") || e.target.matches("input, textarea, select, [contenteditable]")) return;
  if (e.key === "/") { e.preventDefault(); talk?.focus(); }
  const proj = e.key.toLowerCase() === "m" && e.target.closest?.("[data-slug]");
  if (proj) { e.preventDefault(); (await move()).openMove(proj.dataset.slug); }
});

// ---------- day and night ----------
const SUN = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M18.4 5.6 17 7M7 17l-1.4 1.4"/></svg>`;
const MOON = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><path d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5Z"/></svg>`;
const drawTheme = () => { $("#theme-btn").innerHTML = arqabTheme.get() === "night" ? SUN : MOON; };
$("#theme-btn").addEventListener("click", () => arqabTheme.toggle());
document.addEventListener("arqab:theme", drawTheme);
drawTheme();

// ---------- motion ----------
const drawMotion = () => {
  const on = arqabMotion.get() === "on", b = $("#motion-btn");
  b.innerHTML = `<svg viewBox="0 0 24 24" fill="${on ? "currentColor" : "none"}" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true">${on ? `<path d="M8 5v14M16 5v14" stroke-width="3" stroke-linecap="round"/>` : `<path d="M7 4.5v15l12-7.5Z"/>`}</svg>`;
  b.title = on ? "Stop the movement" : "Turn movement on";
  b.setAttribute("aria-label", b.title);
  // The brain and the floor pick up drawing again on this event.
  document.dispatchEvent(new Event("visibilitychange"));
};
$("#motion-btn").addEventListener("click", () => arqabMotion.toggle());
document.addEventListener("arqab:motion", drawMotion);
drawMotion();

// ---------- the live line in the header ----------
function drawPill(p = pulse.now) {
  const pill = $("#livepill"), tab = $("#tab-agents"), t = p?.totals;
  if (!t) { pill.textContent = pulse.link === "off" ? "Not live" : ""; tab.hidden = true; return; }
  const need = needsOf(p).length;
  pill.innerHTML = `<b>${t.running}</b> <span class="long">agent${t.running === 1 ? "" : "s"} </span>at work${need ? ` · <span class="red">${needWords(need)}</span>` : ""}`;
  tab.hidden = !need;
  tab.textContent = need;
}
pulse.on(drawPill);
watchNeeds();
document.addEventListener("arqab:needs", () => drawPill());

document.addEventListener("arqab:changed", () => route(true));
addEventListener("hashchange", (e) => {
  if (onlyClosed(e.newURL)) { if (here) here.hash = location.hash || "#/"; return; }
  // Screens keep their filters in the address without a new page: remember it as it was when you left, and how far down.
  if (here) { here.hash = new URL(e.oldURL).hash || "#/"; here.y = scrollY; }
  route();
});
// The first screen, then the voice: talking is ready on every screen, and never holds up the first words.
route().finally(() => import("./lib/jarvis/panel.js").then(({ mountPanel }) => { talk = mountPanel(document.body); room(); }).catch((e) => console.error(e)));
