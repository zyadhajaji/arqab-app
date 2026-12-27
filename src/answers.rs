//! What the owner answered an agent, and which questions they said need no answer.
//!
//! Kept in `answers.json` in the library folder, so the phone, the PC and every browser agree.
//! The pulse leaves out what needs no answer and carries the rest of the last day along.

use crate::pulse::Need;
use crate::web::{bad, blocking, fail, ApiResult, Shared};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const KEEP: usize = 300;
const DAY: i64 = 86_400;
/// Claude Code can add a line to a log after the last words, which moves the time of the question.
const DRIFT: i64 = 300;
const MAX_ANSWER: usize = 4_000;

pub fn routes() -> Router<Shared> {
    Router::new().route("/needs/answer", post(post_answer)).route("/needs/undo", post(post_undo))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// The agent's id or the mission's, as in the pulse.
    pub id: String,
    /// When it asked.
    pub since: i64,
    /// None: the owner said it needs no answer.
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub mission: bool,
    /// The mission that goes on with the answer.
    #[serde(default)]
    pub next: Option<String>,
    /// The chat itself took the answer.
    #[serde(default)]
    pub arrived: bool,
    /// When the owner said so.
    pub at: i64,
}

impl Item {
    fn is_for(&self, n: &Need) -> bool {
        self.id == n.id && (self.since == n.since || (self.question == n.reason && !self.question.is_empty() && (0..=DRIFT).contains(&(n.since - self.since))))
    }
}

/// Which press of a page a request belongs to. A page numbers what it changes (`x-arqab-change`), and an Undo says
/// which one it takes back (`x-arqab-undoes`). So an Undo need not wait for the answer to the first one: whichever
/// comes in first, what was undone is not done afterwards, and one sent twice is done once.
#[derive(Clone, Debug, Default)]
pub(crate) struct Turn {
    pub id: Option<String>,
    pub undoes: Option<String>,
}

#[derive(Default)]
struct Turns {
    done: VecDeque<String>,
    undone: VecDeque<String>,
}

static TURNS: Mutex<Turns> = Mutex::new(Turns { done: VecDeque::new(), undone: VecDeque::new() });
const TURNS_KEPT: usize = 1_000;

fn keep(list: &mut VecDeque<String>, id: &str) {
    if !list.iter().any(|x| x == id) {
        list.push_back(id.to_owned());
        while list.len() > TURNS_KEPT {
            list.pop_front();
        }
    }
}

impl Turn {
    pub fn of(h: &HeaderMap) -> Turn {
        let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).filter(|v| (8..=80).contains(&v.len())).map(str::to_owned);
        Turn { id: get("x-arqab-change"), undoes: get("x-arqab-undoes") }
    }

    /// Whether it still has to be done. Ask with the lock held that also guards what it changes.
    pub fn is_due(&self) -> bool {
        let mut t = TURNS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(u) = &self.undoes {
            keep(&mut t.undone, u);
        }
        !self.id.as_ref().is_some_and(|id| t.done.contains(id) || t.undone.contains(id))
    }

    /// It is saved.
    pub fn is_done(&self) {
        if let Some(id) = &self.id {
            keep(&mut TURNS.lock().unwrap_or_else(|e| e.into_inner()).done, id);
        }
    }
}

/// One reader or writer at a time.
static FILE: Mutex<()> = Mutex::new(());

fn file_in(library: &Path) -> PathBuf {
    library.join("answers.json")
}

