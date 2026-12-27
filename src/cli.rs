//! The commands that hand an agent what it needs (`brief`, `review`) and check
//! organize.toml against what the index found (`organize check`).

use crate::config::Config;
use crate::{briefs, index, organize};
use anyhow::{bail, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};

/// `"30d"`, `"2w"` or a plain number of days, as a Unix time that many days ago.
pub fn parse_since(s: &str, now: i64) -> Result<i64> {
    let s = s.trim();
    let (n, unit) = match s.char_indices().last() {
        Some((i, c)) if c.is_ascii_alphabetic() => (&s[..i], c),
        _ => (s, 'd'),
    };
    let n: i64 = match n.parse() {
        Ok(n) if n >= 0 => n,
        _ => bail!("--since takes a number of days, like 30d or 2w"),
    };
    let days = match unit {
        'd' => n,
        'w' => n * 7,
        _ => bail!("--since takes a number of days, like 30d or 2w"),
    };
    Ok(now - days * 86_400)
}

/// This project's entry in organize.toml, as the file would show it.
fn entry_text(org: &organize::Organize, slug: &str) -> String {
    match org.projects.get(slug) {
        Some(e) => {
            let mut one = BTreeMap::new();
            one.insert(slug.to_owned(), e.clone());
            let mut wrap = BTreeMap::new();
            wrap.insert("projects", one);
            toml::to_string(&wrap).unwrap_or_default()
        }
        None => String::new(),
    }
}

/// Every slug Arqab knows: the index's projects and organize.toml's.
fn all_slugs(conn: &Connection, org: &organize::Organize) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT slug, name FROM projects WHERE slug IS NOT NULL")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.flatten() {
        out.insert(row.0, row.1);
    }
    for (slug, e) in &org.projects {
        let name = e.name.clone().unwrap_or_else(|| slug.clone());
        out.entry(slug.clone()).or_insert(name);
    }
    Ok(out)
}

pub fn brief(cfg: &Config, conn: &Connection, slug: Option<&str>, budget: usize, since: Option<&str>, stale: Option<i64>) -> Result<()> {
    let (org, err) = index::load_organize(cfg);
    if let Some(e) = err {
        eprintln!("warning: {e}");
    }
    let now = briefs::now_unix();
    if let Some(days) = stale {
        let have: HashMap<String, std::sync::Arc<briefs::Doc>> =
            briefs::list_briefs(&cfg.library_dir)?.into_iter().map(|d| (d.name.clone(), d)).collect();
        let mut n = 0;
        for (slug, name) in all_slugs(conn, &org)? {
            if slug.is_empty() || org.projects.get(&slug).is_some_and(|e| e.hidden) {
                continue;
            }
            match have.get(&slug) {
                None => println!("{slug:<32} no brief        {name}"),
                Some(d) if d.age_days(now) > days => println!("{slug:<32} {:>3} days old    {name}", d.age_days(now)),
                Some(_) => continue,
            }
            n += 1;
        }
        eprintln!("{n} brief(s) missing or older than {days} days. Refresh one with `arqab brief <slug>`.");
        return Ok(());
    }
    let Some(slug) = slug else { bail!("name a project: arqab brief <slug>   (or list the stale ones with --stale 14)") };
    if !briefs::valid_slug(slug) {
        bail!("\"{slug}\" is not a project slug (lower-case letters, digits and -)");
    }
    let entry = entry_text(&org, slug);
    let opts = briefs::ContextOptions {
        budget_chars: budget,
        since: since.map(|s| parse_since(s, now)).transpose()?,
        organize: Some(&entry),
        now,
    };
    print!("{}", briefs::brief_context(conn, &cfg.library_dir, slug, &opts)?);
    Ok(())
}

pub fn review(cfg: &Config, conn: &Connection, week: Option<&str>, budget: usize) -> Result<()> {
    let week = match week {
        Some(w) => match briefs::Week::parse(w) {
            Some(w) => w,
            None => bail!("\"{w}\" is not a week (write it like 2026-W49)"),
        },
        None => briefs::Week::of_unix(briefs::now_unix()),
    };
    let org_text = std::fs::read_to_string(organize::file_in(&cfg.library_dir)).unwrap_or_default();
    let opts = briefs::ContextOptions { budget_chars: budget, organize: Some(&org_text), ..Default::default() };
    print!("{}", briefs::review_context(conn, &cfg.library_dir, week, &opts)?);
    Ok(())
}

