//! What the owner asks about their own numbers. Arqab knows these, so it says them itself: no engine is asked and nothing is
//! guessed. Each answer is read where the page of that name reads it: what needs you from the pulse (lib/needs.js), money from
//! Money, and what slips is worked out here, for the Map and Projects too (`slips`). Amounts read as on the pages.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Own {
    Needs,
    Makes,
    Done,
    /// Everything late or due in the next seven days.
    Due,
    DueToday,
    Late,
    Slips,
}

/// Only whole questions count. "What is due for the bakery and why" is for the engine.
pub(super) fn asked(s: &str) -> Option<Own> {
    let s = s.replace("what's", "what is").replace("whats ", "what is ").replace("who's", "who is").replace("agents'", "agents");
    let s = [" today", " now", " at the moment"].iter().find_map(|t| s.strip_suffix(t).map(|r| (r, *t))).unwrap_or((s.as_str(), ""));
    let (words, when) = s;
    let is = |all: &[&str]| all.contains(&words);
    let what = if is(&["what needs me", "who needs me", "what needs my attention", "what needs attention", "what needs an answer", "what needs my answer", "does anything need me", "does anyone need me", "is anything waiting for me", "is anyone waiting for me", "what is waiting for me", "who is waiting for me", "what is waiting on me", "anything for me", "what do you need from me"]) {
        Own::Needs
    } else if when != " today"
        && (is(&["what is my monthly income", "what is my income", "what is my mrr", "how much is my mrr", "how much monthly income do i have", "how far am i from my goal", "how far am i from the goal", "how far is the goal"])
            || ["what", "how much", "how much money"].iter().any(|q| ["i", "we"].iter().any(|i| ["make", "earn"].iter().any(|v| ["", " a month", " per month", " each month", " every month", " monthly"].iter().any(|m| words == format!("{q} do {i} {v}{m}"))))))
    {
        Own::Makes
    } else if when == " today" && ["my agents", "the agents", "agents", "my agent"].iter().any(|a| [format!("what did {a} do"), format!("what have {a} done"), format!("what did {a} finish"), format!("what did {a} get done"), format!("what have {a} finished")].iter().any(|q| words == q)) {
        Own::Done
    } else if is(&["what is due", "what is due soon", "what is due this week", "what is coming up", "is anything due", "anything due", "what do i have due"]) {
        if when == " today" { Own::DueToday } else { Own::Due }
    } else if is(&["what is late", "what is overdue", "is anything late", "is anything overdue", "anything late"]) {
        Own::Late
    } else if is(&["what slips", "what is slipping", "what is slipping away", "is anything slipping", "what has slipped", "what has gone quiet", "what is quiet"]) {
        Own::Slips
    } else {
        return None;
    };
    Some(what)
}

/// "€7,500", as `cash` in ui/lib/money/format.js writes it. A currency that is not set is not guessed.
pub(super) fn cash(v: f64, currency: Option<&str>) -> String {
    let c = currency.unwrap_or("").trim();
    let up = c.to_uppercase();
    let sign = match up.as_str() {
        "USD" => "$".to_owned(),
        "EUR" => "€".into(),
        "GBP" => "£".into(),
        "JPY" => "¥".into(),
        "INR" => "₹".into(),
        _ if c.len() >= 2 && c.bytes().all(|b| b.is_ascii_alphabetic()) => format!("{up} "),
        _ => c.to_owned(),
    };
    let a = v.abs();
    let cents = a < 1000.0 && (a * 100.0).round() % 100.0 != 0.0;
    let whole = if cents { a.trunc() } else { a.round() };
    let digits = format!("{whole:.0}");
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    if cents {
        out += &format!(".{:02.0}", (a * 100.0).round() % 100.0);
    }
    format!("{}{sign}{out}", if v < 0.0 && out != "0" { "-" } else { "" })
}

/// "€7,500 once, then €300 a month".
pub(super) fn worth(deal: &Value, currency: Option<&str>) -> String {
    let part = |k: &str, how: &str| deal[k].as_f64().map(|v| format!("{} {how}", cash(v, currency)));
    [part("once", "once"), part("mrr", "a month")].into_iter().flatten().collect::<Vec<_>>().join(", then ")
}

/// "11 June 2027".
fn long(day: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    crate::briefs::parse_date(day)?;
    let mut p = day.get(..10)?.split('-');
    let (y, m, d) = (p.next()?, p.next()?.parse::<usize>().ok()?, p.next()?.parse::<u32>().ok()?);
    Some(format!("{d} {} {y}", MONTHS.get(m.checked_sub(1)?)?))
}

