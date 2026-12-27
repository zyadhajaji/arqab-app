// Voice and engine: what listens, what speaks, what answers. Every choice is kept on this computer.
import { api, post } from "../api.js";
import { esc } from "../util.js";
import { voiceName } from "./words.js";

const STATE = { ready: "ready", signed_out: "signed out", missing: "not installed", unchecked: "not checked", error: "not working" };
let engines = null, problem = null, checking = null;

function listens(j) {
  const s = j.support(), n = j.notice(), m = j.maker;
  if (!s.ok) return `<p>${esc(s.why)}</p>`;
  if (j.where === "local") return `<p>Your speech is turned into text on this computer. The sound goes nowhere else.</p>`;
  const text = `${m.browser} sends the sound to ${m.company} to turn it into text, but only while the microphone is open.`;
  return `<p>${j.where ? esc(text) : esc(n.text)}</p>
    ${n.local === "downloadable" ? `<button class="ghost" type="button" data-do="local">Download speech for this computer</button>` : ""}
    ${j.where ? `<button class="ghost" type="button" data-do="forget">Stop using the microphone</button>` : `<button class="ghost" type="button" data-do="online">Allow this</button>`}`;
}
const check = (j, key, label, hint, off) => `<label class="jv-check"><input type="checkbox" name="${key}" ${j.prefs[key] ? "checked" : ""} ${off ? "disabled" : ""}><span><b>${label}</b><small>${hint}</small></span></label>`;

export function settingsHtml(j) {
  const can = j.support().ok, m = j.maker, list = j.voices(), now = j.voiceNow();
  const opt = (v) => `<option value="${esc(v.name)}" ${v === now ? "selected" : ""}>${esc(voiceName(v))}</option>`;
  const here = list.filter((v) => v.localService), away = list.filter((v) => !v.localService), e = engines?.find((x) => x.id === j.prefs.engine);
  const heardBy = j.where === "local" ? "" : m ? ` and everything it hears goes to ${esc(m.company)}` : "";
  return `<h2>Listening</h2>${listens(j)}
    ${check(j, "handsfree", "Wait for “Arqab”", `The microphone stays open${heardBy}. Arqab only answers when you start with its name.`, !can)}
    ${check(j, "follow", "Keep listening after an answer", "For a few seconds, so you can go on without a click, and talk over it to stop it.", !can)}
    <h2>Speaking</h2>
    ${list.length ? `<label class="lab">Voice<select class="field" name="voice">${away.length ? `<optgroup label="Online: sends the answer to ${esc(m?.company || "its maker")} to be read">${away.map(opt).join("")}</optgroup>` : ""}${here.length ? `<optgroup label="On this computer">${here.map(opt).join("")}</optgroup>` : ""}</select></label>
    <button class="ghost" type="button" data-do="sample">Hear it</button>` : `<p>This browser has no voices. Answers appear as text.</p>`}
    <h2>Answering</h2>
    ${engines ? `<label class="lab">Engine<select class="field" name="engine"><option value="">Arqab decides</option>${engines.map((x) => `<option value="${esc(x.id)}" ${x.id === j.prefs.engine ? "selected" : ""}>${esc(x.name)}: ${STATE[x.state] || esc(x.state)}</option>`).join("")}</select></label>
      ${e ? `<p class="hint">${esc(e.detail || "")}</p>${e.fix ? `<p class="hint">${esc(e.fix.label || "")} ${e.fix.command ? `<code>${esc(e.fix.command)}</code> <button class="jv-link" type="button" data-copy="${esc(e.fix.command)}">Copy</button>` : ""}</p>` : ""}<button class="ghost" type="button" data-do="check" ${checking ? "disabled" : ""}>${checking ? "Asking it something small…" : `Check ${esc(e.name)}`}</button>` : ""}`
    : `<p class="hint">${problem ? esc(problem) : "Looking at the engines…"}</p>`}`;
}

export function wireSettings(sheet, j, redraw, on) {
  const load = async () => { try { engines = await api("/engines"); problem = null; } catch (e) { problem = `The engines could not be read: ${e.message || "sign in again"}`; } if (sheet.matches(":popover-open")) redraw(); };
  on(sheet, "toggle", (e) => { if (e.newState === "open") load(); });
  on(sheet, "change", (e) => {
    const { name, type, checked, value } = e.target;
    if (name) j.set(name, type === "checkbox" ? checked : value || null);
    if (name === "engine") redraw();
  });
  on(sheet, "click", async (e) => {
    const what = e.target.closest("[data-do]")?.dataset.do;
    if (what === "sample") { const v = j.voices().find((x) => x.name === sheet.querySelector("[name=voice]").value); if (v) j.sample(v); }
    else if (what === "online" || what === "local") j.allow(what);
    else if (what === "forget") { j.set("handsfree", false); j.hush(); j.set("ears", null); }
    else if (what === "check") {
      checking = j.prefs.engine;
      redraw();
      try { const r = await post("/engines/check", { id: checking }); if (Array.isArray(r)) engines = r; else if (r?.id) engines = engines.map((x) => (x.id === r.id ? r : x)); else engines = await api("/engines"); } catch (err) { problem = err.message; engines = null; }
      checking = null;
      redraw();
    }
  });
}
