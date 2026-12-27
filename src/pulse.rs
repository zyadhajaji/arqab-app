//! Live agents: who is running, how fast, and what just happened, pushed over SSE.
//!
//! Each log is read once and then only its new bytes, so a tick costs a few directory
//! listings plus whatever was written since the last one. `live::Turn` decides the state;
//! this file adds the numbers, the "slow" verdict and the event list.
//! Everything shown that came out of a log goes through `short`, which masks secrets.

mod doing;

use self::doing::{Act, Doing};
use crate::ask::{self, Asked};
use crate::live::{self, State, Turn, WINDOW_SECS};
use crate::sources::{json_time, title_from};
use crate::web::{norm_path, Shared};
use axum::extract::{Query, State as Ctx};
use axum::http::{header, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use base64::Engine as _;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::sync::{watch, Notify};

/// The pace while someone watches or an agent is busy, and otherwise.
const FAST: Duration = Duration::from_secs(1);
const SLOW: Duration = Duration::from_secs(10);
/// An agent that wrote something this recently keeps the fast pace.
const BUSY_FOR: i64 = 120;
/// Logs up to this size are read whole, so their totals are right. Of a bigger one only
/// the tail is read, and its totals are unknown.
const WHOLE_MAX: u64 = 32 * 1024 * 1024;
const TAIL: u64 = 4 * 1024 * 1024;
/// How often old chats' folders and the titles in the index are looked at again.
const FULL_WALK: i64 = 30;
/// Events older than this are not brought back when the server starts.
const EVENTS_BACK: i64 = 30 * 60;
const MAX_EVENTS: usize = 80;
/// Of those, places kept for what matters (needs you, finished, stuck…), so that a busy
/// swarm's tool calls can't push them out.
const MAX_NEWS: usize = 30;
/// Nothing written for this long: not counted as running any more.
const SILENT: i64 = 3600;
const SPEED_WINDOW: i64 = 300;
const BLADES: i64 = 30;
/// Pictures of one agent that can be asked for.
const PICTURES: usize = 12;
/// The longest log line a picture is taken from.
const PICTURE_MAX: u64 = 24 * 1024 * 1024;

// ---------- the server side ----------

pub struct Pulse {
    engine: Mutex<Engine>,
    latest: Mutex<Latest>,
    /// The last snapshot that differed from the one before; each stream sends these.
    tx: watch::Sender<Arc<str>>,
    /// Wakes the ticker when someone starts watching.
    kick: Notify,
}

struct Latest {
    body: Arc<str>,
    at: Option<Instant>,
    /// The snapshot without the clock, to tell a real change from time passing.
    sig: String,
    busy: bool,
}

impl Default for Pulse {
    fn default() -> Self {
        Pulse {
            engine: Mutex::default(),
            latest: Mutex::new(Latest { body: "".into(), at: None, sig: String::new(), busy: false }),
            tx: watch::channel(Arc::from("")).0,
            kick: Notify::new(),
        }
    }
}

pub fn routes() -> Router<Shared> {
    Router::new().route("/pulse", get(snapshot)).route("/pulse/stream", get(stream)).route("/pulse/image", get(image))
}

/// One ticker per server, however many people watch.
pub fn start(app: Shared) {
    tokio::spawn(async move {
        loop {
            let began = Instant::now();
            let _ = fresh(&app).await;
            let busy = lock(&app.pulse.latest).busy;
            let pace = if busy || app.pulse.tx.receiver_count() > 0 { FAST } else { SLOW };
            tokio::select! {
                _ = tokio::time::sleep(pace.saturating_sub(began.elapsed())) => {}
                _ = app.pulse.kick.notified() => {}
            }
        }
    });
}

/// The owner changed something the snapshot shows: the next one is made now, not in a second.
pub(crate) fn look_again(app: &Shared) {
    lock(&app.pulse.latest).at = None;
    app.pulse.kick.notify_one();
}

/// A panic elsewhere while holding the lock must not end the live view for good.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

async fn snapshot(Ctx(app): Ctx<Shared>) -> Response {
    match fresh(&app).await {
        Some(body) => ([(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")], body.to_string()).into_response(),
        None => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({ "error": "Could not read the agents' logs." }))).into_response(),
    }
}

/// The snapshot, at most about a second old.
async fn fresh(app: &Shared) -> Option<Arc<str>> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || tick(&app)).await.ok()
}

fn tick(app: &Shared) -> Arc<str> {
    // Held for the whole tick: a second caller waits, then finds the work done.
    let mut engine = lock(&app.pulse.engine);
    {
        let l = lock(&app.pulse.latest);
        if l.at.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return l.body.clone();
        }
    }
    let now = crate::briefs::now_unix();
    let mission = |id: &str| app.swarm.mission_of(id);
    let project = |id: &str| app.swarm.project_of(id);
    let fate = |id: &str| app.swarm.fate_of(id);
    let signals = Signals { mission: Some(&mission), project: Some(&project), fate: Some(&fate), missions: app.swarm.needs(now), replies: app.swarm.replies(now), ..Signals::from_control(&app.control.snapshot()) };
    // The index is only for titles and projects: if it is busy, the next tick will do.
    let db = app.db.try_lock().ok();
    let mut snap = engine.tick(&app.cfg.claude_dir.join("projects"), now, &signals, db.as_deref());
    drop(db);
    snap.answers = crate::answers::recent(&app.cfg.library_dir, now);
    // Whoever went on with an answer and was stopped by the owner answers nothing any more.
    for x in snap.answers.iter_mut().filter(|x| x.next.as_deref().is_some_and(|n| app.swarm.called_off(n))) {
        x.next = None;
    }
    let all = snap.needs_you.len() + snap.replies.len();
    crate::answers::settle(&mut snap.needs_you, &snap.answers);
    crate::answers::settle(&mut snap.replies, &snap.answers);
    snap.totals.needs_you -= all - snap.needs_you.len() - snap.replies.len();

    // A change that waits for a yes. While its agent also asks something, the question comes first.
    snap.changes = app.swarm.changes();
    snap.changes.retain(|c| !snap.needs_you.iter().chain(&snap.replies).any(|n| n.id == c.id));
    snap.totals.needs_you += snap.changes.len();
    snap.work = app.swarm.work();

    let body: Arc<str> = serde_json::to_string(&snap).unwrap_or_default().into();
    let busy = snap.agents.iter().any(|a| now - a.base.updated < BUSY_FOR);
    snap.now = 0;
    for a in &mut snap.agents {
        // "running Bash for 1m 17s" is a clock too: send it every ten seconds, not every one.
        if let Some(i) = a.base.reason.find(" for ") {
            a.base.reason.truncate(i);
            a.base.reason += &format!(" {}", a.base.age / 10);
        }
        a.base.age = 0;
    }
    let sig = serde_json::to_string(&snap).unwrap_or_default();

    let mut l = lock(&app.pulse.latest);
    let changed = l.sig != sig;
    *l = Latest { body: body.clone(), at: Some(Instant::now()), sig, busy };
    drop(l);
    if changed {
        app.pulse.tx.send_replace(body.clone());
    }
    body
}

#[derive(Deserialize)]
struct ImageQ {
    agent: String,
    at: i64,
}

/// A picture an agent saw, out of its own log. The request names an agent and a moment, never
/// a file, and no file but that log is opened: Claude Code keeps the picture itself in there.
async fn image(Ctx(app): Ctx<Shared>, Query(q): Query<ImageQ>) -> Response {
    let found = tokio::task::spawn_blocking(move || {
        let (path, from, len) = {
            let engine = lock(&app.pulse.engine);
            let (path, t) = engine.tracks.iter().find(|(_, t)| t.id == q.agent)?;
            let p = t.pictures.iter().rev().find(|p| p.at == q.at)?;
            (path.clone(), p.from, p.len)
        };
        picture(&path, from, len)
    });
    match found.await.ok().flatten() {
        Some((kind, bytes)) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "private, max-age=3600"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
            ],
            bytes,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({ "error": "That picture is no longer there." }))).into_response(),
    }
}

/// The last picture in one line of a log, if its bytes really are one.
fn picture(log: &Path, from: u64, len: u64) -> Option<(&'static str, Vec<u8>)> {
    let mut f = std::fs::File::open(log).ok()?;
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut line = Vec::with_capacity(len as usize);
    f.take(len).read_to_end(&mut line).ok()?;
    let v: Value = serde_json::from_slice(&line).ok()?;
    let data = pictures_in(&v).last()?.1.pointer("/source/data")?.as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
    let kind = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        _ => return None,
    };
    Some((kind, bytes))
}

/// The pictures tools handed back in this line, with the call each belongs to.
fn pictures_in(v: &Value) -> impl Iterator<Item = (&str, &Value)> {
    let blocks = v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
    blocks.filter(|b| b.get("is_error").and_then(Value::as_bool) != Some(true)).filter_map(|b| Some((b.get("tool_use_id")?.as_str()?, b.get("content")?.as_array()?))).flat_map(|(id, c)| {
        c.iter().filter(|x| x.get("type").and_then(Value::as_str) == Some("image") && x.pointer("/source/type").and_then(Value::as_str) == Some("base64")).map(move |x| (id, x))
    })
}

fn picture_url(agent: &str, at: i64) -> String {
    format!("/api/pulse/image?agent={agent}&at={at}")
}

async fn stream(Ctx(app): Ctx<Shared>) -> Response {
    let rx = app.pulse.tx.subscribe();
    app.pulse.kick.notify_one();
    let feed = Feed { next: Some(Box::pin(first(app, rx))) };
    Sse::new(feed).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response()
}

type Step = Pin<Box<dyn Future<Output = Option<(SseEvent, watch::Receiver<Arc<str>>)>> + Send>>;

/// The stream of one subscriber: each step waits for the next change and sends it.
/// `watch` keeps only the newest snapshot, so a slow phone skips some instead of lagging.
struct Feed {
    next: Option<Step>,
}

fn event(body: &str) -> SseEvent {
    SseEvent::default().event("pulse").data(body)
}

async fn first(app: Shared, mut rx: watch::Receiver<Arc<str>>) -> Option<(SseEvent, watch::Receiver<Arc<str>>)> {
    let body = fresh(&app).await?;
    rx.mark_unchanged();
    Some((event(&body), rx))
}

async fn next(mut rx: watch::Receiver<Arc<str>>) -> Option<(SseEvent, watch::Receiver<Arc<str>>)> {
    tokio::select! {
        r = rx.changed() => r.ok()?,
        // Ends the stream on Ctrl+C; the server waits for open connections before it exits.
        _ = tokio::signal::ctrl_c() => return None,
    }
    let e = event(&rx.borrow_and_update());
    Some((e, rx))
}

impl futures_core::Stream for Feed {
    type Item = Result<SseEvent, std::convert::Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(step) = self.next.as_mut() else { return Poll::Ready(None) };
        match step.as_mut().poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(None) => {
                self.next = None;
                Poll::Ready(None)
            }
            Poll::Ready(Some((e, rx))) => {
                self.next = Some(Box::pin(next(rx)));
                Poll::Ready(Some(Ok(e)))
            }
        }
    }
}

// ---------- what is sent ----------

#[derive(Serialize)]
struct Snapshot {
    now: i64,
    agents: Vec<AgentView>,
    totals: Totals,
    needs_you: Vec<Need>,
    /// Agents that finished and ended with a question, without the ones the owner said need no
    /// answer. Apart from `needs_you`.
    replies: Vec<Need>,
    /// What finished agents changed and nobody has put in or left out. `totals.needs_you` counts all three.
    changes: Vec<Need>,
    /// What agents finished or are at, for the steps they stand for (src/ready.rs).
    work: Vec<Value>,
    /// What the owner answered or waved away in the last day, newest first.
    answers: Vec<crate::answers::Item>,
    events: Vec<Event>,
}

/// One thing that waits for the owner. The app reads the same names: `ui/lib/needs.js`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Need {
    /// The agent's id, or the mission's.
    pub id: String,
    /// approval|question|reply|check|stuck|change, in the order the app lists them.
    pub kind: &'static str,
    pub title: String,
    pub project: Option<String>,
    /// Why, in plain words. For a question, all of it.
    pub reason: String,
    /// The answers a question lets the owner choose from.
    pub choices: Vec<String>,
    /// What the owner can do about it.
    pub can: &'static str,
    pub mission: bool,
    pub since: i64,
}

