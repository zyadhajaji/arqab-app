//! Chat sources. Each agent (Claude Code, Codex, T3 Code) is one module that
//! turns its own storage into `Session`s. To add another agent, write a module
//! with the same two functions and add it to `all()`.

pub mod claude;
pub mod codex;
pub mod desktop;
pub mod t3;

use crate::config::Config;
use anyhow::Result;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Msg {
    pub role: String,
    pub text: String,
    pub ts: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Session {
    /// Unique across sources, e.g. `claude:<uuid>`.
    pub id: String,
    pub source: &'static str,
    pub cwd: Option<String>,
    pub title: String,
    pub started_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub messages: Vec<Msg>,
    /// The chat this one belongs to (a sub-agent's log, a dispatched child session).
    /// Chats with a parent are kept out of lists and shown under the parent.
    pub parent: Option<String>,
    /// `chat`, `subagent` or `child`.
    pub kind: &'static str,
    /// The sub-agent's type, for display.
    pub agent: Option<String>,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            id: String::new(),
            source: "",
            cwd: None,
            title: String::new(),
            started_at: None,
            updated_at: None,
            messages: vec![],
            parent: None,
            kind: "chat",
            agent: None,
        }
    }
}

/// A project an agent knows about even if it has no chats yet (T3 Code projects).
#[derive(Debug, Clone)]
pub struct KnownProject {
    pub path: String,
    pub name: String,
}

#[derive(Default)]
pub struct ReadResult {
    pub sessions: Vec<Session>,
    pub projects: Vec<KnownProject>,
}

/// One file (or database) that a source reads. Unchanged origins are skipped.
#[derive(Debug, Clone)]
pub struct Origin {
    pub key: String,
    pub path: PathBuf,
    pub mtime: i64,
    pub size: i64,
    /// Set for chats copied from another computer into the archive folder.
    pub machine: Option<String>,
}

impl Origin {
    fn with_machine(mut self, machine: &str) -> Origin {
        self.machine = Some(machine.to_owned());
        self
    }
}

/// Chats copied from other computers live in `<archive_dir>/<machine>/claude/projects/...`
/// and `<archive_dir>/<machine>/codex/sessions/...` (see `arqab import`).
/// Returns each machine's name and folder.
pub fn archives(cfg: &Config) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(&cfg.archive_dir) else { return vec![] };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        // `path().is_dir()` follows links, so a machine folder that is a junction
        // or symlink to another drive still counts.
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    out.sort();
    out
}

/// Files under `rel` in this computer's `home`, plus the same folder inside every archived machine.
pub(crate) fn files_everywhere(
    cfg: &Config,
    home: &std::path::Path,
    agent: &str,
    rel: &str,
    keep: impl Fn(&std::path::Path) -> bool + Copy,
) -> Vec<Origin> {
    let mut out = files_under(&home.join(rel), keep);
    for (machine, dir) in archives(cfg) {
        out.extend(files_under(&dir.join(agent).join(rel), keep).into_iter().map(|o| o.with_machine(&machine)));
    }
    out
}

pub struct Source {
    pub name: &'static str,
    pub list: fn(&Config) -> Vec<Origin>,
    pub read: fn(&Origin) -> Result<ReadResult>,
}

pub fn all() -> Vec<Source> {
    vec![
        Source { name: "claude", list: claude::list, read: claude::read },
        Source { name: "codex", list: codex::list, read: codex::read },
        Source { name: "t3", list: t3::list, read: t3::read },
        Source { name: "desktop", list: desktop::list, read: desktop::read },
    ]
}

/// Lists files under `root` matching `keep`, as origins.
pub(crate) fn files_under(root: &std::path::Path, keep: impl Fn(&std::path::Path) -> bool) -> Vec<Origin> {
    if !root.exists() {
        return vec![];
    }
    walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && keep(e.path()))
        .filter_map(|e| origin_for(e.path().to_path_buf()))
        .collect()
}

pub(crate) fn origin_for(path: PathBuf) -> Option<Origin> {
    let meta = std::fs::metadata(&path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    Some(Origin { key: path.to_string_lossy().into_owned(), path, mtime, size: meta.len() as i64, machine: None })
}

/// First line of a message, cut to `max` characters, as a chat title.
pub(crate) fn title_from(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut out: String = line.chars().take(max).collect();
    if line.chars().count() > max {
        out.push('…');
    }
    out
}

/// Parses RFC 3339 timestamps like `2026-11-02T10:20:30.123Z` or `...+02:00`
/// into Unix seconds. Also accepts a plain number (seconds or milliseconds).
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i64>() {
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    // Skip fractional seconds, then read the zone.
    let mut i = 19;
    if b.get(i) == Some(&b'.') {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    let offset = match b.get(i) {
        Some(b'+') | Some(b'-') => {
            let sign = if b[i] == b'+' { 1 } else { -1 };
            let oh = num(i + 1..i + 3)?;
            let om = s.get(i + 4..i + 6).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
            sign * (oh * 3600 + om * 60)
        }
        _ => 0,
    };
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se - offset)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Reads a JSON value's timestamp field, as a string or a number.
pub(crate) fn json_time(v: Option<&serde_json::Value>) -> Option<i64> {
    match v? {
        serde_json::Value::String(s) => parse_time(s),
        serde_json::Value::Number(n) => n.as_i64().map(|n| if n > 100_000_000_000 { n / 1000 } else { n }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-12-06T12:00:00.500Z"), Some(1_796_558_400));
        assert_eq!(parse_time("2026-12-06T14:00:00+02:00"), Some(1_796_558_400));
        assert_eq!(parse_time("1796558400000"), Some(1_796_558_400));
        assert_eq!(parse_time("nope"), None);
    }

    #[test]
    fn titles() {
        assert_eq!(title_from("\n  hello world \nmore", 5), "hello…");
        assert_eq!(title_from("hi", 5), "hi");
    }

    #[cfg(windows)]
    #[test]
    fn a_machine_folder_can_be_a_junction() {
        use std::os::windows::process::CommandExt;
        let root = std::env::temp_dir().join(format!("arqab-archives-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let archive = root.join("archive");
        std::fs::create_dir_all(archive.join("plain")).unwrap();
        std::fs::create_dir_all(archive.join(".hidden")).unwrap();
        std::fs::write(archive.join("note.txt"), "x").unwrap();
        let target = root.join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        let link = archive.join("linked");
        let made = std::process::Command::new("cmd")
            .raw_arg(format!("/C mklink /J \"{}\" \"{}\"", link.display(), target.display()))
            .output()
            .unwrap();
        assert!(made.status.success(), "mklink failed");

        let cfg = Config { archive_dir: archive, ..Config::default() };
        let names: Vec<String> = archives(&cfg).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["linked", "plain"]);
        std::fs::remove_dir(&link).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
