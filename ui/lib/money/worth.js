// What a deal, a step or a project is worth, and which area it belongs to. One source: Home, Money, the plan, Projects, a project's
// page and the Mind all take the words and the colour from here, so one deal never reads two ways.
import { bySlug } from "../api.js";
import { projectOf } from "../next.js";
import { cash, known } from "./format.js";

// Where a step stands, in the same words on Plan, Home and Money. Nothing for one that has not been begun.
export const stepStands = (m) => (m?.status === "doing" ? "Doing it now" : "");
// "€7,500 once + €300 a month": what comes once first. Nothing known is "", never a zero.
export const dealWorth = (d, currency) => [known(d?.once) && `${cash(d.once, currency)} once`, known(d?.mrr) && `${cash(d.mrr, currency)} a month`].filter(Boolean).join(" + ");
// The same, honest about a deal nobody said yes to yet.
export const dealBrings = (d, currency) => { const w = dealWorth(d, currency); return w && d.stage !== "won" ? `${w} if won` : w; };

const isOpen = (d) => d.stage !== "won" && d.stage !== "lost";
const sum = (list, key) => { const v = list.map((x) => x[key]).filter(known); return v.length ? v.reduce((a, b) => a + b, 0) : null; };
// What a project brings every month now; when that is nothing, what its open deals would. "" when neither is known.
export function projectBrings(slug, money) {
  const mine = (money?.deals || []).filter((d) => projectOf(d, money) === slug), cur = money?.goal?.currency;
  const now = sum(mine.filter((d) => d.stage === "won"), "mrr") ?? sum((money?.streams || []).filter((s) => s.project === slug), "mrr");
  if (now) return `Brings ${cash(now, cur)} a month`;
  const open = mine.filter(isOpen);
  return dealBrings({ stage: "open", once: sum(open, "once"), mrr: sum(open, "mrr") }, cur);
}

// The area of a deal, a step or a stream: its project's own, and only without a project the kind of work it is.
const KIND_AREA = { services: "services", offers: "services", client: "clients", product: "products", content: "internal" };
export function areaFor(x, money) {
  const area = x && bySlug(projectOf(x, money))?.category;
  if (area) return area;
  const deal = x?.deal && money?.deals?.find((d) => d.id === x.deal), stream = x?.kind ? x : money?.streams?.find((s) => s.id === (x?.stream || deal?.stream));
  return KIND_AREA[stream?.kind] || "none";
}

// What a project's next step would bring: the deal that step belongs to, in the app's one order (`all`: lineup, lib/next.js).
// `step`: the words a page shows for it; when they are another job than the first in the order, nothing is said of it. "" when unknown.
export function nextBrings(slug, money, all, step = null, same = () => true) {
  const up = (all || []).find((x) => x.project === slug), deal = up?.move?.deal && money?.deals?.find((d) => d.id === up.move.deal);
  return deal && (step == null || same(up.title, step)) ? dealBrings(deal, money?.goal?.currency) : "";
}

// A deal's name inside a sentence: "Flourwhisk Guild, 40 bakeries at once" reads as "Flourwhisk Guild".
export const dealShort = (d) => String(d?.name || "").split(/[,:(]/)[0].trim() || String(d?.name || "");
// The one line about what still lacks to the goal: where every open deal with a monthly amount would bring you, all won.
// Counted from the deals as they stand; "" without a goal or an income to count from.
export function reachWords(money) {
  const have = money?.mrr?.current, want = money?.goal?.mrr, cur = money?.goal?.currency;
  if (!known(have) || !known(want) || have >= want) return "";
  const open = (money.deals || []).filter((d) => isOpen(d) && known(d.mrr) && d.mrr > 0), add = open.reduce((a, d) => a + d.mrr, 0);
  if (!open.length) return `No open deal brings a monthly amount: ${cash(want - have, cur)} short.`;
  const to = have + add, which = open.length === 1 ? `${dealShort(open[0])} won` : `All ${open.length} open deals won`;
  return to >= want ? `${which}: the goal is reached.` : `${which}: ${cash(to, cur)}, still ${cash(want - to, cur)} short.`;
}
