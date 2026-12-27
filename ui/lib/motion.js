// Motion that only ever shows a change: the loading line, the swap between screens, a number that moved.
// All of it stands still when motion is off (lib/theme.js: your choice, or what Windows asks for).

export const calm = () => document.documentElement.dataset.motion === "off";

// ---------- the loading line under the header ----------
let busy = 0;
export function loading(on) {
  busy = Math.max(0, busy + (on ? 1 : -1));
  document.getElementById("progress")?.toggleAttribute("data-on", busy > 0);
}

// ---------- page transitions ----------
// Swap the screen inside a view transition where the browser has them; otherwise just swap.
// Resolves once the new screen is in the page, so callers can focus or scroll after it.
// While it runs the browser gives every press to the page as a whole. A press ends it, and lands on what was under it.
let now = null;
globalThis.document?.addEventListener?.("pointerdown", (e) => {
  if (!now || e.target !== document.documentElement) return;
  now.skipTransition();
  now = null;
  document.addEventListener("click", (c) => {
    if (c.target !== document.documentElement) return;
    const on = document.elementFromPoint(c.clientX, c.clientY)?.closest("a, button, summary, label, input, textarea, select");
    if (on?.matches("input, textarea, select")) on.focus();
    on?.click();
  }, { once: true, capture: true });
}, { capture: true });
export async function transition(swap) {
  if (calm() || document.hidden || !document.startViewTransition) return swap();
  const t = document.startViewTransition(swap);
  now = t;
  t.finished.finally(() => { if (now === t) now = null; }).catch(() => {});
  // A skipped animation (a second click, a hidden tab) is not an error: the new screen is still in place.
  t.ready.catch(() => {});
  t.finished.catch(() => {});
  await t.updateCallbackDone;
}
