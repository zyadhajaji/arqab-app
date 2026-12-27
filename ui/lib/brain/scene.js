// The live wall: cells as page elements on four planes at different depths, every thread on one canvas behind them,
// and what they lead to behind both: the Mind (host.js) or the drawn figure, moving with the same camera.
// It draws only while something is changing (the view moving, an agent's beads, a note landing) and then stops.
import { esc } from "../util.js";
import { calm } from "../motion.js";
import { threadName, threadVar } from "../threads.js";
import { fold as gyrus } from "../fold.js";
import { figure, personNow, turnTo, wear } from "./figure.js";
import { corners, DEPTH, fan, flow, inward, hang, hash, knot, landing, pin, LEAD, lit, measure as measureText, NOTE, THREAD, WIDE } from "./layout.js";

// The wall can be dark while the rest of the app is bright, so its colours are read where it hangs.
let here = null;
const token = (name) => getComputedStyle(here || document.documentElement).getPropertyValue(name).trim();
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
export const CLOSE = 1.55; // zoom at which the small notes come out
const MAX = 4;

// ---------- one cell ----------
// "Parked, 3 chats" where only "Parked" fits: a whole word less, never half a word.
const fact = (text, c) => (text && measureText(text, 12.5) > c.w - c.pad * 2 - 2 ? text.split(", ")[0] : text);
export function clipHtml(c, it, wall) {
  const l = lit(c, wall.fig.head), curve = wall.mind ? `--lx:${l.x};--ly:${l.y};` : "";
  const s = c.scale, left = c.x - (c.w * (1 - s)) / 2, top = c.y - (c.h * (1 - s)) / 2;
  const lead = c.type !== "memory" ? `${LEAD * c.title.size}px` : `${c.lead || NOTE.lead}px`;
  const title = `<span class="ttl" style="left:${c.pad}px;top:${c.pad}px;font-size:${c.title.size}px;line-height:${lead}">${c.title.lines.map((l) => `<span>${esc(l)}</span>`).join("")}</span>`;
  const say = wall.slip?.(it);
  const ask = it.kind === "question" ? `<span class="ask" aria-hidden="true">?</span>` : "";
  return `<button type="button" class="clip ${c.type} t${c.tier} f${c.fresh} ${it.look}${c.area === "none" ? " loose" : ""}${c.near ? "" : " far"}${it.fresh ? " new" : ""}${c.two ? " two" : ""}${say ? (say.on ? " slips" : " calm") : ""}" data-id="${esc(c.id)}" aria-label="${esc(say?.on ? `${it.label}. ${say.text}.` : it.say)}" style="left:${left.toFixed(1)}px;top:${top.toFixed(1)}px;width:${c.w}px;height:${c.h}px;padding:${c.pad}px;--r:${c.rot}deg;--c:${[1, 2, 3, 4, 5, 6, 7, 8].map((i) => `${16 + Math.round(hash(c.id + i) * 14)}px`).join(" ").replace(/^((?:\S+ ){4})/, "$1/ ")};--s:${s};${curve}--th:${threadVar(it.cat)}">${ask}${c.type === "project" && it.slug ? gyrus(it.slug, { lit: true, cls: "gy-s" }) : ""}${title}<span class="mt">${say ? `<span class="why">${esc(fact(say.text, c))}</span>` : ""}${wall.whose && it.area ? `<span class="whose">${esc(it.area)}</span>` : ""}<span class="fact">${c.two ? (it.fresh || (wall.mind && it.knows) || it.meta).split(/, (?=[^,]*$)/).map((x) => `<span>${esc(x)}</span>`).join("") : esc(fact(it.fresh || (wall.mind && it.knows) || it.meta, c))}</span><span class="live"></span></span></button>`;
}

