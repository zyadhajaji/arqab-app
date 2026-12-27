// The rules the watchdog follows, written as a sentence you can edit, how the missions did, and who was stopped.
import { api, post } from "../api.js";
import { dur } from "../pulse.js";
import { ago, enc, esc } from "../util.js";
import { html, off, show, text } from "./dom.js";
import { act, killMission, link, linked, stopAll } from "./link.js";
import { nameOf, sentence } from "./model.js";
import { markOf, scoreHtml } from "./swarms.js";

export const limitsHtml = `<div class="god">
  <p class="god-off hint"></p>
  <form class="god-rules" hidden>
    <p>Run at most <input class="god-in num" name="max_parallel" type="number" min="1" max="24" inputmode="numeric" aria-label="Most agents at once"> agents at once.
    Call one slow when it is quiet for <input class="god-in num" name="idle_minutes" type="number" min="1" max="240" inputmode="numeric" aria-label="Minutes of quiet before an agent is slow"> minutes or has run for more than <input class="god-in num" name="max_minutes" type="number" min="1" max="1440" inputmode="numeric" aria-label="Most minutes an agent may run"> minutes.
    Start no more of a group once it used <input class="god-in god-big num" name="swarm_tokens" type="number" min="0" max="1000000000" step="1000" inputmode="numeric" aria-label="Most tokens for one group, 0 for no limit"> tokens (0 is no limit). If the plan’s limit is reached and nobody says until when, wait <input class="god-in num" name="quota_pause_minutes" type="number" min="1" max="1440" inputmode="numeric" aria-label="Minutes to wait after a plan limit"> minutes.</p>
    <p class="god-sw"><label><input type="checkbox" name="auto_kill"> Stop slow agents without asking me</label><label><input type="checkbox" name="retry_killed"> Give a stopped agent one more try</label><label class="god-away"><input type="checkbox" data-away> Ask me here when a chat needs permission or has a question</label></p><p class="hint">Then a chat that asks you something waits up to 10 minutes for your answer. Its own window shows it as still running; Esc there goes on without it.</p>
  </form>
</div>`;
export const scoreboardHtml = `<p class="god-score"></p><div class="god-sb"><div></div></div>`;
export const stoppedHtml = `<h3 class="god-kh" hidden>Who was stopped</h3><ul class="god-kills"></ul>`;

export function wireGod(root, getPulse) {
  const sb = root.querySelector(".god-sb"), fold = sb.closest("details");
  // Read when you open it: it only changes when a result has been checked.
  fold.addEventListener("toggle", async () => {
    if (!fold.open) return;
    try { html(sb.lastElementChild, scoreHtml(await api("/swarm/scoreboard"))); } catch (e) { html(sb.lastElementChild, `<p class="hint">${esc(e.message)}</p>`); }
  });
  const form = root.querySelector(".god-rules");
  form.addEventListener("submit", (e) => { e.preventDefault(); document.activeElement?.blur(); });
  form.addEventListener("change", async (e) => {
    const i = e.target, was = link.swarm?.limits?.[i.name];
    if (i.matches("[data-away]")) { if (!await act(() => post("/control/away", { on: i.checked }), i.checked ? "Prompts and questions now come here first." : "Prompts and questions stay in their own window.")) i.checked = !i.checked; return; }
    const v = i.type === "checkbox" ? i.checked : i.valueAsNumber;
    if (i.type === "number" && (!i.validity.valid || !Number.isInteger(v))) { i.value = was ?? ""; return; }
    // The server may count retries as a number; send back the same kind it gave.
    if (!await act(() => post("/swarm/limits", { [i.name]: typeof was === "number" && typeof v === "boolean" ? +v : v }), "Saved.")) { if (i.type === "checkbox") i.checked = !!was; else i.value = was ?? ""; }
  });
  root.addEventListener("click", (e) => {
    if (e.target.closest("[data-stop-all]")) stopAll(getPulse());
    else if (e.target.closest("[data-clear]")) act(() => post("/swarm/clear", {}), "Finished ones are cleared from the list.");
    const m = e.target.closest("[data-kill], [data-again]"), id = m?.dataset.kill || m?.dataset.again;
    const mission = id && link.swarm?.missions.find((x) => x.id === id);
    if (mission && m.dataset.kill) killMission(mission);
    else if (mission) act(() => post("/swarm/retry", { id }), `${mission.title} is back in line.`);
  });
}

export const missionWord = (m) => markOf(m).word;
export function patchGod(root, p) {
  const q = (s) => root.querySelector(s), s = link.swarm;
  show(q(".god-rules"), s);
  show(q(".god-off"), !s || !s.available || link.swarmError);
  text(q(".god-off"), !s ? (link.swarmError === "missing" ? "This version of Arqab can’t start or stop agents yet." : link.swarmError || "Reading the rules.") : link.swarmError ? `These may be old: ${link.swarmError}` : "Claude Code wasn’t found on this computer, so Arqab can’t start agents.");
  const away = q("[data-away]");
  off(away, !linked());
  if (document.activeElement !== away) away.checked = !!link.control?.away;
  if (s) for (const i of root.querySelectorAll(".god-rules [name]")) {
    const v = s.limits?.[i.name];
    show(i.closest("label") || i, v !== undefined);
    if (document.activeElement === i) continue;
    if (i.type === "checkbox") i.checked = !!v; else if (i.value !== String(v ?? "")) i.value = v ?? "";
  }
  const c = s?.score, count = (v, w) => (v ? `<b>${v}</b> ${w}` : "");
  html(q(".god-score"), c ? [count(c.done, "done"), count(c.failed, "failed"), count(c.killed, "stopped"), c.median_secs != null ? `<b>${dur(c.median_secs)}</b> is the usual run` : ""].filter(Boolean).map((x) => `<span>${x}</span>`).join("") || "Nothing has finished yet." : "");
  // Who was stopped, and why: missions keep their reason; other agents leave a line in the stream.
  const by = new Map((p?.agents || []).map((a) => [a.id, a]));
  const kills = [
    ...(s?.missions || []).filter((m) => m.state === "killed").map((m) => ({ id: m.id, who: m.title, why: m.reason || "no reason logged", at: m.ended, href: `#/agents/m/${enc(m.id)}` })),
    ...(p?.events || []).filter((e) => e.kind === "stopped" && !by.get(e.agent)?.mission).map((e) => ({ id: `${e.agent}@${e.at}`, who: by.has(e.agent) ? nameOf(by.get(e.agent)) : sentence(e).who, why: e.text || "asked to stop", at: e.at, href: `#/c/${enc(e.agent)}` })),
  ].sort((x, y) => (y.at || 0) - (x.at || 0)).slice(0, 5);
  show(q(".god-kh"), kills.length);
  html(q(".god-kills"), kills.length ? kills.map((k) => `<li><a href="${k.href}">${esc(k.who)}</a> <span class="meta">${esc(k.why)}${k.at ? `, ${ago(k.at)}` : ""}</span></li>`).join("") : "");
}
