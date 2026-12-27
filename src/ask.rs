//! The question an agent asks its owner, whole and with the answers it offers.
//! `ui/lib/question.js` finds a question at the end of a text by the same rules.

use crate::plan::{plainly, without_notes};
use serde_json::Value;

/// The longest question that is passed on.
const MAX: usize = 2000;
const MAX_CHOICE: usize = 200;
const MAX_CHOICES: usize = 8;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub text: String,
    pub choices: Vec<String>,
}

impl Asked {
    /// Every word through `hide` first, so that a cut can never leave half a password.
    pub fn tidy(self, hide: impl Fn(&str) -> String) -> Asked {
        let cut = |s: String, max: usize| match s.char_indices().nth(max) {
            Some(_) => s.chars().take(max - 1).chain(['…']).collect(),
            None => s,
        };
        Asked { text: cut(hide(&self.text), MAX), choices: self.choices.iter().map(|c| cut(hide(c), MAX_CHOICE)).collect() }
    }
}

/// What a call of `AskUserQuestion` asks. Several questions become one numbered text with their
/// answers under them, because one tap can answer only one.
pub fn in_call(input: &Value) -> Option<Asked> {
    let all: Vec<Asked> = input
        .get("questions")?
        .as_array()?
        .iter()
        .filter_map(|q| {
            let text = q.get("question")?.as_str()?.trim();
            let label = |o: &Value| o.as_str().or_else(|| o.get("label")?.as_str()).map(|l| l.trim().to_owned()).filter(|l| !l.is_empty());
            let choices = q.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(label).take(MAX_CHOICES).collect();
            (!text.is_empty()).then(|| Asked { text: text.to_owned(), choices })
        })
        .collect();
    match all.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        many => {
            let lines = many.iter().enumerate().flat_map(|(n, a)| std::iter::once(format!("{}. {}", n + 1, a.text)).chain(a.choices.iter().map(|c| format!("- {c}"))));
            Some(Asked { text: lines.collect::<Vec<_>>().join("\n"), choices: vec![] })
        }
    }
}

/// The words of a list item: `- a`, `2. a`, `b) a`, `(C) a`.
fn item(line: &str) -> Option<&str> {
    let t = line.trim();
    let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = if let Some(r) = t.strip_prefix(['-', '*', '+']) {
        r
    } else if digits > 0 {
        t[digits..].strip_prefix(['.', ')'])?
    } else {
        t.strip_prefix('(').unwrap_or(t).strip_prefix(|c: char| matches!(c, 'A'..='D' | 'a'..='d'))?.strip_prefix(['.', ')'])?
    };
    (rest.starts_with(char::is_whitespace) && !rest.trim().is_empty()).then(|| rest.trim())
}

/// Without ``` blocks. One that was never closed goes on to the end.
fn without_code(text: &str) -> String {
    text.split("```").step_by(2).collect()
}

/// Plain words: no links, bold, code marks or `*slanted*` words.
fn words(text: &str) -> String {
    let t = plainly(&without_notes(text, true));
    let c: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < c.len() {
        let opens = c[i] == '*' && (i == 0 || matches!(c[i - 1], ' ' | '(')) && c.get(i + 1).is_some_and(|n| !matches!(n, ' ' | '*'));
        let end = opens.then(|| (i + 2..c.len()).find(|n| c[*n] == '*')).flatten();
        match end.filter(|e| c.get(e + 1).map_or(true, |n| matches!(n, ' ' | ')' | '.' | ',' | ';' | ':' | '!' | '?'))) {
            Some(e) => {
                out.extend(&c[i + 1..e]);
                i = e + 1;
            }
            None => {
                out.push(c[i]);
                i += 1;
            }
        }
    }
    out
}

fn asks(text: &str) -> bool {
    let t = text.strip_suffix(':').unwrap_or(text);
    t.trim_end_matches(['"', '”', '’', '\'', ')', ']']).ends_with('?')
}

fn heading(line: &str) -> bool {
    let t = line.trim_start();
    let rest = t.trim_start_matches('#');
    (1..=6).contains(&(t.len() - rest.len())) && rest.starts_with(char::is_whitespace)
}

