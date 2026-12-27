// The thread palette: one colour per area of the company, the same on every screen.
// Red is never a thread: it only ever means "this needs you" or "this broke".
import { store } from "./api.js";
const ORDER = ["blue", "green", "ochre", "violet", "teal", "pink", "graphite"];
const FIXED = { services: "blue", clients: "teal", products: "violet", internal: "graphite", rnd: "ochre", school: "pink", personal: "green" };
export const top = (cat) => (cat || "").split("/")[0] || "none";
export function threadName(cat) {
  const id = top(cat);
  if (FIXED[id]) return FIXED[id];
  const i = (store.tree || []).findIndex((c) => c.id === id);
  return i < 0 ? "graphite" : ORDER[i % ORDER.length];
}
export const threadVar = (cat) => `var(--t-${threadName(cat)})`;
// For canvases: the resolved colour. Read again on the document event "arqab:theme".
export const token = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
export const threadHex = (cat) => token(`--t-${threadName(cat)}`);
