//! What a tool call does, in words for someone who does not program.
//!
//! Rules only, no model: the tool, the description the agent gave it, file names, commands
//! that are widely known. What the rules do not recognise is said in fewer words, never
//! guessed. Everything goes through `hide` before it is taken apart and `short` at the end.

use super::{hide, short, MASK};
use serde::Serialize;
use serde_json::Value;

/// What the web app shows for an agent or an event.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Doing {
    pub verb: String,
    pub text: String,
    pub object: Option<String>,
    /// read|write|run|test|browse|look|search|think|wait|message
    pub kind: &'static str,
    /// When it began; the page counts from there.
    pub since: Option<i64>,
    /// Where the picture it took or read can be fetched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

impl Doing {
    /// `verb` and what comes after it.
    pub fn new(kind: &'static str, verb: &str, rest: &str, since: Option<i64>) -> Doing {
        let text = if rest.is_empty() { verb.to_owned() } else { format!("{verb} {rest}") };
        // "Looking at" "a picture", not "Looking" "at a picture".
        let (small, object) = match rest.split_once(' ') {
            Some((w, o)) if matches!(w, "at" | "for" | "through" | "in" | "on" | "up" | "to") => (Some(w), o),
            _ => (None, rest),
        };
        let verb = small.map_or(verb.to_owned(), |w| format!("{verb} {w}"));
        Doing { verb, text, object: (!object.is_empty()).then(|| object.to_owned()), kind, since, image: None }
    }
}

/// One thing an agent does, as an order: "read money.rs".
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Act {
    pub kind: &'static str,
    verb: String,
    rest: String,
    /// The same with a second verb changed: "read the test and see how" -> "… and seeing how".
    ongoing: Option<String>,
    /// Nothing was recognised beyond "it runs something".
    pub vague: bool,
}

fn act(kind: &'static str, verb: &str, rest: impl AsRef<str>) -> Act {
    Act { kind, verb: verb.into(), rest: short(rest.as_ref(), 100), ongoing: None, vague: false }
}

impl Act {
    pub fn doing(&self, since: Option<i64>) -> Doing {
        Doing::new(self.kind, &capital(&ing(&self.verb)), self.ongoing.as_ref().unwrap_or(&self.rest), since)
    }

    /// "reading money.rs"
    pub fn going(&self) -> String {
        format!("{} {}", ing(&self.verb), self.ongoing.as_ref().unwrap_or(&self.rest)).trim_end().to_owned()
    }

    /// "read money.rs"
    pub fn order(&self) -> String {
        format!("{} {}", self.verb, self.rest).trim_end().to_owned()
    }
}

// ---------- words ----------

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Verbs a description may start with. Those after the bar are often nouns too.
const VERBS: &str = "add adjust align allow analyse analyze append apply ask assemble attach bake begin bring browse bundle capture change choose clean clear click close collect combine compare compile compute confirm connect consolidate convert create debug decide decode define delete deliver describe detect determine diagnose disable discover dismiss download drag draw drop edit emulate enable enter estimate evaluate examine exercise expand explain explore extract fetch fill find finish focus follow gather generate get give go grab grep handle identify implement import improve inject inspect install integrate investigate keep kill launch learn let locate make measure merge migrate modify move navigate normalize open optimise optimize organise organize outline overwrite pack parse peek pick place prepare preview produce prove provide publish pull push put re-run reach read rebuild recheck record recreate redo reduce refine refresh regenerate reinstall reload remove rename render reopen replace reproduce rerun reset resize resolve restart restore retake retry revert rewrite save scan scroll see select send set simplify simulate skim snapshot sort split start stop strip submit summarise summarize survey switch sync tail take tell tidy time trace track translate trim try tune turn type understand undo uninstall unpack update upload use validate verify view wait warm watch wire write zoom | benchmark build check commit copy count deploy diff dump format fix hash help lint list load log look map plan play poll post probe profile query review run sample score search show smoke-test stage step stress stub test";

fn is_verb(w: &str) -> bool {
    VERBS.split(' ').any(|v| v == w && v != "|")
}

fn often_a_noun(w: &str) -> bool {
    VERBS.split('|').nth(1).is_some_and(|l| l.split(' ').any(|v| v == w))
}

/// "read" -> "reading"
fn ing(verb: &str) -> String {
    const DOUBLED: &str = " run get set put stop cut grep map scan drop plan trim strip swap log tag submit commit step debug skim split let begin re-run rerun reset zip ";
    if verb == "tie" || verb == "die" {
        return format!("{}ying", &verb[..1]);
    }
    if DOUBLED.contains(&format!(" {verb} ")) {
        return format!("{verb}{}ing", verb.chars().last().unwrap_or_default());
    }
    match verb.strip_suffix('e') {
        Some(stem) if !stem.ends_with(['e', 'o', 'y']) => format!("{stem}ing"),
        _ => format!("{verb}ing"),
    }
}

/// What the agent said its call is for: "Read the test and see how the agents are doing".
fn described(d: &str) -> Option<Act> {
    let d = short(d.trim().trim_end_matches('.'), 100);
    // Code or a path in there says nothing to the owner.
    if d.chars().any(|c| matches!(c, '\\' | '{' | '}' | '<' | '>' | '$' | '|' | '=' | '`')) || d.contains("::") || d.contains(MASK) || d.split(' ').any(|w| w.matches('/').count() > 1) {
        return None;
    }
    let mut words = d.split(' ');
    let first = words.next()?.to_lowercase();
    // "Opens the Filters menu"
    let first = if is_verb(&first) { first } else { first.strip_suffix('s').filter(|v| is_verb(v)).or_else(|| first.strip_suffix("es").filter(|v| is_verb(v)))?.to_owned() };
    let rest: Vec<&str> = words.collect();
    let mut out = Vec::with_capacity(rest.len());
    for (i, w) in rest.iter().enumerate() {
        let after = i > 0 && (matches!(rest[i - 1], "and" | "then") || rest[i - 1].ends_with(','));
        let next = rest.get(i + 1).copied().unwrap_or("");
        let leads = ["the", "a", "an", "my", "its", "their", "it", "them", "what", "how", "why", "which", "whether", "if", "for", "at", "all", "every", "each"].contains(&next);
        // "read the test and see how …": the second verb changes too.
        out.push(if after && is_verb(w) && (leads || !often_a_noun(w)) && !matches!(*w, "time" | "use" | "change" | "record" | "start" | "import") { Verb(w) } else { Word(w) });
    }
    let kind = kind_of(&first);
    let ongoing = out.iter().map(|p| match p { Verb(w) => ing(w), Word(w) => (*w).to_owned() }).collect::<Vec<_>>().join(" ");
    Some(Act { kind, verb: first, rest: rest.join(" "), ongoing: Some(ongoing), vague: false })
}