fn left(day: &str, today: &str) -> Option<i64> {
    Some(crate::briefs::parse_date(day)? - crate::briefs::parse_date(today)?)
}

fn many(n: usize, one: &str, more: &str) -> String {
    format!("{} {}", capital(&number(n)), if n == 1 { one } else { more })
}

/// Each on a line of its own; what does not fit is counted, not dropped.
fn list(rows: &[String]) -> Step {
    first(rows, 8, "")
}

/// `rest`: where the others stand.
fn first(rows: &[String], most: usize, rest: &str) -> Step {
    let mut s = rows.iter().take(most).fold("\n".to_owned(), |s, r| format!("{s}- {}\n", r.trim()));
    if rows.len() > most {
        s += &format!("\nAnd {} more{rest}.\n", rows.len() - most);
    }
    Step::Show(s)
}

pub(super) async fn answer(app: &Shared, j: &Jarvis, what: Own) -> Vec<Step> {
    let said = match what {
        Own::Needs => j.read(app, "/pulse").await.map(|p| needs(&p)),
        Own::Makes => j.read(app, "/money").await.map(|m| makes(&m)),
        Own::Done => match (j.read(app, "/swarm").await, names(app).await) {
            (Ok(s), n) => Ok(done(&s, &n, &today(), crate::briefs::now_unix())),
            (Err(e), _) => Err(e),
        },
        Own::Due | Own::DueToday | Own::Late => match j.read(app, "/money").await {
            Ok(m) => Ok(due(&m, &j.plan(app).await.unwrap_or_default(), &today(), what)),
            Err(e) => Err(e),
        },
        Own::Slips => read_slips(app, j).await.map(|s| say_slips(&s)),
    };
    said.unwrap_or_else(|e| Step::tell(format!("I can't read that right now. {e}")))
}

async fn rows(app: &Shared) -> Vec<Value> {
    let a = app.clone();
    tokio::task::spawn_blocking(move || crate::memory::projects_soon(&a).unwrap_or_default()).await.unwrap_or_default()
}

pub(super) async fn names(app: &Shared) -> Vec<(String, String)> {
    rows(app).await.iter().filter_map(|p| Some((p["slug"].as_str()?.to_owned(), name_of(p)))).collect()
}

fn name_of(p: &Value) -> String {
    let name = p["name"].as_str().unwrap_or("").split(" (").next().unwrap_or("").trim();
    if name.is_empty() { p["slug"].as_str().unwrap_or("").to_owned() } else { clip(name, 60) }
}

fn waiting(pulse: &Value) -> Vec<&Value> {
    ["needs_you", "replies", "changes"].iter().flat_map(|k| pulse[*k].as_array().into_iter().flatten()).collect()
}

fn needs(pulse: &Value) -> Vec<Step> {
    let all = waiting(pulse);
    if all.is_empty() {
        return vec![Step::Tell("Nothing needs you right now.".into()), Step::Source("Agents".into(), "#/agents".into())];
    }
    let rows: Vec<String> = all.iter().map(|n| (n["title"].as_str().unwrap_or("An agent").trim_end_matches('.'), n)).map(|(t, n)| format!("**{t}**{} {}", if t.ends_with(['?', '!']) { "" } else { ":" }, clip(&unmarked(n["reason"].as_str().unwrap_or("")), 160))).collect();
    let mut steps = vec![Step::Tell(format!("{} you.", many(all.len(), "thing needs", "things need"))), list(&rows)];
    steps.extend(all.iter().take(8).filter_map(|n| {
        let id = encode(n["id"].as_str()?);
        Some(Step::Source(n["title"].as_str()?.into(), if n["mission"] == json!(true) { format!("#/agents/m/{id}") } else { format!("#/c/{id}") }))
    }));
    steps
}

fn makes(m: &Value) -> Vec<Step> {
    let cur = m["goal"]["currency"].as_str();
    let mut say = match m["mrr"]["current"].as_f64() {
        Some(v) => format!("You make {} a month.", cash(v, cur)),
        None => "No monthly income is written down on Money yet.".into(),
    };
    if let Some(goal) = m["goal"]["mrr"].as_f64() {
        let by = m["goal"]["by"].as_str().and_then(long).map(|d| format!(" by {d}")).unwrap_or_default();
        let short = m["gap"]["short"].as_f64().filter(|_| m["mrr"]["current"].is_number());
        say += &match short {
            Some(s) if s > 0.0 => format!(" The goal is {}{by}, so {} to go.", cash(goal, cur), cash(s, cur)),
            Some(_) => format!(" The goal of {} is reached.", cash(goal, cur)),
            None => format!(" The goal is {}{by}.", cash(goal, cur)),
        };
    }
    vec![Step::Tell(say), Step::Source("Money".into(), "#/money".into())]
}

