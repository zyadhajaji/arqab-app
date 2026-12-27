// Every project has its own fold: one piece of the brain, in the colour of its area, the same on every page. You can name it:
// one of 8 outlines (fold % 8) with one of 5 reliefs (fold % 5), and no two projects of one area share an outline while another is free.
// It is lit while the project is at work or is the thing to look at, and rests dark when quiet. The server gives each project its
// fold for good (`fold` in /api/projects, src/folds.rs). The pictures are baked in advance (assets/folds, 3 to 17 KB each, night
// and day); a page only shows one, nothing is painted here. No page access, so node can test it.
import { store } from "./api.js";
import { threadName } from "./threads.js";

export const FOLDS = 40, OUTLINES = ["curl", "crescent", "two lobes", "ridge", "ring", "hook", "fan", "knot"], RELIEFS = ["smooth", "long", "short", "seam", "maze"];
const esc = (t) => String(t ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
// { n, colour } of a project (or its slug). Null when it is unknown or has no fold yet: then nothing is shown.
export function foldOf(p, projects = store.projects) {
  if (typeof p === "string") p = (projects || []).find((x) => x.slug === p);
  return p && Number.isInteger(p.fold) && p.fold >= 0 && p.fold < FOLDS ? { n: p.fold, colour: threadName(p.category) } : null;
}
export const foldSrc = (f, kind, theme) => `/assets/folds/${String(f.n).padStart(2, "0")}-${f.colour}-${kind}-${theme}.webp`;
// `lit`: at work, or the one to look at. `big`: on a page of its own, always lit. Both themes are named; CSS shows one.
export function fold(p, { lit = false, big = false, cls = "" } = {}, projects = store.projects) {
  const f = foldOf(p, projects); if (!f) return "";
  const kind = big ? "big" : lit ? "lit" : "quiet";
  return `<i class="gy${big ? " gy-big" : ""}${cls ? ` ${cls}` : ""}" data-lit="${lit || big ? 1 : 0}" style="--gn:url(${foldSrc(f, kind, "night")});--gd:url(${foldSrc(f, kind, "day")});--gc:var(--t-${f.colour})" aria-hidden="true"></i>`;
}
// A row's fold wakes when an agent starts on its project and rests again after: the same element, the other picture.
export function lightFold(el, on) {
  if (!el || el.classList.contains("gy-big") || (el.dataset.lit === "1") === !!on) return;
  el.dataset.lit = on ? "1" : "0"; el.style.cssText = el.style.cssText.replace(/-(quiet|lit)-(night|day)/g, `-${on ? "lit" : "quiet"}-$2`);
}
// The fold with its project's name beside it (`col`: under it): the name is what you read, the fold is what you learn.
// `link`: the name leads to the project. Nothing when the project has no fold: then the page says the name its own way.
export function foldName(p, { col = false, link = false, ...look } = {}, projects = store.projects) {
  if (typeof p === "string") p = (projects || []).find((x) => x.slug === p);
  const f = fold(p, look, projects); if (!f) return "";
  return `<span class="gy-who${col ? " col" : ""}">${f}${link ? `<a href="#/p/${encodeURIComponent(p.slug)}">${esc(p.name)}</a>` : `<span>${esc(p.name)}</span>`}</span>`;
}
// The project a line of words names: "Tandemoose", "Ploverbell". Ordinary words never count.
export function projectIn(text, projects = store.projects) {
  for (const p of projects || []) {
    const whole = p.name.replace(/\s*\([^)]*\)\s*/g, " ").trim(), first = whole.split(/\s/)[0], word = /^[A-Z]{3,}$|[a-z][A-Z]|^[A-Z]{2,}[a-z]/.test(first) ? first : whole;
    if (p.category && word.length > 2 && new RegExp(`(?<![\\w])${word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\w])`).test(text)) return p;
  }
  return null;
}
