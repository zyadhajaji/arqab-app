//! What a builder changed, to read, and the one press that takes it into the project.
//!
//! A builder works in a folder of its own. Here its change is written into the project's own files, and only that: no
//! commit, no branch, nothing staged. It never goes over work of the owner that git does not have yet: such a file
//! stops all of it, and so does a change that no longer fits. Only the agent's lines change: the others keep their own line
//! ends, whatever git is set to. Every file is kept as it was, byte for byte, before the first one is written. So Undo, and a
//! write that fails halfway, put back exactly that, and what is on disk is compared before anything is called done.

use super::*;
use sha2::{Digest, Sha256};

/// One at a time, so that two taps never write twice.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Enough to read on a page; the rest is in the folder.
const SHOWN_FILES: usize = 60;
const SHOWN_CHARS: usize = 24_000;

const MOVED: &str = "Your project has moved on, and this change does not fit it any more. Nothing was changed.";

/// Which change was taken, and what each file was before and right after.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Taken {
    at: i64,
    tree: String,
    /// Only from an Arqab that kept no copies: the path and git's name for its content after; empty when it was removed.
    files: Vec<(String, String)>,
    /// In this order the files as they were stand in `kept_dir`, named by their place.
    kept: Vec<Kept>,
    /// Folders that came with it, the outer one first.
    dirs: Vec<String>,
}

/// A file before and after, by the sum of its bytes. None: it was not there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    path: String,
    was: Option<String>,
    to: Option<String>,
}

/// What stands in a file and what is to stand there. None: no file.
struct Swap {
    path: String,
    from: Option<Vec<u8>>,
    to: Option<Vec<u8>>,
}

type No = (StatusCode, Json<Value>);

/// Another agent whose change is in the way, and in which files. Its change is taken out first.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct By {
    id: String,
    title: String,
    files: Vec<String>,
}

/// Why a change can't go in or out, and which agents' lines are the reason, when they are.
#[derive(Clone, Debug, PartialEq)]
struct Stop {
    why: String,
    by: Vec<By>,
}

impl<T: Into<String>> From<T> for Stop {
    fn from(why: T) -> Stop {
        Stop { why: why.into(), by: vec![] }
    }
}

impl Stop {
    fn no(self) -> No {
        (StatusCode::CONFLICT, Json(json!({"error": mask(&self.why), "by": self.by})))
    }
}

struct Change {
    m: Mission,
    library: PathBuf,
    /// The agent's folder and the project's.
    dir: PathBuf,
    project: PathBuf,
    base: String,
    now: String,
    files: Vec<(char, String)>,
    /// Git's name for each file before and after; all zeros where there is none.
    oids: HashMap<String, (String, String)>,
    /// It touches a link or a project inside the project.
    links: bool,
}

/// The change as it is on disk now. Err: a sentence that says why there is none.
async fn read(app: &Shared, id: &str) -> Result<Result<Change, String>, No> {
    let (m, library) = {
        let mut g = locked(&app.swarm.inner);
        let library = g.library.clone().unwrap_or_default();
        (g.slot(id).ok_or_else(no_mission)?.m.clone(), library)
    };
    if m.mode != Mode::Builder {
        return Ok(Err("This agent only read, so it changed nothing.".into()));
    }
    let gone = "The folder this agent worked in is not there any more, so its change can't be read.";
    let (Some(project), Some(base)) = (m.inner.project_dir.clone(), m.inner.base.clone()) else { return Ok(Err(gone.into())) };
    let dir = tree_dir(&library, m.tree().unwrap_or(&m.id));
    if !dir.join(".git").exists() {
        return Ok(Err(gone.into()));
    }
    let found = async {
        let now = tree_now(&library, &m, &dir).await?;
        // One question for all of it: which files, how, their rights and their contents by name.
        let list = git(&dir, &["diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--raw", "--no-abbrev", "-z", &base, &now]).await?;
        let mut parts = list.split('\0').filter(|p| !p.is_empty());
        let (mut files, mut oids, mut links) = (Vec::new(), HashMap::new(), false);
        while let (Some(what), Some(file)) = (parts.next(), parts.next()) {
            let w: Vec<&str> = what.trim_start_matches(':').split(' ').collect();
            let [from, to, was, is, how] = w[..] else { return Err(format!("git said something unknown about {file}")) };
            links |= [from, to].iter().any(|m| matches!(*m, "120000" | "160000"));
            files.push((how.chars().next().unwrap_or('M'), file.to_owned()));
            oids.insert(file.to_owned(), (was.to_owned(), is.to_owned()));
        }
        Ok::<_, String>((now, files, oids, links))
    };
    Ok(match found.await {
        Ok((now, files, oids, links)) => Ok(Change { library, dir, project: PathBuf::from(project), base, now, files, oids, links, m }),
        Err(e) => Err(format!("Its change can't be read: {}", mask(&e))),
    })
}

fn names(files: &[&str]) -> String {
    match files {
        [] => String::new(),
        [a] => (*a).to_owned(),
        [a, b] => format!("{a} and {b}"),
        [a, rest @ ..] => format!("{a} and {} more files", rest.len()),
    }
}

/// Whose lines stand in these files of a project: the agent whose change was put in last and left exactly these bytes. The
/// second list is what no agent wrote, so it is the owner's.
fn laid_by(app: &Shared, project: &Path, files: &[&str]) -> (Vec<By>, Vec<String>) {
    let same = |p: &str| crate::web::norm_path(p) == crate::web::norm_path(&project.to_string_lossy());
    let mut had: Vec<(i64, String, String, Vec<Kept>)> = locked(&app.swarm.inner)
        .slots
        .iter()
        .filter(|s| s.m.inner.project_dir.as_deref().is_some_and(same))
        .filter_map(|s| s.m.inner.taken.as_ref().map(|t| (t.at, s.m.id.clone(), s.m.title.clone(), t.kept.clone())))
        .collect();
    had.sort_by_key(|h| std::cmp::Reverse(h.0));
    let (mut by, mut own) = (Vec::<By>::new(), Vec::new());
    for f in files {
        let Ok(is) = bytes(project, f).map(|b| b.as_deref().map(sum)) else {
            own.push((*f).to_owned());
            continue;
        };
        match had.iter().find(|h| h.3.iter().any(|k| k.path == *f && k.to == is && k.was != is)) {
            None => own.push((*f).to_owned()),
            Some((_, id, title, _)) => match by.iter_mut().find(|b| b.id == *id) {
                Some(b) => b.files.push((*f).to_owned()),
                None => by.push(By { id: id.clone(), title: title.clone(), files: vec![(*f).to_owned()] }),
            },
        }
    }
    (by, own)
}

/// "“Winter hours” changed README.md": each agent with its files.
fn who(by: &[By]) -> String {
    by.iter().map(|b| format!("\u{201c}{}\u{201d} changed {}", b.title, names(&b.files.iter().map(String::as_str).collect::<Vec<_>>()))).collect::<Vec<_>>().join(", and ")
}

