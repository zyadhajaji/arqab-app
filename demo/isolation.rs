//! Starts the real `arqab demo` next to a planted home full of canaries, uses every part of it,
//! and checks that no canary shows up in an answer and no planted file changed.
//!
//! On Windows the system tells a program its home folder without asking the environment, so a
//! planted home alone proves little there. The unit tests in src/demo.rs close that gap: every
//! configured folder is inside the demo, and no code asks the system for one anywhere else.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CANARY: &str = "CANARY-7f3a";

struct Demo {
    child: Child,
    port: u16,
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Demo {
    fn ask(&self, method: &str, path: &str, host: &str, more: &str, body: &str) -> (u16, String) {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        // HTTP/1.0: the answer comes in one piece and ends with the connection.
        write!(s, "{method} {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{more}\r\n{body}", body.len()).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        let out = String::from_utf8_lossy(&out).into_owned();
        (out.split(' ').nth(1).unwrap().parse().unwrap(), out.split_once("\r\n\r\n").unwrap().1.to_owned())
    }

    fn get(&self, path: &str) -> String {
        let (code, body) = self.ask("GET", path, &format!("localhost:{}", self.port), "", "");
        assert_eq!(code, 200, "{path}: {body}");
        body
    }

    fn json(&self, path: &str) -> Value {
        serde_json::from_str(&self.get(path)).unwrap()
    }

    fn post(&self, path: &str, body: Value) -> String {
        let (code, text) = self.ask("POST", path, &format!("localhost:{}", self.port), "", &body.to_string());
        assert_eq!(code, 200, "{path}: {text}");
        text
    }
}

fn put(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// Every file below a folder: its bytes and when it was written.
fn picture(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.insert(p.clone(), (vec![], std::time::UNIX_EPOCH));
            out.extend(picture(&p));
        } else {
            out.insert(p.clone(), (std::fs::read(&p).unwrap(), e.metadata().unwrap().modified().unwrap()));
        }
    }
    out
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "never came: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn the_demo_touches_nothing_of_the_owners() {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("demo-{}", std::process::id()));
    let (home, root) = (base.join("owner"), base.join("demo"));
    let chat = format!("{{\"type\":\"user\",\"sessionId\":\"s1\",\"cwd\":\"/x/{CANARY}\",\"timestamp\":\"2026-12-06T12:00:00Z\",\"message\":{{\"content\":\"{CANARY}\"}}}}\n");
    put(&home.join(".claude").join("projects").join("-x").join("0b7e4a52-1111-4222-8333-944455556666.jsonl"), &chat);
    put(&home.join(".codex").join("sessions").join("s.jsonl"), &chat);
    put(&home.join(".arqab").join("config.toml"), &format!("port = 1\ntoken = \"{CANARY}\"\n"));
    put(&home.join("Arqab").join("organize.toml"), &format!("# {CANARY}\n"));
    put(&home.join("code").join(CANARY).join("README.md"), CANARY);
    // Real assistants on PATH: starting one would leave this file behind.
    for name in ["claude", "codex", "grok"] {
        put(&home.join("bin").join(if cfg!(windows) { format!("{name}.exe") } else { name.into() }), &format!("#!/bin/sh\necho {CANARY} > \"{}\"\n", home.join("started").display()));
    }
    #[cfg(unix)]
    for name in ["claude", "codex", "grok"] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(home.join("bin").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let before = picture(&home);

    let path = std::env::join_paths(std::iter::once(home.join("bin")).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_arqab"))
        .args(["demo", "--port", "0", "--dir"])
        .arg(&root)
        .env("PATH", path)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("APPDATA", home.join("AppData"))
        .env("LOCALAPPDATA", home.join("AppData"))
        .env("ARQAB_HOME", home.join(".arqab"))
        .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
        .env("ANTHROPIC_API_KEY", CANARY)
        .env("T3CODE_HOME", home.join(".t3"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut said = BufReader::new(child.stdout.take().unwrap());
    while !line.contains("http") {
        line.clear();
        assert!(said.read_line(&mut line).unwrap() > 0, "it ended before it was ready");
    }
    let port = line.trim().rsplit(':').next().unwrap().parse().unwrap_or_else(|_| panic!("no address in {line:?}"));
    let demo = Demo { child, port };
    std::fs::write(root.join("hurry"), "").unwrap();

    // It is alive: chats, projects, and agents at work.
    wait("the index", || demo.json("/api/sessions?limit=200").as_array().filter(|a| a.len() >= 14).map(|_| ()));
    let slugs: Vec<String> = demo.json("/api/projects").as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect();
    let mut sorted = slugs.clone();
    sorted.sort();
    assert_eq!(sorted, ["crumbledesk", "gribbleplum", "invoice-elf", "ploverbell", "studio-site", "tandemoose", "whisper-shelf"]);
    wait("agents at work", || {
        let pulse = demo.json("/api/pulse");
        let has = |state: &str| pulse["agents"].as_array().unwrap().iter().any(|a| a["state"] == state);
        (has("working") && has("waiting")).then_some(())
    });
    let pulse = demo.json("/api/pulse");
    let ask = pulse["needs_you"].as_array().unwrap().iter().find(|n| n["kind"] == "question").unwrap();
    assert_eq!(ask["choices"].as_array().map(Vec::len), Some(2), "{ask}");
    let reply = pulse["replies"].as_array().unwrap().iter().find(|n| n["mission"] == true).unwrap();
    assert_eq!((reply["reason"].as_str(), reply["choices"].as_array().map(Vec::len)), (Some("Which one should go to the bakeries on trial?"), Some(3)));
    assert_eq!(pulse["totals"]["needs_you"].as_u64().unwrap() as usize, pulse["needs_you"].as_array().unwrap().len() + pulse["replies"].as_array().unwrap().len());
    let first = demo.json("/api/money");
    assert_eq!(first["mrr"]["current"].as_f64(), Some(2930.0));

    let plan = demo.json("/api/plan");
    assert_eq!(plan.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect::<Vec<_>>(), ["this-week", "direction", "crumbledesk"]);
    let text = plan[0]["text"].as_str().unwrap();
    let (n, line) = text.lines().enumerate().find(|(_, l)| l.starts_with("- [ ] ") && l.contains("<!-- move:kettlemoss-tables -->")).unwrap();
    let next = demo.post("/api/jarvis/say", json!({"text": "what should I do next", "thread": "t0"}));
    assert!(next.contains("Send the Flourwhisk Guild their group price. Forty bakeries") && next.contains("The mail is written") && !next.contains("<!--"), "{next}");
    assert!(next.contains("Read it once out loud") && !next.contains("Subject:") && !next.contains("one invoice for all 40"), "only the first line of its help: {next}");
    let ticked: Value = serde_json::from_str(&demo.post("/api/plan/check", json!({"id": "this-week", "line": n + 1, "text": line, "done": true}))).unwrap();
    assert_eq!(ticked["text"], text.replace(line, &line.replace("[ ]", "[x]")));
    // The line belongs to a step on Money, so that is done as well.
    assert!(demo.json("/api/money")["moves"].as_array().unwrap().iter().any(|m| m["id"] == "kettlemoss-tables" && m["status"] == "done"));
    // Turning Stop on writes to the demo's own Claude Code settings; the picture of the owner's home is compared at the end.
    assert!(demo.post("/api/control/hooks", json!({"on": true})).contains("\"installed\":true"));
    let found = demo.get("/api/brain/ask?q=what+about+the+group+price+for+the+guild");
    assert!(found.contains("\"plan\"") && !found.contains("move:guild-price"), "{found}");

    // The script answers, and says that it is the script, whatever engine is asked for.
    let talk = demo.post("/api/jarvis/say", json!({"text": "What is blocking the bike shop, and why does it matter to us?", "thread": "t1", "engine": "codex"}));
    assert!(talk.contains("\"engine\":\"demo\"") && !talk.contains("claude"), "{talk}");
    assert!(talk.contains("event: done"), "{talk}");
    assert!(demo.get("/api/jarvis/thread?id=t1").contains("\"engine\":\"demo\""));

    // A mission runs to its end, and its quotes are checked against the invented files.
    let made: Value = serde_json::from_str(&demo.post("/api/swarm/launch", json!({"title": "Look around", "goal": "Say what is here.", "project": "crumbledesk", "mode": "scout"}))).unwrap();
    let id = made.pointer("/mission/id").or(made.pointer("/missions/0/id")).or(made.get("id")).and_then(Value::as_str).unwrap_or_else(|| panic!("no id in {made}")).to_owned();
    let mission = wait("the mission", || Some(demo.json(&format!("/api/swarm/mission?id={id}"))).filter(|v| v.to_string().contains("\"verdict\"")));
    assert!(mission.to_string().contains("\"passed\""), "{mission}");

    // Nothing of the owner's, and no path of this computer, is in any answer.
    let mut pages: Vec<String> = [
        "/", "/api/summary", "/api/projects", "/api/sessions?limit=200", "/api/organize", "/api/briefs", "/api/brain", "/api/live", "/api/control", "/api/reviews", "/api/skills",
        "/api/engines", "/api/pulse", "/api/swarm", "/api/swarm/scoreboard", "/api/brain/memories", "/api/brain/graph", "/api/brain/insights", "/api/brain/ask?q=bakeries", "/api/money", "/api/plan", "/api/search?q=bakery",
    ]
    .map(str::to_owned)
    .to_vec();
    pages.push(format!("/api/swarm/mission?id={id}"));
    let real = base.display().to_string();
    for p in &pages {
        let body = demo.get(p);
        assert!(!body.contains(CANARY), "{p} shows something of the owner's");
        for shape in [real.clone(), real.replace('\\', "\\\\"), real.replace('\\', "/")] {
            assert!(!body.contains(&shape), "{p} shows a path of this computer");
        }
    }
    assert!(demo.get("/").contains("demo-mark"));
    assert!(demo.get("/lib/jarvis/client.js").contains("prefs = { muted: true"), "the demo must start silent");

    assert_eq!(demo.ask("GET", "/fixtures/projects.json", "localhost", "", "").0, 404);

    // Other sites and other names for this computer get nothing.
    assert_eq!(demo.ask("GET", "/api/summary", "evil.example:80", "", "").0, 403);
    assert_eq!(demo.ask("POST", "/api/swarm/clear", &format!("localhost:{port}"), "Sec-Fetch-Site: cross-site\r\n", "{}").0, 403);

    drop(demo);
    let after = picture(&home);
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>(), "files came or went in the owner's home");
    assert!(before == after, "a file of the owner's changed");
    let _ = std::fs::remove_dir_all(base);
}
