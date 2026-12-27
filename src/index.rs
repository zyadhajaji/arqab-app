//! Builds Arqab's index: reads every chat source (skipping files that have not
//! changed since last time), then finds projects and links each chat to one.

use crate::config::Config;
use crate::{organize, projects, sources};
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub read: usize,
    pub skipped: usize,
    pub removed: usize,
    pub projects: usize,
    pub sessions: usize,
    pub errors: Vec<String>,
    pub millis: u128,
    /// Of `millis`, the part spent finding projects and asking git about them.
    pub projects_millis: u128,
}

pub fn run(cfg: &Config, conn: &mut Connection) -> Result<Report> {
    let started = std::time::Instant::now();
    let mut report = Report::default();
    let mut seen = HashSet::new();

    for source in sources::all() {
        for origin in (source.list)(cfg) {
            seen.insert(origin.key.clone());
            let unchanged: bool = conn
                .query_row(
                    "SELECT 1 FROM indexed_origins WHERE origin = ?1 AND mtime = ?2 AND size = ?3",
                    params![origin.key, origin.mtime, origin.size],
                    |_| Ok(()),
                )
                .is_ok();
            if unchanged {
                report.skipped += 1;
                continue;
            }
            match (source.read)(&origin) {
                Ok(result) => {
                    store(conn, &origin, &result)?;
                    report.read += 1;
                }
                Err(e) => report.errors.push(format!("{} {}: {e:#}", source.name, origin.path.display())),
            }
        }
    }

    // Chats whose files are gone.
    let stale: Vec<String> = {
        let mut stmt = conn.prepare("SELECT origin FROM indexed_origins")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.flatten().filter(|o| !seen.contains(o)).collect()
    };
    for origin in &stale {
        let tx = conn.transaction()?;
        forget_origin(&tx, origin)?;
        tx.execute("DELETE FROM indexed_origins WHERE origin = ?1", [origin])?;
        tx.commit()?;
    }
    report.removed = stale.len();

    let t = std::time::Instant::now();
    report.projects = rebuild_projects(cfg, conn, true)?;
    report.projects_millis = t.elapsed().as_millis();
    report.sessions = conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))? as usize;
    report.millis = started.elapsed().as_millis();
    Ok(report)
}

fn forget_origin(tx: &rusqlite::Transaction, origin: &str) -> Result<()> {
    // Search rows share their message's rowid, so this never scans the search table.
    tx.execute(
        "DELETE FROM messages_fts WHERE rowid IN
           (SELECT m.rowid FROM messages m WHERE m.session_id IN (SELECT id FROM sessions WHERE origin = ?1))",
        [origin],
    )?;
    tx.execute("DELETE FROM messages WHERE session_id IN (SELECT id FROM sessions WHERE origin = ?1)", [origin])?;
    tx.execute("DELETE FROM sessions WHERE origin = ?1", [origin])?;
    tx.execute("DELETE FROM known_projects WHERE origin = ?1", [origin])?;
    Ok(())
}

