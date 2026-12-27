// The one sheet/dialog, the confirm built on it, and the toast.
import { esc } from "./util.js";
import { freeSpot } from "./spot.js";

const dlg = document.getElementById("sheet");
const toasts = document.getElementById("toasts");
let after = null, opener = null, pushed = false;

// Close: the Close button, Esc, a tap on the dimmed page, a link inside, or the phone's Back button.
dlg.addEventListener("click", (e) => {
  // A link to another screen closes the sheet first, so Back from there does not land in a sheet that is gone.
  const to = !e.defaultPrevented && !e.ctrlKey && !e.metaKey && e.target.closest('a[href^="#"]:not([target])');
  if (to) { e.preventDefault(); const cb = after; after = () => { cb?.(); location.hash = to.getAttribute("href"); }; dlg.close(); return; }
  if (e.target === dlg || e.target.closest("[data-close]")) dlg.close();
});
dlg.addEventListener("close", () => {
  const done = () => {
    const cb = after, back = opener;
    after = opener = null;
    dlg.innerHTML = "";
    if (back?.isConnected) back.focus({ preventScroll: true });
    cb?.();
  };
  if (!pushed) return done();
  pushed = false;
  addEventListener("popstate", done, { once: true });
  history.back();
});
addEventListener("popstate", () => {
  if (dlg.open && pushed) { pushed = false; dlg.close(); }
});

// Opens the sheet. `onClose` runs after it has fully closed, however that happened.
export function openSheet({ title, body, foot = "", cls = "", onClose }) {
  // Opening over an open sheet swaps its content in place; the first opener still gets focus back.
  if (!dlg.open) opener = document.activeElement;
  after = onClose || null;
  dlg.className = `sheet ${cls}`.trim();
  dlg.innerHTML = `<form class="sheet-in" novalidate>
    <header class="sheet-head"><h2 id="sheet-title">${esc(title)}</h2><button class="ghost" type="button" data-close>Close</button></header>
    <div class="sheet-body">${body}</div>
    ${foot ? `<footer class="sheet-foot">${foot}</footer>` : ""}</form>`;
  if (!dlg.open) {
    dlg.showModal();
    history.pushState({ sheet: true }, "");
    pushed = true;
  }
  return dlg;
}
export const closeSheet = () => dlg.open && dlg.close();

// Resolves true only when the yes button was pressed.
export function confirmDialog({ title, text, yes, no = "Cancel", danger = false }) {
  return new Promise((resolve) => {
    let answer = false;
    const d = openSheet({
      title, cls: "confirm", body: `<p>${esc(text)}</p>`,
      foot: `<button class="ghost" type="button" data-close>${esc(no)}</button><button class="btn${danger ? " danger" : ""}" type="submit">${esc(yes)}</button>`,
      onClose: () => resolve(answer),
    });
    d.querySelector("form").addEventListener("submit", (e) => { e.preventDefault(); answer = true; d.close(); });
    d.querySelector("[type=submit]").focus();
  });
}

// More than one way on: resolves to the `is` of the pressed one, or null when it was closed. `ways`: [{ is, text, main }].
export function choose({ title, text, ways }) {
  return new Promise((resolve) => {
    let got = null;
    const d = openSheet({
      title, cls: "confirm choose", body: `<p>${esc(text)}</p>`,
      foot: `${ways.map((w) => `<button class="${w.main ? "btn" : "ghost"}" type="button" data-is="${esc(w.is)}">${esc(w.text)}</button>`).join("")}`,
      onClose: () => resolve(got),
    });
    for (const b of d.querySelectorAll("[data-is]")) b.addEventListener("click", () => { got = b.dataset.is; closeSheet(); });
    d.querySelector("[data-is].btn")?.focus();
  });
}

