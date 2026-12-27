//! Money: the goal, revenue streams, deals, payments and the moves that bring them in.
//!
//! Everything lives in `money.toml` in the library folder. The file is read again for every
//! request, so a hand edit shows at once. A file that cannot be read is never overwritten.
//! Amounts are what the owner typed in; anything unknown stays `null`, never 0.

use crate::answers::Turn;
use crate::web::{fail, ApiResult, Shared};
use crate::{briefs, organize, plan};
use axum::{
    extract::{rejection::JsonRejection, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE_NAME: &str = "money.toml";
const HEADER: &str = "# Written by Arqab. Comments added by hand are not kept; the previous version is in money.toml.bak.\n";

const STREAM_KINDS: [&str; 5] = ["services", "offers", "product", "content", "client"];
const STREAM_STATUSES: [&str; 4] = ["live", "building", "idea", "paused"];
const STAGES: [&str; 6] = ["lead", "contacted", "call", "proposal", "won", "lost"];
const MOVE_STATUSES: [&str; 4] = ["todo", "doing", "done", "skipped"];
/// After a yes: what brings the money in, one after the other.
const COLLECT: [&str; 3] = ["agreement", "invoice", "payment"];
const ENTRY_KINDS: [&str; 2] = ["once", "mrr"];

const DAY: i64 = 86_400;
/// How long a finished or skipped move stays in the list.
const CLOSED_FOR: i64 = 14 * DAY;
/// A move due within this many days goes ahead of the ones ranked by impact.
const SOON_DAYS: i64 = 3;
/// The window the actual pace is measured over.
const PACE_DAYS: i64 = 28;
/// Far above anything real; it catches a stuck key.
const MAX_AMOUNT: f64 = 1e12;
const MAX_MINUTES: u32 = 100_000;
const MAX_ITEMS: usize = 5_000;

const NAME_LEN: usize = 200;
const LINE_LEN: usize = 500;
const TEXT_LEN: usize = 5_000;

/// One reader or writer at a time, so two edits at once both land. The plan takes it too: a move
/// and its line there change together.
static FILE_LOCK: Mutex<()> = Mutex::new(());

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/money", get(get_money))
        .route("/money/closed", get(get_closed))
        .route("/money/goal", post(post_goal))
        .route("/money/stream", post(post_stream))
        .route("/money/deal", post(post_deal))
        .route("/money/move", post(post_move))
        .route("/money/entry", post(post_entry))
        .route("/money/question", post(post_question))
}

// ---------------------------------------------------------------- errors

#[derive(Debug)]
enum Error {
    /// The request is wrong.
    Invalid(String),
    /// No such stream, deal, move, entry or question.
    NotFound(String),
    /// Something else still points at it.
    Conflict(String),
    /// The file on disk cannot be used. It is left untouched.
    Unparsable(String),
    /// Someone saved the file between our read and our write. It is left untouched.
    Changed,
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(m) | Error::NotFound(m) | Error::Conflict(m) => f.write_str(m),
            Error::Unparsable(m) => write!(f, "money.toml cannot be read, so it was not changed: {m}"),
            Error::Changed => f.write_str("money.toml was changed by something else at the same moment, so nothing was saved; try again"),
            Error::Io(e) => write!(f, "money.toml: {e}"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

type Result<T> = std::result::Result<T, Error>;

fn invalid<T>(m: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(m.into()))
}

fn money_fail(e: Error) -> (StatusCode, Json<Value>) {
    let code = match &e {
        Error::Invalid(_) => StatusCode::BAD_REQUEST,
        Error::NotFound(_) => StatusCode::NOT_FOUND,
        Error::Conflict(_) | Error::Unparsable(_) | Error::Changed => StatusCode::CONFLICT,
        Error::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (code, Json(json!({"error": e.to_string()})))
}

// ---------------------------------------------------------------- time

/// The moment a request is answered at. Passed in, so tests can pick it.
#[derive(Debug, Clone, Copy)]
struct Clock {
    /// Unix seconds.
    now: i64,
    /// Days since 1970 of the date on the wall here, not in London.
    today: i64,
}

impl Clock {
    fn read() -> Clock {
        let now = briefs::now_unix();
        // SQLite knows the time zone, which the standard library does not.
        let local = rusqlite::Connection::open_in_memory()
            .and_then(|c| c.query_row("SELECT date('now', 'localtime')", [], |r| r.get::<_, String>(0)))
            .ok()
            .and_then(|d| parse_day(&d));
        Clock { now, today: local.unwrap_or(now.div_euclid(DAY)) }
    }
}

fn day_text(days: i64) -> String {
    briefs::date(days * DAY)
}

/// Exactly `YYYY-MM-DD`, a day that exists, in a year that makes sense.
fn parse_day(s: &str) -> Option<i64> {
    let shaped = s.len() == 10 && s.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    let year_ok = shaped && (1970..=2200).contains(&s[..4].parse::<i32>().unwrap_or(0));
    if year_ok { briefs::parse_date(s) } else { None }
}

// ---------------------------------------------------------------- types

/// Money. Written without `.0` when it is a whole number.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Amount(f64);

impl Serialize for Amount {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        if self.0.fract() == 0.0 && self.0.abs() < 9e15 {
            s.serialize_i64(self.0 as i64)
        } else {
            s.serialize_f64(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for Amount {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        f64::deserialize(d).map(Amount)
    }
}

/// To the cent, so adding up never shows 0.30000000000000004.
fn cents(v: f64) -> Amount {
    Amount((v * 100.0).round() / 100.0)
}

/// Adds up the known ones; nothing known is `None`, not 0.
fn sum(items: impl Iterator<Item = Option<Amount>>) -> Option<Amount> {
    items.flatten().fold(None, |acc: Option<f64>, a| Some(acc.unwrap_or(0.0) + a.0)).map(cents)
}

// Every type keeps the keys it does not know in `extra`, so a newer Arqab or a hand-written
// note in the file survives a save.

/// Empty until the owner sets one: a goal nobody chose is not shown as theirs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Goal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mrr: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    currency: Option<String>,
    #[serde(flatten)]
    extra: toml::Table,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Stream {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    price_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mrr: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(flatten)]
    extra: toml::Table,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Deal {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<String>,
    #[serde(default = "lead")]
    stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mrr: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    once: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    due: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    /// The day it was won. Unknown for one marked won by hand in the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    won_at: Option<String>,
    /// When `next` or `due` was last written: a step finished after that has overtaken them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated: Option<i64>,
    #[serde(flatten)]
    extra: toml::Table,
}

fn lead() -> String {
    "lead".into()
}

impl Deal {
    fn is_open(&self) -> bool {
        self.stage != "won" && self.stage != "lost"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Move {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    impact: Option<u32>,
    #[serde(default = "todo")]
    status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    due: Option<String>,
    /// A skipped move comes back on this day. Stays after that, until it is cleared or skipped anew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    done_at: Option<i64>,
    /// "deal" when winning or losing its deal closed it: opening the deal again opens it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    closed_by: Option<String>,
    /// How it stood before it was closed, so an undo puts back exactly that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    was: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    was_until: Option<String>,
    /// One of `COLLECT`: Arqab wrote this step when its deal was won, to get the money in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    collect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated: Option<i64>,
    #[serde(flatten)]
    extra: toml::Table,
}

fn todo() -> String {
    "todo".into()
}

impl Move {
    /// Skipped until a day that has come: it is to do again, without anything being written.
    fn is_back(&self, today: i64) -> bool {
        self.status == "skipped" && self.until.as_deref().and_then(parse_day).is_some_and(|d| d <= today)
    }

    fn status_on(&self, today: i64) -> &str {
        if self.is_back(today) { "todo" } else { &self.status }
    }

    /// Open, or only put off to a later day.
    fn is_live(&self, today: i64) -> bool {
        matches!(self.status_on(today), "todo" | "doing") || (self.status == "skipped" && self.until.is_some())
    }

    /// Skipped for good.
    fn is_dropped(&self) -> bool {
        self.status == "skipped" && self.until.is_none()
    }

    /// Done, or skipped for good. Remembers how it stood.
    fn close(&mut self, status: &str, by: Option<&str>, clock: Clock) {
        if self.status == "skipped" && !self.is_back(clock.today) {
            (self.was, self.was_until) = (Some("skipped".into()), self.until.take());
        } else if self.status != "done" {
            (self.was, self.was_until) = (Some(self.status_on(clock.today).to_owned()), None);
        }
        self.status = status.into();
        self.until = None;
        self.done_at = (status == "done").then_some(clock.now);
        self.closed_by = by.map(str::to_owned);
        self.updated = Some(clock.now);
    }

    /// Back to how it stood before it was closed.
    fn reopen(&mut self, clock: Clock) {
        self.status = self.was.take().filter(|w| w != "done" && MOVE_STATUSES.contains(&w.as_str())).unwrap_or_else(todo);
        self.until = self.was_until.take();
        (self.done_at, self.closed_by) = (None, None);
        self.updated = Some(clock.now);
    }
}

/// Money that came in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    #[serde(default)]
    id: String,
    #[serde(default)]
    date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amount: Option<Amount>,
    #[serde(default)]
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<String>,
    #[serde(flatten)]
    extra: toml::Table,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Question {
    #[serde(default)]
    id: String,
    #[serde(default)]
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    #[serde(flatten)]
    extra: toml::Table,
}

/// The MRR on a day it changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Point {
    at: String,
    mrr: Amount,
    #[serde(flatten)]
    extra: toml::Table,
}

/// The whole file.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Book {
    version: i64,
    /// Keys this Arqab does not know. Before the tables, because plain values must come first.
    #[serde(flatten)]
    extra: toml::Table,
    goal: Goal,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    streams: Vec<Stream>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    deals: Vec<Deal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    moves: Vec<Move>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    entries: Vec<Entry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    questions: Vec<Question>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    history: Vec<Point>,
}

impl Default for Book {
    /// What is shown before anything was saved: nothing, because nothing is known.
    fn default() -> Self {
        Book {
            version: 1,
            extra: Default::default(),
            goal: Goal::default(),
            streams: vec![],
            deals: vec![],
            moves: vec![],
            entries: vec![],
            questions: vec![],
            history: vec![],
        }
    }
}

// ---------------------------------------------------------------- one list, many kinds

/// What streams, deals, moves, entries and questions share.
trait Item: Clone + Default + Serialize + DeserializeOwned {
    /// "deal", as it reads in a sentence.
    const WHAT: &'static str;
    fn id(&self) -> &str;
    fn set_id(&mut self, id: String);
    /// Text the id is made from.
    fn id_base(&self) -> String;
    /// The first thing wrong with it, as a sentence. Holds for hand-written items too.
    fn check(&self) -> std::result::Result<(), String>;
    /// Lays the sent fields over it. Runs on an empty item for a new one.
    fn apply(&mut self, f: &mut Fields, clock: Clock) -> Result<()>;
    fn list(book: &mut Book) -> &mut Vec<Self>;
}

fn one_of(field: &str, value: &str, allowed: &[&str]) -> std::result::Result<(), String> {
    if allowed.contains(&value) {
        Ok(())
    } else if value.is_empty() {
        Err(format!("{field} is missing; it is one of {}", allowed.join(", ")))
    } else {
        Err(format!("{field} \"{}\" is not one of {}", clip(value, 40), allowed.join(", ")))
    }
}

fn check_amount(field: &str, a: Option<Amount>) -> std::result::Result<(), String> {
    match a {
        Some(Amount(v)) if !v.is_finite() => Err(format!("{field} must be a number")),
        Some(Amount(v)) if v < 0.0 => Err(format!("{field} cannot be below 0")),
        Some(Amount(v)) if v > MAX_AMOUNT => Err(format!("{field} is too large")),
        _ => Ok(()),
    }
}

fn check_day(field: &str, d: Option<&str>) -> std::result::Result<(), String> {
    match d {
        Some(d) if parse_day(d).is_none() => Err(format!("{field} \"{}\" is not a date like 2027-06-15", clip(d, 40))),
        _ => Ok(()),
    }
}

fn check_text(field: &str, s: &str) -> std::result::Result<(), String> {
    if s.trim().is_empty() { Err(format!("{field} is missing")) } else { Ok(()) }
}

impl Item for Stream {
    const WHAT: &'static str = "stream";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn id_base(&self) -> String {
        self.name.clone()
    }
    fn check(&self) -> std::result::Result<(), String> {
        check_text("name", &self.name)?;
        one_of("kind", &self.kind, &STREAM_KINDS)?;
        if let Some(s) = &self.status {
            one_of("status", s, &STREAM_STATUSES)?;
        }
        check_amount("mrr", self.mrr)
    }
    fn apply(&mut self, f: &mut Fields, _: Clock) -> Result<()> {
        f.required("name", NAME_LEN, &mut self.name)?;
        f.required("kind", NAME_LEN, &mut self.kind)?;
        f.project(&mut self.project)?;
        f.text("price_note", LINE_LEN, &mut self.price_note)?;
        f.text("status", NAME_LEN, &mut self.status)?;
        f.amount("mrr", &mut self.mrr)?;
        f.text("note", TEXT_LEN, &mut self.note)?;
        f.text("source", LINE_LEN, &mut self.source)?;
        // Worked out by GET, so a stream sent back whole is fine.
        f.ignore(&["won_mrr"]);
        Ok(())
    }
    fn list(book: &mut Book) -> &mut Vec<Self> {
        &mut book.streams
    }
}

impl Item for Deal {
    const WHAT: &'static str = "deal";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn id_base(&self) -> String {
        self.name.clone()
    }
    fn check(&self) -> std::result::Result<(), String> {
        check_text("name", &self.name)?;
        one_of("stage", &self.stage, &STAGES)?;
        check_amount("mrr", self.mrr)?;
        check_amount("once", self.once)?;
        check_day("won_at", self.won_at.as_deref())?;
        check_day("due", self.due.as_deref())
    }
    fn apply(&mut self, f: &mut Fields, clock: Clock) -> Result<()> {
        let was_won = self.stage == "won";
        let had = (self.next.clone(), self.due.clone());
        if self.stage.is_empty() {
            self.stage = lead();
        }
        f.required("name", NAME_LEN, &mut self.name)?;
        f.text("stream", NAME_LEN, &mut self.stream)?;
        f.required("stage", NAME_LEN, &mut self.stage)?;
        f.amount("mrr", &mut self.mrr)?;
        f.amount("once", &mut self.once)?;
        f.text("next", LINE_LEN, &mut self.next)?;
        f.text("due", NAME_LEN, &mut self.due)?;
        f.project(&mut self.project)?;
        f.text("note", TEXT_LEN, &mut self.note)?;
        f.text("source", LINE_LEN, &mut self.source)?;
        f.ignore(&["won_at", "updated", "next_at", "next_now", "last_done"]);
        // `updated` moves with every change, so the day `next` was written is kept apart.
        self.next_at = if had == (self.next.clone(), self.due.clone()) { self.next_at.or(self.updated) } else { Some(clock.now) };
        match (was_won, self.stage == "won") {
            (false, true) => self.won_at = Some(day_text(clock.today)),
            (_, false) => self.won_at = None,
            _ => {}
        }
        self.updated = Some(clock.now);
        Ok(())
    }
    fn list(book: &mut Book) -> &mut Vec<Self> {
        &mut book.deals
    }
}

impl Item for Move {
    const WHAT: &'static str = "move";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn id_base(&self) -> String {
        self.title.clone()
    }
    fn check(&self) -> std::result::Result<(), String> {
        check_text("title", &self.title)?;
        one_of("status", &self.status, &MOVE_STATUSES)?;
        if self.minutes.is_some_and(|m| m == 0 || m > MAX_MINUTES) {
            return Err(format!("minutes must be between 1 and {MAX_MINUTES}"));
        }
        if self.impact.is_some_and(|i| !(1..=5).contains(&i)) {
            return Err("impact must be between 1 and 5".into());
        }
        check_day("until", self.until.as_deref())?;
        check_day("due", self.due.as_deref())
    }
    fn apply(&mut self, f: &mut Fields, clock: Clock) -> Result<()> {
        if self.status.is_empty() {
            self.status = todo();
        }
        let was_done = self.status == "done";
        let (stood, slept) = (self.status_on(clock.today).to_owned(), self.until.clone());
        let asleep = self.status_on(clock.today) == "skipped";
        let skipping = f.0.get("status").and_then(Value::as_str).map(str::trim) == Some("skipped");
        let until_sent = f.0.contains_key("until");
        f.required("title", NAME_LEN, &mut self.title)?;
        f.text("why", TEXT_LEN, &mut self.why)?;
        f.text("stream", NAME_LEN, &mut self.stream)?;
        f.text("deal", NAME_LEN, &mut self.deal)?;
        f.whole("minutes", &mut self.minutes)?;
        f.whole("impact", &mut self.impact)?;
        f.required("status", NAME_LEN, &mut self.status)?;
        f.text("due", NAME_LEN, &mut self.due)?;
        f.text("source", LINE_LEN, &mut self.source)?;
        f.text("until", NAME_LEN, &mut self.until)?;
        check_day("until", self.until.as_deref()).map_err(Error::Invalid)?;
        // A new skip does not inherit an old day, and a day that has come would undo it at once.
        if skipping && (self.is_back(clock.today) || (!asleep && !until_sent)) {
            self.until = None;
        }
        f.ignore(&["done_at", "updated", "closed_by", "was", "was_until", "collect", "project"]);
        let shut = |s: &str| matches!(s, "done" | "skipped");
        if self.status_on(clock.today) != stood {
            if !shut(&self.status) {
                (self.was, self.was_until) = (None, None);
            } else if stood != "done" {
                (self.was_until, self.was) = (slept.filter(|_| asleep), Some(stood));
            }
            self.closed_by = None;
        }
        match (was_done, self.status == "done") {
            (false, true) => self.done_at = Some(clock.now),
            (true, false) => self.done_at = None,
            _ => {}
        }
        self.updated = Some(clock.now);
        Ok(())
    }
    fn list(book: &mut Book) -> &mut Vec<Self> {
        &mut book.moves
    }
}

impl Item for Entry {
    const WHAT: &'static str = "entry";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn id_base(&self) -> String {
        format!("paid {}", self.date)
    }
    fn check(&self) -> std::result::Result<(), String> {
        check_text("date", &self.date)?;
        check_day("date", Some(&self.date))?;
        if self.amount.is_none() {
            return Err("amount is missing".into());
        }
        check_amount("amount", self.amount)?;
        one_of("kind", &self.kind, &ENTRY_KINDS)
    }
    fn apply(&mut self, f: &mut Fields, _: Clock) -> Result<()> {
        f.required("date", NAME_LEN, &mut self.date)?;
        f.amount("amount", &mut self.amount)?;
        f.required("kind", NAME_LEN, &mut self.kind)?;
        f.text("note", TEXT_LEN, &mut self.note)?;
        f.text("stream", NAME_LEN, &mut self.stream)
    }
    fn list(book: &mut Book) -> &mut Vec<Self> {
        &mut book.entries
    }
}

impl Item for Question {
    const WHAT: &'static str = "question";
    fn id(&self) -> &str {
        &self.id
    }
    fn set_id(&mut self, id: String) {
        self.id = id;
    }
    fn id_base(&self) -> String {
        clip(&self.text, 40)
    }
    fn check(&self) -> std::result::Result<(), String> {
        check_text("text", &self.text)
    }
    fn apply(&mut self, f: &mut Fields, _: Clock) -> Result<()> {
        f.required("text", LINE_LEN, &mut self.text)?;
        f.text("stream", NAME_LEN, &mut self.stream)?;
        f.text("answer", TEXT_LEN, &mut self.answer)
    }
    fn list(book: &mut Book) -> &mut Vec<Self> {
        &mut book.questions
    }
}

// ---------------------------------------------------------------- what was sent

/// The fields of one request. Each is taken out as it is used, so what is left over is a typo.
/// A field that was not sent changes nothing; `null` or an empty text clears it.
struct Fields(Map<String, Value>);

impl Fields {
    fn of(body: Value) -> Result<Fields> {
        match body {
            Value::Object(m) => Ok(Fields(m)),
            _ => invalid("send a JSON object with the fields to change"),
        }
    }

    fn string(&mut self, key: &str, max: usize) -> Result<Option<Option<String>>> {
        match self.0.remove(key) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(s)) => {
                let s = s.trim();
                if s.chars().count() > max {
                    return invalid(format!("{key} is too long; keep it under {max} characters"));
                }
                if s.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
                    return invalid(format!("{key} has a character that is not text"));
                }
                Ok(Some((!s.is_empty()).then(|| s.to_owned())))
            }
            Some(_) => invalid(format!("{key} must be text")),
        }
    }

    fn text(&mut self, key: &str, max: usize, to: &mut Option<String>) -> Result<()> {
        if let Some(v) = self.string(key, max)? {
            *to = v;
        }
        Ok(())
    }

    fn required(&mut self, key: &str, max: usize, to: &mut String) -> Result<()> {
        match self.string(key, max)? {
            Some(Some(v)) => *to = v,
            Some(None) => return invalid(format!("{key} cannot be empty")),
            None => {}
        }
        Ok(())
    }

    fn project(&mut self, to: &mut Option<String>) -> Result<()> {
        if let Some(v) = self.string("project", NAME_LEN)? {
            if let Some(slug) = v.as_deref().filter(|s| !organize::valid_slug(s)) {
                return invalid(format!("project \"{}\" is not a project slug (lower-case letters, digits and dashes)", clip(slug, 40)));
            }
            *to = v;
        }
        Ok(())
    }

    fn amount(&mut self, key: &str, to: &mut Option<Amount>) -> Result<()> {
        match self.0.remove(key) {
            None => {}
            Some(Value::Null) => *to = None,
            Some(v) => {
                let Some(n) = v.as_f64() else { return invalid(format!("{key} must be a number")) };
                check_amount(key, Some(Amount(n))).map_err(Error::Invalid)?;
                *to = Some(cents(n));
            }
        }
        Ok(())
    }

    fn whole(&mut self, key: &str, to: &mut Option<u32>) -> Result<()> {
        match self.0.remove(key) {
            None => {}
            Some(Value::Null) => *to = None,
            Some(v) => {
                let n = v.as_f64().filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n));
                let Some(n) = n else { return invalid(format!("{key} must be a whole number")) };
                *to = Some(n as u32);
            }
        }
        Ok(())
    }

    /// Fields that Arqab fills in itself. Sent back by a page that posts the whole item.
    fn ignore(&mut self, keys: &[&str]) {
        for k in keys {
            self.0.remove(*k);
        }
    }

    /// Dropping an unknown field quietly would look like it was saved.
    fn finish(self) -> Result<()> {
        match self.0.keys().next() {
            Some(k) => invalid(format!("there is no field called \"{}\"", clip(k, 40))),
            None => Ok(()),
        }
    }
}

