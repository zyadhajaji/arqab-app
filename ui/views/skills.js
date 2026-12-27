// Skills: everything your agents have been given, whether it earns its place, and switching off what doesn't.
import { AuthError, api, post } from "../lib/api.js";
import { day, esc, now, short } from "../lib/util.js";
import { closeSheet, confirmDialog, openSheet, toast } from "../lib/ui.js";
import { calm } from "../lib/motion.js";
import { tissue } from "../lib/cells.js";

const num = (v) => Number(v).toLocaleString("en-US");
const many = (v, word, words = `${word}s`) => `${num(v)} ${v === 1 ? word : words}`;
const RECENT = 30 * 86400;
const MOST = 60; // as many as the server takes in one go

// ---------- what the numbers mean (no page needed: tests/ui/skills.test.mjs) ----------
// Your stars win over the grade.
export const starsOf = (s) => s.stars ?? s.grade?.stars ?? null;
export const usedLately = (s, t = now()) => !!s.uses?.last && t - s.uses.last < RECENT;
// Worth its place: you gave it 3.5 or more, or the grade says keep, or it was used in the last 30 days.
export function earns(s, t = now()) {
  if (s.off || s.inner) return false;
  if (s.stars != null && s.stars < 3.5) return false;
  return s.stars != null || s.grade?.verdict === "keep" || usedLately(s, t);
}
export const lowGrade = (s) => (s.stars != null ? s.stars <= 2 : s.grade?.verdict === "off");
// Graded "off", yet in use: worth a look, never a reason to switch it off for you.
export const conflict = (s, t = now()) => lowGrade(s) && usedLately(s, t);
// Can go: few stars and not in use, or never used since the count began and without good stars. `idle` is set in `normal`.
export const canGo = (s, t = now()) => !s.off && !s.inner && !conflict(s, t) && (lowGrade(s) || !!s.idle && (starsOf(s) ?? 0) < 3.5);
// Every skill lies in exactly one of these, in the order they are shown: first what the advice above the list is about.
export function bandOf(s, t = now()) {
  if (s.off) return "off";
  if (canGo(s, t)) return "low";
  if (starsOf(s) == null) return "none";
  return earns(s, t) ? "keep" : "mid";
}
export const BANDS = ["low", "keep", "none", "mid", "off"];
const inBand = (b) => (s) => !s.inner && bandOf(s) === b;
export const VIEWS = {
  all: { label: "All skills", has: () => true, empty: "No skills found on this computer." },
  keep: { label: "Worth keeping", has: inBand("keep"), empty: "Nothing here yet. Skills land here when they have good stars, or stars and use." },
  mid: { label: "In between", has: inBand("mid"), empty: "Nothing in between." },
  low: { label: "Can go", has: inBand("low"), empty: "Nothing here is worth switching off." },
  none: { label: "No stars yet", has: inBand("none"), empty: "Every skill has stars." },
  off: { label: "Off", has: inBand("off"), empty: "Nothing is switched off." },
  never: { label: "Never used", counts: true, has: (s) => !s.off && !s.inner && !s.uses.total, empty: "Every skill has been used at least once." },
  overlap: { label: "Overlapping", has: (s) => !s.off && !s.inner && !!s.grade?.same_as, empty: "No two skills do the same job." },
  fix: { label: "Needs fixing", has: (s) => !s.off && !s.inner && (s.changed || s.stars == null && s.grade?.verdict === "improve"), empty: "Nothing needs fixing." },
};

// Fills in what an older server or the sample data leaves out.
export function normal(d) {
  const uses = { total: 0, main: 0, sub: 0, calls: 0, typed: 0, opened: 0, other_pc: 0, last: null, failed: 0, went_on: 0, error_after: 0 };
  const full = {
    dir: "", targets: [], groups: [], listing: null, grading: [], grading_problem: null, missing: null, ...d,
    usage: { ready: false, read: 0, to_read: 0, logs: 0, since: null, machines: [], surveys: 0, others: {}, ...d.usage },
    skills: (d.skills || []).map((s) => ({ id: s.name, source: "yours", group: null, inner: false, copies: [], same: [], linked_in: [], off: false, tokens: 0, tokens_whole: 0, grade: null, stars: null, switch: { by: "arqab" }, ...s, uses: { ...uses, ...s.uses } })),
  };
  for (const s of full.skills) s.idle = unused(full, s);
  return full;
}

export function totals(d, t = now()) {
  const real = d.skills.filter((s) => !s.inner), on = real.filter((s) => !s.off), good = on.filter((s) => earns(s, t)), rest = on.filter((s) => !earns(s, t));
  // Only Claude's list is measured; Codex keeps its own.
  const cost = (l) => l.filter((s) => s.source !== "codex").reduce((n, s) => n + s.tokens, 0);
  return { have: real.length, inner: d.skills.length - real.length, off: real.length - on.length, good: good.length, rest: rest.length, cost: cost(on), restCost: cost(rest), cutGood: good.filter((s) => s.cut).length };
}

// What a plugin is worth: the middle of its graded skills, never its best one.
export function average(l) {
  const got = l.filter((s) => !s.inner).map(starsOf).filter((v) => v != null);
  return got.length ? Math.round((got.reduce((n, v) => n + v, 0) / got.length) * 2) / 2 : null;
}
// One row per skill, and one per plugin however many skills it has.
export function rows(d, view, words = [], sort = "stars") {
  const has = typeof view === "function" ? view : VIEWS[view].has, found = d.skills.filter((s) => has(s) && words.every((w) => s.find.includes(w)));
  const out = [], groups = new Map(d.groups.map((g) => [`${g.source} ${g.name}`, g]));
  const at = new Map();
  for (const s of found) {
    const key = s.group ? `${s.source} ${s.group}` : null;
    if (!key) { out.push({ skill: s, list: [s] }); continue; }
    if (!at.has(key)) {
      const g = groups.get(key) || { id: key, name: s.group, source: s.source, can: false };
      const row = { group: g, list: [], of: d.skills.filter((x) => x.group === s.group && x.source === s.source && !x.inner).length };
      at.set(key, row);
      out.push(row);
    }
    at.get(key).list.push(s);
  }
  const key = {
    stars: (l) => average(l) ?? 0,
    used: (l) => l.reduce((n, s) => n + s.uses.total, 0),
    last: (l) => Math.max(...l.map((s) => s.uses.last || 0)),
    cost: (l) => l.reduce((n, s) => n + s.tokens, 0),
  };
  const by = (a, b) => (sort === "name" ? 0 : key[sort](b) - key[sort](a)) || key.used(b) - key.used(a);
  for (const r of out) if (r.group) r.list.sort((a, b) => a.inner - b.inner || by([a], [b]) || a.id.localeCompare(b.id));
  const label = (r) => (r.group ? r.group.name : r.skill.name);
  return out.sort((a, b) => by(a.list, b.list) || label(a).localeCompare(label(b)));
}