/// What `organize check` found.
#[derive(Debug, Default)]
pub struct Check {
    /// (slug, folders, chats) for each project organize.toml names.
    pub named: Vec<(String, usize, i64)>,
    /// Folders organize.toml lists that the index has not seen (on any computer).
    pub unseen_folders: Vec<(String, String)>,
    /// (slug, main folder, chats) for projects only the index knows: no area, no status yet.
    pub unnamed: Vec<(String, String, i64)>,
    /// Chats whose folder belongs to no project.
    pub loose_chats: i64,
}

pub fn check(cfg: &Config, conn: &Connection) -> Result<Check> {
    let path = organize::file_in(&cfg.library_dir);
    let org = organize::load(&path)?.organize;
    let mut out = Check::default();
    // Every folder the index knows, by the form organize.toml compares them in.
    let mut seen: HashSet<String> = HashSet::new();
    let mut rows: Vec<(String, String, String, i64, bool)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT p.slug, p.path, p.aliases, (SELECT COUNT(*) FROM sessions s WHERE s.project_path = p.path AND s.parent_id IS NULL),
                    p.found_by = 'organize'
             FROM projects p WHERE p.slug IS NOT NULL",
        )?;
        for r in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.flatten() {
            rows.push(r);
        }
    }
    let mut folders_of: HashMap<String, usize> = HashMap::new();
    let mut chats_of: HashMap<String, i64> = HashMap::new();
    for (slug, main, aliases, chats, only_named) in &rows {
        *chats_of.entry(slug.clone()).or_default() += chats;
        // A project only organize.toml knows has a row so chats can be moved into it; its folder was not found.
        if *only_named {
            continue;
        }
        let mut folders = vec![main.clone()];
        for a in serde_json::from_str::<Vec<index::Alias>>(aliases).unwrap_or_default() {
            folders.push(a.path);
        }
        let keys: HashSet<String> = folders.iter().map(|f| organize::alias_key(f)).collect();
        *folders_of.entry(slug.clone()).or_default() += keys.len();
        seen.extend(keys);
        if !org.projects.contains_key(slug) {
            out.unnamed.push((slug.clone(), main.clone(), *chats));
        }
    }
    for (slug, e) in &org.projects {
        out.named.push((slug.clone(), folders_of.get(slug).copied().unwrap_or(0), chats_of.get(slug).copied().unwrap_or(0)));
        for p in &e.paths {
            let key = organize::alias_key(p);
            // A folder counts as seen when the index has it or a folder inside it.
            if !seen.iter().any(|s| *s == key || s.starts_with(&format!("{key}/"))) {
                out.unseen_folders.push((slug.clone(), p.clone()));
            }
        }
    }
    out.unnamed.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    out.loose_chats = conn.query_row("SELECT COUNT(*) FROM sessions WHERE project_path IS NULL AND parent_id IS NULL", [], |r| r.get(0))?;
    Ok(out)
}

pub fn print_check(cfg: &Config, c: &Check) {
    println!("organize.toml: {}", organize::file_in(&cfg.library_dir).display());
    let with = c.named.iter().filter(|n| n.2 > 0).count();
    println!("\n{} projects in organize.toml, {with} with chats:", c.named.len());
    for (slug, folders, chats) in &c.named {
        let note = if *folders == 0 { "  (no folder found yet)" } else { "" };
        println!("  {slug:<32} {chats:>4} chats  {folders} folder(s){note}");
    }
    if !c.unseen_folders.is_empty() {
        println!("\nFolders in organize.toml that no chat or scan has seen ({}):", c.unseen_folders.len());
        for (slug, p) in &c.unseen_folders {
            println!("  {slug:<32} {p}");
        }
    }
    if !c.unnamed.is_empty() {
        println!("\nProjects not in organize.toml yet ({}): give each an area in the app, or add its folder to a project above.", c.unnamed.len());
        for (slug, path, chats) in &c.unnamed {
            println!("  {slug:<32} {chats:>4} chats  {path}");
        }
    }
    println!("\nChats in no project (drive roots, home folders, scratch workspaces): {}", c.loose_chats);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since() {
        let now = 100 * 86_400;
        assert_eq!(parse_since("30d", now).unwrap(), 70 * 86_400);
        assert_eq!(parse_since("2w", now).unwrap(), 86 * 86_400);
        assert_eq!(parse_since("5", now).unwrap(), 95 * 86_400);
        assert!(parse_since("soon", now).is_err());
        assert!(parse_since("3m", now).is_err());
    }
}