enum Part<'a> {
    Verb(&'a str),
    Word(&'a str),
}
use Part::{Verb, Word};

fn kind_of(verb: &str) -> &'static str {
    match verb {
        "read" | "learn" | "review" | "skim" | "examine" | "understand" | "study" | "list" | "tail" | "check" | "confirm" | "inspect" | "compare" | "count" | "measure" => "read",
        "write" | "edit" | "fix" | "add" | "update" | "rename" | "replace" | "create" | "rewrite" | "change" | "remove" | "save" | "tidy" | "implement" | "apply" | "delete" | "copy" | "move" | "commit" => "write",
        "wait" | "poll" => "wait",
        "test" | "verify" | "smoke-test" | "validate" => "test",
        "search" | "find" | "locate" | "grep" | "survey" | "explore" | "look" | "discover" => "search",
        "view" | "see" | "watch" => "look",
        "ask" | "tell" | "send" => "message",
        _ => "run",
    }
}

/// "a, b and 3 more"
fn join(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

// ---------- names ----------

const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "avif", "svg"];
const ENDINGS: [&str; 52] = [
    "rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "md", "json", "jsonl", "toml", "css", "html", "txt", "log", "yml", "yaml", "png", "jpg", "jpeg", "webp", "gif", "svg", "avif", "sh", "ps1", "sqlite", "db", "csv", "glb", "blend", "pdf", "docx", "xlsx", "pptx", "mp4", "mp3", "wav", "ico", "lock", "xml", "sql", "go", "java", "c", "h", "cpp", "output", "vue", "webmanifest", "onnx",
];

fn ending(name: &str) -> Option<String> {
    let (stem, e) = name.rsplit_once('.')?;
    let e = e.to_ascii_lowercase();
    (!stem.is_empty() && ENDINGS.contains(&e.as_str())).then_some(e)
}

/// Letters and digits in turn, like the ids of chats and jobs.
fn random(stem: &str) -> bool {
    stem.split(['-', '_', '.']).any(|p| p.len() >= 8 && p.bytes().filter(u8::is_ascii_digit).count() >= 2 && p.bytes().zip(p.bytes().skip(1)).filter(|(a, b)| a.is_ascii_digit() != b.is_ascii_digit()).count() >= 3)
}

/// How a file or folder is called in a sentence. None when its name says nothing.
fn named(path: &str) -> Option<String> {
    let path = path.trim_matches(|c| matches!(c, '"' | '\'' | ',' | ';' | ')' | '(')).replace('\\', "/");
    let path = path.trim_end_matches('/');
    if path.is_empty() || path.contains(MASK) || path.starts_with("/dev/") || path.starts_with('-') || path == ".." {
        return None;
    }
    let mut parts = path.rsplit('/').filter(|p| !p.is_empty() && *p != ".");
    let Some(name) = parts.next() else { return Some("this folder".into()) };
    let folder = parts.next().filter(|p| !odd(p) && !p.ends_with(':') && !random(p) && p.len() > 1);
    let end = ending(name);
    if odd(name) {
        // shots/*.png, $dir/x.rs
        let what = match end.as_deref() {
            Some(e) if PICTURES.contains(&e) => "pictures",
            _ if name.contains('*') => "files",
            _ => return None,
        };
        return Some(folder.map_or(what.to_owned(), |f| format!("{what} in {f}")));
    }
    let Some(end) = end else {
        if name.starts_with('.') || name.contains('.') {
            return (name.len() < 40).then(|| name.to_owned());
        }
        return match name {
            n if (n.len() == 2 && n.ends_with(':') || n.len() == 1 && path.starts_with('/')) && n.starts_with(|c: char| c.is_ascii_alphabetic()) => Some(format!("drive {}", n.trim_end_matches(':').to_uppercase())),
            n if random(n) => Some("a work folder".into()),
            n if n.len() > 1 && n.len() < 40 && n.chars().any(char::is_alphabetic) => Some(format!("the {n} folder")),
            _ => None,
        };
    };
    let stem = &name[..name.len() - end.len() - 1];
    let words = || stem.split(['-', '_', '.', ' ']).filter(|w| w.len() > 1 && !w.bytes().any(|b| b.is_ascii_digit())).collect::<Vec<_>>().join(" ");
    if path.contains("/tool-results/") {
        return Some("a saved result".into());
    }
    if end == "output" || path.contains("/tasks/") {
        return Some("a background job's output".into());
    }
    if PICTURES.contains(&end.as_str()) {
        let low = path.to_lowercase();
        let shot = ["shot", "screen"].iter().any(|w| low.contains(w));
        let words = words().split(' ').filter(|w| !matches!(*w, "shot" | "screenshot" | "screen" | "shots")).collect::<Vec<_>>().join(" ");
        let what = if shot { "a screenshot" } else { "a picture" };
        return Some(if words.is_empty() { what.into() } else if shot { format!("{what} of {words}") } else { format!("{what} ({words})") });
    }
    match (name, end.as_str()) {
        ("SKILL.md", _) => return Some(folder.map_or("a skill".into(), |f| format!("the {f} skill"))),
        ("README.md", _) => return Some(folder.map_or("the README".into(), |f| format!("the README of {f}"))),
        ("Cargo.toml" | "package.json", _) => return Some("the project settings".into()),
        (_, "jsonl") if random(stem) => return Some("a chat's log".into()),
        (_, "log") => return Some(if words().is_empty() { "a log".into() } else { format!("the {} log", words()) }),
        _ => {}
    }
    if random(stem) {
        return Some(match end.as_str() { "md" | "txt" => "a note", "json" | "jsonl" | "csv" => "a data file", _ => "a file" }.into());
    }
    let code = matches!(end.as_str(), "rs" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "py" | "sh");
    let about: Vec<&str> = stem.split(['-', '_', '.']).collect();
    if code && (about.iter().any(|w| matches!(*w, "test" | "tests" | "spec")) || matches!(folder, Some("tests" | "test"))) {
        let about = about.into_iter().filter(|w| !matches!(*w, "test" | "tests" | "spec")).collect::<Vec<_>>().join(" ");
        return Some(if about.is_empty() { "the tests".into() } else { format!("the {about} test") });
    }
    (name.chars().count() < 50).then(|| name.to_owned())
}

/// Holds a variable or a wildcard, so it is no name.
fn odd(s: &str) -> bool {
    s.contains(['$', '*', '{', '}', '?', '%', '`', '(', '[', '<', '>', '|', '@', '!', '='])
}

fn names<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in paths.filter_map(named) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// "github.com", or this computer.
fn place(url: &str) -> Option<String> {
    let u = url.trim_matches(['"', '\'']);
    let u = u.split_once("://").map_or(u, |x| x.1);
    let host = u.split(['/', '?', '#']).next()?.rsplit('@').next()?.trim_start_matches("www.");
    let bare = host.split(':').next()?;
    if matches!(bare, "localhost" | "127.0.0.1" | "0.0.0.0" | "[") {
        return Some("the app on this PC".into());
    }
    (bare.contains('.') && !odd(bare) && bare.len() < 60).then(|| bare.to_owned())
}

