// The conversation surface. Mount it once, on any screen:  mountPanel(document.body)
// It draws what client.js reports and nothing else. Quiet type over the scene; one string that moves with the real sound.
import { calm, transition } from "../motion.js";
import { esc, md } from "../util.js";
import { reveal } from "../agents/ask.js";
import { closeSheet } from "../ui.js";
import { post } from "../api.js";
import { jarvis as shared } from "./client.js";
import { mountFind } from "./find.js";
import { settingsHtml, wireSettings } from "./settings.js";

const svg = (d, extra = "") => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" ${extra}>${d}</svg>`;
const ICON = {
  mic: svg(`<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>`),
  nomic: svg(`<path d="M9 9v2a3 3 0 0 0 4.6 2.5M15 10V6a3 3 0 0 0-5.7-1.3M5.5 11.5a6.5 6.5 0 0 0 10.4 5.2M18.5 11.5a6.5 6.5 0 0 1-.6 2.7M12 18v3M4 4l16 16"/>`),
  stop: svg(`<rect x="7" y="7" width="10" height="10" fill="currentColor"/>`),
  up: svg(`<path d="M12 19V5M6 11l6-6 6 6"/>`),
  sound: svg(`<path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5ZM15.5 9a4.2 4.2 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11"/>`),
  mute: svg(`<path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5ZM16 9.5l5 5M21 9.5l-5 5"/>`),
  x: svg(`<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>`),
  set: svg(`<path d="M4 8h9M17 8h3M4 16h3M11 16h9"/><circle cx="15" cy="8" r="2"/><circle cx="9" cy="16" r="2"/>`),
};
const secs = (ms) => `${(ms / 1000).toFixed(1)} s`;
const ENGINE = { arqab: "Arqab", claude: "Claude", codex: "Codex", grok: "Grok" };
export const engineName = (id) => ENGINE[id] || id || "";
const sure = (href) => (/^#\//.test(href || "") || /^https?:\/\//.test(href || "") ? href : null);

// ---------- cards ----------
const YES = { mission: "Do it", stop_agent: "Stop it", move_done: "Move it", deal_won: "Yes, won" };
// These are named in full in the card's own headline: the id behind the name says nothing to a reader.
const NAMED = new Set(["deal_won", "move_done", "stop_agent"]);
const LABEL = { goal: "Goal", agents: "Agents", engine: "Runs on", id: "Which", project: "Project", title: "Title", text: "Text", kind: "Kind", worth: "Brings in" };
// Every argument is on the card, known or not: what you say yes to is all of what will happen.
function rows(act) {
  const show = (v) => (v == null || v === "" ? "" : typeof v === "object" ? Object.entries(v).filter(([, x]) => x != null && x !== "").map(([k, x]) => (/^(title|name|role)$/.test(k) ? `<b>${reveal(String(x))}</b>` : `${reveal(k)}: ${reveal(typeof x === "object" ? JSON.stringify(x) : String(x))}`)).join(", ") : reveal(k2(v)));
  const k2 = (v) => ENGINE[v] || String(v);
  return Object.entries(act.args).filter(([k, v]) => v != null && v !== "" && !(k === "title" && v === act.label) && !(k === "id" && NAMED.has(act.kind))).map(([k, v]) => {
    const many = Array.isArray(v);
    const name = LABEL[k] ?? reveal(k);
    return `<div><dt>${many && k === "agents" ? `${v.length} agent${v.length === 1 ? "" : "s"}` : name}</dt><dd>${many ? `<ul>${v.map((x) => `<li>${show(x)}</li>`).join("")}</ul>` : show(v)}</dd></div>`;
  }).join("");
}
const cardHtml = (act) => `<section class="jv-card" data-card="${esc(act.id)}" aria-labelledby="jv-card-t">
  <h2 id="jv-card-t" tabindex="-1">${reveal(act.label || "Do this?")}</h2><dl>${rows(act)}</dl>
  <p class="jv-yn"><button class="btn" type="button" data-ok="yes">${YES[act.kind] || "Do it"}</button><button class="ghost" type="button" data-ok="no">Not now</button><span class="jv-note hint"></span></p></section>`;

export function mountPanel(el = document.body, { jarvis = shared } = {}) {
  const root = document.createElement("section");
  root.className = "jarvis";
  root.setAttribute("aria-label", "Talk to Arqab");
  root.innerHTML = `<div class="jv-talk" tabindex="-1" hidden>
      <details class="more jv-before" hidden><summary></summary><div></div></details>
      <p class="jv-heard"><span></span></p>
      <div class="jv-answer"></div>
      <ul class="jv-src" aria-label="Sources"></ul>
      <div class="jv-cards"></div>
      <p class="jv-foot"></p>
    </div>
    <div class="jv-notice" role="group" aria-labelledby="jv-notice-t" hidden><p id="jv-notice-t"></p><p class="jv-yn"></p></div>
    <form class="jv-row">
      <div class="jv-find" hidden></div>
      <button class="jv-mic" type="button"></button>
      <label class="jv-line"><span class="sr">Find, ask or tell Arqab</span><input name="q" type="text" autocomplete="off" spellcheck="false" enterkeyhint="go" placeholder="Find, ask or tell" role="combobox" aria-expanded="false" aria-controls="jv-opts" aria-autocomplete="list" aria-keyshortcuts="Control+K">
        <svg class="jv-string" aria-hidden="true"><path/><circle r="3.5" cy="12"/></svg></label>
      <button class="iconbtn jv-clear" type="button" aria-label="Clear" title="Clear" hidden>${ICON.x}</button>
      <button class="iconbtn jv-send" type="submit" aria-label="Ask Arqab" title="Ask Arqab" hidden>${ICON.up}</button>
      <button class="iconbtn jv-mute" type="button"></button>
      <button class="iconbtn jv-set" type="button" popovertarget="jv-settings" aria-label="Voice and engine" title="Voice and engine">${ICON.set}</button>
    </form>
    <p class="jv-status"><span role="status"></span><span class="jv-ends"><button class="jv-link" type="button" data-shut hidden>Close</button><button class="jv-link" type="button" data-fresh hidden>New conversation</button></span></p>
    <div class="jv-sheet" id="jv-settings" popover aria-label="Voice and engine"></div>
    <p class="sr" aria-live="polite" data-read></p>`;
  el.append(root);
  const $ = (s) => root.querySelector(s);
  const talk = $(".jv-talk"), heard = $(".jv-heard"), answer = $(".jv-answer"), src = $(".jv-src"), cards = $(".jv-cards"), foot = $(".jv-foot"), before = $(".jv-before");
  const mic = $(".jv-mic"), input = $("input"), send = $(".jv-send"), mute = $(".jv-mute"), status = $(".jv-status span"), fresh = $("[data-fresh]"), shut = $("[data-shut]"), notice = $(".jv-notice"), sheet = $(".jv-sheet");
  const off = new AbortController(), on = (t, e, f, o = {}) => t.addEventListener(e, f, { signal: off.signal, ...o });
  const icon = (b, i, label) => { if (b.dataset.i !== i) { b.dataset.i = i; b.innerHTML = ICON[i]; } b.setAttribute("aria-label", label); b.title = label; };
  let text = "", asked = "", past = [], hint = null, hintT = 0, drawing = 0;

  // ---------- the words ----------
  // The page is told (data-talk on <html>), so a screen can make room: Home moves the Mind aside and reads beside it.
  const page = document.documentElement, roomy = () => root.matches(":root[data-talk]:has(.v-today) .jarvis");
  function show(yes) {
    if (yes === !talk.hidden) return;
    talk.hidden = !yes;
    shut.hidden = false; shut.textContent = yes ? "Close" : "Show the answer";
    fresh.hidden = false;
    const tell = () => { page.toggleAttribute("data-talk", yes); };
    if (page.hasAttribute("data-room")) transition(tell); else tell();
    document.dispatchEvent(new CustomEvent("arqab:talk", { detail: { open: yes } }));
  }
  const open = () => show(true);
  // Reading starts at the first line and stays where the reader is. Only the voice may turn the page, when it gets past the edge.
  function turn(range) {
    const r = range.getBoundingClientRect(), t = talk.getBoundingClientRect();
    if (jarvis.state === "speaking" && r.height && (r.bottom > t.bottom - 8 || r.top < t.top)) talk.scrollTo({ top: talk.scrollTop + r.top - t.top - 40, behavior: calm() ? "auto" : "smooth" });
  }
  function drawAnswer() {
    drawing = 0;
    answer.innerHTML = md(text);
    mark(saying, false);
  }
  let saying = "";
  // The sentence being said is lit in the text itself. A browser without highlights just shows the text.
  const lit = typeof Highlight === "function" && CSS.highlights ? new Highlight() : null;
  if (lit) CSS.highlights.set("arqab-saying", lit);
  function mark(sentence, move = true) {
    saying = sentence;
    root.toggleAttribute("data-lit", false);
    if (!lit) return;
    lit.clear();
    if (!sentence) return;
    const at = [];
    let flat = "";
    const walk = document.createTreeWalker(answer, NodeFilter.SHOW_TEXT);
    for (let n; (n = walk.nextNode());) for (let i = 0; i < n.data.length; i++) if (/[\p{L}\p{N}]/u.test(n.data[i])) { flat += n.data[i].toLowerCase(); at.push([n, i]); }
    const want = sentence.toLowerCase().replace(/[^\p{L}\p{N}]/gu, ""), i = want ? flat.indexOf(want) : -1;
    if (i < 0) return;
    const r = new Range(), [a, ai] = at[i], [b, bi] = at[i + want.length - 1];
    r.setStart(a, ai);
    r.setEnd(b, bi + 1);
    lit.add(r);
    if (move) turn(r);
    root.toggleAttribute("data-lit", true);
  }
  function hear(t, final) {
    open();
    heard.toggleAttribute("data-live", !final);
    heard.firstElementChild.textContent = t;
  }

  // ---------- state ----------
  const say = (t, ms = 6000) => { hint = t; clearTimeout(hintT); hintT = setTimeout(() => { hint = null; draw(); }, Math.max(ms, t.length * 90)); draw(); };
  function draw() {
    const s = jarvis.state, can = jarvis.support(), busy = jarvis.talking, wait = jarvis.mic === "wait";
    root.dataset.state = s;
    root.toggleAttribute("data-hot", jarvis.hears);
    if (busy) icon(mic, "stop", "Stop");
    else if (s === "listening") icon(mic, "mic", "Finish and send");
    else icon(mic, can.ok ? "mic" : "nomic", can.ok ? "Talk" : "Why the microphone is off");
    mic.toggleAttribute("data-off", !can.ok && !busy);
    const muted = jarvis.prefs.muted;
    icon(mute, muted ? "mute" : "sound", "Mute the voice");
    mute.setAttribute("aria-pressed", muted);
    const touch = matchMedia("(max-width: 860px), (pointer: coarse)").matches;
    const over = jarvis.hears ? `Talk over it${touch ? "" : " or press Esc"} to stop.` : touch ? "" : "Press Esc to stop.";
    const line = hint || { listening: jarvis.card ? "Listening. Say yes, or not now." : "Listening", thinking: "Thinking", speaking: `Speaking. ${over}`.trim(), error: "" }[s]
      || (s === "error" ? "" : wait ? "Say “Arqab” to start. The microphone is open." : can.ok ? touch ? "" : "Hold Space to talk, or click the microphone." : "");
    if (status.textContent !== line) status.textContent = line;
    const note = cards.querySelector(".jv-card:not([data-over]) .jv-note:not(.error)");
    if (note) note.textContent = s === "listening" && jarvis.card ? "or say yes" : "";
    string();
  }

  // ---------- the string: flat when nothing sounds, moved by jarvis.level() and by nothing else ----------
  const path = $(".jv-string path"), bead = $(".jv-string circle"), box = $(".jv-line");
  let frame = 0, amp = 0, wide = 0;
  const flat = () => path.setAttribute("d", `M0 12H${wide}`);
  function string() {
    const s = jarvis.state, moves = !calm() && (s === "listening" || s === "speaking" || s === "thinking");
    bead.style.display = moves && s === "thinking" ? "" : "none";
    if (moves && !frame) frame = requestAnimationFrame(step);
  }
  function step(t) {
    frame = 0;
    const s = jarvis.state;
    amp += (Math.min(1, jarvis.level()) - amp) * 0.35;
    if (amp < 0.01) flat();
    else {
      let d = "M0 12";
      for (let i = 1; i <= 60; i++) { const x = i / 60; d += `L${(x * wide).toFixed(1)} ${(12 + Math.sin(Math.PI * x) * amp * 10 * Math.sin(x * 26 - t / 90)).toFixed(2)}`; }
      path.setAttribute("d", d);
    }
    if (s === "thinking") bead.setAttribute("cx", (wide * (0.5 - 0.5 * Math.cos(t / 700))).toFixed(1));
    if (!calm() && (s !== "idle" && s !== "error" || amp >= 0.01)) frame = requestAnimationFrame(step); else flat();
  }
  const size = new ResizeObserver(() => {
    wide = box.clientWidth;
    if (!frame) flat();
    // Screens that scroll leave this much room at the bottom (jarvis.css).
    document.documentElement.style.setProperty("--jarvis-h", `${Math.round(root.offsetHeight - (roomy() ? talk.offsetHeight : 0))}px`);
  });
  size.observe(box);
  size.observe(root);

  // ---------- cards ----------
  // The same Undo as on Money: the deal goes back to where it stood, and its steps are open again.
  async function unwin(box, { id, was }) {
    const b = box.querySelector("[data-unwin]"), said = box.querySelector("[role=status]"); b.disabled = true;
    try { await post("/money/deal", { id, stage: was }); said.textContent = "Undone. The deal is open again."; b.remove(); document.dispatchEvent(new Event("arqab:saved")); }
    catch (e) { b.disabled = false; said.textContent = `Not undone. ${e.message}`; }
  }
  function drawCard({ act, status: st, message, result }) {
    if (!act) { draw(); return; }
    const now = cards.querySelector(`[data-card="${CSS.escape(act.id)}"]`);
    if (st === "asking") {
      open();
      cards.insertAdjacentHTML("beforeend", cardHtml(act));
      const c = cards.lastElementChild;
      c.scrollIntoView({ block: "nearest" });
      seen();
      if (!input.value && (document.activeElement === input || document.activeElement === document.body)) c.querySelector("h2").focus({ preventScroll: true });
    } else if (now) {
      const mine = now.contains(document.activeElement);
      now.querySelectorAll("button").forEach((b) => { b.disabled = st === "sending"; });
      const note = now.querySelector(".jv-note");
      if (note) { note.textContent = st === "failed" ? message : ""; note.classList.toggle("error", st === "failed"); }
      if (st === "done" || st === "no" || st === "aside") {
        now.querySelector(".jv-yn").innerHTML = `<span role="status">${esc(message || "Set aside. Nothing was done.")}</span>${st !== "done" || act.kind === "move_done" ? "" : act.kind === "deal_won" ? ` ${result?.was ? `<button class="jv-link" type="button" data-unwin>Undo</button> ` : ""}<a href="#/money">See Money</a>` : ` <a href="#/agents">See the agents</a>`}`;
        now.dataset.over = st;
        now.querySelector("[data-unwin]")?.addEventListener("click", () => unwin(now, result));
        if (mine) input.focus({ preventScroll: true });
      }
    }
    draw();
  }
  // A yes by voice needs the card to be in front of the owner: drawn, in view, in a visible window.
  function seen() {
    const id = jarvis.card?.id, c = id && cards.querySelector(`[data-card="${CSS.escape(id)}"]`);
    if (!c) return;
    const r = c.getBoundingClientRect(), t = talk.getBoundingClientRect();
    jarvis.shown(!document.hidden && r.height > 0 && r.bottom > t.top + 40 && r.top < t.bottom - 40 ? id : null);
  }
  on(document, "visibilitychange", seen);
  on(talk, "scroll", seen, { passive: true });

  // ---------- what the client reports ----------
  const J = (t, f) => on(jarvis, t, (e) => f(e.detail));
  J("state", ({ state }) => { if (state !== "speaking") mark(""); draw(); });
  J("mic", draw);
  J("prefs", () => { draw(); if (sheet.matches(":popover-open")) settings(); });
  J("hint", ({ text: t }) => say(t));
  J("notice", showNotice);
  J("heard", ({ text: t, final }) => {
    if (!final && text) keep();
    hear(t, final);
  });
  J("ask", ({ text: t }) => {
    keep();
    asked = t;
    hear(t, true);
    hint = null;
    draw();
  });
  J("delta", (d) => { text += d.text; if (!drawing) drawing = requestAnimationFrame(drawAnswer); });
  J("sentence", ({ text: t }) => { if (drawing) { cancelAnimationFrame(drawing); drawAnswer(); } mark(t); });
  J("source", ({ title, href }) => {
    const h = sure(href), out = h && !h.startsWith("#");
    src.insertAdjacentHTML("beforeend", `<li>${h ? `<a href="${esc(h)}"${out ? ` target="_blank" rel="noopener noreferrer"` : ""}>${esc(title || href)}</a>` : esc(title || "")}</li>`);
  });
  J("act", (a) => {
    if (a.needs_ok) return;
    const verb = { open: "Opened", find: "Searched for", remember: "Remembered" }[a.kind];
    cards.insertAdjacentHTML("beforeend", `<p class="jv-did">${verb}: ${reveal(a.label || a.args.q || a.args.text || a.args.hash || "")}</p>`);
  });
  J("card", drawCard);
  J("done", (d) => {
    const bits = [engineName(d.engine), d.stopped ? "stopped" : "", d.first_ms != null ? `first words after ${secs(d.first_ms)}` : "", d.ms != null ? `finished in ${secs(d.ms)}` : ""].filter(Boolean);
    foot.textContent = bits.join(" · ");
    if (drawing) { cancelAnimationFrame(drawing); drawAnswer(); }
    // A screen reader reads the finished answer, unless Arqab is reading it out already.
    if (jarvis.prefs.muted) $("[data-read]").textContent = answer.textContent;
    draw();
  });
  J("error", ({ message, fix }) => {
    open();
    const f = typeof fix === "string" ? { label: fix } : fix;
    foot.innerHTML = `<span class="error" role="alert">${esc(message)}</span>${f ? ` <span>${esc(f.label || "")}</span>${f.command ? ` <code>${esc(f.command)}</code> <button class="jv-link" type="button" data-copy="${esc(f.command)}">Copy</button>` : ""}` : ""}`;
    draw();
  });
  // The exchange before this one folds away above.
  function keep() {
    if (asked && (text || foot.textContent)) {
      past.push([asked, md(text)]);
      before.hidden = false;
      before.firstElementChild.textContent = `Earlier (${past.length})`;
      before.lastElementChild.innerHTML = past.map(([q, a]) => `<p class="jv-q">${esc(q)}</p>${a}`).join("");
    }
    text = asked = "";
    answer.innerHTML = src.innerHTML = cards.innerHTML = foot.innerHTML = "";
    mark("");
    before.open = false;
    talk.scrollTop = 0;
  }

  // ---------- first use of the microphone ----------
  let after = null;
  function showNotice(n) {
    const local = n.local === "downloadable" || n.local === "downloading";
    notice.querySelector("p").textContent = n.text;
    notice.querySelector(".jv-yn").innerHTML = `<button class="btn" type="button" data-allow="online">Use the microphone</button>${local ? `<button class="ghost" type="button" data-allow="local">Download speech for this computer</button>` : ""}<button class="ghost" type="button" data-allow="">Type instead</button>`;
    after = document.activeElement;
    notice.hidden = false;
    notice.querySelector("button").focus({ preventScroll: true });
  }
  on(notice, "click", async (e) => {
    const how = e.target.closest("[data-allow]")?.dataset.allow;
    if (how == null) return;
    notice.hidden = true;
    if (!how) { if (jarvis.prefs.handsfree) jarvis.set("handsfree", false); input.focus({ preventScroll: true }); return; }
    if (after?.isConnected && after !== document.body) after.focus({ preventScroll: true }); else mic.focus({ preventScroll: true });
    if (await jarvis.allow(how)) jarvis.prefs.handsfree ? jarvis.set("handsfree", true) : jarvis.listen();
  });

  // ---------- hands ----------
  on(mic, "click", () => (jarvis.talking ? jarvis.hush() : jarvis.state === "listening" ? jarvis.finish() : jarvis.listen()));
  on(mute, "click", () => jarvis.set("muted", !jarvis.prefs.muted));
  const clear = $(".jv-clear"), typed = () => { send.hidden = clear.hidden = !input.value.trim(); };
  const find = mountFind($(".jv-find"), input, { ask: (t) => { notice.hidden = true; jarvis.ask(t); } });
  on(input, "input", typed);
  on(input, "change", typed);
  on(clear, "click", () => { input.value = ""; typed(); find.close(); input.focus({ preventScroll: true }); });
  on(document, "pointerdown", (e) => { if (find.open && !root.contains(e.target)) find.close(); }, { capture: true });
  on(window, "hashchange", () => find.close());
  on($("form"), "submit", (e) => {
    e.preventDefault();
    const t = input.value.trim();
    if (!t) return;
    input.value = "";
    typed(); find.close();
    notice.hidden = true;
    jarvis.ask(t);
  });
  on(cards, "click", (e) => {
    const b = e.target.closest("[data-ok]");
    if (!b) return;
    e.stopPropagation(); // app.js reads data-ok on project rows
    jarvis.answer(b.closest("[data-card]").dataset.card, b.dataset.ok === "yes");
  });
  on(fresh, "click", () => {
    jarvis.fresh();
    past = []; text = asked = "";
    keep();
    show(false);
    before.hidden = fresh.hidden = shut.hidden = true;
    heard.firstElementChild.textContent = "";
    input.focus({ preventScroll: true });
  });

  on(shut, "click", () => { const close = !talk.hidden; if (close && (jarvis.talking || jarvis.state === "listening")) jarvis.hush(); show(!close); if (!close) talk.focus({ preventScroll: true }); });

  // Hold Space anywhere it isn't already used for something: not in a field with text in it, not on a button.
  const taken = (t) => (t === input ? !!input.value : !!t.closest?.("input, textarea, select, button, summary, video, audio, [contenteditable], [role=button], [role=slider], [role=tab]"));
  let down = 0;
  on(document, "keydown", (e) => {
    if (e.key === "Escape") {
      if (find.open) { find.close(); e.preventDefault(); e.stopPropagation(); return; }
      if (!notice.hidden) { notice.querySelector('[data-allow=""]').click(); e.preventDefault(); return; }
      if (jarvis.talking || jarvis.state === "listening") { jarvis.hush(); if (!document.querySelector("dialog[open]")) e.preventDefault(); }
      else if (!talk.hidden && !document.querySelector("dialog[open], :popover-open") && (root.contains(e.target) || (e.target === document.body && roomy()))) { show(false); e.preventDefault(); }
      return;
    }
    if (e.code !== "Space" || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
    if (down) { e.preventDefault(); return; }
    if (e.repeat || taken(e.target) || document.querySelector("dialog[open]") || !jarvis.support().ok) return;
    e.preventDefault();
    down = performance.now();
    jarvis.listen({ hold: true });
  }, { capture: true });
  on(document, "keyup", (e) => {
    if (e.code !== "Space" || !down) return;
    e.preventDefault();
    const tap = performance.now() - down < 220;
    down = 0;
    if (jarvis.state !== "listening") return;
    if (!tap) return jarvis.finish();
    // A tap is not a sentence. It keeps doing what Space does on a page.
    jarvis.hush();
    if (e.target !== input) scrollBy({ top: innerHeight * 0.85, behavior: calm() ? "auto" : "smooth" });
  }, { capture: true });
  // The key can be released in another window.
  on(window, "blur", () => { if (down) { down = 0; jarvis.finish(); } });

  // ---------- settings ----------
  const settings = () => { const had = sheet.contains(document.activeElement) ? document.activeElement.name || document.activeElement.dataset.do : null; sheet.innerHTML = settingsHtml(jarvis); if (had) sheet.querySelector(`[name="${had}"], [data-do="${had}"]`)?.focus({ preventScroll: true }); };
  wireSettings(sheet, jarvis, settings, on);
  on(sheet, "beforetoggle", (e) => { if (e.newState === "open") settings(); });

  on(document, "arqab:motion", draw);
  on(matchMedia("(max-width: 860px), (pointer: coarse)"), "change", draw); // the hint names the hand you have
  draw();
  flat();
  jarvis.start().then(draw);
  // Asking which engines are there also wakes Claude and the memory, so the first question is not the slow one.
  if (jarvis === shared) fetch("/api/engines").catch(() => {});
  return { el: root, focus() { closeSheet(); input.focus({ preventScroll: true }); input.select(); find.offer(); }, destroy() { jarvis.hush(); off.abort(); size.disconnect(); cancelAnimationFrame(frame); clearTimeout(hintT); root.remove(); page.removeAttribute("data-talk"); document.documentElement.style.removeProperty("--jarvis-h"); } };
}
