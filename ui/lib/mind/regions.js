// Gives every area of the company its own stretch of cortex. The model is cut into about 190 gyri ("parcels",
// bounded by sulci); areas grow over neighbouring gyri until each holds its share of the work. No page access.
export const FIRST_FIXED = 250; // parcels from here on are cerebellum and stem: nobody's

export const FACE = { yaw: 2.32, pitch: 0.2 }; // how the brain stands when you come in

export function shares(areas) {
  const known = areas.some((a) => a.work > 0), raw = areas.map((a) => (known ? Math.max(0, a.work || 0) : 1));
  const sum = raw.reduce((a, b) => a + b, 0) || 1, floor = 0.035; // a small area still has to be big enough to click
  const lifted = raw.map((w) => Math.max(floor, w / sum)), all = lifted.reduce((a, b) => a + b, 0);
  return { known, share: lifted.map((w) => w / all) };
}

export function mapRegions({ pos, parcel, index }, areas) {
  const P = new Map(), at = (id) => { let p = P.get(id); if (!p) P.set(id, (p = { id, c: [0, 0, 0], area: 0, near: new Set(), own: -1 })); return p; };
  for (let i = 0; i < index.length; i += 3) {
    const a = index[i], b = index[i + 1], c = index[i + 2], pa = parcel[a], pb = parcel[b], pc = parcel[c];
    if (pa >= FIRST_FIXED) continue;
    const ux = pos[b * 3] - pos[a * 3], uy = pos[b * 3 + 1] - pos[a * 3 + 1], uz = pos[b * 3 + 2] - pos[a * 3 + 2];
    const vx = pos[c * 3] - pos[a * 3], vy = pos[c * 3 + 1] - pos[a * 3 + 1], vz = pos[c * 3 + 2] - pos[a * 3 + 2];
    const s = Math.hypot(uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx) / 2, p = at(pa);
    p.area += s; for (let k = 0; k < 3; k++) p.c[k] += pos[a * 3 + k] * s;
    if (pb !== pa && pb < FIRST_FIXED) { p.near.add(pb); at(pb).near.add(pa); }
    if (pc !== pa && pc < FIRST_FIXED) { p.near.add(pc); at(pc).near.add(pa); }
  }
  const list = [...P.values()].filter((p) => p.area > 0);
  for (const p of list) for (let k = 0; k < 3; k++) p.c[k] /= p.area;
  const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
  // The two hemispheres touch along the long fissure.
  for (const p of list) for (const q of list) if (p.c[0] < 0 && q.c[0] >= 0 && Math.abs(p.c[0]) < 0.24 && q.c[0] < 0.24 && dist(p.c, q.c) < 0.3) { p.near.add(q.id); q.near.add(p.id); }
  const { share, known } = shares(areas), total = list.reduce((a, p) => a + p.area, 0);
  const order = areas.map((_, i) => i).sort((a, b) => share[b] - share[a]);
  // Homes: from left to right as you face it, in the order of the list. So an area is where it was yesterday, however the work
  // has shifted since, and a thread from the wall never crosses another on its way to its fold.
  const front = list.map((p) => { const [x, y, z] = p.c, d = z * Math.cos(FACE.yaw) - x * Math.sin(FACE.yaw); return { p, x: x * Math.cos(FACE.yaw) + z * Math.sin(FACE.yaw), y: y * Math.cos(FACE.pitch) - d * Math.sin(FACE.pitch), z: y * Math.sin(FACE.pitch) + d * Math.cos(FACE.pitch) }; }).filter((s) => s.z > 0.12);
  const home = [], wide = Math.max(...front.map((s) => Math.abs(s.x))) * 0.82, last = Math.max(1, areas.length - 1);
  areas.forEach((_, i) => {
    const x = areas.length < 2 ? 0 : wide * (2 * i / last - 1), y = [0.26, 0.02, 0.36, 0.12][i % 4], open = front.filter((s) => s.p.own < 0); if (!open.length) return;
    const best = open.reduce((a, s) => (Math.hypot(s.x - x, (s.y - y) * 0.7) < Math.hypot(a.x - x, (a.y - y) * 0.7) ? s : a)).p;
    best.own = i; home.push({ i, c: best.c });
  });
  const held = areas.map(() => 0), seat = []; for (const h of home) seat[h.i] = h.c;
  for (const p of list) if (p.own >= 0) held[p.own] += p.area;
  for (;;) {
    let pick = -1, low = 1e9, next = null;
    for (const i of order) {
      const fill = held[i] / (share[i] * total); if (fill >= low) continue;
      let q = null, d = 1e9;
      for (const p of list) if (p.own === i) for (const n of p.near) { const o = P.get(n); if (o && o.own < 0) { const e = dist(o.c, seat[i]); if (e < d) { d = e; q = o; } } }
      if (q) { low = fill; pick = i; next = q; }
    }
    if (!next) break;
    next.own = pick; held[pick] += next.area;
  }
  const own = new Uint8Array(256).fill(255);
  for (const p of list) own[p.id] = p.own < 0 ? 255 : p.own;
  const regions = areas.map((a, i) => {
    const mine = list.filter((p) => p.own === i), c = [0, 0, 0]; let s = 0;
    for (const p of mine) { s += p.area; for (let k = 0; k < 3; k++) c[k] += p.c[k] * p.area; }
    if (s) for (let k = 0; k < 3; k++) c[k] /= s;
    const len = Math.hypot(...c) || 1;
    return { i, center: c, dir: c.map((v) => v / len), size: Math.sqrt(s), parcels: mine.sort((p, q) => dist(p.c, c) - dist(q.c, c)).map((p) => p.c), wanted: share[i], got: s / total };
  });
  return { own, regions, known, parcels: list.map((p) => ({ c: p.c, own: p.own })) };
}
