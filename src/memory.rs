//! The brain: memories, recall with sources, the thread graph and rule-based insights.
//!
//! A memory is one Markdown file in `<library>/brain/`, so it can be read and
//! edited without Arqab. Decisions (`plans/DECISIONS.md`) and the memory files
//! Claude keeps for itself are shown next to them, read-only and never copied.
//! Nothing here calls a model: answers are excerpts with their source.

use crate::web::{bad, blocking, effective_projects, ApiResult, App, Shared};
use crate::{briefs, frontmatter, plan};
use anyhow::{anyhow, Context, Result};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Instant, SystemTime};

const KINDS: [&str; 6] = ["fact", "decision", "idea", "lesson", "question", "goal"];
const FILE_KEYS: [&str; 7] = ["title", "kind", "project", "tags", "pinned", "created", "updated"];
const DAY: i64 = 86_400;
const MAX_BODY: usize = 100_000;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/brain/memories", get(get_memories))
        .route("/brain/memory", get(get_memory).post(post_memory))
        .route("/brain/forget", post(post_forget))
        .route("/brain/looked", post(post_looked))
        .route("/brain/read", post(post_read))
        .route("/brain/ask", get(get_ask))
        .route("/brain/graph", get(get_graph))
        .route("/brain/insights", get(get_insights))
}

// ---------------------------------------------------------------- the memory

#[derive(Debug, Clone, Serialize)]
struct Memory {
    id: String,
    kind: String,
    title: String,
    body: String,
    project: Option<String>,
    tags: Vec<String>,
    source: Source,
    created: Option<i64>,
    updated: Option<i64>,
    pinned: bool,
    editable: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
struct Source {
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    href: Option<String>,
    path: Option<String>,
}

/// The id is the file name and may come from a request, so this is what keeps
/// a request inside the brain folder: lower-case letters, digits and `-` only.
fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    if b.len() <= 64 {
        return briefs::valid_slug(id);
    }
    b.len() <= 100 && b[0] != b'-' && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

fn brain_dir(library: &Path) -> PathBuf {
    library.join("brain")
}

fn memory_path(library: &Path, id: &str) -> Result<PathBuf> {
    anyhow::ensure!(valid_id(id), "that is not a memory id");
    Ok(brain_dir(library).join(format!("{id}.md")))
}

fn hash(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// `2026-12-06T18:30:00Z`: readable in the file, and reads back exactly.
fn stamp(t: i64) -> String {
    let s = t.rem_euclid(DAY);
    format!("{}T{:02}:{:02}:{:02}Z", briefs::date(t), s / 3600, s / 60 % 60, s % 60)
}

/// Unix seconds for a date with or without a time after it.
fn parse_when(s: &str) -> Option<i64> {
    let days = briefs::parse_date(s)?;
    let part = |r: std::ops::Range<usize>, max: i64| s.trim().get(r).and_then(|x| x.parse::<i64>().ok()).filter(|n| (0..max).contains(n)).unwrap_or(0);
    Some(days * DAY + part(11..13, 24) * 3600 + part(14..16, 60) * 60 + part(17..19, 60))
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let cut: String = s.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map(|(a, _)| a).filter(|a| a.len() > cut.len() / 2).unwrap_or(&cut);
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ', '(']))
}

fn first_sentence(text: &str) -> &str {
    let line = text.trim().lines().next().unwrap_or("");
    // A full stop inside an open quote does not end the sentence around it.
    let whole = |i: usize| line[..i].matches('"').count() % 2 == 0;
    let end = line.match_indices(['.', '?', '!']).find(|(i, m)| line[i + m.len()..].starts_with(' ') && *i > 12 && whole(*i)).map(|(i, m)| i + m.len());
    &line[..end.unwrap_or(line.len())]
}

// ---------------------------------------------------------------- secrets

const HIDDEN: &str = "[hidden]";

/// Replaces keys, tokens and passwords with `[hidden]`. Old chats hold real
/// ones, so everything quoted from anywhere goes through here.
///
/// Give it the whole text and cut afterwards: half a key may not look like one.
/// Search marks (\u{1}, \u{2}) inside a key do not hide it from this, and stay
/// paired in the result.
pub fn mask_secrets(text: &str) -> String {
    let mark = |c: char| matches!(c, '\u{1}' | '\u{2}');
    let plain: Cow<str> = if text.contains(mark) { Cow::Owned(text.replace(mark, "")) } else { Cow::Borrowed(text) };
    let spans = secret_spans(&plain);
    if spans.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let (mut at, mut next, mut open) = (0usize, 0usize, false);
    for c in text.chars() {
        while next < spans.len() && at >= spans[next].1 {
            next += 1;
        }
        let inside = next < spans.len() && at >= spans[next].0;
        match c {
            '\u{1}' if !inside && !open => {
                out.push(c);
                open = true;
            }
            '\u{2}' if open => {
                out.push(c);
                open = false;
            }
            '\u{1}' | '\u{2}' => {}
            _ => {
                if !inside {
                    out.push(c);
                } else if at == spans[next].0 {
                    if open {
                        out.push('\u{2}');
                        open = false;
                    }
                    out.push_str(HIDDEN);
                }
                at += c.len_utf8();
            }
        }
    }
    out
}

fn looks_secret(text: &str) -> bool {
    !secret_spans(text).is_empty()
}

/// Every string in an answer, except the ones that are addresses.
pub(crate) fn mask_json(v: &mut Value) {
    match v {
        Value::String(s) => {
            if looks_secret(&s.replace(['\u{1}', '\u{2}'], "")) {
                *s = mask_secrets(s);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(mask_json),
        Value::Object(o) => o.iter_mut().filter(|(k, _)| !matches!(k.as_str(), "id" | "href" | "path" | "trash" | "a" | "b")).for_each(|(_, v)| mask_json(v)),
        _ => {}
    }
}

/// Where the secrets are, in order and without overlaps.
fn secret_spans(text: &str) -> Vec<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let mut spans = Vec::new();
    url_passwords(text, &mut spans);
    known_keys(text, &mut spans);
    labelled(text, &lower, &mut spans);
    long_words(text, &lower, &mut spans);
    for (i, _) in text.match_indices("-----BEGIN ") {
        if text[i..].lines().next().is_some_and(|l| l.contains("PRIVATE KEY")) {
            let end = text[i..].find("-----END ").map(|n| i + n).unwrap_or(text.len());
            spans.push((i, end));
        }
    }
    spans.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(l) if a < l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// `scheme://user:password@host`: both names go, the host stays.
fn url_passwords(text: &str, spans: &mut Vec<(usize, usize)>) {
    for (i, _) in text.match_indices("://") {
        let start = i + 3;
        let run = &text[start..];
        let run = &run[..run.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>')).unwrap_or(run.len())];
        let Some(at) = run.rfind('@') else { continue };
        match run[..at].find(':') {
            Some(colon) => {
                let after = run[colon + 1..at].trim_start_matches(|c: char| c.is_ascii_digit());
                // `localhost:3000/@name` is a port and a path; `site.com/a:b@c` is a path.
                let port = after.starts_with('/') && !run[colon + 1..].starts_with('/');
                if run[..colon].contains('/') || port || colon + 1 == at {
                    continue;
                }
            }
            // A token alone, but not `ssh://git@host` and not `site.com/@name`.
            None => {
                let name = &run[..at];
                if name.is_empty() || name.contains(['/', '?', '#']) || (name.len() <= 12 && name.bytes().all(|c| c.is_ascii_alphabetic())) || name.starts_with('[') {
                    continue;
                }
            }
        }
        spans.push((start, start + at));
    }
}

/// Keys that say what they are by how they start.
fn known_keys(text: &str, spans: &mut Vec<(usize, usize)>) {
    // Nothing else starts like these.
    const SURE: [&str; 28] = [
        "sk_live_", "sk_test_", "rk_live_", "rk_test_", "pk_live_", "whsec_", "sk-ant-", "sk-proj-", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-", "xoxe", "xapp-", "dop_v1_", "sbp_", "shpat_", "shpss_", "tvly-", "ya29.",
    ];
    // Ordinary names may start like these, so what follows must look random.
    const MAYBE: [&str; 10] = ["sk-", "rk_", "npm_", "hf_", "re_", "AIza", "AKIA", "ASIA", "eyJ", "SG."];
    let b = text.as_bytes();
    let run = |from: usize, dots: bool| {
        let n = b[from..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-') || (dots && **c == b'.')).count();
        // A full stop after the key ends the sentence, not the key.
        from + text[from..from + n].trim_end_matches('.').len()
    };
    for p in SURE {
        for (i, _) in text.match_indices(p) {
            let end = run(i + p.len(), p.ends_with('.'));
            if end - i - p.len() >= 8 {
                spans.push((i, end));
            }
        }
    }
    for p in MAYBE {
        for (i, _) in text.match_indices(p) {
            if i > 0 && (b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'-' | b'_')) {
                continue;
            }
            let end = run(i + p.len(), matches!(p, "eyJ" | "SG."));
            let rest = &text[i + p.len()..end];
            let ok = match p {
                "AKIA" | "ASIA" => rest.len() >= 12 && rest.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
                "eyJ" => rest.len() >= 17,
                "SG." => rest.len() >= 24 && rest.contains('.'),
                // One long piece with digits in it; `sk-learn-notes-2026` has only short ones.
                _ => rest.len() >= 16 && rest.split(['-', '_']).any(|w| w.len() >= 12 && w.bytes().any(|c| c.is_ascii_digit())),
            };
            if ok {
                spans.push((i, end));
            }
        }
    }
    // Telegram: the bot's number, a colon, 35 characters.
    for (i, _) in text.match_indices(':') {
        let digits = b[..i].iter().rev().take_while(|c| c.is_ascii_digit()).count();
        let end = run(i + 1, false);
        if (8..=12).contains(&digits) && (30..=50).contains(&(end - i - 1)) {
            spans.push((i - digits, end));
        }
    }
}

/// How much a name before a value gives away.
#[derive(Clone, Copy, PartialEq)]
enum Label {
    /// `password`, `DB_PASS`, `mot de passe`: nearly anything after it is one.
    Password,
    /// `pass`: also a test result and a round of work.
    Pass,
    Pin,
    /// `API_KEY`, `client_secret`, `token`.
    Key,
    /// `sort_key`, `sig`: only something random after it.
    Maybe,
    Cookie,
}

/// What kind of secret a name announces. `before` is the lowercase text in front of it.
fn label(word: &str, low: &str, before: &str) -> Option<Label> {
    let has = |parts: &[&str]| parts.iter().any(|p| low.contains(p));
    let ends = |parts: &[&str]| parts.iter().any(|p| low.ends_with(p));
    if has(&["secretar", "tokeniz", "tokenis", "passport", "passage"]) || ends(&["url", "uri", "page", "path", "file", "field", "length", "count", "input", "label", "type", "limit", "policy", "expiry", "ttl", "name", "_id", "-id"]) {
        return None;
    }
    let flat = low.trim_start_matches('-');
    if has(&["password", "passwd", "passphrase", "passcode"]) || ends(&["_pass", "-pass", "_pwd", "-pwd"]) || matches!(flat, "pwd" | "mdp") || (flat == "passe" && before.ends_with("mot de ")) {
        return Some(Label::Password);
    }
    match flat {
        "pass" => return Some(Label::Pass),
        "pin" => return Some(Label::Pin),
        "cookie" | "set-cookie" => return Some(Label::Cookie),
        "sig" | "signature" | "auth" => return Some(Label::Maybe),
        "key" | "keys" => {
            let kinds = ["api ", "access ", "private ", "secret ", "encryption ", "signing ", "master ", "license "];
            return kinds.iter().any(|k| before.ends_with(k)).then_some(Label::Key);
        }
        _ => {}
    }
    if has(&["secret", "token", "apikey", "api_key", "api-key", "credential", "private_key", "privatekey", "access_key", "accesskey", "authorization"]) {
        return Some(Label::Key);
    }
    if ends(&["_key", "-key"]) || word.ends_with("Key") {
        if ["primary", "foreign", "sort", "cache", "partition", "public", "group", "unique", "order", "composite"].iter().any(|k| low.contains(k)) {
            return None;
        }
        // ENCRYPTION_KEY is a setting; `row_key` may be anything.
        let loud = !word.bytes().any(|c| c.is_ascii_lowercase());
        return Some(if loud { Label::Key } else { Label::Maybe });
    }
    None
}

/// `password: x`, `API_KEY=x`, `"token": "x"`, `| Password | x |`, `--password x`,
/// `the password is x`, and the commands and headers that carry one.
fn labelled(text: &str, lower: &str, spans: &mut Vec<(usize, usize)>) {
    let b = text.as_bytes();
    let part = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-') || c >= 0x80;
    let skip = |mut at: usize, set: &[u8], most: usize| {
        let stop = at + most;
        while at < stop && b.get(at).is_some_and(|c| set.contains(c)) {
            at += 1;
        }
        at
    };
    let mut from = 0;
    while from < b.len() {
        if !part(b[from]) {
            from += 1;
            continue;
        }
        let start = from;
        while from < b.len() && part(b[from]) {
            from += 1;
        }
        let (word, low) = (&text[start..from], &lower[start..from]);
        if let Some((a, z)) = command_secret(text, lower, start, from) {
            spans.push((a, z));
            continue;
        }
        let Some(kind) = label(word, low, &lower[..start]) else { continue };
        let mut at = from;
        // "Password (admin): x"
        if text[at..].starts_with(" (") {
            if let Some(n) = b[at..].iter().take(40).position(|c| *c == b')') {
                at += n + 1;
            }
        }
        for more in [" key", " value"] {
            if lower[at..].starts_with(more) {
                at += more.len();
            }
        }
        at = skip(at, b"\"'`*\\]) ", 5);
        let mut said = false;
        let mut strict = false;
        let mut cell = false;
        match b.get(at) {
            Some(c @ (b':' | b'=')) => {
                strict = *c == b'=';
                at += 1;
                // `::` and `==` are code, `=>` and `:=` are assignments, `://` is an address.
                match (*c, b.get(at)) {
                    (b':', Some(b':')) | (b'=', Some(b'=')) => continue,
                    (b':', Some(b'/')) if b.get(at + 1) == Some(&b'/') => continue,
                    (_, Some(b'>' | b'=')) => at += 1,
                    _ => {}
                }
            }
            Some(b'|') => {
                cell = true;
                at += 1;
            }
            _ if at == from => continue,
            _ if low.starts_with("--") => {
                strict = true;
                let next = &lower[at..];
                if next.starts_with('-') || ["flag", "option", "argument", "to ", "and ", "or ", "is ", "if ", "when ", "prompt", "for ", "on ", "in "].iter().any(|w| next.starts_with(w)) {
                    continue;
                }
            }
            _ => {
                said = true;
                for verb in ["is ", "was ", "to ", "est "] {
                    if lower[at..].starts_with(verb) {
                        at += verb.len();
                        break;
                    }
                }
            }
        }
        at = if kind == Label::Password && !said { skip(at, b" *\t\r\n", 8) } else { skip(at, b" *\t", 8) };
        if kind == Label::Cookie {
            let end = at + b[at..].iter().position(|c| matches!(c, b'"' | b'\'' | b'\n' | b'\r')).unwrap_or(b.len() - at);
            if !said && !cell && text[at..end].contains('=') {
                spans.push((at, end));
            }
            continue;
        }
        // Authorization: Basic x
        for scheme in ["bearer ", "basic ", "token ", "digest "] {
            if lower[at..].starts_with(scheme) {
                at = skip(at + scheme.len(), b" ", 8);
                strict = true;
            }
        }
        let (a, z, quoted) = value_at(text, at, kind == Label::Password);
        let value = &text[a..z];
        if value.is_empty() {
            continue;
        }
        let rest = text[z..].lines().next().unwrap_or("").split_whitespace().filter(|w| w.bytes().any(|c| c.is_ascii_alphanumeric())).count();
        // "DB_PASSWORD PASS=x": the second name speaks for its own value.
        let named = value.split_once('=').is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphabetic() || c == b'_'));
        let hit = if said && named {
            false
        } else if said || cell {
            match kind {
                Label::Password => like_password(value) && !(low.ends_with('s') && said) || (value.len() >= 6 && value.bytes().all(|c| c.is_ascii_digit())),
                Label::Pin => (4..=8).contains(&value.len()) && value.bytes().all(|c| c.is_ascii_digit()) && lower[..a].trim_end().ends_with("is"),
                Label::Key => value.len() >= 6 && like_password(value) && (cell || quoted || lower[..a].trim_end().ends_with(" is") || random(value)),
                _ => false,
            }
        } else {
            secret_value(value, kind, strict || quoted, low.ends_with("tokens"), rest)
        };
        if hit {
            spans.push((a, z));
            from = from.max(z);
        }
    }
    for (i, _) in lower.match_indices("bearer ") {
        let at = i + 7;
        let n = b[at..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'~' | b'+' | b'/' | b'=')).count();
        if n >= 8 && b[at..at + n].iter().any(u8::is_ascii_digit) {
            spans.push((at, at + n));
        }
    }
}

/// Where the value that starts at `at` begins and ends, and whether it is in quotes.
fn value_at(text: &str, mut at: usize, password: bool) -> (usize, usize, bool) {
    let b = text.as_bytes();
    while b.get(at) == Some(&b'\\') {
        at += 1;
    }
    if let Some(q) = b.get(at).copied().filter(|c| matches!(c, b'"' | b'\'' | b'`')) {
        at += 1;
        let n = b[at..].iter().position(|c| *c == q || *c == b'\n').unwrap_or(b.len() - at);
        return (at, at + text[at..at + n].trim_end_matches('\\').len(), true);
    }
    let stop = |c: char| c.is_whitespace() || matches!(c, '"' | '`' | '&' | '|' | '<') || (!password && matches!(c, '\'' | ',' | ';' | ')' | ']' | '}'));
    // `<placeholder>` starts with a stop: then there is no value.
    let run = &text[at..at + text[at..].find(stop).unwrap_or(text.len() - at)];
    // A password may hold any of these, but at its end they belong to the sentence.
    (at, at + run.trim_end_matches(['.', '*', ',', ';', ')', ']', '}', '\'', '\\', '!', '?', ':']).len(), false)
}

/// Secrets that commands take without naming them: `curl -u a:b`, `mysql -pX`,
/// `sshpass -p X`, `redis-cli -a X`. `start..end` is one word of the text.
fn command_secret(text: &str, lower: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let word = &text[start..end];
    if !word.starts_with('-') {
        return None;
    }
    let line = &lower[lower[..start].rfind('\n').map_or(0, |i| i + 1)..start];
    let named = |c: &str| mentions(line, c) > 0;
    let next = end + text[end..].len() - text[end..].trim_start_matches(' ').len();
    let after = |at: usize| {
        let (a, z, _) = value_at(text, at, true);
        (z > a && !text[a..z].starts_with(['[', '$', '-'])).then_some((a, z))
    };
    if matches!(word, "-u" | "--user" | "--proxy-user") && (named("curl") || named("wget") || named("http")) && next > end {
        return after(next).filter(|(a, z)| text[*a..*z].split_once(':').is_some_and(|(_, p)| !p.is_empty()));
    }
    let glued = |min: usize| word.len() > min && word.starts_with("-p") && !lower[start..end].starts_with("-port");
    if ["mysql", "mysqldump", "mysqladmin", "mariadb"].iter().any(|c| named(c)) {
        let quote = word == "-p" && text[end..].starts_with(['"', '\'']);
        return if glued(2) { after(start + 2) } else if quote { after(end) } else { None };
    }
    if named("sshpass") && word.starts_with("-p") && !named("ssh") {
        return if word == "-p" { after(next) } else { after(start + 2) };
    }
    if named("redis-cli") && word == "-a" {
        return after(next);
    }
    None
}

/// A word nobody would write in a sentence: letters with digits or odd signs among them.
fn like_password(v: &str) -> bool {
    const KNOWN: [&str; 14] = ["sha", "md5", "oauth2", "bcrypt", "argon2", "base64", "pbkdf2", "scrypt", "1password", "2fa", "utf", "http", "aes", "[hidden"];
    let low = v.to_lowercase();
    let version = low.strip_prefix('v').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    let digit = v.bytes().any(|c| c.is_ascii_digit());
    let mail = v.split_once('@').is_some_and(|(_, host)| host.contains('.'));
    let odd = !mail && v.contains(['!', '#', '$', '%', '^', '&', '*', '@', '~', '+', '=']);
    v.chars().count() >= 6 && !version && v.chars().any(char::is_alphabetic) && (digit || odd) && !KNOWN.iter().any(|k| low.starts_with(k)) && !v.starts_with(['[', '<', '{'])
}

/// 24 or more mixed letters and digits, or 32 or more hex digits.
fn random(w: &str) -> bool {
    const IDS: [&str; 14] = ["toolu_", "msg_", "req_", "price_", "prod_", "cus_", "acct_", "evt_", "sess_", "run_", "asst_", "thread_", "call_", "agent-"];
    let b = w.as_bytes();
    let digits = b.iter().filter(|c| c.is_ascii_digit()).count();
    let mixed = b.len() >= 24 && digits >= 3 && b.iter().any(u8::is_ascii_uppercase) && b.iter().any(u8::is_ascii_lowercase);
    let hex = b.len() >= 32 && b.iter().all(u8::is_ascii_hexdigit);
    (mixed || hex) && !IDS.iter().any(|p| w.starts_with(p))
}

/// Whether what follows `label:` or `label=` is the secret itself, not a type, a variable
/// or the rest of a sentence. `rest` counts the words after it on the line.
fn secret_value(v: &str, kind: Label, strict: bool, plural: bool, rest: usize) -> bool {
    let digit = v.bytes().any(|c| c.is_ascii_digit());
    let letter = v.chars().any(char::is_alphabetic);
    let long = v.chars().count();
    match kind {
        Label::Pin => return (4..=8).contains(&long) && !letter && v.bytes().all(|c| c.is_ascii_digit()),
        Label::Maybe => return long >= 8 && digit && letter && !v.starts_with(['$', '[', '<', '{', '/']),
        Label::Pass if !strict => return like_password(v),
        _ => {}
    }
    let password = matches!(kind, Label::Password | Label::Pass);
    if long < if password { 4 } else { 6 } || v.starts_with(['<', '{', '[', '…']) || v.starts_with("http://") || v.starts_with("https://") {
        return false;
    }
    if let Some(name) = v.strip_prefix('$') {
        // `$DB_PASS`, `${X}`, `$(cat x)`, `$env:X`, `$password` are read from elsewhere.
        let var = name.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_');
        let low = name.to_lowercase();
        let known = low.starts_with("env:") || ["pass", "secret", "token", "key"].iter().any(|w| low.contains(w));
        return !(var || known || name.starts_with(['{', '('])) && (password || digit);
    }
    if v.starts_with('/') {
        const ROOTS: [&str; 14] = ["/home", "/users", "/usr", "/etc", "/var", "/run", "/tmp", "/opt", "/api", "/app", "/mnt", "/srv", "/c/", "/d/"];
        let low = v.to_lowercase();
        return password && !v.bytes().all(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'-' | b'_' | b'.')) && !ROOTS.iter().any(|r| low.starts_with(r));
    }
    if v.starts_with(['(', '%', '&']) {
        return like_password(v);
    }
    if plural {
        // "tokens: 4096, tools: 12"
        return like_password(v);
    }
    if !digit {
        const CODE: [&str; 14] = ["string", "null", "none", "true", "false", "undefined", "required", "optional", "boolean", "number", "unknown", "missing", "str", "self"];
        let low = v.to_lowercase();
        // `cfg.token`, `new_token(`, `Option<String>`
        if CODE.contains(&low.as_str()) || v.contains('(') || (v.contains('.') && v.bytes().all(|c| c.is_ascii_alphabetic() || matches!(c, b'.' | b'_'))) {
            return false;
        }
    }
    let word = v.chars().skip(1).all(|c| c.is_lowercase() || c == '\'' || c == '’');
    if password {
        // "password: fixed on the login page"
        return strict || !word || long >= 12 || rest < 2;
    }
    if !letter {
        // `max_tokens = 4096`
        return false;
    }
    strict || !word || long >= 16 || rest == 0
}

/// Random words without a label of their own: very long ones always, shorter ones
/// (and plain hex) only when a secret was named just before. Commit hashes and ids stay.
fn long_words(text: &str, lower: &str, spans: &mut Vec<(usize, usize)>) {
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_ascii_alphanumeric() || c == '_', start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let w = &text[s..i];
                if w.len() >= 24 && random(w) {
                    let hex = w.bytes().all(|c| c.is_ascii_hexdigit());
                    if w.len() >= if hex { 48 } else { 30 } || named_before(&lower[floor(lower, s.saturating_sub(48))..s]) {
                        spans.push((s, i));
                    }
                }
                start = None;
            }
            _ => {}
        }
    }
}

