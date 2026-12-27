// Start an agent. First your own words, with the button right under them. Then what is waiting to be done: the next step of
// each project in Now, started with one press, or put in the box above to change its words first.
// Everything else has a sensible pick already made and waits under "More choices". Its look is css/launch.css.
import { sameWork } from "../ready.js";
export { sameWork };
import { api, core, post, store } from "../api.js";
import { tissue } from "../cells.js";
import { threadVar } from "../threads.js";
import { pulse } from "../pulse.js";
import { toast } from "../ui.js";
import { enc, esc, n, gist, nextActions, plain } from "../util.js";
import { finished, lineup, sameJob, stepsLeft } from "../next.js";
import { fold as gyrus } from "../fold.js";
import { nextBrings } from "../money/worth.js";
import { todayIso } from "../money/format.js";
import { html, off, show, text } from "./dom.js";
import { meansChange } from "../question.js";
import { act, link, refresh, watch } from "./link.js";
import { areaOf, nameOf, plan } from "./model.js";

export { meansChange };
const MAX = 12, NAMED = { opus: "Strongest, for hard thinking (Opus)", sonnet: "Quicker, good at most work (Sonnet)", haiku: "Quickest, for simple jobs (Haiku)" };
export const lines = (v) => String(v || "").split("\n").map((l) => l.replace(/^\s*(?:[-*]|\d+[.)])\s+/, "").trim()).filter(Boolean);
// A name for the wall: the first sentence, cut at a word.
export function shortTitle(goal) {
  const s = goal.split(/\n|(?<=[.?!])\s/)[0].trim().replace(/[.]$/, "");
  return s.length <= 60 ? s : `${s.slice(0, 60).replace(/\s+\S*$/, "")}…`;
}
// "Write the email, done when: it is under 100 words" is a goal and its test.
export function split(goal) {
  const m = /^([\s\S]*?)[\s,;.]*\bdone when\s*:\s*([\s\S]+)$/i.exec(goal);
  return m && m[1].trim() ? { goal: m[1].trim(), done_when: m[2].trim() } : { goal: goal.trim() };
}
// One line, one agent. A line that starts with ">" waits for the lines of the step above it, ">>" for the step after that.
export function steps(v) {
  const out = [];
  for (const raw of String(v || "").split("\n")) {
    const [, marks, rest] = /^\s*((?:>\s*)*)([\s\S]*)$/.exec(raw), [line] = lines(rest);
    if (!line) continue;
    const last = out[out.length - 1], step = Math.min(marks.replace(/\s/g, "").length, last ? last.step + 1 : 0), after = [];
    // The nearest lines above that are one step earlier, up to where a still earlier step begins.
    if (step) for (let i = out.length - 1; i >= 0 && out[i].step >= step - 1; i--) if (out[i].step === step - 1) after.unshift(i); else if (after.length) break;
    out.push({ ...split(line), step, after });
  }
  return out;
}
export const isChain = (v) => /\S[^\n]*\n\s*>\s*\S/.test(String(v || ""));
// "One after the other" in the form is written the way steps() reads it.
export const inOrder = (v) => lines(String(v || "").split("\n").map((l) => l.replace(/^[\s>]+/, "")).join("\n")).map((l, i) => `${">".repeat(i)} ${l}`).join("\n");
// The engine's own sentence for a second copy of itself, in the words of this page.
export const plainly = (t) => (/^Another Arqab is running the missions/.test(t || "") ? "Another Arqab is open on this computer and runs the agents. Start this one there, or close that window and it works here." : t);
export function payload({ kind, goal, order, name, role, project, mode, model, run_tests, done_when }) {
  const same = { ...(role ? { role } : {}), ...(project ? { project } : {}), ...(mode ? { mode } : {}), ...(model ? { model } : {}), ...(run_tests && mode === "builder" ? { run_tests: true } : {}) };
  if (kind === "swarm") return { swarm_title: name || shortTitle(steps(goal)[0]?.goal || "Group"), tasks: steps(order ? inOrder(goal) : goal).map((t) => ({ title: shortTitle(t.goal), goal: t.goal, ...(t.done_when ? { done_when: t.done_when } : {}), ...(t.after.length ? { after: t.after } : {}), ...same })) };
  return { title: name || shortTitle(gist(goal)), goal: goal.trim(), ...(done_when?.trim() ? { done_when: done_when.trim() } : {}), ...same };
}

