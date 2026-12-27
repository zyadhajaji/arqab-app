//! Claude Code keeps one JSONL file per chat in `~/.claude/projects/<folder>/<id>.jsonl`.
//! A chat's sub-agents each get their own file next to it, in
//! `<id>/subagents/agent-<agent id>.jsonl` with an `agent-<agent id>.meta.json`.

use super::{files_everywhere, parse_time, title_from, Msg, Origin, ReadResult, Session};
use crate::config::Config;
use anyhow::Result;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use std::borrow::Cow;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn list(cfg: &Config) -> Vec<Origin> {
    let mut out = files_everywhere(cfg, &cfg.claude_dir, "claude", "projects", |p| p.extension().is_some_and(|e| e == "jsonl"));
    if !cfg.index_subagents {
        out.retain(|o| !o.path.components().any(|c| c.as_os_str() == "subagents"));
        return out;
    }
    // A sub-agent's name and type sit in its meta file, so a change there must re-read the log.
    for origin in out.iter_mut().filter(|o| agent_id(&o.path).is_some()) {
        if let Ok(meta) = std::fs::metadata(meta_path(&origin.path)) {
            let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            origin.mtime = origin.mtime.max(mtime.map_or(0, |d| d.as_secs() as i64));
            origin.size += meta.len() as i64;
        }
    }
    out
}

pub fn read(origin: &Origin) -> Result<ReadResult> {
    let file = std::fs::File::open(&origin.path)?;
    let sub = agent_id(&origin.path).map(|agent_id| SubAgent {
        agent_id,
        // The folder above `subagents` is named after the chat that started the sub-agent.
        parent: origin.path.parent().and_then(Path::parent).and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()),
        meta: std::fs::read(meta_path(&origin.path)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
    });
    read_lines(origin, BufReader::with_capacity(1 << 16, file), sub)
}

/// The agent id, when `path` is a sub-agent's log (`.../subagents/agent-<id>.jsonl`).
fn agent_id(path: &Path) -> Option<String> {
    if path.parent()?.file_name()? != "subagents" {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy();
    Some(stem.strip_prefix("agent-").unwrap_or(&stem).to_owned())
}

fn meta_path(log: &Path) -> std::path::PathBuf {
    log.with_extension("meta.json")
}

struct SubAgent {
    agent_id: String,
    parent: Option<String>,
    meta: Meta,
}

/// `agent-<id>.meta.json`, written by Claude Code when it starts a sub-agent.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Meta {
    agent_type: Option<String>,
    description: Option<String>,
}

/// One line of a transcript. Only the fields Arqab uses are named; serde skips
/// the rest (tool results, token counts, thinking) without building them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(rename = "type", default)]
    kind: Kind,
    #[serde(default)]
    is_sidechain: Option<bool>,
    #[serde(default)]
    is_meta: Option<bool>,
    #[serde(borrow, default)]
    cwd: Option<Str<'a>>,
    #[serde(borrow, default)]
    session_id: Option<Str<'a>>,
    #[serde(default)]
    timestamp: Time,
    #[serde(borrow, default)]
    message: Option<Message<'a>>,
    #[serde(borrow, default)]
    summary: Option<Str<'a>>,
    #[serde(borrow, default)]
    custom_title: Option<Str<'a>>,
    #[serde(borrow, default)]
    ai_title: Option<Str<'a>>,
}

#[derive(Deserialize, Default, PartialEq, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    User,
    Assistant,
    Summary,
    CustomTitle,
    AiTitle,
    #[default]
    #[serde(other)]
    Other,
}

/// A string that points into the line when it has no escapes, so it costs nothing to skip.
#[derive(Deserialize)]
pub(super) struct Str<'a>(#[serde(borrow)] pub Cow<'a, str>);

#[derive(Deserialize)]
pub(super) struct Message<'a> {
    /// Shared by the pieces of one assistant reply when they are written as separate lines.
    #[serde(borrow, default)]
    pub id: Option<Str<'a>>,
    #[serde(default)]
    pub content: Content,
}