fn named_before(near: &str) -> bool {
    let close = &near[floor(near, near.len().saturating_sub(16))..];
    if ["commit", "sha", "hash", "uuid", "session", "chat"].iter().any(|w| close.contains(w)) {
        return false;
    }
    ["password", "secret", "token", "apikey", "api_key", "credential"].iter().any(|w| near.contains(w)) || ["key", "auth", "bearer", "pass"].iter().any(|w| mentions(near, w) > 0)
}

// ---------------------------------------------------------------- reading files

type FileCache = HashMap<PathBuf, (SystemTime, u64, Arc<Vec<Memory>>)>;

fn file_cache() -> MutexGuard<'static, FileCache> {
    static CACHE: OnceLock<Mutex<FileCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Parses a file once per change. A file that is gone or unreadable has no memories.
fn cached(path: &Path, parse: fn(&Path, &str, i64) -> Vec<Memory>) -> Arc<Vec<Memory>> {
    let Some(meta) = std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() < 2_000_000) else {
        file_cache().remove(path);
        return Default::default();
    };
    let (mtime, size) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
    if let Some((m, s, list)) = file_cache().get(path) {
        if *m == mtime && *s == size {
            return list.clone();
        }
    }
    let Ok(bytes) = std::fs::read(path) else { return Default::default() };
    let secs = mtime.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let list = Arc::new(parse(path, &String::from_utf8_lossy(&bytes), secs));
    file_cache().insert(path.to_owned(), (mtime, size, list.clone()));
    list
}

fn markdown_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")))
        .collect();
    out.sort();
    out
}

/// One file in the brain folder. Every field may be missing: a note dropped in
/// by hand is a fact whose title is its first line.
fn parse_own(path: &Path, text: &str, mtime: i64) -> Vec<Memory> {
    // A note with a password in it is shown masked. It is read-only then: saving
    // what the screen shows would overwrite the real text.
    let masked = looks_secret(text);
    let text = if masked { Cow::Owned(mask_secrets(text)) } else { Cow::Borrowed(text) };
    let (meta, body) = frontmatter::parse(&text);
    let field = |k: &str| meta.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let ours = valid_id(stem);
    let body = body.trim();
    let title = field("title").map(str::to_owned).unwrap_or_else(|| {
        let line = first_sentence(body).trim_start_matches(['#', ' ', '-', '*']);
        clip(if line.is_empty() { stem } else { line }, 120)
    });
    vec![Memory {
        // A file name Arqab would not have chosen still shows, but only the owner's editor changes it.
        id: if ours { stem.to_owned() } else { format!("file-{:08x}", hash(stem)) },
        kind: field("kind").filter(|k| KINDS.contains(k)).unwrap_or("fact").to_owned(),
        title,
        body: body.to_owned(),
        project: field("project").filter(|p| briefs::valid_slug(p)).map(str::to_owned),
        tags: field("tags").map(split_tags).unwrap_or_default(),
        source: Source {
            kind: field("source_type").unwrap_or("you").to_owned(),
            title: field("source_title").map(str::to_owned),
            href: field("source_href").filter(|h| h.starts_with("#/")).map(str::to_owned),
            path: Some(path.display().to_string()),
        },
        created: field("created").and_then(parse_when).or(Some(mtime)),
        updated: field("updated").and_then(parse_when).or(Some(mtime)),
        pinned: field("pinned") == Some("true"),
        editable: ours && !masked,
    }]
}

fn split_tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in s.trim_matches(['[', ']']).split(',').map(|t| t.trim().trim_matches(['"', '\'', '#'])) {
        if !t.is_empty() && !out.iter().any(|o| o == t) && out.len() < 20 {
            out.push(t.to_owned());
        }
    }
    out
}

/// The first `2026-12-18` in a text.
fn date_in(s: &str) -> Option<i64> {
    s.char_indices().filter(|(_, c)| c.is_ascii_digit()).find_map(|(i, _)| briefs::parse_date(&s[i..])).map(|d| d * DAY)
}

/// `plans/DECISIONS.md`: every top-level bullet, and every paragraph that is not
/// a bullet, is one decision. Under "Open questions" they are questions.
fn parse_decisions(path: &Path, text: &str, mtime: i64) -> Vec<Memory> {
    let mut out: Vec<Memory> = Vec::new();
    let mut section = String::new();
    let mut item: Vec<&str> = Vec::new();
    let mut bullet = false;
    let mut flush = |section: &str, item: &mut Vec<&str>| {
        let body = item.join("\n").trim().to_owned();
        item.clear();
        // Struck through means the owner is done with it.
        if section.is_empty() || body.is_empty() || body.starts_with("~~") || looks_secret(&body) {
            return;
        }
        let question = section.to_lowercase().starts_with("open question");
        let flat = body.split_whitespace().collect::<Vec<_>>().join(" ").replace(['*', '`'], "");
        let when = date_in(first_sentence(&flat)).or_else(|| date_in(section));
        let name = section.split(" (").next().unwrap_or(section);
        let title = drop_dates(first_sentence(&flat));
        // The id follows the text, so it stays the same until the item is reworded.
        let id = format!("decision-{:08x}", hash(&format!("{name}\n{flat}")));
        if out.iter().any(|m| m.id == id) {
            return;
        }
        out.push(Memory {
            id,
            kind: if question { "question" } else { "decision" }.to_owned(),
            title: clip(&title, 140),
            body,
            project: None,
            tags: vec![name.to_owned()],
            source: Source { kind: "decision".into(), title: Some(section.to_owned()), href: None, path: Some(path.display().to_string()) },
            created: when,
            updated: when.or(Some(mtime)),
            pinned: false,
            editable: false,
        });
    };
    for line in text.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            flush(&section, &mut item);
            section = h.trim().to_owned();
            bullet = false;
        } else if line.starts_with("# ") {
            flush(&section, &mut item);
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            flush(&section, &mut item);
            bullet = true;
            item.push(rest);
        } else if line.trim().is_empty() {
            if !bullet {
                flush(&section, &mut item);
            }
        } else {
            if bullet && !line.starts_with([' ', '\t']) {
                flush(&section, &mut item);
                bullet = false;
            }
            item.push(if bullet { line.strip_prefix("  ").unwrap_or(line) } else { line });
        }
    }
    flush(&section, &mut item);
    out
}

/// "Logo (2026-12-18): x" reads better as "Logo: x"; the date has its own field.
fn drop_dates(s: &str) -> String {
    let mut out = s.to_owned();
    while let Some(i) = out.find(" (20") {
        match out[i..].find(')') {
            Some(n) if n <= 13 => out.replace_range(i..i + n + 1, ""),
            _ => break,
        }
    }
    out
}

/// A memory file Claude keeps for itself.
fn parse_agent(path: &Path, text: &str, mtime: i64) -> Vec<Memory> {
    if looks_secret(text) {
        return vec![];
    }
    let (meta, body) = frontmatter::parse(text);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("memory");
    let kind = if meta.get("type").is_some_and(|t| t == "feedback") { "lesson" } else { "fact" };
    let title = meta.get("description").or(meta.get("name")).filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| stem.replace(['-', '_'], " "));
    let when = meta.get("modified").and_then(|m| parse_when(m)).or(Some(mtime));
    vec![Memory {
        id: format!("agent-{:08x}", hash(&path.to_string_lossy())),
        kind: kind.to_owned(),
        title: clip(&title.replace("\\\"", "\""), 200),
        body: body.trim().to_owned(),
        project: None,
        tags: vec![],
        source: Source { kind: "agent-memory".into(), title: Some(format!("Claude's notes: {}", stem.replace(['-', '_'], " "))), href: None, path: Some(path.display().to_string()) },
        created: when,
        updated: when,
        pinned: false,
        editable: false,
    }]
}

// ---------------------------------------------------------------- projects

/// What the brain needs to know about one project.
#[derive(Debug, Clone, Default)]
struct Project {
    slug: String,
    name: String,
    /// `clients/paying`
    category: Option<String>,
    status: Option<String>,
    chats: i64,
    active_at: Option<i64>,
    /// Folders, as written or as indexed.
    paths: Vec<String>,
    /// Sorted by the owner or described in a brief, not just a folder that was found.
    known: bool,
}

impl Project {
    fn area(&self) -> Option<&str> {
        self.category.as_deref().and_then(|c| c.split('/').next())
    }

    fn is(&self, status: &str) -> bool {
        self.status.as_deref() == Some(status)
    }

    /// Work that can bring in money: services, clients and products.
    fn earns(&self) -> bool {
        self.area().is_some_and(earning)
    }

    /// The name without what is in brackets.
    fn short(&self) -> &str {
        let s = self.name.split(" (").next().unwrap_or("").trim();
        if s.is_empty() {
            &self.slug
        } else {
            s
        }
    }
}

fn earning(area: &str) -> bool {
    matches!(area, "services" | "clients" | "products")
}

fn load_projects(app: &App, c: &Connection) -> Result<Vec<Project>> {
    let (org, _) = app.organize();
    let text = |v: &Value| v.as_str().map(str::to_owned);
    Ok(effective_projects(app, c)?
        .iter()
        .filter(|p| p["hidden"] != json!(true))
        .filter_map(|p| {
            let slug = text(&p["slug"])?;
            let entry = org.projects.get(&slug);
            let mut paths: Vec<String> = text(&p["path"]).into_iter().collect();
            paths.extend(p["aliases"].as_array().into_iter().flatten().filter_map(|a| text(&a["path"])));
            paths.extend(entry.into_iter().flat_map(|e| e.paths.clone()));
            Some(Project {
                name: text(&p["name"]).unwrap_or_else(|| slug.clone()),
                category: text(&p["category"]),
                status: text(&p["status"]),
                chats: p["chats"].as_i64().unwrap_or(0),
                active_at: p["active_at"].as_i64().filter(|t| *t > 0),
                known: entry.is_some() || !p["brief"].is_null(),
                paths,
                slug,
            })
        })
        .collect())
}

