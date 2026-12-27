// The see-through channel of a WebP picture, read without any library: for tests that look at the baked pictures themselves.
// `alphaOf(bytes)` → { w, h, a: Uint8Array(w * h) }. Handles what the baker writes: a VP8X file whose ALPH chunk is stored plainly or
// as a lossless (VP8L) stream, with any of the alpha filters. A picture without an ALPH chunk is solid: every value 255.
const ORDER = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const NEAR = [[0, 1], [1, 0], [1, 1], [-1, 1], [0, 2], [2, 0], [1, 2], [-1, 2], [2, 1], [-2, 1], [2, 2], [-2, 2], [0, 3], [3, 0], [1, 3], [-1, 3], [3, 1], [-3, 1], [2, 3], [-2, 3], [3, 2], [-3, 2], [0, 4], [4, 0], [1, 4], [-1, 4], [4, 1], [-4, 1], [3, 3], [-3, 3], [2, 4], [-2, 4], [4, 2], [-4, 2], [0, 5], [3, 4], [-3, 4], [4, 3], [-4, 3], [5, 0], [1, 5], [-1, 5], [5, 1], [-5, 1], [2, 5], [-2, 5], [5, 2], [-5, 2], [4, 4], [-4, 4], [3, 5], [-3, 5], [5, 3], [-5, 3], [0, 6], [6, 0], [1, 6], [-1, 6], [6, 1], [-6, 1], [2, 6], [-2, 6], [6, 2], [-6, 2], [4, 5], [-4, 5], [5, 4], [-5, 4], [3, 6], [-3, 6], [6, 3], [-6, 3], [0, 7], [7, 0], [1, 7], [-1, 7], [5, 5], [-5, 5], [7, 1], [-7, 1], [4, 6], [-4, 6], [6, 4], [-6, 4], [2, 7], [-2, 7], [7, 2], [-7, 2], [3, 7], [-3, 7], [7, 3], [-7, 3], [5, 6], [-5, 6], [6, 5], [-6, 5], [8, 0], [4, 7], [-4, 7], [7, 4], [-7, 4], [8, 1], [8, 2], [6, 6], [-6, 6], [8, 3], [5, 7], [-5, 7], [7, 5], [-7, 5], [8, 4], [6, 7], [-6, 7], [7, 6], [-7, 6], [8, 5], [7, 7], [-7, 7], [8, 6], [8, 7]];

