// The short forms behind Money: one sheet at a time, few fields, the rest behind "More".
import { closeSheet, openSheet } from "../ui.js";
import { esc } from "../util.js";
import { dayNum, known, parseCash } from "./format.js";

const opts = (list, v) => list.map(([id, name]) => `<option value="${esc(id)}"${String(v ?? "") === String(id) ? " selected" : ""}>${esc(name)}</option>`).join("");
function control(f, v) {
  const id = `mf-${f.name}`, common = `id="${id}" name="${f.name}" class="field"${f.need ? " required" : ""}${f.hint ? ` aria-describedby="${id}-h"` : ""}`;
  // A value the list no longer knows stays selectable, so saving never drops it.
  // One that was never set says so, instead of quietly becoming the first choice on save.
  let list = f.options;
  if (list && v != null && v !== "" && !list.some(([o]) => o === v)) list = [...list, [v, v]];
  if (list && (v == null || v === "") && !list.some(([o]) => o === "")) list = [["", "Not set"], ...list];
  const box = f.type === "select" ? `<select ${common}>${opts(list, v)}</select>`
    : f.type === "long" ? `<textarea ${common} rows="3">${esc(v ?? "")}</textarea>`
    : f.type === "date" ? `<input ${common} type="date" value="${esc(dayNum(v) == null ? "" : v)}">`
    : `<input ${common} type="text" autocomplete="off"${f.type === "cash" || f.type === "count" ? ` inputmode="${f.type === "cash" ? "decimal" : "numeric"}"` : ""} value="${esc(v ?? "")}">`;
  return `<div class="mf"><label class="lab" for="${id}">${esc(f.label)}</label>${box}${f.hint ? `<p class="hint" id="${id}-h">${esc(f.hint)}</p>` : ""}<p class="error small" id="${id}-e" hidden></p></div>`;
}

// Reads one field. Returns { value } or { error }.
export function readField(f, raw) {
  const t = String(raw ?? "").trim();
  if (!t) return f.need ? { error: f.needText || "This one is needed." } : { value: null };
  if (f.type === "cash") { const v = parseCash(t); return Number.isNaN(v) ? { error: "Type an amount like 1500, 1,500 or 1.5k." } : f.above && !(v > 0) ? { error: "This has to be more than zero." } : { value: v }; }
  if (f.type === "count") return /^\d{1,4}$/.test(t) ? { value: +t } : { error: "Type a whole number." };
  if (f.type === "date") return dayNum(t) == null ? { error: "Pick a real date." } : { value: t };
  if (f.type === "select" && f.number) return { value: known(+t) ? +t : null };
  return { value: t };
}

// save(values) resolves when stored and rejects with a plain message; the sheet stays open and keeps the words on failure.
export function openForm({ title, fields, values = {}, save, remove, yes = "Save", focus, extra = "", top = "", onClose }) {
  const main = fields.filter((f) => !f.more), more = fields.filter((f) => f.more);
  const d = openSheet({
    title, cls: "v-money", onClose,
    body: `${top}${main.map((f) => control(f, values[f.name])).join("")}${more.length ? `<details class="more mf-more"><summary>More</summary><div>${more.map((f) => control(f, values[f.name])).join("")}</div></details>` : ""}${extra}<p class="error" role="alert" data-fail hidden></p>`,
    foot: `${remove ? `<button class="ghost danger mf-del" type="button" data-del>Delete</button>` : ""}<button class="btn" type="submit">${esc(yes)}</button>`,
  });
  const form = d.querySelector("form"), fail = form.querySelector("[data-fail]"), go = form.querySelector("[type=submit]"), del = form.querySelector("[data-del]");
  const busy = (on) => { go.disabled = on; if (del) del.disabled = on; };
  const attempt = async (fn) => {
    busy(true); fail.hidden = true;
    try { await fn(); if (form.isConnected) closeSheet(); }
    catch (e) { fail.textContent = e.message; fail.hidden = false; busy(false); }
  };
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    if (go.disabled) return;
    const out = {}; let bad = null;
    for (const f of fields) {
      const el = form.elements[f.name], note = form.querySelector(`#mf-${f.name}-e`), r = readField(f, el.value);
      note.hidden = !r.error; note.textContent = r.error || "";
      if (r.error) { el.setAttribute("aria-invalid", "true"); el.setAttribute("aria-errormessage", note.id); bad ||= el; } else { el.removeAttribute("aria-invalid"); out[f.name] = r.value; }
    }
    if (bad) { const box = bad.closest("details"); if (box) box.open = true; bad.focus(); return; }
    attempt(() => save(out));
  });
  del?.addEventListener("click", () => attempt(remove));
  (form.elements[focus] || form.elements[main[0].name]).focus();
}
