//! Codex keeps one JSONL "rollout" file per chat in `~/.codex/sessions/YYYY/MM/DD/`
//! (and `~/.codex/archived_sessions/`).

use super::{files_everywhere, json_time, title_from, Msg, Origin, ReadResult, Session};
use crate::config::Config;
use anyhow::Result;
use serde_json::Value;
use std::io::{BufRead, BufReader};

pub fn list(cfg: &Config) -> Vec<Origin> {
    let keep = |p: &std::path::Path| {
        p.extension().is_some_and(|e| e == "jsonl")
            && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rollout-"))
    };
    let mut out = files_everywhere(cfg, &cfg.codex_dir, "codex", "sessions", keep);
    out.extend(files_everywhere(cfg, &cfg.codex_dir, "codex", "archived_sessions", keep));
    out
}

pub fn read(origin: &Origin) -> Result<ReadResult> {
    let file = std::fs::File::open(&origin.path)?;
    let mut id = origin.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (mut cwd, mut started) = (None, None);
    // A run Codex started on its own inside a chat (e.g. the "guardian" that reviews an
    // action before it runs) names the chat it belongs to.
    let (mut parent, mut agent) = (None, None);
    let mut messages = Vec::new();

    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let ts = json_time(v.get("timestamp"));
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        // Newer files wrap each record as {type, payload}; older ones are bare.
        let item = match kind {
            "session_meta" => {
                let p = v.get("payload").unwrap_or(&Value::Null);
                if let Some(s) = p.get("id").and_then(Value::as_str) {
                    id = s.to_owned();
                }
                cwd = p.get("cwd").and_then(Value::as_str).map(str::to_owned).or(cwd);
                started = json_time(p.get("timestamp")).or(ts);
                if let Some(t) = p.get("parent_thread_id").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                    parent = Some(format!("codex:{t}"));
                    agent = p.pointer("/source/subagent").map(subagent_name).or(Some("sub-agent".into()));
                }
                continue;
            }
            "response_item" => v.get("payload").unwrap_or(&Value::Null),
            "message" => &v,
            _ => continue,
        };
        if item.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let role = item.get("role").and_then(Value::as_str).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let text = content_text(item.get("content"));
        if text.trim().is_empty() {
            continue;
        }
        messages.push(Msg { role: role.to_owned(), text, ts });
    }

    if messages.is_empty() {
        return Ok(ReadResult::default());
    }
    // A chat that only ever had attachments and pictures from you is named by its first answer.
    let title = messages
        .iter()
        .find(|m| m.role == "user")
        .or_else(|| messages.first())
        .map(|m| title_from(&m.text, 90))
        .unwrap_or_default();
    Ok(ReadResult {
        sessions: vec![Session {
            id: format!("codex:{id}"),
            source: "codex",
            cwd,
            title,
            started_at: started.or_else(|| messages.first().and_then(|m| m.ts)),
            updated_at: messages.iter().rev().find_map(|m| m.ts).or(Some(origin.mtime)),
            messages,
            kind: if parent.is_some() { "subagent" } else { "chat" },
            parent,
            agent,
            ..Session::default()
        }],
        projects: vec![],
    })
}

/// The text you wrote. Codex puts its own blocks (plugin lists, your environment,
/// attachments, image markers) in the same message, each its own part; those are left out.
fn content_text(content: Option<&Value>) -> String {
    let parts: Vec<&str> = match content {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(parts)) => parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect(),
        _ => vec![],
    };
    parts.into_iter().filter_map(yours).collect::<Vec<_>>().join("\n")
}

fn yours(part: &str) -> Option<&str> {
    // An attachment list may end with the request itself.
    if let Some((_, request)) = part.split_once("## My request for Codex:") {
        return Some(request.trim()).filter(|r| !r.is_empty());
    }
    (!part.trim().is_empty() && !is_injected(part)).then_some(part)
}