/// Stands where a text goes on.
const MORE: char = '…';

/// A question left this long belongs to a chat nobody is in any more.
const ASKED_FOR: i64 = 2 * 3600;

fn needs_you(agents: &[AgentView], signals: &Signals) -> Vec<Need> {
    let mut out = signals.missions.clone();
    for a in agents.iter().filter(|a| a.mission.is_none()) {
        let said = |lead: &str| a.doing.text.strip_prefix(lead).map(str::to_owned);
        let asked = a.asks.clone().unwrap_or_else(|| Asked { text: "It has a question for you".into(), choices: vec![] });
        let mut choices = vec![];
        let (kind, reason, can) = match a.base.state {
            State::Waiting if a.base.reason != "question" => ("approval", said("Waiting for your yes to ").map_or("It wants your approval".into(), |w| format!("It wants to {w}")), "Say yes or no"),
            State::Waiting if a.base.age < ASKED_FOR => {
                choices = asked.choices;
                ("question", asked.text, "Answer it in its chat")
            }
            // A chat of the owner's that broke off lately. Helpers are their chat's business.
            State::Stuck if a.base.parent.is_none() && a.base.age <= SILENT => ("stuck", a.doing.text.clone(), "Open its chat and tell it to go on"),
            _ => continue,
        };
        let title = a.title.clone().unwrap_or_else(|| "An agent".into());
        out.push(Need { id: a.base.id.clone(), kind, title, project: a.project.clone(), reason, choices, can, mission: false, since: a.doing.since.unwrap_or(a.base.updated) });
    }
    let rank = |n: &Need| ["approval", "question", "check", "stuck"].iter().position(|k| *k == n.kind);
    out.sort_by(|a, b| (rank(a), a.since, &a.id).cmp(&(rank(b), b.since, &b.id)));
    out
}

/// Finished with a question: the missions, and the owner's own chats of the last two hours.
fn replies(agents: &[AgentView], signals: &Signals) -> Vec<Need> {
    let mut out: Vec<Need> = signals.replies.iter().map(|n| {
        let a = Asked { text: n.reason.clone(), choices: n.choices.clone() }.tidy(hide);
        Need { reason: a.text, choices: a.choices, ..n.clone() }
    }).collect();
    for a in agents.iter().filter(|a| a.mission.is_none() && a.base.state == State::YourTurn) {
        let Some(asked) = a.asks.clone() else { continue };
        let title = a.title.clone().unwrap_or_else(|| "An agent".into());
        out.push(Need { id: a.base.id.clone(), kind: "reply", title, project: a.project.clone(), reason: asked.text, choices: asked.choices, can: "Answer it in its chat", mission: false, since: a.base.updated });
    }
    out.sort_by(|a, b| (a.since, &a.id).cmp(&(b.since, &b.id)));
    out
}

/// What the agent `id` waits for, when it waits: an entry of `needs_you` or `replies`.
pub(crate) async fn need_of(app: &Shared, id: &str) -> Option<Value> {
    let body = fresh(app).await?;
    let mut v: Value = serde_json::from_str(&body).ok()?;
    let mission = v["agents"].as_array()?.iter().find(|a| a["id"] == id).map(|a| a["mission"].clone()).filter(|m| !m.is_null());
    let is = |n: &Value| if n["mission"] == true { mission.as_ref() == Some(&n["id"]) } else { n["id"] == id };
    let mut lists = [v["needs_you"].take(), v["replies"].take()];
    lists.iter_mut().filter_map(Value::as_array_mut).flatten().find(|n| is(n)).map(Value::take)
}

#[derive(Serialize)]
struct AgentView {
    #[serde(flatten)]
    base: live::Agent,
    title: Option<String>,
    /// "prompt" when nobody named it and the title was made from what it was asked.
    title_from: Option<&'static str>,
    project: Option<String>,
    model: Option<String>,
    started: Option<i64>,
    ended: Option<i64>,
    last_tool: Option<String>,
    last_target: Option<String>,
    last_text: Option<String>,
    /// The question it waits with.
    #[serde(skip)]
    asks: Option<Asked>,
    doing: Doing,
    tools: Option<u64>,
    tokens_out: Option<u64>,
    context_tokens: Option<u64>,
    speed: Option<u64>,
    slow: bool,
    slow_reason: Option<String>,
    mission: Option<String>,
    children: usize,
    blades: Vec<u32>,
}

#[derive(Serialize, Default)]
struct Totals {
    /// Jobs at work, each counted once with all its helpers.
    running: usize,
    /// Helpers at work inside those jobs.
    helpers: usize,
    needs_you: usize,
    stuck: usize,
    slow: usize,
    tokens_per_min: u64,
}

#[derive(Clone, Serialize)]
struct Event {
    at: i64,
    agent: String,
    project: Option<String>,
    title: Option<String>,
    kind: &'static str,
    text: String,
    doing: Doing,
    /// The tool call it tells about: its picture arrives later.
    #[serde(skip)]
    call: Option<String>,
}

/// What the hooks told `app.control`.
#[derive(Default)]
struct Signals<'a> {
    /// Hooks reach Arqab, so an unrecorded prompt does not exist and nothing is guessed.
    linked: bool,
    /// Agent id -> (tool, since) of the prompt it waits at.
    prompts: HashMap<String, (String, i64)>,
    stops: HashSet<String>,
    /// Missions that wait for the owner's word.
    missions: Vec<Need>,
    /// Missions that finished with a question.
    replies: Vec<Need>,
    /// The mission an agent works on, when Arqab started it.
    mission: Option<&'a dyn Fn(&str) -> Option<String>>,
    /// That mission's project: the one its copy was made from, when it works in a copy.
    project: Option<&'a dyn Fn(&str) -> Option<String>>,
    /// That mission's title and, once this agent's part in it is over, how it ended.
    /// Its log cannot tell: a stopped agent just goes quiet, like a stuck one.
    fate: Option<&'a dyn Fn(&str) -> Option<(String, Option<(State, String)>)>>,
}

impl Signals<'_> {
    fn from_control(v: &Value) -> Self {
        let list = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        let prompt = |p: &Value| Some((p.get("session")?.as_str()?.to_owned(), (p.get("tool")?.as_str()?.to_owned(), p.get("since")?.as_i64()?)));
        Signals {
            linked: v.get("linked").and_then(Value::as_bool) == Some(true),
            prompts: list("permissions").iter().filter_map(prompt).collect(),
            stops: list("stops").iter().filter_map(|s| s.as_str().map(str::to_owned)).collect(),
            missions: vec![],
            replies: vec![],
            mission: None,
            project: None,
            fate: None,
        }
    }

    /// STOP was pressed for this agent, or for the chat it works for. Missions run without
    /// hooks, so that button does nothing for them (/swarm/kill does) and nothing may say so.
    fn stopping(&self, t: &Track, mission: bool) -> bool {
        if mission {
            return false;
        }
        self.stops.contains(&t.id) || t.parent.as_ref().is_some_and(|p| self.stops.contains(p))
    }
}

// ---------- the engine ----------

#[derive(Default)]
struct Engine {
    tracks: HashMap<PathBuf, Track>,
    walked: Option<i64>,
    index: Index,
    /// Tool calls and texts.
    chatter: VecDeque<Event>,
    /// Everything else.
    news: VecDeque<Event>,
}

/// Titles and projects from Arqab's own index, refreshed now and then.
#[derive(Default)]
struct Index {
    at: Option<i64>,
    /// Agent id -> (title, project slug); None when the index doesn't know it.
    known: HashMap<String, Option<(String, Option<String>)>>,
    /// (folder, slug), longest folder first.
    projects: Vec<(String, String)>,
}

impl Index {
    fn refresh(&mut self, db: &Connection, ids: &[&String], now: i64) -> rusqlite::Result<()> {
        if self.at.map_or(true, |t| now - t >= FULL_WALK) {
            self.known.clear();
            self.projects = db
                .prepare_cached("SELECT path, slug FROM projects WHERE slug IS NOT NULL")?
                .query_map([], |r| Ok((norm_path(&r.get::<_, String>(0)?), r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            self.projects.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            self.at = Some(now);
        }
        let mut s = db.prepare_cached("SELECT s.title, p.slug FROM sessions s LEFT JOIN projects p ON p.path = s.project_path WHERE s.id = ?1")?;
        for id in ids {
            if !self.known.contains_key(*id) {
                self.known.insert((*id).clone(), s.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).ok());
            }
        }
        Ok(())
    }

    fn project(&self, id: &str, cwd: Option<&str>) -> Option<String> {
        if let Some(Some((_, Some(slug)))) = self.known.get(id) {
            return Some(slug.clone());
        }
        let cwd = norm_path(cwd?);
        self.projects.iter().find(|(p, _)| cwd.strip_prefix(p.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))).map(|(_, s)| s.clone())
    }
}

/// A file's modification time in nanoseconds, and its size.
type Stamp = (u128, u64);

fn stamp(m: &std::fs::Metadata) -> Option<Stamp> {
    Some((m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos(), m.len()))
}

fn secs(s: Stamp) -> i64 {
    (s.0 / 1_000_000_000) as i64
}

#[derive(Default)]
struct Found {
    logs: HashMap<PathBuf, Stamp>,
    metas: HashMap<PathBuf, Stamp>,
}

/// Lists logs. A sub-agent only writes while its chat is around, so between full walks
/// only the folders of chats already being followed are opened.
fn discover(root: &Path, full: bool, live_chats: &HashSet<PathBuf>) -> Found {
    let mut found = Found::default();
    for folder in dirs(root) {
        for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if full || live_chats.contains(&p) {
                    walk(&p.join("subagents"), 0, &mut found);
                }
            } else {
                found.add(p, &e);
            }
        }
    }
    found
}

fn dirs(p: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

fn walk(dir: &Path, depth: usize, found: &mut Found) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < 6 {
                walk(&p, depth + 1, found);
            }
        } else {
            found.add(p, &e);
        }
    }
}

impl Found {
    fn add(&mut self, p: PathBuf, e: &std::fs::DirEntry) {
        let into = match p.extension() {
            Some(x) if x == "jsonl" => &mut self.logs,
            Some(_) if p.to_string_lossy().ends_with(".meta.json") => &mut self.metas,
            _ => return,
        };
        if let Some(s) = e.metadata().ok().as_ref().and_then(stamp) {
            into.insert(p, s);
        }
    }
}

/// How many jobs are at work, and how many helpers are at work for them. A helper stands under the agent at the top
/// that sent it, so what the owner asked for is one job however many work on it.
fn at_work(agents: &[AgentView]) -> (usize, usize) {
    let boss: HashMap<&str, &str> = agents.iter().filter_map(|a| Some((a.base.id.as_str(), a.base.parent.as_deref()?))).collect();
    let (mut jobs, mut helpers) = (HashSet::new(), 0);
    for a in agents.iter().filter(|a| a.base.state == State::Working && a.base.age <= SILENT) {
        let mut top = a.base.id.as_str();
        for _ in 0..8 {
            let Some(b) = boss.get(top) else { break };
            top = b;
        }
        helpers += (top != a.base.id) as usize;
        jobs.insert(top);
    }
    (jobs.len(), helpers)
}

impl Engine {
    fn tick(&mut self, root: &Path, now: i64, signals: &Signals, db: Option<&Connection>) -> Snapshot {
        self.read(root, now);
        if let Some(db) = db {
            let ids: Vec<&String> = self.tracks.values().map(|t| &t.id).collect();
            if let Err(e) = self.index.refresh(db, &ids, now) {
                eprintln!("pulse: titles not refreshed: {e}");
            }
        }
        let agents = self.judge(now, signals);
        self.collect_events(&agents, now, signals);
        let needs_you = needs_you(&agents, signals);
        let replies = replies(&agents, signals);
        let (running, helpers) = at_work(&agents);
        let totals = Totals {
            // Who waits for the owner is not at work, and helpers count with whoever sent them.
            running,
            helpers,
            needs_you: needs_you.len() + replies.len(),
            stuck: agents.iter().filter(|a| a.base.state == State::Stuck).count(),
            slow: agents.iter().filter(|a| a.slow).count(),
            tokens_per_min: agents.iter().filter_map(|a| a.speed).sum(),
        };
        let mut events: Vec<Event> = self.news.iter().chain(&self.chatter).cloned().collect();
        events.sort_by(|a, b| b.at.cmp(&a.at));
        Snapshot { now, agents, totals, needs_you, replies, changes: vec![], work: vec![], answers: vec![], events }
    }