/// Why it can't go into the project as things stand. Looks only, writes nothing there.
async fn hindrance(app: &Shared, c: &Change) -> Option<Stop> {
    if c.files.is_empty() {
        return Some("It changed no files.".into());
    }
    if !c.m.settled() {
        return Some("The agent is not finished yet.".into());
    }
    if c.m.state != Phase::Done {
        return Some("The agent did not finish, so its change is only half a job.".into());
    }
    if c.m.doubted() {
        return Some("It did not pass its check. Say that it is fine first.".into());
    }
    let busy = locked(&app.swarm.inner).slots.iter().any(|s| s.m.id != c.m.id && !s.m.settled() && s.m.started.is_some() && s.m.tree() == c.m.tree());
    if busy {
        return Some("Another agent is still working on the same copy.".into());
    }
    let p = &c.project;
    if !p.is_dir() {
        return Some("The project’s folder is not on this computer any more.".into());
    }
    let secret: Vec<&str> = c.files.iter().map(|(_, f)| f.as_str()).filter(|f| may_hold_secrets(Path::new(f))).collect();
    // Each question to git takes a moment, so they are asked side by side; the answers are weighed in their order.
    let steps = ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply"];
    let ask: Vec<&str> = std::iter::once("rev-parse").chain(steps.iter().flat_map(|s| ["--git-path", s])).collect();
    let (head, at, own) = tokio::join!(git(p, &["rev-parse", "--verify", "--quiet", "HEAD"]), git(p, &ask), own_work(p, &c.files));
    if !p.join(".git").exists() || head.is_err() {
        return Some("The project is not under git any more, so your own files could not be kept safe.".into());
    }
    if !secret.is_empty() {
        return Some(format!("It changed {}, which may hold passwords. Arqab does not open such files.", names(&secret)).into());
    }
    match at {
        Ok(at) if at.lines().count() == steps.len() && !at.lines().any(|l| p.join(l.trim()).exists()) => {}
        _ => return Some("The project is in the middle of a merge or a rebase. Finish that first.".into()),
    }
    // Links and projects inside the project point elsewhere.
    if c.links {
        return Some("It changed a link to another place, and Arqab does not follow those.".into());
    }
    // What can't be read is nobody's change: another program holds it.
    if let Some(e) = c.files.iter().filter(|(how, _)| *how != 'A').find_map(|(_, f)| bytes(p, f).err()) {
        return Some(e.into());
    }
    let before = |by: Vec<By>| Stop { why: format!("{} before, and git does not have that yet. Commit it, or take the earlier change out first.", who(&by)), by };
    // A new file never goes over one that is there, also not over one git was told to ignore.
    let there: Vec<&str> = c.files.iter().filter(|(how, f)| *how == 'A' && p.join(f).symlink_metadata().is_ok()).map(|(_, f)| f.as_str()).collect();
    let (theirs, mine) = laid_by(app, p, &there);
    if !mine.is_empty() {
        return Some(format!("Your project has {} already, and Arqab does not write over it.", names(&mine.iter().map(String::as_str).collect::<Vec<_>>())).into());
    }
    let own = match own {
        Ok(own) => own,
        Err(e) => return Some(format!("Arqab can't see whether you have unsaved work there: {}", mask(&e)).into()),
    };
    let (mut by, mine) = laid_by(app, p, &own.iter().map(String::as_str).collect::<Vec<_>>());
    if !mine.is_empty() {
        return Some(format!("You have changes of your own in {} that git does not have yet. Commit them first.", names(&mine.iter().map(String::as_str).collect::<Vec<_>>())).into());
    }
    for t in theirs {
        match by.iter_mut().find(|b| b.id == t.id) {
            Some(b) => t.files.into_iter().for_each(|f| if !b.files.contains(&f) { b.files.push(f) }),
            None => by.push(t),
        }
    }
    (!by.is_empty()).then(|| before(by))
}

/// Which of these files hold work of the owner that is in no commit.
async fn own_work(project: &Path, files: &[(char, String)]) -> Result<Vec<String>, String> {
    let mut own = Vec::new();
    for some in files.chunks(100) {
        let some: Vec<&str> = some.iter().map(|(_, f)| f.as_str()).collect();
        let (status, diff, flags) = (
            [&["--literal-pathspecs", "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all", "--ignore-submodules=none", "--"], &some[..]].concat(),
            [&["--literal-pathspecs", "diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--name-only", "-z", "--"], &some[..]].concat(),
            [&["--literal-pathspecs", "ls-files", "-v", "-z", "--"], &some[..]].concat(),
        );
        let (out, changed, marked) = tokio::try_join!(git_raw(project, &status, None), git_raw(project, &diff, None), git_raw(project, &flags, None))?;
        let listed = String::from_utf8_lossy(&out).into_owned();
        // `status` also lists a file whose line ends alone are others than git would write. `diff` compares what is in it.
        let differs: HashSet<String> = String::from_utf8_lossy(&changed).split('\0').map(str::to_owned).collect();
        own.extend(listed.split('\0').filter_map(|l| Some((l.get(..2)?, l.get(3..)?))).filter(|(how, f)| *how != " M" || differs.contains(*f)).map(|(_, f)| f.to_owned()));
        // Files git was told not to look at: `status` says nothing about them.
        own.extend(String::from_utf8_lossy(&marked).split('\0').filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase() || c == 'S')).filter_map(|l| l.get(2..)).map(str::to_owned));
    }
    own.sort();
    own.dedup();
    Ok(own)
}

fn sum(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

/// Why a file would not open, in words that say what to do.
fn said(e: &std::io::Error) -> String {
    match (e.kind(), e.raw_os_error()) {
        (_, Some(32 | 33)) if cfg!(windows) => "another program has it open. Close it there, then try again.".into(),
        (std::io::ErrorKind::PermissionDenied, _) => "it is write-protected, or another program holds it.".into(),
        (std::io::ErrorKind::StorageFull, _) => "the disk is full.".into(),
        _ => format!("{e}."),
    }
}

/// The bytes of a file in the project. None: it is not there. Never through a link to another place.
fn bytes(project: &Path, file: &str) -> Result<Option<Vec<u8>>, String> {
    let mut at = project.to_path_buf();
    let mut parts = Path::new(file).components().peekable();
    while let Some(p) = parts.next() {
        let std::path::Component::Normal(p) = p else { return Err(format!("{file} is not a place inside the project.")) };
        at.push(p);
        match at.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{file} can't be read: {}", said(&e))),
            Ok(m) if m.file_type().is_symlink() || (parts.peek().is_none() && !m.is_file()) => return Err(format!("{file} is a link or a folder in your project, and Arqab does not write there.")),
            Ok(_) => {}
        }
    }
    std::fs::read(&at).map(Some).map_err(|e| format!("{file} can't be read: {}", said(&e)))
}

/// Writes or removes one file, and looks whether that is what stands there now.
fn put(project: &Path, file: &str, to: Option<&[u8]>) -> Result<(), String> {
    if bytes(project, file)?.as_deref() == to {
        return Ok(());
    }
    let at = project.join(file);
    let done = match to {
        Some(b) => at.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&at, b)),
        None => std::fs::remove_file(&at),
    };
    done.map_err(|e| format!("{file} can't be written: {}", said(&e)))?;
    if bytes(project, file)?.as_deref() == to { Ok(()) } else { Err(format!("{file} is not what was written to it")) }
}

/// All of them or none. When one can't be written, those before it are put back. Err: what went wrong, and what could not be put back.
fn swap(project: &Path, all: &[Swap]) -> Result<(), (String, Vec<String>)> {
    for (i, s) in all.iter().enumerate() {
        let done = match bytes(project, &s.path) {
            Ok(now) if now == s.from => put(project, &s.path, s.to.as_deref()),
            // Changed in this very moment: it is not ours to put back either.
            Ok(_) => return Err((format!("{} was changed just now", s.path), back(project, &all[..i]))),
            Err(e) => Err(e),
        };
        if let Err(e) = done {
            return Err((e, back(project, &all[..=i])));
        }
    }
    let wrong: Vec<&str> = all.iter().filter(|s| bytes(project, &s.path).ok().as_ref() != Some(&s.to)).map(|s| s.path.as_str()).collect();
    if wrong.is_empty() { Ok(()) } else { Err((format!("{} is not what was written", names(&wrong)), back(project, all))) }
}

fn back(project: &Path, all: &[Swap]) -> Vec<String> {
    all.iter().rev().filter(|s| put(project, &s.path, s.from.as_deref()).is_err()).map(|s| s.path.clone()).collect()
}

fn failed(e: (String, Vec<String>), kept: &Path) -> String {
    let left: Vec<&str> = e.1.iter().map(String::as_str).collect();
    let end = |s: &str| if s.ends_with('.') { s.to_owned() } else { format!("{s}.") };
    if left.is_empty() {
        format!("{} Everything is as it was before you pressed.", end(&mask(&e.0)))
    } else {
        format!("{} {} could not be put back. A copy from before is in {}.", end(&mask(&e.0)), names(&left), kept.display())
    }
}

/// The lines of a text, each with its own end.
fn lines(b: &[u8]) -> Vec<(&[u8], &[u8])> {
    b.split_inclusive(|c| *c == b'\n').map(|l| l.split_at(l.len() - if l.ends_with(b"\r\n") { 2 } else { l.ends_with(b"\n") as usize })).collect()
}

fn plain_ends(b: &[u8]) -> Vec<u8> {
    lines(b).into_iter().flat_map(|(l, end)| [l, if end.is_empty() { b"" } else { b"\n" }]).flatten().copied().collect()
}

