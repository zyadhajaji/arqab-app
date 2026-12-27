//! What came out of a job, in one sentence. One rule, kept here: `/swarm`, a chat and what grew from it send the line, and every
//! page and the ask bar show that line as it is.
//!
//! It is the sentence that answers the job. A heading is none, and neither is a line quoted from a file or a list of what was
//! read. When nothing in the text answers it, it says so.

/// When nothing it wrote answers the job.
pub const NONE: &str = "No outcome written";
const LONGEST: usize = 180;

/// What the words over a passage say about it.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The answer itself: "Outcome", "What I found".
    Answer,
    Text,
    /// What it read, quotes, what comes next: never the outcome.
    Aside,
}

fn part_of(head: &str) -> Part {
    let h = head.to_lowercase();
    let h = h.trim_matches(|c: char| !c.is_alphanumeric());
    let starts = |all: &[&str]| all.iter().any(|w| h.strip_prefix(w).is_some_and(|r| !r.starts_with(char::is_alphanumeric)));
    if starts(&["outcome", "result", "results", "answer", "the answer", "in short", "short answer", "summary", "conclusion", "what i found", "findings", "found", "recommendation", "my advice", "done", "what changed", "what i changed", "what i did", "tl;dr", "verdict"]) {
        Part::Answer
    } else if starts(&["what the files say", "the files say", "what i read", "i read", "what it read", "read", "files", "files read", "source", "sources", "evidence", "quotes", "from the files", "what i looked at", "what i checked", "how i checked it", "how you can check it", "next", "next move", "next step", "next steps", "what is next", "what next", "still open", "open", "open questions", "to do", "todo", "not tested", "untested", "notes", "details", "the job", "the task", "the question", "question"]) {
        Part::Aside
    } else {
        Part::Text
    }
}

/// Without "(`README.md`, line 3)" at its end, and whether that was there.
fn without_source(line: &str) -> (&str, bool) {
    let t = line.trim_end();
    let bare = t.trim_end_matches('.');
    let Some(at) = bare.strip_suffix(')').and_then(|b| b.rfind('(')) else { return (t, false) };
    let inside = bare[at + 1..bare.len() - 1].replace('`', "");
    let name = inside.split([',', ':']).next().unwrap_or("").trim();
    let file = name.rsplit_once('.').is_some_and(|(a, b)| !a.is_empty() && !name.contains(' ') && (1..=5).contains(&b.len()) && b.chars().all(char::is_alphanumeric));
    if file { (bare[..at].trim_end(), true) } else { (t, false) }
}

/// The words of a list line, or None for another line.
fn item(line: &str) -> Option<&str> {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = if (1..4).contains(&digits) { line[digits..].strip_prefix(['.', ')'])? } else { line.strip_prefix(['-', '*', '+'])? };
    rest.starts_with(' ').then(|| rest.trim())
}

/// The sentences of a line. "1.5" and "README.md" do not end one.
fn sentences(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    for (i, c) in line.char_indices() {
        let end = i + c.len_utf8();
        if matches!(c, '.' | '!' | '?') && line[end..].starts_with(' ') {
            out.push(line[from..end].trim());
            from = end;
        }
    }
    out.push(line[from..].trim());
    out.retain(|s| !s.is_empty());
    out
}

/// Only says what it is about to do or did on the way there.
fn on_the_way(s: &str) -> bool {
    let l = s.to_lowercase();
    ["i read ", "i looked ", "i'll ", "i\u{2019}ll ", "i will ", "let me ", "first, ", "here is ", "here are ", "here's ", "here\u{2019}s ", "below ", "this is the demo", "based on "].iter().any(|w| l.starts_with(w))
}

fn quoted(s: &str) -> bool {
    let end = s.trim_end_matches(['.', ',']);
    (s.starts_with('"') && end.ends_with('"')) || (s.starts_with('\u{201c}') && end.ends_with('\u{201d}'))
}

/// The outcome itself, or None. `title`: the name of the job, which says nothing when it is repeated.
fn sentence(text: &str, title: &str) -> Option<String> {
    let plain = |s: &str| crate::plan::plainly(s).replace('`', "").trim().to_owned();
    let same = |s: &str| s.trim_end_matches(['.', ':', '?', '!']).eq_ignore_ascii_case(title.trim().trim_end_matches(['.', ':', '?', '!']));
    let (mut code, mut head, mut lead) = (false, Part::Text, None::<Part>);
    let mut second = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
            continue;
        }
        if code || line.starts_with(['|', '<', '>']) || !line.chars().any(char::is_alphanumeric) {
            continue;
        }
        let bold = line.strip_prefix("**").and_then(|l| l.strip_suffix("**")).is_some_and(|l| !l.contains("**") && !l.ends_with(['.', '!', '?']));
        if line.starts_with('#') || bold {
            let words = plain(line.trim_start_matches('#').trim_matches(['*', ' ']));
            (head, lead) = (part_of(&words), None);
            continue;
        }
        let listed = item(line);
        let words = plain(listed.unwrap_or(line));
        if words.ends_with(':') {
            lead = Some(part_of(&words));
            continue;
        }
        let mut part = lead.unwrap_or(head);
        if listed.is_none() && lead == Some(Part::Aside) {
            // "What I read first:" ends where its list ends; the text after it is the page's own again.
            (lead, part) = (None, head);
        }
        let (words, source) = without_source(&words);
        let mut words = words.trim().to_owned();
        // "Outcome: eleven left."
        if let Some((a, b)) = words.clone().split_once(": ") {
            if a.len() < 24 && part_of(a) == Part::Answer {
                (words, part) = (b.trim().to_owned(), Part::Answer);
            }
        }
        if part == Part::Aside || quoted(&words) || (source && listed.is_some() && part != Part::Answer) {
            continue;
        }
        let Some(s) = sentences(&words).into_iter().find(|s| s.split_whitespace().count() > 1 && !s.ends_with('?') && !same(s) && !on_the_way(s)) else { continue };
        if part == Part::Answer {
            return Some(s.to_owned());
        }
        second.get_or_insert_with(|| s.to_owned());
    }
    second
}

