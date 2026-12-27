// Stopping an agent, from wherever it is shown: its sheet, the list, its chat, a question. The one way in is stopIt(a).
// When Arqab can't reach it, the press says so, says what does stop it, and offers to turn Stop on. It never sends you to another page.
import { post } from "./api.js";
import { asked, link, linked, missionOf, refresh, stopAgent, stopState } from "./agents/link.js";
import { nameOf, stopWay } from "./agents/model.js";
import { closeSheet, confirmDialog, openSheet, toast } from "./ui.js";
import { esc } from "./util.js";

// What the sheet says when there is no way to reach the agent yet. `on` is whether Claude Code was told about Arqab already.
export function stopWords(on) {
  return on
    ? { text: "Arqab can’t stop this chat for sure: no chat has reported in since Stop was turned on. To stop it now, press Esc in its own window.", more: "Arqab can also ask it. If the chat hears that, it ends before its next step.", yes: "Ask it to stop" }
    : { text: "Arqab can’t stop this chat from here: it was not started by Arqab. To stop it now, press Esc in its own window.", more: "Or turn Stop on, once. Arqab adds itself to Claude Code’s settings, and chats ask it before each step; messages and approvals work from then on too. This chat may not notice until it is started again.", yes: "Turn on and ask it" };
}
const DEAF = { text: "It was asked to stop and is still running, so it may not have heard. Press Esc in its own window: that always works.", more: "", yes: "Ask it again" };

export async function stopIt(a) {
  const who = nameOf(a), deaf = stopState(a).deaf;
  if (a.kind === "subagent" && a.mission) {
    // Only the agent Arqab started can be ended; its helpers go with it.
    const m = missionOf(a), yes = await confirmDialog({ title: `Stop “${m?.title || who}”?`, yes: "Stop them all", no: "Keep them running", danger: true, text: `“${who}” is a helper and can’t be stopped alone. This stops the agent that sent it, and all its helpers. Files already changed stay as they are.` });
    if (!yes) return false;
    try { await post("/swarm/kill", { id: a.mission }); toast(`${m?.title || who} is stopped.`); refresh().catch(() => {}); return true; } catch (e) { toast(e.message, { error: true }); return false; }
  }
  if (stopWay(a, linked()) && !deaf) return stopAgent(a);
  const on = link.control?.installed === true || linked(), w = deaf ? DEAF : stopWords(on);
  const d = openSheet({
    title: `Stop “${who}”?`, cls: "confirm", body: `<p>${esc(w.text)}</p>${w.more ? `<p class="hint">${esc(w.more)}</p>` : ""}<p class="error" role="alert" data-fail hidden></p>`,
    foot: `<button class="ghost" type="button" data-close>Keep it running</button><button class="btn danger" type="submit">${w.yes}</button>`,
  });
  d.querySelector("form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const go = d.querySelector("[type=submit]"), fail = d.querySelector("[data-fail]"); go.disabled = true;
    try {
      if (!on) await post("/control/hooks", { on: true });
      await post("/control/stop", { session: a.id });
      asked(a.id);
      closeSheet();
      toast(`${who} was asked to stop. If it is still running in a minute, press Esc in its own window.`, { ms: 9000 });
      refresh().catch(() => {});
    } catch (x) { go.disabled = false; fail.textContent = x.message; fail.hidden = false; }
  });
}