/// The local day of a moment.
fn day_of(at: i64, today: &str, now: i64) -> Option<i64> {
    // SQLite knows the time zone.
    let local = rusqlite::Connection::open_in_memory().and_then(|c| c.query_row("SELECT date(?1,'unixepoch','localtime')", [at], |r| r.get::<_, String>(0))).ok();
    local.and_then(|d| crate::briefs::parse_date(&d)).or_else(|| Some(crate::briefs::parse_date(today)? - (now - at).div_euclid(86_400)))
}

fn done(swarm: &Value, names: &[(String, String)], today: &str, now: i64) -> Vec<Step> {
    let all: Vec<&Value> = swarm["missions"].as_array().into_iter().flatten().collect();
    let this = crate::briefs::parse_date(today);
    let of_today = |state: &str| -> Vec<&Value> { all.iter().filter(|m| m["state"] == state && m["ended"].as_i64().is_some_and(|e| day_of(e, today, now) == this)).copied().collect() };
    let (mut good, mut bad) = (of_today("done"), of_today("failed"));
    good.sort_by_key(|m| std::cmp::Reverse(m["ended"].as_i64()));
    // The same job once, as it came out last: a second go with your answer, or again, is still that job.
    let mut had = std::collections::HashSet::new();
    let mut once = |m: &&Value| had.insert((m["project"].as_str().unwrap_or("").to_owned(), crate::outcome::job_of(m["title"].as_str().unwrap_or("")).to_lowercase()));
    good.retain(&mut once);
    bad.sort_by_key(|m| std::cmp::Reverse(m["ended"].as_i64()));
    bad.retain(&mut once);
    let title = |m: &Value| {
        let of = m["project"].as_str().map(|s| names.iter().find(|n| n.0 == s).map_or(s, |n| n.1.as_str())).map(|p| format!(" ({p})")).unwrap_or_default();
        format!("**{}**{of}", m["title"].as_str().unwrap_or("A job"))
    };
    let mut say = match good.len() {
        0 => "Your agents have not finished anything today.".to_owned(),
        n => format!("Your agents finished {} today.", count(n, "job")),
    };
    if !bad.is_empty() {
        say += &format!(" {} failed.", capital(&number(bad.len())));
    }
    let busy = all.iter().filter(|m| m["state"] == "running").count();
    if busy > 0 {
        say += &format!(" {} at work now.", if busy == 1 { "One is".into() } else { format!("{} are", capital(&number(busy))) });
    }
    let mut rows: Vec<String> = good.iter().map(|m| format!("{}: {}", title(m), ended(&m["outcome"].as_str().map_or_else(|| crate::outcome::line(m["result"].as_str().unwrap_or(""), m["title"].as_str().unwrap_or("")), str::to_owned)))).collect();
    rows.extend(bad.iter().map(|m| format!("{} failed: {}", title(m), ended(&clip(&unmarked(m["reason"].as_str().unwrap_or("it did not say why")), 140)))));
    let mut steps = vec![Step::Tell(say)];
    if !rows.is_empty() {
        steps.push(first(&rows, 5, ", under Agents"));
    }
    steps.extend(good.iter().chain(&bad).take(5).filter_map(|m| Some(Step::Source(m["title"].as_str()?.into(), format!("#/agents/m/{}", encode(m["id"].as_str()?))))));
    steps.push(Step::Source("Agents".into(), "#/agents".into()));
    steps
}

/// Seconds without a word after which an agent is not counted any more: the same as in pulse.rs.
const SILENT: i64 = 3600;