    /// Finds new logs and reads what was added to the known ones.
    fn read(&mut self, root: &Path, now: i64) {
        let full = self.walked.map_or(true, |t| now - t >= FULL_WALK);
        let live_chats: HashSet<PathBuf> = self.tracks.iter().filter(|(_, t)| !t.sub).map(|(p, _)| p.with_extension("")).collect();
        let mut found = discover(root, full, &live_chats);
        if full {
            self.walked = Some(now);
        }
        // Windows updates a folder's listing late while a program keeps the file open, so
        // files already being followed are asked directly.
        for p in self.tracks.keys() {
            match std::fs::metadata(p).ok().as_ref().and_then(stamp) {
                Some(s) => found.logs.insert(p.clone(), s),
                None => found.logs.remove(p),
            };
        }
        self.tracks.retain(|p, _| found.logs.get(p).is_some_and(|s| now - secs(*s) <= WINDOW_SECS));
        for (p, s) in found.logs {
            if now - secs(s) > WINDOW_SECS {
                continue;
            }
            if !self.tracks.contains_key(&p) {
                let Some(t) = Track::new(&p) else { continue };
                self.tracks.insert(p.clone(), t);
            }
            let Some(t) = self.tracks.get_mut(&p) else { continue };
            // The meta file first: it names the agent.
            let meta = found.metas.get(&p.with_extension("meta.json")).copied();
            if t.sub && meta.is_some() && meta != t.meta_stamp {
                t.read_meta(&p, meta);
            }
            if t.stamp != Some(s) {
                // Left as it was when the read fails, so the next tick tries again.
                if t.read_new(&p, now).is_ok() {
                    t.stamp = Some(s);
                }
            }
        }
    }

    fn judge(&self, now: i64, signals: &Signals) -> Vec<AgentView> {
        let modes: HashMap<&str, &str> = self.tracks.values().filter_map(|t| Some((t.id.as_str(), t.mode.as_deref()?))).collect();
        let mut out: Vec<(AgentView, &Track)> = Vec::with_capacity(self.tracks.len());
        for t in self.tracks.values() {
            let mode = t.mode.as_deref().or_else(|| modes.get(t.parent.as_deref()?).copied());
            let mission = signals.mission.and_then(|f| f(&t.id));
            // In these modes Claude Code never stops to ask, so a quiet tool is just long.
            // A mission has nobody to ask.
            let may_ask = !t.sub && mission.is_none() && !signals.linked && !matches!(mode, Some("auto" | "bypassPermissions" | "dontAsk"));
            let mut a = self.view(t, now, may_ask, mission, signals);
            if let Some((title, end)) = signals.fate.filter(|_| !t.sub).and_then(|f| f(&t.id)) {
                a.title = Some(title);
                a.title_from = None;
                if let Some((state, reason)) = end {
                    let kind = if state == State::Done { "message" } else { "wait" };
                    a.doing = Doing { image: a.doing.image.take(), ..Doing::new(kind, &sentence(&short(&reason, 160)), "", Some(a.base.updated)) };
                    a.base.state = state;
                    a.base.reason = reason;
                }
            }
            out.push((a, t));
        }
        // Who started whom. A nested sub-agent names its parent agent in its meta file.
        let boss = |t: &Track| t.boss.clone().or_else(|| t.parent.clone());
        let mut children: HashMap<String, (usize, usize)> = HashMap::new();
        for (a, t) in &out {
            if let Some(b) = boss(t) {
                let c = children.entry(b).or_default();
                c.0 += 1;
                c.1 += usize::from(a.base.state == State::Working);
            }
        }
        let speeds: Vec<(Option<String>, String, u64)> =
            out.iter().filter(|(a, _)| a.base.state == State::Working).filter_map(|(a, t)| Some((boss(t), a.base.id.clone(), a.speed?))).collect();
        for (a, t) in &mut out {
            let (all, busy) = children.get(&a.base.id).copied().unwrap_or_default();
            a.children = all;
            // A chat that ended its turn while agents work in the background picks up again
            // when they report, so it is not your turn yet.
            if busy > 0 && matches!(a.base.state, State::YourTurn | State::Idle) {
                a.base.state = State::Working;
                a.base.reason = format!("waiting for {busy} agent{}", if busy == 1 { "" } else { "s" });
                let whom = format!("for {busy} agent{} to finish", if busy == 1 { "" } else { "s" });
                a.doing = Doing { image: a.doing.image.take(), ..Doing::new("wait", "Waiting", &whom, a.doing.since) };
            }
            if t.sub && a.base.state == State::Working {
                let parent = boss(t);
                let siblings = speeds.iter().filter(|(b, id, _)| *b == parent && *id != a.base.id).map(|s| s.2).collect();
                a.slow_reason = slow(&Pace {
                    quiet: a.base.age,
                    tool: t.turn.pending.last().map(|p| p.1.as_str()),
                    life: a.started.map(|s| now - s),
                    speed: a.speed,
                    long_tool: t.long_tool.is_some_and(|at| now - at < SPEED_WINDOW),
                    siblings,
                });
                a.slow = a.slow_reason.is_some();
            }
        }
        let mut out: Vec<AgentView> = out.into_iter().map(|(a, _)| a).collect();
        out.sort_by(|a, b| b.base.updated.cmp(&a.base.updated).then_with(|| a.base.id.cmp(&b.base.id)));
        out
    }

    /// Where the owner put it, then what its mission is for, then the folder it works in, then whoever sent it.
    /// The mission comes before the folder: a copy lies in Arqab's own folder, which can lie in another project.
    fn project(&self, t: &Track, signals: &Signals) -> Option<String> {
        let of = |id: &str| self.index.project(id, None).or_else(|| signals.project.and_then(|f| f(id)));
        of(&t.id).or_else(|| self.index.project(&t.id, t.turn.cwd.as_deref())).or_else(|| of(t.parent.as_deref()?))
    }

    fn view(&self, t: &Track, now: i64, may_ask: bool, mission: Option<String>, signals: &Signals) -> AgentView {
        let changed = t.stamp.map_or(now, secs);
        // Claude Code also touches old logs for its own bookkeeping; once a turn is over
        // only the conversation counts.
        let updated = if t.turn.settled() { t.last_line.unwrap_or(changed) } else { changed };
        let age = (now - updated).max(0);
        let (mut state, mut reason) = t.turn.state(t.sub, age, may_ask);
        // Lines written after "finished" mean it was given more to do.
        let finished = t.finished.filter(|at| t.last_line.map_or(true, |l| l <= at + 2));
        // Finished in the middle of a turn: it was stopped. (`stoppedByUser` alone doesn't say
        // so: agents that had already handed in their result carry it too.) Its last lines may land a moment
        // after the flag, so wait a little before saying so.
        let cut_off = finished.is_some_and(|at| !t.turn.settled() && now - at >= 3);
        if cut_off {
            state = State::Done;
            reason = "stopped".into();
        } else if finished.is_some() && t.turn.settled() {
            state = State::Done;
            reason = "finished".into();
        } else if let Some((tool, _)) = signals.prompts.get(&t.id).filter(|(_, since)| t.last_line.map_or(true, |l| l <= since + 1)) {
            // A line written after the prompt appeared means it was answered in the terminal.
            state = State::Waiting;
            reason = format!("approval: {tool}");
        } else if state == State::Working && signals.stopping(t, mission.is_some()) {
            reason = "stopping".into();
        }
        let working = state == State::Working;
        let title = match t.sub {
            true => t.description.clone(),
            false => t.title.clone(),
        };
        // The index names a chat after its first prompt when it has no better name.
        let raw = |k: &String| t.first_prompt.as_ref().is_some_and(|p| k.chars().take(24).eq(p.chars().take(24)));
        let indexed = || self.index.known.get(&t.id).cloned().flatten().map(|k| short(&k.0, 120));
        let named = title.or_else(|| indexed().filter(|k| !raw(k)));
        let asked = if named.is_none() { t.prompt_title.clone() } else { None };
        let asks = match state {
            State::Waiting if reason == "question" => t.question(),
            State::YourTurn if !t.sub && mission.is_none() && age <= ASKED_FOR => t.last_ask().cloned(),
            _ => None,
        };
        // On one line a list after the question hides it. "…" tells the reader that the whole is in the chat.
        let open_end = |s: String| if state == State::YourTurn && asks.is_some() && !s.contains(MORE) && !s.ends_with('?') { format!("{s} {MORE}") } else { s };
        AgentView {
            title_from: asked.is_some().then_some("prompt"),
            title: named.or(asked).or_else(|| t.agent_type.clone()),
            project: self.project(t, signals),
            model: t.model.clone(),
            started: t.started,
            ended: (t.sub && state == State::Done).then_some(updated),
            last_tool: t.last_tool.clone(),
            last_target: t.last_target.clone(),
            last_text: t.last_text.clone().map(open_end),
            asks,
            doing: Doing { image: t.pictures.back().map(|p| picture_url(&t.id, p.at)), ..t.doing(state, &reason, updated) },
            tools: (!t.partial).then_some(t.tools),
            tokens_out: t.tokens_out.filter(|_| !t.partial),
            context_tokens: t.context_tokens,
            speed: if working { t.speed(now) } else { None },
            slow: false,
            slow_reason: None,
            mission,
            children: 0,
            blades: t.blades(now),
            base: live::Agent {
                id: t.id.clone(),
                parent: t.parent.clone(),
                kind: if t.sub { "subagent" } else { "chat" },
                agent_type: t.agent_type.clone(),
                description: t.description.clone(),
                cwd: t.turn.cwd.clone(),
                state,
                reason,
                age,
                updated,
                messages_tail: t.turn.lines,
            },
        }
    }

    /// Turns new log lines and changes of state into events.
    fn collect_events(&mut self, agents: &[AgentView], now: i64, signals: &Signals) {
        let by_id: HashMap<&str, &AgentView> = agents.iter().map(|a| (a.base.id.as_str(), a)).collect();
        for t in self.tracks.values_mut() {
            let Some(a) = by_id.get(t.id.as_str()) else { continue };
            let event = |at: i64, kind: &'static str, text: String| {
                let doing = match kind {
                    "needs_you" | "stuck" => Doing { since: Some(at), image: None, ..a.doing.clone() },
                    _ => Doing::new(if kind == "finished" { "message" } else { "run" }, &text, "", Some(at)),
                };
                Event { at, agent: t.id.clone(), project: a.project.clone(), title: a.title.clone(), kind, text, doing, call: None }
            };
            let stopping = signals.stopping(t, a.mission.is_some());
            let mut news = Vec::new();
            if t.state.is_none() {
                if let Some(at) = a.started {
                    news.push(event(at, "started", if t.sub { "Sub-agent started".into() } else { "Chat started".into() }));
                }
            }
            if stopping && !t.stopping {
                news.push(event(now, "stopped", "You pressed stop".into()));
            }
            if t.state != Some(a.base.state) {
                // On the first look the change happened when the log last moved, not now.
                let at = if t.state.is_none() { a.base.updated } else { now };
                match a.base.state {
                    State::Waiting => news.push(event(at, "needs_you", needs(a))),
                    State::Done if a.base.reason == "stopped" => news.push(event(a.base.updated, "stopped", stopped_why(t, stopping))),
                    State::Done => news.push(event(a.base.updated, "finished", "Finished".into())),
                    State::YourTurn => news.push(event(a.base.updated, "finished", "Finished its turn, your reply is next".into())),
                    State::Stuck => news.push(event(at, "stuck", sentence(&a.base.reason))),
                    State::Working | State::Idle => {}
                }
            }
            let lines: Vec<Event> = t.fresh.drain(..).map(|(at, kind, text, doing, call)| Event { at, agent: a.base.id.clone(), project: a.project.clone(), title: a.title.clone(), kind, text, doing, call }).collect();
            t.state = Some(a.base.state);
            t.stopping = stopping;
            self.news.extend(news.into_iter().filter(|e| now - e.at <= EVENTS_BACK));
            self.chatter.extend(lines);
            for (call, at) in t.developed.drain(..) {
                if let Some(e) = self.chatter.iter_mut().rev().find(|e| e.agent == t.id && e.call.as_ref() == Some(&call)) {
                    e.doing.image = Some(picture_url(&t.id, at));
                }
            }
        }
        trim(&mut self.news, MAX_NEWS);
        let room = MAX_EVENTS - self.news.len();
        trim(&mut self.chatter, room);
    }
}

