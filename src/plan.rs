//! The owner's plan: the Markdown files directly in `<library>/plan/`.
//!
//! They are the owner's own pages, written by hand or by an agent. Arqab shows them,
//! recall quotes them, and the one thing it changes is the box of a to-do line.
//!
//! A line that stands for a move on Money has no state of its own: the move's counts, and
//! `money.rs` ticks the line when the move closes. So every place that shows it agrees.

use crate::answers::Turn;
use crate::web::{blocking, ApiResult, Shared};
use crate::{briefs, frontmatter, money};
use anyhow::{Context, Result};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What is read of one file. A plan page is a few KB; this stops a mistaken file from filling a phone.
const MAX_BYTES: usize = 200_000;

pub fn routes() -> Router<Shared> {
    Router::new().route("/plan", get(get_plan)).route("/plan/check", post(post_check))
}

#[derive(Debug, Serialize)]
pub struct Page {
    /// The file name without `.md`.
    pub id: String,
    pub title: String,
    pub order: Option<f64>,
    pub kind: Option<String>,
    /// When the file last changed, in Unix seconds.
    pub updated: i64,
    /// The Markdown after the fields. Lines are counted in this text, from 1.
    pub text: String,
    /// The file is larger than the limit and `text` is only its beginning.
    pub cut: bool,
    /// Lines whose move was skipped: not done, and not open either.
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skipped {
    /// Counted from 1 in `text`.
    pub line: usize,
    /// The day it comes back, or null when it was dropped.
    pub until: Option<String>,
}

impl Page {
    /// For recall: every to-do says in words how it stands.
    pub fn told(&self) -> String {
        let line = |(n, l): (usize, &str)| match mark_at(l) {
            Some(at) if self.skipped.iter().any(|s| s.line == n + 1) => format!("{}Skipped: {}", &l[..at - 1], l[at + 2..].trim_start()),
            _ => l.to_owned(),
        };
        self.text.lines().enumerate().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// The files themselves, each with its id. Requests name an id from this list and never a path,
/// so none can reach another folder. Links are left out.
fn files(library: &Path) -> Result<Vec<(String, PathBuf)>> {
    let dir = library.join("plan");
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
    };
    let own = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path());
    let mut out: Vec<(String, PathBuf)> = own
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_owned(), p)))
        .collect();
    out.sort();
    Ok(out)
}

fn page(id: &str, bytes: &[u8], updated: i64) -> Page {
    let cut = bytes.len() > MAX_BYTES;
    // Whole lines only, so half a letter or half a to-do is never shown.
    let end = if cut { bytes[..MAX_BYTES].iter().rposition(|b| *b == b'\n').unwrap_or(0) } else { bytes.len() };
    let whole = String::from_utf8_lossy(&bytes[..end]);
    let (meta, body) = frontmatter::parse(&whole);
    let field = |k: &str| meta.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    let heading = || body.lines().find_map(|l| l.strip_prefix("# ")).map(str::trim).filter(|h| !h.is_empty());
    Page {
        id: id.to_owned(),
        title: field("title").or_else(heading).unwrap_or(id).to_owned(),
        order: field("order").and_then(|o| o.parse().ok()).filter(|n: &f64| n.is_finite()),
        kind: field("kind").map(str::to_owned),
        updated,
        text: body.replace("\r\n", "\n"),
        cut,
        skipped: vec![],
    }
}

/// The page as it really stands: each line that belongs to a move says what the move says, and
/// `{money.now}` and the like say the number Money shows.
fn settle(mut page: Page, stands: &money::Stands, figures: &[(&str, String)]) -> Page {
    let named = page.text.contains("{money.");
    if !named && !page.text.contains("move:") {
        return page;
    }
    let lines: Vec<&str> = page.text.lines().collect();
    let code = in_code(&lines);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (n, raw) in lines.iter().enumerate() {
        let mut line = (*raw).to_owned();
        if !code[n] {
            if let Some((at, stand)) = job_of(raw).and_then(|(at, id)| Some((at, stands.get(id)?))) {
                match stand.state {
                    "done" => line.replace_range(at..=at, "x"),
                    "skipped" => page.skipped.push(Skipped { line: n + 1, until: stand.until.clone() }),
                    _ => {}
                }
            }
            for (name, value) in figures.iter().filter(|_| named) {
                line = line.replace(name, value);
            }
        }
        out.push(line);
    }
    let end = if page.text.ends_with('\n') { "\n" } else { "" };
    page.text = out.join("\n") + end;
    page
}

/// Where the box of a job is and the move it belongs to, for a line outside a code block.
fn job_of(line: &str) -> Option<(usize, &str)> {
    let at = mark_at(line).filter(|_| !line.starts_with(char::is_whitespace))?;
    Some((at, move_in(line)?))
}

fn load(id: &str, path: &Path) -> Result<Page> {
    use std::io::Read;
    let read = || -> std::io::Result<_> {
        let file = std::fs::File::open(path)?;
        let changed = file.metadata()?.modified()?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Ok((bytes, changed))
    };
    let (bytes, changed) = read().with_context(|| format!("reading {}", path.display()))?;
    Ok(page(id, &bytes, changed.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)))
}

/// The pages as their files have them.
fn raw(library: &Path) -> Result<Vec<Page>> {
    Ok(files(library)?.iter().filter_map(|(id, p)| load(id, p).ok()).collect())
}

/// The moves whose lines are all ticked.
pub(crate) fn ticked(library: &Path) -> HashSet<String> {
    let mut all: HashMap<String, bool> = HashMap::new();
    for s in raw(library).unwrap_or_default().iter().flat_map(steps) {
        if let Some(id) = s.move_id {
            *all.entry(id).or_insert(true) &= s.done;
        }
    }
    all.into_iter().filter(|(_, done)| *done).map(|(id, _)| id).collect()
}

/// The files as they were before `mark`.
pub(crate) struct Kept(Vec<(PathBuf, Vec<u8>)>);

impl Kept {
    /// Puts them back. None when there was nothing to put back, else whether it worked.
    pub(crate) fn put_back(self) -> Option<bool> {
        (!self.0.is_empty()).then(|| self.0.iter().fold(true, |ok, (path, bytes)| std::fs::write(path, bytes).is_ok() && ok))
    }
}