/// Who is at work, counted as `at_work` in pulse.rs counts them for the header: one job for each thing the owner asked for.
pub(super) fn working(pulse: &Value, names: &[(String, String)]) -> Vec<Step> {
    let all: Vec<&Value> = pulse["agents"].as_array().into_iter().flatten().collect();
    let of = |id: &str| all.iter().find(|a| a["id"] == id).copied();
    let mut jobs: Vec<(&str, usize, &Value)> = Vec::new();
    for a in all.iter().filter(|a| a["state"] == "working" && a["age"].as_i64().unwrap_or(0) <= SILENT) {
        let Some(own) = a["id"].as_str() else { continue };
        let mut top = own;
        for _ in 0..8 {
            let Some(b) = of(top).and_then(|x| x["parent"].as_str()) else { break };
            top = b;
        }
        let helps = (top != own) as usize;
        match jobs.iter_mut().find(|x| x.0 == top) {
            Some(x) => x.1 += helps,
            None => jobs.push((top, helps, of(top).unwrap_or(a))),
        }
    }
    let mut say = match jobs.len() {
        0 => "Nobody is working right now.".to_owned(),
        n => format!("{} at work.", many(n, "agent is", "agents are")),
    };
    let need = waiting(pulse).len();
    if need > 0 {
        say += &format!(" {} you.", many(need, "thing needs", "things need"));
    }
    let mut steps = vec![Step::Tell(say)];
    if !jobs.is_empty() {
        let rows: Vec<String> = jobs.iter().map(|(_, helpers, a)| {
            let of = a["project"].as_str().map(|s| names.iter().find(|n| n.0 == s).map_or(s, |n| n.1.as_str())).map(|p| format!(" ({p})")).unwrap_or_default();
            let with = if *helpers > 0 { format!(", with {}", count(*helpers, "helper")) } else { String::new() };
            format!("**{}**{of}{with}", a["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("An agent"))
        }).collect();
        steps.push(list(&rows));
    }
    steps.extend(jobs.iter().take(5).filter_map(|(_, _, a)| {
        let title = a["title"].as_str().filter(|t| !t.is_empty())?;
        Some(Step::Source(title.into(), match a["mission"].as_str() { Some(m) => format!("#/agents/m/{}", encode(m)), None => format!("#/c/{}", encode(a["id"].as_str()?)) }))
    }));
    steps.push(Step::Source("Agents".into(), "#/agents".into()));
    steps
}

/// A deal with its next step and that step's day, as `dealNext` in ui/lib/next.js says it.
struct Deal<'a> {
    of: &'a Value,
    text: String,
    due: Option<String>,
}

fn deals<'a>(money: &'a Value, pages: &[plan::Page], today: &str) -> Vec<Deal<'a>> {
    let next = plan::next_up(pages, money, today);
    let moves: Vec<&Value> = money["moves"].as_array().into_iter().flatten().collect();
    let deal_of = |n: &plan::Next| moves.iter().find(|m| n.move_id.is_some() && m["id"].as_str() == n.move_id.as_deref()).and_then(|m| m["deal"].as_str());
    money["deals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["stage"] != "lost")
        .filter_map(|d| {
            let own = &d["next_now"];
            let own_due = own["due"].as_str().map(str::to_owned);
            let step = next.iter().find(|n| deal_of(n) == d["id"].as_str() && n.kind != "money");
            match step {
                Some(n) => Some(Deal { of: d, text: n.title.clone(), due: if n.kind == "plan" { own_due.or(n.due.clone()) } else { n.due.clone().or(own_due) } }),
                None if d["stage"] == "won" => None,
                None => Some(Deal { of: d, text: own["text"].as_str().unwrap_or("").to_owned(), due: own_due }),
            }
        })
        .collect()
}

fn due(money: &Value, pages: &[plan::Page], today: &str, what: Own) -> Vec<Step> {
    let cur = money["goal"]["currency"].as_str();
    let fits = |d: i64| match what {
        Own::Late => d < 0,
        Own::DueToday => d <= 0,
        _ => d <= 7,
    };
    let mut rows: Vec<(i64, String)> = Vec::new();
    let mut had: Vec<&str> = Vec::new();
    for d in deals(money, pages, today) {
        let Some((n, words)) = d.due.as_deref().and_then(|x| Some((left(x, today)?, due_words(x, today)?))) else { continue };
        if fits(n) {
            had.extend(d.of["id"].as_str());
            let worth = worth(d.of, cur);
            let step = if d.text.is_empty() { String::new() } else { format!(" {}", ended(&d.text)) };
            rows.push((n, format!("**{}** {words}.{step}{}", d.of["name"].as_str().unwrap_or("A deal"), if worth.is_empty() { String::new() } else { format!(" {worth}.") })));
        }
    }
    // Steps with a day of their own that belong to no deal above.
    for m in money["moves"].as_array().into_iter().flatten().filter(|m| open_move(m) && !m["deal"].as_str().is_some_and(|d| had.contains(&d))) {
        let Some((n, words)) = m["due"].as_str().and_then(|x| Some((left(x, today)?, due_words(x, today)?))) else { continue };
        if fits(n) {
            rows.push((n, format!("**{}** {words}.", m["title"].as_str().unwrap_or("A step").trim_end_matches('.'))));
        }
    }
    rows.sort_by_key(|r| r.0);
    let (late, now) = (rows.iter().filter(|r| r.0 < 0).count(), rows.iter().filter(|r| r.0 == 0).count());
    let rest = rows.len() - late - now;
    let say = match (what, rows.len()) {
        (Own::Late, 0) => "Nothing is late.".to_owned(),
        (Own::DueToday, 0) => "Nothing is due today, and nothing is late.".into(),
        (_, 0) => "Nothing is late or due in the next seven days.".into(),
        _ => {
            let part = |n: usize, w: &str| (n > 0).then(|| format!("{} {} {w}", number(n), if n == 1 { "is" } else { "are" }));
            let all: Vec<String> = [part(late, "late"), part(now, "due today"), part(rest, "due within a week")].into_iter().flatten().collect();
            format!("{}.", capital(&all.join(", ")))
        }
    };
    let mut steps = vec![Step::Tell(say)];
    if !rows.is_empty() {
        steps.push(list(&rows.into_iter().map(|r| r.1).collect::<Vec<_>>()));
    }
    steps.push(Step::Source("Money".into(), "#/money".into()));
    steps
}

