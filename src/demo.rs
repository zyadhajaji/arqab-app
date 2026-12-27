//! `arqab demo`: a throwaway library of an invented studio, to try Arqab or film it.
//!
//! Nothing of the owner's is read or written. Every folder the program knows is moved into one
//! demo folder before anything else runs (see `isolate`), and the only "Claude" it can find is
//! this program itself, under that name, reading its lines from `demo/*.json` (see `act`).
//! `demo/isolation.rs` starts the real program next to a planted home and checks both.

use crate::config::{self, Config};
use crate::{briefs, db, pulse, swarm, web};
use anyhow::{bail, Context, Result};
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub const PORT: u16 = 7798;
/// Only a folder that holds this file is ever emptied.
const MARKER: &str = ".arqab-demo";
/// With this file in the folder the scripted agents do not pause. For the tests.
const HURRY: &str = "hurry";
const DAY: f64 = 86_400.0;

#[derive(rust_embed::RustEmbed)]
#[folder = "demo/seed/"]
struct Seed;

const CHATS: &str = include_str!("../demo/chats.json");
const STAGE: &str = include_str!("../demo/stage.json");
const ANSWERS: &str = include_str!("../demo/answers.json");
const MISSIONS: &str = include_str!("../demo/missions.json");
const LAUNCHES: &str = include_str!("../demo/launches.json");
const MARK_CSS: &str = include_str!("../demo/mark.css");

static HOME: OnceLock<PathBuf> = OnceLock::new();

/// The home folder the whole program uses while the demo runs.
pub fn home() -> Option<PathBuf> {
    HOME.get().cloned()
}

// ---------------------------------------------------------------- starting

pub fn run(port: u16, dir: Option<PathBuf>) -> Result<()> {
    // First, so a second demo on this port ends here and does not empty the first one's folder.
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).with_context(|| format!("port {port} is in use; try `arqab demo --port {}`", port.wrapping_add(1)))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let root = std::path::absolute(dir.unwrap_or_else(|| std::env::temp_dir().join(format!("arqab-demo-{port}"))))?;

    println!("Preparing the demo...");
    empty(&root)?;
    let git = isolate(&root)?;
    let cfg = settings(&root, port);
    cfg.save()?;
    seed(&root, briefs::now_unix())?;
    crate::skills::sync(&cfg, false)?;
    serve(cfg, listener, &root, git)?;
    // Best effort: whatever is still in use goes at the next start.
    let _ = empty(&root);
    Ok(())
}

/// Makes `root` an empty demo folder. Refuses a folder with anything else in it.
fn empty(root: &Path) -> Result<()> {
    let marker = root.join(MARKER);
    if root.exists() && !marker.is_file() && std::fs::read_dir(root)?.next().is_some() {
        bail!("{} is not empty and was not made by `arqab demo`, so it is left alone", root.display());
    }
    std::fs::create_dir_all(root)?;
    std::fs::write(&marker, "Made by `arqab demo`. Everything in this folder is invented and is deleted at the next start.\n")?;
    for e in std::fs::read_dir(root)? {
        let e = e?;
        if e.file_name() == MARKER {
            continue;
        }
        let r = if e.file_type()?.is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) };
        r.with_context(|| format!("could not empty {}; is another demo using it?", root.display()))?;
    }
    Ok(())
}

/// Points everything that names a folder of the owner's at the demo folder instead. No other
/// thread exists yet. Says whether git can be used.
fn isolate(root: &Path) -> Result<bool> {
    let (home, bin, tmp) = (root.join("home"), root.join("bin"), root.join("tmp"));
    let git = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).map(|d| d.join(format!("git{}", std::env::consts::EXE_SUFFIX))).find(|f| f.is_file()));
    let (config, local) = (home.join("AppData").join("Roaming"), home.join("AppData").join("Local"));
    for d in [&home, &bin, &tmp, &config, &local] {
        std::fs::create_dir_all(d)?;
    }
    // Keys, tokens and settings of programs around us have no business here.
    let ours = |k: &str| {
        let k = k.to_uppercase();
        ["ANTHROPIC", "CLAUDE", "OPENAI", "CODEX", "XAI", "GROK", "ARQAB", "GIT_", "T3CODE", "XDG_"].iter().any(|p| k.starts_with(p)) || k.contains("TOKEN") || k.contains("SECRET") || k.contains("API_KEY")
    };
    for (k, _) in std::env::vars_os().filter(|(k, _)| ours(&k.to_string_lossy())) {
        std::env::remove_var(k);
    }
    for (k, v) in [
        ("ARQAB_HOME", root.join("data")),
        ("HOME", home.clone()),
        ("USERPROFILE", home.clone()),
        ("APPDATA", config.clone()),
        ("LOCALAPPDATA", local.clone()),
        ("XDG_CONFIG_HOME", config),
        ("XDG_DATA_HOME", local.clone()),
        ("XDG_CACHE_HOME", local),
        ("CLAUDE_CONFIG_DIR", home.join(".claude")),
        ("T3CODE_HOME", home.join(".t3")),
        ("TMP", tmp.clone()),
        ("TEMP", tmp.clone()),
        ("TMPDIR", tmp),
    ] {
        std::env::set_var(k, v);
    }
    for (k, v) in [("USERNAME", "demo"), ("USER", "demo"), ("LOGNAME", "demo"), ("COMPUTERNAME", "demo"), ("GIT_CONFIG_NOSYSTEM", "1")] {
        std::env::set_var(k, v);
    }
    // The scripted Claude is first on PATH; besides it only git is there.
    let mut path = vec![bin.clone()];
    #[cfg(windows)]
    path.extend(git.as_deref().and_then(Path::parent).map(Path::to_path_buf));
    #[cfg(unix)]
    if let Some(g) = &git {
        // Its folder may hold a real claude, codex or grok.
        std::os::unix::fs::symlink(g, bin.join("git"))?;
    }
    std::env::set_var("PATH", std::env::join_paths(path)?);
    let me = std::env::current_exe()?;
    let actor = bin.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
    if std::fs::hard_link(&me, &actor).is_err() {
        std::fs::copy(&me, &actor).with_context(|| format!("could not write {}", actor.display()))?;
    }
    let _ = HOME.set(home);
    Ok(git.is_some())
}

