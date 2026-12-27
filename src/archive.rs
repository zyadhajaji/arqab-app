//! `arqab import`: copies chat files from another computer (a USB stick, a
//! backup, a synced folder) into `<archive_dir>/<machine>/`, so they are
//! indexed next to this computer's chats. Only chat files are copied; settings,
//! caches and credentials are left behind. Running it again copies only what
//! is new or changed, so you can re-import from the same place any time.
//!
//! Three kinds of chats are picked up: Claude Code (`.claude/projects`), Codex
//! (`.codex/sessions`) and the Claude desktop app's agent sessions
//! (`local-agent-mode-sessions`). Of a desktop session only the transcript is
//! copied; its details file is written anew with the few fields Arqab shows.

use crate::config::Config;
use crate::sources::desktop;
use anyhow::{bail, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize)]
pub struct ImportReport {
    pub machine: String,
    pub into: String,
    /// Every folder chats were taken from.
    pub found: Vec<String>,
    /// How many of the chats are desktop app sessions.
    pub desktop_sessions: usize,
    pub copied: usize,
    pub unchanged: usize,
    pub bytes: u64,
    pub errors: Vec<String>,
}

/// One agent's chat folder on the source, and where it goes in the archive.
struct Part {
    from: PathBuf,
    to: PathBuf,
    keep: fn(&Path) -> bool,
}

fn is_jsonl(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "jsonl")
}

/// A Claude Code chat, a sub-agent's log, or the small file naming a sub-agent.
fn is_claude_chat(p: &Path) -> bool {
    is_jsonl(p)
        || (p.parent().and_then(Path::file_name).is_some_and(|d| d == "subagents")
            && p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".meta.json")))
}

fn is_rollout(p: &Path) -> bool {
    is_jsonl(p) && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rollout-"))
}

/// Finds Claude Code and Codex chat folders at `src`. `src` can be a home
/// folder or drive (holding `.claude` / `.codex`), or one of those folders itself.
fn find_parts(src: &Path, dest: &Path) -> Vec<Part> {
    let mut parts = Vec::new();
    let claude = [src.join(".claude"), src.join("claude"), src.to_path_buf()];
    if let Some(dir) = claude.iter().find(|d| d.join("projects").is_dir()) {
        parts.push(Part { from: dir.join("projects"), to: dest.join("claude").join("projects"), keep: is_claude_chat });
    }
    // `src` itself only counts as a Codex folder when it is not a Claude one:
    // `.claude/sessions` exists too, and holds no chats.
    let mut codex = vec![src.join(".codex"), src.join("codex")];
    if !src.join("projects").is_dir() {
        codex.push(src.to_path_buf());
    }
    if let Some(dir) = codex.iter().find(|d| d.join("sessions").is_dir() || d.join("archived_sessions").is_dir()) {
        for sub in ["sessions", "archived_sessions"] {
            if dir.join(sub).is_dir() {
                parts.push(Part { from: dir.join(sub), to: dest.join("codex").join(sub), keep: is_rollout });
            }
        }
    }
    parts
}

/// Desktop app sessions at `src`: each folder searched, with the transcripts found in it.
/// `src` can be a home folder or drive, the app's data folder, or a copy of its
/// `local-agent-mode-sessions` folder under any name.
fn find_desktop(src: &Path) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let sessions = desktop::SESSIONS_DIR;
    let mut places = vec![
        src.join(sessions),
        src.join("skills"),
        src.join("AppData").join("Roaming").join("Claude").join(sessions),
        src.join("Library").join("Application Support").join("Claude").join(sessions),
        src.join(".config").join("Claude").join(sessions),
    ];
    for data in [src.join("AppData").join("Local").join("Claude-Data"), src.join("Claude-Data")] {
        if let Ok(entries) = std::fs::read_dir(data) {
            places.extend(entries.flatten().map(|e| e.path().join(sessions)));
        }
    }
    let search = |dir: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = desktop::audit_files(dir, 5)
            .into_iter()
            .filter(|p| p.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().starts_with("local_")))
            .collect();
        found.sort();
        found
    };
    let mut out: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for dir in places {
        let found = search(&dir);
        if !found.is_empty() {
            out.push((dir, found));
        }
    }
    // None of the usual places: `src` itself may be the sessions folder, or a part of it.
    if out.is_empty() {
        let found = search(src);
        if !found.is_empty() {
            out.push((src.to_path_buf(), found));
        }
    }
    out
}