/// Keeps the newest `max`, oldest first.
fn trim(q: &mut VecDeque<Event>, max: usize) {
    q.make_contiguous().sort_by_key(|e| e.at);
    q.drain(..q.len().saturating_sub(max));
}

fn needs(a: &AgentView) -> String {
    match (&a.last_target, a.base.reason.as_str()) {
        (Some(q), "question") => format!("Asks: {q}"),
        (_, "question") => "Has a question for you".into(),
        (_, r) => match r.strip_prefix("approval: ") {
            Some(tool) => format!("Needs your approval to run {tool}"),
            None => "Needs your answer".into(),
        },
    }
}

fn stopped_why(t: &Track, stopping: bool) -> String {
    if stopping || t.stopped_by_user || t.turn.interrupted() {
        "You stopped it before it finished".into()
    } else {
        "Stopped before it finished".into()
    }
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// ---------- slow ----------

struct Pace<'a> {
    /// Seconds since the last log line.
    quiet: i64,
    /// The tool it waits for, if any.
    tool: Option<&'a str>,
    life: Option<i64>,
    speed: Option<u64>,
    /// A tool that ran for a minute or more is pending or ended within the speed window:
    /// few tokens then say nothing about the agent.
    long_tool: bool,
    siblings: Vec<u64>,
}

/// Why a running sub-agent counts as slow, in words, or None.
fn slow(p: &Pace) -> Option<String> {
    match p.tool {
        Some(tool) if p.quiet >= 12 * 60 => return Some(format!("{tool} has been running for {} min without a new log line", p.quiet / 60)),
        None if p.quiet >= 5 * 60 => return Some(format!("No new log line for {} min", p.quiet / 60)),
        _ => {}
    }
    let waiting = p.long_tool || (p.tool.is_some() && p.quiet >= 60);
    let speed = p.speed?;
    // A median needs company: with a single sibling it is just the other one.
    if waiting || p.life? < 10 * 60 || p.siblings.len() < 2 {
        return None;
    }
    let mut s = p.siblings.clone();
    s.sort_unstable();
    let median = (s[(s.len() - 1) / 2] + s[s.len() / 2]) / 2;
    (speed * 4 < median).then(|| format!("Writes {speed} tokens a minute; the others beside it write about {median}"))
}

// ---------- one log ----------

/// One tool call. Its words are made when someone looks: a long log holds thousands of calls
/// and only the newest are ever shown.
struct Call {
    at: Option<i64>,
    name: String,
    input: Value,
    words: OnceLock<Act>,
}

impl Call {
    fn act(&self) -> &Act {
        self.words.get_or_init(|| doing::of(&self.name, &self.input))
    }
}

/// Where a picture stands in a log.
struct Picture {
    at: i64,
    from: u64,
    len: u64,
}

/// How far one log was read, and the running totals.
#[derive(Default)]
struct Track {
    id: String,
    /// The chat this sub-agent belongs to.
    parent: Option<String>,
    /// The sub-agent that started this one, when it was not the chat itself.
    boss: Option<String>,
    sub: bool,

    stamp: Option<Stamp>,
    /// Everything before this byte was read; it is always the start of a line.
    offset: u64,
    /// The bytes just before `offset`. If they changed, it is another file by the same name.
    mark: Vec<u8>,
    /// Some of the log was skipped, so totals are unknown.
    partial: bool,

    meta_stamp: Option<Stamp>,
    agent_type: Option<String>,
    description: Option<String>,
    /// When the meta file said it finished.
    finished: Option<i64>,
    stopped_by_user: bool,

    turn: Turn,
    mode: Option<String>,
    title: Option<String>,
    first_prompt: Option<String>,
    /// A short name made from it.
    prompt_title: Option<String>,
    model: Option<String>,
    started: Option<i64>,
    /// Time of the last conversation line.
    last_line: Option<i64>,
    last_tool: Option<String>,
    last_target: Option<String>,
    last_text: Option<String>,
    tools: u64,
    tokens_out: Option<u64>,
    context_tokens: Option<u64>,
    /// Message id -> output tokens already counted: its usage is repeated on every line.
    counted: HashMap<String, u64>,
    /// (time, output tokens) within the speed window.
    recent: VecDeque<(i64, u64)>,
    /// (minute, conversation lines)
    minutes: VecDeque<(i64, u32)>,
    /// Tool call id -> when it was made and what it does, until its result is there.
    calls: HashMap<String, Arc<Call>>,
    last_call: Option<Arc<Call>>,
    /// Its last words, whole, and the question they end with once somebody wanted to know.
    last_whole: String,
    last_ask: OnceLock<Option<Asked>>,
    /// The newest pictures it took or read, oldest first.
    pictures: VecDeque<Picture>,
    /// Calls whose picture has just come in, and when.
    developed: Vec<(String, i64)>,
    /// When a tool that took a minute or more last ended.
    long_tool: Option<i64>,

    /// Events not handed out yet: (time, kind, text, what it does, tool call).
    fresh: Vec<(i64, &'static str, String, Doing, Option<String>)>,
    /// What the last tick said, to notice changes.
    state: Option<State>,
    stopping: bool,
}

impl Track {
    fn new(path: &Path) -> Option<Track> {
        let (id, parent, kind) = live::identify(path)?;
        Some(Track { id, parent, sub: kind == "subagent", ..Track::default() })
    }

