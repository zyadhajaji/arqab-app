// The room, the brain in it, and everything that moves. Knows nothing about the page except one canvas.
import {
  ACESFilmicToneMapping, AdditiveBlending, BackSide, BoxGeometry, BufferAttribute, BufferGeometry, Color, CustomBlending, DirectionalLight, Euler, Group, HalfFloatType, LinearSRGBColorSpace, OneFactor, LinearFilter, MaxEquation, Mesh, MeshBasicMaterial, NormalBlending, PCFShadowMap,
  PerspectiveCamera, PlaneGeometry, PMREMGenerator, Points, Quaternion, Scene, ShaderMaterial, SRGBColorSpace, Vector3, WebGLRenderer, WebGLRenderTarget,
} from "../../vendor/three.module.js";
import { loadMap, loadMesh } from "./load.js";
import { FACE, mapRegions } from "./regions.js";
import { makeFibres } from "./fibres.js";
import { makeTissue, VOICE } from "./tissue.js";

const CORE = new Vector3(0, -0.12, 0), HOME = FACE, V = (a) => new Vector3(...a);
const ease = (dt, rate) => 1 - Math.exp(-dt * rate);
// What each state looks like. Every number is a target; the scene glides to it.
const LOOK = {
  idle: { key: 1, rim: 0.7, glow: 0.42, core: 0.1, lean: 0, near: 0, alive: 1, speak: 0, strands: 0.24, room: 1, see: 0 },
  listening: { key: 1.25, rim: 1.25, glow: 0.95, core: 0.3, lean: 0.2, near: 0.3, alive: 1, speak: 0, strands: 0.5, room: 1.5, see: 0.05 },
  thinking: { key: 0.02, rim: 0.3, glow: 0.05, core: 1.5, lean: 0.03, near: 0.12, alive: 1, speak: 0, strands: 0.5, room: 0.2, see: 0.62 },
  speaking: { key: 0.22, rim: 0.55, glow: 0.12, core: 0.3, lean: 0.05, near: 0.24, alive: 1, speak: 1, strands: 0.3, room: 0.6, see: 0.1 },
  error: { key: 0.36, rim: 0.3, glow: 0.03, core: 0, lean: -0.08, near: -0.1, alive: 0.3, speak: 0, strands: 0.05, room: 0.35, see: 0 },
};
const STEPS = [{ dpr: 1.5, shadow: true, inner: 0.3 }, { dpr: 1, shadow: true, inner: 0.25 }, { dpr: 0.8, shadow: false, inner: 0.22 }, { dpr: 0.6, shadow: false, inner: 0.2, plain: true }];

// The three programs that blur the reflections are the slowest of all to translate (0.8 s in a new browser), and three.js makes
// them only when it draws, holding the page. So they are made here first, drawing nothing, and translated beside the page.
// This leans on names inside our own copy of three.js (r188). If a later copy has others, it draws as before, only slower.
async function ahead(renderer, gen, box, like) {
  const real = gen._cubeMapGenerator, room = new Scene();
  try {
    gen._cubeMapGenerator = { render() {} }; gen._setSize(256); gen._getSourceTarget(true);
    const spare = gen._allocateTarget(); gen._applyPMREM(spare); gen._blur(spare, 0.012); spare.dispose();
    for (const m of [gen._ggxMaterial, gen._integrationMaterial, gen._blurMaterial]) room.add(new Mesh(box, m));
  } catch { return; } finally { gen._cubeMapGenerator = real; }
  renderer.setRenderTarget(like); await renderer.compileAsync(room, new PerspectiveCamera(90, 1, 0.1, 40)); renderer.setRenderTarget(null); await through(renderer);
}

