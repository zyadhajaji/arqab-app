// What the /pulse snapshot means, as plain data. No DOM in here, so node can test it.
// A family is one chat (or one swarm) with everyone working for it.
import { bySlug } from "../api.js";
import { agentName } from "../brain/sense.js";
import { dur } from "../pulse.js";
import { WANTS } from "./ask.js";

// The agents that finished with a question to you (lib/needs.js keeps it). They count under "needs you", not as finished.
export const asks = new Set();
// The chats whose question you answered: their log still says that they wait, and nobody has to answer again (lib/needs.js keeps it too).
export const told = new Set();
const RANK = { waiting: 0, stuck: 1, working: 3, answered: 4, your_turn: 4, stopped: 5, done: 6, lost: 6, idle: 7 };
const LIVE = new Set(["working", "waiting", "stuck"]);
// The log can't tell "dead" from "quiet". After an hour of silence we stop calling it running.
export const LOST_AFTER = 3600;

const base = (p) => String(p || "").split(/[\\/]/).filter(Boolean).pop() || "";
// Never the prompt itself: "Goal: say the price. Result: ..." reads "Say the price".
export function nameOf(a) {
  const own = a.kind === "subagent" ? a.description || a.title || a.agent_type : a.title || base(a.cwd);
  return own ? agentName({ kind: a.kind, title: own }, a.project ? bySlug(a.project)?.name || a.project : "") : a.kind === "subagent" ? "Unnamed agent" : "Untitled chat";
}
export const projectOf = (a) => (a.project ? bySlug(a.project) || { slug: a.project, name: a.project } : null);
export const areaOf = (a) => (a.project ? bySlug(a.project)?.category || "" : "");

