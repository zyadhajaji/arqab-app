//! The three assistants Arqab can think with: Claude Code, Codex and Grok, each through its
//! own command line and the owner's own subscription. No keys, no network code here.
//!
//! `run` sends one prompt to one of them and streams the text back. They get no tools that
//! change anything. The prompt never goes on a command line, no shell is involved, and
//! dropping the future ends the whole process tree.
//!
//! State is honest: a login on disk proves nothing, so an engine is "ready" only after it
//! really answered, and every real answer or failure updates that.
//!
//! Claude is kept warm: one process is started ahead and waits for its prompt. It is used
//! for one prompt only, so nothing said in one turn can leak into the next.

use crate::swarm::{command, find_claude, Tree};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::UnboundedSender;

/// Measured on one Windows PC with a real question: asked not to think first, it mostly
/// doesn't, and its first word comes after 0.6 to 1.6 s. Haiku still thinks and takes 2.3
/// to 5.2 s (docs/API-V2.md).
pub const FAST: &str = "sonnet";
const CLAUDE_MODELS: [&str; 3] = ["sonnet", "haiku", "opus"];
/// A warm process holds memory, so it goes when nobody has talked for this long.
const WARM_FOR: Duration = Duration::from_secs(10 * 60);
/// An answer this old no longer proves an engine works.
const READY_FOR: i64 = 24 * 3600;
const LINE_MAX: usize = 4000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Engine {
    Claude,
    Codex,
    Grok,
}

pub const ALL: [Engine; 3] = [Engine::Claude, Engine::Codex, Engine::Grok];

impl Engine {
    pub fn id(self) -> &'static str {
        match self {
            Engine::Claude => "claude",
            Engine::Codex => "codex",
            Engine::Grok => "grok",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Engine::Claude => "Claude",
            Engine::Codex => "Codex",
            Engine::Grok => "Grok",
        }
    }

    /// `codex`, or `claude:opus` for another Claude model.
    pub fn parse(s: &str) -> Option<(Engine, Option<&'static str>)> {
        let (id, model) = s.split_once(':').map_or((s, None), |(a, b)| (a, Some(b)));
        let engine = ALL.into_iter().find(|e| e.id() == id)?;
        match model {
            None => Some((engine, None)),
            Some(m) if engine == Engine::Claude => Some((engine, Some(CLAUDE_MODELS.into_iter().find(|c| *c == m)?))),
            Some(_) => None,
        }
    }

    /// Codex starts slower and sends its answer in one piece.
    fn patience(self) -> Duration {
        Duration::from_secs(if self == Engine::Claude { 45 } else { 90 })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Ready,
    SignedOut,
    Missing,
    Unchecked,
    Error,
}

impl State {
    fn id(self) -> &'static str {
        match self {
            State::Ready => "ready",
            State::SignedOut => "signed_out",
            State::Missing => "missing",
            State::Unchecked => "unchecked",
            State::Error => "error",
        }
    }
}

/// Why there is no answer, in words for the owner, and the command that repairs it.
#[derive(Clone, Debug)]
pub struct Trouble {
    pub state: State,
    pub message: String,
    pub fix: Value,
}

#[derive(Clone, Debug, Default)]
pub struct Done {
    pub cost: Option<f64>,
    /// Tokens the engine read, all kinds together.
    pub tokens_in: Option<u64>,
}

#[derive(Clone)]
struct Verdict {
    state: State,
    detail: String,
    at: i64,
}

/// A program played by the tests instead of the real one.
#[derive(Clone)]
struct Fake {
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
}

