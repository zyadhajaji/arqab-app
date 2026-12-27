//! `organize.toml` in the library folder: your areas, and each project's area, status and other folders.
//!
//! This file is the only place those decisions are stored. Everything here works on
//! plain values and paths; the web app and the index call into it.

// Nothing calls this module until the API and the index are wired to it.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE_NAME: &str = "organize.toml";
const HEADER: &str = "# Written by Arqab. Comments added by hand are not kept; the previous version is in organize.toml.bak.\n";

// ---------------------------------------------------------------- types

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Organize {
    #[serde(default = "one")]
    pub version: u32,
    /// Order in the file is the display order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
    /// Key = project slug.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectEntry>,
    /// Chats you moved by hand: chat id (as Arqab shows it, e.g. `claude:<id>@studio-pc`)
    /// to project slug. Wins over the folder the chat ran in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub chats: BTreeMap<String, String>,
}

fn one() -> u32 {
    1
}

impl Default for Organize {
    fn default() -> Self {
        Organize { version: 1, categories: Vec::new(), projects: BTreeMap::new(), chats: BTreeMap::new() }
    }
}

/// An area. A top-level one may have children; a child may not.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Category {
    /// Slug; never shown. May be left out in input to `set_categories`, which makes one from the name.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Category>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProjectEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `"<id>"` or `"<id>/<child id>"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// Host and path only, e.g. `github.com/me/app`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// Folders that are this project, on any computer. `~/...` under a home folder, absolute otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Now,
    Next,
    Parked,
    Done,
}

