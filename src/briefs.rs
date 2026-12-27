//! Project briefs (`briefs/<slug>.md`) and weekly reviews (`reviews/<week>.md`) in the library folder.
//!
//! Both are plain Markdown files written by an agent, with a few `key: value`
//! fields on top. This module lists, reads and writes them, and builds the
//! text an agent needs to write one: Arqab itself never calls a model.
//!
//! Nothing here is stored in the index. Parsed files are remembered in memory
//! and re-read when their modified time or size changes.

// Used by the web app and the command line once those are wired up.
#![allow(dead_code)]

use crate::frontmatter;
use anyhow::{ensure, Context, Result};
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// What a project's status may be.
pub const STATUSES: [&str; 4] = ["now", "next", "parked", "done"];
const BRIEF_KEYS: [&str; 6] = ["slug", "title", "category", "status", "monetization", "refreshed"];
const REVIEW_KEYS: [&str; 4] = ["week", "from", "to", "refreshed"];
/// Larger than any sensible brief; stops a mistaken upload from filling the disk.
const MAX_FILE_BYTES: usize = 1_000_000;

// ---------------------------------------------------------------- files

/// One brief or one weekly review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Doc {
    /// The slug of a brief, or the week of a review (`2026-W49`).
    pub name: String,
    pub path: String,
    /// The fields on top of the file, unknown ones included.
    pub meta: BTreeMap<String, String>,
    /// The text after the fields.
    pub markdown: String,
    /// False for a file without a field block. `meta` then holds what could be
    /// read from the text itself (`title` from the first heading, and
    /// `summary`, `status`, `category_label`, `monetization` from bold labels).
    pub has_frontmatter: bool,
    /// When the file last changed, in Unix seconds.
    pub modified: i64,
}

impl Doc {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.meta.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }

    pub fn title(&self) -> &str {
        self.get("title").unwrap_or(&self.name)
    }

    /// Days since the `refreshed` date, or since the file changed when it has none.
    pub fn age_days(&self, now: i64) -> i64 {
        let then = self.get("refreshed").and_then(parse_date).unwrap_or(self.modified.div_euclid(86_400));
        (now.div_euclid(86_400) - then).max(0)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Brief,
    Review,
}

impl Kind {
    fn folder(self) -> &'static str {
        match self {
            Kind::Brief => "briefs",
            Kind::Review => "reviews",
        }
    }

    fn accepts(self, name: &str) -> bool {
        match self {
            Kind::Brief => valid_slug(name),
            Kind::Review => Week::parse(name).is_some(),
        }
    }
}

/// A slug is the only part of a brief's file name that comes from outside, so
/// this is what keeps a request from reaching another folder: lower-case
/// letters, digits and `-`, starting with a letter or digit, 64 at most.
pub fn valid_slug(slug: &str) -> bool {
    let b = slug.as_bytes();
    let shape = !b.is_empty()
        && b.len() <= 64
        && b[0] != b'-'
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-');
    // Windows treats these names as devices even with `.md` after them.
    let device = matches!(slug, "con" | "prn" | "aux" | "nul")
        || (b.len() == 4 && (slug.starts_with("com") || slug.starts_with("lpt")) && b[3].is_ascii_digit());
    shape && !device
}

/// The slug a name gets when nobody chose one (the same rule skills use).
pub fn slugify(name: &str) -> String {
    let dashed: String = name.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mut slug = dashed.split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
    slug.truncate(64);
    slug.trim_end_matches('-').to_owned()
}

pub fn brief_path(library: &Path, slug: &str) -> Result<PathBuf> {
    ensure!(valid_slug(slug), "not a project slug: {slug:?} (use lower-case letters, digits and -)");
    Ok(library.join("briefs").join(format!("{slug}.md")))
}

pub fn review_path(library: &Path, week: &str) -> Result<PathBuf> {
    let week = Week::parse(week).with_context(|| format!("not a week: {week:?} (write it like 2026-W49)"))?;
    Ok(library.join("reviews").join(format!("{week}.md")))
}

/// Every brief in the library, by slug. Files whose name is not a slug are skipped.
pub fn list_briefs(library: &Path) -> Result<Vec<Arc<Doc>>> {
    list(library, Kind::Brief)
}

pub fn read_brief(library: &Path, slug: &str) -> Result<Option<Arc<Doc>>> {
    load(&brief_path(library, slug)?, slug)
}

/// Saves a brief. `text` is the whole file as the agent wrote it; the `slug`
/// field is set to match the file name and `refreshed` to today when missing.
pub fn write_brief(library: &Path, slug: &str, text: &str, now: i64) -> Result<Arc<Doc>> {
    let path = brief_path(library, slug)?;
    let (mut meta, body) = checked(text)?;
    meta.insert("slug".into(), slug.to_owned());
    meta.entry("refreshed".into()).or_insert_with(|| date(now));
    save(&path, &frontmatter::render(&meta, &BRIEF_KEYS, body))?;
    load(&path, slug)?.context("the brief was removed while it was being saved")
}

/// Every weekly review in the library, newest week first.
pub fn list_reviews(library: &Path) -> Result<Vec<Arc<Doc>>> {
    let mut all = list(library, Kind::Review)?;
    all.reverse();
    Ok(all)
}

pub fn read_review(library: &Path, week: &str) -> Result<Option<Arc<Doc>>> {
    let path = review_path(library, week)?;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or(week).to_owned();
    load(&path, &name)
}

/// Saves a weekly review; `week`, `from` and `to` are set from the week itself.
pub fn write_review(library: &Path, week: &str, text: &str, now: i64) -> Result<Arc<Doc>> {
    let path = review_path(library, week)?;
    let week = Week::parse(week).context("not a week")?;
    let (mut meta, body) = checked(text)?;
    meta.insert("week".into(), week.to_string());
    meta.insert("from".into(), week.first_day());
    meta.insert("to".into(), week.last_day());
    meta.entry("refreshed".into()).or_insert_with(|| date(now));
    save(&path, &frontmatter::render(&meta, &REVIEW_KEYS, body))?;
    load(&path, &week.to_string())?.context("the review was removed while it was being saved")
}

fn checked(text: &str) -> Result<(BTreeMap<String, String>, &str)> {
    ensure!(!text.trim().is_empty(), "nothing to save: the text is empty");
    ensure!(text.len() <= MAX_FILE_BYTES, "too large to save ({} bytes)", text.len());
    Ok(frontmatter::parse(text))
}

/// Writes next to the file and renames, so a reader never sees half a file.
pub(crate) fn save(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("no folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    // One save at a time, and the version it replaces stays next to it: an agent may have written it a second ago.
    static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    if std::fs::read(path).is_ok_and(|old| old != text.as_bytes()) {
        std::fs::copy(path, path.with_extension("md.bak")).with_context(|| format!("keeping the old {}", path.display()))?;
    }
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    forget(path);
    Ok(())
}

fn list(library: &Path, kind: Kind) -> Result<Vec<Arc<Doc>>> {
    let dir = library.join(kind.folder());
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
    };
    let mut docs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()).filter(|n| kind.accepts(n)).map(str::to_owned) else { continue };
        // The folder listing already holds each file's time and size.
        let meta = entry.metadata().ok().filter(|m| m.is_file());
        if let Some(doc) = meta.map_or_else(|| load(&path, &name), |m| load_as(&path, &name, &m).map(Some))? {
            docs.push(doc);
        }
    }
    docs.sort_by(|a, b| a.name.cmp(&b.name));
    // Drop what is remembered about files that are gone from this folder.
    let mut cache = cache();
    cache.retain(|p, c| p.parent() != Some(dir.as_path()) || docs.iter().any(|d| Arc::ptr_eq(d, &c.doc)));
    Ok(docs)
}

// ---------------------------------------------------------------- cache

struct Cached {
    mtime: SystemTime,
    size: u64,
    doc: Arc<Doc>,
}

fn cache() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Cached>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Cached>>> = OnceLock::new();
    CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A parsed file as recall's index keeps it over a restart.
pub(crate) struct Kept {
    pub path: String,
    /// Nanoseconds since 1970.
    pub mtime: i64,
    pub size: i64,
    pub doc: String,
}

