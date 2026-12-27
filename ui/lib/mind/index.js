// The Mind: the owner's brain, in the light of the page: a dark room at night, a bright wall by day. mountMind(el, { areas, projects }) and it looks after itself.
//   areas:    [{ slug, name, work, colour? }]          work = any one honest measure, or leave it out
//   projects: [{ slug, name, area, work, note? }]
// It draws only while it can be seen, and stands still when motion is off.
import { calm } from "../motion.js";
import { threadName } from "../threads.js";
import { esc } from "../util.js";

const STATES = ["idle", "listening", "thinking", "speaking", "error"];
const SAY = { idle: "at rest", listening: "listening", thinking: "thinking", speaking: "speaking", error: "not working" };
const count = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;

function css() {
  if (document.querySelector("link[data-mind]")) return;
  const l = document.createElement("link"); l.rel = "stylesheet"; l.dataset.mind = ""; l.href = new URL("../../css/mind.css", import.meta.url).href; document.head.append(l);
}

export function mountMind(el, { areas = [], projects = [], labels = true, onQuality = null } = {}) {
  css();
  // The flesh is always lit with the colours of the night, the brighter ones; its names use those of the page.
  const lampEl = Object.assign(document.createElement("i"), { hidden: true }); lampEl.dataset.theme = "night"; el.append(lampEl);
  const lamp = getComputedStyle(lampEl), night = (id) => lamp.getPropertyValue(`--t-${threadName(id)}`).trim();
  const list = areas.slice(0, 16).map((a) => ({ ...a, slug: a.slug ?? a.id, name: a.name ?? a.slug ?? a.id, colour: a.colour || a.color || night(a.slug ?? a.id) || "#a4adb2", ink: `var(--t-${threadName(a.slug ?? a.id)})` })); lampEl.remove();
  const wall = () => getComputedStyle(box).getPropertyValue("--wall").trim() || "#0d0c0e", isDay = () => box.closest("[data-theme]")?.dataset.theme === "day";
  const has = new Set(list.map((a) => a.slug)), things = projects.filter((p) => has.has(p.area));
  const gone = new AbortController(), on = (t, e, f, o) => t.addEventListener(e, f, { signal: gone.signal, ...o });
  const picks = new Set();
  let scene = null, state = "idle", level = () => 0, focused = null, led = null, raf = 0, last = 0, dead = false, seen = true, dirty = true, W = 0, H = 0, hover = null, even = false;

  const box = document.createElement("div"); box.className = "mind"; box.dataset.state = state;
  const per = (slug) => things.filter((p) => p.area === slug);
  box.innerHTML = `<canvas class="mind-view" aria-hidden="true"></canvas>
    <svg class="mind-lines" aria-hidden="true">${list.map(() => "<path/>").join("")}</svg>
    <p class="mind-sr" role="status"></p>
    <div class="mind-areas" role="group" aria-label="Areas of the company">${list.map((a, i) => `<button type="button" class="mind-area" data-i="${i}" aria-pressed="false" style="--c:${esc(a.ink)}"><b>${esc(a.name)}</b><span>${esc(a.note ?? count(per(a.slug).length, "project"))}</span></button>`).join("")}</div>
    <div class="mind-things" role="group" aria-label="Projects of the chosen area"></div>
    <div class="mind-tip" aria-hidden="true" hidden></div>`;
  el.append(box);
  const canvas = box.querySelector("canvas"), lines = [...box.querySelectorAll("path")], names = [...box.querySelectorAll(".mind-area")], bar = box.querySelector(".mind-areas"), shelf = box.querySelector(".mind-things"), tip = box.querySelector(".mind-tip"), voice = box.querySelector(".mind-sr");
  if (!labels) box.classList.add("bare");
  const seats = names.map(() => ({ side: 0, x: 0, y: 0, w: 0, h: 0, rank: 1e9, set: false }));
  let beads = [];

  // ---------- picking ----------
  const tell = (kind, slug) => { for (const f of picks) f({ type: kind, slug }); };
  function choose(kind, slug, say = true) {
    if (kind === "area") { focus(focused === slug ? null : slug); if (say) tell("area", slug); }
    else { focus(slug); if (say) tell("project", slug); }
  }
  function focus(slug) {
    const p = things.find((t) => t.slug === slug), area = p ? p.area : has.has(slug) ? slug : null;
    if (slug != null && !area) return;
    const was = focused; focused = area;
    names.forEach((b, i) => b.setAttribute("aria-pressed", String(list[i].slug === area)));
    box.toggleAttribute("data-focus", !!area);
    if (area !== was || !shelf.children.length) {
      const mine = area ? per(area) : [];
      shelf.innerHTML = mine.map((t) => `<button type="button" class="mind-thing" data-slug="${esc(t.slug)}" style="--c:${esc(list.find((a) => a.slug === area).ink)}"><span>${esc(t.name)}</span></button>`).join("");
      beads = [...shelf.children].map((b) => ({ b, w: 0, n: scene ? scene.nodes.findIndex((n) => n.p.slug === b.dataset.slug) : -1 }));
    }
    for (const { b } of beads) b.setAttribute("aria-current", String(b.dataset.slug === p?.slug));
    const chip = area && names[list.findIndex((a) => a.slug === area)]; if (chip && bar.scrollWidth > bar.clientWidth) bar.scrollTo({ left: chip.offsetLeft - 24, behavior: calm() ? "auto" : "smooth" });
    scene?.focus(slug ?? null); wake();
  }
  on(bar, "click", (e) => { const b = e.target.closest(".mind-area"); if (b) choose("area", list[b.dataset.i].slug); });
  on(shelf, "click", (e) => { const b = e.target.closest(".mind-thing"); if (b) choose("project", b.dataset.slug); });
  on(box, "keydown", (e) => {
    const inBar = bar.contains(document.activeElement), group = inBar ? names : shelf.contains(document.activeElement) ? beads.map((x) => x.b) : null;
    if (e.key === "Escape" && focused) { e.stopPropagation(); const i = list.findIndex((a) => a.slug === focused); focus(null); names[i]?.focus(); return; }
    if (!group || !/^Arrow/.test(e.key)) return;
    e.preventDefault(); const i = group.indexOf(document.activeElement), to = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : -1; group[(i + to + group.length) % group.length]?.focus();
  });

  // ---------- turning it by hand ----------
  let hand = null;
  const local = (e) => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  on(canvas, "pointerdown", (e) => { if (!scene || e.button) return; canvas.setPointerCapture(e.pointerId); const [x, y] = local(e); hand = { id: e.pointerId, x, y, far: 0, vx: 0, vy: 0, t: e.timeStamp }; scene.grab(true); box.dataset.held = ""; wake(); });
  on(canvas, "pointermove", (e) => {
    const [x, y] = local(e);
    if (hand?.id === e.pointerId) {
      const dx = x - hand.x, dy = y - hand.y, dt = Math.max(1, e.timeStamp - hand.t) / 1000; hand.far += Math.hypot(dx, dy);
      if (hand.far > 4) scene.drag(dx, dy); hand.vx += (dx / dt - hand.vx) * 0.35; hand.vy += (dy / dt - hand.vy) * 0.35; hand.x = x; hand.y = y; hand.t = e.timeStamp; setHover(null); wake();
    } else if (scene && e.pointerType === "mouse") setHover(scene.pick(x, y));
  });
  const drop = (e, click) => {
    if (hand?.id !== e.pointerId) return; const h = hand; hand = null; delete box.dataset.held; scene.grab(false);
    if (h.far > 4) { if (e.timeStamp - h.t < 60) scene.fling(h.vx, h.vy); } else if (click) { const hit = scene.pick(h.x, h.y); if (hit) choose(hit.type, hit.slug); else if (focused) focus(null); }
    wake();
  };
  on(canvas, "pointerup", (e) => drop(e, true)); on(canvas, "pointercancel", (e) => drop(e, false)); on(canvas, "pointerleave", () => !hand && setHover(null));
  function setHover(h) {
    if (h?.slug === hover?.slug && h?.type === hover?.type) return; hover = h; canvas.style.cursor = h ? "pointer" : "";
    names.forEach((b, i) => b.toggleAttribute("data-hover", h?.type === "area" && h.i === i));
    const open = h?.type === "project" && scene.nodes[h.i].p.area !== focused; tip.hidden = !open; if (open) tip.textContent = scene.nodes[h.i].p.name; wake();
  }

  // ---------- names, set like the plate of an atlas: two columns, a hairline to each region ----------
  function place(dt) {
    if (!scene || !labels) return;
    const slim = W < 720, col = Math.min(W / 2 - 24, Math.max(H * 0.75, W * 0.4)), k = calm() ? 1 : 1 - Math.exp(-dt * 9), left = [], right = [];
    box.toggleAttribute("data-slim", slim);
    if (!slim) {
      names.forEach((b, i) => { const s = seats[i], p = scene.seat(i); s.p = p; if (!s.w) { s.w = b.offsetWidth; s.h = b.offsetHeight; } const x = p.x - W / 2; if (!s.side || (Math.abs(x) > 26 && Math.sign(x) !== s.side)) { const was = s.side; s.side = Math.sign(x) || 1; s.rank = 1e9; if (was) s.set = false; } (s.side < 0 ? left : right).push(i); });
      for (const side of [left, right]) {
        // keep the order they had until one has clearly passed another, or breathing alone would swap them
        side.sort((a, b) => seats[a].rank - seats[b].rank);
        for (let n = side.length; n > 1; n--) for (let j = 1; j < n; j++) if (seats[side[j - 1]].p.y > seats[side[j]].p.y + (seats[side[j]].rank < 1e8 && seats[side[j - 1]].rank < 1e8 ? 26 : 0)) [side[j - 1], side[j]] = [side[j], side[j - 1]];
        side.forEach((i, r) => { if (seats[i].rank !== r && seats[i].rank < 1e8) seats[i].set = false; seats[i].rank = r; }); // a name that moves past another does not slide through it
        const gap = 14; let y = -1e9;
        for (const i of side) { const s = seats[i]; s.ty = Math.max(H * 0.1, y + gap, s.p.y - s.h / 2); y = s.ty + s.h; }
        let max = H * 0.93; for (const i of [...side].reverse()) { const s = seats[i]; s.ty = Math.min(s.ty, max - s.h); max = s.ty - gap; }
      }
      const wide = Math.max(...seats.map((s) => s.w));
      const floor = [-1e9, -1e9]; // even while gliding, a name waits below the one above it
      [...left, ...right].forEach((i) => {
        const b = names[i], s = seats[i], c = s.side < 0 ? 0 : 1, tx = s.side < 0 ? W / 2 - col : W / 2 + col - wide; if (!s.set) { s.x = tx; s.y = s.ty; s.set = true; } s.x += (tx - s.x) * k; s.y = Math.max(floor[c], s.y + (s.ty - s.y) * k); floor[c] = s.y + s.h + 2;
        b.style.transform = `translate(${s.x.toFixed(1)}px,${s.y.toFixed(1)}px)`; b.dataset.side = s.side < 0 ? "l" : "r";
        const front = s.p.z > -0.12, x0 = s.side < 0 ? s.x + s.w + 10 : s.x - 10, y0 = s.y + 11, bend = x0 + (s.p.x - x0) * 0.34; b.toggleAttribute("data-back", !front);
        lines[i].setAttribute("d", front ? `M${x0.toFixed(1)} ${y0.toFixed(1)}H${bend.toFixed(1)}L${s.p.x.toFixed(1)} ${s.p.y.toFixed(1)}` : "");
        lines[i].toggleAttribute("data-on", list[i].slug === focused || (hover?.type === "area" && hover.i === i));
      });
    } else names.forEach((b) => { b.style.transform = ""; });
    const taken = slim ? [] : seats.map((s) => ({ x: s.x, y: s.y, w: s.w, h: s.h }));
    for (const o of beads) {
      if (o.n < 0) o.n = scene.nodes.findIndex((n) => n.p.slug === o.b.dataset.slug); if (o.n < 0) continue; if (!o.w) o.w = o.b.offsetWidth;
      const p = scene.spot(o.n), y = p.y - 14, clash = (x) => x < 6 || x + o.w > W - 6 || taken.some((t) => x < t.x + t.w && x + o.w > t.x && y < t.y + t.h && y + 28 > t.y);
      const right = p.x - 12, left = p.x - o.w + 12; let x = o.flip ? left : right, hit = clash(x);
      if (hit && !clash(o.flip ? right : left)) { o.flip = !o.flip; x = o.flip ? left : right; hit = false; }
      x = Math.max(4, Math.min(W - o.w - 4, x)); o.b.classList.toggle("flip", !!o.flip); o.b.style.transform = `translate(${x.toFixed(1)}px,${y.toFixed(1)}px)`;
      o.b.toggleAttribute("data-quiet", hit); if (!hit) taken.push({ x, y: y + 4, w: o.w, h: 20 });
    }
    if (!tip.hidden && hover) { const p = scene.spot(hover.i); tip.style.transform = `translate(${Math.min(p.x + 14, W - tip.offsetWidth - 8).toFixed(1)}px,${(p.y - 13).toFixed(1)}px)`; }
  }

  // ---------- frames ----------
  const gaps = []; let settled = false, before = 0, tried = 0;
  function pace(ms) { // step down when frames run long; go back up if stepping down did not help
    if (settled || ms > 250) { gaps.length = 0; return; }
    gaps.push(ms); if (gaps.length < 40) return;
    const mid = gaps.sort((a, b) => a - b)[20]; gaps.length = 0;
    if (before && mid > before * 0.92) { if (++tried >= 2) { scene.quality(scene.step - tried); settled = true; onQuality?.(scene.step, mid); return; } } else tried = 0;
    if (mid > 20 && scene.step < scene.steps - 1) { before = mid; scene.quality(scene.step + 1); onQuality?.(scene.step, mid); } else if (mid <= 20) { before = 0; tried = 0; }
  }
  function frame(t) {
    raf = 0; if (dead || !scene || document.hidden || !seen) { last = 0; return; }
    const still = calm(), ms = last ? t - last : 16; if (last) pace(ms); last = t;
    if (!still) raf = requestAnimationFrame(frame);
    even = !even; if (!still && !dirty && state === "idle" && even) return; // at rest, every other frame is plenty
    const dt = Math.min(0.05, (!still && !dirty && state === "idle" ? ms * 2 : ms) / 1000);
    let l = 0; try { l = Math.max(0, Math.min(1, +level() || 0)); } catch { l = 0; }
    dirty = scene.update(dt, l) || !!hand; scene.render(); place(dt);
  }
  function wake() { dirty = true; if (!raf && !dead && scene) { if (calm()) last = 0; raf = requestAnimationFrame(frame); } }
  on(document, "visibilitychange", () => { last = 0; if (!document.hidden) wake(); });
  on(document, "arqab:theme", () => { scene?.day(isDay(), wall()); if (box.classList.contains("flat")) box.querySelector("img").src = photo(); wake(); });
  on(document, "arqab:motion", () => { scene?.still(calm()); box.toggleAttribute("data-still", calm()); last = 0; wake(); });
  const io = new IntersectionObserver((e) => { seen = e[e.length - 1].isIntersecting; last = 0; if (seen) wake(); }); io.observe(box);
  const ro = new ResizeObserver(() => { W = box.clientWidth; H = box.clientHeight; seats.forEach((s) => { s.w = 0; s.set = false; }); beads.forEach((b) => { b.w = 0; }); if (scene && W && H) { scene.resize(W, H); gaps.length = 0; if (calm()) { cancelAnimationFrame(raf); frame(performance.now()); } else wake(); } }); ro.observe(box);

  // ---------- opening ----------
  function photo() { return new URL(`../../assets/mind/still${isDay() ? "-day" : ""}.webp`, import.meta.url).href; }
  function picture(why) { // no WebGL here: a photograph of the model, and the same names to press
    if (dead) return; scene?.dispose(); scene = null; box.classList.add("flat"); canvas.replaceWith(Object.assign(new Image(), { className: "mind-view", alt: "", src: photo() })); box.dataset.ready = ""; if (why) box.dataset.why = why;
  }
  const say = () => { voice.textContent = `Your brain is ${SAY[state]}.`; };
  const ready = (async () => {
    try {
      const { makeScene } = await import("./scene.js"); if (dead) return;
      const made = await makeScene(canvas, { areas: list, projects: things, base: new URL("../../assets/mind/", import.meta.url).href, signal: gone.signal, backdrop: wall() });
      if (dead) return made.dispose();
      made.day(isDay(), wall()); W = box.clientWidth; H = box.clientHeight; made.resize(W, H); await made.warm(); if (dead) return made.dispose();
      scene = made; W = box.clientWidth; H = box.clientHeight; scene.resize(W, H); scene.still(calm()); scene.set(state); if (focused) scene.focus(focused); if (led) scene.lead(led);
      on(canvas, "webglcontextlost", (e) => { e.preventDefault(); if (!dead) picture("context-lost"); });
      box.toggleAttribute("data-still", calm()); wake(); requestAnimationFrame(() => { box.dataset.ready = ""; });
    } catch (e) { if (!dead && e.name !== "AbortError") { console.warn("The Mind is showing its still picture:", e.message); picture("failed"); } }
  })();

  return {
    ready,
    setState(s) { if (!STATES.includes(s) || s === state) return; state = s; box.dataset.state = s; scene?.set(s); say(); wake(); },
    setLevel(fn) { level = typeof fn === "function" ? fn : () => +fn || 0; wake(); },
    focus,
    fire(slug) { const ok = scene ? scene.fire(slug) : false; if (ok) wake(); return ok; },
    lead(slug) { if (slug === led) return; led = slug; scene?.lead(slug); wake(); },
    onPick(fn) { picks.add(fn); return () => picks.delete(fn); },
    get scene() { return scene; }, // for the test page
    destroy() { if (dead) return; dead = true; cancelAnimationFrame(raf); gone.abort(); io.disconnect(); ro.disconnect(); picks.clear(); scene?.dispose(); scene = null; box.remove(); },
  };
}