/// Ticks (true) or unticks every line that belongs to one of these moves, on all pages or on none.
/// The caller holds the lock of Money.
pub(crate) fn mark(library: &Path, moves: &HashMap<String, bool>) -> Result<Kept, String> {
    let mut kept = Kept(vec![]);
    if moves.is_empty() {
        return Ok(kept);
    }
    let one = |path: &Path| -> Result<Option<Vec<u8>>, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("reading {}: {e}.", path.display()))?;
        let new = turned(&String::from_utf8_lossy(&bytes), moves);
        let Some(new) = new else { return Ok(None) };
        if bytes.len() > MAX_BYTES {
            return Err(Refused::TooLarge.say());
        }
        if std::str::from_utf8(&bytes).is_err() {
            return Err(format!("{} is not plain UTF-8 text, so Arqab does not write it.", path.display()));
        }
        briefs::save(path, &new).map_err(|e| format!("{e:#}."))?;
        Ok(Some(bytes))
    };
    for (_, path) in files(library).map_err(|e| format!("{e:#}."))? {
        match one(&path) {
            Ok(None) => {}
            Ok(Some(bytes)) => kept.0.push((path, bytes)),
            Err(e) => {
                return Err(match kept.put_back() {
                    Some(false) => format!("{e} Another page of the plan could not be put back."),
                    _ => e,
                })
            }
        }
    }
    Ok(kept)
}

/// The whole file with those boxes set, or None when they stand right already.
fn turned(whole: &str, moves: &HashMap<String, bool>) -> Option<String> {
    let start = whole.len() - frontmatter::parse(whole).1.len();
    let lines: Vec<&str> = whole[start..].split_inclusive('\n').map(|l| l.trim_end_matches(['\n', '\r'])).collect();
    let (code, mut at, mut out) = (in_code(&lines), start, whole.to_owned());
    for (n, line) in whole[start..].split_inclusive('\n').enumerate() {
        if let Some((mark, done)) = job_of(lines[n]).filter(|_| !code[n]).and_then(|(m, id)| Some((m, *moves.get(id)?))) {
            if (&line[mark..=mark] != " ") != done {
                out.replace_range(at + mark..=at + mark, if done { "x" } else { " " });
            }
        }
        at += line.len();
    }
    (out != whole).then_some(out)
}

/// Every page of the plan: by `order`, the ones without it last, then by name.
/// A file that cannot be read right now does not hide the others.
pub fn list(library: &Path) -> Result<Vec<Page>> {
    let _one = money::lock();
    let (stands, figures) = money::known(library);
    let mut all: Vec<Page> = raw(library)?.into_iter().map(|p| settle(p, &stands, &figures)).collect();
    all.sort_by(|a, b| a.order.unwrap_or(f64::MAX).total_cmp(&b.order.unwrap_or(f64::MAX)).then_with(|| a.id.cmp(&b.id)));
    Ok(all)
}

/// Where the letter between the brackets of a to-do line is: `- [ ] text`, also indented or with `*` or `+`.
fn mark_at(line: &str) -> Option<usize> {
    let task = line.trim_start();
    let inner = ["- [", "* [", "+ ["].iter().find_map(|p| task.strip_prefix(p))?;
    let done = inner.starts_with([' ', 'x', 'X']) && inner[1..].starts_with(']') && (inner.len() == 2 || inner[2..].starts_with(char::is_whitespace));
    done.then(|| line.len() - inner.len())
}

/// Without `<!-- notes -->`, which only tie a line to something else. `all` false takes out only
/// the ones that name a move: a chat may well quote HTML.
pub fn without_notes(text: &str, all: bool) -> std::borrow::Cow<'_, str> {
    if !text.contains("<!--") {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("<!--") {
        let inside = &rest[i + 4..];
        match inside.find("-->").filter(|e| all || inside[..*e].trim_start().starts_with("move:")) {
            Some(e) => {
                out.push_str(rest[..i].trim_end_matches([' ', '\t']));
                rest = &inside[e + 3..];
            }
            None => {
                out.push_str(&rest[..i + 4]);
                rest = inside;
            }
        }
    }
    out.push_str(rest);
    out.into()
}

/// The move a line belongs to: it ends with `<!-- move:ID -->`.
pub(crate) fn move_in(line: &str) -> Option<&str> {
    line.split("<!--").skip(1).filter_map(|n| n.split_once("-->")).find_map(|(n, _)| {
        let id = n.trim().strip_prefix("move:")?.trim();
        (!id.is_empty() && !id.contains(|c: char| c.is_whitespace() || c == '>')).then_some(id)
    })
}

/// One box of a page. The app reads these lines the same way: `ui/lib/next.js`.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub page: String,
    /// Counted from 1 in the page's text.
    line: usize,
    raw: String,
    pub done: bool,
    /// Its move was skipped: not open, not done.
    pub skipped: bool,
    /// The bold part, or else the first sentence.
    pub title: String,
    /// The whole line in plain words, without its time and its note.
    pub words: String,
    pub minutes: Option<u64>,
    pub move_id: Option<String>,
    /// The first line of the help under it, when that is a plain sentence.
    pub help: Option<String>,
    /// The mail it is about stands ready under it, so its time says nothing: that counted the writing.
    pub mail: bool,
}

/// The lines inside a ``` block, its fences included. An indented one that was never closed ends
/// where the indent does.
fn in_code(lines: &[&str]) -> Vec<bool> {
    let (mut on, mut dent) = (false, false);
    let read = |l: &&str| {
        let fence = l.trim_start().starts_with("```");
        let indented = l.starts_with(char::is_whitespace);
        if on && dent && !fence && !indented && !l.is_empty() {
            on = false;
        }
        let was = on;
        if fence {
            on = !on;
            if on {
                dent = indented;
            }
        }
        was || fence
    };
    lines.iter().map(read).collect()
}

/// The first of the indented lines under a job. An address, a subject, a link, a list or a text to
/// copy means nothing on its own, so then there is none.
fn first_help(under: &[&str]) -> Option<String> {
    let line = under.iter().take_while(|l| l.is_empty() || l.starts_with(char::is_whitespace)).map(|l| l.trim()).find(|l| !l.is_empty())?;
    let odd = ["```", ">", "[", "#", "- ", "* ", "+ ", "|", "<!--", "http://", "https://"].iter().any(|p| line.starts_with(p));
    let field = ["To:", "Subject:"].iter().any(|p| line.trim_start_matches('*').starts_with(p));
    (!odd && !field).then(|| crate::memory::mask_secrets(&plainly(&without_notes(line, true)))).filter(|l| !l.is_empty())
}

/// A job of sending, with a whole mail under it: an address, words, and nothing left in [BRACKETS]. The same rule as
/// `readyMail` in ui/lib/help.js; tests/ui/mail-cases.json holds both to it.
fn mail_ready(title: &str, under: &[&str]) -> bool {
    let first = plainly(title).split(|c: char| !c.is_alphabetic()).next().unwrap_or("").to_lowercase();
    if !["send", "mail", "email", "answer", "reply", "forward"].contains(&first.as_str()) {
        return false;
    }
    let own: Vec<&str> = under.iter().take_while(|l| l.is_empty() || l.starts_with(char::is_whitespace)).map(|l| l.trim()).collect();
    let to = own.iter().any(|l| l.replace("**", "").strip_prefix("To:").is_some_and(|a| a.trim().split_once('@').is_some_and(|(b, c)| !b.is_empty() && !b.contains(' ') && c.contains('.') && !c.contains(' '))));
    let gap = |l: &&str| l.split('[').skip(1).any(|p| p.split_once(']').is_some_and(|(g, _)| g.len() > 1 && g.starts_with(|c: char| c.is_ascii_uppercase()) && g.chars().all(|c| c.is_ascii_uppercase() || c == ' ')));
    to && own.iter().any(|l| l.starts_with('>') || l.starts_with("```")) && !own.iter().any(gap)
}