fn load(library: &Path) -> anyhow::Result<Vec<Item>> {
    match std::fs::read(file_in(library)) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| anyhow::anyhow!("answers.json cannot be read, so it was not changed: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

fn edit<T>(library: &Path, f: impl FnOnce(&mut Vec<Item>) -> T) -> anyhow::Result<T> {
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(library)?;
    let out = f(&mut all);
    let extra = all.len().saturating_sub(KEEP);
    all.drain(..extra);
    let path = file_in(library);
    let tmp = path.with_extension("json.tmp");
    std::fs::create_dir_all(library)?;
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(out)
}

/// Saves what the owner said about a question, over what they said before.
/// False when that press was undone or saved already.
fn put(library: &Path, item: Item, turn: &Turn) -> anyhow::Result<bool> {
    edit(library, |all| {
        let due = turn.is_due();
        if due {
            all.retain(|x| x.id != item.id || x.since != item.since);
            all.push(item);
            turn.is_done();
        }
        due
    })
}

/// Everything of the last day, newest first. A file that cannot be read hides no question.
pub fn recent(library: &Path, now: i64) -> Vec<Item> {
    let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(library).unwrap_or_default();
    all.retain(|x| now - x.at < DAY);
    all.reverse();
    all
}

/// Takes the questions out that need no answer, those whose chat has it, and those an agent goes on with. Only what
/// ended with a question can be waved away: one that holds an agent up stays until it is answered.
pub fn settle(needs: &mut Vec<Need>, all: &[Item]) {
    let over = |n: &Need, x: &Item| x.arrived || x.next.is_some() || (x.answer.is_none() && n.kind == "reply");
    needs.retain(|n| !matches!(n.kind, "question" | "reply" | "stuck") || !all.iter().any(|x| over(n, x) && x.is_for(n)));
}

// ---------- what grew from a chat ----------

/// An agent that went on from a copy of a chat. Kept in `grown.json` for good: the chat's page shows it when the
/// question is long answered and the mission is cleared from the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grown {
    pub chat: String,
    pub mission: String,
    /// What the owner said, and what the chat had asked (empty: nothing).
    pub words: String,
    pub question: String,
    /// It may change files, in a copy of its own.
    pub changes: bool,
    pub at: i64,
    /// How it ended: `done`, `failed` or `killed`. Empty while only the swarm knows.
    pub state: String,
    pub outcome: String,
    /// From its records; None when they do not say.
    pub secs: Option<i64>,
    pub tokens: Option<u64>,
    /// The owner took the answer back after it had finished.
    pub undone: bool,
}

static GROWN: Mutex<()> = Mutex::new(());

fn read_grown(library: &Path) -> anyhow::Result<Vec<Grown>> {
    match std::fs::read(library.join("grown.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| anyhow::anyhow!("grown.json cannot be read, so it was not changed: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

/// Everything that grew from this chat, oldest first.
pub(crate) fn grown(library: &Path, chat: &str) -> anyhow::Result<Vec<Grown>> {
    let _one = GROWN.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_grown(library)?;
    all.retain(|g| g.chat == chat);
    Ok(all)
}

pub(crate) fn edit_grown(library: &Path, f: impl FnOnce(&mut Vec<Grown>)) -> anyhow::Result<()> {
    let _one = GROWN.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_grown(library)?;
    let was = all.clone();
    f(&mut all);
    if all == was {
        return Ok(());
    }
    std::fs::create_dir_all(library)?;
    let (path, tmp) = (library.join("grown.json"), library.join("grown.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all)?)?;
    Ok(std::fs::rename(&tmp, &path)?)
}

/// One at a time, so that two taps never start two agents.
static CARRY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Keeps the answer and starts the agent that goes on with it from a copy of the chat. What cannot be started is not
/// kept either; and an Undo that comes in between wins.
async fn carry(app: &Shared, mut item: Item, turn: Turn, c: crate::swarm::Carry) -> Result<Item, (StatusCode, Json<serde_json::Value>)> {
    let _one = CARRY.lock().await;
    let (a, i) = (app.clone(), item.clone());
    let (due, was) = blocking(move || {
        let was = recent(&a.cfg.library_dir, i.at).into_iter().find(|x| x.id == i.id && x.since == i.since && x.next.as_deref().is_some_and(|n| !a.swarm.called_off(n)));
        Ok((was.is_none() && put(&a.cfg.library_dir, i, &turn)?, was))
    })
    .await?;
    if !due {
        return Ok(was.unwrap_or(item));
    }
    let started = crate::swarm::carry(app, c).await;
    let (a, i, next) = (app.clone(), item.clone(), started.as_ref().ok().cloned());
    let kept = blocking(move || {
        edit(&a.cfg.library_dir, |all| {
            let at = all.iter().position(|x| x.id == i.id && x.since == i.since);
            match (at, next) {
                (Some(n), Some(next)) => all[n].next = Some(next),
                (Some(n), None) => drop(all.remove(n)),
                (None, _) => {}
            }
            at.is_some()
        })
    })
    .await;
    let next = started?;
    if !matches!(kept, Ok(true)) {
        let _ = crate::swarm::take_back(app, &next, true, false).await;
        kept?;
        return Ok(item);
    }
    item.next = Some(next);
    Ok(item)
}

#[derive(Deserialize)]
struct AnswerQ {
    id: String,
    since: i64,
    #[serde(default)]
    answer: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    question: String,
    #[serde(default)]
    mission: bool,
    #[serde(default)]
    next: Option<String>,
    /// Hand it to the chat too, when that chat is waiting for it.
    #[serde(default)]
    send: bool,
    /// When that chat does not wait, an agent goes on from a copy of it (`swarm::carry`).
    #[serde(default)]
    carry: bool,
    #[serde(default)]
    anyway: bool,
    /// A second agent beside the one that already goes on from this chat.
    #[serde(default)]
    again: bool,
    /// "builder": it may change files, in a copy of its own. Otherwise it only looks.
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    project: Option<String>,
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    crate::memory::mask_secrets(s.trim()).chars().take(max).collect()
}

async fn post_answer(State(app): State<Shared>, headers: HeaderMap, Json(q): Json<AnswerQ>) -> ApiResult {
    if q.id.is_empty() || q.id.len() > 200 || q.next.as_ref().is_some_and(|n| n.len() > 200) {
        return Err(bad("That is not a question of an agent."));
    }
    let answer = q.answer.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty());
    if answer.as_ref().is_some_and(|a| a.chars().count() > MAX_ANSWER) {
        return Err(bad(format!("Keep the answer under {MAX_ANSWER} characters.")));
    }
    let mut item = Item { id: q.id, since: q.since, answer, title: clip(&q.title, 200), question: clip(&q.question, 2_000), mission: q.mission, next: q.next, arrived: false, at: crate::briefs::now_unix() };
    if let (true, false, Some(words)) = (q.carry && !app.control.waits(&item.id), item.mission, item.answer.clone()) {
        let c = crate::swarm::Carry { id: item.id.clone(), title: item.title.clone(), question: item.question.clone(), text: words, project: q.project, anyway: q.anyway, again: q.again, mode: q.mode };
        // In a task of its own: a browser that goes away must not stop it halfway.
        let (a, turn) = (app.clone(), Turn::of(&headers));
        let done = tokio::spawn(async move { carry(&a, item, turn, c).await }).await.map_err(fail)?;
        crate::pulse::look_again(&app);
        return done.map(|x| Json(json!(x)));
    }
    let (a, saved, turn) = (app.clone(), item.clone(), Turn::of(&headers));
    let due = blocking(move || put(&a.cfg.library_dir, saved, &turn)).await?;
    // Kept first, then handed over: what the chat was told is never missing here.
    if let (true, true, false, Some(words)) = (due, q.send || q.carry, item.mission, item.answer.clone()) {
        if app.control.answer(&item.id, &words).await {
            item.arrived = true;
            let (a, saved) = (app.clone(), item.clone());
            if let Err((_, Json(e))) = blocking(move || put(&a.cfg.library_dir, saved, &Turn::default())).await {
                eprintln!("an answer arrived but could not be noted: {e}");
            }
        }
    }
    crate::pulse::look_again(&app);
    Ok(Json(json!(item)))
}

#[derive(Deserialize)]
struct UndoQ {
    id: String,
    since: i64,
    /// What becomes of its change, when that stands in the project: "out" or "keep". Without a word it is asked for.
    change: Option<String>,
}

/// The question is open again. An agent that went on with the answer is stopped first.
async fn post_undo(State(app): State<Shared>, headers: HeaderMap, Json(q): Json<UndoQ>) -> ApiResult {
    let (library, turn) = (app.cfg.library_dir.clone(), Turn::of(&headers));
    let early = turn.undoes.is_some();
    let (id, since) = (q.id.clone(), q.since);
    let found = blocking(move || {
        let _one = FILE.lock().unwrap_or_else(|e| e.into_inner());
        turn.is_due(); // what it takes back will not be done after this
        Ok(load(&library)?.into_iter().find(|x| x.id == id && x.since == since))
    })
    .await?;
    let gone = || (StatusCode::NOT_FOUND, Json(json!({"error": "There is nothing to undo here any more."})));
    // The Undo overtook what it undoes, so there is nothing to take out.
    if found.is_none() && early {
        return Ok(Json(json!({ "ok": true })));
    }
    let item = found.ok_or_else(gone)?;
    if item.arrived {
        return Err((StatusCode::CONFLICT, Json(json!({"error": "The chat has your answer already. Tell it in its own window."}))));
    }
    let mut change = serde_json::Value::Null;
    if let Some(next) = &item.next {
        if let Some((project, files)) = crate::swarm::stands_in(&app, next) {
            match q.change.as_deref() {
                // Refused, everything is as it was: the answer stands, and so does the change.
                Some("out") => crate::swarm::take_out(&app, next).await?,
                Some("keep") => {}
                _ => return Err((StatusCode::CONFLICT, Json(json!({"error": format!("Its change is in {project}. Take that out too?"), "asks": {"project": project, "files": files, "mission": next}})))),
            }
            change = json!({"is": if q.change.as_deref() == Some("out") { "out" } else { "kept" }, "project": project});
        }
        crate::swarm::take_back(&app, next, !item.mission, change["is"] == "kept").await?;
    }
    let (a, next) = (app.clone(), item.next.clone());
    blocking(move || {
        if let Some(next) = next {
            edit_grown(&a.cfg.library_dir, |all| all.iter_mut().filter(|g| g.mission == next).for_each(|g| g.undone = true))?;
        }
        edit(&a.cfg.library_dir, |all| all.retain(|x| x.id != q.id || x.since != q.since))
    })
    .await.map_err(|(_, Json(e))| fail(e["error"].as_str().unwrap_or("It could not be saved.")))?;
    crate::pulse::look_again(&app);
    Ok(Json(json!({ "ok": true, "change": change })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(since: i64, answer: Option<&str>) -> Item {
        Item { id: "m1".into(), since, answer: answer.map(str::to_owned), title: "Offer".into(), question: "Send it?".into(), mission: true, next: None, arrived: false, at: since + 5 }
    }
    fn need(since: i64, reason: &str) -> Need {
        Need { id: "m1".into(), kind: "reply", title: "Offer".into(), project: None, reason: reason.into(), choices: vec![], can: "x", mission: true, since }
    }

    #[test]
    fn what_needs_no_answer_is_kept_on_disk_and_can_be_undone() {
        let dir = std::env::temp_dir().join(format!("arqab-answers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let put = |dir: &Path, item: Item| super::put(dir, item, &Turn::default());
        put(&dir, item(100, None)).unwrap();
        let left = |since, reason: &str| {
            let mut r = vec![need(since, reason)];
            settle(&mut r, &recent(&dir, 200));
            r.len()
        };
        assert_eq!((left(100, "Send it?"), left(160, "Send it?")), (0, 0), "a line added to the log later is no new question");
        assert_eq!((left(160, "Send it today?"), left(100 + DRIFT + 1, "Send it?")), (1, 1), "a new question is one");
        // An answer that still has to be pasted leaves the question open.
        put(&dir, item(100, Some("Yes"))).unwrap();
        assert_eq!((left(100, "Send it?"), recent(&dir, 200).len()), (1, 1));
        // One that arrived closes it.
        put(&dir, Item { arrived: true, ..item(100, Some("Yes")) }).unwrap();
        assert_eq!((left(100, "Send it?"), recent(&dir, 200).len()), (0, 1));
        edit(&dir, |all| all.clear()).unwrap();
        assert_eq!((left(100, "Send it?"), recent(&dir, 200).len()), (1, 0));
        // A file with a mistake in it is never written over.
        std::fs::write(file_in(&dir), "[{").unwrap();
        assert!(put(&dir, item(100, None)).is_err() && std::fs::read_to_string(file_in(&dir)).unwrap() == "[{");
        assert_eq!(left(100, "Send it?"), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_undo_that_comes_first_wins_and_nothing_is_done_twice() {
        let dir = std::env::temp_dir().join(format!("arqab-turns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let turn = |id: &str, undoes: Option<&str>| Turn { id: Some(id.into()), undoes: undoes.map(str::to_owned) };
        assert!(turn("undo-0001", Some("press-0001")).is_due());
        assert!(!super::put(&dir, item(1, None), &turn("press-0001", None)).unwrap());
        assert_eq!(recent(&dir, 2).len(), 0);
        assert!(super::put(&dir, item(1, None), &turn("press-0002", None)).unwrap());
        assert!(!super::put(&dir, item(1, Some("late")), &turn("press-0002", None)).unwrap(), "sent twice, done once");
        assert_eq!(recent(&dir, 2)[0].answer, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
