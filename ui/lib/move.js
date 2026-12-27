// Moving projects: the Move sheet, one-tap and drag moves, and many at once. Loaded the first time it is needed.
import { bySlug, cat, copyTree, guessed, NOW_LIMIT, pile, restore, saveTree, setProjects, STATUSES, STATUS_LABEL, store } from "./api.js";
import { threadVar } from "./threads.js";
import { esc, n } from "./util.js";
import { closeSheet, openSheet, toast } from "./ui.js";

// The sheet can open from any screen, and its styles live with the projects screen.
if (!document.querySelector('link[href="/css/projects.css"]')) document.head.append(Object.assign(document.createElement("link"), { rel: "stylesheet", href: "/css/projects.css" }));

// Slugs that just moved, so the next drawing of the index can point at where they went. The index empties it.
export const landed = new Set();

// Views listen for this and draw themselves again from the store.
export const changed = () => document.dispatchEvent(new Event("arqab:changed"));
const leaf = (id) => (id ? cat(id)?.name || "Unsorted" : "Unsorted");
const nth = (k) => `${k}${k % 100 >= 11 && k % 100 <= 13 ? "th" : ["th", "st", "nd", "rd"][k % 10] || "th"}`;
const failText = (e, name) => (e?.offline ? "Can't reach your computer. Nothing changed." : e?.status === 400 || e?.status === 404 ? "That area no longer exists." : `Couldn't move ${name}. Nothing changed.`);

function undoToast(text, before, name, where) {
  toast(text, {
    action: "Undo",
    onAction: async () => {
      try { await restore(before); } catch { toast(`Couldn't undo. ${name} is still in ${where}.`, { error: true }); }
      changed();
    },
  });
}

// One-tap moves: "Park it", "To Next", "Looks right".
export async function quick(slug, set, text, where) {
  const p = bySlug(slug);
  if (!p) return;
  try {
    const job = setProjects([slug], set);
    landed.add(slug);
    changed();
    undoToast(text, await job, p.name, where);
  } catch (e) {
    changed();
    toast(failText(e, p.name), { error: true, action: "Try again", onAction: () => quick(slug, set, text, where) });
  }
}

// Drag and the status buttons. Going over the limit in Now is allowed, and said.
export function moveTo(slug, status) {
  const p = bySlug(slug);
  if (!p || p.status === status) return;
  const inNow = store.projects.filter((x) => pile(x) === "now" && x.slug !== slug).length + 1;
  const over = status === "now" && inNow > NOW_LIMIT ? ` That's ${inNow} of ${NOW_LIMIT}.` : "";
  return quick(slug, { status }, `${p.name} moved to ${STATUS_LABEL[status]}.${over}`, STATUS_LABEL[status]);
}

// The same change for several projects. Resolves true when it was saved.
export async function moveMany(slugs, set) {
  const where = [set.status && STATUS_LABEL[set.status], "category" in set && leaf(set.category)].filter(Boolean).join(" · ");
  try {
    const job = setProjects(slugs, set);
    slugs.forEach((s) => landed.add(s));
    changed();
    undoToast(`${n(slugs.length, "project")} moved to ${where}.`, await job, n(slugs.length, "project"), where);
    return true;
  } catch (e) {
    changed();
    toast(failText(e, "them"), { error: true, action: "Try again", onAction: () => moveMany(slugs, set) });
    return false;
  }
}

