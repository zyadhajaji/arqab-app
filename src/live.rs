//! What each recent Claude Code chat and sub-agent is doing right now, read from the
//! tail of its log. Only files changed in the last few hours are opened, and only their
//! last few hundred KB, so a scan every few seconds stays cheap.
//!
//! The log doesn't record permission prompts, and a tool without a result is usually just
//! a long build. So `Waiting` needs evidence: a question in the log, or a prompt that
//! Claude Code's hooks told `control` about (pulse.rs adds those).

use crate::config::Config;
use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// How far back a log may have changed to still count as live.
pub const WINDOW_SECS: i64 = 6 * 3600;
/// Deep enough for projects/<folder>/<chat>/subagents/workflows/<run>/.
const MAX_DEPTH: usize = 7;
const TAIL_BYTES: u64 = 256 * 1024;
/// After this long without a result, a chat's tool may also be waiting at a prompt.
const UNSURE_AFTER: i64 = 3 * 60;
/// A tool call without a result for this long was abandoned.
const TOOL_MAX: i64 = 2 * 3600;
/// No new line for this long in the middle of a task: stuck or stopped.
const STUCK_AFTER: i64 = 10 * 60;
/// A finished chat counts as "your turn" for this long, then it is just idle.
const YOUR_TURN_FOR: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    /// A question or a permission prompt is waiting for you. Never a guess.
    Waiting,
    /// A chat finished its turn recently: your reply is next.
    YourTurn,
    /// A sub-agent finished.
    Done,
    /// Mid-task, but nothing new for a while.
    Stuck,
    Idle,
}

#[derive(Debug, Clone, Serialize)]
pub struct Agent {
    /// The same id the index uses: `claude:<chat>` or `claude:<chat>/agent-<id>`.
    pub id: String,
    pub parent: Option<String>,
    pub kind: &'static str,
    pub agent_type: Option<String>,
    pub description: Option<String>,
    pub cwd: Option<String>,
    pub state: State,
    /// Why: "question", "thinking", "running Bash for 1m 17s"…
    pub reason: String,
    /// Seconds since the log last changed.
    pub age: i64,
    pub updated: i64,
    pub messages_tail: usize,
}

/// Scans `<claude_dir>/projects` for logs changed in the last `WINDOW_SECS`.
pub fn scan(cfg: &Config, now: i64) -> Vec<Agent> {
    let root = cfg.claude_dir.join("projects");
    let mut logs = Vec::new();
    collect(&root, 0, now, &mut logs);
    let mut out: Vec<Agent> = logs.into_iter().filter_map(|(p, m)| read_agent(&p, m, now)).collect();
    out.sort_by(|a, b| b.updated.cmp(&a.updated));
    out
}

/// projects/<folder>/<id>.jsonl, and agent-<x>.jsonl at any depth under projects/<folder>/<id>/subagents
fn collect(dir: &Path, depth: usize, now: i64, out: &mut Vec<(PathBuf, i64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_dir() {
            if depth < MAX_DEPTH {
                collect(&p, depth + 1, now, out);
            }
        } else if identify(&p).is_some() {
            let m = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            if let Some(m) = m.map(|d| d.as_secs() as i64) {
                if now - m <= WINDOW_SECS {
                    out.push((p, m));
                }
            }
        }
    }
}

