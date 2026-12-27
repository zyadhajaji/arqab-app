// Living tissue: three's physical material (light, shadow, wet film) with three things added in the shader:
// flesh made from the baked masks, light that wraps through it, and light that comes from inside.
import { MeshPhysicalMaterial, ObjectSpaceNormalMap, Vector3 } from "../../vendor/three.module.js";

export const VOICE = 32; // how many past moments of the voice are still travelling through the brain

export function makeTissue({ normal, mask, aniso }) {
  const u = {
    uMask: { value: mask }, uInner: { value: null }, uScreen: { value: [1, 1] }, uLit: { value: new Float32Array(16) }, uTint: { value: Array.from({ length: 16 }, () => new Vector3()) },
    uVoice: { value: new Float32Array(VOICE) }, uSpeak: { value: 0 }, uKeyDir: { value: new Vector3(0, 1, 0) }, uRimDir: { value: new Vector3(0, 0, -1) }, uKeyCol: { value: new Vector3() }, uRimCol: { value: new Vector3() },
    uInside: { value: 1 }, uSee: { value: 0 }, uAlive: { value: 1 },
  };
  const mat = new MeshPhysicalMaterial({ color: 0xffffff, roughness: 0.46, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.16, ior: 1.4, normalMap: normal, normalMapType: ObjectSpaceNormalMap, envMapIntensity: 1 });
  mat.onBeforeCompile = (s) => {
    Object.assign(s.uniforms, u);
    s.vertexShader = s.vertexShader
      .replace("#include <common>", `#include <common>
attribute vec4 parcel; attribute float own;
uniform float uLit[16]; uniform vec3 uTint[16];
varying vec3 vLit, vHue; varying vec3 vSeat; varying float vDeep;`)
      .replace("#include <begin_vertex>", `#include <begin_vertex>
int who = int(own + .5); vHue = who < 16 ? uTint[who] : vec3(0.); vLit = who < 16 ? vHue * uLit[who] : vec3(0.);
vDeep = parcel.y; vSeat = (modelMatrix * vec4(position, 1.)).xyz;`);
    s.fragmentShader = s.fragmentShader
      .replace("#include <common>", `#include <common>
uniform sampler2D uMask, uInner; uniform vec2 uScreen; uniform float uVoice[${VOICE}]; uniform float uSpeak, uInside, uAlive, uSee;
uniform vec3 uKeyDir, uRimDir, uKeyCol, uRimCol;
varying vec3 vLit, vHue; varying vec3 vSeat; varying float vDeep;
float mottle(vec3 p) { return sin(p.x * 7.1 + sin(p.y * 9.3)) * sin(p.y * 8.3 + sin(p.z * 6.1)) * sin(p.z * 7.7 + sin(p.x * 8.9)); }`)
      .replace("#include <map_fragment>", `
vec3 mask = texture2D(uMask, vNormalMapUv).rgb; float ao = mask.r, artery = mask.g, vein = mask.b, blood = max(artery, vein);
vec3 flesh = mix(vec3(.50, .305, .265), vec3(.67, .485, .42), smoothstep(.45, 1., ao));
flesh *= 1. + .10 * mottle(vSeat * 1.7) + .05 * mottle(vSeat * 6.);
flesh = mix(flesh, vec3(.30, .085, .07), smoothstep(.75, .05, ao) * .8);
flesh = mix(flesh, vec3(.40, .062, .05), artery * .62); flesh = mix(flesh, vec3(.21, .065, .085), vein * .62);
flesh = mix(vec3(dot(flesh, vec3(.3, .5, .2))) * vec3(.9, .95, 1.), flesh, uAlive);
diffuseColor.rgb = flesh;`)
      .replace("#include <roughnessmap_fragment>", "float roughnessFactor = roughness + .1 * mottle(vSeat * 11.) - blood * .12;")
      .replace("#include <clearcoat_normal_fragment_begin>", "vec3 clearcoatNormal = normalize(mix(nonPerturbedNormal, normal, .82));")
      .replace("#include <lights_physical_fragment>", `#include <lights_physical_fragment>
{
  vec3 V = normalize(vViewPosition); float nv = saturate(dot(normal, V));
  // light from within comes up between the folds and fades with distance from them; a little passes straight through
  float open = 1. - smoothstep(.04, .92, ao), thru = (.07 + .2 * nv * nv * nv) * (1. - .6 * blood) + open * open * .85 + open * .12;
  vec2 at = gl_FragCoord.xy / uScreen + normal.xy * vec2(.022, .03);
  vec3 within = texture2D(uInner, at).rgb; within /= 1. + .55 * max(within.r, max(within.g, within.b)); // bright, but never washed out to white
  vec3 mine = vHue * max(within.r, max(within.g, within.b)); // light keeps the colour of the area it comes up in
  float far = length(vSeat - vec3(0., -.62, 0.)) * 22.; int i = int(clamp(far, 0., ${VOICE - 2}.));
  float said = mix(uVoice[i], uVoice[i + 1], fract(far)); said = (smoothstep(.2, .8, said) + .3 * exp(-far * .16)) * uSpeak; // plus an ember at the stem that stays lit through a pause
  vec3 warm = vec3(1., .84, .76);
  totalEmissiveRadiance += (vLit + mix(within, mine, step(.01, dot(vHue, vHue)) * .82) * uInside) * thru * warm;
  // the voice: each moment of it is a band of light that leaves the stem and climbs through the folds
  totalEmissiveRadiance += vec3(1., .46, .13) * 1.3 * said * (.2 * nv * nv + open * open * 1.6 + open * .5);
  // thinking: the room goes dark and you can see the light inside
  totalEmissiveRadiance += within * uSee * (.25 + .75 * nv * nv) * (1. - .7 * blood) * (.4 + .6 * ao);
}`)
      .replace("#include <lights_fragment_end>", `#include <lights_fragment_end>
{
  // soft tissue: light bleeds past the edge of shadow, red furthest
  float k = dot(normal, uKeyDir), r = dot(normal, uRimDir); vec3 w = vec3(.72, .32, .22);
  vec3 kw = max((vec3(k) + w) / (1. + w), 0.) - max(k, 0.), rw = max((vec3(r) + w) / (1. + w), 0.) - max(r, 0.);
  reflectedLight.directDiffuse += material.diffuseColor * (kw * uKeyCol + rw * uRimCol) * pow(vec3(max(ao, .02)), vec3(1.2, 1.8, 1.95)) * RECIPROCAL_PI;
  float edge = 1. - saturate(dot(normal, geometryViewDir)); reflectedLight.directSpecular += uRimCol * edge * edge * edge * smoothstep(-.1, .7, r) * ao * ao * .11;
}`)
      .replace("#include <aomap_fragment>", `
vec3 shade = pow(vec3(max(ao, .02)), vec3(1.2, 1.7, 1.85)); // folds go dark red, never grey
reflectedLight.indirectDiffuse *= shade * .5; reflectedLight.indirectSpecular *= ao; clearcoatSpecularIndirect *= ao * ao;
reflectedLight.directDiffuse *= mix(shade, vec3(1.), .35); clearcoatSpecularDirect *= smoothstep(.1, .7, ao);`);
  };
  normal.anisotropy = mask.anisotropy = aniso;
  return { mat, u };
}
