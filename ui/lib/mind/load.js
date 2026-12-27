// Reads our own quantised GLB (one mesh, no textures) and its two maps. Nothing is fetched twice.
import { BufferAttribute, BufferGeometry, ClampToEdgeWrapping, InterleavedBuffer, InterleavedBufferAttribute, LinearFilter, LinearMipmapLinearFilter, NoColorSpace, Texture } from "../../vendor/three.module.js";

const TYPES = { 5120: Int8Array, 5121: Uint8Array, 5123: Uint16Array, 5125: Uint32Array };
const SIZE = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4 };

export async function loadMesh(url, signal) {
  const res = await fetch(url, { signal });
  if (!res.ok) throw new Error(`The brain model did not load (${res.status}).`);
  const buf = await res.arrayBuffer(), head = new DataView(buf);
  if (head.getUint32(0, true) !== 0x46546c67) throw new Error("The brain model is not a GLB file.");
  const jsonLen = head.getUint32(12, true), json = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 20, jsonLen))), bin = 28 + jsonLen;
  const prim = json.meshes[0].primitives[0], node = json.nodes[0], scale = node.scale[0], move = node.translation;
  const view = (i) => {
    const a = json.accessors[i], v = json.bufferViews[a.bufferView], T = TYPES[a.componentType], n = SIZE[a.type];
    const step = (v.byteStride || n * T.BYTES_PER_ELEMENT) / T.BYTES_PER_ELEMENT;
    return { a, n, step, data: new T(buf, bin + v.byteOffset, (v.byteLength / T.BYTES_PER_ELEMENT) | 0) };
  };
  const geo = new BufferGeometry();
  for (const [from, to] of [["POSITION", "position"], ["NORMAL", "normal"], ["TEXCOORD_0", "uv"], ["_PARCEL", "parcel"]]) {
    const v = view(prim.attributes[from]);
    geo.setAttribute(to, new InterleavedBufferAttribute(new InterleavedBuffer(v.data, v.step), v.n, 0, true));
  }
  const ix = view(prim.indices);
  geo.setIndex(new BufferAttribute(ix.data, 1));
  // Plain copies in real units, for laying the regions out.
  const p = view(prim.attributes.POSITION), c = view(prim.attributes._PARCEL), count = p.a.count;
  const pos = new Float32Array(count * 3), parcel = new Uint8Array(count);
  for (let i = 0; i < count; i++) {
    for (let k = 0; k < 3; k++) pos[i * 3 + k] = (p.data[i * p.step + k] / 65535) * scale + move[k];
    parcel[i] = c.data[i * c.step];
  }
  return { geo, scale, move, pos, parcel, index: ix.data };
}

export async function loadMap(url, { signal, aniso = 4 } = {}) {
  const res = await fetch(url, { signal });
  if (!res.ok) throw new Error(`A brain map did not load (${res.status}).`);
  const bmp = await createImageBitmap(await res.blob(), { colorSpaceConversion: "none", premultiplyAlpha: "none" });
  const t = new Texture(bmp);
  t.flipY = false; t.colorSpace = NoColorSpace; t.wrapS = t.wrapT = ClampToEdgeWrapping;
  t.minFilter = LinearMipmapLinearFilter; t.magFilter = LinearFilter; t.anisotropy = aniso; t.needsUpdate = true;
  t.addEventListener("dispose", () => bmp.close());
  return t;
}