// ---------- what is waiting ----------
// The projects in Now, worked on last first, each with the first step its page names. One without a step is left out.
// A step written "Agent: ..." is one an agent can do. As soon as any page says so, only those are offered: the others are yours.
const AGENT = /^agent:\s*/i;
export async function waiting(projects, read = (slug) => api(`/brief?slug=${enc(slug)}`), most = 9, done = null) {
  const now = projects.filter((p) => !p.hidden && p.status === "now" && p.brief).sort((a, b) => (b.active_at || 0) - (a.active_at || 0)).slice(0, most), out = Array(now.length);
  let i = 0;
  // Two at a time: a browser opens only six lines to Arqab.
  const take = async () => { for (let k; (k = i++) < now.length;) { const b = await read(now[k].slug).catch(() => null), all = stepsLeft(nextActions(b?.markdown), await done, now[k], b?.meta?.refreshed).filter((s) => !s.done).map((s) => plain(s.text)), own = all.find((x) => AGENT.test(x)), step = (own || all[0] || "").replace(AGENT, ""); if (step) out[k] = { ...(own ? { agent: true } : {}), slug: now[k].slug, name: now[k].name.replace(/\s+\([^()]*\)$/, ""), area: now[k].category, step, ...(b?.meta?.refreshed ? { since: b.meta.refreshed } : {}) }; } };
  await Promise.all([take(), take()]);
  const some = out.filter(Boolean), marked = some.filter((x) => x.agent);
  return marked.length ? marked : some;
}
const readHtml = (x, w) => `<a class="ghost st-on" href="${w.href}" aria-label="Read what is written for ${esc(x.name)}">Read it</a>`;
const rowHtml = (x, i, few, job, had) => `<li class="st-line${i >= few ? " extra" : ""}" data-slug="${esc(x.slug)}" data-area="${esc(x.area || "none")}" style="--th:${threadVar(x.area)}">
  <button type="button" class="st-what" data-open="${esc(x.slug)}" title="Change the words first">${gyrus(x.slug, { cls: "gy-s" })}<b>${esc(x.name)}</b><span>${esc(gist(x.step))}${had && !job ? " <em>An agent has written this already.</em>" : x.brings ? ` <em class="st-br">${esc(x.brings)}</em>` : ""}</span></button>${job ? watchHtml(x, job) : had ? readHtml(x, had) : startHtml(x)}</li>`;
const startHtml = (x) => `<button type="button" class="ghost st-now" data-now="${esc(x.slug)}" aria-label="Start an agent on ${esc(x.name)}" disabled>Start</button>`;
const watchHtml = (x, a) => `<a class="ghost st-on" href="${a.mission ? `#/agents/m/${enc(a.mission)}` : `#/c/${enc(a.id)}`}" aria-label="Watch the agent on ${esc(x.name)}">Watch</a>`;
// How long four in five of your finished agents took, from their records. Said of those that ended, never promised for the next one, and
// in wide steps, so that one quick agent does not change it.
export function usual(missions) {
  const took = (missions || []).filter((m) => m.state === "done" && m.started && m.ended > m.started).map((m) => m.ended - m.started).sort((a, b) => a - b);
  if (took.length < 3) return "";
  const most = took[Math.ceil(took.length * 0.8) - 1] / 60, step = [10, 30, 60].find((x) => most <= x);
  return step ? `Most of your agents so far took less than ${step} minutes.` : "Many of your agents so far took more than an hour.";
}
// Whether an agent or a chat of this project has done this step already (sameWork in lib/ready.js).
// { href } of what is written already, or null. Only what was done since the page was written counts.
export function writtenFor(x, p, missions) {
  const from = x.since ? Date.parse(`${x.since}T00:00:00`) / 1000 || 0 : 0;
  const m = (missions || []).find((m) => m.state === "done" && !m.needs_you && !m.taken_back && m.project === x.slug && (m.ended || 0) >= from && sameWork(m.title, x.step)); if (m) return { href: `#/agents/m/${enc(m.id)}` };
  const a = (p?.agents || []).find((a) => !a.parent && !a.mission && ["done", "your_turn", "waiting", "idle"].includes(a.state) && a.project === x.slug && (a.updated || 0) >= from && sameWork(nameOf(a), x.step)); return a ? { href: `#/c/${enc(a.id)}` } : null;
}
// The project a request names: the longest name found in it as whole words.
export function named(text, projects) {
  const t = ` ${String(text || "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ")} `, bare = (p) => p.name.replace(/\s+\([^()]*\)$/, "").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();
  const whole = projects.filter((p) => bare(p).length > 3 && t.includes(` ${bare(p)} `)).sort((a, b) => bare(b).length - bare(a).length)[0]; if (whole) return whole.slug;
  // Or by one word that only this project has in its name.
  const own = projects.filter((p) => bare(p).split(" ").some((w) => w.length > 4 && t.includes(` ${w} `) && projects.filter((q) => bare(q).split(" ").includes(w)).length === 1));
  return own.length === 1 ? own[0].slug : "";
}