/// The lowercase words a text would use to name a project (the same rule as the
/// old brain page): its slug, the slug with spaces, and its name up to a bracket.
fn name_terms(slug: &str, name: &str) -> Vec<String> {
    let head = name.split(['(', '+', '/', '[']).next().unwrap_or("").replace(['"', '\''], "");
    let mut out = Vec::new();
    for t in [slug.to_lowercase(), slug.replace('-', " ").to_lowercase(), head.trim().to_lowercase()] {
        if t.chars().count() >= 4 && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// How often `needle` appears in `hay` as whole words.
fn mentions(hay: &str, needle: &str) -> usize {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    hay.match_indices(needle).filter(|(i, m)| !word(hay[..*i].chars().next_back()) && !word(hay[i + m.len()..].chars().next())).count()
}

/// The one project a text names, or none when it names several or no project.
fn only_project(text: &str, projects: &[Project]) -> Option<String> {
    let text = text.to_lowercase();
    let mut hits = projects.iter().filter(|p| p.known && name_terms(&p.slug, &p.name).iter().any(|t| mentions(&text, t) > 0));
    let one = hits.next()?;
    hits.next().is_none().then(|| one.slug.clone())
}

/// Which project a Claude project folder (`C--Users-me-app`) belongs to: the
/// longest project folder it is, or sits in.
fn project_of_claude_folder(folder: &str, projects: &[Project], home: &str) -> Option<String> {
    let encode = |p: &str| -> String {
        let full = p.strip_prefix('~').map(|r| format!("{home}{r}")).unwrap_or_else(|| p.to_owned());
        full.trim_end_matches(['/', '\\']).to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
    };
    let folder = folder.to_lowercase();
    projects
        .iter()
        .flat_map(|p| p.paths.iter().map(move |path| (encode(path), p)))
        .filter(|(e, _)| e.len() > 4 && folder.strip_prefix(e.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('-')))
        .max_by_key(|(e, _)| e.len())
        .map(|(_, p)| p.slug.clone())
}

/// Everything the brain remembers: the owner's files, decisions, and Claude's own notes.
fn all_memories(library: &Path, claude_dir: &Path, projects: &[Project]) -> Vec<Memory> {
    let mut out: Vec<Memory> = Vec::new();
    for f in markdown_files(&brain_dir(library)) {
        out.extend(cached(&f, parse_own).iter().cloned());
    }
    for m in cached(&library.join("plans").join("DECISIONS.md"), parse_decisions).iter() {
        let mut m = m.clone();
        let section = m.source.title.clone().unwrap_or_default();
        m.project = only_project(&section, projects).or_else(|| only_project(&m.title, projects));
        out.push(m);
    }
    let home = crate::config::home().to_string_lossy().into_owned();
    let mut agent: Vec<(String, Memory)> = Vec::new();
    let mut folders: Vec<PathBuf> = std::fs::read_dir(claude_dir.join("projects")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    folders.sort();
    for folder in folders {
        let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let files = markdown_files(&folder.join("memory"));
        if files.is_empty() {
            continue;
        }
        let project = project_of_claude_folder(name, projects, &home);
        for f in files {
            let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_owned();
            if stem.eq_ignore_ascii_case("memory") {
                continue;
            }
            for m in cached(&f, parse_agent).iter() {
                let mut m = m.clone();
                m.project = project.clone();
                // The same note is saved again in every throw-away workspace: keep the newest.
                match agent.iter_mut().find(|(s, o)| *s == stem && o.project == m.project) {
                    Some((_, old)) if old.updated >= m.updated => {}
                    Some((_, old)) => *old = m,
                    None => agent.push((stem.clone(), m)),
                }
            }
        }
    }
    out.extend(agent.into_iter().map(|(_, m)| m));
    out.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated.cmp(&a.updated)));
    out
}

// ---------------------------------------------------------------- writing

#[derive(Deserialize, Default)]
struct MemoryIn {
    id: Option<String>,
    kind: Option<String>,
    title: Option<String>,
    body: Option<String>,
    project: Option<String>,
    tags: Option<Vec<String>>,
    pinned: Option<bool>,
    /// Where it came from: `{ type, title, href }`. Loose, so a wrong one is
    /// left out instead of losing the memory.
    source: Option<Value>,
}

type Refusal = (StatusCode, Json<Value>);

fn refuse(code: StatusCode, msg: &str) -> Refusal {
    (code, Json(json!({ "error": msg })))
}

fn broke(e: impl std::fmt::Display) -> Refusal {
    refuse(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
}

fn not_ours(id: &str) -> Refusal {
    if ["decision-", "agent-", "file-"].iter().any(|p| id.starts_with(p)) {
        bad("This one is kept in another file. Change it there.")
    } else {
        refuse(StatusCode::NOT_FOUND, "That memory is not here any more.")
    }
}

/// One writer at a time, so two saves cannot mix.
fn writing() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    file_cache().remove(path);
    Ok(())
}

/// Creates or updates one memory. A field left out of an update keeps its value,
/// and so does anything else someone wrote in the file's fields.
fn save_memory(library: &Path, m: MemoryIn, now: i64) -> Result<Memory, Refusal> {
    let _one = writing();
    let id = m.id.as_deref().map(str::trim).filter(|i| !i.is_empty());
    let (path, mut meta, old_body) = match id {
        Some(id) => {
            let path = memory_path(library, id).map_err(bad)?;
            if !path.is_file() {
                return Err(not_ours(id));
            }
            let text = std::fs::read_to_string(&path).map_err(broke)?;
            let (meta, body) = frontmatter::parse(&text);
            let body = body.trim().to_owned();
            (path, meta, body)
        }
        None => (PathBuf::new(), BTreeMap::new(), String::new()),
    };
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let body = m.body.as_deref().map(|b| b.trim().to_owned()).unwrap_or(old_body);
    let mut title = m.title.as_deref().map(one_line).unwrap_or_else(|| meta.get("title").cloned().unwrap_or_default());
    if title.is_empty() {
        title = clip(first_sentence(&body).trim_start_matches(['#', ' ', '-', '*']), 120);
    }
    if title.is_empty() {
        return Err(bad("Write something to remember first."));
    }
    if title.chars().count() > 300 || body.len() > MAX_BODY {
        return Err(bad("That is too long for one memory. Split it up."));
    }
    let kind = m.kind.as_deref().or(meta.get("kind").map(String::as_str)).unwrap_or("fact").to_owned();
    if !KINDS.contains(&kind.as_str()) {
        return Err(bad(format!("A memory is one of: {}.", KINDS.join(", "))));
    }
    if let Some(p) = m.project.as_deref() {
        let p = p.trim();
        if !p.is_empty() && !briefs::valid_slug(p) {
            return Err(bad("That is not a project slug."));
        }
        meta.insert("project".into(), p.to_owned());
    }
    if let Some(tags) = &m.tags {
        meta.insert("tags".into(), split_tags(&one_line(&tags.join(","))).join(", "));
    }
    if let Some(p) = m.pinned {
        meta.insert("pinned".into(), p.to_string());
    }
    if let Some((kind, title, href)) = m.source.as_ref().and_then(given_source) {
        meta.insert("source_type".into(), kind);
        meta.insert("source_title".into(), one_line(&title));
        meta.insert("source_href".into(), one_line(&href));
    }
    meta.insert("title".into(), title.clone());
    meta.insert("kind".into(), kind);
    meta.entry("created".into()).or_insert_with(|| stamp(now));
    meta.insert("updated".into(), stamp(now));
    meta.retain(|_, v| !v.is_empty());
    let text = frontmatter::render(&meta, &FILE_KEYS, &format!("{body}\n"));
    if looks_secret(&text) {
        return Err(bad("That looks like it holds a password or a key. Keep those in a password manager, not here."));
    }
    std::fs::create_dir_all(brain_dir(library)).map_err(broke)?;
    let path = if id.is_some() { path } else { new_path(library, &title, now).map_err(broke)? };
    write_atomic(&path, &text).map_err(broke)?;
    parse_own(&path, &text, now).pop().ok_or_else(|| broke("the memory could not be read back"))
}

/// Type, title and address of a source sent with a memory; nothing when it is not one Arqab knows.
fn given_source(s: &Value) -> Option<(String, String, String)> {
    let text = |k: &str| s[k].as_str().unwrap_or("").trim().to_owned();
    let (kind, href) = (text("type"), text("href"));
    (["you", "chat", "mission", "brief"].contains(&kind.as_str()) && (href.is_empty() || href.starts_with("#/"))).then(|| (kind, text("title"), href))
}

/// Date, a few words of the title, and a random end, so a folder listing reads well.
fn new_path(library: &Path, title: &str, now: i64) -> Result<PathBuf> {
    let mut slug = briefs::slugify(title);
    slug.truncate(40);
    let slug = slug.trim_end_matches('-');
    for _ in 0..20 {
        let end = rand::random::<u32>() & 0xf_ffff;
        let id = [briefs::date(now).as_str(), slug, &format!("{end:05x}")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
        let path = memory_path(library, &id)?;
        if !path.exists() {
            return Ok(path);
        }
    }
    Err(anyhow!("no free name for the memory"))
}

/// Moves the file to `brain/.trash`; nothing is ever deleted.
fn forget_memory(library: &Path, id: &str, now: i64) -> Result<PathBuf, Refusal> {
    let _one = writing();
    let path = memory_path(library, id).map_err(bad)?;
    if !path.is_file() {
        return Err(not_ours(id));
    }
    let trash = brain_dir(library).join(".trash");
    std::fs::create_dir_all(&trash).map_err(broke)?;
    let mut to = trash.join(format!("{id}.md"));
    let mut n = now;
    while to.exists() {
        to = trash.join(format!("{id}-{n}.md"));
        n += 1;
    }
    std::fs::rename(&path, &to).map_err(broke)?;
    file_cache().remove(&path);
    Ok(to)
}

// ---------------------------------------------------------------- words

const STOP: &str = " a about actually again all also am an and any anyone anything are as at be been being but by can could did do does doing done for from get give going gonna got had has have he her here him his how i if im in into is it its ive just know last let like many may me mine more most much must my need of on or our out please remember said say see she should show so some something still tell than that the their them then there these they thing things this those to today up us use want was we were what whats when where which who whom whose why will with would yet you your ";

pub(crate) fn is_stop(w: &str) -> bool {
    STOP.contains(&format!(" {w} "))
}

/// Folds plurals and -ing/-ed/-e endings, so "pricing", "prices" and "price" meet.
/// Only ever compared with other results of this function.
pub(crate) fn stem(w: &str) -> String {
    if !w.is_ascii() || w.bytes().any(|b| b.is_ascii_digit()) {
        return w.to_owned();
    }
    let mut s = w;
    let double = |s: &str| {
        let b = s.as_bytes();
        let n = b.len();
        n > 3 && b[n - 1] == b[n - 2] && !matches!(b[n - 1], b'l' | b's' | b'z' | b'e' | b'o')
    };
    if let Some(r) = s.strip_suffix("ies").or_else(|| s.strip_suffix("ied")).filter(|r| r.len() >= 3) {
        return format!("{r}y");
    }
    if let Some(r) = s.strip_suffix('s').filter(|r| r.len() >= 3 && !r.ends_with(['s', 'u', 'i'])) {
        s = r;
        if let Some(r) = s.strip_suffix('e').filter(|r| r.ends_with("ss") || r.ends_with('x') || r.ends_with("ch") || r.ends_with("sh")) {
            s = r;
        }
    }
    if let Some(r) = s.strip_suffix("ing").or_else(|| s.strip_suffix("ed")).filter(|r| r.len() >= 3 && r.bytes().any(|b| b"aeiouy".contains(&b))) {
        s = if double(r) { &r[..r.len() - 1] } else { r };
    }
    if s.len() >= 5 {
        s = s.strip_suffix('e').unwrap_or(s);
    }
    s.to_owned()
}

/// A word of a text: where it is, and its stem.
struct Word {
    at: usize,
    end: usize,
    stem: String,
}

fn words(text: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                // Asking for "hidden" must not list every message that holds a secret.
                if !(s > 0 && text.as_bytes()[s - 1..].starts_with(HIDDEN.as_bytes())) {
                    out.push(Word { at: s, end: i, stem: stem(&text[s..i].to_lowercase()) });
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// Text ready to be quoted: secrets masked, no Markdown marks, single spaces,
/// line breaks kept as sentence ends.
fn clean(text: &str) -> String {
    let text = mask_secrets(&plan::without_notes(text, false));
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['#', '>', ' ']);
        let line = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).unwrap_or(line);
        let mut any = false;
        for w in line.split_whitespace() {
            let w = w.replace("**", "").replace(['`', '\u{1}', '\u{2}'], "");
            if w.is_empty() || w.bytes().all(|b| matches!(b, b'|' | b'-' | b'=' | b'_')) {
                continue;
            }
            if any {
                out.push(' ');
            }
            out.push_str(&w);
            any = true;
        }
        if any {
            out.push('\n');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

// ---------------------------------------------------------------- the question

/// Words that ask for a kind of answer rather than for a word in the text.
/// "What is blocking X" is answered by X's open to-dos, whatever they say.
const OPEN: u8 = 1;
const DECIDED: u8 = 2;
const STATE: u8 = 4;
const PRICE: u8 = 8;

fn wants(stem: &str) -> u8 {
    match stem {
        "block" | "blocker" | "stuck" | "todo" | "next" | "miss" | "remain" | "left" | "unfinish" | "wait" | "pend" => OPEN,
        "decid" | "decision" | "pick" | "choos" | "chos" | "chosen" | "agre" | "settl" => DECIDED,
        "status" | "stat" | "progress" | "stand" => STATE,
        "charg" | "pric" | "cost" | "fee" | "rate" | "pay" | "paid" | "quot" | "monetiz" | "money" | "earn" | "revenu" | "worth" => PRICE,
        _ => 0,
    }
}

/// Other words an answer may use, in stemmed form. They count for less than the word asked for.
fn also(stem: &str) -> &'static [&'static str] {
    match stem {
        "charg" | "cost" | "fee" | "rate" => &["pric", "quot", "subscription", "month", "fee", "charg"],
        "pric" => &["charg", "quot", "cost", "subscription"],
        "pay" | "paid" => &["pay", "paid", "payment", "invoic", "client"],
        "offer" => &["contract", "submit", "submitt", "proposal"],
        "contract" => &["offer", "proposal"],
        "block" | "blocker" | "stuck" => &["blocker", "stuck", "wait", "miss", "unsign", "fail"],
        "client" | "customer" => &["client", "customer"],
        "goal" | "target" => &["goal", "target", "mrr"],
        "revenu" | "income" | "money" | "earn" => &["mrr", "revenu", "monetiz", "sell", "sold", "paid"],
        "phon" => &["call"],
        "email" => &["mail", "messag"],
        "logo" => &["wordmark"],
        "colour" => &["color"],
        "color" => &["colour"],
        "exam" | "assignment" | "homework" => &["assignment", "lab", "coursework"],
        _ => &[],
    }
}

struct Term {
    stem: String,
    also: &'static [&'static str],
    wants: u8,
    /// Projects this word names, whole or as part of a longer name.
    projects: Vec<String>,
    /// The area this word names.
    area: Option<String>,
    weight: f64,
}

impl Term {
    /// How well a word of a text answers this term, 0 to 1.
    fn fit(&self, word: &str) -> f64 {
        if word == self.stem {
            1.0
        } else if self.stem.len() >= 4 && word.starts_with(self.stem.as_str()) {
            0.65
        } else if self.also.contains(&word) {
            0.55
        } else {
            0.0
        }
    }

    /// This term as an FTS5 expression. The index is not stemmed, so a prefix
    /// stands in for the endings; short words list theirs instead.
    fn fts(&self, synonyms: bool) -> String {
        let one = |s: &str| {
            let s = s.replace('"', "");
            let base = s.strip_suffix('y').filter(|b| b.len() >= 3).map(|b| format!(" OR \"{b}i\"*")).unwrap_or_default();
            if s.chars().count() >= 4 {
                format!("\"{s}\"*{base}")
            } else {
                let twice = s.chars().last().map(|c| format!("{s}{c}ing")).unwrap_or_default();
                format!("\"{s}\" OR \"{s}s\" OR \"{s}ing\" OR \"{twice}\"{base}")
            }
        };
        let mut all = vec![one(&self.stem)];
        if synonyms {
            all.extend(self.also.iter().map(|s| one(s)));
        }
        format!("({})", all.join(" OR "))
    }
}

struct Question {
    terms: Vec<Term>,
    /// Asks for an amount.
    amount: bool,
    /// Asks for a time.
    when: bool,
    /// Asks what went out: offers, messages, applications.
    sent: bool,
    /// The question itself, to leave out chats that only repeat it.
    text: String,
}

/// Words that sit in many project names and say nothing about which one is meant.
const COMMON_IN_NAMES: &str = " ai app apps bot bots build builds dashboard desk job library minor misc motion new page platform project projects search services shop site sites skill skills software store studio system systems the tool tools web website websites work ";

fn understand(q: &str, projects: &[Project], areas: &[(String, String)]) -> Question {
    let lower: String = q.chars().take(400).collect::<String>().to_lowercase().replace(['\'', '’'], "");
    let raw: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut picked: Vec<&str> = raw.iter().copied().filter(|w| !is_stop(w)).collect();
    if picked.is_empty() {
        picked = raw.clone();
    }
    let spaced = raw.join(" ");
    let mut named: HashMap<String, Vec<String>> = HashMap::new();
    let mut owners: HashMap<String, Vec<&str>> = HashMap::new();
    for p in projects.iter().filter(|p| p.known) {
        for t in name_terms(&p.slug, &p.name) {
            let t = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
            if mentions(&spaced, &t) > 0 {
                for w in t.split(' ') {
                    named.entry(w.to_owned()).or_default().push(p.slug.clone());
                }
            }
        }
        let own: HashSet<String> = p.slug.split('-').map(str::to_owned).chain(p.name.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_owned)).collect();
        for w in own {
            if w.len() >= 3 && !is_stop(&w) && !COMMON_IN_NAMES.contains(&format!(" {w} ")) {
                owners.entry(w).or_default().push(&p.slug);
            }
        }
    }
    let mut terms: Vec<Term> = Vec::new();
    for w in picked.into_iter().take(12) {
        let s = stem(w);
        if terms.iter().any(|t| t.stem == s) {
            continue;
        }
        let mut names = named.get(w).cloned().unwrap_or_default();
        if let Some(o) = owners.get(w).filter(|o| o.len() <= 3) {
            names.extend(o.iter().map(|s| s.to_string()));
        }
        names.sort();
        names.dedup();
        let area = areas.iter().find(|(id, name)| stem(id) == s || name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|n| stem(n) == s)).map(|(id, _)| id.clone());
        // "worth" and the like: a project's name first, a question word only when it names nothing.
        let wants = if names.is_empty() { wants(&s) } else { 0 };
        terms.push(Term { also: also(&s), wants, projects: names, area, weight: 1.0, stem: s });
    }
    let amount = lower.contains("how much") || lower.contains('$') || terms.iter().any(|t| t.wants & PRICE != 0);
    let sent = !amount && terms.iter().any(|t| matches!(t.stem.as_str(), "offer" | "submit" | "submitt" | "send" | "sent" | "apply" | "pitch"));
    Question { amount, sent, when: raw.contains(&"when") || raw.contains(&"date"), terms, text: spaced }
}

// ---------------------------------------------------------------- what can answer

/// One thing that can answer: a memory, a part of a brief or of the plan, a line of money.toml or a chat message.
struct Passage {
    kind: &'static str,
    title: String,
    href: String,
    project: Option<String>,
    at: Option<i64>,
    text: String,
    words: Vec<Word>,
    title_stems: Vec<String>,
    /// Which kinds of question this answers (OPEN, DECIDED, ...).
    answers: u8,
    /// How far to trust it before looking at the words.
    prior: f64,
    /// Answers from one source share a group and a limit.
    group: String,
    group_max: usize,
}

impl Passage {
    fn new(kind: &'static str, title: String, href: String, text: &str) -> Passage {
        let text = clean(text);
        let title = mask_secrets(&title);
        Passage {
            words: words(&text),
            title_stems: words(&title).into_iter().map(|w| w.stem).collect(),
            kind,
            title,
            text,
            project: None,
            at: None,
            answers: 0,
            prior: 1.0,
            group: href.clone(),
            group_max: 1,
            href,
        }
    }
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn memory_href(id: &str) -> String {
    format!("#/brain?m={}", encode(id))
}

fn memory_passage(m: &Memory) -> Passage {
    let decision = m.source.kind == "decision" && m.kind == "decision";
    let body = if m.body.trim().is_empty() { &m.title } else { &m.body };
    let mut p = Passage::new(if decision { "decision" } else { "memory" }, m.title.clone(), memory_href(&m.id), body);
    p.title_stems.extend(m.tags.iter().flat_map(|t| words(t)).map(|w| w.stem));
    p.project = m.project.clone();
    p.at = m.updated;
    p.answers = match m.kind.as_str() {
        "decision" => DECIDED,
        "question" => OPEN,
        _ => 0,
    };
    p.prior = match (m.source.kind.as_str(), m.kind.as_str()) {
        ("agent-memory", _) => 1.05,
        ("decision", "question") => 1.05,
        ("decision", _) => 1.3,
        _ => 1.4,
    } * if m.pinned { 1.25 } else { 1.0 };
    p
}

/// A brief cut at its headings. The bold lines on top ("Monetization angle:")
/// are parts of their own: they answer the most common questions.
fn brief_sections(markdown: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![("Overview".into(), String::new())];
    let mut top = true;
    for line in markdown.lines() {
        if let Some(h) = line.strip_prefix("## ") {
            top = false;
            out.push((h.trim().to_owned(), String::new()));
            continue;
        }
        if line.starts_with("# ") {
            continue;
        }
        let label = line.strip_prefix("**").and_then(|l| l.split_once("**")).filter(|_| top);
        match label {
            Some((name, rest)) => out.push((name.trim().trim_end_matches(':').to_owned(), rest.trim_start_matches(':').trim().to_owned())),
            None => {
                if let Some((_, body)) = out.last_mut() {
                    body.push('\n');
                    body.push_str(line);
                }
            }
        }
    }
    out.retain(|(_, b)| !b.trim().is_empty());
    out
}

fn brief_passages(d: &briefs::Doc, p: Option<&Project>, stands: &crate::money::Stands) -> Vec<Passage> {
    let name = p.map(|p| p.short().to_owned()).unwrap_or_else(|| d.title().split(" (").next().unwrap_or(&d.name).to_owned());
    let at = d.get("refreshed").and_then(parse_when).or(Some(d.modified));
    let standing = match p.and_then(|p| p.status.as_deref()) {
        Some("now") => 1.12,
        Some("next") => 1.05,
        Some("parked" | "done") => 0.85,
        _ => 1.0,
    };
    brief_sections(&steps_told(&d.markdown, stands))
        .into_iter()
        .map(|(head, body)| {
            let low = head.to_lowercase();
            // "(from chat 97ca9b38, last message …)" is for whoever refreshes the brief.
            let body: Vec<&str> = body.lines().filter(|l| !(l.starts_with('(') && l.trim_end().ends_with(')'))).collect();
            let body = body.join("\n");
            let mut s = Passage::new("brief", format!("{name}: {}", head.split(" (").next().unwrap_or(&head)), format!("#/p/{}", d.name), &body);
            (s.answers, s.prior) = if low.starts_with("open todo") {
                (OPEN, 1.05)
            } else if low.starts_with("next") {
                (OPEN, 1.0)
            } else if low.starts_with("key decision") {
                (DECIDED, 1.0)
            } else if low.starts_with("current state") || low.starts_with("category") {
                (STATE, 1.0)
            } else if low.starts_with("monetization") {
                (PRICE, 1.05)
            } else if low.starts_with("what it is") {
                (STATE, 1.0)
            } else if low.starts_with("source") || low.starts_with("path") {
                (0, 0.45)
            } else {
                (0, 1.0)
            };
            s.prior *= standing;
            s.project = Some(d.name.clone());
            s.at = at;
            s.group_max = 3;
            s
        })
        .collect()
}

/// A project's page may name moves on Money (`<!-- move:ID -->`): each such line says how its move
/// stands. The notes themselves are taken out.
pub(crate) fn steps_told(markdown: &str, stands: &crate::money::Stands) -> String {
    if !markdown.contains("move:") {
        return markdown.to_owned();
    }
    let line = |l: &str| {
        let word = match plan::move_in(l).and_then(|id| stands.get(id)).map(|s| s.state) {
            Some("done") => "Done: ",
            Some("skipped") => "Skipped: ",
            _ => "",
        };
        let words = plan::without_notes(l, false);
        let digits = words.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let lead = ["- ", "* ", ". ", ") "].iter().find(|m| words[words.len() - digits..].starts_with(**m)).map_or(0, |m| words.len() - digits + m.len());
        format!("{}{word}{}", &words[..lead], &words[lead..])
    };
    markdown.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// money.toml, read loosely: another part of Arqab owns its shape.
fn money_passages(money: &toml::Value) -> Vec<Passage> {
    let mut out = Vec::new();
    let streams: HashMap<String, Option<String>> =
        list(money, "streams").iter().map(|s| (field(s, "id").unwrap_or_default(), field(s, "project"))).collect();
    for (key, what) in [("streams", "Stream"), ("deals", "Deal"), ("moves", "Move"), ("questions", "Question")] {
        for v in list(money, key) {
            let Some(name) = field(v, "name").or_else(|| field(v, "title")).or_else(|| field(v, "text")) else { continue };
            let mut text = name.clone();
            for (k, label) in [
                ("stage", "Stage"),
                ("status", "Status"),
                ("price_note", "Price"),
                ("mrr", "Per month"),
                ("once", "One time"),
                ("next", "Next"),
                ("due", "Due"),
                ("why", "Why"),
                ("note", "Note"),
                ("answer", "Answer"),
            ] {
                if let Some(x) = field(v, k) {
                    text.push_str(&format!(". {label}: {x}"));
                }
            }
            let mut p = Passage::new("money", format!("{what}: {name}"), "#/money".into(), &text);
            p.project = field(v, "project").or_else(|| streams.get(&field(v, "stream")?).cloned().flatten());
            p.at = field(v, "updated").and_then(|s| s.parse().ok().or_else(|| parse_when(&s)));
            let open = match key {
                "questions" => field(v, "answer").is_none(),
                "moves" => !matches!(field(v, "status").as_deref(), Some("done" | "skipped")),
                _ => false,
            };
            p.answers = PRICE | if open { OPEN } else { 0 };
            p.prior = 1.15;
            p.group = "money".into();
            p.group_max = 4;
            out.push(p);
        }
    }
    out
}

fn list<'a>(v: &'a toml::Value, key: &str) -> &'a [toml::Value] {
    v.get(key).and_then(|x| x.as_array()).map(Vec::as_slice).unwrap_or(&[])
}

/// A field as text. Empty text counts as missing.
fn field(v: &toml::Value, key: &str) -> Option<String> {
    match v.get(key)? {
        toml::Value::String(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        toml::Value::Integer(n) => Some(n.to_string()),
        toml::Value::Float(n) => Some(n.to_string()),
        toml::Value::Boolean(b) => Some(b.to_string()),
        toml::Value::Datetime(d) => Some(d.to_string()),
        _ => None,
    }
}

fn number(v: &toml::Value, key: &str) -> Option<f64> {
    let x = v.get(key)?;
    x.as_float().or_else(|| x.as_integer().map(|n| n as f64))
}

/// A page of the owner's plan, cut at its headings like a brief.
/// Whether a heading only says where its part stands in the order: "First", "Then", "After that".
fn only_order(t: &str) -> bool {
    let t = t.trim().trim_end_matches(['.', ':']).to_lowercase();
    ["first", "now", "today", "next", "then", "after that", "later", "this week", "start here", "do this first"].contains(&t.as_str())
}

fn plan_passages(page: &plan::Page) -> Vec<Passage> {
    brief_sections(&plan::without_notes(&page.told(), true))
        .into_iter()
        .map(|(head, body)| {
            // A heading that only says where a part stands in the order ("First", "Then") means nothing outside its page (`onlyOrder` in ui/lib/plan.js).
            let title = if head == "Overview" || only_order(&head) { page.title.clone() } else { format!("{}: {head}", page.title) };
            let open = body.contains("[ ] ");
            let body = body.replace("[ ] ", "").replace("[x] ", "Done: ").replace("[X] ", "Done: ");
            let mut p = Passage::new("plan", title, format!("#/plan?f={}", encode(&page.id)), &body);
            p.answers = if open { OPEN } else { 0 };
            p.prior = 1.2;
            p.at = Some(page.updated);
            p.group_max = 3;
            p
        })
        .collect()
}

/// Everything except chats, cut and split into words once and kept until a file changes.
fn library_passages(memories: &[Memory], docs: &[Arc<briefs::Doc>], projects: &[Project], money: Option<&toml::Value>, money_mark: &str, plan: &[plan::Page], stands: &crate::money::Stands) -> Arc<Vec<Passage>> {
    type Kept = Option<(u64, Arc<Vec<Passage>>)>;
    static KEPT: Mutex<Kept> = Mutex::new(None);
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for m in memories {
        (&m.id, &m.title, &m.body, m.updated, m.pinned, &m.project, &m.kind, &m.tags).hash(&mut h);
    }
    for d in docs {
        (&d.path, d.modified, d.markdown.len()).hash(&mut h);
    }
    for p in projects {
        (&p.slug, &p.name, &p.status).hash(&mut h);
    }
    money_mark.hash(&mut h);
    for p in plan {
        (&p.id, &p.title, p.told(), p.updated).hash(&mut h);
    }
    let mark = h.finish();
    if let Some((m, list)) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *m == mark {
            return list.clone();
        }
    }
    let by_slug: HashMap<&str, &Project> = projects.iter().map(|p| (p.slug.as_str(), p)).collect();
    let mut all: Vec<Passage> = memories.iter().map(memory_passage).collect();
    all.extend(docs.iter().flat_map(|d| brief_passages(d, by_slug.get(d.name.as_str()).copied(), stands)));
    all.extend(money.map(money_passages).unwrap_or_default());
    all.extend(plan.iter().flat_map(plan_passages));
    let all = Arc::new(all);
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some((mark, all.clone()));
    all
}