impl Status {
    pub const ALL: [Status; 4] = [Status::Now, Status::Next, Status::Parked, Status::Done];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Now => "now",
            Status::Next => "next",
            Status::Parked => "parked",
            Status::Done => "done",
        }
    }

    pub fn parse(s: &str) -> Option<Status> {
        Status::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

#[derive(Debug)]
pub enum Error {
    /// The request or the value is wrong (bad slug, unknown area, tree too deep).
    Invalid(String),
    /// No such project or area.
    NotFound(String),
    /// The slug, folder or remote already belongs to something else.
    Conflict(String),
    /// The file on disk cannot be read as an organize file. It is left untouched.
    Unparsable(String),
    /// The file on disk is not the one that was loaded. It is left untouched.
    Changed,
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(m) | Error::NotFound(m) | Error::Conflict(m) => f.write_str(m),
            Error::Unparsable(m) => write!(f, "organize.toml cannot be read, so it was not changed: {m}"),
            Error::Changed => f.write_str("organize.toml changed on disk since it was read, so it was not changed; reload and try again"),
            Error::Io(e) => write!(f, "organize.toml: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------- slugs

/// `^[a-z0-9][a-z0-9-]{0,63}$`. Also the guard that keeps a slug from being a path.
pub fn valid_slug(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=64).contains(&b.len())
        && b[0] != b'-'
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// Makes a slug from a name: lower-case letters and digits, everything else one `-`. May be empty.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() == 64 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// `base`, or `base-2`, `base-3`, ... : the first that `taken` does not hold.
pub fn unique_slug(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = if base.is_empty() { "project" } else { base };
    if !taken(base) {
        return base.to_owned();
    }
    for n in 2u32.. {
        let suffix = format!("-{n}");
        let keep = base.len().min(64 - suffix.len());
        let candidate = format!("{}{suffix}", base[..keep].trim_end_matches('-'));
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

fn check_slug(what: &str, s: &str) -> Result<()> {
    if valid_slug(s) {
        Ok(())
    } else {
        Err(Error::Invalid(format!("{what} \"{s}\" must be lower-case letters, digits and dashes, at most 64 characters")))
    }
}

// ---------------------------------------------------------------- paths and remotes

/// How a folder is written in the file: forward slashes, no trailing slash, and a
/// home folder (`C:/Users/<name>`, `/Users/<name>`, `/home/<name>`) written as `~`.
/// Spelling is kept as given.
pub fn to_alias(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    if let Some(rest) = p.strip_prefix("//?/") {
        p = rest.to_owned();
    }
    while p.len() > 1 && p.ends_with('/') {
        p.pop();
    }
    match strip_home(&p) {
        Some("") => "~".to_owned(),
        Some(rest) => format!("~/{rest}"),
        None => p,
    }
}

/// The form two folders are compared in: `to_alias`, lower-cased. Never shown.
/// `C:\Users\Robin\Desktop\X`, `C:/Users/robin/Desktop/X/` and `/Users/z/Desktop/X` all give `~/desktop/x`.
pub fn alias_key(path: &str) -> String {
    to_alias(path).to_lowercase()
}

/// The part after the home folder, when `p` (forward slashes, no trailing slash) is inside one.
fn strip_home(p: &str) -> Option<&str> {
    let b = p.as_bytes();
    let after = if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/' {
        strip_prefix_ci(&p[3..], "users/")?
    } else if let Some(r) = p.strip_prefix('/') {
        strip_prefix_ci(r, "users/").or_else(|| strip_prefix_ci(r, "home/"))?
    } else {
        return None;
    };
    match after.find('/') {
        Some(0) => None,
        Some(i) => Some(&after[i + 1..]),
        None if after.is_empty() => None,
        None => Some(""),
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// The form two remotes are compared in: no scheme, no credentials, no `.git`, lower-case.
pub fn remote_key(remote: &str) -> String {
    let r = crate::projects::clean_remote(remote);
    let r = match r.find("://") {
        Some(i) => &r[i + 3..],
        None => r.as_str(),
    };
    let r = r.trim_end_matches('/');
    let r = r.strip_suffix(".git").unwrap_or(r);
    r.trim_end_matches('/').to_lowercase()
}

/// For a folder inside `<project>/.claude/worktrees/<name>`, the key of `<project>`.
fn worktree_parent(key: &str) -> Option<&str> {
    const MARK: &str = "/.claude/worktrees/";
    let i = key.find(MARK)?;
    (key.len() > i + MARK.len() && i > 0).then(|| &key[..i])
}

// ---------------------------------------------------------------- resolving

/// Lookup tables from remote and folder to slug, built once from an `Organize`.
/// Build it again after the organize value changes.
#[derive(Debug, Default)]
pub struct Resolver {
    remotes: HashMap<String, String>,
    paths: HashMap<String, String>,
}

impl Resolver {
    pub fn new(org: &Organize) -> Resolver {
        let mut r = Resolver::default();
        for (slug, p) in &org.projects {
            if let Some(remote) = p.remote.as_deref().map(remote_key).filter(|k| !k.is_empty()) {
                r.remotes.entry(remote).or_insert_with(|| slug.clone());
            }
            for path in &p.paths {
                r.paths.entry(alias_key(path)).or_insert_with(|| slug.clone());
            }
        }
        r
    }

    /// The project a folder belongs to: by remote first, then by folder, then, for a
    /// worktree under `.claude/worktrees/`, by the folder it was made from.
    pub fn resolve(&self, path: &str, remote: Option<&str>) -> Option<&str> {
        if let Some(remote) = remote {
            if let Some(slug) = self.remotes.get(&remote_key(remote)) {
                return Some(slug);
            }
        }
        let key = alias_key(path);
        if let Some(slug) = self.paths.get(&key) {
            return Some(slug);
        }
        worktree_parent(&key).and_then(|parent| self.paths.get(parent)).map(String::as_str)
    }
}

// ---------------------------------------------------------------- the category tree

fn find_category<'a>(cats: &'a [Category], path: &str) -> Option<&'a Category> {
    let (top, child) = match path.split_once('/') {
        Some((t, c)) => (t, Some(c)),
        None => (path, None),
    };
    let top = cats.iter().find(|c| c.id == top)?;
    match child {
        None => Some(top),
        Some(child) => top.children.iter().find(|c| c.id == child),
    }
}

/// At most two levels, every id a slug, no id twice among its siblings, every name filled in.
pub fn validate_categories(cats: &[Category]) -> std::result::Result<(), String> {
    let check = |c: &Category, siblings: &[Category], i: usize| -> std::result::Result<(), String> {
        if !valid_slug(&c.id) {
            return Err(format!("area id \"{}\" must be lower-case letters, digits and dashes, at most 64 characters", c.id));
        }
        if c.name.trim().is_empty() {
            return Err(format!("area \"{}\" needs a name", c.id));
        }
        if siblings[..i].iter().any(|o| o.id == c.id) {
            return Err(format!("area id \"{}\" is used twice", c.id));
        }
        Ok(())
    };
    for (i, top) in cats.iter().enumerate() {
        check(top, cats, i)?;
        for (j, child) in top.children.iter().enumerate() {
            check(child, &top.children, j)?;
            if !child.children.is_empty() {
                return Err(format!("area \"{}/{}\" has areas inside it; only two levels are allowed", top.id, child.id));
            }
        }
    }
    Ok(())
}

fn fill_ids(cats: &mut [Category]) {
    for i in 0..cats.len() {
        if cats[i].id.is_empty() {
            let base = slugify(&cats[i].name);
            let id = unique_slug(if base.is_empty() { "area" } else { &base }, |s| cats.iter().any(|c| c.id == s));
            cats[i].id = id;
        }
        fill_ids(&mut cats[i].children);
    }
}

// ---------------------------------------------------------------- Organize

impl Organize {
    pub fn parse(text: &str) -> Result<Organize> {
        let org: Organize = toml::from_str(text).map_err(|e| Error::Unparsable(e.to_string()))?;
        org.validate().map_err(Error::Unparsable)?;
        Ok(org)
    }

    pub fn to_toml(&self) -> Result<String> {
        let body = toml::to_string(self).map_err(|e| Error::Invalid(e.to_string()))?;
        Ok(format!("{HEADER}{body}"))
    }

    /// Everything a file must satisfy. The first problem found is returned as a sentence.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.version != 1 {
            return Err(format!("version {} is not supported (this Arqab reads version 1)", self.version));
        }
        validate_categories(&self.categories)?;
        let mut remotes: HashMap<String, &str> = HashMap::new();
        let mut paths: HashMap<String, &str> = HashMap::new();
        for (slug, p) in &self.projects {
            if !valid_slug(slug) {
                return Err(format!("project slug \"{slug}\" must be lower-case letters, digits and dashes, at most 64 characters"));
            }
            if let Some(cat) = &p.category {
                if find_category(&self.categories, cat).is_none() {
                    return Err(format!("project \"{slug}\" is in area \"{cat}\", which does not exist"));
                }
            }
            if let Some(remote) = &p.remote {
                let key = remote_key(remote);
                if key.is_empty() {
                    return Err(format!("project \"{slug}\" has an empty remote"));
                }
                if let Some(other) = remotes.insert(key, slug) {
                    return Err(format!("projects \"{other}\" and \"{slug}\" have the same remote {remote}"));
                }
            }
            for path in &p.paths {
                let key = alias_key(path);
                if key.is_empty() {
                    return Err(format!("project \"{slug}\" has an empty folder in paths"));
                }
                match paths.insert(key, slug) {
                    Some(other) if other != slug => {
                        return Err(format!("projects \"{other}\" and \"{slug}\" both list the folder {path}"));
                    }
                    _ => {}
                }
            }
        }
        for (chat, slug) in &self.chats {
            if !valid_slug(slug) {
                return Err(format!("chat \"{chat}\" is moved to \"{slug}\", which is not a project slug"));
            }
        }
        Ok(())
    }

    pub fn has_category(&self, path: &str) -> bool {
        find_category(&self.categories, path).is_some()
    }

    pub fn category_name(&self, path: &str) -> Option<&str> {
        find_category(&self.categories, path).map(|c| c.name.as_str())
    }

    pub fn resolver(&self) -> Resolver {
        Resolver::new(self)
    }

    /// One lookup. For many, build `resolver()` once and ask it.
    pub fn resolve(&self, path: &str, remote: Option<&str>) -> Option<String> {
        self.resolver().resolve(path, remote).map(str::to_owned)
    }

    /// Slugs with no area, in order.
    pub fn uncategorized(&self) -> Vec<String> {
        self.projects.iter().filter(|(_, p)| p.category.is_none()).map(|(s, _)| s.clone()).collect()
    }

    /// How many projects sit in this area, counting its children.
    pub fn count_in(&self, category: &str) -> usize {
        self.projects
            .values()
            .filter_map(|p| p.category.as_deref())
            .filter(|c| *c == category || c.strip_prefix(category).is_some_and(|rest| rest.starts_with('/')))
            .count()
    }

    pub fn count_status(&self, status: Status) -> usize {
        self.projects.values().filter(|p| p.status == Some(status)).count()
    }

    fn existing(&mut self, slug: &str) -> Result<&mut ProjectEntry> {
        self.projects.get_mut(slug).ok_or_else(|| Error::NotFound(format!("there is no project \"{slug}\" in organize.toml")))
    }

    /// The entry for a slug, made on first use.
    pub fn entry(&mut self, slug: &str) -> Result<&mut ProjectEntry> {
        check_slug("project slug", slug)?;
        Ok(self.projects.entry(slug.to_owned()).or_default())
    }

    pub fn set_category(&mut self, slug: &str, category: Option<&str>) -> Result<()> {
        if let Some(cat) = category {
            if !self.has_category(cat) {
                return Err(Error::Invalid(format!("there is no area \"{cat}\"")));
            }
        }
        self.entry(slug)?.category = category.map(str::to_owned);
        Ok(())
    }

    pub fn set_status(&mut self, slug: &str, status: Option<Status>) -> Result<()> {
        self.entry(slug)?.status = status;
        Ok(())
    }

    pub fn set_name(&mut self, slug: &str, name: Option<&str>) -> Result<()> {
        self.entry(slug)?.name = name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        Ok(())
    }

    pub fn set_pinned(&mut self, slug: &str, pinned: bool) -> Result<()> {
        self.entry(slug)?.pinned = pinned;
        Ok(())
    }

    pub fn set_hidden(&mut self, slug: &str, hidden: bool) -> Result<()> {
        self.entry(slug)?.hidden = hidden;
        Ok(())
    }

    pub fn set_remote(&mut self, slug: &str, remote: Option<&str>) -> Result<()> {
        let key = remote.map(remote_key).filter(|k| !k.is_empty());
        if let Some(key) = &key {
            if let Some((other, _)) = self.projects.iter().find(|(s, p)| *s != slug && p.remote.as_deref().map(remote_key).as_ref() == Some(key)) {
                return Err(Error::Conflict(format!("project \"{other}\" already has the remote {key}")));
            }
        }
        self.entry(slug)?.remote = key;
        Ok(())
    }

    /// Adds a folder to a project. Returns false when the project already had it.
    pub fn add_path(&mut self, slug: &str, path: &str) -> Result<bool> {
        let alias = to_alias(path);
        let key = alias.to_lowercase();
        if key.is_empty() {
            return Err(Error::Invalid("the folder is empty".into()));
        }
        for (other, p) in &self.projects {
            if p.paths.iter().any(|x| alias_key(x) == key) {
                return if other == slug { Ok(false) } else { Err(Error::Conflict(format!("the folder {alias} already belongs to project \"{other}\""))) };
            }
        }
        self.entry(slug)?.paths.push(alias);
        Ok(true)
    }

    /// Takes a folder off a project. Returns false when the project did not have it.
    pub fn remove_path(&mut self, slug: &str, path: &str) -> Result<bool> {
        let key = alias_key(path);
        let entry = self.existing(slug)?;
        let before = entry.paths.len();
        entry.paths.retain(|x| alias_key(x) != key);
        Ok(entry.paths.len() != before)
    }

    /// Gives a project a new slug. The brief file is moved separately, with `rename_brief`.
    pub fn rename(&mut self, old: &str, new: &str) -> Result<()> {
        check_slug("project slug", new)?;
        if old == new {
            return self.existing(old).map(|_| ());
        }
        if self.projects.contains_key(new) {
            return Err(Error::Conflict(format!("there already is a project \"{new}\"")));
        }
        let entry = self.projects.remove(old).ok_or_else(|| Error::NotFound(format!("there is no project \"{old}\" in organize.toml")))?;
        self.projects.insert(new.to_owned(), entry);
        self.chats.values_mut().filter(|s| *s == old).for_each(|s| *s = new.to_owned());
        Ok(())
    }

    /// Folds `from` into `into`: its folders move over, and its remote, area, status and
    /// name fill whatever `into` has not set. `from` is removed.
    pub fn merge(&mut self, from: &str, into: &str) -> Result<()> {
        if from == into {
            return Err(Error::Invalid("a project cannot be merged into itself".into()));
        }
        check_slug("project slug", into)?;
        let src = self.projects.remove(from).ok_or_else(|| Error::NotFound(format!("there is no project \"{from}\" in organize.toml")))?;
        let dst = self.projects.entry(into.to_owned()).or_default();
        for path in src.paths {
            let key = alias_key(&path);
            if !dst.paths.iter().any(|x| alias_key(x) == key) {
                dst.paths.push(path);
            }
        }
        dst.remote = dst.remote.take().or(src.remote);
        dst.category = dst.category.take().or(src.category);
        dst.status = dst.status.or(src.status);
        dst.name = dst.name.take().or(src.name);
        dst.pinned |= src.pinned;
        self.chats.values_mut().filter(|s| *s == from).for_each(|s| *s = into.to_owned());
        Ok(())
    }

    /// Puts one chat in a project, whatever folder it ran in; `None` lets its folder decide again.
    pub fn move_chat(&mut self, chat: &str, slug: Option<&str>) -> Result<()> {
        if chat.trim().is_empty() {
            return Err(Error::Invalid("the chat id is empty".into()));
        }
        match slug {
            Some(slug) => {
                check_slug("project slug", slug)?;
                self.chats.insert(chat.to_owned(), slug.to_owned());
            }
            None => {
                self.chats.remove(chat);
            }
        }
        Ok(())
    }

    /// Drops a project's entry (its decisions), e.g. after its last one was undone.
    pub fn remove_project(&mut self, slug: &str) -> bool {
        self.projects.remove(slug).is_some()
    }

    /// Replaces the whole tree. An area without an id gets one from its name. Projects in an
    /// area that is gone lose their area, unless it was a child that now sits under exactly one
    /// other parent, in which case they follow it. Returns the slugs that lost their area.
    pub fn set_categories(&mut self, mut categories: Vec<Category>) -> Result<Vec<String>> {
        fill_ids(&mut categories);
        validate_categories(&categories).map_err(Error::Invalid)?;
        self.categories = categories;
        let mut cleared = Vec::new();
        for (slug, p) in &mut self.projects {
            let Some(cat) = p.category.as_deref() else { continue };
            if find_category(&self.categories, cat).is_some() {
                continue;
            }
            let moved = cat.split_once('/').and_then(|(_, child)| {
                let mut homes = self.categories.iter().filter(|top| top.children.iter().any(|c| c.id == child));
                match (homes.next(), homes.next()) {
                    (Some(top), None) => Some(format!("{}/{child}", top.id)),
                    _ => None,
                }
            });
            if moved.is_none() {
                cleared.push(slug.clone());
            }
            p.category = moved;
        }
        Ok(cleared)
    }

    /// Removes an area (`"id"`, with its children, or `"id/child"`). Returns the slugs that lost their area.
    pub fn remove_category(&mut self, path: &str) -> Result<Vec<String>> {
        if !self.has_category(path) {
            return Err(Error::NotFound(format!("there is no area \"{path}\"")));
        }
        match path.split_once('/') {
            None => self.categories.retain(|c| c.id != path),
            Some((top, child)) => {
                if let Some(top) = self.categories.iter_mut().find(|c| c.id == top) {
                    top.children.retain(|c| c.id != child);
                }
            }
        }
        let mut cleared = Vec::new();
        for (slug, p) in &mut self.projects {
            let gone = p.category.as_deref().is_some_and(|c| c == path || (c.starts_with(path) && c[path.len()..].starts_with('/')));
            if gone {
                p.category = None;
                cleared.push(slug.clone());
            }
        }
        Ok(cleared)
    }
}

// ---------------------------------------------------------------- the file

/// What the file looked like when it was read or written. `Stamp::default()` means "no file".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stamp {
    mtime: Option<SystemTime>,
    len: u64,
    hash: u64,
}

impl Stamp {
    fn of(bytes: &[u8], mtime: Option<SystemTime>) -> Stamp {
        Stamp { mtime, len: bytes.len() as u64, hash: fnv1a(bytes) }
    }

    pub fn exists(&self) -> bool {
        self.mtime.is_some()
    }

    /// Seconds since 1970, for the API.
    pub fn mtime_secs(&self) -> Option<i64> {
        self.mtime.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
    }

    /// Cheap check (one stat, no read) for "reload before answering?".
    pub fn is_current(&self, path: &Path) -> bool {
        match std::fs::metadata(path) {
            Ok(m) => self.mtime.is_some() && m.modified().ok() == self.mtime && m.len() == self.len,
            Err(_) => self.mtime.is_none(),
        }
    }

    fn same_content(&self, bytes: &[u8]) -> bool {
        self.mtime.is_some() && self.len == bytes.len() as u64 && self.hash == fnv1a(bytes)
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

#[derive(Debug, Clone)]
pub struct Loaded {
    pub organize: Organize,
    pub stamp: Stamp,
}

pub fn file_in(library_dir: &Path) -> PathBuf {
    library_dir.join(FILE_NAME)
}

fn read_existing(path: &Path) -> Result<Option<(Vec<u8>, Option<SystemTime>)>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok().or(Some(UNIX_EPOCH));
            Ok(Some((bytes, mtime)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Io(e)),
    }
}

/// Reads the file. No file is an empty `Organize`. A file that does not parse or
/// breaks a rule is `Error::Unparsable`; keep serving the last good copy.
pub fn load(path: &Path) -> Result<Loaded> {
    let Some((bytes, mtime)) = read_existing(path)? else {
        return Ok(Loaded { organize: Organize::default(), stamp: Stamp::default() });
    };
    let text = std::str::from_utf8(&bytes).map_err(|e| Error::Unparsable(e.to_string()))?;
    Ok(Loaded { organize: Organize::parse(text)?, stamp: Stamp::of(&bytes, mtime) })
}

/// Writes the file: `organize.toml.tmp`, previous version copied to `organize.toml.bak`, then a rename.
/// `stamp` is what `load` (or the last `save`) returned. Nothing is written when the value is
/// invalid, or when the file on disk is no longer that one: `Unparsable` if it cannot be read
/// as an organize file, `Changed` otherwise.
pub fn save(path: &Path, org: &Organize, stamp: &Stamp) -> Result<Stamp> {
    org.validate().map_err(Error::Invalid)?;
    let current = read_existing(path)?;
    match &current {
        None if !stamp.exists() => {}
        Some((bytes, _)) if stamp.same_content(bytes) => {}
        Some((bytes, _)) => {
            let text = std::str::from_utf8(bytes).map_err(|e| Error::Unparsable(e.to_string()))?;
            Organize::parse(text)?;
            return Err(Error::Changed);
        }
        None => return Err(Error::Changed),
    }

    let text = org.to_toml()?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = sibling(path, "tmp");
    let written = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        if !cfg!(test) {
            f.sync_all()?; // no test can see it, and a busy disk takes a second for each
        }
        drop(f);
        if current.is_some() {
            std::fs::copy(path, sibling(path, "bak"))?;
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(Error::Io(e));
    }
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok().or(Some(UNIX_EPOCH));
    Ok(Stamp::of(text.as_bytes(), mtime))
}

/// `organize.toml` -> `organize.toml.<ext>`.
fn sibling(path: &Path, ext: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(ext);
    path.with_file_name(name)
}

/// Moves `briefs/<old>.md` to `briefs/<new>.md` when a project gets a new slug.
/// Returns false when there was no brief. Refuses to replace an existing brief.
pub fn rename_brief(library_dir: &Path, old: &str, new: &str) -> Result<bool> {
    check_slug("project slug", old)?;
    check_slug("project slug", new)?;
    let briefs = library_dir.join("briefs");
    let (from, to) = (briefs.join(format!("{old}.md")), briefs.join(format!("{new}.md")));
    if old == new || !from.is_file() {
        return Ok(false);
    }
    if to.exists() {
        return Err(Error::Conflict(format!("there already is a brief for \"{new}\"")));
    }
    std::fs::rename(from, to)?;
    Ok(true)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("arqab-organize-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn file(&self) -> PathBuf {
            file_in(&self.0)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cat(id: &str, name: &str, children: &[(&str, &str)]) -> Category {
        Category { id: id.into(), name: name.into(), children: children.iter().map(|(i, n)| cat(i, n, &[])).collect() }
    }

    fn sample() -> Organize {
        let mut org = Organize::default();
        org.categories = vec![cat("products", "Products", &[("saas", "SaaS"), ("bakery", "Bakery")]), cat("clients", "Client work", &[])];
        org.set_category("invoice-elf", Some("products/saas")).unwrap();
        org.set_status("invoice-elf", Some(Status::Now)).unwrap();
        org.set_remote("invoice-elf", Some("git@github.com:Me/Invoice-Elf.git")).unwrap();
        org.add_path("invoice-elf", r"C:\Users\Robin\invoice-elf").unwrap();
        org.add_path("invoice-elf", "D:/Projects/invoice-elf").unwrap();
        org.set_category("plover", Some("clients")).unwrap();
        org.add_path("plover", "~/Documents/GitHub/p").unwrap();
        org.set_category("tandemoose", Some("products/bakery")).unwrap();
        org.set_pinned("tandemoose", true).unwrap();
        org
    }

    #[test]
    fn alias_key_table() {
        let table = [
            (r"C:\Users\Robin\Desktop\X", "~/desktop/x"),
            ("C:/Users/robin/Desktop/X/", "~/desktop/x"),
            ("/Users/z/Desktop/X", "~/desktop/x"),
            ("/home/z/Desktop/X", "~/desktop/x"),
            ("~/Desktop/X", "~/desktop/x"),
            (r"~\Desktop\X\", "~/desktop/x"),
            ("D:/Projects/X", "d:/projects/x"),
            (r"D:\Projects\X\", "d:/projects/x"),
            (r"\\?\C:\Users\Robin\Desktop\X", "~/desktop/x"),
            (r"C:\Users\Robin", "~"),
            (r"C:\Users\Robin\", "~"),
            ("/Users/z", "~"),
            // Not a home folder: nothing after "Users", or not at the root of the drive.
            ("C:/Users", "c:/users"),
            ("D:/Backup/Users/z/Desktop/X", "d:/backup/users/z/desktop/x"),
            ("/var/home/z/x", "/var/home/z/x"),
            ("/", "/"),
        ];
        for (input, want) in table {
            assert_eq!(alias_key(input), want, "alias_key({input:?})");
        }
        // The written form keeps the spelling; only the comparison folds case.
        assert_eq!(to_alias(r"C:\Users\Robin\Desktop\SNAILWICK-Shop\"), "~/Desktop/SNAILWICK-Shop");
        assert_eq!(to_alias(r"D:\Projects\Old shelf\lanternleaf"), "D:/Projects/Old shelf/lanternleaf");
    }

    #[test]
    fn slug_rules() {
        for ok in ["a", "0", "invoice-elf", "a-", "x--y", &"a".repeat(64)] {
            assert!(valid_slug(ok), "{ok}");
        }
        for bad in ["", "-a", "A", "a_b", "a b", "a/b", r"a\b", "..", "a.b", "é", &"a".repeat(65)] {
            assert!(!valid_slug(bad), "{bad}");
        }
        assert_eq!(slugify("  Invoice Elf / Bill Desk "), "invoice-elf-bill-desk");
        assert_eq!(slugify("R&D / experiments"), "r-d-experiments");
        assert_eq!(slugify("///"), "");
        assert!(valid_slug(&slugify(&"Long Name ".repeat(20))));
        assert_eq!(unique_slug("app", |s| s == "app" || s == "app-2"), "app-3");
        assert!(valid_slug(&unique_slug(&"a".repeat(64), |s| s.len() == 64 && !s.contains('-'))));
    }

    #[test]
    fn remote_keys() {
        for r in ["git@github.com:Me/App.git", "https://me:tok@github.com/me/app.git", "https://github.com/me/app/", "github.com/me/app", "ssh://git@GitHub.com/me/app.git"] {
            assert_eq!(remote_key(r), "github.com/me/app", "{r}");
        }
    }

    #[test]
    fn round_trip_save_load() {
        let dir = TempDir::new();
        let path = dir.file();
        let org = sample();

        let empty = load(&path).unwrap();
        assert_eq!(empty.organize, Organize::default());
        assert!(!empty.stamp.exists());
        assert!(empty.stamp.is_current(&path));

        let stamp = save(&path, &org, &empty.stamp).unwrap();
        assert!(stamp.is_current(&path));
        assert!(!sibling(&path, "bak").exists(), "nothing to back up on the first write");
        assert!(!sibling(&path, "tmp").exists());

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Written by Arqab."));
        assert!(text.contains("[[categories.children]]"));
        assert!(text.contains("[projects.invoice-elf]"));
        assert!(text.contains(r#"paths = ["~/invoice-elf", "D:/Projects/invoice-elf"]"#), "{text}");
        assert!(text.contains(r#"remote = "github.com/me/invoice-elf""#));
        assert!(!text.contains("hidden"), "defaults are not written");

        let back = load(&path).unwrap();
        assert_eq!(back.organize, org);
        assert_eq!(back.stamp, stamp);

        // A second write keeps the first version as .bak.
        let mut next = back.organize.clone();
        next.set_status("plover", Some(Status::Parked)).unwrap();
        let stamp2 = save(&path, &next, &back.stamp).unwrap();
        assert_eq!(std::fs::read_to_string(sibling(&path, "bak")).unwrap(), text);
        assert_eq!(load(&path).unwrap().organize, next);
        assert!(stamp2.is_current(&path));
        assert!(!sibling(&path, "tmp").exists());
        assert!(stamp2.mtime_secs().unwrap() > 1_700_000_000);
    }

    #[test]
    fn reads_the_documented_file() {
        let text = r#"
version = 1

[[categories]]                 # order in file = display order
id = "products"
name = "Products"
  [[categories.children]]
  id = "saas"
  name = "SaaS"

[[categories]]
id = "clients"
name = "Client work"

[projects.invoice-elf]
name = "Invoice Elf"
category = "products/saas"
status = "now"
remote = "github.com/me/invoice-elf"
paths = ["~/invoice-elf", "D:/Projects/invoice-elf"]
pinned = false
hidden = false
"#;
        let org = Organize::parse(text).unwrap();
        assert_eq!(org.categories.len(), 2);
        assert_eq!(org.category_name("products/saas"), Some("SaaS"));
        let p = &org.projects["invoice-elf"];
        assert_eq!((p.status, p.pinned, p.paths.len()), (Some(Status::Now), false, 2));
        assert_eq!(org.count_in("products"), 1);
        assert_eq!(org.count_in("clients"), 0);
        assert!(Organize::parse("").unwrap().projects.is_empty());
        assert!(matches!(Organize::parse("[projects.x]\nstatus = \"later\""), Err(Error::Unparsable(_))));
        assert!(matches!(Organize::parse("version = 2"), Err(Error::Unparsable(_))));
    }

    #[test]
    fn three_level_tree_rejected() {
        let mut deep = cat("products", "Products", &[("saas", "SaaS")]);
        deep.children[0].children.push(cat("b2b", "B2B", &[]));
        assert!(validate_categories(&[deep.clone()]).unwrap_err().contains("two levels"));

        let mut org = sample();
        let before = org.clone();
        assert!(matches!(org.set_categories(vec![deep.clone()]), Err(Error::Invalid(_))));
        assert_eq!(org, before, "a refused tree changes nothing");

        org.categories = vec![deep];
        assert!(org.validate().is_err());

        let text = "[[categories]]\nid = \"a\"\nname = \"A\"\n[[categories.children]]\nid = \"b\"\nname = \"B\"\n[[categories.children.children]]\nid = \"c\"\nname = \"C\"\n";
        assert!(matches!(Organize::parse(text), Err(Error::Unparsable(m)) if m.contains("two levels")));

        // Other tree rules.
        assert!(validate_categories(&[cat("a", "A", &[]), cat("a", "Again", &[])]).is_err());
        assert!(validate_categories(&[cat("a", "A", &[("x", "X"), ("x", "X2")])]).is_err());
        assert!(validate_categories(&[cat("Bad Id", "A", &[])]).is_err());
        assert!(validate_categories(&[cat("a", " ", &[])]).is_err());
        assert!(validate_categories(&[cat("a", "A", &[("x", "X")]), cat("b", "B", &[("x", "X")])]).is_ok());
    }

    #[test]
    fn removing_a_category_clears_it_on_projects() {
        let mut org = sample();
        assert_eq!(org.remove_category("products/saas").unwrap(), ["invoice-elf"]);
        assert_eq!(org.projects["invoice-elf"].category, None);
        assert_eq!(org.projects["tandemoose"].category.as_deref(), Some("products/bakery"));
        assert!(org.validate().is_ok());

        // A top-level area takes its children with it.
        let mut org = sample();
        assert_eq!(org.remove_category("products").unwrap(), ["invoice-elf", "tandemoose"]);
        assert!(!org.has_category("products") && !org.has_category("products/saas"));
        assert_eq!(org.projects["plover"].category.as_deref(), Some("clients"));
        assert_eq!(org.uncategorized(), ["invoice-elf", "tandemoose"]);
        assert!(org.validate().is_ok());
        assert!(matches!(org.remove_category("products"), Err(Error::NotFound(_))));
    }

    #[test]
    fn replacing_the_tree() {
        let mut org = sample();
        // "saas" moves under clients, "bakery" is dropped, a new area has no id yet.
        let tree = vec![cat("clients", "Client work", &[("saas", "SaaS")]), cat("products", "Products", &[]), cat("", "R&D / experiments", &[("", "Old stuff")])];
        assert_eq!(org.set_categories(tree).unwrap(), ["tandemoose"]);
        assert_eq!(org.projects["invoice-elf"].category.as_deref(), Some("clients/saas"));
        assert_eq!(org.projects["tandemoose"].category, None);
        assert_eq!(org.projects["plover"].category.as_deref(), Some("clients"));
        assert!(org.has_category("r-d-experiments/old-stuff"));
        assert!(org.validate().is_ok());
    }

    #[test]
    fn unparsable_file_is_never_overwritten() {
        let dir = TempDir::new();
        let path = dir.file();
        let stamp = save(&path, &sample(), &Stamp::default()).unwrap();

        for broken in ["version = 1\n[projects.invoice-elf\nstatus = \"now\"\n", "[projects.x]\ncategory = \"nowhere\"\n", "[projects.BAD]\n"] {
            std::fs::write(&path, broken).unwrap();
            assert!(matches!(load(&path), Err(Error::Unparsable(_))), "{broken}");
            // Neither with the stamp of the last good copy nor as "no file".
            assert!(matches!(save(&path, &sample(), &stamp), Err(Error::Unparsable(_))));
            assert!(matches!(save(&path, &sample(), &Stamp::default()), Err(Error::Unparsable(_))));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
            assert!(!sibling(&path, "tmp").exists());
        }
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(matches!(load(&path), Err(Error::Unparsable(_))));
        assert!(matches!(save(&path, &sample(), &stamp), Err(Error::Unparsable(_))));
        assert_eq!(std::fs::read(&path).unwrap(), [0xff, 0xfe, 0x00]);
    }

    #[test]
    fn changed_on_disk_write_refused() {
        let dir = TempDir::new();
        let path = dir.file();
        let stamp = save(&path, &sample(), &Stamp::default()).unwrap();

        // A hand edit that still parses.
        let edited = std::fs::read_to_string(&path).unwrap().replace("\"now\"", "\"done\"");
        assert!(Organize::parse(&edited).is_ok());
        std::fs::write(&path, &edited).unwrap();
        assert!(matches!(save(&path, &sample(), &stamp), Err(Error::Changed)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);

        // After a reload the write goes through.
        let fresh = load(&path).unwrap();
        save(&path, &sample(), &fresh.stamp).unwrap();

        // A file that appeared, or went away, since the load.
        let other = TempDir::new();
        std::fs::write(other.file(), "version = 1\n").unwrap();
        assert!(matches!(save(&other.file(), &sample(), &Stamp::default()), Err(Error::Changed)));
        assert_eq!(std::fs::read_to_string(other.file()).unwrap(), "version = 1\n");
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(save(&path, &sample(), &fresh.stamp), Err(Error::Changed)));
        assert!(!path.exists());

        // An invalid value is refused before the disk is touched.
        let mut bad = sample();
        bad.projects.get_mut("plover").unwrap().category = Some("gone".into());
        assert!(matches!(save(&path, &bad, &Stamp::default()), Err(Error::Invalid(_))));
        assert!(!path.exists());
    }

    #[test]
    fn stamp_notices_a_hand_edit() {
        let dir = TempDir::new();
        let path = dir.file();
        let stamp = save(&path, &sample(), &Stamp::default()).unwrap();
        assert!(stamp.is_current(&path));
        std::fs::write(&path, "version = 1\n").unwrap();
        assert!(!stamp.is_current(&path));
        std::fs::remove_file(&path).unwrap();
        assert!(!stamp.is_current(&path));
        assert!(Stamp::default().is_current(&path));
    }

    #[test]
    fn resolve_order() {
        let mut org = sample();
        org.add_path("plover", "~/workshop/ploverbell").unwrap();
        let r = org.resolver();

        // Remote wins over the folder, whatever form it comes in.
        assert_eq!(r.resolve("C:/Users/Robin/Documents/GitHub/p", Some("https://github.com/me/invoice-elf")), Some("invoice-elf"));
        assert_eq!(r.resolve("/tmp/elsewhere", Some("git@github.com:me/invoice-elf.git")), Some("invoice-elf"));
        // Folder: either computer's spelling, and absolute folders outside a home.
        assert_eq!(r.resolve(r"C:\Users\robin\invoice-elf", None), Some("invoice-elf"));
        assert_eq!(r.resolve("/Users/z/invoice-elf/", None), Some("invoice-elf"));
        assert_eq!(r.resolve(r"d:\projects\INVOICE-ELF", None), Some("invoice-elf"));
        assert_eq!(r.resolve(r"C:\Users\robin\workshop\ploverbell", Some("https://github.com/other/repo")), Some("plover"));
        // Worktree: the folder it was made from.
        assert_eq!(r.resolve(r"C:\Users\Robin\invoice-elf\.claude\worktrees\agent-a1", None), Some("invoice-elf"));
        assert_eq!(r.resolve("~/invoice-elf/.claude/worktrees/x/sub", None), Some("invoice-elf"));
        // No match: a subfolder is not the project, and nothing is guessed.
        assert_eq!(r.resolve("~/invoice-elf/src", None), None);
        assert_eq!(r.resolve("~/invoice-elf/.claude/worktrees/", None), None);
        assert_eq!(r.resolve("E:/invoice-elf", None), None);
        assert_eq!(r.resolve("~/other", Some("github.com/me/other")), None);

        assert_eq!(org.resolve("~/invoice-elf", None).as_deref(), Some("invoice-elf"));
    }

    #[test]
    fn one_folder_or_remote_cannot_be_two_projects() {
        let mut org = sample();
        assert!(matches!(org.add_path("plover", r"C:\Users\z\INVOICE-ELF\"), Err(Error::Conflict(_))));
        assert!(matches!(org.set_remote("plover", Some("https://github.com/me/invoice-elf.git")), Err(Error::Conflict(_))));
        org.set_remote("invoice-elf", Some("https://github.com/me/invoice-elf")).unwrap();

        org.projects.get_mut("plover").unwrap().paths.push("/home/q/invoice-elf".into());
        assert!(org.validate().unwrap_err().contains("both list the folder"));
        org.projects.get_mut("plover").unwrap().paths.pop();
        org.projects.get_mut("plover").unwrap().remote = Some("GitHub.com/me/invoice-elf/".into());
        assert!(org.validate().unwrap_err().contains("same remote"));
    }

    #[test]
    fn project_helpers() {
        let mut org = sample();
        assert!(matches!(org.set_category("plover", Some("nowhere")), Err(Error::Invalid(_))));
        assert!(matches!(org.set_category("plover", Some("products/saas/x")), Err(Error::Invalid(_))));
        assert!(matches!(org.set_status("../x", Some(Status::Now)), Err(Error::Invalid(_))));
        org.set_category("plover", None).unwrap();
        assert_eq!(org.uncategorized(), ["plover"]);

        // First change to an unknown project creates its entry.
        org.set_status("new-one", Some(Status::Next)).unwrap();
        assert_eq!(org.projects["new-one"].status, Some(Status::Next));
        assert_eq!(org.count_status(Status::Next), 1);
        org.set_name("new-one", Some("  New One ")).unwrap();
        assert_eq!(org.projects["new-one"].name.as_deref(), Some("New One"));
        org.set_hidden("new-one", true).unwrap();
        assert!(org.projects["new-one"].hidden);

        // Paths: stored in the written form, compared folded.
        assert!(org.add_path("plover", r"C:\Users\robin\workshop\Ploverbell").unwrap());
        assert!(!org.add_path("plover", "/Users/z/workshop/ploverbell/").unwrap());
        assert_eq!(org.projects["plover"].paths, ["~/Documents/GitHub/p", "~/workshop/Ploverbell"]);
        assert!(org.remove_path("plover", r"c:\users\x\documents\github\P").unwrap());
        assert!(!org.remove_path("plover", "~/nope").unwrap());
        assert!(matches!(org.remove_path("ghost", "~/x"), Err(Error::NotFound(_))));
        assert_eq!(org.projects["plover"].paths, ["~/workshop/Ploverbell"]);

        // Merge: folders move, unset fields are filled, the source goes away.
        org.merge("plover", "invoice-elf").unwrap();
        assert!(!org.projects.contains_key("plover"));
        let p = &org.projects["invoice-elf"];
        assert_eq!(p.paths, ["~/invoice-elf", "D:/Projects/invoice-elf", "~/workshop/Ploverbell"]);
        assert_eq!(p.category.as_deref(), Some("products/saas"));
        assert!(matches!(org.merge("ghost", "invoice-elf"), Err(Error::NotFound(_))));
        assert!(matches!(org.merge("tandemoose", "tandemoose"), Err(Error::Invalid(_))));
        assert!(org.validate().is_ok());
        assert!(org.remove_project("new-one") && !org.remove_project("new-one"));
    }

    #[test]
    fn rename_moves_the_entry_and_the_brief() {
        let dir = TempDir::new();
        let briefs = dir.0.join("briefs");
        std::fs::create_dir_all(&briefs).unwrap();
        std::fs::write(briefs.join("plover.md"), "# Plover").unwrap();
        std::fs::write(briefs.join("tandemoose.md"), "# Tandemoose").unwrap();

        let mut org = sample();
        let entry = org.projects["plover"].clone();
        org.rename("plover", "ploverbell").unwrap();
        assert_eq!(org.projects.get("ploverbell"), Some(&entry));
        assert!(!org.projects.contains_key("plover"));
        assert!(rename_brief(&dir.0, "plover", "ploverbell").unwrap());
        assert!(!briefs.join("plover.md").exists());
        assert_eq!(std::fs::read_to_string(briefs.join("ploverbell.md")).unwrap(), "# Plover");

        assert!(matches!(org.rename("ploverbell", "tandemoose"), Err(Error::Conflict(_))));
        assert!(matches!(org.rename("ploverbell", "Bad Slug"), Err(Error::Invalid(_))));
        assert!(matches!(org.rename("ghost", "ghost-2"), Err(Error::NotFound(_))));
        assert!(matches!(rename_brief(&dir.0, "ploverbell", "tandemoose"), Err(Error::Conflict(_))));
        assert!(matches!(rename_brief(&dir.0, "ploverbell", "../../x"), Err(Error::Invalid(_))));
        assert!(!rename_brief(&dir.0, "invoice-elf", "invoice-elf-2").unwrap(), "no brief, nothing to move");
        assert_eq!(std::fs::read_to_string(briefs.join("tandemoose.md")).unwrap(), "# Tandemoose");
    }

    /// Cost of resolving with 100 projects. Run with `--nocapture` to see the numbers.
    #[test]
    fn resolve_cost_for_100_projects() {
        let mut org = Organize::default();
        for i in 0..100 {
            let slug = format!("project-{i}");
            org.set_remote(&slug, Some(&format!("https://github.com/me/project-{i}.git"))).unwrap();
            for folder in ["Desktop", "Documents/GitHub"] {
                org.add_path(&slug, &format!(r"C:\Users\Robin\{folder}\Project-{i}")).unwrap();
            }
            org.add_path(&slug, &format!("D:/Projects/project-{i}")).unwrap();
        }
        let t = std::time::Instant::now();
        let r = org.resolver();
        let build = t.elapsed();

        let queries: Vec<(String, Option<String>)> = (0..10_000)
            .map(|n| {
                let i = n % 125; // one in five misses
                match n % 4 {
                    0 => (format!("/tmp/x{i}"), Some(format!("git@github.com:me/project-{i}.git"))),
                    1 => (format!(r"C:\Users\robin\Desktop\project-{i}"), None),
                    2 => (format!(r"C:\Users\robin\Documents\GitHub\project-{i}\.claude\worktrees\w{n}"), None),
                    _ => (format!("d:/projects/project-{i}/"), Some(format!("https://github.com/other/fork-{i}"))),
                }
            })
            .collect();
        let t = std::time::Instant::now();
        let hits = queries.iter().filter(|(p, rem)| r.resolve(p, rem.as_deref()).is_some()).count();
        let lookups = t.elapsed();
        assert_eq!(hits, 8_000);
        println!("resolver for 100 projects (400 keys): build {build:?}; {} lookups in {lookups:?} = {:?} each", queries.len(), lookups / queries.len() as u32);
        if !cfg!(debug_assertions) {
            assert!(lookups.as_millis() < 200, "10 000 lookups took {lookups:?}");
        }
    }

    // ------------------------------------------------------------ the seed file

    /// A small invented list with something of every kind: areas inside an area, one without projects,
    /// projects with and without a remote, without a folder, and with a folder inside another's.
    fn seed() -> Organize {
        let mut org = Organize::default();
        org.categories = vec![
            cat("outdoors", "Outdoors", &[("birds", "Birds"), ("boats", "Boats")]),
            cat("kitchen", "Kitchen", &[("timers", "Timers"), ("recipes", "Recipes"), ("jars", "Jars")]),
            cat("music", "Music", &[]),
            cat("someday", "Someday", &[]),
        ];
        use Status::*;
        // slug, name, area, status, remote, folders
        let rows: Vec<(&str, &str, &str, Status, &str, Vec<&str>)> = vec![
            ("tide-table", "Tide table", "outdoors/boats", Done, "github.com/quibblewick/tide-table", vec!["~/boats/tide-table"]),
            ("ploverbell", "Ploverbell (ploverbell.example)", "outdoors/birds", Now, "", vec!["~/workshop/ploverbell", "~/birds/plover"]),
            ("ploverbell-map", "Ploverbell map", "outdoors/birds", Next, "", vec!["~/workshop/ploverbell/map"]),
            ("doughclock", "DOUGHCLOCK / Timer", "kitchen/timers", Now, "github.com/quibblewick/doughclock", vec!["~/kitchen/doughclock", "~/doughclock"]),
            ("jam-labels", "Jam labels (\"Sticky\")", "kitchen/jars", Parked, "", vec!["D:/Shelf/Jam labels"]),
            ("soup-book", "Soup book & notes", "kitchen/recipes", Parked, "github.com/quibblewick/soup-book", vec![]),
            ("kettle-song", "Kettle song", "music", Now, "github.com/quibblewick/kettle-song", vec!["~/music/kettle-song"]),
            ("spoon-choir", "Spoon choir", "music", Done, "", vec![]),
        ];
        for (slug, name, area, status, remote, folders) in rows {
            org.set_name(slug, Some(name)).unwrap();
            org.set_category(slug, Some(area)).unwrap();
            org.set_status(slug, Some(status)).unwrap();
            if !remote.is_empty() {
                org.set_remote(slug, Some(remote)).unwrap();
            }
            for folder in folders {
                assert!(org.add_path(slug, folder).unwrap(), "{slug}: {folder} listed twice");
            }
        }
        org
    }

    #[test]
    fn seed_is_valid_and_round_trips() {
        let org = seed();
        org.validate().unwrap();
        assert_eq!(org.projects.len(), 8);
        assert_eq!(org.categories.len(), 4);
        assert!(org.uncategorized().is_empty());
        assert!(org.projects.values().all(|p| p.status.is_some() && p.name.is_some()));
        assert_eq!(org.count_status(Status::Now), 3);
        assert_eq!((org.count_in("kitchen"), org.count_in("kitchen/jars")), (3, 1));
        assert_eq!((org.count_in("outdoors"), org.count_in("someday")), (3, 0));

        let dir = TempDir::new();
        save(&dir.file(), &org, &Stamp::default()).unwrap();
        assert_eq!(load(&dir.file()).unwrap().organize, org);

        // Both computers' spellings land on the same project.
        let r = org.resolver();
        assert_eq!(r.resolve(r"C:\Users\robin\kitchen\doughclock\.claude\worktrees\quiet-otter-a7120a", None), Some("doughclock"));
        assert_eq!(r.resolve(r"C:\Users\Robin\doughclock", None), Some("doughclock"));
        assert_eq!(r.resolve(r"D:\Shelf\Jam labels", None), Some("jam-labels"));
        // A folder inside another project's folder keeps its own project.
        assert_eq!(r.resolve(r"C:\Users\Robin\workshop\ploverbell\map", None), Some("ploverbell-map"));
        assert_eq!(r.resolve(r"C:\Users\Robin\workshop\ploverbell", None), Some("ploverbell"));
        // The remote is enough, also for a project without a folder.
        assert_eq!(r.resolve(r"C:\Users\Robin\elsewhere", Some("https://github.com/quibblewick/soup-book.git")), Some("soup-book"));
        assert_eq!(r.resolve(r"C:\Users\Robin\elsewhere", None), None);
    }

    /// Writes the seed file: `ARQAB_SEED_OUT=<file> cargo test write_seed -- --ignored`.
    #[test]
    #[ignore]
    fn write_seed() {
        let out = PathBuf::from(std::env::var_os("ARQAB_SEED_OUT").expect("set ARQAB_SEED_OUT to the file to write"));
        let org = seed();
        let stamp = load(&out).map(|l| l.stamp).unwrap_or_default();
        save(&out, &org, &stamp).unwrap();
        let back = load(&out).unwrap();
        assert_eq!(back.organize, org);
        assert_eq!(back.organize.projects.len(), org.projects.len());
        println!("wrote {} ({} projects, {} areas)", out.display(), back.organize.projects.len(), back.organize.categories.len());
    }

    #[test]
    fn moved_chats_follow_renames_and_merges_and_survive_a_save() {
        let mut org = Organize::default();
        org.entry("a").unwrap();
        org.entry("b").unwrap();
        org.move_chat("claude:1@studio-pc", Some("a")).unwrap();
        org.move_chat("codex:2", Some("b")).unwrap();
        org.rename("a", "alpha").unwrap();
        org.merge("b", "alpha").unwrap();
        assert_eq!(org.chats.values().collect::<Vec<_>>(), ["alpha", "alpha"]);
        let back = Organize::parse(&org.to_toml().unwrap()).unwrap();
        assert_eq!(back, org);
        org.move_chat("codex:2", None).unwrap();
        assert_eq!(org.chats.len(), 1);
        assert!(org.move_chat("x", Some("Not A Slug")).is_err());
        assert!(Organize::parse("version = 1\n[chats]\n\"claude:1\" = \"Bad Slug\"\n").is_err());
    }
}