/// Where a desktop transcript goes below `<machine>/desktop`:
/// `<account>/<org>/local_<id>/audit.jsonl`, or `<account>/<org>/agent/local_ditto_<id>/audit.jsonl`.
/// The names come from the end of the path; a missing account or org becomes `_`.
fn desktop_target(audit: &Path, root: &Path) -> PathBuf {
    let rel = audit.strip_prefix(root).unwrap_or(audit);
    let parts: Vec<&std::ffi::OsStr> = rel.components().map(|c| c.as_os_str()).collect();
    let in_agent = parts.len() >= 3 && parts[parts.len() - 3] == "agent";
    let want = if in_agent { 5 } else { 4 };
    let mut out = PathBuf::new();
    for _ in parts.len()..want {
        out.push("_");
    }
    out.extend(&parts[parts.len().saturating_sub(want)..]);
    out
}

/// Copies one desktop session: its transcript, and a fresh details file holding
/// only what `desktop::Sidecar` can hold. The original details file (with the
/// account, the system prompt and the connector setup) is never copied, and the
/// session's signing key and working files are never touched.
fn import_desktop(audit: &Path, target: &Path, report: &mut ImportReport) -> Result<()> {
    match copy_if_changed(audit, target)? {
        Some(n) => {
            report.copied += 1;
            report.bytes += n;
        }
        None => report.unchanged += 1,
    }
    let (Some(from), Some(to)) = (audit.parent(), target.parent()) else { return Ok(()) };
    if desktop::sidecar_path(from).is_file() {
        let text = serde_json::to_string_pretty(&desktop::Sidecar::read(from))?;
        let to = desktop::sidecar_path(to);
        // Left alone when nothing changed, so the session is not read again for nothing.
        if std::fs::read_to_string(&to).ok().as_deref() != Some(text.as_str()) {
            std::fs::write(&to, text)?;
        }
    }
    Ok(())
}

/// A machine name is used as a folder name, so keep it to safe characters.
pub fn clean_name(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    s.trim_matches('-').to_owned()
}

pub fn import(cfg: &Config, src: &Path, machine: &str) -> Result<ImportReport> {
    let machine = clean_name(machine);
    if machine.is_empty() {
        bail!("give the other computer a name, e.g. --name travel-laptop");
    }
    let dest = cfg.archive_dir.join(&machine);
    let parts = find_parts(src, &dest);
    let desktop_places = find_desktop(src);
    if parts.is_empty() && desktop_places.is_empty() {
        bail!(
            "no chats found in {} (looked for .claude/projects, .codex/sessions and the desktop app's local-agent-mode-sessions)",
            src.display()
        );
    }
    let mut report = ImportReport { machine, into: dest.display().to_string(), ..Default::default() };
    for part in &parts {
        report.found.push(part.from.display().to_string());
        for entry in walkdir::WalkDir::new(&part.from).follow_links(false).into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() || !(part.keep)(entry.path()) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(&part.from) else { continue };
            let target = part.to.join(rel);
            match copy_if_changed(entry.path(), &target) {
                Ok(Some(n)) => {
                    report.copied += 1;
                    report.bytes += n;
                }
                Ok(None) => report.unchanged += 1,
                Err(e) => report.errors.push(format!("{}: {e:#}", entry.path().display())),
            }
        }
    }
    for (root, audits) in &desktop_places {
        report.found.push(root.display().to_string());
        report.desktop_sessions += audits.len();
        for audit in audits {
            let target = dest.join("desktop").join(desktop_target(audit, root));
            if let Err(e) = import_desktop(audit, &target, &mut report) {
                report.errors.push(format!("{}: {e:#}", audit.display()));
            }
        }
    }
    Ok(report)
}