/// The briefs of a library that are remembered now.
pub(crate) fn kept(library: &Path) -> Vec<Kept> {
    let dir = library.join(Kind::Brief.folder());
    let mut out: Vec<Kept> = cache()
        .iter()
        .filter(|(p, _)| p.parent() == Some(dir.as_path()))
        .filter_map(|(p, c)| {
            let mtime = c.mtime.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos() as i64;
            Some(Kept { path: p.to_str()?.to_owned(), mtime, size: c.size as i64, doc: serde_json::to_string(&*c.doc).ok()? })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Remembers a file as it was. One that changed since is read again like any other.
pub(crate) fn put_back(k: Kept) {
    if let Ok(doc) = serde_json::from_str::<Doc>(&k.doc) {
        let mtime = SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(k.mtime.max(0) as u64);
        cache().entry(k.path.into()).or_insert(Cached { mtime, size: k.size as u64, doc: Arc::new(doc) });
    }
}

fn forget(path: &Path) {
    cache().remove(path);
}

/// Reads and parses one file, or hands back the parsed copy when the file's
/// modified time and size are what they were. `None` when there is no file.
fn load(path: &Path, name: &str) -> Result<Option<Arc<Doc>>> {
    let meta = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m,
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            forget(path);
            return Ok(None);
        }
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    load_as(path, name, &meta).map(Some)
}

fn load_as(path: &Path, name: &str, meta: &std::fs::Metadata) -> Result<Arc<Doc>> {
    let (mtime, size) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
    if let Some(c) = cache().get(path) {
        if c.mtime == mtime && c.size == size {
            return Ok(c.doc.clone());
        }
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let (mut fields, body) = frontmatter::parse(&text);
    let has_frontmatter = !fields.is_empty();
    if !has_frontmatter {
        fields = fields_from_text(body);
    }
    let doc = Arc::new(Doc {
        name: name.to_owned(),
        path: path.display().to_string(),
        meta: fields,
        markdown: body.to_owned(),
        has_frontmatter,
        modified: mtime.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0),
    });
    cache().insert(path.to_owned(), Cached { mtime, size, doc: doc.clone() });
    Ok(doc)
}

/// For a file written without a field block: the first heading is the title,
/// and `**Label:** value` lines near the top give the rest. The area is kept
/// as `category_label` because it is a display name, not an area id.
fn fields_from_text(body: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in body.lines().take(40) {
        let line = line.trim();
        if let Some(title) = line.strip_prefix("# ") {
            out.entry("title".to_owned()).or_insert_with(|| title.trim().to_owned());
            continue;
        }
        let Some((label, value)) = line.strip_prefix("**").and_then(|l| l.split_once("**")) else { continue };
        let label = label.trim().trim_end_matches(':').to_lowercase();
        let value = value.trim().trim_start_matches(':').trim();
        if value.is_empty() {
            continue;
        }
        if label.starts_with("what it is") {
            out.entry("summary".to_owned()).or_insert_with(|| value.to_owned());
        } else if label.starts_with("monetization") {
            out.entry("monetization".to_owned()).or_insert_with(|| value.to_owned());
        } else if label.starts_with("category") {
            let (area, state) = value.split_once('·').unwrap_or((value, ""));
            out.entry("category_label".to_owned()).or_insert_with(|| area.trim().to_owned());
            let word: String = state.trim().chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
            if STATUSES.contains(&word.as_str()) {
                out.entry("status".to_owned()).or_insert(word);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- dates and weeks

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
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

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn date_of_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `2026-12-06` for a Unix time (UTC).
pub fn date(unix: i64) -> String {
    date_of_days(unix.div_euclid(86_400))
}

/// Days since 1970 for a `2026-12-06` date; anything after the date is ignored.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' || !s.is_char_boundary(10) {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s[r].parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let days = days_from_civil(y, m, d);
    // Rejects 2026-02-31 and the like: a real date reads back the same.
    (civil_from_days(days) == (y, m, d)).then_some(days)
}

/// An ISO week: Monday to Sunday, and week 1 is the one with the year's first Thursday.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Week {
    pub year: i64,
    pub week: i64,
}

impl Week {
    /// Reads `2026-W49` exactly; a week the year does not have is refused.
    pub fn parse(s: &str) -> Option<Week> {
        let b = s.as_bytes();
        if b.len() != 8 || &b[4..6] != b"-W" || !b[..4].iter().chain(&b[6..]).all(u8::is_ascii_digit) {
            return None;
        }
        let (year, week) = (s[..4].parse().ok()?, s[6..].parse().ok()?);
        (year >= 1970 && week >= 1 && week <= Week::count_in(year)).then_some(Week { year, week })
    }

    /// The week a Unix time falls in (UTC).
    pub fn of_unix(unix: i64) -> Week {
        Week::of_days(unix.div_euclid(86_400))
    }

    fn of_days(days: i64) -> Week {
        // 1970-01-01 was a Thursday. The week belongs to the year of its Thursday.
        let weekday = (days + 3).rem_euclid(7);
        let thursday = days - weekday + 3;
        let year = civil_from_days(thursday).0;
        Week { year, week: (thursday - days_from_civil(year, 1, 1)) / 7 + 1 }
    }

    /// 52 or 53: December 28 is always in the last week.
    fn count_in(year: i64) -> i64 {
        Week::of_days(days_from_civil(year, 12, 28)).week
    }

    fn monday(self) -> i64 {
        let jan4 = days_from_civil(self.year, 1, 4);
        jan4 - (jan4 + 3).rem_euclid(7) + (self.week - 1) * 7
    }

    /// Unix seconds: the week's first second, and the first second after it.
    pub fn range(self) -> (i64, i64) {
        (self.monday() * 86_400, (self.monday() + 7) * 86_400)
    }

    /// The Monday, as `2026-11-30`.
    pub fn first_day(self) -> String {
        date_of_days(self.monday())
    }

    /// The Sunday, as `2026-12-06`.
    pub fn last_day(self) -> String {
        date_of_days(self.monday() + 6)
    }

    pub fn previous(self) -> Week {
        Week::of_days(self.monday() - 7)
    }

    pub fn next(self) -> Week {
        Week::of_days(self.monday() + 7)
    }
}

impl std::fmt::Display for Week {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-W{:02}", self.year, self.week)
    }
}

// ---------------------------------------------------------------- context for an agent

/// How to build the text handed to an agent.
#[derive(Debug, Clone)]
pub struct ContextOptions<'a> {
    /// Upper limit, in characters, for everything before the closing
    /// instructions (where to write the file and its fields).
    pub budget_chars: usize,
    /// For a brief: leave out chats that were last active before this Unix time.
    pub since: Option<i64>,
    /// The project's entry in `organize.toml` (for a review: the whole file), as text.
    pub organize: Option<&'a str>,
    /// Current Unix time; decides "today" in the output.
    pub now: i64,
}

impl Default for ContextOptions<'_> {
    fn default() -> Self {
        ContextOptions { budget_chars: 60_000, since: None, organize: None, now: now_unix() }
    }
}

const COMMITS_IN_BRIEF: usize = 15;
const COMMITS_PER_PROJECT_IN_REVIEW: usize = 30;
const README_LINES: usize = 80;
const FIRST_MESSAGE_CHARS: usize = 1_200;
const LAST_MESSAGE_CHARS: usize = 2_000;
/// Below this much room an excerpt is not worth starting.
const SMALLEST_EXCERPT: usize = 300;

/// Everything an agent needs to write or refresh the brief of one project:
/// what is known about the project, its commits and README, its chats, pieces
/// of the latest chats until the budget is used, then where to write the file.
pub fn brief_context(conn: &Connection, library: &Path, slug: &str, opts: &ContextOptions) -> Result<String> {
    let path = brief_path(library, slug)?;
    let current = load(&path, slug)?;
    let projects = projects_for_slug(conn, slug)?;
    let name = projects.first().map(|p| p.name.clone()).or_else(|| current.as_ref().map(|d| d.title().to_owned())).unwrap_or_else(|| slug.to_owned());
    let budget = opts.budget_chars;
    let mut out = Out::new(budget);

    out.push(&format!("# Context for the brief of {name} ({slug})\n\nGenerated {}. Chat dates are UTC, commit dates local.\n\n## Project\n", date(opts.now)));
    out.push(&format!("- Name: {name}\n- Slug: {slug}\n"));
    if projects.is_empty() {
        out.push("- Not in the index: no folder or chat is linked to this slug yet.\n");
    }
    for p in &projects {
        out.push(&p.facts());
    }

    for p in projects.iter().filter(|p| p.is_git).take(3) {
        let commits = git_lines(&p.path, &[&format!("-{COMMITS_IN_BRIEF}")]);
        if !commits.is_empty() {
            out.push(&format!("\n## Last {} commits in {}\n", commits.len(), p.path));
            out.list(&commits, budget / 6);
        }
    }

    if let Some(entry) = opts.organize.map(str::trim).filter(|e| !e.is_empty()) {
        out.push("\n## organize.toml entry (the user's own choices; these win over the brief)\n");
        out.block(entry, budget / 8);
    }

    match &current {
        Some(doc) => {
            out.push(&format!("\n## Current brief ({}, {} days old)\n", doc.path, doc.age_days(opts.now)));
            let whole = std::fs::read_to_string(&path).unwrap_or_else(|_| doc.markdown.clone());
            out.block(whole.trim(), budget / 4);
        }
        None => {
            out.push("\n## Current brief\nNone yet.\n");
        }
    }

    if let Some((file, text)) = projects.iter().filter(|p| p.local).find_map(|p| readme_head(&p.path)) {
        out.push(&format!("\n## README (first {README_LINES} lines of {file})\n"));
        out.block(text.trim(), budget / 5);
    }

    let paths: Vec<&str> = projects.iter().map(|p| p.path.as_str()).collect();
    let chats = chats_of_projects(conn, &paths, opts.since)?;
    let since = opts.since.map(|s| format!(" since {}", date(s))).unwrap_or_default();
    out.push(&format!("\n## Chats{since} ({}, newest first: date, agent, computer, title, messages)\n", chats.len()));
    let lines: Vec<String> = chats.iter().map(|c| c.line(None)).collect();
    out.list(&lines, budget / 4);

    excerpts(conn, &mut out, &chats, None)?;

    let mut text = out.text;
    text.push_str(&brief_instructions(library, slug, &name, current.as_deref(), opts.now)?);
    Ok(text)
}

/// The closing part of a brief's context: where the file goes and its fields.
/// Not counted in the budget. Also what a "refresh this brief" prompt needs.
pub fn brief_instructions(library: &Path, slug: &str, title: &str, current: Option<&Doc>, now: i64) -> Result<String> {
    let path = brief_path(library, slug)?;
    let keep = |key: &str, otherwise: &str| current.and_then(|d| d.get(key)).unwrap_or(otherwise).to_owned();
    let (title, category) = (keep("title", title), keep("category", "<area id from organize.toml, like products or products/saas>"));
    let status = current.and_then(|d| d.get("status")).filter(|s| STATUSES.contains(s)).unwrap_or("<now | next | parked | done>");
    // A step that stands on Money too carries its id, so finishing it there finishes it here.
    let mut open: Vec<_> = crate::money::stands(library).into_values().filter(|s| s.state == "open" && s.project.as_deref() == Some(slug)).collect();
    open.sort_by(|a, b| a.id.cmp(&b.id));
    let tied = if open.is_empty() {
        String::new()
    } else {
        let list: String = open.iter().map(|s| format!("- {} <!-- move:{} -->\n", s.title, s.id)).collect();
        format!("\nIf one of the next actions is the very same work as one of these open steps, end its line with that step's note, exactly as written. Leave it out when unsure.\n{list}")
    };
    let monetization = keep("monetization", "<one line: how this makes money, or none>");
    Ok(format!(
        "\n## Write the brief\n\
         Write the whole file to `{}` (replace what is there). Start with exactly these fields, one per line, then the sections. \
         Use only what the context above supports; say so where something is unknown.\n\n\
         ```markdown\n---\nslug: {slug}\ntitle: {title}\ncategory: {category}\nstatus: {status}\nmonetization: {monetization}\nrefreshed: {}\n---\n\
         ## What it is\n\n## Current state\n\n## Key decisions\n\n## Open TODOs\n\n## Next 3 actions\n\n## Sources\n```\n{tied}",
        path.display(),
        date(now),
    ))
}

/// Everything an agent needs to write the review of one week: each project
/// that had chats or commits in the week with its status, the week's chats,
/// pieces of them until the budget is used, then where to write the file.
pub fn review_context(conn: &Connection, library: &Path, week: Week, opts: &ContextOptions) -> Result<String> {
    let (from, to) = week.range();
    let budget = opts.budget_chars;
    let mut out = Out::new(budget);
    out.push(&format!(
        "# Context for the weekly review of {week} ({} to {})\n\nGenerated {}. Chat dates are UTC, commit dates local.\n",
        week.first_day(),
        week.last_day(),
        date(opts.now)
    ));

    let briefs: HashMap<String, Arc<Doc>> = list_briefs(library)?.into_iter().map(|d| (d.name.clone(), d)).collect();
    let projects = projects_where(conn, "1 = 1", &[])?;
    let chats = chats_in_window(conn, from, to)?;
    let mut chats_by_project: HashMap<&str, (usize, i64)> = HashMap::new();
    for c in &chats {
        if let Some(p) = c.project_path.as_deref() {
            let entry = chats_by_project.entry(p).or_default();
            entry.0 += 1;
            entry.1 += c.count;
        }
    }

    // Only a repository whose newest commit is inside or after the week can have commits in it.
    // Git reads the days in this computer's time zone, hence the day of slack.
    let with_commits: Vec<&Project> = projects.iter().filter(|p| p.is_git && p.last_commit_at.is_some_and(|t| t >= from - 86_400)).collect();
    let range = [format!("--since={}T00:00:00", date(from)), format!("--until={}T23:59:59", date(to - 1)), format!("-{COMMITS_PER_PROJECT_IN_REVIEW}")];
    let range: Vec<&str> = range.iter().map(String::as_str).collect();
    let commits: HashMap<&str, Vec<String>> = git_lines_many(&with_commits, &range).into_iter().filter(|(_, c)| !c.is_empty()).collect();

    let active: Vec<&Project> = projects.iter().filter(|p| chats_by_project.contains_key(p.path.as_str()) || commits.contains_key(p.path.as_str())).collect();
    out.push(&format!("\n## Projects with chats or commits this week ({})\n", active.len()));
    let floor = out.floor(budget / 3);
    for p in &active {
        let slug = p.slug_or_auto();
        let brief = briefs.get(&slug);
        let status = match brief.and_then(|b| b.get("status")) {
            Some(s) => format!("status in its brief: {s}"),
            None if brief.is_some() => "brief has no status".to_owned(),
            None => "no brief".to_owned(),
        };
        let (n, messages) = chats_by_project.get(p.path.as_str()).copied().unwrap_or_default();
        let mut block = format!("\n### {} ({slug}): {status}\n- Folder: {}{}\n- Chats this week: {n} ({messages} messages)\n", p.name, p.path, p.git_state());
        if let Some(list) = commits.get(p.path.as_str()) {
            block.push_str(&format!("- Commits this week ({}{}):\n", list.len(), if list.len() == COMMITS_PER_PROJECT_IN_REVIEW { ", newest only" } else { "" }));
            for c in list {
                block.push_str(&format!("  - {c}\n"));
            }
        }
        if !out.push_whole(&block, floor) {
            out.push("\n(more projects were active than fit here)\n");
            break;
        }
    }

    let mut quiet: Vec<String> = briefs
        .values()
        .filter(|b| !active.iter().any(|p| p.slug_or_auto() == b.name))
        .map(|b| format!("{} ({}): {}", b.title(), b.name, b.get("status").unwrap_or("no status")))
        .collect();
    if !quiet.is_empty() {
        quiet.sort();
        out.push(&format!("\n## Projects with a brief and nothing this week ({})\n", quiet.len()));
        out.list(&quiet, budget / 10);
    }

    if let Some(text) = opts.organize.map(str::trim).filter(|e| !e.is_empty()) {
        out.push("\n## organize.toml (the user's areas and each project's status)\n");
        out.block(text, budget / 8);
    }

    let names: HashMap<&str, &str> = projects.iter().map(|p| (p.path.as_str(), p.name.as_str())).collect();
    out.push(&format!("\n## Chats this week ({}, newest first: date, agent, computer, project, title, messages)\n", chats.len()));
    let lines: Vec<String> = chats.iter().map(|c| c.line(Some(&names))).collect();
    out.list(&lines, budget / 4);

    excerpts(conn, &mut out, &chats, Some(&names))?;

    let mut text = out.text;
    text.push_str(&review_instructions(library, week, opts.now)?);
    Ok(text)
}

/// The closing part of a review's context: where the file goes and its fields.
pub fn review_instructions(library: &Path, week: Week, now: i64) -> Result<String> {
    let path = review_path(library, &week.to_string())?;
    Ok(format!(
        "\n## Write the review\n\
         Write the whole file to `{}` (replace what is there). Start with exactly these fields, one per line, then the sections. \
         Use only what the context above supports.\n\n\
         ```markdown\n---\nweek: {week}\nfrom: {}\nto: {}\nrefreshed: {}\n---\n\
         ## What moved\n\n## By project\n\n## Stuck or dropped\n\n## Next week\n```\n",
        path.display(),
        week.first_day(),
        week.last_day(),
        date(now),
    ))
}

/// The output so far and how many characters may still be added.
struct Out {
    text: String,
    left: usize,
}

impl Out {
    fn new(budget: usize) -> Out {
        Out { text: String::with_capacity(budget.min(1 << 20) + 1024), left: budget }
    }

    /// Adds as much of `s` as there is room for. False when it had to be cut.
    fn push(&mut self, s: &str) -> bool {
        // A string never has more characters than bytes, so this common case needs no scan.
        if s.len() <= self.left {
            self.left -= if s.is_ascii() { s.len() } else { s.chars().count() };
            self.text.push_str(s);
            return true;
        }
        match s.char_indices().nth(self.left) {
            Some((cut, _)) => {
                self.text.push_str(&s[..cut]);
                self.left = 0;
                false
            }
            None => {
                self.left -= s.chars().count();
                self.text.push_str(s);
                true
            }
        }
    }

    /// The level `left` may fall to for a part allowed `share` characters.
    fn floor(&self, share: usize) -> usize {
        self.left.saturating_sub(share)
    }

    /// Adds `s` only if all of it fits above `floor`.
    fn push_whole(&mut self, s: &str, floor: usize) -> bool {
        if self.left - floor.min(self.left) < s.chars().count() {
            return false;
        }
        self.push(s)
    }

    /// One `- item` line each, for as many as fit in `share` characters.
    fn list(&mut self, items: &[String], share: usize) {
        let floor = self.floor(share);
        for (i, item) in items.iter().enumerate() {
            let line = format!("- {item}\n");
            // Keep room to say how many were left out.
            let reserve = if i + 1 < items.len() { 40 } else { 0 };
            if !self.push_whole(&line, floor + reserve) {
                self.push(&format!("- ({} more not listed)\n", items.len() - i));
                return;
            }
        }
    }

    /// A longer text, cut to `share` characters.
    fn block(&mut self, text: &str, share: usize) {
        let room = share.min(self.left);
        let (piece, cut) = clip(text, room.saturating_sub(12));
        self.push(piece);
        self.push(if cut { "\n[cut]\n" } else { "\n" });
    }
}

/// The first `max` characters of `s`, and whether anything was left off.
fn clip(s: &str, max: usize) -> (&str, bool) {
    if s.len() <= max {
        return (s, false);
    }
    match s.char_indices().nth(max) {
        Some((i, _)) => (&s[..i], true),
        None => (s, false),
    }
}

fn one_line(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for word in s.split_whitespace() {
        let len = word.chars().count();
        if n + len + 1 > max {
            let (piece, _) = clip(word, max.saturating_sub(n + 1));
            if !out.is_empty() && !piece.is_empty() {
                out.push(' ');
            }
            out.push_str(piece);
            out.push('…');
            return out;
        }
        if !out.is_empty() {
            out.push(' ');
            n += 1;
        }
        out.push_str(word);
        n += len;
    }
    out
}

struct Project {
    path: String,
    name: String,
    is_git: bool,
    branch: Option<String>,
    dirty: i64,
    last_commit: Option<String>,
    last_commit_at: Option<i64>,
    remote: Option<String>,
    /// Other folders of the same project, on this or another computer.
    aliases: Vec<String>,
    slug: Option<String>,
    /// On this computer. A folder known only from another computer's chats is never looked at on disk.
    local: bool,
}

impl Project {
    fn slug_or_auto(&self) -> String {
        self.slug.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| slugify(&self.name))
    }

    fn git_state(&self) -> String {
        if !self.is_git {
            return if self.local { " (not a git repository)".to_owned() } else { " (on another computer)".to_owned() };
        }
        let branch = self.branch.as_deref().unwrap_or("unknown");
        match self.dirty {
            0 => format!(" (branch {branch}, nothing uncommitted)"),
            n => format!(" (branch {branch}, {n} uncommitted changes)"),
        }
    }

    fn facts(&self) -> String {
        let mut s = format!("- Folder: {}{}\n", self.path, self.git_state());
        if let Some(remote) = self.remote.as_deref().filter(|r| !r.is_empty()) {
            s.push_str(&format!("- Remote: {remote}\n"));
        }
        if let Some(subject) = &self.last_commit {
            let when = self.last_commit_at.map(date).unwrap_or_default();
            s.push_str(&format!("- Last commit: {when} {}\n", one_line(subject, 160)));
        }
        if !self.aliases.is_empty() {
            s.push_str(&format!("- Other folders: {}\n", self.aliases.join("; ")));
        }
        s
    }
}