/// GET /slips: what the Map, Projects and the ask bar show of what slips.
pub(super) async fn get_slips(State(app): State<Shared>, Extension(j): Extension<Ctx>) -> ApiResult {
    read_slips(&app, &j).await.map(Json).map_err(|e| fail(anyhow::anyhow!(e)))
}

async fn read_slips(app: &Shared, j: &Jarvis) -> Result<Value, String> {
    let (pulse, money) = (j.read(app, "/pulse").await?, j.read(app, "/money").await?);
    Ok(slips(&rows(app).await, &pulse, &money, &j.plan(app).await.unwrap_or_default(), &today(), crate::briefs::now_unix()))
}

/// What slips, by one rule and in one order, money first:
///   late   the next step of a deal is past its day
///   due    it is today or tomorrow
///   needs  something there waits for the owner
///   quiet  it is in Now and nobody has worked on it for a week
/// Parked and finished projects slip only when something there waits. `rows`: one for each project, by its first reason, with
/// `what` for a small cell, `text` for a line and `more` for its other reasons. `deals`: every deal that is late or due, also one
/// of no project. `line`: all of it in one line.
fn slips(projects: &[Value], pulse: &Value, money: &Value, pages: &[plan::Page], today: &str, now: i64) -> Value {
    const ORDER: [&str; 4] = ["late", "due", "needs", "quiet"];
    let (need, cur) = (waiting(pulse), money["goal"]["currency"].as_str());
    let amount = |d: &Value| d["mrr"].as_f64().filter(|v| *v != 0.0).or(d["once"].as_f64().filter(|v| *v != 0.0));
    let all = deals(money, pages, today);
    let mut soon: Vec<(i64, &Deal)> = all.iter().filter_map(|d| Some((left(d.due.as_deref()?, today)?, d))).filter(|x| x.0 <= 1).collect();
    // The oldest day first, and of one day the biggest first.
    soon.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| amount(b.1.of).unwrap_or(0.0).total_cmp(&amount(a.1.of).unwrap_or(0.0))));
    let day = |d: &Deal| d.due.as_deref().and_then(|x| due_words(x, today)).unwrap_or_default();
    let kind = |n: i64| if n < 0 { "late" } else { "due" };
    let mut out: Vec<(usize, i64, f64, String, Value)> = Vec::new();
    for p in projects.iter().filter(|p| p["hidden"] != json!(true)) {
        let Some(slug) = p["slug"].as_str() else { continue };
        let asks: Vec<&&Value> = need.iter().filter(|n| n["project"] == slug).collect();
        let over = !matches!(p["status"].as_str(), Some(s) if !s.is_empty() && s != "parked" && s != "done");
        let quiet = p["active_at"].as_i64().filter(|a| *a > 0).map(|a| ((now - a) / 86_400).max(0));
        // Every reason: its kind, its place among its kind, the words for a cell and for a line.
        let mut why: Vec<(&str, i64, f64, String, String)> = Vec::new();
        for (n, d) in soon.iter().filter(|x| !over && x.1.of["project"] == slug) {
            let worth = worth(d.of, cur);
            let short = amount(d.of).map(|v| format!("{}, ", cash(v, cur))).unwrap_or_default();
            let on = day(d);
            let cell = if *n < 0 { "late" } else { on.strip_prefix("is ").unwrap_or(&on) };
            why.push((kind(*n), *n, amount(d.of).unwrap_or(0.0), capital(&format!("{short}{cell}")), format!("{} {on}{}", d.of["name"].as_str().unwrap_or("A deal"), if worth.is_empty() { String::new() } else { format!(", {worth}") })));
        }
        if !asks.is_empty() {
            let one = match asks[0]["kind"].as_str() {
                _ if asks.len() > 1 => format!("{} need you", asks.len()),
                Some("approval") => "Wants a yes".into(),
                Some("question" | "reply") => "A question".into(),
                Some("check") => "Check failed".into(),
                Some("stuck") => "Broke off".into(),
                Some("change") => "A change waits".into(),
                _ => "Needs you".into(),
            };
            why.push(("needs", asks.iter().filter_map(|a| a["since"].as_i64()).min().unwrap_or(now), 0.0, one, many(asks.len(), "thing needs you", "things need you")));
        }
        if p["status"] == "now" && quiet.is_none_or(|d| d >= 7) {
            let t = quiet.map_or("Not started yet".to_owned(), |d| format!("Quiet for {d} days"));
            why.push(("quiet", p["active_at"].as_i64().unwrap_or(0), 0.0, t.clone(), t));
        }
        let Some((k, at, big, what, text)) = why.first().cloned() else { continue };
        let more: Vec<&String> = why[1..].iter().map(|w| &w.4).collect();
        let row = json!({"slug": slug, "name": name_of(p), "kind": k, "what": what, "text": text, "more": more});
        out.push((ORDER.iter().position(|o| *o == k).unwrap_or(9), at, -big, slug.to_owned(), row));
    }
    out.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)).then_with(|| a.3.cmp(&b.3)));
    let list: Vec<Value> = soon
        .iter()
        .map(|(n, d)| json!({"id": d.of["id"], "name": d.of["name"], "text": d.text, "due": d.due, "kind": kind(*n), "day": capital(day(d).trim_start_matches("is ")), "project": d.of["project"], "worth": worth(d.of, cur)}))
        .collect();
    let money_part = |k: &str| {
        let of: Vec<&(i64, &Deal)> = soon.iter().filter(|x| kind(x.0) == k).collect();
        let sum = of.iter().filter_map(|x| amount(x.1.of)).sum::<f64>();
        let on = if k == "late" { "late" } else if of.iter().all(|x| x.0 == 0) { "due today" } else if of.iter().all(|x| x.0 == 1) { "due tomorrow" } else { "due" };
        match of.len() {
            0 => None,
            1 if sum > 0.0 => Some(format!("{} {on}", cash(sum, cur))),
            n => Some(format!("{n} {on}")),
        }
    };
    let quiet = out.iter().filter(|x| x.4["kind"] == "quiet").count();
    let line: Vec<String> = [
        money_part("late"),
        money_part("due"),
        (!need.is_empty()).then(|| format!("{} need{} you", need.len(), if need.len() == 1 { "s" } else { "" })),
        (quiet > 0).then(|| format!("{quiet} gone quiet")),
    ]
    .into_iter()
    .flatten()
    .collect();
    json!({"line": if line.is_empty() { "nothing".to_owned() } else { line.join(", ") }, "rows": out.into_iter().map(|x| x.4).collect::<Vec<_>>(), "deals": list})
}