/// Every folder is named, so no default can lead outside.
fn settings(root: &Path, port: u16) -> Config {
    let (home, library) = (root.join("home"), root.join("library"));
    Config {
        bind: "127.0.0.1".into(),
        port,
        token: config::new_token(),
        public_origin: None,
        project_roots: vec![home.join("code")],
        scan_depth: 2,
        skills_dir: library.join("skills"),
        archive_dir: library.join("archive"),
        library_dir: library,
        skill_targets: vec![home.join(".claude").join("skills")],
        claude_dir: home.join(".claude"),
        codex_dir: home.join(".codex"),
        t3_home: home.join(".t3"),
        // Not empty: an empty list means "look in the usual places".
        desktop_dirs: vec![home.join("none")],
        index_subagents: true,
        now_limit: 3,
        loose_patterns: vec![],
        t3_url: String::new(),
        reindex_minutes: 1,
        ui_dir: None,
        open_to_network: false,
    }
}

#[tokio::main]
async fn serve(cfg: Config, listener: std::net::TcpListener, root: &Path, git: bool) -> Result<()> {
    let db_path = config::data_dir().join("arqab.sqlite");
    let mut conn = db::open(&db_path)?;
    // Before the first page, so every agent has its project from the first second.
    crate::index::run(&cfg, &mut conn)?;
    let (port, token, minutes) = (cfg.port, cfg.token.clone(), cfg.reindex_minutes.max(1));
    let app = Arc::new(web::App::new(cfg, conn, db_path));
    pulse::start(app.clone());
    swarm::start(app.clone());
    crate::skillwatch::start(app.clone());
    let bg = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = web::run_index(bg.clone()).await {
                eprintln!("index failed: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(minutes * 60)).await;
        }
    });
    let stage = Stage::set(&root.join("home"), briefs::now_unix())?;
    std::thread::spawn(move || stage.play());

    let site = router(web::router(app), root, port, &token);
    // On a busy computer a git command can take seconds, so the first page does not wait for it.
    let base = root.to_owned();
    let repos = tokio::task::spawn_blocking(move || {
        if git {
            make_repos(&base);
        }
    });
    let (stage_door, hurry) = (site.clone(), root.join(HURRY));
    tokio::spawn(async move {
        let _ = repos.await;
        direct(stage_door, hurry).await;
    });
    println!("Arqab demo: http://localhost:{port}\n\nEverything in it is invented: the studio, the people, the numbers. No AI account is used;\nagents and answers come from a script. It lives in {}\nand is thrown away. Press Ctrl+C to stop.", root.display());
    let _ = std::io::stdout().flush();
    axum::serve(tokio::net::TcpListener::from_std(listener)?, site.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

// ---------------------------------------------------------------- the invented files

fn iso(unix: i64) -> String {
    let s = unix.rem_euclid(86_400);
    format!("{}T{:02}:{:02}:{:02}Z", briefs::date(unix), s / 3600, s % 3600 / 60, s % 60)
}

/// `{{d-3}}` is the date three days ago, `{{t-3}}` that moment, `{{u-3}}` the same in seconds,
/// and `{{home}}` the demo's home folder.
fn fill(text: &str, home: &Path, now: i64) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("{{") {
        let Some((mark, tail)) = after.split_once("}}") else { break };
        out.push_str(before);
        let at = mark.get(1..).and_then(|n| n.parse::<f64>().ok()).map(|days| now + (days * DAY) as i64);
        match (mark.get(..1), at) {
            (Some("d"), Some(t)) => out.push_str(&briefs::date(t)),
            (Some("t"), Some(t)) => out.push_str(&iso(t)),
            (Some("u"), Some(t)) => out.push_str(&t.to_string()),
            _ if mark == "home" => out.push_str(&home.to_string_lossy().replace('\\', "/")),
            _ => out.push_str(&format!("{{{{{mark}}}}}")),
        }
        rest = tail;
    }
    out + rest
}

#[derive(Deserialize)]
struct Chat {
    project: String,
    title: String,
    days_ago: f64,
    turns: Vec<Spoken>,
}

#[derive(Deserialize)]
struct Spoken {
    you: String,
    /// (tool, what it is used on)
    tools: Vec<(String, String)>,
    answer: String,
}

fn seed(root: &Path, now: i64) -> Result<()> {
    let home = root.join("home");
    for name in Seed::iter() {
        let data = Seed::get(&name).context("a demo file is missing")?.data;
        let text = fill(std::str::from_utf8(&data)?, &home, now);
        // The review is for the week that just ended.
        if name.ends_with("LASTWEEK.md") {
            let week = briefs::Week::of_unix(now - 7 * 86_400).to_string();
            briefs::write_review(&root.join("library"), &week, &text, now)?;
            continue;
        }
        put(&root.join(&*name), &text)?;
    }
    for c in serde_json::from_str::<Vec<Chat>>(CHATS)? {
        let mut log = Log::chat(&home, &c.project, &c.title);
        let mut at = now - (c.days_ago * DAY) as i64;
        log.title(&c.title);
        for t in &c.turns {
            log.user(&t.you, at);
            for (tool, target) in &t.tools {
                at += 40;
                let id = log.call(tool, target, "", at);
                at += 12;
                log.result(&id, "ok", at);
            }
            at += 50;
            log.answer(&t.answer, at);
            at += 600;
        }
        log.save(at - 600)?;
    }
    seed_missions(root, now)
}

fn put(path: &Path, text: &str) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("no folder")?)?;
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