/// A search term, when it is one plain word or phrase.
fn term(p: &str) -> Option<String> {
    let p = p.replace("\\b", "").replace("\\.", ".").replace("\\(", "").replace('^', "");
    let p = p.trim_matches(|c| matches!(c, '"' | '\'' | ' ' | ':' | '(' | '='));
    let plain = p.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.'));
    (plain && p.len() >= 3 && p.len() <= 40).then(|| format!("for \u{201c}{p}\u{201d}"))
}

// ---------- tools ----------

/// What this call does.
pub(super) fn of(tool: &str, input: &Value) -> Act {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let file = || s("file_path").or_else(|| s("notebook_path")).or_else(|| s("path")).and_then(named);
    let or = |o: Option<String>, else_: &str| o.unwrap_or_else(|| else_.to_owned());
    let quote = |t: &str| format!("\u{201c}{}\u{201d}", short(t, 70));
    match tool {
        "Bash" | "PowerShell" => {
            let seen = command(s("command").unwrap_or(""), tool == "PowerShell");
            // The agent's own words say why, the command only what; the command still knows the kind.
            match s("description").and_then(described) {
                Some(mut d) => {
                    if d.kind == "run" && !seen.vague {
                        d.kind = seen.kind;
                    }
                    d
                }
                None => seen,
            }
        }
        "Read" => {
            let path = s("file_path").unwrap_or("");
            let picture = ending(path.rsplit(['/', '\\']).next().unwrap_or("")).is_some_and(|e| e != "svg" && PICTURES.contains(&e.as_str()));
            if picture { act("look", "look", format!("at {}", or(file(), "a picture"))) } else { act("read", "read", or(file(), "a file")) }
        }
        "Write" => act("write", "write", or(file(), "a file")),
        "Edit" | "MultiEdit" | "NotebookEdit" => act("write", "edit", or(file(), "a file")),
        "Grep" => {
            let place = s("path").and_then(named).unwrap_or_else(|| "the files".into());
            act("search", "search", format!("{place} {}", s("pattern").and_then(term).unwrap_or_default()).trim())
        }
        "Glob" => act("search", "look", format!("for files{}", s("path").and_then(named).map(|p| format!(" in {p}")).unwrap_or_default())),
        "LS" => act("read", "look", format!("through {}", or(file(), "a folder"))),
        "WebFetch" => act("browse", "read", s("url").and_then(place).map_or("a web page".into(), |h| if h.starts_with("the app") { h } else { format!("a page on {h}") })),
        "WebSearch" => act("search", "search", format!("the web for {}", quote(s("query").unwrap_or("something")))),
        "Agent" | "Task" => act("message", "give", s("description").map_or("another agent a job".into(), |d| format!("another agent a job: {}", short(d, 70)))),
        "SendMessage" => act("message", "message", "another agent"),
        "SubagentHandback" | "StructuredOutput" => act("message", "hand", "in its report"),
        "SendUserFile" => {
            let files = input.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            act("message", "send", format!("you {}", Some(join(&names(files))).filter(|n| !n.is_empty()).unwrap_or_else(|| "a file".into())))
        }
        "AskUserQuestion" => act("wait", "ask", input.pointer("/questions/0/question").and_then(Value::as_str).map_or("you a question".into(), |q| format!("you: {}", short(q, 90)))),
        "ExitPlanMode" => act("wait", "show", "you its plan"),
        "EnterPlanMode" => act("think", "make", "a plan"),
        "TaskStop" | "KillShell" | "KillBash" => act("run", "stop", "a background job"),
        "TaskOutput" | "BashOutput" | "AgentOutput" => act("read", "check", "on a background job"),
        "Monitor" => act("wait", "keep", s("description").map_or("an eye on a background job".into(), |d| format!("an eye on: {}", short(d, 80)))),
        "ToolSearch" => act("search", "look", "for the right tool"),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet" => act("think", "update", "its to-do list"),
        "Skill" => act("read", "read", s("skill").map_or("a skill".into(), |k| format!("the {} skill", k.rsplit(':').next().unwrap_or(k)))),
        "EnterWorktree" => act("run", "make", "a separate copy of the project"),
        "ExitWorktree" => act("run", "leave", "its separate copy of the project"),
        "ScheduleWakeup" => act("wait", "set", "a timer to continue later"),
        _ if tool.contains("Claude_Browser") || tool.contains("claude-in-chrome") => browser(tool.rsplit("__").next().unwrap_or(tool), input),
        _ if tool.contains("computer-use") => match s("action_summary").and_then(described) {
            Some(d) => Act { kind: "look", ..d },
            None if tool.ends_with("screenshot") => act("look", "look", "at the screen"),
            None => act("run", "use", "a program on the screen"),
        },
        _ => other(tool.rsplit("__").next().unwrap_or(tool)),
    }
}

/// A tool nobody described here: its own name, when that is an order like `search_repositories`.
fn other(name: &str) -> Act {
    if name.ends_with("update_plan") {
        return act("think", "update", "its plan");
    }
    let words = name.replace(['_', '-'], " ").to_lowercase();
    match words.split_once(' ') {
        Some((v, rest)) if is_verb(v) => act(kind_of(v), v, rest),
        _ if words.chars().count() < 40 && words.contains(|c: char| c.is_alphabetic()) => act("run", "use", format!("a tool called {words}")),
        _ => vague(),
    }
}

fn vague() -> Act {
    Act { vague: true, ..act("run", "run", "a command") }
}

fn browser(name: &str, input: &Value) -> Act {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let one = |name: &str, i: &Value| -> (u8, Act) {
        let action = s(i, "action").unwrap_or_default();
        match name {
            "navigate" | "preview_start" if s(i, "url").is_some() => {
                let to = s(i, "url").unwrap_or_default();
                (5, if matches!(to.as_str(), "back" | "forward") { act("browse", "go", format!("{to} a page in the browser")) } else { act("browse", "open", format!("{} in the browser", place(&to).unwrap_or_else(|| "a page".into()))) })
            }
            "preview_start" => (5, act("browse", "open", "the app in the browser")),
            "preview_stop" | "tabs_close" | "tabs_close_mcp" => (1, act("browse", "close", "a page in the browser")),
            "preview_logs" | "read_console_messages" | "read_network_requests" => (2, act("browse", "check", "the page for errors")),
            "resize_window" => (1, act("browse", "try", "the page at another size")),
            "form_input" => (4, act("browse", "fill", "in a form on the page")),
            "computer" => match action.as_str() {
                "screenshot" | "zoom" => (3, act("look", "look", "at a screenshot of the page")),
                "wait" => (0, act("wait", "wait", "for the page")),
                "scroll" | "scroll_to" | "hover" => (1, act("browse", "look", "around the page")),
                _ => (4, match s(i, "action_summary").as_deref().and_then(described) {
                    Some(d) => Act { kind: "browse", ..d },
                    None if matches!(action.as_str(), "type" | "key") => act("browse", "type", "on the page"),
                    None => act("browse", "click", "on the page"),
                }),
            },
            "javascript_tool" | "find" | "read_page" | "get_page_text" => (2, act("browse", "check", "what the page shows")),
            "tabs_context" | "tabs_context_mcp" | "preview_list" | "tabs_select" | "tabs_create" | "tabs_create_mcp" => (0, act("browse", "use", "the browser")),
            _ => (0, act("browse", "use", "the browser")),
        }
    };
    if name != "browser_batch" {
        return one(name, input).1;
    }
    let mut best: Option<(u8, Act)> = None;
    for a in input.get("actions").and_then(Value::as_array).into_iter().flatten() {
        let step = one(a.get("name").and_then(Value::as_str).unwrap_or(""), a.get("input").unwrap_or(&Value::Null));
        if best.as_ref().is_none_or(|b| step.0 > b.0) {
            best = Some(step);
        }
    }
    best.map_or_else(|| act("browse", "use", "the browser"), |b| b.1)
}