    fn read_meta(&mut self, log: &Path, stamp: Option<Stamp>) {
        let Some(v) = std::fs::read(log.with_extension("meta.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
        let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
        let yes = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
        self.agent_type = s("agentType").map(str::to_owned);
        self.description = s("description").map(|d| short(d, 120));
        self.boss = s("parentAgentId").zip(self.parent.as_deref()).map(|(a, chat)| format!("{chat}/agent-{}", a.strip_prefix("agent-").unwrap_or(a)));
        if self.model.is_none() {
            self.model = s("model").map(str::to_owned);
        }
        self.finished = yes("finished").then(|| stamp.map(secs)).flatten();
        self.stopped_by_user = yes("stoppedByUser");
        self.meta_stamp = stamp;
    }

    /// Starts over, for a log that was cut short or replaced.
    fn reset(&mut self) {
        let old = std::mem::take(self);
        *self = Track {
            id: old.id,
            parent: old.parent,
            boss: old.boss,
            sub: old.sub,
            meta_stamp: old.meta_stamp,
            agent_type: old.agent_type,
            description: old.description,
            finished: old.finished,
            stopped_by_user: old.stopped_by_user,
            state: old.state,
            stopping: old.stopping,
            ..Track::default()
        };
    }

    /// Reads what was added since the last time, up to the last complete line.
    fn read_new(&mut self, path: &Path, now: i64) -> std::io::Result<()> {
        let mut f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        let mut events_after = now - EVENTS_BACK;
        if self.offset > 0 && (len < self.offset || !self.same_file(&mut f)?) {
            // What it already told us must not show up twice.
            events_after = events_after.max(self.last_line.unwrap_or(0));
            self.reset();
        }
        let mut from = self.offset;
        let skip = len - from > WHOLE_MAX;
        if skip {
            if from == 0 {
                self.read_head(&mut f)?;
            }
            from = len - TAIL;
            self.partial = true;
        }
        f.seek(SeekFrom::Start(from))?;
        let mut buf = Vec::with_capacity((len - from) as usize);
        f.take(len - from).read_to_end(&mut buf)?;
        // The last line may still be being written: it is read next time.
        let Some(end) = buf.iter().rposition(|b| *b == b'\n').map(|i| i + 1) else { return Ok(()) };
        // After a jump the first line is cut in half.
        let start = if skip { buf.iter().position(|b| *b == b'\n').map_or(end, |i| i + 1) } else { 0 };
        let mut at = from + start as u64;
        for line in buf[start..end].split(|b| *b == b'\n') {
            self.line(line, events_after, at);
            at += line.len() as u64 + 1;
        }
        self.offset = from + end as u64;
        self.mark = buf[end.saturating_sub(64)..end].to_vec();
        Ok(())
    }

    fn same_file(&self, f: &mut std::fs::File) -> std::io::Result<bool> {
        let mut b = vec![0; self.mark.len()];
        f.seek(SeekFrom::Start(self.offset - b.len() as u64))?;
        f.read_exact(&mut b)?;
        Ok(b == self.mark)
    }

    /// When a big log began and what it was asked, from its first lines.
    fn read_head(&mut self, f: &mut std::fs::File) -> std::io::Result<()> {
        let mut buf = Vec::new();
        f.seek(SeekFrom::Start(0))?;
        f.take(TAIL).read_to_end(&mut buf)?;
        let mut head = Track { sub: self.sub, ..Track::default() };
        for line in buf.split(|b| *b == b'\n') {
            head.line(line, i64::MAX, 0);
        }
        self.started = head.started;
        self.first_prompt = head.first_prompt;
        self.prompt_title = head.prompt_title;
        self.title = head.title;
        Ok(())
    }

    fn line(&mut self, line: &[u8], events_after: i64, from: u64) {
        // Most of a log's bytes are bookkeeping; only these kinds are worth parsing.
        const KINDS: [&str; 5] = ["\"type\":\"user\"", "\"type\":\"assistant\"", "\"type\":\"custom-title\"", "\"type\":\"ai-title\"", "\"type\":\"permission-mode\""];
        // Bookkeeping lines name their kind first, so most are dropped without a search.
        if line.starts_with(b"{\"type\":\"") && !KINDS.iter().any(|k| line[1..].starts_with(k.as_bytes())) {
            return;
        }
        let Ok(text) = std::str::from_utf8(line) else { return };
        if !KINDS.iter().any(|k| text.contains(k)) {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        if let Some(m) = v.get("permissionMode").and_then(Value::as_str) {
            self.mode = Some(m.to_owned());
        }
        match v.get("type").and_then(Value::as_str) {
            // A title you typed wins over one Claude Code made up.
            Some("custom-title") => self.title = v.get("customTitle").and_then(Value::as_str).map(|t| short(t, 120)).or(self.title.take()),
            Some("ai-title") if self.title.is_none() => self.title = v.get("aiTitle").and_then(Value::as_str).map(|t| short(t, 120)),
            _ => {}
        }
        if !self.turn.feed(&v, self.sub) {
            return;
        }
        let at = json_time(v.get("timestamp"));
        if let Some(at) = at {
            self.started = self.started.or(Some(at));
            self.last_line = self.last_line.max(Some(at));
            count_minute(&mut self.minutes, at / 60);
        }
        if v.get("type").and_then(Value::as_str) == Some("assistant") {
            self.assistant(&v, at, events_after);
        } else {
            self.user(&v, at);
            let len = line.len() as u64;
            if let Some(at) = at.filter(|_| len <= PICTURE_MAX) {
                let before = self.developed.len();
                self.developed.extend(pictures_in(&v).map(|(call, _)| (call.to_owned(), at)));
                if self.developed.len() > before {
                    self.pictures.push_back(Picture { at, from, len });
                    if self.pictures.len() > PICTURES {
                        self.pictures.pop_front();
                    }
                }
            }
        }
    }

    /// The newest call without a result; a question matters more than what was called with it.
    fn open(&self) -> Option<&Arc<Call>> {
        let p = &self.turn.pending;
        p.iter().rev().filter(|(_, n)| live::is_question(n)).chain(p.iter().rev()).find_map(|(id, _)| self.calls.get(id))
    }

    /// What the open question asks, all of it.
    fn question(&self) -> Option<Asked> {
        ask::in_call(&self.open()?.input).map(|a| a.tidy(hide))
    }

    /// The question its last words end with.
    fn last_ask(&self) -> Option<&Asked> {
        self.last_ask.get_or_init(|| ask::at_end(&self.last_whole).map(|a| a.tidy(hide))).as_ref()
    }

    /// What it does right now, in plain words. The state was decided already.
    fn doing(&self, state: State, reason: &str, updated: i64) -> Doing {
        let open = || self.open();
        let after = |verb: &str, word: &str| self.last_call.as_ref().map(|c| c.act()).filter(|a| !a.vague).map_or(verb.to_owned(), |a| format!("{verb} {word} {}", a.going()));
        let plain = |kind, text: &str| Doing::new(kind, text, "", Some(updated));
        match state {
            State::Waiting if reason == "question" => {
                let asked = open().map(|c| c.act().order()).unwrap_or_default();
                Doing::new("wait", "Waiting", &asked.strip_prefix("ask you: ").map_or("for your answer".into(), |q| format!("for your answer: {q}")), Some(updated))
            }
            State::Waiting => {
                let what = open().map_or_else(|| format!("use {}", reason.strip_prefix("approval: ").unwrap_or("a tool")), |c| c.act().order());
                Doing::new("wait", "Waiting", &format!("for your yes to {what}"), Some(updated))
            }
            State::Working if reason == "stopping" => plain("wait", "Stopping, as you asked"),
            State::Working => match open() {
                Some(c) => c.act().doing(c.at),
                None if reason == "starting" => plain("think", "Starting"),
                None if reason == "writing" => plain("message", "Writing its answer"),
                None => plain("think", &after("Thinking", "after")),
            },
            State::YourTurn => Doing::new("wait", "Waiting", "for your reply", Some(updated)),
            State::Done if reason == "stopped" => plain("wait", "Stopped before it finished"),
            State::Done => plain("message", "Finished its work"),
            State::Stuck if reason.contains("API error") => plain("wait", "Stopped by an error from Claude"),
            State::Stuck => plain("wait", &after("Went quiet", if self.turn.pending.is_empty() { "after" } else { "while" })),
            State::Idle => plain("wait", "Not working right now"),
        }
    }

    fn user(&mut self, v: &Value, at: Option<i64>) {
        let content = v.pointer("/message/content");
        for id in content.and_then(Value::as_array).into_iter().flatten().filter_map(|c| c.get("tool_use_id")?.as_str()) {
            if let (Some(from), Some(at)) = (self.calls.remove(id).and_then(|c| c.at), at) {
                if at - from >= 60 {
                    self.long_tool = Some(at);
                }
            }
        }
        if self.first_prompt.is_none() {
            let text = content.and_then(Value::as_str).or_else(|| content?.as_array()?.iter().find_map(|c| c.get("text")?.as_str()));
            // Lines that begin with a tag were put there by Claude Code, not by you.
            let text = text.filter(|t| !t.trim_start().starts_with('<') && !t.trim().is_empty());
            self.first_prompt = text.map(|t| short(&title_from(t, 400), 120));
            self.prompt_title = text.and_then(doing::title);
        }
    }

    fn assistant(&mut self, v: &Value, at: Option<i64>, events_after: i64) {
        let Some(m) = v.get("message") else { return };
        let news = at.filter(|t| *t > events_after);
        // "<synthetic>" lines are written by Claude Code itself, for errors and the like.
        if let Some(name) = m.get("model").and_then(Value::as_str).filter(|n| !n.starts_with('<')) {
            self.model = Some(name.to_owned());
            self.usage(m, at);
        }
        for c in m.get("content").and_then(Value::as_array).into_iter().flatten() {
            let s = |k: &str| c.get(k).and_then(Value::as_str);
            match s("type") {
                Some("text") => {
                    let Some(text) = s("text").map(|t| short(t, 240)).filter(|t| !t.is_empty()) else { continue };
                    if let Some(at) = news {
                        let doing = Doing::new("message", "Saying", &format!("\u{201c}{}\u{201d}", doing::said(&text)), Some(at));
                        self.fresh.push((at, "text", cut(&text, 160), doing, None));
                    }
                    self.last_text = Some(text);
                    self.last_whole = s("text").unwrap_or("").to_owned();
                    self.last_ask = OnceLock::new();
                }
                Some("tool_use") => {
                    let name = s("name").unwrap_or("tool");
                    let target = c.get("input").and_then(|i| target(name, i));
                    let call = Arc::new(Call { at, name: name.to_owned(), input: c.get("input").cloned().unwrap_or_default(), words: OnceLock::new() });
                    self.tools += 1;
                    if let Some(at) = news {
                        // mcp__server__tool: the last part says enough.
                        let plain = name.rsplit("__").next().unwrap_or(name);
                        self.fresh.push((at, "tool", target.as_ref().map_or(plain.to_owned(), |t| format!("{plain} {t}")), call.act().doing(Some(at)), s("id").map(str::to_owned)));
                    }
                    if let Some(id) = s("id") {
                        self.calls.insert(id.to_owned(), call.clone());
                    }
                    self.last_call = Some(call);
                    self.last_tool = Some(name.to_owned());
                    self.last_target = target;
                }
                _ => {}
            }
        }
    }

    fn usage(&mut self, m: &Value, at: Option<i64>) {
        let n = |k: &str| m.pointer(&format!("/usage/{k}")).and_then(Value::as_u64);
        if let Some(input) = n("input_tokens") {
            self.context_tokens = Some(input + n("cache_read_input_tokens").unwrap_or(0) + n("cache_creation_input_tokens").unwrap_or(0));
        }
        let Some(out) = n("output_tokens") else { return };
        // Older versions wrote a growing number on each line of a message, so add only the rise.
        let new = match m.get("id").and_then(Value::as_str) {
            Some(id) => {
                let seen = self.counted.entry(id.to_owned()).or_default();
                let new = out.saturating_sub(*seen);
                *seen += new;
                new
            }
            None => out,
        };
        self.tokens_out = Some(self.tokens_out.unwrap_or(0) + new);
        if let Some(at) = at.filter(|_| new > 0) {
            self.recent.push_back((at, new));
            while self.recent.front().is_some_and(|(t, _)| at - t > SPEED_WINDOW) {
                self.recent.pop_front();
            }
        }
    }

    /// Output tokens a minute over the last five, or over its life when that is shorter.
    fn speed(&self, now: i64) -> Option<u64> {
        self.tokens_out?;
        let sum: u64 = self.recent.iter().filter(|(t, _)| now - t <= SPEED_WINDOW).map(|r| r.1).sum();
        let span = self.started.map_or(SPEED_WINDOW, |s| now - s).clamp(60, SPEED_WINDOW) as u64;
        Some(sum * 60 / span)
    }

    fn blades(&self, now: i64) -> Vec<u32> {
        let first = now / 60 - BLADES + 1;
        let mut out = vec![0; BLADES as usize];
        for (m, n) in &self.minutes {
            if let Some(b) = usize::try_from(m - first).ok().and_then(|i| out.get_mut(i)) {
                *b += n;
            }
        }
        out
    }
}

fn count_minute(minutes: &mut VecDeque<(i64, u32)>, minute: i64) {
    match minutes.back_mut() {
        Some((m, n)) if *m == minute => *n += 1,
        _ => minutes.push_back((minute, 1)),
    }
    while minutes.front().is_some_and(|(m, _)| minute - m >= BLADES) {
        minutes.pop_front();
    }
}

/// What a tool call is about: a file name, a command, a pattern, a site, a question.
fn target(tool: &str, input: &Value) -> Option<String> {
    let s = |k: &str| input.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    if let Some(q) = input.pointer("/questions/0/question").and_then(Value::as_str) {
        return Some(short(q, 80));
    }
    if let Some(p) = s("file_path").or_else(|| s("notebook_path")) {
        return Some(short(p.rsplit(['/', '\\']).next().unwrap_or(p), 80));
    }
    if let Some(u) = s("url") {
        // Without the query, which may carry a key.
        return Some(short(u.split(['?', '#']).next().unwrap_or(u), 80));
    }
    if let Some(c) = s("command") {
        return Some(short(after_cd(c), 80));
    }
    let first = ["pattern", "query", "description", "skill", "path"].iter().find_map(|k| s(k));
    first.or_else(|| (tool == "SendMessage").then(|| s("to")).flatten()).map(|t| short(t, 80))
}

/// Nearly every command starts with `cd <folder>;`: what comes after says what it does.
fn after_cd(c: &str) -> &str {
    let c = c.trim_start();
    if !c.starts_with("cd ") && !c.starts_with("Set-Location ") {
        return c;
    }
    let rest = c.find([';', '\n', '&']).map_or("", |i| c[i..].trim_start_matches(|x: char| x.is_whitespace() || matches!(x, ';' | '&')));
    if rest.is_empty() { c } else { rest }
}

// ---------- what may be shown ----------

/// The same word `memory::mask_secrets` uses.
const MASK: &str = "[hidden]";

/// One line of at most `max` characters, with secrets masked before anything is cut off.
fn short(s: &str, max: usize) -> String {
    let head: String = s.chars().take(8000).collect();
    let one_line = head.split_whitespace().collect::<Vec<_>>().join(" ");
    cut(&hide(&one_line), max)
}

/// The brain's masking, then the forms that show up in commands (curl -u, cookies, flags).
fn hide(s: &str) -> String {
    mask(&crate::memory::mask_secrets(s))
}

fn cut(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some(_) => s.chars().take(max.saturating_sub(1)).chain(['…']).collect(),
        None => s.to_owned(),
    }
}

/// Hides anything that looks like a key, token, password or bearer value. When in doubt it
/// hides: a masked harmless word costs nothing, a password on a shared screen does.
fn mask(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        if c[i..].starts_with(&[':', '/', '/']) {
            out.push_str("://");
            i += 3;
            // https://user:password@host
            let end = c[i..].iter().position(|x| x.is_whitespace() || matches!(x, '/' | '"' | '\'' | '?')).map_or(c.len(), |n| i + n);
            if let Some(at) = c[i..end].iter().rposition(|x| *x == '@') {
                out.push_str(MASK);
                i += at;
            }
            continue;
        }
        if !word_char(c[i]) {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let end = c[i..].iter().position(|x| !word_char(*x)).map_or(c.len(), |n| i + n);
        let word: String = c[i..end].iter().collect();
        let w = word.to_ascii_lowercase();
        if word.contains("-----BEGIN") && lower.contains("private key") {
            out.push_str(MASK);
            return out;
        }
        if looks_secret(&word) {
            out.push_str(MASK);
            // The rest of a JWT or a base64 value.
            i = c[end..].iter().position(|x| !(word_char(*x) || matches!(x, '.' | '~' | '+' | '/' | '='))).map_or(c.len(), |n| end + n);
            continue;
        }
        let glued = (lower.contains("mysql") || lower.contains("mariadb")) && w.len() > 2 && word.starts_with("-p") && !w.starts_with("-port");
        if glued {
            out.push_str("-p");
            out.push_str(MASK);
            i = value_end(&c, end);
            continue;
        }
        out.push_str(&word);
        i = end;
        if let Some(from) = secret_after(&c, end, &w, &lower) {
            out.extend(&c[end..from]);
            // A cookie header is one long list of secrets.
            let stop = if w.ends_with("cookie") { c[from..].iter().position(|x| matches!(x, '"' | '\'')).map_or(c.len(), |n| from + n) } else { value_end(&c, from) };
            if stop > from {
                out.push_str(MASK);
            }
            i = stop;
        }
    }
    out
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// Where the secret begins that `word` (ending at `i`) announces, if it announces one.
fn secret_after(c: &[char], i: usize, word: &str, lower: &str) -> Option<usize> {
    let spaces = |mut i: usize| {
        while c.get(i) == Some(&' ') {
            i += 1;
        }
        i
    };
    let next = spaces(i);
    let value = || c[next..value_end(c, next)].iter().collect::<String>();
    match word {
        "bearer" => return (next > i && value().chars().count() >= 6).then_some(next),
        "basic" => return (next > i && value().chars().count() >= 12).then_some(next),
        // curl -u name:password
        "-u" | "--user" => return (next > i && value().contains(':')).then_some(next),
        "-p" if lower.contains("sshpass") => return Some(next),
        _ => {}
    }
    if !names_secret(word) {
        return None;
    }
    // key=value, key: value, "key": "value", and the same inside an escaped string.
    let mut j = i;
    while c.get(j).is_some_and(|x| matches!(x, '"' | '\'' | '\\' | ']')) {
        j += 1;
    }
    j = spaces(j);
    let mut from = if matches!(c.get(j), Some(':' | '=')) && !c[j..].starts_with(&[':', '/', '/']) {
        spaces(j + 1)
    } else if word.starts_with("--") && next > i {
        next
    } else if value() == "is" {
        // "the password is hunter2", but not "the token is missing".
        let from = spaces(next + 2);
        let said: String = c[from..value_end(c, from)].iter().collect();
        return said.chars().any(|x| !x.is_alphabetic() && !matches!(x, '.' | '"' | '\'')).then_some(from);
    } else {
        return None;
    };
    // Authorization: Bearer <value>
    for scheme in ["bearer ", "basic ", "token "] {
        let head: String = c[from..].iter().take(scheme.len()).collect();
        if head.eq_ignore_ascii_case(scheme) {
            from = spaces(from + scheme.len());
        }
    }
    let said: String = c[from..value_end(c, from)].iter().collect();
    // "tokens: 4096" is a count.
    let count = word.contains("tokens") && said.len() <= 8 && said.chars().all(|x| x.is_ascii_digit() || x == '.');
    (!count).then_some(from)
}

/// The end of a value: the closing quote, or where the word stops.
fn value_end(c: &[char], from: usize) -> usize {
    let mut i = from;
    let escaped = c.get(i) == Some(&'\\');
    if escaped {
        i += 1;
    }
    if let Some(q) = c.get(i).copied().filter(|q| matches!(q, '"' | '\'' | '`')) {
        return c[i + 1..].iter().position(|x| *x == q).map_or(c.len(), |n| i + n + 2);
    }
    c[from..].iter().position(|x| x.is_whitespace() || matches!(x, '"' | '\'' | '`' | '&' | ',' | ';' | '}' | '|' | '<' | '>')).map_or(c.len(), |n| from + n)
}

fn names_secret(word: &str) -> bool {
    let w: String = word.chars().filter(|x| !matches!(x, '-' | '_')).collect();
    const PARTS: [&str; 11] = ["password", "passwd", "passphrase", "passcode", "secret", "token", "apikey", "credential", "authorization", "cookie", "privatekey"];
    PARTS.iter().any(|p| w.contains(p)) || matches!(w.as_str(), "pwd" | "pass" | "auth" | "pin" | "sig" | "signature") || w.ends_with("key") || word.ends_with("_pass") || word.ends_with("-pass") || word.ends_with("_pwd")
}

/// A word that is a secret by its own shape, whatever stands before it.
fn looks_secret(word: &str) -> bool {
    const PREFIXES: [&str; 25] = [
        "sk-", "sk_live", "sk_test", "rk_live", "rk_test", "pk_live", "whsec_", "ghp_", "gho_", "ghs_", "ghu_", "ghr_", "github_pat_", "glpat-", "xox", "AKIA", "ASIA", "AIza", "ya29", "eyJ", "hf_", "npm_", "dop_v1_", "sbp_", "tvly-",
    ];
    let bare = word.trim_start_matches('-');
    if bare.len() >= 12 && PREFIXES.iter().any(|p| bare.starts_with(p)) {
        return true;
    }
    if bare.len() < 20 || !bare.is_ascii() || is_uuid(bare) {
        return false;
    }
    let solid: Vec<u8> = bare.bytes().filter(u8::is_ascii_alphanumeric).collect();
    if solid.len() >= 32 && solid.iter().all(u8::is_ascii_hexdigit) {
        return true;
    }
    // Random text flips between letters and digits; names and dates hardly do.
    let flips = |b: &[u8]| b.windows(2).filter(|p| p[0].is_ascii_digit() != p[1].is_ascii_digit()).count();
    // Short hex words are commit and agent ids.
    let id = |part: &str| part.len() < 20 && part.bytes().all(|b| b.is_ascii_hexdigit());
    if bare.split(['-', '_']).all(|part| id(part) || part.bytes().all(|b| b.is_ascii_alphabetic())) {
        return false;
    }
    bare.split(['-', '_']).any(|part| part.len() >= 16 && !id(part) && flips(part.as_bytes()) >= 4) || (solid.len() >= 24 && flips(&solid) >= 6 && solid.iter().any(u8::is_ascii_uppercase) && solid.iter().any(u8::is_ascii_lowercase))
}

fn is_uuid(w: &str) -> bool {
    w.len() == 36 && w.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && w.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    const T0: i64 = 1_796_558_400; // 2026-12-06T12:00:00Z

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arqab-pulse-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("p/chat1/subagents/workflows/wf_1")).unwrap();
        d
    }
    /// Appends lines and sets the file's time to `at`.
    fn put(p: &Path, text: &str, at: i64) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
        f.write_all(text.as_bytes()).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_secs(at as u64)).unwrap();
    }
    fn say(at: i64, id: &str, out: u64, content: Value, stop: &str) -> String {
        let m = json!({"model": "claude-x", "id": id, "stop_reason": stop, "content": content, "usage": {"input_tokens": 5, "cache_read_input_tokens": 100, "output_tokens": out}});
        format!("{}\n", json!({"type": "assistant", "timestamp": at * 1000, "cwd": "C:\\code\\app", "message": m}))
    }
    fn tool(at: i64, id: &str, call: &str, cmd: &str) -> String {
        say(at, id, 10, json!([{"type": "tool_use", "id": call, "name": "Bash", "input": {"command": cmd}}]), "tool_use")
    }
    fn result(at: i64, call: &str) -> String {
        format!("{}\n", json!({"type": "user", "timestamp": at * 1000, "message": {"content": [{"type": "tool_result", "tool_use_id": call}]}}))
    }
    fn prompt(at: i64, text: &str) -> String {
        format!("{}\n", json!({"type": "user", "timestamp": at * 1000, "permissionMode": "auto", "message": {"content": text}}))
    }
    fn tick(e: &mut Engine, d: &Path, now: i64) -> Snapshot {
        e.tick(d, now, &Signals::default(), None)
    }
    fn one<'a>(s: &'a Snapshot, id: &str) -> &'a AgentView {
        s.agents.iter().find(|a| a.base.id == id).unwrap()
    }

    #[test]
    fn who_works_in_a_copy_belongs_to_the_project_the_copy_was_made_from() {
        let d = root("copy");
        let mut e = Engine::default();
        std::fs::create_dir_all(d.join("p/builder/subagents")).unwrap();
        // Arqab's own folder lies inside another project here, so the folder alone would name the wrong one.
        e.index.projects = vec![("c:/code/arqab".into(), "arqab".into()), ("c:/code/bakery".into(), "bakery".into())];
        let at = |dir: &str, text: &str| format!("{}{}", prompt(T0, text), say(T0 + 1, "m1", 1, json!([{"type": "text", "text": "On it."}]), "tool_use")).replace(r"C:\\code\\app", dir);
        put(&d.join("p/builder.jsonl"), &at(r"C:\\code\\arqab\\library\\worktrees\\ab12", "Put the hours on the page"), T0 + 1);
        put(&d.join("p/builder/subagents/agent-h1.jsonl"), &at(r"C:\\code\\arqab\\library\\worktrees\\ab12", "Look for the footer"), T0 + 1);
        put(&d.join("p/mine.jsonl"), &at(r"C:\\code\\arqab\\src", "Fix the pulse"), T0 + 1);
        let project = |id: &str| id.starts_with("claude:builder").then(|| "bakery".to_owned());
        let sig = Signals { project: Some(&project), ..Signals::default() };
        let s = e.tick(&d, T0 + 2, &sig, None);
        assert_eq!(s.agents.len(), 3);
        for a in &s.agents {
            assert_eq!(a.project.as_deref(), Some(if a.base.id == "claude:mine" { "arqab" } else { "bakery" }), "{}", a.base.id);
        }
        assert!(s.events.iter().filter(|x| x.agent.starts_with("claude:builder")).all(|x| x.project.as_deref() == Some("bakery")));
        // Where the owner put the chat by hand comes first.
        e.index.known.insert("claude:builder".into(), Some(("Hours".into(), Some("ploverbell".into()))));
        assert_eq!(one(&e.tick(&d, T0 + 3, &sig, None), "claude:builder").project.as_deref(), Some("ploverbell"));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_question_comes_whole_and_a_finished_one_counts() {
        let d = root("asks");
        let f = d.join("p/chat1.jsonl");
        let mut e = Engine::default();
        let long = format!("The word is password: Zebra77longpass. {}Blue or red?", "All of this matters. ".repeat(20));
        let ask = say(T0 + 1, "m1", 1, json!([{"type": "tool_use", "id": "t1", "name": "AskUserQuestion", "input": {"questions": [{"question": long, "options": [{"label": "Blue"}, {"label": "Red"}]}]}}]), "tool_use");
        put(&f, &format!("{}{ask}", prompt(T0, "Paint it")), T0 + 1);
        let s = tick(&mut e, &d, T0 + 60);
        let n = &s.needs_you[0];
        assert!(n.reason.chars().count() > 400 && n.reason.ends_with("Blue or red?") && !n.reason.contains("Zebra77"), "{}", n.reason);
        assert_eq!((n.kind, &n.choices[..]), ("question", &["Blue".to_owned(), "Red".to_owned()][..]));
        // It goes on, and ends its turn with a question and a list.
        let end = say(T0 + 70, "m2", 1, json!([{"type": "text", "text": "Painted.\n\nWhich door is next?\n- The front\n- The back"}]), "end_turn");
        put(&f, &format!("{}{end}", result(T0 + 65, "t1")), T0 + 70);
        let mut sig = Signals::default();
        sig.replies.push(Need { id: "m9".into(), kind: "reply", title: "Offer".into(), project: None, reason: "Send it?".into(), choices: vec![], can: "x", mission: true, since: T0 });
        let s = e.tick(&d, T0 + 80, &sig, None);
        assert_eq!((s.needs_you.len(), s.totals.needs_you), (0, 2));
        assert_eq!(s.replies.iter().map(|n| (n.kind, n.reason.as_str(), n.choices.len(), n.mission)).collect::<Vec<_>>(), [("reply", "Send it?", 0, true), ("reply", "Which door is next?", 2, false)]);
        assert!(one(&s, "claude:chat1").last_text.as_deref().unwrap().ends_with("The back …"));
        assert!(tick(&mut e, &d, T0 + 71 + ASKED_FOR).replies.is_empty(), "nobody is in that chat any more");
        // Nothing asked, nothing waits.
        put(&f, &format!("{}{}", prompt(T0 + 90, "The back"), say(T0 + 95, "m3", 1, json!([{"type": "text", "text": "Done."}]), "end_turn")), T0 + 95);
        assert_eq!(tick(&mut e, &d, T0 + 99).totals.needs_you, 0);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn reads_only_what_is_new_and_counts_a_message_once() {
        let d = root("inc");
        let f = d.join("p/chat1.jsonl");
        put(&f, &prompt(T0, "Fix the login page"), T0);
        // One message in three lines, its usage repeated (and once still growing).
        put(&f, &say(T0 + 1, "m1", 3, json!([{"type": "thinking"}]), "tool_use"), T0 + 1);
        put(&f, &say(T0 + 2, "m1", 50, json!([{"type": "text", "text": "On it"}]), "tool_use"), T0 + 2);
        put(&f, &tool(T0 + 3, "m1", "t1", "cargo test"), T0 + 3);
        let mut e = Engine::default();
        let s = tick(&mut e, &d, T0 + 4);
        let a = one(&s, "claude:chat1");
        assert_eq!((a.tokens_out, a.tools, a.context_tokens), (Some(50), Some(1), Some(105)));
        assert_eq!((a.title.as_deref(), a.title_from), (Some("Fix the login page"), Some("prompt")));
        assert_eq!((a.last_tool.as_deref(), a.last_target.as_deref(), a.last_text.as_deref()), (Some("Bash"), Some("cargo test"), Some("On it")));
        assert_eq!(a.speed, Some(50));
        assert_eq!(a.blades[29], 4);

        // Half a line: not counted until the rest arrives, and not lost either.
        let next = format!("{}{}", result(T0 + 5, "t1"), say(T0 + 6, "m2", 7, json!([{"type": "text", "text": "Done"}]), "end_turn"));
        let (left, right) = next.split_at(next.len() - 30);
        put(&f, left, T0 + 6);
        let s = tick(&mut e, &d, T0 + 6);
        assert_eq!(one(&s, "claude:chat1").tokens_out, Some(50));
        assert_eq!(one(&s, "claude:chat1").base.reason, "thinking");
        put(&f, right, T0 + 7);
        let before = e.tracks[&f].offset;
        let s = tick(&mut e, &d, T0 + 7);
        assert_eq!(one(&s, "claude:chat1").tokens_out, Some(57));
        assert_eq!(one(&s, "claude:chat1").base.state, State::YourTurn);
        assert!(e.tracks[&f].offset > before);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_replaced_log_starts_over() {
        let d = root("swap");
        let f = d.join("p/chat1.jsonl");
        put(&f, &say(T0, "m1", 50, json!([{"type": "text", "text": "a"}]), "end_turn"), T0);
        let mut e = Engine::default();
        assert_eq!(one(&tick(&mut e, &d, T0 + 1), "claude:chat1").tokens_out, Some(50));
        // Longer than before, but other text.
        std::fs::remove_file(&f).unwrap();
        put(&f, &say(T0 + 2, "m8", 4, json!([{"type": "text", "text": "a much longer text than before"}]), "end_turn"), T0 + 2);
        assert_eq!(one(&tick(&mut e, &d, T0 + 2), "claude:chat1").tokens_out, Some(4));
        // Shorter.
        std::fs::remove_file(&f).unwrap();
        put(&f, &say(T0 + 3, "m9", 6, json!([]), "end_turn"), T0 + 3);
        assert_eq!(one(&tick(&mut e, &d, T0 + 3), "claude:chat1").tokens_out, Some(6));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_huge_log_has_no_totals() {
        let d = root("huge");
        let f = d.join("p/chat1.jsonl");
        put(&f, &prompt(T0, "Start here"), T0);
        let pad = format!("{{\"type\":\"attachment\",\"x\":\"{}\"}}\n", "x".repeat(1 << 20));
        for _ in 0..33 {
            put(&f, &pad, T0);
        }
        put(&f, &tool(T0 + 60, "m1", "t1", "ls"), T0 + 60);
        let mut e = Engine::default();
        let s = tick(&mut e, &d, T0 + 61);
        let a = one(&s, "claude:chat1");
        assert_eq!((a.tokens_out, a.tools, a.started), (None, None, Some(T0)));
        assert_eq!((a.title.as_deref(), a.last_target.as_deref()), (Some("Start here"), Some("ls")));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn sub_agents_at_any_depth_and_their_chat() {
        let d = root("subs");
        let chat = d.join("p/chat1.jsonl");
        put(&chat, &format!("{}{}", prompt(T0, "Go"), say(T0 + 1, "m1", 1, json!([{"type": "text", "text": "Agents are running"}]), "end_turn")), T0 + 1);
        let subs = d.join("p/chat1/subagents");
        let nested = subs.join("workflows/wf_1");
        for (dir, id, meta) in [
            (&subs, "a1", json!({"agentType": "general", "description": "Build it", "model": "claude-y"})),
            // Finished while a tool was running: somebody stopped it.
            (&nested, "a2", json!({"description": "Look it up", "finished": true})),
            (&subs, "a3", json!({"description": "Help a1", "parentAgentId": "a1"})),
        ] {
            put(&dir.join(format!("agent-{id}.meta.json")), &meta.to_string(), T0 + 5);
            put(&dir.join(format!("agent-{id}.jsonl")), &format!("{}{}", prompt(T0 + 2, "x"), tool(T0 + 3, "s1", "t1", "cargo build")), T0 + 3);
        }
        put(&nested.join("journal.jsonl"), "{}\n", T0 + 3);
        let mut e = Engine::default();
        let s = tick(&mut e, &d, T0 + 303);
        assert_eq!(s.agents.len(), 4);
        // A long tool in auto mode is work, not a permission prompt.
        let a1 = one(&s, "claude:chat1/agent-a1");
        assert_eq!((a1.base.state, a1.title.as_deref(), a1.children, a1.ended), (State::Working, Some("Build it"), 1, None));
        let a2 = one(&s, "claude:chat1/agent-a2");
        assert_eq!(a2.base.reason, "stopped");
        assert!(s.events.iter().any(|e| e.kind == "stopped" && e.text == "Stopped before it finished"));
        assert_eq!((a2.base.state, a2.base.parent.as_deref(), a2.ended), (State::Done, Some("claude:chat1"), Some(T0 + 3)));
        let c = one(&s, "claude:chat1");
        assert_eq!((c.base.state, c.base.reason.as_str(), c.children), (State::Working, "waiting for 1 agent", 2));
        assert_eq!((s.totals.running, s.totals.helpers, s.totals.needs_you), (1, 2, 0), "one job, with two helpers");

        // A recorded permission prompt, and STOP on the chat.
        let mut sig = Signals { linked: true, ..Signals::default() };
        sig.prompts.insert("claude:chat1/agent-a1".into(), ("Bash".into(), T0 + 4));
        let s = e.tick(&d, T0 + 304, &sig, None);
        assert_eq!((s.totals.running, s.totals.helpers), (1, 1), "whoever waits for you is not at work");
        assert_eq!(one(&s, "claude:chat1/agent-a1").base.state, State::Waiting);
        assert!(s.events.iter().any(|e| e.kind == "needs_you" && e.text.contains("Bash")));
        sig.prompts.clear();
        sig.stops.insert("claude:chat1".into());
        let s = e.tick(&d, T0 + 305, &sig, None);
        assert_eq!(one(&s, "claude:chat1/agent-a1").base.reason, "stopping");
        assert!(s.events.iter().any(|e| e.kind == "stopped" && e.agent == "claude:chat1/agent-a1"));
        // A mission's chat ignores that button, so it must not look like it is stopping.
        let mission = |_: &str| Some("m7".to_owned());
        sig.mission = Some(&mission);
        let s = e.tick(&d, T0 + 306, &sig, None);
        let a1 = one(&s, "claude:chat1/agent-a1");
        assert_eq!((a1.mission.as_deref(), a1.base.reason.starts_with("running Bash")), (Some("m7"), true));
        // A mission you stopped goes quiet for good. That is an ending, not a problem to look at.
        let fate = |_: &str| Some(("Find leads".to_owned(), Some((State::Idle, "You stopped it".to_owned()))));
        sig.fate = Some(&fate);
        let s = e.tick(&d, T0 + 9000, &sig, None);
        let chat = one(&s, "claude:chat1");
        assert_eq!((chat.title.as_deref(), chat.base.state, chat.base.reason.as_str()), (Some("Find leads"), State::Idle, "You stopped it"));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn events_are_newest_first_once_and_capped() {
        let d = root("events");
        let f = d.join("p/chat1.jsonl");
        put(&f, &prompt(T0, "Go"), T0);
        put(&f, &tool(T0 + 1, "m0", "t0", "curl -H 'Authorization: Bearer abcdef123456' https://x.dev"), T0 + 1);
        let mut e = Engine::default();
        let s = tick(&mut e, &d, T0 + 2);
        let kinds: Vec<_> = s.events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, ["tool", "started"]);
        assert_eq!(s.events[0].text, format!("Bash curl -H 'Authorization: Bearer {MASK}' https://x.dev"));
        assert_eq!(tick(&mut e, &d, T0 + 3).events.len(), 2);
        for i in 0..100 {
            put(&f, &tool(T0 + 4 + i, &format!("m{i}"), &format!("t{i}"), &format!("echo {i}")), T0 + 4 + i);
        }
        put(&f, &say(T0 + 200, "z", 1, json!([{"type": "text", "text": "All good"}]), "end_turn"), T0 + 200);
        let s = tick(&mut e, &d, T0 + 200);
        assert_eq!(s.events.len(), MAX_EVENTS);
        assert!(s.events.windows(2).all(|w| w[0].at >= w[1].at));
        assert!(s.events.iter().any(|e| e.kind == "finished"));
        assert!(s.events.iter().any(|e| e.kind == "started"), "tool calls must not push the news out");
        assert_eq!(one(&s, "claude:chat1").base.updated, T0 + 200);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn slow_rules() {
        let p = |quiet, tool, life, speed, siblings: &[u64]| slow(&Pace { quiet, tool, life: Some(life), speed: Some(speed), long_tool: false, siblings: siblings.to_vec() });
        assert_eq!(p(299, None, 900, 100, &[]), None);
        assert_eq!(p(360, None, 900, 100, &[]).unwrap(), "No new log line for 6 min");
        // A long build is not slow...
        assert_eq!(p(700, Some("Bash"), 900, 0, &[400, 400]), None);
        // ...until twelve minutes.
        assert!(p(780, Some("Bash"), 900, 0, &[]).unwrap().contains("13 min"));
        assert!(p(5, None, 900, 90, &[400, 380, 900]).unwrap().contains("90 tokens a minute"));
        assert_eq!(p(5, None, 900, 110, &[400, 380, 900]), None);
        assert_eq!(p(5, None, 500, 10, &[400, 400]), None, "still young");
        assert_eq!(p(5, None, 900, 10, &[400]), None, "one sibling is no median");
        let after_build = Pace { quiet: 5, tool: None, life: Some(900), speed: Some(10), long_tool: true, siblings: vec![400, 400] };
        assert_eq!(slow(&after_build), None);
    }

    #[test]
    fn secrets_are_masked() {
        for s in [
            "curl -H \"Authorization: Bearer hunter2hunter2\" https://a.b",
            "curl -H 'x-api-key: hunter2' https://a.b",
            "curl -u me:hunter2 https://a.b",
            "curl https://a.b/x?token=hunter2&x=1",
            "git clone https://me:hunter2@github.com/a/b",
            "git clone https://hunter2@github.com/a/b",
            "export API_KEY=hunter2 && run",
            "DB_PASSWORD='hunter2 with spaces hunter2' run",
            "login --password hunter2",
            "login --token=hunter2",
            "echo '{\"password\": \"hunter2\"}'",
            "echo \"{\\\"client_secret\\\":\\\"hunter2\\\"}\"",
            "$env:ARQAB_TOKEN = \"hunter2\"",
            "mysql -uroot -phunter2 db",
            "sshpass -p hunter2 ssh x",
            "The password is hunter2.",
            "curl -H 'Cookie: a=hunter2; b=hunter2' x",
            "psql postgres://u:hunter2@db/x",
        ] {
            let m = hide(s);
            assert!(!m.contains("hunter2") && m.contains(MASK), "{s} -> {m}");
        }
        // Put together here so that no scanner takes the test for a leak.
        for (a, b) in [("sk-ant-", "api03-abcdefgh"), ("ghp_", "abcdefghijkl0123"), ("AKIA", "ABCDEFGHIJKL"), ("eyJ", "hbGciOiJIUzI1.eyJzdWIiOiIx.sig"), ("9f86d081884c7d65", "9a2feaa0c55ad015"), ("", "q7Xf2Lm9Rt4Zb8Kw1Pd6")] {
            assert_eq!(hide(&format!("run {a}{b} now")), format!("run {MASK} now"));
        }
        for s in [
            "cargo test -j 4 pulse::tests",
            "ls C:/Users/me/.claude/projects/0a1b2c3d-1111-4222-8333-944455556666/subagents",
            "git log --oneline -20 && mkdir -p build/out",
            "used tokens: 4096, tools: 12",
            "the token is missing",
            "a basic idea at https://a.b/c",
            "agent-a163bc7e2d95047f8.jsonl",
            "report-2026-12-25-final-version-2.md",
        ] {
            assert_eq!(hide(s), s);
        }
        // Masked before it is cut, so no half of a secret stays at the edge.
        let long = format!("{} TOKEN=hunter2hunter2", "x".repeat(66));
        assert!(!short(&long, 80).contains("hunter"));
        assert_eq!(short(&"é".repeat(100), 80).chars().count(), 80);
    }

    #[test]
    fn calls_in_plain_words() {
        let sh = |c: &str| doing::of("Bash", &json!({"command": c}));
        let text = |a: Act| a.doing(None).text;
        for (cmd, want, kind) in [
            ("cat > test/share.mjs <<'E'\nimport x from 'y';\nE\nnode test/share.mjs", "Running the share test", "test"),
            ("cat > test/share.mjs <<'E'\nimport x from 'y';\nE", "Writing the share test", "write"),
            ("cd /c/x; sed -n 1,80p src/money.rs", "Reading money.rs", "read"),
            ("cd /c/x; cat a.js b.js c.js d.js | head -40", "Reading a.js, b.js and 2 more", "read"),
            ("grep -rn 'max_parallel' src", "Searching the src folder for \u{201c}max_parallel\u{201d}", "search"),
            ("python - <<'E'\np='src/web.rs';s=open(p).read()\ns=s.replace('a','b');open(p,'w').write(s)\nE", "Editing web.rs", "write"),
            ("cargo test -j 4 pulse:: 2>&1 | tail -5", "Running the pulse tests", "test"),
            ("node --test tests/ui/*.mjs", "Running the tests", "test"),
            ("rm -f a.txt b.txt c.txt", "Deleting 3 files", "write"),
            ("for i in $(seq 55); do grep -q 'test result' \"$O\" && break; sleep 10; done; cat \"$O\"", "Waiting for the tests to finish", "wait"),
            ("curl -s http://localhost:7805/api/pulse | head -c 300", "Checking the app on this PC", "run"),
            ("git commit -qm 'x'", "Saving a version of the work", "write"),
            ("node tools/shots.mjs", "Taking screenshots", "look"),
            ("D:/Apps/blender/blender.exe -b --python x.py", "Making a 3D scene in Blender", "run"),
        ] {
            let a = sh(cmd);
            assert_eq!((text(a.clone()).as_str(), a.kind), (want, kind), "{cmd}");
        }
        // Nothing known: fewer words, no guess.
        assert!(sh("frobnicate --all").vague && sh("").vague && sh("'").vague && sh("cat <<").vague);
        let ps = doing::of("PowerShell", &json!({"command": "$p = Get-Content 'D:\\a\\notes.md'; Stop-Process -Id 4"}));
        assert_eq!(text(ps), "Closing a program");
        // The agent's own description, unless it holds code.
        let said = |d: &str| doing::of("Bash", &json!({"command": "cat a.rs", "description": d}));
        assert_eq!(text(said("Read the test and see how the agents are doing")), "Reading the test and seeing how the agents are doing");
        assert_eq!(said("Read the test and see how it goes").order(), "read the test and see how it goes");
        assert_eq!(text(said("Run $(x) | y")), "Reading a.rs");
        let look = doing::of("Read", &json!({"file_path": "D:\\b\\shots\\money-1440.png"})).doing(Some(5));
        assert_eq!((look.verb.as_str(), look.object.as_deref(), look.kind, look.since), ("Looking at", Some("a screenshot of money"), "look", Some(5)));
        // Secrets stay out, wherever they stand.
        for c in ["curl -u me:hunter2 https://a.b/hunter2", "grep -rn 'password=hunter2' src", "mysql -phunter2 db", "TOKEN=hunter2 run.sh"] {
            assert!(!text(sh(c)).contains("hunter2"), "{c}");
        }
    }

    #[test]
    fn titles_from_prompts() {
        for (prompt, want) in [
            ("Goal: say the price. Result: It costs 49 euros. Done when: the price is given. Judge.", "Say the price"),
            ("Find the cheapest plan\n\nYou are an agent working for the owner of a small company.", "Find the cheapest plan"),
            ("You are an agent working for the owner.\n\n**Goal:** find `leads` in Leeds\nProject: shop", "Find leads in Leeds"),
            ("Read C:\\a\\JARVIS.md. Work folder D:\\b. Build the public website of Arqab: a local app", "Build the public website of Arqab: a local app"),
            ("Read facts.md. What does the starter plan cost? One short sentence.", "What does the starter plan cost?"),
            ("Read facts.md, then say hello.", "Read facts.md, then say hello"),
            ("please make every single page of the whole website much simpler for people on small phones", "Please make every single page of the whole website much\u{2026}"),
        ] {
            assert_eq!(doing::title(prompt).as_deref(), Some(want));
        }
        assert_eq!(doing::title(" \n"), None);
        assert!(!doing::title("Goal: log in, password=hunter2").unwrap().contains("hunter2"));
    }

    #[test]
    fn what_it_does_and_the_picture_it_saw() {
        let d = root("doing");
        let f = d.join("p/chat1.jsonl");
        let png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nrest");
        let read = |at, id: &str, call: &str, path: &str| say(at, id, 1, json!([{"type": "tool_use", "id": call, "name": "Read", "input": {"file_path": path}}]), "tool_use");
        let back = |at: i64, call: &str, data: &str| format!("{}\n", json!({"type": "user", "timestamp": at * 1000, "message": {"content": [{"type": "tool_result", "tool_use_id": call, "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}}]}]}}));
        put(&f, &format!("{}{}", prompt(T0, "Go"), read(T0 + 1, "m1", "t1", "C:\\x\\shots\\money.png")), T0 + 1);
        let mut e = Engine::default();
        let s = tick(&mut e, &d, T0 + 2);
        let a = one(&s, "claude:chat1");
        assert_eq!((a.doing.text.as_str(), a.doing.since, a.doing.image.as_deref()), ("Looking at a screenshot of money", Some(T0 + 1), None));
        put(&f, &back(T0 + 3, "t1", &png), T0 + 3);
        let s = tick(&mut e, &d, T0 + 4);
        let url = format!("/api/pulse/image?agent=claude:chat1&at={}", T0 + 3);
        let a = one(&s, "claude:chat1");
        assert_eq!((a.doing.text.as_str(), a.doing.kind, a.doing.image.as_deref()), ("Thinking after looking at a screenshot of money", "think", Some(url.as_str())));
        assert_eq!(s.events.iter().find(|e| e.kind == "tool").unwrap().doing.image.as_deref(), Some(url.as_str()));
        let p = &e.tracks[&f].pictures[0];
        assert_eq!(picture(&f, p.from, p.len), Some(("image/png", b"\x89PNG\r\n\x1a\nrest".to_vec())));
        // Something else that calls itself a picture is not handed out.
        put(&f, &back(T0 + 5, "t2", &base64::engine::general_purpose::STANDARD.encode("<svg onload=x>")), T0 + 5);
        tick(&mut e, &d, T0 + 6);
        let p = &e.tracks[&f].pictures[1];
        assert_eq!(picture(&f, p.from, p.len), None);

        // A prompt, and failed missions, wait for the owner.
        put(&f, &tool(T0 + 7, "m2", "t3", "rm a.txt b.txt c.txt"), T0 + 7);
        let failed = Need { id: "m1".into(), kind: "check", title: "Offer".into(), project: None, reason: "A quote is not in the file".into(), choices: vec![], can: "x", mission: true, since: T0 };
        let mut sig = Signals { linked: true, missions: vec![failed], ..Signals::default() };
        sig.prompts.insert("claude:chat1".into(), ("Bash".into(), T0 + 8));
        let s = e.tick(&d, T0 + 9, &sig, None);
        assert_eq!(one(&s, "claude:chat1").doing.text, "Waiting for your yes to delete 3 files");
        let list: Vec<_> = s.needs_you.iter().map(|n| (n.kind, n.title.as_str(), n.reason.as_str())).collect();
        assert_eq!(list, [("approval", "Go", "It wants to delete 3 files"), ("check", "Offer", "A quote is not in the file")]);
        assert_eq!(s.totals.needs_you, 2);
        // A question counts, until nobody can be in that chat any more. So does a chat that broke off.
        let ask = say(T0 + 10, "m3", 1, json!([{"type": "tool_use", "id": "t4", "name": "AskUserQuestion", "input": {"questions": [{"question": "Blue or red?"}]}}]), "tool_use");
        put(&f, &format!("{}{ask}", result(T0 + 10, "t3")), T0 + 10);
        let s = tick(&mut e, &d, T0 + 1000);
        assert_eq!((s.needs_you[0].kind, s.needs_you[0].reason.as_str()), ("question", "Blue or red?"));
        assert!(tick(&mut e, &d, T0 + 10 + ASKED_FOR).needs_you.is_empty());
        put(&f, &result(T0 + 8000, "t4"), T0 + 8000);
        assert_eq!(tick(&mut e, &d, T0 + 9000).needs_you[0].kind, "stuck");
        assert!(tick(&mut e, &d, T0 + 8001 + SILENT).needs_you.is_empty());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn targets_are_short() {
        assert_eq!(target("Read", &json!({"file_path": "C:\\a\\b\\x.rs"})).as_deref(), Some("x.rs"));
        assert_eq!(target("WebFetch", &json!({"url": "https://a.b/c?key=1"})).as_deref(), Some("https://a.b/c"));
        assert_eq!(target("Bash", &json!({"command": "cd /d/x && cargo test"})).as_deref(), Some("cargo test"));
        assert_eq!(target("Bash", &json!({"command": "cd /d/x"})).as_deref(), Some("cd /d/x"));
        assert_eq!(target("Agent", &json!({"description": "Look", "prompt": "long"})).as_deref(), Some("Look"));
        assert_eq!(target("mcp__x__y", &json!({"n": 1})), None);
    }

    /// Prints what the last 2,000 tool calls of this computer turn into. SHOW and SEED pick a sample.
    #[test]
    #[ignore = "a measurement on this computer's own logs"]
    fn read_the_last_actions() {
        let number = |k: &str, or: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
        let found = discover(&crate::config::Config::default().claude_dir.join("projects"), true, &HashSet::new());
        let mut logs: Vec<_> = found.logs.into_iter().collect();
        logs.sort_by_key(|(_, s)| std::cmp::Reverse(s.0));
        let mut calls: Vec<(i64, String, Value)> = Vec::new();
        for (p, _) in logs.into_iter().take(150) {
            let Ok(text) = std::fs::read_to_string(p) else { continue };
            for v in text.lines().filter(|l| l.contains("\"tool_use\"")).filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                let Some(at) = json_time(v.get("timestamp")) else { continue };
                for c in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten().filter(|c| c["type"] == "tool_use") {
                    calls.push((at, c["name"].as_str().unwrap_or("").into(), c["input"].clone()));
                }
            }
        }
        calls.sort_by_key(|c| std::cmp::Reverse(c.0));
        calls.truncate(2000);
        let began = Instant::now();
        let acts: Vec<Act> = calls.iter().map(|(_, n, i)| doing::of(n, i)).collect();
        println!("{} calls, {} vague, {:?} for all", calls.len(), acts.iter().filter(|a| a.vague).count(), began.elapsed());
        let (all, only) = (std::env::var("ALL").is_ok(), std::env::var("VAGUE").is_ok());
        let mut seed = number("SEED", 7);
        let mut left = number("SHOW", 60);
        for i in 0..calls.len() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = if all || only { i } else { (seed >> 33) as usize % calls.len() };
            if (only && !acts[n].vague) || left == 0 {
                continue;
            }
            left -= 1;
            let raw = calls[n].2.get("command").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| calls[n].2.to_string());
            let d = acts[n].doing(None);
            println!("{:<7}| {} || {} {}", d.kind, d.text, calls[n].1, short(&raw, number("RAW", 150) as usize));
        }
    }

    #[test]
    #[ignore = "a measurement on this computer's own logs"]
    fn time_a_tick() {
        let dir = crate::config::Config::default().claude_dir.join("projects");
        let mut e = Engine::default();
        for i in 0..12 {
            let t = Instant::now();
            let s = tick(&mut e, &dir, crate::briefs::now_unix());
            let spent = t.elapsed();
            let json = serde_json::to_string(&s).unwrap().len();
            println!("tick {i}: {spent:?}, {} agents, {} KB sent", s.agents.len(), json / 1024);
            std::thread::sleep(FAST);
        }
        let t = Instant::now();
        let f = discover(&dir, true, &HashSet::new());
        println!("full walk: {:?}, {} logs", t.elapsed(), f.logs.len());
    }
}