fn seed_missions(root: &Path, now: i64) -> Result<()> {
    let (list, launches): (Vec<Value>, Vec<Value>) = (serde_json::from_str(MISSIONS)?, serde_json::from_str(LAUNCHES)?);
    for (i, m) in list.iter().enumerate() {
        let title = m["title"].as_str().unwrap_or("");
        // A job that was done before keeps its title, so its id counts from the days.
        let again = list[..i].iter().any(|x| x["title"] == m["title"]) || launches.iter().flat_map(|l| l["tasks"].as_array().into_iter().flatten()).any(|t| t["title"] == m["title"]);
        let id = &digest(&if again { format!("{title} {}", m["days_ago"]) } else { title.to_owned() })[..8];
        let (slug, days) = (m["project"].as_str().unwrap_or(""), m["days_ago"].as_f64().unwrap_or(1.0));
        let began = now - (days * DAY) as i64 + 40 * i as i64;
        let ended = began + m["minutes"].as_i64().unwrap_or(5) * 60;
        let cwd = root.join("home").join("code").join(slug);
        let check = m["verdict"].as_str().map(|v| json!({"verdict": v, "why": m["why"], "quotes": {"ok": m["quotes"], "bad": [], "skipped": 0}}));
        let v = json!({
            "id": id, "title": m["title"], "goal": m["goal"], "role": m["role"], "project": slug, "mode": "scout", "model": "sonnet",
            "state": m["state"], "reason": m["reason"], "created": began - 5, "started": began, "ended": ended,
            "session": format!("claude:{}", uuid(id)), "cwd": cwd, "branch": null, "turns": 6, "cost_usd": 0.0, "tokens_out": 1800 + 420 * i,
            "result": m["result"], "last_line": null, "attempt": 1, "swarm": null, "check": check,
            "inner": {"order": i, "project_dir": cwd},
        });
        put(&root.join("library").join("swarm").join(format!("{id}.json")), &serde_json::to_string_pretty(&v)?)?;
        // Jobs done several times have their chats too, so a project can show them as one line.
        if again {
            let mut log = Log::at(&root.join("home").join(".claude"), &cwd, &uuid(id));
            log.title(title);
            log.user(m["goal"].as_str().unwrap_or(""), began);
            log.answer(m["result"].as_str().unwrap_or(""), ended);
            log.save(ended)?;
        }
    }
    Ok(())
}

/// Real repositories, so builders get a worktree. Without git the demo simply has no builders.
fn make_repos(root: &Path) {
    let one = |slug: &str| {
        let dir = root.join("home").join("code").join(slug);
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "."],
            &["-c", "user.name=Demo", "-c", "user.email=demo@example.com", "commit", "-q", "-m", "The invented starting point"],
        ] {
            let done = std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "core.autocrlf=false", "-c", "gc.auto=0"]).args(args).stdin(std::process::Stdio::null()).output();
            if !done.is_ok_and(|o| o.status.success()) {
                return;
            }
        }
    };
    std::thread::scope(|s| {
        for slug in ["crumbledesk", "tandemoose", "ploverbell"] {
            s.spawn(move || one(slug));
        }
    });
}

// ---------------------------------------------------------------- chat logs, as Claude Code writes them

/// The invented result of a job the demo starts by itself.
fn invented(title: &str) -> Option<String> {
    let all: Vec<Value> = serde_json::from_str(LAUNCHES).ok()?;
    let t = all.iter().filter_map(|l| l["tasks"].as_array()).flatten().find(|t| t["title"] == title)?;
    t["result"].as_str().map(str::to_owned)
}

fn digest(s: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The same name always gives the same id, so links in a video keep working.
fn uuid(name: &str) -> String {
    let h = digest(name);
    format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32])
}

