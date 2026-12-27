// The two slower feeds beside the pulse: /control (can we reach Claude Code?) and /swarm (what Arqab started),
// and every action on an agent. Screens read `link`; nothing else calls these endpoints.
import { AuthError, api, post } from "../api.js";
import { closeSheet, confirmDialog, openSheet, toast } from "../ui.js";
import { esc, n } from "../util.js";
import { every } from "./dom.js";
import { jobsAtWork, nameOf, stopWay } from "./model.js";

export const link = { control: null, swarm: null, swarmError: "", controlError: "" };
const subs = new Set();
const tell = () => { for (const s of subs) { if (s.root.isConnected) s.fn(); else subs.delete(s); } };

// An answer that was waved away, or a chat whose last words were read: the screens look again.
globalThis.document?.addEventListener?.("arqab:needs", () => tell());

async function read(path) {
  try { return [await api(path), ""]; } catch (e) {
    if (e instanceof AuthError) { location.href = "/login"; throw e; }
    return [null, e.status === 404 ? "missing" : e.message];
  }
}
export async function refresh() {
  const [[control, ce], [swarm, se]] = await Promise.all([read("/control"), read("/swarm")]);
  // A failed read keeps the last good answer on screen, next to the reason it is old.
  Object.assign(link, { control: control || link.control, controlError: ce, swarm: swarm || link.swarm, swarmError: se });
  tell();
}
export function watch(fn, root) {
  subs.add({ fn, root });
  every(4000, root, () => refresh().catch(() => {}));
  if (link.swarm || link.control) fn();
}

export const linked = () => !!link.control?.linked;
export const permFor = (a) => link.control?.permissions?.find((p) => p.session === a.id) || null;
// Asked to stop, but it hasn't reached its next step yet.
export const stopping = (a) => !!link.control?.stops?.some((s) => s === a.id || s === a.parent);
export const missionOf = (a) => link.swarm?.missions?.find((m) => m.id === a.mission) || null;

const failed = (e) => toast(e.message, { error: true });
export async function act(fn, ok) {
  try { const r = await fn(); if (ok) toast(ok); await refresh(); return r ?? true; } catch (e) { failed(e); return null; }
}
// When a chat was asked, so a stop it never heard is not called "Stopping" for ever.
const askedAt = new Map(), DEAF = 60000;
export const asked = (id) => askedAt.set(id, Date.now());
// "Stop", "Stopping", or after a minute without an end "Not stopped yet": then only its own window can end it.
export function stopState(a) {
  if (!stopping(a)) { askedAt.delete(a.id); return { word: "Stop", wait: false, deaf: false }; }
  if (!askedAt.has(a.id)) askedAt.set(a.id, Date.now());
  const deaf = Date.now() - askedAt.get(a.id) > DEAF;
  return { word: deaf ? "Not stopped yet" : "Stopping", wait: !deaf, deaf };
}
const halt = (a) => (stopWay(a, linked()) === "mission" ? post("/swarm/kill", { id: a.mission }) : post("/control/stop", { session: a.id }).then((r) => { asked(a.id); return r; }));

export async function stopAgent(a) {
  const way = stopWay(a, linked()), who = nameOf(a);
  if (!way) return false;
  const yes = await confirmDialog({
    title: `Stop “${who}”?`, yes: "Stop it", no: "Keep it running", danger: true,
    text: way === "mission" ? "It ends right away. Files it already changed stay as they are, and you can run it again." : "It is told to end before its next step. Files it already changed stay as they are. A chat that was open before Stop was turned on may not hear it: then press Esc in its own window.",
  });
  return yes ? !!(await act(() => halt(a), way === "mission" ? `${who} is stopped.` : `${who} was asked to stop. It ends before its next step.`)) : false;
}
// Ending a check costs nothing, so it needs no question.
export const killMission = (m) => (m.checking ? act(() => post("/swarm/kill", { id: m.id }), "Check skipped. It counts as not verified.") : confirmDialog({ title: `Stop “${m.title}”?`, yes: "Stop it", no: "Keep it running", danger: true, text: "It ends right away. Files it already changed stay as they are, and you can run it again." })
  .then((yes) => yes && act(() => post("/swarm/kill", { id: m.id }), `${m.title} is stopped.`)));