/// What a log file is: its id, the chat it belongs to (sub-agents only) and its kind.
/// Workflows keep their sub-agents in folders below `subagents`, next to files that are
/// not agent logs, so there only `agent-*.jsonl` counts.
pub(crate) fn identify(path: &Path) -> Option<(String, Option<String>, &'static str)> {
    if path.extension()? != "jsonl" {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    match path.ancestors().skip(1).find(|a| a.file_name().is_some_and(|n| n == "subagents")) {
        Some(sub) => {
            let chat = sub.parent()?.file_name()?.to_string_lossy().into_owned();
            let agent = stem.strip_prefix("agent-")?;
            Some((format!("claude:{chat}/agent-{agent}"), Some(format!("claude:{chat}")), "subagent"))
        }
        None => Some((format!("claude:{stem}"), None, "chat")),
    }
}

fn read_agent(path: &Path, mtime: i64, now: i64) -> Option<Agent> {
    let (id, parent, kind) = identify(path)?;
    let (agent_type, description) = if kind == "subagent" { meta(path) } else { (None, None) };
    let text = tail(path).ok()?;
    let t = judge(&text, kind == "subagent", now - mtime);
    Some(Agent { id, parent, kind, agent_type, description, cwd: t.cwd, state: t.state, reason: t.reason, age: now - mtime, updated: mtime, messages_tail: t.lines })
}

/// One chat of this computer, for an agent that is to go on from it.
pub(crate) struct Chat {
    /// Where it was started: Claude Code finds a chat again only from there.
    pub folder: Option<PathBuf>,
    /// The model that wrote its last words.
    pub model: Option<String>,
    /// It, or a helper it sent out, is at work right now.
    pub busy: bool,
    /// When its log last changed.
    pub last: i64,
}

/// How Claude Code names the folder that holds the chats of `cwd`.
fn chats_of(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The chat `uuid`, if its log is on this computer.
pub(crate) fn chat(cfg: &Config, uuid: &str, now: i64) -> Option<Chat> {
    if uuid.is_empty() || !uuid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    let name = format!("{uuid}.jsonl");
    let log = std::fs::read_dir(cfg.claude_dir.join("projects")).ok()?.flatten().map(|e| e.path().join(&name)).find(|p| p.is_file())?;
    let place = log.parent()?.file_name()?.to_string_lossy().into_owned();
    let mut head = Vec::new();
    std::fs::File::open(&log).ok()?.take(TAIL_BYTES).read_to_end(&mut head).ok()?;
    let (head, end) = (String::from_utf8_lossy(&head).into_owned(), tail(&log).ok()?);
    let of = |text: &str, at: &str| -> Vec<String> { text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v.pointer(at)?.as_str().map(str::to_owned)).collect() };
    let mut seen = of(&head, "/cwd");
    seen.extend(of(&end, "/cwd"));
    // A very long name is cut and gets a mark of its own at the end.
    let fits = |c: &&String| { let n = chats_of(c); n.eq_ignore_ascii_case(&place) || (n.len() > 200 && place.starts_with(&n[..200])) };
    let folder = seen.iter().find(fits).or(seen.first()).map(PathBuf::from);
    let mtime = |p: &Path| p.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64);
    let mut logs = vec![(log.clone(), mtime(&log)?)];
    collect(&log.with_extension(""), 0, now, &mut logs);
    let last = logs[0].1;
    let busy = logs.iter().any(|(p, m)| read_agent(p, *m, now).is_some_and(|a| a.state == State::Working));
    Some(Chat { folder, model: of(&end, "/message/model").pop(), busy, last })
}