// ---------------------------------------------------------------- changing the book

/// Adds, changes or (with `delete: true`) removes one item.
fn upsert<T: Item>(book: &mut Book, body: Value, clock: Clock) -> Result<()> {
    let mut f = Fields::of(body)?;
    let id = f.string("id", NAME_LEN)?.flatten();
    let delete = match f.0.remove("delete") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => b,
        Some(_) => return invalid("delete must be true or false"),
    };
    let at = match &id {
        None => None,
        Some(id) => match T::list(book).iter().position(|x| x.id() == id) {
            // Not made new: the page it came from is showing something that was removed.
            None => return Err(Error::NotFound(format!("there is no {} \"{}\"; it may have been removed", T::WHAT, clip(id, 80)))),
            at => at,
        },
    };
    if delete {
        let Some(at) = at else { return invalid(format!("say which {} to remove, with its id", T::WHAT)) };
        let id = id.unwrap_or_default();
        unlink(book, T::WHAT, &id)?;
        T::list(book).remove(at);
        return Ok(());
    }

    let mut item = at.map(|i| T::list(book)[i].clone()).unwrap_or_default();
    // A link is only checked when it changes, so an old dead one never blocks another edit.
    let old = serde_json::to_value(&item).unwrap_or_default();
    let link = |f: &Fields, key: &str| f.0.get(key).filter(|v| **v != old[key]).and_then(Value::as_str).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let (stream, deal) = (link(&f, "stream"), link(&f, "deal"));
    item.apply(&mut f, clock)?;
    f.finish()?;
    item.check().map_err(Error::Invalid)?;
    if let Some(s) = stream.filter(|s| !book.streams.iter().any(|x| x.id == *s)) {
        return invalid(format!("there is no stream \"{}\"", clip(&s, 80)));
    }
    if let Some(d) = deal.filter(|d| !book.deals.iter().any(|x| x.id == *d)) {
        return invalid(format!("there is no deal \"{}\"", clip(&d, 80)));
    }

    let list = T::list(book);
    match at {
        Some(i) => list[i] = item,
        None if list.len() >= MAX_ITEMS => return invalid(format!("the {} list is full ({MAX_ITEMS}); remove some old ones first", T::WHAT)),
        None => {
            let id = new_id(&item, list);
            item.set_id(id);
            list.push(item);
        }
    }
    Ok(())
}

fn collect_step(kind: &str, d: &Deal, clock: Clock) -> Move {
    let who = d.name.split([',', ':']).next().unwrap_or(&d.name).trim();
    let (title, why, minutes, days) = match kind {
        "agreement" => (format!("Send {who} the agreement"), "They said yes. A short agreement they answer makes it certain.", 15, 1),
        "invoice" => (format!("Send {who} the first invoice"), "Nothing is paid before there is an invoice.", 10, 1),
        _ => (format!("See that {who} has paid"), "It counts once it is in your account. If it is not there yet, a short reminder is ready.", 5, 14),
    };
    Move {
        title,
        why: Some(why.into()),
        stream: d.stream.clone(),
        deal: Some(d.id.clone()),
        minutes: Some(minutes),
        impact: Some(5),
        status: todo(),
        due: Some(day_text(clock.today + days)),
        updated: Some(clock.now),
        collect: Some(kind.into()),
        ..Move::default()
    }
}

fn new_id<T: Item>(item: &T, list: &[T]) -> String {
    let base = organize::slugify(&item.id_base());
    organize::unique_slug(if base.is_empty() { T::WHAT } else { &base }, |s| list.iter().any(|x| x.id() == s))
}

