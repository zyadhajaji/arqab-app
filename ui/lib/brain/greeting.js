// The one sentence Arqab greets with. Only what is known goes in; what can't be read is left out, never guessed.
const WORDS = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten"];
const word = (n) => WORDS[n] || String(n);
export const hello = (at) => { const h = at.getHours(); return h >= 5 && h < 12 ? "Good morning." : h >= 12 && h < 18 ? "Good afternoon." : "Good evening."; };

// needs: a count, or null while unknown. step: is the next step a line of the plan? plan: is there a plan, with nothing open on
// its first page? move: is a step from Money shown?
// How many agents work is in the header on every page, so it is not said here again.
// Returns [{ text, href?, red? }] so the parts can be links.
export function greeting({ at = new Date(), needs = null, move = false, plan = false, step = false }) {
  const parts = [{ text: hello(at) }];
  if (needs > 0) parts.push({ text: `${word(needs)} ${needs === 1 ? "thing needs" : "things need"} you`, to: "needs", red: true }, { text: ". " });
  if (step) parts.push({ text: "Next in " }, { text: "your plan", href: "#/plan" }, { text: ":" });
  else if (plan) parts.push({ text: "All of " }, { text: "your plan", href: "#/plan" }, { text: move ? " for now is done. Next for money:" : " for now is done." });
  else if (move) parts.push({ text: "Your next step for money is:" });
  return parts;
}
export const plain = (parts) => parts.map((p, i) => (i === 1 ? " " : "") + p.text).join("");