/// The question a text ends with, if the last thing in it is one, and the list it lets you choose from.
pub fn at_end(text: &str) -> Option<Asked> {
    let bare = without_code(text);
    let lines: Vec<&str> = bare.trim_end().lines().map(str::trim_end).collect();
    let empty = |n: usize| lines[n].trim().is_empty();
    let mut choices = Vec::new();
    // Everything from `i` on is read.
    let mut i = lines.len();
    while i > 0 {
        match item(lines[i - 1]) {
            Some(c) => choices.push(words(c)),
            None if empty(i - 1) && !choices.is_empty() => {}
            None => break,
        }
        i -= 1;
    }
    choices.reverse();
    while i > 0 && empty(i - 1) {
        i -= 1;
    }
    // A list of questions is itself the question; the line that leads into it belongs to it.
    if !choices.is_empty() && choices.iter().all(|c| c.ends_with('?')) {
        let lead = (i > 0 && lines[i - 1].ends_with(':')).then(|| words(lines[i - 1]));
        let list = choices.iter().enumerate().map(|(n, c)| format!("{}. {c}", n + 1));
        return Some(Asked { text: lead.into_iter().chain(list).collect::<Vec<_>>().join("\n"), choices: vec![] });
    }
    let end = i;
    let mut from = end.checked_sub(1)?;
    while from > 0 && !empty(from - 1) && !heading(lines[from - 1]) && item(lines[from - 1]).is_none() {
        from -= 1;
    }
    let para = lines[from..end].join(" ");
    let para = para.trim_start();
    let para = words(if heading(para) { para.trim_start_matches('#') } else { para.strip_prefix('>').unwrap_or(para) });
    if !(2..=MAX_CHOICES).contains(&choices.len()) {
        choices.clear();
    }
    asks(&para).then_some(Asked { text: para, choices })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asked(text: &str, choices: &[&str]) -> Option<Asked> {
        Some(Asked { text: text.into(), choices: choices.iter().map(|c| c.to_string()).collect() })
    }

    /// The same texts as in tests/ui/answer.test.mjs.
    #[test]
    fn only_what_is_asked_last_is_a_question() {
        assert_eq!(at_end("Done, it is in notes.md.\n\nWhich day should it name?\n\n- Tuesday 22\n- **Wednesday** 23"), asked("Which day should it name?", &["Tuesday 22", "Wednesday 23"]));
        assert_eq!(at_end("It is ready. Do you want to\nread it first?"), asked("It is ready. Do you want to read it first?", &[]));
        assert_eq!(at_end("Two things:\r\n\r\n1. Which day?\r\n2. Which shop?"), asked("Two things:\n1. Which day?\n2. Which shop?", &[]));
        assert_eq!(at_end("## Write the notice\n\nReady.\n\nWhich day?\n- Monday\n- Tuesday"), asked("Which day?", &["Monday", "Tuesday"]));
        for no in ["All done.", "Why? Because it broke.", "Is it safe?\n\nYes, I checked it.", "", "```\nreally?\n```", "- one\n- two", "\n\n"] {
            assert_eq!(at_end(no), None, "{no:?}");
        }
    }

    #[test]
    fn marks_and_odd_lists() {
        assert_eq!(at_end("### *Which shop* is first?\n(a) The `harbour` one\nb) [The mill](https://a.example)"), asked("Which shop is first?", &["The harbour one", "The mill"]));
        assert_eq!(at_end("> \"Now, or later?\"\n- Now"), asked("\"Now, or later?\"", &[]), "one item is no choice");
        assert_eq!(at_end("- a\n- b\nShall I go on?").unwrap().text, "Shall I go on?");
        assert_eq!(at_end("Go on? ```\nnever closed").unwrap().text, "Go on?");
    }

    #[test]
    fn a_call_comes_whole_and_masked() {
        let long = format!("{} Blue or red?", "é".repeat(400));
        assert_eq!(in_call(&json!({"questions": [{"question": long, "options": [{"label": "Blue"}, "Red", {"no": 1}]}]})), asked(&long, &["Blue", "Red"]));
        assert_eq!(in_call(&json!({"questions": [{"question": "Which day?", "options": [{"label": "Monday"}]}, {"question": "Which shop?"}]})), asked("1. Which day?\n- Monday\n2. Which shop?", &[]));
        assert!(in_call(&json!({"questions": []})).is_none() && in_call(&json!({})).is_none());
        let a = Asked { text: format!("{}SECRET", "x".repeat(1996)), choices: vec!["SECRET".into()] }.tidy(|s| s.replace("SECRET", "[hidden]"));
        assert_eq!((a.text.chars().count(), a.text.ends_with("[hi…"), a.choices[0].as_str()), (2000, true, "[hidden]"));
        assert!(!a.text.contains("SEC"));
    }
}