/// How Claude Code names the folder of a project's chats.
fn folder_name(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

struct Log {
    path: PathBuf,
    session: String,
    cwd: PathBuf,
    sub: bool,
    lines: String,
    n: usize,
}

impl Log {
    fn chat(home: &Path, slug: &str, title: &str) -> Log {
        Log::at(&home.join(".claude"), &home.join("code").join(slug), &uuid(title))
    }

    fn at(claude: &Path, cwd: &Path, session: &str) -> Log {
        let path = claude.join("projects").join(folder_name(cwd)).join(format!("{session}.jsonl"));
        Log { path, session: session.to_owned(), cwd: cwd.to_owned(), sub: false, lines: String::new(), n: 0 }
    }

    fn agent(&self, name: &str) -> Log {
        let path = self.path.with_extension("").join("subagents").join(format!("agent-a{}.jsonl", &digest(name)[..16]));
        Log { path, session: self.session.clone(), cwd: self.cwd.clone(), sub: true, lines: String::new(), n: 0 }
    }

    fn line(&mut self, v: Value) {
        self.lines.push_str(&v.to_string());
        self.lines.push('\n');
    }

    fn title(&mut self, t: &str) {
        self.line(json!({"type": "custom-title", "customTitle": t, "sessionId": self.session}));
    }

    fn said(&mut self, kind: &str, at: i64, message: Value) {
        self.line(json!({"type": kind, "sessionId": self.session, "isSidechain": self.sub, "cwd": self.cwd, "timestamp": iso(at), "message": message}));
    }

    fn user(&mut self, text: &str, at: i64) {
        self.said("user", at, json!({"role": "user", "content": text}));
    }

    fn assistant(&mut self, content: Value, stop: &str, at: i64) {
        self.n += 1;
        let id = format!("msg_{}_{}", &digest(&self.path.to_string_lossy())[..8], self.n);
        // Invented like everything here, and lively enough to see the meters move.
        let out = 60 + (self.n * 97) % 240;
        self.said("assistant", at, json!({"id": id, "role": "assistant", "model": "demo", "stop_reason": stop, "content": content, "usage": {"input_tokens": 900 + 350 * self.n, "output_tokens": out}}));
    }

    fn call(&mut self, tool: &str, target: &str, say: &str, at: i64) -> String {
        let id = format!("toolu_{}_{}", &digest(&self.path.to_string_lossy())[..8], self.n + 1);
        let mut content = vec![json!({"type": "tool_use", "id": id, "name": tool, "input": input(tool, target, &self.cwd)})];
        if !say.is_empty() {
            content.insert(0, json!({"type": "text", "text": say}));
        }
        self.assistant(json!(content), "tool_use", at);
        id
    }

    fn result(&mut self, id: &str, text: &str, at: i64) {
        self.said("user", at, json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": text}]}));
    }

    fn answer(&mut self, text: &str, at: i64) {
        self.assistant(json!([{"type": "text", "text": text}]), "end_turn", at);
    }

    /// Appends what is new.
    fn flush(&mut self) -> std::io::Result<()> {
        std::fs::create_dir_all(self.path.parent().unwrap_or(Path::new(".")))?;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        f.write_all(self.lines.as_bytes())?;
        self.lines.clear();
        Ok(())
    }

    /// Writes an old chat, with the file date it would have.
    fn save(&mut self, at: i64) -> std::io::Result<()> {
        self.flush()?;
        let when = std::time::UNIX_EPOCH + Duration::from_secs(at.max(0) as u64);
        std::fs::File::options().append(true).open(&self.path)?.set_modified(when)
    }
}

fn input(tool: &str, target: &str, cwd: &Path) -> Value {
    match tool {
        "Read" | "Edit" | "Write" => json!({"file_path": cwd.join(target)}),
        "Bash" => json!({"command": target}),
        "Grep" | "Glob" => json!({"pattern": target}),
        "Skill" => json!({"skill": target}),
        _ => json!({"description": target}),
    }
}

// ---------------------------------------------------------------- the live cast

#[derive(Deserialize, Clone)]
struct Step {
    tool: String,
    target: String,
    say: String,
}

#[derive(Deserialize, Clone)]
struct Extra {
    #[serde(rename = "type")]
    kind: String,
    description: String,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Question {
    question: String,
    options: Vec<String>,
}

#[derive(Deserialize)]
struct Scene {
    project: String,
    title: String,
    /// `work` never ends, `ask` waits for an answer, `turn` has finished its turn.
    kind: String,
    you: String,
    steps: Vec<Step>,
    ask: Option<Question>,
    answer: Option<String>,
    subs: Vec<Extra>,
}

/// One agent, writing its log a line at a time.
struct Player {
    log: Log,
    steps: Vec<Step>,
    next: usize,
    open: Option<String>,
    due: Instant,
    pace: u64,
    /// A sub-agent stops after its last step; a chat starts over.
    ends: bool,
    over: Option<Instant>,
}

impl Player {
    fn new(log: Log, steps: Vec<Step>, pace: u64, ends: bool) -> Player {
        Player { log, steps, next: 0, open: None, due: Instant::now(), pace, ends, over: None }
    }

    fn step(&mut self, at: i64) {
        if let Some(id) = self.open.take() {
            self.log.result(&id, "ok", at);
            self.next += 1;
            return;
        }
        if self.next >= self.steps.len() {
            if self.ends {
                self.log.answer("Done. I handed back what I found.", at);
                self.over = Some(Instant::now());
                return;
            }
            self.next = 0;
        }
        let s = self.steps[self.next].clone();
        self.open = Some(self.log.call(&s.tool, &s.target, &s.say, at));
    }

    fn tick(&mut self, now: i64) {
        if self.over.is_some() || self.due > Instant::now() {
            return;
        }
        self.step(now);
        // A command takes longer than a look at a file. No two gaps are the same.
        let slow = self.open.is_some() && self.steps.get(self.next).is_some_and(|s| s.tool == "Bash");
        let gap = self.pace + (self.log.n as u64 * 7919) % 2300 + if slow { 4000 } else { 0 };
        self.due = Instant::now() + Duration::from_millis(gap);
        // The demo folder is gone or full: nothing to do about it here.
        let _ = self.log.flush();
    }
}

struct Stage {
    /// Chats that keep working, each with the helpers it can call and how many it has called.
    work: Vec<(Player, Vec<Extra>, usize, Vec<Player>)>,
    /// Chats that wait for the owner: they say it again before it gets old.
    still: Vec<(Scene, Log)>,
    asked: Instant,
    /// What the owner answered (src/answers.rs).
    answers: PathBuf,
}

impl Stage {
    /// The cast at the moment the curtain opens: mid-work, with some minutes behind them.
    fn set(home: &Path, now: i64) -> Result<Stage> {
        let mut stage = Stage { work: vec![], still: vec![], asked: Instant::now(), answers: home.with_file_name("library").join("answers.json") };
        for s in serde_json::from_str::<Vec<Scene>>(STAGE)? {
            let mut log = Log::chat(home, &s.project, &s.title);
            log.title(&s.title);
            if s.kind != "work" {
                Stage::wait(&s, &mut log, now - 240);
                log.save(now - 90)?;
                stage.still.push((s, log));
                continue;
            }
            log.user(&s.you, now - 700);
            let mut lead = Player::new(log, s.steps.clone(), 3200, false);
            let back = |p: &mut Player, from: i64, n: i64| (0..n).for_each(|i| p.step(now - from + i * from / n));
            back(&mut lead, 690, 34);
            lead.log.flush()?;
            let mut subs = Vec::new();
            for i in 0..s.subs.len().min(3) {
                let mut p = Stage::helper(&lead.log, &s.subs, i, now - 200)?;
                back(&mut p, 190 - 40 * i as i64, 5 - i as i64);
                p.log.flush()?;
                subs.push(p);
            }
            let called = subs.len();
            stage.work.push((lead, s.subs, called, subs));
        }
        Ok(stage)
    }

    fn helper(lead: &Log, cast: &[Extra], n: usize, at: i64) -> Result<Player> {
        let e = &cast[n % cast.len()];
        let mut log = lead.agent(&format!("{}{n}", e.description));
        put(&log.path.with_extension("meta.json"), &json!({"agentType": e.kind, "description": e.description}).to_string())?;
        log.user(&e.description, at);
        Ok(Player::new(log, e.steps.clone(), 2300 + 500 * (n as u64 % 3), true))
    }

    fn wait(s: &Scene, log: &mut Log, from: i64) {
        log.user(&s.you, from);
        let mut at = from;
        for t in &s.steps {
            let id = log.call(&t.tool, &t.target, &t.say, at + 20);
            log.result(&id, "ok", at + 30);
            at += 30;
        }
        if let Some(q) = &s.ask {
            let id = format!("toolu_ask_{from}");
            let options: Vec<Value> = q.options.iter().map(|o| json!({"label": o})).collect();
            log.assistant(json!([{"type": "tool_use", "id": id, "name": "AskUserQuestion", "input": {"questions": [{"question": q.question, "options": options}]}}]), "tool_use", at + 30);
        }
        if let Some(a) = &s.answer {
            log.answer(a, at + 30);
        }
    }

    fn play(mut self) {
        loop {
            std::thread::sleep(Duration::from_millis(300));
            let now = briefs::now_unix();
            for (lead, cast, called, subs) in &mut self.work {
                lead.tick(now);
                subs.iter_mut().for_each(|p| p.tick(now));
                // The next helper comes when one has been gone for a while.
                if let Some(i) = subs.iter().position(|p| p.over.is_some_and(|t| t.elapsed() > Duration::from_secs(20))) {
                    subs.remove(i);
                    if let Ok(p) = Stage::helper(&lead.log, cast, *called, now) {
                        subs.push(p);
                        *called += 1;
                    }
                }
            }
            if self.asked.elapsed() > Duration::from_secs(15 * 60) {
                self.asked = Instant::now();
                // Not when the owner has answered: a question does not come back by itself.
                let answered = std::fs::read_to_string(&self.answers).unwrap_or_default();
                for (s, log) in self.still.iter_mut().filter(|(_, log)| !answered.contains(&log.session)) {
                    Stage::wait(s, log, now - 90);
                    let _ = log.flush();
                }
            }
        }
    }
}

/// Starts a small swarm now and then, through the same address the web app uses.
async fn direct(site: Router, hurry: PathBuf) {
    let mut launches: Vec<Value> = serde_json::from_str(LAUNCHES).unwrap_or_default();
    // What such a job will find is for the scripted agent (`invented`), not for the server.
    launches.iter_mut().filter_map(|l| l["tasks"].as_array_mut()).flatten().filter_map(Value::as_object_mut).for_each(|t| drop(t.remove("result")));
    for (i, l) in launches.iter().cycle().take(6).enumerate() {
        tokio::time::sleep(Duration::from_secs(if i == 0 { 15 } else { 240 })).await;
        if hurry.exists() {
            return;
        }
        let req = Request::builder().method(Method::POST).uri("/api/swarm/launch").header(header::HOST, "localhost").header(header::CONTENT_TYPE, "application/json").body(Body::from(l.to_string()));
        let Ok(mut req) = req else { return };
        req.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 0))));
        let _ = tower::ServiceExt::oneshot(site.clone(), req).await;
    }
}

