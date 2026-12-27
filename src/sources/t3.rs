//! T3 Code keeps everything in one SQLite database,
//! `~/.t3/userdata/statev2.sqlite`. Arqab opens it read-only and never writes to it.
//!
//! T3 Code changes its schema often, so every query checks that the table and
//! columns exist first; if T3 changes them, Arqab skips T3 chats instead of failing.

use super::{parse_time, title_from, KnownProject, Msg, Origin, ReadResult, Session};
use crate::config::Config;
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::PathBuf;

fn db_path(cfg: &Config) -> PathBuf {
    cfg.t3_home.join("userdata").join("statev2.sqlite")
}

pub fn list(cfg: &Config) -> Vec<Origin> {
    let db = db_path(cfg);
    let Some(mut origin) = super::origin_for(db.clone()) else { return vec![] };
    // Fresh writes land in the -wal file first, so it decides whether T3 changed.
    let mut wal = db.clone().into_os_string();
    wal.push("-wal");
    if let Some(w) = super::origin_for(PathBuf::from(wal)) {
        origin.mtime = origin.mtime.max(w.mtime);
        origin.size += w.size;
    }
    origin.key = "t3".into();
    vec![origin]
}

pub fn read(origin: &Origin) -> Result<ReadResult> {
    let conn = Connection::open_with_flags(
        &origin.path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
    )
    .with_context(|| format!("opening {}", origin.path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;

    let mut out = ReadResult::default();
    let mut project_roots: HashMap<String, String> = HashMap::new();

    if has_columns(&conn, "projection_projects", &["project_id", "title", "workspace_root"]) {
        let deleted = if has_columns(&conn, "projection_projects", &["deleted_at"]) { "WHERE deleted_at IS NULL" } else { "" };
        let mut stmt = conn.prepare(&format!(
            "SELECT project_id, title, workspace_root FROM projection_projects {deleted}"
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        for (id, name, root) in rows.flatten() {
            project_roots.insert(id, root.clone());
            out.projects.push(KnownProject { path: root, name });
        }
    }

    let threads_table = "orchestration_v2_projection_threads";
    if !has_columns(&conn, threads_table, &["thread_id", "project_id", "title", "created_at", "updated_at"]) {
        return Ok(out);
    }
    let deleted = if has_columns(&conn, threads_table, &["deleted_at"]) { "WHERE deleted_at IS NULL" } else { "" };
    let mut threads: Vec<Session> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    {
        let mut stmt = conn.prepare(&format!(
            "SELECT thread_id, project_id, title, created_at, updated_at FROM {threads_table} {deleted}"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        })?;
        for (id, project, title, created, updated) in rows.flatten() {
            by_id.insert(id.clone(), threads.len());
            threads.push(Session {
                id: format!("t3:{id}"),
                source: "t3",
                cwd: project_roots.get(&project).cloned(),
                title,
                started_at: parse_time(&created),
                updated_at: parse_time(&updated),
                messages: vec![],
                ..Session::default()
            });
        }
    }

    let msgs_table = "orchestration_v2_projection_messages";
    if has_columns(&conn, msgs_table, &["thread_id", "role", "created_at", "payload_json"]) {
        let text_col = if has_columns(&conn, msgs_table, &["search_text"]) { "search_text" } else { "NULL" };
        let streaming = if has_columns(&conn, msgs_table, &["streaming"]) { "WHERE streaming = 0" } else { "" };
        let mut stmt = conn.prepare(&format!(
            "SELECT thread_id, role, created_at, {text_col}, payload_json FROM {msgs_table} {streaming} ORDER BY thread_id, created_at"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for (thread, role, created, search_text, payload) in rows.flatten() {
            let Some(&i) = by_id.get(&thread) else { continue };
            let text = search_text.filter(|t| !t.trim().is_empty()).or_else(|| payload_text(&payload)).unwrap_or_default();
            if text.trim().is_empty() || (role != "user" && role != "assistant") {
                continue;
            }
            threads[i].messages.push(Msg { role, text, ts: parse_time(&created) });
        }
    }

    for t in &mut threads {
        if t.title.trim().is_empty() {
            t.title = t.messages.iter().find(|m| m.role == "user").map(|m| title_from(&m.text, 90)).unwrap_or_else(|| "Untitled thread".into());
        }
    }
    out.sessions = threads;
    Ok(out)
}

fn payload_text(payload: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    v.get("text").and_then(|t| t.as_str()).map(str::to_owned)
}

fn has_columns(conn: &Connection, table: &str, cols: &[&str]) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else { return false };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else { return false };
    let have: Vec<String> = rows.flatten().collect();
    !have.is_empty() && cols.iter().all(|c| have.iter().any(|h| h == c))
}
