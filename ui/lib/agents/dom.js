// Updating a live screen in place: only what changed is touched, so focus, scroll and half-typed text survive.
import { calm } from "../motion.js";

export const el = (html) => { const t = document.createElement("template"); t.innerHTML = html.trim(); return t.content.firstElementChild; };
export const text = (node, v) => { if (node && node.textContent !== v) node.textContent = v; };
export const html = (node, v) => { if (node && node._html !== v) { node._html = v; node.innerHTML = v; } };
export const show = (node, on) => { if (node && node.hidden === !!on) node.hidden = !on; };
export const off = (node, on) => { if (node && node.disabled !== !!on) node.disabled = !!on; };
export const attr = (node, k, v) => { if (v == null || v === false) { if (node.hasAttribute(k)) node.removeAttribute(k); } else if (node.getAttribute(k) !== String(v)) node.setAttribute(k, v); };

// Match `box`'s children to `items` by key. make(item) returns a new element; patch(node, item, isNew) fills it.
export function keyed(box, items, key, make, patch) {
  const old = new Map([...box.children].map((c) => [c.dataset.k, c])), held = box.contains(document.activeElement) ? document.activeElement : null;
  items.forEach((item, i) => {
    const k = String(key(item));
    let node = old.get(k);
    const fresh = !node;
    if (fresh) { node = make(item); node.dataset.k = k; } else old.delete(k);
    if (box.children[i] !== node) box.insertBefore(node, box.children[i] || null);
    patch(node, item, fresh);
  });
  old.forEach((node) => node.remove());
  if (held?.isConnected && document.activeElement !== held) held.focus({ preventScroll: true });
}

// FLIP: remember where everything was, change it, then let each piece travel from its old place to its new one.
export function flip(root, sel, change) {
  if (calm() || document.hidden) return change();
  const was = new Map([...root.querySelectorAll(sel)].map((n) => [n, n.getBoundingClientRect().top]));
  for (const n of was.keys()) for (const a of n.getAnimations()) if (a.id === "flip") a.cancel();
  change();
  const moves = [];
  for (const [n, top] of was) if (n.isConnected) moves.push([n, top - n.getBoundingClientRect().top]);
  for (const [n, dy] of moves) {
    // A row inside a family that moved as a whole has already travelled with it.
    const outer = n.parentElement.closest(sel), rest = dy - (outer ? moves.find((m) => m[0] === outer)?.[1] || 0 : 0);
    if (Math.abs(rest) > 1) n.animate([{ transform: `translateY(${rest}px)` }, { transform: "none" }], { id: "flip", duration: 300, easing: "cubic-bezier(.2,0,0,1)" });
  }
}

// Calls fn every `ms` until `root` leaves the page; skips the beat while the tab is hidden.
export function every(ms, root, fn) {
  const t = setInterval(() => { if (!root.isConnected) clearInterval(t); else if (!document.hidden) fn(); }, ms);
  return () => clearInterval(t);
}