// `same_as` is a name an agent wrote. It is a link only when exactly one other skill has it.
export function twin(d, s) {
  const n = s.grade?.same_as?.toLowerCase();
  if (!n) return null;
  const hits = d.skills.filter((x) => x.id !== s.id && !x.inner && [x.id, x.name, x.folder].some((v) => v?.toLowerCase() === n));
  return hits.length === 1 ? hits[0] : null;
}

// How many can go, and how many of those can go without a second thought.
export function headline(d, t = now()) {
  const p = proposal(d, t), have = d.skills.filter((s) => !s.inner);
  return {
    have: have.length, low: have.filter((s) => canGo(s, t)).length, off: have.filter((s) => s.off).length,
    ready: p.mine.filter((x) => x.tick).length + p.plugins.filter((x) => x.tick).reduce((n, x) => n + x.count, 0),
  };
}

// The one sentence above the list, and its one button (`act`), from what the chats and the stars show. The first that is true:
// skills that can go, all in one press; skills in use that nobody rated; a skill that seems to be missing; nothing.
export function tip(d, t = now()) {
  const n = headline(d, t), on = d.skills.filter((s) => !s.inner && !s.off), go = on.filter((s) => canGo(s, t)), since = d.usage.since ? ` since ${day(d.usage.since)}` : "";
  if (!d.usage.ready) return { say: `Counting which skills you use${d.usage.to_read ? `: ${num(d.usage.read)} of ${num(d.usage.to_read)} chats read` : ""}.`, act: null };
  if (n.ready) {
    const idle = go.filter((s) => s.idle).length, few = go.length - idle;
    const why = !few ? `${go.length === 1 ? "it was" : "they were"} never used${since}` : !idle ? `${go.length === 1 ? "it has" : "they have"} few stars and nobody used ${go.length === 1 ? "it" : "them"} lately` : `${num(idle)} ${idle === 1 ? "was" : "were"} never used${since}, ${num(few)} ${few === 1 ? "has" : "have"} few stars`;
    const rest = go.length - n.ready; // not in the button's number, so the sentence says why
    return { say: `${num(go.length)} of your ${many(on.length, "skill")} can go: ${why}.${rest ? ` ${num(rest)} of them can’t go alone.` : ""}`, act: "clean", label: n.ready === 1 ? "Switch it off" : `Switch off ${num(n.ready)} together` };
  }
  const bare = on.filter((s) => starsOf(s) == null && s.uses.total && !s.grading);
  if (bare.length && !d.grading.length) return { say: `You use ${bare.length === 1 ? "one skill" : `${num(bare.length)} skills`} without stars; an agent can read ${bare.length === 1 ? "it" : "them"} and say if ${bare.length === 1 ? "it helps" : "they help"}.`, act: "grade", ids: bare.slice(0, MOST).map((s) => s.id), label: bare.length > MOST ? `Rate the first ${MOST}` : `Rate ${bare.length === 1 ? "it" : num(bare.length)}` };
  if (d.missing) return { say: missingText(d.missing), act: "make", label: "Make this skill" };
  if (go.length) return { say: `${num(go.length)} of your ${many(on.length, "skill")} could go, but none that Arqab can switch off by itself.`, act: "clean", label: "See why" };
  return { say: d.grading.length ? "Agents are giving skills their stars now." : "Every skill here earns its place. Nothing to do.", act: null };
}
// Said only with the chats that show it.
export const missingText = (m) => `You may lack a skill for “${m.name}”: ${m.chats.length} of your chats since ${day(Math.min(...m.chats.map((c) => c.at)))} were about it, and no skill is.`;

const usedText = (s, t) => `used ${times(s.uses.total)}${s.uses.last ? `, last ${onDay(s.uses.last, t)}` : ""}`;
// What "Clean up" suggests. `tick` is false wherever the logs or your stars speak against it.
export function proposal(d, t = now()) {
  const ready = d.usage.ready, mine = [], plugins = [], account = [];
  const low = (s) => !s.off && !s.inner && (lowGrade(s) || canGo(s, t));
  const why = (s) => (!lowGrade(s) ? `Never used${d.usage.since ? ` in your chats since ${day(d.usage.since)}` : ""}.` : s.stars != null ? `You gave it ${s.stars} stars.` : s.grade.why || "An agent found it not worth its place.");
  for (const s of d.skills.filter((x) => low(x) && !x.group && x.source !== "codex")) {
    const clash = conflict(s, t);
    const item = { kind: "skill", id: s.id, name: s.name, tokens: s.tokens, tick: ready && !clash, why: why(s), clash: clash ? `But it was ${usedText(s, t)}.` : "", uses: s.uses.total && !clash ? `Was ${usedText(s, t)}.` : "" };
    (s.source === "yours" ? mine : account).push(item);
  }
  for (const g of d.groups.filter((x) => x.can && !x.off)) {
    const all = d.skills.filter((s) => s.group === g.name && s.source === g.source && !s.inner), good = all.filter((s) => earns(s, t)), bad = all.filter(low);
    if (!bad.length || bad.length * 2 < all.length) continue;
    const used = all.filter((s) => s.uses.total), left = all.length - bad.length;
    const names = (l) => l.slice(0, 3).map((s) => s.name).join(", ") + (l.length > 3 ? ` and ${l.length - 3} more` : "");
    plugins.push({
      kind: "plugin", id: g.id, name: g.name, count: all.length, tokens: all.reduce((n, s) => n + s.tokens, 0), tick: ready && !good.length && !left && !used.some((s) => usedLately(s, t)),
      why: left ? `${bad.length} of its ${many(all.length, "skill")} aren't worth keeping.` : `${many(all.length, "skill")}, none worth keeping.`,
      clash: good.length ? `But you would lose ${names(good)}.` : "", uses: used.length ? (good.length ? "" : `${names(used)} ${used.length === 1 ? "was" : "were"} used before.`) : "Never used.",
    });
  }
  const by = (a, b) => b.tick - a.tick || b.tokens - a.tokens;
  // Low ones inside a plugin that is worth keeping: named too, so that the sheet holds as many as the headline says.
  const inside = d.skills.filter((s) => low(s) && !conflict(s, t) && (s.group || s.source === "codex") && !plugins.some((p) => d.groups.some((g) => g.id === p.id && g.name === s.group && g.source === s.source)));
  return { mine: mine.sort(by), plugins: plugins.sort(by), account: account.sort(by), inside };
}