// ---------------------------------------------------------------- chats

struct Hit {
    chat: String,
    id: String,
    idx: i64,
    title: String,
    agent: Option<String>,
    path: Option<String>,
    at: Option<i64>,
    role: String,
    text: String,
}

/// How much of one message is read. Longer ones are pasted files.
const READ: usize = 16_000;

/// Chat messages that may answer: all words first, then all but one, then any
/// of them, and the same inside the project the question names.
fn find_chats(c: &Connection, q: &Question, slug_paths: &HashMap<String, String>) -> rusqlite::Result<Vec<Hit>> {
    // "blocking" or "decide" say what kind of answer is wanted; a chat need not contain them.
    let mut must: Vec<&Term> = q.terms.iter().filter(|t| t.wants & !PRICE == 0).collect();
    if must.is_empty() {
        must = q.terms.iter().collect();
    }
    let mut ids: Vec<i64> = Vec::new();
    let mut seen = HashSet::new();
    let mut run = |query: &str, limit: usize, only: Option<&str>| -> rusqlite::Result<usize> {
        let found: Vec<i64> = match only {
            None => {
                let mut st = c.prepare_cached("SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?1 ORDER BY rank LIMIT ?2")?;
                let rows = st.query_map(params![query, limit as i64], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            }
            Some(path) => {
                let mut st = c.prepare_cached(
                    "SELECT f.rowid FROM messages_fts f JOIN messages m ON m.rowid = f.rowid JOIN sessions s ON s.id = m.session_id
                     WHERE messages_fts MATCH ?1 AND s.project_path = ?3 ORDER BY bm25(messages_fts) LIMIT ?2",
                )?;
                let rows = st.query_map(params![query, limit as i64, path], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            }
        };
        ids.extend(found.iter().filter(|id| seen.insert(**id)));
        Ok(found.len())
    };
    let all = |ts: &[&Term], op: &str, syn: bool| ts.iter().map(|t| t.fts(syn)).collect::<Vec<_>>().join(op);
    let mut found = run(&all(&must, " AND ", false), 40, None)?;
    if found < 25 && must.iter().any(|t| !t.also.is_empty()) {
        found += run(&all(&must, " AND ", true), 30, None)?;
    }
    if found < 25 && (3..=7).contains(&must.len()) {
        let most: Vec<String> = (0..must.len())
            .map(|skip| {
                let rest: Vec<&Term> = must.iter().enumerate().filter(|(i, _)| *i != skip).map(|(_, t)| *t).collect();
                format!("({})", all(&rest, " AND ", false))
            })
            .collect();
        found += run(&most.join(" OR "), 40, None)?;
    }
    let named: HashSet<&String> = must.iter().flat_map(|t| &t.projects).collect();
    let rest: Vec<&Term> = q.terms.iter().filter(|t| t.projects.is_empty()).collect();
    if named.len() <= 3 && !rest.is_empty() {
        for path in named.iter().filter_map(|s| slug_paths.get(*s)) {
            run(&all(&rest, " OR ", true), 15, Some(path))?;
        }
    }
    if found < 12 && must.len() > 1 {
        run(&all(&must, " OR ", false), 30, None)?;
    }
    let mut st = c.prepare_cached(
        "SELECT COALESCE(s.parent_id, s.id), s.id, m.idx, s.title, CASE WHEN s.parent_id IS NULL THEN NULL ELSE COALESCE(s.agent, 'agent') END,
                s.project_path, COALESCE(m.ts, s.updated_at), m.role, substr(m.text, 1, ?2)
         FROM messages m JOIN sessions s ON s.id = m.session_id WHERE m.rowid = ?1",
    )?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let rows = st.query_map(params![id, READ as i64], |r| {
            Ok(Hit {
                chat: r.get(0)?,
                id: r.get(1)?,
                idx: r.get(2)?,
                title: r.get(3)?,
                agent: r.get(4)?,
                path: r.get(5)?,
                at: r.get(6)?,
                role: r.get(7)?,
                text: r.get(8)?,
            })
        })?;
        for h in rows {
            out.push(h?);
        }
    }
    Ok(out)
}

fn chat_passage(mut h: Hit, path_slugs: &HashMap<String, String>) -> Passage {
    if h.text.len() >= READ {
        // The cut may have split a password from the `@` that gives it away.
        let end = h.text.rfind(char::is_whitespace).unwrap_or(0);
        h.text.truncate(end);
    }
    let title = clean(&h.title).replace('\n', " ");
    let mut p = Passage::new("chat", clip(&title, 120), format!("#/c/{}?m={}", encode(&h.id), h.idx), &h.text);
    p.project = h.path.as_ref().and_then(|x| path_slugs.get(x)).cloned();
    p.at = h.at;
    // What the owner said counts for more than what an agent answered, and that for more than a sub-agent's notes.
    p.prior = match (&h.agent, h.role.as_str()) {
        (Some(_), _) => 0.45,
        (None, "user") => 0.85,
        _ => 0.75,
    };
    p.group = h.chat;
    p.group_max = 2;
    p
}

// ---------------------------------------------------------------- ranking

/// Rare words decide. The weight comes from how many passages contain the word,
/// in the library and among the chat messages found.
fn weigh(q: &mut Question, library: &[Passage], chats: &[Passage]) {
    for t in &mut q.terms {
        let rarity = |set: &[Passage]| {
            let n = set.len() as f64;
            let df = set.iter().filter(|p| p.words.iter().any(|w| w.stem == t.stem)).count() as f64;
            (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
        };
        let base = if chats.is_empty() { rarity(library) } else { 0.75 * rarity(library) + 0.25 * rarity(chats) };
        // Words that ask for a kind of answer steer; they should not outweigh the subject.
        t.weight = if t.wants != 0 { base.clamp(0.5, 2.2) } else { base.max(0.5) };
    }
}

struct Scored {
    score: f64,
    text: String,
}

fn score(q: &Question, p: &Passage, areas: &HashMap<&str, &str>, avg: f64, now: i64) -> Option<Scored> {
    let total: f64 = q.terms.iter().map(|t| t.weight).sum();
    if total <= 0.0 || p.text.is_empty() {
        return None;
    }
    let mut tf = vec![0.0f64; q.terms.len()];
    let mut best = vec![0.0f64; q.terms.len()];
    // (word, term, how well it fits)
    let mut marks: Vec<(usize, usize, f64)> = Vec::new();
    for (wi, w) in p.words.iter().enumerate() {
        for (ti, t) in q.terms.iter().enumerate() {
            let f = t.fit(&w.stem);
            if f > 0.0 {
                tf[ti] += f;
                best[ti] = best[ti].max(f);
                marks.push((wi, ti, f));
            }
        }
    }
    let norm = 1.2 * (0.45 + 0.55 * p.words.len() as f64 / avg.max(1.0));
    let (mut cover, mut strength, mut title) = (0.0, 0.0, 0.0);
    // A chat must contain a word asked for. Found only through words that turned
    // out to be masked, or only by its project, it answers nothing.
    let mut touched = !marks.is_empty() || p.kind != "chat";
    for (ti, t) in q.terms.iter().enumerate() {
        let in_title = p.title_stems.iter().map(|w| t.fit(w)).fold(0.0, f64::max);
        touched |= in_title > 0.0;
        let mut fit = best[ti].max(in_title);
        if p.project.as_ref().is_some_and(|s| t.projects.contains(s)) {
            fit = fit.max(if p.kind == "chat" { 0.8 } else { 1.0 });
            tf[ti] = tf[ti].max(1.5);
        }
        if t.area.is_some() && p.project.as_deref().and_then(|s| areas.get(s)).copied() == t.area.as_deref() {
            fit = fit.max(0.7);
            tf[ti] = tf[ti].max(1.0);
        }
        if t.wants & p.answers != 0 {
            fit = fit.max(0.9);
            tf[ti] = tf[ti].max(2.0);
        }
        cover += t.weight * fit;
        strength += t.weight * tf[ti] * 2.2 / (tf[ti] + norm);
        title += t.weight * in_title;
    }
    let (cover, strength, title) = (cover / total, strength / total, title / total);
    if cover < 0.3 || !touched {
        return None;
    }
    let (text, together) = excerpt(q, p, &marks, total);
    let recent = p.at.map(|t| (-((now - t).max(0) as f64) / (45.0 * DAY as f64)).exp()).unwrap_or(0.0);
    let mut s = (0.5 + strength) * cover.powf(1.6) * (1.0 + 0.5 * title) * (0.65 + 0.35 * together) * (1.0 + 0.2 * recent) * p.prior;
    if q.amount && has_amount(&text) {
        s *= 1.3;
    }
    if q.when && date_in(&text).is_some() {
        s *= 1.15;
    }
    if q.sent && has_sent(&text) {
        s *= 1.35;
    }
    // Asked what stands in the way, the to-dos come before a status report that mentions it.
    if q.terms.iter().any(|t| t.wants & p.answers & OPEN != 0) {
        s *= 1.2;
    }
    // "What is X" and nothing else.
    if p.answers == STATE && p.title.ends_with(": What it is") && q.terms.iter().all(|t| !t.projects.is_empty()) {
        s *= 1.3;
    }
    Some(Scored { score: s, text })
}

/// `$24,000`, `C$250`, `€12`.
fn has_amount(s: &str) -> bool {
    s.match_indices(['$', '€', '£']).any(|(i, m)| s[i + m.len()..].trim_start_matches(['\u{1}', ' ']).starts_with(|c: char| c.is_ascii_digit()))
}

/// Says that something went out the door.
fn has_sent(s: &str) -> bool {
    let s = s.to_lowercase().replace(['\u{1}', '\u{2}'], "").replace("not sent", "").replace("not submitted", "").replace("not confirmed sent", "");
    ["submitted", "sent", "won"].iter().any(|w| mentions(&s, w) > 0)
}

const EXCERPT: usize = 220;

/// The stretch of about 220 characters that holds the most of the question,
/// starting at a sentence when one starts nearby. Also says how much it holds.
fn excerpt(q: &Question, p: &Passage, marks: &[(usize, usize, f64)], total: f64) -> (String, f64) {
    let text = p.text.as_str();
    // Where sentences start.
    let mut starts: Vec<usize> = vec![0];
    let (mut before, mut prev) = (' ', ' ');
    for (i, c) in text.char_indices() {
        // "2. Next step" is one sentence.
        let ends = matches!(prev, '?' | '!' | ';') || (prev == '.' && !before.is_ascii_digit());
        if prev == '\n' || (c == ' ' && ends) {
            starts.push(if c == ' ' { i + 1 } else { i });
        }
        (before, prev) = (prev, c);
    }
    let sentence = |at: usize| starts[starts.partition_point(|s| *s <= at).saturating_sub(1)];
    let mut tried = HashSet::new();
    let mut top = (0usize, -1.0f64, 0.0f64);
    for at in [0usize].into_iter().chain(marks.iter().take(400).map(|(w, _, _)| p.words[*w].at)) {
        let s = sentence(at);
        // Too deep into a long sentence: start a few words before the match instead.
        let start = if at - s <= 130 { s } else { word_start(text, floor(text, at - 60)).min(at) };
        if !tried.insert(start) {
            continue;
        }
        let end = start + EXCERPT;
        let mut fits = vec![0.0f64; q.terms.len()];
        let mut count = 0.0;
        for (w, t, f) in &marks[marks.partition_point(|(w, _, _)| p.words[*w].at < start)..] {
            if p.words[*w].end > end {
                break;
            }
            fits[*t] = fits[*t].max(*f);
            count += 1.0;
        }
        let held: f64 = fits.iter().zip(&q.terms).map(|(f, t)| f * t.weight).sum::<f64>() / total;
        let cut = &text[start..floor(text, end)];
        let mut worth = held + 0.02 * f64::min(count, 5.0);
        if q.amount && has_amount(cut) {
            worth += 0.25;
        }
        if q.when && date_in(cut).is_some() {
            worth += 0.15;
        }
        if q.sent && has_sent(cut) {
            worth += 0.25;
        }
        if worth > top.1 + 1e-9 {
            top = (start, worth, held);
        }
    }
    let (start, _, held) = top;
    let mut end = floor(text, start + EXCERPT);
    if end < text.len() {
        // End on a sentence when that keeps most of it, otherwise on a word.
        let stop = starts.iter().copied().filter(|s| *s > start + 120 && *s <= end + 1).next_back();
        end = match stop {
            Some(s) => s,
            None => text[start..end].rfind([' ', '\n']).filter(|i| *i > 0).map(|i| start + i).unwrap_or(end),
        };
    }
    let mut out = String::with_capacity(EXCERPT + 32);
    if start > 0 && !starts.contains(&start) {
        out.push('…');
    }
    let mut at = start;
    let mut last = usize::MAX;
    for (w, _, _) in marks {
        let word = &p.words[*w];
        if word.at < at || word.end > end || *w == last {
            continue;
        }
        last = *w;
        out.push_str(&text[at..word.at]);
        out.push('\u{1}');
        out.push_str(&text[word.at..word.end]);
        out.push('\u{2}');
        at = word.end;
    }
    out.push_str(&text[at..end]);
    let mut out = out.trim_end().replace('\n', " · ");
    // Nothing but the number of the next list item is left of it.
    if let Some(i) = out.rfind(" · ").filter(|i| end < text.len() && out.len() - i <= 6) {
        out.truncate(i);
    }
    if end < text.len() && !out.ends_with(['.', '?', '!']) {
        out = format!("{}…", out.trim_end_matches([',', ';', ':', ' ', '·']));
    }
    // A label like "Monetization" is an answer's place, not its words, so nothing may be marked.
    (out, if marks.is_empty() { 0.6 } else { held.max(0.4) })
}

fn floor(s: &str, mut i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn word_start(s: &str, i: usize) -> usize {
    s[i..].find([' ', '\n']).map(|n| i + n + 1).unwrap_or(i)
}

struct Answered {
    answers: Vec<Value>,
    hits: BTreeMap<String, usize>,
}

/// Scores everything, then keeps the best few of each source so one long chat cannot fill the page.
fn answer(mut q: Question, library: &[Passage], chats: Vec<Passage>, projects: &[Project], now: i64, limit: usize) -> Answered {
    weigh(&mut q, library, &chats);
    let areas: HashMap<&str, &str> = projects.iter().filter_map(|p| Some((p.slug.as_str(), p.area()?))).collect();
    let avg = library.iter().map(|p| p.words.len()).sum::<usize>() as f64 / library.len().max(1) as f64;
    let avg = avg.max(40.0);
    let mut all: Vec<(Scored, &Passage)> = library
        .iter()
        .chain(&chats)
        .filter(|p| p.kind != "chat" || !repeats(&q.text, p))
        .filter_map(|p| Some((score(&q, p, &areas, avg, now)?, p)))
        .collect();
    all.sort_by(|a, b| b.0.score.total_cmp(&a.0.score));
    let best = all.first().map(|(s, _)| s.score).unwrap_or(0.0);
    let mut hits: BTreeMap<String, usize> = BTreeMap::new();
    let mut per: HashMap<&str, usize> = HashMap::new();
    let mut said: HashSet<String> = HashSet::new();
    let mut answers = Vec::new();
    for (s, p) in all {
        if s.score < best * 0.12 {
            break;
        }
        if let Some(slug) = &p.project {
            *hits.entry(slug.clone()).or_default() += 1;
        }
        let n = per.entry(p.group.as_str()).or_default();
        // A chat continued elsewhere holds the same messages again.
        let same: String = s.text.chars().filter(|c| c.is_alphanumeric()).take(80).collect();
        if answers.len() >= limit || *n >= p.group_max || !said.insert(same) {
            continue;
        }
        *n += 1;
        answers.push(json!({
            "text": s.text, "kind": p.kind, "title": p.title, "href": p.href, "project": p.project, "at": p.at,
            "score": (s.score * 1000.0).round() / 1000.0,
        }));
    }
    Answered { answers, hits }
}

/// A message that is little more than the question asked again answers nothing.
fn repeats(question: &str, p: &Passage) -> bool {
    question.split(' ').count() >= 4 && {
        let flat = p.text.to_lowercase().replace(['\'', '’'], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        flat.contains(question)
    }
}

// ---------------------------------------------------------------- insights

enum Money {
    Missing,
    Unreadable,
    Read(toml::Value),
}

impl Money {
    fn load(library: &Path) -> (Money, String) {
        // As the app shows it, when Arqab can read all of it; else whatever the file says.
        if let Some(v) = library.join("money.toml").exists().then(|| crate::money::as_it_stands(library)).flatten() {
            let mark = v.to_string();
            return (Money::Read(v), mark);
        }
        match std::fs::read_to_string(library.join("money.toml")) {
            Ok(t) => (toml::from_str(&t).map(Money::Read).unwrap_or(Money::Unreadable), t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Money::Missing, String::new()),
            Err(_) => (Money::Unreadable, String::new()),
        }
    }

    fn value(&self) -> Option<&toml::Value> {
        match self {
            Money::Read(v) => Some(v),
            _ => None,
        }
    }
}

struct Facts {
    projects: Vec<Project>,
    briefs: HashMap<String, Arc<briefs::Doc>>,
    /// Top-level areas in the owner's order: id, name.
    areas: Vec<(String, String)>,
    money: Money,
    /// Chats started or continued in the last 14 days, per area (`None`: in no area).
    area_chats: Vec<(Option<String>, i64)>,
    /// Chats per project: the last 7 days, and the 7 before.
    weeks: HashMap<String, (i64, i64)>,
    questions: Vec<Memory>,
    links: Vec<(String, String, usize)>,
    now_limit: usize,
}

fn note(id: &str, level: &str, title: String, why: String, evidence: Vec<Value>, action: (&str, &str)) -> Value {
    json!({"id": id, "level": level, "title": title, "why": why, "evidence": evidence, "action": {"label": action.0, "href": action.1}})
}

fn proof(text: impl Into<String>, href: impl Into<String>) -> Value {
    json!({"text": text.into(), "href": href.into()})
}

fn project_href(slug: &str) -> String {
    format!("#/p/{slug}")
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn join_names(names: &[&str], word: &str) -> String {
    match names {
        [] => String::new(),
        [a] => a.to_string(),
        [rest @ .., last] => format!("{} {word} {last}", rest.join(", ")),
    }
}

fn plain_number(n: f64) -> String {
    let whole = (n.round() as i64).abs().to_string();
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0.0 {
        format!("-{out}")
    } else {
        out
    }
}

/// Every rule over what is really there. The number is how close it is to money; it orders the list.
fn insights(f: &Facts, now: i64) -> Vec<Value> {
    let mut out: Vec<(u32, Value)> = Vec::new();
    money_rules(f, now, &mut out);
    price_rules(f, &mut out);
    deadline_rule(f, now, &mut out);
    focus_rules(f, now, &mut out);
    question_rule(f, &mut out);
    upkeep_rules(f, now, &mut out);
    good_rule(f, now, &mut out);
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, v)| v).collect()
}

fn money_rules(f: &Facts, now: i64, out: &mut Vec<(u32, Value)>) {
    let money = match &f.money {
        Money::Unreadable => {
            let why = "The file is there but has a mistake in it, so no money numbers can be shown.";
            out.push((99, note("money-unreadable", "act", "money.toml cannot be read".into(), why.into(), vec![proof("money.toml in your library folder", "#/money")], ("Open money", "#/money"))));
            return;
        }
        Money::Missing => None,
        Money::Read(v) => Some(v),
    };
    let empty = toml::Value::Table(Default::default());
    let v = money.unwrap_or(&empty);
    let deals = list(v, "deals");
    if deals.is_empty() && list(v, "entries").is_empty() {
        let mut why = "No deal and no payment is written down, so Arqab cannot say how far you are from the goal.".to_owned();
        let goal = v.get("goal");
        if let (Some(mrr), Some(by)) = (goal.and_then(|g| number(g, "mrr")), goal.and_then(|g| field(g, "by"))) {
            let left = briefs::parse_date(&by).map(|d| d - now.div_euclid(DAY)).filter(|d| *d > 0);
            why = format!("The goal is {} a month by {by}{}. No deal and no payment is written down, so the gap is unknown.", plain_number(mrr), left.map(|d| format!(", {d} days away")).unwrap_or_default());
        }
        let evidence = vec![proof(if money.is_some() { "money.toml has no deals and no entries" } else { "There is no money.toml yet" }, "#/money")];
        out.push((98, note("money-not-logged", "act", "No money is logged yet".into(), why, evidence, ("Log the first deal", "#/money"))));
    }
    let today = now.div_euclid(DAY);
    let open = |d: &&toml::Value| !matches!(field(d, "stage").as_deref(), Some("won" | "lost"));
    let mut late: Vec<(i64, &toml::Value)> =
        deals.iter().filter(open).filter_map(|d| Some((today - field(d, "due").and_then(|x| briefs::parse_date(&x))?, d))).filter(|(n, _)| *n > 0).collect();
    late.sort_by_key(|(n, _)| -n);
    let name = |d: &toml::Value| field(d, "name").unwrap_or_else(|| "Unnamed deal".into());
    if let Some((days, d)) = late.first() {
        let evidence = late
            .iter()
            .take(6)
            .map(|(n, d)| proof(format!("{}: {} late.{}", name(d), count(*n as usize, "day", "days"), field(d, "next").map(|x| format!(" Next: {x}")).unwrap_or_default()), "#/money"))
            .collect();
        let title = if late.len() == 1 { format!("{} is {} late", name(d), count(*days as usize, "day", "days")) } else { format!("{} deals are past their date", late.len()) };
        out.push((100, note("deals-late", "act", title, "The date you set for the next step has passed and the deal is still open.".into(), evidence, ("Open the deals", "#/money"))));
    }
    let idle: Vec<&toml::Value> = deals.iter().filter(open).filter(|d| field(d, "next").is_none() && field(d, "due").is_none()).collect();
    if !idle.is_empty() {
        let evidence = idle.iter().take(6).map(|d| proof(format!("{}: {}", name(d), field(d, "stage").unwrap_or_else(|| "no stage".into())), "#/money")).collect();
        let title = format!("{} no next step", count(idle.len(), "open deal has", "open deals have"));
        out.push((84, note("deals-no-next", "act", title, "A deal without a next step or a date does not move.".into(), evidence, ("Set the next step", "#/money"))));
    }
}

/// The first sentence with an amount in it, for evidence.
fn price_line(text: &str) -> Option<String> {
    let text = clean(text);
    let at = text.char_indices().find(|(i, c)| matches!(c, '$' | '€' | '£') && has_amount(&text[*i..*i + c.len_utf8() + text[*i + c.len_utf8()..].chars().next().map_or(0, char::len_utf8)]))?.0;
    let start = text[..at].rfind(['.', ';', '\n']).map(|i| i + 1).unwrap_or(0);
    let start = if at - start > 90 { word_start(&text, floor(&text, at - 60)).min(at) } else { start };
    Some(clip(text[start..].trim().lines().next().unwrap_or(""), 150))
}

/// Whether the brief says that nobody wrote down what is charged.
fn price_unknown(text: &str) -> bool {
    let t = text.to_lowercase();
    ["not stated", "never states", "no evidence in chats of what the user charges", "unknown"].iter().any(|s| t.contains(s))
}

fn money_section(d: &briefs::Doc) -> Option<String> {
    brief_sections(&d.markdown).into_iter().find(|(h, _)| h.to_lowercase().starts_with("monetization")).map(|(_, b)| b).or_else(|| d.get("monetization").map(str::to_owned))
}

fn price_rules(f: &Facts, out: &mut Vec<(u32, Value)>) {
    let money = f.money.value();
    let deals = money.map(|m| list(m, "deals")).unwrap_or(&[]);
    let streams = money.map(|m| list(m, "streams")).unwrap_or(&[]);
    let stream_project = |id: &str| streams.iter().find(|s| field(s, "id").as_deref() == Some(id)).and_then(|s| field(s, "project"));
    let has_deal = |p: &Project| {
        deals.iter().any(|d| {
            let by_stream = field(d, "stream").and_then(|s| stream_project(&s)).is_some_and(|s| s == p.slug);
            let text = ["name", "note", "source", "project"].iter().filter_map(|k| field(d, k)).collect::<Vec<_>>().join(" ").to_lowercase();
            by_stream || name_terms(&p.slug, &p.name).iter().chain([&p.short().to_lowercase()]).any(|t| mentions(&text, t) > 0)
        })
    };
    let mut unknown: Vec<&Project> = Vec::new();
    let mut priced: Vec<(&Project, String)> = Vec::new();
    for p in f.projects.iter().filter(|p| (p.is("now") || p.is("next")) && p.earns() && !has_deal(p)) {
        let Some(text) = f.briefs.get(&p.slug).and_then(|d| money_section(d)) else { continue };
        if p.area() == Some("clients") && price_unknown(&text) || text.contains("No evidence in chats of what the user charges") {
            unknown.push(p);
        } else if let Some(line) = price_line(&text) {
            priced.push((p, line));
        }
    }
    if !unknown.is_empty() {
        let names: Vec<&str> = unknown.iter().map(|p| p.short()).collect();
        let evidence = unknown.iter().map(|p| proof(format!("{}: the brief found no amount in your chats", p.short()), project_href(&p.slug))).collect();
        let title = format!("What does {} pay you?", join_names(&names, "or"));
        out.push((95, note("client-price-unknown", "act", title, "This is client work you are doing now, and no brief says what it earns.".into(), evidence, ("Log what they pay", "#/money"))));
    }
    if !priced.is_empty() {
        let evidence = priced.iter().take(8).map(|(p, line)| proof(format!("{}: {line}", p.short()), project_href(&p.slug))).collect();
        let title = match priced.as_slice() {
            [(p, _)] => format!("{} has a price but no deal", p.short()),
            many => format!("{} projects have a price but no deal", many.len()),
        };
        out.push((92, note("price-no-deal", "act", title, "The brief names what to charge, and nobody is written down as buying it.".into(), evidence, ("Add a deal", "#/money"))));
    }
}

/// Dates on "due" lines in the to-dos of a project, that have passed since its brief was written.
fn passed_deadlines(text: &str, written: i64, today: i64) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    let year = briefs::date(written * DAY)[..4].to_owned();
    for line in clean(text).lines() {
        if !line.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "due" || w == "deadline") {
            continue;
        }
        for part in line.split([';', ',']) {
            for word in part.split(|c: char| !(c.is_ascii_digit() || c == '-')).filter(|w| w.len() >= 5) {
                let full = if word.len() == 5 { format!("{year}-{word}") } else { word.to_owned() };
                let Some(day) = briefs::parse_date(&full).filter(|_| full.len() == 10) else { continue };
                if day >= written && day < today && !out.iter().any(|(d, _)| *d == day) {
                    out.push((day, part.trim().to_owned()));
                }
            }
        }
    }
    out.sort_by_key(|(d, _)| *d);
    out
}

fn deadline_rule(f: &Facts, now: i64, out: &mut Vec<(u32, Value)>) {
    let today = now.div_euclid(DAY);
    for p in f.projects.iter().filter(|p| p.is("now") || p.is("next")) {
        let Some(d) = f.briefs.get(&p.slug) else { continue };
        let written = today - d.age_days(now);
        let text: String = brief_sections(&d.markdown).into_iter().filter(|(h, _)| h.to_lowercase().starts_with("open todo")).map(|(_, b)| b + "\n").collect();
        let gone = passed_deadlines(&text, written, today);
        let Some((last, _)) = gone.last() else { continue };
        let days = (today - last) as usize;
        let evidence = gone.iter().rev().take(8).map(|(d, t)| proof(format!("{}: {}", briefs::date(d * DAY), clip(t, 110)), project_href(&p.slug))).collect();
        let title = format!("{}: {} passed", p.short(), count(gone.len(), "due date has", "due dates have"));
        let ago = if days == 1 { "yesterday".to_owned() } else { format!("{days} days ago") };
        let why = format!("They were still open when its brief was written on {}. The latest was {ago}. Say which ones went out.", briefs::date(written * DAY));
        out.push((if p.earns() { 90 } else { 50 }, note(&format!("dates-passed-{}", p.slug), "act", title, why, evidence, ("Open the project", &project_href(&p.slug)))));
    }
}

fn focus_rules(f: &Facts, now: i64, out: &mut Vec<(u32, Value)>) {
    let current: Vec<&Project> = f.projects.iter().filter(|p| p.is("now")).collect();
    if f.now_limit > 0 && current.len() > f.now_limit {
        let mut sorted = current.clone();
        sorted.sort_by_key(|p| (p.earns(), p.active_at));
        let idle = current.iter().filter(|p| !p.earns()).count();
        let mut why = format!("Your limit is {}.", f.now_limit);
        if idle > 0 {
            why.push_str(&format!(" {idle} of them {} not in an area that earns.", if idle == 1 { "is" } else { "are" }));
        }
        let evidence = sorted
            .iter()
            .take(10)
            .map(|p| {
                let area = p.area().and_then(|a| f.areas.iter().find(|(id, _)| id == a)).map(|(_, n)| n.as_str()).unwrap_or("no area");
                proof(format!("{} ({area}): {}", p.short(), last_work(p, now)), project_href(&p.slug))
            })
            .collect();
        out.push((80, note("too-many-now", "act", format!("{} projects are in Now", current.len()), why, evidence, ("Choose what to park", "#/projects"))));
    }
    let mut quiet: Vec<&Project> = current.iter().copied().filter(|p| p.active_at.is_none_or(|t| now - t >= 7 * DAY)).collect();
    quiet.sort_by_key(|p| (!p.earns(), p.active_at));
    if let Some(first) = quiet.first() {
        let earning = quiet.iter().filter(|p| p.earns()).count();
        let title = match quiet.as_slice() {
            [p] => format!("{} is in Now but nothing has happened for a week", p.short()),
            many => format!("{} Now projects have had no work for a week", many.len()),
        };
        let mut why = "That is what the chats and commits Arqab can see say.".to_owned();
        if earning > 0 && quiet.len() > 1 {
            why.push_str(&format!(" {earning} of them could earn."));
        }
        let evidence = quiet.iter().take(8).map(|p| proof(format!("{}: {}", p.short(), last_work(p, now)), project_href(&p.slug))).collect();
        out.push((if earning > 0 { 82 } else { 55 }, note("now-quiet", "act", title, why, evidence, ("Open the first one", &project_href(&first.slug)))));
    }
    let total: i64 = f.area_chats.iter().map(|(_, n)| n).sum();
    let sorted: i64 = f.area_chats.iter().filter(|(a, _)| a.is_some()).map(|(_, n)| n).sum();
    let loose = total - sorted;
    // Under ten chats a share says nothing.
    if loose >= 10 && loose * 2 > total {
        let mut by: Vec<(&Project, i64)> = f.projects.iter().filter(|p| p.area().is_none()).filter_map(|p| f.weeks.get(&p.slug).map(|(a, b)| (p, a + b))).filter(|(_, n)| *n > 0).collect();
        by.sort_by_key(|(_, n)| -n);
        let known: i64 = by.iter().map(|(_, n)| n).sum();
        let mut evidence: Vec<Value> = by.iter().take(6).map(|(p, n)| proof(format!("{}: {}", p.short(), count(*n as usize, "chat", "chats")), project_href(&p.slug))).collect();
        if loose > known {
            evidence.push(proof(format!("In no project at all: {}", count((loose - known) as usize, "chat", "chats")), "#/library"));
        }
        let why = "Until they have one, nobody can say whether that work brings in money.".to_owned();
        out.push((78, note("chats-unsorted", "watch", format!("{loose} of your last {total} chats belong to no area"), why, evidence, ("Sort the projects", "#/projects"))));
    }
    let earning_chats: i64 = f.area_chats.iter().filter(|(a, _)| a.as_deref().is_some_and(earning)).map(|(_, n)| n).sum();
    if sorted >= 10 && (sorted - earning_chats) * 2 > sorted {
        let share = |n: i64| (n * 100 + sorted / 2) / sorted;
        let mut rows: Vec<(&str, i64)> = f.area_chats.iter().filter_map(|(a, n)| Some((a.as_deref()?, *n))).collect();
        rows.sort_by_key(|(_, n)| -n);
        let evidence = rows
            .iter()
            .take(7)
            .map(|(a, n)| {
                let name = f.areas.iter().find(|(id, _)| id == a).map(|(_, n)| n.as_str()).unwrap_or(a);
                proof(format!("{name}: {} ({}%)", count(*n as usize, "chat", "chats"), share(*n)), "#/projects")
            })
            .collect();
        let title = format!("{}% of your chats in the last two weeks were not about earning", share(sorted - earning_chats));
        let mut why = format!("{earning_chats} of {sorted} were on services, clients or products.");
        if loose > 0 {
            why.push_str(&format!(" {} more in no area {} not counted.", loose, if loose == 1 { "is" } else { "are" }));
        }
        out.push((86, note("time-not-earning", "watch", title, why, evidence, ("See the areas", "#/projects"))));
    }
}

fn last_work(p: &Project, now: i64) -> String {
    match p.active_at {
        None => "no chats or commits seen".into(),
        Some(t) => match (now - t).max(0) / DAY {
            0 => "worked on today".into(),
            1 => "last work yesterday".into(),
            n => format!("last work {n} days ago"),
        },
    }
}

fn question_rule(f: &Facts, out: &mut Vec<(u32, Value)>) {
    let asked = f.money.value().map(|m| list(m, "questions")).unwrap_or(&[]);
    // Money first: those answers unlock the numbers.
    let mut open: Vec<Value> = asked.iter().filter(|q| field(q, "answer").is_none()).filter_map(|q| Some(proof(field(q, "text")?, "#/money"))).collect();
    open.extend(f.questions.iter().map(|m| proof(m.title.clone(), memory_href(&m.id))));
    // The same question often stands on Money and in the notes: it is one question.
    let mut seen = HashSet::new();
    open.retain(|q| seen.insert(q["text"].as_str().unwrap_or("").to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")));
    if open.is_empty() {
        return;
    }
    let n = open.len();
    open.truncate(8);
    out.push((88, note("open-questions", "act", format!("{} waiting on you", count(n, "question is", "questions are")), "The work behind them stands still or guesses until you answer.".into(), open, ("Answer them", "#/brain"))));
}

fn upkeep_rules(f: &Facts, now: i64, out: &mut Vec<(u32, Value)>) {
    let mut old: Vec<(&Project, i64)> =
        f.projects.iter().filter(|p| p.is("now")).filter_map(|p| Some((p, f.briefs.get(&p.slug)?.age_days(now)))).filter(|(_, d)| *d > 30).collect();
    old.sort_by_key(|(_, d)| -d);
    if let Some((first, _)) = old.first() {
        let evidence = old.iter().take(8).map(|(p, d)| proof(format!("{}: written {d} days ago", p.short()), project_href(&p.slug))).collect();
        let title = format!("{} over 30 days old", count(old.len(), "Now brief is", "Now briefs are"));
        out.push((40, note("briefs-old", "watch", title, "Answers and next steps come from the briefs, so old ones mislead.".into(), evidence, ("Refresh the oldest", &project_href(&first.slug)))));
    }
    let missing: Vec<&Project> = f.projects.iter().filter(|p| p.is("now") && !f.briefs.contains_key(&p.slug)).collect();
    if let Some(first) = missing.first() {
        let evidence = missing.iter().take(8).map(|p| proof(format!("{}: no brief", p.short()), project_href(&p.slug))).collect();
        out.push((42, note("briefs-missing", "watch", format!("{} no brief", count(missing.len(), "Now project has", "Now projects have")), "Without one the brain knows only its chats.".into(), evidence, ("Write the first", &project_href(&first.slug)))));
    }
    let by: HashMap<&str, &Project> = f.projects.iter().map(|p| (p.slug.as_str(), p)).collect();
    let alive = |p: &Project| p.is("now") || p.is("next");
    let mut pairs: Vec<(&Project, &Project, usize)> =
        f.links.iter().filter_map(|(a, b, w)| Some((*by.get(a.as_str())?, *by.get(b.as_str())?, *w))).filter(|(a, b, w)| *w >= 3 && alive(a) && alive(b)).collect();
    pairs.sort_by_key(|(a, b, w)| (!(a.earns() && b.earns()), std::cmp::Reverse(*w)));
    if let Some((a, b, w)) = pairs.first() {
        let evidence = pairs.iter().take(4).map(|(a, b, w)| proof(format!("{} and {}: {w} mentions", a.short(), b.short()), project_href(&a.slug))).collect();
        let title = format!("{} and {} touch each other", a.short(), b.short());
        out.push((45, note("projects-touch", "watch", title, format!("Their briefs name each other {w} times. A change in one can break or help the other, so plan them together."), evidence, ("See the threads", "#/brain"))));
    }
}

fn good_rule(f: &Facts, now: i64, out: &mut Vec<(u32, Value)>) {
    let today = now.div_euclid(DAY);
    if let Some(m) = f.money.value() {
        let when = |v: &toml::Value| {
            let s = field(v, "date").or_else(|| field(v, "updated"))?;
            briefs::parse_date(&s).or_else(|| s.parse::<i64>().ok().map(|t| t.div_euclid(DAY)))
        };
        let fresh = |v: &&toml::Value| when(v).is_some_and(|d| (0..=14).contains(&(today - d)));
        let mut evidence: Vec<Value> = list(m, "deals")
            .iter()
            .filter(|d| field(d, "stage").as_deref() == Some("won"))
            .filter(fresh)
            .map(|d| proof(format!("Won: {}", field(d, "name").unwrap_or_else(|| "a deal".into())), "#/money"))
            .collect();
        evidence.extend(
            list(m, "entries").iter().filter(fresh).filter_map(|e| Some(proof(format!("Logged: {}{}", plain_number(number(e, "amount")?), field(e, "note").map(|n| format!(", {n}")).unwrap_or_default()), "#/money"))),
        );
        if !evidence.is_empty() {
            evidence.truncate(6);
            out.push((70, note("money-moved", "good", "A win in the last two weeks".into(), "Do more of whatever brought this in.".into(), evidence, ("Open money", "#/money"))));
            return;
        }
    }
    let mut moved: Vec<(&Project, i64, i64)> =
        f.projects.iter().filter_map(|p| f.weeks.get(&p.slug).map(|(a, b)| (p, *a, *b))).filter(|(_, a, b)| *a >= 2 && a > b).collect();
    moved.sort_by_key(|(p, a, b)| (!p.earns(), b - a));
    if let Some((p, a, b)) = moved.first() {
        let evidence = moved.iter().take(5).map(|(p, a, b)| proof(format!("{}: {} this week, {b} the week before", p.short(), count(*a as usize, "chat", "chats")), project_href(&p.slug))).collect();
        let why = format!("{} in the last 7 days, {b} in the 7 before.", count(*a as usize, "chat", "chats"));
        out.push((30, note("project-moved", "good", format!("{} is moving", p.short()), why, evidence, ("Open it", &project_href(&p.slug)))));
    }
}

/// How often each pair of projects is named in the other's brief, both ways added up.
fn mention_links(projects: &[Project], docs: &[Arc<briefs::Doc>]) -> Vec<(String, String, usize)> {
    let terms: Vec<(&str, Vec<String>)> = projects.iter().map(|p| (p.slug.as_str(), name_terms(&p.slug, &p.name))).collect();
    let mut links: BTreeMap<(String, String), usize> = BTreeMap::new();
    for d in docs.iter().filter(|d| terms.iter().any(|(s, _)| *s == d.name)) {
        let text = d.markdown.to_lowercase();
        for (slug, ts) in terms.iter().filter(|(s, _)| *s != d.name) {
            let n = ts.iter().map(|t| mentions(&text, t)).max().unwrap_or(0);
            if n > 0 {
                let key = if d.name.as_str() < *slug { (d.name.clone(), slug.to_string()) } else { (slug.to_string(), d.name.clone()) };
                *links.entry(key).or_default() += n;
            }
        }
    }
    links.into_iter().map(|((a, b), w)| (a, b, w)).collect()
}

// ---------------------------------------------------------------- graph

fn graph(projects: &[Project], areas: &[(String, String)], memories: &[Memory], links: &[(String, String, usize)], now: i64) -> Value {
    let mut nodes = vec![json!({"id": "you", "type": "core", "label": "You", "area": null, "project": null, "kind": null, "weight": 10.0, "status": null, "active_at": null, "href": "#/brain"})];
    let mut threads: Vec<Value> = Vec::new();
    let one = |x: f64| (x * 10.0).round() / 10.0;
    let mut slugs = HashSet::new();
    let mut weights: HashMap<&str, f64> = HashMap::new();
    for p in projects {
        slugs.insert(p.slug.as_str());
        let fresh = p.active_at.map(|t| (-((now - t).max(0) as f64) / (21.0 * DAY as f64)).exp()).unwrap_or(0.0);
        // 1 for an untouched project, about 8 for a busy one.
        let weight = one(1.0 + (1.0 + p.chats as f64).ln() * 1.1 + 2.5 * fresh);
        let area = p.area().filter(|a| areas.iter().any(|(id, _)| id == a));
        nodes.push(json!({"id": format!("project:{}", p.slug), "type": "project", "label": p.short(), "area": area, "project": p.slug, "kind": null, "weight": weight, "status": p.status, "active_at": p.active_at, "href": project_href(&p.slug)}));
        if let Some(a) = area {
            *weights.entry(a).or_default() += weight;
        }
        let to = area.map(|a| format!("area:{a}")).unwrap_or_else(|| "you".into());
        threads.push(json!({"a": format!("project:{}", p.slug), "b": to, "w": 1, "kind": "belongs"}));
    }
    for (id, name) in areas {
        let weight = one(2.0 + weights.get(id.as_str()).copied().unwrap_or(0.0).sqrt());
        nodes.push(json!({"id": format!("area:{id}"), "type": "area", "label": name, "area": id, "project": null, "kind": null, "weight": weight, "status": null, "active_at": null, "href": "#/projects"}));
        threads.push(json!({"a": format!("area:{id}"), "b": "you", "w": 1, "kind": "belongs"}));
    }
    for m in memories {
        let id = format!("memory:{}", m.id);
        let project = m.project.as_deref().filter(|p| slugs.contains(p));
        nodes.push(json!({"id": id, "type": "memory", "label": m.title, "area": null, "project": project, "kind": m.kind, "weight": if m.pinned { 2.0 } else { 1.0 }, "status": null, "active_at": m.updated, "href": memory_href(&m.id)}));
        threads.push(json!({"a": id, "b": project.map(|p| format!("project:{p}")).unwrap_or_else(|| "you".into()), "w": 1, "kind": "memory"}));
    }
    for (a, b, w) in links {
        threads.push(json!({"a": format!("project:{a}"), "b": format!("project:{b}"), "w": w, "kind": "mentions"}));
    }
    json!({"nodes": nodes, "threads": threads})
}

// ---------------------------------------------------------------- the index recall reads

/// Raise this when what the kept index holds changes: an older file is then built again.
const RECALL_VERSION: i64 = 1;

/// The part of Arqab's index that recall needs, held whole in memory. The full index is
/// many times larger and spread over the disk: on a busy hard disk one question took 28 s of
/// small reads. This one is read in a single piece from `recall.sqlite`, next to the full index.
///
/// The words of every message are indexed, but only the first `READ` characters of its text are kept.
#[derive(Default)]
pub struct Recall {
    index: Mutex<Option<Connection>>,
    /// The index has been read or built, so whoever waits for it waits milliseconds.
    ready: std::sync::atomic::AtomicBool,
    /// One refresh at a time.
    refreshing: Mutex<()>,
}

impl Recall {
    /// Keeps every search waiting until this is dropped.
    #[cfg(test)]
    pub(crate) fn hold(&self) -> MutexGuard<'_, Option<Connection>> {
        locked(&self.index)
    }
}

fn recall_file(app: &App) -> PathBuf {
    app.db_path.with_file_name("recall.sqlite")
}

/// Runs a read on recall's index. Never waits for the shared connection.
fn with_recall<T>(app: &App, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let mut g = locked(&app.recall.index);
    if g.is_none() {
        *g = Some(load_recall(&recall_file(app)).or_else(|_| build_recall(app))?);
        app.recall.ready.store(true, std::sync::atomic::Ordering::Release);
    }
    f(g.as_ref().expect("it was just put there"))
}

fn build_recall(app: &App) -> Result<Connection> {
    // All of the full index is needed. In one go that takes a disk 2 s; page by page, minutes.
    if let Ok(mut f) = std::fs::File::open(&app.db_path) {
        let _ = std::io::copy(&mut std::io::BufReader::with_capacity(4 << 20, &mut f), &mut std::io::sink());
    }
    let mut c = Connection::open_in_memory()?;
    if let Some(news) = read_news(app, &HashMap::new())? {
        apply_news(&mut c, news)?;
    }
    Ok(c)
}

/// The projects as the app shows them, without waiting while recall's index is being built.
pub(crate) fn projects_soon(app: &App) -> Result<Vec<Value>> {
    if app.recall.ready.load(std::sync::atomic::Ordering::Acquire) {
        with_recall(app, |c| effective_projects(app, c))
    } else {
        effective_projects(app, &app.own_conn()?)
    }
}

/// Brings recall's index up to date with the full one. The copy on disk is written behind it:
/// that is the thread handed back.
pub(crate) fn refresh_recall(app: &App) -> Result<Option<std::thread::JoinHandle<()>>> {
    let _one = locked(&app.recall.refreshing);
    let marks = with_recall(app, |c| {
        let mut st = c.prepare_cached("SELECT id, mark FROM marks")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<HashMap<String, String>>>()?)
    })?;
    // Questions are answered while this reads the disk.
    let news = read_news(app, &marks)?;
    let file = recall_file(app);
    if news.is_none() && file.is_file() {
        return Ok(None);
    }
    let bytes = {
        let mut g = locked(&app.recall.index);
        let c = g.as_mut().ok_or_else(|| anyhow!("recall's index is gone"))?;
        if let Some(news) = news {
            if let Err(e) = apply_news(c, news) {
                *g = None;
                return Err(e);
            }
        }
        image_of(c)?
    };
    Ok(Some(std::thread::spawn(move || {
        if let Err(e) = save_recall(&file, &bytes) {
            eprintln!("recall's index was not saved to {}: {e}", file.display());
        }
    })))
}

/// Next to it first, then swapped in, so a crash never leaves half a file.
fn save_recall(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static SAVING: Mutex<()> = Mutex::new(());
    let _one = locked(&SAVING);
    let tmp = file.with_extension("sqlite.tmp");
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, bytes)?;
        if !cfg!(test) {
            f.sync_all()?; // no test can see it, and a busy disk takes a second for each
        }
        drop(f);
        std::fs::rename(&tmp, file)
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What changed in the full index since the marks were set.
struct News {
    /// How the tables below are made; the same as in the full index.
    schema: Vec<String>,
    projects: Rows,
    sessions: Rows,
    briefs: Vec<briefs::Kept>,
    /// Chats whose messages are to be dropped.
    gone: Vec<String>,
    messages: Vec<Message>,
    marks: Vec<(String, String)>,
}

type Rows = Vec<Vec<rusqlite::types::Value>>;

struct Message {
    row: i64,
    chat: String,
    idx: i64,
    role: String,
    at: Option<i64>,
    text: String,
}

/// Marks what is not a chat: no chat has an empty id.
const TABLES: &str = "";

fn read_news(app: &App, marks: &HashMap<String, String>) -> Result<Option<News>> {
    let mut c = app.own_conn()?;
    let c = c.transaction()?; // one moment in time, even while the indexer writes
    let all = |sql: &str| -> Result<Rows> {
        let mut st = c.prepare(sql)?;
        let n = st.column_count();
        let rows = st.query_map([], |r| (0..n).map(|i| r.get(i)).collect())?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    let (projects, sessions) = (all("SELECT * FROM projects")?, all("SELECT * FROM sessions")?);
    briefs::list_briefs(&app.cfg.library_dir)?;
    let briefs = briefs::kept(&app.cfg.library_dir);
    let schema: Vec<String> = c
        .prepare("SELECT sql FROM sqlite_master WHERE tbl_name IN ('projects', 'sessions') AND sql IS NOT NULL ORDER BY type DESC, name")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let tables = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{projects:?}{sessions:?}{schema:?}").hash(&mut h);
        briefs.iter().for_each(|b| (&b.path, b.mtime, b.size).hash(&mut h));
        format!("{:x}", h.finish())
    };
    // A chat read again gets new rows, or comes from a file with another time or size.
    let mut now: HashMap<String, String> = c
        .prepare(
            "SELECT s.id, COALESCE(o.mtime, 0) || ' ' || COALESCE(o.size, 0) || ' ' || COALESCE(s.updated_at, 0) || ' '
                    || (SELECT COUNT(*) || ' ' || COALESCE(SUM(m.rowid), 0) FROM messages m WHERE m.session_id = s.id)
             FROM sessions s LEFT JOIN indexed_origins o ON o.origin = s.origin",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    now.insert(TABLES.into(), tables);
    let gone: Vec<String> = marks.iter().filter(|(id, m)| !id.is_empty() && now.get(*id) != Some(*m)).map(|(id, _)| id.clone()).collect();
    now.retain(|id, m| marks.get(id) != Some(m));
    if gone.is_empty() && now.is_empty() {
        return Ok(None);
    }
    let mut messages = Vec::new();
    let mut st = c.prepare("SELECT rowid, session_id, idx, role, ts, text FROM messages WHERE session_id = ?1")?;
    for id in now.keys().filter(|id| !id.is_empty()) {
        let rows = st.query_map([id], |r| Ok(Message { row: r.get(0)?, chat: r.get(1)?, idx: r.get(2)?, role: r.get(3)?, at: r.get(4)?, text: r.get(5)? }))?;
        for m in rows {
            messages.push(m?);
        }
    }
    // In the order of the full index, so that equally good hits keep their order.
    messages.sort_by_key(|m| m.row);
    Ok(Some(News { schema, projects, sessions, briefs, gone, messages, marks: now.into_iter().collect() }))
}

fn apply_news(c: &mut Connection, news: News) -> Result<()> {
    let first = c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0;
    let tx = c.transaction()?;
    if first {
        tx.execute_batch(&format!(
            "CREATE TABLE marks (id TEXT PRIMARY KEY, mark TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE briefs (path TEXT PRIMARY KEY, mtime INTEGER NOT NULL, size INTEGER NOT NULL, doc TEXT NOT NULL);
             CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, idx INTEGER NOT NULL, role TEXT NOT NULL, ts INTEGER, text TEXT NOT NULL);
             CREATE INDEX messages_session ON messages(session_id);
             CREATE VIRTUAL TABLE messages_fts USING fts5(text, content = '', contentless_delete = 1, tokenize = 'unicode61');
             PRAGMA user_version = {RECALL_VERSION};"
        ))?;
    }
    tx.execute_batch("DROP TABLE IF EXISTS projects; DROP TABLE IF EXISTS sessions; DELETE FROM briefs;")?;
    for sql in &news.schema {
        tx.execute_batch(sql)?;
    }
    for (table, rows) in [("projects", &news.projects), ("sessions", &news.sessions)] {
        let Some(n) = rows.first().map(Vec::len) else { continue };
        let mut put = tx.prepare(&format!("INSERT INTO {table} VALUES ({})", vec!["?"; n].join(", ")))?;
        for r in rows {
            put.execute(rusqlite::params_from_iter(r))?;
        }
    }
    {
        let mut put = tx.prepare("INSERT INTO briefs VALUES (?1, ?2, ?3, ?4)")?;
        for b in &news.briefs {
            put.execute(params![b.path, b.mtime, b.size, b.doc])?;
        }
        // Every row that goes, before any that comes: a new chat may reuse the numbers of an old one.
        let mut fts = tx.prepare("DELETE FROM messages_fts WHERE rowid IN (SELECT id FROM messages WHERE session_id = ?1)")?;
        let mut old = tx.prepare("DELETE FROM messages WHERE session_id = ?1")?;
        let mut mark = tx.prepare("DELETE FROM marks WHERE id = ?1")?;
        for id in &news.gone {
            fts.execute([id])?;
            old.execute([id])?;
            mark.execute([id])?;
        }
        let mut words = tx.prepare("INSERT INTO messages_fts (rowid, text) VALUES (?1, ?2)")?;
        let mut text = tx.prepare("INSERT INTO messages (id, session_id, idx, role, ts, text) VALUES (?1, ?2, ?3, ?4, ?5, substr(?6, 1, ?7))")?;
        for m in &news.messages {
            words.execute(params![m.row, m.text])?;
            text.execute(params![m.row, m.chat, m.idx, m.role, m.at, m.text, READ as i64])?;
        }
        let mut mark = tx.prepare("INSERT OR REPLACE INTO marks VALUES (?1, ?2)")?;
        for (id, m) in &news.marks {
            mark.execute([id, m])?;
        }
    }
    if first {
        tx.execute_batch("INSERT INTO messages_fts (messages_fts) VALUES ('optimize')")?;
    }
    Ok(tx.commit()?)
}

/// The whole index as the bytes of its file.
fn image_of(c: &Connection) -> Result<Vec<u8>> {
    use rusqlite::ffi;
    let mut size = 0i64;
    // SAFETY: the connection is open for the whole call. SQLite hands over a buffer of `size`
    // bytes that is ours to free, and it is copied before that.
    unsafe {
        let p = ffi::sqlite3_serialize(c.handle(), c"main".as_ptr(), &mut size, 0);
        anyhow::ensure!(!p.is_null(), "recall's index could not be copied");
        let bytes = std::slice::from_raw_parts(p, size as usize).to_vec();
        ffi::sqlite3_free(p.cast());
        Ok(bytes)
    }
}

fn load_recall(file: &Path) -> Result<Connection> {
    use rusqlite::ffi;
    let bytes = std::fs::read(file)?;
    anyhow::ensure!(bytes.starts_with(b"SQLite format 3\0"), "not an index");
    let c = Connection::open_in_memory()?;
    let n = bytes.len();
    // SAFETY: the buffer comes from SQLite's own allocator and holds `n` bytes. From
    // sqlite3_deserialize on it belongs to SQLite, which frees it even when that call fails.
    unsafe {
        let p = ffi::sqlite3_malloc64(n as u64).cast::<u8>();
        anyhow::ensure!(!p.is_null(), "no memory for recall's index");
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, n);
        let rc = ffi::sqlite3_deserialize(c.handle(), c"main".as_ptr(), p, n as i64, n as i64, (ffi::SQLITE_DESERIALIZE_FREEONCLOSE | ffi::SQLITE_DESERIALIZE_RESIZEABLE) as _);
        anyhow::ensure!(rc == ffi::SQLITE_OK, "recall's index could not be opened");
    }
    anyhow::ensure!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == RECALL_VERSION, "made by another version");
    // The briefs come with it: only those that changed since are read again.
    let mut st = c.prepare("SELECT path, mtime, size, doc FROM briefs")?;
    let kept = st.query_map([], |r| Ok(briefs::Kept { path: r.get(0)?, mtime: r.get(1)?, size: r.get(2)?, doc: r.get(3)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(st);
    kept.into_iter().for_each(briefs::put_back);
    Ok(c)
}

// ---------------------------------------------------------------- endpoints

/// The last step of every answer: no secret leaves, whatever it was quoted from.
fn send(mut v: Value) -> ApiResult {
    mask_json(&mut v);
    Ok(Json(v))
}

fn projects_now(app: &App) -> Result<Vec<Project>> {
    with_recall(app, |c| load_projects(app, c))
}

fn top_areas(app: &App) -> Vec<(String, String)> {
    app.organize().0.categories.iter().map(|c| (c.id.clone(), c.name.clone())).collect()
}

fn remembered(app: &App, projects: &[Project]) -> Vec<Memory> {
    all_memories(&app.cfg.library_dir, &app.cfg.claude_dir, projects)
}

#[derive(Deserialize, Default)]
struct MemoriesQ {
    q: Option<String>,
    kind: Option<String>,
    project: Option<String>,
    limit: Option<usize>,
}

/// Every word of `q` must be in the title, text, tags or project; the last may be half typed.
fn matches(m: &Memory, q: &str) -> bool {
    let hay = format!("{} {} {} {}", m.title, m.body, m.tags.join(" "), m.project.as_deref().unwrap_or("")).to_lowercase();
    let found = words(&hay);
    q.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).all(|w| {
        let s = stem(w);
        found.iter().any(|h| h.stem == s || hay[h.at..h.end].starts_with(w))
    })
}

fn memories_json(all: Vec<Memory>, q: &MemoriesQ) -> Value {
    let given = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let (text, kind, project) = (given(&q.q), given(&q.kind), given(&q.project));
    let found: Vec<Memory> = all.into_iter().filter(|m| project.is_none() || m.project == project).filter(|m| text.as_ref().is_none_or(|t| matches(m, t))).collect();
    // Counted before the kind filter, so the filter buttons keep their numbers.
    let mut by_kind: BTreeMap<&str, usize> = KINDS.iter().map(|k| (*k, 0)).collect();
    for m in &found {
        if let Some(n) = by_kind.get_mut(m.kind.as_str()) {
            *n += 1;
        }
    }
    let counts = json!({"by_kind": by_kind, "total": found.len()});
    let list: Vec<&Memory> = found.iter().filter(|m| kind.as_ref().is_none_or(|k| *k == m.kind)).take(q.limit.unwrap_or(500).min(2000)).collect();
    json!({"memories": list, "counts": counts})
}

async fn get_memories(State(app): State<Shared>, Query(q): Query<MemoriesQ>) -> ApiResult {
    let v = blocking(move || {
        let projects = projects_now(&app)?;
        let all = remembered(&app, &projects);
        let news = (q.q.is_none() && q.kind.is_none() && q.project.is_none()).then(|| Looks::load(&app.cfg.library_dir).news(&all, briefs::now_unix()));
        let mut v = memories_json(all, &q);
        if let Some((since, ids)) = news {
            v["news"] = json!({"since": since, "ids": ids});
        }
        Ok(v)
    })
    .await?;
    send(v)
}

// ---------------------------------------------------------------- what is new

/// When the owner last looked at the brain, and which notes it held then. By id and not by date:
/// many notes carry only a day, or none, and a note can be older than the day it got here.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Looks {
    /// The last time the brain was on screen, and what it held.
    last: i64,
    seen: HashSet<String>,
    /// The same for the visit before this one: what is new is measured from there.
    since: i64,
    known: HashSet<String>,
    /// The notes that were opened: read is read, however short ago the last look was.
    read: HashSet<String>,
}