/// `new` with the line ends of `old`: a line that stays keeps its own, one in the place of another takes that one's, and an
/// added one takes the end of the line above it.
fn with_ends_of(old: &[u8], new: &[u8]) -> Vec<u8> {
    let (o, n) = (lines(old), lines(new));
    let Some(first) = o.iter().map(|l| l.1).find(|e| !e.is_empty()) else { return new.to_vec() };
    let mut ends: Vec<Option<&[u8]>> = vec![Some(first); n.len()];
    if o.iter().any(|l| !l.1.is_empty() && l.1 != first) {
        ends.fill(None);
        // Where each old line went. Then the lines between two that stayed are paired in their order.
        let same = pairs(&o.iter().map(|l| l.0).collect::<Vec<_>>(), &n.iter().map(|l| l.0).collect::<Vec<_>>());
        let (mut a, mut b) = (0, 0);
        for (x, y) in same.into_iter().chain([(o.len(), n.len())]) {
            for (k, end) in ends[b..y].iter_mut().enumerate() {
                *end = o[a..x].get(k).map(|l| l.1);
            }
            if y < n.len() {
                ends[y] = Some(o[x].1);
            }
            (a, b) = (x + 1, y + 1);
        }
    }
    let mut last = first;
    let mut out = Vec::with_capacity(new.len() + n.len());
    for ((line, own), end) in n.iter().zip(ends) {
        out.extend_from_slice(line);
        if !own.is_empty() {
            last = end.filter(|e| !e.is_empty()).unwrap_or(last);
            out.extend_from_slice(last);
        }
    }
    out
}

/// Which lines are the same in both, in order.
fn pairs(a: &[&[u8]], b: &[&[u8]]) -> Vec<(usize, usize)> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut out: Vec<(usize, usize)> = (0..start).map(|i| (i, i)).collect();
    let w = y.len() + 1;
    if x.len().saturating_mul(y.len()) <= 4_000_000 {
        let mut t = vec![0u32; (x.len() + 1) * w];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                t[i * w + j] = if x[i] == y[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() && j < y.len() {
            if x[i] == y[j] {
                out.push((start + i, start + j));
                (i, j) = (i + 1, j + 1);
            } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    } else {
        // Too long to compare each with each: the next same line, in order.
        let mut at: HashMap<&[u8], Vec<usize>> = HashMap::new();
        x.iter().enumerate().for_each(|(i, l)| at.entry(l).or_default().push(i));
        let mut from = 0;
        for (j, l) in y.iter().enumerate() {
            if let Some(i) = at.get(l).and_then(|v| v.get(v.partition_point(|i| *i < from))) {
                out.push((start + i, start + j));
                from = i + 1;
            }
        }
    }
    out.extend((0..end).map(|k| (a.len() - end + k, b.len() - end + k)));
    out
}

/// Git's name for the content of each of these files in a tree.
async fn oids(dir: &Path, tree: &str, files: &[&str]) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for some in files.chunks(100) {
        let raw = git_raw(dir, &[&["--literal-pathspecs", "ls-tree", "-r", "-z", tree, "--"], some].concat(), None).await?;
        out.extend(String::from_utf8_lossy(&raw).split('\0').filter_map(|l| l.split_once('\t')).filter_map(|(what, f)| Some((f.to_owned(), what.split(' ').nth(2)?.to_owned()))));
    }
    Ok(out)
}

async fn blob(dir: &Path, oid: &str) -> Result<Vec<u8>, String> {
    git_raw(dir, &["cat-file", "blob", oid], None).await
}

/// The change from `base` to `now` on a text that went its own way since. None: they touch the same lines.
async fn merged(c: &Change, own: &[u8], base: &[u8], now: &[u8]) -> Result<Option<Vec<u8>>, String> {
    if [own, base, now].iter().any(|b| b.contains(&0)) {
        return Ok(None);
    }
    let tmp = c.library.join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let id = short_id();
    let at = ["own", "base", "now"].map(|n| tmp.join(format!("{}-{id}.{n}", c.m.id)));
    let wrote = at.iter().zip([own, base, now]).try_for_each(|(p, b)| std::fs::write(p, plain_ends(b)));
    let out = match wrote {
        Ok(()) => Ok(git_raw(&c.dir, &["merge-file", "-p", "-q", &at[0].display().to_string(), &at[1].display().to_string(), &at[2].display().to_string()], None).await.ok()),
        Err(e) => Err(e.to_string()),
    };
    at.iter().for_each(|p| drop(std::fs::remove_file(p)));
    out
}

/// Every file of the change as it stands in the project. Read before anything is asked, so that whatever is written later goes
/// over exactly these bytes and no others.
fn present(c: &Change) -> Result<Vec<Option<Vec<u8>>>, String> {
    c.files.iter().map(|(_, f)| bytes(&c.project, f)).collect()
}

/// What each file of the project is and what it becomes. Err: a sentence for the owner.
async fn wanted(c: &Change, there: Vec<Option<Vec<u8>>>) -> Result<Vec<Swap>, String> {
    let unread = |e: String| format!("The change can't be read: {}", mask(&e));
    let all: Vec<&str> = c.files.iter().map(|(_, f)| f.as_str()).collect();
    let named = |was: bool| -> HashMap<String, String> { c.oids.iter().map(|(f, o)| (f.clone(), if was { &o.0 } else { &o.1 }.clone())).filter(|(_, o)| o.bytes().any(|b| b != b'0')).collect() };
    let (base, now) = (named(true), named(false));
    // The agent's own files, as long as they are what git read a moment ago.
    let stay: Vec<&str> = c.files.iter().filter(|(how, _)| *how != 'D').map(|(_, f)| f.as_str()).collect();
    let names = async {
        let mut is: HashMap<&str, String> = HashMap::new();
        for some in stay.chunks(100) {
            let out = git(&c.dir, &[&["hash-object", "--"], some].concat()).await?;
            is.extend(some.iter().copied().zip(out.lines().map(|l| l.trim().to_owned())));
        }
        Ok(is)
    };
    let (head, is) = tokio::try_join!(oids(&c.project, "HEAD", &all), names).map_err(unread)?;
    let mut out = Vec::new();
    for ((how, f), from) in c.files.iter().zip(there) {
        let to = if *how == 'D' {
            if from.is_none() || head.get(f) != base.get(f) {
                return Err(MOVED.into());
            }
            None
        } else {
            let oid = now.get(f).ok_or_else(|| unread(f.clone()))?;
            let theirs = match bytes(&c.dir, f)? {
                Some(b) if is.get(f.as_str()) == Some(oid) => b,
                _ => blob(&c.dir, oid).await.map_err(unread)?,
            };
            match (&from, *how) {
                (None, 'A') => Some(theirs),
                (Some(_), 'A') => return Err(format!("Your project has {f} already, and Arqab does not write over it.")),
                (None, _) => return Err(MOVED.into()),
                (Some(own), _) if head.get(f) == base.get(f) => Some(if own.contains(&0) || theirs.contains(&0) { theirs } else { with_ends_of(own, &theirs) }),
                (Some(own), _) => {
                    let first = blob(&c.dir, base.get(f).ok_or(MOVED)?).await.map_err(unread)?;
                    let last = blob(&c.dir, oid).await.map_err(unread)?;
                    Some(with_ends_of(own, &merged(c, own, &first, &last).await.map_err(unread)?.ok_or(MOVED)?))
                }
            }
        };
        out.push(Swap { path: f.clone(), from, to });
    }
    if out.iter().all(|s| s.from == s.to) {
        return Err("It only changed line ends or the rights of a file, and Arqab leaves yours as they are.".into());
    }
    Ok(out)
}

/// The folders a new file brings with it, the outer one first.
fn new_dirs(project: &Path, all: &[Swap]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in all.iter().filter(|s| s.from.is_none()) {
        let mut up: Vec<&Path> = Path::new(&s.path).ancestors().skip(1).filter(|p| !p.as_os_str().is_empty() && !project.join(p).exists()).collect();
        up.reverse();
        for p in up.into_iter().filter_map(Path::to_str) {
            if !out.iter().any(|d| d == p) {
                out.push(p.to_owned());
            }
        }
    }
    out
}

/// The folders that held nothing but what was removed go too, as they would with git. Undo makes them again.
fn drop_empty(project: &Path, all: &[Swap]) {
    for s in all.iter().filter(|s| s.to.is_none()) {
        for d in Path::new(&s.path).ancestors().skip(1).take_while(|d| !d.as_os_str().is_empty()) {
            // One that still holds something stays, and so does everything around it.
            if std::fs::remove_dir(project.join(d)).is_err() {
                break;
            }
        }
    }
}

/// Only empty ones go.
fn drop_dirs(project: &Path, dirs: &[String]) {
    dirs.iter().rev().for_each(|d| drop(std::fs::remove_dir(project.join(d))));
}

/// Where the files of the owner stand as they were, for as long as the change is in the project.
pub(super) fn kept_dir(missions: &Path, id: &str) -> PathBuf {
    missions.join(".taken").join(id)
}