// ---------- pieces ----------
const STAR = "M10 1.6l2.6 5.5 6 .8-4.4 4.2 1.1 6L10 15.2 4.7 18.1l1.1-6L1.4 7.9l6-.8z";
function stars(v, own) {
  if (v == null) return `<span class="sk-stars none"></span>`;
  return `<span class="sk-stars" role="img" aria-label="${v} of 5 stars${own ? ", yours" : ""}"><svg viewBox="0 0 104 20" aria-hidden="true">${[0, 1, 2, 3, 4].map((i) => {
    const full = Math.max(0, Math.min(1, v - i));
    return `<g transform="translate(${i * 21})"><path class="o" d="${STAR}"/>${full ? `<path class="f" d="${STAR}"${full < 1 ? ' style="clip-path:inset(0 50% 0 0)"' : ""}/>` : ""}</g>`;
  }).join("")}</svg>${own ? `<small>yours</small>` : ""}</span>`;
}
const first = (s) => s.grade?.what || /^.{20,}?[.!?](?=\s|$)/s.exec(s.description || "")?.[0] || s.description || "";
// "label-sheet" is a folder; the skill is "Label sheet". The folder's own name stands under "Everything about it".
const SHORT = /^(?:ai|api|ar|crm|css|csv|docx|gif|html|kpi|mcp|nda|pdf|pptx|qa|sdk|seo|sql|ui|url|ux|wcag|xlsx)$/i;
export const plainName = (name) => String(name || "").replace(/^[\w-]+:/, "").split(/[-_\s]+/).filter(Boolean).map((w, i) => (SHORT.test(w) ? w.toUpperCase() : i ? w : w[0].toUpperCase() + w.slice(1))).join(" ");
const label = (s) => plainName(s.inner ? s.folder : s.name) || s.id;
// The day a skill last helped, the way you would say it.
const WEEKDAY = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
export function onDay(secs, t = now()) {
  const a = new Date(secs * 1000), b = new Date(t * 1000), gone = Math.round((new Date(b.getFullYear(), b.getMonth(), b.getDate()) - new Date(a.getFullYear(), a.getMonth(), a.getDate())) / 864e5);
  return gone <= 0 ? "today" : gone === 1 ? "yesterday" : gone < 7 ? `on ${WEEKDAY[a.getDay()]}` : `on ${day(secs)}${a.getFullYear() === b.getFullYear() ? "" : ` ${a.getFullYear()}`}`;
}
const times = (n) => (n === 1 ? "once" : `${num(n)} times`);
const lastText = (d, u) => (u.total ? `Used ${times(u.total)}${u.last ? `, last ${onDay(u.last)}` : ""}` : d.usage.ready ? "Never used" : "");
const FROM = { claude: "Claude account", codex: "Codex" };
const metaText = (d, u, source) => [lastText(d, u), FROM[source]].filter(Boolean).join(", ");
// The switch stands beside the row, not in it: a press on it never opens the row.
const toggle = (s) => (s.switch?.by === "arqab" && !s.inner ? `<button class="sk-sw" type="button" role="switch" data-flip="${esc(s.id)}" aria-checked="${!s.off}" aria-label="${esc(label(s))}"><i></i></button>` : "");

function skillRow(d, s, t) {
  const u = s.uses, sw = toggle(s), notes = [
    conflict(s, t) ? `<span class="sk-flag">Few stars, but in use</span>` : "",
    s.changed ? `<span class="sk-flag">Changed since it got its stars</span>` : "",
    s.grading ? `<span class="sk-flag">Getting its stars now</span>` : "",
  ].join("");
  return `<li class="sk${s.off ? " is-off" : ""}${sw ? " has-sw" : ""}"><details data-id="${esc(s.id)}" data-keep="sk-${esc(s.id)}"><summary>
    <span class="sk-name">${esc(label(s))}${s.off && !sw ? ` <em>off</em>` : ""}</span>${stars(starsOf(s), s.stars != null)}<span class="sk-last">${metaText(d, u, s.source)}</span>
    <span class="sk-text"><span class="sk-what">${first(s) ? esc(first(s)) : "Doesn't say what it is for"}</span>${notes}</span></summary><div class="sk-more"></div></details>${sw}</li>`;
}

function groupRow(d, r, band) {
  const g = r.group, uses = r.list.reduce((n, s) => n + s.uses.total, 0), last = Math.max(0, ...r.list.map((s) => s.uses.last || 0));
  const whole = r.list.filter((s) => !s.inner).length;
  return `<li class="sk group${g.off ? " is-off" : ""}"><details data-group="${esc(`${g.source} ${g.name}`)}" data-band="${band}" data-keep="skg-${band}-${esc(g.id)}"><summary>
    <span class="sk-name">${esc(plainName(g.name))}${g.off ? ` <em>off</em>` : ""}</span>${stars(average(r.list))}<span class="sk-last">${metaText(d, { last, total: uses }, g.source)}</span>
    <span class="sk-text"><span class="sk-what"><b>${whole === r.of ? `Plugin, ${many(r.of, "skill")}` : `${whole} of the plugin's ${num(r.of)} skills`}</b></span></span></summary><div class="sk-in"></div></details></li>`;
}

