// Strands of light: soft ribbons that face the camera. Each strand can carry up to three pulses at once,
// kept in one small data texture so a thousand of them still cost one upload and one draw.
import { AdditiveBlending, BufferAttribute, BufferGeometry, CatmullRomCurve3, CubicBezierCurve3, DataTexture, DoubleSide, FloatType, Mesh, NearestFilter, NormalBlending, RGBAFormat, ShaderMaterial, Vector3 } from "../../vendor/three.module.js";

const VERT = /* glsl */`
attribute vec3 along; attribute vec3 tint; attribute vec4 strand; // t, side, id, width
uniform sampler2D uPulse; uniform float uCount, uWide, uRest, uPixel;
varying vec3 vTint; varying vec3 vPulse; varying vec2 vTS; varying float vRest; varying float vZ;
void main() {
  vec4 p = texture2D(uPulse, vec2((strand.z + .5) / uCount, .5));
  vec3 d = vec3(strand.x) - p.xyz;                       // a head with a tail that trails behind it
  vec3 g = step(vec3(-.5), p.xyz) * exp(-d * d * 900.) + step(vec3(-.5), p.xyz) * step(d, vec3(0.)) * exp(d * 9.) * .35;
  float pulse = g.x + g.y + g.z;
  vec4 mv = modelViewMatrix * vec4(position, 1.);
  vec3 dir = normalize((modelViewMatrix * vec4(along, 0.)).xyz), side = normalize(cross(dir, normalize(mv.xyz)));
  float w = strand.w * uWide * (1. + min(pulse, 1.5) * 1.6), least = uPixel * -mv.z; // never thinner than a pixel: fainter instead
  float fade = min(1., w / least); mv.xyz += side * strand.y * max(w, least);
  vPulse = vec3(pulse * fade); vTint = tint; vTS = strand.xy; vRest = uRest * p.w * fade;
  vZ = (modelMatrix * vec4(position, 1.)).z;
  gl_Position = projectionMatrix * mv;
}`;
const FRAG = /* glsl */`
uniform float uGain, uDeep, uFlash, uDay;
varying vec3 vTint; varying vec3 vPulse; varying vec2 vTS; varying float vRest; varying float vZ;
void main() {
  float s = exp(-vTS.y * vTS.y * 4.5) - .011;
  float deep = mix(1., smoothstep(-.75, .45, vZ), uDeep);
  vec3 c = vTint * vRest + mix(vTint, vec3(1.), .35) * vPulse.x * uFlash;
  // In the dark a strand is light added to the room; on a bright wall it is a thin coloured thread.
  gl_FragColor = uDay > .5 ? vec4(vTint * .34, clamp((vRest * 2.6 + vPulse.x * uFlash) * s * uGain * deep, 0., 1.)) : vec4(max(c * s * uGain * deep, 0.), 1.);
  #include <colorspace_fragment>
}`;

export function makeFibres(strands, { wide = 1, rest = 0.2, gain = 1, inside = false, flash = 1.8, points = 36 } = {}) {
  const n = Math.max(1, strands.length), V = n * points * 2, pos = new Float32Array(V * 3), along = new Float32Array(V * 3), tint = new Float32Array(V * 3), strand = new Float32Array(V * 4), idx = new Uint32Array(n * (points - 1) * 6);
  const p = new Vector3(), t = new Vector3(); let v = 0, e = 0;
  strands.forEach((s, id) => {
    const curve = s.bezier ? new CubicBezierCurve3(...s.path) : new CatmullRomCurve3(s.path, false, "centripetal");
    for (let k = 0; k < points; k++) {
      const u = k / (points - 1), taper = inside ? 1 : 0.55 + 0.45 * Math.sin(Math.PI * Math.min(1, u * 1.1));
      curve.getPoint(u, p); curve.getTangent(u, t);
      for (const side of [-1, 1]) {
        p.toArray(pos, v * 3); t.toArray(along, v * 3); tint.set(s.colour, v * 3); strand.set([u, side, id, s.width * taper], v * 4);
        if (side < 0 && k < points - 1) { idx.set([v, v + 1, v + 2, v + 1, v + 3, v + 2], e); e += 6; }
        v++;
      }
    }
  });
  const geo = new BufferGeometry();
  geo.setAttribute("position", new BufferAttribute(pos, 3)); geo.setAttribute("along", new BufferAttribute(along, 3));
  geo.setAttribute("tint", new BufferAttribute(tint, 3)); geo.setAttribute("strand", new BufferAttribute(strand, 4)); geo.setIndex(new BufferAttribute(idx, 1));
  const data = new Float32Array(n * 4); for (let i = 0; i < n; i++) data.set([-1, -1, -1, 1], i * 4);
  const tex = new DataTexture(data, n, 1, RGBAFormat, FloatType); tex.minFilter = tex.magFilter = NearestFilter; tex.needsUpdate = true;
  const mat = new ShaderMaterial({ vertexShader: VERT, fragmentShader: FRAG, transparent: true, depthWrite: false, depthTest: !inside, blending: AdditiveBlending, side: DoubleSide,
    uniforms: { uPulse: { value: tex }, uCount: { value: n }, uWide: { value: wide }, uRest: { value: rest }, uGain: { value: gain }, uDeep: { value: inside ? 1 : 0 }, uPixel: { value: 0 }, uFlash: { value: flash }, uDay: { value: 0 } } });
  const mesh = new Mesh(geo, mat); mesh.frustumCulled = false; mesh.renderOrder = 3;
  const running = [];
  return {
    mesh, mat, strands, day(on) { mat.uniforms.uDay.value = on ? 1 : 0; mat.blending = on ? NormalBlending : AdditiveBlending; },
    // from 0 to 1 along the strand, or back when dir is -1
    pulse(id, { dir = 1, seconds = 0.9, then = null, from = null } = {}) {
      for (let slot = 0; slot < 3; slot++) if (data[id * 4 + slot] < -0.5) {
        data[id * 4 + slot] = from ?? (dir > 0 ? 0 : 1); running.push({ id, slot, dir, seconds, then }); return true;
      }
      return false;
    },
    rest(id, level) { data[id * 4 + 3] = level; tex.needsUpdate = true; },
    busy: () => running.length,
    step(dt) {
      if (!running.length) return;
      for (let i = running.length - 1; i >= 0; i--) {
        const r = running[i], at = r.id * 4 + r.slot; data[at] += (r.dir * dt) / r.seconds;
        if (data[at] > 1.04 || data[at] < -0.04) { data[at] = -1; running.splice(i, 1); r.then?.(); }
      }
      tex.needsUpdate = true;
    },
    clear() { for (const r of running) data[r.id * 4 + r.slot] = -1; running.length = 0; tex.needsUpdate = true; },
    dispose() { geo.dispose(); mat.dispose(); tex.dispose(); running.length = 0; },
  };
}