fn say_slips(s: &Value) -> Vec<Step> {
    let rows: Vec<&Value> = s["rows"].as_array().into_iter().flatten().collect();
    let mut steps = vec![Step::Tell(match rows.len() {
        0 if s["line"] == "nothing" => "Nothing slips. Nothing is late, and everything in Now was worked on this week.".to_owned(),
        0 => format!("{}.", capital(s["line"].as_str().unwrap_or(""))),
        n => format!("{}: {}.", many(n, "project slips", "projects slip"), s["line"].as_str().unwrap_or("")),
    })];
    if !rows.is_empty() {
        let row = |r: &&Value| format!("**{}**: {}", r["name"].as_str().unwrap_or(""), std::iter::once(&r["text"]).chain(r["more"].as_array().into_iter().flatten()).filter_map(Value::as_str).map(ended).collect::<Vec<_>>().join(" "));
        steps.push(list(&rows.iter().map(row).collect::<Vec<_>>()));
    }
    steps.push(Step::Source("What slips, on the Map".into(), "#/brain?view=map".into()));
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-27";
    const NOW: i64 = 1_798_372_800; // that day, at noon in London

    fn text(steps: &[Step]) -> String {
        steps.iter().filter_map(|s| match s { Step::Tell(t) | Step::Show(t) => Some(t.as_str()), _ => None }).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_owners_own_questions_are_known() {
        for (q, want) in [
            ("What needs me?", Some(Own::Needs)),
            ("what needs my attention right now", Some(Own::Needs)),
            ("What do I make a month?", Some(Own::Makes)),
            ("How much do I make a month?", Some(Own::Makes)),
            ("what\u{2019}s my monthly income", Some(Own::Makes)),
            ("What did my agents do today?", Some(Own::Done)),
            ("What is due?", Some(Own::Due)),
            ("what's due today", Some(Own::DueToday)),
            ("what is late?", Some(Own::Late)),
            ("What slips?", Some(Own::Slips)),
            ("what is due for the bakery, and why", None),
            ("what did my agents do last week", None),
            ("what do I make a month from Crumbledesk", None),
            ("why does this slip", None),
        ] {
            assert_eq!(asked(&plain(q)), want, "{q}");
            assert_eq!(matches!(understand(q), Wish::Own(_)), want.is_some(), "{q}");
        }
    }

    #[test]
    fn amounts_read_as_on_the_pages() {
        for (v, c, want) in [(7500.0, Some("EUR"), "€7,500"), (0.0, Some("USD"), "$0"), (12.5, Some("GBP"), "£12.50"), (1234567.4, Some("sar"), "SAR 1,234,567"), (420.0, None, "420"), (-30.0, Some("EUR"), "-€30")] {
            assert_eq!(cash(v, c), want);
        }
        assert_eq!(worth(&json!({"once": 7500, "mrr": 300}), Some("EUR")), "€7,500 once, then €300 a month");
        let m = json!({"goal": {"mrr": 5000, "by": "2027-06-11", "currency": "EUR"}, "mrr": {"current": 1860}, "gap": {"short": 3140}});
        assert_eq!(text(&makes(&m)), "You make €1,860 a month. The goal is €5,000 by 11 June 2027, so €3,140 to go.");
        assert_eq!(text(&makes(&json!({"goal": {}, "mrr": {"current": null}}))), "No monthly income is written down on Money yet.");
    }

    fn money() -> Value {
        json!({"goal": {"currency": "EUR"}, "moves": [{"id": "tax", "title": "File the tax form", "status": "todo", "due": "2026-12-30"}, {"id": "far", "title": "Far away", "status": "todo", "due": "2027-03-01"}],
            "deals": [
                {"id": "harbour-1", "name": "Tandemoose, second shop", "stage": "call", "once": 7500, "mrr": 300, "project": "tandemoose", "next_now": {"text": "Call Odalie", "due": "2026-12-25"}},
                {"id": "guild", "name": "Flourwhisk Guild", "stage": "proposal", "mrr": 1200, "project": "crumbledesk", "next_now": {"text": "Send the price", "due": TODAY}},
                {"id": "old", "name": "Gone", "stage": "lost", "next_now": {"text": "x", "due": TODAY}},
            ]})
    }

    #[test]
    fn what_is_due_names_the_deal_the_day_and_the_step() {
        let s = text(&due(&money(), &[], TODAY, Own::Due));
        assert!(s.starts_with("One is late, one is due today, one is due within a week.") && s.contains("**File the tax form** is due 30 Dec."), "{s}");
        let at = |t: &str| s.find(t).unwrap_or_else(|| panic!("{t}: {s}"));
        assert!(at("**Tandemoose, second shop** was due 25 Dec. Call Odalie. €7,500 once, then €300 a month.") < at("**Flourwhisk Guild** is due today.") && at("**Flourwhisk Guild**") < at("**File the tax form**"));
        assert!(!s.contains("harbour-1") && !s.contains("Far away") && !s.contains("Gone"), "{s}");
        assert!(text(&due(&money(), &[], TODAY, Own::Late)).starts_with("One is late."));
        assert_eq!(text(&due(&json!({}), &[], TODAY, Own::DueToday)), "Nothing is due today, and nothing is late.");
    }

    #[test]
    fn what_slips_is_one_list_money_first() {
        let day = 86_400;
        let row = |slug: &str, status: &str, ago: i64| json!({"slug": slug, "name": capital(slug), "status": status, "active_at": NOW - ago * day});
        let projects = [row("crumbledesk", "now", 0), row("tandemoose", "now", 0), row("ploverbell", "now", 9), row("quiet", "later", 90), row("asks", "parked", 1), row("fine", "now", 2)];
        let need = |id: &str, kind: &str, project: Value| json!({"id": id, "kind": kind, "title": "T", "reason": "Which?", "project": project, "mission": true, "since": NOW - 60});
        let pulse = json!({"needs_you": [], "replies": [need("m1", "reply", json!("asks")), need("m3", "reply", Value::Null)], "changes": [need("m2", "change", json!("crumbledesk"))]});
        let got = slips(&projects, &pulse, &money(), &[], TODAY, NOW);
        let of = |k: &str| got["rows"].as_array().unwrap().iter().map(|r| r[k].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(of("slug"), ["tandemoose", "crumbledesk", "asks", "ploverbell"]);
        assert_eq!(of("kind"), ["late", "due", "needs", "quiet"]);
        assert_eq!(of("what"), ["\u{20ac}300, late", "\u{20ac}1,200, due today", "A question", "Quiet for 9 days"]);
        // What needs the owner is the number in the header, also where no project is known.
        assert_eq!(got["line"], "\u{20ac}300 late, \u{20ac}1,200 due today, 3 need you, 1 gone quiet");
        assert_eq!(got["deals"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect::<Vec<_>>(), ["harbour-1", "guild"]);
        let s = text(&say_slips(&got));
        assert!(s.starts_with("Four projects slip: \u{20ac}300 late,"), "{s}");
        assert!(s.contains("**Crumbledesk**: Flourwhisk Guild is due today, \u{20ac}1,200 a month. One thing needs you.\n") && s.contains("**Ploverbell**: Quiet for 9 days."), "{s}");
        assert_eq!(slips(&[row("fine", "now", 2)], &json!({}), &json!({}), &[], TODAY, NOW)["line"], "nothing");
        // One list of what waits, changes too.
        assert!(text(&needs(&pulse)).starts_with("Three things need you."));
        assert!(text(&needs(&json!({}))).starts_with("Nothing needs you"));
    }

    #[test]
    fn a_job_done_twice_is_one_job() {
        let m = |title: &str, ago: i64, result: &str| json!({"id": format!("{title}{ago}"), "title": title, "state": "done", "project": "crumbledesk", "ended": NOW - ago, "result": result});
        let mut all = vec![m("Which mail goes out on day 10, with your answer", 60, "The short mail is written."), m("Which mail goes out on day 10?", 90, "Which one?"), m("Quotes", 95, "What the files say:\n\n- One two. (`a.md`, line 1)")];
        all.extend((0..5).map(|n| m(&format!("Job {n}"), 100 + n, "It is done.")));
        let s = text(&done(&json!({"missions": all}), &[], TODAY, NOW));
        assert!(s.starts_with("Your agents finished seven jobs today.") && s.contains("The short mail is written.") && !s.contains("Asked:"), "{s}");
        assert!(s.contains("**Quotes** (crumbledesk): No outcome written.") && s.contains("And 2 more, under Agents.") && s.matches("\n- ").count() == 5, "{s}");
    }

    #[test]
    fn what_the_agents_did_is_read_from_their_records() {
        let m = |state: &str, title: &str, ago: i64| json!({"id": title, "title": title, "state": state, "project": "crumbledesk", "ended": NOW - ago, "result": "## Head\n\n**Eleven** left. The rest stayed.", "reason": "Nobody answered"});
        let swarm = json!({"missions": [m("done", "Why", 60), m("failed", "Clubs", 90), m("done", "Old", 3 * 86_400), json!({"state": "running"})]});
        let s = text(&done(&swarm, &[("crumbledesk".into(), "Crumbledesk".into())], TODAY, NOW));
        assert!(s.starts_with("Your agents finished one job today. One failed. One is at work now."), "{s}");
        assert!(s.contains("- **Why** (Crumbledesk): Eleven left.\n") && s.contains("**Clubs** (Crumbledesk) failed: Nobody answered.") && !s.contains("Old"), "{s}");
        assert_eq!(text(&done(&json!({}), &[], TODAY, NOW)), "Your agents have not finished anything today.");
    }

    #[test]
    fn who_is_at_work_is_counted_as_in_the_header() {
        let a = |id: &str, state: &str, parent: Value, mission: Value| json!({"id": id, "title": format!("Job {id}"), "state": state, "age": 1, "parent": parent, "mission": mission, "project": "crumbledesk"});
        let pulse = json!({"agents": [a("a", "working", Value::Null, json!("m1")), a("b", "working", json!("a"), Value::Null), a("c", "waiting", Value::Null, Value::Null), a("d", "working", json!("c"), Value::Null), a("e", "done", Value::Null, Value::Null)]});
        let steps = working(&pulse, &[("crumbledesk".into(), "Crumbledesk".into())]);
        assert_eq!(text(&steps), "Two agents are at work. \n- **Job a** (Crumbledesk), with one helper\n- **Job c** (Crumbledesk), with one helper\n");
        assert!(steps.iter().any(|s| matches!(s, Step::Source(_, h) if h == "#/agents/m/m1")));
        assert_eq!(text(&working(&json!({}), &[])), "Nobody is working right now.");
    }
}
