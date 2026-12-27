// Where a next step stands, one fact for Home, the help, the plan, Money, Projects and a project's page: a question about it is open,
// its mail is written (or the agreement or the invoice mail that Arqab made after a yes), an agent finished it, or one is on it. Then the time that was guessed for it says nothing any more, for that
// counted the writing, and nobody is "doing it now". The ask bar says the same from src/ready.rs; tests/ui/ready-cases.json holds both
// to it. No page access, so node can test it.
import { helpAt, readyMail } from "./help.js";
import { readyFor } from "./money/ready.js";
import { askedAbout, told } from "./question.js";
import { enc, esc } from "./util.js";

// Whether two names mean one job: most of the shorter one's words, "remind" and "reminder" being one; or three words that say what
// it is about.
const stems = (t) => [...new Set(String(t || "").toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => w.length > 3 && !["with", "that", "this", "from", "their", "your", "agent", "send", "write", "make"].includes(w)))];
export function sameWork(a, b) {
  const x = stems(a), y = stems(b), [few, more] = x.length <= y.length ? [x, y] : [y, x], like = (v, w) => v === w || (Math.min(v.length, w.length) > 4 && (v.startsWith(w.slice(0, 6)) || w.startsWith(v.slice(0, 6)))), hit = few.filter((w) => more.some((v) => like(v, w))).length;
  if (hit >= 3 && hit / few.length >= 0.75) return true;
  const own = told(a); return [...told(b)].filter((w) => own.has(w)).length > 2;
}
// Only you can do these, so nothing an agent wrote finishes them.
const BY_HAND = /^\W*(?:call|phone|ring|meet|visit|talk|pay)\b/i, FRESH = 14 * 86400;
const WORDS = { asked: "A question about it is open", mail: "The mail is written", agreement: "The agreement is written", invoice: "The invoice mail is written", agent: "An agent finished it", busy: "An agent is on it" };
export const OPENS = { asked: "Answer it first", agent: "Read what the agent wrote", busy: "See the agent" };

// The text Arqab made for the agreement or the first invoice of a deal that said yes (lib/money/ready.js): the very text "Help me do
// it" shows. `from`: { pages, money }, the plan and the body of GET /money. Nothing under the plan's line is in the way: that leads.
const MADE = ["agreement", "invoice"];
export const madeFor = (mv, from) => (MADE.includes(mv?.collect) && from?.money ? readyFor(mv, from.money.deals?.find((d) => d.id === mv.deal), from.money.goal?.currency, from) : "");
// `step`: { title, help, project, move, from }; `move` and `from` are for madeFor. `p`: the pulse; `needs`: what waits for you, when the page knows it better than the pulse does.
// { is, words, href } or null, and then only its time is known.
export function readyOf(step, p, needs = [...(p?.needs_you || []), ...(p?.replies || [])]) {
  const say = (is, href = null) => ({ is, words: WORDS[is], href }), ask = askedAbout(step.title, needs);
  if (ask) return say("asked", `#/${ask.mission ? "agents/m" : "c"}/${enc(ask.id)}`);
  if (step.mail || readyMail(step.title, step.help)) return say(MADE.includes(step.collect) ? step.collect : "mail");
  // Made text is whole by the rule of every mail: an address, and nothing left in [BRACKETS]. The server: `made_ready` in src/plan.rs.
  if (!step.help && readyMail("send", madeFor(step.move, step.from))) return say(step.move.collect);
  if (!step.project || BY_HAND.test(step.title)) return null;
  const now = p?.now || 0, on = (w) => w.state === "running";
  // You answered a question about it and an agent went on with your answer: that agent's work is this step's, whatever it is called.
  const own = told(step.title), next = (p?.answers || []).filter((a) => a.next && [...told(`${a.title} ${a.question}`)].filter((x) => own.has(x)).length > 1).map((a) => a.next);
  const went = (p?.work || []).filter((w) => next.includes(w.id) && (on(w) || now - (w.ended || 0) < FRESH)).sort((a, b) => on(b) - on(a) || (b.ended || 0) - (a.ended || 0))[0];
  if (went) return say(on(went) ? "busy" : "agent", `#/agents/m/${enc(went.id)}`);
  // The newest word on it counts: started again, it is not finished.
  const w = (p?.work || []).filter((w) => w.project === step.project && sameWork(w.title, step.title) && (on(w) || now - (w.ended || 0) < FRESH)).sort((a, b) => on(b) - on(a) || (b.ended || 0) - (a.ended || 0))[0];
  return w ? say(on(w) ? "busy" : "agent", `#/agents/m/${enc(w.id)}`) : null;
}
// The step of one line of the app's order (`lineup` and `projectSteps` in lib/next.js), as readyOf wants it.
export const stepOf = (x) => ({ title: x.title, project: x.project || null, move: x.move, from: x.from, help: x.job?.page ? helpAt(String(x.job.page.text ?? "").replace(/\r/g, "").split("\n"), x.job.line)?.text || "" : "" });
// "1 hour", "1.5 hours", "40 min": the same time in the same words everywhere.
export const tookWords = (min) => (typeof min !== "number" || !Number.isFinite(min) ? "" : min >= 60 && min % 30 === 0 ? `${min / 60} ${min === 60 ? "hour" : "hours"}` : `${min} min`);
// What a page writes for it: where it stands, or else how long it takes.
export const readyHtml = (r, minutes) => (r ? (r.href ? `<a class="stands" href="${esc(r.href)}">${r.words}</a>` : `<span class="stands">${r.words}</span>`) : minutes ? `<span>${tookWords(minutes)}</span>` : "");
