//! The Claude desktop app's agent sessions. Each one is a folder
//! `local-agent-mode-sessions/<account>/<org>/local_<id>/` holding `audit.jsonl`
//! (the transcript), with a `local_<id>.json` file of details next to the folder.
//!
//! That details file also holds your account name, email address, the whole
//! system prompt and the connector setup. Arqab reads it only through `Sidecar`,
//! which has no place to put any of those.

use super::claude::{for_each_line, is_noise, Message, Str, Time};
use super::{archives, origin_for, title_from, Msg, Origin, ReadResult, Session};
use crate::config::Config;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// The folder inside the app's data folder that holds the sessions.
pub const SESSIONS_DIR: &str = "local-agent-mode-sessions";

/// The only parts of a session's details file that Arqab ever reads, keeps or
/// copies. Every other key in the file is skipped while reading and never
/// reaches memory as a value; `arqab import` writes this struct, not the file.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sidecar {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Milliseconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_activity_at: Option<i64>,
    /// The folders you pointed the session at.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub user_selected_folders: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl Sidecar {
    /// Reads the details file of the session in `folder` (`.../local_<id>`).
    /// A missing or unreadable file gives an empty one.
    pub fn read(folder: &Path) -> Sidecar {
        std::fs::read(sidecar_path(folder)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }
}

/// `.../local_<id>.json` for the session folder `.../local_<id>`.
pub fn sidecar_path(folder: &Path) -> PathBuf {
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(".json");
    folder.with_file_name(name)
}

/// Every `audit.jsonl` under `root`, at most `depth` folders down. Folders that
/// hold a session's files rather than chats are never entered.
pub fn audit_files(root: &Path, depth: usize) -> Vec<PathBuf> {
    const NOT_CHATS: [&str; 6] = [".claude", "outputs", "uploads", "shim-lib", "shim-perm", "rpm"];
    if !root.is_dir() {
        return vec![];
    }
    walkdir::WalkDir::new(root)
        .follow_links(false)
        .max_depth(depth)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !(e.file_type().is_dir() && NOT_CHATS.iter().any(|n| e.file_name() == *n)))
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && e.file_name() == "audit.jsonl")
        .map(|e| e.into_path())
        .collect()
}

/// Where the desktop app keeps its data on this computer.
fn app_dirs(cfg: &Config) -> Vec<PathBuf> {
    if !cfg.desktop_dirs.is_empty() {
        return cfg.desktop_dirs.clone();
    }
    // %APPDATA%\Claude, ~/Library/Application Support/Claude, ~/.config/Claude.
    let mut out: Vec<PathBuf> = dirs::config_dir().map(|d| d.join("Claude")).into_iter().collect();
    // The Windows Store build: %LOCALAPPDATA%\Claude-Data\claude_<id>.
    if let Some(data) = dirs::data_local_dir().map(|d| d.join("Claude-Data")) {
        if let Ok(entries) = std::fs::read_dir(data) {
            let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            found.sort();
            out.extend(found);
        }
    }
    out
}

pub fn list(cfg: &Config) -> Vec<Origin> {
    let mut out = Vec::new();
    for dir in app_dirs(cfg) {
        // A folder you name in the config may be the sessions folder itself.
        let sessions = dir.join(SESSIONS_DIR);
        let root = if sessions.is_dir() || cfg.desktop_dirs.is_empty() { sessions } else { dir };
        out.extend(audit_files(&root, 5).into_iter().filter_map(origin));
    }
    for (machine, dir) in archives(cfg) {
        out.extend(audit_files(&dir.join("desktop"), 5).into_iter().filter_map(origin).map(|o| o.with_machine(&machine)));
    }
    out
}

/// The title and times sit in the details file, so a change there must re-read the session.
fn origin(audit: PathBuf) -> Option<Origin> {
    let sidecar = audit.parent().map(sidecar_path);
    let mut origin = origin_for(audit)?;
    if let Some(side) = sidecar.and_then(origin_for) {
        origin.mtime = origin.mtime.max(side.mtime);
        origin.size += side.size;
    }
    Some(origin)
}