/// The jobs of a page in order: the boxes at the edge of the page. What is indented under one is
/// its help, boxes included, and a box inside a code block is only text.
pub fn steps(page: &Page) -> Vec<Step> {
    let lines: Vec<&str> = page.text.lines().collect();
    let code = in_code(&lines);
    let mut out = Vec::new();
    for (n, raw) in lines.iter().copied().enumerate() {
        let Some(at) = mark_at(raw).filter(|_| !code[n] && !raw.starts_with(char::is_whitespace)) else { continue };
        let noted = without_notes(&raw[at + 2..], true);
        let (text, minutes) = time_in(noted.trim());
        out.push(Step {
            page: page.id.clone(),
            line: n + 1,
            raw: raw.to_owned(),
            done: &raw[at..=at] != " ",
            skipped: page.skipped.iter().any(|s| s.line == n + 1),
            title: crate::memory::mask_secrets(plainly(headline(text)).trim_end_matches(['.', ':'])),
            words: crate::memory::mask_secrets(&plainly(text)),
            minutes,
            move_id: move_in(raw).map(str::to_owned),
            help: first_help(&lines[n + 1..]),
            mail: mail_ready(headline(text), &lines[n + 1..]),
        });
    }
    out
}

/// What is open on the first page, in order. The first of them is the owner's next step.
pub fn open_steps(pages: &[Page]) -> Vec<Step> {
    pages.first().map(steps).unwrap_or_default().into_iter().filter(|s| !s.done && !s.skipped).collect()
}

/// One next step, wherever it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Next {
    /// "collect", "plan" or "money".
    pub kind: &'static str,
    pub title: String,
    /// The whole line, or the title and why it matters.
    pub words: String,
    pub minutes: Option<u64>,
    pub due: Option<String>,
    pub move_id: Option<String>,
    pub project: Option<String>,
    pub help: Option<String>,
    /// Its mail is written (`Step::mail`, or `written`): then `minutes` is left out.
    pub mail: bool,
    /// "agreement" or "invoice": the mail the pages made for it after a yes is whole (`made_ready`).
    pub written: Option<&'static str>,
}

/// Every next step in the one order of the app: what brings the money in after a yes, the open lines of
/// the plan's first page, then the other steps on Money, the most useful first. The screens keep the same
/// order (`lineup` in ui/lib/next.js); tests/ui/next-cases.json holds both to it. `money` is what GET /money says.
pub fn next_up(pages: &[Page], money: &serde_json::Value, today: &str) -> Vec<Next> {
    use serde_json::Value;
    fn text<'a>(m: &'a Value, k: &str) -> Option<&'a str> {
        m[k].as_str()
    }
    let all: Vec<&Value> = money["moves"].as_array().into_iter().flatten().collect();
    let mut open: Vec<&Value> =
        all.iter().copied().filter(|m| text(m, "status") == Some("doing") || (text(m, "status") == Some("todo") && !text(m, "until").is_some_and(|u| u > today))).collect();
    // Started first, then late or due today, then the biggest impact, then the quickest.
    open.sort_by_key(|m| {
        let late = text(m, "due").is_some_and(|d| d <= today);
        (text(m, "status") != Some("doing"), !late, std::cmp::Reverse(m["impact"].as_u64().unwrap_or(0)), m["minutes"].as_u64().unwrap_or(1_000_000))
    });
    let waits = |m: &Value| text(m, "collect") == Some("payment") && text(m, "due").is_some_and(|d| d > today);
    let of = |kind: &'static str, m: &Value| {
        let title = text(m, "title").unwrap_or("").to_owned();
        Next {
            kind,
            words: text(m, "why").filter(|w| !w.is_empty()).map_or(title.clone(), |w| format!("{}. {w}", title.trim_end_matches('.'))),
            title,
            minutes: m["minutes"].as_u64(),
            due: text(m, "due").map(str::to_owned),
            move_id: text(m, "id").map(str::to_owned),
            project: text(m, "project").map(str::to_owned),
            help: None,
            mail: false,
            written: None,
        }
    };
    let mut out: Vec<Next> = open.iter().filter(|m| text(m, "collect").is_some() && !waits(m)).map(|m| of("collect", m)).collect();
    // Its text is made already: then it is written, and the minutes that counted the writing say nothing.
    for n in &mut out {
        n.written = all.iter().find(|m| text(m, "id") == n.move_id.as_deref()).and_then(|m| made_ready(m, money, pages));
        if n.written.is_some() {
            (n.mail, n.minutes) = (true, None);
        }
    }
    let had = |out: &[Next], id: Option<&str>| id.is_some() && out.iter().any(|n| n.move_id.as_deref() == id);
    for s in open_steps(pages) {
        let own = all.iter().find(|m| s.move_id.is_some() && text(m, "id") == s.move_id.as_deref());
        if own.is_some() && had(&out, s.move_id.as_deref()) {
            continue;
        }
        out.push(Next {
            kind: "plan",
            title: s.title,
            words: s.words,
            minutes: s.minutes.or_else(|| own?["minutes"].as_u64()).filter(|_| !s.mail),
            mail: s.mail,
            written: None,
            due: own.and_then(|m| text(m, "due")).map(str::to_owned),
            project: own.and_then(|m| text(m, "project")).map(str::to_owned),
            move_id: s.move_id,
            help: s.help,
        });
    }
    for late in [false, true] {
        for m in open.iter().filter(|m| waits(m) == late) {
            if !had(&out, text(m, "id")) {
                out.push(of("money", m));
            }
        }
    }
    out
}

