// Ready text for a job that has none written under it: the agreement, the invoice and the reminder after a yes, a call, an answer.
// It is written in the same few marks as the help in the plan (lib/help.js). What Money and your own mails in the plan say goes in:
// the address, how you greet them, what you offered, how you sign. Only what nobody wrote down stands in [BRACKETS], and the page
// asks for those before it opens the mail. No DOM, so node can test it.
import { cash, dateLong, dayNum, known, todayIso } from "./format.js";
import { helpAt, helpParts, mailOf } from "../help.js";
import { boxes, moveIn } from "../next.js";

const cut = (d) => { const [who, ...rest] = String(d?.name || "").split(/[,:]/); return { who: who.trim(), topic: rest.join(",").trim() }; };
const worth = (d, cur) => [known(d?.once) && `${cash(d.once, cur)} once`, known(d?.mrr) && `${cash(d.mrr, cur)} a month`].filter(Boolean).join(", then ");
const quote = (t) => t.split("\n").map((l) => `> ${l}`.trimEnd()).join("\n");

// ---------- what your own mails in the plan already say ----------
const NAMED = /^(?:Hi|Hello|Hey|Dear)\s+(\p{Lu}[\p{L}'’-]+)/u, HELLO = /^(?:Hi|Hello|Hey|Dear|Good \w+)\b[^\n]{0,40},$/;
const AMOUNT = /(?:[€$£]|\b[A-Z]{3}\s)\s?\d[\d.,]*\d|[€$£]\s?\d/g;
function mails(pages) {
  const out = [];
  for (const p of pages || []) {
    const lines = String(p.text ?? "").replace(/\r/g, "").split("\n");
    for (const b of boxes(p.text)) {
      const help = helpAt(lines, b.line)?.text; if (!help) continue;
      const parts = helpParts(help);
      parts.forEach((x, i) => { const m = x.kind === "copy" && mailOf(parts, i); if (x.kind === "copy") out.push({ move: moveIn(b.raw), text: x.text, to: m?.to || "", mail: !!m }); });
    }
  }
  return out;
}
const lastLine = (t) => { const l = t.trim().split("\n").at(-1).trim(); return l.length <= 40 && /^\p{Lu}/u.test(l) && !/[.?!:,\]]$/.test(l) ? l : ""; };
// { to, hello, sign, said, start }: each one is empty when it was never written.
export function knownOf(deal, { pages, money } = {}) {
  const all = mails(pages), signs = new Map();
  for (const m of all) if (m.mail && lastLine(m.text)) signs.set(lastLine(m.text), (signs.get(lastLine(m.text)) || 0) + 1);
  const sign = [...signs].sort((a, b) => b[1] - a[1])[0]?.[0] || "";
  const ids = new Set(deal ? (money?.moves || []).filter((m) => m.deal === deal.id).map((m) => m.id) : []), own = all.filter((m) => ids.has(m.move)), offer = own.filter((m) => m.mail).at(-1);
  const name = own.map((m) => NAMED.exec(m.text)?.[1]).find(Boolean), first = offer?.text.split("\n")[0].trim() || "", cur = money?.goal?.currency;
  const right = [deal?.mrr, deal?.once].filter(known).map((v) => cash(v, cur));
  // What you offered, in your own sentences: no greeting, no question, no thanks, and no amount that is not the deal's any more.
  const body = offer ? offer.text.split("\n").filter((l) => l.trim() && !HELLO.test(l.trim()) && l.trim() !== lastLine(offer.text)).join(" ") : "";
  const said = body.split(/(?<=[.!?])\s+/).map((s) => s.trim()).filter((s) => s.length > 11 && !/\?$|\[[A-Z ]+\]/.test(s) && !/^(?:thank|thanks|good (?:morning|day)|as promised)\b/i.test(s) && (s.match(AMOUNT) || []).every((a) => right.includes(a)))
    .map((s) => s.replace(/^Here is (\p{L})/u, (_, c) => c.toUpperCase()));
  return { to: own.map((m) => m.to).filter(Boolean).at(-1) || "", hello: name ? `Hi ${name},` : HELLO.test(first) ? first : "", sign, said, start: /\bstart (?:on|from) ([^?.\n]+)\?/i.exec(body)?.[1] || "" };
}
// "The first of the month" is clear in a mail and not in an agreement: there it is a day, the next one after today.
export function startDay(text, today = todayIso()) {
  if (!/^the (?:first|1st)(?: day)? of (?:the|next) (?:next )?month$/i.test(String(text).trim())) return text;
  const [y, m] = today.split("-").map(Number); return dateLong(m === 12 ? `${y + 1}-01-01` : `${y}-${String(m + 1).padStart(2, "0")}-01`);
}

// job: { title, collect? }   deal: the deal it is for, or nothing   currency: of Money   from: { pages, money }, where Arqab looks things up
export function readyFor(job, deal, currency, from = {}) {
  const { who, topic } = cut(deal), k = knownOf(deal, from), t = String(job?.title || ""), price = worth(deal, currency) || "[PRICE]";
  const stream = from.money?.streams?.find((s) => s.id === deal?.stream), work = [stream?.kind === "product" && topic ? stream.name : "", topic].filter(Boolean).join(", "), about = work || deal?.name || "our work";
  const hello = k.hello || "Hi [FIRST NAME],", sign = `\n\n${k.sign || "[YOUR NAME]"}`, start = startDay(k.start, from.today) || "[START DATE]";
  const mail = (say, subject, body) => `${say}${deal && !k.to ? " Arqab has no address for them yet." : ""}\n\n${k.to ? `To: ${k.to}\n` : ""}Subject: ${subject}\n\n${quote(body)}`;
  if (job?.collect === "agreement") {
    const priced = [deal?.once, deal?.mrr].filter(known).every((v) => k.said.some((s) => s.includes(cash(v, currency)))) && k.said.length;
    const what = k.said.length ? k.said.join("\n") : `The work: ${work || "[WHAT THEY GET]"}`;
    return mail("An answer of “agreed” is all you need back.", `Our agreement${work ? `: ${work}` : ""}`,
      `${hello}\n\nGood to have you on board. This is what we agreed:\n\n${what}\n${priced ? "" : `The price: ${price}.\n`}The start: ${start}.\n\nPlease answer “agreed” and I will start, and send the first invoice.${sign}`);
  }
  if (job?.collect === "invoice") return mail("Make the invoice in the program you use, attach it, then send this with it.", `Your first invoice${work ? `: ${work}` : ""}`,
    `${hello}\n\nHere is the first invoice${work ? ` for ${work}` : ""}: ${price}.\nPlease pay it within 14 days. The bank details are on the invoice.\n\nThank you for the trust.${sign}`);
  if (job?.collect === "payment") return `Look at your bank account. Is it there? Then [log the payment](#/money?add=payment) and press Done.\n\n${mail("Not there yet? Send this.", `A short reminder${work ? `: ${work}` : ""}`,
    `${hello}\n\nThe first invoice${work ? ` for ${work}` : ""} is still open on my side.\nCould you check whether it went out? If you need anything from me, tell me and I will send it today.${sign}`)}`;
  const due = dayNum(deal?.due) != null && deal.due ? `\n\nIt is due ${dateLong(deal.due)}.` : "";
  if (/^(?:call|phone|ring)\b/i.test(t)) return `Say who you are and why you call, then let them talk. Write down their words.${due}\n\n${quote(`${hello} this is ${k.sign.split(",")[0] || "[YOUR NAME]"}. Do you have five minutes about ${about}?\n\n1. What should be different once it is done?\n2. When would you like it to be ready?\n3. Who else decides with you?\n\nI will send you the price today. Can I ring you on [DAY] to hear what you think?`)}\n\n${mail("Afterwards, send this the same day.", `What we talked about: ${about}`,
    `${hello}\n\nThank you for the call. This is what I understood:\n[THEIR WORDS]\n\nThe price: ${price}.\nShall we start on [START DATE]?${sign}`)}`;
  if (/^(?:answer|reply|respond|write back)\b/i.test(t)) return mail(`Read their last message once more, then fill in the answer.${due}`, `Your question${who ? `, ${who}` : ""}`,
    `${hello}\n\nThank you for asking. The short answer: [YOUR ANSWER]\n\nIf that fits, the next step is a call of 15 minutes. Does [DAY] suit you?${sign}`);
  if (deal && /^(?:send|mail|email|write|ask|remind|follow)\b/i.test(t)) return mail(`Read it once out loud, fill in what is in brackets, then send it.${due}`, about,
    `${hello}\n\nAs promised, about ${about}: ${price}.\n[ONE LINE ON WHAT THEY GET]\n\nShall we start on [START DATE]?${sign}`);
  return `1. Write one sentence: how will you know this is done?\n2. Set a timer for ${known(job?.minutes) ? Math.min(25, job.minutes) : 15} minutes and do only the first piece.\n3. Done, or stuck? If you are stuck, give the rest to an agent.`;
}