async function studio(renderer) { // what the wet surface reflects: one big soft box above, a tall strip behind, a low cool fill
  const room = new Scene(), geo = new PlaneGeometry(1, 1), mats = [];
  const card = (w, h, x, y, z, c, power) => { const m = new MeshBasicMaterial({ color: new Color(c).multiplyScalar(power), side: 2 }); mats.push(m); const p = new Mesh(geo, m); p.scale.set(w, h, 1); p.position.set(x, y, z); p.lookAt(0, 0, 0); room.add(p); };
  const wall = new MeshBasicMaterial({ color: 0x07080a, side: BackSide }), box = new BoxGeometry(14, 14, 14); room.add(new Mesh(box, wall));
  card(3.6, 1.5, -2.6, 4.6, 2.6, "#ffe9d6", 1.9); card(0.7, 5, 5, 1.6, -3.4, "#dcebff", 16); card(0.5, 4, -5, 1, -3.2, "#cfe0ff", 5); card(5, 1.2, 1, -4, 3.5, "#8fa3bb", 0.35);
  // The very first program also wakes the card's compiler, which can take a second: let that happen beside the page too.
  const like = new WebGLRenderTarget(4, 4, { type: HalfFloatType, colorSpace: LinearSRGBColorSpace }); renderer.setRenderTarget(like); await renderer.compileAsync(room, new PerspectiveCamera(90, 1, 0.1, 40)); renderer.setRenderTarget(null); await through(renderer);
  const gen = new PMREMGenerator(renderer); await ahead(renderer, gen, box, like); like.dispose();
  const rt = gen.fromScene(room, 0.012, 0.1, 40);
  gen.dispose(); geo.dispose(); box.dispose(); wall.dispose(); mats.forEach((m) => m.dispose());
  return rt;
}

// The page stays usable while the brain is built: every heavy step is a task of its own, and the graphics card translates
// its programs beside the page instead of in front of it.
const breathe = () => new Promise((ok) => setTimeout(ok));
// Asking the card anything waits for all it was given before. So first wait, without holding the page, until it says it is through.
async function through(renderer) {
  const gl = renderer.getContext(), mark = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0); if (!mark) return;
  gl.flush(); for (const end = performance.now() + 5000; performance.now() < end && !gl.isContextLost() && gl.getSyncParameter(mark, gl.SYNC_STATUS) !== gl.SIGNALED;) await new Promise((ok) => setTimeout(ok, 16));
  gl.deleteSync(mark);
}

