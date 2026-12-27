// Copying text, from any screen. The button says "Copied" for a moment, then is itself again.
// What still has to be filled in before this can be sent: "[FIRST NAME]", "[FOOTER]".
export const blanks = (text) => [...new Set(String(text).match(/\[[A-Z][A-Z ]+\]/g) || [])];
// Works where the clipboard needs a safe address too: a phone on plain http has no navigator.clipboard.
export async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { /* the old way below */ }
  const t = Object.assign(document.createElement("textarea"), { value: text, readOnly: true });
  t.style.cssText = "position:fixed;top:0;opacity:0";
  const at = document.activeElement;
  (document.querySelector("dialog[open]") || document.body).append(t);
  t.select(); t.setSelectionRange(0, text.length);
  let ok = false;
  try { ok = document.execCommand("copy"); } catch { /* said below */ }
  t.remove(); at?.focus?.({ preventScroll: true });
  return ok;
}
export async function press(button) {
  const text = button.dataset.copy, ok = await copyText(text), lab = button.querySelector("[data-lab]") || button, open = blanks(text);
  button.dataset.was ??= lab.textContent;
  lab.textContent = ok ? "Copied" : "Couldn't copy";
  button.toggleAttribute("data-copied", ok);
  clearTimeout(button._said);
  button._said = setTimeout(() => { lab.textContent = button.dataset.was; button.removeAttribute("data-copied"); }, 1800);
  return { ok, open };
}