/// `(10 min)` or `(about 1.5 h)` at the end, taken off and in minutes.
fn time_in(text: &str) -> (&str, Option<u64>) {
    let read = || {
        let open = text.rfind('(')?;
        let inside = text.strip_suffix('.').unwrap_or(text).trim_end().strip_suffix(')')?.get(open + 1..)?.to_lowercase();
        let inside = inside.trim().trim_start_matches("about ").trim().trim_end_matches('.');
        let (n, unit) = inside.split_at(inside.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')?);
        let each = match unit.trim() {
            "min" | "minute" | "minutes" => 1.0,
            "h" | "hour" | "hours" => 60.0,
            _ => return None,
        };
        Some((text[..open].trim_end(), (n.replace(',', ".").parse::<f64>().ok()? * each).round() as u64))
    };
    read().map_or((text, None), |(t, n)| (t, Some(n)))
}

/// The bold part a line starts with, else its first sentence, cut at a colon when that is long.
fn headline(text: &str) -> &str {
    if let Some((bold, _)) = text.strip_prefix("**").and_then(|t| t.split_once("**")) {
        return bold;
    }
    let begins = |rest: &str| rest.starts_with(char::is_whitespace) && rest.trim_start().trim_start_matches(['"', '\'', '(']).starts_with(|c: char| c.is_ascii_uppercase() || c.is_ascii_digit());
    let first = text.match_indices(['.', '!', '?']).map(|(i, _)| i + 1).find(|i| begins(&text[*i..])).map_or(text, |i| &text[..i]);
    match first.find(": ").filter(|i| *i > 8 && first.chars().count() > 60) {
        Some(i) => &first[..i],
        None => first,
    }
}

/// Without Markdown: `[words](address)` keeps the words.
pub(crate) fn plainly(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        out.push_str(before);
        match after.split_once("](").and_then(|(words, t)| Some((words, t.split_once(')')?.1))).filter(|(words, _)| !words.contains(']')) {
            Some((words, tail)) => {
                out.push_str(words);
                rest = tail;
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Ticks or unticks a step that was read before, and returns it as it stands then.
pub fn set(library: &Path, step: &Step, done: bool) -> Result<Step, String> {
    check(library, &Check { id: step.page.clone(), line: step.line, text: step.raw.clone(), done, turn: Turn::default() }).map_err(|e| e.say())?;
    let mut raw = step.raw.clone();
    if let Some(at) = mark_at(&step.raw).filter(|_| step.done != done) {
        raw.replace_range(at..=at, if done { "x" } else { " " });
    }
    Ok(Step { raw, done, ..step.clone() })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    /// Which press it was. Comes in the headers.
    #[serde(skip)]
    turn: Turn,
    id: String,
    /// The line in `text`, counted from 1.
    line: usize,
    /// That whole line, as it was shown.
    text: String,
    done: bool,
}

#[derive(Debug)]
enum Refused {
    /// No such page.
    Gone,
    /// The file says something else there by now.
    Changed,
    NotATask,
    TooLarge,
    Broken(anyhow::Error),
}

impl Refused {
    fn say(&self) -> String {
        match self {
            Refused::Gone => "That page of the plan is not there any more.".into(),
            Refused::Changed => "The plan has changed since you opened it. Load it again, then tick the line.".into(),
            Refused::NotATask => "That line is not a to-do.".into(),
            Refused::TooLarge => "That page is too large to change here. Edit the file itself.".into(),
            Refused::Broken(e) => format!("{e:#}"),
        }
    }
}

impl From<anyhow::Error> for Refused {
    fn from(e: anyhow::Error) -> Self {
        Refused::Broken(e)
    }
}

/// Changes one letter of one line and nothing else: line endings, fields and the rest stay byte for byte.
/// A line that belongs to a move closes or opens the move with it, and every other line of that move.
fn check(library: &Path, c: &Check) -> Result<Page, Refused> {
    let _one = money::lock();
    let (id, path) = files(library)?.into_iter().find(|(id, _)| *id == c.id).ok_or(Refused::Gone)?;
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    if bytes.len() > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    let mut whole = String::from_utf8(bytes.clone()).map_err(|_| anyhow::anyhow!("{} is not plain UTF-8 text, so Arqab does not write it", path.display()))?;
    let start = whole.len() - frontmatter::parse(&whole).1.len();
    let mut at = start;
    let mut found = None;
    for (n, line) in whole[start..].split_inclusive('\n').enumerate() {
        if n + 1 == c.line {
            let line = line.strip_suffix('\n').unwrap_or(line);
            found = Some((at, line.strip_suffix('\r').unwrap_or(line).to_owned()));
            break;
        }
        at += line.len();
    }
    let (at, line) = found.ok_or(Refused::Changed)?;
    let now = |bytes: &[u8]| {
        let (stands, figures) = money::known(library);
        settle(page(&id, bytes, 0), &stands, &figures)
    };
    if !c.turn.is_due() {
        let (stands, figures) = money::known(library);
        return Ok(settle(load(&id, &path)?, &stands, &figures));
    }
    // What the app shows may differ from the file: Money has the word on its own steps and numbers.
    if line != c.text {
        let shown = now(&bytes);
        let shown = shown.text.lines().nth(c.line - 1);
        if shown != Some(c.text.as_str()) {
            // An Undo that overtook its tick finds the line as it was before: there is nothing to take back.
            let mut before = c.text.clone();
            if let Some(m) = mark_at(&before).filter(|_| c.turn.undoes.is_some()) {
                before.replace_range(m..=m, if c.done { "x" } else { " " });
                if shown == Some(before.as_str()) {
                    return Ok(now(&bytes));
                }
            }
            return Err(Refused::Changed);
        }
    }
    let mark = at + mark_at(&line).ok_or(Refused::NotATask)?;
    let lines: Vec<&str> = whole[start..].lines().collect();
    let own = job_of(&line).filter(|_| !in_code(&lines)[c.line - 1]).map(|(_, id)| id);
    let both = own.map(|id| money::tick(library, id, c.done)).transpose().map_err(|e| Refused::Broken(anyhow::anyhow!(e)))?;
    if both != Some(true) && (&whole[mark..=mark] != " ") != c.done {
        let before = whole.clone();
        whole.replace_range(mark..=mark, if c.done { "x" } else { " " });
        // An editor may have saved it in the meantime.
        if std::fs::read(&path).ok().as_deref() != Some(before.as_bytes()) {
            return Err(Refused::Changed);
        }
        briefs::save(&path, &whole)?;
    }
    c.turn.is_done();
    let (stands, figures) = money::known(library);
    Ok(settle(load(&id, &path)?, &stands, &figures))
}

async fn get_plan(State(app): State<Shared>) -> ApiResult {
    Ok(Json(json!(blocking(move || list(&app.cfg.library_dir)).await?)))
}

async fn post_check(State(app): State<Shared>, headers: HeaderMap, Json(mut c): Json<Check>) -> ApiResult {
    c.turn = Turn::of(&headers);
    blocking(move || Ok(check(&app.cfg.library_dir, &c))).await?.map(|page| Json(json!(page))).map_err(|e| {
        let code = match e {
            Refused::Gone => StatusCode::NOT_FOUND,
            Refused::Changed => StatusCode::CONFLICT,
            Refused::NotATask | Refused::TooLarge => StatusCode::BAD_REQUEST,
            Refused::Broken(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (code, Json(json!({ "error": e.say() })))
    })
}

// ---------- the text made after a yes ----------
// The agreement and the first invoice of a deal that said yes have their mail made by the pages (`readyFor` in ui/lib/money/ready.js)
// from what Money and the owner's own mails in the plan say. Nothing is written here: this only tells whether that text comes out
// whole, with an address and nothing left in [BRACKETS], so the ask bar calls it written when the pages do
// (tests/ui/made-cases.json holds both to it).

/// `[FIRST NAME]`: what still has to be filled in. `any`: one capital or a space is enough, as the pages ask of a sentence they quote.
fn has_gap(t: &str, any: bool) -> bool {
    let caps = |g: &str| g.chars().all(|c| c.is_ascii_uppercase() || c == ' ');
    t.split('[').skip(1).any(|p| p.split_once(']').is_some_and(|(g, _)| caps(g) && if any { !g.is_empty() } else { g.len() > 1 && !g.starts_with(' ') }))
}

/// A text to copy under a job of the plan, with the address over it.
struct Copied {
    text: String,
    to: String,
    /// An address or a subject stands over it.
    mail: bool,
    move_id: Option<String>,
}

fn address(v: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !v.contains(char::is_whitespace) && v.rsplit_once('.').is_some_and(|(b, end)| !end.is_empty() && end.chars().all(word) && b.char_indices().any(|(i, c)| c == '@' && i > 0 && i + 1 < b.len()))
}

/// Every text to copy of a page, as `helpParts` and `mailOf` in ui/lib/help.js read them.
fn copied(page: &Page) -> Vec<Copied> {
    let lines: Vec<&str> = page.text.lines().collect();
    let code = in_code(&lines);
    let mut out = Vec::new();
    for (n, raw) in lines.iter().enumerate() {
        if code[n] || raw.starts_with(char::is_whitespace) || mark_at(raw).is_none() {
            continue;
        }
        let under: Vec<String> = lines[n + 1..].iter().take_while(|l| l.is_empty() || l.starts_with(char::is_whitespace)).map(|l| l.replace('\t', "  ")).collect();
        let Some(end) = under.iter().rposition(|l| !l.trim().is_empty()) else { continue };
        let dent = under[..=end].iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min().unwrap_or(0);
        let own: Vec<&str> = under[..=end].iter().map(|l| l.get(dent..).unwrap_or("")).collect();
        let (mut to, mut subject, mut i) = (String::new(), false, 0);
        let mut put = |body: Vec<String>, to: &mut String, subject: &mut bool| {
            let text = body.join("\n").trim_start_matches('\n').trim_end().to_owned();
            if !text.is_empty() {
                out.push(Copied { text, mail: !to.is_empty() || *subject, to: std::mem::take(to), move_id: move_in(raw).map(str::to_owned) });
                *subject = false;
            }
        };
        while i < own.len() {
            let l = own[i].trim_start();
            if l.starts_with("```") {
                let body: Vec<String> = own[i + 1..].iter().take_while(|l| !l.trim_start().starts_with("```")).map(|l| (*l).to_owned()).collect();
                i += body.len() + 1;
                put(body, &mut to, &mut subject);
            } else if l.starts_with('>') {
                let quote: Vec<&str> = own[i..].iter().copied().take_while(|l| l.trim_start().starts_with('>')).collect();
                i += quote.len() - 1;
                let line = |l: &&str| plainly(without_notes(l, true).trim_start().strip_prefix('>').map_or("", |t| t.strip_prefix(' ').unwrap_or(t)));
                put(quote.iter().map(line).collect(), &mut to, &mut subject);
            } else {
                let bare = l.strip_prefix("**").unwrap_or(l);
                let field = |name: &str| bare.strip_prefix(name).map(|v| v.strip_prefix("**").unwrap_or(v)).filter(|v| v.starts_with(char::is_whitespace)).map(str::trim).filter(|v| !v.is_empty());
                if let Some(v) = field("To:").filter(|v| address(v)) {
                    to = v.to_owned();
                } else if field("Subject:").is_some() {
                    subject = true;
                }
            }
            i += 1;
        }
    }
    out
}

/// How the owner signs: a short last line that begins with a capital and does not end a sentence.
fn last_line(t: &str) -> &str {
    let l = t.trim().rsplit('\n').next().unwrap_or("").trim();
    let ok = l.chars().count() <= 40 && l.starts_with(char::is_uppercase) && !l.ends_with(['.', '?', '!', ':', ',', ']']);
    if ok { l } else { "" }
}

/// "Hi Odalie" at the start of a mail gives the name.
fn named(t: &str) -> Option<String> {
    let rest = ["Hi", "Hello", "Hey", "Dear"].iter().find_map(|w| t.strip_prefix(w)).filter(|r| r.starts_with(char::is_whitespace))?.trim_start();
    let name: String = rest.chars().take_while(|c| c.is_alphabetic() || ['\'', '’', '-'].contains(c)).collect();
    (rest.starts_with(char::is_uppercase) && name.chars().count() > 1).then_some(name)
}

/// A line that only greets: "Hi there," or "Good morning,".
fn greets(l: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let plain = ["Hi", "Hello", "Hey", "Dear"].iter().filter_map(|w| l.strip_prefix(w)).find(|r| !r.starts_with(word));
    let good = l.strip_prefix("Good ").filter(|r| r.starts_with(word)).map(|r| r.trim_start_matches(word));
    plain.or(good).is_some_and(|r| r.ends_with(',') && r.chars().count() <= 41 && !r.contains('\n'))
}

/// Money as the pages write it (`cash` in ui/lib/money/format.js): "€7,500", "SAR 300", "€12.50".
fn cash(v: f64, currency: &str) -> String {
    let c = currency.trim();
    let sign = match c.to_uppercase().as_str() {
        "" => String::new(),
        "USD" => "$".into(),
        "EUR" => "€".into(),
        "GBP" => "£".into(),
        "JPY" => "¥".into(),
        "INR" => "₹".into(),
        up if up.len() > 1 && c.chars().all(|x| x.is_ascii_alphabetic()) => format!("{up} "),
        _ => c.to_owned(),
    };
    let a = v.abs();
    let s = if a < 1000.0 && (a * 100.0).round() as i64 % 100 != 0 {
        format!("{a:.2}")
    } else {
        let digits = format!("{}", a.round() as u64);
        let mut s = String::new();
        for (i, d) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                s.push(',');
            }
            s.push(d);
        }
        s
    };
    format!("{}{sign}{s}", if v < 0.0 && s != "0" { "-" } else { "" })
}

/// Every amount of money a sentence names: "€7,500", "SAR 300", "$5".
fn amounts(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let sym = |x: char| matches!(x, '€' | '$' | '£');
    let word = |x: char| x.is_ascii_alphanumeric() || x == '_';
    let (mut out, mut i) = (Vec::new(), 0);
    while i < c.len() {
        let code = (i == 0 || !word(c[i - 1])) && i + 3 < c.len() && c[i..i + 3].iter().all(char::is_ascii_uppercase) && c[i + 3].is_whitespace();
        let lead = if sym(c[i]) { i + 1 } else if code { i + 4 } else { 0 };
        let first = lead + usize::from(c.get(lead).is_some_and(|x| x.is_whitespace()));
        if lead == 0 || !c.get(first).is_some_and(char::is_ascii_digit) {
            i += 1;
            continue;
        }
        let mut end = first + 1;
        while c.get(end).is_some_and(|x| x.is_ascii_digit() || *x == '.' || *x == ',') {
            end += 1;
        }
        while end > first + 1 && !c[end - 1].is_ascii_digit() {
            end -= 1;
        }
        // One digit alone only counts right after a sign.
        if end == first + 1 && !sym(c[i]) {
            i += 1;
            continue;
        }
        out.push(c[i..end].iter().collect());
        i = end;
    }
    out
}

/// "agreement" or "invoice" when `m`, a step of Money after a yes, has its whole mail made: then it is written, and its minutes say
/// nothing. `money` is what GET /money says.
pub fn made_ready(m: &serde_json::Value, money: &serde_json::Value, pages: &[Page]) -> Option<&'static str> {
    let kind = ["agreement", "invoice"].into_iter().find(|k| m["collect"] == *k)?;
    let list = |k: &str| money[k].as_array().into_iter().flatten();
    let deal = list("deals").find(|d| d["id"].is_string() && d["id"] == m["deal"])?;
    let all: Vec<Copied> = pages.iter().flat_map(copied).collect();
    let mut signs: Vec<(&str, usize)> = Vec::new();
    for l in all.iter().filter(|c| c.mail).map(|c| last_line(&c.text)).filter(|l| !l.is_empty()) {
        match signs.iter_mut().find(|s| s.0 == l) {
            Some(s) => s.1 += 1,
            None => signs.push((l, 1)),
        }
    }
    let sign = signs.iter().fold(("", 0), |best, s| if s.1 > best.1 { *s } else { best }).0;
    let ids: HashSet<&str> = list("moves").filter(|x| x["deal"] == deal["id"]).filter_map(|x| x["id"].as_str()).collect();
    let own: Vec<&Copied> = all.iter().filter(|c| c.move_id.as_deref().is_some_and(|id| ids.contains(id))).collect();
    let offer = own.iter().rev().find(|c| c.mail).map_or("", |c| c.text.as_str());
    let to = own.iter().rev().map(|c| c.to.as_str()).find(|t| !t.is_empty())?;
    let first = offer.split('\n').next().unwrap_or("").trim();
    let hello = own.iter().find_map(|c| named(&c.text)).map(|n| format!("Hi {n},")).or_else(|| greets(first).then(|| first.to_owned()))?;
    let name = deal["name"].as_str().unwrap_or("");
    let topic = name.split_once([',', ':']).map_or(String::new(), |(_, rest)| rest.replace(':', ",").trim().to_owned());
    let stream = list("streams").find(|s| s["id"].is_string() && s["id"] == deal["stream"]).filter(|s| s["kind"] == "product" && !topic.is_empty());
    let work = format!("{} {topic}", stream.and_then(|s| s["name"].as_str()).unwrap_or(""));
    if sign.is_empty() || [to, hello.as_str(), sign, work.as_str()].iter().any(|t| has_gap(t, false)) {
        return None;
    }
    let right: Vec<String> = ["mrr", "once"].iter().filter_map(|k| deal[*k].as_f64()).map(|v| cash(v, money["goal"]["currency"].as_str().unwrap_or(""))).collect();
    if kind == "invoice" {
        return (!right.is_empty()).then_some(kind);
    }
    // What was offered, in the owner's own sentences: no greeting, no question, no thanks, and no amount that is not the deal's.
    let body = offer.split('\n').filter(|l| !l.trim().is_empty() && !greets(l.trim()) && l.trim() != last_line(offer)).collect::<Vec<_>>().join(" ");
    let mut sentences = vec![String::new()];
    let mut ended = false;
    for c in body.chars() {
        if c.is_whitespace() && ended {
            sentences.push(String::new());
        } else if !(c.is_whitespace() && sentences.last().is_some_and(String::is_empty)) {
            sentences.last_mut().unwrap().push(c);
            ended = matches!(c, '.' | '!' | '?');
        }
    }
    let polite = |s: &str| ["thank", "thanks", "good morning", "good day", "as promised"].iter().any(|w| s.get(..w.len()).is_some_and(|p| p.eq_ignore_ascii_case(w)) && !s[w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
    let said = sentences.iter().map(|s| s.trim()).any(|s| s.chars().count() > 11 && !s.ends_with('?') && !has_gap(s, true) && !polite(s) && amounts(s).iter().all(|a| right.contains(a)));
    // "Shall we start on 4 January?" gives the day.
    let start = body.char_indices().filter(|(i, _)| *i == 0 || !body[..*i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')).find_map(|(i, _)| {
        let rest = &body[i..];
        let after = ["start on ", "start from "].iter().find_map(|w| rest.get(..w.len()).filter(|p| p.eq_ignore_ascii_case(w)).map(|_| &rest[w.len()..]))?;
        let day = &after[..after.find(['?', '.', '\n'])?];
        (!day.is_empty() && after[day.len()..].starts_with('?')).then_some(day)
    })?;
    (!has_gap(start, false) && (said || (!work.trim().is_empty() && !right.is_empty()))).then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same cases the pages are held to (tests/ui/one-fact.test.mjs): what they call written after a yes, the ask bar does too.
    #[test]
    fn made_text_is_written_when_the_pages_say_so() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../tests/ui/made-cases.json")).unwrap();
        assert!(cases.len() > 8);
        for c in cases {
            let pages: Vec<Page> = c["pages"].as_array().unwrap().iter().map(|p| page(p["id"].as_str().unwrap(), p["text"].as_str().unwrap().as_bytes(), 0)).collect();
            let first = next_up(&pages, &c["money"], c["today"].as_str().unwrap()).into_iter().next().unwrap();
            let stands = crate::ready::of(&first.title, first.mail, first.written, first.project.as_deref(), &json!({}));
            assert_eq!(stands.map_or("", |r| r.is.name()), c["is"], "{}", c["what"]);
            assert_eq!(first.minutes.is_none(), c["is"] != "", "{}", c["what"]);
        }
        assert_eq!([cash(7500.0, "EUR"), cash(12.5, "usd"), cash(300.0, "SAR"), cash(1234567.0, "")], ["€7,500", "$12.50", "SAR 300", "1,234,567"]);
        assert_eq!(amounts("It is €1,200 a month, SAR 300 once and $5."), ["€1,200", "SAR 300", "$5"]);
    }

    /// The same cases the screens are held to (tests/ui/one-next.test.mjs).
    #[test]
    fn the_next_step_is_the_one_every_screen_shows() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../tests/ui/next-cases.json")).unwrap();
        for c in cases.as_array().unwrap() {
            let mut p = page("week", c["plan"].as_str().unwrap().as_bytes(), 0);
            p.skipped = c["skipped"].as_array().into_iter().flatten().map(|n| Skipped { line: n.as_u64().unwrap() as usize, until: None }).collect();
            let got: Vec<_> = next_up(&[p], &c["money"], c["today"].as_str().unwrap()).into_iter().map(|n| json!([n.kind, n.title, n.project])).collect();
            assert_eq!(json!(got), c["next"], "{}", c["what"]);
        }
    }

    use std::sync::atomic::{AtomicU32, Ordering};

    struct Lib(PathBuf);

    impl Lib {
        fn new() -> Lib {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("arqab-plan-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("plan")).unwrap();
            Lib(dir)
        }
        fn put(&self, name: &str, text: impl AsRef<[u8]>) {
            std::fs::write(self.0.join("plan").join(name), text).unwrap();
        }
        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join("plan").join(name)).unwrap()
        }
        fn tick(&self, id: &str, line: usize, text: &str, done: bool) -> Result<Page, Refused> {
            check(&self.0, &Check { id: id.into(), line, text: text.into(), done, turn: Turn::default() })
        }
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pages_come_in_order_with_their_titles() {
        let l = Lib::new();
        l.put("week.md", "---\ntitle: This week\norder: 2\nkind: week\n---\n- [ ] Write to the Flourwhisk Guild\n");
        l.put("goal.md", "---\norder: 1\n---\n# Forty bakeries\r\nBy summer.\r\n");
        l.put("later.md", "No heading here.\n");
        l.put("notes.txt", "not a page");
        l.put("week.md.bak", "an old copy");
        std::fs::create_dir_all(l.0.join("plan/old.md")).unwrap();
        std::fs::create_dir_all(l.0.join("plan/sub")).unwrap();
        l.put("sub/deep.md", "# Deep");
        let all = list(&l.0).unwrap();
        assert_eq!(all.iter().map(|p| (p.id.as_str(), p.title.as_str())).collect::<Vec<_>>(), [("goal", "Forty bakeries"), ("week", "This week"), ("later", "later")]);
        assert_eq!((all[1].order, all[1].kind.as_deref(), all[2].order), (Some(2.0), Some("week"), None));
        assert_eq!(all[0].text, "# Forty bakeries\nBy summer.\n");
        assert!(all[0].updated > 0 && !all[0].cut);
        std::fs::remove_dir_all(l.0.join("plan")).unwrap();
        assert!(list(&l.0).unwrap().is_empty(), "no folder, no pages");
    }

    #[test]
    fn a_huge_page_is_cut_at_a_line_and_not_written() {
        let l = Lib::new();
        l.put("big.md", format!("- [ ] first\n{}", "é is two bytes long\n".repeat(20_000)));
        let p = list(&l.0).unwrap().remove(0);
        assert!(p.cut && p.text.len() <= MAX_BYTES && p.text.ends_with("long") && !p.text.contains('\u{fffd}'));
        assert!(matches!(l.tick("big", 1, "- [ ] first", true), Err(Refused::TooLarge)));
    }

    #[test]
    fn one_box_changes_and_nothing_else() {
        let l = Lib::new();
        let text = "\u{feff}---\r\ntitle: Week\r\n---\r\n# Week\r\n- [ ] Send the prices\r\n  * [x] Print the labels é\r\n- [ ] Send the prices";
        l.put("week.md", text);
        let p = l.tick("week", 2, "- [ ] Send the prices", true).unwrap();
        assert_eq!(p.text.lines().nth(1), Some("- [x] Send the prices"));
        assert_eq!(l.read("week.md"), text.replacen("[ ]", "[x]", 1));
        assert_eq!(l.read("week.md.bak"), text, "the version it replaced is kept");
        l.tick("week", 3, "  * [x] Print the labels é", false).unwrap();
        l.tick("week", 4, "- [ ] Send the prices", true).unwrap();
        assert_eq!(l.read("week.md"), text.replace("[ ]", "[?]").replace("[x]", "[ ]").replace("[?]", "[x]"));
        // Already as asked: fine, and not written again.
        l.tick("week", 4, "- [x] Send the prices", true).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(l.0.join("plan")).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["week.md", "week.md.bak"], "no temporary file left behind");
    }

    #[test]
    fn a_line_that_changed_or_is_no_task_is_refused() {
        let l = Lib::new();
        let text = "# Week\n- [ ] Send the prices\n- a plain line\n- [y] odd\n- [ ]glued\n";
        l.put("week.md", text);
        for (line, was) in [(1, "- [ ] Send the prices"), (2, "- [ ] Send the price"), (2, "- [x] Send the prices"), (2, "- [ ] Send the prices\n"), (0, ""), (99, "")] {
            assert!(matches!(l.tick("week", line, was, true), Err(Refused::Changed)), "{line} {was:?}");
        }
        for (line, was) in [(1, "# Week"), (3, "- a plain line"), (4, "- [y] odd"), (5, "- [ ]glued")] {
            assert!(matches!(l.tick("week", line, was, true), Err(Refused::NotATask)), "{was}");
        }
        assert_eq!(l.read("week.md"), text);
    }

    /// The same lines as in tests/ui/next.test.mjs.
    #[test]
    fn a_line_reads_as_the_app_reads_it() {
        let read = |line: &str| {
            let s = steps(&page("1", line.as_bytes(), 0)).remove(0);
            (s.title, s.words, s.minutes, s.move_id)
        };
        assert_eq!(
            read("- [ ] **Look for a reply from Fig & Co** in your inbox. C$900, sent 20 November. (10 min) <!-- move:fig-reply -->"),
            ("Look for a reply from Fig & Co".into(), "Look for a reply from Fig & Co in your inbox. C$900, sent 20 November.".into(), Some(10), Some("fig-reply".into()))
        );
        assert_eq!(read("- [ ] **Change the labels.** The list is below. (1.5 h)"), ("Change the labels".into(), "Change the labels. The list is below.".into(), Some(90), None));
        let long = read("- [ ] Send the follow-up: the text is on the Messages page, under number one, ready to paste. (15 min)");
        assert_eq!((long.0.as_str(), long.2), ("Send the follow-up", Some(15)));
        assert_eq!(read("- [ ] Pay C$1.50 to Mr. fig").0, "Pay C$1.50 to Mr. fig");
        assert_eq!(read("* [ ] See [the page](https://a.example) `now` (é)"), ("See the page now (é)".into(), "See the page now (é)".into(), None, None));
        assert_eq!((move_in("- [ ] x <!--move: a-b -->"), move_in("- [ ] x <!-- moved -->"), move_in("x <!-- a --> <!-- move:b")), (Some("a-b"), None, None));
        let p = page("1", b"```\n- [ ] in code\n```\n- [x] done\n- [ ] real", 0);
        assert_eq!(open_steps(&[p]).iter().map(|s| (s.line, s.title.as_str())).collect::<Vec<_>>(), [(5, "real")]);
        assert!(open_steps(&[]).is_empty());
    }

    #[test]
    fn a_ready_mail_is_told_from_one_to_write() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../tests/ui/mail-cases.json")).unwrap();
        assert!(cases.len() > 5);
        for c in cases {
            let page = page("1", c["text"].as_str().unwrap().as_bytes(), 0);
            assert_eq!(steps(&page)[0].mail, c["ready"], "{}", c["what"]);
        }
    }

    /// The page of tests/ui/help.test.mjs, in short.
    #[test]
    fn what_is_indented_is_help_and_no_job() {
        let l = Lib::new();
        let text = "- [ ] **Write to the bakery.** Short. (15 min) <!-- move:bakery -->\n\n  Each one gets **its own** mail.\n\n  Subject: Ovens\n\n  > Hi [NAME],\n\n  - [ ] not a job, only a step\n- [ ] Send a text\n  ```\n  Hi\n- [ ] Call\n\n  To: anna@bakery.example\n- [x] No help\nWords.\n  more\n";
        l.put("week.md", text);
        let all = steps(&list(&l.0).unwrap()[0]);
        assert_eq!(all.iter().map(|s| (s.title.as_str(), s.help.as_deref())).collect::<Vec<_>>(), [("Write to the bakery", Some("Each one gets its own mail.")), ("Send a text", None), ("Call", None), ("No help", None)]);
        assert_eq!(all[0].words, "Write to the bakery. Short.");
        // Its exact line can still be ticked.
        let p = l.tick("week", 9, "  - [ ] not a job, only a step", true).unwrap();
        assert_eq!(p.text, text.replace("[ ] not", "[x] not"));
    }

    #[test]
    fn notes_are_taken_out() {
        assert_eq!(without_notes("- [ ] a <!-- move:b -->\nc <!-- d -->", true), "- [ ] a\nc");
        assert_eq!(without_notes("- [ ] a <!--move:b-->\nc <!-- d --> <!-- open", false), "- [ ] a\nc <!-- d --> <!-- open");
        assert_eq!(without_notes("a <!-- open", true), "a <!-- open");
    }

    #[test]
    fn a_step_goes_there_and_back() {
        let l = Lib::new();
        let text = "- [x] a\n- [ ] b <!-- move:m -->\n";
        l.put("week.md", text);
        let step = open_steps(&list(&l.0).unwrap()).remove(0);
        let done = set(&l.0, &step, true).unwrap();
        assert_eq!(l.read("week.md"), text.replace("[ ]", "[x]"));
        assert!(set(&l.0, &step, true).unwrap_err().contains("has changed"));
        assert_eq!(set(&l.0, &done, false).unwrap(), step);
        assert_eq!(l.read("week.md"), text);
    }

    #[test]
    fn no_id_reaches_another_folder() {
        let l = Lib::new();
        l.put("week.md", "- [ ] a\n");
        std::fs::write(l.0.join("secret.md"), "- [ ] a\n").unwrap();
        let full = l.0.join("secret").display().to_string();
        for id in ["../secret", "..\\secret", "week.md", "plan/week", "./week", "week.md:x", "", ".", full.as_str()] {
            assert!(matches!(l.tick(id, 1, "- [ ] a", true), Err(Refused::Gone)), "{id}");
        }
        assert_eq!(std::fs::read_to_string(l.0.join("secret.md")).unwrap(), "- [ ] a\n");
    }

    #[test]
    fn a_ticked_line_closes_its_move_and_unticking_puts_it_back() {
        let l = Lib::new();
        let text = "- [ ] Send the price <!-- move:price -->\n- [ ] Second\n";
        let book = "[[moves]]\nid = \"price\"\ntitle = \"Send it\"\nstatus = \"doing\"\n";
        l.put("week.md", text);
        l.put("again.md", "- [ ] The same work <!-- move:price -->\n```\n- [ ] only text <!-- move:price -->\n```\n");
        std::fs::write(l.0.join("money.toml"), book).unwrap();
        let state = || money::stands(&l.0)["price"].state;
        let p = l.tick("week", 1, "- [ ] Send the price <!-- move:price -->", true).unwrap();
        assert_eq!((p.text.as_str(), state()), (text.replacen("[ ]", "[x]", 1).as_str(), "done"));
        assert_eq!(l.read("again.md"), "- [x] The same work <!-- move:price -->\n```\n- [ ] only text <!-- move:price -->\n```\n");
        l.tick("week", 1, "- [x] Send the price <!-- move:price -->", false).unwrap();
        assert!(l.read("week.md") == text && l.read("again.md").starts_with("- [ ]") && std::fs::read_to_string(l.0.join("money.toml")).unwrap().contains("status = \"doing\""));
        // Money cannot be read: nothing is changed.
        std::fs::write(l.0.join("money.toml"), "[[moves").unwrap();
        let e = l.tick("week", 1, "- [ ] Send the price <!-- move:price -->", true).unwrap_err().say();
        assert!(e.contains("both stay as they were") && l.read("week.md") == text, "{e}");
        l.tick("week", 2, "- [ ] Second", true).unwrap();
    }

    #[test]
    fn an_undo_that_overtakes_its_tick_leaves_the_line_open() {
        let l = Lib::new();
        l.put("week.md", "- [ ] One\n- [ ] Two\n");
        let press = |text: &str, done, id: &str, undoes: Option<&str>| check(&l.0, &Check { id: "week".into(), line: 1, text: text.into(), done, turn: Turn { id: Some(id.into()), undoes: undoes.map(str::to_owned) } });
        press("- [x] One", false, "plan-undo-1", Some("plan-tick-1")).unwrap();
        press("- [ ] One", true, "plan-tick-1", None).unwrap();
        assert_eq!(l.read("week.md"), "- [ ] One\n- [ ] Two\n");
        // In the usual order both are done, and a second copy of the tick changes nothing.
        press("- [ ] One", true, "plan-tick-2", None).unwrap();
        press("- [ ] One", true, "plan-tick-2", None).unwrap();
        assert!(l.read("week.md").starts_with("- [x] One"));
        press("- [x] One", false, "plan-undo-2", Some("plan-tick-2")).unwrap();
        assert!(l.read("week.md").starts_with("- [ ] One"));
    }
}