fn meta(log: &Path) -> (Option<String>, Option<String>) {
    let v: Value = std::fs::read(log.with_extension("meta.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    (s("agentType"), s("description"))
}

/// The end of a log, from its last bytes on back until something was said in it: Claude Code
/// puts bookkeeping of half a megabyte in one line behind an answer.
fn tail(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut size = TAIL_BYTES;
    loop {
        let start = len.saturating_sub(size);
        f.seek(SeekFrom::Start(start))?;
        let mut buf = Vec::with_capacity((len - start) as usize);
        f.by_ref().take(len - start).read_to_end(&mut buf)?;
        let mut s = String::from_utf8_lossy(&buf).into_owned();
        if start > 0 {
            // The first line was cut in half.
            s = s.split_once('\n').map(|(_, r)| r.to_owned()).unwrap_or_default();
        }
        if start == 0 || size >= 16 * TAIL_BYTES || s.contains("\"type\":\"assistant\"") {
            return Ok(s);
        }
        size *= 4;
    }
}

struct Judged {
    state: State,
    reason: String,
    cwd: Option<String>,
    lines: usize,
}

/// Feeds the tail's lines to a `Turn` and asks it what the agent is doing.
fn judge(text: &str, sub: bool, age: i64) -> Judged {
    let mut t = Turn::default();
    for v in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        t.feed(&v, sub);
    }
    let (state, reason) = t.state(sub, age, !sub);
    Judged { state, reason, cwd: t.cwd, lines: t.lines }
}

/// The last turn of a conversation, kept up to date one log line at a time, so a reader
/// that only sees new lines judges the same way as one that reads the whole tail.
#[derive(Debug, Default, Clone)]
pub(crate) struct Turn {
    pub cwd: Option<String>,
    /// Conversation lines since the last assistant message began.
    pub lines: usize,
    /// Tool calls of the last assistant message without a result: (id, name), oldest first.
    pub pending: Vec<(String, String)>,
    /// Every tool the last assistant message called, answered or not.
    called: Vec<String>,
    message: Option<String>,
    seen_assistant: bool,
    stop: Option<String>,
    /// A tool result or a new prompt came after the last assistant line.
    user_after: bool,
    /// You pressed Esc and nothing was said since.
    interrupted: bool,
    api_error: bool,
}

impl Turn {
    /// Takes in one log line. False when it is not part of the conversation.
    pub fn feed(&mut self, v: &Value, sub: bool) -> bool {
        if let Some(c) = v.get("cwd").and_then(Value::as_str) {
            if self.cwd.as_deref() != Some(c) {
                self.cwd = Some(c.to_owned());
            }
        }
        let yes = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
        if (!sub && yes("isSidechain")) || yes("isMeta") {
            return false;
        }
        match v.get("type").and_then(Value::as_str) {
            Some("user") => self.user(v.pointer("/message/content")),
            Some("assistant") => {
                self.api_error = yes("isApiErrorMessage");
                self.assistant(v)
            }
            _ => return false,
        }
        true
    }

    fn user(&mut self, content: Option<&Value>) {
        let blocks = content.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let text = content.and_then(Value::as_str).or_else(|| blocks.iter().find_map(|c| c.get("text").and_then(Value::as_str)));
        self.lines += 1;
        if text.is_some_and(|t| t.starts_with("<local-command-")) {
            // The answer to /model and the like: the model was never asked anything.
            self.user_after = false;
            return;
        }
        self.user_after = true;
        for id in blocks.iter().filter_map(|c| c.get("tool_use_id").and_then(Value::as_str)) {
            self.pending.retain(|(p, _)| p != id);
        }
        if let Some(t) = text {
            self.interrupted = t.starts_with("[Request interrupted by user");
            // A new prompt: whatever was called before no longer says anything about now.
            self.called.clear();
            self.pending.clear();
        }
    }

    fn assistant(&mut self, v: &Value) {
        let id = v.pointer("/message/id").and_then(Value::as_str);
        // One message is written as several lines, with tool results in between.
        if (id.is_none() && self.user_after) || id != self.message.as_deref() {
            self.pending.clear();
            self.called.clear();
            self.lines = usize::from(self.user_after);
            self.message = id.map(str::to_owned);
        }
        self.lines += 1;
        self.seen_assistant = true;
        self.user_after = false;
        self.interrupted = false;
        self.stop = v.pointer("/message/stop_reason").and_then(Value::as_str).map(str::to_owned);
        for c in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
            if c.get("type").and_then(Value::as_str) == Some("tool_use") {
                let s = |k: &str, or: &str| c.get(k).and_then(Value::as_str).unwrap_or(or).to_owned();
                self.called.push(s("name", "tool"));
                self.pending.push((s("id", ""), s("name", "tool")));
            }
        }
    }

    /// The turn is over: nothing more is expected in the log until someone writes.
    pub fn settled(&self) -> bool {
        self.interrupted || (self.seen_assistant && !self.user_after && self.pending.is_empty() && matches!(self.stop.as_deref(), Some("end_turn" | "stop_sequence"))) || self.handed_back()
    }

    pub fn interrupted(&self) -> bool {
        self.interrupted
    }

    /// A sub-agent hands its result back through a tool; once that is answered it has finished.
    fn handed_back(&self) -> bool {
        self.pending.is_empty() && self.called.iter().any(|t| matches!(t.as_str(), "SubagentHandback" | "StructuredOutput"))
    }

    /// `may_ask`: this agent can stop at a permission prompt that nobody would tell us about.
    pub fn state(&self, sub: bool, age: i64, may_ask: bool) -> (State, String) {
        if sub && self.handed_back() {
            return (State::Done, "handed back".into());
        }
        if self.interrupted {
            return match sub {
                true => (State::Done, "stopped".into()),
                false if age < YOUR_TURN_FOR => (State::YourTurn, "you interrupted it".into()),
                false => (State::Idle, "idle".into()),
            };
        }
        if self.api_error && !self.user_after {
            return (State::Stuck, "stopped by an API error".into());
        }
        // Newest first; a question matters more than whatever else was called with it.
        let mut pending: Vec<&str> = self.pending.iter().rev().map(|(_, n)| n.as_str()).collect();
        pending.sort_by_key(|n| !is_question(n));
        decide(sub, age, self.seen_assistant, self.stop.as_deref(), &pending, self.user_after, may_ask)
    }
}