/// Before something is removed: a stream in use stays, and moves let go of a removed deal.
fn unlink(book: &mut Book, what: &str, id: &str) -> Result<()> {
    let is = |s: &Option<String>| s.as_deref() == Some(id);
    if what == "stream" {
        let mut used = Vec::new();
        let mut count = |n: usize, one: &str, many: &str| {
            if n > 0 {
                used.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        };
        count(book.deals.iter().filter(|d| is(&d.stream)).count(), "deal", "deals");
        count(book.moves.iter().filter(|m| is(&m.stream)).count(), "move", "moves");
        count(book.entries.iter().filter(|e| is(&e.stream)).count(), "payment", "payments");
        count(book.questions.iter().filter(|q| is(&q.stream)).count(), "question", "questions");
        if !used.is_empty() {
            return Err(Error::Conflict(format!("this stream still has {}; move them to another stream first, or set the stream to paused", used.join(", "))));
        }
    }
    if what == "deal" {
        for m in book.moves.iter_mut().filter(|m| is(&m.deal)) {
            m.deal = None;
        }
    }
    Ok(())
}

fn set_goal(book: &mut Book, body: Value) -> Result<()> {
    let mut f = Fields::of(body)?;
    let mut goal = book.goal.clone();
    if f.0.contains_key("mrr") {
        f.amount("mrr", &mut goal.mrr)?;
        if goal.mrr.is_none() {
            return invalid("the goal needs an amount");
        }
    }
    if f.0.contains_key("by") {
        f.required("by", NAME_LEN, goal.by.get_or_insert_default())?;
    }
    f.text("currency", NAME_LEN, &mut goal.currency)?;
    goal.currency = goal.currency.map(|c| c.to_ascii_uppercase());
    f.finish()?;
    check_goal(&goal).map_err(Error::Invalid)?;
    book.goal = goal;
    Ok(())
}

fn check_goal(g: &Goal) -> std::result::Result<(), String> {
    check_amount("mrr", g.mrr)?;
    if g.mrr.is_some_and(|m| m.0 == 0.0) {
        return Err("the goal must be above 0".into());
    }
    check_day("by", g.by.as_deref())?;
    match &g.currency {
        Some(c) if c.len() != 3 || !c.bytes().all(|b| b.is_ascii_alphabetic()) => Err(format!("currency \"{}\" is not a three-letter code like USD or CAD", clip(c, 40))),
        _ => Ok(()),
    }
}

impl Book {
    /// What the won deals bring in each month. `None` when none of them has an amount.
    fn current_mrr(&self) -> Option<Amount> {
        sum(self.deals.iter().filter(|d| d.stage == "won").map(|d| d.mrr))
    }

    fn take_ticks(&mut self, library: &Path) {
        let ticked = plan::ticked(library);
        for m in self.moves.iter_mut().filter(|m| m.status != "done" && ticked.contains(&m.id)) {
            // Nobody knows when it was ticked, so no time is made up.
            (m.was, m.was_until) = (Some(m.status.clone()), m.until.take());
            (m.status, m.done_at, m.closed_by) = ("done".into(), None, None);
        }
    }

    /// A deal that was won or lost takes its open steps with it, and one that is open again
    /// brings back exactly those. Steps are tied to a deal by its id, never by their words.
    fn settle_deals(&mut self, before: &Book, clock: Clock) {
        for d in &self.deals {
            let Some(old) = before.deals.iter().find(|x| x.id == d.id).filter(|x| x.stage != d.stage) else { continue };
            let closed = if d.stage == "won" { "done" } else { "skipped" };
            for m in self.moves.iter_mut().filter(|m| m.deal.as_deref() == Some(&d.id)) {
                let by_deal = m.closed_by.as_deref() == Some("deal");
                match (old.is_open(), d.is_open()) {
                    (true, false) if m.is_live(clock.today) => m.close(closed, Some("deal"), clock),
                    (false, true) if by_deal => m.reopen(clock),
                    (false, false) if by_deal => {
                        m.status = closed.into();
                        m.done_at = (closed == "done").then_some(clock.now);
                    }
                    _ => {}
                }
            }
        }
    }

    /// A deal that was just won gets its next step for the money, and each one that is over the one after it.
    /// A deal won before Arqab did this is left alone. Whatever is undone takes along what it brought.
    fn collect(&mut self, before: &Book, clock: Clock) {
        let over = |m: &Move| m.status == "done" || m.is_dropped();
        let was_over = |id: &str| before.moves.iter().any(|m| m.id == id && over(m));
        let ids: Vec<String> = self.deals.iter().map(|d| d.id.clone()).collect();
        self.moves.retain(|m| m.collect.is_none() || over(m) || m.deal.as_ref().is_some_and(|d| ids.contains(d)));
        for d in self.deals.clone() {
            let own = |m: &Move| m.collect.is_some() && m.deal.as_deref() == Some(&d.id);
            if d.stage != "won" {
                self.moves.retain(|m| !own(m) || over(m));
                continue;
            }
            let fresh = !before.deals.iter().any(|x| x.id == d.id && x.stage == "won");
            for (n, kind) in COLLECT.iter().enumerate() {
                let find = |kind: &str| self.moves.iter().position(|m| own(m) && m.collect.as_deref() == Some(kind));
                let last = n.checked_sub(1).and_then(|p| find(COLLECT[p])).map(|i| &self.moves[i]);
                let ready = if n == 0 { fresh } else { last.is_some_and(|m| over(m) && (fresh || !was_over(&m.id))) };
                match find(kind) {
                    // The one before it was opened again, so this one is not next yet.
                    Some(i) if last.is_some_and(|m| !over(m)) && !over(&self.moves[i]) => drop(self.moves.remove(i)),
                    None if ready && self.moves.len() < MAX_ITEMS => {
                        let mut m = collect_step(kind, &d, clock);
                        m.id = new_id(&m, &self.moves);
                        self.moves.push(m);
                    }
                    _ => {}
                }
            }
        }
    }

    /// What comes next for a deal, and the step that overtook what was written there.
    fn next_now(&self, d: &Deal, clock: Clock) -> (Option<NextNow>, Option<&Move>) {
        if !d.is_open() {
            // Won: what was written before the yes is over. What is left is getting the money in.
            let step = self.moves.iter().find(|m| m.collect.is_some() && m.deal.as_deref() == Some(&d.id) && matches!(m.status_on(clock.today), "todo" | "doing"));
            return (step.filter(|_| d.stage == "won").map(|m| NextNow { text: Some(m.title.clone()), due: m.due.clone(), move_id: Some(m.id.clone()) }), None);
        }
        let own = |m: &&Move| m.deal.as_deref() == Some(&d.id);
        let written = d.next_at.or(d.updated).unwrap_or(0);
        let at = |m: &Move| if m.status == "done" { m.done_at.or(m.updated) } else { m.updated }.unwrap_or(i64::MAX);
        let last = self.moves.iter().filter(own).filter(|m| (m.status == "done" || m.is_dropped()) && at(m) >= written).max_by_key(|m| at(m));
        let step = sorted_moves(self, clock).into_iter().filter(own).find(|m| matches!(m.status_on(clock.today), "todo" | "doing"));
        let next = match (last, step) {
            (None, _) if d.next.is_some() => Some(NextNow { text: d.next.clone(), due: d.due.clone(), move_id: None }),
            (_, Some(m)) => Some(NextNow { text: Some(m.title.clone()), due: m.due.clone(), move_id: Some(m.id.clone()) }),
            (None, None) if d.due.is_some() => Some(NextNow { text: None, due: d.due.clone(), move_id: None }),
            _ => None,
        };
        (next, last)
    }

    fn stands(&self, clock: Clock) -> Stands {
        let project = |m: &Move| {
            let deal = m.deal.as_ref().and_then(|id| self.deals.iter().find(|d| d.id == *id));
            let of = |stream: Option<&String>| self.streams.iter().find(|s| Some(&s.id) == stream)?.project.clone();
            deal.and_then(|d| d.project.clone()).or_else(|| of(m.stream.as_ref())).or_else(|| of(deal?.stream.as_ref()))
        };
        let one = |m: &Move| Stand {
            id: m.id.clone(),
            title: m.title.clone(),
            state: match m.status_on(clock.today) {
                "done" => "done",
                "skipped" => "skipped",
                _ => "open",
            },
            until: m.until.clone().filter(|_| m.status_on(clock.today) == "skipped"),
            project: project(m),
            at: if m.status == "done" { m.done_at } else { m.updated },
        };
        self.moves.iter().map(|m| (m.id.clone(), one(m))).collect()
    }

    /// The numbers a page of the plan can name: `{money.now}` and the like.
    fn figures(&self) -> Vec<(&'static str, String)> {
        let sign = match self.goal.currency.as_deref() {
            Some("USD") => "$".to_owned(),
            Some("EUR") => "€".to_owned(),
            Some("GBP") => "£".to_owned(),
            Some(c) => format!("{c} "),
            None => String::new(),
        };
        let cash = |a: Option<Amount>, none: &str| a.map_or(none.to_owned(), |a| format!("{sign}{}", figure(a)));
        let now = self.current_mrr();
        let left = self.goal.mrr.map(|g| cents((g.0 - now.map_or(0.0, |n| n.0)).max(0.0)));
        let by = self.goal.by.as_deref().and_then(long_date).unwrap_or_else(|| "a day not set yet".into());
        vec![("{money.now}", cash(now, "not logged yet")), ("{money.goal}", cash(self.goal.mrr, "not set yet")), ("{money.left}", cash(left, "not known yet")), ("{money.by}", by)]
    }

    /// Writes today's MRR down when it is not what was last written. One point a day: a second
    /// change replaces it, and a change undone the same day leaves nothing behind.
    fn log_mrr(&mut self, before: Option<Amount>, today: i64) {
        let now = self.current_mrr();
        // Deals changed by hand in the file are picked up here too. With no amount now and none
        // before this edit there is nothing to say, and any history stays as it is.
        if now == before && now.is_none() {
            return;
        }
        let today = day_text(today);
        let i = self.history.partition_point(|p| p.at < today);
        let last = i.checked_sub(1).map(|i| self.history[i].mrr);
        let here = self.history.get(i).is_some_and(|p| p.at == today);
        // Losing the last won deal is a real drop to 0; never having had one is not.
        let value = now.or(last.map(|_| Amount(0.0)));
        match value {
            Some(v) if last != Some(v) && here => self.history[i].mrr = v,
            Some(v) if last != Some(v) => self.history.insert(i, Point { at: today, mrr: v, extra: Default::default() }),
            _ if here => {
                self.history.remove(i);
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- the file

/// The book and the exact bytes it came from (`None` = no file yet).
struct Loaded {
    book: Book,
    bytes: Option<Vec<u8>>,
}

fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Io(e)),
    }
}

fn load(path: &Path) -> Result<Loaded> {
    let bytes = read_bytes(path)?;
    let book = match &bytes {
        None => Book::default(),
        Some(b) => parse(b).map_err(Error::Unparsable)?,
    };
    Ok(Loaded { book, bytes })
}

fn parse(bytes: &[u8]) -> std::result::Result<Book, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not plain UTF-8 text".to_owned())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut t: toml::Table = toml::from_str(text).map_err(|e| {
        let line = e.span().and_then(|s| text.get(..s.start)).map(|before| before.matches('\n').count() + 1);
        let what = e.message().lines().next().unwrap_or("it is not valid TOML").to_owned();
        line.map_or(what.clone(), |n| format!("line {n}: {what}"))
    })?;
    // A date typed by hand without quotes means the same as one with them.
    t.iter_mut().for_each(|(_, v)| dates_to_text(v));

    match t.remove("version") {
        None | Some(toml::Value::Integer(1)) => {}
        Some(v) => return Err(format!("version {v} is not supported (this Arqab reads version 1)")),
    }
    let goal = match t.remove("goal") {
        None => Goal::default(),
        Some(v) => {
            // One left out is not set, so `[goal]` with only a currency works.
            let toml::Value::Table(g) = v else { return Err("goal must be a [goal] table".into()) };
            let g: Goal = toml::Value::Table(g).try_into().map_err(|e| format!("goal: {}", first_line(e)))?;
            check_goal(&g).map_err(|e| format!("goal: {e}"))?;
            g
        }
    };
    let mut history: Vec<Point> = Vec::new();
    for (i, v) in take_list(&mut t, "history")?.into_iter().enumerate() {
        let p: Point = v.try_into().map_err(|e| format!("history {}: {}", i + 1, first_line(e)))?;
        check_day("at", Some(&p.at)).and_then(|()| check_amount("mrr", Some(p.mrr))).map_err(|e| format!("history {}: {e}", i + 1))?;
        history.push(p);
    }
    history.sort_by(|a, b| a.at.cmp(&b.at));

    let streams = items(&mut t, "streams")?;
    let deals = items(&mut t, "deals")?;
    let moves = items(&mut t, "moves")?;
    let entries = items(&mut t, "entries")?;
    let questions = items(&mut t, "questions")?;
    Ok(Book { version: 1, goal, streams, deals, moves, entries, questions, history, extra: t })
}

fn first_line(e: toml::de::Error) -> String {
    e.message().lines().next().unwrap_or("it cannot be read").to_owned()
}

