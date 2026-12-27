// Money and dates as words. No imports, so node can test it as it is.
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const LONG = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const SYMBOL = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", INR: "₹" };
export const known = (v) => typeof v === "number" && Number.isFinite(v);

// null -> "", "EUR" -> "€", "SAR" -> "SAR ".
export function symbol(currency) {
  const c = String(currency ?? "").trim();
  if (!c) return ""; // not chosen yet: a sign would be a guess
  return SYMBOL[c.toUpperCase()] || (/^[a-z]{2,}$/i.test(c) ? `${c.toUpperCase()} ` : c);
}
// Unknown comes back as "", never as a zero: callers write their own words for it.
export function cash(v, currency) {
  if (!known(v)) return "";
  const a = Math.abs(v), cents = a < 1000 && Math.round(a * 100) % 100 !== 0;
  const s = a.toLocaleString("en-US", cents ? { minimumFractionDigits: 2, maximumFractionDigits: 2 } : { maximumFractionDigits: 0 });
  return `${v < 0 && s !== "0" ? "-" : ""}${symbol(currency)}${s}`;
}
export function cashShort(v, currency) {
  if (!known(v)) return "";
  const a = Math.abs(v), cut = (x) => String(+x.toFixed(1));
  // 999,950 and up would round to "1000K".
  const s = a >= 999950 ? `${cut(a / 1e6)}M` : a >= 1000 ? `${cut(a / 1e3)}K` : cut(a);
  return `${v < 0 ? "-" : ""}${symbol(currency)}${s}`;
}
// What someone types into an amount box. "" -> null (left empty), nonsense -> NaN, "1,500", "$1.5k" and "2m" -> numbers.
export function parseCash(text) {
  const t = String(text ?? "").trim().replace(/^[^\d.,-]+/, "").replace(/\s+/g, "");
  if (!t) return String(text ?? "").trim() ? NaN : null;
  const m = /^(\d+|\d{1,3}(?:,\d{3})+)(?:\.(\d{1,2}))?([km])?$/i.exec(t);
  if (!m) return NaN;
  const unit = { k: 1e3, m: 1e6 }[(m[3] || "").toLowerCase()] || 1;
  return Math.round(+`${m[1].replace(/,/g, "")}.${m[2] || 0}` * unit * 100) / 100;
}

// ---------- dates: "YYYY-MM-DD" and whole day numbers, so time zones never shift a day ----------
export function dayNum(iso) {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(iso || "");
  if (!m) return null;
  const t = Date.UTC(+m[1], +m[2] - 1, +m[3]), d = new Date(t);
  return d.getUTCMonth() === +m[2] - 1 && d.getUTCDate() === +m[3] ? t / 864e5 : null;
}
export const isoOf = (num) => new Date(Math.round(num) * 864e5).toISOString().slice(0, 10);
export const todayIso = (d = new Date()) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
export const isoFromUnix = (secs) => (known(secs) && secs > 0 ? todayIso(new Date(secs * 1000)) : null);
export const monthName = (num) => MONTHS[new Date(num * 864e5).getUTCMonth()];
// "15 June 2027"
export function dateLong(iso) {
  const n = dayNum(iso);
  if (n == null) return "";
  const d = new Date(n * 864e5);
  return `${d.getUTCDate()} ${LONG[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}
// "30 Apr", with the year when it is not this one.
export function dateShort(iso, today = todayIso()) {
  const n = dayNum(iso);
  if (n == null) return "";
  const d = new Date(n * 864e5);
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}${String(iso).slice(0, 4) === today.slice(0, 4) ? "" : ` ${d.getUTCFullYear()}`}`;
}

// The day of a step, worded the same wherever it stands: "due today", "due tomorrow", "due 30 Dec", "was due yesterday", "was due 25 Dec".
// The ask bar says it the same way (`due_words` in src/jarvis.rs).
export function dueText(iso, today = todayIso()) {
  const d = dayNum(iso), t = dayNum(today);
  if (d == null || t == null) return "";
  const n = d - t;
  return n === 0 ? "due today" : n === 1 ? "due tomorrow" : n > 0 ? `due ${dateShort(iso, today)}` : n === -1 ? "was due yesterday" : `was due ${dateShort(iso, today)}`;
}

// Whole customers needed at a price. null when either side is unknown or the price is not above zero.
export function customers(target, price) {
  if (!known(target) || !known(price) || price <= 0) return null;
  return Math.max(0, Math.ceil(+(target / price).toFixed(6)));
}
export const plural = (n, word) => `${n.toLocaleString("en-US")} ${word}${n === 1 ? "" : "s"}`;
// The first step stands above, so the fold opens onto the others.
export const inside = (open, deals) => [open > 1 && `${open - 1} more ${open === 2 ? "step" : "steps"}`, plural(deals, "deal")].filter(Boolean).join(", ");