// ---------------------------------------------------------------- in front of the web app

struct Front {
    /// Paths of this computer and what is shown instead: a user name does not belong in a video.
    paths: Vec<(String, String)>,
    bearer: HeaderValue,
    hosts: [String; 2],
}

/// The usual web app, signed in, marked as a demo, and only for this computer.
fn router(inner: Router, root: &Path, port: u16, token: &str) -> Router {
    let mut paths = Vec::new();
    for (dir, shown) in [(root.join("home"), "~"), (root.to_owned(), "~/arqab-demo")] {
        let plain = dir.to_string_lossy().into_owned();
        let forward = plain.replace('\\', "/");
        for p in [plain.replace('\\', "\\\\"), plain, forward.to_lowercase(), forward, folder_name(&dir)] {
            paths.push((p, shown.to_owned()));
        }
    }
    let front = Front { paths, bearer: HeaderValue::from_str(&format!("Bearer {token}")).expect("a token is plain hex"), hosts: [format!("localhost:{port}"), format!("127.0.0.1:{port}")] };
    inner.layer(middleware::from_fn_with_state(Arc::new(front), stand_in_front))
}

impl Front {
    fn tidy(&self, text: &str) -> String {
        let mut out = text.replace("\"engine\":\"claude\"", "\"engine\":\"demo\"");
        for (real, shown) in &self.paths {
            if out.contains(real.as_str()) {
                out = out.replace(real.as_str(), shown);
            }
        }
        out
    }
}

async fn stand_in_front(State(f): State<Arc<Front>>, mut req: Request, next: Next) -> Response {
    // No sign-in here, so nobody but a page of this very address gets in.
    let (host, site) = {
        let get = |k: &str| req.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        (get("host"), get("sec-fetch-site"))
    };
    if host != "localhost" && !f.hosts.contains(&host) {
        return (StatusCode::FORBIDDEN, "The demo only answers on localhost.").into_response();
    }
    let path = req.uri().path().to_owned();
    if path.starts_with("/api/") && !matches!(site.as_str(), "" | "same-origin" | "none") {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "This request came from another page, so Arqab ignored it."}))).into_response();
    }
    match path.as_str() {
        // Sample answers for work on the screens. They are built in, but they are not the demo's.
        p if p.starts_with("/fixtures") => return StatusCode::NOT_FOUND.into_response(),
        "/login" => return Redirect::to("/").into_response(),
        "/demo/mark.css" => return ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], MARK_CSS).into_response(),
        "/api/engines" => return Json(json!([engine()])).into_response(),
        "/api/engines/check" => return Json(engine()).into_response(),
        "/api/jarvis/say" => {
            // Whatever engine the page remembers, the script answers.
            let (mut parts, body) = req.into_parts();
            let Ok(bytes) = axum::body::to_bytes(body, 1 << 20).await else { return StatusCode::PAYLOAD_TOO_LARGE.into_response() };
            let bytes = match serde_json::from_slice::<Value>(&bytes) {
                Ok(Value::Object(mut o)) => {
                    o.insert("engine".into(), json!("claude"));
                    Bytes::from(Value::Object(o).to_string())
                }
                _ => bytes,
            };
            parts.headers.remove(header::CONTENT_LENGTH);
            req = Request::from_parts(parts, Body::from(bytes));
        }
        _ => {}
    }
    req.headers_mut().insert(header::AUTHORIZATION, f.bearer.clone());
    let res = next.run(req).await;
    let kind = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    let (mut parts, body) = res.into_parts();
    if kind.starts_with("text/event-stream") {
        return Response::from_parts(parts, Body::from_stream(Tidied { body: body.into_data_stream(), front: f }));
    }
    let page = kind.starts_with("text/html");
    if !page && !kind.starts_with("application/json") {
        return Response::from_parts(parts, body);
    }
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let mut text = f.tidy(&String::from_utf8_lossy(&bytes));
    if page {
        text = text.replacen("</head>", "<link rel=\"stylesheet\" href=\"/demo/mark.css\"></head>", 1);
        text = text.replacen("<body>", "<body data-demo><p class=\"demo-mark\">Demo<span>: all invented</span></p>", 1);
    }
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(text))
}

fn engine() -> Value {
    json!({"id": "demo", "name": "Demo script", "state": "ready", "detail": "Answers come from a script. No AI account is used.", "fix": null, "checked_at": briefs::now_unix()})
}

/// A stream of events with the same changes. Each event arrives in one piece.
struct Tidied {
    body: axum::body::BodyDataStream,
    front: Arc<Front>,
}

impl futures_core::Stream for Tidied {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        let next = std::pin::Pin::new(&mut self.body).poll_next(cx);
        next.map(|o| o.map(|r| r.map(|b| std::str::from_utf8(&b).map(|t| Bytes::from(self.front.tidy(t))).unwrap_or(b))))
    }
}