// What to do with a skill, from what is known: its use in your chats and its stars. `off`: the button that switches it off comes with it.
const AGED = 14 * 86400;
export const unused = (d, s, t = now()) => d.usage.ready && !s.off && !s.inner && !s.uses.total && !!d.usage.since && t - d.usage.since >= AGED;
export function advice(d, s, t = now()) {
  const st = starsOf(s), u = s.uses;
  if (s.off) return { say: "Off. No agent sees it.", off: false };
  if (conflict(s, t)) return { say: `Few stars, yet ${usedText(s, t)}. Look before you switch it off.`, off: true };
  if (lowGrade(s)) return { say: "Can go: it has few stars and nobody used it lately.", off: true };
  if (usedLately(s, t)) return { say: `Keep it: ${usedText(s, t)}.`, off: false };
  if (unused(d, s, t)) return { say: `${st >= 3.5 ? "Good, but never used" : "Can go: never used"} in your chats since ${day(d.usage.since)}.`, off: true };
  if (st >= 3.5) return { say: "Keep it: it has good stars.", off: false };
  if (u.total) return { say: `Not used lately: ${usedText(s, t)}.`, off: true };
  return { say: d.usage.ready ? "Never used so far. Too early to say." : "How often it is used isn’t counted yet, and it has no stars.", off: false };
}
const SCORES = [["does", "Adds something Claude lacks"], ["clear", "Clear steps"], ["trigger", "Starts at the right time"], ["works", "Works on this computer"], ["fits", "Fits your work"]];
function more(d, s) {
  const u = s.uses, g = s.grade, same = twin(d, s);
  const outcome = [u.went_on && `the agent went on afterwards ${u.went_on === u.total ? "every time" : `${u.went_on} of ${u.total} times`}`, u.failed && `the skill failed to load ${many(u.failed, "time")}`, u.error_after && `some tool error came later in the same turn ${many(u.error_after, "time")}`].filter(Boolean).join("; ");
  const parts = [u.calls && `${num(u.calls)} called by the agent`, u.typed && `${num(u.typed)} typed by you`, u.opened && `${num(u.opened)} by opening its files`].filter(Boolean).join(", ");
  const how = s.switch || {};
  const why = s.stars != null ? `You gave it ${many(s.stars, "star")}.${g?.why ? ` The agent said: ${g.why}` : ""}` : g?.why || "";
  const from = { yours: "It is one of your own.", claude: "It comes with your Claude account.", plugin: `It is part of the ${plainName(s.group)} plugin.`, codex: "It belongs to Codex." }[s.source] || "";
  const tip = s.inner ? null : advice(d, s);
  return `${tip ? `<p><b>${esc(tip.say)}</b></p>` : ""}${why && !/never used/i.test(tip?.say || "") ? `<p>${esc(why)}</p>` : ""}
    ${g?.warn ? `<p><b>Careful:</b> ${esc(g.warn)}</p>` : ""}
    <p>${u.total ? `Used ${times(u.total)}: ${num(u.main)} in your own chats, ${num(u.sub)} by agents they sent out.` : d.usage.ready && !/never used/i.test(tip?.say || "") ? "Never used in the chats Arqab can read." : ""} ${esc(from)}</p>
    <div class="acts">${tip?.off && how.by === "arqab" ? `<button class="btn" type="button" data-drop>Switch it off</button>` : ""}${how.href ? `<a class="ghost" href="${esc(how.href)}" target="_blank" rel="noopener noreferrer">Open on claude.ai</a>` : ""}<button class="ghost" type="button" data-grade${s.grading ? " disabled" : ""}>${s.grading ? "Getting its stars" : g ? "Rate it again" : "Let an agent rate it"}</button></div>
    ${how.by === "arqab" || !how.note ? "" : `<p class="hint">${esc(how.note)}</p>`}
    <fieldset class="sk-mine"><legend>${s.stars == null ? "Give it your own stars" : "Your stars"}</legend>${[1, 2, 3, 4, 5].map((n) => `<button type="button" data-star="${n}" aria-pressed="${s.stars === n}" aria-label="${many(n, "star")}"><svg viewBox="0 0 20 20" aria-hidden="true"><path class="${s.stars >= n ? "f" : "o"}" d="${STAR}"/></svg></button>`).join("")}${s.stars != null ? `<button type="button" class="wide" data-star="">Use the agent’s stars</button>` : ""}</fieldset>
    <details class="more sk-all" data-keep="skm-${esc(s.id)}"><summary>Everything about it</summary><div>
      ${g?.fix ? `<p><b>What would help most:</b> ${esc(g.fix)}</p>` : ""}
      ${g?.same_as ? `<p><b>Does the same job as</b> ${same ? `<button class="sk-link" type="button" data-go="${esc(same.id)}">${esc(label(same))}</button>` : esc(g.same_as)}.</p>` : ""}
      ${u.total ? `<p><b>Use:</b> ${parts}${u.other_pc ? `; ${num(u.other_pc)} on another computer` : ""}.${outcome ? ` What the logs show: ${outcome}.` : ""}</p>` : ""}
      ${s.source === "codex" ? "" : `<p><b>Cost:</b> ${s.inner ? "nothing until it is opened; Claude's list doesn't name it" : s.off ? "nothing while it is off" : `about ${num(s.tokens)} tokens in every chat${s.cut ? `. Its description is cut short to fit; whole, it would take about ${num(s.tokens_whole)}` : ""}${s.measured ? "" : " (guessed from its length)"}`}.</p>`}
      ${g ? `<dl class="sk-scores">${SCORES.filter(([k]) => g[k]).map(([k, l]) => `<div><dt>${l}</dt><dd>${g[k]} of 5</dd></div>`).join("")}</dl><p class="hint">Rated ${g.at ? day(g.at) : ""} by an agent that read the whole skill${s.stars != null ? `: ${g.stars} stars` : ""}.</p>` : ""}
      ${s.description ? `<p class="sk-desc"><b>When it starts:</b> ${esc(s.description)}</p>` : ""}
      <p class="mono dim">${esc(s.name)}<br>${s.copies.map((c) => esc(short(c))).join("<br>") || esc(short(s.path))}</p></div></details>`;
}

// The advice: one sentence, one button. What it speaks about stands first in the list, so nothing is listed twice.
function headHtml(d, t) {
  const real = d.skills.filter((s) => !s.inner);
  if (!real.length) return `<h2>No skills yet</h2><p>A skill is a page of steps an agent follows for one kind of job. The ones you add show up here.</p><button class="btn" type="button" data-folder>Make your first skill</button>`;
  const x = tip(d, t);
  return `<p class="sk-say">${esc(x.say)}</p>${x.act ? `<button class="btn" type="button" data-tip="${x.act}">${esc(x.label)}</button>` : ""}`;
}
// What seems to be missing, with the chats that show it. Nothing is said without them.
function missingHtml(d, t) {
  const m = d.missing; if (!m?.chats?.length) return "";
  const top = tip(d, t).act === "make";
  return `<h2>${top ? "The chats that show it" : "Perhaps missing"}</h2>${top ? "" : `<p>${esc(missingText(m))}</p>`}<ul>${m.chats.slice(0, 3).map((c) => `<li><a href="#/c/${encodeURIComponent(c.id)}">${esc(c.title)}</a> <span class="meta">${esc(day(c.at))}</span></li>`).join("")}</ul>${top ? "" : `<button class="link" type="button" data-make>Make this skill</button>`}`;
}