// ---------- commands ----------

/// One command of a line, with how much it says about the whole.
struct Step {
    rank: u8,
    kind: &'static str,
    verb: &'static str,
    /// Goes before the names: "at", "for".
    lead: &'static str,
    names: Vec<String>,
    /// What to say when no name is known.
    bare: &'static str,
    vague: bool,
}

fn step(rank: u8, kind: &'static str, verb: &'static str, names: Vec<String>, bare: &'static str) -> Step {
    Step { rank, kind, verb, lead: "", names, bare, vague: false }
}

/// What a whole command line does: its weightiest step, with the names of all steps like it.
fn command(line: &str, ps: bool) -> Act {
    let head: String = line.chars().take(8000).collect();
    let line = hide(&head);
    let mut steps = Vec::new();
    read_line(&line, ps, 0, &mut steps);
    let Some(top) = steps.iter().map(|s| s.rank).max() else { return vague() };
    let Some(best) = steps.iter().find(|s| s.rank == top) else { return vague() };
    let mut names: Vec<String> = Vec::new();
    for n in steps.iter().filter(|s| s.rank == top && s.verb == best.verb && s.lead == best.lead).flat_map(|s| &s.names) {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    if best.verb == "search" && names.len() > 1 {
        // Several searches: the places say enough.
        let mut places: Vec<String> = Vec::new();
        for n in names {
            let place = n.split(" for \u{201c}").next().unwrap_or(&n).to_owned();
            if !places.contains(&place) {
                places.push(place);
            }
        }
        names = places;
    }
    let rest = if names.is_empty() { best.bare.to_owned() } else { format!("{} {}", best.lead, join(&names)) };
    Act { vague: best.vague, ..act(best.kind, best.verb, rest.trim()) }
}

/// A loop that sleeps until something is there.
fn waits(line: &str) -> Option<Step> {
    let loops = (line.contains("break") || line.contains("until ") || line.contains("while ") || line.contains("while(")) && (line.contains("sleep") || line.contains("Start-Sleep"));
    if !loops {
        return None;
    }
    let from = ["for ", "until ", "while ", "while("].iter().filter_map(|w| line.find(w)).min().unwrap_or(0);
    let part: String = line[from..].chars().take(400).collect();
    let part = part.find("done").map_or(part.as_str(), |i| &part[..i]);
    let has = |ws: &[&str]| ws.iter().any(|w| part.contains(w));
    let what = if has(&["test result", "tests ", "passed"]) {
        "for the tests to finish"
    } else if has(&["Finished", "could not compile", "^error", "cargo"]) {
        "for the build to finish"
    } else if has(&[".png", ".jpg", ".webp"]) {
        "for a picture to be ready"
    } else if has(&["curl", "Invoke-WebRequest", "LISTEN", "Test-NetConnection"]) {
        "for the app to start"
    } else {
        "for another job to finish"
    };
    Some(step(7, "wait", "wait", vec![], what))
}

fn read_line(line: &str, ps: bool, depth: u8, steps: &mut Vec<Step>) {
    if depth > 3 {
        return;
    }
    let (line, scripts) = if ps { (line.to_owned(), vec![]) } else { heredocs(line) };
    let mut scripts = scripts.into_iter();
    // Only the command itself: a script it writes may sleep in a loop too.
    steps.extend(waits(&line));
    let mut vars: Vec<(String, String)> = Vec::new();
    let mut written: Vec<(String, String)> = Vec::new();
    for mut seg in segments(&line, ps) {
        let body = seg.doc.then(|| scripts.next()).flatten();
        if let Some(to) = seg.out.take() {
            // `2>/dev/null` and logs of a run are not what the command is for.
            let writes = seg.words.first().is_some_and(|w| matches!(w.as_str(), "cat" | "echo" | "printf") || w.starts_with(['"', '\'']));
            if writes && !to.starts_with("/dev/") && to != "$null" {
                if let Some(b) = body {
                    written.push((to.rsplit('/').next().unwrap_or(&to).to_owned(), b));
                }
                steps.push(step(5, "write", "write", names(std::iter::once(to.as_str())), "a file"));
                continue;
            }
        }
        // F=notes.md; cat "$F"
        for w in &mut seg.words {
            if let Some((k, v)) = w.split_once('=').filter(|(k, v)| !v.is_empty() && !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_')) {
                vars.push((k.to_owned(), v.to_owned()));
            } else if w.contains('$') {
                for (k, v) in vars.iter().rev() {
                    *w = w.replace(&format!("${{{k}}}"), v).replace(&format!("${k}"), v);
                }
            }
        }
        if !ps && seg.words.iter().any(|w| w.contains('{') && w.contains(',')) {
            seg.words = seg.words.iter().flat_map(|w| braces(w)).collect();
        }
        words(&mut seg.words);
        // It wrote this script a moment ago: what it holds says more than its name.
        if let Some((_, b)) = written.iter().find(|(n, _)| (n.ends_with(".py") || n.ends_with("js")) && seg.words.iter().skip(1).any(|w| w.rsplit('/').next() == Some(n))) {
            let s = script(b);
            if s.kind == "write" {
                steps.push(Step { rank: 6, ..s });
                continue;
            }
        }
        if let Some(s) = one(&seg.words, body.as_deref(), ps, seg.piped, depth, steps) {
            steps.push(s);
        }
    }
}

/// ui/{a,b}.js -> ui/a.js ui/b.js
fn braces(w: &str) -> Vec<String> {
    let parts = w.split_once('{').and_then(|(a, r)| r.split_once('}').map(|(list, z)| (a, list, z)));
    match parts {
        Some((a, list, z)) if !w.contains(' ') && !a.ends_with('$') && list.contains(',') => list.split(',').take(20).map(|x| format!("{a}{x}{z}")).collect(),
        _ => vec![w.to_owned()],
    }
}

struct Seg {
    words: Vec<String>,
    /// Where its output goes.
    out: Option<String>,
    /// It gets the output of the one before.
    piped: bool,
    /// A `<<` text belongs to it.
    doc: bool,
}

/// Takes the `<<'E' … E` texts out; a mark stays where each began.
fn heredocs(s: &str) -> (String, Vec<String>) {
    if !s.contains("<<") {
        return (s.to_owned(), vec![]);
    }
    let (mut out, mut docs) = (String::new(), Vec::new());
    let mut lines = s.split('\n');
    while let Some(l) = lines.next() {
        let mut ends = Vec::new();
        let mut rest = l;
        while let Some(i) = rest.find("<<") {
            out.push_str(&rest[..i]);
            let after = rest[i + 2..].trim_start_matches('-').trim_start();
            let end: String = after.trim_start_matches(['\'', '"', '\\']).chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if end.is_empty() || after.starts_with('<') {
                out.push(' ');
                rest = after.trim_start_matches('<');
                continue;
            }
            let skip = after.find(&end).unwrap_or(0) + end.len();
            rest = after[skip..].trim_start_matches(['\'', '"']);
            out.push_str(" \u{1} ");
            ends.push(end);
        }
        out.push_str(rest);
        out.push('\n');
        for end in ends {
            let mut doc = String::new();
            for l in lines.by_ref() {
                if l.trim() == end {
                    break;
                }
                doc.push_str(l);
                doc.push('\n');
            }
            docs.push(doc);
        }
    }
    (out, docs)
}

/// Splits a line into its commands, minding quotes and `$( )`.
fn segments(s: &str, ps: bool) -> Vec<Seg> {
    let mut all = Vec::new();
    let new = |piped| Seg { words: vec![], out: None, piped, doc: false };
    let (mut seg, mut word, mut quoted) = (new(false), String::new(), false);
    let mut to_file = false;
    let mut c = s.chars().peekable();
    macro_rules! end_word {
        () => {
            if !word.is_empty() || quoted {
                let w = std::mem::take(&mut word);
                quoted = false;
                if w == "\u{1}" {
                    seg.doc = true;
                } else if std::mem::take(&mut to_file) {
                    seg.out.get_or_insert(w);
                } else {
                    seg.words.push(w);
                }
            }
        };
    }
    macro_rules! end_seg {
        ($piped:expr) => {
            end_word!();
            to_file = false;
            let done = std::mem::replace(&mut seg, new($piped));
            if !done.words.is_empty() || done.out.is_some() {
                all.push(done);
            }
        };
    }
    while let Some(x) = c.next() {
        match x {
            '\'' | '"' => {
                quoted = true;
                // PowerShell prints a bare string; keep the mark so it is not taken for a program.
                if ps && word.is_empty() && seg.words.is_empty() {
                    word.push('"');
                }
                while let Some(y) = c.next() {
                    if y == x {
                        break;
                    }
                    if x == '"' && y == if ps { '`' } else { '\\' } {
                        if let Some(z) = c.next() {
                            if !matches!(z, '"' | '$' | '`' | '\\' | '\n') {
                                word.push(y);
                            }
                            word.push(z);
                        }
                        continue;
                    }
                    word.push(y);
                }
            }
            '\\' if !ps => match c.next() {
                Some('\n') | None => {}
                Some(y) => word.push(y),
            },
            '`' if ps => {
                c.next();
            }
            '$' if c.peek() == Some(&'(') => {
                // What a substitution prints is unknown; the word only keeps that it is one.
                word.push('$');
                let mut depth = 0;
                for y in c.by_ref() {
                    match y {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            '#' if word.is_empty() => while c.next_if(|y| *y != '\n').is_some() {},
            '>' => {
                let from_errors = word == "2";
                if matches!(word.as_str(), "1" | "2" | "*") {
                    word.clear();
                }
                end_word!();
                while c.next_if(|y| *y == '>').is_some() {}
                if c.next_if_eq(&'&').is_some() {
                    c.next_if(|y| y.is_ascii_digit());
                } else if from_errors {
                    while c.next_if(|y| *y == ' ').is_some() {}
                    while c.next_if(|y| !y.is_whitespace() && !matches!(y, ';' | '|' | '&' | ')')).is_some() {}
                } else {
                    to_file = true;
                }
            }
            '<' => {
                end_word!();
            }
            '|' => {
                let or = c.next_if_eq(&'|').is_some();
                end_seg!(!or);
            }
            ';' | '\n' | '(' | ')' => {
                end_seg!(false);
            }
            '{' | '}' if ps => {
                end_seg!(false);
            }
            '&' if ps && seg.words.is_empty() && word.is_empty() && c.peek() != Some(&'&') => {}
            '&' => {
                end_seg!(false);
            }
            x if x.is_whitespace() => {
                end_word!();
            }
            x => word.push(x),
        }
    }
    end_seg!(false);
    let _ = (quoted, to_file);
    all
}

/// Drops what stands before the program: loop words, variables, `timeout 60`.
fn words(w: &mut Vec<String>) {
    loop {
        let Some(f) = w.first() else { return };
        let drop = match f.as_str() {
            "do" | "then" | "else" | "elif" | "if" | "while" | "until" | "!" | "{" | "}" | "time" | "nohup" | "exec" | "command" | "sudo" | "env" | "winpty" | "stdbuf" => 1,
            "timeout" => 1 + w.iter().skip(1).take_while(|x| x.starts_with('-')).count() + 1,
            "nice" => if w.get(1).is_some_and(|x| x == "-n") { 3 } else { 1 },
            // X=1 run, $x = run
            x if x.starts_with('$') && w.get(1).is_some_and(|e| e == "=" || e == "+=") => 2,
            x if x.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_')) => 1,
            _ => return,
        };
        w.drain(..drop.min(w.len()));
    }
}

/// What one command does. None when it only prepares the next one or says nothing.
fn one(w: &[String], body: Option<&str>, ps: bool, piped: bool, depth: u8, steps: &mut Vec<Step>) -> Option<Step> {
    let program = w.first()?;
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let p = base.to_ascii_lowercase();
    let p = p.strip_suffix(".exe").or_else(|| p.strip_suffix(".cmd")).unwrap_or(&p);
    let rest = &w[1..];
    let has = |f: &str| rest.iter().any(|x| x == f);
    let plain = || rest.iter().map(String::as_str).filter(|x| !x.starts_with('-') && !x.is_empty());
    // Only what looks like a file or a folder; the rest are patterns, numbers and scripts.
    // The first word after these is a pattern or a script, however much it looks like a path.
    let lead = usize::from(matches!(p, "sed" | "perl" | "awk" | "gawk" | "grep" | "rg" | "egrep" | "findstr" | "select-string" | "sls" | "ag") && !has("-Path") && !has("-Pattern"));
    let pattern = rest.iter().position(|x| x == "-Pattern").and_then(|i| rest.get(i + 1)).map(String::as_str);
    let plain = || plain().filter(move |x| !(x.parse::<f64>().is_ok() || x.starts_with("s/") || x.starts_with("s|") || x.starts_with("s#")) && Some(*x) != pattern);
    let files = || names(plain().skip(lead).filter(|x| (x.contains(['/', '\\']) || ending(x).is_some()) && !x.contains([' ', '\n', ',', '|', '^']) || matches!(*x, "." | "src" | "docs" | "ui" | "tests")));
    let sub = plain().next().unwrap_or("");
    let read = |f: Vec<String>| step(2, "read", "read", f, "some files");
    Some(match p {
        // ---------- reading ----------
        "cat" | "head" | "tail" | "less" | "more" | "nl" | "wc" | "jq" | "cut" | "sort" | "uniq" | "tr" | "awk" | "gawk" | "column" | "xxd" | "od" | "strings" | "file" | "stat" | "base64" | "get-content" | "gc" | "type" => {
            let f = files();
            if f.is_empty() && (piped || !rest.iter().any(|x| x.contains(['$', '*']) && !x.contains(' '))) {
                return None;
            }
            read(f)
        }
        "sed" | "perl" => {
            let f = files();
            if rest.iter().any(|x| x.starts_with("-i") || x == "-pi") {
                step(5, "write", "edit", f, "some files")
            } else if f.is_empty() {
                return None;
            } else {
                read(f)
            }
        }
        "grep" | "rg" | "egrep" | "findstr" | "select-string" | "sls" | "ag" => {
            if piped {
                return None;
            }
            let f = files();
            let pattern = pattern.or_else(|| plain().next()).and_then(term).filter(|_| f.len() < 2);
            match pattern {
                Some(t) => {
                    let place = f.first().cloned().unwrap_or_else(|| "the files".into());
                    step(2, "search", "search", vec![format!("{place} {t}")], "the files")
                }
                None if f.is_empty() => step(2, "search", "search", f, "the files"),
                None => step(2, "search", "search", f, "the files"),
            }
        }
        "ls" | "dir" | "tree" | "du" | "get-childitem" | "gci" => Step { lead: "through", ..step(1, "read", "look", files(), "through a folder") },
        "find" | "fd" | "where" | "which" | "get-command" | "locate" | "resolve-path" => step(1, "search", "look", vec![], if matches!(p, "find" | "fd") { "for files" } else { "for a program on this PC" }),
        "diff" | "cmp" | "compare-object" | "fc" => step(3, "read", "compare", files(), "two versions of a file"),
        "md5sum" | "sha256sum" | "sha1sum" | "get-filehash" => step(2, "read", "compare", vec![], "copies of files"),
        "test-path" => step(1, "read", "check", vec![], "whether a file is there"),
        // ---------- this computer ----------
        "tasklist" | "ps" | "get-process" | "gps" | "pgrep" | "wmic" | "top" => step(1, "read", "check", vec![], "which programs are running"),
        "netstat" | "ss" | "lsof" | "get-nettcpconnection" | "test-netconnection" => step(1, "read", "check", vec![], "what is running on this PC"),
        "df" | "get-psdrive" | "get-volume" => step(1, "read", "check", vec![], "the free disk space"),
        "free" | "nvidia-smi" | "systeminfo" | "get-ciminstance" | "get-wmiobject" | "uname" | "get-counter" | "get-computerinfo" => step(1, "read", "check", vec![], "how this PC is doing"),
        "kill" | "taskkill" | "stop-process" | "pkill" => step(3, "run", "close", vec![], "a program"),
        "sleep" | "start-sleep" | "wait-process" | "wait" | "wait-job" => step(0, "wait", "wait", vec![], "a moment"),
        // ---------- changing files ----------
        "rm" | "remove-item" | "rmdir" | "del" | "unlink" => {
            let paths: Vec<&str> = plain().filter(|x| !matches!(*x, "Stop" | "SilentlyContinue")).collect();
            let f = names(paths.iter().copied());
            let all_files = paths.iter().all(|x| ending(x).is_some() && !odd(x));
            if paths.len() > 1 && all_files { step(3, "write", "delete", vec![format!("{} files", paths.len())], "files") } else { step(3, "write", "delete", f, "some files") }
        }
        "cp" | "copy-item" | "robocopy" | "rsync" | "scp" | "copy" => {
            let f: Vec<&str> = plain().collect();
            step(3, "write", "copy", names(f[..f.len().saturating_sub(1)].iter().copied()), "some files")
        }
        "mv" | "move-item" | "rename-item" | "ren" => {
            let f: Vec<&str> = plain().collect();
            step(3, "write", "move", names(f[..f.len().saturating_sub(1)].iter().copied()), "some files")
        }
        "mkdir" | "new-item" | "touch" => step(1, "write", "make", vec![], if p == "touch" { "a file" } else { "a folder" }),
        "tee" | "set-content" | "out-file" | "add-content" => step(5, "write", "write", files(), "a file"),
        "tar" | "unzip" | "zip" | "7z" | "gzip" | "expand-archive" | "compress-archive" => step(4, "write", if matches!(p, "unzip" | "expand-archive") { "unpack" } else { "pack" }, vec![], "files"),
        "chmod" | "icacls" | "attrib" | "ln" => step(1, "write", "change", vec![], "a file's settings"),
        // ---------- building and testing ----------
        "cargo" | "arqab-cargo.ps1" => {
            let verbs = ["test", "build", "check", "clippy", "run", "fmt", "bench", "install", "add", "fetch", "update", "tree", "metadata"];
            let Some(verb) = rest.iter().map(String::as_str).find(|x| verbs.contains(x)) else { return Some(step(1, "read", "check", vec![], "the build tool")) };
            if verb == "test" && has("--no-run") {
                return Some(step(7, "run", "build", vec![], "the tests"));
            }
            match verb {
                "test" | "bench" => {
                    // `pulse::` or `swarm::tests::x` picks the tests of one part.
                    let part = rest.iter().filter(|x| x.contains("::")).filter_map(|x| x.split("::").next()).find(|x| !x.is_empty() && !odd(x));
                    step(8, "test", "run", part.map(|x| format!("the {x} tests")).into_iter().collect(), "the tests")
                }
                "check" | "clippy" => step(7, "test", "check", vec![], "the code for mistakes"),
                "build" => step(7, "run", "build", vec![], "the app"),
                "run" => step(6, "run", "start", vec![], "the app"),
                "fmt" => step(5, "write", "tidy", vec![], "the code"),
                "install" | "add" | "fetch" | "update" => step(7, "run", "install", vec![], "building blocks for the app"),
                _ => step(1, "read", "check", vec![], "what the app is made of"),
            }
        }
        "npm" | "pnpm" | "yarn" | "bun" => match sub {
            "test" | "t" => step(8, "test", "run", vec![], "the tests"),
            "install" | "i" | "ci" | "add" => step(7, "run", "install", vec![], "building blocks for the app"),
            "run" | "exec" | "start" | "dev" | "build" => {
                let what = if sub == "run" { plain().nth(1).unwrap_or("") } else { sub };
                if what.starts_with("test") { step(8, "test", "run", vec![], "the tests") } else if what.starts_with("build") { step(7, "run", "build", vec![], "the app") } else if matches!(what, "start" | "dev") { step(6, "run", "start", vec![], "the app") } else { step(6, "run", "run", vec![], "one of the project's scripts") }
            }
            _ => step(1, "read", "look", vec![], "up building blocks for the app"),
        },
        "pytest" | "vitest" | "jest" | "playwright" => step(8, "test", "run", vec![], "the tests"),
        "pip" | "uv" | "pip3" | "winget" | "choco" | "rustup" if rest.iter().any(|x| matches!(x.as_str(), "install" | "sync" | "add")) => step(7, "run", "install", vec![], "a tool"),
        "make" | "cmake" | "tsc" | "vite" | "esbuild" | "gcc" | "rustc" => step(7, "run", "build", vec![], "the app"),
        "node" | "python" | "python3" | "py" | "deno" | "tsx" | "bash" | "sh" | "powershell" | "pwsh" | "npx" => {
            if has("-v") || has("--version") || has("-V") {
                return Some(step(1, "read", "check", vec![], "which tools are installed"));
            }
            if has("--test") || (rest.iter().any(|x| x == "pytest" || x == "unittest" || x == "vitest" || x == "playwright")) {
                let f: Vec<String> = files().into_iter().filter(|x| x.ends_with(" test")).collect();
                return Some(step(8, "test", "run", f, "the tests"));
            }
            if has("--check") {
                return Some(Step { rank: 4, ..step(4, "test", "check", files().iter().map(|f| format!("{f} for mistakes")).collect(), "the code for mistakes") });
            }
            let inline = rest.iter().position(|x| matches!(x.to_ascii_lowercase().as_str(), "-c" | "-e" | "-command" | "-p" | "-pe" | "-lc")).and_then(|i| rest.get(i + 1));
            if matches!(p, "powershell" | "pwsh" | "bash" | "sh") {
                if let Some(line) = inline {
                    read_line(line, matches!(p, "powershell" | "pwsh"), depth + 1, steps);
                    return None;
                }
            }
            if let Some(b) = body.filter(|b| !b.trim().is_empty()).or(inline.map(String::as_str)) {
                return Some(script(b));
            }
            let file = rest.iter().find(|x| !x.starts_with('-') && ending(x.rsplit(['/', '\\']).next().unwrap_or(x)).is_some());
            match file.map(|f| run_file(f)) {
                Some(s) => s,
                None if piped => return None,
                None => step(6, "run", "run", vec![], "a short script"),
            }
        }
        // ---------- versions ----------
        "git" => {
            let subs = ["status", "diff", "log", "show", "blame", "add", "commit", "push", "pull", "fetch", "clone", "checkout", "restore", "switch", "branch", "worktree", "stash", "merge", "rebase", "reset", "ls-files", "rev-parse", "remote", "init", "tag", "check-ignore", "grep"];
            match rest.iter().map(String::as_str).find(|x| subs.contains(x)).unwrap_or("") {
                "commit" => step(9, "write", "save", vec![], "a version of the work"),
                "push" => step(9, "write", "upload", vec![], "the work to the online copy"),
                "clone" => step(6, "run", "download", vec![], "a copy of a project"),
                "pull" | "fetch" => step(6, "run", "get", vec![], "the newest version of the project"),
                "add" => step(3, "write", "get", vec![], "the changes ready to save"),
                "checkout" | "restore" | "switch" | "reset" => step(4, "write", "go", vec![], "back to another version"),
                "merge" | "rebase" => step(5, "write", "combine", vec![], "two versions of the work"),
                "worktree" => step(3, "run", "handle", vec![], "a separate copy of the project"),
                "stash" => step(3, "write", "set", vec![], "changes aside"),
                "log" | "show" | "blame" => step(2, "read", "look", vec![], "at the project's history"),
                "grep" => step(2, "search", "search", vec![], "the project"),
                _ => step(1, "read", "check", vec![], "what changed in the project"),
            }
        }
        "gh" => step(4, "browse", "look", vec![], "at the project on GitHub"),
        // ---------- the web ----------
        "curl" | "wget" | "invoke-webrequest" | "invoke-restmethod" | "iwr" | "irm" => {
            let url = rest.iter().find(|x| x.contains("://") || x.starts_with("localhost") || x.starts_with("127."));
            let to = url.and_then(|u| place(u));
            let here = to.as_deref().is_some_and(|t| t.starts_with("the app"));
            let saves = rest.iter().any(|x| matches!(x.as_str(), "-O" | "-OutFile") || (x.starts_with("-o") || (x.starts_with('-') && !x.starts_with("--") && x.ends_with(['o', 'O'])))) && !has("/dev/null");
            match to {
                _ if here => step(4, "run", "check", vec!["the app on this PC".into()], "the app"),
                Some(h) if saves => step(5, "browse", "download", vec![format!("a file from {h}")], "a file"),
                Some(h) => step(4, "browse", "get", vec![format!("a page from {h}")], "a page"),
                None if saves => step(5, "browse", "download", vec![], "a file"),
                None => step(4, "run", "check", vec![], "a web address"),
            }
        }
        // ---------- other programs ----------
        "blender" => step(6, "run", "make", vec![], "a 3D scene in Blender"),
        "ffmpeg" | "ffprobe" => step(6, "run", "work", vec![], "on a video or sound file"),
        "magick" | "convert" | "cwebp" => step(6, "run", "work", vec![], "on a picture"),
        "msedge" | "chrome" | "firefox" => step(6, "look", "open", vec![], "a page in a hidden browser"),
        "claude" => step(6, "run", "use", vec![], "Claude from the command line"),
        "codex" => step(6, "run", "use", vec![], "Codex from the command line"),
        "sqlite3" | "psql" | "mysql" => step(4, "read", "look", vec![], "something up in a database"),
        "docker" | "wsl" | "vercel" | "supabase" | "ollama" | "gcloud" => step(5, "run", "use", vec![capital(p)], "a tool"),
        "start-process" => {
            let what = rest.iter().find(|x| ending(x).is_some() || x.ends_with(".exe"));
            step(5, "run", "start", vec![], if what.is_some_and(|x| x.contains("arqab")) { "the app" } else { "a program" })
        }
        "xargs" => {
            let mut inner: Vec<String> = rest.iter().skip_while(|x| x.starts_with('-') || x.len() < 2 || x.parse::<u32>().is_ok()).cloned().collect();
            words(&mut inner);
            let s = one(&inner, None, ps, false, depth + 1, steps)?;
            Step { rank: s.rank.max(1), ..s }
        }
        // ---------- a script or program by its path ----------
        _ if program.contains(['/', '\\']) || ending(base).is_some() || base.to_ascii_lowercase().ends_with(".exe") => {
            if program.starts_with(['$', '"', '[', '-']) || program.contains(['\n', ',', ' ', '=', ':']) && !program.contains(":/") && !program.contains(":\\") {
                return None;
            }
            if program.to_ascii_lowercase().ends_with(".exe") || ending(base).is_none() {
                let stem = p.split('-').next().unwrap_or(p);
                if odd(stem) || stem.len() < 3 || !stem.chars().all(char::is_alphanumeric) || random(stem) {
                    return Some(Step { vague: true, ..step(5, "run", "run", vec![], "a program") });
                }
                return Some(step(6, "run", if stem == "arqab" { "start" } else { "run" }, vec![capital(stem)], "a program"));
            }
            run_file(program)
        }
        _ => return None,
    })
}

/// A script that was given a name.
fn run_file(path: &str) -> Step {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if name == "arqab-cargo.ps1" {
        return step(7, "run", "build", vec![], "the app");
    }
    let stem = name.rsplit_once('.').map_or(name, |x| x.0).to_lowercase();
    if stem == "cdp" {
        // The builders' own name for a page driven without a window.
        return step(6, "look", "check", vec![], "a page in a hidden browser");
    }
    let is = |ws: &[&str]| stem.split(['-', '_', '.']).any(|w| ws.contains(&w));
    if is(&["shot", "shots", "screenshot", "screenshots"]) {
        return step(6, "look", "take", vec![], "screenshots");
    }
    match named(path).filter(|n| n.ends_with(" test") || n == "the tests") {
        Some(n) => return step(8, "test", "run", vec![n], "the tests"),
        None if is(&["test", "tests", "spec"]) => return step(8, "test", "run", vec![], "the tests"),
        None => {}
    }
    // "edit4" is one of many, "run" says nothing.
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '-' | '_')).to_owned();
    if matches!(stem.as_str(), "ed" | "edit" | "edits" | "patch" | "fix" | "apply") {
        return step(6, "write", "edit", vec![], "files with a short script");
    }
    // Short names are mostly abbreviations: "mont", "img", "dbg".
    let known = ["test", "demo", "page", "sync", "save", "load", "copy", "scan", "seed", "pack", "bake", "hook", "chat", "mail"];
    let clear = stem.split(['-', '_', '.']).all(|w| known.contains(&w) || w.len() > 4 && w.contains(['a', 'e', 'i', 'o', 'u']));
    let odd_name = !clear || odd(&stem) || random(&stem) || matches!(stem.as_str(), "run" | "main" | "index" | "tmp" | "out" | "api" | "try") || stem.chars().filter(|c| c.is_alphabetic()).count() < 3;
    step(6, "run", "run", if odd_name { vec![] } else { vec![format!("the {} script", stem.replace(['-', '_', '.'], " "))] }, "a short script")
}

/// What a script typed into the command does, by the files it names and whether it writes.
fn script(b: &str) -> Step {
    let writes = ["'w'", "\"w\"", "'a'", "\"a\"", "'wb'", "\"wb\"", "write_text", "write_bytes", "writeFile", "appendFile", ".save("].iter().any(|w| b.contains(w));
    let changes = b.contains(".replace(") || b.contains("re.sub(") || b.contains(".subn(");
    let mut found: Vec<&str> = Vec::new();
    let mut rest = b;
    while let Some(i) = rest.find(['\'', '"']) {
        let q = rest.as_bytes()[i] as char;
        let from = &rest[i + 1..];
        let Some(n) = from.find([q, '\n']) else { break };
        let word = &from[..n];
        if word.len() < 200 && !word.contains([' ', '<', '(', '%', '{', '*', ',']) && ending(word.rsplit(['/', '\\']).next().unwrap_or(word)).is_some() && !found.contains(&word) {
            found.push(word);
        }
        rest = &from[(n + 1).min(from.len())..];
    }
    let files = names(found.into_iter());
    if writes && !files.is_empty() && files.iter().all(|f| f.starts_with("a picture") || f.starts_with("a screenshot")) {
        return step(5, "write", "put", vec![], "pictures together");
    }
    if writes {
        return step(5, "write", if changes { "edit" } else { "write" }, files, "files with a short script");
    }
    if ["127.0.0.1", "localhost"].iter().any(|w| b.contains(w)) {
        return step(4, "run", "check", vec!["the app on this PC".into()], "the app");
    }
    if b.contains("sqlite3") {
        return step(4, "read", "look", vec![], "something up in a database");
    }
    if files.is_empty() { step(4, "run", "run", vec![], "a short script") } else { Step { lead: "through", ..step(4, "read", "go", files, "through some files") } }
}

/// The first sentence of what an agent wrote, without Markdown.
pub(super) fn said(text: &str) -> String {
    let clean = text.replace(['*', '`', '#'], "");
    let clean = clean.trim();
    let end = clean.char_indices().find(|(i, c)| matches!(c, '.' | '!' | '?' | ':') && *i > 12 && clean[i + c.len_utf8()..].starts_with(' ')).map_or(clean.len(), |(i, _)| i);
    short(clean[..end].trim_end_matches(['.', ':']), 110)
}

/// A short name made from what an agent was asked: its goal, without labels, markup and the
/// instructions that come before the real task.
pub(super) fn title(prompt: &str) -> Option<String> {
    let head: String = prompt.chars().take(8000).collect();
    let clean = hide(&head).replace(['*', '`', '#', '"'], "");
    let from_goal = clean.match_indices("Goal:").map(|(i, _)| i).find(|i| clean[..*i].trim_end_matches(' ').ends_with(['\n', '.']) || clean[..*i].trim().is_empty());
    let text = match from_goal {
        Some(i) => {
            let goal = &clean[i + 5..];
            let end = ["Result:", "Project:", "Done when:", "It is done when"].iter().filter_map(|l| goal.find(l)).min().unwrap_or(goal.len());
            &goal[..end]
        }
        None => &clean,
    };
    // Sentences of the first lines; one ends at ". ", so "facts.md" stays whole.
    let mut said: Vec<&str> = Vec::new();
    for line in text.lines().map(|l| l.trim().trim_start_matches(['-', '>', ' '])).filter(|l| !l.is_empty()).take(12) {
        let mut rest = line;
        while let Some(i) = rest.find([' ']).and_then(|_| rest.char_indices().find(|(i, c)| matches!(c, '.' | '?' | '!') && rest[i + 1..].starts_with(' ')).map(|(i, _)| i + 1)) {
            said.push(&rest[..i]);
            rest = rest[i..].trim_start();
        }
        said.push(rest);
    }
    let before = |s: &&&str| {
        let l = s.to_lowercase();
        let only_reads = (l.starts_with("read ") || l.starts_with("first read ")) && !l.contains(", then ");
        only_reads || ["you are ", "you own ", "you lead ", "your ", "work folder", "work part", "nobody can ", "the owner "].iter().any(|w| l.starts_with(w))
    };
    let best = said.iter().find(|s| !before(s)).or(said.first())?;
    let words = short(best.trim_end_matches(['.', ':', ',']), 400);
    let mut out = String::new();
    for w in words.split(' ') {
        // A path is named by its last part.
        let w = if w.contains(":\\") || w.matches('/').count() > 1 { w.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(w) } else { w };
        if !out.is_empty() && out.chars().count() + w.chars().count() + 1 > 56 {
            out.push('\u{2026}');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    let out = capital(&short(&out, 60));
    (!out.is_empty()).then_some(out)
}
