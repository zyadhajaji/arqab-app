// Every script of the page can be read by a browser: one slip in a view would otherwise show only when that page opens.
import test from "node:test"; import a from "node:assert/strict"; import fs from "node:fs"; import { fileURLToPath } from "node:url"; import { execFile } from "node:child_process"; import { promisify } from "node:util";
const ui = fileURLToPath(new URL("../../ui/", import.meta.url)), run = promisify(execFile);
test("every script parses", async () => {
  const files = fs.readdirSync(ui, { recursive: true }).map(String).filter((f) => f.endsWith(".js") && !f.startsWith("vendor"));
  a.ok(files.length > 30); const bad = [];
  for (let i = 0; i < files.length; i += 6) await Promise.all(files.slice(i, i + 6).map((f) => { const p = run(process.execPath, ["--input-type=module", "--check", "-"]); p.child.stdin.end(fs.readFileSync(ui + f)); return p.catch((e) => bad.push(`${f}: ${e.stderr}`)); }));
  a.deepEqual(bad, []);
});
