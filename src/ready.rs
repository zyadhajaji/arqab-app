//! Where a next step stands: a question about it is open, its mail is written (or the agreement or the invoice mail made after a yes),
//! an agent finished it, or one is on it. When any of
//! these is so, the time that was guessed for the step says nothing any more, for that counted the writing.
//! The pages say the same from `readyOf` in ui/lib/ready.js; tests/ui/ready-cases.json holds both to it.

use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, PartialEq)]
pub enum Is {
    /// A question about it waits for the owner.
    Asked,
    Mail,
    /// The agreement made after a yes is whole (`plan::made_ready`).
    Agreement,
    /// The mail that goes with the first invoice is whole. The invoice itself is the owner's to make.
    Invoice,
    Agent,
    Busy,
}

#[cfg(test)]
impl Is {
    /// The word the pages have for it (`is` of `readyOf`).
    pub fn name(&self) -> &'static str {
        match self {
            Is::Asked => "asked",
            Is::Mail => "mail",
            Is::Agreement => "agreement",
            Is::Invoice => "invoice",
            Is::Agent => "agent",
            Is::Busy => "busy",
        }
    }
}

pub struct Ready {
    pub is: Is,
    /// What the question, the mail or the work is found under.
    pub href: Option<String>,
}

/// How long finished work speaks for a step, in seconds.
const FRESH: i64 = 14 * 86_400;

fn cut(t: &str) -> impl Iterator<Item = String> + '_ {
    t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

fn told(t: &str) -> HashSet<String> {
    const PLAIN: &str = " the and for with who what which when where how does did should shall can will would you your they them this that from into about one out its are was has have want wants send write goes ";
    cut(t).filter(|w| (w.chars().count() > 2 || w.chars().any(|c| c.is_ascii_digit())) && !PLAIN.contains(&format!(" {w} "))).collect()
}

fn stems(t: &str) -> Vec<String> {
    const PLAIN: &str = " with that this from their your agent send write make ";
    let mut out = Vec::new();
    for w in cut(t).filter(|w| w.chars().count() > 3 && !PLAIN.contains(&format!(" {w} "))) {
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Whether two names mean one job: most of the shorter one's words, "remind" and "reminder" being one; or three words that say
/// what it is about.
pub fn same_work(a: &str, b: &str) -> bool {
    let (x, y) = (stems(a), stems(b));
    let (few, more) = if x.len() <= y.len() { (x, y) } else { (y, x) };
    let head = |w: &str| w.chars().take(6).collect::<String>();
    let like = |v: &String, w: &String| v == w || (v.chars().count().min(w.chars().count()) > 4 && (v.starts_with(&head(w)) || w.starts_with(&head(v))));
    let hit = few.iter().filter(|w| more.iter().any(|v| like(v, w))).count();
    (hit >= 3 && hit as f64 / few.len() as f64 >= 0.75) || told(a).intersection(&told(b)).count() > 2
}

/// Only the owner can do these, so nothing an agent wrote finishes them.
fn by_hand(title: &str) -> bool {
    let first = cut(title).next().unwrap_or_default();
    ["call", "phone", "ring", "meet", "visit", "talk", "pay"].contains(&first.as_str())
}

/// `made`: "agreement" or "invoice" when the written mail is the one made after a yes. `pulse`: the body of GET /pulse.
/// None: only its time is known.
pub fn of(title: &str, mail: bool, made: Option<&str>, project: Option<&str>, pulse: &Value) -> Option<Ready> {
    let list = |k: &str| pulse[k].as_array().into_iter().flatten();
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned();
    let own = told(title);
    let at = |n: &Value, mission: bool| Some(format!("#/{}/{}", if mission { "agents/m" } else { "c" }, crate::jarvis::encode(n["id"].as_str()?)));
    if let Some(n) = list("needs_you").chain(list("replies")).find(|n| matches!(n["kind"].as_str(), Some("reply" | "question")) && told(&format!("{} {}", text(n, "title"), text(n, "reason"))).intersection(&own).count() > 1) {
        return Some(Ready { is: Is::Asked, href: at(n, n["mission"] == true) });
    }
    if mail {
        let is = match made {
            Some("agreement") => Is::Agreement,
            Some("invoice") => Is::Invoice,
            _ => Is::Mail,
        };
        return Some(Ready { is, href: None });
    }
    let project = project.filter(|_| !by_hand(title))?;
    let now = pulse["now"].as_i64().unwrap_or(0);
    let fresh = |w: &&Value| w["state"] == "running" || now - w["ended"].as_i64().unwrap_or(0) < FRESH;
    // The owner answered a question about it and an agent went on with the answer: that agent's work is this step's, whatever it is called.
    let next: Vec<&str> = list("answers").filter(|a| told(&format!("{} {}", text(a, "title"), text(a, "question"))).intersection(&own).count() > 1).filter_map(|a| a["next"].as_str()).collect();
    if let Some(w) = list("work").filter(|w| w["id"].as_str().is_some_and(|id| next.contains(&id))).filter(fresh).max_by_key(|w| (w["state"] == "running", w["ended"].as_i64())) {
        return Some(Ready { is: if w["state"] == "running" { Is::Busy } else { Is::Agent }, href: at(w, true) });
    }
    let mine = |w: &&Value| w["project"] == project && same_work(&text(w, "title"), title);
    // The newest word on it counts: started again, it is not finished.
    let w = list("work").filter(mine).filter(fresh).max_by_key(|w| (w["state"] == "running", w["ended"].as_i64()))?;
    Some(Ready { is: if w["state"] == "running" { Is::Busy } else { Is::Agent }, href: at(w, true) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_and_the_ask_bar_say_the_same_of_a_step() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/ui/ready-cases.json")).unwrap();
        assert!(cases.len() > 6);
        for c in cases {
            let got = of(c["title"].as_str().unwrap(), c["mail"] == true, c["collect"].as_str(), c["project"].as_str(), &c["pulse"]);
            let is = got.as_ref().map_or("", |r| r.is.name());
            assert_eq!(is, c["is"], "{}", c["what"]);
            assert_eq!(got.and_then(|r| r.href).as_deref(), c["href"].as_str(), "{}", c["what"]);
        }
    }
}