/// Coming back within this time is still the same look, so a reload does not empty the news.
const LOOK: i64 = 30 * 60;

impl Looks {
    fn file(library: &Path) -> PathBuf {
        library.join("brain-looked.json")
    }

    /// A file that is missing or broken only means the news counts from yesterday.
    fn load(library: &Path) -> Looks {
        std::fs::read(Self::file(library)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Since when, and the ids of the notes that came after it, the newest first.
    fn news(&self, all: &[Memory], now: i64) -> (i64, Vec<String>) {
        let (since, known) = match self.last {
            0 => (now - DAY, None),
            last if now - last > LOOK => (last, Some(&self.seen)),
            _ => (self.since, Some(&self.known)),
        };
        // Before the first look only dated notes can be told apart from old ones.
        let mut new: Vec<&Memory> = all.iter().filter(|m| known.map_or(m.created.is_some_and(|t| t >= since), |k| !k.contains(&m.id))).filter(|m| !self.read.contains(&m.id)).collect();
        new.sort_by_key(|m| std::cmp::Reverse(m.created.or(m.updated)));
        (since, new.into_iter().map(|m| m.id.clone()).collect())
    }

    fn look(self, all: &[Memory], now: i64) -> Looks {
        let (since, new) = self.news(all, now);
        let seen: HashSet<String> = all.iter().map(|m| m.id.clone()).collect();
        // A note that is gone needs no mark.
        let read = self.read.intersection(&seen).cloned().collect();
        let known = match self.last {
            0 => seen.iter().filter(|id| !new.contains(id)).cloned().collect(),
            last if now - last > LOOK => self.seen,
            _ => self.known,
        };
        Looks { last: now, seen, since, known, read }
    }
}

/// The page says it showed what is new. Reading the notes alone never counts as a look.
async fn post_looked(State(app): State<Shared>) -> ApiResult {
    blocking(move || {
        let all = remembered(&app, &projects_now(&app)?);
        let _one = writing();
        let lib = &app.cfg.library_dir;
        let looks = Looks::load(lib).look(&all, briefs::now_unix());
        write_atomic(&Looks::file(lib), &serde_json::to_string(&looks)?)
    })
    .await?;
    send(json!({"ok": true}))
}

/// One note was opened, so it is no longer new. The rest stays new.
async fn post_read(State(app): State<Shared>, Json(q): Json<IdQ>) -> ApiResult {
    if !valid_id(&q.id) {
        return Err(bad("No note has that id"));
    }
    blocking(move || {
        let _one = writing();
        let lib = &app.cfg.library_dir;
        let mut looks = Looks::load(lib);
        if looks.read.insert(q.id) {
            write_atomic(&Looks::file(lib), &serde_json::to_string(&looks)?)?;
        }
        Ok(())
    })
    .await?;
    send(json!({"ok": true}))
}

#[derive(Deserialize)]
struct IdQ {
    id: String,
}

async fn get_memory(State(app): State<Shared>, Query(q): Query<IdQ>) -> ApiResult {
    if !valid_id(&q.id) {
        return Err(bad("That is not a memory id."));
    }
    let found = blocking(move || {
        let projects = projects_now(&app)?;
        Ok(remembered(&app, &projects).into_iter().find(|m| m.id == q.id))
    })
    .await?;
    match found {
        Some(m) => send(json!(m)),
        None => Err(refuse(StatusCode::NOT_FOUND, "That memory is not here any more.")),
    }
}

async fn post_memory(State(app): State<Shared>, Json(m): Json<MemoryIn>) -> ApiResult {
    let lib = app.cfg.library_dir.clone();
    let saved = tokio::task::spawn_blocking(move || save_memory(&lib, m, briefs::now_unix())).await.map_err(broke)??;
    send(json!(saved))
}

async fn post_forget(State(app): State<Shared>, Json(q): Json<IdQ>) -> ApiResult {
    let lib = app.cfg.library_dir.clone();
    let id = q.id.clone();
    let to = tokio::task::spawn_blocking(move || forget_memory(&lib, &q.id, briefs::now_unix())).await.map_err(broke)??;
    send(json!({"ok": true, "id": id, "trash": to}))
}

#[derive(Deserialize)]
struct AskQ {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
}

fn ask(app: &App, text: &str, limit: usize) -> Result<Value> {
    let start = Instant::now();
    let areas = top_areas(app);
    let (projects, path_slugs, question, hits) = with_recall(app, |c| {
        let projects = load_projects(app, c)?;
        let mut st = c.prepare_cached("SELECT path, slug FROM projects WHERE slug IS NOT NULL")?;
        let pairs = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        let slug_paths: HashMap<String, String> = pairs.iter().map(|(p, s)| (s.clone(), p.clone())).collect();
        let question = understand(text, &projects, &areas);
        let hits = if question.terms.is_empty() { vec![] } else { find_chats(c, &question, &slug_paths)? };
        Ok((projects, pairs.into_iter().collect::<HashMap<_, _>>(), question, hits))
    })?;
    if question.terms.is_empty() {
        return Ok(json!({"q": text, "answers": [], "projects": [], "took_ms": start.elapsed().as_millis() as u64}));
    }
    let docs = briefs::list_briefs(&app.cfg.library_dir)?;
    let (money, mark) = Money::load(&app.cfg.library_dir);
    let library = library_passages(&remembered(app, &projects), &docs, &projects, money.value(), &mark, &plan::list(&app.cfg.library_dir).unwrap_or_default(), &crate::money::stands(&app.cfg.library_dir));
    let chats: Vec<Passage> = hits.into_iter().map(|h| chat_passage(h, &path_slugs)).collect();
    let named: HashSet<String> = question.terms.iter().flat_map(|t| t.projects.clone()).collect();
    let got = answer(question, &library, chats, &projects, briefs::now_unix(), limit);
    let mut found: Vec<(&Project, usize)> = projects.iter().filter_map(|p| Some((p, *got.hits.get(&p.slug)?))).collect();
    found.sort_by_key(|(p, n)| (!named.contains(&p.slug), std::cmp::Reverse(*n)));
    let found: Vec<Value> = found.iter().take(8).map(|(p, n)| json!({"slug": p.slug, "name": p.name, "hits": n})).collect();
    Ok(json!({"q": text, "answers": got.answers, "projects": found, "took_ms": start.elapsed().as_millis() as u64}))
}

async fn get_ask(State(app): State<Shared>, Query(q): Query<AskQ>) -> ApiResult {
    let v = blocking(move || ask(&app, q.q.trim(), q.limit.unwrap_or(16).clamp(1, 50))).await?;
    send(v)
}

async fn get_graph(State(app): State<Shared>) -> ApiResult {
    let v = blocking(move || {
        let projects = projects_now(&app)?;
        let docs = briefs::list_briefs(&app.cfg.library_dir)?;
        Ok(graph(&projects, &top_areas(&app), &remembered(&app, &projects), &mention_links(&projects, &docs), briefs::now_unix()))
    })
    .await?;
    send(v)
}

/// Chats per project since a time.
fn chats_between(c: &Connection, from: i64, to: i64) -> rusqlite::Result<Vec<(Option<String>, i64)>> {
    let mut st = c.prepare_cached(
        "SELECT p.slug, COUNT(*) FROM sessions s LEFT JOIN projects p ON p.path = s.project_path
         WHERE s.parent_id IS NULL AND s.updated_at >= ?1 AND s.updated_at < ?2 GROUP BY p.slug",
    )?;
    let rows = st.query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

fn gather(app: &App, now: i64) -> Result<Facts> {
    let (projects, two_weeks, week, before) = with_recall(app, |c| {
        let end = now + DAY;
        Ok((load_projects(app, c)?, chats_between(c, now - 14 * DAY, end)?, chats_between(c, now - 7 * DAY, end)?, chats_between(c, now - 14 * DAY, now - 7 * DAY)?))
    })?;
    let area_of: HashMap<&str, &str> = projects.iter().filter_map(|p| Some((p.slug.as_str(), p.area()?))).collect();
    let mut area_chats: BTreeMap<Option<String>, i64> = BTreeMap::new();
    for (slug, n) in &two_weeks {
        *area_chats.entry(slug.as_deref().and_then(|s| area_of.get(s)).map(|a| a.to_string())).or_default() += n;
    }
    let mut weeks: HashMap<String, (i64, i64)> = HashMap::new();
    for (slug, n) in week {
        weeks.entry(slug.unwrap_or_default()).or_default().0 += n;
    }
    for (slug, n) in before {
        weeks.entry(slug.unwrap_or_default()).or_default().1 += n;
    }
    let docs = briefs::list_briefs(&app.cfg.library_dir)?;
    let links = mention_links(&projects, &docs);
    let questions = remembered(app, &projects).into_iter().filter(|m| m.kind == "question" && !m.tags.iter().any(|t| t == "answered")).collect();
    Ok(Facts {
        links,
        questions,
        briefs: docs.into_iter().map(|d| (d.name.clone(), d)).collect(),
        areas: top_areas(app),
        money: Money::load(&app.cfg.library_dir).0,
        area_chats: area_chats.into_iter().collect(),
        weeks,
        now_limit: app.cfg.now_limit,
        projects,
    })
}

/// Reads everything a question needs, so that the first one does not have to.
pub(crate) fn warm(app: &App) -> Result<()> {
    if ask(app, "goal", 1).is_ok() {
        return Ok(());
    }
    // The kept index may be damaged or from another program: one more try with a new one.
    let fresh = build_recall(app)?;
    *locked(&app.recall.index) = Some(fresh);
    ask(app, "goal", 1).map(drop)
}

async fn get_insights(State(app): State<Shared>) -> ApiResult {
    let v = blocking(move || {
        let now = briefs::now_unix();
        Ok(insights(&gather(&app, now)?, now))
    })
    .await?;
    send(json!({ "insights": v }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_200_000; // 2026-12-25

    struct Lib(PathBuf);

    impl Lib {
        fn new(name: &str) -> Lib {
            let dir = std::env::temp_dir().join(format!("arqab-memory-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("plans")).unwrap();
            Lib(dir)
        }
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn project(slug: &str, name: &str, category: &str, status: &str, days: i64) -> Project {
        Project {
            slug: slug.into(),
            name: name.into(),
            category: Some(category.into()),
            status: Some(status.into()),
            chats: 3,
            active_at: Some(NOW - days * DAY),
            paths: vec![format!("~/{slug}")],
            known: true,
        }
    }

    fn doc(slug: &str, markdown: &str) -> Arc<briefs::Doc> {
        Arc::new(briefs::Doc { name: slug.into(), path: slug.into(), meta: Default::default(), markdown: markdown.into(), has_frontmatter: false, modified: NOW - 19 * DAY })
    }

    const DECISIONS: &str = "# Decisions\n\n## Goal (stated 2026-12-12)\n10K MRR by the end of June 2027, when the lease ends. Sell to bakeries first,\nthen to cafés.\n\n## Department picks (2026-12-12)\n- **Money:** care plans, workshops, CRUMBLEDESK paid tier.\n- **Sales:** no door knocking. Short videos for the care plans,\n  with Ploverbell as proof.\n  - nested detail\n\n## Open questions from the departments (unanswered)\n- Did Flourwhisk reply?\n- ~~Settled already~~\n\n## Look (2026-12-18)\n- **Logo (2026-12-19):** the owner's own drawing.\n";

    #[test]
    fn decisions_split_into_items_with_dates() {
        let all = parse_decisions(Path::new("DECISIONS.md"), DECISIONS, 5);
        let titles: Vec<&str> = all.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(
            titles,
            ["10K MRR by the end of June 2027, when the lease ends.", "Money: care plans, workshops, CRUMBLEDESK paid tier.", "Sales: no door knocking.", "Did Flourwhisk reply?", "Logo: the owner's own drawing."]
        );
        assert!(all[2].body.contains("with Ploverbell as proof.\n- nested detail"), "{}", all[2].body);
        assert_eq!(all[2].tags, ["Department picks"]);
        assert_eq!(all[2].created, parse_when("2026-12-12"));
        assert_eq!(all[4].created, parse_when("2026-12-19"));
        assert_eq!((all[3].kind.as_str(), all[3].created), ("question", None));
        assert!(all.iter().all(|m| !m.editable && valid_id(&m.id)));
    }

    #[test]
    fn a_memory_is_saved_read_changed_and_forgotten() {
        let lib = Lib::new("save");
        let new = MemoryIn { kind: Some("lesson".into()), title: Some("Ship: small\nthings".into()), body: Some("Because **it** works.\n\n- one".into()), project: Some("arqab".into()), tags: Some(vec!["a".into(), "b, a".into()]), ..Default::default() };
        let m = save_memory(&lib.0, new, NOW).unwrap();
        assert!(m.id.starts_with("2026-12-25-ship-small-things-"), "{}", m.id);
        assert_eq!((m.title.as_str(), m.body.as_str(), m.created), ("Ship: small things", "Because **it** works.\n\n- one", Some(NOW)));
        assert_eq!((m.tags.clone(), m.project.as_deref(), m.editable), (vec!["a".to_owned(), "b".into()], Some("arqab"), true));
        // A field added by hand survives, and fields left out keep their value.
        let path = memory_path(&lib.0, &m.id).unwrap();
        let text = std::fs::read_to_string(&path).unwrap().replacen("---\n", "---\nmood: calm\n", 1);
        std::fs::write(&path, text).unwrap();
        let m2 = save_memory(&lib.0, MemoryIn { id: Some(m.id.clone()), pinned: Some(true), project: Some("".into()), ..Default::default() }, NOW + 60).unwrap();
        assert_eq!((m2.pinned, m2.project, m2.title, m2.body), (true, None, m.title, m.body));
        assert_eq!((m2.created, m2.updated), (Some(NOW), Some(NOW + 60)));
        assert!(std::fs::read_to_string(&path).unwrap().contains("mood: calm"));
        assert_eq!(all_memories(&lib.0, &lib.0, &[]).len(), 1);
        let to = forget_memory(&lib.0, &m.id, NOW).unwrap();
        assert!(!path.exists() && to.is_file() && to.parent().unwrap().ends_with(".trash"));
        assert!(all_memories(&lib.0, &lib.0, &[]).is_empty());
        assert_eq!(forget_memory(&lib.0, &m.id, NOW).unwrap_err().0, StatusCode::NOT_FOUND);
        let bad_kind = MemoryIn { kind: Some("rant".into()), title: Some("x".into()), ..Default::default() };
        assert_eq!(save_memory(&lib.0, bad_kind, NOW).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert!(save_memory(&lib.0, MemoryIn::default(), NOW).is_err());
    }

    #[test]
    fn a_source_is_kept_when_it_makes_sense() {
        let lib = Lib::new("source");
        let save = |source: &str| {
            let m: MemoryIn = serde_json::from_str(&format!("{{\"title\": \"x\", \"extra\": [1], \"source\": {source}}}")).unwrap();
            let s = save_memory(&lib.0, m, NOW).unwrap().source;
            (s.kind, s.title, s.href)
        };
        assert_eq!(save("{\"type\": \"chat\", \"title\": \"T\", \"href\": \"#/c/a\", \"idx\": 3}"), ("chat".into(), Some("T".into()), Some("#/c/a".into())));
        for wrong in ["{\"type\": \"chat\", \"href\": \"https://x.y\"}", "{\"type\": \"rumour\"}", "\"chat\"", "null", "7"] {
            assert_eq!(save(wrong), ("you".into(), None, None), "{wrong}");
        }
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        let lib = Lib::new("ids");
        let outside = lib.0.join("organize.md");
        std::fs::write(&outside, "keep").unwrap();
        for id in ["", ".", "..", "../organize", "..\\organize", "/etc/passwd", "C:\\x", "c:x", "a/b", "a.b", ".trash", "-a", "con", "A", "é", "a\0b", &"a".repeat(101)] {
            assert!(memory_path(&lib.0, id).is_err(), "{id:?}");
            assert!(forget_memory(&lib.0, id, NOW).is_err(), "{id:?}");
            let m = MemoryIn { id: Some(id.to_owned()), title: Some("x".into()), ..Default::default() };
            assert!(id.is_empty() || save_memory(&lib.0, m, NOW).is_err(), "{id:?}");
        }
        assert_eq!(std::fs::read_to_string(outside).unwrap(), "keep");
        assert!(memory_path(&lib.0, "2026-12-25-ok-1a2b3").is_ok());
    }

    /// Made up, and put together here so no scanner takes them for real ones.
    fn fakes() -> Vec<(String, &'static str)> {
        let r = "Q7f3Kz9LmX2vB8nT4wYc";
        vec![
            (format!("postgres://app:{r}@db.example.com:5432/x"), "postgres://[hidden]@db.example.com:5432/x"),
            ("redis://:p/w#1@host".into(), "redis://[hidden]@host"),
            (format!("use {}{r} now", "sk_live_"), "use [hidden] now"),
            (format!("{}{r}", "sk_test_"), "[hidden]"),
            (format!("{}{r}", "rk_live_"), "[hidden]"),
            (format!("{}{r}", "whsec_"), "[hidden]"),
            (format!("{}api03-{r}-{r}", "sk-ant-"), "[hidden]"),
            (format!("({}{r})", "sk-"), "([hidden])"),
            (format!("{}{r}{r}", "ghp_"), "[hidden]"),
            (format!("{}11ABC_{r}", "github_pat_"), "[hidden]"),
            (format!("{}IOSFODNN7EXAMPLE", "AKIA"), "[hidden]"),
            (format!("{}-123456789-{r}", "xoxb"), "[hidden]"),
            (format!("{}hbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.{r}.", "eyJ"), "[hidden]."),
            (format!("bot 1234567890:{r}{} ok", "AAH-_abcdefghij"), "bot [hidden] ok"),
            ("password: hunter2024".into(), "password: [hidden]"),
            ("**Password:** correcthorse".into(), "**Password:** [hidden]"),
            ("DB_PASSWORD=letmein".into(), "DB_PASSWORD=[hidden]"),
            ("{\"client_secret\": \"two words\"}".into(), "{\"client_secret\": \"[hidden]\"}"),
            ("API key: zx81zx81".into(), "API key: [hidden]"),
            ("apiKey = 'abcdefgh'".into(), "apiKey = '[hidden]'"),
            ("X_TOKEN=abcdef123".into(), "X_TOKEN=[hidden]"),
            ("the password is abc123, ok".into(), "the password is [hidden], ok"),
            (format!("Authorization: Bearer {r}"), "Authorization: Bearer [hidden]"),
            ("PASS=letmein".into(), "PASS=[hidden]"),
            ("pin: 4821".into(), "pin: [hidden]"),
            ("password hunter2 works".into(), "password [hidden] works"),
            ("the password was hunter2.".into(), "the password was [hidden]."),
            ("Password (admin): Zebra77".into(), "Password (admin): [hidden]"),
            ("login --password letmein".into(), "login --password [hidden]"),
            ("| Password | hunter2 |".into(), "| Password | [hidden] |"),
            ("mot de passe: Zebre77".into(), "mot de passe: [hidden]"),
            ("ENCRYPTION_KEY=abcdefgh".into(), "ENCRYPTION_KEY=[hidden]"),
            ("APP_SECRET=abcdefgh".into(), "APP_SECRET=[hidden]"),
            ("password: $ecret99".into(), "password: [hidden]"),
            ("password: /x9/hunter".into(), "password: [hidden]"),
            ("password: a,b;c9d!".into(), "password: [hidden]!"),
            ("Authorization: Basic dXNlcjpwYXNz".into(), "Authorization: Basic [hidden]"),
            ("curl -H 'Cookie: a=x1; b=y2' u".into(), "curl -H 'Cookie: [hidden]' u"),
            ("curl -u me:hunter2 https://a.b".into(), "curl -u [hidden] https://a.b"),
            ("mysql -uroot -phunter2 db".into(), "mysql -uroot -p[hidden] db"),
            ("sshpass -p hunter2 ssh x".into(), "sshpass -p [hidden] ssh x"),
            ("https://hunter2@github.com/a/b".into(), "https://[hidden]@github.com/a/b"),
            ("https://a.b/x?token=hunter2&x=1".into(), "https://a.b/x?token=[hidden]&x=1"),
            ("echo \"{\\\"client_secret\\\":\\\"hunter2\\\"}\"".into(), "echo \"{\\\"client_secret\\\":\\\"[hidden]\\\"}\""),
            ("$env:ARQAB_TOKEN = \"hunter2\"".into(), "$env:ARQAB_TOKEN = \"[hidden]\""),
            (format!("{}a0Af_{r}.x", "ya29."), "[hidden]"),
            (format!("{}{r}", "dop_v1_"), "[hidden]"),
            (format!("{}{r}", "sbp_"), "[hidden]"),
            (format!("{}{r}", "shpat_"), "[hidden]"),
            (format!("{}{r}", "tvly-"), "[hidden]"),
            (format!("{}{r}.{r}-x.", "SG."), "[hidden]."),
            (format!("the key for maps is {r}9aB4"), "the key for maps is [hidden]"),
            (format!("api token, hex: {}", "9f86d081884c7d659a2feaa0c55ad015"), "api token, hex: [hidden]"),
            ("a\n-----BEGIN RSA PRIVATE KEY-----\nMIIB\n-----END RSA PRIVATE KEY-----".into(), "a\n[hidden]-----END RSA PRIVATE KEY-----"),
        ]
    }

    #[test]
    fn secrets_are_masked_and_ordinary_text_is_not() {
        for (text, want) in fakes() {
            assert_eq!(mask_secrets(&text), want);
            // Masking twice changes nothing.
            assert_eq!(mask_secrets(want), want);
        }
        for fine in [
            "live keys (`sk_live_`) were added",
            "chat 0a1b2c3d-1111-4222-8333-944455556666",
            "commit 5abc2ef5abc2ef5abc2ef5abc2ef5abc2ef5abc2",
            "C:/Users/Robin/Documents/GitHub/project-2026-long-name",
            "a-long-slug-with-words-2026-12-25-and-more-1a2b3",
            "no password: ask the owner",
            "tokens: 120000, max_tokens = 4096",
            "token: String, token = cfg.token, let token = new_token()",
            "The secretary: Johnson",
            "token::parse(x) secret == other",
            "http://localhost:3000/@name and https://example.com/a:b@c",
            "sk-learn-notes-2026-edition",
            "at 10:30 call 4165550100: the shop",
            "émoji 🔑 token",
            "the password page was fixed",
            "password: fixed on the login page",
            "password reset, password field and password v2",
            "pass: 21 tests, first pass: rewrite it",
            "pin: the note to the board, pin 4821 of them",
            "| Password | Notes |",
            "use the --password flag",
            "send the password me@example.com asked for",
            "PGPASSWORD=$DB_PASSWORD PASS=${X} token=$(cat x)",
            "password: <your password>, secret: [hidden]",
            "ssh://git@github.com/a/b and me@example.com",
            "md5 9f86d081884c7d659a2feaa0c55ad015",
            "the token budget, see commit 5abc2ef5abc2ef5abc2ef5abc2ef5abc2ef5abc2",
            "id q7Xf2Lm9Rt4Zb8Kw1Pd6aB3x and toolu_01MXvVPQDrWJ3dqfoLDxpXbY",
            "docker run -u 1000:1000 -p 80:80, cookie: banner text",
            "primary_key: customer_2 and cache_key=users2_all",
            "used tokens: 4096, tools: 12",
            "the token is missing",
            "a basic idea at https://a.b/c",
            "agent-a163bc7e2d95047f8.jsonl",
        ] {
            assert_eq!(mask_secrets(fine), fine);
        }
    }

    /// Every piece of code that cuts text by position, over texts made to trip it.
    #[test]
    fn wide_letters_never_break_a_cut() {
        let bits = ["é", "–", "🔑", "password", ":", "=", " ", "\"", "token", "“", "’", "curl -u ", "mysql -p", "Cookie: ", "|", "\\", "/", "9x", "pass", "--password ", "basic ", "API_KEY", "'", "SG.", "$", "4", "://", "@", "a", "\n", "[hidden]", "sk-", "eyJ", ".", "price", "\u{1}", "\u{2}", "due 12-1"];
        let q = understand("price token – password", &[], &[]);
        let mut n: u32 = 7;
        let mut text = || -> String {
            (0..60)
                .map(|_| {
                    n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    bits[(n >> 16) as usize % bits.len()]
                })
                .collect()
        };
        let texts: Vec<String> = (0..3000).map(|_| text()).collect();
        let try_one = |text: &String| {
            let _ = mask_secrets(&mask_secrets(&text));
            let p = Passage::new("chat", text.clone(), "#".into(), &text.repeat(6));
            let _ = (score(&q, &p, &HashMap::new(), 50.0, NOW), price_line(&text), passed_deadlines(&text, 0, 99_999), date_in(&text), clip(&text, 20), first_sentence(&text));
        };
        std::thread::scope(|s| texts.chunks(500).for_each(|some| drop(s.spawn(|| some.iter().for_each(try_one)))));
    }

    #[test]
    fn search_marks_do_not_uncover_a_secret() {
        assert_eq!(mask_secrets("url \u{1}postgres\u{2}://\u{1}app\u{2}:Zebra77@\u{1}db\u{2}"), "url \u{1}postgres\u{2}://[hidden]@\u{1}db\u{2}");
        assert_eq!(mask_secrets("\u{1}password: hunter2024\u{2} end"), "\u{1}password: \u{2}[hidden] end");
        let mut v = json!({"id": "x", "answers": [{"text": "password: hunter2024", "href": "#/a"}]});
        mask_json(&mut v);
        assert_eq!(v["answers"][0]["text"], "password: [hidden]");
    }

    #[test]
    fn a_secret_cannot_be_saved_or_looked_up() {
        let lib = Lib::new("secret");
        let m = MemoryIn { title: Some("Database".into()), body: Some("password: hunter2024".into()), ..Default::default() };
        assert_eq!(save_memory(&lib.0, m, NOW).unwrap_err().0, StatusCode::BAD_REQUEST);
        assert!(!brain_dir(&lib.0).exists());
        // One written by hand is shown masked and cannot be saved over from the screen.
        std::fs::create_dir_all(brain_dir(&lib.0)).unwrap();
        std::fs::write(brain_dir(&lib.0).join("db.md"), "Database\npassword: hunter2024").unwrap();
        let all = all_memories(&lib.0, &lib.0, &[]);
        assert!(!all[0].editable && !all[0].body.contains("hunter"));
        assert!(!matches(&all[0], "hunter2024") && !matches(&all[0], "hidden") && matches(&all[0], "database"));
        // Asking for the secret, or for the mask, finds nothing in the chat that holds it.
        for q in ["hunter2024", "hunter", "hidden", "zebra77"] {
            let text = "Connect with postgres://app:Zebra77@db and password: hunter2024".to_owned();
            let hit = Hit { chat: "a".into(), id: "a".into(), idx: 0, title: "Setup password: hunter2024".into(), agent: None, path: None, at: None, role: "user".into(), text };
            let got = answer(understand(q, &[], &[]), &[], vec![chat_passage(hit, &HashMap::new())], &[], NOW, 9);
            assert!(got.answers.is_empty(), "{q}");
        }
    }

    #[test]
    fn claude_notes_find_their_project() {
        let ps = [project("arqab", "Arqab", "internal", "now", 0), project("e-flat", "E flat", "rnd", "parked", 0)];
        assert_eq!(project_of_claude_folder("C--Users-Me-arqab", &ps, "C:\\Users\\Me").as_deref(), Some("arqab"));
        assert_eq!(project_of_claude_folder("C--Users-Me-arqab-plans-sales", &ps, "C:\\Users\\Me").as_deref(), Some("arqab"));
        assert_eq!(project_of_claude_folder("C--Users-Me-arqabella", &ps, "C:\\Users\\Me"), None);
        let lib = Lib::new("agent");
        let dir = lib.0.join("projects").join("C--x").join("memory");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("MEMORY.md"), "- index").unwrap();
        std::fs::write(dir.join("keys.md"), "password: hunter2024").unwrap();
        std::fs::write(dir.join("no-guessing.md"), "---\nname: no-guessing\ndescription: \"No \\\"guessing\\\"\"\nmetadata:\n  type: feedback\n  modified: 2026-12-12T18:17:44.128Z\n---\n\nAsk.\n").unwrap();
        let all = all_memories(&lib.0, &lib.0, &[]);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].kind.as_str(), all[0].title.as_str(), all[0].editable), ("lesson", "No \"guessing\"", false));
        assert_eq!(all[0].updated, parse_when("2026-12-12T18:17:44Z"));
    }

    #[test]
    fn recall_keeps_its_own_index_and_follows_the_full_one() {
        let lib = Lib::new("recall");
        std::fs::create_dir_all(lib.0.join("briefs")).unwrap();
        std::fs::write(lib.0.join("briefs").join("crumbledesk.md"), "---\ntitle: CRUMBLEDESK\n---\n## Current state\nThe app waits for a certificate.\n").unwrap();
        let db = lib.0.join("index.sqlite");
        let open = || {
            let mut cfg = crate::config::Config::default();
            cfg.set_library(&lib.0);
            cfg.claude_dir = lib.0.join("claude");
            App::new(cfg, crate::db::open(&db).unwrap(), db.clone())
        };
        let app = open();
        let chat = |id: &str, texts: &[&str]| {
            let c = app.conn();
            c.execute("INSERT INTO sessions (id, source, title, message_count, origin, updated_at, project_path) VALUES (?1, 'claude', ?1, ?2, ?1, 5, '/x/crumbledesk')", params![id, texts.len() as i64]).unwrap();
            for (i, t) in texts.iter().enumerate() {
                c.execute("INSERT INTO messages (session_id, idx, role, text) VALUES (?1, ?2, 'user', ?3)", params![id, i as i64, t]).unwrap();
                c.execute("INSERT INTO messages_fts (rowid, text, session_id, idx) VALUES (?1, ?2, ?3, ?4)", params![c.last_insert_rowid(), t, id, i as i64]).unwrap();
            }
        };
        let found = |app: &App, q: &str| -> Vec<String> {
            ask(app, q, 9).unwrap()["answers"].as_array().unwrap().iter().map(|a| a["href"].as_str().unwrap().to_owned()).collect()
        };
        app.conn().execute("INSERT INTO projects (path, name, slug) VALUES ('/x/crumbledesk', 'crumbledesk', 'crumbledesk')", []).unwrap();
        let long = format!("{} walrus", "pad ".repeat(READ / 4));
        chat("one", &["The zebra invoice is late", &long]);
        assert_eq!(found(&app, "zebra invoice"), ["#/c/one?m=0"]);
        // Words past the text that is kept still count, as they do in the full index.
        assert_eq!(with_recall(&app, |c| Ok(c.query_row("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'walrus'", [], |r| r.get::<_, i64>(0))?)).unwrap(), 1);

        // The chat goes, and the new one gets its row numbers.
        app.conn().execute_batch("DELETE FROM messages_fts; DELETE FROM messages; DELETE FROM sessions;").unwrap();
        chat("two", &["The giraffe invoice is paid"]);
        refresh_recall(&app).unwrap().unwrap().join().unwrap();
        assert!(found(&app, "zebra").is_empty());
        assert_eq!(found(&app, "giraffe invoice"), ["#/c/two?m=0"]);
        assert!(refresh_recall(&app).unwrap().is_none(), "nothing changed");

        // A restart reads the kept file, without the full index and without the briefs.
        let kept = load_recall(&recall_file(&app)).unwrap();
        assert_eq!(kept.query_row("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'giraffe'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert!(kept.query_row("SELECT doc FROM briefs", [], |r| r.get::<_, String>(0)).unwrap().contains("certificate"));
        // A damaged one is made again.
        for bad in [&b"SQLite format 3\0 and then nonsense"[..], b"", b"no"] {
            std::fs::write(recall_file(&app), bad).unwrap();
            let again = open();
            warm(&again).unwrap();
            assert_eq!(found(&again, "giraffe invoice"), ["#/c/two?m=0"]);
        }
    }

    #[test]
    fn stems_meet() {
        for (a, b) in [("calling", "calls"), ("pricing", "price"), ("prices", "priced"), ("plans", "planning"), ("PDFs", "pdf"), ("companies", "company"), ("decided", "decide"), ("blocking", "blocked"), ("charge", "charging"), ("boxes", "box")] {
            assert_eq!(stem(&a.to_lowercase()), stem(b), "{a} {b}");
        }
        for w in ["this", "class", "bus", "sing", "red", "2026"] {
            assert_eq!(stem(w), w);
        }
    }

    const CRUMBLEDESK: &str = "# CRUMBLEDESK (order-desk-device)\n**What it is:** An order desk for small bakeries.\n**Monetization angle:** Nothing sold yet. Founder box $80, plan $9/mo.\n## Current state\n- Released v0.1.1.\n## Key decisions (dated)\n- 2026-12-02: web first.\n## Open TODOs / where I left off\n- Till tests need a signed build; the certificate has not arrived.\n## Sources\n- CRUMBLEDESK chat blocking blocking\n";
    const SITE: &str = "# Quibblewick marketing site\n**What it is:** The studio's site.\n**Monetization angle:** Care plan, $90 a month, no setup fee.\n## Current state\n- Live.\n";

    fn ask_sample(q: &str) -> Vec<(String, String, String)> {
        let ps = vec![project("crumbledesk", "CRUMBLEDESK (order-desk-device)", "products/bakery", "now", 3), project("quibblewick-website", "Quibblewick marketing site", "services", "now", 3)];
        let areas = vec![("services".to_owned(), "Services & care".to_owned()), ("products".into(), "Products".into())];
        let mut lib: Vec<Passage> = parse_decisions(Path::new("D.md"), DECISIONS, NOW).iter().map(memory_passage).collect();
        for (slug, text) in [("crumbledesk", CRUMBLEDESK), ("quibblewick-website", SITE)] {
            lib.extend(brief_passages(&doc(slug, text), ps.iter().find(|p| p.slug == slug), &Default::default()));
        }
        let hit = |chat: &str, idx: i64, agent: Option<&str>, text: &str| {
            chat_passage(Hit { chat: chat.into(), id: format!("claude:{chat}@pc"), idx, title: "Messages".into(), agent: agent.map(Into::into), path: None, at: Some(NOW), role: "user".into(), text: text.into() }, &HashMap::new())
        };
        let mut chats: Vec<Passage> = (0..5).map(|i| hit("one", i, None, &format!("Try door knocking the shops, list number {i}."))).collect();
        chats.push(hit("two", 0, Some("scout"), "Door knocking notes from a helper."));
        chats.push(hit("three", 0, None, "test: what did I decide about door knocking"));
        answer(understand(q, &ps, &areas), &lib, chats, &ps, NOW, 16)
            .answers
            .iter()
            .map(|a| (a["title"].as_str().unwrap().to_owned(), a["text"].as_str().unwrap().to_owned(), a["href"].as_str().unwrap().to_owned()))
            .collect()
    }

    #[test]
    fn questions_find_the_right_source_first() {
        let cold = ask_sample("What did I decide about door knocking?");
        assert_eq!(cold[0].0, "Sales: no door knocking.");
        assert!(cold[0].1.contains("no \u{1}door\u{2} \u{1}knocking\u{2}"), "{}", cold[0].1);
        // At most two from one chat, and never the question itself.
        assert_eq!(cold.iter().filter(|a| a.2.starts_with("#/c/claude%3Aone%40pc?m=")).count(), 2);
        assert!(!cold.iter().any(|a| a.2.contains("three")));
        assert_eq!(ask_sample("what is blocking crumbledesk")[0].0, "CRUMBLEDESK: Open TODOs / where I left off");
        let price = ask_sample("how much do the services charge");
        assert_eq!(price[0].0, "Quibblewick marketing site: Monetization angle");
        assert!(price[0].1.contains("$90"));
        assert_eq!(ask_sample("goal")[0].0, "10K MRR by the end of June 2027, when the lease ends.");
        assert!(ask_sample("zebra xylophone").is_empty());
    }

    #[test]
    fn a_part_named_only_by_its_place_carries_the_page_name_alone() {
        let page = plan::Page { id: "week".into(), title: "This week".into(), order: None, kind: None, updated: NOW, text: "## First\n- [ ] Write to the Flourwhisk Guild\n## Then:\n- [ ] Print the labels\n## Letters first\n- [ ] Stamps\n".into(), cut: false, skipped: Vec::new() };
        assert_eq!(plan_passages(&page).iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["This week", "This week", "This week: Letters first"]);
        for t in ["First", "now", "Then.", "After that", "do this first:", " Later "] {
            assert!(only_order(t), "{t}");
        }
        assert!(!only_order("First the letters") && !only_order(""));
    }

    #[test]
    fn the_plan_is_found_and_masked() {
        let page = plan::Page { id: "week 1".into(), title: "This week".into(), order: None, kind: None, updated: NOW, text: "Two things.\n## Letters\n- [ ] Write to the Flourwhisk Guild <!-- move:guild -->\n- [x] Print the labels\n## Till\npassword: hunter2024\n".into(), cut: false, skipped: vec![] };
        let library = plan_passages(&page);
        assert_eq!(library.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["This week", "This week: Letters", "This week: Till"]);
        assert!(!library[2].text.contains("hunter2024"));
        let got = answer(understand("when do I write to the guild", &[], &[]), &library, vec![], &[], NOW, 9);
        let a = &got.answers[0];
        assert_eq!((a["kind"].as_str(), a["title"].as_str(), a["href"].as_str()), (Some("plan"), Some("This week: Letters"), Some("#/plan?f=week%201")));
        assert!(library.iter().all(|p| !p.text.contains("move:") && !p.text.contains("<!--")));
        assert_eq!(clean("I ticked a <!-- move:b --> and <p> <!-- c -->"), "I ticked a and <p> <!-- c -->");
        assert!(library[1].text.contains("Done: Print the labels") && !library[1].text.contains('['), "{}", library[1].text);
    }

    #[test]
    fn excerpts_are_short_and_whole() {
        let long = format!("{} The price is $40 a month for é everyone. {}", "Filler words go here. ".repeat(40), "More filler — follows. ".repeat(40));
        let p = Passage::new("chat", "t".into(), "#".into(), &long);
        let q = understand("what is the price", &[], &[]);
        let s = score(&q, &p, &HashMap::new(), 100.0, NOW).unwrap();
        assert!(s.text.starts_with("The \u{1}price\u{2} is $40"), "{}", s.text);
        assert!(s.text.chars().count() <= EXCERPT + 8);
        // A single endless word of wide letters must not break it.
        let p = Passage::new("chat", "price".into(), "#".into(), &"é".repeat(900));
        assert!(score(&q, &p, &HashMap::new(), 100.0, NOW).is_some());
    }

    #[test]
    fn fts_terms_are_valid_queries() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE VIRTUAL TABLE t USING fts5(text); INSERT INTO t VALUES ('replies to door knocks'), ('jogging on it'), ('near or été')").unwrap();
        let n = |q: &str| -> i64 {
            let query = understand(q, &[], &[]).terms.iter().map(|t| t.fts(true)).collect::<Vec<_>>().join(" AND ");
            c.query_row("SELECT COUNT(*) FROM t WHERE t MATCH ?1", [query], |r| r.get(0)).unwrap()
        };
        assert_eq!((n("door knocking"), n("reply"), n("jogs"), n("\"AND OR NEAR( * été")), (1, 1, 1, 1));
    }

    fn facts() -> Facts {
        let projects = vec![
            project("crumbledesk", "CRUMBLEDESK (order-desk-device)", "products/bakery", "now", 9),
            project("invoice-elf", "Invoice Elf", "services", "now", 1),
            project("ktr", "KTR Kettlemoss", "clients/paying", "now", 2),
            project("arqab", "Arqab", "internal", "now", 0),
        ];
        let docs = [
            doc("crumbledesk", CRUMBLEDESK),
            doc("invoice-elf", "**Monetization angle:** Wins contracts.\n## Open TODOs\n- Gribble due 2026-12-08; Snailwick 12-11; Later 12-30\n- Old one due 11-25\nNo d-word 12-10\nCrumbledesk crumbledesk crumbledesk"),
            doc("ktr", "**Monetization angle:** the price is not stated. Cream tea $14."),
        ];
        Facts {
            links: mention_links(&projects, &docs),
            briefs: docs.into_iter().map(|d| (d.name.clone(), d)).collect(),
            areas: vec![("internal".into(), "Internal tools".into())],
            money: Money::Missing,
            area_chats: vec![(Some("internal".into()), 15), (Some("services".into()), 5)],
            weeks: HashMap::from([("invoice-elf".into(), (4, 1))]),
            questions: parse_decisions(Path::new("D.md"), DECISIONS, 0).into_iter().filter(|m| m.kind == "question").collect(),
            now_limit: 3,
            projects,
        }
    }

    fn by_id<'a>(all: &'a [Value], id: &str) -> Option<&'a Value> {
        all.iter().find(|v| v["id"] == id)
    }

    #[test]
    fn insights_say_what_is_true_and_put_money_first() {
        let mut f = facts();
        let all = insights(&f, NOW);
        assert_eq!(all[0]["id"], "money-not-logged");
        assert_eq!(by_id(&all, "too-many-now").unwrap()["title"], "4 projects are in Now");
        assert_eq!(by_id(&all, "now-quiet").unwrap()["evidence"][0]["text"], "CRUMBLEDESK: last work 9 days ago");
        assert_eq!(by_id(&all, "price-no-deal").unwrap()["title"], "CRUMBLEDESK has a price but no deal");
        assert_eq!(by_id(&all, "client-price-unknown").unwrap()["title"], "What does KTR Kettlemoss pay you?");
        assert_eq!(by_id(&all, "dates-passed-invoice-elf").unwrap()["evidence"].as_array().unwrap().len(), 2);
        assert_eq!(by_id(&all, "time-not-earning").unwrap()["title"], "75% of your chats in the last two weeks were not about earning");
        f.area_chats.push((None, 40));
        f.weeks.insert("mystery".into(), (30, 0));
        f.projects.push(Project { category: None, status: None, ..project("mystery", "Mystery", "", "", 0) });
        let loose = insights(&f, NOW);
        assert_eq!(by_id(&loose, "chats-unsorted").unwrap()["title"], "40 of your last 60 chats belong to no area");
        assert_eq!(by_id(&loose, "chats-unsorted").unwrap()["evidence"][1]["text"], "In no project at all: 10 chats");
        assert_eq!(by_id(&loose, "time-not-earning").unwrap()["why"], "5 of 20 were on services, clients or products. 40 more in no area are not counted.");
        f.projects.pop();
        f.area_chats.pop();
        assert_eq!(by_id(&all, "open-questions").unwrap()["title"], "1 question is waiting on you");
        assert_eq!(by_id(&all, "projects-touch").unwrap()["title"], "CRUMBLEDESK and Invoice Elf touch each other");
        assert_eq!(by_id(&all, "project-moved").unwrap()["level"], "good");
        for v in &all {
            assert!(!v["evidence"].as_array().unwrap().is_empty() && v["action"]["href"].as_str().unwrap().starts_with("#/"), "{v}");
        }
        f.money = Money::Read(toml::from_str("[[streams]]\nid = \"k\"\nproject = \"crumbledesk\"\n[[deals]]\nname = \"Founder batch\"\nstream = \"k\"\nstage = \"call\"\ndue = \"2026-12-20\"\n[[deals]]\nname = \"KTR Kettlemoss site\"\nstage = \"won\"\nmrr = 100\nupdated = \"2026-12-24\"").unwrap());
        let all = insights(&f, NOW);
        assert_eq!(all[0]["title"], "Founder batch is 5 days late");
        for gone in ["money-not-logged", "price-no-deal", "client-price-unknown", "project-moved"] {
            assert!(by_id(&all, gone).is_none(), "{gone}");
        }
        assert_eq!(by_id(&all, "money-moved").unwrap()["evidence"][0]["text"], "Won: KTR Kettlemoss site");
        f.money = Money::Unreadable;
        assert_eq!(insights(&f, NOW)[0]["id"], "money-unreadable");
    }

    #[test]
    fn a_quiet_company_gets_no_made_up_insights() {
        let f = Facts { projects: vec![], briefs: HashMap::new(), areas: vec![], money: Money::Read(toml::from_str("[[entries]]\namount = 5\ndate = \"2026-01-01\"").unwrap()), area_chats: vec![], weeks: HashMap::new(), questions: vec![], links: vec![], now_limit: 3 };
        assert!(insights(&f, NOW).is_empty());
    }

    #[test]
    fn the_graph_ties_everything_to_you() {
        let f = facts();
        let mut memories = parse_decisions(Path::new("D.md"), DECISIONS, 0);
        memories[1].project = Some("crumbledesk".into());
        memories[2].project = Some("gone".into());
        let g = graph(&f.projects, &f.areas, &memories, &f.links, NOW);
        let nodes: HashSet<&str> = g["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_str()).collect();
        assert_eq!(nodes.len(), 1 + 1 + 4 + 5);
        let threads = g["threads"].as_array().unwrap();
        assert!(threads.iter().all(|t| nodes.contains(t["a"].as_str().unwrap()) && nodes.contains(t["b"].as_str().unwrap())), "{threads:?}");
        assert!(threads.iter().any(|t| t["b"] == "project:crumbledesk" && t["kind"] == "memory"));
        assert!(threads.iter().any(|t| t["kind"] == "mentions" && t["w"] == 3));
    }

    #[test]
    fn the_list_filters_and_counts() {
        let all = parse_decisions(Path::new("D.md"), DECISIONS, 0);
        let v = memories_json(all.clone(), &MemoriesQ { kind: Some("question".into()), ..Default::default() });
        assert_eq!((v["memories"].as_array().unwrap().len(), &v["counts"]["total"], &v["counts"]["by_kind"]["decision"]), (1, &json!(5), &json!(4)));
        let v = memories_json(all, &MemoriesQ { q: Some("door kno".into()), ..Default::default() });
        assert_eq!(v["memories"][0]["title"], "Sales: no door knocking.");
        assert_eq!(v["memories"][0]["source"]["type"], "decision");
    }

    #[test]
    fn what_is_new_counts_from_the_last_look() {
        let note = |id: &str, created: Option<i64>| Memory { id: id.into(), kind: "fact".into(), title: id.into(), body: String::new(), project: None, tags: vec![], source: Source::default(), created, updated: Some(NOW), pinned: false, editable: true };
        let mut all = vec![note("old", Some(NOW - 9 * DAY)), note("today", Some(NOW - 3600)), note("undated", None)];
        // Never looked: since yesterday, and a note without a date is not called new.
        let first = Looks::default();
        assert_eq!(first.news(&all, NOW), (NOW - DAY, vec!["today".to_owned()]));
        // A reload a minute later still shows it.
        let looks = first.look(&all, NOW);
        assert_eq!(looks.news(&all, NOW + 60), (NOW - DAY, vec!["today".to_owned()]));
        let looks = looks.look(&all, NOW + 60);
        // The next visit: nothing, until something comes in. Its own date does not matter.
        assert_eq!(looks.news(&all, NOW + 4 * 3600), (NOW + 60, vec![]));
        all.push(note("decided-last-week", Some(NOW - 7 * DAY)));
        all.push(note("question", None));
        assert_eq!(looks.news(&all, NOW + 4 * 3600), (NOW + 60, vec!["question".to_owned(), "decided-last-week".to_owned()]));
        let mut looks = looks.look(&all, NOW + 4 * 3600);
        // Opened is read: it is gone from the news at once, still after a reload and another look, and the other one stays.
        looks.read.insert("question".into());
        assert_eq!(looks.news(&all, NOW + 4 * 3600 + 60).1, ["decided-last-week"]);
        let mut looks = looks.look(&all, NOW + 4 * 3600 + 30);
        assert_eq!(looks.news(&all, NOW + 4 * 3600 + 60).1, ["decided-last-week"]);
        looks.read.clear();
        assert_eq!(looks.news(&all, NOW + 4 * 3600 + 60).1.len(), 2);
        assert_eq!(looks.news(&all, NOW + DAY).1.len(), 0);
        // What was kept on disk reads back as it was.
        let back: Looks = serde_json::from_str(&serde_json::to_string(&looks).unwrap()).unwrap();
        assert_eq!((back.last, back.known, back.seen.len()), (looks.last, looks.known, 5));
    }
}