pub fn read(origin: &Origin) -> Result<ReadResult> {
    let file = std::fs::File::open(&origin.path)?;
    let folder = origin.path.parent().unwrap_or(Path::new(""));
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    read_lines(origin, BufReader::with_capacity(1 << 16, file), &name, Sidecar::read(folder))
}

/// One line of `audit.jsonl`, the Agent SDK's stream. Only what is needed is
/// named; the rest (tool lists, connector setup, token counts) is skipped unread.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", default)]
    kind: Kind,
    #[serde(rename = "isReplay", default)]
    is_replay: Option<bool>,
    /// Set on lines that belong to a sub-agent running inside the session.
    #[serde(borrow, default)]
    parent_tool_use_id: Option<Str<'a>>,
    #[serde(borrow, default)]
    message: Option<Message<'a>>,
    #[serde(rename = "_audit_timestamp", default)]
    audit_timestamp: Time,
    #[serde(default)]
    timestamp: Time,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Kind {
    User,
    Assistant,
    /// `system`, `result`, `rate_limit_event` and whatever the app adds next.
    #[default]
    #[serde(other)]
    Other,
}

fn read_lines(origin: &Origin, reader: impl BufRead, folder_name: &str, sidecar: Sidecar) -> Result<ReadResult> {
    let mut messages: Vec<Msg> = Vec::new();
    // The `message.id` of the reply at the end of `messages`; none when a message of yours is last.
    let mut last_reply: Option<String> = None;

    for_each_line(reader, |line| {
        // A line that is not valid JSON (a write cut short, say) is skipped, not fatal.
        let Ok(v) = serde_json::from_slice::<Line>(line) else { return };
        if v.parent_tool_use_id.is_some() {
            return;
        }
        let ts = v.audit_timestamp.0.or(v.timestamp.0);
        let Some(msg) = v.message else { return };
        let text = msg.content.0;
        if text.trim().is_empty() {
            return;
        }
        match v.kind {
            Kind::User => {
                // The app writes each message you send twice: once as sent, once as an echo.
                // Should an echo ever come without its mark, the same words twice in a row
                // with no reply between are still one message.
                let repeat = messages.last().is_some_and(|m| m.role == "user" && m.text == text);
                if v.is_replay == Some(true) || repeat || is_noise(&text) {
                    return;
                }
                last_reply = None;
                messages.push(Msg { role: "user".into(), text, ts });
            }
            Kind::Assistant => {
                // One reply arrives as several lines (thinking, text, tool calls), all with the
                // same id. A reply with no id is never merged with another.
                let id = msg.id.map(|s| s.0.into_owned()).filter(|id| !id.is_empty());
                match messages.last_mut() {
                    Some(last) if id.is_some() && last_reply == id => {
                        last.text.push('\n');
                        last.text.push_str(&text);
                    }
                    _ => {
                        messages.push(Msg { role: "assistant".into(), text, ts });
                        last_reply = id;
                    }
                }
            }
            Kind::Other => {}
        }
    });

    if messages.is_empty() || folder_name.is_empty() {
        return Ok(ReadResult::default());
    }
    let seconds = |ms: Option<i64>| ms.filter(|ms| *ms > 0).map(|ms| ms / 1000);
    let title = sidecar
        .title
        .as_deref()
        .map(|t| title_from(t, 90))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| messages.iter().find(|m| m.role == "user").map(|m| title_from(&m.text, 90)).unwrap_or_default());
    // A session started by another session (a "dispatch") is shown under the one that started it.
    let parent = match (sidecar.session_type.as_deref(), sidecar.parent_session_id.as_deref()) {
        (Some("dispatch_child"), Some(parent)) if !parent.trim().is_empty() && parent != folder_name => Some(format!("desktop:{parent}")),
        _ => None,
    };
    Ok(ReadResult {
        sessions: vec![Session {
            // The folder's name, not the id inside the lines: that one changes when a session is resumed.
            id: format!("desktop:{folder_name}"),
            source: "desktop",
            // The session's own working folder is a throw-away; only a folder you picked says which project this was.
            cwd: sidecar.user_selected_folders.iter().find(|f| !f.trim().is_empty()).cloned(),
            title,
            started_at: seconds(sidecar.created_at).or_else(|| messages.iter().find_map(|m| m.ts)),
            updated_at: seconds(sidecar.last_activity_at).or_else(|| messages.iter().rev().find_map(|m| m.ts)).or(Some(origin.mtime)),
            kind: if parent.is_some() { "child" } else { "chat" },
            parent,
            messages,
            ..Session::default()
        }],
        projects: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Modelled on real lines: every line carries `_audit_timestamp` and `_audit_hmac`; a message you
    // send is written once as sent and once as an `isReplay` echo; a reply comes one block per line.
    const AUDIT: &str = r#"{"type":"user","uuid":"u1","session_id":"cli-1","parent_tool_use_id":null,"client_platform":"desktop","message":{"role":"user","content":"Tidy up the invoices folder"},"_audit_timestamp":"2026-12-06T12:00:00.000Z","_audit_hmac":"aa"}
{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"},"uuid":"u2","session_id":"cli-1","_audit_timestamp":"2026-12-06T12:00:01.000Z","_audit_hmac":"aa"}
{"type":"system","subtype":"init","cwd":"C:\\Users\\zz\\AppData\\Roaming\\Claude\\local-agent-mode-sessions\\a\\o\\local_1\\outputs","session_id":"cli-1","tools":["Bash"],"mcp_servers":[{"name":"mail","status":"connected"}],"model":"claude-opus-4-7","permissionMode":"default","slash_commands":[],"apiKeySource":"none","uuid":"u3","_audit_timestamp":"2026-12-06T12:00:01.000Z","_audit_hmac":"aa"}
{"type":"system","subtype":"status","status":"requesting","uuid":"u4","session_id":"cli-1","_audit_timestamp":"2026-12-06T12:00:01.000Z","_audit_hmac":"aa"}
{"type":"user","message":{"role":"user","content":"Tidy up the invoices folder"},"session_id":"cli-1","parent_tool_use_id":null,"uuid":"u1","timestamp":"2026-12-06T12:00:00.100Z","isReplay":true,"_audit_timestamp":"2026-12-06T12:00:02.000Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"model":"claude-opus-4-7","id":"msg_1","type":"message","role":"assistant","content":[{"type":"thinking","thinking":"plan","signature":"sig"}],"stop_reason":null,"usage":{"input_tokens":3}},"parent_tool_use_id":null,"session_id":"cli-1","uuid":"u5","_audit_timestamp":"2026-12-06T12:00:03.000Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"model":"claude-opus-4-7","id":"msg_1","type":"message","role":"assistant","content":[{"type":"text","text":"I'll look at the folder first."}],"stop_reason":null},"parent_tool_use_id":null,"session_id":"cli-1","uuid":"u6","_audit_timestamp":"2026-12-06T12:00:04.000Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"model":"claude-opus-4-7","id":"msg_1","type":"message","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}],"stop_reason":null},"parent_tool_use_id":null,"session_id":"cli-1","uuid":"u7","_audit_timestamp":"2026-12-06T12:00:05.000Z","_audit_hmac":"aa"}
{"type":"system","subtype":"permission_request","uuid":"u8","session_id":"cli-1","tool_name":"Bash","tool_input":{"command":"ls"},"_audit_timestamp":"2026-12-06T12:00:05.000Z","_audit_hmac":"aa"}
{"type":"user","message":{"role":"user","content":[{"tool_use_id":"t1","type":"tool_result","content":"a.pdf b.pdf"}]},"parent_tool_use_id":null,"session_id":"cli-1","uuid":"u9","timestamp":"2026-12-06T12:00:06.000Z","tool_use_result":{"stdout":"a.pdf b.pdf"},"_audit_timestamp":"2026-12-06T12:00:06.000Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"model":"claude-opus-4-7","id":"msg_1","type":"message","role":"assistant","content":[{"type":"text","text":"Two files so far."}]},"parent_tool_use_id":null,"session_id":"cli-1","uuid":"u10","_audit_timestamp":"2026-12-06T12:00:07.000Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"model":"claude-opus-4-7","id":"msg_9","type":"message","role":"assistant","content":[{"type":"text","text":"inner agent chatter"}]},"parent_tool_use_id":"t7","session_id":"cli-1","uuid":"u11","_audit_timestamp":"2026-12-06T12:00:07.500Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"model":"claude-opus-4-7","id":"msg_2","type":"message","role":"assistant","content":[{"type":"text","text":"Done: both invoices are filed."}]},"parent_tool_use_id":null,"session_id":"cli-1","uuid":"u12","_audit_timestamp":"2026-12-06T12:00:08.000Z","_audit_hmac":"aa"}
{"type":"result","subtype":"success","is_error":false,"duration_ms":8000,"num_turns":3,"result":"Done: both invoices are filed.","session_id":"cli-1","total_cost_usd":0.1,"uuid":"u13","_audit_timestamp":"2026-12-06T12:00:09.000Z","_audit_hmac":"aa"}
{"type":"user","uuid":"u14","session_id":"cli-2","parent_tool_use_id":null,"client_platform":"desktop","message":{"role":"user","content":"Thanks, now zip them"},"_audit_timestamp":"2026-12-06T12:05:00.000Z","_audit_hmac":"aa"}
{"type":"user","message":{"role":"user","content":"Thanks, now zip them"},"session_id":"cli-2","parent_tool_use_id":null,"uuid":"u14","timestamp":"2026-12-06T12:05:00.100Z","isReplay":true,"_audit_timestamp":"2026-12-06T12:05:01.000Z","_audit_hmac":"aa"}
"#;

    // A details file with the private keys the real one has, in the real order (they come last).
    const SIDECAR: &str = r#"{"sessionId":"local_1","processName":"busy-keen-fox","cliSessionId":"cli-2","cwd":"C:\\Users\\zz\\AppData\\Roaming\\Claude\\local-agent-mode-sessions\\a\\o\\local_1\\outputs","userSelectedFolders":["C:\\Users\\zz\\Documents\\Claude\\Projects\\invoices"],"createdAt":1796558400427,"lastActivityAt":1796558700330,"model":"claude-opus-4-7","isArchived":false,"title":"Invoice tidy-up","initialMessage":"Tidy up the invoices folder","slashCommands":["x"],"remoteMcpServersConfig":[{"name":"mail","url":"https://mcp.example/secret-path","headers":{"Authorization":"Bearer TOKEN-123"}}],"egressAllowedDomains":["example.org"],"memoryEnabled":true,"systemPrompt":"You are SECRET-PROMPT, an assistant...","accountName":"Zed Example","emailAddress":"zed@example.org"}"#;

    const PRIVATE: [&str; 9] = ["zed@example.org", "Zed Example", "SECRET-PROMPT", "TOKEN-123", "secret-path", "emailAddress", "accountName", "systemPrompt", "remoteMcpServersConfig"];

    fn origin(path: &str) -> Origin {
        Origin { key: path.into(), path: path.into(), mtime: 7, size: 0, machine: None }
    }

    fn parse(audit: &str, sidecar: &str) -> Session {
        let sidecar = serde_json::from_str(sidecar).unwrap_or_default();
        read_lines(&origin("local_1/audit.jsonl"), audit.as_bytes(), "local_1", sidecar).unwrap().sessions.remove(0)
    }

    #[test]
    fn a_session_is_read_once_through() {
        let s = parse(AUDIT, SIDECAR);
        let got: Vec<(&str, &str)> = s.messages.iter().map(|m| (m.role.as_str(), m.text.as_str())).collect();
        assert_eq!(
            got,
            [
                ("user", "Tidy up the invoices folder"),
                // Three lines of one reply; the thinking and the tool call are left out.
                ("assistant", "I'll look at the folder first.\nTwo files so far."),
                ("assistant", "Done: both invoices are filed."),
                ("user", "Thanks, now zip them"),
            ]
        );
        // The folder name, not the id in the lines (which changed from cli-1 to cli-2 on resume).
        assert_eq!((s.id.as_str(), s.source, s.kind, s.parent), ("desktop:local_1", "desktop", "chat", None));
        assert_eq!(s.title, "Invoice tidy-up");
        assert_eq!(s.cwd.as_deref(), Some("C:\\Users\\zz\\Documents\\Claude\\Projects\\invoices"));
        assert_eq!((s.started_at, s.updated_at), (Some(1_796_558_400), Some(1_796_558_700)));
        // Each message carries the time it was logged.
        assert_eq!(s.messages[0].ts, Some(1_796_558_400));
        assert_eq!(s.messages[1].ts, Some(1_796_558_404));
    }

    #[test]
    fn the_echo_of_a_message_is_dropped() {
        let s = parse(AUDIT, "{}");
        assert_eq!(s.messages.iter().filter(|m| m.text == "Tidy up the invoices folder").count(), 1);
        assert_eq!(s.messages.iter().filter(|m| m.text == "Thanks, now zip them").count(), 1);

        // An echo that lost its mark is still dropped; the same words after a reply are a new message.
        let said = |uuid: &str| format!(r#"{{"type":"user","uuid":"{uuid}","parent_tool_use_id":null,"message":{{"role":"user","content":"again"}},"_audit_hmac":"aa"}}"#);
        let reply = r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"ok"}]},"parent_tool_use_id":null}"#;
        let thinking = r#"{"type":"assistant","message":{"id":"m0","content":[{"type":"thinking","thinking":"hm"}]},"parent_tool_use_id":null}"#;
        let s = parse(&format!("{}\n{thinking}\n{}\n{reply}\n{}\n", said("a"), said("b"), said("c")), "{}");
        let roles: Vec<&str> = s.messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);

        // An echo alone (its first copy missing) is not kept either: the mark decides.
        let only_echo = r#"{"type":"user","isReplay":true,"message":{"role":"user","content":"echo"}}"#;
        let s = parse(&format!("{only_echo}\n{reply}\n"), "{}");
        assert_eq!(s.messages.len(), 1);
    }

    #[test]
    fn replies_merge_only_within_one_message_id() {
        let line = |id: &str, text: &str| format!(r#"{{"type":"assistant","message":{{{id}"content":[{{"type":"text","text":"{text}"}}]}},"parent_tool_use_id":null}}"#);
        let text = [line(r#""id":"m1","#, "a"), line(r#""id":"m1","#, "b"), line(r#""id":"m2","#, "c"), line("", "d"), line("", "e")].join("\n");
        let s = parse(&text, "{}");
        let got: Vec<&str> = s.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(got, ["a\nb", "c", "d", "e"]);
    }

    #[test]
    fn without_a_details_file_the_chat_still_reads() {
        for sidecar in ["", "{}", "not json", "[]", r#"{"title":"  ","userSelectedFolders":[],"createdAt":0}"#, r#"{"title":7}"#] {
            let s = parse(AUDIT, sidecar);
            assert_eq!((s.title.as_str(), s.cwd.as_deref()), ("Tidy up the invoices folder", None), "{sidecar}");
            assert_eq!((s.started_at, s.updated_at), (Some(1_796_558_400), Some(1_796_558_700)));
        }
    }

    #[test]
    fn a_dispatched_session_hangs_off_the_one_that_started_it() {
        let s = parse(AUDIT, r#"{"title":"Zip task","sessionType":"dispatch_child","parentSessionId":"local_ditto_9","dispatchParentOrigin":"x"}"#);
        assert_eq!((s.kind, s.parent.as_deref()), ("child", Some("desktop:local_ditto_9")));
        // The dispatching session itself, and a child that names no parent, are ordinary chats.
        for sidecar in [r#"{"sessionType":"agent"}"#, r#"{"sessionType":"dispatch_child"}"#, r#"{"parentSessionId":"local_ditto_9"}"#, r#"{"sessionType":"dispatch_child","parentSessionId":"local_1"}"#] {
            let s = parse(AUDIT, sidecar);
            assert_eq!((s.kind, s.parent), ("chat", None), "{sidecar}");
        }
    }

    #[test]
    fn a_broken_line_does_not_lose_the_session() {
        let cut_short = r#"{"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"half a li"#;
        let odd = r#"{"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":{"not":"expected"}}}"#;
        let newer = r#"{"type":"system","subtype":"thinking_tokens","tokens":12,"message":"a string here","_audit_timestamp":5}"#;
        let mut bytes = format!("{cut_short}\n\nnot json\n{odd}\n{newer}\n[]\n7\n").into_bytes();
        bytes.extend_from_slice(b"\xff\xfe\n");
        bytes.extend_from_slice(AUDIT.as_bytes());
        let s = read_lines(&origin("local_1/audit.jsonl"), &bytes[..], "local_1", Sidecar::default()).unwrap().sessions.remove(0);
        assert_eq!(s.messages.len(), 4);
        // Nothing but noise is no session.
        assert!(read_lines(&origin("local_1/audit.jsonl"), &b"not json\n{}\n"[..], "local_1", Sidecar::default()).unwrap().sessions.is_empty());
    }

    #[test]
    fn the_details_struct_cannot_hold_private_fields() {
        let sidecar: Sidecar = serde_json::from_str(SIDECAR).unwrap();
        // What was read: the whitelisted values, and they are right.
        assert_eq!(sidecar.title.as_deref(), Some("Invoice tidy-up"));
        assert_eq!(sidecar.model.as_deref(), Some("claude-opus-4-7"));
        assert_eq!((sidecar.created_at, sidecar.last_activity_at, sidecar.is_archived), (Some(1_796_558_400_427), Some(1_796_558_700_330), Some(false)));

        // Whatever way the struct is written out, nothing private is in it.
        let json = serde_json::to_string(&sidecar).unwrap();
        let debug = format!("{sidecar:?}");
        for private in PRIVATE {
            assert!(!json.contains(private), "{private} in the saved copy");
            assert!(!debug.contains(private), "{private} in the struct");
        }
        // And it has no keys beyond the eight allowed ones, even with every field set.
        let full = Sidecar { session_type: Some("dispatch_child".into()), parent_session_id: Some("local_ditto_9".into()), ..sidecar };
        let value: serde_json::Value = serde_json::to_value(&full).unwrap();
        let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["createdAt", "isArchived", "lastActivityAt", "model", "parentSessionId", "sessionType", "title", "userSelectedFolders"]);
        // The session built from it carries nothing private either.
        let session = format!("{:?}", parse(AUDIT, SIDECAR));
        for private in PRIVATE {
            assert!(!session.contains(private), "{private} in the session");
        }
    }

    /// Reads every real session under the folders in `ARQAB_DESKTOP_DIRS` (separated by `;`)
    /// and prints counts only, never a title or a message.
    /// `ARQAB_DESKTOP_DIRS=<folder> cargo test --release real_desktop_sessions -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_desktop_sessions() {
        let Some(dirs) = std::env::var_os("ARQAB_DESKTOP_DIRS") else { return };
        let dirs: Vec<PathBuf> = dirs.to_string_lossy().split(';').map(PathBuf::from).collect();
        let cfg = Config { desktop_dirs: dirs, archive_dir: "no-archive-here".into(), ..Config::default() };
        let origins = list(&cfg);
        let started = std::time::Instant::now();
        let (mut sessions, mut messages, mut users, mut titled, mut with_folder, mut children, mut bytes) = (0, 0, 0, 0, 0, 0, 0);
        for o in &origins {
            bytes += std::fs::metadata(&o.path).unwrap().len();
            for s in read(o).unwrap().sessions {
                assert!(s.id.starts_with("desktop:local_"));
                // No message of yours is in twice in a row.
                assert!(s.messages.windows(2).all(|w| !(w[0].role == "user" && w[1].role == "user" && w[0].text == w[1].text)));
                sessions += 1;
                messages += s.messages.len();
                users += s.messages.iter().filter(|m| m.role == "user").count();
                titled += usize::from(Sidecar::read(o.path.parent().unwrap()).title.is_some());
                with_folder += usize::from(s.cwd.is_some());
                children += usize::from(s.kind == "child" && s.parent.is_some());
            }
        }
        println!(
            "{} transcripts ({} KB): {sessions} sessions, {messages} messages ({users} yours), {titled} titled by the app, {with_folder} with a folder, {children} dispatched; {} ms",
            origins.len(),
            bytes / 1000,
            started.elapsed().as_millis()
        );
    }

    fn write_session(dir: &Path, name: &str, sidecar: &str) -> PathBuf {
        let folder = dir.join(name);
        for sub in [".claude", "outputs/nested", "uploads", "shim-lib"] {
            std::fs::create_dir_all(folder.join(sub)).unwrap();
        }
        std::fs::write(folder.join("audit.jsonl"), AUDIT).unwrap();
        std::fs::write(folder.join(".audit-key"), "KEY").unwrap();
        // Files with the transcript's name where transcripts are not.
        std::fs::write(folder.join("outputs/nested/audit.jsonl"), AUDIT).unwrap();
        std::fs::write(folder.join(".claude/audit.jsonl"), AUDIT).unwrap();
        std::fs::write(dir.join(format!("{name}.json")), sidecar).unwrap();
        folder
    }

    #[test]
    fn lists_sessions_here_and_in_the_archive() {
        let root = std::env::temp_dir().join(format!("arqab-desktop-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let org = root.join("app").join(SESSIONS_DIR).join("acct").join("org");
        let one = write_session(&org, "local_1", SIDECAR);
        let ditto = write_session(&org.join("agent"), "local_ditto_9", r#"{"sessionType":"agent"}"#);
        let old = write_session(&root.join("archive/old-pc/desktop/acct/org"), "local_1", "{}");
        // A sessions folder named directly in the config.
        let bare = write_session(&root.join("copied").join("acct").join("org"), "local_3", "{}");

        let cfg = Config { desktop_dirs: vec![root.join("app"), root.join("copied"), root.join("missing")], archive_dir: root.join("archive"), ..Config::default() };
        let mut found: Vec<(PathBuf, Option<String>)> = list(&cfg).into_iter().map(|o| (o.path, o.machine)).collect();
        found.sort();
        let mut want = vec![
            (one.join("audit.jsonl"), None),
            (ditto.join("audit.jsonl"), None),
            (old.join("audit.jsonl"), Some("old-pc".to_owned())),
            (bare.join("audit.jsonl"), None),
        ];
        want.sort();
        assert_eq!(found, want);

        // The details file is part of what makes a session "changed".
        let size = |cfg: &Config| list(cfg).into_iter().find(|o| o.path.starts_with(&one)).unwrap().size;
        assert_eq!(size(&cfg), (AUDIT.len() + SIDECAR.len()) as i64);
        std::fs::write(sidecar_path(&one), r#"{"title":"Renamed"}"#).unwrap();
        assert_eq!(size(&cfg), (AUDIT.len() + r#"{"title":"Renamed"}"#.len()) as i64);

        // Read from disk: the id is the folder's name and the title the new one.
        let o = list(&cfg).into_iter().find(|o| o.path.starts_with(&one)).unwrap();
        let s = read(&o).unwrap().sessions.remove(0);
        assert_eq!((s.id.as_str(), s.title.as_str()), ("desktop:local_1", "Renamed"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