function reader(b) {
  let pos = 0, bit = 0;
  const one = () => { const v = (b[pos] >> bit) & 1; if (++bit === 8) { bit = 0; pos++; } return v; };
  return { one, bits: (n) => { let v = 0; for (let i = 0; i < n; i++) v |= one() << i; return v >>> 0; } };
}
// A canonical prefix code from its code lengths; `read` takes one symbol from the stream.
function code(lengths) {
  const count = new Array(16).fill(0); let used = 0, only = -1;
  for (let s = 0; s < lengths.length; s++) if (lengths[s]) { count[lengths[s]]++; used++; only = s; }
  if (used <= 1) return { read: () => Math.max(only, 0) };
  const first = new Array(16).fill(0), start = new Array(16).fill(0), sorted = [];
  for (let l = 1, c = 0, k = 0; l < 16; l++) { c = (c + count[l - 1]) << 1; first[l] = c; start[l] = k; k += count[l]; }
  for (let l = 1; l < 16; l++) for (let s = 0; s < lengths.length; s++) if (lengths[s] === l) sorted.push(s);
  return { read: (r) => { let c = 0; for (let l = 1; l < 16; l++) { c = (c << 1) | r.one(); const i = c - first[l]; if (i >= 0 && i < count[l]) return sorted[start[l] + i]; } throw new Error("bad prefix code"); } };
}
function readCode(r, size) {
  const lengths = new Array(size).fill(0);
  if (r.bits(1)) { const n = r.bits(1) + 1, s0 = r.bits(r.bits(1) ? 8 : 1); lengths[s0] = 1; if (n === 2) lengths[r.bits(8)] = 1; return code(lengths); }
  const cl = new Array(19).fill(0), n = 4 + r.bits(4); for (let i = 0; i < n; i++) cl[ORDER[i]] = r.bits(3);
  const c = code(cl); let max = size; if (r.bits(1)) max = 2 + r.bits(2 + 2 * r.bits(3));
  for (let s = 0, prev = 8; s < size && max-- > 0;) {
    const l = c.read(r);
    if (l < 16) { lengths[s++] = l; if (l) prev = l; } else { const rep = l === 16 ? 3 + r.bits(2) : l === 17 ? 3 + r.bits(3) : 11 + r.bits(7), v = l === 16 ? prev : 0; for (let k = 0; k < rep && s < size; k++) lengths[s++] = v; }
  }
  return code(lengths);
}
const lz = (r, p) => { if (p < 4) return p + 1; const extra = (p - 2) >> 1; return ((2 + (p & 1)) << extra) + r.bits(extra) + 1; };
// One entropy-coded picture of the stream: `top` for the picture itself, which may have several groups of codes.
function pixels(r, w, h, top) {
  const cacheBits = r.bits(1) ? r.bits(4) : 0, cache = cacheBits ? new Uint32Array(1 << cacheBits) : null;
  let meta = null, mbits = 0, groups = 1;
  if (top && r.bits(1)) { mbits = r.bits(3) + 2; const mw = (w + (1 << mbits) - 1) >> mbits; meta = { w: mw, d: pixels(r, mw, (h + (1 << mbits) - 1) >> mbits, false) }; for (const v of meta.d) groups = Math.max(groups, ((v >> 8) & 0xffff) + 1); }
  const G = []; for (let g = 0; g < groups; g++) G.push([readCode(r, 256 + 24 + (cacheBits ? 1 << cacheBits : 0)), readCode(r, 256), readCode(r, 256), readCode(r, 256), readCode(r, 40)]);
  const out = new Uint32Array(w * h), put = (v) => { if (cache) cache[(Math.imul(0x1e35a7bd, v) >>> (32 - cacheBits))] = v; };
  for (let i = 0; i < out.length;) {
    const x = i % w, y = (i / w) | 0, g = G[meta ? (meta.d[(y >> mbits) * meta.w + (x >> mbits)] >> 8) & 0xffff : 0], s = g[0].read(r);
    if (s < 256) { const red = g[1].read(r), blue = g[2].read(r), al = g[3].read(r); out[i] = ((al << 24) | (red << 16) | (s << 8) | blue) >>> 0; put(out[i++]); }
    else if (s < 280) { const len = lz(r, s - 256), dc = lz(r, g[4].read(r)); let d = dc > 120 ? dc - 120 : NEAR[dc - 1][0] + NEAR[dc - 1][1] * w; if (d < 1) d = 1; for (let k = 0; k < len && i < out.length; k++, i++) { out[i] = out[i - d]; put(out[i]); } }
    else out[i++] = cache[s - 280];
  }
  return out;
}
const add = (a, b) => ((((a & 0xff00ff00) >>> 0) + ((b & 0xff00ff00) >>> 0)) & 0xff00ff00 | ((a & 0x00ff00ff) + (b & 0x00ff00ff)) & 0x00ff00ff) >>> 0;
const avg = (a, b) => ((((a ^ b) & 0xfefefefe) >>> 1) + (a & b)) >>> 0;
const ch = (v, k) => (v >>> (k * 8)) & 0xff, clip = (v) => (v < 0 ? 0 : v > 255 ? 255 : v), mix = (f) => ((f(3) << 24) | (f(2) << 16) | (f(1) << 8) | f(0)) >>> 0;
function predict(mode, L, T, TR, TL) {
  switch (mode) {
    case 0: return 0xff000000; case 1: return L; case 2: return T; case 3: return TR; case 4: return TL;
    case 5: return avg(avg(L, TR), T); case 6: return avg(L, TL); case 7: return avg(L, T); case 8: return avg(TL, T); case 9: return avg(T, TR); case 10: return avg(avg(L, TL), avg(T, TR));
    case 11: { let pl = 0, pt = 0; for (let k = 0; k < 4; k++) { pl += Math.abs(ch(T, k) - ch(TL, k)); pt += Math.abs(ch(L, k) - ch(TL, k)); } return pl < pt ? L : T; }
    case 12: return mix((k) => clip(ch(L, k) + ch(T, k) - ch(TL, k)));
    case 13: { const a = avg(L, T); return mix((k) => clip(ch(a, k) + ((ch(a, k) - ch(TL, k)) >> 1))); }
    default: return 0xff000000;
  }
}
// The lossless stream of an ALPH chunk (it has no header of its own): the green channel is the alpha.
function lossless(b, w, h) {
  const r = reader(b), T = []; let xs = w;
  while (r.bits(1)) {
    const type = r.bits(2);
    if (type === 0 || type === 1) { const bits = r.bits(3) + 2, bw = (xs + (1 << bits) - 1) >> bits; T.push({ type, bits, bw, d: pixels(r, bw, (h + (1 << bits) - 1) >> bits, false) }); }
    else if (type === 3) { const n = r.bits(8) + 1, pal = pixels(r, n, 1, false); for (let i = 1; i < n; i++) pal[i] = add(pal[i], pal[i - 1]); const bits = n <= 2 ? 3 : n <= 4 ? 2 : n <= 16 ? 1 : 0; T.push({ type, pal, bits, full: xs }); xs = (xs + (1 << bits) - 1) >> bits; }
    else T.push({ type });
  }
  let px = pixels(r, xs, h, true), cw = xs;
  for (const t of T.reverse()) {
    if (t.type === 0) for (let i = 0; i < px.length; i++) { const x = i % cw, y = (i / cw) | 0, m = (t.d[(y >> t.bits) * t.bw + (x >> t.bits)] >> 8) & 15; px[i] = add(px[i], i === 0 ? 0xff000000 : y === 0 ? px[i - 1] : x === 0 ? px[i - cw] : predict(m, px[i - 1], px[i - cw], px[i - cw + 1], px[i - cw - 1])); }
    else if (t.type === 1) for (let i = 0; i < px.length; i++) { const x = i % cw, y = (i / cw) | 0, e = t.d[(y >> t.bits) * t.bw + (x >> t.bits)], s8 = (v) => (v << 24) >> 24, v = px[i], g = (v >> 8) & 0xff; let red = (v >> 16) & 0xff, blue = v & 0xff; red = (red + ((s8(e & 0xff) * s8(g)) >> 5)) & 0xff; blue = (blue + ((s8((e >> 8) & 0xff) * s8(g)) >> 5)) & 0xff; blue = (blue + ((s8((e >> 16) & 0xff) * s8(red)) >> 5)) & 0xff; px[i] = ((v & 0xff00ff00) | (red << 16) | blue) >>> 0; }
    else if (t.type === 2) for (let i = 0; i < px.length; i++) { const v = px[i], g = (v >> 8) & 0xff; px[i] = ((v & 0xff00ff00) | ((((v >> 16) & 0xff) + g) & 0xff) << 16 | (((v & 0xff) + g) & 0xff)) >>> 0; }
    else { const full = new Uint32Array(t.full * h), per = 1 << t.bits, bpp = 8 >> t.bits, mask = (1 << bpp) - 1; for (let y = 0; y < h; y++) for (let x = 0; x < t.full; x++) { const p = px[y * cw + (x >> t.bits)], idx = t.bits ? (((p >> 8) & 0xff) >> (bpp * (x & (per - 1)))) & mask : (p >> 8) & 0xff; full[y * t.full + x] = t.pal[idx] ?? 0; } px = full; cw = t.full; }
  }
  const a = new Uint8Array(w * h); for (let i = 0; i < a.length; i++) a[i] = (px[i] >> 8) & 0xff; return a;
}
export function alphaOf(buf) {
  const b = new Uint8Array(buf.buffer ?? buf, buf.byteOffset ?? 0, buf.byteLength), str = (o) => String.fromCharCode(b[o], b[o + 1], b[o + 2], b[o + 3]), u32 = (o) => (b[o] | b[o + 1] << 8 | b[o + 2] << 16 | b[o + 3] << 24) >>> 0;
  if (str(0) !== "RIFF" || str(8) !== "WEBP") throw new Error("not a WebP picture");
  let w = 0, h = 0, a = null;
  for (let o = 12; o + 8 <= b.length;) {
    const id = str(o), n = u32(o + 4), p = o + 8;
    if (id === "VP8X") { w = 1 + (b[p + 4] | b[p + 5] << 8 | b[p + 6] << 16); h = 1 + (b[p + 7] | b[p + 8] << 8 | b[p + 9] << 16); }
    else if (id === "VP8 " && !w) { w = (b[p + 6] | b[p + 7] << 8) & 0x3fff; h = (b[p + 8] | b[p + 9] << 8) & 0x3fff; }
    else if (id === "VP8L") throw new Error("a lossless WebP picture is not read here");
    else if (id === "ALPH") {
      const head = b[p], how = head & 3, filter = (head >> 2) & 3, body = b.subarray(p + 1, p + n);
      a = how === 0 ? Uint8Array.from(body.subarray(0, w * h)) : lossless(body, w, h);
      if (filter) for (let i = 1; i < a.length; i++) { const x = i % w, y = (i / w) | 0, L = x ? a[i - 1] : a[i - w], T = y ? a[i - w] : a[i - 1], TL = x && y ? a[i - w - 1] : 0; a[i] = (a[i] + (y === 0 ? a[i - 1] : x === 0 ? a[i - w] : filter === 1 ? L : filter === 2 ? T : clip(L + T - TL))) & 0xff; }
    }
    o = p + n + (n & 1);
  }
  return { w, h, a: a || new Uint8Array(w * h).fill(255) };
}