fn store(conn: &mut Connection, origin: &sources::Origin, result: &sources::ReadResult) -> Result<()> {
    let tx = conn.transaction()?;
    // Nothing to clear for a file never indexed before.
    let seen_before = tx.query_row("SELECT 1 FROM indexed_origins WHERE origin = ?1", [&origin.key], |_| Ok(())).is_ok();
    if seen_before {
        forget_origin(&tx, &origin.key)?;
    }
    {
        let mut ins_session = tx.prepare(
            "INSERT OR REPLACE INTO sessions
               (id, source, cwd, title, started_at, updated_at, message_count, origin, machine, parent_id, kind, agent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        let mut ins_msg = tx.prepare("INSERT INTO messages (session_id, idx, role, text, ts) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut ins_fts = tx.prepare("INSERT INTO messages_fts (rowid, text, session_id, idx) VALUES (?1, ?2, ?3, ?4)")?;
        let mut has_session = tx.prepare("SELECT 1 FROM sessions WHERE id = ?1")?;
        let mut del_fts = tx.prepare("DELETE FROM messages_fts WHERE rowid IN (SELECT rowid FROM messages WHERE session_id = ?1)")?;
        let mut del_msgs = tx.prepare("DELETE FROM messages WHERE session_id = ?1")?;
        let mut ins_proj = tx.prepare("INSERT OR REPLACE INTO known_projects (path, name, origin) VALUES (?1, ?2, ?3)")?;

        for s in &result.sessions {
            let cwd = s.cwd.as_deref().map(normalize);
            // An archived chat keeps its own id, so a copy of a chat that is also on this
            // computer never replaces (or gets deleted with) the live one.
            // The same goes for the parent it points at.
            let at_machine = |id: &str| match &origin.machine {
                Some(m) => format!("{id}@{m}"),
                None => id.to_owned(),
            };
            let id = at_machine(&s.id);
            let parent = s.parent.as_deref().map(at_machine);
            // The same chat can sit in two files (a resumed or copied chat); the
            // one read last wins, and the other's messages must not linger.
            if has_session.exists([&id])? {
                del_fts.execute([&id])?;
                del_msgs.execute([&id])?;
            }
            ins_session.execute(params![
                id, s.source, cwd, s.title, s.started_at, s.updated_at, s.messages.len() as i64, origin.key, origin.machine,
                parent, s.kind, s.agent
            ])?;
            for (i, m) in s.messages.iter().enumerate() {
                ins_msg.execute(params![id, i as i64, m.role, m.text, m.ts])?;
                ins_fts.execute(params![tx.last_insert_rowid(), m.text, id, i as i64])?;
            }
        }
        for p in &result.projects {
            ins_proj.execute(params![normalize(&p.path), p.name, origin.key])?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO indexed_origins (origin, mtime, size) VALUES (?1, ?2, ?3)",
        params![origin.key, origin.mtime, origin.size],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn normalize(path: &str) -> String {
    let p = path.trim().replace('\\', "/");
    if p.len() > 1 { p.trim_end_matches('/').to_owned() } else { p }
}

struct Found {
    /// The spelling shown to the user (the first one seen).
    path: String,
    name: String,
    found_by: Vec<&'static str>,
    /// True when the folder is on this computer (scan, T3, or a chat that ran here).
    /// Only local folders are ever looked at on disk or asked for git state.
    local: bool,
}

/// What `plan` needs to know; everything that touches the disk is passed in.
struct Inputs<'a> {
    scan: Vec<String>,
    t3: Vec<(String, String)>,
    /// Chat folders, with whether at least one chat in it ran on this computer.
    cwds: Vec<(String, bool)>,
    /// Folders that may hold a chat but never absorb the folders below them.
    loose: &'a dyn Fn(&str) -> bool,
    /// Folders that are never a project at all (scratch workspaces).
    ignored: &'a dyn Fn(&str) -> bool,
    git_root: &'a dyn Fn(&str) -> Option<String>,
}

/// Paths compare without case on Windows and for any `X:/...` path
/// (`C:/Users/robin` and `C:/Users/Robin` are the same folder).
fn fold(s: &str) -> String {
    if cfg!(windows) || s.as_bytes().get(1) == Some(&b':') { s.to_lowercase() } else { s.to_owned() }
}

/// Decides the project list. Keyed by folded path, so two spellings of one
/// folder are one project; the first spelling seen (scan, then T3, then chats) is kept.
fn plan(inp: &Inputs) -> BTreeMap<String, Found> {
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    fn add(found: &mut BTreeMap<String, Found>, path: String, name: Option<String>, by: &'static str, local: bool) {
        let entry = found.entry(fold(&path)).or_insert_with(|| Found {
            name: name.unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_owned()),
            path,
            found_by: vec![],
            local: false,
        });
        entry.local |= local;
        if !entry.found_by.contains(&by) {
            entry.found_by.push(by);
        }
    }

    for path in &inp.scan {
        add(&mut found, path.clone(), None, "scan", true);
    }
    for (path, name) in &inp.t3 {
        add(&mut found, path.clone(), Some(name.clone()), "t3", true);
    }
    let mut known: Vec<String> = found.values().map(|f| f.path.clone()).collect();
    // Shortest first, so a chat in a sub-folder joins its parent's project
    // instead of becoming its own.
    let mut by_len: Vec<&(String, bool)> = inp.cwds.iter().collect();
    by_len.sort_by_key(|(c, _)| c.len());
    for (cwd, local) in by_len {
        if (inp.ignored)(cwd) {
            continue;
        }
        if let Some(o) = owner(&known, cwd) {
            if *local {
                if let Some(f) = found.get_mut(&fold(&o)) {
                    f.local = true;
                }
            }
            continue;
        }
        // A chat outside every known project: use its git root if it has one.
        // Folders from another computer are never looked up on this one.
        let root = if *local { (inp.git_root)(cwd).unwrap_or_else(|| cwd.clone()) } else { cwd.clone() };
        // A drive root, a home folder or a projects folder is never a project:
        // a chat started there stays listed, without one.
        if owner(&known, &root).is_none() && !(inp.loose)(&root) {
            known.push(root.clone());
            add(&mut found, root, None, "chats", *local);
        }
    }
    found
}

/// Drive roots, `/`, home folders, and the configured project roots with their
/// ancestors: a chat started there says nothing about the folders below.
fn is_loose(path: &str, roots: &[String]) -> bool {
    let p = path.to_lowercase();
    let p = p.trim_end_matches('/');
    if p.is_empty() || (p.len() == 2 && p.ends_with(':')) {
        return true;
    }
    let rest = if p.as_bytes().get(1) == Some(&b':') { &p[2..] } else { p };
    for prefix in ["/users/", "/home/"] {
        if let Some(name) = rest.strip_prefix(prefix) {
            if !name.is_empty() && !name.contains('/') {
                return true;
            }
        }
    }
    if matches!(rest, "/users" | "/home") {
        return true;
    }
    roots.iter().any(|r| {
        let r = r.to_lowercase();
        r == p || r.starts_with(&format!("{p}/"))
    })
}

/// Matches `text` against a pattern where `*` stands for any run of characters. Case is ignored.
fn wildcard(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase().replace('\\', "/"), text.to_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for part in parts {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// A bare `X:` means "the current folder on drive X" to Windows; `X:/` is the root.
fn disk_path(path: &str) -> std::path::PathBuf {
    if path.len() == 2 && path.ends_with(':') {
        std::path::PathBuf::from(format!("{path}/"))
    } else {
        std::path::PathBuf::from(path)
    }
}

/// One folder of a project, as stored in `projects.aliases`.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq)]
pub struct Alias {
    pub path: String,
    /// The computer whose chats ran there; null for this one.
    pub machine: Option<String>,
    /// Kept so the folder can be matched by remote again without asking git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

/// `~/x` in organize.toml, as a folder on this computer.
fn expand_home(alias: &str) -> String {
    let home = normalize(&crate::config::home().to_string_lossy());
    match alias.strip_prefix('~') {
        Some("") => home,
        Some(rest) if rest.starts_with('/') => format!("{home}{rest}"),
        _ => alias.to_owned(),
    }
}

/// The slug of a folder: by remote, by the folder or a folder above it, by the folder a
/// `.claude/worktrees` checkout was made from. None when organize.toml does not name it.
fn resolve_up(resolver: &organize::Resolver, path: &str, remote: Option<&str>, loose: &dyn Fn(&str) -> bool) -> Option<String> {
    if let Some(slug) = resolver.resolve(path, remote) {
        return Some(slug.to_owned());
    }
    let mut p = path;
    while let Some(i) = p.rfind('/') {
        p = &p[..i];
        if p.is_empty() || loose(p) {
            break;
        }
        if let Some(slug) = resolver.resolve(p, None) {
            return Some(slug.to_owned());
        }
    }
    None
}

/// Reads organize.toml from the library. A missing file is an empty one; a broken one
/// is reported and treated as empty, so the index still runs.
pub fn load_organize(cfg: &Config) -> (organize::Organize, Option<String>) {
    match organize::load(&organize::file_in(&cfg.library_dir)) {
        Ok(l) => (l.organize, None),
        Err(e) => (organize::Organize::default(), Some(e.to_string())),
    }
}

/// Projects = git repos under your roots + projects T3 Code knows + folders
/// your chats ran in that are not inside any of those + folders organize.toml
/// lists that exist here. Folders that resolve to the same slug (same remote,
/// listed under one project in organize.toml, or the same folder under another
/// user name) are one project, stored once under its main folder.
///
/// `refresh_git` false reuses the git state already in the table (after an edit
/// to organize.toml, which changes grouping but not git).
pub fn rebuild_projects(cfg: &Config, conn: &mut Connection, refresh_git: bool) -> Result<usize> {
    let (org, _) = load_organize(cfg);
    let resolver = org.resolver();
    let scan: Vec<String> = projects::find_repos(cfg).iter().map(|r| normalize(&r.to_string_lossy())).collect();
    let t3: Vec<(String, String)> = {
        let mut stmt = conn.prepare("SELECT path, name FROM known_projects")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.flatten().collect()
    };
    // Per folder and computer: how many chats and when the last one was.
    let cwd_rows: Vec<(String, Option<String>, i64)> = {
        let mut stmt = conn.prepare("SELECT cwd, machine, MAX(COALESCE(updated_at, 0)) FROM sessions WHERE cwd IS NOT NULL GROUP BY cwd, machine")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.flatten().collect()
    };
    let mut cwds: Vec<(String, bool)> = Vec::new();
    for (cwd, machine, _) in &cwd_rows {
        match cwds.iter_mut().find(|(c, _)| c == cwd) {
            Some(e) => e.1 |= machine.is_none(),
            None => cwds.push((cwd.clone(), machine.is_none())),
        }
    }
    let mut roots: Vec<String> = cfg.project_roots.iter().map(|r| normalize(&r.to_string_lossy())).collect();
    roots.push(normalize(&crate::config::home().to_string_lossy()));
    let loose = |p: &str| is_loose(p, &roots);
    // Swarm missions work in folders of the library; those are never projects either.
    let missions = ["swarm", "worktrees"].map(|d| format!("{}/*", normalize(&cfg.library_dir.join(d).to_string_lossy())));
    let ignored = |p: &str| cfg.loose_patterns.iter().chain(&missions).any(|pat| wildcard(pat, p));

    // Folders named in organize.toml that are on this computer count as found.
    let mut scan = scan;
    for entry in org.projects.values() {
        for alias in &entry.paths {
            let path = normalize(&expand_home(alias));
            if !loose(&path) && std::path::Path::new(&disk_path(&path)).is_dir() {
                scan.push(path);
            }
        }
    }
    let found = plan(&Inputs { scan, t3, cwds: cwds.clone(), loose: &loose, ignored: &ignored, git_root: &git_root });
    let found: Vec<&Found> = found.values().collect();
    let paths: Vec<String> = found.iter().map(|f| f.path.clone()).collect();

    // Git state: fresh, or what the table already holds.
    let infos: Vec<projects::GitInfo> = if refresh_git {
        let local: Vec<std::path::PathBuf> = found.iter().filter(|f| f.local).map(|f| disk_path(&f.path)).collect();
        let mut fresh = projects::git_info_many(&local).into_iter();
        found.iter().map(|f| if f.local { fresh.next().unwrap_or_default() } else { Default::default() }).collect()
    } else {
        let mut known: std::collections::HashMap<String, projects::GitInfo> = std::collections::HashMap::new();
        let mut stmt = conn.prepare("SELECT path, branch, dirty, last_commit, last_commit_at, remote, aliases FROM projects")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                projects::GitInfo { branch: r.get(1)?, dirty: r.get(2)?, last_commit: r.get(3)?, last_commit_at: r.get(4)?, remote: r.get(5)? },
                r.get::<_, String>(6)?,
            ))
        })?;
        for (path, info, aliases) in rows.flatten() {
            for a in serde_json::from_str::<Vec<Alias>>(&aliases).unwrap_or_default() {
                known.entry(fold(&a.path)).or_insert_with(|| projects::GitInfo { remote: a.remote, ..Default::default() });
            }
            known.insert(fold(&path), info);
        }
        found.iter().map(|f| known.remove(&fold(&f.path)).unwrap_or_default()).collect()
    };

    // Which computers' chats ran in each folder, and when last.
    let mut activity: Vec<(Option<String>, i64)> = vec![(None, 0); found.len()];
    let mut machines: Vec<Vec<Option<String>>> = vec![Vec::new(); found.len()];
    for (cwd, machine, last) in &cwd_rows {
        if ignored(cwd) {
            continue;
        }
        if let Some(o) = owner(&paths, cwd) {
            let i = paths.iter().position(|p| *p == o).unwrap();
            activity[i].1 = activity[i].1.max(*last);
            if !machines[i].contains(machine) {
                machines[i].push(machine.clone());
            }
        }
    }
    for (i, f) in found.iter().enumerate() {
        activity[i].0 = if f.local { None } else { machines[i].iter().flatten().next().cloned() };
    }

    // Slug of each folder. Folders organize.toml does not name get one from their
    // folder name; the same folder under another user name gets the same one.
    let mut slug_of: Vec<String> = Vec::with_capacity(found.len());
    let mut auto: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut taken: HashSet<String> = org.projects.keys().cloned().collect();
    for (i, f) in found.iter().enumerate() {
        let slug = match resolve_up(&resolver, &f.path, infos[i].remote.as_deref(), &loose) {
            Some(s) => s,
            None => {
                let key = organize::alias_key(&f.path);
                if let Some(s) = auto.get(&key) {
                    s.clone()
                } else {
                    let s = organize::unique_slug(&organize::slugify(&f.name), |c| taken.contains(c));
                    taken.insert(s.clone());
                    auto.insert(key, s.clone());
                    s
                }
            }
        };
        slug_of.push(slug);
    }

    // One row per slug, under its main folder: a git repo found by the scan, then any
    // folder on this computer, then the folder with the latest chat.
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, s) in slug_of.iter().enumerate() {
        groups.entry(s.as_str()).or_default().push(i);
    }
    let mut primary_of: Vec<usize> = (0..found.len()).collect();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM projects", [])?;
    let extra = {
        let mut ins = tx.prepare(
            "INSERT INTO projects (path, name, is_git, branch, dirty, last_commit, last_commit_at, remote, found_by, slug, aliases)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )?;
        for (slug, members) in &groups {
            let rank = |&i: &usize| {
                let f = found[i];
                let git = f.local && disk_path(&f.path).join(".git").exists();
                (git && f.found_by.contains(&"scan"), f.local, git, activity[i].1)
            };
            let main = *members.iter().max_by_key(|i| rank(i)).unwrap();
            for &i in members {
                primary_of[i] = main;
            }
            let f = found[main];
            let is_git = f.local && disk_path(&f.path).join(".git").exists();
            let info = &infos[main];
            let mut by: Vec<&str> = Vec::new();
            for &i in members {
                for b in &found[i].found_by {
                    if !by.contains(b) {
                        by.push(b);
                    }
                }
            }
            let mut aliases: Vec<Alias> = Vec::new();
            for &i in members {
                // The main folder is listed only when it is on another computer.
                if i == main && f.local {
                    continue;
                }
                let ms: Vec<Option<String>> = if found[i].local { vec![None] } else { machines[i].clone() };
                let ms = if ms.is_empty() { vec![activity[i].0.clone()] } else { ms };
                for m in ms {
                    aliases.push(Alias { path: found[i].path.clone(), machine: m, remote: infos[i].remote.clone() });
                }
            }
            ins.execute(params![
                f.path, f.name, is_git, info.branch, info.dirty, info.last_commit, info.last_commit_at, info.remote, by.join(","), slug,
                serde_json::to_string(&aliases)?
            ])?;
        }
        let mut upd = tx.prepare("UPDATE sessions SET project_path = ?1 WHERE cwd = ?2")?;
        for (cwd, _) in &cwds {
            let project = if ignored(cwd) {
                None
            } else {
                owner(&paths, cwd).map(|o| {
                    let i = paths.iter().position(|p| *p == o).unwrap();
                    found[primary_of[i]].path.clone()
                })
            };
            upd.execute(params![project, cwd])?;
        }

        // Projects organize.toml names that no folder matched still get a row, so a chat
        // moved into one by hand has somewhere to go.
        let mut extra = 0;
        let mut ins_named = tx.prepare(
            "INSERT OR IGNORE INTO projects (path, name, is_git, dirty, remote, found_by, slug, aliases) VALUES (?1, ?2, 0, 0, ?3, 'organize', ?4, '[]')",
        )?;
        for (slug, e) in &org.projects {
            if groups.contains_key(slug.as_str()) {
                continue;
            }
            let path = e.paths.first().cloned().unwrap_or_else(|| format!("organize:{slug}"));
            extra += ins_named.execute(params![path, e.name.as_deref().unwrap_or(slug), e.remote, slug])?;
        }

        // Chats you moved by hand win over the folder they ran in; their sub-agent runs go along.
        let mut moved = tx.prepare("UPDATE sessions SET project_path = (SELECT path FROM projects WHERE slug = ?1) WHERE id = ?2 OR parent_id = ?2")?;
        for (chat, slug) in &org.chats {
            moved.execute(params![slug, chat])?;
        }
        extra
    };
    tx.commit()?;
    Ok(groups.len() + extra)
}

/// The deepest project that contains `cwd`.
fn owner(projects: &[String], cwd: &str) -> Option<String> {
    let cwd = fold(cwd);
    projects
        .iter()
        .filter(|p| {
            let p = fold(p.as_str());
            cwd == p || cwd.starts_with(&format!("{p}/"))
        })
        .max_by_key(|p| p.len())
        .cloned()
}

fn git_root(dir: &str) -> Option<String> {
    let start = disk_path(dir);
    let mut p = start.as_path();
    loop {
        if p.join(".git").exists() {
            return Some(normalize(&p.to_string_lossy()));
        }
        p = p.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_picks_deepest() {
        let ps = vec!["/a".to_owned(), "/a/b".to_owned(), "/ab".to_owned()];
        assert_eq!(owner(&ps, "/a/b/c").as_deref(), Some("/a/b"));
        assert_eq!(owner(&ps, "/ab").as_deref(), Some("/ab"));
        assert_eq!(owner(&ps, "/abc"), None);
    }

    #[test]
    fn owner_ignores_case_on_drive_paths() {
        let ps = vec!["C:/Users/Robin/Desktop/app".to_owned()];
        assert_eq!(owner(&ps, "C:/Users/robin/Desktop/app/src").as_deref(), Some("C:/Users/Robin/Desktop/app"));
        assert_eq!(owner(&ps, "c:/users/robin/desktop/app2"), None);
    }

    fn planned(scan: &[&str], t3: &[(&str, &str)], cwds: &[(&str, bool)], roots: &[&str]) -> Vec<(String, String, bool)> {
        let roots: Vec<String> = roots.iter().map(|r| r.to_string()).collect();
        let found = plan(&Inputs {
            scan: scan.iter().map(|s| s.to_string()).collect(),
            t3: t3.iter().map(|(p, n)| (p.to_string(), n.to_string())).collect(),
            cwds: cwds.iter().map(|(c, l)| (c.to_string(), *l)).collect(),
            loose: &|p| is_loose(p, &roots),
            ignored: &|_| false,
            git_root: &|_| None,
        });
        found.into_values().map(|f| (f.path, f.found_by.join(","), f.local)).collect()
    }

    #[test]
    fn drive_roots_and_home_folders_do_not_swallow_projects() {
        let got = planned(
            &[],
            &[],
            &[("D:", false), ("D:/Projects/x", false), ("D:/Projects/x/sub", false), ("C:/Users/a", false), ("C:/Users/a/Desktop/y", false)],
            &[],
        );
        let paths: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(paths, ["C:/Users/a/Desktop/y", "D:/Projects/x"]);
        let all: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        assert_eq!(owner(&all, "D:/Projects/x/sub").as_deref(), Some("D:/Projects/x"));
        // A chat at a drive root or in a home folder has no project.
        assert_eq!(owner(&all, "D:"), None);
        assert_eq!(owner(&all, "C:/Users/a"), None);
    }

    #[test]
    fn loose_folders() {
        let roots = vec!["C:/Users/a/Desktop".to_owned(), "/srv/code/mine".to_owned()];
        for p in ["D:", "d:/", "/", "C:/Users/a", "/Users/z", "/home/z", "C:/Users", "C:/Users/a/Desktop", "/srv/code", "/srv"] {
            assert!(is_loose(p, &roots), "{p}");
        }
        for p in ["D:/Projects", "C:/Users/a/Desktop/y", "/home/z/app", "/srv/code/mine/app", "/srv/other"] {
            assert!(!is_loose(p, &roots), "{p}");
        }
    }

    #[test]
    fn folders_from_another_computer_are_never_looked_up() {
        let asked = std::cell::RefCell::new(Vec::new());
        let found = plan(&Inputs {
            scan: vec![],
            t3: vec![],
            cwds: vec![("E:/work/app".into(), false), ("C:/code/here/src".into(), true)],
            loose: &|_| false,
            ignored: &|_| false,
            git_root: &|p| {
                asked.borrow_mut().push(p.to_owned());
                Some("C:/code/here".into())
            },
        });
        assert_eq!(*asked.borrow(), ["C:/code/here/src"]);
        assert!(!found["e:/work/app"].local);
        assert!(found["c:/code/here"].local);
    }

    #[test]
    fn a_local_chat_makes_an_archived_folder_local() {
        let got = planned(&[], &[], &[("C:/code/app", false), ("C:/code/app/web", true)], &[]);
        assert_eq!(got, [("C:/code/app".to_owned(), "chats".to_owned(), true)]);
    }

    #[test]
    fn spellings_that_differ_only_in_case_are_one_project() {
        let got = planned(
            &["C:/Users/Robin/Desktop/App"],
            &[("c:/users/robin/desktop/app", "My App")],
            &[("C:/users/robin/Desktop/app", true), ("C:/Other/Thing", false), ("c:/other/thing", false)],
            &[],
        );
        assert_eq!(
            got,
            [
                ("C:/Other/Thing".to_owned(), "chats".to_owned(), false),
                ("C:/Users/Robin/Desktop/App".to_owned(), "scan,t3".to_owned(), true),
            ]
        );
    }

    #[test]
    fn drive_letters_are_roots_not_relative_paths() {
        assert_eq!(disk_path("D:"), std::path::PathBuf::from("D:/"));
        assert_eq!(disk_path("D:/x"), std::path::PathBuf::from("D:/x"));
    }

    fn temp_db(name: &str) -> (std::path::PathBuf, Connection) {
        let dir = std::env::temp_dir().join(format!("arqab-index-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = crate::db::open(&dir.join("arqab.sqlite")).unwrap();
        (dir, conn)
    }

    fn chat(id: &str, texts: &[&str]) -> sources::ReadResult {
        sources::ReadResult {
            sessions: vec![sources::Session {
                id: id.into(),
                source: "claude",
                cwd: Some("C:/code/app".into()),
                title: "t".into(),
                started_at: Some(1),
                updated_at: Some(2),
                messages: texts.iter().map(|t| sources::Msg { role: "user".into(), text: t.to_string(), ts: None }).collect(),
                ..Default::default()
            }],
            projects: vec![],
        }
    }

    fn origin(key: &str, machine: Option<&str>) -> sources::Origin {
        sources::Origin { key: key.into(), path: key.into(), mtime: 1, size: 1, machine: machine.map(str::to_owned) }
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn reading_a_file_again_replaces_its_rows() {
        let (dir, mut conn) = temp_db("again");
        store(&mut conn, &origin("a.jsonl", None), &chat("claude:1", &["alpha", "beta"])).unwrap();
        store(&mut conn, &origin("a.jsonl", None), &chat("claude:1", &["gamma"])).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM sessions"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'alpha'"), 0);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'gamma'"), 1);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn archived_copy_and_live_chat_coexist() {
        let (dir, mut conn) = temp_db("coexist");
        store(&mut conn, &origin("live.jsonl", None), &chat("claude:1", &["hello"])).unwrap();
        store(&mut conn, &origin("arch.jsonl", Some("old-pc")), &chat("claude:1", &["hello"])).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM sessions"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM sessions WHERE id = 'claude:1@old-pc' AND machine = 'old-pc'"), 1);
        // The archive file goes away: the live chat stays whole.
        let tx = conn.transaction().unwrap();
        forget_origin(&tx, "arch.jsonl").unwrap();
        tx.commit().unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM sessions WHERE id = 'claude:1' AND machine IS NULL"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'hello'"), 1);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*/scratch-workspaces/*", "C:/Users/a/AppData/Roaming/Claude/Scratch-Workspaces/x/scratch-1"));
        assert!(!wildcard("*/scratch-workspaces/*", "C:/Users/a/scratch-workspaces"));
        assert!(!wildcard("*/scratch-workspaces/*", "C:/Users/a/my-scratch-workspaces/x"));
        assert!(wildcard("C:/tmp*", "c:/tmp/x"));
        assert!(wildcard("*.bak", "a/b.bak"));
        assert!(wildcard("a*b*c", "aXbYc"));
        assert!(!wildcard("a*b*c", "aXcYb"));
        assert!(wildcard("exact", "EXACT"));
        assert!(!wildcard("exact", "exactly"));
    }

    #[test]
    fn scratch_workspaces_are_not_projects() {
        let scratch = "C:/Users/a/AppData/Roaming/Claude/scratch-workspaces/x/scratch-1";
        let found = plan(&Inputs {
            scan: vec![],
            t3: vec![],
            cwds: vec![(scratch.into(), false), ("C:/Users/a/app".into(), false)],
            loose: &|_| false,
            ignored: &|p| wildcard("*/scratch-workspaces/*", p),
            git_root: &|_| None,
        });
        assert_eq!(found.keys().collect::<Vec<_>>(), ["c:/users/a/app"]);
    }

    #[test]
    fn chats_in_scratch_workspaces_get_no_project() {
        let (dir, mut conn) = temp_db("scratch");
        let mut scratch = chat("claude:1", &["hi"]);
        scratch.sessions[0].cwd = Some("C:\\Users\\zz\\AppData\\Roaming\\Claude\\scratch-workspaces\\x\\scratch-1".into());
        store(&mut conn, &origin("a.jsonl", Some("old-pc")), &scratch).unwrap();
        let mut home = chat("claude:2", &["hi"]);
        home.sessions[0].cwd = Some("C:\\Users\\zz".into());
        store(&mut conn, &origin("b.jsonl", Some("old-pc")), &home).unwrap();
        store(&mut conn, &origin("c.jsonl", Some("old-pc")), &chat("claude:3", &["hi"])).unwrap();

        let cfg = Config { project_roots: vec![], library_dir: dir.join("lib"), ..Config::default() };
        assert_eq!(rebuild_projects(&cfg, &mut conn, true).unwrap(), 1);
        let project = |id: &str| -> Option<String> {
            conn.query_row("SELECT project_path FROM sessions WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(project("claude:1@old-pc"), None);
        assert_eq!(project("claude:2@old-pc"), None);
        assert_eq!(project("claude:3@old-pc").as_deref(), Some("C:/code/app"));
        // Nothing here is on this computer, so nothing is marked as a git repo.
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM projects WHERE is_git OR branch IS NOT NULL"), 0);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn folders_of_one_project_are_grouped_under_its_slug() {
        let (dir, mut conn) = temp_db("slugs");
        let lib = dir.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(
            lib.join("organize.toml"),
            "version = 1
[projects.crumbledesk]
paths = [\"~/Desktop/arqab-test-nowhere\", \"~/cd\"]
",
        )
        .unwrap();
        let at = |id: &str, cwd: &str, machine: Option<&str>, key: &str| {
            let mut c = chat(id, &["hi"]);
            c.sessions[0].cwd = Some(cwd.into());
            (origin(key, machine), c)
        };
        for (o, c) in [
            at("claude:1", "C:/Users/robin/Desktop/arqab-test-nowhere", Some("studio-pc"), "a"),
            at("claude:2", "C:/Users/robin/cd/web", Some("studio-pc"), "b"),
            at("claude:3", "C:/Users/old/Desktop/same-app", Some("studio-pc"), "c"),
            at("claude:4", "C:/Users/new/Desktop/same-app", Some("laptop"), "d"),
            at("claude:5", "E:", Some("studio-pc"), "e"),
        ] {
            store(&mut conn, &o, &c).unwrap();
        }
        let cfg = Config { project_roots: vec![], library_dir: lib, ..Config::default() };
        assert_eq!(rebuild_projects(&cfg, &mut conn, true).unwrap(), 2);
        let slugs: Vec<(String, String)> = {
            let mut st = conn.prepare("SELECT slug, aliases FROM projects ORDER BY slug").unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect()
        };
        assert_eq!(slugs[0].0, "crumbledesk");
        assert_eq!(serde_json::from_str::<Vec<Alias>>(&slugs[0].1).unwrap().len(), 2);
        assert_eq!(slugs[1].0, "same-app");
        let main: String = conn.query_row("SELECT path FROM projects WHERE slug = 'crumbledesk'", [], |r| r.get(0)).unwrap();
        let of = |id: &str| -> Option<String> { conn.query_row("SELECT project_path FROM sessions WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
        assert_eq!(of("claude:1@studio-pc").as_deref(), Some(main.as_str()));
        assert_eq!(of("claude:2@studio-pc").as_deref(), Some(main.as_str()));
        assert_eq!(of("claude:3@studio-pc"), of("claude:4@laptop"));
        assert_eq!(of("claude:5@studio-pc"), None);
        // Grouping again from the table alone gives the same answer.
        assert_eq!(rebuild_projects(&cfg, &mut conn, false).unwrap(), 2);
        let again: Option<String> = conn.query_row("SELECT project_path FROM sessions WHERE id = 'claude:2@studio-pc'", [], |r| r.get(0)).unwrap();
        assert_eq!(again.as_deref(), Some(main.as_str()));
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_chat_moved_by_hand_goes_where_you_put_it() {
        let (dir, mut conn) = temp_db("moved");
        let lib = dir.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(
            lib.join("organize.toml"),
            "version = 1\n[projects.broom]\nname = \"Broom\"\n[projects.gribbleplum]\npaths = [\"~/gribble-nowhere-x\"]\n\
             [chats]\n\"claude:2@studio-pc\" = \"broom\"\n",
        )
        .unwrap();
        let mut result = chat("claude:1", &["gribbleplum work"]);
        result.sessions[0].cwd = Some("C:/Users/old/gribble-nowhere-x".into());
        let mut broom = chat("claude:2", &["broom work, same folder"]).sessions.remove(0);
        broom.cwd = Some("C:/Users/old/gribble-nowhere-x".into());
        let mut sub = chat("claude:2/agent-a", &["sub"]).sessions.remove(0);
        sub.cwd = broom.cwd.clone();
        sub.parent = Some("claude:2".into());
        sub.kind = "subagent";
        result.sessions.extend([broom, sub]);
        store(&mut conn, &origin("a", Some("studio-pc")), &result).unwrap();
        let cfg = Config { project_roots: vec![], library_dir: lib, ..Config::default() };
        assert_eq!(rebuild_projects(&cfg, &mut conn, true).unwrap(), 2);
        let slug_of = |id: &str| -> Option<String> {
            conn.query_row("SELECT p.slug FROM sessions s JOIN projects p ON p.path = s.project_path WHERE s.id = ?1", [id], |r| r.get(0)).ok()
        };
        assert_eq!(slug_of("claude:1@studio-pc").as_deref(), Some("gribbleplum"));
        assert_eq!(slug_of("claude:2@studio-pc").as_deref(), Some("broom"));
        assert_eq!(slug_of("claude:2/agent-a@studio-pc").as_deref(), Some("broom"));
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn search_rows_follow_their_messages() {
        let (dir, mut conn) = temp_db("rowid");
        store(&mut conn, &origin("a.jsonl", None), &chat("claude:1", &["alpha", "beta"])).unwrap();
        store(&mut conn, &origin("b.jsonl", None), &chat("claude:2", &["gamma"])).unwrap();
        store(&mut conn, &origin("a.jsonl", None), &chat("claude:1", &["delta", "alpha", "beta"])).unwrap();
        let linked = "SELECT COUNT(*) FROM messages m JOIN messages_fts f ON f.rowid = m.rowid
                      WHERE f.session_id = m.session_id AND f.idx = m.idx AND f.text = m.text";
        assert_eq!(count(&conn, linked), 4);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts"), 4);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_chat_in_two_files_keeps_one_set_of_messages() {
        let (dir, mut conn) = temp_db("twofiles");
        store(&mut conn, &origin("a.jsonl", None), &chat("claude:1", &["alpha", "beta", "gamma"])).unwrap();
        store(&mut conn, &origin("b.jsonl", None), &chat("claude:1", &["alpha", "delta"])).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM sessions"), 1);
        assert_eq!(count(&conn, "SELECT message_count FROM sessions"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'gamma'"), 0);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sub_agent_points_at_its_parent_on_the_same_computer() {
        let (dir, mut conn) = temp_db("parent");
        let mut result = chat("claude:1", &["main"]);
        let mut sub = chat("claude:1/agent-a", &["sub one", "sub two"]).sessions.remove(0);
        sub.parent = Some("claude:1".into());
        sub.kind = "subagent";
        sub.agent = Some("web-fetch".into());
        result.sessions.push(sub);
        store(&mut conn, &origin("a.jsonl", Some("old-pc")), &result).unwrap();
        let row: (String, String, String) = conn
            .query_row("SELECT parent_id, kind, agent FROM sessions WHERE id = 'claude:1/agent-a@old-pc'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(row, ("claude:1@old-pc".to_owned(), "subagent".to_owned(), "web-fetch".to_owned()));
        // The parent is an ordinary chat and keeps its own count.
        assert_eq!(count(&conn, "SELECT message_count FROM sessions WHERE id = 'claude:1@old-pc' AND kind = 'chat' AND parent_id IS NULL"), 1);
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }
}
