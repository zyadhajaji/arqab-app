// A result that ends in "then send it": the mail it is about, from your plan, with its deal. No DOM, so node can test it.
import { helpParts, mailOf } from "../help.js";
import { jobsOf } from "../job.js";
import { projectOf } from "../next.js";

const SMALL = new Set("the and for with their them they your you our its his her this that from into about all one two per via are was has have what which offer mail email send price group write call answer ask asks draft read check find make get shop page site new first".split(" "));
const words = (t) => new Set(String(t || "").toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => w.length > 2 && !SMALL.has(w)));
// Its last words tell you to send something.
export const endsInSend = (text) => /\b(?:then|now|and)\s+(?:you can\s+)?send\s+(?:it|this|the (?:mail|offer|email))\b|^send (?:it|this)\b/im.test(String(text || "").trim().split("\n").filter((l) => l.trim()).slice(-2).join("\n"));

// A mail the agent wrote out itself, from its greeting up to the next headline.
export function ownMail(text) {
  const lines = String(text || "").replace(/\r/g, "").replace(/^\s*>\s?/gm, "").split("\n"), from = lines.findIndex((l) => /^\s*(?:Hi|Hello|Hey|Dear|Good (?:morning|afternoon|evening|day))\b[^.?!]{0,40},\s*$/.test(l)); if (from < 0) return null;
  let end = from; while (end < lines.length && !/^\s*(?:#{1,6}\s|```|---)/.test(lines[end])) end++;
  const subject = lines.slice(0, from).map((l) => /^\s*(?:\*\*)?Subject:(?:\*\*)?\s+(\S.*?)\s*$/.exec(l)?.[1]).find(Boolean) || "";
  return { subject, text: lines.slice(from, end).join("\n").trim() };
}
// { title, to, subject, text, deal } or null. Two names in common, or it is not said: a wrong mail is worse than none.
export function mailFor(m, pages, money) {
  if (!endsInSend(m?.result)) return null;
  const want = words(m.title), out = [];
  for (const page of pages || []) for (const j of jobsOf(page)) {
    if (j.done || j.skipped || !j.help) continue;
    const mv = j.move && money?.moves?.find((x) => x.id === j.move), deal = mv && money.deals?.find((d) => d.id === mv.deal), of = mv && projectOf(mv, money);
    if (m.project && of && of !== m.project) continue;
    const parts = helpParts(j.help), at = parts.findIndex((p, i) => p.kind === "copy" && mailOf(parts, i)); if (at < 0) continue;
    const has = words(`${j.title} ${deal?.name || ""}`), score = [...want].filter((w) => has.has(w)).length;
    if (score > 1) { const { to, subject } = mailOf(parts, at); out.push({ score, title: j.title, to, subject, text: parts[at].text, deal: deal || null }); }
  }
  out.sort((a, b) => b.score - a.score);
  const hit = out[0] && out[0].score !== out[1]?.score ? out[0] : null, own = ownMail(m.result);
  // What the agent wrote is the mail; the plan only knows who it goes to.
  return own ? { title: m.title, to: hit?.to || "", subject: own.subject || "[SUBJECT]", text: own.text, deal: hit?.deal || null } : hit;
}
// The same few marks as the help in the plan, for helpHtml().
export const mailText = (x) => `${x.to ? `To: ${x.to}\n` : ""}Subject: ${x.subject}\n\n${x.text.split("\n").map((l) => `> ${l}`.trimEnd()).join("\n")}`;
