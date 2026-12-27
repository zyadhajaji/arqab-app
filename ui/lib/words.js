// Looking for words: capitals and accents never matter, and what the server found is counted the same everywhere.
// No page access, so node can test it.

// Lowercase and without accents, one letter for one letter, so a place in the result is the same place in the text.
export const flat = (t) => String(t ?? "").replace(/[^\0-\x7f]/g, (c) => { const d = c.normalize("NFD")[0].toLowerCase(); return d.length === 1 ? d : c; }).toLowerCase();
export const wordsOf = (q) => flat(String(q ?? "").normalize("NFC")).split(/[^\p{L}\p{N}]+/u).filter(Boolean);
// One letter alone counts only as a word of its own: "a" is not the start of "at".
export const starts = (words) => `(?<![\\p{L}\\p{N}])(?:${[...words].sort((a, b) => b.length - a.length).map((w) => (w.length > 1 ? w : `${w}(?![\\p{L}\\p{N}])`)).join("|")})`;
// The text with \1 and \2 round every word that starts with one of `words`; three letters or more also count inside a word.
export function mark(text, words) {
  const t = String(text ?? "").normalize("NFC"); if (!words.length) return t;
  const low = flat(t), long = words.filter((w) => w.length > 2), re = new RegExp(`${starts(words)}${long.length ? `|${long.join("|")}` : ""}`, "gu");
  let out = "", at = 0;
  for (const m of low.matchAll(re)) { out += `${t.slice(at, m.index)}\u0001${t.slice(m.index, m.index + m[0].length)}\u0002`; at = m.index + m[0].length; }
  return out + t.slice(at);
}
// Where every word starts somewhere in the text: the piece round the first one, `max` long, marked. Otherwise null.
export function lineWith(text, q, max = 220) {
  const words = wordsOf(q), t = String(text ?? "").normalize("NFC"), low = flat(t);
  if (!words.length || !words.every((w) => new RegExp(starts([w]), "u").test(low))) return null;
  const at = low.search(new RegExp(starts(words), "u")), from = at < 60 ? 0 : t.indexOf(" ", at - 60) + 1, rest = t.slice(from);
  const to = rest.length <= max ? rest.length : Math.max(rest.lastIndexOf(" ", max - 1), max / 2);
  return mark(`${from ? "…" : ""}${rest.slice(0, to)}${to < rest.length ? "…" : ""}`, words);
}

// ---------- what /search answers ----------
// A row without `idx` is a chat found by its title, the others are messages. `close`: no chat has every word, these come closest.
// One entry a chat: [id, rows], those found by title first, each line of text once.
export function chatsFound(rows) {
  const by = new Map(), all = rows || [], sure = all.some((r) => !r.close);
  for (const r of [...all.filter((x) => x.idx == null), ...all.filter((x) => x.idx != null)]) {
    if (sure && r.close) continue;
    const id = r.chat_id || r.id, had = by.get(id) || by.set(id, []).get(id);
    if (!had.some((h) => h.snippet === r.snippet)) had.push(r);
  }
  return [...by];
}
// The chat's own title, also when the match is in the work of one of its agents.
export const titleOf = ([id, hits]) => { const own = hits.find((h) => h.id === id); return own ? own.title : hits[0].chat_title || hits[0].title; };
