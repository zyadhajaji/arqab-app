// A finished agent that ended with a question: finding it in what it wrote, and what a follow-up is told. No DOM, so node can test it.
import { plain, unmark } from "./util.js";

const ITEM = /^\s*(?:[-*+]|\d+[.)]|\(?[A-Da-d][.)])\s+(.*\S)\s*$/;
// { text, choices } when the last thing in `text` is a question, with the list it lets you choose from; otherwise null.
export function questionIn(text) {
  const lines = String(text ?? "").replace(/\r/g, "").replace(/```[\s\S]*?(?:```|$)/g, "").split("\n").map((l) => l.trimEnd());
  while (lines.length && !lines.at(-1).trim()) lines.pop();
  const choices = [];
  let i = lines.length - 1;
  for (; i >= 0 && (ITEM.test(lines[i]) || (!lines[i].trim() && choices.length)); i--) { const m = ITEM.exec(lines[i]); if (m) choices.unshift(plain(m[1])); }
  // A list that is itself the questions ("1. Which day? 2. Which shop?") is the question; the line above it belongs to it.
  if (choices.length && choices.every((c) => /\?$/.test(c))) { let k = i; while (k >= 0 && !lines[k].trim()) k--; const lead = k >= 0 && /:$/.test(lines[k]) ? `${plain(lines[k])}\n` : ""; return { text: lead + choices.map((c, n) => `${n + 1}. ${c}`).join("\n"), choices: [] }; }
  let end = i; while (end >= 0 && !lines[end].trim()) end--;
  let from = end; while (from > 0 && lines[from - 1].trim() && !/^\s*#{1,6}\s/.test(lines[from - 1]) && !ITEM.test(lines[from - 1])) from--;
  const para = end < 0 ? "" : unmark(lines.slice(from, end + 1).join(" ").replace(/^\s*(?:#{1,6}|>)\s*/, "").replace(/\s+/g, " ").trim());
  if (!/\?["”')\]]*:?$/.test(para)) return null;
  return { text: para, choices: choices.length > 1 && choices.length <= 8 ? choices : [] };
}
// The same text without the question it ends with, for a page that shows the question (or your answer) in a place of its own.
export function beforeQuestion(text) {
  const q = questionIn(text), lines = String(text ?? "").replace(/\r/g, "").trimEnd().split("\n");
  if (!q || lines.some((l) => /^\s*```/.test(l))) return String(text ?? "");
  let i = lines.length - 1;
  while (i >= 0 && (ITEM.test(lines[i]) || !lines[i].trim())) i--;
  while (i >= 0 && lines[i].trim() && !/^\s*#{1,6}\s/.test(lines[i]) && !ITEM.test(lines[i])) i--;
  const rest = lines.slice(0, i + 1).join("\n").trimEnd();
  // A text that was nothing but its question stays whole.
  return rest.replace(/^\s*#{1,6}\s.*$/gm, "").trim() ? rest : String(text ?? "");
}
// Text that stops in the middle says nothing about how it ends.
export const isCut = (text) => /(?:…|\.\.\.)$/.test(String(text ?? "").trim());

// What an agent wrote, without the headline that only says its own name again.
const same = (s) => String(s ?? "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
export function noTitle(text, ...titles) {
  const t = String(text ?? "").trimStart(), all = titles.map(same).filter(Boolean), head = /^(?:#{1,6}\s+(.+?)\s*#*|\*\*(.+?)\*\*)\s*(?:\n|$)/.exec(t);
  if (head && all.includes(same(head[1] || head[2]))) return t.slice(head[0].length).trimStart();
  // On one line the headline runs straight into the first sentence: "Write the notice The notice is ready".
  for (const x of titles) if (x && t.toLowerCase().startsWith(String(x).toLowerCase()) && /^[.:]?\s+["“(]?[\p{Lu}\p{N}]/u.test(t.slice(String(x).length))) return t.slice(String(x).length).replace(/^[.:]?\s+/, "");
  return t;
}

// The open question a job waits on: one that names the same thing, in two words or more ("Write the day-10 mail", "Which mail goes out on
// day 10?"). Until it is answered, nothing it is about is called written.
const PLAIN = new Set("the and for with who what which when where how does did should shall can will would you your they them this that from into about one out its are was has have want wants send write goes".split(" "));
export const told = (s) => new Set(String(s ?? "").toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => (w.length > 2 || /\d/.test(w)) && !PLAIN.has(w)));
export const askedAbout = (title, needs) => { const own = told(title); return (needs || []).find((n) => ["reply", "question"].includes(n.kind) && [...told(`${n.title} ${n.reason}`)].filter((w) => own.has(w)).length > 1) || null; };

// The follow-up that carries your answer: a new agent for the same project, role and rights, told what the earlier one was asked, asked back and wrote.
export const MAX_GOAL = 8000;
const mark = (id) => `[answers ${id}]`;
export const answerTo = (id, missions) => (missions || []).find((m) => String(m.goal || "").includes(mark(id))) || null;
export const answered = (id, missions) => !!answerTo(id, missions);
// Named after your answer, so two agents never carry one name: "Winter hours, with your answer: From today".
// The earlier answer in the name of a job that was itself a follow-up is left out.
const jobName = (t) => String(t || "").replace(/, (?:with your answer|carried on): .*$/, ""), oneLine = (t) => { const s = String(t || "").replace(/\s+/g, " ").trim().replace(/[?.!]+$/, ""); return s.length > 40 ? `${s.slice(0, 40)}…` : s; };
export function followUp(m, q, answer, mode = m.mode) {
  const head = `Go on with an earlier job. It ended with a question to me, and this is my answer:\n\n${answer.trim()}\n\nThe question was:\n${[q.text, ...q.choices.map((c) => `- ${c}`)].join("\n")}\n\nThe earlier job “${m.title}” ${mark(m.id)} was:\n`;
  const over = "\n\n(cut here)", room = MAX_GOAL - head.length - 60, goal = String(m.goal || ""), g = goal.length > room / 2 ? goal.slice(0, Math.floor(room / 2)) + over : goal, left = room - g.length;
  const res = String(m.result || ""), r = res.length > left ? `(the beginning is left out)\n${res.slice(res.length - left + 60)}` : res;
  return { title: `${jobName(m.title).slice(0, 70).replace(/[\s?.!:]+$/, "")}, with your answer: ${oneLine(answer)}`, goal: `${head}${g}\n\nWhat it wrote:\n${r}`.slice(0, MAX_GOAL), ...(m.role ? { role: m.role } : {}), ...(m.project ? { project: m.project } : {}), ...(mode ? { mode } : {}), ...(m.model ? { model: m.model } : {}) };
}

// Whether your words mean that a file changes, and which word says so: "Fix the footer on my site", never "Write to Odalie".
const DOES = "fix|add|change|remove|delete|rename|replace|update|edit|correct|implement|refactor|translate|move|insert|shorten|rewrite", MAKES = "write|create|make|build|put|save";
const PLACE = /\b(?:files?|pages?|site|website|homepage|code|readme|scripts?|tests?|css|styles?|buttons?|forms?|menus?|footer|header|links?|app|functions?|bugs?|typos?|templates?|components?|sections?|headlines?|project)\b|\b[\w-]+\.(?:js|ts|jsx|tsx|md|css|html|json|rs|py|toml|yml|yaml|txt|svg)\b/i;
const THING = /\b[\w-]+\.(?:js|ts|jsx|tsx|md|css|html|json|rs|py|toml|yml|yaml|txt|svg)\b|\b(?:in|into|on|onto|to) (?:the |my |our |its )?(?:readme|site|website|homepage|code|project|footer|header|page)\b|^\W*(?:\w+ ){1,3}(?:page|script|test|tests|function|component|section|form|button)\b/i;
export function meansChange(text) {
  const t = String(text || "").trim().replace(/^(?:please|can you|could you|i want you to|then)\s+/i, "");
  if (/\b(?:do not|don't|don’t|never|without) (?:chang|edit|touch|writ)/i.test(t)) return "";
  const first = new RegExp(`^(?:${DOES}|${MAKES})\\b`, "i").exec(t)?.[0] || new RegExp(`\\b(?:and|then) (${DOES})\\b`, "i").exec(t)?.[1]; if (!first) return "";
  return (new RegExp(`^(?:${MAKES})$`, "i").test(first) ? THING : PLACE).test(t) ? first.toLowerCase() : "";
}
// Whether answering a question means that a file changes: the job is a change by its name ("Fix the footer"), it asks whether or how to
// put something in a place that is a file ("Show the winter hours from today?", for the front page), or your own answer says so.
const PUTS = new RegExp(`(?:^|[.!:]\\s+|\\b(?:shall|should|may|can) I |\\bwant me to )(?:${DOES}|put|show|hide|use|keep|apply|publish)\\b(?! (?:you|me)\\b)`, "i");
export function needsChange(n, answer = "") {
  if (meansChange(answer) || meansChange(n?.title)) return true;
  const q = String(n?.reason || "").trim();
  return PUTS.test(q) && PLACE.test(`${n?.title || ""} ${q}`) && !/\b(?:mail|message|text to|offer|price)\b/i.test(q);
}
