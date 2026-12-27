// The one Mind of the app: one canvas, one WebGL context, however many screens you open. It sits behind the page and a
// screen says where it stands: host.show("home") or host.show("brain"). Every other screen puts it to sleep.
// It listens here too: to Arqab's voice, to what an answer cites, and to the agents at work.
import { core, store } from "../api.js";
import { jarvis } from "../jarvis/client.js";
import { calm } from "../motion.js";
import { pulse } from "../pulse.js";
import { cited, eventKey, fresh, mindData } from "./sense.js";

// index.html already holds the room with a still of the same brain, so it stands there from the first frame;
// the living one fades in over it.
const el = document.getElementById("mind-host"), still = el.querySelector(".mind-wait");

let mind = null, print = "", loading = false, failed = false, wanted = null, watch = null, led = null;
const picks = new Set(), clears = new Set();
async function load() {
  if (loading || !wanted) return;
  if (!store.projects) { try { await core(); } catch { return; } if (loading || !wanted) return; } // the page may be up before the projects are
  if (!store.tree?.length) return;
  const data = mindData(store), next = JSON.stringify([data.areas.map((a) => [a.slug, a.name, a.note]), data.projects.map((p) => [p.slug, p.name, p.area])]);
  if ((mind || failed) && next === print) return;
  loading = true;
  try {
    const { mountMind } = await import("../mind/index.js");
    // Projects moved or were added: grow it again. The old one gives its WebGL context back first.
    watch?.disconnect(); mind?.destroy(); el.querySelector(".mind")?.remove();
    mind = mountMind(el, data); if (el.clientWidth < 720) el.querySelector(".mind")?.setAttribute("data-slim", ""); // names in a row from the first moment
    print = next; failed = false;
    mind.setLevel(() => jarvis.level());
    mind.setState(jarvis.state); mind.lead(wanted === "home" ? led : null);
    mind.onPick((hit) => { const on = el.querySelector(".mind")?.hasAttribute("data-focus"); for (const f of picks) f(hit.type === "area" && !on ? { type: "none" } : hit); });
    watch = new MutationObserver(() => { if (!el.querySelector(".mind")?.hasAttribute("data-focus")) for (const f of clears) f(); });
    watch.observe(el.querySelector(".mind"), { attributes: true, attributeFilter: ["data-focus"] });
    await mind.ready;
    el.toggleAttribute("data-ready", true); setTimeout(() => still.remove(), 1500);
  } catch (e) { failed = true; print = next; console.warn("The Mind could not open:", e.message); }
  loading = false;
}
// What the Mind needs, asked for all at once rather than one file finding the next.
let fetched = false;
function ahead() {
  if (fetched) return; fetched = true;
  const add = (rel, href, o = {}) => document.head.append(Object.assign(document.createElement("link"), { rel, href, ...o }));
  for (const f of ["lib/mind/index.js", "lib/mind/scene.js", "lib/mind/load.js", "lib/mind/regions.js", "lib/mind/fibres.js", "lib/mind/tissue.js", "vendor/three.module.js", "vendor/three.core.js"]) add("modulepreload", `/${f}`);
  for (const f of ["mind.glb", "mind-normal.webp", "mind-mask.webp"]) add("preload", `/assets/mind/${f}`, { as: "fetch", crossOrigin: "anonymous" });
}
// After the words are on screen and the page has gone quiet; the screen is already usable by then.
const later = (f) => requestAnimationFrame(() => setTimeout(() => (window.requestIdleCallback ? requestIdleCallback(f, { timeout: 700 }) : f()), 0));

export const host = {
  el,
  get mind() { return mind; },
  // Home's job belongs to a project: its place on the brain is lit while Home is the screen.
  lead(slug) { led = slug; if (wanted === "home") mind?.lead(slug); },
  show(place) { wanted = place; mind?.lead(place === "home" ? led : null); el.dataset.at = place; el.hidden = false; if (place !== "brain") el.removeAttribute("style"); later(() => { ahead(); load(); }); },
  hide() { wanted = null; el.hidden = true; mind?.focus(null); },
  // Listeners belong to the screen that adds them and go when it goes.
  onPick(fn, root) { const f = (h) => (root.isConnected ? fn(h) : picks.delete(f)); picks.add(f); },
  onClear(fn, root) { const f = () => (root.isConnected ? fn() : clears.delete(f)); clears.add(f); },
  focus(slug) { mind?.focus(slug); },
  // Where each area's fold is in the Mind's own picture, from 0 to 1, for threads that end there. Areas round the back are left out.
  folds() {
    const scene = mind?.scene, [w, h] = scene?.size || [], out = new Map();
    if (w > 1) mindData(store).areas.forEach((a, i) => { const s = scene.face(i); if (s) out.set(a.slug, { x: s.x / w, y: s.y / h }); });
    return out;
  },
  // How far to the right each area lies, also the ones round the back.
  sides() {
    const scene = mind?.scene, out = {};
    if (scene) mindData(store).areas.forEach((a, i) => { out[a.slug] = Math.round((scene.face(i) || scene.seat(i)).x); });
    return out;
  },
  get ready() { return el.hasAttribute("data-ready"); },
  // What lies under a point of the window, for screens that cover the Mind with something of their own.
  at(x, y) { const c = el.querySelector("canvas"), r = c?.getBoundingClientRect(); return r?.width ? mind?.scene?.pick(((x - r.left) / r.width) * c.clientWidth, ((y - r.top) / r.height) * c.clientHeight) || null : null; },
};

// ---------- what it hears ----------
let hold = 0, theirs = false; // theirs: the lit region was lit by an answer, so it goes dark again by itself
const release = () => { if (theirs) { theirs = false; mind?.focus(null); } };
jarvis.addEventListener("state", () => mind?.setState(jarvis.state));
jarvis.addEventListener("ask", () => { clearTimeout(hold); release(); });
jarvis.addEventListener("source", (e) => { const slug = cited(e.detail.href); if (slug && mind && !theirs) { theirs = true; mind.focus(slug); } });
jarvis.addEventListener("done", () => { clearTimeout(hold); if (!talking()) hold = setTimeout(release, 12000); });
// While the conversation stands beside it, what it cites stays lit; closing puts it out.
const talking = () => document.documentElement.hasAttribute("data-talk") && el.dataset.at === "home";
document.addEventListener("arqab:talk", (e) => { if (!e.detail.open) { clearTimeout(hold); release(); } });

let seen = null;
pulse.on((p) => {
  if (!p) return;
  const list = p.events || [], now = fresh(list, seen);
  seen = new Set(list.map(eventKey));
  if (!mind || el.hidden || document.hidden || calm()) return;
  now.slice(0, 6).reverse().forEach((e, i) => setTimeout(() => mind?.fire(e.project), i * 170));
});