/// 42s, 1m 17s, 1h 05m
fn span(secs: i64) -> String {
    match secs {
        ..60 => format!("{secs}s"),
        60..3600 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
    }
}

pub(crate) fn is_question(tool: &str) -> bool {
    matches!(tool, "AskUserQuestion" | "ExitPlanMode")
}

fn decide(sub: bool, age: i64, seen_assistant: bool, stop: Option<&str>, pending: &[&str], user_after: bool, may_ask: bool) -> (State, String) {
    if !seen_assistant {
        return if age < STUCK_AFTER { (State::Working, "starting".into()) } else { (State::Idle, "no reply yet".into()) };
    }
    if let Some(&tool) = pending.first() {
        if is_question(tool) {
            return (State::Waiting, "question".into());
        }
        // mcp__server__tool: the last part says enough.
        let name = tool.rsplit("__").next().unwrap_or(tool);
        if age >= TOOL_MAX {
            return (State::Stuck, format!("stopped at {name}"));
        }
        let asks = matches!(tool, "Bash" | "PowerShell" | "Edit" | "Write" | "NotebookEdit");
        return match age {
            0..5 => (State::Working, format!("running {name}")),
            UNSURE_AFTER.. if may_ask && asks => (State::Working, format!("running {name} for {}m, or waiting for your approval", age / 60)),
            _ => (State::Working, format!("running {name} for {}", span(age))),
        };
    }
    if user_after {
        // A tool result or a new prompt came in: the model is thinking.
        return if age < STUCK_AFTER { (State::Working, "thinking".into()) } else { (State::Stuck, "no reply for a while".into()) };
    }
    match stop {
        Some("end_turn") | Some("stop_sequence") => {
            if sub {
                (State::Done, "finished".into())
            } else if age < YOUR_TURN_FOR {
                (State::YourTurn, "your reply".into())
            } else {
                (State::Idle, "idle".into())
            }
        }
        Some("max_tokens") => (State::Stuck, "hit max tokens".into()),
        // Still streaming (no stop reason yet).
        _ if age < STUCK_AFTER => (State::Working, "writing".into()),
        _ => (State::Stuck, "cut off".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(content: &str, stop: &str) -> String {
        format!(r#"{{"type":"assistant","cwd":"C:\\code\\app","message":{{"stop_reason":{stop},"content":{content}}}}}"#)
    }
    fn u(content: &str) -> String {
        format!(r#"{{"type":"user","message":{{"content":{content}}}}}"#)
    }

    #[test]
    fn an_answer_is_found_behind_a_huge_line_of_bookkeeping() {
        let dir = std::env::temp_dir().join(format!("arqab-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap(); let log = dir.join("x.jsonl");
        std::fs::write(&log, format!("{}\n{}\n{{\"type\":\"attachment\",\"x\":\"{}\"}}\n", u(r#""go""#), a(r#"[{"type":"text","text":"Monday?"}]"#, r#""end_turn""#), "y".repeat(600_000))).unwrap();
        assert!(read_agent(&log, 1000, 1005).unwrap().state != State::Working);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn states_from_log_tails() {
        let tool = a(r#"[{"type":"tool_use","id":"t1","name":"Bash"}]"#, r#""tool_use""#);
        let result = u(r#"[{"type":"tool_result","tool_use_id":"t1"}]"#);
        let ask = a(r#"[{"type":"tool_use","id":"q1","name":"AskUserQuestion"}]"#, r#""tool_use""#);
        let done = a(r#"[{"type":"text","text":"ok"}]"#, r#""end_turn""#);
        let noise = r#"{"type":"cost-state"}"#;

        let j = |lines: &[&str], sub, age| judge(&lines.join("\n"), sub, age);
        assert_eq!(j(&[&tool], false, 5).state, State::Working);
        // A quiet tool is a long build, not a prompt: nothing here may say "needs you".
        let long = j(&[&tool], true, 77);
        assert_eq!((long.state, long.reason.as_str()), (State::Working, "running Bash for 1m 17s"));
        let long = j(&[&tool], false, 250);
        assert_eq!((long.state, long.reason.as_str()), (State::Working, "running Bash for 4m, or waiting for your approval"));
        assert_eq!(j(&[&tool], true, 3900).reason, "running Bash for 1h 05m");
        assert_eq!(j(&[&tool], false, 7200).state, State::Stuck);
        assert_eq!(j(&[&tool, &result], false, 60).state, State::Working);
        assert_eq!(j(&[&tool, &result], false, 3600).state, State::Stuck);
        assert_eq!(j(&[&ask, noise], false, 5).state, State::Waiting);
        assert_eq!(j(&[&tool, &result, &done, noise], false, 60).state, State::YourTurn);
        assert_eq!(j(&[&tool, &result, &done], false, 7200).state, State::Idle);
        assert_eq!(j(&[&done], true, 7200).state, State::Done);
        assert_eq!(j(&[&done], true, 60).cwd.as_deref(), Some("C:\\code\\app"));
        let hand = a(r#"[{"type":"tool_use","id":"h1","name":"SubagentHandback"}]"#, r#""tool_use""#);
        let handed = u(r#"[{"type":"tool_result","tool_use_id":"h1"}]"#);
        assert_eq!(j(&[&hand, &handed], true, 3600).state, State::Done);
        assert_eq!(j(&[&hand, &handed], false, 3600).state, State::Stuck);
        // Two tools at once, one answered: still running the other.
        let two = a(r#"[{"type":"tool_use","id":"t1","name":"Bash"},{"type":"tool_use","id":"t2","name":"mcp__x__look"}]"#, r#""tool_use""#);
        assert_eq!(j(&[&two, &result], false, 1).reason, "running look");
        let esc = u(r#""[Request interrupted by user]""#);
        assert_eq!(j(&[&tool, &esc], false, 60).state, State::YourTurn);
        assert_eq!(j(&[&tool, &esc], true, 60).state, State::Done);
    }

    #[test]
    fn logs_are_known_by_their_place() {
        let id = |p: &str| identify(Path::new(p)).map(|i| (i.0, i.2));
        assert_eq!(id("projects/a/c1.jsonl"), Some(("claude:c1".into(), "chat")));
        assert_eq!(id("projects/a/c1/subagents/agent-x.jsonl"), Some(("claude:c1/agent-x".into(), "subagent")));
        assert_eq!(id("projects/a/c1/subagents/workflows/w/agent-y.jsonl"), Some(("claude:c1/agent-y".into(), "subagent")));
        assert_eq!(id("projects/a/c1/subagents/workflows/w/journal.jsonl"), None);
    }
}