let timer, eyes, watch;
// A message never lies on a button, nor on what it is about: the row you pressed in. lib/spot.js finds the free place.
let pressed = null;
document.addEventListener("click", (e) => { const b = e.target.closest?.("a, button, input, label, summary"); if (b && !b.closest(".toasts")) pressed = { row: b.closest(".need, .asks, li, tr") || b, list: b.closest(".need")?.parentElement || b.closest(".asks"), at: b.getBoundingClientRect(), when: Date.now() }; }, true);
function clear(el) {
  if (!el || el.parentNode !== toasts) return;
  // An answer was given in a list of questions: it stands in that list and pushes the next one down, for as long as the list is there.
  const list = pressed && Date.now() - pressed.when < 20000 && !toasts.closest?.("dialog") ? pressed.list : null;
  // The page may have drawn its list anew.
  if (list && !list.isConnected) { const next = [...document.querySelectorAll(".need")].map((x) => x.parentElement).find((x) => x.getClientRects().length && !x.closest("dialog")); if (next) { pressed.list = next; return clear(el); } }
  if (list?.isConnected && list.getClientRects().length && !list.closest("dialog")) {
    if (toasts.nextElementSibling !== list) { toasts.className = "toasts in"; list.before(toasts); toasts.scrollIntoView({ block: "nearest", behavior: "instant" }); }
    return;
  }
  if (!toasts.closest?.("dialog") && toasts.parentNode !== document.body) document.body.append(toasts);
  if (toasts.classList.contains("in")) toasts.className = "toasts";
  place(el);
}
const PRESS = "a[href], button, input, select, textarea, summary, label, [role=button]";
function place(el) {
  if (!el.getClientRects().length) return;
  toasts.removeAttribute?.("style"); toasts.className = "toasts"; // where it stands by itself
  const rest = toasts.getBoundingClientRect(), page = toasts.closest?.("dialog") || document, boxes = [], beside = (r) => r.height > 0 && r.left < rest.right && r.right > rest.left && r.bottom > 0 && r.top < innerHeight;
  for (const b of page.querySelectorAll(PRESS)) {
    if (toasts.contains(b)) continue;
    const r = b.getBoundingClientRect(); if (!beside(r)) continue;
    // What lies under the header or the ask bar can't be pressed now, so it is not in the way.
    const top = document.elementsFromPoint(Math.min(innerWidth - 1, Math.max(0, r.left + r.width / 2)), Math.min(innerHeight - 1, Math.max(0, r.top + r.height / 2))).find((x) => !toasts.contains(x));
    if (top && (b.contains(top) || top.contains(b))) boxes.push([r.top, r.bottom]);
  }
  if (pressed && Date.now() - pressed.when < 20000) for (const r of [pressed.row.isConnected ? pressed.row.getBoundingClientRect() : null, pressed.at]) if (r && beside(r) && r.height < innerHeight / 3) boxes.push([r.top, r.bottom]);
  // Clear of words too when there is such a place; clear of buttons in any case.
  const words = [...page.querySelectorAll("h1, h2, h3, p, .nm, .amt")].filter((x) => !toasts.contains(x) && !x.closest(".jarvis, .top, .tabs")).map((x) => x.getBoundingClientRect()).filter(beside).map((r) => [r.top, r.bottom]);
  const spot = { h: rest.height, low: rest.bottom, top: page === document ? (document.querySelector(".top")?.getBoundingClientRect().bottom || 0) + 8 : 8 }, y = freeSpot({ ...spot, boxes: [...boxes, ...words] }) ?? freeSpot({ ...spot, boxes });
  if (y != null && Math.abs(y - rest.top) >= 1) toasts.style.cssText = `top: ${Math.round(y)}px; bottom: auto`;
}
// One toast at a time; a new one replaces the old one and its action.
export function toast(text, { action, onAction, ms = 6000, error = false } = {}) {
  clearTimeout(timer); clearInterval(watch); eyes?.disconnect(); toasts.removeAttribute?.("style");
  // An open sheet covers the page and stops its presses, so the toast goes inside it, and back when it closes.
  const over = [...document.querySelectorAll("dialog:modal")].at(-1), home = over || document.body;
  if (toasts.parentNode !== home) { home.append(toasts); over?.addEventListener("close", () => { if (toasts.parentNode !== document.body) document.body.append(toasts); }, { once: true }); }
  toasts.innerHTML = `<div class="toast"${error ? ' role="alert"' : ""}><span>${esc(text)}</span>${action ? `<button type="button">${esc(action)}</button>` : ""}</div>`;
  const el = toasts.firstElementChild;
  // Now, and once more when the list under it has been drawn again.
  clear(el); globalThis.requestAnimationFrame?.(() => clear(el));
  // The page may draw itself anew under it: then it moves.
  watch = setInterval(() => (el.isConnected ? clear(el) : clearInterval(watch)), 400); watch?.unref?.();
  // The page draws its list again now and then: the message keeps its place in it.
  eyes = pressed?.list && globalThis.MutationObserver ? new MutationObserver(() => { if (!el.getClientRects().length) clear(el); }) : null;
  eyes?.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["hidden"] });
  const gone = () => { if (el.parentNode === toasts) eyes?.disconnect(); el.remove(); };
  el.querySelector("button")?.addEventListener("click", () => { gone(); onAction?.(); });
  timer = setTimeout(gone, ms);
}
