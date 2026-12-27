// Agents: who is at work, starting one, and one result up close.
// The pieces are in lib/agents/; this file only ties each address to its screen.
import { core } from "../lib/api.js";
import { esc } from "../lib/util.js";
import { getMission, missionHtml, mountMission } from "../lib/agents/mission.js";
import { launchHtml, mountLaunch } from "../lib/agents/launch.js";
import { mountWall, wallHtml } from "../lib/agents/wall.js";

export async function agents(qs = "") {
  // Project names and areas colour the threads; the wall still works without them.
  await core().catch(() => {});
  return { html: wallHtml, after: (root) => mountWall(root, qs), title: "Agents" };
}
export async function launch(qs = "") {
  return { html: await launchHtml(qs), after: (root) => mountLaunch(root, qs), title: "Start an agent" };
}
export async function mission(id) {
  await core().catch(() => {});
  try {
    const m = await getMission(id);
    return { html: missionHtml(m), after: (root) => mountMission(root, m), title: m.title };
  } catch (e) {
    if (e.status !== 404 && e.status !== 400) throw e;
    return { html: `<div class="v-agents"><a class="back" href="#/agents">← Agents</a><div class="empty"><h1>This result isn’t here</h1><p>${esc(e.message)}. Finished ones can be cleared from the list, and then their page goes too.</p></div></div>`, title: "Result" };
  }
}
