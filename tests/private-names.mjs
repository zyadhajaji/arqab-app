// Fails when a private name is in a file that would be published.
// The names are in a list outside the repository; the output shows places, never the names.
//   node tests/private-names.mjs <list.txt> [folder or file ...]      (or set ARQAB_PRIVATE_NAMES)
// The list: one name per line, whole words, any case; /between slashes/ is a regular expression; # is a comment.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const list = process.env.ARQAB_PRIVATE_NAMES || args.shift();
const stop = (why) => { console.error(why); process.exit(2); };
if (!list) stop("Nothing was checked: give the private list, or set ARQAB_PRIVATE_NAMES.");
if (!relative(root, resolve(list)).startsWith("..") && !/^[a-z]:/i.test(relative(root, resolve(list)))) stop("Keep the private list outside the repository.");

const quote = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const rules = readFileSync(list, "utf8").split(/\r?\n/)
  .map((text, i) => ({ text: text.trim(), line: i + 1 }))
  .filter((r) => r.text && !r.text.startsWith("#"))
  .map((r) => ({ line: r.line, re: /^\/.+\/$/.test(r.text) ? new RegExp(r.text.slice(1, -1), "iu") : new RegExp(`(?<![\\p{L}\\p{N}])${quote(r.text)}(?![\\p{L}\\p{N}])`, "iu") }));
if (!rules.length) stop("Nothing was checked: the private list is empty.");

// Tracked files, and new ones that git does not ignore: those are one `git add` away.
const files = execFileSync("git", ["ls-files", "-z", "-co", "--exclude-standard", "--", ...args], { cwd: root, encoding: "utf8", maxBuffer: 1 << 26 }).split("\0").filter(Boolean);
let found = 0, read = 0;
const report = (place, r) => { found++; console.log(`${place}: line ${r.line} of the private list`); };
for (const f of [...new Set(files)]) {
  for (const r of rules) if (r.re.test(f)) report(`${f} (its name)`, r);
  let bytes;
  try { bytes = readFileSync(join(root, f)); } catch { continue; } // deleted, not yet committed
  if (bytes.includes(0)) continue; // a picture, a font, a model
  read++;
  bytes.toString("utf8").split("\n").forEach((text, i) => { for (const r of rules) if (r.re.test(text)) report(`${f}:${i + 1}`, r); });
}
if (!read) stop("Nothing was checked: no files.");
console.log(found ? `${found} private names in ${read} files.` : `No private name in ${read} files.`);
process.exit(found ? 1 : 0);
