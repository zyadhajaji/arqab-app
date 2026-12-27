// What the Mind is given and what it reacts to, worked out without touching the page so node can test it.
const plural = (c, w) => `${c} ${w}${c === 1 ? "" : "s"}`;

// How much of the Mind a project lights: its chats, the ones that are still warm counting most. A month without a word
// leaves about half; old work never goes fully dark.
export const weight = (chats, at, now) => (chats || 0) * (0.25 + 0.75 * Math.exp(-Math.max(0, now - (at || 0)) / (45 * 86400)));
export function mindData({ tree, projects }, now = Date.now() / 1000) {
  const areas = (tree || []).map((a) => ({ slug: a.id, name: a.name })), known = new Set(areas.map((a) => a.slug));
  const things = (projects || []).filter((p) => !p.hidden).map((p) => ({ slug: p.slug, name: p.name.replace(/\s*[([][^)\]]*[)\]]\s*/g, " ").trim() || p.name, area: (p.category || "").split("/")[0], fold: p.fold, work: weight(p.chats, p.last_chat_at || p.active_at, now) })).filter((p) => known.has(p.area));
  for (const a of areas) { const own = things.filter((p) => p.area === a.slug); a.work = own.reduce((t, p) => t + p.work, 0) || own.length; a.note = plural(own.length, "project"); }
  return { areas, projects: things };
}
// The project an answer's source stands for, when it names one.
export function cited(href) {
  const m = /^#\/(?:p\/([^/?]+)|brain\?(?:.*&)?project=([^&]+))/.exec(href || "");
  return m ? decodeURIComponent(m[1] || m[2]) : null;
}

export const eventKey = (e) => `${e.at}|${e.agent}|${e.kind}|${e.text}`;
// Which of these events are new and belong to a project. The first look fires nothing: that work is already old.
export function fresh(events, before) { return before ? events.filter((e) => e.project && !before.has(eventKey(e))) : []; }

// The sections and projects a few typed letters stand for, best first: the name itself, then a word that starts so, then any part.
export function places(q, sections, projects, max = 5) {
  const t = q.trim().toLowerCase();
  if (!t) return [];
  const rank = (name) => { const n = name.toLowerCase(); return n === t ? 0 : n.startsWith(t) ? 1 : n.split(/[^\p{L}\p{N}]+/u).some((w) => w.startsWith(t)) ? 2 : t.length > 2 && n.includes(t) ? 3 : 9; };
  return [...sections.map((s) => ({ ...s, kind: "Section", size: Infinity })), ...(projects || []).filter((p) => !p.hidden).map((p) => ({ name: p.name, href: `#/p/${encodeURIComponent(p.slug)}`, kind: "Project", size: p.chats || 0 }))]
    .map((x) => ({ x, r: rank(x.name) })).filter((o) => o.r < 9).sort((a, b) => a.r - b.r || b.x.size - a.x.size).slice(0, max).map(({ x }) => ({ name: x.name, href: x.href, kind: x.kind }));
}

// An agent's title as a person would write it. The server falls back to the first words of the prompt when a chat has no
// title: "Goal: say the price. Result: ..." becomes "Say the price", and instructions ("You are an agent ...") are no title at all.
export function agentName(a, project = "") {
  const raw = String(a.title || a.description || "").replace(/\s+/g, " ").trim();
  const goal = /^(?:goal|task)\s*:\s*(.+?)(?=[.;!?](?:\s|$)|\s+(?:result|done when|context)\s*:|$)/i.exec(raw)?.[1];
  const name = goal || (/^(you are|you're|act as|your (?:job|task|role))\b/i.test(raw) ? "" : raw);
  if (name) return name.charAt(0).toUpperCase() + name.slice(1);
  return `Untitled ${a.kind === "chat" ? "chat" : "agent"}${project ? ` in ${project}` : ""}`;
}

// A chat's name in a list. One that began with instructions has them as its title: "You are the CONTINUATION of the shop work"
// becomes "Continuation of the shop work", and "You are an agent ... Fix the search page." becomes "Fix the search page".
export function chatName(title) {
  const raw = String(title || "").replace(/\s+/g, " ").trim().replace(/([.?!]), with your answer$/, "$1 With your answer"), told = /^(?:you are|you're|act as)\s+(?:now\s+)?(?:(?:the|an?)\s+)?(.*)$/i.exec(raw);
  if (!told) return agentName({ kind: "chat", title: raw });
  const [who, ...rest] = told[1].split(/(?<=[.!?])\s+/), next = rest.find((s) => s.split(" ").length > 3 && !/^you\b/i.test(s));
  const name = next || (/^(?:[\w-]+ ){0,3}(?:agent|assistant|subagent|expert|engineer|designer|reviewer|researcher)\b/i.test(who) ? "" : who.replace(/\b[A-Z]{5,}\b/g, (w) => w.toLowerCase()));
  return agentName({ kind: "chat", title: name.replace(/\.$/, "") });
}

// Arqab gives the agents it starts folders of their own. Their chats fold into one line, so the owner's stand out.
export const byAgent = (s) => /\/(?:swarm\/desk|worktrees\/[0-9a-f]{8}|arqab\/build)(?:\/|$)/i.test(String(s.cwd || "").replace(/\\/g, "/"));
export const apart = (rows) => ({ own: rows.filter((s) => !byAgent(s)), agents: rows.filter(byAgent) });
// What that line says: how many, and the names of the first few, each once.
export function agentsLine(rows) {
  const names = [...new Set(rows.map((s) => chatName(s.title)).filter((t) => !/^Untitled/.test(t)))];
  return { count: `${plural(rows.length, "chat")} by your agents`, names: names.slice(0, 3).join(", ") };
}

// What an agent is doing, in everyday words: never the command, the path or the tool's own name.
export function doingNow(tool) {
  if (!tool) return "Thinking";
  if (/browser|chrome|computer/i.test(tool)) return "Using the browser";
  if (/^(bash|powershell|shell|exec)/i.test(tool)) return "Running a command";
  if (/^(read|view|notebookread)/i.test(tool)) return "Reading a file";
  if (/^(edit|write|multiedit|notebookedit|apply_patch)/i.test(tool)) return "Changing a file";
  if (/^(grep|glob|search|toolsearch|ls$)/i.test(tool)) return "Looking for something";
  if (/^web/i.test(tool)) return "Reading the web";
  if (/^(task|agent|sendmessage)/i.test(tool)) return "Directing other agents";
  return "Working";
}