/// The one line every page shows. A job that ended with a question to the owner says the question.
pub fn line(text: &str, title: &str) -> String {
    let clip = |s: &str| match s.char_indices().nth(LONGEST) {
        Some((i, _)) => format!("{}\u{2026}", s[..i].trim_end()),
        None => s.to_owned(),
    };
    // A line that was made here already.
    if text.starts_with("Asked: ") && !text.contains('\n') {
        return clip(text);
    }
    if let Some(q) = crate::ask::at_end(text) {
        return clip(&format!("Asked: {}", q.text.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    let Some(s) = sentence(text, title) else { return NONE.to_owned() };
    let s = clip(&(s.chars().take(1).flat_map(char::to_uppercase).collect::<String>() + &s.chars().skip(1).collect::<String>()));
    let end = if s.ends_with(['.', '!', '\u{2026}']) { "" } else { "." };
    format!("{s}{end}")
}

/// Whether it finished the job: it says an outcome and does not end with a question to the owner.
pub fn answers(text: &str, title: &str) -> bool {
    crate::ask::at_end(text).is_none() && line(text, title) != NONE
}

/// The name of a job without what a second go added to it: "Winter hours, with your answer" is still "Winter hours".
pub fn job_of(title: &str) -> &str {
    let mut t = title.trim();
    // What was answered stands after the mark: "Winter hours, carried on: From today".
    if let Some(i) = [", with your answer: ", ", carried on: "].iter().filter_map(|e| t.find(e).map(|i| i + e.len() - 2)).min() {
        t = &t[..i];
    }
    while let Some(s) = [", with your answer", ", carried on", ", again"].iter().find_map(|e| t.strip_suffix(e)) {
        t = s.trim_end();
    }
    t.trim_end_matches(['?', '.', '!', ':'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outcome_is_the_sentence_that_answers_the_job() {
        for (text, want) in [
            ("## A printed label keeps them\n\nEvery bakery that printed a label stayed. Eleven left.\n\n## Next move\n\nWrite to them.", "Every bakery that printed a label stayed."),
            ("**Outcome**\n\nEleven left. The rest stayed.", "Eleven left."),
            ("I read three files.\n\nThe shop needs one invoice.", "The shop needs one invoice."),
            ("The files name two prices.\n\nOutcome: the guild pays \u{20ac}1,200 a month.", "The guild pays \u{20ac}1,200 a month."),
            ("**What I found:**\n1. **Eleven** left. More", "Eleven left."),
            ("What I found:\n\n- Orders close at 16:00. (`README.md`, line 3)", "Orders close at 16:00."),
            ("## Why\n\nI added a section to `README.md` in my own copy. The change is untested.\n\nWhat I read first:\n\n- Shop and rental site. (`README.md`, line 3)", "I added a section to README.md in my own copy."),
            ("What I read:\n\n- One. (`a.md`, line 1)\n\nThe price is 1.5 times too low.", "The price is 1.5 times too low."),
            ("```\ncode here\n```\n**Eleven left.**", "Eleven left."),
            ("Two drafts are ready.\n\nWhich one goes out?\n\n- The first\n- The second", "Asked: Which one goes out?"),
        ] {
            assert_eq!(line(text, "Why"), want, "{text}");
            assert_eq!(line(want, "Why"), want, "said again it stays the same");
        }
    }

    #[test]
    fn a_heading_or_a_quote_is_no_outcome() {
        for text in [
            "",
            "## Only\n\n### Headings",
            "Why",
            "## Why\n\nWhat the files say:\n\n- The order desk for small bakeries. (`README.md`, line 3)\n- Orders close at 16:00. (`rules.md`, line 9)\n\n## Next move\n\nRead these lines and decide.\n\nThis is the demo: a script wrote this.",
            "- The order desk for small bakeries. (`README.md`, line 3)",
            "> The order desk for small bakeries.\n> It opens at 6.",
            "\u{201c}The order desk for small bakeries.\u{201d}",
            "| a | b |\n|---|---|\n| one two | three |",
        ] {
            assert_eq!(line(text, "Why"), NONE, "{text}");
        }
    }

    #[test]
    fn only_an_outcome_finishes_a_job() {
        assert!(answers("The mail is written.", "Why"));
        assert!(!answers("## Why\n\nWhat the files say:\n\n- One line. (`a.md`, line 1)", "Why"));
        assert!(!answers("Two drafts are ready.\n\nWhich one goes out?\n\n- The first\n- The second", "Why"));
    }

    #[test]
    fn a_second_go_is_the_same_job() {
        for t in ["Which mail goes out on day 10?", "Which mail goes out on day 10, with your answer", "Which mail goes out on day 10, with your answer, again", "Which mail goes out on day 10, carried on: The short one", "Which mail goes out on day 10, with your answer: The short one, again"] {
            assert_eq!(job_of(t), "Which mail goes out on day 10");
        }
    }
}