export function makeScene({ stage, world, canvas, mind, onOpen, onView }) {
  const show = canvas.getContext("2d"), still = document.createElement("canvas"), ctx = still.getContext("2d"); // threads are drawn once on `still`; beads move over a copy
  let wall = null, items = new Map(), threads = new Map(), mentions = [], els = new Map(), W = 0, H = 0, dpr = 1, home = { k: 1, x: 0, y: 0 }, floor = 0;
  let cam = { k: 1, x: 0, y: 0 }, goal = { ...cam }, raf = 0, rest = 0, snapped = false, dirty = true, last = 0, close = false, away = false;
  let planes = [], look = { x: 0, y: 0 }, gaze = { x: 0, y: 0 }, seat = null; // where you look from, and where the Mind sits on the page
  let hover = null, picked = null, match = null, live = new Map(), mute = 0, colours = new Map(), ink = "";

  // ---------- threads ----------
  // In the Mind a thread ends on the fold of its own colour, a little apart from its neighbours. Before the brain is there, and
  // for areas round its back, it ends at the edge.
  let folds = null, fans = null; // fans: on a phone, where each thread leaves its cell and its place among the others
  const faint = (c) => { const s = wall.slip?.(items.get(c.id)); return s && !s.on ? .6 : 1; }; // on the Map only what slips hangs on a strong thread
  const kin = new Map(); // new notes of one area: each its own spot on the fold, so every light can be told from the next
  const own = (c) => { const f = seat && folds?.get(c.area), k = kin.get(c.id); return f ? k !== undefined ? { x: seat.x + f.x * seat.w + k * 34, y: seat.y + f.y * seat.h + (Math.round(k * 2) % 4 ? -9 : 9) } : { x: seat.x + f.x * seat.w + (fans?.has(c.id) ? fans.get(c.id).kin * 30 : (hash(`${c.id}f`) - .5) * 22), y: seat.y + f.y * seat.h + (hash(`${c.id}e`) - .5) * 14 } : null; };
  function string(c) {
    const working = live.has(c.id), style = THREAD[working ? 0 : c.fresh], f = fans?.get(c.id), way = f?.path || [], a = way.length ? { x: way[0][0], y: way[0][1] } : knot(c), foot = way.length ? { x: way.at(-1)[0], y: way.at(-1)[1] } : a, end = wall.mind ? null : pin(foot, wall.fig, personNow()?.points, f?.at), b = end || own(c) || landing(foot, wall.fig.head);
    const pts = c.beside ? inward(c, b) : way.length > 1 ? flow([...way, [b.x, b.y]]) : hang(foot, b, way.length ? 0.03 : working ? 0.006 : style.slack, floor), at = [0];
    pts.forEach((p, i) => { if (i) at.push(at[i - 1] + Math.hypot(p[0] - pts[i - 1][0], p[1] - pts[i - 1][1])); });
    return { c, a, pts, at, end, len: at[at.length - 1], width: working ? 1.9 : style.width, alpha: (working ? 1 : style.alpha) * faint(c), grow: 1, born: 0 };
  }
  // Threads that end on the front of the hair: the figure draws their last stretch. Again whenever threads or colours change.
  function dress() {
    const fig = world.querySelector(".fig");
    if (!fig || !personNow()) return;
    const { x, y, k } = wall.fig;
    wear(fig, [...threads.values()].filter((t) => t.end?.front && t.c.near).map((t) => { const p = t.pts.at(-3); return { i: t.end.i, colour: colour(t.c), width: t.width / k, from: [(p[0] - x) / k, (p[1] - y) / k] }; }));
  }
  function along(t, dist) {
    let i = 1;
    while (i < t.at.length - 1 && t.at[i] < dist) i++;
    const f = (dist - t.at[i - 1]) / (t.at[i] - t.at[i - 1] || 1), p = t.pts[i - 1], q = t.pts[i];
    const x = p[0] + (q[0] - p[0]) * f, y = p[1] + (q[1] - p[1]) * f, [sx, sy] = shift(t), away = 1 - dist / t.len;
    return [x + sx * away, y + sy * away];
  }
  // ---------- depth ----------
  // Each plane is the same picture seen a little nearer or further: it slides more as you look round, and grows more as you step up.
  const plane = (z) => {
    const rel = cam.k / home.k - 1, k = cam.k * (1 + z * rel * 0.02), g = k / cam.k;
    return { k, x: W / 2 - (W / 2 - cam.x) * g + z * (look.x - clamp((home.x - cam.x) * 0.02, -14, 14)), y: H / 2 - (H / 2 - cam.y) * g + z * look.y };
  };
  // How far a thread's paper has moved from where it hangs, in the wall's own units. It fades to nothing at the Mind.
  let shifts = [];
  const measure = () => { shifts = DEPTH.map((z) => { const p = plane(z); return { p, at: (x, y) => [(p.k * x + p.x - cam.x) / cam.k - x, (p.k * y + p.y - cam.y) / cam.k - y] }; }); };
  const shift = (t) => shifts[t.c.fresh].at(t.a.x, t.a.y);
  const colour = (c) => {
    const name = c.area === "none" ? "--line-2" : `--t-${threadName(items.get(c.id)?.cat)}`; // no area, no colour
    if (!colours.has(name)) colours.set(name, token(name));
    return colours.get(name);
  };
  const shown = (c) => c.near || close || !!match?.has(c.id) || c.id === picked;

  function drawThreads() {
    const k = cam.k, px = 1 / k;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, still.width, still.height);
    ctx.setTransform(dpr * k, 0, 0, dpr * k, dpr * cam.x, dpr * cam.y);
    ctx.lineCap = ctx.lineJoin = "round";
    const lead = hover || picked, own = [], fat = Math.sqrt(Math.max(1, k)) * px;
    const stroke = (t, alpha, wide = 1) => {
      ctx.globalAlpha = alpha; ctx.strokeStyle = colour(t.c); ctx.lineWidth = t.width * wide * fat;
      if (t.grow < 1) {
        const end = t.len * t.grow;
        ctx.beginPath(); ctx.moveTo(...along(t, 0));
        for (let i = 1; i < t.pts.length && t.at[i] < end; i++) ctx.lineTo(...along(t, t.at[i]));
        ctx.lineTo(...along(t, end)); ctx.stroke();
      } else {
        const [sx, sy] = shift(t), last = t.pts.length - 1;
        ctx.beginPath(); ctx.moveTo(t.pts[0][0] + sx, t.pts[0][1] + sy);
        for (let i = 1; i <= last; i++) { const away = 1 - t.at[i] / t.len; ctx.lineTo(t.pts[i][0] + sx * away, t.pts[i][1] + sy * away); }
        ctx.stroke();
      }
    };
    for (const t of threads.values()) {
      if (!shown(t.c)) continue;
      const mine = t.c.id === lead || match?.has(t.c.id);
      if (mine) { own.push(t); continue; }
      stroke(t, t.alpha * (t.c.area === "none" ? .4 : 1) * (match ? 0.12 : 1 - mute * 0.86)); // what has no area is the faintest
    }
    // Threads run over the paper, as string does, but thin out there so every title stays readable.
    ctx.globalCompositeOperation = "destination-out"; ctx.globalAlpha = fans ? 1 : 0.66; ctx.fillStyle = "#000";
    ctx.beginPath();
    for (const c of wall.clips) if (shown(c)) { const s = shifts[c.fresh].at(c.x + c.w / 2, c.y + c.h / 2), p = corners(c).map(([x, y]) => [x + s[0], y + s[1]]); ctx.moveTo(...p[0]); ctx.lineTo(...p[1]); ctx.lineTo(...p[2]); ctx.lineTo(...p[3]); ctx.closePath(); }
    ctx.fill();
    ctx.globalCompositeOperation = "source-over";
    if (lead) for (const m of mentions) {
      if (m.a !== lead && m.b !== lead) continue;
      const [a, b] = [m.a, m.b].map((id) => { const t = threads.get(id); if (!t) return null; const [x, y] = along(t, 0); return { x, y }; });
      if (a && b) { ctx.globalAlpha = 0.7 * mute; ctx.strokeStyle = ink; ctx.lineWidth = fat; ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke(); }
    }
    for (const t of own) stroke(t, t.c.id === lead || !lead ? 1 : 1 - mute * 0.6, t.c.id === lead ? 1.35 : 1);
    // The knot that ties each thread to its paper.
    for (const t of threads.values()) {
      if (!shown(t.c)) continue;
      ctx.globalAlpha = match && !match.has(t.c.id) ? 0.12 : lead && t.c.id !== lead ? 1 - mute * 0.7 : 1; ctx.fillStyle = colour(t.c);
      ctx.beginPath(); ctx.arc(...along(t, 0), 2.1 * t.c.scale * (t.c.id === lead ? 1.5 : 1), 0, 7); ctx.fill();
    }
    ctx.globalAlpha = 1;
  }
  // A new note is a light on the brain, where its thread ends: in the fold of its area. It opens the note, like its cell does.
  function sparks() {
    world.querySelectorAll(".spark").forEach((s) => s.remove());
    if (!wall.mind) return;
    planes[0].insertAdjacentHTML("beforeend", [...threads.values()].filter((t) => items.get(t.c.id)?.fresh && t.c.near).map((t) => { const [x, y] = t.pts.at(-1); return `<i class="spark" data-id="${esc(t.c.id)}" aria-hidden="true" style="left:${x.toFixed(1)}px;top:${y.toFixed(1)}px;--th:${threadVar(items.get(t.c.id).cat)};--wait:${Math.round(hash(t.c.id) * 1400)}ms"></i>`; }).join(""));
  }
  function draw(now, changed) {
    if (changed) drawThreads();
    const k = cam.k, lead = hover || picked, fat = Math.sqrt(Math.max(1, k)) / k, ctx = show;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(still, 0, 0);
    ctx.setTransform(dpr * k, 0, 0, dpr * k, dpr * cam.x, dpr * cam.y);
    // Beads: an agent at work, sending what it finds to the head. Faster output, more beads.
    for (const [id, rate] of live) {
      const t = threads.get(id);
      if (!t || !shown(t.c) || !rate) continue;
      const gap = Math.max(16, 120 / rate), start = calm() ? gap / 2 : (now * 0.12) % gap;
      ctx.globalAlpha = (match && !match.has(id)) || (lead && id !== lead) ? 0.3 : 1; ctx.fillStyle = colour(t.c);
      for (let d = start; d < t.len; d += gap) { const [x, y] = along(t, d); ctx.beginPath(); ctx.arc(x, y, 3.1 * fat, 0, 7); ctx.fill(); }
    }
    ctx.globalAlpha = 1;
  }

  // ---------- the loop ----------
  function tick(now) {
    raf = 0;
    if (!canvas.isConnected || !wall) return;
    const dt = Math.min(50, now - (last || now - 16)), ease = calm() ? 1 : 1 - Math.exp(-dt / 70);
    last = now;
    let busy = false, moved = snapped;
    snapped = false;
    for (const key of ["k", "x", "y"]) {
      const d = goal[key] - cam[key];
      if (d) moved = true;
      if (Math.abs(d) < (key === "k" ? 0.0005 : 0.1) || ease === 1) cam[key] = goal[key]; else { cam[key] += d * ease; busy = true; }
    }
    const to = hover || picked ? 1 : 0;
    if (Math.abs(to - mute) < 0.02) mute = to; else { mute += (to - mute) * (calm() ? 1 : 1 - Math.exp(-dt / 60)); busy = true; }
    for (const t of threads.values()) if (t.born) {
      t.grow = calm() ? 1 : clamp((now - t.born) / 420, 0, 1);
      if (t.grow >= 1) t.born = 0;
      busy = true;
    }
    if (calm()) { gaze.x = gaze.y = 0; }
    for (const key of ["x", "y"]) {
      const d = gaze[key] - look[key];
      if (d) moved = true;
      if (Math.abs(d) < 0.05 || calm()) look[key] = gaze[key]; else { look[key] += d * (1 - Math.exp(-dt / 160)); busy = true; }
    }
    // Only promote the planes while they move, so the type is redrawn sharp when they stop.
    if (moved && !world.classList.contains("moving")) world.classList.add("moving");
    if (moved) { clearTimeout(rest); rest = setTimeout(() => world.classList.remove("moving"), 180); }
    if (moved || dirty) {
      measure();
      const put = (el, p) => { el.style.transform = `translate(${p.x.toFixed(2)}px,${p.y.toFixed(2)}px) scale(${p.k.toFixed(4)})`; };
      planes.forEach((el, i) => put(el, i ? shifts[i - 1].p : cam));
      if (!wall.mind) turnTo(clamp(look.x / 13 + (cam.x - home.x) * 0.0012, -0.8, 0.8)); // the person looks where you look
      if (seat) mind.style.transform = `translate(${(cam.x + seat.x * (cam.k - 1) - look.x * 0.3).toFixed(2)}px,${(cam.y + seat.y * (cam.k - 1) - look.y * 0.3).toFixed(2)}px) scale(${cam.k.toFixed(4)})`;
    }
    const nowClose = cam.k >= CLOSE * home.k;
    if (nowClose !== close) { close = nowClose; world.classList.toggle("close", close); }
    draw(now, busy || moved || dirty);
    dirty = false;
    const beads = !calm() && [...live].some(([id, rate]) => rate && threads.has(id));
    if ((busy || beads) && !document.hidden) raf = requestAnimationFrame(tick); else last = 0;
  }
  const kick = () => { dirty = true; if (!raf) raf = requestAnimationFrame(tick); };

  // ---------- the view ----------
  function aim(next, snap) {
    const k = clamp(next.k, home.k, MAX);
    if (k <= home.k * 1.01 && next.zooming) next = { ...home };
    // Whatever you do, something stays in the middle of the window.
    const cx = clamp((W / 2 - next.x) / k, ext.x, ext.r), cy = clamp((H / 2 - next.y) / k, ext.y, ext.b);
    goal = { k, x: W / 2 - cx * k, y: H / 2 - cy * k };
    if (snap) { cam = { ...goal }; snapped = true; }
    const off = Math.abs(goal.k - home.k) > 0.01 || Math.hypot(goal.x - home.x, goal.y - home.y) > 24;
    if (off !== away) { away = off; stage.classList.toggle("away", away); }
    onView?.({ away, k: goal.k / home.k, max: goal.k >= MAX - 0.01 });
    kick();
  }
  let ext = { x: 0, y: 0, r: 1, b: 1 };
  const zoomAt = (f, sx = W / 2, sy = H / 2, snap) => {
    const k = clamp(goal.k * f, home.k, MAX), wx = (sx - goal.x) / goal.k, wy = (sy - goal.y) / goal.k;
    aim({ k, x: sx - wx * k, y: sy - wy * k, zooming: f < 1 }, snap);
  };
  const pan = (dx, dy, snap) => aim({ k: goal.k, x: goal.x + dx, y: goal.y + dy }, snap);
  const goHome = () => aim({ ...home });
  // Bring a set of cells into the part of the window that is not covered.
  function frame(list, { right = 0, most = 2.3 } = {}) {
    if (!list.length) return;
    const x = Math.min(...list.map((c) => c.x)), y = Math.min(...list.map((c) => c.y));
    const r = Math.max(...list.map((c) => c.x + c.w * c.scale)), b = Math.max(...list.map((c) => c.y + c.h * c.scale));
    const w = W - right - 80, h = H - 150, k = clamp(Math.min(w / (r - x), h / (b - y)), home.k, most * home.k);
    aim({ k, x: 40 + w / 2 - ((x + r) / 2) * k, y: 70 + h / 2 - ((y + b) / 2) * k });
  }
  function reveal(id, right = 0) {
    const c = wall.clips.find((q) => q.id === id);
    if (!c) return;
    if (!shown(c) || !c.near) { if (goal.k < 1.9 * home.k) { frame([c], { right, most: 2.2 }); return; } }
    const l = c.x * goal.k + goal.x, t = c.y * goal.k + goal.y, w = c.w * c.scale * goal.k, h = c.h * c.scale * goal.k;
    const dx = l < 24 ? 24 - l : l + w > W - right - 24 ? W - right - 24 - l - w : 0, dy = t < 64 ? 64 - t : t + h > H - 20 ? H - 20 - t - h : 0;
    if (dx || dy) pan(dx, dy);
  }

  // ---------- hands ----------
  stage.addEventListener("pointermove", (e) => {
    if (e.pointerType !== "mouse" || fingers.size || calm() || !W) return;
    const [x, y] = spot(e);
    gaze = { x: (0.5 - x / W) * 22, y: (0.5 - y / H) * 12 };
    if (!raf) raf = requestAnimationFrame(tick);
  });
  const fingers = new Map();
  let dragged = false, spread = 0;
  const spot = (e) => { const b = stage.getBoundingClientRect(); return [e.clientX - b.left, e.clientY - b.top]; };
  stage.addEventListener("wheel", (e) => {
    if (stage.dataset.compact && !e.ctrlKey) return; // the page scrolls here
    e.preventDefault();
    const px = e.deltaMode === 1 ? 30 : 1;
    if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) { pan(-(e.deltaX || e.deltaY) * px, 0); return; }
    zoomAt(Math.exp(-clamp(e.deltaY * px, -240, 240) * (e.ctrlKey ? 0.01 : 0.0022)), ...spot(e));
  }, { passive: false });
  stage.addEventListener("pointerdown", (e) => {
    if (e.button > 0) return;
    if (!fingers.size) dragged = false;
    const [x, y] = spot(e);
    fingers.set(e.pointerId, { x, y, sx: x, sy: y });
    if (fingers.size === 2) { const [a, b] = [...fingers.values()]; spread = Math.hypot(a.x - b.x, a.y - b.y); }
  });
  stage.addEventListener("pointermove", (e) => {
    const f = fingers.get(e.pointerId);
    if (!f) return;
    const [x, y] = spot(e), dx = x - f.x, dy = y - f.y;
    if (fingers.size === 1) {
      if (e.pointerType === "touch" && stage.dataset.compact && !away) return;
      if (!dragged && Math.hypot(x - f.sx, y - f.sy) < 5) return;
      if (!dragged) { dragged = true; stage.setPointerCapture(e.pointerId); stage.classList.add("grab"); setHover(null); }
      Object.assign(f, { x, y });
      pan(dx, dy, true);
    } else {
      Object.assign(f, { x, y });
      dragged = true;
      const [a, b] = [...fingers.values()], now = Math.hypot(a.x - b.x, a.y - b.y);
      if (spread) zoomAt(now / spread, (a.x + b.x) / 2, (a.y + b.y) / 2, true);
      pan(dx / 2, dy / 2, true);
      spread = now;
    }
  });
  const lift = (e) => { fingers.delete(e.pointerId); spread = 0; if (!fingers.size) stage.classList.remove("grab"); };
  stage.addEventListener("pointerup", lift);
  stage.addEventListener("pointercancel", lift);
  addEventListener("pointerup", function up(e) { if (!stage.isConnected) return removeEventListener("pointerup", up); lift(e); });
  world.addEventListener("click", (e) => {
    const el = e.target.closest(".clip, .spark");
    if (!el) return;
    if (dragged && e.detail) { dragged = false; return; }
    onOpen(el.dataset.id, el);
  });
  function setHover(id) { if (hover !== id) { hover = id; kick(); } }
  world.addEventListener("pointerover", (e) => { if (e.pointerType !== "touch" && !fingers.size) setHover(e.target.closest(".clip, .spark")?.dataset.id || null); });
  world.addEventListener("pointerleave", () => setHover(null));
  world.addEventListener("focusin", (e) => { const id = e.target.closest(".clip")?.dataset.id; if (id && e.target.matches(":focus-visible")) { setHover(id); reveal(id); } });
  world.addEventListener("focusout", () => setHover(null));
  stage.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const step = 90, go = { "+": () => zoomAt(1.3), "=": () => zoomAt(1.3), "-": () => zoomAt(1 / 1.3), _: () => zoomAt(1 / 1.3), 0: goHome, ArrowLeft: () => pan(step, 0), ArrowRight: () => pan(-step, 0), ArrowUp: () => pan(0, step), ArrowDown: () => pan(0, -step) }[e.key];
    if (go) { e.preventDefault(); go(); }
  });
  const recolour = () => { if (!canvas.isConnected) return document.removeEventListener("arqab:theme", recolour); colours.clear(); ink = token("--ink"); dress(); kick(); };
  document.addEventListener("arqab:theme", recolour);
  const wake = () => { if (!canvas.isConnected) return document.removeEventListener("visibilitychange", wake); if (!document.hidden) kick(); };
  document.addEventListener("visibilitychange", wake);

  // ---------- what the screen calls ----------
  const paintLive = (id) => { const el = els.get(id), it = items.get(id); if (el) { el.classList.toggle("on", live.has(id)); el.querySelector(".live").textContent = live.has(id) ? (wall?.whose && it?.area && !el.classList.contains("two") ? (it.busy || "").replace(/^./, (x) => x.toLowerCase()) : it?.busy || "") : ""; } };
  return {
    set({ wall: next, items: list, mentions: m, w, h, low }) {
      const first = !wall, was = { rel: goal.k / home.k, away };
      wall = next; fans = next.whose ? fan(next.clips) : null; items = list; mentions = m; W = w; H = h; floor = low;
      home = { k: wall.zoom, x: 0, y: 0 };
      dpr = Math.min(devicePixelRatio || 1, 2);
      canvas.width = Math.round(W * dpr); canvas.height = Math.round(H * dpr);
      still.width = canvas.width; still.height = canvas.height;
      // Sized in pixels, never in per cent: a canvas stretched by a late resize would pull every thread off its paper.
      canvas.style.width = `${W}px`; canvas.style.height = `${H}px`;
      // The Mind's picture is larger than the brain in it: 56% of its height is brain, a little above the middle.
      const f = wall.fig.head, mh = (f.r * 2) / 0.56, mw = Math.max(mh * 1.5, f.r * WIDE * 3), box = stage.getBoundingClientRect();
      seat = wall.mind ? { x: f.x - mw / 2, y: f.y - mh * 0.465, w: mw, h: mh } : null;
      here = stage;
      if (seat) Object.assign(mind.style, { left: `${box.left + scrollX + seat.x}px`, top: `${box.top + scrollY + seat.y}px`, width: `${mw}px`, height: `${mh}px`, right: "auto" });
      const order = [...wall.clips].sort((a, b) => a.near === b.near ? 0 : a.near ? -1 : 1);
      const on = (i) => order.filter((c) => c.fresh === i).map((c) => clipHtml(c, items.get(c.id), wall)).join("");
      // In the page from the freshest to the oldest, for the keyboard; --z lays the fresh ones on top.
      world.innerHTML = `<div class="plane" style="--z:0">${wall.mind ? "" : `<div class="fig" style="left:${wall.fig.x}px;top:${wall.fig.y}px;width:${wall.fig.w}px;height:${wall.fig.h}px">${figure()}</div>`}${wall.labels.map((l) => `<button type="button" class="arealabel" data-area="${esc(l.id)}" aria-pressed="false" title="Show only ${esc(l.name)}" aria-label="Show only ${esc(l.name)}" style="left:${l.x}px;top:${l.y}px;max-width:${l.w}px;--th:${l.id === "none" ? "var(--ink-3)" : threadVar(l.id)}">${esc(l.short || l.name)}</button>`).join("")}</div>${DEPTH.map((_, i) => `<div class="plane d${i}" style="--z:${4 - i}">${on(i)}</div>`).join("")}`;
      planes = [...world.children]; measure();
      els = new Map([...world.querySelectorAll(".clip")].map((el) => [el.dataset.id, el]));
      ext = { x: Math.min(0, ...wall.clips.map((c) => c.x)), y: 0, r: Math.max(wall.w, ...wall.clips.map((c) => c.x + c.w * c.scale)), b: wall.h };
      kin.clear();
      if (wall.mind) { const lit = wall.clips.filter((c) => c.near && items.get(c.id)?.fresh).sort((a, b) => a.x - b.x || a.y - b.y); for (const c of lit) { const same = lit.filter((o) => o.area === c.area); kin.set(c.id, same.indexOf(c) - (same.length - 1) / 2); } }
      threads = new Map(wall.clips.map((c) => [c.id, string(c)])); sparks();
      hover = null; ink = token("--ink"); colours.clear(); dress();
      for (const id of live.keys()) paintLive(id);
      this.match(match, false); this.pick(picked);
      if (first || !was.away) aim({ ...home }, true); else aim({ k: was.rel * home.k, x: goal.x, y: goal.y }, true);
    },
    // The brain is there now: every thread finds its fold.
    land(map) { if (!wall?.mind || !map.size) return; folds = map; threads = new Map([...threads].map(([id, t]) => [id, string(t.c)])); sparks(); dirty = true; kick(); },
    // One new note: it flies from where it was written and is pinned; its thread runs to the head after it lands.
    add(c, it, from) {
      items.set(c.id, it);
      planes[c.fresh + 1].insertAdjacentHTML("beforeend", clipHtml(c, it, wall));
      const el = planes[c.fresh + 1].lastElementChild;
      els.set(c.id, el);
      const t = string(c), fly = calm() ? 0 : 720;
      t.grow = 0;
      threads.set(c.id, t); sparks();
      if (fly) {
        const b = stage.getBoundingClientRect(), x = from ? (from.x - b.left - cam.x) / cam.k : wall.w / 2, y = from ? (from.y - b.top - cam.y) / cam.k : wall.h;
        el.animate([{ translate: `${x - c.x - c.w / 2}px ${y - c.y}px`, rotate: "-16deg", scale: 0.7 }, { translate: `${(x - c.x - c.w / 2) * 0.25}px ${(y - c.y) * 0.2 - 40}px`, rotate: "7deg", scale: 1.12, offset: 0.6 }, { translate: "0 0", rotate: `${c.rot}deg`, scale: 1 }], { duration: fly, easing: "cubic-bezier(.3,.1,.2,1)" });
      }
      setTimeout(() => { t.born = performance.now(); kick(); }, fly);
    },
    live(next) {
      const before = live;
      live = next;
      if (!wall) return;
      for (const id of new Set([...before.keys(), ...live.keys()])) {
        if (before.has(id) !== live.has(id)) { const t = threads.get(id); if (t) threads.set(id, string(t.c)); }
        paintLive(id);
      }
      dress();
      kick();
    },
    match(set, move = true) {
      match = set;
      stage.classList.toggle("filtered", !!set);
      for (const [id, el] of els) el.classList.toggle("hit", !!set?.has(id));
      if (move) { if (set?.size) frame(wall.clips.filter((c) => set.has(c.id))); else goHome(); }
      kick();
    },
    // The Map's reasons changed: the same cells, other words.
    say() {
      if (!wall?.slip) return;
      for (const c of wall.clips) { const el = els.get(c.id), it = items.get(c.id), s = el && it && wall.slip(it); if (!s) continue; el.classList.toggle("slips", s.on); el.classList.toggle("calm", !s.on); const w = el.querySelector(".why"); if (w) w.textContent = fact(s.text, c); el.setAttribute("aria-label", s.on ? `${it.label}. ${s.text}.` : it.say); const t = threads.get(c.id); if (t) threads.set(c.id, string(t.c)); }
      dress(); kick();
    },
    pick(id) { els.get(picked)?.classList.remove("open"); picked = id; els.get(id)?.classList.add("open"); kick(); },
    dragged: () => dragged,
    el: (id) => els.get(id), reveal, home: goHome, zoom: (f) => zoomAt(f),
    show(ids, right = 0) { const own = new Set(ids); frame(wall.clips.filter((c) => own.has(c.id)), { right, most: 2.4 }); },
    // Step up to one cell, with a little of what hangs round it.
    focus(id, right = 0) { const c = wall.clips.find((q) => q.id === id); if (c) frame([c], { right, most: c.near ? 1.7 : 2.4 }); },
  };
}
