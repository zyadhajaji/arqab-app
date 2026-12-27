// API client and the small in-memory store every view reads from.

export class AuthError extends Error {}

export async function api(path, opts = {}) {
  let token = null;
  try { token = localStorage.getItem("arqab_token"); } catch { /* private mode */ }
  const headers = { "Content-Type": "application/json", ...(token ? { Authorization: `Bearer ${token}` } : {}), ...opts.headers };
  let res;
  try {
    res = await fetch(`/api${path}`, { ...opts, headers });
  } catch {
    throw Object.assign(new Error("Can't reach your computer. It needs to be on and connected."), { offline: true });
  }
  if (res.status === 401) throw new AuthError();
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw Object.assign(new Error(body.error || `Request failed (${res.status})`), { status: res.status, body });
  return body;
}
export const post = (path, body, opts) => api(path, { ...opts, method: "POST", body: JSON.stringify(body) });

// ---------- store ----------
// How many projects may be in Now before the app points it out; `now_limit` in the config.
export let NOW_LIMIT = 3;
export const STATUSES = ["now", "next", "parked", "done"];
export const STATUS_LABEL = { now: "Now", next: "Next", parked: "Parked", done: "Done" };
export const store = { projects: null, cats: [], tree: [], summary: null };

// The category tree flattened to rows: { id: "products/saas", name, depth, parent, count }.
function flatten(tree) {
  const out = [];
  for (const c of tree || []) {
    out.push({ id: c.id, name: c.name, depth: 0, parent: null, count: c.count ?? 0 });
    for (const k of c.children || []) out.push({ id: `${c.id}/${k.id}`, name: k.name, depth: 1, parent: c.id, count: k.count ?? 0 });
  }
  return out;
}
export function setOrganize(org) {
  if (Number.isInteger(org.now_limit) && org.now_limit > 0) NOW_LIMIT = org.now_limit;
  store.orgError = org.error || null; // organize.toml has a mistake in it
  store.tree = org.categories || [];
  store.cats = flatten(store.tree);
}

let corePromise;
// Projects and the area tree: the two requests behind every first render.
export function core(force) {
  if (force || !corePromise) {
    corePromise = Promise.all([api("/projects"), api("/organize")]).then(([projects, org]) => {
      store.projects = projects;
      setOrganize(org);
      return store;
    });
    corePromise.catch(() => { corePromise = null; });
  }
  return corePromise;
}
let summaryPromise;
export function summary(force) {
  if (force || !summaryPromise) {
    summaryPromise = api("/summary").then((s) => (store.summary = s));
    summaryPromise.catch(() => { summaryPromise = null; });
  }
  return summaryPromise;
}

export const bySlug = (slug) => store.projects?.find((p) => p.slug === slug);
export const cat = (id) => store.cats.find((c) => c.id === id);
// ["Products", "SaaS"] for "products/saas"; [] when unsorted or the area is gone.
export function areaPath(id) {
  if (!id) return [];
  const c = cat(id);
  if (!c) return [];
  return c.parent ? [cat(c.parent)?.name, c.name].filter(Boolean) : [c.name];
}
export const areaLabel = (id) => areaPath(id).join(" › ") || "Unsorted";
// Projects with no status yet sit with the parked ones.
export const pile = (p) => p.status || "parked";
export const guessed = (p) => !p.category || p.category_source !== "user";
export const inArea = (p, id) => (id === "none" ? !cat(p.category) : p.category === id || (p.category || "").startsWith(`${id}/`));
export const machinesOf = (p) => [...new Set((p.aliases || []).map((a) => a.machine).filter(Boolean))];
export const isHere = (p) => !!p.is_git || !machinesOf(p).length;

function recount() {
  for (const c of store.cats) c.count = store.projects.filter((p) => inArea(p, c.id)).length;
}

// Change status and/or area. Returns what to send to put things back.
export async function setProjects(slugs, set) {
  const before = slugs.map((slug) => {
    const p = bySlug(slug);
    return { slug, set: { ...("status" in set ? { status: p.status } : {}), ...("category" in set ? { category: p.category } : {}) }, source: p.category_source };
  });
  const apply = (slug, s, source) => {
    const p = bySlug(slug);
    Object.assign(p, s);
    if ("category" in s) p.category_source = source ?? (s.category ? "user" : null);
  };
  slugs.forEach((slug) => apply(slug, set));
  recount();
  try {
    if (slugs.length === 1) Object.assign(bySlug(slugs[0]), await post("/project", { slug: slugs[0], set }));
    else await post("/projects/bulk", { slugs, set });
  } catch (e) {
    before.forEach((b) => apply(b.slug, b.set, b.source));
    recount();
    throw e;
  }
  return before;
}
export async function restore(before) {
  for (const b of before) {
    const set = { ...b.set };
    // An area that was only a guess goes back to being a guess: clear the choice instead of confirming it.
    if ("category" in set && b.source !== "user") set.category = null;
    Object.assign(bySlug(b.slug), await post("/project", { slug: b.slug, set }));
  }
  recount();
}

// A copy of the area tree that is safe to change and hand to saveTree.
export const copyTree = () => (store.tree || []).map((c) => ({ id: c.id, name: c.name, children: (c.children || []).map((k) => ({ id: k.id, name: k.name })) }));

// Replace the whole area tree.
export async function saveTree(tree) {
  const org = await post("/categories", { categories: tree });
  setOrganize(org);
  for (const slug of org.uncategorized || []) {
    const p = bySlug(slug);
    if (p) Object.assign(p, { category: null, category_source: null });
  }
  recount();
  return org;
}