// Behind "More": what the stars and the counts mean, in two lines.
function aboutHtml(d) {
  const u = d.usage;
  return `<p>Stars say how useful a skill is for you. Yours count before an agent's.</p>
    <p>${u.ready ? `Use is counted from your chats on this computer${u.machines.length ? ` and ${u.machines.map(esc).join(", ")}` : ""}${u.since ? `, since ${day(u.since)} ${new Date(u.since * 1000).getFullYear()}` : ""}.` : u.to_read ? `Counting how often each one is used: ${num(u.read)} of ${num(u.to_read)} chats read.` : "How often each one is used isn’t known yet."}</p>`;
}

// ---------- your own skills folder ----------
const AGENT_DIR = { ".claude": "Claude Code", ".codex": "Codex", ".cursor": "Cursor", ".gemini": "Gemini", ".agents": "Shared agents folder" };
const agentOf = (path) => { const part = String(path).split(/[\\/]/).filter(Boolean).reverse().find((x) => x.startsWith(".")); return AGENT_DIR[part] || part?.slice(1) || short(path); };
function describeSync(r) {
  const line = (l, list) => (list?.length ? `<li><b>${l}</b> ${list.map(esc).join(", ")}</li>` : "");
  return `<ul>${line("Moved here:", r.adopted)}${line("Newly linked:", r.linked)}${line("Links repaired:", r.fixed)}${r.already_ok ? `<li>${many(r.already_ok, "link")} already right.</li>` : ""}
    ${line("Left alone, a real folder is in the way:", r.conflicts)}${r.errors?.length ? `<li class="red"><b>Couldn't be linked:</b> ${r.errors.map(esc).join(", ")}</li>` : ""}
    ${line("Not installed on this computer:", r.skipped_targets)}${r.backup_dir ? `<li><b>Originals kept in</b> <span class="mono">${esc(r.backup_dir)}</span></li>` : ""}</ul>`;
}

let kept = null; // what the last change did, with its Undo, until the next one
const query = () => new URLSearchParams(location.hash.split("?").slice(1).join("?"));
const say = (e) => (e.offline ? e.message : `Something went wrong: ${e.message}`);

export async function skills() {
  let d;
  try { d = prepare(await api("/skills")); } catch (e) {
    if (e instanceof AuthError || e.offline) throw e;
    return { title: "Skills", html: `<div class="v-skills"><a class="back" href="#/agents">← Agents</a><h1>Skills</h1><div class="empty"><h2>The list didn't load</h2><p>${esc(e.message)}. Nothing was switched.</p><button class="ghost" type="button" data-again>Try again</button></div></div>`, after(root) { root.querySelector("[data-again]").addEventListener("click", () => document.dispatchEvent(new Event("arqab:changed"))); } };
  }
  const q = query();
  let view = VIEWS[q.get("show")] ? q.get("show") : "all", sort = ["used", "last", "cost", "name"].includes(q.get("sort")) ? q.get("sort") : "stars";
  function prepare(x) {
    const n = normal(x);
    for (const s of n.skills) s.find = `${s.id} ${label(s)} ${s.name} ${s.group || ""} ${s.grade?.what || ""} ${s.description || ""}`.toLowerCase();
    return n;
  }
  const some = d.skills.length > 0;
  const html = `<div class="v-skills"><a class="back" href="#/agents">← Agents</a><h1>Skills${some ? ` <span class="num">${num(d.skills.filter((s) => !s.inner).length)}</span>` : ""}</h1>
    <div class="sk-find"${some ? "" : " hidden"}><input class="field" type="search" placeholder="Find a skill" aria-label="Find a skill" autocomplete="off" value="${esc(q.get("q") || "")}">
      <button class="ghost" type="button" data-more aria-expanded="false" aria-controls="sk-about">More</button></div>
    <div class="sk-about" id="sk-about" hidden><div class="acts"><label class="sk-sort">Show <select class="field" name="show">${Object.keys(VIEWS).map((k) => `<option value="${k}"></option>`).join("")}</select></label><label class="sk-sort">Sort by <select class="field" name="sort"><option value="stars">stars</option><option value="used">times used</option><option value="last">last used</option><option value="cost">length</option><option value="name">name</option></select></label><button class="ghost" type="button" data-folder>Your skills folder</button><button class="ghost" type="button" data-gradeall></button></div><div data-about></div></div>
    <div class="sk-note" role="status"></div>
    <div class="sk-two"><div class="sk-side"><section class="sk-top"><div class="sk-head">${headHtml(d, now())}</div></section></div>
    <div class="sk-list"></div><section class="sk-gap">${missingHtml(d, now())}</section></div></div>`;
  return {
    title: "Skills", html,
    after(outer) {
      const root = outer.querySelector(".v-skills"), list = root.querySelector(".sk-list"), find = root.querySelector("[type=search]"), pick = root.querySelector("[name=sort]"), show = root.querySelector("[name=show]"), note = root.querySelector(".sk-note");
      pick.value = sort;
      const byId = (id) => d.skills.find((s) => s.id === id);
      const cell = root.querySelector(".sk-top"), head = root.querySelector(".sk-head");
      let lamp = null;
      const light = () => { const on = !!head.querySelector("[data-tip]"); cell.classList.toggle("sk-cell", on); if (on) lamp ||= tissue(cell, { area: "var(--t-ochre)", seed: "skills" }); else { lamp?.remove(); lamp = null; } };
      light();
      // A skill you just switched keeps its place until you look at something else.
      let shown = new Map(), stay = new Map();
      const place = (s) => stay.get(s.id) || bandOf(s);
      // Among those worth switching off, the ones you can switch here come first, the worst on top.
      const can = (r) => (r.group ? r.group.can : r.skill.switch?.by === "arqab"), worst = (b, l) => (b === "low" && sort === "stars" ? l.reverse().sort((x, y) => can(y) - can(x)) : l);
      const line = (r, band, t) => { if (!r.group) return skillRow(d, r.skill, t); shown.set(`${band} ${r.group.source} ${r.group.name}`, r); return groupRow(d, r, band); };
      function draw(open = new Set([...list.querySelectorAll("details[open]")].map((x) => x.dataset.keep))) {
        const t = now(), words = find.value.toLowerCase().split(/\s+/).filter(Boolean), at = document.activeElement?.closest?.(".sk-list [data-flip], .sk-list summary, .sk-list [data-star]"), key = at && (at.dataset.flip ? `[data-flip="${CSS.escape(at.dataset.flip)}"]` : `[data-keep="${CSS.escape(at.closest("[data-keep]").dataset.keep)}"] > summary`);
        shown = new Map();
        cell.hidden = words.length > 0; root.querySelector(".sk-gap").hidden = words.length > 0 || view !== "all";
        const bare = d.skills.filter((s) => !s.inner && !s.off && starsOf(s) == null && !s.grading).length, rate = root.querySelector("[data-gradeall]"); rate.hidden = !bare || d.grading.length > 0; rate.textContent = bare > MOST ? `Rate the first ${MOST}` : `Rate the ${bare === 1 ? "one" : num(bare)} without stars`;
        const has = BANDS.includes(view) ? (s) => !s.inner && place(s) === view : VIEWS[view].has, lines = (l, band) => `<ul>${l.map((r) => line(r, band, t)).join("")}</ul>`;
        const really = (v) => d.skills.filter((s) => !s.inner && VIEWS[v].has(s)).length;
        const top = (name, n, side = "") => `<div class="sk-h"><h2>${name} <span class="num">${num(n)}</span></h2>${side}</div>`;
        if (view === "all" && !words.length) {
          const parts = BANDS.map((b) => [b, worst(b, rows(d, (s) => !s.inner && place(s) === b, [], sort))]).filter(([, l]) => l.length), few = parts.reduce((n, [, l]) => n + l.length, 0) <= 14;
          list.innerHTML = parts.map(([b, l]) => `<section>${parts.length > 1 ? top(VIEWS[b].label, really(b)) : ""}${lines(few ? l : l.slice(0, 5), b)}${few || l.length <= 5 ? "" : `<button class="ghost sk-rest" type="button" data-band="${b}">Show all ${num(really(b))}</button>`}</section>`).join("");
        } else {
          const l = worst(view, rows(d, has, words, sort)), n = l.reduce((m, r) => m + r.list.length, 0);
          list.innerHTML = `<section>${top(words.length ? `Found${view === "all" ? "" : ` in “${VIEWS[view].label}”`}` : VIEWS[view].label, words.length ? n : really(view), view === "all" ? "" : `<button class="link" type="button" data-band="all">${words.length ? "Look in all skills" : "Back to all"}</button>`)}${l.length ? lines(l, view) : `<p class="sk-nil">${words.length ? "No skill matches that. Try fewer words." : VIEWS[view].counts && !d.usage.ready ? "Still counting." : VIEWS[view].empty}</p>`}</section>`;
        }
        // Rows inside an open plugin appear only once it is open, so go around once per level.
        for (let i = 0; i < 3; i++) list.querySelectorAll("details:not([open])").forEach((x) => { if (open.has(x.dataset.keep)) { x.open = true; fill(x); } });
        for (const o of show.options) { const v = VIEWS[o.value]; o.textContent = `${v.label} (${v.counts && !d.usage.ready ? "…" : num(d.skills.filter((s) => v.has(s) && !s.inner).length)})`; }
        show.value = view;
        root.querySelector("[data-about]").innerHTML = aboutHtml(d);
        if (key) list.querySelector(key)?.focus({ preventScroll: true });
        const p = new URLSearchParams(); if (view !== "all") p.set("show", view); if (sort !== "stars") p.set("sort", sort); if (find.value) p.set("q", find.value);
        const h = `#/skills${p.size ? `?${p}` : ""}`;
        if (location.hash !== h) history.replaceState(history.state, "", h);
      }
      // What a row holds is written when it is opened: 300 rows stay light.
      function fill(x) {
        if (x.dataset.id) { const box = x.querySelector(".sk-more"); if (!box.innerHTML) box.innerHTML = more(d, byId(x.dataset.id)); return; }
        if (!x.dataset.group) return;
        const box = x.querySelector(".sk-in"), r = shown.get(`${x.dataset.band} ${x.dataset.group}`);
        if (box.innerHTML || !r) return;
        const g = r.group;
        box.innerHTML = `${g.description ? `<p>${esc(g.description)}</p>` : ""}<div class="sk-gnote">${g.can ? `<button class="ghost" type="button" data-plugin="${esc(g.id)}" data-on="${g.off}">Switch the whole plugin ${g.off ? "on" : "off"}</button>` : ""}<span class="hint">${esc(g.note || "")}</span></div><ul>${r.list.map((s) => skillRow(d, s, now())).join("")}</ul>`;
      }
      // Another part of the list: from its first line, wherever you pressed.
      function look(to) {
        view = to; stay.clear(); draw(new Set());
        const y = to === "all" ? 0 : list.getBoundingClientRect().top + scrollY - document.querySelector(".top").offsetHeight - 8;
        scrollTo({ top: Math.max(0, y), behavior: calm() ? "instant" : "smooth" });
        list.querySelector("summary")?.focus({ preventScroll: true });
      }
      const drawNote = () => {
        note.innerHTML = kept ? `<div>${kept.html}</div>${kept.undo ? `<button class="ghost" type="button" data-undo>Undo</button>` : ""}<button class="ghost" type="button" data-hush>Close</button>` : d.grading.length ? `<div>${many(d.grading.reduce((n, g) => n + Object.keys(g.skills).length, 0), "skill")} getting stars. <a href="#/agents">See the agents</a></div>` : d.grading_problem ? `<div>${esc(d.grading_problem)}</div>` : "";
      };
      let last = "";
      async function reload(quiet) {
        const raw = await api("/skills"), same = JSON.stringify({ ...raw, now: 0 });
        if (!root.isConnected || (quiet && same === last)) return;
        last = same;
        d = prepare(raw);
        head.innerHTML = headHtml(d, now()); root.querySelector(".sk-gap").innerHTML = missingHtml(d, now()); light();
        draw(); drawNote();
      }
      // Switches skills and plugins, says what changed, and offers the way back.
      async function flip(skillIds, plugins, on) {
        const one = skillIds.length === 1 && !plugins.length ? byId(skillIds[0]) : null;
        if (one) stay.set(one.id, place(one));
        else note.innerHTML = `<div>${on ? "Switching on" : "Switching off"}…${plugins.length > 1 ? ` ${many(plugins.length, "plugin")}, a few seconds each.` : ""}</div>`;
        try {
          const r = await post("/skills/switch", { skills: skillIds, plugins, on });
          const ids = (k) => r.changed.filter((c) => c.kind === k).map((c) => c.id);
          const n = r.changed.reduce((m, c) => m + (c.kind === "plugin" ? d.skills.filter((s) => !s.inner && s.source === "plugin" && s.group === d.groups.find((g) => g.id === c.id)?.name).length || 1 : 1), 0);
          const li = (c, text) => `<li><b>${esc(plainName(c.id.replace(/@synced$/, "")))}</b> ${esc(text)}</li>`;
          if (one && r.changed.length) {
            await reload();
            toast(`${label(one)} is ${on ? "on" : "off"} in new chats.`, { action: "Undo", onAction: () => flip(skillIds, [], !on) });
            return;
          }
          kept = {
            html: `${r.changed.length ? `<p><b>Switched ${on ? "on" : "off"}: ${many(n, "skill")}.</b> New chats follow; open ones keep what they started with. Nothing was deleted.</p><details class="more"><summary>Which ones</summary><ul>${r.changed.map((c) => li(c, c.did)).join("")}</ul></details>` : ""}${r.failed.length ? `<p class="red"><b>Not switched: ${r.failed.length}</b></p><ul>${r.failed.map((c) => li(c, c.why)).join("")}</ul>` : ""}`,
            undo: r.changed.length ? { skills: ids("skill"), plugins: ids("plugin"), on: !on } : null,
          };
          await reload();
          scrollTo({ top: 0, behavior: calm() ? "instant" : "smooth" });
        } catch (e) {
          if (e instanceof AuthError) { location.href = "/login"; return; }
          if (one) { draw(); toast(say(e), { error: true }); return; }
          kept = { html: `<p class="error">${esc(say(e))}</p>` };
          drawNote();
        }
      }
      async function grade(ids, btn) {
        if (!(await confirmDialog({ title: ids.length === 1 ? "Let an agent rate this skill?" : `Let agents rate ${ids.length} skills?`, text: `${ids.length === 1 ? "An agent reads the skill and gives it stars." : "Agents read the skills and give each one stars."} They can only read, and it uses your Claude subscription. Your own stars stay.`, yes: "Start" }))) return;
        btn.disabled = true;
        try { await post("/skills/grade", { skills: ids }); toast(ids.length === 1 ? "An agent is rating it." : `Agents are rating ${ids.length} skills.`); await reload(); } catch (e) { btn.disabled = false; toast(say(e), { error: true }); }
      }

      function clean() {
        const p = proposal(d), rate = (x) => stars(x.kind === "plugin" ? average(d.skills.filter((s) => s.group === d.groups.find((g) => g.id === x.id)?.name)) : starsOf(byId(x.id)));
        const item = (x) => `<li><label><input type="checkbox" name="pick" value="${esc(`${x.kind} ${x.id}`)}" data-c="${x.count || 1}"${x.tick ? " checked" : ""}><span><b>${esc(plainName(x.name))}</b>${rate(x)}<span class="sk-r">${esc(x.why)}${x.uses ? ` ${esc(x.uses)}` : ""}</span>${x.clash ? `<span class="sk-r sk-clash">${esc(x.clash)}</span>` : ""}</span></label></li>`;
        const part = (h, l, hint) => (l.length ? `<section><h3>${h}</h3><p class="hint">${hint}</p><ul class="sk-picks">${l.map(item).join("")}</ul></section>` : "");
        const nothing = !p.mine.length && !p.plugins.length;
        const s = openSheet({
          title: "Switch off", cls: "sk-sheet",
          body: `${d.usage.ready ? "" : `<p class="sk-flag">Your chat logs are still being read, so nothing is ticked yet.</p>`}${nothing ? `<p class="lede">Nothing here that Arqab can switch off for you.</p>` : `<p>Untick what you want to keep. Nothing is deleted, and Undo puts everything back.</p>`}
            ${part("Whole plugins", p.plugins, "Claude Code switches plugins as a whole, along with their connectors.")}${part("Your skills", p.mine, "Their links are taken out of your agents' folders. The skills stay in yours.")}
            ${p.account.length ? `<section><h3>Only you can do these</h3><p class="hint">These come from your Claude account.</p><a class="ghost" href="https://claude.ai/customize/skills" target="_blank" rel="noopener noreferrer">Open them on claude.ai</a><ul class="sk-picks">${p.account.map((x) => `<li><span><b>${esc(plainName(x.name))}</b>${rate(x)}<span class="sk-r">${esc(x.why)}</span>${x.clash ? `<span class="sk-r sk-clash">${esc(x.clash)}</span>` : ""}</span></li>`).join("")}</ul></section>` : ""}
            ${p.inside.length ? `<section><h3>Can’t go alone</h3><p class="hint">They are part of a plugin you use, or belong to Codex.</p><ul class="sk-picks">${p.inside.map((s) => `<li><span><b>${esc(label(s))}</b>${stars(starsOf(s))}<span class="sk-r">${esc(s.group ? `In ${plainName(s.group)}` : "Codex")}</span></span></li>`).join("")}</ul></section>` : ""}`,
          foot: nothing ? "" : `<button class="btn" type="submit"></button>`,
        });
        if (nothing) return;
        const form = s.querySelector("form"), go = form.querySelector("[type=submit]");
        const picked = () => [...form.querySelectorAll("[name=pick]:checked")];
        const sum = () => { const l = picked(); go.disabled = !l.length; go.textContent = l.length ? `Switch off ${many(l.reduce((n, x) => n + +x.dataset.c, 0), "skill")}` : "Nothing ticked"; };
        form.addEventListener("change", sum);
        form.addEventListener("submit", (e) => {
          e.preventDefault();
          const l = picked().map((x) => x.value), of = (k) => l.filter((v) => v.startsWith(`${k} `)).map((v) => v.slice(k.length + 1));
          closeSheet();
          flip(of("skill"), of("plugin"), false);
        });
        sum();
      }

      function folder(name = "") {
        const mine = d.skills.filter((s) => s.source === "yours" && !s.off), used = d.targets.filter((t) => mine.some((s) => s.linked_in.includes(t)));
        const gone = mine.filter((s) => used.some((t) => !s.linked_in.includes(t))), bare = d.targets.filter((t) => !used.includes(t));
        const s = openSheet({
          title: "Your skills folder",
          body: `<p>One folder holds the skills you own. Each agent gets a link to it, so you edit a skill once.</p><p class="mono">${esc(short(d.dir))}</p>
            <p>${used.length ? `Linked into ${used.map((t) => esc(agentOf(t))).join(" and ")}.` : "Not linked into any agent yet."}${gone.length ? ` <span class="red">Missing a link: ${gone.map((x) => esc(x.name)).join(", ")}.</span>` : ""}${bare.length && mine.length ? ` <span class="dim">Nothing is linked into ${bare.map((t) => esc(agentOf(t))).join(", ")}.</span>` : ""}</p>
            <div class="acts"><button class="ghost" type="button" data-sync>${gone.length ? "Repair the links" : "Check the links"}</button><button class="ghost" type="button" data-adopt>Bring in agents' own skills</button></div><div data-said role="status"></div>
            <hr><h3>New skill</h3><label class="lab">Name<input class="field" name="name" autocomplete="off" placeholder="release-checklist" value="${esc(name)}"></label>
            <label class="lab">When should an agent use it?<textarea class="field" name="description" rows="4" placeholder="Before a release, to check nothing is missed."></textarea></label>
            <p class="hint">Makes the folder and its SKILL.md, and links it into your agents. Write the steps in that file.</p><p class="error" role="alert" data-err hidden></p>`,
          foot: `<button class="btn" type="submit">Create skill</button>`,
        });
        const form = s.querySelector("form"), said = form.querySelector("[data-said]"), err = form.querySelector("[data-err]"), go = form.querySelector("[type=submit]");
        const sync = async (adopt) => { said.textContent = "Working on the links…"; try { said.innerHTML = describeSync(await post("/skills/sync", { adopt })); await reload(); } catch (e) { said.innerHTML = `<p class="error">${esc(say(e))}</p>`; } };
        form.querySelector("[data-sync]").addEventListener("click", () => sync(false));
        const adopt = form.querySelector("[data-adopt]");
        adopt.addEventListener("click", () => {
          if (adopt.dataset.sure) { adopt.disabled = true; sync(true); return; }
          adopt.dataset.sure = 1;
          adopt.textContent = "Yes, move them";
          said.textContent = "Skills that live only inside an agent's folder move into your folder, and a link takes their place. The originals are backed up first.";
        });
        form.addEventListener("submit", async (e) => {
          e.preventDefault();
          const name = form.elements.name.value.trim(), fail = (t) => { err.textContent = t; err.hidden = false; };
          if (!name) return fail("Give it a name.");
          go.disabled = true;
          try {
            const r = await post("/skills", { name, description: form.elements.description.value.trim() });
            kept = { html: `<p>Created <span class="mono">${esc(r.path)}/SKILL.md</span> and linked it to your agents.</p>` };
            if (form.isConnected) closeSheet();
            await reload();
          } catch (e2) { go.disabled = false; fail(say(e2)); }
        });
      }

      list.addEventListener("toggle", (e) => { if (e.target.open) fill(e.target); }, true);
      root.addEventListener("click", async (e) => {
        const b = e.target.closest("button");
        if (!b) return;
        const id = b.closest("[data-id]")?.dataset.id, x = b.dataset;
        if ("more" in x) { const box = root.querySelector(".sk-about"); box.hidden = !box.hidden; b.setAttribute("aria-expanded", !box.hidden); }
        else if (x.tip === "clean") clean();
        else if (x.tip === "grade") grade(tip(d).ids, b);
        else if (x.tip === "make" || "make" in x) folder(d.missing.name.replace(/\s+/g, "-"));
        else if ("folder" in x) folder();
        else if ("hush" in x) { kept = null; drawNote(); }
        else if ("undo" in x) { const u = kept.undo; b.disabled = true; flip(u.skills, u.plugins, u.on); }
        else if (x.flip) { const on = b.getAttribute("aria-checked") !== "true"; b.setAttribute("aria-checked", String(on)); flip([x.flip], [], on); }
        else if (x.band) look(x.band === view ? "all" : x.band);
        else if ("gradeall" in x) grade(d.skills.filter((s) => !s.inner && !s.off && starsOf(s) == null && !s.grading).slice(0, MOST).map((s) => s.id), b);
        else if (x.plugin) {
          const g = d.groups.find((y) => y.id === x.plugin), on = x.on === "true", good = d.skills.filter((s) => s.group === g.name && s.source === g.source && earns(s));
          if (!on && good.length && !(await confirmDialog({ title: `Switch off ${g.name}?`, text: `You would also lose ${good.map((s) => s.name).join(", ")}, which earn${good.length === 1 ? "s its" : " their"} place. You can switch it on again any time.`, yes: "Switch it off" }))) return;
          b.disabled = true;
          flip([], [x.plugin], on);
        } else if ("drop" in x) { b.disabled = true; flip([id], [], false); }
        else if ("grade" in x) grade([id], b);
        else if (x.go) { find.value = x.go; view = "all"; stay.clear(); draw(new Set()); list.querySelector("summary")?.focus(); }
        else if (x.star != null) {
          const s = byId(id), was = s.stars;
          stay.set(id, place(s));
          s.stars = x.star ? +x.star : null;
          try { await post("/skills/stars", { id, stars: s.stars }); await reload(); [...list.querySelectorAll("[data-id]")].find((y) => y.dataset.id === id)?.querySelector("summary").focus({ preventScroll: true }); } catch (e2) { s.stars = was; toast(say(e2), { error: true }); }
        }
      });
      find.addEventListener("input", () => { stay.clear(); draw(new Set()); });
      show.addEventListener("change", () => { view = show.value; stay.clear(); draw(new Set()); });
      pick.addEventListener("change", () => { sort = pick.value; draw(); });
      list.addEventListener("keydown", (e) => {
        if (!e.target.matches("summary") || !["ArrowDown", "ArrowUp"].includes(e.key)) return;
        const all = [...list.querySelectorAll(".sk > details > summary")].filter((s) => s.offsetParent), to = all[all.indexOf(e.target) + (e.key === "ArrowDown" ? 1 : -1)];
        if (to) { e.preventDefault(); to.focus(); }
      });
      draw(); drawNote();
      // While the logs are read or an agent is grading, keep the page current.
      (async () => {
        while (root.isConnected) {
          const busy = !d.usage.ready || d.grading.length;
          await new Promise((ok) => setTimeout(ok, busy ? 3000 : 60000));
          if (!root.isConnected || document.hidden || document.querySelector("dialog[open]") || !busy) continue;
          await reload(true).catch(() => {});
        }
      })();
    },
  };
}
