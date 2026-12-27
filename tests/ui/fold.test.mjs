// Every project has its own fold: the same piece of the brain on every page, in the colour of its area. Everything here is invented.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
globalThis.document ??= Object.assign(new EventTarget(), { documentElement: { dataset: {} } });
globalThis.location ??= { hash: "" };
document.getElementById ??= () => ({ addEventListener() {} }); globalThis.addEventListener ??= () => {};
const { store } = await import("../../ui/lib/api.js");
const { fold, foldName, foldOf, foldSrc, lightFold, projectIn, FOLDS, OUTLINES, RELIEFS } = await import("../../ui/lib/fold.js");
const dir = new URL("../../ui/assets/folds/", import.meta.url);

test("a project keeps its fold on every page, lit or at rest, large or small", () => {
  store.tree = [{ id: "clients" }, { id: "products" }];
  store.projects = [{ slug: "crumbledesk", category: "products", fold: 7 }, { slug: "tandemoose", category: "clients", fold: 21 }, { slug: "new-one", category: "clients" }];
  const pics = [fold("crumbledesk"), fold("crumbledesk", { lit: true }), fold("crumbledesk", { big: true }), fold(store.projects[0], { cls: "gy-s" })];
  for (const html of pics) assert.match(html, /folds\/07-violet-(quiet|lit|big)-night\.webp.*folds\/07-violet-\1-day\.webp/, html);
  assert.deepEqual(foldOf("tandemoose"), { n: 21, colour: "teal" });
  assert.notEqual(foldOf("crumbledesk").n, foldOf("tandemoose").n);
  // Another list of projects, another order, an agent at work: the fold is the project's, not the row's.
  store.projects.reverse();
  assert.equal(foldOf("crumbledesk").n, 7);
  // A project the server has not given a fold yet, or that is unknown, shows none: never somebody else's.
  assert.equal(fold("new-one"), ""); assert.equal(fold("nobody"), ""); assert.equal(fold(null), "");
});

test("it wakes and rests as the same fold, and its area gives the colour", () => {
  store.projects = [{ slug: "crumbledesk", category: "products/shop", fold: 7 }];
  const el = { dataset: { lit: "0" }, classList: { contains: () => false }, style: { cssText: /style="([^"]+)"/.exec(fold("crumbledesk"))[1] } };
  lightFold(el, true); assert.equal(el.dataset.lit, "1"); assert.match(el.style.cssText, /07-violet-lit-night.*07-violet-lit-day/); assert.doesNotMatch(el.style.cssText, /quiet/);
  lightFold(el, false); assert.match(el.style.cssText, /07-violet-quiet-night.*07-violet-quiet-day/);
  store.projects[0].category = "clients";
  assert.match(fold("crumbledesk"), /07-teal-quiet-night/, "moved to another area: same fold, the new colour");
});

test("every fold is baked in every colour, state and theme, and is small", () => {
  const where = JSON.parse(readFileSync(new URL("folds.json", dir)));
  assert.equal(where.length, FOLDS);
  for (let n = 0; n < FOLDS; n++) for (const colour of ["blue", "green", "ochre", "violet", "teal", "pink", "graphite"]) for (const kind of ["quiet", "lit", "big"]) for (const theme of ["night", "day"]) {
    const f = new URL(foldSrc({ n, colour }, kind, theme).replace("/assets/folds/", ""), dir);
    assert.ok(existsSync(f), `${f} is missing`);
    assert.ok(readFileSync(f).length <= (kind === "big" ? 18 : 7) * 1024, `${f} is too heavy`);
  }
});

test("a fold can be named: 8 outlines times 5 reliefs, no pair twice, and its name stands beside it", () => {
  const where = JSON.parse(readFileSync(new URL("folds.json", dir)));
  assert.equal(OUTLINES.length * RELIEFS.length, FOLDS);
  for (const f of where) { assert.equal(f.outline, OUTLINES[f.n % 8]); assert.equal(f.relief, RELIEFS[f.n % 5]); }
  assert.equal(new Set(where.map((f) => `${f.outline}/${f.relief}`)).size, FOLDS, "no two folds share outline and relief");
  store.projects = [{ slug: "crumbledesk", name: "Crumble <desk>", category: "products", fold: 7 }, { slug: "new-one", name: "New", category: "clients" }];
  const beside = foldName("crumbledesk", { lit: true, cls: "gy-s" });
  assert.match(beside, /^<span class="gy-who"><i class="gy gy-s" data-lit="1".*<\/i><span>Crumble &lt;desk&gt;<\/span><\/span>$/);
  assert.match(foldName(store.projects[0], { col: true, link: true }), /class="gy-who col".*<a href="#\/p\/crumbledesk">Crumble &lt;desk&gt;<\/a>/);
  assert.equal(foldName("new-one"), "", "no fold yet: the page says the name its own way");
  // A line of a plan names its project by its word; ordinary words never count.
  store.projects = [{ slug: "tandemoose", name: "Tandemoose (tandemoose.example)", category: "clients", fold: 3 }, { slug: "site", name: "Studio site", category: "internal", fold: 4 }];
  assert.equal(projectIn("Call Odalie at Tandemoose about the harbour shop")?.slug, "tandemoose");
  assert.equal(projectIn("Check the site once more"), null);
});

test("no baked fold touches the edge of its picture: 5 % stays free on every side, soft edge included", async () => {
  const { alphaOf } = await import("./webp-alpha.mjs"), { readdirSync } = await import("node:fs"), dir = new URL("../../ui/assets/folds/", import.meta.url);
  const files = readdirSync(dir).filter((f) => f.endsWith(".webp")), cut = [];
  assert.equal(files.length, FOLDS * 7 * 3 * 2);
  for (const f of files) {
    const { w, h, a } = alphaOf(readFileSync(new URL(f, dir))), m = Math.floor(Math.min(w, h) * 0.05);
    let x0 = w, x1 = -1, y0 = h, y1 = -1;
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (a[y * w + x] > 8) { if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; }
    assert.ok(x1 >= 0, `${f} is empty`);
    if (x0 < m || y0 < m || w - 1 - x1 < m || h - 1 - y1 < m) cut.push(`${f}: ${x0}, ${y0}, ${w - 1 - x1}, ${h - 1 - y1} px free of ${w}`);
  }
  assert.deepEqual(cut.slice(0, 8), [], `${cut.length} pictures come within 5 % of their edge`);
});