fn projects_where(conn: &Connection, condition: &str, args: &[Value]) -> Result<Vec<Project>> {
    let sql = format!(
        "SELECT p.path, p.name, p.is_git, p.branch, p.dirty, p.last_commit, p.last_commit_at, p.remote, p.aliases, p.slug,
                p.is_git OR p.found_by LIKE '%scan%' OR p.found_by LIKE '%t3%'
                  OR EXISTS (SELECT 1 FROM sessions s WHERE s.project_path = p.path AND s.machine IS NULL)
         FROM projects p WHERE {condition} ORDER BY p.is_git DESC, p.last_commit_at DESC, p.path"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), |r| {
        let path: String = r.get(0)?;
        // The main folder is listed among the aliases too when it is on another computer.
        let others = aliases(&r.get::<_, String>(8)?).into_iter().filter(|a| a.split(" (on ").next() != Some(path.as_str())).collect();
        Ok(Project {
            path,
            name: r.get(1)?,
            is_git: r.get(2)?,
            branch: r.get(3)?,
            dirty: r.get(4)?,
            last_commit: r.get(5)?,
            last_commit_at: r.get(6)?,
            remote: r.get(7)?,
            aliases: others,
            slug: r.get(9)?,
            local: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Rows with this slug; before slugs are filled in, rows whose name gives it.
fn projects_for_slug(conn: &Connection, slug: &str) -> Result<Vec<Project>> {
    let found = projects_where(conn, "p.slug = ?1", &[Value::Text(slug.to_owned())])?;
    if !found.is_empty() {
        return Ok(found);
    }
    let mut unnamed = projects_where(conn, "p.slug IS NULL OR p.slug = ''", &[])?;
    unnamed.retain(|p| slugify(&p.name) == slug);
    Ok(unnamed)
}

/// The `aliases` column is a JSON list of folders, each a string or an object with `path` and maybe `machine`.
fn aliases(json: &str) -> Vec<String> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(json) else { return vec![] };
    items
        .iter()
        .filter_map(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(o) => {
                let path = o.get("path")?.as_str()?;
                Some(match o.get("machine").and_then(|m| m.as_str()) {
                    Some(m) => format!("{path} (on {m})"),
                    None => path.to_owned(),
                })
            }
            _ => None,
        })
        .collect()
}

struct Chat {
    id: String,
    source: String,
    machine: Option<String>,
    title: String,
    /// Last activity, else when it started.
    at: Option<i64>,
    count: i64,
    project_path: Option<String>,
}

impl Chat {
    fn head(&self, projects: Option<&HashMap<&str, &str>>) -> String {
        let when = self.at.map(date).unwrap_or_else(|| "undated".to_owned());
        let machine = self.machine.as_deref().unwrap_or("this computer");
        let project = match projects {
            Some(names) => format!(" · {}", self.project_path.as_deref().and_then(|p| names.get(p).copied()).unwrap_or("no project")),
            None => String::new(),
        };
        format!("{when} · {} · {machine}{project} · {}", self.source, one_line(&self.title, 120))
    }

    fn line(&self, projects: Option<&HashMap<&str, &str>>) -> String {
        format!("{} · {} messages", self.head(projects), self.count)
    }
}

const CHAT_COLUMNS: &str = "id, source, machine, title, COALESCE(updated_at, started_at), message_count, project_path";

fn chat_row(r: &rusqlite::Row) -> rusqlite::Result<Chat> {
    Ok(Chat { id: r.get(0)?, source: r.get(1)?, machine: r.get(2)?, title: r.get(3)?, at: r.get(4)?, count: r.get(5)?, project_path: r.get(6)? })
}

/// Main chats (not sub-agent logs) of the given project folders, newest first.
fn chats_of_projects(conn: &Connection, paths: &[&str], since: Option<i64>) -> Result<Vec<Chat>> {
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let marks = vec!["?"; paths.len()].join(", ");
    let sql = format!(
        "SELECT {CHAT_COLUMNS} FROM sessions
         WHERE project_path IN ({marks}) AND parent_id IS NULL AND COALESCE(updated_at, started_at, 0) >= ?
         ORDER BY COALESCE(updated_at, started_at, 0) DESC, id"
    );
    let args = paths.iter().map(|p| Value::Text((*p).to_owned())).chain([Value::Integer(since.unwrap_or(i64::MIN))]);
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), chat_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Main chats active between `from` and `to`, newest first.
fn chats_in_window(conn: &Connection, from: i64, to: i64) -> Result<Vec<Chat>> {
    let sql = format!(
        "SELECT {CHAT_COLUMNS} FROM sessions
         WHERE parent_id IS NULL AND updated_at >= ?1 AND COALESCE(started_at, updated_at) < ?2
         UNION ALL
         SELECT {CHAT_COLUMNS} FROM sessions
         WHERE parent_id IS NULL AND updated_at IS NULL AND started_at >= ?1 AND started_at < ?2
         ORDER BY 5 DESC, 1"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params![from, to], chat_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// For the newest chats: how each began and where it ended, until the room is used.
/// Only the chats that fit are read, and only the start of each message.
fn excerpts(conn: &Connection, out: &mut Out, chats: &[Chat], projects: Option<&HashMap<&str, &str>>) -> Result<()> {
    const HEADING: &str = "\n## Excerpts from the newest chats (first request and last answer, each cut short)\n";
    if chats.is_empty() || out.left < HEADING.len() + SMALLEST_EXCERPT {
        return Ok(());
    }
    out.push(HEADING);
    let mut first = conn.prepare_cached(
        "SELECT substr(text, 1, ?2) FROM messages WHERE session_id = ?1 AND role = 'user' AND text <> '' ORDER BY idx LIMIT 1",
    )?;
    let mut last = conn.prepare_cached(
        "SELECT substr(text, 1, ?2) FROM messages WHERE session_id = ?1 AND role = 'assistant' AND text <> '' ORDER BY idx DESC LIMIT 1",
    )?;
    fn fetch(stmt: &mut rusqlite::CachedStatement, id: &str, max: usize) -> Result<Option<String>> {
        // Read a little more than is shown, so a password at the cut is still whole when it is masked.
        let mut rows = stmt.query(params![id, max as i64 + 2000])?;
        Ok(match rows.next()? {
            Some(r) => Some(crate::memory::mask_secrets(&r.get::<_, String>(0)?)),
            None => None,
        })
    }
    let mut shown = 0;
    for chat in chats {
        if out.left < SMALLEST_EXCERPT {
            break;
        }
        let mut block = format!("\n### {}\n", chat.head(projects));
        let mut any = false;
        for (label, stmt, max) in [("First request", &mut first, FIRST_MESSAGE_CHARS), ("Last answer", &mut last, LAST_MESSAGE_CHARS)] {
            let Some(text) = fetch(stmt, &chat.id, max)? else { continue };
            let (piece, cut) = clip(text.trim(), max);
            if piece.is_empty() {
                continue;
            }
            any = true;
            block.push_str(&format!("{label}:\n{piece}{}\n", if cut { " [cut]" } else { "" }));
        }
        if !any {
            continue;
        }
        shown += 1;
        if !out.push(&block) {
            break;
        }
    }
    if shown < chats.len() && out.left >= 60 {
        out.push(&format!("\n({} of {} chats excerpted)\n", shown, chats.len()));
    }
    Ok(())
}

/// `git log` in a folder, one `date subject` line per commit. Empty when git
/// is missing, the folder is gone, or it is not a repository.
fn git_lines(path: &str, range: &[&str]) -> Vec<String> {
    // Starting git costs 200 ms here. HEAD and its log change with every commit, checkout, pull and reset.
    type Said = HashMap<(String, String), (GitStamp, Vec<String>)>;
    static SAID: OnceLock<Mutex<Said>> = OnceLock::new();
    let said = || SAID.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let key = (path.to_owned(), range.join(" "));
    let stamp = git_stamp(Path::new(path));
    if let Some((_, lines)) = said().get(&key).filter(|(s, _)| Some(s) == stamp.as_ref()) {
        return lines.clone();
    }
    let lines = ask_git(path, range);
    if let Some(stamp) = stamp.filter(|_| !lines.is_empty()) {
        said().insert(key, (stamp, lines.clone()));
    }
    lines
}

/// What HEAD says, and the time and size of its log.
type GitStamp = (String, SystemTime, u64);

/// None where that is not certain, such as in a linked worktree: git is then always asked.
fn git_stamp(path: &Path) -> Option<GitStamp> {
    let git = path.join(".git");
    let log = std::fs::metadata(git.join("logs").join("HEAD")).ok()?;
    Some((std::fs::read_to_string(git.join("HEAD")).ok()?, log.modified().ok()?, log.len()))
}

fn ask_git(path: &str, range: &[&str]) -> Vec<String> {
    let dir = if path.len() == 2 && path.ends_with(':') { format!("{path}/") } else { path.to_owned() };
    let out = Command::new("git").arg("-C").arg(dir).args(["log", "--no-merges", "--format=%cs%x09%s"]).args(range).output();
    let Ok(out) = out else { return vec![] };
    if !out.status.success() {
        return vec![];
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(day, subject)| format!("{day} {}", one_line(subject, 160)))
        .collect()
}

/// `git_lines` for several repositories, a few at a time in parallel.
fn git_lines_many<'a>(projects: &[&'a Project], range: &[&str]) -> Vec<(&'a str, Vec<String>)> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let chunk = projects.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = projects
            .chunks(chunk)
            .map(|c| s.spawn(move || c.iter().map(|p| (p.path.as_str(), git_lines(&p.path, range))).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The first lines of a folder's README, reading no more than its first 64 KB.
fn readme_head(folder: &str) -> Option<(String, String)> {
    for name in ["README.md", "README", "README.txt", "readme.md", "Readme.md"] {
        let path = Path::new(folder).join(name);
        let Ok(file) = std::fs::File::open(&path) else { continue };
        let mut bytes = Vec::new();
        if file.take(64 * 1024).read_to_end(&mut bytes).is_err() {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let head = text.lines().take(README_LINES).collect::<Vec<_>>().join("\n");
        if !head.trim().is_empty() {
            return Some((path.display().to_string(), head));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the system's temporary folder, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("arqab-briefs-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const DAY: i64 = 86_400;
    /// 2026-12-06 12:00 UTC, a Sunday, the last day of 2026-W49.
    const NOW: i64 = 1_796_558_400;

    #[test]
    fn slugs_cannot_leave_the_folder() {
        for ok in ["invoice-elf", "a", "2048", "ktr-kettlemoss-tea-rooms", &"a".repeat(64)] {
            assert!(valid_slug(ok), "{ok}");
        }
        for bad in [
            "", "..", ".", "../x", "a/b", "a\\b", "/etc", "C:", "c:x", "a..b", "-x", "Big", "a b", "a.md", "é", "con", "nul", "com1", "lpt9", "x\0",
            &"a".repeat(65),
        ] {
            assert!(!valid_slug(bad), "{bad:?}");
            assert!(brief_path(Path::new("lib"), bad).is_err(), "{bad:?}");
        }
        let lib = Path::new("lib");
        assert_eq!(brief_path(lib, "invoice-elf").unwrap(), lib.join("briefs").join("invoice-elf.md"));
        assert!(read_brief(lib, "../secret").is_err());
        assert!(write_brief(lib, "..\\secret", "x", NOW).is_err());
        for bad in ["..", "2026-W49/../x", "2026-W4", "2026-w49", "2026-W00", "2026-W54", "2026-W499", "../2026-W49", "2026-W49.md"] {
            assert!(review_path(lib, bad).is_err(), "{bad:?}");
        }
        assert_eq!(review_path(lib, "2026-W49").unwrap(), lib.join("reviews").join("2026-W49.md"));
        assert_eq!(slugify("  Invoice Elf (v2)! "), "invoice-elf-v2");
    }

    #[test]
    fn weeks() {
        assert_eq!(date(NOW), "2026-12-06");
        let w = Week::parse("2026-W49").unwrap();
        assert_eq!((w.first_day().as_str(), w.last_day().as_str()), ("2026-11-30", "2026-12-06"));
        assert_eq!(w.to_string(), "2026-W49");
        assert_eq!(Week::of_unix(NOW), w);
        assert_eq!(Week::of_unix(NOW + DAY), Week { year: 2026, week: 50 });
        let (from, to) = w.range();
        assert_eq!((date(from), date(to - 1), to - from), ("2026-11-30".into(), "2026-12-06".into(), 7 * DAY));
        // Year edges: the week belongs to the year of its Thursday.
        let day = |s: &str| Week::of_days(parse_date(s).unwrap());
        assert_eq!(day("2027-01-01"), Week { year: 2026, week: 53 });
        assert_eq!(day("2027-01-04"), Week { year: 2027, week: 1 });
        assert_eq!(day("2024-12-30"), Week { year: 2025, week: 1 });
        assert_eq!(day("2021-01-03"), Week { year: 2020, week: 53 });
        assert_eq!(day("1970-01-01"), Week { year: 1970, week: 1 });
        assert!(Week::parse("2026-W53").is_some());
        assert!(Week::parse("2025-W53").is_none());
        assert_eq!(Week::parse("2026-W53").unwrap().next(), Week { year: 2027, week: 1 });
        assert_eq!(Week::parse("2027-W01").unwrap().previous(), Week { year: 2026, week: 53 });
        for bad in ["", "2026-49", "2026W49", "2026-W4a", "2026-W+1", " 2026-W49", "２０２６-W49"] {
            assert!(Week::parse(bad).is_none(), "{bad:?}");
        }
        // Every day of 60 years lands in a week that contains it and reads back.
        for days in 0..(60 * 366) {
            let w = Week::of_days(days);
            assert!(w.monday() <= days && days < w.monday() + 7);
            assert_eq!(Week::parse(&w.to_string()), Some(w));
            assert_eq!(parse_date(&date_of_days(days)), Some(days));
        }
        assert_eq!(parse_date("2026-02-31"), None);
        assert_eq!(parse_date("2026-12-06T10:00:00Z"), parse_date("2026-12-06"));
    }

    #[test]
    fn briefs_with_and_without_fields() {
        let lib = TempDir::new("read");
        assert!(list_briefs(&lib.0).unwrap().is_empty());
        assert!(read_brief(&lib.0, "invoice-elf").unwrap().is_none());
        let dir = lib.0.join("briefs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("invoice-elf.md"),
            "---\r\nslug: invoice-elf\r\ntitle: Invoice Elf\r\ncategory: products/saas\r\nstatus: now\r\nowner: kept\r\nrefreshed: 2026-12-01\r\n---\r\n## What it is\r\nA tool.\r\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("old-style.md"),
            "# Old Style\n\n**What it is:** A thing: with a colon.\n**Category & status:** R&D / experiments · Parked (since October)\n**Monetization angle:** None.\n\n## Current state\n- x\n",
        )
        .unwrap();
        std::fs::write(dir.join("Not A Slug.md"), "x").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();

        let all = list_briefs(&lib.0).unwrap();
        assert_eq!(all.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["invoice-elf", "old-style"]);
        let new = &all[0];
        assert!(new.has_frontmatter);
        assert_eq!((new.title(), new.get("status"), new.get("owner")), ("Invoice Elf", Some("now"), Some("kept")));
        assert_eq!(new.markdown, "## What it is\r\nA tool.\r\n");
        assert_eq!(new.age_days(NOW), 5);
        let old = &all[1];
        assert!(!old.has_frontmatter);
        assert_eq!(old.title(), "Old Style");
        assert_eq!(old.get("summary"), Some("A thing: with a colon."));
        assert_eq!((old.get("status"), old.get("category_label"), old.get("category")), (Some("parked"), Some("R&D / experiments"), None));
        assert!(old.markdown.starts_with("# Old Style"));
        // Asking again hands back the same parsed copy.
        assert!(Arc::ptr_eq(new, &read_brief(&lib.0, "invoice-elf").unwrap().unwrap()));
        // A removed file leaves the list.
        std::fs::remove_file(dir.join("old-style.md")).unwrap();
        assert_eq!(list_briefs(&lib.0).unwrap().len(), 1);
        assert!(read_brief(&lib.0, "old-style").unwrap().is_none());
    }

    #[test]
    fn writing_briefs_and_reviews() {
        let lib = TempDir::new("write");
        let doc = write_brief(&lib.0, "invoice-elf", "---\ntitle: Invoice Elf\nslug: wrong\nmood: good\n---\n\n## What it is\nA tool.\n", NOW).unwrap();
        let text = std::fs::read_to_string(&doc.path).unwrap();
        assert_eq!(text, "---\nslug: invoice-elf\ntitle: Invoice Elf\nrefreshed: 2026-12-06\nmood: good\n---\n## What it is\nA tool.\n");
        assert_eq!(read_brief(&lib.0, "invoice-elf").unwrap().unwrap().get("mood"), Some("good"));
        // Text without fields gets them; a second save replaces the first.
        let doc = write_brief(&lib.0, "invoice-elf", "## What it is\nNow more.\n", NOW + DAY).unwrap();
        assert_eq!((doc.get("slug"), doc.get("refreshed"), doc.markdown.as_str()), (Some("invoice-elf"), Some("2026-12-07"), "## What it is\nNow more.\n"));
        assert!(write_brief(&lib.0, "invoice-elf", "  \n", NOW).is_err());
        let mut files: Vec<_> = std::fs::read_dir(lib.0.join("briefs")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, ["invoice-elf.md", "invoice-elf.md.bak"], "no temporary file left behind");
        assert_eq!(std::fs::read_to_string(lib.0.join("briefs/invoice-elf.md.bak")).unwrap(), text, "the version it replaced is kept");
        assert_eq!(list_briefs(&lib.0).unwrap().len(), 1, "a backup is not a brief");

        write_review(&lib.0, "2026-W48", "## What moved\nLittle.\n", NOW).unwrap();
        let review = write_review(&lib.0, "2026-W49", "---\nweek: 1999-W01\nrefreshed: 2026-12-05\n---\n## What moved\nA lot.\n", NOW).unwrap();
        assert_eq!((review.name.as_str(), review.get("week"), review.get("from"), review.get("to")), ("2026-W49", Some("2026-W49"), Some("2026-11-30"), Some("2026-12-06")));
        assert_eq!(review.get("refreshed"), Some("2026-12-05"));
        assert_eq!(list_reviews(&lib.0).unwrap().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["2026-W49", "2026-W48"]);
        assert_eq!(read_review(&lib.0, "2026-W48").unwrap().unwrap().markdown, "## What moved\nLittle.\n");
        assert!(read_review(&lib.0, "2026-W47").unwrap().is_none());
    }

    #[test]
    fn a_changed_file_is_read_again() {
        let lib = TempDir::new("cache");
        let dir = lib.0.join("briefs");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.md");
        let set_time = |t: SystemTime| std::fs::File::options().write(true).open(&path).unwrap().set_modified(t).unwrap();
        let t0 = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);

        std::fs::write(&path, "---\ntitle: One\n---\nbody\n").unwrap();
        set_time(t0);
        let first = read_brief(&lib.0, "app").unwrap().unwrap();
        assert_eq!(first.title(), "One");

        // Same size, same time: the file is not opened, the remembered copy is served.
        std::fs::write(&path, "---\ntitle: Two\n---\nbody\n").unwrap();
        set_time(t0);
        let again = read_brief(&lib.0, "app").unwrap().unwrap();
        assert!(Arc::ptr_eq(&first, &again));

        // Same size, new time: read again.
        set_time(t0 + std::time::Duration::from_secs(1));
        let second = read_brief(&lib.0, "app").unwrap().unwrap();
        assert_eq!((second.title(), second.modified), ("Two", 1_700_000_001));

        // Same time, new size: read again.
        std::fs::write(&path, "---\ntitle: Three\n---\nbody\n").unwrap();
        set_time(t0 + std::time::Duration::from_secs(1));
        assert_eq!(read_brief(&lib.0, "app").unwrap().unwrap().title(), "Three");
        assert_eq!(list_briefs(&lib.0).unwrap()[0].title(), "Three");
    }

    /// Fills an index with one git-less local project and `chats` chats of `messages` messages each.
    fn fixture(conn: &Connection, folder: &str, chats: usize, messages: usize) {
        conn.execute(
            "INSERT INTO projects (path, name, is_git, branch, dirty, last_commit, last_commit_at, remote, found_by, slug, aliases)
             VALUES (?1, 'Invoice Elf', 0, 'main', 2, 'Add export', ?2, 'https://github.com/me/invoice-elf', 'scan,claude', 'invoice-elf', ?3)",
            params![folder, NOW - DAY, r#"["D:/Old/invoice-elf", {"path": "C:/Users/robin/invoice-elf", "machine": "studio-pc"}]"#],
        )
        .unwrap();
        conn.execute("INSERT INTO projects (path, name, found_by) VALUES ('C:/other', 'Other', 'claude')", []).unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        {
            let mut chat = tx
                .prepare("INSERT INTO sessions (id, source, cwd, project_path, title, started_at, updated_at, message_count, origin, machine, parent_id, kind) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, 'o', ?8, ?9, ?10)")
                .unwrap();
            let mut message = tx.prepare("INSERT INTO messages (session_id, idx, role, text, ts) VALUES (?1, ?2, ?3, ?4, ?5)").unwrap();
            let filler = "the quick brown fox jumps over the lazy dog. ".repeat(40);
            for c in 0..chats {
                let id = format!("claude:{c:04}");
                // Chat 0 is the newest; one chat every six hours going back.
                let at = NOW - c as i64 * DAY / 4;
                let (source, machine) = if c % 3 == 1 { ("codex", Some("studio-pc")) } else { ("claude", None) };
                chat.execute(params![id, source, folder, format!("Chat {c}\nsecond line"), at - 3_600, at, messages as i64, machine, None::<String>, "chat"]).unwrap();
                for m in 0..messages {
                    let role = if m % 2 == 0 { "user" } else { "assistant" };
                    message.execute(params![id, m as i64, role, format!("{role} {m} of chat {c}: é {filler}"), at]).unwrap();
                }
            }
            // A sub-agent log and a chat of another project: neither belongs in the brief.
            chat.execute(params!["claude:0000/agent-1", "claude", folder, "Sub-agent log", NOW, NOW, 1, None::<String>, Some("claude:0000"), "subagent"]).unwrap();
            chat.execute(params!["claude:other", "claude", "C:/other", "Elsewhere", NOW - DAY, NOW - DAY, 1, None::<String>, None::<String>, "chat"]).unwrap();
            message.execute(params!["claude:other", 0, "user", "something else entirely", NOW]).unwrap();
        }
        tx.commit().unwrap();
    }

    /// An index in memory, with the tables as the migrations leave them.
    fn schema() -> Connection {
        crate::db::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn brief_context_from_an_index() {
        let lib = TempDir::new("context");
        let project = lib.0.join("invoice-elf");
        std::fs::create_dir_all(&project).unwrap();
        let readme: String = (1..=120).map(|i| format!("readme line {i}\r\n")).collect();
        std::fs::write(project.join("README.md"), readme).unwrap();
        let folder = project.to_string_lossy().replace('\\', "/");
        let conn = schema();
        fixture(&conn, &folder, 6, 4);
        write_brief(&lib.0, "invoice-elf", "---\ntitle: Invoice Elf\ncategory: products/saas\nstatus: next\nmonetization: Two pilots\nrefreshed: 2026-11-20\n---\n## What it is\nOLD BRIEF TEXT\n", NOW).unwrap();

        let opts = ContextOptions { budget_chars: 60_000, since: None, organize: Some("[projects.invoice-elf]\nstatus = \"now\"\n"), now: NOW };
        let text = brief_context(&conn, &lib.0, "invoice-elf", &opts).unwrap();
        for part in [
            "# Context for the brief of Invoice Elf (invoice-elf)",
            &format!("- Folder: {folder} (not a git repository)"),
            "- Remote: https://github.com/me/invoice-elf",
            "- Last commit: 2026-12-05 Add export",
            "- Other folders: D:/Old/invoice-elf; C:/Users/robin/invoice-elf (on studio-pc)",
            "status = \"now\"",
            "16 days old",
            "OLD BRIEF TEXT",
            "readme line 80\n",
            "## Chats (6, newest first",
            "- 2026-12-06 · claude · this computer · Chat 0 second line · 4 messages",
            "- 2026-12-06 · codex · studio-pc · Chat 1 second line · 4 messages",
            "### 2026-12-06 · claude · this computer · Chat 0 second line\nFirst request:\nuser 0 of chat 0: é the quick",
            "Last answer:\nassistant 3 of chat 5",
            " [cut]",
            "## Write the brief",
            "invoice-elf.md` (replace",
            "---\nslug: invoice-elf\ntitle: Invoice Elf\ncategory: products/saas\nstatus: next\nmonetization: Two pilots\nrefreshed: 2026-12-06\n---\n",
        ] {
            assert!(text.contains(part), "missing {part:?} in:\n{text}");
        }
        for absent in ["readme line 81", "Sub-agent log", "Elsewhere", "something else entirely", "\r"] {
            assert!(!text.contains(absent), "{absent:?} should not be in:\n{text}");
        }

        // `since` drops older chats; chats sit six hours apart.
        let recent = brief_context(&conn, &lib.0, "invoice-elf", &ContextOptions { since: Some(NOW - DAY / 2), ..opts.clone() }).unwrap();
        assert!(recent.contains("## Chats since 2026-12-06 (3,") && !recent.contains("Chat 3"), "{recent}");

        // A slug the index does not know still gives the instructions.
        let unknown = brief_context(&conn, &lib.0, "new-idea", &opts).unwrap();
        assert!(unknown.contains("Not in the index") && unknown.contains("slug: new-idea\ntitle: new-idea\n") && unknown.contains("None yet."));
        assert!(brief_context(&conn, &lib.0, "../x", &opts).is_err());

        // Before slugs are filled in, the folder's name finds the project.
        conn.execute("UPDATE projects SET slug = NULL", []).unwrap();
        assert!(brief_context(&conn, &lib.0, "invoice-elf", &opts).unwrap().contains("## Chats (6,"));
    }

    #[test]
    fn the_budget_is_kept() {
        let lib = TempDir::new("budget");
        let project = lib.0.join("invoice-elf");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("README.md"), "é readme line\n".repeat(500)).unwrap();
        let folder = project.to_string_lossy().replace('\\', "/");
        let conn = schema();
        fixture(&conn, &folder, 40, 6);
        write_brief(&lib.0, "invoice-elf", &format!("## What it is\n{}", "long brief é ".repeat(2_000)), NOW).unwrap();
        let organize = "status = \"now\"\n".repeat(300);
        let week = Week::of_unix(NOW);
        let current = read_brief(&lib.0, "invoice-elf").unwrap();
        let brief_tail = brief_instructions(&lib.0, "invoice-elf", "Invoice Elf", current.as_deref(), NOW).unwrap().chars().count();
        let review_tail = review_instructions(&lib.0, week, NOW).unwrap().chars().count();

        for budget in [0, 1, 50, 199, 400, 1_000, 2_500, 8_000, 20_000, 60_000, 500_000] {
            let opts = ContextOptions { budget_chars: budget, since: None, organize: Some(&organize), now: NOW };
            let brief = brief_context(&conn, &lib.0, "invoice-elf", &opts).unwrap();
            let n = brief.chars().count();
            assert!(n <= budget + brief_tail, "brief: {n} characters for a budget of {budget}");
            assert!(brief.ends_with("## Sources\n```\n"));
            let review = review_context(&conn, &lib.0, week, &opts).unwrap();
            let n = review.chars().count();
            assert!(n <= budget + review_tail, "review: {n} characters for a budget of {budget}");
            assert!(review.ends_with("## Next week\n```\n"));
            if budget == 20_000 {
                // A mid-sized budget is used, not wasted, and every part still gets a share.
                assert!(brief.chars().count() > budget * 9 / 10, "only {} used", brief.chars().count());
                for part in ["## Current brief", "## README", "## Chats (40", "## Excerpts", "First request:"] {
                    assert!(brief.contains(part), "missing {part:?}");
                }
            }
        }
    }

    #[test]
    fn review_context_from_an_index() {
        let lib = TempDir::new("review");
        let conn = schema();
        // 40 chats six hours apart from Sunday noon back: 27 fall in 2026-W49 (Monday 00:00 on), 13 before.
        fixture(&conn, "C:/code/invoice-elf", 40, 2);
        conn.execute("INSERT INTO projects (path, name, found_by, slug) VALUES ('C:/quiet', 'Quiet One', 'scan', 'quiet-one')", []).unwrap();
        write_brief(&lib.0, "invoice-elf", "---\nstatus: now\n---\nx\n", NOW).unwrap();
        write_brief(&lib.0, "quiet-one", "---\ntitle: Quiet One\nstatus: parked\n---\nx\n", NOW).unwrap();
        let week = Week::parse("2026-W49").unwrap();
        let opts = ContextOptions { budget_chars: 60_000, since: None, organize: Some("version = 1\n"), now: NOW };
        let text = review_context(&conn, &lib.0, week, &opts).unwrap();
        for part in [
            "# Context for the weekly review of 2026-W49 (2026-11-30 to 2026-12-06)",
            "## Projects with chats or commits this week (2)",
            "### Invoice Elf (invoice-elf): status in its brief: now\n- Folder: C:/code/invoice-elf (not a git repository)\n- Chats this week: 27 (54 messages)",
            "### Other (other): no brief",
            "## Projects with a brief and nothing this week (1)\n- Quiet One (quiet-one): parked",
            "version = 1",
            "## Chats this week (28,",
            "- 2026-12-06 · codex · studio-pc · Invoice Elf · Chat 1 second line · 2 messages",
            "- 2026-11-30 · claude · this computer · Invoice Elf · Chat 26 second line · 2 messages",
            "· Other · Elsewhere · 1 messages",
            "### 2026-12-06 · claude · this computer · Invoice Elf · Chat 0 second line\nFirst request:\nuser 0 of chat 0",
            "---\nweek: 2026-W49\nfrom: 2026-11-30\nto: 2026-12-06\nrefreshed: 2026-12-06\n---\n",
        ] {
            assert!(text.contains(part), "missing {part:?} in:\n{text}");
        }
        for absent in ["Chat 27 ", "Sub-agent log", "Commits this week"] {
            assert!(!text.contains(absent), "{absent:?} should not be there");
        }
        // The week before has the other 13 chats, plus the one that ran over midnight into this week, and no "Other".
        let before = review_context(&conn, &lib.0, week.previous(), &opts).unwrap();
        assert!(before.contains("## Chats this week (14,") && before.contains("(1)\n\n### Invoice Elf"), "{before}");
        // An empty week still gives the instructions.
        let empty = review_context(&conn, &lib.0, Week::parse("2020-W01").unwrap(), &opts).unwrap();
        assert!(empty.contains("this week (0)") && empty.contains("week: 2020-W01"));
    }

    #[test]
    fn a_new_commit_is_seen_at_once() {
        let repo = TempDir::new("repo");
        let at = repo.0.to_string_lossy().into_owned();
        let git = |args: &[&str]| Command::new("git").arg("-C").arg(&at).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.fsync=none", "-c", "maintenance.auto=false"]).args(args).output().is_ok_and(|o| o.status.success());
        if !git(&["init", "-q", "--template="]) {
            eprintln!("skipped: no git here");
            return;
        }
        for n in 1..=2 {
            assert!(git(&["commit", "-q", "--allow-empty", "--no-verify", "-m", &format!("number {n}")]));
            assert_eq!(git_lines(&at, &["-3"]).len(), n);
            assert!(git_lines(&at, &["-3"])[0].ends_with(&format!("number {n}")));
        }
    }

    #[test]
    fn commits_come_from_git_log() {
        // This repository itself is the fixture; skipped when the tests run outside a checkout or without git.
        let here = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
        let lines = git_lines(&here, &["-3"]);
        if lines.is_empty() {
            eprintln!("skipped: no git history at {here}");
            return;
        }
        assert!(lines.iter().all(|l| parse_date(l).is_some() && l.len() > 11), "{lines:?}");
        assert!(git_lines(&std::env::temp_dir().join("arqab-no-such-folder").to_string_lossy(), &["-3"]).is_empty());

        let lib = TempDir::new("git");
        let conn = schema();
        let newest = parse_date(&lines[0]).unwrap() * DAY;
        conn.execute(
            "INSERT INTO projects (path, name, is_git, branch, last_commit_at, found_by, slug) VALUES (?1, 'Arqab', 1, 'main', ?2, 'scan', 'arqab')",
            params![here, newest + DAY - 1],
        )
        .unwrap();
        let opts = ContextOptions { budget_chars: 30_000, since: None, organize: None, now: newest };
        let brief = brief_context(&conn, &lib.0, "arqab", &opts).unwrap();
        assert!(brief.contains(&format!("commits in {here}\n- {}", lines[0])), "{brief}");
        assert!(brief.contains("## README (first 80 lines of "), "{brief}");
        let review = review_context(&conn, &lib.0, Week::of_unix(newest), &opts).unwrap();
        assert!(review.contains("### Arqab (arqab): no brief") && review.contains(&format!("  - {}", lines[0])), "{review}");
    }

    /// `cargo test -- --ignored --nocapture measures`: 200 chats of 50 messages each.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn measures_the_context_builders() {
        let lib = TempDir::new("measure");
        let project = lib.0.join("invoice-elf");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("README.md"), "readme line\n".repeat(200)).unwrap();
        let folder = project.to_string_lossy().replace('\\', "/");
        let conn = schema();
        let started = std::time::Instant::now();
        fixture(&conn, &folder, 200, 50);
        let bytes: i64 = conn.query_row("SELECT SUM(length(text)) FROM messages", [], |r| r.get(0)).unwrap();
        println!("fixture: 200 chats, 10,000 messages, {} MB of text, built in {:?}", bytes / 1_000_000, started.elapsed());
        let week = Week::of_unix(NOW);
        for budget in [8_000, 60_000, 400_000] {
            let opts = ContextOptions { budget_chars: budget, since: None, organize: None, now: NOW };
            let time = |f: &dyn Fn() -> String| {
                let first = std::time::Instant::now();
                let len = f().chars().count();
                let cold = first.elapsed();
                let runs = 20;
                let again = std::time::Instant::now();
                for _ in 0..runs {
                    f();
                }
                (len, cold, again.elapsed() / runs)
            };
            let (len, cold, warm) = time(&|| brief_context(&conn, &lib.0, "invoice-elf", &opts).unwrap());
            println!("brief  budget {budget:>7}: {len:>7} chars, first {cold:?}, then {warm:?} each");
            let (len, cold, warm) = time(&|| review_context(&conn, &lib.0, week, &opts).unwrap());
            println!("review budget {budget:>7}: {len:>7} chars, first {cold:?}, then {warm:?} each");
        }
    }

    /// `ARQAB_REAL_BRIEFS=<folder> cargo test -- --ignored --nocapture real_briefs`:
    /// reads every `.md` file in a folder of existing briefs and reports what was found.
    #[test]
    #[ignore = "needs a folder of real briefs"]
    fn real_briefs_parse() {
        let Some(folder) = std::env::var_os("ARQAB_REAL_BRIEFS").map(PathBuf::from) else {
            println!("set ARQAB_REAL_BRIEFS to a folder of briefs");
            return;
        };
        let (mut files, mut with_fields, mut slugs, mut titled, mut status, mut area, mut money, mut crlf) = (0, 0, 0, 0, 0, 0, 0, 0);
        let started = std::time::Instant::now();
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            files += 1;
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            slugs += valid_slug(&name) as usize;
            crlf += std::fs::read(&path).unwrap().windows(2).any(|w| w == b"\r\n") as usize;
            let doc = load(&path, &name).unwrap().unwrap();
            assert!(!doc.markdown.trim().is_empty(), "{name}: empty body");
            with_fields += doc.has_frontmatter as usize;
            titled += doc.get("title").is_some() as usize;
            status += doc.get("status").is_some() as usize;
            area += (doc.get("category").is_some() || doc.get("category_label").is_some()) as usize;
            money += doc.get("monetization").is_some() as usize;
            if doc.get("status").is_none() || doc.get("title").is_none() {
                println!("  {name}: title {:?}, status {:?}, area {:?}", doc.get("title"), doc.get("status"), doc.get("category_label"));
            }
        }
        println!(
            "{files} files in {:?}: {with_fields} with a field block, {slugs} with a valid slug as name, {crlf} with Windows line endings; \
             read from the text: title {titled}, status {status}, area {area}, monetization {money}",
            started.elapsed()
        );
        assert!(files > 0);
    }
}