/// Copies `from` to `to` unless `to` already has the same size and is not older.
fn copy_if_changed(from: &Path, to: &Path) -> Result<Option<u64>> {
    let src = std::fs::metadata(from)?;
    if let Ok(dst) = std::fs::metadata(to) {
        let newer = match (src.modified(), dst.modified()) {
            (Ok(s), Ok(d)) => s > d,
            _ => true,
        };
        if dst.len() == src.len() && !newer {
            return Ok(None);
        }
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(Some(std::fs::copy(from, to)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name(" Travel Laptop! "), "travel-laptop");
        assert_eq!(clean_name("main_pc-2"), "main_pc-2");
        assert_eq!(clean_name("///"), "");
    }

    #[test]
    fn imports_only_chats_and_skips_unchanged() {
        let root = std::env::temp_dir().join(format!("arqab-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("usb");
        std::fs::create_dir_all(src.join(".claude/projects/C--app")).unwrap();
        std::fs::create_dir_all(src.join(".claude/skills/x")).unwrap();
        std::fs::create_dir_all(src.join(".codex/sessions/2026/12/01")).unwrap();
        std::fs::write(src.join(".claude/projects/C--app/a.jsonl"), "{}\n").unwrap();
        std::fs::write(src.join(".claude/skills/x/SKILL.md"), "x").unwrap();
        std::fs::write(src.join(".claude/.credentials.json"), "secret").unwrap();
        std::fs::write(src.join(".codex/sessions/2026/12/01/rollout-1.jsonl"), "{}\n").unwrap();
        std::fs::write(src.join(".codex/auth.json"), "secret").unwrap();

        let cfg = Config { archive_dir: root.join("archive"), ..Config::default() };
        let r = import(&cfg, &src, "Old PC").unwrap();
        assert_eq!((r.copied, r.unchanged), (2, 0));
        let dest = root.join("archive/old-pc");
        assert!(dest.join("claude/projects/C--app/a.jsonl").is_file());
        assert!(dest.join("codex/sessions/2026/12/01/rollout-1.jsonl").is_file());
        assert!(!dest.join("claude/.credentials.json").exists());

        let again = import(&cfg, &src, "old-pc").unwrap();
        assert_eq!((again.copied, again.unchanged), (0, 2));
        let _ = std::fs::remove_dir_all(&root);
    }

    const AUDIT: &str = r#"{"type":"user","uuid":"u1","session_id":"cli-1","parent_tool_use_id":null,"message":{"role":"user","content":"Tidy up the invoices folder"},"_audit_timestamp":"2026-12-06T12:00:00.000Z","_audit_hmac":"aa"}
{"type":"assistant","message":{"id":"msg_1","role":"assistant","content":[{"type":"text","text":"Done."}]},"parent_tool_use_id":null,"session_id":"cli-1","_audit_timestamp":"2026-12-06T12:00:04.000Z","_audit_hmac":"aa"}
"#;
    const DETAILS: &str = r#"{"sessionId":"local_1","cwd":"C:\\Users\\zz\\AppData\\Roaming\\Claude\\x\\outputs","userSelectedFolders":["C:\\Users\\zz\\Documents\\invoices"],"createdAt":1796558400427,"lastActivityAt":1796558700330,"model":"claude-opus-4-7","isArchived":false,"title":"Invoice tidy-up","initialMessage":"Tidy up the invoices folder","remoteMcpServersConfig":[{"name":"mail","headers":{"Authorization":"Bearer TOKEN-123"}}],"systemPrompt":"You are SECRET-PROMPT","accountName":"Zed Example","emailAddress":"zed@example.org"}"#;

    /// A desktop session as the app leaves it: the transcript, its signing key, working folders.
    fn desktop_session(parent: &Path, name: &str, details: &str) {
        let folder = parent.join(name);
        for sub in [".claude", "outputs", "uploads", "shim-lib"] {
            std::fs::create_dir_all(folder.join(sub)).unwrap();
        }
        std::fs::write(folder.join("audit.jsonl"), AUDIT).unwrap();
        std::fs::write(folder.join(".audit-key"), "SIGNING-KEY").unwrap();
        std::fs::write(folder.join(".claude/settings.json"), "{}").unwrap();
        std::fs::write(folder.join(".claude/audit.jsonl"), AUDIT).unwrap();
        std::fs::write(folder.join("outputs/report.md"), "x").unwrap();
        std::fs::write(folder.join("outputs/audit.jsonl"), AUDIT).unwrap();
        std::fs::write(folder.join("uploads/scan.pdf"), "x").unwrap();
        std::fs::write(parent.join(format!("{name}.json")), details).unwrap();
    }

    /// Every file below `dir`, as sorted `/`-separated paths.
    fn files(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = walkdir::WalkDir::new(dir)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        out.sort();
        out
    }

    #[test]
    fn desktop_sessions_come_without_anything_private() {
        let root = std::env::temp_dir().join(format!("arqab-import-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // A drive holding a Claude Code folder and a copy of the desktop app's sessions folder.
        let src = root.join("usb");
        let org = src.join("skills").join("acct").join("org");
        desktop_session(&org, "local_1", DETAILS);
        desktop_session(&org.join("agent"), "local_ditto_9", r#"{"sessionType":"agent","emailAddress":"zed@example.org"}"#);
        std::fs::write(org.join("cowork-gb-cache.json"), "{}").unwrap();
        std::fs::create_dir_all(org.join("rpm")).unwrap();
        std::fs::write(org.join("rpm/audit.jsonl"), AUDIT).unwrap();
        let subagents = src.join(".claude/projects/C--app/s1/subagents");
        std::fs::create_dir_all(&subagents).unwrap();
        std::fs::write(src.join(".claude/projects/C--app/s1.jsonl"), "{}\n").unwrap();
        std::fs::write(subagents.join("agent-a1.jsonl"), "{}\n").unwrap();
        std::fs::write(subagents.join("agent-a1.meta.json"), r#"{"agentType":"web-fetch"}"#).unwrap();
        std::fs::write(subagents.join("agent-a1.prefix.json"), "{}").unwrap();
        std::fs::write(src.join(".claude/projects/C--app/notes.meta.json"), "{}").unwrap();

        let cfg = Config { archive_dir: root.join("archive"), desktop_dirs: vec![root.join("none")], ..Config::default() };
        let r = import(&cfg, &src, "studio-pc").unwrap();
        assert_eq!((r.copied, r.unchanged, r.desktop_sessions, r.errors.len()), (5, 0, 2, 0));
        assert_eq!(r.found, [src.join(".claude").join("projects").display().to_string(), src.join("skills").display().to_string()]);

        // Exactly these files, and so no signing key, no working files, no stray transcripts.
        let dest = root.join("archive/studio-pc");
        assert_eq!(
            files(&dest),
            [
                "claude/projects/C--app/s1.jsonl",
                "claude/projects/C--app/s1/subagents/agent-a1.jsonl",
                "claude/projects/C--app/s1/subagents/agent-a1.meta.json",
                "desktop/acct/org/agent/local_ditto_9.json",
                "desktop/acct/org/agent/local_ditto_9/audit.jsonl",
                "desktop/acct/org/local_1.json",
                "desktop/acct/org/local_1/audit.jsonl",
            ]
        );

        // The details file is a new one with only the allowed keys.
        let text = std::fs::read_to_string(dest.join("desktop/acct/org/local_1.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["createdAt", "isArchived", "lastActivityAt", "model", "title", "userSelectedFolders"]);
        assert_eq!(value["title"], "Invoice tidy-up");
        for name in files(&dest) {
            let bytes = std::fs::read(dest.join(&name)).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            for private in ["zed@example.org", "Zed Example", "SECRET-PROMPT", "TOKEN-123", "SIGNING-KEY", "emailAddress", "systemPrompt"] {
                assert!(!text.contains(private), "{private} in {name}");
            }
        }

        // The archived sessions are found and read like local ones.
        let mut sessions: Vec<_> = desktop::list(&cfg).iter().flat_map(|o| desktop::read(o).unwrap().sessions).collect();
        sessions.sort_by(|a, b| a.id.cmp(&b.id));
        let got: Vec<(&str, &str, usize)> = sessions.iter().map(|s| (s.id.as_str(), s.title.as_str(), s.messages.len())).collect();
        assert_eq!(got, [("desktop:local_1", "Invoice tidy-up", 2), ("desktop:local_ditto_9", "Tidy up the invoices folder", 2)]);
        assert_eq!(sessions[0].cwd.as_deref(), Some("C:\\Users\\zz\\Documents\\invoices"));

        // Again: nothing to copy, and the details files are not rewritten.
        let details = dest.join("desktop/acct/org/local_1.json");
        let before = std::fs::metadata(&details).unwrap().modified().unwrap();
        let again = import(&cfg, &src, "studio-pc").unwrap();
        assert_eq!((again.copied, again.unchanged, again.desktop_sessions), (0, 5, 2));
        assert_eq!(std::fs::metadata(&details).unwrap().modified().unwrap(), before);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn desktop_sessions_are_found_wherever_the_folder_was_copied() {
        let root = std::env::temp_dir().join(format!("arqab-import-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let found = |src: &Path| -> Vec<String> {
            find_desktop(src)
                .iter()
                .flat_map(|(dir, audits)| audits.iter().map(move |a| desktop_target(a, dir).to_string_lossy().replace('\\', "/")))
                .collect()
        };
        // A home folder: the app's own data folders, on Windows (both builds) and macOS.
        let home = root.join("home");
        desktop_session(&home.join("AppData/Roaming/Claude").join(desktop::SESSIONS_DIR).join("a1/o1"), "local_1", "{}");
        desktop_session(&home.join("AppData/Local/Claude-Data/claude_x").join(desktop::SESSIONS_DIR).join("a2/o2/agent"), "local_ditto_2", "{}");
        desktop_session(&home.join("Library/Application Support/Claude").join(desktop::SESSIONS_DIR).join("a3/o3"), "local_3", "{}");
        assert_eq!(found(&home), ["a1/o1/local_1/audit.jsonl", "a3/o3/local_3/audit.jsonl", "a2/o2/agent/local_ditto_2/audit.jsonl"]);
        // The app's data folder, the sessions folder, an account folder, an org folder.
        let app = home.join("AppData/Roaming/Claude");
        assert_eq!(found(&app), ["a1/o1/local_1/audit.jsonl"]);
        assert_eq!(found(&app.join(desktop::SESSIONS_DIR)), ["a1/o1/local_1/audit.jsonl"]);
        assert_eq!(found(&app.join(desktop::SESSIONS_DIR).join("a1")), ["_/o1/local_1/audit.jsonl"]);
        assert_eq!(found(&app.join(desktop::SESSIONS_DIR).join("a1/o1")), ["_/_/local_1/audit.jsonl"]);
        let agent = home.join("AppData/Local/Claude-Data/claude_x").join(desktop::SESSIONS_DIR).join("a2/o2");
        assert_eq!(found(&agent), ["_/_/agent/local_ditto_2/audit.jsonl"]);
        // A folder that only looks like a session is not one.
        std::fs::create_dir_all(root.join("other/a/o/notes")).unwrap();
        std::fs::write(root.join("other/a/o/notes/audit.jsonl"), AUDIT).unwrap();
        assert!(found(&root.join("other")).is_empty());
        let cfg = Config { archive_dir: root.join("archive"), ..Config::default() };
        assert!(import(&cfg, &root.join("other"), "x").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Shows what an import from a real place would take, without copying anything.
    /// `ARQAB_IMPORT_SRC=<folder> cargo test --release what_a_real_import_would_take -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn what_a_real_import_would_take() {
        let Some(src) = std::env::var_os("ARQAB_IMPORT_SRC") else { return };
        let started = std::time::Instant::now();
        for part in find_parts(Path::new(&src), Path::new("dest")) {
            println!("chats: {}", part.from.display());
        }
        for (dir, audits) in find_desktop(Path::new(&src)) {
            let in_agent = audits.iter().filter(|a| desktop_target(a, dir.as_path()).components().count() == 5).count();
            println!("desktop: {} ({} sessions, {in_agent} of them dispatchers)", dir.display(), audits.len());
        }
        println!("found in {} ms", started.elapsed().as_millis());
    }

    #[test]
    fn a_claude_folder_is_not_reported_as_codex() {
        let root = std::env::temp_dir().join(format!("arqab-import-parts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let claude = root.join(".claude");
        std::fs::create_dir_all(claude.join("projects/C--app")).unwrap();
        std::fs::create_dir_all(claude.join("sessions")).unwrap();
        let codex = root.join("codex-home");
        std::fs::create_dir_all(codex.join("sessions")).unwrap();

        let found = |src: &Path| find_parts(src, &root.join("dest")).iter().map(|p| p.from.clone()).collect::<Vec<_>>();
        assert_eq!(found(&claude), [claude.join("projects")]);
        assert_eq!(found(&codex), [codex.join("sessions")]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