// Who is at work already. The list does not wait long for the first word of the live connection.
const heard = () => new Promise((ok) => { if (pulse.now) return ok(pulse.now); const off = pulse.on((p) => { if (p) { off(); ok(p); } }); setTimeout(() => { off(); ok(null); }, 900); });

let look = null; // the stylesheet, once
const styled = () => (look ||= new Promise((ok) => { const l = Object.assign(document.createElement("link"), { rel: "stylesheet", href: "/css/launch.css" }); l.onload = l.onerror = ok; document.head.append(l); }));

export async function launchHtml(qs) {
  const q = new URLSearchParams(qs);
  await Promise.all([core().catch(() => {}), styled()]);
  const st = { now: 0, next: 1, parked: 2, done: 3 };
  const projects = [...(store.projects || [])].filter((p) => !p.hidden).sort((a, b) => (st[a.status] ?? 2) - (st[b.status] ?? 2) || (b.active_at || 0) - (a.active_at || 0));
  const chosen = q.get("project") || "", asked = !!(chosen || q.get("goal")); // you came with something: that is all there is to see
  return `<div class="v-agents"><form class="st" novalidate>
    <a class="back" href="#/agents">← Agents</a>
    <h1>Start an agent</h1>
    <section class="st-own">
      <label class="lab" for="lau-goal"><span data-l="goal">What do you want done?</span>
        <textarea class="field" id="lau-goal" name="goal" rows="3" placeholder="For example: check every link on my site and list the broken ones">${esc(q.get("goal") || "")}</textarea></label>
      <div class="st-row"><select class="field" id="lau-p" name="project" aria-label="Project"><option value="">No project</option>${chosen && !projects.some((p) => p.slug === chosen) ? `<option value="${esc(chosen)}" selected>${esc(chosen)}</option>` : ""}${projects.map((p) => `<option value="${esc(p.slug)}"${p.slug === chosen ? " selected" : ""}>${esc(p.name)}</option>`).join("")}</select>
        <button class="btn st-go" type="submit">Start the agent</button></div>
      <label class="st-tick"><input type="checkbox" name="mode" value="builder"> <span>It may change files, in a copy of its own. Needed when it has to write or fix something in the project</span></label>
      <p class="hint st-why" data-l="mode" role="status" hidden></p>
      <p class="hint" data-l="when" aria-live="polite"></p>
      <details class="fold st-more"><summary><h2>More choices</h2> <span class="meta" data-l="picks"></span></summary><div class="fold-in">
        <label class="lab" data-l="dw" for="lau-dw">How will you know it is done?<input class="field" id="lau-dw" name="done_when" maxlength="1000" autocomplete="off"></label>
        <label class="lab" for="lau-r">Who<select class="field" id="lau-r" name="role"><option value="">Any agent</option></select></label>
        <p class="hint" data-l="role"></p>
        <label class="st-tick" data-l="tests" hidden><input type="checkbox" name="run_tests" value="1"> <span>Let it run the project’s tests. Tests are code and can do anything on this computer that you can, so only where you trust the code</span></label>
        <fieldset><legend>How many?</legend>
          <label class="st-tick"><input type="radio" name="kind" value="one" checked> <span>One agent</span></label>
          <label class="st-tick"><input type="radio" name="kind" value="swarm"> <span>A group: every line above is its own agent</span></label>
          <label class="st-tick" data-l="order" hidden><input type="checkbox" name="order" value="1"> <span>One after the other: each gets the result of the line before it</span></label></fieldset>
        <label class="lab" for="lau-m">How strong<select class="field" id="lau-m" name="model"><option value="">The usual one</option>${Object.entries(NAMED).map(([k, v]) => `<option value="${k}">${v}</option>`).join("")}</select></label>
        <label class="lab" for="lau-name"><span data-l="name">Name</span><input class="field" id="lau-name" name="name" maxlength="80" autocomplete="off" placeholder="Taken from what you write"></label>
      </div></details>
      <ol class="st-pre" data-l="pre" hidden></ol></section>
    ${asked ? "" : `<section class="st-next" data-l="next" aria-labelledby="st-h"><h2 id="st-h">Or start what is next in your projects</h2><ul data-l="list"><li class="st-wait"><span class="sr" role="status">Reading what is next</span></li></ul></section>`}
    </form></div>`;
}