// ---------------------------------------------------------------- the scripted Claude

/// The demo folder, when this process was started as its `bin/claude`.
fn stage_door() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let root = me.parent()?.parent()?;
    (me.file_stem()? == "claude" && root.join(MARKER).is_file()).then(|| root.to_owned())
}

/// Plays one run of `claude -p` and says true, or says false when this is Arqab itself.
/// Called before anything else in `main`.
pub fn act() -> bool {
    let Some(root) = stage_door() else { return false };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let hurry = root.join(HURRY).exists();
    if has("--json-schema") {
        let _ = std::io::stdin().read_to_string(&mut String::new());
        emit(json!({"type": "result", "subtype": "success", "is_error": false, "structured_output": {"pass": true, "reasons": []}, "total_cost_usd": 0.0, "usage": {"input_tokens": 0, "output_tokens": 0}}));
    } else if has("--input-format") {
        converse(hurry);
    } else {
        work(&args, hurry);
    }
    true
}

fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    // Whoever listened may have stopped listening.
    let _ = writeln!(out, "{v}").and_then(|_| out.flush());
}

fn end(text: &str, turns: usize) {
    emit(json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": turns, "result": text, "total_cost_usd": 0.0, "usage": {"input_tokens": 0, "output_tokens": text.len() / 4}}));
}

#[derive(Deserialize)]
struct Line {
    any: Vec<String>,
    say: String,
    more: String,
    uses: Vec<String>,
    /// Words that must stand in what Arqab sent along, so the script never says what is over.
    #[serde(default)]
    needs: String,
}

/// `{now}`, `{goal}` and `{next}` in the script, as the prompt has them this minute.
fn live(prompt: &str, text: &str) -> String {
    let sum = |from: &str, to: &str| between(prompt, from, to).map(|s| s.trim().replace("EUR", "euros")).filter(|s| s.len() < 40).unwrap_or_else(|| "an amount I don't know".into());
    let next = between(prompt, "next step in the owner's plan, before any move on Money\">\n", "\n</data>").unwrap_or("Nothing is open there.");
    text.replace("{now}", &sum("MRR now, from won deals: ", ".\n")).replace("{goal}", &sum("Goal: ", " a month")).replace("{next}", next)
}

/// One spoken answer.
fn converse(hurry: bool) {
    let mut line = String::new();
    // Started ahead of time, it may wait here for minutes, or for ever.
    if std::io::stdin().lock().read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let prompt = serde_json::from_str::<Value>(&line).ok().and_then(|v| v.pointer("/message/content/0/text")?.as_str().map(str::to_owned)).unwrap_or_default();
    let text = reply(&prompt);
    let mut piece = String::new();
    for c in text.chars() {
        piece.push(c);
        if c == ' ' || c == '\n' {
            emit(json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": piece}}}));
            piece.clear();
            if !hurry {
                std::thread::sleep(Duration::from_millis(28));
            }
        }
    }
    if !piece.is_empty() {
        emit(json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": piece}}}));
    }
    end(&text, 1);
}

fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let rest = &text[text.find(from)? + from.len()..];
    Some(&rest[..rest.find(to).unwrap_or(rest.len())])
}

/// The ten letters after `ACT-` or `USED-` that make a line count.
fn nonce<'a>(prompt: &'a str, mark: &str) -> Option<&'a str> {
    prompt.match_indices(mark).find_map(|(i, _)| prompt.get(i + mark.len()..i + mark.len() + 10).filter(|n| n.bytes().all(|b| b.is_ascii_hexdigit())))
}

fn reply(prompt: &str) -> String {
    let Some(at) = prompt.rfind("The owner says: ") else { return "OK".into() };
    let told = &prompt[at..];
    let words = between(told, "The owner says: ", "\n\n").unwrap_or("").trim().to_owned();
    if let Some(n) = nonce(told, "ACT-") {
        return propose(prompt, told, &words, n);
    }
    // `[3] Tandemoose: Current state (brief, ...): text`
    let notes: Vec<(&str, &str)> = prompt[..at].lines().filter_map(|l| l.strip_prefix('[')?.split_once("] ")).filter(|(n, _)| n.parse::<u32>().is_ok()).collect();
    let heard = format!(" {} ", words.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " "));
    let script: Vec<Line> = serde_json::from_str(ANSWERS).unwrap_or_default();
    let hit = script.iter().filter(|l| prompt[..at].contains(&l.needs)).find(|l| l.any.iter().any(|a| heard.contains(&format!(" {} ", a.trim()))));
    let mut used: Vec<&str> = Vec::new();
    let mut text = match hit {
        Some(l) => {
            for u in &l.uses {
                used.extend(notes.iter().filter(|(_, t)| t.to_lowercase().contains(u.as_str())).map(|(n, _)| *n).take(1));
            }
            live(&prompt[..at], &if l.more.is_empty() { l.say.clone() } else { format!("{}\n---\n{}", l.say, l.more) })
        }
        None => match notes.first() {
            Some((n, t)) => {
                used.push(n);
                format!("My script has no line for that, because this is the demo. The closest thing in the notes: {}", t.split_once("): ").map_or(*t, |x| x.1))
            }
            None => "My script has no line for that, because this is the demo. Ask me what is blocking Tandemoose, or how far we are from the goal.".into(),
        },
    };
    used.dedup();
    if let Some(n) = nonce(told, "USED-").filter(|_| !used.is_empty()) {
        text += &format!("\nUSED-{n} {}", used.join(","));
    }
    text
}