pub struct Engines {
    /// What Claude is told before every prompt; the others get it in front of the prompt.
    system: &'static str,
    /// An empty folder the engines run in, and the one for their temporary files.
    desk: PathBuf,
    tmp: PathBuf,
    known: Mutex<HashMap<Engine, Verdict>>,
    warm: Mutex<Option<Running>>,
    fakes: Mutex<HashMap<Engine, Option<Fake>>>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Engines {
    pub fn new(library: &Path, system: &'static str) -> Engines {
        let library = std::path::absolute(library).unwrap_or_else(|_| library.to_owned());
        let tmp = library.join("tmp");
        Engines { system, desk: tmp.join("jarvis"), tmp, known: Default::default(), warm: Default::default(), fakes: Default::default() }
    }

    fn fake(&self, e: Engine) -> Option<Option<Fake>> {
        locked(&self.fakes).get(&e).cloned()
    }

    fn locate(&self, e: Engine) -> Option<PathBuf> {
        match self.fake(e) {
            Some(f) => f.map(|f| f.program),
            None => find(e),
        }
    }

    // ---------- what the owner sees ----------

    pub fn list(&self) -> Value {
        ALL.iter().map(|e| self.show(*e)).collect()
    }

    fn show(&self, e: Engine) -> Value {
        let program = self.locate(e);
        let known = locked(&self.known).get(&e).cloned();
        let (state, detail, at) = match (&program, known) {
            (None, _) => (State::Missing, format!("{} is not installed on this computer.", program_name(e)), None),
            (_, Some(k)) if k.state != State::Ready || now() - k.at < READY_FOR => (k.state, k.detail, Some(k.at)),
            _ => (State::Unchecked, format!("{} is installed. Whether it answers has not been tried yet.", program_name(e)), None),
        };
        json!({"id": e.id(), "name": e.name(), "state": state.id(), "detail": detail, "fix": fix(e, state, program.as_deref()), "checked_at": at})
    }

    /// Asks it something tiny, for real.
    pub async fn check(self: &Arc<Self>, e: Engine) -> Value {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        // The outcome is written down by `run`.
        let _ = self.run(e, None, "Reply with the single word OK.".into(), tx).await;
        rx.close();
        self.show(e)
    }

    fn learn(&self, e: Engine, state: State, detail: String) {
        locked(&self.known).insert(e, Verdict { state, detail, at: now() });
    }

    fn trouble(&self, e: Engine, state: State, message: String) -> Trouble {
        Trouble { state, message, fix: fix(e, state, self.locate(e).as_deref()) }
    }

    // ---------- running a prompt ----------

    /// Sends `prompt` and streams the answer's text into `out`. Drop the future to stop it.
    pub async fn run(self: &Arc<Self>, e: Engine, model: Option<&'static str>, prompt: String, out: UnboundedSender<String>) -> Result<Done, Trouble> {
        let began = Instant::now();
        let r = self.attempt(e, model, &prompt, &out).await;
        match &r {
            Ok(_) => self.learn(e, State::Ready, format!("It answered in {:.1} seconds.", began.elapsed().as_secs_f64())),
            Err(t) => self.learn(e, t.state, t.message.clone()),
        }
        if e == Engine::Claude && r.is_ok() {
            self.keep_warm();
        }
        r
    }

    async fn attempt(&self, e: Engine, model: Option<&'static str>, prompt: &str, out: &UnboundedSender<String>) -> Result<Done, Trouble> {
        let model = model.unwrap_or(FAST);
        let waiting = if e == Engine::Claude && model == FAST { locked(&self.warm).take() } else { None };
        let mut run = match waiting.and_then(Running::alive) {
            Some(r) => r,
            None => self.start(e, model, prompt).map_err(|(s, m)| self.trouble(e, s, m))?,
        };
        run.give(e, self.system, prompt);
        let r = run.listen(e, out).await;
        r.map_err(|(s, m)| self.trouble(e, s, m))
        // `run` is dropped here, and with it whatever is left of the process.
    }

    fn start(&self, e: Engine, model: &str, prompt: &str) -> Result<Running, (State, String)> {
        let program = self.locate(e).ok_or_else(|| (State::Missing, format!("{} is not installed on this computer.", program_name(e))))?;
        std::fs::create_dir_all(&self.desk).map_err(|x| (State::Error, format!("Could not make {}: {x}", self.desk.display())))?;
        let mut cmd = command(&program);
        let mut note = None;
        match e {
            Engine::Claude => cmd.args(claude_args(model, self.system)).env("MAX_THINKING_TOKENS", "0"),
            Engine::Codex => cmd.args(CODEX_ARGS),
            Engine::Grok => {
                let file = Note::write(&self.tmp, &format!("{}\n\n{prompt}", self.system)).map_err(|x| (State::Error, format!("Could not write the question for Grok: {x}")))?;
                cmd.args(grok_args(&file.0));
                note = Some(file);
                &mut cmd
            }
        };
        if let Some(Some(f)) = self.fake(e) {
            // The real flags stay in sight of the fake, in one variable.
            let real: Vec<String> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            cmd = command(&f.program);
            cmd.args(f.args).envs(f.env).env("ARQAB_FAKE_ARGS", json!(real).to_string());
        }
        cmd.env("TMP", &self.tmp).env("TEMP", &self.tmp).env("TMPDIR", &self.tmp).current_dir(&self.desk);
        Running::start(cmd, note).map_err(|x| (State::Error, format!("{} could not be started: {x}", program_name(e))))
    }

    /// Starts the next Claude ahead of time, unless one is already waiting.
    pub fn keep_warm(self: &Arc<Self>) {
        let mut g = locked(&self.warm);
        if g.take().and_then(Running::alive).map(|r| *g = Some(r)).is_some() || self.locate(Engine::Claude).is_none() {
            return;
        }
        let Ok(r) = self.start(Engine::Claude, FAST, "") else { return };
        let born = r.born;
        *g = Some(r);
        drop(g);
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(WARM_FOR).await;
            if let Some(me) = me.upgrade() {
                let mut g = locked(&me.warm);
                if g.as_ref().is_some_and(|r| r.born == born) {
                    *g = None;
                }
            }
        });
    }
}