/// The words of a message. Content is a string, or a list of blocks of which
/// only `text` blocks are kept (tool calls and tool results are left out).
#[derive(Default)]
pub(super) struct Content(pub String);

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string or a list of content blocks")
            }
            fn visit_str<E>(self, s: &str) -> Result<Content, E> {
                Ok(Content(s.to_owned()))
            }
            fn visit_string<E>(self, s: String) -> Result<Content, E> {
                Ok(Content(s))
            }
            fn visit_unit<E>(self) -> Result<Content, E> {
                Ok(Content::default())
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Content, A::Error> {
                let mut out = String::new();
                let mut first = true;
                while let Some(block) = seq.next_element::<Block>()? {
                    if let Some(text) = block.0 {
                        if !first {
                            out.push('\n');
                        }
                        out.push_str(&text);
                        first = false;
                    }
                }
                Ok(Content(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Content, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Content::default())
            }
        }
        d.deserialize_any(V)
    }
}

/// One content block: its text when it is a `text` block, nothing otherwise.
struct Block(Option<String>);

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Block;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a content block")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Block, A::Error> {
                #[derive(Deserialize)]
                #[serde(field_identifier, rename_all = "lowercase")]
                enum Key {
                    Type,
                    Text,
                    #[serde(other)]
                    Other,
                }
                let (mut is_text, mut text) = (false, None);
                while let Some(key) = map.next_key::<Key>()? {
                    match key {
                        Key::Type => is_text = map.next_value::<Loose<Cow<str>>>()?.0.is_some_and(|t| t == "text"),
                        // Only a `text` block keeps its words in `text`, but the type may come after it.
                        Key::Text => text = map.next_value::<Loose<String>>()?.0,
                        Key::Other => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(Block(if is_text { text } else { None }))
            }
            // A block that is not an object says nothing.
            fn visit_str<E>(self, _: &str) -> Result<Block, E> {
                Ok(Block(None))
            }
            fn visit_unit<E>(self) -> Result<Block, E> {
                Ok(Block(None))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Block, E> {
                Ok(Block(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Block, E> {
                Ok(Block(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Block, E> {
                Ok(Block(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Block, E> {
                Ok(Block(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Block, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Block(None))
            }
        }
        d.deserialize_any(V)
    }
}

/// A string value, or nothing when the value is of another type.
struct Loose<T>(Option<T>);

impl<'de, T: From<String> + From<&'de str>> Deserialize<'de> for Loose<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(std::marker::PhantomData<T>);
        impl<'de, T: From<String> + From<&'de str>> Visitor<'de> for V<T> {
            type Value = Loose<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("anything")
            }
            fn visit_borrowed_str<E>(self, s: &'de str) -> Result<Loose<T>, E> {
                Ok(Loose(Some(T::from(s))))
            }
            fn visit_str<E>(self, s: &str) -> Result<Loose<T>, E> {
                Ok(Loose(Some(T::from(s.to_owned()))))
            }
            fn visit_string<E>(self, s: String) -> Result<Loose<T>, E> {
                Ok(Loose(Some(T::from(s))))
            }
            fn visit_unit<E>(self) -> Result<Loose<T>, E> {
                Ok(Loose(None))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Loose<T>, E> {
                Ok(Loose(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Loose<T>, E> {
                Ok(Loose(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Loose<T>, E> {
                Ok(Loose(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Loose<T>, E> {
                Ok(Loose(None))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Loose<T>, A::Error> {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Loose(None))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Loose<T>, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Loose(None))
            }
        }
        d.deserialize_any(V(std::marker::PhantomData))
    }
}

/// A timestamp as Unix seconds: an RFC 3339 string, or a number of seconds or milliseconds.
#[derive(Default, Clone, Copy)]
pub(super) struct Time(pub Option<i64>);

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        fn seconds(n: i64) -> Time {
            Time(Some(if n > 100_000_000_000 { n / 1000 } else { n }))
        }
        impl<'de> Visitor<'de> for V {
            type Value = Time;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a timestamp")
            }
            fn visit_str<E>(self, s: &str) -> Result<Time, E> {
                Ok(Time(parse_time(s)))
            }
            fn visit_i64<E>(self, n: i64) -> Result<Time, E> {
                Ok(seconds(n))
            }
            fn visit_u64<E>(self, n: u64) -> Result<Time, E> {
                Ok(i64::try_from(n).map(seconds).unwrap_or_default())
            }
            fn visit_f64<E>(self, _: f64) -> Result<Time, E> {
                Ok(Time(None))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Time, E> {
                Ok(Time(None))
            }
            fn visit_unit<E>(self) -> Result<Time, E> {
                Ok(Time(None))
            }
        }
        d.deserialize_any(V)
    }
}

/// Calls `each` with every line of `reader`, reusing one buffer. A line that
/// cannot be read is skipped; only a failing reader ends the loop early.
pub(super) fn for_each_line(mut reader: impl BufRead, mut each: impl FnMut(&[u8])) {
    let mut buf = Vec::with_capacity(1 << 16);
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => each(&buf),
        }
    }
}

fn read_lines(origin: &Origin, reader: impl BufRead, sub: Option<SubAgent>) -> Result<ReadResult> {
    // A sub-agent's lines name the chat that started it, which is also the folder its log is in.
    let mut id = match &sub {
        Some(s) => s.parent.clone().unwrap_or_default(),
        None => origin.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    let (mut cwd, mut summary) = (None, None);
    // The name you gave the chat, and the one Claude Code made up for it.
    let (mut custom_title, mut ai_title) = (None, None);
    let mut messages = Vec::new();

    for_each_line(reader, |line| {
        // A line that is not valid JSON (a write cut short, say) is skipped, not fatal.
        let Ok(v) = serde_json::from_slice::<Line>(line) else { return };
        let owned = |s: Option<Str>| s.map(|s| s.0.into_owned());
        let role = match v.kind {
            Kind::Summary => return summary = owned(v.summary),
            // Written again every time the chat is saved; the last one is current.
            Kind::CustomTitle => return custom_title = owned(v.custom_title).or(custom_title.take()),
            Kind::AiTitle => return ai_title = owned(v.ai_title).or(ai_title.take()),
            Kind::User => "user",
            Kind::Assistant => "assistant",
            Kind::Other => return,
        };
        // System-injected lines are not part of the conversation. Nor are sub-agent
        // lines inside a chat's own file; in a sub-agent's log every line is one.
        if v.is_meta == Some(true) || (sub.is_none() && v.is_sidechain == Some(true)) {
            return;
        }
        if cwd.is_none() {
            cwd = owned(v.cwd);
        }
        if let Some(s) = v.session_id {
            if id != s.0 {
                id = s.0.into_owned();
            }
        }
        let Some(msg) = v.message else { return };
        let text = without_reminders(msg.content.0);
        if text.trim().is_empty() || is_noise(&text) {
            return;
        }
        messages.push(Msg { role: role.to_owned(), text, ts: v.timestamp.0 });
    });

    if messages.is_empty() {
        return Ok(ReadResult::default());
    }
    let first_message = || messages.iter().find(|m| m.role == "user").map(|m| title_from(&m.text, 90)).unwrap_or_default();
    let mut session = Session {
        source: "claude",
        cwd,
        started_at: messages.first().and_then(|m| m.ts),
        updated_at: messages.iter().rev().find_map(|m| m.ts).or(Some(origin.mtime)),
        ..Session::default()
    };
    match sub {
        // The id carries the agent id, so a sub-agent can never replace the chat it belongs to.
        Some(sub) => {
            session.id = format!("claude:{id}/agent-{}", sub.agent_id);
            session.parent = Some(format!("claude:{id}"));
            session.kind = "subagent";
            session.agent = sub.meta.agent_type.filter(|a| !a.trim().is_empty());
            session.title = sub.meta.description.map(|d| title_from(&d, 90)).filter(|t| !t.is_empty()).unwrap_or_else(first_message);
        }
        None => {
            session.id = format!("claude:{id}");
            session.title = [custom_title, ai_title, summary]
                .into_iter()
                .flatten()
                .map(|t| title_from(&t, 90))
                .find(|t| !t.is_empty())
                .unwrap_or_else(first_message);
        }
    }
    session.messages = messages;
    Ok(ReadResult { sessions: vec![session], projects: vec![] })
}

/// The apps add `<system-reminder>` blocks to your messages (the working folder, the date,
/// reminders to the agent); they are not what you wrote.
pub(super) fn without_reminders(text: String) -> String {
    const OPEN: &str = "<system-reminder>";
    const CLOSE: &str = "</system-reminder>";
    if !text.contains(OPEN) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find(OPEN) {
        out.push_str(&rest[..i]);
        rest = match rest[i..].find(CLOSE) {
            Some(j) => &rest[i + j + CLOSE.len()..],
            None => "",
        };
    }
    out.push_str(rest);
    out.trim().to_owned()
}

pub(super) fn is_noise(text: &str) -> bool {
    let t = text.trim_start();
    t.starts_with("<command-") || t.starts_with("<local-command") || t.starts_with("Caveat: The messages below")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_the_app_adds_are_not_your_words() {
        let r = |t: &str| without_reminders(t.to_owned());
        assert_eq!(r("<system-reminder>\nscratch folder\n</system-reminder>\nfix the login"), "fix the login");
        assert_eq!(r("a <system-reminder>x</system-reminder> b <system-reminder>y</system-reminder>"), "a  b");
        assert_eq!(r("<system-reminder>only this</system-reminder>"), "");
        assert_eq!(r("no reminder"), "no reminder");
    }

    fn origin(path: &str) -> Origin {
        Origin { key: "x".into(), path: path.into(), mtime: 5, size: 0, machine: None }
    }

    fn parse(text: &str) -> Session {
        read_lines(&origin("abc.jsonl"), text.as_bytes(), None).unwrap().sessions.remove(0)
    }

    const CHAT: &str = r#"{"type":"user","sessionId":"s1","cwd":"C:\\code\\app","timestamp":"2026-12-06T12:00:00Z","message":{"content":"fix the login page"}}
{"type":"assistant","sessionId":"s1","message":{"content":[{"type":"thinking","thinking":"hm"},{"type":"text","text":"Done."}]}}
"#;

    #[test]
    fn title_falls_back_to_the_first_message() {
        let s = parse(CHAT);
        assert_eq!((s.id.as_str(), s.title.as_str(), s.messages.len()), ("claude:s1", "fix the login page", 2));
        assert_eq!(s.cwd.as_deref(), Some("C:\\code\\app"));
        assert_eq!((s.kind, s.parent, s.agent), ("chat", None, None));
        assert_eq!((s.started_at, s.updated_at), (Some(1_796_558_400), Some(1_796_558_400)));
    }

    #[test]
    fn the_name_you_gave_a_chat_wins() {
        let summary = r#"{"type":"summary","summary":"Login work"}"#;
        let ai = r#"{"type":"ai-title","aiTitle":"Fix login","sessionId":"s1"}"#;
        let first = r#"{"type":"custom-title","customTitle":"Old name","sessionId":"s1"}"#;
        let last = r#"{"type":"custom-title","customTitle":"Login page","sessionId":"s1"}"#;
        assert_eq!(parse(&format!("{summary}\n{CHAT}")).title, "Login work");
        assert_eq!(parse(&format!("{summary}\n{CHAT}{ai}\n")).title, "Fix login");
        assert_eq!(parse(&format!("{summary}\n{first}\n{CHAT}{ai}\n{last}\n")).title, "Login page");
    }

    #[test]
    fn only_text_blocks_are_kept_and_joined() {
        let line = r#"{"type":"assistant","sessionId":"s1","timestamp":1796558400000,"message":{"content":[{"text":"one\ntwo","type":"text"},{"type":"tool_use","id":"t","name":"Bash","input":{"text":"not this"}},"stray",7,null,{"type":"text","text":"three"},{"type":"tool_result","text":"nor this"}]}}"#;
        let s = parse(line);
        assert_eq!(s.messages[0].text, "one\ntwo\nthree");
        assert_eq!(s.messages[0].ts, Some(1_796_558_400));
    }

    #[test]
    fn a_broken_line_does_not_lose_the_chat() {
        let cut_short = r#"{"type":"user","sessionId":"s1","message":{"content":"half a li"#;
        let wrong_shapes = r#"{"type":"user","sessionId":"s1","timestamp":null,"message":{"content":{"odd":1}}}"#;
        let not_a_message = r#"{"type":"user","sessionId":"s1","message":"just a string"}"#;
        let unknown = r#"{"type":"api-request-blob","sessionId":"s1","message":{"role":"system","content":[{"type":"text","text":"SYSTEM"}]}}"#;
        let text = format!("{cut_short}\nnot json at all\n\n[1,2]\n{wrong_shapes}\n{not_a_message}\n{unknown}\n\u{feff}\n{CHAT}");
        let mut bytes = text.into_bytes();
        // Bytes that are not text at all, on a line of their own.
        bytes.extend_from_slice(b"\xff\xfe\x00\n");
        bytes.extend_from_slice(br#"{"type":"user","sessionId":"s1","message":{"content":"still here"}}"#);
        let s = read_lines(&origin("abc.jsonl"), &bytes[..], None).unwrap().sessions.remove(0);
        let texts: Vec<&str> = s.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["fix the login page", "Done.", "still here"]);
    }

    #[test]
    fn injected_lines_and_sub_agent_lines_stay_out_of_a_chat() {
        let side = r#"{"type":"user","isSidechain":true,"sessionId":"s1","message":{"content":"sub-agent prompt"}}"#;
        let meta = r#"{"type":"user","isMeta":true,"sessionId":"s1","message":{"content":"injected"}}"#;
        let noise = r#"{"type":"user","sessionId":"s1","message":{"content":"<command-name>/clear</command-name>"}}"#;
        let s = parse(&format!("{side}\n{meta}\n{noise}\n{CHAT}"));
        assert_eq!(s.messages.len(), 2);
        // A file with nothing but sub-agent lines, read as a chat, is no chat at all.
        assert!(read_lines(&origin("abc.jsonl"), side.as_bytes(), None).unwrap().sessions.is_empty());
    }

    // Modelled on a real sub-agent log: every conversation line is a sidechain line whose
    // `sessionId` is the PARENT chat; request bookkeeping lines carry a `message` too.
    const SUB: &str = r#"{"parentUuid":null,"isSidechain":true,"promptId":"p1","agentId":"a07874bb","type":"user","message":{"role":"user","content":"Read the notice at https://example.org and list the deadlines."},"uuid":"u1","timestamp":"2026-12-06T12:00:00.000Z","userType":"external","cwd":"C:\\code\\app","sessionId":"b9c7de88","version":"2.1.0","gitBranch":"main"}
{"parentUuid":"u1","isSidechain":true,"agentId":"a07874bb","type":"user","message":{"role":"user","content":"injected reminder"},"isMeta":true,"uuid":"u2","timestamp":"2026-12-06T12:00:01.000Z","cwd":"C:\\code\\app","sessionId":"b9c7de88"}
{"parentUuid":"u2","isSidechain":true,"agentId":"a07874bb","attachment":{"type":"x"},"type":"attachment","uuid":"u3","timestamp":"2026-12-06T12:00:01.000Z","sessionId":"b9c7de88"}
{"type":"api-request-blob","sessionId":"b9c7de88","agentId":"a07874bb","hash":"h","message":{"role":"system","content":[{"type":"text","text":"SYSTEM PROMPT"}]}}
{"type":"api-request","sessionId":"b9c7de88","agentId":"a07874bb","id":"r1","timestamp":"2026-12-06T12:00:02.000Z","params":{}}
{"parentUuid":"u3","isSidechain":true,"agentId":"a07874bb","message":{"model":"m","id":"msg_1","type":"message","role":"assistant","content":[{"type":"thinking","thinking":"hm","signature":"s"}],"usage":{"input_tokens":3}},"type":"assistant","uuid":"u4","timestamp":"2026-12-06T12:00:03.000Z","cwd":"C:\\code\\app","sessionId":"b9c7de88"}
{"parentUuid":"u4","isSidechain":true,"agentId":"a07874bb","message":{"model":"m","id":"msg_1","type":"message","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"WebFetch","input":{"url":"https://example.org"}}]},"type":"assistant","uuid":"u5","timestamp":"2026-12-06T12:00:04.000Z","sessionId":"b9c7de88"}
{"parentUuid":"u5","isSidechain":true,"promptId":"p1","agentId":"a07874bb","type":"user","message":{"role":"user","content":[{"tool_use_id":"t1","type":"tool_result","content":"page text"}]},"uuid":"u6","timestamp":"2026-12-06T12:00:05.000Z","sessionId":"b9c7de88"}
{"parentUuid":"u6","isSidechain":true,"agentId":"a07874bb","message":{"model":"m","id":"msg_2","type":"message","role":"assistant","content":[{"type":"text","text":"Two deadlines: 12 Jan and 3 Feb."}]},"type":"assistant","uuid":"u7","timestamp":"2026-12-06T12:00:09.000Z","sessionId":"b9c7de88"}
"#;

    fn sub_agent(meta: &str) -> Session {
        let path = "projects/C--code-app/b9c7de88/subagents/agent-a07874bb.jsonl";
        let sub = SubAgent {
            agent_id: agent_id(Path::new(path)).unwrap(),
            parent: Some("b9c7de88".into()),
            meta: serde_json::from_str(meta).unwrap_or_default(),
        };
        read_lines(&origin(path), SUB.as_bytes(), Some(sub)).unwrap().sessions.remove(0)
    }

    #[test]
    fn a_sub_agent_log_hangs_off_its_parent() {
        let s = sub_agent(r#"{"agentType":"web-fetch","isBuiltIn":true,"description":"Read the museum website notice","toolUseId":"t","spawnDepth":1,"finished":true}"#);
        assert_eq!(s.id, "claude:b9c7de88/agent-a07874bb");
        assert_eq!(s.parent.as_deref(), Some("claude:b9c7de88"));
        assert_eq!((s.kind, s.agent.as_deref(), s.title.as_str()), ("subagent", Some("web-fetch"), "Read the museum website notice"));
        assert_eq!(s.cwd.as_deref(), Some("C:\\code\\app"));
        let texts: Vec<(&str, &str)> = s.messages.iter().map(|m| (m.role.as_str(), m.text.as_str())).collect();
        assert_eq!(
            texts,
            [("user", "Read the notice at https://example.org and list the deadlines."), ("assistant", "Two deadlines: 12 Jan and 3 Feb.")]
        );
        assert_eq!((s.started_at, s.updated_at), (Some(1_796_558_400), Some(1_796_558_409)));
    }

    #[test]
    fn a_sub_agent_without_a_meta_file_is_named_by_its_first_line() {
        for meta in ["", "{}", "not json", r#"{"agentType":" ","description":""}"#, r#"{"agentType":5}"#] {
            let s = sub_agent(meta);
            assert_eq!((s.title.as_str(), s.agent.as_deref(), s.kind), ("Read the notice at https://example.org and list the deadlines.", None, "subagent"));
        }
    }

    #[test]
    fn a_sub_agent_never_takes_its_parents_id() {
        // The parent chat and its sub-agent, read from the files Claude Code writes.
        let root = std::env::temp_dir().join(format!("arqab-claude-sub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("projects").join("C--code-app");
        let subagents = project.join("b9c7de88").join("subagents");
        std::fs::create_dir_all(&subagents).unwrap();
        let chat = CHAT.replace("\"s1\"", "\"b9c7de88\"");
        std::fs::write(project.join("b9c7de88.jsonl"), &chat).unwrap();
        std::fs::write(subagents.join("agent-a07874bb.jsonl"), SUB).unwrap();
        std::fs::write(subagents.join("agent-a07874bb.meta.json"), r#"{"agentType":"web-fetch","description":"Read the notice"}"#).unwrap();
        // A log whose lines name no chat at all still gets the parent from its folder.
        std::fs::write(subagents.join("agent-b2.jsonl"), r#"{"type":"user","isSidechain":true,"message":{"content":"look around"}}"#).unwrap();
        // The parent's own lines, copied into a file in `subagents` under an odd name.
        std::fs::write(subagents.join("copy.jsonl"), &chat).unwrap();

        let cfg = Config { claude_dir: root.clone(), archive_dir: root.join("none"), ..Config::default() };
        let mut found: Vec<Session> = list(&cfg).iter().flat_map(|o| read(o).unwrap().sessions).collect();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        let ids: Vec<(&str, Option<&str>, &str)> = found.iter().map(|s| (s.id.as_str(), s.parent.as_deref(), s.kind)).collect();
        assert_eq!(
            ids,
            [
                ("claude:b9c7de88", None, "chat"),
                ("claude:b9c7de88/agent-a07874bb", Some("claude:b9c7de88"), "subagent"),
                ("claude:b9c7de88/agent-b2", Some("claude:b9c7de88"), "subagent"),
                ("claude:b9c7de88/agent-copy", Some("claude:b9c7de88"), "subagent"),
            ]
        );
        assert_eq!(found[0].messages.len(), 2);
        assert_eq!((found[1].title.as_str(), found[1].agent.as_deref()), ("Read the notice", Some("web-fetch")));

        // Sub-agents can be switched off; then their files are not even listed.
        let off = Config { index_subagents: false, ..cfg.clone() };
        let paths: Vec<_> = list(&off).into_iter().map(|o| o.path).collect();
        assert_eq!(paths, [project.join("b9c7de88.jsonl")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_change_to_the_meta_file_changes_the_origin() {
        let root = std::env::temp_dir().join(format!("arqab-claude-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let subagents = root.join("projects").join("C--code-app").join("b9c7de88").join("subagents");
        std::fs::create_dir_all(&subagents).unwrap();
        std::fs::write(subagents.join("agent-a1.jsonl"), SUB).unwrap();
        let cfg = Config { claude_dir: root.clone(), archive_dir: root.join("none"), ..Config::default() };
        let size = |cfg: &Config| list(cfg)[0].size;
        assert_eq!(size(&cfg), SUB.len() as i64);
        let meta = r#"{"agentType":"web-fetch","description":"Read the notice"}"#;
        std::fs::write(subagents.join("agent-a1.meta.json"), meta).unwrap();
        assert_eq!(size(&cfg), (SUB.len() + meta.len()) as i64);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Reads every sub-agent log under `ARQAB_BENCH_DIR` and prints counts only.
    /// `ARQAB_BENCH_DIR=<.claude/projects> cargo test --release real_sub_agent_logs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_sub_agent_logs() {
        let Some(dir) = std::env::var_os("ARQAB_BENCH_DIR") else { return };
        let root = Path::new(&dir).parent().unwrap().to_path_buf();
        let cfg = Config { claude_dir: root.clone(), archive_dir: root.join("no-archive-here"), ..Config::default() };
        let logs: Vec<Origin> = list(&cfg).into_iter().filter(|o| agent_id(&o.path).is_some()).collect();
        let (mut sessions, mut messages, mut typed, mut titled, mut with_meta) = (0, 0, 0, 0, 0);
        for o in &logs {
            with_meta += usize::from(o.size > std::fs::metadata(&o.path).unwrap().len() as i64);
            for s in read(o).unwrap().sessions {
                let parent = o.path.parent().and_then(Path::parent).and_then(Path::file_name).unwrap().to_string_lossy().into_owned();
                assert_eq!(s.parent.as_deref(), Some(format!("claude:{parent}").as_str()));
                assert!(s.id.starts_with(&format!("claude:{parent}/agent-")) && s.kind == "subagent");
                sessions += 1;
                messages += s.messages.len();
                typed += usize::from(s.agent.is_some());
                titled += usize::from(!s.title.is_empty());
            }
        }
        println!("{} sub-agent logs ({with_meta} with a meta file): {sessions} read, {messages} messages, {typed} with an agent type, {titled} with a title", logs.len());
    }

    /// The parser this file had before, which built a whole JSON tree per line.
    /// Kept only to check the new one against it on real files.
    fn read_lines_as_trees(origin: &Origin, reader: impl BufRead) -> Vec<(String, String, Option<i64>)> {
        use serde_json::Value;
        let mut messages = Vec::new();
        for line in reader.lines() {
            let Ok(line) = line else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
            if kind != "user" && kind != "assistant" {
                continue;
            }
            if v.get("isSidechain").and_then(Value::as_bool) == Some(true) || v.get("isMeta").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(msg) = v.get("message") else { continue };
            let text = match msg.get("content") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(blocks)) => blocks
                    .iter()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            if text.trim().is_empty() || is_noise(&text) {
                continue;
            }
            messages.push((kind.to_owned(), text, super::super::json_time(v.get("timestamp"))));
        }
        let _ = origin;
        messages
    }

    /// Not a check: prints how long one real file takes to parse, both ways. Run with
    /// `ARQAB_BENCH_FILE=<chat.jsonl> cargo test --release time_one_real_file -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn time_one_real_file() {
        let Some(path) = std::env::var_os("ARQAB_BENCH_FILE") else { return };
        let bytes = std::fs::read(&path).unwrap();
        let origin = origin(&path.to_string_lossy());
        let (mut typed, mut trees, mut messages) = (u128::MAX, u128::MAX, 0);
        for _ in 0..5 {
            let started = std::time::Instant::now();
            let r = read_lines(&origin, &bytes[..], None).unwrap();
            typed = typed.min(started.elapsed().as_millis());
            messages = r.sessions.iter().map(|s| s.messages.len()).sum();
            let started = std::time::Instant::now();
            assert_eq!(read_lines_as_trees(&origin, &bytes[..]).len(), messages);
            trees = trees.min(started.elapsed().as_millis());
        }
        println!("{} MB, {messages} messages, best of 5: typed {typed} ms, tree per line {trees} ms", bytes.len() / 1_000_000);
    }

    /// Reads every chat under `ARQAB_BENCH_DIR` both ways and checks they agree, message for message.
    /// `ARQAB_BENCH_DIR=<.claude/projects> cargo test --release both_parsers_agree -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn both_parsers_agree_on_real_files() {
        let Some(dir) = std::env::var_os("ARQAB_BENCH_DIR") else { return };
        let files = super::super::files_under(Path::new(&dir), |p| p.extension().is_some_and(|e| e == "jsonl") && agent_id(p).is_none());
        let (mut bytes, mut messages, mut typed, mut trees) = (0, 0, std::time::Duration::ZERO, std::time::Duration::ZERO);
        for o in &files {
            let data = std::fs::read(&o.path).unwrap();
            bytes += data.len();
            let started = std::time::Instant::now();
            let new: Vec<(String, String, Option<i64>)> = read_lines(o, &data[..], None)
                .unwrap()
                .sessions
                .into_iter()
                .flat_map(|s| s.messages)
                .map(|m| (m.role, m.text, m.ts))
                .collect();
            typed += started.elapsed();
            let started = std::time::Instant::now();
            let old = read_lines_as_trees(o, &data[..]);
            trees += started.elapsed();
            assert!(new == old, "the two parsers disagree on a file ({} vs {} messages)", new.len(), old.len());
            messages += new.len();
        }
        println!(
            "{} files, {} MB, {messages} messages, all equal; typed {} ms, tree per line {} ms",
            files.len(),
            bytes / 1_000_000,
            typed.as_millis(),
            trees.as_millis()
        );
    }
}