export function openMove(slug) {
  const p = bySlug(slug);
  if (!p) return;
  const state = { status: p.status, area: p.category && cat(p.category) ? p.category : "", touched: false, swap: null };
  const was = { status: p.status, area: state.area };
  const others = () => store.projects.filter((x) => pile(x) === "now" && x.slug !== slug);

  const areaRows = () => [...store.cats, { id: "", name: "Unsorted", depth: 0 }].map((c) => `
    <label class="${c.depth ? "sub" : ""}"><input type="radio" name="area" value="${esc(c.id)}"${c.id === state.area ? " checked" : ""}>
      <i class="thread" style="--th:${c.id ? threadVar(c.id) : "var(--line-2)"}" aria-hidden="true"></i><span class="nm">${esc(c.name)}</span>${c.id && c.id === was.area && guessed(p) ? `<span class="guess">a guess, not checked</span>` : ""}</label>`).join("");

  const d = openSheet({
    title: `Move or park ${p.name}`,
    cls: "move",
    body: `
      <fieldset class="seg"><legend>Status</legend><div class="seg-row">
        ${STATUSES.map((s) => `<label><input type="radio" name="status" value="${s}"${s === state.status ? " checked" : ""}><span>${STATUS_LABEL[s]}</span></label>`).join("")}
      </div></fieldset>
      <div class="full" id="mv-full" hidden></div>
      <fieldset class="radiolist"><legend>Area</legend>
        ${store.cats.length > 12 ? `<input class="field" id="mv-filter" type="search" placeholder="Filter areas" aria-label="Filter areas" autocomplete="off">` : ""}
        <div id="mv-areas">${areaRows()}</div>
      </fieldset>
      <details class="more newarea"><summary>Make a new area</summary>
        <div class="newarea-in">
          <input class="field" id="na-name" maxlength="40" placeholder="Area name" aria-label="Area name" autocomplete="off">
          <select class="field" id="na-parent" aria-label="Inside">
            <option value="">Not inside another area</option>
            ${store.tree.map((c) => `<option value="${esc(c.id)}">Inside ${esc(c.name)}</option>`).join("")}
          </select>
          <button class="ghost" type="button" id="na-add">Add</button>
        </div>
        <p class="hint err" id="na-err" role="alert"></p>
      </details>`,
    foot: `<button class="btn" type="submit" id="mv-go" disabled>Nothing changed</button>`,
    // Focus goes back to this project's Move button, or to the page if the project is no longer on screen.
    onClose: () => {
      const btn = document.querySelector(`[data-move="${CSS.escape(slug)}"]`);
      (btn?.offsetParent ? btn : document.getElementById("view")).focus({ preventScroll: true });
    },
  });
  const go = d.querySelector("#mv-go"), full = d.querySelector("#mv-full");

  // What pressing the button will do, in words. Also what gets sent.
  function plan() {
    const stChanged = !!state.status && state.status !== was.status;
    const areaChanged = state.area !== was.area;
    const keep = !areaChanged && state.touched && !!was.area && guessed(p);
    const parts = [stChanged && STATUS_LABEL[state.status], areaChanged && leaf(state.area)].filter(Boolean);
    const over = stChanged && state.status === "now" && others().length >= NOW_LIMIT;
    const swap = over && state.swap ? bySlug(state.swap) : null;
    let label = parts.length ? `Move to ${parts.join(" · ")}` : keep ? `Keep in ${leaf(state.area)}` : "Nothing changed";
    if (swap) label = `Move to Now, ${swap.name} to Next`;
    else if (over) label = `Add to Now anyway (${others().length + 1} of ${NOW_LIMIT})`;
    return { stChanged, areaChanged, keep, parts, over, swap, label, any: parts.length > 0 || keep };
  }
  function draw() {
    const pl = plan();
    go.textContent = pl.label;
    go.disabled = !pl.any;
    full.hidden = !pl.over;
    if (pl.over) {
      const k = others().length;
      full.innerHTML = `<p class="hint">Now already has ${k} projects. You can add a ${nth(k + 1)} <span class="over">(${k + 1} of ${NOW_LIMIT})</span>, or swap one out:</p>
        <ul class="swap">${others().map((o) => `<li><span>${esc(o.name)}</span>${state.swap === o.slug
          ? `<button class="ghost" type="button" data-swap="" aria-pressed="true">Moves to Next</button>`
          : `<button class="ghost" type="button" data-swap="${esc(o.slug)}">To Next</button>`}</li>`).join("")}</ul>`;
    }
  }

  d.addEventListener("change", onChange);
  d.addEventListener("click", onClick);
  d.addEventListener("keydown", onKey);
  d.addEventListener("input", onInput);
  d.addEventListener("close", () => {
    d.removeEventListener("change", onChange);
    d.removeEventListener("click", onClick);
    d.removeEventListener("keydown", onKey);
    d.removeEventListener("input", onInput);
  }, { once: true });

  function onChange(e) {
    if (e.target.name === "status") state.status = e.target.value;
    if (e.target.name === "area") state.area = e.target.value;
    draw();
  }
  function onClick(e) {
    // Picking an area by hand settles a guess, even when it is the same area.
    if (e.target.closest("#mv-areas label")) { state.touched = true; draw(); }
    const sw = e.target.closest("[data-swap]");
    if (sw) { state.swap = sw.dataset.swap || null; draw(); full.querySelector("[aria-pressed], [data-swap]")?.focus(); }
    if (e.target.id === "na-add") addArea();
  }
  function onKey(e) {
    const typing = e.target.matches("input:not([type=radio]), select, textarea");
    if (e.target.id === "na-name" && e.key === "Enter") { e.preventDefault(); addArea(); return; }
    if (typing || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.target.name === "area" && (e.key === " " || e.key.startsWith("Arrow"))) state.touched = true;
    const i = "1234".indexOf(e.key);
    if (e.key.length === 1 && i >= 0) {
      const r = d.querySelector(`input[name=status][value=${STATUSES[i]}]`);
      r.checked = true;
      r.focus();
      state.status = STATUSES[i];
      draw();
    }
  }
  function onInput(e) {
    if (e.target.id !== "mv-filter") return;
    const q = e.target.value.trim().toLowerCase();
    d.querySelectorAll("#mv-areas label").forEach((l) => { l.hidden = !!q && !l.textContent.toLowerCase().includes(q); });
  }

  async function addArea() {
    const name = d.querySelector("#na-name").value.trim(), parent = d.querySelector("#na-parent").value, errEl = d.querySelector("#na-err");
    const siblings = parent ? store.tree.find((c) => c.id === parent)?.children || [] : store.tree;
    errEl.textContent = !name ? "Give the area a name." : siblings.some((s) => s.name.toLowerCase() === name.toLowerCase()) ? "Another area here already has that name." : "";
    if (errEl.textContent) return;
    const tree = copyTree();
    if (parent) tree.find((c) => c.id === parent).children.push({ name });
    else tree.push({ name, children: [] });
    try {
      await saveTree(tree);
    } catch (e) {
      errEl.textContent = e.offline ? e.message : "Couldn't add the area. Nothing changed.";
      return;
    }
    const made = store.cats.find((c) => c.name === name && (c.parent || "") === parent);
    if (made) { state.area = made.id; state.touched = true; }
    d.querySelector("#mv-areas").innerHTML = areaRows();
    d.querySelector(".newarea").open = false;
    d.querySelector("#na-name").value = "";
    draw();
    d.querySelector("#mv-areas :checked")?.focus();
    changed();
  }

  d.querySelector("form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const pl = plan();
    if (!pl.any) return;
    const set = {};
    if (pl.stChanged) set.status = state.status;
    if (pl.areaChanged || pl.keep) set.category = state.area || null;
    const where = pl.parts.join(" · ") || leaf(state.area);
    closeSheet();
    try {
      const job = setProjects([slug], set);
      landed.add(slug);
      changed();
      const before = await job;
      if (pl.swap) {
        const swapJob = setProjects([pl.swap.slug], { status: "next" });
        changed();
        before.push(...(await swapJob));
      }
      const over = pl.over && !pl.swap ? ` That's ${others().length + 1} of ${NOW_LIMIT}.` : "";
      undoToast(pl.parts.length ? `${p.name} moved to ${where}.${over}` : `${p.name} stays in ${where}.`, before, p.name, where);
    } catch (err) {
      changed();
      toast(failText(err, p.name), { error: true, action: "Try again", onAction: () => openMove(slug) });
    }
  });

  draw();
  const start = d.querySelector("input[name=status]:checked") || d.querySelector("input[name=status]");
  start.focus();
  d.querySelector("#mv-areas :checked")?.scrollIntoView({ block: "nearest" });
}