// ---------- what an agent is doing, in words ----------
// The server says it in `doing` ({verb, text, object, kind, since, image?}). An older server only gives the tool and
// what it was used on, so the same thing is worked out from those.
const VERB = {
  Read: "Reading", NotebookRead: "Reading", Edit: "Changing", MultiEdit: "Changing", NotebookEdit: "Changing", Write: "Writing",
  BashOutput: "Checking a command", KillShell: "Stopping a command", TaskOutput: "Checking a command",
  Grep: "Searching for", Glob: "Looking for", WebFetch: "Reading", WebSearch: "Searching the web for", Task: "Sending out a helper:", Agent: "Sending out a helper:",
  TodoWrite: "Updating its plan", TaskCreate: "Updating its plan", TaskUpdate: "Updating its plan", Skill: "Using the skill", ToolSearch: "Looking for a tool:",
  AskUserQuestion: "Asking you", ExitPlanMode: "Showing you its plan", SendMessage: "Writing to", SubagentHandback: "Handing in its result", SendUserFile: "Sending you a file",
};
const KIND = { Read: "read", NotebookRead: "read", Edit: "write", MultiEdit: "write", NotebookEdit: "write", Write: "write", Grep: "search", Glob: "search", ToolSearch: "search", WebSearch: "search", WebFetch: "browse", Task: "message", Agent: "message", SendMessage: "message", SubagentHandback: "message", SendUserFile: "message", AskUserQuestion: "wait", ExitPlanMode: "wait" };
export const KINDS = ["read", "write", "run", "test", "browse", "look", "search", "think", "wait", "message"];
const SHELL = new Set(["Bash", "PowerShell"]), PICTURE = /\.(?:png|jpe?g|webp|gif|avif)$/i, FILE = /[\w.@$-]+\.[A-Za-z][\w]{0,9}(?=$|[\s'"`:;,)|&<>])/;
const fileIn = (s) => FILE.exec(s)?.[0].replace(/^-+/, "") || "";

// A command line, said the way a person would. Only what the words themselves show; anything else is "Running a command".
export function shellWords(cmd) {
  const c = String(cmd || "").trim(), is = (re) => re.test(c), file = fileIn(c), on = (verb, other) => (file ? `${verb} ${file}` : other);
  if (!c) return { kind: "run", text: "Running a command" };
  if (is(/^(?:until|while|for)\b[\s\S]*\b(?:sleep|grep -q)|^sleep\b/)) return { kind: "run", text: "Waiting for a job to finish" };
  if (is(/\b(?:cargo(?:\.ps1 \S+)? (?:test|nextest)|npm (?:run )?test|pytest|vitest|jest|node --test|go test)\b|\.test\.m?[jt]sx?\b/)) return { kind: "test", text: on("Testing with", "Running the tests").replace(/^Testing with (?!.*\.test\.).*/, "Running the tests") };
  const out = /(?:^|\s)(?:cat|tee|echo|printf)\b[^|;]*?>{1,2}\s*["']?([^\s"'<;|&]+)/.exec(c)?.[1]?.split(/[\\/]/).pop();
  if (out && out !== "null") return { kind: "write", text: `Writing ${out}`, object: out };
  if (is(/^(?:sed|perl) -[a-z]*i\b/)) return { kind: "write", text: file ? `Changing ${file}` : "Changing files", object: file };
  if (is(/\bcargo(?:\.ps1 \S+)? (?:build|check|clippy)\b|\bnpm run build\b|\btsc\b/)) return { kind: "run", text: "Building the program" };
  if (is(/\b(?:shot|shoot|screenshot)\w*\.(?:mjs|js|py)\b|--screenshot/)) return { kind: "run", text: "Taking pictures of the screen" };
  if (is(/^(?:rg|grep|find|fd|Select-String)\b/)) return { kind: "search", text: on("Searching in", "Searching the files") };
  if (is(/^(?:cat|head|tail|sed -n|less|Get-Content)\b/)) return { kind: "read", text: on("Reading", "Reading files"), object: file };
  if (is(/^(?:ls|dir|tree|du|df|Get-ChildItem|wc|stat)\b/)) return { kind: "read", text: "Looking through folders" };
  if (is(/^git (?:status|diff|log|show)\b/)) return { kind: "read", text: "Reading what changed" };
  if (is(/^(?:mkdir|cp|mv|robocopy|Copy-Item|New-Item)\b/)) return { kind: "run", text: "Moving files into place" };
  if (is(/^(?:curl|Invoke-WebRequest)\b/)) return { kind: "browse", text: "Asking a server" };
  if (is(/^(?:python3?|node|pwsh|bash|ruby)\b/)) return { kind: "run", text: on("Running", "Running a script") };
  return { kind: "run", text: "Running a command" };
}
export function toolWords(tool, target) {
  if (!tool) return "";
  if (SHELL.has(tool)) return shellWords(target).text;
  if (tool === "Glob" && !/[A-Za-z]/.test(target || "")) return "Looking through the files";
  if (["read", "write"].includes(KIND[tool])) target = base(target);
  if (tool === "Read" && PICTURE.test(target || "")) return `Looking at ${target}`;
  const mcp = /^mcp__(.+?)__(.+)$/.exec(tool), verb = mcp ? `Using ${mcp[2].replace(/_/g, " ")}` : VERB[tool] || `Using ${tool.replace(/_/g, " ")}`;
  if (tool === "Grep") return plainSearch(`${verb} ${target || ""}`.trim());
  return target && !/^(?:SendMessage|SubagentHandback)$/.test(tool) ? `${verb} ${target}` : tool === "SendMessage" ? "Writing to another agent" : verb;
}
// "Searching for TODO|decide|wait" is a pattern, not a sentence: "Searching for TODO, decide or wait".
export function plainSearch(t) {
  const m = /^((?:Searching|Looking) for) (.+)$/.exec(t);
  if (!m || !/[|\\^$*+?[\]()]/.test(m[2])) return t;
  const words = [...new Set(m[2].split("|").map((w) => w.replace(/\\[a-zA-Z]/g, " ").replace(/[\\^$*+?.[\](){}]/g, " ").replace(/\s+/g, " ").trim()).filter(Boolean))];
  if (!words.length) return "Searching the files";
  const few = words.slice(0, 3);
  return `${m[1]} ${words.length > 3 ? `${few.join(", ")} and more` : few.length > 1 ? `${few.slice(0, -1).join(", ")} or ${few.at(-1)}` : few[0]}`;
}
const lower = (s) => s.charAt(0).toLowerCase() + s.slice(1);

// One thing it handled: what kind, in words, on what. `cmd` is the real command line, where there was one.
export function thing(tool, target) {
  if (!tool) return { kind: "think", text: "Thinking", object: "" };
  if (SHELL.has(tool)) { const s = shellWords(target); return { object: "", ...s, cmd: target || "" }; }
  const kind = tool === "Read" && PICTURE.test(target || "") ? "look" : KIND[tool] || (/browser|navigate|tab|page|preview|screenshot|computer/i.test(tool) ? "browse" : "run");
  return { kind, text: toolWords(tool, target), object: kind === "message" ? "" : ["read", "write", "look"].includes(kind) ? base(target) : target || "" };
}
// A picture is only ever loaded from Arqab itself.
export const ownImage = (src) => (typeof src === "string" && (/^\/(?!\/)[^\\]*$/.test(src) || /^data:image\/(?:png|jpeg|webp);/.test(src)) ? src : null);

// What it is on right now. In a state other than working, it is the last thing it had in hands.
export function act(a, state = a.state) {
  const d = a.doing, mine = thing(a.last_tool, a.last_target);
  const thinking = !d && state === "working" && /think/i.test(a.reason || "");
  if (thinking) return { kind: "think", text: "Thinking", object: "", since: null, image: null };
  if (!d?.kind || !KINDS.includes(d.kind)) return { ...mine, since: null, image: null };
  const words = (d.text && plainSearch(d.text)) || [d.verb, d.object].filter(Boolean).join(" ") || mine.text;
  return { kind: d.kind, text: words.charAt(0).toUpperCase() + words.slice(1), object: d.object || (d.kind === mine.kind ? mine.object : "") || "", cmd: ["run", "test", "search", "read", "write"].includes(d.kind) ? mine.cmd : "", since: d.since ?? null, image: ownImage(d.image) };
}

// `perm` is the prompt Claude Code's hook reported, when there is one; without it "approval" is a guess from the log.
export function doing(a, state = a.state, perm = null) {
  const last = a.last_tool || a.doing ? act(a, state).text : "";
  if (state === "waiting") {
    if (perm) return `Wants to ${WANTS[perm.tool] || `use ${perm.tool}`}`;
    if (/question/i.test(a.reason || "") || a.last_tool === "AskUserQuestion") return "Asked you a question";
    if (/^waiting for your/i.test(last)) return last; // the server knows what for
    return last ? `Probably waiting for your OK: ${lower(last)}` : "Probably waiting for your OK";
  }
  if (state === "stopped") return "Stopped";
  if (state === "answered") return "You answered it";
  if (asks.has(a.id)) return "Waiting for your reply";
  if (state === "stuck") return last ? `No sign of life since ${lower(last)}` : "No sign of life";
  if (state === "your_turn") return "Finished its turn";
  if (state === "done") return "Finished";
  if (state === "lost") return "Went silent, probably closed";
  if (state === "idle") return "Idle";
  if (!a.doing && /think/i.test(a.reason || "")) return "Thinking";
  return last || "Working";
}

// ---------- the steps we have seen ----------
// The snapshot only carries the last events of everybody together, so each agent's own are kept while the page is open.
const steps = new Map(), KEEP = 200;
export function remember(p) {
  for (const e of [...(p?.events || [])].reverse()) {
    if (!e.agent) continue;
    const mine = steps.get(e.agent) || steps.set(e.agent, []).get(e.agent), k = `${e.at}|${e.kind}|${e.text}`;
    if (mine.some((x) => x.k === k)) continue;
    mine.push({ ...e, k });
    if (mine.length > KEEP) mine.shift();
  }
}
export const stepsOf = (id) => steps.get(id) || [];
const known = (t) => t in VERB || SHELL.has(t) || t.startsWith("mcp__");
const SAID = [[/^(?:Chang|Writ|Edit)/, "write"], [/^Read/, "read"], [/^Looking at/, "look"], [/^(?:Search|Looking for)/, "search"], [/^Test/, "test"], [/^(?:Open|Brows)/, "browse"]];
// One line of the stream as a thing it handled. A newer server writes the words itself ("Reading pulse.rs").
export function stepOf(e) {
  if (e.doing?.text && KINDS.includes(e.doing.kind)) return { kind: e.doing.kind, text: plainSearch(e.doing.text), object: e.doing.object || "" };
  const t = String(e.text || "").trim(), m = /^([A-Za-z_][\w-]*)\s*[:·(]?\s*([\s\S]*)$/.exec(t);
  if (m && known(m[1])) return thing(m[1], m[2].replace(/\)$/, ""));
  if (/^[A-Z][a-z]+ing\b/.test(t)) return { kind: SAID.find(([re]) => re.test(t))?.[1] || "run", text: plainSearch(t), object: fileIn(t) };
  return m && !m[2] ? thing(m[1], "") : { kind: "run", text: t ? `On ${t}` : "Using a tool", object: "" };
}
// Files it touched in those steps, newest first: { name, how: "write" | "read" | "look" }.
export function filesOf(list) {
  const out = new Map();
  for (const e of [...list].reverse()) {
    if (e.kind !== "tool") continue;
    const t = stepOf(e);
    if (!t.object || !["read", "write", "look"].includes(t.kind)) continue;
    const was = out.get(t.object);
    if (!was) out.set(t.object, { name: t.object, how: t.kind });
    else if (t.kind === "write") was.how = "write";
  }
  return [...out.values()];
}

// ---------- who stands where ----------
// Leads sit at the front, everyone they sent stands behind them, whoever needs you steps out. Places follow the start
// time and never the state, so nobody jumps around while you are looking.
export function cast(fams, needs = []) {
  const at = (f) => Math.min(...[f.own, ...f.kids].filter(Boolean).map((a) => a.started || Infinity));
  const leads = [], posts = [], forward = needs.map((n) => ({ id: n.mission ? `m:${n.id}` : n.id, need: n, lead: null })), out = new Map(forward.map((x) => [x.id, x]));
  for (const f of [...fams.live].sort((x, y) => at(x) - at(y) || (x.id < y.id ? -1 : 1))) {
    const kids = f.rows.filter((a) => a !== f.own).sort((x, y) => (x.started || Infinity) - (y.started || Infinity) || (x.id < y.id ? -1 : 1));
    const lead = kids.length ? { id: `l:${f.id}`, fam: f, a: f.own, kids: kids.length, done: f.done } : null;
    if (lead) leads.push(lead);
    const mine = f.own && out.get(f.own.id);
    if (mine) mine.lead = lead;
    else if (!lead && f.own) posts.push({ id: f.own.id, a: f.own, fam: f, lead: null });
    for (const a of kids) { const x = out.get(a.id); if (x) x.lead = lead; else posts.push({ id: a.id, a, fam: f, lead }); }
  }
  return { leads, posts, forward };
}
// The biggest stands that let everyone fit. Rows further back are a little smaller and hold more.
// Returns { w, h, rows: [{ n, s, y }] } in screen pixels, back row first.
export function seats(count, W, H, { max = 620, tall = 0.7, gap = 26, back = 0.84, low = 0.5 } = {}) {
  if (!count) return { w: 0, h: 0, rows: [] };
  let best = null;
  for (let R = 1; R <= Math.min(count, 7); R++) {
    const s = Array.from({ length: R }, (_, i) => (R === 1 ? 1 : back + ((1 - back) * i) / (R - 1))), sum = s.reduce((a, b) => a + b, 0), gy = Math.max(12, gap * 0.8);
    for (let w = Math.min(max, W); w >= 96; w -= 4) {
      const fit = s.map((k) => Math.floor((W + gap) / (w * k + gap)));
      if (fit.reduce((a, b) => a + b, 0) < count) continue;
      const room = (H - (R - 1) * gy) / sum, h = Math.min(w * tall, room);
      if (h < w * low) continue;
      const score = w * Math.sqrt(h);
      if (!best || score > best.score) best = { score, w, h, s, fit, gy };
      break;
    }
  }
  if (!best) { const cols = Math.max(1, Math.round(Math.sqrt((count * W) / Math.max(H, 1) / 1.6))), R = Math.ceil(count / cols); best = { w: (W + gap) / cols - gap, h: Math.max(40, H / R - 12), s: Array(R).fill(1), fit: Array(R).fill(cols), gy: 12 }; }
  const n = best.s.map(() => 0);
  // Even rows, the front ones a little shorter: nobody stands alone at the front while the back is crowded.
  for (let left = count; left > 0; left--) { let at = 0; for (let i = 1; i < n.length; i++) if (n[i] < best.fit[i] && (n[at] >= best.fit[at] || n[i] / best.fit[i] < n[at] / best.fit[at])) at = i; n[at]++; }
  const used = best.s.reduce((a, k) => a + k * best.h, 0) + (n.length - 1) * best.gy;
  let y = Math.max(0, (H - used) * 0.5);
  return { w: best.w, h: best.h, rows: n.map((c, i) => { const r = { n: c, s: best.s[i], y }; y += best.s[i] * best.h + best.gy; return r; }) };
}

// ---------- stopped ----------
// The log of a stopped agent simply ends, which looks like "stuck". The stop event is what tells them apart.
export function stoppedIds(p, swarm = null) {
  const out = new Set(), at = new Map(), only = new Map();
  for (const e of p.events || []) if (e.kind === "stopped" && !(at.get(e.agent) >= e.at)) { at.set(e.agent, e.at); if (e.text === "You pressed stop") only.set(e.agent, e.at); else only.delete(e.agent); }
  const killed = new Map((swarm?.missions || []).filter((m) => m.state === "killed" && m.ended).map((m) => [m.id, m.ended]));
  for (const a of p.agents || []) {
    const t = at.get(a.id) ?? (a.kind !== "subagent" ? killed.get(a.mission) : null);
    if (t == null) continue;
    // Pressing Stop is only asking: until its log ends, a chat that may not have heard it is not called stopped.
    if (only.get(a.id) === t && LIVE.has(a.state)) continue;
    const ended = !["working", "waiting"].includes(a.state);
    // One closing line may still be written after a stop. Anything later means it was started again.
    if (a.updated <= t + (ended ? 120 : 5)) out.add(a.id);
  }
  return out;
}

export function stateOf(a, stopped) {
  if (stopped?.has(a.id)) return "stopped";
  if (a.state === "stuck" && (a.age ?? 0) > LOST_AFTER) return "lost";
  if (a.state === "waiting" && told.has(a.id)) return "answered";
  // Nobody has to answer a mission: its chat ending means it is finished.
  if (a.state === "your_turn" && (a.mission || a.kind === "subagent")) return "done";
  return a.state;
}

// ---------- families ----------
// `keep`: ids just stopped that stay on the wall for a moment, so their thread can be seen snapping.
export function families(p, { swarm = null, keep = new Set() } = {}) {
  const agents = (p?.agents || []).filter((a) => a?.id), byId = new Map(agents.map((a) => [a.id, a]));
  const stopped = stoppedIds(p || {}, swarm), missions = new Map((swarm?.missions || []).map((m) => [m.id, m]));
  const st = (a) => stateOf(a, stopped), live = (a) => LIVE.has(st(a)) || keep.has(a.id);
  const fams = new Map();
  const fam = (id, head) => fams.get(id) || fams.set(id, { id, head, own: null, kids: [] }).get(id);
  for (const a of agents) {
    let top = a, hops = 0;
    while (top.parent && byId.has(top.parent) && hops++ < 8) top = byId.get(top.parent);
    const group = missions.get(top.mission)?.swarm;
    if (group) {
      const size = swarm.missions.filter((m) => m.swarm === group).length;
      fam(`swarm:${group}`, { title: missions.get(top.mission)?.swarm_title || `Group of ${size}`, project: top.project, swarm: group }).kids.push(a);
    } else if (a === top && !a.parent) {
      const f = fam(a.id, a);
      f.head = f.own = a;
    // The chat behind these sub-agents isn't in the snapshot (its log is older than the window).
    } else fam(top.parent || top.id, { title: null, project: a.project, missing: true }).kids.push(a);
  }
  const rank = (a) => (keep.has(a.id) ? RANK.working : a.slow && st(a) === "working" ? 2 : RANK[st(a)] ?? 9);
  const order = (x, y) => rank(x) - rank(y) || (x.started || 0) - (y.started || 0) || (x.id < y.id ? -1 : 1);
  const out = { live: [], turn: [], folded: [], idle: [], waiting: [], stopped };
  for (const f of fams.values()) {
    const rows = f.kids.filter(live).sort(order);
    f.done = f.kids.filter((a) => !live(a));
    f.project = f.head.project ?? f.kids.find((a) => a.project)?.project ?? null;
    const ownState = f.own && st(f.own);
    if (rows.length || (f.own && live(f.own))) {
      f.rows = f.own && ["working", "waiting", "stuck", "your_turn", "stopped", "answered"].includes(ownState) ? [f.own, ...rows] : rows;
      f.rank = Math.min(...f.rows.map(rank));
      f.started = Math.min(...f.rows.map((a) => a.started || Infinity));
      out.live.push(f);
    } else if (ownState === "your_turn" || ownState === "answered") out.turn.push(f.own);
    else if (f.kids.length || f.own?.mission || ownState === "stopped") out.folded.push(f);
    else out.idle.push(f.own);
  }
  out.live.sort((x, y) => x.rank - y.rank || x.started - y.started || (x.id < y.id ? -1 : 1));
  const last = (f) => Math.max(...[f.own, ...f.kids].filter(Boolean).map((a) => a.updated || 0));
  out.folded.sort((x, y) => last(y) - last(x));
  out.folded.forEach((f) => { f.updated = last(f); });
  out.turn.sort((x, y) => (y.updated || 0) - (x.updated || 0));
  out.waiting = agents.filter((a) => st(a) === "waiting").sort((x, y) => (x.updated || 0) - (y.updated || 0));
  out.running = agents.filter((a) => LIVE.has(st(a)));
  return out;
}

// Who is at work: one job for everything the owner asked for, with the helpers it sent out folded in. Whoever waits for you is not at
// work. The same count as `totals.running` in the pulse (src/pulse.rs, at_work). A job whose own log is gone stands in with its helper.
// Every number of agents at work in the app is the length of this list, or of the part of it that belongs to one project (`jobsOn`).
export function jobsAtWork(p, stopped = stoppedIds(p || {})) {
  const byId = new Map((p?.agents || []).map((a) => [a.id, a])), out = new Map();
  for (const a of p?.agents || []) {
    if (stateOf(a, stopped) !== "working") continue;
    const id = topOf(a, byId), j = out.get(id) || out.set(id, { id, a: byId.get(id) || a, kids: 0, speed: 0, project: null }).get(id);
    j.project ??= byId.get(id)?.project ?? a.project ?? null;
    j.speed += a.speed || 0;
    if (id !== a.id) j.kids++;
  }
  return [...out.values()];
}
// A helper counts for the project of the agent that sent it, wherever it reads.
export const jobsOn = (p, slug, stopped) => jobsAtWork(p, stopped).filter((j) => j.project === slug);
// "2 helpers, 1 at work", for the line under the agent that sent them.
export const kidsWords = (g) => (g.kids.length ? `${g.kids.length} helper${g.kids.length === 1 ? "" : "s"}${g.on ? `, ${g.on === g.kids.length ? "" : `${g.on} `}at work` : ""}` : "");
export const atWorkWords = (n) => `${n} agent${n === 1 ? "" : "s"} at work`;
// Who is on a project, helpers under the agent that sent them: [{ id, a, kids, on, state }]. `on`: how many of the helpers are at work.
// The state is "working" as long as anybody in it is, so these say the same as `jobsOn` does.
export function crewOf(p, slug, stopped = stoppedIds(p || {})) {
  const all = p?.agents || [], byId = new Map(all.map((a) => [a.id, a])), out = new Map();
  for (const a of all) {
    const id = topOf(a, byId), g = out.get(id) || out.set(id, { id, a: byId.get(id) || a, kids: [], on: 0, project: byId.get(id)?.project ?? null }).get(id);
    g.project ??= a.project ?? null;
    if (a !== g.a) { g.kids.push(a); if (stateOf(a, stopped) === "working") g.on++; }
  }
  return [...out.values()].filter((g) => g.project === slug).map((g) => ({ ...g, state: g.on ? "working" : stateOf(g.a, stopped) }));
}
export function topOf(a, byId) { let id = a.id, up = a.parent, hops = 0; while (up && hops++ < 8) { id = up; up = byId.get(up)?.parent; } return id; }

// ---------- a change ----------
// What became of an agent beside its state, or "": its change waits (that is in "needs you", lib/needs.js, and counted only there), it is
// in your project, or you took back the answer it went on with.
export function afterWords(id, swarm) {
  const m = id && swarm?.missions?.find((x) => x.id === id), at = m?.change_in;
  return m?.taken_back ? `You took your answer back${at ? `. Its change is still in ${at}` : ""}` : at ? `Its change is in ${at}` : m?.change_waits > 0 ? "Its change waits for you" : "";
}

// ---------- the godfather ----------
// How a stop can reach an agent: Arqab owns a mission's process; anything else only hears it through the hooks.
// The helper of a mission hears neither: it ends only with the agent that sent it (stopIt in lib/stop.js).
export const stopWay = (a, linked) => (a.mission ? (a.kind === "subagent" ? null : "mission") : linked ? "hook" : null);
export const slowWhy = (a) => a.slow_reason || (a.state === "stuck" ? `nothing new for ${dur(a.age)}` : "slower than the rest");

// ---------- the stream, in sentences ----------
export function sentence(e, a) {
  const who = (a && nameOf(a)) || e.title || "An agent", text = String(e.text || "").replace(/\s+/g, " ").trim();
  // The server may already have written the whole sentence.
  const rest = text.startsWith(who) && text.length > who.length ? text.slice(who.length).trim() : null;
  if (rest) return { who, rest };
  const more = text ? `: ${text}` : "";
  if (e.kind === "started") return { who, rest: "started" };
  if (e.kind === "finished") {
    const took = a?.started && (a.ended || e.at) - a.started;
    return { who, rest: took > 0 ? `finished in ${dur(took)}` : "finished" };
  }
  if (e.kind === "stopped") return { who, rest: `was stopped${more}` };
  if (e.kind === "stuck") return { who, rest: `went quiet${more}` };
  if (e.kind === "needs_you") return { who, rest: `needs you${more}` };
  if (e.kind === "tool") {
    return { who, rest: `is ${lower(stepOf(e).text)}` };
  }
  return { who, rest: text ? `said “${text.replace(/\*\*|__|`+|^#+\s*/g, "")}”` : "wrote something" };
}
// Several tool calls in a row by one agent read as one line, with a count.
export function stream(events, agents, max = 40) {
  const byId = new Map((agents || []).map((a) => [a.id, a])), out = [];
  for (const e of events || []) {
    const prev = out[out.length - 1];
    if (prev && prev.e.kind === "tool" && e.kind === "tool" && prev.e.agent === e.agent) { prev.more++; prev.first = e.at; continue; }
    if (out.length >= max) break;
    out.push({ e, first: e.at, more: 0, ...sentence(e, byId.get(e.agent)) });
  }
  // Keyed by its oldest call, so a growing run of calls updates its line instead of adding one.
  const seen = new Map();
  for (const l of out) { const k = `${l.e.kind}|${l.e.agent}|${l.first}`, c = seen.get(k) || 0; seen.set(k, c + 1); l.key = `${k}|${c}`; }
  return out;
}

export const money = (v) => (v == null ? null : v > 0 && v < 0.005 ? "<$0.01" : `$${v < 10 ? v.toFixed(2) : Math.round(v).toLocaleString("en-US")}`);
// What a launch will do, before it is made.
export function plan(count, limits, running) {
  const max = limits?.max_parallel;
  if (!count || max == null || running == null) return null;
  const now = Math.min(count, Math.max(0, max - running));
  return { now, queued: count - now, max, running };
}