/// An order: who would do what, and the line the owner then says yes to.
fn propose(prompt: &str, told: &str, words: &str, nonce: &str) -> String {
    const SIDES: [(&str, &str); 5] = [
        ("Read what is there", "Read the project's files and list what matters for this, with the line it stands on."),
        ("Find what is missing", "Look for what the notes and files do not answer, and say what would settle it."),
        ("Draft the result", "Write a first version the owner can use today."),
        ("Look for what speaks against it", "Collect every reason in the files why this could be a mistake."),
        ("Say it in one page", "Sum it up on one page: result, evidence, next move."),
    ];
    let n = between(told, "exactly ", " agent").map_or(2, |w| w.trim().parse().unwrap_or_else(|_| ["one", "two", "three", "four", "five"].iter().position(|x| *x == w.trim()).map_or(2, |i| i + 1))).clamp(1, SIDES.len());
    let project = between(prompt, "so use ", " as the project");
    let agents: Vec<Value> = SIDES[..n].iter().map(|(t, g)| json!({"title": t, "goal": format!("The owner said: {words} Your part: {g}"), "role": null, "project": project})).collect();
    let title: String = words.split_whitespace().take(9).collect::<Vec<_>>().join(" ");
    let who = if n == 1 { "One agent reads the files and reports back.".to_owned() } else { format!("One agent reads what is there, {}.", ["", "the other looks for what is missing", "one looks for what is missing, and one drafts the result", "and the others each take another side", "and the others each take another side"][n - 1]) };
    format!("{who}\nACT-{nonce} {}", json!({"kind": "mission", "title": title, "agents": agents}))
}

/// One mission: it reads the invented files of its folder, for real, and quotes them.
fn work(args: &[String], hurry: bool) {
    let after = |a: &str| args.iter().position(|x| x == a).and_then(|i| args.get(i + 1)).cloned();
    let (Some(session), Ok(cwd)) = (after("--session-id"), std::env::current_dir()) else { return };
    let mut prompt = String::new();
    let _ = std::io::stdin().read_to_string(&mut prompt);
    let title = prompt.lines().next().unwrap_or("Mission").trim().to_owned();
    let builds = after("--permission-mode").as_deref() == Some("acceptEdits");
    let pause = |ms: u64| std::thread::sleep(Duration::from_millis(if hurry { 5 } else { ms }));
    let claude = std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(|| cwd.clone(), PathBuf::from);
    let mut log = Log::at(&claude, &cwd, &session);
    log.user(&title, briefs::now_unix());
    let _ = log.flush();
    emit(json!({"type": "system", "subtype": "init", "model": "demo script", "session_id": session}));

    let mut turns = 0;
    // The log and the stream say the same, as with the real program.
    let mut play = |log: &mut Log, tool: &str, target: &str, say: &str, result: &str, ms: u64| {
        turns += 1;
        let id = log.call(tool, target, say, briefs::now_unix());
        let _ = echo(log);
        pause(ms);
        log.result(&id, result, briefs::now_unix());
        let _ = echo(log);
        pause(1200);
    };
    // Its own folder first; without a project, the briefs it was given.
    let places: Vec<PathBuf> = std::iter::once(cwd.clone()).chain(after("--add-dir").map(PathBuf::from)).collect();
    let mut quotes: Vec<(String, usize, String)> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    places.iter().for_each(|p| texts(p, 2, &mut files));
    play(&mut log, "Glob", "**/*", "First, what is in this folder.", "ok", 900);
    for (i, f) in files.iter().take(5).enumerate() {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        let shown = f.strip_prefix(&cwd).unwrap_or(f).to_string_lossy().replace('\\', "/");
        play(&mut log, "Read", &shown, ["", "That is the part that matters.", "", "This agrees with the first file.", ""][i], "ok", 2600 + 700 * i as u64);
        let good = |l: &&str| l.chars().count() > 24 && !l.contains("http") && l.ends_with('.');
        let start = if text.starts_with("---") { text[3..].find("---").map_or(0, |i| i + 6) } else { 0 };
        if let Some(line) = text[start..].lines().map(str::trim).find(good) {
            let n = text.lines().position(|l| l.trim() == line).map_or(1, |n| n + 1);
            quotes.push((shown, n, line.to_owned()));
        }
    }
    play(&mut log, "Grep", "TODO|decide|wait", "Now what is still open.", "ok", 2200);
    let found: String = quotes.iter().map(|(p, n, q)| format!("- {} (`{p}`, line {n})\n", q.trim_start_matches(['/', '-', ' ']))).collect();
    let mut answer = if builds {
        let line = "\n## Next\n\nThis line was written by a scripted agent in the demo.\n";
        let wrote = std::fs::OpenOptions::new().append(true).open(cwd.join("README.md")).and_then(|mut f| f.write_all(line.as_bytes())).is_ok();
        play(&mut log, "Edit", "README.md", "I'll add it to the readme.", "ok", 2400);
        format!("## {title}\n\n{} The change is untested; `npm test` would test it.\n\nWhat I read first:\n\n{found}", if wrote { "I added a section to `README.md` in my own copy." } else { "I could not write to `README.md`." })
    } else if let Some(told) = invented(&title) {
        format!("{told}\n")
    } else {
        format!("## {title}\n\nWhat the files say:\n\n{}\n## Next move\n\nRead these lines and decide whether they answer the question.\n", if found.is_empty() { "- not found\n".into() } else { found })
    };
    answer += "\nThis is the demo: a script wrote this, and the files are invented. No AI was asked.";
    let _ = echo_answer(&mut log, &answer);
    if !builds && !quotes.is_empty() {
        let list: Vec<Value> = quotes.iter().map(|(p, n, q)| json!({"path": p, "line": n, "quote": q})).collect();
        answer += &format!("\n\n```evidence\n{}\n```", json!(list));
    }
    end(&answer, turns + 1);
}

/// Sends the lines waiting in the log to whoever started us, then writes them down.
fn echo(log: &mut Log) -> std::io::Result<()> {
    log.lines.lines().filter_map(|l| serde_json::from_str(l).ok()).for_each(emit);
    log.flush()
}

fn echo_answer(log: &mut Log, text: &str) -> std::io::Result<()> {
    log.answer(text, briefs::now_unix());
    echo(log)
}

