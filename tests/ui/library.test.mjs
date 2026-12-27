// Library and the project page: chats of agents Arqab started fold into one line.
import test from "node:test"; import a from "node:assert/strict"; import fs from "node:fs";
import { agentsLine, apart, byAgent } from "../../ui/lib/brain/sense.js";
globalThis.addEventListener ??= () => {}; globalThis.document ??= new EventTarget();
const { silent } = await import("../../ui/lib/pulse.js");
const C = (title, cwd) => ({ id: title + cwd, title, cwd });
test("only folders Arqab gave its agents count as theirs", () => {
  for (const f of ["D:\\Lib\\data\\swarm\\desk\\m1", "D:/x/worktrees/0a1b2c3d", "D:/x/Arqab/build/look"]) a.equal(byAgent(C("x", f)), true, f);
  for (const f of ["D:/x/Arqab site", "C:/Users/a/arqab", "D:/x/worktrees/mine", "", null]) a.equal(byAgent(C("x", f)), false, String(f));
});
test("a day of agent runs is one line that names each task once", () => {
  const desk = "D:/a/swarm/desk/1", { own, agents } = apart([C("My chat", "D:/a"), C("Add multiply", desk), C("Write the offer", desk), C("Add multiply", desk), C("You are an agent working for someone.", desk)]);
  a.deepEqual(own.map((c) => c.title), ["My chat"]);
  a.deepEqual(agentsLine(agents), { count: "4 chats by your agents", names: "Add multiply, Write the offer" });
  a.equal(agentsLine([agents[0]]).count, "1 chat by your agents");
});
test("an hour without a word is not work, as in the header's count", () => {
  a.equal(silent({ state: "working", age: 3601 }), true); a.equal(silent({ state: "working", age: 3600 }), false); a.equal(silent({ state: "done", age: 9999 }), false);
});
test("a page's first line speaks to you, and only there", () => {
  const src = fs.readFileSync(new URL("../../ui/views/projects.js", import.meta.url), "utf8"), toYou = new Function(`return ${/export const toYou = (.*);/.exec(src)[1]}`)();
  a.equal(toYou("The user's central system."), "Your central system."); a.equal(toYou("The user's own resume."), "Your own resume."); a.equal(toYou("The user's (A B) coursework."), "Your coursework.");
  a.equal(toYou("An app for the user's photos."), "An app for the user's photos.");
});
const { whole } = await import("../../ui/lib/util.js");
test("an ending is whole sentences, without the marks an agent puts around it", () => {
  a.equal(whole("## Result 1. The site is live. It took an hour.", 200), "The site is live. It took an hour.");
  a.equal(whole("One is done. Two is done. Three is a much longer sentence than fits.", 30), "One is done. Two is done.");
  a.equal(whole("one sentence that has no end in sight", 20), "one sentence that…");
  a.ok(!/\\/.test(whole("Saved in C:\\Users\\me\\site\\index.html today.", 200)));
});
globalThis.location ??= { search: "", hash: "#/library" }; globalThis.localStorage ??= { getItem: () => null }; document.getElementById ??= () => ({ addEventListener() {} });
const { gist } = await import("../../ui/views/library.js");
test("an answer starts at its first real sentence, and ends at the end of one", () => {
  a.equal(gist("What the files say:\n\n- Orders close at 16:00. (`README.md`, line 3)\n- Eleven trials ended without a word. (`NOTES.md`, line 3)", 200), "Orders close at 16:00. Eleven trials ended without a word.");
  a.equal(gist("## Two drafts\n\nBoth are short. The second opens with the label.", 20), "Both are short.");
  a.equal(gist("- Open from 9 to 18\n- Closed on Monday, and on every holiday of the year", 25), "Open from 9 to 18.");
  a.equal(gist("## Only a headline", 90), "Only a headline"); a.equal(gist("", 90), "");
});