fn keep_copies(at: &Path, all: &[Swap]) -> Result<Vec<Kept>, String> {
    use std::io::Write;
    let _ = std::fs::remove_dir_all(at);
    let write = |i: usize, b: &[u8]| -> std::io::Result<bool> {
        let to = at.join(i.to_string());
        let mut f = std::fs::File::create(&to)?;
        f.write_all(b)?;
        f.sync_all()?;
        Ok(std::fs::read(&to)? == b)
    };
    std::fs::create_dir_all(at).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (i, s) in all.iter().enumerate() {
        if let Some(b) = &s.from {
            if !write(i, b).map_err(|e| e.to_string())? {
                return Err(format!("the copy of {} is not the same", s.path));
            }
        }
        out.push(Kept { path: s.path.clone(), was: s.from.as_deref().map(sum), to: s.to.as_deref().map(sum) });
    }
    Ok(out)
}

/// The way back: from what stands there to what stood there. Err: a sentence for the owner.
fn way_back(app: &Shared, project: &Path, t: &Taken, at: &Path) -> Result<Vec<Swap>, Stop> {
    let mut out = Vec::new();
    let mut own = Vec::new();
    for (i, k) in t.kept.iter().enumerate() {
        let from = bytes(project, &k.path)?;
        let is = from.as_deref().map(sum);
        if is != k.to && is != k.was {
            own.push(k.path.as_str());
        }
        let to = if k.was.is_some() { std::fs::read(at.join(i.to_string())).ok() } else { None };
        if to.as_deref().map(sum) != k.was {
            return Err(format!("The copy of {} from before is gone, so Arqab can't put it back exactly. Nothing was taken back.", k.path).into());
        }
        out.push(Swap { path: k.path.clone(), from, to });
    }
    if own.is_empty() {
        return Ok(out);
    }
    // Lines of another agent on top of these come out first; lines of the owner stay.
    let (by, mine) = laid_by(app, project, &own);
    if mine.is_empty() {
        return Err(Stop { why: format!("{} after this one. Take the later change out first.", who(&by)), by });
    }
    Err(changed_since(&mine.iter().map(String::as_str).collect::<Vec<_>>()).into())
}

fn changed_since(own: &[&str]) -> String {
    format!("{} was changed since, so it stays as it is. Nothing was taken back. Take your own lines out, or keep the change.", names(own))
}

/// A change that an earlier Arqab took, which kept no copies. Git still knows what the file held, and how long it was on disk:
/// that tells its line ends. Where it does not, nothing is written.
async fn way_back_without_copies(c: &Change, t: &Taken) -> Result<Vec<Swap>, String> {
    if t.files.is_empty() {
        return Err("Arqab did not note what the files were, so it can't take this back safely.".into());
    }
    let is = prints(c).await?;
    let own: Vec<&str> = is.iter().filter(|f| !t.files.contains(f)).map(|(f, _)| f.as_str()).collect();
    if !own.is_empty() {
        return Err(changed_since(&own));
    }
    let all: Vec<&str> = c.files.iter().map(|(_, f)| f.as_str()).collect();
    let (base, now) = (oids(&c.dir, &c.base, &all).await?, oids(&c.dir, &c.now, &all).await?);
    let mut out = Vec::new();
    for (how, f) in &c.files {
        let from = bytes(&c.project, f)?;
        let to = if *how == 'A' {
            None
        } else {
            let unsure = || format!("An earlier Arqab took this change and did not note the line ends of {f}, so it can't put it back exactly. In a terminal, `git checkout -- {f}` does.");
            let stage = git(&c.project, &["--literal-pathspecs", "ls-files", "-s", "--", f]).await?;
            let oid = stage.split(' ').nth(1).ok_or_else(unsure)?.to_owned();
            let size: usize = git(&c.project, &["--literal-pathspecs", "ls-files", "--debug", "--", f]).await?.split("size: ").nth(1).and_then(|s| s.split_whitespace().next()?.parse().ok()).ok_or_else(unsure)?;
            let first = blob(&c.dir, base.get(f).ok_or_else(unsure)?).await?;
            let was = blob(&c.project, &oid).await?;
            // Only when the change on top of it is what stands there now.
            if base.get(f) != Some(&oid) {
                let last = blob(&c.dir, now.get(f).ok_or_else(unsure)?).await?;
                let made = merged(c, &was, &first, &last).await?;
                if made.is_none() || made != from.as_deref().map(plain_ends) {
                    return Err(unsure());
                }
            }
            let long: Vec<u8> = lines(&was).into_iter().flat_map(|(l, end)| [l, if end.is_empty() { b"" } else { b"\r\n" }]).flatten().copied().collect();
            Some(if was.len() == size { was } else if long.len() == size && !was.contains(&0) { long } else { return Err(unsure()) })
        };
        out.push(Swap { path: f.clone(), from, to });
    }
    Ok(out)
}

/// What each file is now, in git's names. Empty: it is not there.
async fn prints(c: &Change) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (_, f) in &c.files {
        let at = c.project.join(f);
        let print = if at.symlink_metadata().is_ok() { git(&c.project, &["hash-object", "--no-filters", "--", f]).await? } else { String::new() };
        out.push((f.clone(), print));
    }
    Ok(out)
}

/// The lines of every file that is shown, asked in one go and cut apart where git begins the next file.
async fn patches(c: &Change) -> Vec<Value> {
    let seen: Vec<&(char, String)> = c.files.iter().take(SHOWN_FILES).collect();
    let open: Vec<&str> = seen.iter().map(|(_, f)| f.as_str()).filter(|f| !may_hold_secrets(Path::new(f))).collect();
    let ask = |files: &[&str]| {
        let args: Vec<String> = ["--literal-pathspecs", "-c", "core.quotePath=false", "diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", "-U3", &c.base, &c.now, "--"].iter().chain(files).map(|s| (*s).to_owned()).collect();
        async move { git(&c.dir, &args.iter().map(String::as_str).collect::<Vec<_>>()).await.unwrap_or_default() }
    };
    let mut each: Vec<String> = Vec::new();
    if !open.is_empty() {
        for l in ask(&open).await.split_inclusive('\n') {
            // Every line of a file's own begins with a sign, so this can only be the next file.
            if l.starts_with("diff --git ") {
                each.push(String::new());
            }
            if let Some(p) = each.last_mut() {
                p.push_str(l);
            }
        }
    }
    if each.len() != open.len() {
        each.clear();
        for f in &open {
            each.push(ask(&[*f]).await);
        }
    }
    let by: HashMap<&str, String> = open.into_iter().zip(each).collect();
    let row = |(how, f): &(char, String)| {
        let patch = by.get(f.as_str());
        // From the first place on: the lines before it only repeat the name.
        let body = patch.and_then(|p| p.find("\n@@").map(|i| p[i + 1..].trim_end_matches('\n'))).unwrap_or("");
        json!({"path": f, "how": match how { 'A' => "new", 'D' => "removed", _ => "changed" }, "patch": masked(body, SHOWN_CHARS), "cut": body.chars().count() > SHOWN_CHARS, "hidden": patch.is_none()})
    };
    seen.into_iter().map(row).collect()
}

/// The change as the page shows it: its files, whether it is in the project, and what is in the way of the next press.
async fn told(app: &Shared, c: &Change, files: Vec<Value>) -> Result<Value, No> {
    // Its record may have changed since `c` was read.
    let m = locked(&app.swarm.inner).slot(&c.m.id).ok_or_else(no_mission)?.m.clone();
    let taken = m.inner.taken.as_ref().filter(|t| t.tree == c.now);
    let dir = locked(&app.swarm.inner).dir().map_err(conflict)?;
    let stop = match taken {
        Some(t) if !t.kept.is_empty() => way_back(app, &c.project, t, &kept_dir(&dir, &m.id)).err(),
        Some(_) => None,
        None => hindrance(app, c).await,
    };
    let (why, by) = stop.map_or((None, vec![]), |s| (Some(mask(&s.why)), s.by));
    Ok(json!({
        "tree": c.now, "files": files, "more": c.files.len().saturating_sub(SHOWN_FILES), "project": m.inner.project_name,
        "can": taken.is_none() && why.is_none(), "why_not": why, "by": by, "taken": taken.map(|t| t.at), "left_out": m.inner.left_out,
    }))
}

async fn shown(app: &Shared, id: &str) -> Result<Value, No> {
    match read(app, id).await? {
        Ok(c) => {
            let files = patches(&c).await;
            told(app, &c, files).await
        }
        Err(why) => {
            let m = locked(&app.swarm.inner).slot(id).ok_or_else(no_mission)?.m.clone();
            // The agent's folder is gone, but its change stands in the project: the copies from before still take it out.
            let Some(t) = m.inner.taken.as_ref().filter(|t| !t.kept.is_empty()) else {
                return Ok(json!({"files": [], "more": 0, "can": false, "why_not": why, "by": [], "taken": null}));
            };
            let how = |k: &Kept| if k.was.is_none() { "new" } else if k.to.is_none() { "removed" } else { "changed" };
            let files: Vec<Value> = t.kept.iter().map(|k| json!({"path": k.path, "how": how(k), "patch": "", "cut": false, "hidden": false})).collect();
            Ok(json!({"tree": t.tree, "files": files, "more": 0, "project": m.inner.project_name, "can": false, "why_not": null, "by": [], "taken": t.at}))
        }
    }
}

