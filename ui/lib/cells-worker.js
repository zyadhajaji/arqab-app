import { bake } from "./cells-bake.js";
onmessage = async ({ data: { job } }) => {
  const r = bake(job), pic = (px, w, h) => createImageBitmap(new ImageData(px, w, h));
  const base = await pic(r.base, r.W, r.H), frames = await Promise.all(r.frames.map((f) => pic(f, r.fw, r.fh)));
  postMessage({ W: r.W, H: r.H, fx: r.fx, fy: r.fy, fw: r.fw * r.k2, fh: r.fh * r.k2, base, frames }, [base, ...frames]);
};