fn now() -> i64 {
    crate::briefs::now_unix()
}

fn program_name(e: Engine) -> &'static str {
    match e {
        Engine::Claude => "Claude Code",
        Engine::Codex => "Codex",
        Engine::Grok => "Grok Build",
    }
}

fn fix(e: Engine, state: State, program: Option<&Path>) -> Value {
    let (label, command) = match (e, state) {
        (_, State::Ready | State::Unchecked | State::Error) => return Value::Null,
        (Engine::Claude, State::SignedOut) => ("Sign in to Claude", "claude auth login".to_owned()),
        (Engine::Claude, State::Missing) if cfg!(windows) => ("Install Claude Code", "irm https://claude.ai/install.ps1 | iex".into()),
        (Engine::Claude, State::Missing) => ("Install Claude Code", "curl -fsSL https://claude.ai/install.sh | bash".into()),
        // The app's copy is not on PATH, so the whole path is given.
        (Engine::Codex, State::SignedOut) => ("Sign in to Codex", program.map_or("codex login".into(), |p| if cfg!(windows) { format!("& \"{}\" login", p.display()) } else { format!("\"{}\" login", p.display()) })),
        (Engine::Codex, State::Missing) => ("Install Codex", "npm install -g @openai/codex".into()),
        (Engine::Grok, State::SignedOut) => ("Sign in to Grok", "grok login".into()),
        (Engine::Grok, State::Missing) if cfg!(windows) => ("Install Grok Build", "irm https://x.ai/cli/unified/install.ps1 | iex".into()),
        (Engine::Grok, State::Missing) => ("Install Grok Build", "curl -fsSL https://x.ai/cli/unified/install.sh | bash".into()),
    };
    json!({"label": label, "command": command})
}

// ---------- finding and starting them ----------

/// On Windows only an .exe counts: a .cmd wrapper would run through a shell.
fn find(e: Engine) -> Option<PathBuf> {
    if e == Engine::Claude {
        return find_claude();
    }
    let name = format!("{}{}", e.id(), std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(&name)).find(|p| p.is_file());
    on_path.or_else(|| match e {
        // Codex's desktop app keeps each version in a folder of its own.
        Engine::Codex => {
            let bin = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("OpenAI").join("Codex").join("bin");
            let found = std::fs::read_dir(bin).ok()?.flatten().map(|d| d.path().join(&name)).filter(|p| p.is_file());
            found.max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        }
        _ => Some(crate::config::home().join(".grok").join("bin").join(&name)).filter(|p| p.is_file()),
    })
}