/// Codex adds its own context blocks as "user" messages; those are not yours.
fn is_injected(text: &str) -> bool {
    let t = text.trim_start();
    [
        "<environment_context>",
        "<user_instructions>",
        "<permissions",
        "# AGENTS.md",
        "<turn_aborted>",
        "<recommended_plugins>",
        "<in-app-browser-context",
        "<send_user_message_question_reply>",
        "<image",
        "</image>",
        // Attachments only; the request itself, when there is one, is split off first.
        "# Files mentioned by the user",
        "# Files pasted by the user",
    ]
        .iter()
        .any(|p| t.starts_with(p))
}

/// `{"other": "guardian"}`, `"review"` or `{"thread_spawn": {...}}` as a short name.
fn subagent_name(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => match o.iter().next() {
            Some((_, Value::String(s))) => s.clone(),
            Some((k, _)) => k.replace('_', " "),
            None => "sub-agent".into(),
        },
        _ => "sub-agent".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ReadResult {
        let dir = std::env::temp_dir().join(format!("arqab-codex-{}-{}", std::process::id(), text.len()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-x.jsonl");
        std::fs::write(&path, text).unwrap();
        let r = read(&Origin { key: "k".into(), path, mtime: 1, size: 1, machine: None }).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        r
    }

    const MSG: &str = r#"{"type":"response_item","payload":{"type":"message","role":"ROLE","content":[{"type":"input_text","text":"TEXT"}]}}"#;
    fn msg(role: &str, text: &str) -> String {
        MSG.replace("ROLE", role).replace("TEXT", text)
    }

    #[test]
    fn a_guardian_run_sits_under_its_chat() {
        let meta = r#"{"type":"session_meta","payload":{"id":"g1","parent_thread_id":"c1","cwd":"C:/x","source":{"subagent":{"other":"guardian"}}}}"#;
        let lines = [meta.to_owned(), msg("user", "The following is the Codex agent history"), msg("assistant", "allow")];
        let r = parse(&lines.join("\n"));
        let s = &r.sessions[0];
        assert_eq!((s.id.as_str(), s.kind, s.parent.as_deref(), s.agent.as_deref()), ("codex:g1", "subagent", Some("codex:c1"), Some("guardian")));
    }

    #[test]
    fn injected_blocks_are_not_the_title() {
        let meta = r#"{"type":"session_meta","payload":{"id":"c1","cwd":"C:/x"}}"#;
        // JSON escapes: the file holds `\n`, the message real line breaks.
        let files = r"# Files mentioned by the user:\n\n## a.png: C:/a.png\n## My request for Codex:\nfix the header";
        let lines = [meta.to_owned(), msg("user", r"<recommended_plugins>\n- Airtable"), msg("user", files), msg("assistant", "ok")];
        let r = parse(&lines.join("\n"));
        let s = &r.sessions[0];
        assert_eq!((s.title.as_str(), s.kind, s.messages.len()), ("fix the header", "chat", 2));
    }

    #[test]
    fn codex_blocks_inside_one_message_are_dropped_and_your_text_kept() {
        let meta = r#"{"type":"session_meta","payload":{"id":"c2","cwd":"C:/x"}}"#;
        let one = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[
            {"type":"input_text","text":"<recommended_plugins>\n- Box"},
            {"type":"input_text","text":"<environment_context>\n<cwd>C:/x</cwd>"},
            {"type":"input_text","text":"<image name=[Image #1] path=\"C:/a.png\">"},
            {"type":"input_image","image_url":""},
            {"type":"input_text","text":"</image>"},
            {"type":"input_text","text":"make the header smaller"}]}}"#
            .replace('\n', "");
        let s = &parse(&[meta.to_owned(), one, msg("assistant", "done")].join("\n")).sessions[0];
        assert_eq!((s.title.as_str(), s.messages[0].text.as_str()), ("make the header smaller", "make the header smaller"));
    }
}
