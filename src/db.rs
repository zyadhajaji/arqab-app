//! Arqab's own index (`~/.arqab/arqab.sqlite`). It is a cache: deleting it
//! loses nothing, the next index rebuilds it. Schema changes go in MIGRATIONS
//! as new entries at the end, so upgrades never need manual steps.

use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;

const MIGRATIONS: &[&str] = &[
    // 1: initial schema
    r#"
    CREATE TABLE projects (
        path TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        is_git INTEGER NOT NULL DEFAULT 0,
        branch TEXT,
        dirty INTEGER NOT NULL DEFAULT 0,
        last_commit TEXT,
        last_commit_at INTEGER,
        remote TEXT,
        found_by TEXT NOT NULL DEFAULT ''
    );
    CREATE TABLE sessions (
        id TEXT PRIMARY KEY,
        source TEXT NOT NULL,
        cwd TEXT,
        project_path TEXT,
        title TEXT NOT NULL,
        started_at INTEGER,
        updated_at INTEGER,
        message_count INTEGER NOT NULL,
        origin TEXT NOT NULL
    );
    CREATE INDEX sessions_project ON sessions(project_path, updated_at DESC);
    CREATE INDEX sessions_updated ON sessions(updated_at DESC);
    CREATE INDEX sessions_origin ON sessions(origin);
    CREATE TABLE messages (
        session_id TEXT NOT NULL,
        idx INTEGER NOT NULL,
        role TEXT NOT NULL,
        text TEXT NOT NULL,
        ts INTEGER,
        PRIMARY KEY (session_id, idx)
    );
    CREATE VIRTUAL TABLE messages_fts USING fts5(
        text, session_id UNINDEXED, idx UNINDEXED, tokenize = 'unicode61'
    );
    CREATE TABLE known_projects (
        path TEXT NOT NULL,
        name TEXT NOT NULL,
        origin TEXT NOT NULL,
        PRIMARY KEY (path, origin)
    );
    CREATE TABLE indexed_origins (
        origin TEXT PRIMARY KEY,
        mtime INTEGER NOT NULL,
        size INTEGER NOT NULL
    );
    "#,
    // 2: chats imported from other computers
    r#"
    ALTER TABLE sessions ADD COLUMN machine TEXT;
    "#,
    // 3: sub-agent logs and child sessions hang off a parent chat. Search rows
    // now share the rowid of their `messages` row, so one chat's rows can be
    // removed without scanning the search table. (Never VACUUM this database:
    // it may renumber `messages` rowids. Delete the file instead; it is a cache.)
    r#"
    ALTER TABLE sessions ADD COLUMN parent_id TEXT;
    ALTER TABLE sessions ADD COLUMN kind TEXT NOT NULL DEFAULT 'chat';
    ALTER TABLE sessions ADD COLUMN agent TEXT;
    CREATE INDEX sessions_parent ON sessions(parent_id);
    DELETE FROM messages_fts;
    INSERT INTO messages_fts(rowid, text, session_id, idx) SELECT rowid, text, session_id, idx FROM messages;
    "#,
    // 4: one project across computers and folders
    r#"
    ALTER TABLE projects ADD COLUMN slug TEXT;
    ALTER TABLE projects ADD COLUMN aliases TEXT NOT NULL DEFAULT '[]';
    CREATE INDEX projects_slug ON projects(slug);
    "#,
    // 5: the Claude reader now finds sub-agent runs and the desktop app's chats in
    // files it already read; read every file once more.
    r#"
    DELETE FROM indexed_origins;
    "#,
    // 6: the Codex reader now files Codex's own review runs under their chat and skips
    // the blocks Codex adds to your messages; read Codex files once more.
    r#"
    DELETE FROM indexed_origins WHERE origin LIKE '%rollout-%';
    "#,
    // 7: the Claude reader now leaves out the <system-reminder> blocks the apps add to
    // your messages; read Claude files once more.
    r#"
    DELETE FROM indexed_origins WHERE origin NOT LIKE '%rollout-%';
    "#,
];

pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    // The web app, its indexer and the command line each hold their own
    // connection; wait for a writer to finish instead of failing at once.
    conn.busy_timeout(std::time::Duration::from_secs(30))?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    // Tests make a new index each: waiting for the disk took most of their time.
    conn.execute_batch(if cfg!(test) { "PRAGMA synchronous = OFF;" } else { "PRAGMA synchronous = NORMAL;" })?;
    migrate(&conn, MIGRATIONS.len())?;
    Ok(conn)
}

/// Applies the migrations not yet applied, up to number `upto`.
fn migrate(conn: &Connection, upto: usize) -> Result<()> {
    let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().take(upto).skip(version) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_connection_waits_and_can_read_during_a_write() {
        let dir = std::env::temp_dir().join(format!("arqab-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("arqab.sqlite");
        let mut writer = open(&path).unwrap();
        let reader = open(&path).unwrap();
        assert_eq!(reader.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap(), 30_000);

        let tx = writer.transaction().unwrap();
        tx.execute("INSERT INTO indexed_origins (origin, mtime, size) VALUES ('x', 1, 1)", []).unwrap();
        // Mid-write, the other connection still reads (and sees the old state).
        assert_eq!(reader.query_row("SELECT COUNT(*) FROM indexed_origins", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        tx.commit().unwrap();
        assert_eq!(reader.query_row("SELECT COUNT(*) FROM indexed_origins", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        drop((writer, reader));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_old_index_upgrades_and_keeps_its_search_rows() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn, 1).unwrap();
        conn.execute_batch(
            "INSERT INTO sessions (id, source, title, message_count, origin) VALUES ('claude:1', 'claude', 't', 2, 'a');
             INSERT INTO messages (session_id, idx, role, text) VALUES ('claude:1', 0, 'user', 'stripe webhook'), ('claude:1', 1, 'assistant', 'done');
             INSERT INTO messages_fts (text, session_id, idx) VALUES ('filler', 'x', 9), ('stripe webhook', 'claude:1', 0), ('done', 'claude:1', 1);
             DELETE FROM messages_fts WHERE session_id = 'x';",
        )
        .unwrap();
        migrate(&conn, MIGRATIONS.len()).unwrap();
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, usize>(0)).unwrap(), MIGRATIONS.len());
        // Every search row now sits on its message's rowid.
        let linked: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM messages m JOIN messages_fts f ON f.rowid = m.rowid WHERE f.session_id = m.session_id AND f.idx = m.idx",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(linked, 2);
        let hit: String = conn.query_row("SELECT session_id FROM messages_fts WHERE messages_fts MATCH 'stripe'", [], |r| r.get(0)).unwrap();
        assert_eq!(hit, "claude:1");
        let (kind, slug): (String, Option<String>) = conn
            .query_row("SELECT s.kind, (SELECT slug FROM projects) FROM sessions s", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((kind.as_str(), slug), ("chat", None));
    }
}