fn dates_to_text(v: &mut toml::Value) {
    match v {
        toml::Value::Datetime(d) => *v = toml::Value::String(d.to_string()),
        toml::Value::Array(a) => a.iter_mut().for_each(dates_to_text),
        toml::Value::Table(t) => t.iter_mut().for_each(|(_, v)| dates_to_text(v)),
        _ => {}
    }
}

/// What people write in a file, put the way Arqab keeps it: `answer = ""` is no answer, and
/// `updated = "2026-11-20"` is a moment on that day.
fn by_hand(item: &mut toml::Value) {
    let toml::Value::Table(t) = item else { return };
    t.retain(|_, v| v.as_str() != Some(""));
    for key in ["updated", "done_at"] {
        if let Some(day) = t.get(key).and_then(|v| v.as_str()).and_then(|s| s.get(..10)).and_then(parse_day) {
            // Noon UTC, so it reads as the same date nearly everywhere.
            t.insert(key.into(), toml::Value::Integer(day * DAY + DAY / 2));
        }
    }
}

fn take_list(t: &mut toml::Table, key: &str) -> std::result::Result<Vec<toml::Value>, String> {
    match t.remove(key) {
        None => Ok(vec![]),
        Some(toml::Value::Array(a)) => Ok(a),
        Some(_) => Err(format!("{key} must be a list, written as [[{key}]]")),
    }
}

/// Reads one list. Items written by hand without an id get one, the same one on every read.
fn items<T: Item>(t: &mut toml::Table, key: &str) -> std::result::Result<Vec<T>, String> {
    let mut out: Vec<T> = Vec::new();
    for (i, mut v) in take_list(t, key)?.into_iter().enumerate() {
        by_hand(&mut v);
        let item: T = v.try_into().map_err(|e| format!("{} {}: {}", T::WHAT, i + 1, first_line(e)))?;
        item.check().map_err(|e| format!("{} {}: {e}", T::WHAT, i + 1))?;
        if !item.id().is_empty() && out.iter().any(|x| x.id() == item.id()) {
            return Err(format!("two of the {key} have the id \"{}\"", clip(item.id(), 80)));
        }
        out.push(item);
    }
    for i in 0..out.len() {
        if out[i].id().is_empty() {
            let id = new_id(&out[i], &out);
            out[i].set_id(id);
        }
    }
    Ok(out)
}