export async function makeScene(canvas, { areas, projects, base, signal, backdrop = "#0b0c0e" }) {
  const [model, normal, mask] = await Promise.all([loadMesh(`${base}mind.glb`, signal), loadMap(`${base}mind-normal.webp`, { signal }), loadMap(`${base}mind-mask.webp`, { signal })]);
  // Where each project's own fold lies (lib/fold.js). Without the list the projects hang as they always did.
  const folds = await fetch(`${base}../folds/folds.json`, { signal }).then((r) => (r.ok ? r.json() : null)).catch(() => null);
  if (signal?.aborted) { model.geo.dispose(); normal.dispose(); mask.dispose(); throw new DOMException("Closed", "AbortError"); }
  // Waking the graphics card is a task of its own (the same settings three.js would ask for); without WebGL three.js says so itself.
  const context = canvas.getContext("webgl2", { alpha: true, depth: true, stencil: false, antialias: true, premultipliedAlpha: true, preserveDrawingBuffer: false, powerPreference: "high-performance", failIfMajorPerformanceCaveat: false }) || undefined; await breathe();
  const renderer = new WebGLRenderer({ canvas, context, antialias: true, alpha: false, powerPreference: "high-performance" });
  renderer.outputColorSpace = SRGBColorSpace; renderer.toneMapping = ACESFilmicToneMapping; renderer.toneMappingExposure = 1; renderer.info.autoReset = false;
  renderer.shadowMap.enabled = true; renderer.shadowMap.type = PCFShadowMap; renderer.autoClear = false;
  const scene = new Scene(), within = new Scene(), camera = new PerspectiveCamera(26, 1, 0.5, 20);
  await breathe(); const env = await studio(renderer); await breathe();
  scene.environment = env.texture;

  // ---------- brain ----------
  const map = mapRegions(model, areas), count = model.parcel.length, own = new Uint8Array(count);
  for (let i = 0; i < count; i++) own[i] = map.own[model.parcel[i]];
  model.geo.setAttribute("own", new BufferAttribute(own, 1));
  for (const t of [normal, mask]) { await breathe(); renderer.initTexture(t); } await through(renderer);
  const tissue = makeTissue({ normal, mask, aniso: Math.min(8, renderer.capabilities.getMaxAnisotropy()) });
  const body = new Group(), innerBody = new Group(), brain = new Mesh(model.geo, tissue.mat);
  brain.position.fromArray(model.move); brain.scale.setScalar(model.scale); brain.castShadow = brain.receiveShadow = true; brain.frustumCulled = false;
  body.add(brain); scene.add(body); within.add(innerBody);

  // ---------- light ----------
  const key = new DirectionalLight("#ffe6d2", 1), rim = new DirectionalLight("#dbe9ff", 1), KEY = 0.3, RIM = 5.6;
  key.position.set(-2.4, 3.6, 2.7); rim.position.set(3.1, 1.5, -3.1);
  for (const l of [key, rim]) { l.castShadow = true; l.shadow.mapSize.set(1024, 1024); Object.assign(l.shadow.camera, { left: -1.25, right: 1.25, top: 1.25, bottom: -1.25, near: 2, far: 8 }); l.shadow.bias = -0.0012; l.shadow.normalBias = 0.012; l.shadow.radius = 2.4; scene.add(l); }

  // ---------- areas, projects, strands ----------
  const tints = areas.map((a) => { const c = new Color(a.colour); const top = Math.max(c.r, c.g, c.b, 0.01); return [c.r, c.g, c.b].map((v) => Math.pow(v / top, 1.45)); });
  tints.forEach((t, i) => i < 16 && tissue.u.uTint.value[i].set(...t));
  const slot = new Map(areas.map((a, i) => [a.slug, i]));
  const heavy = Math.max(1, ...projects.map((p) => p.work || 0)), nodes = [], byArea = areas.map(() => []);
  projects.forEach((p) => { const a = slot.get(p.area); if (a !== undefined) byArea[a].push(p); });
  byArea.forEach((list, a) => {
    const r = map.regions[a], dir = V(r.dir), up = Math.abs(dir.y) > 0.9 ? new Vector3(1, 0, 0) : new Vector3(0, 1, 0), s = new Vector3().crossVectors(dir, up).normalize(), t = new Vector3().crossVectors(s, dir);
    list.sort((x, y) => (y.work || 0) - (x.work || 0)).forEach((p, k) => {
      const spread = 0.155 * Math.sqrt(k + 0.4), turn = k * 2.399963 + a, away = 1.07 + 0.1 * ((k * 0.618) % 1);
      // A project hangs over its own fold, the one its picture shows on every page, when that fold lies in its area's part of the brain.
      const f = folds?.[p.fold], home = !!f && map.own[f.parcel] === a;
      const at = home ? V(f.at).normalize().multiplyScalar(away) : dir.clone().addScaledVector(s, Math.cos(turn) * spread * 1.15).addScaledVector(t, Math.sin(turn) * spread).normalize().multiplyScalar(away); at.y = Math.max(-0.6, Math.min(0.86, at.y * 0.9));
      nodes.push({ p, a, at, home, root: home ? V(f.at) : V(r.parcels[k % Math.min(3, r.parcels.length)] || r.center), size: 0.5 + 0.5 * Math.sqrt((p.work || 0) / heavy) });
    });
  });
  const HAIRS = 3, outer = makeFibres(nodes.flatMap((n) => Array.from({ length: HAIRS }, (_, h) => {
    // each area's strands leave together as one bundle, then part, each to its own project
    const r = map.regions[n.a], out = V(r.dir), k = nodes.indexOf(n) + h * 7.3, sway = new Vector3(Math.sin(k * 1.9), Math.cos(k * 2.7), Math.sin(k * 3.3)).multiplyScalar(0.085);
    const root = n.home ? n.root.clone() : V(r.parcels[(h * 2 + nodes.indexOf(n)) % Math.min(5, r.parcels.length)] || r.center), trunk = V(r.center).addScaledVector(out, 0.36).lerp(n.root.clone().addScaledVector(out, 0.3), 0.3), end = n.at.clone().lerp(trunk, 0.36).add(sway);
    return { path: [root.multiplyScalar(0.95), trunk, end, n.at], bezier: true, colour: tints[n.a], width: h ? 0.0015 : 0.0024 };
  })), { rest: 0.16, gain: 1 });
  body.add(outer.mesh);
  // Inside: several strands from each area down to the core, and one between areas that touch.
  const inward = [], span = []; const strands = [];
  map.regions.forEach((r, a) => { inward[a] = []; r.parcels.slice(0, 7).forEach((c, k) => { const s = V(c).multiplyScalar(0.86), mid = s.clone().lerp(CORE, 0.5).add(new Vector3(Math.sin(k * 2.4 + a), Math.cos(k * 1.7), Math.sin(k * 3.1 + a * 2)).multiplyScalar(0.07)); inward[a].push(strands.length); strands.push({ path: [s, mid, CORE.clone().addScaledVector(s, 0.06)], colour: tints[a], width: 0.022 }); }); });
  map.regions.forEach((r, a) => map.regions.forEach((q, b) => { if (b <= a) return; const p1 = V(r.center).multiplyScalar(0.88), p2 = V(q.center).multiplyScalar(0.88); if (p1.distanceTo(p2) > 0.95) return; span.push([a, b, strands.length]); strands.push({ path: [p1, p1.clone().add(p2).multiplyScalar(0.36), p2], colour: tints[a].map((v, k) => (v + tints[b][k]) / 2), width: 0.018 }); }));
  const inner = makeFibres(strands, { rest: 0.2, gain: 1, inside: true, points: 20, flash: 5 }); innerBody.add(inner.mesh);

  const dot = (list, vert, frag, uniforms, test) => {
    const g = new BufferGeometry(); g.setAttribute("position", new BufferAttribute(new Float32Array(list.flatMap((n) => n.at.toArray())), 3));
    g.setAttribute("tint", new BufferAttribute(new Float32Array(list.flatMap((n) => n.tint)), 3)); g.setAttribute("look", new BufferAttribute(new Float32Array(list.flatMap((n) => [n.size, n.lit ?? 1])), 2));
    const m = new ShaderMaterial({ vertexShader: vert, fragmentShader: frag, uniforms, transparent: true, depthWrite: false, depthTest: test, blending: AdditiveBlending }), o = new Points(g, m); o.frustumCulled = false; o.renderOrder = 4; return o;
  };
  // the glow each area gives off inside the tissue, and the core all light gathers in
  const cores = dot([...map.regions.map((r, a) => ({ at: V(r.center).multiplyScalar(0.7), tint: tints[a], size: r.size })), { at: CORE.clone(), tint: [1, 0.66, 0.4], size: 0.6 }],
    `attribute vec3 tint; attribute vec2 look; uniform float uPx; varying vec3 vT; void main(){ vec4 mv = modelViewMatrix * vec4(position, 1.); float z = (modelMatrix * vec4(position, 1.)).z; vT = tint * look.y * mix(.12, 1., smoothstep(-.6, .4, z)); gl_Position = projectionMatrix * mv; gl_PointSize = min(uPx * look.x * 1. / -mv.z, 500.); }`,
    `varying vec3 vT; void main(){ vec2 p = gl_PointCoord * 2. - 1.; float d = dot(p, p); gl_FragColor = vec4(vT * max(exp(-d * 3.2) - .041, 0.), 1.); }`, { uPx: { value: 1 } }, false);
  Object.assign(cores.material, { blending: CustomBlending, blendEquation: MaxEquation, blendSrc: OneFactor, blendDst: OneFactor }); cores.renderOrder = 1; // two colours meeting stay two colours; they do not add up to white
  innerBody.add(cores);
  // projects: small beads of wet glass with a light in them
  const beads = dot(nodes.map((n) => ({ at: n.at, tint: tints[n.a], size: n.size })),
    `attribute vec3 tint; attribute vec2 look; uniform float uPx; varying vec3 vT; varying float vL; void main(){ vec4 mv = modelViewMatrix * vec4(position, 1.); vT = tint; vL = look.y; gl_Position = projectionMatrix * mv; gl_PointSize = max(uPx * .05 * look.x / -mv.z, 5.); }`,
    `varying vec3 vT; varying float vL; uniform float uPower, uDay; void main(){ vec2 p = gl_PointCoord * 2. - 1.; float d = length(p); float ball = smoothstep(.56, .5, d), z = sqrt(max(0., 1. - d * d * 3.7)); vec3 n = vec3(p.x * 1.92, -p.y * 1.92, z);
      float rim = pow(1. - z, 2.) * max(dot(n, normalize(vec3(.8, .4, .1))), 0.), spec = pow(max(dot(n, normalize(vec3(-.45, .7, .6))), 0.), 40.);
      vec3 c = ball * (vT * (.10 + .5 * z * z * z) * vL + vec3(.9, .95, 1.) * rim * .8 + spec * .5) + vT * exp(-d * d * 5.5) * .22 * vL; c *= uPower; gl_FragColor = uDay > .5 ? vec4(vT * (.16 + .3 * z) + vec3(1.) * spec * .7, ball) : vec4(c * smoothstep(1., .8, d), 1.);
      #include <colorspace_fragment>
    }`, { uPx: { value: 1 }, uPower: { value: 1 }, uDay: { value: 0 } }, true);
  body.add(beads);

  // ---------- room ----------
  const quad = new BufferGeometry(); quad.setAttribute("position", new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3));
  const back = new Mesh(quad, new ShaderMaterial({ depthTest: false, depthWrite: false, uniforms: { uEdge: { value: new Color(backdrop) }, uAspect: { value: 1 }, uPower: { value: 1 }, uInner: { value: null }, uFloor: { value: 0.2 }, uDay: { value: 0 } },
    vertexShader: "varying vec2 vP; void main(){ vP = position.xy; gl_Position = vec4(position.xy, 1., 1.); }",
    fragmentShader: `varying vec2 vP; uniform vec3 uEdge; uniform float uAspect, uPower, uFloor, uDay; uniform sampler2D uInner;
      float grain(vec2 p){ return fract(52.9829189 * fract(dot(p, vec2(.06711056, .00583715)))); }
      void main(){ vec2 p = vP * vec2(uAspect, 1.);
        float wall = exp(-dot((p - vec2(.42, .18)) * vec2(.8, 1.), (p - vec2(.42, .18)) * vec2(.8, 1.)) * 1.5);
        vec3 c = uEdge + vec3(.020, .024, .031) * wall * uPower;
        // light the brain gives to the air around it
        c += texture2D(uInner, vP * .5 + .5).rgb * .05;
        vec2 f = (p - vec2(0., -.86)) * vec2(.95, 4.6); float pool = exp(-dot(f, f) * .9);
        c += vec3(.034, .033, .034) * pool * uPower; vec2 q = (p - vec2(.02, -.845)) * vec2(2.1, 13.); c *= 1. - .78 * exp(-dot(q, q));
        // By day: the same bright wall as every page, and the soft shadow the brain throws under itself.
        if (uDay > .5) { vec2 s = (p - vec2(.03, -.80)) * vec2(1.35, 7.); c = uEdge * (1. + .07 * wall) * (1. - .34 * exp(-dot(s, s))); }
        c = mix(uEdge, c, smoothstep(1., .72, max(abs(vP.x), abs(vP.y))));
        gl_FragColor = vec4(c, 1.);
        #include <colorspace_fragment>
        gl_FragColor.rgb += (grain(gl_FragCoord.xy) - .5) / 255.; }` }));
  back.frustumCulled = false; back.renderOrder = -10; scene.add(back);
  const lightRT = new WebGLRenderTarget(4, 4, { type: HalfFloatType, minFilter: LinearFilter, magFilter: LinearFilter, depthBuffer: false });
  tissue.u.uInner.value = lightRT.texture; back.material.uniforms.uInner.value = lightRT.texture;

  // ---------- state ----------
  const now = { ...LOOK.idle }, lit = new Float32Array(16).fill(1), kick = new Float32Array(16), voice = tissue.u.uVoice.value, regionOn = areas.map(() => 1);
  let state = "idle", focused = -1, yaw = HOME.yaw, pitch = HOME.pitch, toYaw = yaw, toPitch = pitch, spinY = 0, spinX = 0, held = false, clock = 0, gather = 0, feed = 0, turn = 0, tick = 0, step = 0, W = 1, H = 1, px = 1, dist = 5, voiceNow = 0, loudest = 0.08, still = false, day = false, size = [0, 0];
  const setLook = (o, i, v) => { const a = o.geometry.attributes.look; if (a && Math.abs(a.array[i * 2 + 1] - v) > 0.002) { a.array[i * 2 + 1] = v; a.needsUpdate = true; } };
  const nodeOf = new Map(nodes.map((n, i) => [n.p.slug, i]));

  function toCore(a, strong = 1) { for (const id of inward[a] || []) inner.pulse(id, { seconds: 0.55 + Math.random() * 0.25, then: () => { gather = Math.min(1.6, gather + 0.05 * strong); } }); }
  function fire(slug) {
    const n = nodeOf.get(slug), a = n !== undefined ? nodes[n].a : slot.get(slug); if (a === undefined) return false;
    if (still) { kick[a] = 0; return true; }
    if (n !== undefined) outer.pulse(n * HAIRS + ((Math.random() * HAIRS) | 0), { dir: -1, seconds: 0.8, then: () => { kick[a] = 1; toCore(a, 2); } }); else { kick[a] = 1; toCore(a, 2); }
    return true;
  }
  function focus(slug) {
    const n = slug == null ? undefined : nodeOf.get(slug), a = slug == null ? undefined : n !== undefined ? nodes[n].a : slot.get(slug);
    focused = a ?? -1; spinX = spinY = 0;
    if (a === undefined) { toPitch = HOME.pitch; toYaw = yaw + near(HOME.yaw - yaw); return slug == null; }
    const d = n !== undefined ? nodes[n].at.clone().normalize() : V(map.regions[a].dir);
    toYaw = yaw + near(-Math.atan2(d.x, d.z) - yaw + 0.22); toPitch = Math.max(0.02, Math.min(0.75, Math.asin(d.y) * 0.8)); return true; // never from below: nothing to see there
  }
  const near = (a) => Math.atan2(Math.sin(a), Math.cos(a));

  function update(dt, level) {
    clock += dt; const L = LOOK[state], quick = state === "listening" ? 5 : 3.2;
    for (const k in now) now[k] += (L[k] - now[k]) * (still ? 1 : ease(dt, k === "speak" ? 7 : quick));
    // voice: the newest moment sits at the stem and every older one has climbed further
    loudest = Math.max(loudest * Math.exp(-dt * 0.25), level, 0.08); // a quiet voice moves it as much as a loud one
    voiceNow += ((state === "speaking" ? level / loudest : 0) - voiceNow) * (still ? 1 : ease(dt, 22)); turn += dt * 34;
    while (turn >= 1) { turn -= 1; for (let i = VOICE - 1; i > 0; i--) voice[i] = voice[i - 1] * 0.985; voice[0] = voiceNow; }
    if (state === "thinking" && !still) {
      feed += dt; while (feed > 0.045) { feed -= 0.045; const a = tick++ % areas.length, mine = byArea[a]; if (nodes.length && mine.length) { const n = nodeOf.get(mine[(Math.random() * mine.length) | 0].slug); outer.pulse(n * HAIRS + ((Math.random() * HAIRS) | 0), { dir: -1, seconds: 0.75, then: () => { kick[a] = Math.max(kick[a], 0.1); toCore(a, 0.6); } }); } else toCore(a, 0.6); }
      gather = Math.min(1.5, gather + dt * 0.12);
    } else gather += (0 - gather) * ease(dt, 2.2);
    outer.step(dt); inner.step(dt);
    const breath = still ? 0 : Math.sin(clock * 1.25) , talk = voiceNow * now.speak;
    const U = tissue.u;
    for (let a = 0; a < areas.length && a < 16; a++) {
      const want = focused < 0 ? 1 : focused === a ? 1.9 : 0.28; lit[a] += (want - lit[a]) * (still ? 1 : ease(dt, 4)); kick[a] *= still ? 0 : Math.exp(-dt * 2.1);
      const g = now.glow * lit[a] * regionOn[a] * (1 + 0.07 * breath) + kick[a] * 0.9 + talk * 0.22; U.uLit.value[a] = g * 0.055 + kick[a] * 0.35 + (lit[a] > 1 ? (lit[a] - 1) * 0.05 : 0);
      setLook(cores, a, g * 2);
    }
    setLook(cores, areas.length, now.core * 0.32 + gather * 0.6 + talk * 0.7);
    U.uSpeak.value = now.speak; U.uAlive.value = now.alive; U.uInside.value = 1; U.uSee.value = now.see;
    outer.mat.uniforms.uRest.value = now.strands; inner.mat.uniforms.uRest.value = now.strands * now.strands * 1.6 + gather * 0.1; beads.material.uniforms.uPower.value = 0.35 + 0.65 * Math.min(1.3, now.glow * 2.4);
    // By day the lamp stands in front and the room itself gives light, so it never goes dark, not even while it thinks.
    if (day) { const k = 0.55 + 0.45 * Math.min(1, now.key); key.intensity = 2.1 * k; rim.intensity = 2.6 * now.rim; tissue.mat.envMapIntensity = 1.5 * k; U.uInside.value = 0.7; }
    else { key.intensity = KEY * now.key; rim.intensity = RIM * now.rim; tissue.mat.envMapIntensity = 0.14 + 0.62 * now.key; } back.material.uniforms.uPower.value = now.room;
    // turning
    if (!held) {
      if (Math.abs(spinY) + Math.abs(spinX) > 0.01) { toYaw += spinY * dt; toPitch = Math.max(-0.7, Math.min(1.25, toPitch + spinX * dt)); const f = Math.exp(-dt * 3.4); spinY *= f; spinX *= f; }
    }
    const e = still ? 1 : ease(dt, held ? 22 : 5.2); yaw += (toYaw - yaw) * e; pitch += (toPitch - pitch) * e;
    const grow = 1 + 0.0045 * breath + talk * 0.016;
    const q = new Quaternion().setFromEuler(new Euler(pitch + now.lean + 0.006 * breath, 0, 0)).multiply(new Quaternion().setFromEuler(new Euler(0, yaw, 0)));
    for (const g of [body, innerBody]) { g.quaternion.copy(q); g.scale.setScalar(grow); g.position.set(0, 0.04 + 0.006 * breath, now.near); g.updateMatrixWorld(); }
    return Math.abs(toYaw - yaw) + Math.abs(toPitch - pitch) > 0.0008 || outer.busy() || inner.busy();
  }
  const vk = new Vector3(), vr = new Vector3();
  // Everything the first picture needs, ready before it is asked for.
  async function warm() {
    renderer.setRenderTarget(lightRT); await renderer.compileAsync(within, camera);
    renderer.setRenderTarget(null); await renderer.compileAsync(scene, camera); await through(renderer);
  }
  function render() {
    vk.copy(key.position).normalize().transformDirection(camera.matrixWorldInverse); vr.copy(rim.position).normalize().transformDirection(camera.matrixWorldInverse);
    const U = tissue.u; U.uKeyDir.value.copy(vk); U.uRimDir.value.copy(vr);
    U.uKeyCol.value.set(key.color.r, key.color.g, key.color.b).multiplyScalar(key.intensity); U.uRimCol.value.set(rim.color.r, rim.color.g, rim.color.b).multiplyScalar(rim.intensity);
    renderer.info.reset();
    renderer.setRenderTarget(lightRT); renderer.setClearColor(0x000000, 1); renderer.clear(); renderer.render(within, camera);
    renderer.setRenderTarget(null); renderer.clear(); renderer.render(scene, camera);
  }
  function quality(n) {
    step = Math.max(0, Math.min(STEPS.length - 1, n)); const q = STEPS[step];
    key.castShadow = rim.castShadow = q.shadow; tissue.mat.clearcoat = q.plain ? 0 : 1; tissue.mat.needsUpdate = true; resize(size[0], size[1]);
  }
  function resize(w, h) {
    size = [w, h]; if (!w || !h) return; const q = STEPS[step]; W = w; H = h; px = Math.min(devicePixelRatio || 1, q.dpr) * (q.dpr < 1 ? q.dpr / Math.min(1, devicePixelRatio || 1) : 1);
    renderer.setPixelRatio(px); renderer.setSize(w, h, false); camera.aspect = w / h;
    // whole object plus its projects must fit, on a phone as on a desk
    const half = Math.tan((camera.fov * Math.PI) / 360); dist = Math.max(1.06 / half, 1.22 / (half * camera.aspect)); camera.position.set(0, 0.18, dist); camera.lookAt(0, 0.03, 0); camera.updateProjectionMatrix(); camera.updateMatrixWorld();
    const bw = Math.round(w * px), bh = Math.round(h * px); lightRT.setSize(Math.max(2, Math.round(bw * q.inner)), Math.max(2, Math.round(bh * q.inner)));
    tissue.u.uScreen.value = [bw, bh]; back.material.uniforms.uAspect.value = w / h;
    outer.mat.uniforms.uPixel.value = (1.3 * half) / bh * 2; beads.material.uniforms.uPx.value = bh / (2 * half); cores.material.uniforms.uPx.value = (bh * q.inner) / (2 * half);
  }
  const tmp = new Vector3();
  // It faces you from the start, so whoever asks where a fold is before the first picture gets the right answer.
  body.quaternion.setFromEuler(new Euler(pitch, 0, 0)).multiply(new Quaternion().setFromEuler(new Euler(0, yaw, 0))); body.updateMatrixWorld(true);
  const project = (v) => { tmp.copy(v).applyMatrix4(body.matrixWorld); const z = tmp.z; tmp.project(camera); return { x: (tmp.x * 0.5 + 0.5) * W, y: (0.5 - tmp.y * 0.5) * H, z }; };
  const seats = map.regions.map((r) => V(r.dir).multiplyScalar(Math.hypot(...r.center) * 1.0)), gyri = map.parcels.filter((p) => p.own >= 0).map((p) => ({ v: V(p.c), own: p.own }));

  return {
    renderer, map, nodes, areas, update, render, warm, resize, quality, fire, focus,
    // The project whose job stands on Home: the bead over its fold is larger and bright, the others as they were.
    lead(slug) { const a = beads.geometry.attributes.look, k = slug == null ? -1 : nodeOf.get(slug) ?? -1; if (!a) return; nodes.forEach((n, i) => { a.array[i * 2] = n.size * (i === k ? 2.1 : 1); a.array[i * 2 + 1] = i === k ? 2.6 : 1; }); a.needsUpdate = true; },
    day(on, wall) { day = on; back.material.uniforms.uDay.value = on ? 1 : 0; back.material.uniforms.uEdge.value.set(wall); outer.day(on); beads.material.uniforms.uDay.value = on ? 1 : 0; beads.material.blending = on ? NormalBlending : AdditiveBlending; },
    get size() { return [W, H]; }, get step() { return step; }, steps: STEPS.length, get state() { return state; }, get focused() { return focused; },
    set(s) { state = LOOK[s] ? s : "idle"; if (state !== "thinking") feed = 0; },
    still(on) { still = on; if (on) { outer.clear(); inner.clear(); kick.fill(0); gather = 0; spinX = spinY = 0; } },
    grab(on) { held = on; if (on) { spinX = spinY = 0; toYaw = yaw; toPitch = pitch; } },
    drag(dx, dy) { const k = 3.4 / Math.min(W, H); toYaw += dx * k; toPitch = Math.max(-0.7, Math.min(1.25, toPitch + dy * k)); },
    fling(vx, vy) { if (still) return; const k = 3.4 / Math.min(W, H); spinY = Math.max(-5, Math.min(5, vx * k)); spinX = Math.max(-3, Math.min(3, vy * k)); },
    view(y, p) { toYaw = yaw = y; toPitch = pitch = p; }, get pose() { return [yaw, pitch]; },
    // The middle of what you can see of an area: the fold nearest to it that faces you. Null when all of it is round the back.
    face(a) {
      const seen = gyri.filter((g) => g.own === a).map((g) => project(g.v)).filter((s) => s.z > 0.05); if (!seen.length) return null;
      const mx = seen.reduce((t, s) => t + s.x, 0) / seen.length, my = seen.reduce((t, s) => t + s.y, 0) / seen.length;
      return seen.reduce((b, s) => (Math.hypot(s.x - mx, s.y - my) < Math.hypot(b.x - mx, b.y - my) ? s : b));
    },
    seat: (a) => project(seats[a]), spot: (n) => project(nodes[n].at),
    // what is under the pointer: the nearest bead, or the gyrus that faces you there
    pick(x, y) {
      let best = null, d = 16; nodes.forEach((n, i) => { const s = project(n.at), e = Math.hypot(s.x - x, s.y - y); if (e < d && (s.z > 0 || Math.hypot(s.x - W / 2, s.y - H / 2) > H * 0.34)) { d = e; best = { type: "project", i, slug: n.p.slug }; } });
      if (best) return best;
      let top = -1e9; const reach = (0.17 / dist) * H * 2.1; for (const g of gyri) { const s = project(g.v), e = Math.hypot(s.x - x, s.y - y); if (e > reach) continue; const score = s.z * 1.6 - e / reach; if (score > top) { top = score; best = { type: "area", i: g.own, slug: areas[g.own].slug }; } }
      return best;
    },
    gl: () => renderer.info,
    dispose() {
      outer.dispose(); inner.dispose(); for (const o of [cores, beads]) { o.geometry.dispose(); o.material.dispose(); }
      quad.dispose(); back.material.dispose(); lightRT.dispose(); env.dispose(); model.geo.dispose(); tissue.mat.dispose(); normal.dispose(); mask.dispose(); key.dispose(); rim.dispose();
      scene.clear(); within.clear(); renderer.dispose(); renderer.forceContextLoss();
    },
  };
}