// Everything that "Stop all" would end, and what it can't reach. Missions in line are in it too, or they would start as soon as a place
// comes free. Whoever waits for your answer is not at work, so it stays.
export function allAtWork(p, swarm = link.swarm, hooks = linked()) {
  const ms = (swarm?.missions || []).filter((m) => m.state === "queued" || m.state === "running").reverse(), jobs = jobsAtWork(p), kids = (id) => jobs.find((j) => j.a.mission === id)?.kids || 0;
  const can = ms.map((m) => ({ name: m.title, kids: kids(m.id), how: m.state === "queued" ? "waits" : "now", mission: m.id, after: m.after || [] })), cant = [];
  for (const { a, kids } of jobs) if (!a.mission) (hooks ? can : cant).push({ name: nameOf(a), kids, how: "asked", id: a.id });
  return { can: can.sort((x, y) => (y.how === "waits") - (x.how === "waits")), cant };
}
const ENDS = { waits: "has not started yet", now: "ends right away", asked: "is asked to end before its next step" };
// Shows exactly who will be stopped, then stops exactly those: each one by name, never whoever is at work by then.
export function stopAll(p) {
  const { can, cant } = allAtWork(p), row = (x) => `<li><b>${esc(x.name)}</b> <span class="meta">${x.how === "asked" && cant.includes(x) ? "" : ENDS[x.how]}${x.kids ? `${cant.includes(x) ? "" : ", "}with ${n(x.kids, "helper")}` : ""}</span></li>`;
  const d = openSheet({
    title: can.length ? `Stop ${can.length === 1 ? "this one" : `these ${can.length}`}?` : "None of these can be stopped from here", cls: "v-agents confirm agents-stop",
    body: `${can.length ? `<ul class="rows">${can.map(row).join("")}</ul><p class="hint">Files they already changed stay as they are.</p>` : ""}${cant.length ? `<p class="hint">${can.length ? "These keep running" : "Arqab did not start them"}. To stop one, press Esc in its own window.</p><ul class="rows">${cant.map(row).join("")}</ul>` : ""}`,
    foot: `<button class="ghost" type="button" data-close>${can.length ? "Keep them running" : "Close"}</button>${can.length ? `<button class="btn danger" type="submit">Stop ${can.length === 1 ? "it" : `all ${can.length}`}</button>` : ""}`,
  });
  d.querySelector("form").addEventListener("submit", async (e) => {
    e.preventDefault();
    closeSheet();
    const end = (x) => (x.mission ? post("/swarm/kill", { id: x.mission }) : post("/control/stop", { session: x.id }).then(() => asked(x.id)));
    // Those in line first, or a free place would start them.
    const done = [...await Promise.allSettled(can.filter((x) => x.how === "waits").map(end)), ...await Promise.allSettled(can.filter((x) => x.how !== "waits").map(end))];
    // One that ended by itself in the meantime is over as well.
    const bad = done.filter((r) => r.status === "rejected" && r.reason.status !== 409), soft = can.filter((x) => x.how === "asked").length;
    toast(bad.length ? `${bad.length} would not stop: ${bad[0].reason.message}` : soft ? `Stopped ${can.length - soft}, asked ${soft} to stop.` : `Stopped ${can.length}.`, { error: !!bad.length });
    refresh().catch(() => {});
  });
}

// Said once per screen, plainly, with the command to copy.
export const hooksNote = () => `<details class="fold"><summary><h2>Turn on Stop, messages and approvals</h2></summary><div class="fold-in"><p>Arqab can see chats it didn’t start, but Claude Code has not let it act on them yet. If you never set that up, run this once in a terminal. The buttons unlock at a chat’s next step.</p>
  <p class="ag-cmd"><code>arqab hooks install</code><button class="chip" type="button" data-copy="arqab hooks install">Copy</button></p></div></details>`;
