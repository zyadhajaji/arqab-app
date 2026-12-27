// What was done last in a project, and what came out of the agents' chats. No page access, so node can test it.
import { apart, chatName } from "./sense.js";
import { cut, enc, plain } from "../util.js";
import { symbol } from "../money/format.js";

// The newest real work: { kind, title, at, href, live }. A chat of yours, an agent's finished job, a chat of an agent, or a note;
// what runs right now comes before all of it, your own chat first. A helper's work belongs to the chat that sent it, and a job
// that ended without a result is no work. `at` in seconds. Null when nothing was ever done here.
export function newestWork({ slug, rows = [], missions = [], agents = [], notes = [] }) {
  const by = new Map(missions.filter((m) => m.session).map((m) => [m.session, m]));
  const live = agents.filter((a) => a.project === slug && a.state === "working" && !a.parent).sort((a, b) => !!a.mission - !!b.mission || (b.started || 0) - (a.started || 0))[0];
  if (live) return { kind: live.mission ? "agent" : "chat", title: chatName(live.title), at: live.started, href: live.mission ? `#/agents/m/${enc(live.mission)}` : `#/c/${enc(live.id)}`, live: true };
  const { own, agents: ran } = apart(rows), chat = (kind) => (s) => ({ kind, title: chatName(s.title), at: s.updated_at, href: `#/c/${enc(s.id)}` });
  const all = [
    ...own.filter((s) => !by.has(s.id)).map(chat("chat")), ...ran.filter((s) => !by.has(s.id)).map(chat("agent")),
    ...missions.filter((m) => m.project === slug && m.result && m.ended).map((m) => ({ kind: "agent", title: chatName(m.title), at: m.ended, href: `#/agents/m/${enc(m.id)}`, ...(m.taken_back ? { back: true } : {}) })),
    // The date of a file says when it was touched, not when the note was made, so only a note's own date counts.
    ...notes.filter((m) => m.project === slug && m.created).map((m) => ({ kind: "note", title: plain(m.title), at: Math.max(m.created, (m.editable && m.updated) || 0), href: `#/brain?m=${enc(m.id)}` })),
  ].filter((x) => x.at);
  return all.sort((a, b) => b.at - a.at)[0] || null;
}

// The chats of agents, one line for each title: how often, when last, where it leads and what came out (`outcome`, src/outcome.rs). The newest first.
export function agentGroups(rows, missions = []) {
  const by = new Map(missions.filter((m) => m.session).map((m) => [m.session, m])), out = new Map();
  for (const s of [...rows].sort((a, b) => (b.updated_at || 0) - (a.updated_at || 0))) {
    const title = chatName(s.title), key = title.toLowerCase(), m = by.get(s.id), one = { id: s.id, at: s.updated_at, href: m ? `#/agents/m/${enc(m.id)}` : `#/c/${enc(s.id)}` };
    const told = m?.taken_back ? `You took your answer back${m.change_in ? `. Its change is still in ${m.change_in}` : ""}${m.outcome ? `. It wrote: ${m.outcome}` : ""}` : m ? (m.outcome ? m.outcome : m.ended ? `No result${m.reason ? `: ${cut(plain(m.reason), 120)}` : ""}` : "Still at work") : "";
    const g = out.get(key); if (!g) { out.set(key, { title, runs: [one], out: told }); continue; }
    g.runs.push(one); if (told && (!g.out || g.out === "Still at work")) g.out = g.out ? `Still at work. Last time: ${told}` : told;
  }
  return [...out.values()];
}

// "30 a month per bakery" in the currency Money counts in. Only an amount for a time or a thing, and only when it has no sign yet:
// a number of anything else stays a number.
const UNIT = "(?:a|an|per|each|every)\\s+(?:hour|day|week|month|year|season|site|shop|seat|user|customer|project|bakery)\\b", NUM = "\\d(?:[\\d.,]*\\d)?";
const BARE = new RegExp(`(?<![\\p{L}\\p{N}.,:/%€$£¥₹-]|[€$£¥₹]\\s|\\b[A-Z]{3}\\s)(${NUM})(?=(?:\\s+(?:to|or|-)\\s+${NUM})?\\s+${UNIT})|(?<=(?<![\\p{L}\\p{N}.,:/%€$£¥₹-]|[€$£¥₹]\\s|\\b[A-Z]{3}\\s)${NUM}\\s+(?:to|or|-)\\s+)(${NUM})(?=\\s+${UNIT})`, "gu");
export const withCurrency = (text, currency) => { const sign = symbol(currency); return sign ? String(text ?? "").replace(BARE, (x) => `${sign}${x}`) : String(text ?? ""); };