pub(super) async fn get_change(State(app): State<Shared>, Query(q): Query<IdQ>) -> ApiResult {
    Ok(Json(shown(&app, &q.id).await?))
}

#[derive(Deserialize)]
pub(super) struct TakeQ {
    id: String,
    /// The change the owner had on screen. Another one is not taken in its place.
    tree: String,
}

fn keep(app: &Shared, id: &str, taken: Option<Taken>, line: Option<&str>) -> Result<(), No> {
    let mut g = locked(&app.swarm.inner);
    let dir = g.dir().map_err(conflict)?;
    let s = g.slot(id).ok_or_else(no_mission)?;
    s.m.inner.taken = taken;
    if let Some(line) = line {
        s.note("system", line);
    }
    app.swarm.disk.save(&dir, &s.m);
    Ok(())
}

/// The owner pressed it: the change goes into the project's files, uncommitted.
pub(super) async fn post_take(State(app): State<Shared>, Json(q): Json<TakeQ>) -> ApiResult {
    locked(&app.swarm.inner).mine().map_err(conflict)?;
    // In a task of its own: a browser that goes away must not stop it halfway.
    tokio::spawn(async move {
        let _one = ONE.lock().await;
        let c = read(&app, &q.id).await?.map_err(conflict)?;
        if c.now != q.tree {
            return Err(conflict("The change is not the one you looked at any more. Read it again first."));
        }
        let files = if c.m.inner.taken.as_ref().is_some_and(|t| t.tree == c.now) {
            patches(&c).await
        } else {
            // The files are read before the owner's own work is looked for, and compared again before each is written.
            let there = present(&c);
            let all = async {
                match there {
                    Ok(there) => wanted(&c, there).await,
                    Err(e) => Err(e),
                }
            };
            let (all, stop, files) = tokio::join!(all, hindrance(&app, &c), patches(&c));
            if let Some(stop) = stop {
                return Err(stop.no());
            }
            let all = all.map_err(conflict)?;
            let at = kept_dir(&locked(&app.swarm.inner).dir().map_err(conflict)?, &q.id);
            let dirs = new_dirs(&c.project, &all);
            let kept = keep_copies(&at, &all).map_err(|e| conflict(format!("Arqab could not keep a copy of your files first, so it changed nothing: {}", mask(&e))))?;
            // Noted before the first file is written: should Arqab be stopped in between, Undo still knows the way back.
            let before = c.m.inner.taken.clone();
            keep(&app, &q.id, Some(Taken { at: now(), tree: c.now.clone(), files: Vec::new(), kept, dirs: dirs.clone() }), None)?;
            if let Err(e) = swap(&c.project, &all) {
                drop_dirs(&c.project, &dirs);
                let whole = e.1.is_empty();
                let say = failed(e, &at);
                keep(&app, &q.id, before, Some("The change could not go into the project"))?;
                if whole {
                    let _ = std::fs::remove_dir_all(&at);
                }
                return Err(conflict(say));
            }
            drop_empty(&c.project, &all);
            let taken = locked(&app.swarm.inner).slot(&q.id).and_then(|s| {
                s.m.inner.left_out = false;
                s.m.inner.taken.clone()
            });
            keep(&app, &q.id, taken, Some("You took the change into the project"))?;
            crate::pulse::look_again(&app);
            files
        };
        Ok(Json(told(&app, &c, files).await?))
    })
    .await
    .map_err(fail)?
}

/// Takes it out again, while the files are as it left them.
pub(super) async fn post_untake(State(app): State<Shared>, Json(q): Json<TakeQ>) -> ApiResult {
    locked(&app.swarm.inner).mine().map_err(conflict)?;
    tokio::spawn(async move {
        take_out(&app, &q.id).await?;
        Ok(Json(shown(&app, &q.id).await?))
    })
    .await
    .map_err(fail)?
}

/// The project a mission's change stands in, when it does, and its files.
pub(crate) fn stands_in(app: &Shared, id: &str) -> Option<(String, Vec<String>)> {
    let mut g = locked(&app.swarm.inner);
    let m = &g.slot(id)?.m;
    let t = m.inner.taken.as_ref()?;
    let files = if t.kept.is_empty() { t.files.iter().map(|f| f.0.clone()).collect() } else { t.kept.iter().map(|k| k.path.clone()).collect() };
    Some((m.inner.project_name.clone().unwrap_or_else(|| "your project".into()), files))
}