export function mountLaunch(root, qs) {
  const q = new URLSearchParams(qs), form = root.querySelector("form"), g = (k) => root.querySelector(`[data-l="${k}"]`);
  let busy = false, touched = false, picked = false, drawn = "", bare = false, placed = !!q.get("project"); // placed: the project was chosen by you
  const asSwarm = q.get("kind") === "swarm" && lines(q.get("goal")).length > 1;
  const read = () => { const f = new FormData(form); return Object.fromEntries(["kind", "goal", "name", "role", "project", "mode", "model", "run_tests", "done_when", "order"].map((k) => [k, f.get(k) || (k === "mode" ? "scout" : "")])); };
  const roleOf = (id) => link.swarm?.roles?.find((r) => r.id === id);

  function drawRoles() {
    const roles = link.swarm?.roles || [], sig = roles.map((r) => r.id).join();
    if (!link.swarm || drawn === `r${sig}`) return;
    const first = !drawn, keep = first ? q.get("role") || "" : read().role;
    drawn = `r${sig}`;
    form.elements.role.innerHTML = [{ id: "", name: "Any agent" }, ...roles].map((r) => `<option value="${esc(r.id)}"${r.id === keep ? " selected" : ""}>${esc(r.name)}</option>`).join("");
    if (first) fromRole();
  }
  // A role brings its own mode and model; what you picked by hand stays.
  function fromRole() {
    const r = roleOf(read().role);
    if (r?.mode && !touched) form.elements.mode.checked = r.mode === "builder";
    text(g("role"), r?.what || "");
  }
  function draw() {
    drawRoles();
    // Writing a chain is enough to get one. If you chose by hand, that stays.
    if (!picked) form.elements.kind.value = isChain(form.elements.goal.value) ? "swarm" : asSwarm ? "swarm" : "one";
    // Words that mean a change turn it on, and say why. Your own tick stays as you left it.
    const verb = form.elements.kind.value === "one" ? meansChange(form.elements.goal.value) : "", role0 = roleOf(form.elements.role.value), by = verb && role0?.mode !== "builder";
    if (!touched) form.elements.mode.checked = role0?.mode === "builder" || (!!by && !!form.elements.project.value);
    const auto = by && !touched; show(g("mode"), auto);
    if (auto) text(g("mode"), form.elements.project.value ? `Turned on, because you wrote “${verb}”: that changes a file. Your own files stay as they are until you take the change.` : `You wrote “${verb}”: that changes a file, so choose the project it is in.`);
    const v = read(), swarm = v.kind === "swarm", tasks = swarm ? steps(v.order ? inOrder(v.goal) : v.goal) : v.goal.trim() ? [{ goal: v.goal.trim(), done_when: v.done_when.trim(), step: 0, after: [] }] : [], s = link.swarm;
    show(g("dw"), !swarm);
    text(g("goal"), swarm ? `One goal per line, up to ${MAX}` : "What do you want done?");
    text(g("name"), swarm ? "Name of the group" : "Name");
    show(g("order"), swarm && !isChain(v.goal));
    show(g("tests"), v.mode === "builder");
    const role = roleOf(v.role)?.name;
    text(g("picks"), [role || "", swarm ? "a group" : ""].filter(Boolean).join(", "));
    show(g("pre"), tasks.length > 1);
    html(g("pre"), tasks.length ? tasks.slice(0, MAX).map((t) => `<li style="--th:${threadVar(areaOf(v))};--step:${t.step}"><i class="thread"></i><span><b>${esc(shortTitle(t.goal))}</b>${role ? ` <span class="meta">${esc(role)}</span>` : ""}${t.after.length ? `<small>waits for ${esc(t.after.map((i) => shortTitle(tasks[i].goal)).join(" and "))}</small>` : ""}${t.done_when ? `<small>done when ${esc(t.done_when)}</small>` : ""}</span></li>`).join("") : "");
    const first = tasks.filter((t) => !t.after.length).length, later = tasks.length - first, w = plan(first, s?.limits, s?.missions?.filter((m) => m.state === "running").length), over = tasks.length > MAX;
    text(g("when"), over ? `That is ${tasks.length}. A group is ${MAX} at most, so take ${tasks.length - MAX} out.` : !w || (tasks.length < 2 && w.now && !s?.paused) ? `${usual(s?.missions)} It uses your Claude plan, like a chat you open yourself.`.trim() : w.queued ? `${w.now ? `${w.now} start${w.now === 1 ? "s" : ""} now` : "None can start yet"}, ${w.queued} wait${w.queued === 1 ? "s" : ""} for a free place (${w.running} of ${w.max} in use).` : `${later ? (first === 1 ? "The first starts" : `The first ${first} start`) : w.now === 1 ? "Starts" : "All start"} right away.${later ? ` ${later} wait${later === 1 ? "s" : ""} for results.` : ""}${s?.paused ? " Nothing starts before the pause is over." : ""}`);
    const broken = !s && link.swarmError ? (link.swarmError === "missing" ? "This version of Arqab can’t start agents yet." : plainly(link.swarmError)) : s && !s.available ? plainly(s.message) || "Claude Code wasn’t found on this computer, so nothing can be started from here." : "";
    // Without a project it starts nowhere in particular and may read the wrong folder: said while you can still choose.
    if (!broken && !over && !swarm && v.goal.trim().length > 12 && !v.project && (store.projects || []).length) text(g("when"), `No project chosen, so it may look in the wrong one. ${usual(s?.missions)}`.trim());
    // Said once, next to the button it is about. The short buttons would only be dead weight then.
    if (broken) text(g("when"), broken);
    form.toggleAttribute("data-shut", !!broken);
    for (const b of root.querySelectorAll(".st-now")) off(b, busy || !!broken || !s);
    if (bare && !broken) text(g("when"), "Write what you want done first.");
    const go = root.querySelector(".st-go");
    off(go, busy || broken || !s || over);
    text(go, busy ? "Starting" : tasks.length > 1 ? `Start ${tasks.length} agents` : "Start the agent");
  }
  form.addEventListener("input", (e) => {
    bare = false;
    if (e.target.name === "project") placed = true;
    if (e.target.name === "goal" && !placed) form.elements.project.value = named(e.target.value, (store.projects || []).filter((p) => !p.hidden));
    if (e.target.name === "kind") picked = true; if (e.target.name === "mode") touched = true; if (e.target.name === "role") fromRole(); draw(); });
  async function start(body) {
    busy = true; draw();
    try {
      const r = await post("/swarm/launch", body);
      await refresh();
      const ids = (r.missions || []).map((m) => m.id);
      toast(ids.length > 1 ? `${n(ids.length, "agent")} started.` : "Started.", ids.length < 2 ? {} : { action: "Stop them all", onAction: () => act(() => Promise.all(ids.map((id) => post("/swarm/kill", { id }))), "All of them are stopped.") });
      if (root.isConnected) location.hash = r.missions?.length === 1 ? `#/agents/m/${enc(r.missions[0].id)}` : "#/agents";
    } catch (err) { toast(plainly(err.message), { error: true }); } finally { busy = false; if (root.isConnected) draw(); }
  }
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    if (root.querySelector(".st-go").disabled) return;
    if (!form.elements.goal.value.trim()) { form.elements.goal.focus(); bare = true; return draw(); }
    start(payload(read()));
  });

  // ---------- what is next in your projects ----------
  let list = [];
  const E = form.elements, jobOn = (x, p = pulse.now) => p?.agents?.find((y) => y.state === "working" && y.project === x.slug && sameJob(nameOf(y), x.step));
  // Its words go into the box, to change before it starts. Words of your own that stood there can come back.
  function take(x) {
    const had = [E.goal.value, E.project.value, placed], put = ([a, b, c]) => { E.goal.value = a; E.project.value = b; placed = c; draw(); };
    put([x.step, x.slug, true]);
    if (had[0].trim() && !list.some((y) => y.step === had[0])) toast("Your own words were replaced.", { action: "Undo", onAction: () => root.isConnected && put(had) });
    scrollTo({ top: 0, behavior: "instant" }); E.goal.focus({ preventScroll: true }); E.goal.setSelectionRange(E.goal.value.length, E.goal.value.length);
  }
  root.addEventListener("click", (e) => {
    const b = e.target.closest("[data-open], [data-now], [data-rest]"), of = (slug) => list.find((y) => y.slug === slug);
    if (!b) return;
    if (b.dataset.now) { const x = of(b.dataset.now); start(payload({ kind: "one", goal: x.step, project: x.slug, mode: "scout" })); }
    else if ("rest" in b.dataset) { g("next").classList.add("all"); b.closest("p").remove(); root.querySelector(".extra .st-what")?.focus(); }
    else take(of(b.dataset.open));
  });
  if (g("next")) Promise.all([waiting(store.projects || [], undefined, undefined, finished()), heard(), finished().catch(() => null)]).then(([l, p, fin]) => {
    if (!root.isConnected) return;
    // What each step would bring, from Money: the one that brings money and that nobody started stands first.
    const all = fin?.money ? lineup(fin.pages, fin.money, todayIso()) : [];
    for (const x of l) x.brings = nextBrings(x.slug, fin?.money, all, x.step, sameJob);
    // What you can start stands first; what somebody is on already leads to them.
    const had = (x) => !jobOn(x, p) && writtenFor(x, p, link.swarm?.missions), free = (x) => !jobOn(x, p) && !had(x);
    list = [...l.filter((x) => free(x) && x.brings), ...l.filter((x) => free(x) && !x.brings), ...l.filter((x) => jobOn(x, p)), ...l.filter(had)];
    if (!l.length) return g("next").remove();
    const few = innerWidth <= 860 ? 3 : 4, lead = free(list[0]);
    g("list").innerHTML = list.map((x, i) => rowHtml(x, i, few, jobOn(x, p), had(x))).join("");
    if (lead) tissue(g("list").firstElementChild, { area: g("list").firstElementChild.dataset.area, seed: list[0].slug });
    if (l.length > few) g("next").insertAdjacentHTML("beforeend", `<p><button type="button" class="link" data-rest>${l.length - few} more</button></p>`);
    draw();
    pulse.on((now) => {
      if (!now) return;
      let any = false;
      for (const x of list) {
        const a = jobOn(x, now), b = root.querySelector(`.st-line[data-slug="${CSS.escape(x.slug)}"] > :is(.st-now, .st-on)`);
        const w = a ? null : writtenFor(x, now, link.swarm?.missions), next = a ? watchHtml(x, a) : w ? readHtml(x, w) : startHtml(x), kind = a ? "Watch" : w ? "Read it" : "Start";
        if (b && b.textContent !== kind) { b.outerHTML = next; any = true; }
      }
      if (any) draw();
    }, root);
  });
  watch(draw, root);
  refresh().catch(() => {});
  draw();
  if (innerWidth > 860) { E.goal.focus({ preventScroll: true }); E.goal.setSelectionRange(E.goal.value.length, E.goal.value.length); } // on a phone the keyboard would cover the page
}