/// No tools, no settings, hooks, plugins or connectors, and nothing saved, so these talks
/// never show up as chats.
fn claude_args(model: &str, system: &str) -> Vec<String> {
    [
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
        "--no-session-persistence", "--model", model, "--effort", "low", "--system-prompt", system, "--tools", "",
        "--restricted", "--strict-mcp-config", "--no-chrome", "--disable-slash-commands", "--permission-prompts", "none",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// The owner's Codex settings stay out: their connectors would be tools. The sign-in still counts.
const CODEX_ARGS: [&str; 27] = [
    "exec", "--json", "-s", "read-only", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules",
    "--disable", "shell_tool", "--disable", "unified_exec", "--disable", "apps", "--disable", "plugins", "--disable", "browser_use",
    "--disable", "computer_use", "--disable", "image_generation", "--disable", "view_image", "-c", "web_search=\"disabled\"", "-",
];

/// From Grok Build's documented headless mode (docs.x.ai/build/cli/headless-scripting).
/// NOT TESTED against the real program: it is not installed here. It does not read stdin,
/// so the prompt goes in a file that is removed afterwards.
fn grok_args(prompt: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["--prompt-file", &prompt.display().to_string(), "--output-format", "streaming-json", "--no-auto-update", "--max-turns", "1", "--no-plan", "--no-subagents", "--disable-web-search"]
        .map(str::to_owned)
        .to_vec();
    for rule in ["Bash", "Edit", "Write", "Read", "Grep", "WebFetch", "MCPTool"] {
        a.extend(["--deny".to_owned(), rule.to_owned()]);
    }
    a
}

/// A prompt on disk for as long as it is needed.
struct Note(PathBuf);

impl Note {
    fn write(dir: &Path, text: &str) -> std::io::Result<Note> {
        std::fs::create_dir_all(dir)?;
        let note = Note(dir.join(format!("ask-{:016x}.txt", rand::random::<u64>())));
        std::fs::write(&note.0, text)?;
        Ok(note)
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A started engine. Dropping it ends the process and everything it started.
struct Running {
    child: Child,
    tree: Tree,
    stdin: Option<ChildStdin>,
    born: Instant,
    _note: Option<Note>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.tree.sweep();
        let _ = self.child.start_kill();
    }
}

impl Running {
    fn start(mut cmd: Command, note: Option<Note>) -> std::io::Result<Running> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        let tree = Tree::hold(&child);
        Ok(Running { stdin: child.stdin.take(), child, tree, born: Instant::now(), _note: note })
    }

    fn alive(mut self) -> Option<Running> {
        (self.born.elapsed() < WARM_FOR && matches!(self.child.try_wait(), Ok(None))).then_some(self)
    }

    fn give(&mut self, e: Engine, system: &str, prompt: &str) {
        let text = match e {
            Engine::Claude => format!("{}\n", json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": prompt}]}})),
            Engine::Codex => format!("{system}\n\n{prompt}"),
            Engine::Grok => String::new(),
        };
        if let Some(mut stdin) = self.stdin.take() {
            tokio::spawn(async move {
                // If this fails the program is gone, and its exit tells the story.
                let _ = stdin.write_all(text.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
    }

    async fn listen(&mut self, e: Engine, out: &UnboundedSender<String>) -> Result<Done, (State, String)> {
        let (Some(stdout), Some(stderr)) = (self.child.stdout.take(), self.child.stderr.take()) else {
            return Err((State::Error, format!("{} has no output to read.", e.name())));
        };
        let (mut lines, mut errors) = (BufReader::new(stdout).split(b'\n'), BufReader::new(stderr).split(b'\n'));
        let (mut errors_open, mut said, mut last_error) = (true, false, String::new());
        let first = tokio::time::Instant::now() + e.patience();
        let last = tokio::time::Instant::now() + Duration::from_secs(240);
        loop {
            tokio::select! {
                line = lines.next_segment() => {
                    let Ok(Some(line)) = line else { break };
                    let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
                    match read(e, &v) {
                        Bit::Text(t) => {
                            said = true;
                            let _ = out.send(t);
                        }
                        Bit::End(done, whole) => {
                            if let Some(t) = whole.filter(|t| !said && !t.trim().is_empty()) {
                                said = true;
                                let _ = out.send(t);
                            }
                            return if said { Ok(done) } else { Err((State::Error, format!("{} finished without an answer.", e.name()))) };
                        }
                        Bit::Trouble(t, over) => {
                            if signed_out(&t) {
                                return Err(sign_in(e));
                            }
                            if over {
                                return Err(failed(e, &t));
                            }
                            last_error = t;
                        }
                        Bit::Nothing => {}
                    }
                }
                line = errors.next_segment(), if errors_open => match line {
                    Ok(Some(line)) => {
                        let t = String::from_utf8_lossy(&line[..line.len().min(LINE_MAX)]).trim().to_owned();
                        // Codex says it here at once, then retries for 20 seconds all the same.
                        if !said && signed_out(&t) {
                            return Err(sign_in(e));
                        }
                        if !t.is_empty() {
                            last_error = t;
                        }
                    }
                    _ => errors_open = false,
                },
                _ = tokio::time::sleep_until(if said { last } else { first }) => {
                    return Err((State::Error, format!("{} took too long to answer.", e.name())));
                }
            }
        }
        // It stopped without saying it was done. What it wrote last may be the reason.
        while let Ok(Ok(Some(line))) = tokio::time::timeout(Duration::from_secs(1), errors.next_segment()).await {
            let t = String::from_utf8_lossy(&line[..line.len().min(LINE_MAX)]).trim().to_owned();
            if signed_out(&t) {
                return Err(sign_in(e));
            }
            if !t.is_empty() {
                last_error = t;
            }
        }
        Err(failed(e, &last_error))
    }
}

fn sign_in(e: Engine) -> (State, String) {
    (State::SignedOut, format!("Your {} sign-in has expired. Sign in again and I can use it.", e.name()))
}

fn failed(e: Engine, why: &str) -> (State, String) {
    let why: String = crate::memory::mask_secrets(why.trim()).chars().take(300).collect();
    (State::Error, if why.is_empty() { format!("{} stopped without an answer.", e.name()) } else { format!("{} could not answer: {why}", e.name()) })
}

/// Whether an error (never an answer) says the sign-in is no good.
fn signed_out(error: &str) -> bool {
    const SIGNS: [&str; 16] = [
        "refresh_token_", "refresh token has expired", "sign in again", "signing in again", "log in again", "not logged in", "/login", "grok login",
        "authentication_failed", "authentication_error", "oauth token has expired", "invalid api key", "unauthorized (401)", "401 unauthorized", "not authenticated", "not signed in",
    ];
    let e = error.to_lowercase();
    SIGNS.iter().any(|s| e.contains(s))
}

// ---------- their three dialects ----------

enum Bit {
    Text(String),
    /// Done, and the whole answer for when it did not come in pieces.
    End(Done, Option<String>),
    /// An error, and whether it is the end.
    Trouble(String, bool),
    Nothing,
}

fn read(e: Engine, v: &Value) -> Bit {
    let text = |p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or("").to_owned();
    let count = |ps: &[&str]| {
        let all: Vec<u64> = ps.iter().filter_map(|p| v.pointer(p).and_then(Value::as_u64)).collect();
        (!all.is_empty()).then(|| all.iter().sum())
    };
    let kind = text("/type");
    match (e, kind.as_str()) {
        (Engine::Claude, "stream_event") if text("/event/delta/type") == "text_delta" => Bit::Text(text("/event/delta/text")),
        (Engine::Claude, "assistant") if v.get("error").is_some_and(|x| !x.is_null()) => {
            let said = v.pointer("/message/content/0/text").and_then(Value::as_str).unwrap_or("");
            Bit::Trouble(format!("{} {said}", v["error"].as_str().unwrap_or("")), false)
        }
        (Engine::Claude, "result") => {
            let whole = text("/result");
            if v["is_error"] == json!(true) || text("/subtype") != "success" {
                return Bit::Trouble(if whole.is_empty() { text("/subtype") } else { whole }, true);
            }
            let tokens_in = count(&["/usage/input_tokens", "/usage/cache_creation_input_tokens", "/usage/cache_read_input_tokens"]);
            Bit::End(Done { cost: v["total_cost_usd"].as_f64(), tokens_in }, Some(whole))
        }
        (Engine::Codex, "item.completed") if text("/item/type") == "agent_message" => Bit::Text(format!("{}\n", text("/item/text"))),
        (Engine::Codex, "item.completed") if text("/item/type") == "error" => Bit::Trouble(text("/item/message"), false),
        (Engine::Codex, "error") => Bit::Trouble(text("/message"), false),
        (Engine::Codex, "turn.failed") => Bit::Trouble(text("/error/message"), true),
        (Engine::Codex, "turn.completed") => Bit::End(Done { cost: None, tokens_in: count(&["/usage/input_tokens"]) }, None),
        (Engine::Grok, "text") => Bit::Text(text("/data")),
        (Engine::Grok, "error") => Bit::Trouble(text("/message"), true),
        (Engine::Grok, "end") => Bit::End(Done { cost: v["total_cost_usd"].as_f64(), tokens_in: count(&["/usage/input_tokens"]) }, None),
        _ => Bit::Nothing,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Read, Write};

    const FAKE: &str = "ARQAB_FAKE_ENGINE";

    fn say(v: Value) {
        println!("{v}");
        let _ = std::io::stdout().flush();
    }

    /// Plays all three CLIs when started by a test. `ARQAB_FAKE_ENGINE` is `<engine> <part>`.
    /// The part `answer` says what is in `ARQAB_FAKE_SAY`.
    #[test]
    #[ignore]
    fn fake_engine() {
        let Ok(play) = std::env::var(FAKE) else { return };
        let (engine, part) = play.split_once(' ').unwrap();
        let args: Vec<String> = serde_json::from_str(&std::env::var("ARQAB_FAKE_ARGS").unwrap()).unwrap();
        let prompt = if engine == "grok" {
            std::fs::read_to_string(&args[args.iter().position(|a| a == "--prompt-file").unwrap() + 1]).unwrap()
        } else {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).unwrap();
            s
        };
        if prompt.is_empty() {
            return; // a warm one nobody used
        }
        println!(); // the test harness left its own line open
        if let Ok(f) = std::env::var("ARQAB_FAKE_FILE") {
            std::fs::write(f, &prompt).unwrap();
        }
        let nonce = ["ACT-", "USED-"].iter().find_map(|m| prompt.split(m).nth(1)).map(|r| r.chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>()).unwrap_or_default();
        let answer = std::env::var("ARQAB_FAKE_SAY").unwrap_or_else(|_| "All good. It works.".into()).replace("NONCE", &nonce);
        let hang = || std::thread::sleep(Duration::from_secs(60));
        match (engine, part) {
            ("claude", "answer") => {
                say(json!({"type": "system", "subtype": "init"}));
                let letters: Vec<char> = answer.chars().collect();
                for piece in letters.chunks(7) {
                    say(json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": piece.iter().collect::<String>()}}}));
                }
                say(json!({"type": "result", "subtype": "success", "is_error": false, "result": answer, "total_cost_usd": 0.01, "usage": {"input_tokens": 2, "cache_creation_input_tokens": 40}}));
                hang(); // the real one may linger too
            }
            ("claude", "signed_out") => say(json!({"type": "result", "subtype": "success", "is_error": true, "result": "Not logged in · Please run /login"})),
            ("codex", "answer") => {
                say(json!({"type": "thread.started", "thread_id": "t"}));
                say(json!({"type": "item.completed", "item": {"id": "i", "type": "agent_message", "text": answer}}));
                say(json!({"type": "turn.completed", "usage": {"input_tokens": 9}}));
            }
            // What the real one did on 2026-12-26: the reason on stderr, then 20 s of retries.
            ("codex", "signed_out") => {
                say(json!({"type": "turn.started"}));
                eprintln!("ERROR codex_login::auth::manager: Failed to refresh token status=401 Unauthorized detail=TokenErrorDetail {{ error_code: Some(\"refresh_token_expired\") }}");
                hang();
            }
            ("grok", "answer") => {
                say(json!({"type": "thought", "data": "hmm"}));
                for w in answer.split_inclusive(' ') {
                    say(json!({"type": "text", "data": w}));
                }
                say(json!({"type": "end", "stopReason": "end_turn"}));
            }
            ("grok", "signed_out") => {
                say(json!({"type": "error", "message": "Not signed in. Run grok login."}));
                std::process::exit(1);
            }
            (_, "talk_on") => {
                say(json!({"type": "stream_event", "event": {"delta": {"type": "text_delta", "text": "I will go on. "}}}));
                hang();
            }
            (_, "crash") => {
                eprintln!("boom password=hunter22");
                std::process::exit(3);
            }
            other => panic!("unknown part {other:?}"),
        }
    }

    impl Engines {
        /// From now on `e` is played by this test program; `None` means it is not installed.
        pub(crate) fn play(&self, e: Engine, part: Option<&str>, env: &[(&str, &str)]) {
            let fake = part.map(|part| {
                let mut all = vec![(FAKE.to_owned(), format!("{} {part}", e.id()))];
                all.extend(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
                Fake {
                    program: std::env::current_exe().unwrap(),
                    args: ["engines::tests::fake_engine", "--exact", "--ignored", "--nocapture", "--test-threads=1"].map(str::to_owned).to_vec(),
                    env: all,
                }
            });
            locked(&self.fakes).insert(e, fake);
            *locked(&self.warm) = None;
        }
    }

    fn rig() -> (Arc<Engines>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("arqab-engines-{:x}", rand::random::<u32>()));
        (Arc::new(Engines::new(&dir, "Be brief.")), dir)
    }

    async fn ask(x: &Arc<Engines>, e: Engine) -> (String, Result<Done, Trouble>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let r = x.run(e, None, "How are things?".into(), tx).await;
        let mut said = String::new();
        while let Ok(t) = rx.try_recv() {
            said += &t;
        }
        (said, r)
    }

    fn state(x: &Engines, e: Engine) -> String {
        x.show(e)["state"].as_str().unwrap().to_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn all_three_answer_and_only_then_count_as_ready() {
        let (x, dir) = rig();
        let seen = dir.join("seen.txt");
        for e in ALL {
            x.play(e, Some("answer"), &[("ARQAB_FAKE_FILE", seen.to_str().unwrap())]);
            assert_eq!(state(&x, e), "unchecked");
            let (said, r) = ask(&x, e).await;
            assert_eq!(said.trim(), "All good. It works.", "{e:?} {r:?}");
            assert!(r.is_ok());
            assert_eq!(state(&x, e), "ready");
            let prompt = std::fs::read_to_string(&seen).unwrap();
            assert!(prompt.contains("How are things?"), "{prompt}");
        }
        let left = std::fs::read_dir(dir.join("tmp")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("ask-")).count();
        assert_eq!(left, 0, "a prompt was left on disk");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_expired_sign_in_is_known_at_once() {
        let (x, dir) = rig();
        for e in ALL {
            x.play(e, Some("signed_out"), &[]);
            let began = Instant::now();
            let (said, r) = ask(&x, e).await;
            assert_eq!((said.as_str(), r.unwrap_err().state), ("", State::SignedOut), "{e:?}");
            assert!(began.elapsed() < Duration::from_secs(5), "{e:?} took {:?}", began.elapsed());
            let v = x.show(e);
            assert_eq!(v["state"], "signed_out");
            assert!(v["fix"]["command"].as_str().unwrap().contains("login"), "{v}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_crash_or_a_missing_program_is_told_plainly() {
        let (x, dir) = rig();
        x.play(Engine::Claude, Some("crash"), &[]);
        let t = ask(&x, Engine::Claude).await.1.unwrap_err();
        assert_eq!(t.state, State::Error);
        assert!(t.message.contains("boom") && !t.message.contains("hunter22"), "{}", t.message);
        x.play(Engine::Grok, None, &[]);
        assert_eq!(ask(&x, Engine::Grok).await.1.unwrap_err().state, State::Missing);
        assert_eq!(state(&x, Engine::Grok), "missing");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_warm_claude_is_used_once() {
        let (x, dir) = rig();
        x.play(Engine::Claude, Some("answer"), &[]);
        x.keep_warm();
        let first = locked(&x.warm).as_ref().unwrap().born;
        x.keep_warm();
        assert!(locked(&x.warm).as_ref().unwrap().born == first, "it started a second one");
        assert!(ask(&x, Engine::Claude).await.1.is_ok());
        assert!(locked(&x.warm).as_ref().unwrap().born != first, "the used one came back");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flags_give_no_engine_a_way_to_act() {
        let c = claude_args("sonnet", "x");
        let after = |a: &[String], k: &str| a[a.iter().position(|x| x == k).unwrap() + 1].clone();
        assert_eq!(after(&c, "--tools"), "");
        for f in ["--restricted", "--strict-mcp-config", "--no-session-persistence"] {
            assert!(c.iter().any(|a| a == f), "{f}");
        }
        assert!(CODEX_ARGS.windows(2).any(|w| w == ["-s", "read-only"]) && CODEX_ARGS.windows(2).any(|w| w == ["--disable", "shell_tool"]));
        let g = grok_args(Path::new("q.txt"));
        assert!(!g.iter().any(|a| a.contains("approve") || a.contains("yolo")));
        assert_eq!(Engine::parse("claude:opus"), Some((Engine::Claude, Some("opus"))));
        assert_eq!((Engine::parse("claude:x --yolo"), Engine::parse("codex:x"), Engine::parse("gpt")), (None, None, None));
    }
}
