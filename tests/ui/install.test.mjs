// The installer asks before it touches the skill folders of your agents.
import test from "node:test"; import a from "node:assert/strict"; import fs from "node:fs"; import os from "node:os"; import path from "node:path"; import { spawnSync } from "node:child_process";
const root = path.resolve(import.meta.dirname, "../.."), read = (f) => fs.readFileSync(path.join(root, f), "utf8");
test("both installers ask first, and say what changes", () => {
  for (const f of ["scripts/install.sh", "scripts/install.ps1"]) {
    const s = read(f), ask = s.indexOf("Link them now?"), act = s.search(/(\$BIN"|@homeArgs) skills sync/);
    a.ok(ask > 0 && act > ask, f); a.ok(s.includes("points an old link with the same name"), f);
  }
});
const bash = process.env.ARQAB_BASH || (process.platform === "win32" ? "" : "bash"); // Windows: "bash" may be WSL, so only when named
test("install.sh links nothing unless told to", { skip: !bash }, () => {
  const dir = fs.mkdtempSync(path.join(process.env.ARQAB_TEST_TMP || os.tmpdir(), "arqab-install-")), log = path.join(dir, "log"), slash = (p) => p.replaceAll("\\", "/");
  fs.mkdirSync(path.join(dir, "scripts")); fs.mkdirSync(path.join(dir, "bin")); fs.mkdirSync(path.join(dir, "home", ".claude"), { recursive: true });
  fs.copyFileSync(path.join(root, "scripts/install.sh"), path.join(dir, "scripts/install.sh"));
  for (const name of ["git", "cargo", "arqab"]) fs.writeFileSync(path.join(dir, "bin", name), `#!/usr/bin/env bash\necho "${name} $*" >> "${slash(log)}"\n`, { mode: 0o755 });
  const run = (...args) => {
    fs.writeFileSync(log, ""); // stand-ins for git, cargo and arqab: nothing is built, nothing real is called
    const r = spawnSync(bash, ["-c", 'PATH="$(cd bin && pwd):$PATH" HOME="$(cd home && pwd)" exec bash scripts/install.sh "$@"', "x", ...args], { cwd: dir, input: "", encoding: "utf8" });
    return { code: r.status, out: r.stdout + r.stderr, did: fs.readFileSync(log, "utf8") };
  };
  try {
    const plain = run(); a.equal(plain.code, 0, plain.out); a.match(plain.did, /cargo install/); a.doesNotMatch(plain.did, /skills sync/); a.match(plain.out, /\.claude\/skills/); a.match(plain.out, /Nothing was linked/);
    a.match(run("--link-skills").did, /skills sync/); a.doesNotMatch(run("--no-skills").did, /skills sync/);
    const wrong = run("--nonsense"); a.equal(wrong.code, 2); a.equal(wrong.did, "");
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});