/// Takes a change out of the project again. What is not in it is left alone. Refused, nothing has changed.
pub(crate) async fn take_out(app: &Shared, id: &str) -> Result<(), No> {
    let _one = ONE.lock().await;
    let (m, dir) = {
        let mut g = locked(&app.swarm.inner);
        let dir = g.dir().map_err(conflict)?;
        (g.slot(id).ok_or_else(no_mission)?.m.clone(), dir)
    };
    let Some(t) = &m.inner.taken else { return Ok(()) };
    let at = kept_dir(&dir, id);
    let (project, all) = if t.kept.is_empty() {
        let c = read(app, id).await?.map_err(conflict)?;
        if t.tree != c.now {
            return Err(conflict("The agent’s copy changed since, so Arqab can’t tell what to take back. Nothing was changed."));
        }
        let all = way_back_without_copies(&c, t).await.map_err(|e| conflict(mask(&e)))?;
        (c.project, all)
    } else {
        let project = PathBuf::from(m.inner.project_dir.as_deref().ok_or_else(|| conflict("Its project is not known any more."))?);
        let all = way_back(app, &project, t, &at).map_err(Stop::no)?;
        (project, all)
    };
    swap(&project, &all).map_err(|e| conflict(failed(e, &at)))?;
    drop_dirs(&project, &t.dirs);
    keep(app, id, None, Some("You took the change back out of the project"))?;
    let _ = std::fs::remove_dir_all(&at);
    crate::pulse::look_again(app);
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct LeaveQ {
    id: String,
    /// false: it waits for a yes again.
    out: bool,
}

/// The owner does not want this change now. It stops waiting for them; the change itself stays where it is, to read or take later.
pub(super) async fn post_leave(State(app): State<Shared>, Json(q): Json<LeaveQ>) -> ApiResult {
    {
        let mut g = locked(&app.swarm.inner);
        g.mine().map_err(conflict)?;
        let dir = g.dir().map_err(conflict)?;
        let s = g.slot(&q.id).ok_or_else(no_mission)?;
        s.m.inner.left_out = q.out;
        app.swarm.disk.save(&dir, &s.m);
    }
    crate::pulse::look_again(&app);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Rig, MINUTE};
    use super::*;

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "core.fsync=none"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
    }

    async fn look(rig: &Rig, id: &str) -> Value {
        rig.send(&format!("/swarm/change?id={id}"), "", "", Value::Null).await.1
    }

    async fn press(rig: &Rig, what: &str, id: &str) -> (StatusCode, Value) {
        let tree = look(rig, id).await["tree"].clone();
        rig.send(&format!("/swarm/{what}"), "", "", json!({"id": id, "tree": tree})).await
    }

    /// A finished builder whose copy then holds exactly this change.
    async fn changed(rig: &Rig, edit: impl Fn(&Path)) -> String {
        let m = rig.build("write", json!({})).await;
        let dir = PathBuf::from(m.cwd.as_deref().unwrap());
        std::fs::remove_file(dir.join("new.txt")).unwrap();
        edit(&dir);
        m.id
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_is_shown_taken_and_taken_back() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        std::fs::write(repo.join("words.md"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(repo.join("old.md"), "old\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let head = sh(&repo, &["rev-parse", "HEAD"]);
        let id = changed(&rig, |d| {
            std::fs::write(d.join("words.md"), "one\ntwo and a half\nthree\n").unwrap();
            std::fs::write(d.join("new.bin"), [0u8, 159, 146, 150, 10, 32, 10, 10]).unwrap();
            std::fs::remove_file(d.join("old.md")).unwrap();
        })
        .await;
        // The owner's other unsaved work is no reason to stop, and stays.
        std::fs::write(repo.join("mine.txt"), "mine").unwrap();

        let v = look(&rig, &id).await;
        let row = |f: &str| v["files"].as_array().unwrap().iter().find(|x| x["path"] == f).unwrap().clone();
        assert_eq!((&v["can"], &v["why_not"], &v["taken"]), (&json!(true), &Value::Null, &Value::Null), "{v}");
        assert!(row("words.md")["patch"].as_str().unwrap().contains("-two\n+two and a half"), "{v}");
        assert_eq!((&row("new.bin")["how"], &row("old.md")["how"]), (&json!("new"), &json!("removed")));
        assert_eq!(std::fs::read_to_string(repo.join("words.md")).unwrap().replace('\r', ""), "one\ntwo\nthree\n", "looking changes nothing");

        // Another change than the one on screen is not taken.
        assert_eq!(rig.send("/swarm/take", "", "", json!({"id": id, "tree": "0000"})).await.0, StatusCode::CONFLICT);
        let (ok, v) = press(&rig, "take", &id).await;
        assert_eq!(ok, StatusCode::OK, "{v}");
        assert!(v["taken"].is_i64() && v["can"] == false && v["why_not"].is_null(), "{v}");
        assert_eq!(std::fs::read_to_string(repo.join("words.md")).unwrap().replace('\r', ""), "one\ntwo and a half\nthree\n");
        assert_eq!(std::fs::read(repo.join("new.bin")).unwrap(), [0u8, 159, 146, 150, 10, 32, 10, 10]);
        assert!(!repo.join("old.md").exists());
        // Nothing committed, nothing staged; a second press does nothing more.
        assert_eq!((sh(&repo, &["rev-parse", "HEAD"]), sh(&repo, &["diff", "--cached", "--name-only"])), (head, String::new()));
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK);

        // Undo never goes over what the owner did since.
        std::fs::write(repo.join("words.md"), "one\nmy own\nthree\n").unwrap();
        let (no, v) = press(&rig, "untake", &id).await;
        assert!(no == StatusCode::CONFLICT && v["error"].as_str().unwrap().starts_with("words.md was changed since"), "{v}");
        assert!(repo.join("new.bin").exists() && !repo.join("old.md").exists());
        sh(&repo, &["checkout", "--", "."]);
        std::fs::remove_file(repo.join("new.bin")).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn undo_leaves_the_project_as_it_was() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        // Line ends as Windows writes them.
        sh(&repo, &["config", "core.autocrlf", "true"]);
        std::fs::write(repo.join("words.md"), "one\r\ntwo\r\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let id = changed(&rig, |d| std::fs::write(d.join("words.md"), "one\r\ntwo\r\nthree\r\n").unwrap()).await;
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK);
        assert_eq!(std::fs::read_to_string(repo.join("words.md")).unwrap(), "one\r\ntwo\r\nthree\r\n");
        let (ok, v) = press(&rig, "untake", &id).await;
        assert!(ok == StatusCode::OK && v["can"] == true && v["taken"].is_null(), "{v}");
        assert_eq!((std::fs::read_to_string(repo.join("words.md")).unwrap().as_str(), sh(&repo, &["status", "--porcelain"]).as_str()), ("one\r\ntwo\r\n", ""));
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK, "and it can be taken again");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_never_goes_over_the_owners_own_work() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        std::fs::write(repo.join("words.md"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(repo.join(".gitignore"), "kept.txt\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let edit = changed(&rig, |d| std::fs::write(d.join("words.md"), "one\ntwo\nTHREE\n").unwrap()).await;
        let new = changed(&rig, |d| {
            std::fs::write(d.join("words.md"), "ONE\ntwo\nthree\n").unwrap();
            std::fs::write(d.join("extra.txt"), "agent").unwrap();
        })
        .await;
        let refused = |why: &'static str, id: String| {
            let (rig, repo) = (&rig, &repo);
            async move {
                let before = (sh(repo, &["status", "--porcelain", "--ignored"]), std::fs::read(repo.join("words.md")).unwrap());
                let v = look(rig, &id).await;
                assert!(v["can"] == false && v["why_not"].as_str().unwrap().contains(why), "{why}: {v}");
                assert_eq!(press(rig, "take", &id).await.0, StatusCode::CONFLICT);
                assert_eq!((sh(repo, &["status", "--porcelain", "--ignored"]), std::fs::read(repo.join("words.md")).unwrap()), before);
            }
        };
        // Changed and not committed, also in another line of the file.
        std::fs::write(repo.join("words.md"), "mine\none\ntwo\nthree\n").unwrap();
        refused("changes of your own in words.md", edit.clone()).await;
        // Staged is not committed either, and neither is what git was told not to look at.
        sh(&repo, &["add", "words.md"]);
        refused("changes of your own in words.md", edit.clone()).await;
        sh(&repo, &["reset", "-q", "--hard"]);
        sh(&repo, &["update-index", "--assume-unchanged", "words.md"]);
        std::fs::write(repo.join("words.md"), "mine\none\ntwo\nthree\n").unwrap();
        refused("changes of your own in words.md", edit.clone()).await;
        sh(&repo, &["update-index", "--no-assume-unchanged", "words.md"]);
        sh(&repo, &["reset", "-q", "--hard"]);
        // One file in the way stops all of it.
        std::fs::write(repo.join("extra.txt"), "mine").unwrap();
        refused("has extra.txt already", new.clone()).await;
        std::fs::write(repo.join(".gitignore"), "kept.txt\nextra.txt\n").unwrap();
        refused("has extra.txt already", new.clone()).await;
        sh(&repo, &["checkout", "--", ".gitignore"]);
        std::fs::remove_file(repo.join("extra.txt")).unwrap();
        // In the middle of a merge.
        std::fs::write(repo.join(".git").join("MERGE_HEAD"), sh(&repo, &["rev-parse", "HEAD"])).unwrap();
        refused("middle of a merge", edit.clone()).await;
        std::fs::remove_file(repo.join(".git").join("MERGE_HEAD")).unwrap();
        // The project moved on: what still fits is taken, what does not is said.
        std::fs::write(repo.join("words.md"), "one\ntwo\n3\n").unwrap();
        sh(&repo, &["commit", "-qam", "moved on"]);
        let (no, v) = press(&rig, "take", &edit).await;
        assert!(no == StatusCode::CONFLICT && v["error"].as_str().unwrap().contains("moved on"), "{v}");
        assert_eq!(sh(&repo, &["status", "--porcelain"]), "");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn secrets_links_and_readers_are_told_plainly() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        let id = changed(&rig, |d| std::fs::write(d.join(".env"), "PASSWORD=hunter22").unwrap()).await;
        let v = look(&rig, &id).await;
        assert!(v["can"] == false && v["files"][0]["hidden"] == true && !v.to_string().contains("hunter22"), "{v}");
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::CONFLICT);
        assert!(!repo.join(".env").exists());
        let id = rig.play("ok").await;
        rig.over(&id).await;
        assert_eq!(look(&rig, &id).await["why_not"], "This agent only read, so it changed nothing.");
        let none = rig.build("nap", json!({})).await;
        assert_eq!(look(&rig, &none.id).await["why_not"], "It changed no files.");
        // Its folder was cleared away by hand.
        let id = changed(&rig, |d| std::fs::write(d.join("a.txt"), "a").unwrap()).await;
        std::fs::remove_dir_all(rig.get(&id).cwd.unwrap()).unwrap();
        assert!(look(&rig, &id).await["why_not"].as_str().unwrap().contains("not there any more"));
        assert_eq!(rig.send("/swarm/change?id=nobody", "", "", Value::Null).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn undo_of_an_answer_opens_the_question_unless_its_change_is_in_the_project() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        std::fs::write(repo.join("words.md"), "one\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let id = changed(&rig, |d| std::fs::write(d.join("words.md"), "two\n").unwrap()).await;
        let released = || locked(&rig.app.swarm.inner).slot(&id).unwrap().m.inner.released;
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK);
        // Whichever way it went on: nothing is called undone while its change stands in the project unsaid.
        for copy in [false, true] {
            assert_eq!(take_back(&rig.app, &id, copy, false).await.unwrap_err().0, StatusCode::CONFLICT);
        }
        assert!(!released());
        // Kept on purpose: the answer is taken back, the change stays, and both are known.
        take_back(&rig.app, &id, false, true).await.unwrap();
        assert!(released() && stands_in(&rig.app, &id).is_some());
        let v = view(snap(locked(&rig.app.swarm.inner).slot(&id).unwrap()));
        assert_eq!((&v["taken_back"], v["change_in"].is_string()), (&json!(true), true), "{v}");
        assert_eq!(press(&rig, "untake", &id).await.0, StatusCode::OK);
        take_back(&rig.app, &id, false, false).await.unwrap();
        assert!(released() && stands_in(&rig.app, &id).is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_refusal_names_the_agent_in_the_way_and_never_the_owner_for_it() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        std::fs::write(repo.join("words.md"), "one\ntwo\n").unwrap();
        std::fs::write(repo.join("other.md"), "x\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let before = all_of(&repo);
        let edit = |text: &'static str| move |d: &Path| {
            std::fs::write(d.join("words.md"), text).unwrap();
            std::fs::write(d.join("made.md"), text).unwrap();
        };
        let (a, b) = (changed(&rig, edit("one\nA\n")).await, changed(&rig, edit("one\nB\n")).await);
        locked(&rig.app.swarm.inner).slot(&a).unwrap().m.title = "The first".into();
        assert_eq!(press(&rig, "take", &a).await.0, StatusCode::OK);
        let (no, v) = press(&rig, "take", &b).await;
        let why = v["error"].as_str().unwrap();
        assert!(no == StatusCode::CONFLICT && why.starts_with("\u{201c}The first\u{201d} changed made.md and words.md before") && !why.contains("of your own"), "{v}");
        assert_eq!((&v["by"][0]["id"], &look(&rig, &b).await["by"][0]["id"]), (&json!(a), &json!(a)));
        // One line of the owner on top, and it is theirs: no agent is named, nothing is offered.
        let taken = std::fs::read(repo.join("words.md")).unwrap();
        std::fs::write(repo.join("words.md"), "one\nA\nmine\n").unwrap();
        let v = look(&rig, &b).await;
        assert!(v["why_not"].as_str().unwrap().contains("changes of your own in words.md") && v["by"] == json!([]), "{v}");
        let v = look(&rig, &a).await;
        assert!(v["taken"].is_i64() && v["why_not"].as_str().unwrap().starts_with("words.md was changed since") && v["by"] == json!([]), "{v}");
        std::fs::write(repo.join("words.md"), taken).unwrap();
        // The way out that is offered works, and the second one goes in.
        assert_eq!(press(&rig, "untake", &a).await.0, StatusCode::OK);
        assert_eq!(all_of(&repo), before);
        assert_eq!(press(&rig, "take", &b).await.0, StatusCode::OK);
        // Undo under a later agent's lines names that one.
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "taken"]);
        let c = changed(&rig, |d| std::fs::write(d.join("words.md"), "one\nC\n").unwrap()).await;
        assert_eq!(press(&rig, "take", &c).await.0, StatusCode::OK);
        let (no, v) = press(&rig, "untake", &b).await;
        assert!(no == StatusCode::CONFLICT && v["by"][0]["id"] == json!(c) && v["error"].as_str().unwrap().contains("Take the later change out first"), "{v}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn new_and_deleted_files_go_in_and_out_whole() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        std::fs::create_dir_all(repo.join("old").join("deep")).unwrap();
        for f in ["old/deep/a.md", "old/deep/b.md", "stay.md"] {
            std::fs::write(repo.join(f), format!("{f}\n")).unwrap();
        }
        std::fs::write(repo.join("empty.md"), "").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "files"]);
        let before = all_of(&repo);
        let id = changed(&rig, |d| {
            std::fs::remove_dir_all(d.join("old")).unwrap();
            std::fs::remove_file(d.join("empty.md")).unwrap();
            std::fs::create_dir_all(d.join("new")).unwrap();
            std::fs::write(d.join("new").join("empty.txt"), "").unwrap();
            std::fs::write(d.join("new").join("caf\u{e9} \u{fc}.md"), "diff --git a/x b/x\n@@ odd @@\n").unwrap();
            std::fs::write(d.join("stay.md"), "stay.md\nmore\n").unwrap();
        })
        .await;
        let v = look(&rig, &id).await;
        let row = |f: &str| v["files"].as_array().unwrap().iter().find(|x| x["path"] == f).unwrap_or_else(|| panic!("{f}: {v}")).clone();
        assert!(row("stay.md")["patch"].as_str().unwrap().contains("+more") && row("new/caf\u{e9} \u{fc}.md")["patch"].as_str().unwrap().contains("+diff --git a/x b/x"), "{v}");
        assert_eq!((v["files"].as_array().unwrap().len(), &row("old/deep/a.md")["how"], &row("new/empty.txt")["how"]), (6, &json!("removed"), &json!("new")));
        let (ok, v) = press(&rig, "take", &id).await;
        assert!(ok == StatusCode::OK && v["files"].as_array().unwrap().len() == 6 && v["taken"].is_i64() && v["why_not"].is_null(), "{v}");
        assert!(!repo.join("old").exists() && !repo.join("empty.md").exists() && std::fs::read(repo.join("new/empty.txt")).unwrap().is_empty());
        // A file the owner made again where one was deleted is theirs.
        std::fs::write(repo.join("empty.md"), "mine").unwrap();
        assert_eq!(press(&rig, "untake", &id).await.0, StatusCode::CONFLICT);
        assert!(!repo.join("old").exists() && repo.join("new/empty.txt").exists(), "all or nothing");
        std::fs::remove_file(repo.join("empty.md")).unwrap();
        // The agent's folder is not needed to take it out.
        std::fs::remove_dir_all(rig.get(&id).cwd.unwrap()).unwrap();
        assert!(look(&rig, &id).await["taken"].is_i64());
        assert_eq!(rig.send("/swarm/untake", "", "", json!({"id": id, "tree": ""})).await.0, StatusCode::OK);
        assert_eq!(all_of(&repo), before);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_waits_until_it_is_taken_or_left_out() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        std::fs::write(repo.join("words.md"), "one\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let id = changed(&rig, |d| std::fs::write(d.join("words.md"), "two\n").unwrap()).await;
        let waits = || rig.app.swarm.changes().into_iter().filter(|n| n.id == id).map(|n| (n.kind, n.mission)).collect::<Vec<_>>();
        assert_eq!(waits(), [("change", true)]);
        for (out, n) in [(true, 0), (false, 1)] {
            assert_eq!(rig.send("/swarm/leave", "", "", json!({"id": id, "out": out})).await.0, StatusCode::OK);
            assert_eq!(waits().len(), n);
        }
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK);
        assert!(waits().is_empty());
        assert_eq!(press(&rig, "untake", &id).await.0, StatusCode::OK);
        assert_eq!(waits().len(), 1);
    }

    #[test]
    fn a_line_keeps_its_own_end() {
        for (old, new, want) in [
            ("a\nb\n", "a\r\nB\r\nb\r\n", "a\nB\nb\n"),
            ("a\r\nb\r\n", "a\nb\nc\n", "a\r\nb\r\nc\r\n"),
            ("a\r\nb\nc\r\n", "a\nB\nnew\nc\n", "a\r\nB\nnew\nc\r\n"),
            ("a\r\nb\nc", "a\nb\nc\nd\n", "a\r\nb\nc\nd\n"),
            ("a\nb\r\n", "a\r\nb", "a\nb"),
            ("a", "a\r\nb", "a\r\nb"),
            ("", "x\n", "x\n"),
            ("a\nb\r\n", "", ""),
        ] {
            assert_eq!(String::from_utf8(with_ends_of(old.as_bytes(), new.as_bytes())).unwrap(), want, "{old:?} {new:?}");
        }
        let long: Vec<String> = (0..2_500).map(|i| i.to_string()).collect();
        let (a, b): (Vec<&[u8]>, Vec<&[u8]>) = (long.iter().map(|s| s.as_bytes()).collect(), long.iter().rev().map(|s| s.as_bytes()).collect());
        assert!(pairs(&a, &b).windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
    }

    /// Every file of the project outside `.git`, byte for byte, and what git says of it.
    fn all_of(repo: &Path) -> (std::collections::BTreeMap<String, Vec<u8>>, String) {
        let files = walkdir::WalkDir::new(repo).into_iter().filter_entry(|e| e.file_name() != ".git").flatten().filter(|e| e.path() != repo);
        let map = files.map(|e| (e.path().strip_prefix(repo).unwrap().display().to_string().replace('\\', "/"), if e.file_type().is_dir() { b"<dir>".to_vec() } else { std::fs::read(e.path()).unwrap() })).collect();
        (map, sh(repo, &["status", "--porcelain", "--untracked-files=all"]))
    }

    const FILES: [(&str, &str); 7] = [
        ("lf.md", "one\ntwo\nthree\n"),
        ("crlf.md", "one\r\ntwo\r\nthree\r\n"),
        ("mixed.md", "one\r\ntwo\nthree\r\n"),
        ("open.md", "one\ntwo\nthree"),
        ("open-crlf.md", "one\r\ntwo\r\nthree"),
        ("lf.win", "one\ntwo\nthree\n"),
        ("crlf.unix", "one\r\ntwo\r\nthree\r\n"),
    ];

    /// A project with files of every kind, and a finished agent that changed each.
    async fn every_kind(rig: &Rig, crlf: &str) -> (PathBuf, String) {
        let repo = rig.shop();
        sh(&repo, &["config", "core.autocrlf", crlf]);
        std::fs::write(repo.join(".gitattributes"), "*.win text eol=crlf\n*.unix text eol=lf\n").unwrap();
        for (f, text) in FILES {
            std::fs::write(repo.join(f), text).unwrap();
        }
        std::fs::write(repo.join("pic.bin"), [0u8, 13, 10, 10, 200]).unwrap();
        std::fs::write(repo.join("gone.md"), "old\nfile\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "every kind"]);
        let id = changed(rig, |d| {
            for (f, _) in FILES {
                let text = std::fs::read_to_string(d.join(f)).unwrap();
                let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
                std::fs::write(d.join(f), text.replace("two", &format!("two and a half{end}new"))).unwrap();
            }
            std::fs::write(d.join("pic.bin"), [0u8, 10, 13, 10, 7]).unwrap();
            std::fs::remove_file(d.join("gone.md")).unwrap();
            std::fs::create_dir_all(d.join("deep").join("er")).unwrap();
            std::fs::write(d.join("deep").join("er").join("new.md"), "a\nb").unwrap();
        })
        .await;
        (repo, id)
    }

    async fn there_and_back(crlf: &str) {
        let rig = Rig::new(MINUTE);
        let (repo, id) = every_kind(&rig, crlf).await;
        let before = all_of(&repo);
        assert_eq!(before.1, "", "{crlf}");
        for _ in 0..2 {
            let (ok, v) = press(&rig, "take", &id).await;
            assert!(ok == StatusCode::OK && v["taken"].is_i64(), "{crlf}: {v}");
            for (f, was) in FILES {
                let end = if was.contains("two\r\n") { "\r\n" } else { "\n" };
                assert_eq!(std::fs::read_to_string(repo.join(f)).unwrap(), was.replace("two", &format!("two and a half{end}new")), "{crlf} {f}");
            }
            assert_eq!(std::fs::read(repo.join("pic.bin")).unwrap(), [0u8, 10, 13, 10, 7]);
            assert_eq!(std::fs::read(repo.join("deep/er/new.md")).unwrap(), b"a\nb");
            assert!(!repo.join("gone.md").exists() && sh(&repo, &["diff", "--cached", "--name-only"]).is_empty());
            let (ok, v) = press(&rig, "untake", &id).await;
            assert!(ok == StatusCode::OK && v["can"] == true && v["taken"].is_null(), "{crlf}: {v}");
            assert_eq!(all_of(&repo), before, "{crlf}");
        }
        assert!(!kept_dir(&locked(&rig.app.swarm.inner).dir().unwrap(), &id).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn undo_gives_back_every_byte_with_autocrlf_true() {
        there_and_back("true").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn undo_gives_back_every_byte_with_autocrlf_false() {
        there_and_back("false").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn undo_gives_back_every_byte_with_autocrlf_input() {
        there_and_back("input").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_write_that_fails_halfway_puts_everything_back() {
        let rig = Rig::new(MINUTE);
        let (repo, id) = every_kind(&rig, "true").await;
        let before = all_of(&repo);
        // The last file git names can't be written.
        let lock = |on: bool| {
            let at = repo.join("pic.bin");
            let mut p = at.metadata().unwrap().permissions();
            p.set_readonly(on);
            std::fs::set_permissions(at, p).unwrap();
        };
        lock(true);
        let (no, v) = press(&rig, "take", &id).await;
        assert!(no == StatusCode::CONFLICT && v["error"].as_str().unwrap().starts_with("pic.bin can't be written") && v["error"].as_str().unwrap().ends_with("Everything is as it was before you pressed."), "{v}");
        assert_eq!(all_of(&repo), before);
        assert!(look(&rig, &id).await["taken"].is_null());
        lock(false);
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK);
        let taken = all_of(&repo);
        lock(true);
        let (no, v) = press(&rig, "untake", &id).await;
        assert!(no == StatusCode::CONFLICT && v["error"].as_str().unwrap().contains("Everything is as it was"), "{v}");
        assert_eq!(all_of(&repo), taken, "Undo is all or nothing too");
        assert!(look(&rig, &id).await["taken"].is_i64());
        lock(false);
        assert_eq!(press(&rig, "untake", &id).await.0, StatusCode::OK);
        assert_eq!(all_of(&repo), before);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_an_earlier_arqab_took_comes_back_whole_or_not_at_all() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        sh(&repo, &["config", "core.autocrlf", "true"]);
        let put = |t: [&str; 2]| ["lf.md", "crlf.md"].iter().zip(t).for_each(|(f, t)| std::fs::write(repo.join(f), t).unwrap());
        put(["one\ntwo\n", "one\r\ntwo\r\n"]);
        std::fs::write(repo.join("mixed.md"), "one\r\ntwo\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let before = all_of(&repo);
        // As it did it: `git apply`, which writes the whole file with the line ends of the setting, and git's names for the result.
        let old_take = |id: String, files: &'static [&'static str]| {
            let c = PathBuf::from(rig.get(&id).cwd.unwrap());
            sh(&c, &["add", "-A"]);
            let patch = rig.dir.join("old.patch");
            sh(&c, &["diff", "--cached", "--binary", "--full-index", "--output", &patch.display().to_string()]);
            sh(&repo, &["apply", "--whitespace=nowarn", &patch.display().to_string()]);
            let files = files.iter().map(|f| (f.to_string(), sh(&repo, &["hash-object", "--no-filters", "--", f]))).collect();
            let tree = sh(&c, &["write-tree"]);
            locked(&rig.app.swarm.inner).slot(&id).unwrap().m.inner.taken = Some(Taken { at: 5, tree, files, ..Taken::default() });
        };
        let id = changed(&rig, |d| ["lf.md", "crlf.md"].iter().for_each(|f| std::fs::write(d.join(f), "one\r\nTWO\r\n").unwrap())).await;
        old_take(id.clone(), &["crlf.md", "lf.md"]);
        assert_eq!(std::fs::read(repo.join("lf.md")).unwrap(), b"one\r\nTWO\r\n", "that was the fault");
        let (ok, v) = press(&rig, "untake", &id).await;
        assert_eq!(ok, StatusCode::OK, "{v}");
        assert_eq!(all_of(&repo), before);
        // Two kinds of line ends in one file can't be known any more: nothing is written, and it says so.
        let id = changed(&rig, |d| std::fs::write(d.join("mixed.md"), "one\r\nTWO\r\n").unwrap()).await;
        old_take(id.clone(), &["mixed.md"]);
        let taken = all_of(&repo);
        let (no, v) = press(&rig, "untake", &id).await;
        assert!(no == StatusCode::CONFLICT && v["error"].as_str().unwrap().contains("did not note the line ends of mixed.md"), "{v}");
        assert_eq!(all_of(&repo), taken);
        // What the old Undo left behind, other line ends and nothing else, is no work of the owner.
        sh(&repo, &["checkout", "--", "."]);
        put(["one\r\ntwo\r\n", "one\r\ntwo\r\n"]);
        let id = changed(&rig, |d| std::fs::write(d.join("lf.md"), "one\r\nTWO\r\n").unwrap()).await;
        assert_eq!(look(&rig, &id).await["can"], true);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_project_that_moved_on_keeps_its_own_lines_and_ends() {
        let rig = Rig::new(MINUTE);
        let repo = rig.shop();
        sh(&repo, &["config", "core.autocrlf", "true"]);
        std::fs::write(repo.join("words.md"), "1\n2\n3\n4\n5\n6\n").unwrap();
        sh(&repo, &["add", "-A"]);
        sh(&repo, &["commit", "-qm", "words"]);
        let id = changed(&rig, |d| std::fs::write(d.join("words.md"), "1\r\n2\r\n3\r\n4\r\n5\r\nsix\r\n").unwrap()).await;
        std::fs::write(repo.join("words.md"), "one\n2\n3\n4\n5\n6\n").unwrap();
        sh(&repo, &["commit", "-qam", "moved on"]);
        let before = all_of(&repo);
        assert_eq!(press(&rig, "take", &id).await.0, StatusCode::OK);
        assert_eq!(std::fs::read(repo.join("words.md")).unwrap(), b"one\n2\n3\n4\n5\nsix\n");
        assert_eq!(press(&rig, "untake", &id).await.0, StatusCode::OK);
        assert_eq!(all_of(&repo), before);
    }
}