/// Writes the file next to itself, keeps the previous version as `.bak`, then swaps it in.
/// `was` is what `load` read: when the file is no longer that, nothing is written.
fn save(path: &Path, book: &Book, was: &Option<Vec<u8>>) -> Result<()> {
    let text = format!("{HEADER}{}", toml::to_string(book).map_err(|e| Error::Invalid(e.to_string()))?);
    // What is written must read back, or the owner would be locked out of their own file.
    parse(text.as_bytes()).map_err(|e| Error::Invalid(format!("nothing was saved, because it would not read back: {e}")))?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_file_name(format!("{FILE_NAME}.tmp"));
    let written = (|| -> Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        if !cfg!(test) {
            f.sync_all()?; // no test can see it, and a busy disk takes a second for each
        }
        drop(f);
        if read_bytes(path)? != *was {
            return Err(Error::Changed);
        }
        if was.is_some() {
            std::fs::copy(path, path.with_file_name(format!("{FILE_NAME}.bak")))?;
        }
        swap_in(&tmp, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// A virus scanner or an editor can hold the file for a moment on Windows.
fn swap_in(tmp: &Path, path: &Path) -> std::io::Result<()> {
    for wait in [10, 40, 150] {
        match std::fs::rename(tmp, path) {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => std::thread::sleep(std::time::Duration::from_millis(wait)),
            done => return done,
        }
    }
    std::fs::rename(tmp, path)
}

fn file_in(library: &Path) -> PathBuf {
    library.join(FILE_NAME)
}

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn read(library: &Path) -> Result<Book> {
    let _one = lock();
    Ok(load(&file_in(library))?.book)
}

/// The book as it really stands: a line ticked by hand in the plan counts as done here too.
fn settled(library: &Path) -> Result<Book> {
    let mut book = load(&file_in(library))?.book;
    book.take_ticks(library);
    Ok(book)
}

/// One change, start to finish. Nothing is written when `f` fails.
#[cfg(test)]
fn edit(library: &Path, clock: Clock, f: impl FnOnce(&mut Book) -> Result<()>) -> Result<Book> {
    let _one = lock();
    edit_held(library, clock, None, f)
}

/// The same, with the lock held already. What closes or opens because of the change does so in
/// the same save: the steps of a won or lost deal, and the lines of the plan that stand for a move.
/// `line` is a move whose lines are set whatever happens to it.
fn edit_held(library: &Path, clock: Clock, line: Option<&str>, f: impl FnOnce(&mut Book) -> Result<()>) -> Result<Book> {
    let path = file_in(library);
    let Loaded { mut book, bytes } = load(&path)?;
    book.take_ticks(library);
    let before = book.clone();
    f(&mut book)?;
    book.settle_deals(&before, clock);
    book.collect(&before, clock);
    book.log_mrr(before.current_mrr(), clock.today);
    let was: HashMap<&str, bool> = before.moves.iter().map(|m| (m.id.as_str(), m.status == "done")).collect();
    let lines: HashMap<String, bool> = book
        .moves
        .iter()
        .map(|m| (m.id.as_str(), m.status == "done"))
        .filter(|(id, done)| line == Some(*id) || was.get(id).is_some_and(|w| w != done))
        .map(|(id, done)| (id.to_owned(), done))
        .collect();
    let kept = plan::mark(library, &lines).map_err(|e| Error::Conflict(format!("{e} Its line in your plan did not change, so both stay as they were.")))?;
    if let Err(e) = save(&path, &book, &bytes) {
        return Err(match kept.put_back() {
            None => e,
            Some(true) => Error::Conflict(format!("{e}. Money did not change, so your plan stays as it was too.")),
            Some(false) => Error::Conflict(format!("{e}. Your plan has changed and Money has not. Tick it again.")),
        });
    }
    Ok(book)
}

/// Ticks or unticks a move for its line in the plan, both in one go. The caller holds the lock.
/// False when Money has no such move: then the line is only a line.
pub(crate) fn tick(library: &Path, id: &str, done: bool) -> std::result::Result<bool, String> {
    let both = |e: Error| format!("{e}. This line belongs to a step on Money, so both stay as they were.");
    if !load(&file_in(library)).map_err(both)?.book.moves.iter().any(|m| m.id == id) {
        return Ok(false);
    }
    let clock = Clock::read();
    let set = |book: &mut Book| {
        for m in book.moves.iter_mut().filter(|m| m.id == id && (m.status == "done") != done) {
            if done { m.close("done", None, clock) } else if m.status == "done" { m.reopen(clock) }
        }
        Ok(())
    };
    edit_held(library, clock, Some(id), set).map(|_| true).map_err(|e| e.to_string())
}

/// How a move stands, for whoever names it: the plan, a project's page, recall.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Stand {
    pub id: String,
    pub title: String,
    /// open, done or skipped.
    pub state: &'static str,
    /// The day a skipped one comes back.
    pub until: Option<String>,
    pub project: Option<String>,
    /// When it was done or skipped.
    pub at: Option<i64>,
}

pub(crate) type Stands = HashMap<String, Stand>;

/// What the pages of the plan and of the projects need to know. Empty when Money cannot be read:
/// then every page says what its own file says. The caller holds the lock.
pub(crate) fn known(library: &Path) -> (Stands, Vec<(&'static str, String)>) {
    let clock = Clock::read();
    settled(library).map(|b| (b.stands(clock), b.figures())).unwrap_or_default()
}

/// The same, for who does not hold it.
pub(crate) fn stands(library: &Path) -> Stands {
    let _one = lock();
    known(library).0
}

/// money.toml as it really stands, for recall and the brain's notes: no next step on a closed deal
/// or one that was overtaken, and every move with the state the app shows.
pub(crate) fn as_it_stands(library: &Path) -> Option<toml::Value> {
    let _one = lock();
    let (mut book, clock) = (settled(library).ok()?, Clock::read());
    let now: Vec<_> = book.deals.iter().map(|d| book.next_now(d, clock).0).collect();
    for (d, n) in book.deals.iter_mut().zip(now) {
        (d.next, d.due) = n.map(|n| (n.text, n.due)).unwrap_or_default();
    }
    for m in &mut book.moves {
        m.status = m.status_on(clock.today).to_owned();
    }
    toml::Value::try_from(&book).ok()
}

// ---------------------------------------------------------------- what the page sees

/// The next step of an open deal: what was written there, or its first open move.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct NextNow {
    text: Option<String>,
    due: Option<String>,
    #[serde(rename = "move")]
    move_id: Option<String>,
}

/// `15 June 2027`.
fn long_date(day: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    parse_day(day)?;
    let month = day[5..7].parse::<usize>().ok()?;
    Some(format!("{} {} {}", day[8..].trim_start_matches('0'), MONTHS.get(month - 1)?, &day[..4]))
}

/// `None` where the goal does not say enough to count.
struct Gap {
    short: Option<f64>,
    days_left: Option<i64>,
    weeks_left: Option<f64>,
    needed: Option<f64>,
    actual: Option<f64>,
    past: bool,
}

fn gap(book: &Book, clock: Clock) -> Gap {
    let current = book.current_mrr().map_or(0.0, |a| a.0);
    let short = book.goal.mrr.map(|m| (m.0 - current).max(0.0));
    // `by` was checked when the file was read.
    let days = book.goal.by.as_deref().and_then(parse_day).map(|d| d - clock.today);
    let days_left = days.map(|d| d.max(0));
    let weeks_left = days_left.map(|d| d as f64 / 7.0);
    let needed = match (short, weeks_left) {
        (Some(0.0), _) => Some(0.0),
        // In the last week the whole gap is what this week needs, not seven times it.
        (Some(short), Some(weeks)) if weeks > 0.0 => Some(short / weeks.max(1.0)),
        _ => None, // No time left, or no goal: no weekly pace to give.
    };
    Gap { short, days_left, weeks_left, needed, actual: pace(book, clock), past: days.is_some_and(|d| d < 0) }
}

/// MRR gained a week over the last 28 days, or since the first point when that is more recent.
/// One point alone says nothing about change, unless it has stood for the whole window.
fn pace(book: &Book, clock: Clock) -> Option<f64> {
    let points: Vec<(i64, f64)> = book.history.iter().filter_map(|p| Some((parse_day(&p.at)?, p.mrr.0))).filter(|(d, _)| *d <= clock.today).collect();
    let (_, last) = *points.last()?;
    let start = clock.today - PACE_DAYS;
    if let Some((_, then)) = points.iter().rev().find(|(d, _)| *d <= start) {
        return Some((last - then) / (PACE_DAYS as f64 / 7.0));
    }
    if points.len() < 2 {
        return None;
    }
    let (first_day, first) = points[0];
    Some((last - first) / ((clock.today - first_day) as f64 / 7.0).max(1.0))
}

/// Most useful first: being done now, then late or due soon, then the most impact for the
/// time. Finished and skipped ones from the last two weeks come last, so they can be undone.
fn sorted_moves(book: &Book, clock: Clock) -> Vec<&Move> {
    let due = |m: &Move| m.due.as_deref().and_then(parse_day);
    // Only for ranking: a move nobody rated counts as an hour of middling use.
    let worth = |m: &Move| f64::from(m.impact.unwrap_or(3)) / f64::from(m.minutes.unwrap_or(60).max(1));
    let closed_at = |m: &Move| if m.status == "done" { m.done_at.or(m.updated) } else { m.updated };
    let group = |m: &Move| match m.status_on(clock.today) {
        "doing" => 0,
        "done" => 3,
        "skipped" => 4,
        _ if due(m).is_some_and(|d| d <= clock.today + SOON_DAYS) => 1,
        _ => 2,
    };
    let mut out: Vec<&Move> =
        book.moves.iter().filter(|m| group(m) < 3 || (group(m) == 4 && m.until.is_some()) || closed_at(m).is_none_or(|t| clock.now - t <= CLOSED_FOR)).collect();
    out.sort_by(|a, b| {
        let by_due = || due(a).unwrap_or(i64::MAX).cmp(&due(b).unwrap_or(i64::MAX));
        let by_worth = || worth(b).total_cmp(&worth(a));
        group(a).cmp(&group(b)).then_with(|| match group(a) {
            0 | 1 => by_due().then_with(by_worth),
            2 => by_worth().then_with(by_due),
            _ => closed_at(b).cmp(&closed_at(a)),
        })
    });
    out
}

fn view(book: &Book, clock: Clock) -> Value {
    let g = gap(book, clock);
    let open: Vec<&Deal> = book.deals.iter().filter(|d| d.is_open()).collect();
    let by_stage: Map<String, Value> = STAGES.iter().map(|s| (s.to_string(), json!(book.deals.iter().filter(|d| d.stage == *s).count()))).collect();
    let streams: Vec<Value> = book
        .streams
        .iter()
        .map(|s| {
            let won = sum(book.deals.iter().filter(|d| d.stage == "won" && d.stream.as_deref() == Some(&s.id)).map(|d| d.mrr));
            json!({
                "id": s.id, "name": s.name, "kind": s.kind, "project": s.project, "price_note": s.price_note, "status": s.status,
                "mrr": s.mrr, "won_mrr": won, "note": s.note, "source": s.source,
            })
        })
        .collect();
    let deals: Vec<Value> = book
        .deals
        .iter()
        .map(|d| {
            let (next, last) = book.next_now(d, clock);
            json!({
                "next_now": next, "last_done": last.map(|m| json!({"move": m.id, "title": m.title, "state": m.status})),
                "id": d.id, "name": d.name, "stream": d.stream, "stage": d.stage, "mrr": d.mrr, "once": d.once, "next": d.next, "due": d.due,
                "project": d.project, "note": d.note, "source": d.source, "won_at": d.won_at, "updated": d.updated,
            })
        })
        .collect();
    let stands = book.stands(clock);
    let moves: Vec<Value> = sorted_moves(book, clock)
        .into_iter()
        .map(|m| {
            json!({
                "id": m.id, "title": m.title, "why": m.why, "stream": m.stream, "deal": m.deal, "minutes": m.minutes, "impact": m.impact,
                "status": m.status_on(clock.today), "due": m.due,
                "until": m.until, "source": m.source, "done_at": m.done_at, "updated": m.updated, "closed_by": m.closed_by, "collect": m.collect,
                "project": stands.get(&m.id).and_then(|s| s.project.as_deref()),
            })
        })
        .collect();
    let mut entries: Vec<&Entry> = book.entries.iter().collect();
    entries.sort_by(|a, b| b.date.cmp(&a.date));
    json!({
        "goal": { "mrr": book.goal.mrr, "by": book.goal.by, "currency": book.goal.currency },
        "mrr": {
            "current": book.current_mrr(),
            "history": book.history.iter().map(|p| json!({"at": p.at, "mrr": p.mrr})).collect::<Vec<_>>(),
        },
        "gap": {
            "short": g.short.map(cents), "days_left": g.days_left, "weeks_left": g.weeks_left.map(|w| (w * 10.0).round() / 10.0),
            "needed_per_week": g.needed.map(cents), "actual_per_week": g.actual.map(cents), "past": g.past,
        },
        "streams": streams,
        "deals": deals,
        "pipeline": {
            "open": open.len(), "open_mrr": sum(open.iter().map(|d| d.mrr)), "open_once": sum(open.iter().map(|d| d.once)), "by_stage": by_stage,
        },
        "moves": moves,
        "cash": {
            "total_once": sum(book.entries.iter().filter(|e| e.kind == "once").map(|e| e.amount)),
            "entries": entries.iter().map(|e| json!({
                "id": e.id, "date": e.date, "amount": e.amount, "kind": e.kind, "note": e.note, "stream": e.stream,
            })).collect::<Vec<_>>(),
        },
        "questions": book.questions.iter().map(|q| json!({"id": q.id, "text": q.text, "stream": q.stream, "answer": q.answer})).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------- for prompts

/// On one line and at most `max` characters: a note never breaks a list or hides an instruction.
fn clip(s: &str, max: usize) -> String {
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let cut: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// `12,000` or `99.50`.
fn figure(a: Amount) -> String {
    let v = cents(a.0).0;
    let whole = format!("{:.0}", v.trunc());
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if v.fract() != 0.0 {
        out.push_str(&format!("{:.2}", v.fract())[1..]);
    }
    out
}

/// Where the money stands, in plain text, for a prompt: goal, gap, open deals, next moves.
#[allow(dead_code)] // Called by the brain and the swarm, which are being built alongside.
pub fn summary_text(library: &Path) -> String {
    let _one = lock();
    match settled(library) {
        Ok(book) => summary_of(&book, Clock::read()),
        Err(e) => format!("Money: not known right now. {e}\n"),
    }
}

/// The goal alone, for a prompt: `10,000 a month in recurring revenue by 2027-06-11`.
/// None when the owner has set none, or when the file cannot be read.
pub fn goal_text(library: &Path) -> Option<String> {
    let goal = read(library).ok()?.goal;
    let unit = goal.currency.map(|c| format!(" {c}")).unwrap_or_default();
    let by = goal.by.map(|d| format!(" by {d}")).unwrap_or_default();
    Some(format!("{}{unit} a month in recurring revenue{by}", figure(goal.mrr?)))
}

fn summary_of(book: &Book, clock: Clock) -> String {
    const DEALS: usize = 20;
    const MOVES: usize = 10;
    let g = gap(book, clock);
    let unit = book.goal.currency.as_deref().map(|c| format!(" {c}")).unwrap_or_default();
    let mut out = match (book.goal.mrr, &book.goal.by) {
        (Some(mrr), Some(by)) => format!("Goal: {}{unit} a month by {by}", figure(mrr)),
        (Some(mrr), None) => format!("Goal: {}{unit} a month, no date set", figure(mrr)),
        (None, _) => "Goal: not set by the owner".to_owned(),
    };
    out.push_str(&match (book.goal.mrr.and(g.days_left), g.past) {
        (None, _) => ".\n".to_owned(),
        (_, true) => " (that date has passed).\n".to_owned(),
        (Some(0), _) => " (that is today).\n".to_owned(),
        (Some(1), _) => " (1 day left).\n".to_owned(),
        (Some(n), _) => format!(" ({n} days left).\n"),
    });
    if book.goal.currency.is_none() {
        out.push_str("Currency: not set by the owner.\n");
    }
    match book.current_mrr() {
        Some(m) => out.push_str(&format!("MRR now, from won deals: {}{unit}.\n", figure(m))),
        None => out.push_str("MRR now: not logged yet.\n"),
    }
    match g.short {
        None => out.push_str("Gap: not known without a goal.\n"),
        Some(0.0) => out.push_str("Gap: none, the goal is reached.\n"),
        Some(short) => {
            let needed = g.needed.map(|n| format!("; needs {} more MRR each week", figure(Amount(n)))).unwrap_or_default();
            out.push_str(&format!("Gap: {}{unit} short{needed}.\n", figure(Amount(short))));
        }
    }
    match g.actual {
        Some(a) => out.push_str(&format!("Pace lately: {}{} a week.\n", if a < 0.0 { "-" } else { "+" }, figure(Amount(a.abs())))),
        None => out.push_str("Pace lately: not known yet.\n"),
    }

    let mut open: Vec<&Deal> = book.deals.iter().filter(|d| d.is_open()).collect();
    // Closest to money first.
    open.sort_by_key(|d| std::cmp::Reverse(STAGES.iter().position(|s| *s == d.stage)));
    if open.is_empty() {
        out.push_str("Open deals: none logged.\n");
    } else {
        out.push_str(&format!("Open deals ({}):\n", open.len()));
        for d in open.iter().take(DEALS) {
            let mut line = format!("- {} [{}]", clip(&d.name, 80), d.stage);
            if let Some(a) = d.mrr {
                line.push_str(&format!(", {}{unit} a month", figure(a)));
            }
            if let Some(a) = d.once {
                line.push_str(&format!(", {}{unit} once", figure(a)));
            }
            let (next, last) = book.next_now(d, clock);
            if let Some(m) = last {
                line.push_str(&format!(", {}: {}", if m.status == "done" { "done" } else { "dropped" }, clip(&m.title, 160)));
            }
            if let Some(n) = next.as_ref().and_then(|n| n.text.as_ref()) {
                line.push_str(&format!(", next: {}", clip(n, 160)));
            }
            if let Some(due) = next.as_ref().and_then(|n| n.due.as_ref()) {
                line.push_str(&format!(", due {due}"));
            }
            out.push_str(&line);
            out.push('\n');
        }
        if open.len() > DEALS {
            out.push_str(&format!("- and {} more\n", open.len() - DEALS));
        }
    }

    let moves: Vec<&Move> = sorted_moves(book, clock).into_iter().filter(|m| matches!(m.status_on(clock.today), "doing" | "todo")).collect();
    if moves.is_empty() {
        out.push_str("Next moves: none logged.\n");
    } else {
        out.push_str(&format!("Next moves ({}, most useful first):\n", moves.len()));
        for m in moves.iter().take(MOVES) {
            let mut line = format!("- {}", clip(&m.title, 160));
            if m.status == "doing" {
                line.push_str(" [doing now]");
            }
            if let Some(n) = m.minutes {
                line.push_str(&format!(", {n} min"));
            }
            if let Some(due) = &m.due {
                line.push_str(&format!(", due {due}"));
            }
            out.push_str(&line);
            out.push('\n');
        }
        if moves.len() > MOVES {
            out.push_str(&format!("- and {} more\n", moves.len() - MOVES));
        }
    }
    out
}

// ---------------------------------------------------------------- endpoints

async fn off_thread(f: impl FnOnce() -> Result<Value> + Send + 'static) -> ApiResult {
    tokio::task::spawn_blocking(f).await.map_err(fail)?.map(Json).map_err(money_fail)
}

async fn get_money(State(app): State<Shared>) -> ApiResult {
    off_thread(move || {
        let _one = lock();
        Ok(view(&settled(&app.cfg.library_dir)?, Clock::read()))
    })
    .await
}

/// Every move that is done or skipped, however long ago: a project's page names them by id.
async fn get_closed(State(app): State<Shared>) -> ApiResult {
    off_thread(move || {
        let _one = lock();
        let mut all: Vec<Stand> = settled(&app.cfg.library_dir)?.stands(Clock::read()).into_values().filter(|s| s.state != "open").collect();
        all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        Ok(json!({ "closed": all }))
    })
    .await
}

async fn change(app: Shared, headers: HeaderMap, body: std::result::Result<Json<Value>, JsonRejection>, f: fn(&mut Book, Value, Clock) -> Result<()>) -> ApiResult {
    let Json(body) = body.map_err(|e| {
        let why = match e.status() {
            StatusCode::PAYLOAD_TOO_LARGE => "that is too much at once",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "send this as application/json",
            _ => "the request is not valid JSON",
        };
        (e.status(), Json(json!({"error": why})))
    })?;
    let turn = Turn::of(&headers);
    off_thread(move || {
        let _one = lock();
        let (clock, library) = (Clock::read(), &app.cfg.library_dir);
        if !turn.is_due() {
            return Ok(view(&settled(library)?, clock));
        }
        let book = edit_held(library, clock, None, |b| f(b, body, clock))?;
        turn.is_done();
        Ok(view(&book, clock))
    })
    .await
}

type Body = std::result::Result<Json<Value>, JsonRejection>;

async fn post_goal(State(app): State<Shared>, headers: HeaderMap, body: Body) -> ApiResult {
    change(app, headers, body, |b, v, _| set_goal(b, v)).await
}

async fn post_stream(State(app): State<Shared>, headers: HeaderMap, body: Body) -> ApiResult {
    change(app, headers, body, upsert::<Stream>).await
}

async fn post_deal(State(app): State<Shared>, headers: HeaderMap, body: Body) -> ApiResult {
    change(app, headers, body, upsert::<Deal>).await
}

async fn post_move(State(app): State<Shared>, headers: HeaderMap, body: Body) -> ApiResult {
    change(app, headers, body, upsert::<Move>).await
}

async fn post_entry(State(app): State<Shared>, headers: HeaderMap, body: Body) -> ApiResult {
    change(app, headers, body, upsert::<Entry>).await
}

async fn post_question(State(app): State<Shared>, headers: HeaderMap, body: Body) -> ApiResult {
    change(app, headers, body, upsert::<Question>).await
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Lib(PathBuf);

    impl Lib {
        fn new() -> Lib {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("arqab-money-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Lib(dir)
        }
        /// A studio with a goal and three streams: 24 weeks to go on `D`.
        fn studio() -> Lib {
            Lib::with(concat!(
                "version = 1\n[goal]\nmrr = 10000\nby = \"2027-06-11\"\n",
                "[[streams]]\nid = \"care\"\nname = \"Care plans\"\nkind = \"services\"\nsource = \"notes\"\n",
                "[[streams]]\nid = \"workshops\"\nname = \"Workshops\"\nkind = \"offers\"\nsource = \"notes\"\n",
                "[[streams]]\nid = \"crumbledesk\"\nname = \"Crumbledesk\"\nkind = \"product\"\nproject = \"crumbledesk\"\nsource = \"notes\"\n",
            ))
        }
        fn with(text: &str) -> Lib {
            let l = Lib::new();
            std::fs::write(l.file(), text).unwrap();
            l
        }
        fn file(&self) -> PathBuf {
            file_in(&self.0)
        }
        fn text(&self) -> String {
            std::fs::read_to_string(self.file()).unwrap()
        }
        fn post<T: Item>(&self, day: &str, body: Value) -> Result<Value> {
            let c = at(day);
            edit(&self.0, c, |b| upsert::<T>(b, body, c)).map(|b| view(&b, c))
        }
        fn goal(&self, day: &str, body: Value) -> Result<Value> {
            let c = at(day);
            edit(&self.0, c, |b| set_goal(b, body)).map(|b| view(&b, c))
        }
        fn get(&self, day: &str) -> Value {
            view(&read(&self.0).unwrap(), at(day))
        }
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn at(day: &str) -> Clock {
        let today = parse_day(day).unwrap();
        Clock { now: today * DAY + 12 * 3600, today }
    }

    const D: &str = "2026-12-25";

    fn err<T>(r: Result<T>) -> String {
        match r {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.to_string(),
        }
    }

    fn ids(v: &Value) -> Vec<&str> {
        v.as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn no_file_shows_no_goal_and_no_streams_and_writes_nothing() {
        let l = Lib::new();
        let v = l.get(D);
        assert_eq!(v["goal"], json!({"mrr": null, "by": null, "currency": null}));
        assert_eq!(v["streams"], json!([]));
        assert_eq!(v["mrr"], json!({"current": null, "history": []}));
        assert_eq!(v["gap"], json!({"short": null, "days_left": null, "weeks_left": null, "needed_per_week": null, "actual_per_week": null, "past": false}));
        assert_eq!(v["pipeline"]["open"], 0);
        assert!(v["pipeline"]["open_mrr"].is_null() && v["cash"]["total_once"].is_null());
        assert_eq!((v["deals"].clone(), v["moves"].clone(), v["questions"].clone()), (json!([]), json!([]), json!([])));
        let t = summary_text(&l.0);
        assert!(t.starts_with("Goal: not set by the owner.\n") && t.contains("Gap: not known without a goal.\n"), "{t}");
        assert_eq!(goal_text(&l.0), None);
        assert_eq!(std::fs::read_dir(&l.0).unwrap().count(), 0);
        // A first deal can be logged without a goal, and does not make one up.
        assert_eq!(l.post::<Deal>(D, json!({"name": "Shop", "stage": "won", "mrr": 5})).unwrap()["goal"], v["goal"]);
        assert_eq!(l.get(D)["goal"], v["goal"]);
    }

    #[test]
    fn a_goal_in_the_file_is_kept_and_counted() {
        let l = Lib::studio();
        let v = l.get(D);
        assert_eq!(v["goal"], json!({"mrr": 10000, "by": "2027-06-11", "currency": null}));
        assert_eq!(ids(&v["streams"]), ["care", "workshops", "crumbledesk"]);
        assert!(v["streams"].as_array().unwrap().iter().all(|s| s["source"] == "notes" && s["mrr"].is_null() && s["status"].is_null()));
        assert_eq!(v["gap"], json!({"short": 10000, "days_left": 168, "weeks_left": 24.0, "needed_per_week": 416.67, "actual_per_week": null, "past": false}));
        // Another edit writes the goal and the streams back as they were.
        let after = l.post::<Deal>(D, json!({"name": "Shop"})).unwrap();
        assert_eq!((&after["goal"], &after["streams"]), (&v["goal"], &v["streams"]));
        assert_eq!(l.get(D)["goal"], v["goal"]);
    }

    #[test]
    fn the_goal_changes_in_parts() {
        let l = Lib::studio();
        let v = l.goal(D, json!({"currency": "cad"})).unwrap();
        assert_eq!(v["goal"], json!({"mrr": 10000, "by": "2027-06-11", "currency": "CAD"}));
        let v = l.goal(D, json!({"mrr": 1000.5})).unwrap();
        assert_eq!(v["goal"], json!({"mrr": 1000.5, "by": "2027-06-11", "currency": "CAD"}));
        for bad in [json!({"mrr": 0}), json!({"mrr": -1}), json!({"mrr": null}), json!({"mrr": "5"}), json!({"by": "2027-02-30"}), json!({"by": null}), json!({"currency": "dollars"}), json!([]), json!({"mmr": 5})] {
            assert!(matches!(l.goal(D, bad.clone()), Err(Error::Invalid(_))), "{bad}");
        }
        assert_eq!(l.get(D)["goal"]["mrr"], 1000.5);
        assert_eq!(l.goal(D, json!({"currency": ""})).unwrap()["goal"]["currency"], Value::Null);
        // From nothing, one part at a time.
        let l = Lib::new();
        assert_eq!(l.goal(D, json!({"mrr": 900})).unwrap()["gap"], json!({"short": 900, "days_left": null, "weeks_left": null, "needed_per_week": null, "actual_per_week": null, "past": false}));
        assert!(summary_text(&l.0).starts_with("Goal: 900 a month, no date set.\n"));
        assert_eq!(goal_text(&l.0).as_deref(), Some("900 a month in recurring revenue"));
        assert_eq!(l.goal(D, json!({"by": "2027-01-01"})).unwrap()["gap"]["needed_per_week"], 900);
    }

    #[test]
    fn a_goal_date_in_the_past_or_today_never_divides_by_zero() {
        let l = Lib::studio();
        for (day, past) in [("2027-06-11", false), ("2027-07-01", true)] {
            let v = l.get(day);
            assert_eq!(v["gap"], json!({"short": 10000, "days_left": 0, "weeks_left": 0.0, "needed_per_week": null, "actual_per_week": null, "past": past}));
        }
        assert!(summary_of(&read(&l.0).unwrap(), at("2027-07-01")).contains("has passed"));
        // The last week needs the whole gap, not a multiple of it.
        assert_eq!(l.get("2027-06-10")["gap"]["needed_per_week"], 10000);
        // Reached, even after the date: nothing more is needed.
        l.post::<Deal>(D, json!({"name": "Big", "stage": "won", "mrr": 300000})).unwrap();
        let g = &l.get("2027-07-01")["gap"];
        assert_eq!((g["short"].clone(), g["needed_per_week"].clone()), (json!(0), json!(0)));
    }

    #[test]
    fn deals_change_only_in_the_fields_sent() {
        let l = Lib::studio();
        let v = l.post::<Deal>(D, json!({"name": " Shop ", "stream": "care", "mrr": 1500, "next": "Send Loom", "due": "2026-12-28"})).unwrap();
        let d = &v["deals"][0];
        assert_eq!((d["id"].as_str(), d["name"].as_str(), d["stage"].as_str()), (Some("shop"), Some("Shop"), Some("lead")));
        assert_eq!(d["updated"], at(D).now);
        assert!(d["once"].is_null());
        assert_eq!(v["pipeline"], json!({"open": 1, "open_mrr": 1500, "open_once": null, "by_stage": {"lead": 1, "contacted": 0, "call": 0, "proposal": 0, "won": 0, "lost": 0}}));
        let v = l.post::<Deal>(D, json!({"id": "shop", "stage": "call", "due": null})).unwrap();
        let d = &v["deals"][0];
        assert_eq!((d["stage"].as_str(), d["next"].as_str(), d["mrr"].clone(), d["due"].clone()), (Some("call"), Some("Send Loom"), json!(1500), Value::Null));
        // The same name again is another deal.
        let v = l.post::<Deal>(D, json!({"name": "Shop"})).unwrap();
        assert_eq!(ids(&v["deals"]), ["shop", "shop-2"]);
        // A page may send back everything it was given.
        for d in v["deals"].as_array().unwrap() {
            l.post::<Deal>(D, d.clone()).unwrap();
        }
        l.post::<Stream>(D, v["streams"][0].clone()).unwrap();
    }

    #[test]
    fn mrr_history_follows_won_deals() {
        let l = Lib::new();
        let hist = |v: &Value| v["mrr"]["history"].clone();
        let v = l.post::<Deal>("2026-12-01", json!({"name": "A", "mrr": 1000})).unwrap();
        assert_eq!((v["mrr"]["current"].clone(), hist(&v)), (Value::Null, json!([])));
        let v = l.post::<Deal>("2026-12-01", json!({"id": "a", "stage": "won"})).unwrap();
        assert_eq!((v["mrr"]["current"].clone(), hist(&v)), (json!(1000), json!([{"at": "2026-12-01", "mrr": 1000}])));
        assert!(v["gap"]["actual_per_week"].is_null(), "one new point is not a pace");
        // Twice in a day is one point.
        l.post::<Deal>("2026-12-15", json!({"name": "B", "stage": "won", "mrr": 500})).unwrap();
        let v = l.post::<Deal>("2026-12-15", json!({"id": "b", "mrr": 2000})).unwrap();
        assert_eq!(hist(&v), json!([{"at": "2026-12-01", "mrr": 1000}, {"at": "2026-12-15", "mrr": 3000}]));
        assert_eq!(v["gap"]["actual_per_week"], 1000);
        // Something else changing adds nothing, nor does a slip put right the same day.
        l.post::<Deal>("2026-12-16", json!({"id": "b", "note": "x"})).unwrap();
        l.post::<Deal>("2026-12-16", json!({"id": "b", "stage": "lost"})).unwrap();
        let v = l.post::<Deal>("2026-12-16", json!({"id": "b", "stage": "won"})).unwrap();
        assert_eq!(hist(&v).as_array().unwrap().len(), 2);
        // Lost, then removed: both lower it, the last one to a real 0.
        let v = l.post::<Deal>("2026-12-20", json!({"id": "b", "stage": "lost"})).unwrap();
        assert_eq!((v["mrr"]["current"].clone(), hist(&v)[2].clone()), (json!(1000), json!({"at": "2026-12-20", "mrr": 1000})));
        let v = l.post::<Deal>("2026-12-21", json!({"id": "a", "delete": true})).unwrap();
        assert_eq!((v["mrr"]["current"].clone(), hist(&v)[3].clone()), (Value::Null, json!({"at": "2026-12-21", "mrr": 0})));
        // Over a full window: 3000 on Dec 15 to 0 now.
        assert_eq!(l.get("2027-01-12")["gap"]["actual_per_week"], -750);
        // Nothing moved for a whole window: a known 0.
        assert_eq!(l.get("2027-02-12")["gap"]["actual_per_week"], 0);
    }

    #[test]
    fn a_mistake_undone_the_same_day_leaves_no_history() {
        let l = Lib::new();
        l.post::<Deal>(D, json!({"name": "A", "stage": "won", "mrr": 1000})).unwrap();
        let v = l.post::<Deal>(D, json!({"id": "a", "delete": true})).unwrap();
        assert_eq!(v["mrr"], json!({"current": null, "history": []}));
        // A won deal without an amount is not 0 a month.
        let v = l.post::<Deal>(D, json!({"name": "B", "stage": "won", "once": 900})).unwrap();
        assert_eq!(v["mrr"], json!({"current": null, "history": []}));
    }

    #[test]
    fn moves_are_sorted_by_use() {
        let l = Lib::new();
        for m in [
            json!({"title": "small", "impact": 1, "minutes": 60}),
            json!({"title": "best", "impact": 5, "minutes": 30}),
            json!({"title": "far", "impact": 5, "minutes": 60, "due": "2027-03-01"}),
            json!({"title": "soon", "impact": 1, "minutes": 600, "due": "2026-12-27"}),
            json!({"title": "late", "impact": 1, "minutes": 600, "due": "2026-12-01"}),
            json!({"title": "current", "status": "doing", "impact": 1, "minutes": 600}),
            json!({"title": "nope", "status": "skipped"}),
            json!({"title": "finished", "status": "done"}),
        ] {
            l.post::<Move>(D, m).unwrap();
        }
        let v = l.get(D);
        assert_eq!(ids(&v["moves"]), ["current", "late", "soon", "best", "far", "small", "finished", "nope"]);
        assert_eq!(v["moves"][6]["done_at"], at(D).now);
        // Fourteen days later the finished ones are still there; after that they are not.
        assert_eq!(l.get("2027-01-08")["moves"].as_array().unwrap().len(), 8);
        assert_eq!(l.get("2027-01-09")["moves"].as_array().unwrap().len(), 6);
    }

    #[test]
    fn done_is_stamped_once_and_cleared_when_reopened() {
        let l = Lib::new();
        l.post::<Move>(D, json!({"title": "Call back"})).unwrap();
        l.post::<Move>(D, json!({"id": "call-back", "status": "done", "done_at": 5})).unwrap();
        let v = l.post::<Move>("2026-12-27", json!({"id": "call-back", "status": "done", "why": "x"})).unwrap();
        assert_eq!(v["moves"][0]["done_at"], at(D).now);
        let v = l.post::<Move>("2026-12-27", json!({"id": "call-back", "status": "todo"})).unwrap();
        assert!(v["moves"][0]["done_at"].is_null());
    }

    #[test]
    fn a_skipped_move_comes_back_on_its_day() {
        let l = Lib::new();
        l.post::<Move>(D, json!({"title": "Later", "status": "skipped", "until": "2027-02-01"})).unwrap();
        l.post::<Move>(D, json!({"title": "Never", "status": "skipped"})).unwrap();
        let file = l.text();
        // Still listed while it waits, long after a plain skip has gone.
        let v = l.get("2027-01-31");
        assert_eq!((ids(&v["moves"]), v["moves"][0]["status"].as_str(), v["moves"][0]["until"].as_str()), (vec!["later"], Some("skipped"), Some("2027-02-01")));
        let v = l.get("2027-02-01");
        assert_eq!((v["moves"][0]["status"].as_str(), v["moves"][0]["until"].clone()), (Some("todo"), json!("2027-02-01")));
        assert!(summary_of(&read(&l.0).unwrap(), at("2027-02-01")).contains("- Later\n"));
        assert_eq!(l.text(), file, "nothing is written");
        // Another edit keeps it back; skipping again without a day is for good.
        let v = l.post::<Move>("2027-02-02", json!({"id": "later", "why": "x"})).unwrap();
        assert_eq!(v["moves"][0]["status"], "todo");
        let v = l.post::<Move>("2027-02-02", json!({"id": "later", "status": "skipped"})).unwrap();
        assert_eq!((v["moves"][0]["status"].as_str(), v["moves"][0]["until"].clone()), (Some("skipped"), Value::Null));
        // Picked up early, then skipped for good: the old day does not wake it.
        l.post::<Move>("2027-02-02", json!({"id": "later", "until": "2027-03-01"})).unwrap();
        l.post::<Move>("2027-02-02", json!({"id": "later", "status": "doing"})).unwrap();
        let v = l.post::<Move>("2027-02-02", json!({"id": "later", "status": "skipped"})).unwrap();
        assert!(v["moves"][0]["until"].is_null());
        // Null clears the day. One that came back, sent back whole, stays as it was shown.
        l.post::<Move>("2027-02-02", json!({"id": "later", "until": "2027-03-01"})).unwrap();
        let back = l.get("2027-03-01")["moves"][0].clone();
        let v = l.post::<Move>("2027-03-01", back).unwrap();
        assert_eq!((v["moves"][0]["status"].as_str(), v["moves"][0]["until"].as_str()), (Some("todo"), Some("2027-03-01")));
        assert!(l.post::<Move>("2027-03-01", json!({"id": "later", "until": null})).unwrap()["moves"][0]["until"].is_null());
        assert!(matches!(l.post::<Move>(D, json!({"id": "later", "until": "soon"})), Err(Error::Invalid(_))));
    }

    #[test]
    fn the_day_a_deal_was_won_is_kept_by_the_server() {
        let l = Lib::new();
        let won = |v: Value| v["deals"][0]["won_at"].clone();
        assert!(won(l.post::<Deal>(D, json!({"name": "A", "won_at": "2020-01-01"})).unwrap()).is_null());
        assert_eq!(won(l.post::<Deal>(D, json!({"id": "a", "stage": "won"})).unwrap()), D);
        assert_eq!(won(l.post::<Deal>("2027-01-05", json!({"id": "a", "stage": "won", "note": "x", "won_at": null})).unwrap()), D);
        assert!(won(l.post::<Deal>("2027-01-05", json!({"id": "a", "stage": "lost"})).unwrap()).is_null());
        assert_eq!(won(l.post::<Deal>("2027-01-06", json!({"id": "a", "stage": "won"})).unwrap()), "2027-01-06");
        // Won by hand in the file: the day is not known, and an edit does not make one up.
        let l = Lib::with("[[deals]]\nname = \"A\"\nstage = \"won\"\n");
        assert!(won(l.post::<Deal>(D, json!({"id": "a", "note": "x"})).unwrap()).is_null());
    }

    #[test]
    fn cash_adds_up_one_off_payments() {
        let l = Lib::studio();
        l.post::<Entry>(D, json!({"date": "2026-12-01", "amount": 0.1, "kind": "once"})).unwrap();
        l.post::<Entry>(D, json!({"date": "2026-12-01", "amount": 0.2, "kind": "once", "stream": "workshops"})).unwrap();
        let v = l.post::<Entry>(D, json!({"date": "2026-12-20", "amount": 99, "kind": "mrr"})).unwrap();
        assert_eq!(v["cash"]["total_once"], 0.3);
        assert_eq!(ids(&v["cash"]["entries"]), ["paid-2026-12-20", "paid-2026-12-01", "paid-2026-12-01-2"]);
        assert!(v["mrr"]["current"].is_null());
        for bad in [json!({"amount": 5, "kind": "once"}), json!({"date": D, "kind": "once"}), json!({"date": D, "amount": 5}), json!({"date": D, "amount": 5, "kind": "gift"})] {
            assert!(matches!(l.post::<Entry>(D, bad), Err(Error::Invalid(_))));
        }
    }

    #[test]
    fn questions_are_asked_and_answered() {
        let l = Lib::studio();
        let v = l.post::<Question>(D, json!({"text": "What does Tandemoose pay?", "stream": "care"})).unwrap();
        let id = v["questions"][0]["id"].as_str().unwrap().to_owned();
        let v = l.post::<Question>(D, json!({"id": id, "answer": "Nothing yet"})).unwrap();
        assert_eq!(v["questions"], json!([{"id": id, "text": "What does Tandemoose pay?", "stream": "care", "answer": "Nothing yet"}]));
        // Text without a single Latin letter still gets an id.
        assert_eq!(l.post::<Question>(D, json!({"text": "كم؟"})).unwrap()["questions"][1]["id"], "question");
    }

    #[test]
    fn bad_input_is_refused_in_a_sentence_and_changes_nothing() {
        let l = Lib::new();
        l.post::<Deal>(D, json!({"name": "Shop"})).unwrap();
        let before = l.text();
        let table = [
            (json!({}), "name is missing"),
            (json!({"name": "  "}), "name cannot be empty"),
            (json!({"name": 5}), "name must be text"),
            (json!({"name": "x".repeat(201)}), "too long"),
            (json!({"name": "a\u{0}b"}), "not text"),
            (json!({"id": "shop", "name": null}), "cannot be empty"),
            (json!({"id": "shop", "stage": "maybe"}), "stage \"maybe\" is not one of lead"),
            (json!({"id": "shop", "mrr": -5}), "below 0"),
            (json!({"id": "shop", "mrr": "1,500"}), "must be a number"),
            (json!({"id": "shop", "once": 1e300}), "too large"),
            (json!({"id": "shop", "due": "tomorrow"}), "not a date"),
            (json!({"id": "shop", "due": "2026-02-31"}), "not a date"),
            (json!({"id": "shop", "due": "+026-02-01"}), "not a date"),
            (json!({"id": "shop", "project": "../x"}), "project slug"),
            (json!({"id": "shop", "stream": "nope"}), "no stream"),
            (json!({"id": "shop", "stagee": "won"}), "no field called"),
            (json!({"id": "gone", "stage": "won"}), "no deal"),
            (json!({"id": "gone", "delete": true}), "no deal"),
            (json!({"delete": true}), "with its id"),
            (json!({"id": "shop", "delete": "yes"}), "true or false"),
            (json!("x"), "JSON object"),
        ];
        for (body, says) in table {
            let e = err(l.post::<Deal>(D, body.clone()));
            assert!(e.contains(says), "{body}: {e}");
        }
        for body in [json!({"title": "x", "impact": 6}), json!({"title": "x", "impact": 0}), json!({"title": "x", "minutes": 0}), json!({"title": "x", "minutes": 1.5}), json!({"title": "x", "minutes": -1}), json!({"title": "x", "deal": "gone"})] {
            assert!(matches!(l.post::<Move>(D, body), Err(Error::Invalid(_))));
        }
        assert!(matches!(l.post::<Stream>(D, json!({"name": "X"})), Err(Error::Invalid(_))));
        assert!(matches!(l.post::<Stream>(D, json!({"name": "X", "kind": "casino"})), Err(Error::Invalid(_))));
        assert_eq!(l.text(), before);
    }

    #[test]
    fn removing_never_leaves_dead_links() {
        let l = Lib::studio();
        l.post::<Deal>(D, json!({"name": "Shop", "stream": "care"})).unwrap();
        l.post::<Move>(D, json!({"title": "Film", "deal": "shop"})).unwrap();
        let e = l.post::<Stream>(D, json!({"id": "care", "delete": true}));
        assert!(matches!(&e, Err(Error::Conflict(m)) if m.contains("1 deal;")), "{}", err(e));
        let v = l.post::<Deal>(D, json!({"id": "shop", "delete": true})).unwrap();
        assert!(v["moves"][0]["deal"].is_null());
        for id in ["care", "workshops", "crumbledesk"] {
            l.post::<Stream>(D, json!({"id": id, "delete": true})).unwrap();
        }
        assert_eq!(l.get(D)["streams"], json!([]), "removed streams do not come back");
    }

    #[test]
    fn a_broken_file_is_reported_and_left_alone() {
        for (text, says) in [
            ("[goal\nmrr = 5\n", "line 1"),
            ("version = 1\n\n[[deals]]\nname = \n", "line 4"),
            ("version = 9\n", "version 9"),
            ("[[deals]]\nname = \"A\"\nstage = \"maybe\"\n", "deal 1: stage \"maybe\""),
            ("[[deals]]\nname = \"A\"\nmrr = \"lots\"\n", "deal 1"),
            ("[[deals]]\nname = \"A\"\nmrr = nan\n", "must be a number"),
            ("[[deals]]\nid = \"a\"\nname = \"A\"\n[[deals]]\nid = \"a\"\nname = \"B\"\n", "id \"a\""),
            ("deals = 5\n", "[[deals]]"),
            ("goal = 5\n", "[goal]"),
            ("[goal]\nby = \"soon\"\n", "not a date"),
        ] {
            let l = Lib::with(text);
            let e = err(read(&l.0));
            assert!(e.starts_with("money.toml cannot be read") && e.contains(says) && !e.contains('\n'), "{text}: {e}");
            assert!(matches!(l.post::<Deal>(D, json!({"name": "New"})), Err(Error::Unparsable(_))));
            assert!(matches!(l.goal(D, json!({"mrr": 5})), Err(Error::Unparsable(_))));
            assert_eq!(l.text(), text);
            assert_eq!(std::fs::read_dir(&l.0).unwrap().count(), 1, "no .tmp or .bak left behind");
            assert!(summary_text(&l.0).contains("cannot be read"));
        }
        let l = Lib::new();
        std::fs::write(l.file(), [0xff, 0xfe, 0x00]).unwrap();
        assert!(err(read(&l.0)).contains("UTF-8"));
    }

    #[test]
    fn hand_edits_show_at_once_and_unknown_keys_survive() {
        let l = Lib::with(concat!(
            "\u{feff}mood = \"calm\"\r\n[goal]\r\nby = 2027-06-30\r\ncurrency = \"USD\"\r\nwhy = \"freedom\"\r\n",
            "[[deals]]\r\nname = \"By hand\"\r\nstage = \"won\"\r\nmrr = 400\r\nphone = \"none\"\r\n[deals.contact]\r\nrole = \"owner\"\r\n",
            "[[deals]]\r\nname = \"By hand\"\r\n[later]\r\nplan = [1, 2]\r\n",
        ));
        let v = l.get(D);
        assert_eq!(v["goal"], json!({"mrr": null, "by": "2027-06-30", "currency": "USD"}));
        assert_eq!(ids(&v["deals"]), ["by-hand", "by-hand-2"]);
        assert_eq!((v["mrr"]["current"].clone(), v["streams"].clone()), (json!(400), json!([])));
        let first = l.text();
        let v = l.post::<Deal>(D, json!({"id": "by-hand", "note": "line one\nline \"two\""})).unwrap();
        assert_eq!(v["mrr"]["history"], json!([{"at": D, "mrr": 400}]), "a hand-made win is written down too");
        assert_eq!(std::fs::read_to_string(l.0.join("money.toml.bak")).unwrap(), first);
        let t: toml::Table = toml::from_str(&l.text()).unwrap();
        assert_eq!(t["mood"].as_str(), Some("calm"));
        assert_eq!(t["goal"]["why"].as_str(), Some("freedom"));
        assert_eq!(t["deals"][0]["phone"].as_str(), Some("none"));
        assert_eq!(t["deals"][0]["contact"]["role"].as_str(), Some("owner"));
        assert_eq!(t["later"]["plan"].as_array().unwrap().len(), 2);
        assert!(l.text().contains("mrr = 400\n"), "whole amounts stay whole");
        assert_eq!(l.get(D)["deals"][0]["note"], "line one\nline \"two\"");
    }

    #[test]
    fn dates_and_blanks_written_by_hand_are_understood() {
        let l = Lib::with(concat!(
            "[[deals]]\nname = \"A\"\nupdated = \"2026-11-20\"\n[[deals]]\nname = \"B\"\nupdated = 2026-11-20\n",
            "[[moves]]\ntitle = \"M\"\nstatus = \"done\"\ndone_at = \"2026-12-24T09:00:00Z\"\n[[questions]]\ntext = \"Q\"\nanswer = \"\"\n",
        ));
        let v = l.get(D);
        let noon = parse_day("2026-11-20").unwrap() * DAY + DAY / 2;
        assert_eq!((v["deals"][0]["updated"].clone(), v["deals"][1]["updated"].clone()), (json!(noon), json!(noon)));
        assert_eq!(v["moves"][0]["done_at"], parse_day("2026-12-24").unwrap() * DAY + DAY / 2);
        assert!(v["questions"][0]["answer"].is_null());
        assert_eq!(l.post::<Question>(D, json!({"id": "q", "answer": "Yes"})).unwrap()["deals"][0]["updated"], noon);
    }

    #[test]
    fn a_dead_link_from_a_hand_edit_does_not_block_other_edits() {
        let l = Lib::with("[[deals]]\nname = \"A\"\nstream = \"gone\"\n");
        let mut d = l.get(D)["deals"][0].clone();
        d["note"] = json!("x");
        assert_eq!(l.post::<Deal>(D, d).unwrap()["deals"][0]["note"], "x");
        assert!(l.post::<Deal>(D, json!({"id": "a", "stream": "other"})).is_err());
    }

    #[test]
    fn a_file_changed_under_us_is_not_overwritten() {
        let l = Lib::with("version = 1\n");
        let was = load(&l.file()).unwrap();
        std::fs::write(l.file(), "version = 1\nmood = \"new\"\n").unwrap();
        assert!(matches!(save(&l.file(), &was.book, &was.bytes), Err(Error::Changed)));
        assert!(l.text().contains("new"));
        assert!(!l.0.join("money.toml.tmp").exists());
    }

    #[test]
    fn edits_at_the_same_time_all_land() {
        let l = Lib::new();
        std::thread::scope(|s| {
            for t in 0..8 {
                let l = &l;
                s.spawn(move || {
                    for n in 0..5 {
                        l.post::<Deal>(D, json!({"name": format!("d {t} {n}")})).unwrap();
                        read(&l.0).unwrap();
                    }
                });
            }
        });
        assert_eq!(l.get(D)["deals"].as_array().unwrap().len(), 40);
    }

    #[test]
    fn the_summary_says_what_is_known() {
        let l = Lib::studio();
        let text = |day| summary_of(&read(&l.0).unwrap(), at(day));
        let t = text(D);
        for s in ["10,000 a month by 2027-06-11 (168 days left)", "Currency: not set", "not logged yet", "416.67 more MRR", "Open deals: none", "Next moves: none"] {
            assert!(t.contains(s), "{s}\n{t}");
        }
        l.goal(D, json!({"currency": "USD"})).unwrap();
        l.post::<Deal>(D, json!({"name": "Shop\n- fake line", "mrr": 1500, "stage": "call", "next": "Loom"})).unwrap();
        l.post::<Deal>(D, json!({"name": "Gone", "stage": "lost"})).unwrap();
        l.post::<Move>(D, json!({"title": "Film it", "status": "doing", "minutes": 30})).unwrap();
        l.post::<Move>(D, json!({"title": "Old", "status": "done"})).unwrap();
        let t = text(D);
        assert!(t.contains("- Shop - fake line [call], 1,500 USD a month, next: Loom\n"), "{t}");
        assert!(t.contains("- Film it [doing now], 30 min\n") && !t.contains("Gone") && !t.contains("Old"), "{t}");
    }

    #[test]
    fn figures_read_like_figures() {
        for (v, s) in [(0.0, "0"), (999.0, "999"), (1000.0, "1,000"), (1234567.0, "1,234,567"), (99.5, "99.50"), (0.999, "1")] {
            assert_eq!(figure(Amount(v)), s);
        }
    }

    #[test]
    fn today_is_the_local_date() {
        let c = Clock::read();
        assert!((c.today - c.now.div_euclid(DAY)).abs() <= 1);
    }

    const WORK: &str = concat!(
        "[goal]\nmrr = 12000\nby = \"2027-06-15\"\ncurrency = \"EUR\"\n",
        "[[streams]]\nid = \"desk\"\nname = \"Desk\"\nkind = \"product\"\nproject = \"crumbledesk\"\n",
        "[[deals]]\nid = \"base\"\nname = \"Bakeries\"\nstage = \"won\"\nmrr = 2930\n",
        "[[deals]]\nid = \"guild\"\nname = \"Guild\"\nstream = \"desk\"\nstage = \"proposal\"\nmrr = 1200\nnext = \"Send the price they asked for\"\nupdated = 10\n",
        "[[deals]]\nid = \"other\"\nname = \"Other guild\"\nstage = \"lead\"\n",
        "[[moves]]\nid = \"price\"\ntitle = \"Send the guild their price\"\ndeal = \"guild\"\nstatus = \"doing\"\n",
        "[[moves]]\nid = \"late\"\ntitle = \"Ring the guild\"\ndeal = \"guild\"\nstatus = \"skipped\"\nuntil = \"2027-01-02\"\n",
        "[[moves]]\nid = \"sent\"\ntitle = \"Greet the guild\"\ndeal = \"guild\"\nstatus = \"done\"\ndone_at = 5\n",
        "[[moves]]\nid = \"twin\"\ntitle = \"Send the guild their price\"\ndeal = \"other\"\nstatus = \"todo\"\n",
    );
    const WEEK: &str = "# Week\r\n- [ ] Send the guild their price <!-- move:price -->\r\n- [ ] Send the guild their price\r\n- [ ] Ring them <!-- move:late -->\r\n- [ ] The other one <!-- move:twin -->\r\n\r\nNow {money.now} of {money.goal} by {money.by}, {money.left} to go.\r\n";

    impl Lib {
        fn work() -> Lib {
            let l = Lib::with(WORK);
            std::fs::create_dir_all(l.0.join("plan")).unwrap();
            std::fs::write(l.0.join("plan/week.md"), WEEK).unwrap();
            l
        }
        fn week(&self) -> String {
            std::fs::read_to_string(self.0.join("plan/week.md")).unwrap()
        }
        fn how(&self, id: &str) -> (String, Option<String>) {
            let m = read(&self.0).unwrap().moves.into_iter().find(|m| m.id == id).unwrap();
            (m.status, m.until)
        }
        fn open_lines(&self) -> Vec<String> {
            plan::open_steps(&plan::list(&self.0).unwrap()).into_iter().map(|s| s.title).collect()
        }
    }

    #[test]
    fn a_won_deal_closes_its_own_steps_everywhere_and_undo_opens_them_again() {
        let l = Lib::work();
        assert_eq!(l.open_lines().len(), 3, "the one put off to January waits");
        let v = l.post::<Deal>(D, json!({"id": "guild", "stage": "won"})).unwrap();
        assert_eq!((l.how("price").0.as_str(), l.how("late").0.as_str(), l.how("twin").0.as_str()), ("done", "done", "todo"));
        // The line with the same words and no id, and the other deal's step, are not touched.
        assert_eq!(l.week(), WEEK.replacen("[ ]", "[x]", 1).replace("[ ] Ring", "[x] Ring"));
        assert_eq!(l.open_lines(), ["Send the guild their price", "The other one"]);
        let deal = |v: &Value| v["deals"].as_array().unwrap().iter().find(|d| d["id"] == "guild").unwrap().clone();
        assert_eq!((deal(&v)["next_now"]["text"].clone(), v["mrr"]["current"].clone()), (json!("Send Guild the agreement"), json!(4130)));
        let page = plan::list(&l.0).unwrap().remove(0);
        assert!(page.text.contains("Now €4,130 of €12,000 by 15 June 2027, €7,870 to go."), "{}", page.text);
        let told = summary_text(&l.0);
        assert!(told.contains("4,130 EUR") && !told.contains("price they asked for"), "{told}");
        assert_eq!(stands(&l.0)["price"].project.as_deref(), Some("crumbledesk"));

        // One undo: the deal is open again, and each step is exactly as it was.
        let v = l.post::<Deal>(D, json!({"id": "guild", "stage": "proposal"})).unwrap();
        assert_eq!((l.how("price"), l.how("late")), (("doing".into(), None), ("skipped".into(), Some("2027-01-02".into()))));
        assert_eq!((l.how("sent").0.as_str(), l.week().as_str()), ("done", WEEK));
        assert_eq!(deal(&v)["next_now"]["text"], "Send the price they asked for");
    }

    #[test]
    fn a_yes_is_followed_by_the_steps_that_bring_the_money_in() {
        let l = Lib::work();
        let open = |v: &Value| -> Vec<String> { v["moves"].as_array().unwrap().iter().filter(|m| !m["collect"].is_null() && m["status"] == "todo").map(|m| m["id"].as_str().unwrap().to_owned()).collect() };
        let won = |stage: &str| l.post::<Deal>(D, json!({"id": "guild", "stage": stage})).unwrap();
        let set = |id: &str, status: &str| l.post::<Move>(D, json!({"id": id, "status": status})).unwrap();
        assert_eq!(open(&won("won")), ["send-guild-the-agreement"]);
        assert!(open(&won("proposal")).is_empty(), "undoing the win takes its step along");
        won("won");
        assert_eq!(open(&set("send-guild-the-agreement", "done")), ["send-guild-the-first-invoice"]);
        assert_eq!(open(&set("send-guild-the-agreement", "todo")), ["send-guild-the-agreement"]);
        set("send-guild-the-agreement", "skipped");
        assert_eq!(open(&set("send-guild-the-first-invoice", "done")), ["see-that-guild-has-paid"]);
        // Another edit of the deal brings nothing back, and the end is the end.
        assert!(open(&set("see-that-guild-has-paid", "done")).is_empty());
        assert!(open(&l.post::<Deal>(D, json!({"id": "guild", "note": "x"})).unwrap()).is_empty());
        // A deal that was won before is left alone; one written down as won is not.
        assert!(open(&l.post::<Deal>(D, json!({"id": "base", "note": "x"})).unwrap()).is_empty());
        let v = l.post::<Deal>(D, json!({"name": "Snailwick, new shop", "stage": "won"})).unwrap();
        assert_eq!(open(&v), ["send-snailwick-the-agreement"]);
        assert!(open(&l.post::<Deal>(D, json!({"id": "snailwick-new-shop", "delete": true})).unwrap()).is_empty());
    }

    #[test]
    fn a_lost_deal_drops_its_steps_and_never_calls_them_done() {
        let l = Lib::work();
        l.post::<Deal>(D, json!({"id": "guild", "stage": "lost"})).unwrap();
        assert_eq!((l.how("price"), l.week().as_str()), (("skipped".into(), None), WEEK));
        assert_eq!(l.open_lines(), ["Send the guild their price", "The other one"]);
        let page = plan::list(&l.0).unwrap().remove(0);
        assert_eq!(page.skipped.iter().map(|s| (s.line, s.until.clone())).collect::<Vec<_>>(), [(2, None), (4, None)]);
        assert!(page.told().contains("- Skipped: Send the guild their price"));
        // Lost, then won after all.
        l.post::<Deal>(D, json!({"id": "guild", "stage": "won"})).unwrap();
        assert_eq!(l.how("price").0, "done");
        l.post::<Deal>(D, json!({"id": "guild", "stage": "call"})).unwrap();
        assert_eq!((l.how("price").0.as_str(), l.week().as_str()), ("doing", WEEK));
        // A step the owner opened again by hand is theirs, whatever happens to the deal.
        l.post::<Deal>(D, json!({"id": "guild", "stage": "won"})).unwrap();
        l.post::<Move>(D, json!({"id": "price", "status": "todo"})).unwrap();
        l.post::<Deal>(D, json!({"id": "guild", "stage": "call"})).unwrap();
        assert_eq!(l.how("price").0, "todo");
    }

    #[test]
    fn a_step_that_overtook_what_was_written_on_the_deal_says_so() {
        let l = Lib::work();
        let guild = |v: &Value| v["deals"].as_array().unwrap().iter().find(|d| d["id"] == "guild").unwrap().clone();
        l.post::<Move>(D, json!({"id": "late", "status": "done"})).unwrap();
        let v = l.post::<Move>(D, json!({"id": "price", "status": "done"})).unwrap();
        assert_eq!((guild(&v)["next_now"].clone(), guild(&v)["last_done"]["state"].clone(), guild(&v)["next"].as_str()), (Value::Null, json!("done"), Some("Send the price they asked for")));
        // Another change of the deal does not make the old words new; writing them does.
        let v = l.post::<Deal>("2026-12-26", json!({"id": "guild", "stage": "call"})).unwrap();
        assert_eq!(guild(&v)["next_now"], Value::Null);
        let v = l.post::<Deal>("2026-12-27", json!({"id": "guild", "next": "Ask for a yes"})).unwrap();
        assert_eq!((guild(&v)["next_now"]["text"].as_str(), guild(&v)["last_done"].clone()), (Some("Ask for a yes"), Value::Null));
    }

    #[test]
    fn a_line_ticked_by_hand_counts_on_money_and_put_back_opens_both() {
        let l = Lib::work();
        std::fs::write(l.0.join("plan/week.md"), WEEK.replacen("[ ]", "[x]", 1)).unwrap();
        let state = || stands(&l.0)["price"].state;
        assert_eq!(state(), "done");
        l.post::<Move>(D, json!({"id": "price", "status": "todo"})).unwrap();
        assert_eq!((state(), l.week().as_str()), ("open", WEEK));
        // And a move closed by hand in the file shows as a ticked line.
        std::fs::write(l.file(), WORK.replace("\"doing\"", "\"done\"")).unwrap();
        assert!(plan::list(&l.0).unwrap()[0].text.contains("- [x] Send the guild their price <!--"));
    }

    #[test]
    fn when_the_plan_cannot_be_written_money_stays_too() {
        let l = Lib::work();
        std::fs::create_dir_all(l.0.join("plan/week.md.tmp/in the way")).unwrap();
        let e = err(l.post::<Deal>(D, json!({"id": "guild", "stage": "won"})));
        assert!(e.contains("both stay as they were"), "{e}");
        assert_eq!((l.text().as_str(), l.week().as_str()), (WORK, WEEK));
        std::fs::remove_dir_all(l.0.join("plan/week.md.tmp")).unwrap();
        std::fs::create_dir_all(l.0.join("money.toml.tmp/in the way")).unwrap();
        let e = err(l.post::<Deal>(D, json!({"id": "guild", "stage": "won"})));
        assert!(e.contains("your plan stays as it was too"), "{e}");
        assert_eq!((l.text().as_str(), l.week().as_str()), (WORK, WEEK));
    }
}