/// Text files in a folder, the readme first.
fn texts(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))).collect();
    found.sort_by_key(|p| (p.is_dir(), !p.ends_with("README.md"), p.clone()));
    for p in found {
        if p.is_dir() && depth > 0 {
            texts(&p, depth - 1, out);
        } else if p.extension().is_some_and(|e| e == "md" || e == "js") {
            out.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arqab-demo-test-{name}-{:x}", rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every path in the settings, whatever field it is in, also in fields added later.
    #[test]
    fn every_folder_in_the_settings_is_inside_the_demo() {
        fn walk(v: &toml::Value, at: &str, root: &Path, seen: &mut usize) {
            match v {
                toml::Value::Table(t) => t.iter().for_each(|(k, v)| walk(v, k, root, seen)),
                toml::Value::Array(a) => a.iter().for_each(|v| walk(v, at, root, seen)),
                toml::Value::String(s) if s.contains(['/', '\\']) => {
                    *seen += 1;
                    assert!(Path::new(s).starts_with(root), "{at} = {s}");
                }
                _ => {}
            }
        }
        let root = std::env::temp_dir().join("arqab-demo-x");
        let cfg = settings(&root, 1);
        let mut seen = 0;
        walk(&toml::Value::try_from(&cfg).unwrap(), "", &root, &mut seen);
        assert!(seen >= 9, "only {seen} paths looked at");
        // Empty would mean "look in the usual places".
        assert!(!cfg.desktop_dirs.is_empty() && !cfg.project_roots.is_empty() && !cfg.skill_targets.is_empty());
        assert!(cfg.public_origin.is_none() && cfg.bind == "127.0.0.1");
    }

    /// The demo moves these few places. A new one would need the same care, so it fails here first.
    #[test]
    fn nothing_else_asks_the_system_where_the_owner_lives() {
        const KNOWN: [(&str, &str); 7] = [
            ("config.rs", "T3CODE_HOME"),
            ("config.rs", "dirs::home_dir"),
            ("config.rs", "ARQAB_HOME"),
            ("desktop.rs", "dirs::config_dir()"),
            ("desktop.rs", "dirs::data_local_dir()"),
            ("engines.rs", "LOCALAPPDATA"),
            ("demo.rs", ""),
        ];
        let mut files = Vec::new();
        for d in ["src", "src/sources"] {
            files.extend(std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(d)).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rs")));
        }
        assert!(files.len() > 20);
        for f in files {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
            let code = text.split("\n#[cfg(test)]\n").next().unwrap();
            for (n, l) in code.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
                let asks = ["dirs::", "home_dir", "temp_dir(", "env::var"].iter().any(|w| l.contains(w)) && !["\"PATH\"", "\"SystemRoot\"", "vars_os()"].iter().any(|w| l.contains(w));
                assert!(!asks || KNOWN.iter().any(|(file, what)| *file == name && l.contains(what)), "{name}:{} asks for a place the demo does not move: {l}", n + 1);
            }
        }
    }

    #[test]
    fn only_a_demo_folder_is_emptied() {
        let d = folder("empty");
        std::fs::write(d.join("thesis.txt"), "years of work").unwrap();
        assert!(empty(&d).unwrap_err().to_string().contains("left alone"));
        assert!(d.join("thesis.txt").exists() && !d.join(MARKER).exists());
        std::fs::remove_file(d.join("thesis.txt")).unwrap();
        empty(&d).unwrap();
        std::fs::create_dir(d.join("home")).unwrap();
        std::fs::write(d.join("home").join("x"), "").unwrap();
        empty(&d).unwrap();
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn dates_move_with_the_day() {
        let t = 1_800_000_000;
        assert_eq!(iso(t), "2027-01-15T08:00:00Z");
        assert_eq!(fill("a {{d-1}} b {{t-0.5}} {{u+1}} {{home}} {{what}}", Path::new("/h"), t), "a 2027-01-14 b 2027-01-14T20:00:00Z 1800086400 /h {{what}}");
        assert!(!Seed::iter().any(|n| fill(std::str::from_utf8(&Seed::get(&n).unwrap().data).unwrap(), Path::new("/h"), t).contains("{{")));
    }

    #[test]
    fn answers_come_from_the_script_and_name_their_notes() {
        let ask = |q: &str| reply(&format!("[1] Gribbleplum: Next (brief): decide\n[2] Tandemoose (brief): hours\n\nThe owner says: {q}\n\nAfter the answer write USED-0123456789 and the numbers."));
        assert!(ask("What's blocking Tandemoose?").ends_with("\nUSED-0123456789 2,1"), "{}", ask("What's blocking Tandemoose?"));
        // What is over is not said any more, and the numbers are the ones of this minute.
        let guild = |told: &str| reply(&format!("{told}\nMRR now, from won deals: 4,130 EUR.\nGoal: 12,000 EUR a month by 2027-06-15\n\nThe owner says: how far are we, and the guild?\n\nx"));
        assert!(guild("- Send the Flourwhisk Guild their group price, 40 min").contains("largest open deal"));
        assert!(!guild("").contains("open deal") && guild("").contains("settled"));
        assert!(reply("MRR now, from won deals: 4,130 EUR.\nGoal: 12,000 EUR a month\n\nThe owner says: how far are we\n\nx").contains("at 4,130 euros a month, and the goal is 12,000 euros"));
        let odd = ask("What is the capital of Peru?");
        assert!(odd.contains("no line for that") && odd.contains("decide"), "{odd}");
        assert_eq!(reply("Reply with the single word OK."), "OK");
        let order = reply("This is about the project crumbledesk. Its folder is here, so use crumbledesk as the project where files matter.\nThe owner says: put two agents on it\n\nThis is an order for exactly two agents.\nACT-0123456789 {..}");
        let act: Value = serde_json::from_str(order.split("ACT-0123456789 ").nth(1).unwrap()).unwrap();
        assert_eq!((act["agents"].as_array().unwrap().len(), act["agents"][0]["project"].as_str()), (2, Some("crumbledesk")));
    }

    #[test]
    fn no_path_of_this_computer_is_shown() {
        let root = PathBuf::from(if cfg!(windows) { "C:\\Users\\Someone\\AppData\\arqab-demo-1" } else { "/home/someone/arqab-demo-1" });
        let mut f = Front { paths: vec![], bearer: HeaderValue::from_static("x"), hosts: Default::default() };
        for (dir, shown) in [(root.join("home"), "~"), (root.clone(), "~/arqab-demo")] {
            let plain = dir.to_string_lossy().into_owned();
            f.paths.push((plain.replace('\\', "\\\\"), shown.into()));
            f.paths.push((plain, shown.into()));
        }
        let shown = f.tidy(&json!({"a": root.join("home").join("code"), "b": root.join("library"), "engine": "claude"}).to_string());
        assert!(!shown.to_lowercase().contains("someone") && shown.contains("\"engine\":\"demo\""), "{shown}");
        assert!(serde_json::from_str::<Value>(&shown).is_ok(), "{shown}");
    }
}
