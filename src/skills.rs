//! One folder holds every skill (`~/Arqab/skills/<name>/SKILL.md`). Each agent's
//! skills folder (Claude Code, Codex, ...) gets a link to every skill in it, so
//! you add or edit a skill once and every agent sees it.

use crate::config::Config;
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: String,
    /// The agent folders that link to this skill.
    pub linked_in: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct SyncReport {
    pub linked: Vec<String>,
    pub already_ok: usize,
    pub fixed: Vec<String>,
    /// A real folder with the same name is in the way; it was left alone.
    pub conflicts: Vec<String>,
    pub adopted: Vec<String>,
    pub backup_dir: Option<String>,
    pub skipped_targets: Vec<String>,
    /// Links that could not be made or replaced; the rest of the run went on.
    pub errors: Vec<String>,
    /// How the last new link was made: "symlink" or "junction". None when no link was needed.
    pub link_kind: Option<&'static str>,
}

pub fn list(cfg: &Config) -> Result<Vec<Skill>> {
    let mut out = Vec::new();
    if !cfg.skills_dir.is_dir() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(&cfg.skills_dir)? {
        let entry = entry?;
        let dir = entry.path();
        let md = dir.join("SKILL.md");
        if !md.is_file() {
            continue;
        }
        let folder = entry.file_name().to_string_lossy().into_owned();
        let (name, description) = frontmatter(&std::fs::read_to_string(&md).unwrap_or_default());
        let linked_in = cfg
            .skill_targets
            .iter()
            .filter(|t| points_to(&t.join(&folder), &dir))
            .map(|t| t.display().to_string())
            .collect();
        out.push(Skill { name: name.unwrap_or(folder), description: description.unwrap_or_default(), path: dir.display().to_string(), linked_in });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    Ok(out)
}

/// Links every central skill into every agent folder. With `adopt`, skills that
/// exist only inside an agent folder are first moved into the central folder
/// (the original is kept in `~/.arqab/backups/`).
pub fn sync(cfg: &Config, adopt: bool) -> Result<SyncReport> {
    std::fs::create_dir_all(&cfg.skills_dir).with_context(|| format!("creating {}", cfg.skills_dir.display()))?;
    let mut report = SyncReport::default();
    let targets: Vec<&PathBuf> = cfg
        .skill_targets
        .iter()
        .filter(|t| {
            // Only for agents that are installed (their home folder exists).
            let ok = t.parent().is_some_and(Path::is_dir);
            if !ok {
                report.skipped_targets.push(t.display().to_string());
            }
            ok
        })
        .collect();

    if adopt {
        let backup = crate::config::data_dir().join("backups").join(timestamp());
        for target in &targets {
            let Ok(entries) = std::fs::read_dir(target) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let is_link = std::fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(true);
                if is_link || !path.join("SKILL.md").is_file() {
                    continue;
                }
                let name = entry.file_name();
                let central = cfg.skills_dir.join(&name);
                if central.exists() {
                    report.conflicts.push(format!("{} (a skill with this name is already in {})", path.display(), cfg.skills_dir.display()));
                    continue;
                }
                copy_dir(&path, &central)?;
                // e.g. backups/<time>/.claude/skills/<name>
                let agent = target.parent().and_then(|p| p.file_name()).unwrap_or_default();
                let kept = backup.join(agent).join(target.file_name().unwrap_or_default()).join(&name);
                std::fs::create_dir_all(kept.parent().unwrap())?;
                if std::fs::rename(&path, &kept).is_err() {
                    copy_dir(&path, &kept)?;
                    std::fs::remove_dir_all(&path)?;
                }
                report.adopted.push(format!("{} -> {}", path.display(), central.display()));
                report.backup_dir = Some(backup.display().to_string());
            }
        }
    }

    // A skill you switched off stays off until you switch it on again.
    let off = off_list(cfg)?;
    let skills: Vec<PathBuf> = std::fs::read_dir(&cfg.skills_dir)?
        .flatten()
        .filter(|e| !off.contains_key(e.file_name().to_string_lossy().as_ref()))
        .map(|e| e.path())
        .filter(|p| p.join("SKILL.md").is_file())
        .collect();
    for target in &targets {
        if let Err(e) = std::fs::create_dir_all(target) {
            report.errors.push(format!("creating {}: {e}", target.display()));
            continue;
        }
        for skill in &skills {
            let link = target.join(skill.file_name().unwrap());
            // One link that cannot be made must not stop the others.
            match std::fs::symlink_metadata(&link) {
                Err(_) => match make_link(skill, &link) {
                    Ok(kind) => {
                        report.link_kind = Some(kind);
                        report.linked.push(link.display().to_string());
                    }
                    Err(e) => report.errors.push(format!("{e:#}")),
                },
                Ok(m) if m.file_type().is_symlink() => {
                    if points_to(&link, skill) {
                        report.already_ok += 1;
                        continue;
                    }
                    let remade = remove_link(&link)
                        .with_context(|| format!("removing the old link {}", link.display()))
                        .and_then(|()| make_link(skill, &link));
                    match remade {
                        Ok(kind) => {
                            report.link_kind = Some(kind);
                            report.fixed.push(link.display().to_string());
                        }
                        Err(e) => report.errors.push(format!("{e:#}")),
                    }
                }
                Ok(_) => report.conflicts.push(format!("{} is a real folder, not a link (run with --adopt to move it into the central folder)", link.display())),
            }
        }
    }
    Ok(report)
}

/// Creates `<skills_dir>/<name>/SKILL.md` from a template.
pub fn create(cfg: &Config, name: &str, description: &str) -> Result<PathBuf> {
    let slug: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    anyhow::ensure!(!slug.is_empty(), "the skill needs a name");
    let dir = cfg.skills_dir.join(&slug);
    anyhow::ensure!(!dir.exists(), "{} already exists", dir.display());
    std::fs::create_dir_all(&dir)?;
    let desc = description.replace('\n', " ");
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {slug}\ndescription: {desc}\n---\n\n# {name}\n\nWrite what the agent should do when this skill applies.\n"),
    )?;
    Ok(dir)
}

/// One of your skills that is switched off: since when, and the links that were taken away.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Off {
    pub at: i64,
    pub links: Vec<PathBuf>,
}

fn off_file(cfg: &Config) -> PathBuf {
    cfg.library_dir.join("skills-off.json")
}

/// The switched-off skills by folder name. A file that cannot be read is an error, so that
/// nothing is linked again behind your back.
pub fn off_list(cfg: &Config) -> Result<BTreeMap<String, Off>> {
    let path = off_file(cfg);
    match std::fs::read_to_string(&path) {
        Ok(t) => serde_json::from_str(&t).with_context(|| format!("{} has a mistake in it", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Writes next to the file first, so a crash never leaves half of it.
pub fn write_whole(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))
}

/// Takes a skill's links out of the agent folders and remembers them. The skill itself is
/// never touched. Returns the links that went.
pub fn switch_off(cfg: &Config, folder: &str) -> Result<Vec<PathBuf>> {
    let source = cfg.skills_dir.join(folder);
    anyhow::ensure!(source.join("SKILL.md").is_file(), "there is no skill called {folder} in {}", cfg.skills_dir.display());
    let mut off = off_list(cfg)?;
    anyhow::ensure!(!off.contains_key(folder), "{folder} is already off");
    for t in &cfg.skill_targets {
        let at = t.join(folder);
        // A real folder is not ours to take away, and with it the skill would stay on.
        let real = std::fs::symlink_metadata(&at).is_ok_and(|m| !m.file_type().is_symlink());
        anyhow::ensure!(!real, "{} is a real folder, not a link. Bring in agents' own skills first, then switch it off", at.display());
    }
    let links: Vec<PathBuf> = cfg.skill_targets.iter().map(|t| t.join(folder)).filter(|l| points_to(l, &source)).collect();
    off.insert(folder.to_owned(), Off { at: crate::briefs::now_unix(), links: links.clone() });
    // Remembered before it is done: a stop halfway can still be put back.
    write_whole(&off_file(cfg), &serde_json::to_string_pretty(&off)?)?;
    for (i, link) in links.iter().enumerate() {
        if let Err(e) = remove_link(link) {
            for l in &links[..i] {
                let _ = make_link(&source, l);
            }
            off.remove(folder);
            write_whole(&off_file(cfg), &serde_json::to_string_pretty(&off)?)?;
            return Err(e).with_context(|| format!("removing the link {}", link.display()));
        }
    }
    Ok(links)
}

/// Puts back exactly the links that `switch_off` took away.
pub fn switch_on(cfg: &Config, folder: &str) -> Result<Vec<PathBuf>> {
    let mut off = off_list(cfg)?;
    let was = off.get(folder).with_context(|| format!("{folder} is not switched off"))?.clone();
    let source = cfg.skills_dir.join(folder);
    anyhow::ensure!(source.join("SKILL.md").is_file(), "{} is not there any more", source.display());
    for link in &was.links {
        if points_to(link, &source) {
            continue;
        }
        anyhow::ensure!(std::fs::symlink_metadata(link).is_err(), "something else is at {} now", link.display());
        if let Some(dir) = link.parent() {
            std::fs::create_dir_all(dir)?;
        }
        make_link(&source, link)?;
    }
    off.remove(folder);
    write_whole(&off_file(cfg), &serde_json::to_string_pretty(&off)?)?;
    Ok(was.links)
}

/// The skill's `name` and `description` fields, when it has them.
fn frontmatter(text: &str) -> (Option<String>, Option<String>) {
    let (mut meta, _) = crate::frontmatter::parse(text);
    let mut take = |k: &str| meta.remove(k).filter(|v| !v.is_empty());
    (take("name"), take("description"))
}

pub(crate) fn points_to(link: &Path, target: &Path) -> bool {
    match (std::fs::canonicalize(link), std::fs::canonicalize(target)) {
        (Ok(a), Ok(b)) => a == b && std::fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink()),
        _ => false,
    }
}

/// Makes `link` point at `target` and says how: "symlink" or "junction".
#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> Result<&'static str> {
    std::os::unix::fs::symlink(target, link).with_context(|| format!("linking {}", link.display()))?;
    Ok("symlink")
}

/// A symlink needs Developer Mode or an admin shell; a junction needs neither,
/// and agents read both the same way, so fall back to one.
#[cfg(windows)]
fn make_link(target: &Path, link: &Path) -> Result<&'static str> {
    let symlink = match std::os::windows::fs::symlink_dir(target, link) {
        Ok(()) => return Ok("symlink"),
        Err(e) => e,
    };
    match make_junction(target, link) {
        Ok(()) => Ok("junction"),
        Err(junction) => anyhow::bail!("linking {}: a symlink failed ({symlink}) and a junction failed ({junction:#})", link.display()),
    }
}

/// Creates a directory junction with `mklink /J`, which needs no extra rights.
#[cfg(windows)]
fn make_junction(target: &Path, link: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    // Keeps a console window from flashing when the background service runs this.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let target = junction_path(target)?;
    let link = junction_path(link)?;
    let cmd = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32").join("cmd.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("cmd.exe"));
    // `raw_arg` passes the text as written: cmd has its own quoting rules, and
    // with /S it drops the outer pair of quotes and runs the rest unchanged.
    let status = std::process::Command::new(cmd)
        .raw_arg(format!(r#"/D /V:OFF /S /C "mklink /J "{link}" "{target}"""#))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("starting cmd.exe")?;
    // The exit status, not the output: mklink's messages are translated.
    anyhow::ensure!(status.success(), "mklink /J from {link} to {target} failed ({status})");
    if !points_to(Path::new(&link), Path::new(&target)) {
        // Made, but it does not lead to the skill (a mapped network drive, for example).
        let _ = std::fs::remove_dir(&link);
        anyhow::bail!("the junction {link} does not open {target}; a junction needs a folder on a local drive");
    }
    Ok(())
}

/// The form `mklink` takes: absolute, on a drive letter, safe inside cmd quotes.
#[cfg(windows)]
fn junction_path(path: &Path) -> Result<String> {
    let abs = std::path::absolute(path).with_context(|| format!("resolving {}", path.display()))?;
    let text = abs.to_str().with_context(|| format!("{} is not valid Unicode", abs.display()))?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    anyhow::ensure!(
        !text.starts_with(r"\\") && !text.starts_with(r"UNC\"),
        "{text} is a network folder; a junction needs a folder on a local drive (put skills_dir on a local drive)"
    );
    let bytes = text.as_bytes();
    anyhow::ensure!(
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\',
        "{text} is not a folder on a drive letter"
    );
    // Inside cmd quotes only these can change the command: a quote ends the
    // string, % expands a variable, a control character can end the line.
    anyhow::ensure!(
        !text.chars().any(|c| c == '"' || c == '%' || c.is_control()),
        "{text} contains a quote, a percent sign or a control character, which a junction command cannot carry safely"
    );
    Ok(text.to_owned())
}

fn remove_link(link: &Path) -> Result<()> {
    #[cfg(windows)]
    if std::fs::remove_dir(link).is_ok() {
        return Ok(());
    }
    std::fs::remove_file(link)?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(from).follow_links(false) {
        let entry = entry?;
        let rel = entry.path().strip_prefix(from)?;
        let dest = to.join(rel);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&dest)?;
        } else if entry.file_type().is_file() {
            std::fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

fn timestamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    secs.to_string()
}

#[cfg(test)]
mod tests {
    use super::frontmatter;

    #[test]
    fn reads_frontmatter() {
        let (n, d) = frontmatter("---\nname: ship-check\ndescription: \"Checks a site\"\n---\n# x");
        assert_eq!(n.as_deref(), Some("ship-check"));
        assert_eq!(d.as_deref(), Some("Checks a site"));
        assert_eq!(frontmatter("# nothing"), (None, None));
    }

    #[test]
    fn off_takes_the_links_keeps_the_skill_and_comes_back() {
        let root = std::env::temp_dir().join(format!("arqab-skill-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut cfg = crate::config::Config::default();
        cfg.set_library(&root.join("lib"));
        cfg.skill_targets = vec![root.join("a/skills"), root.join("b/skills"), root.join("gone/x/skills")];
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        super::create(&cfg, "one", "First").unwrap();
        super::create(&cfg, "two", "Second").unwrap();
        super::sync(&cfg, false).unwrap();
        let source = cfg.skills_dir.join("one").join("SKILL.md");
        let before = std::fs::read(&source).unwrap();

        assert_eq!(super::switch_off(&cfg, "one").unwrap().len(), 2);
        assert!(!root.join("a/skills/one").exists() && !root.join("b/skills/one").exists());
        assert!(root.join("a/skills/two/SKILL.md").exists());
        assert_eq!(std::fs::read(&source).unwrap(), before);
        assert!(super::switch_off(&cfg, "one").is_err());
        // Repairing links or adding a skill does not bring it back.
        super::sync(&cfg, false).unwrap();
        assert!(!root.join("a/skills/one").exists());

        assert_eq!(super::switch_on(&cfg, "one").unwrap().len(), 2);
        assert_eq!(std::fs::read(root.join("b/skills/one/SKILL.md")).unwrap(), before);
        assert!(super::off_list(&cfg).unwrap().is_empty());
        assert!(super::switch_off(&cfg, "../lib").is_err());

        // A real folder in an agent's place is left alone, and nothing is marked off.
        std::fs::remove_dir(root.join("b/skills/two")).or_else(|_| std::fs::remove_file(root.join("b/skills/two"))).unwrap();
        std::fs::create_dir_all(root.join("b/skills/two")).unwrap();
        assert!(super::switch_off(&cfg, "two").is_err());
        assert!(root.join("a/skills/two/SKILL.md").exists() && super::off_list(&cfg).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}

/// What the rest of this file assumes about directory junctions, checked on the real toolchain.
#[cfg(all(test, windows))]
mod junction_tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// A fresh folder under the temp dir, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!("arqab-test-{}-{tag}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Makes a junction the way a user would, independent of `make_link`.
    fn mklink_j(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J {} {}", link.display(), target.display());
    }

    fn skill(dir: &Path, name: &str) -> PathBuf {
        let skill = dir.join(name);
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), format!("---\nname: {name}\ndescription: test\n---\n")).unwrap();
        skill
    }

    fn is_link(p: &Path) -> bool {
        std::fs::symlink_metadata(p).unwrap().file_type().is_symlink()
    }

    #[test]
    fn a_junction_counts_as_a_link() {
        let tmp = Scratch::new("kind");
        let target = skill(&tmp.0, "alpha");
        let link = tmp.0.join("link");
        mklink_j(&link, &target);

        let kind = std::fs::symlink_metadata(&link).unwrap().file_type();
        assert!(kind.is_symlink(), "std must report a junction as a symlink");
        assert!(!kind.is_dir());
        assert!(link.join("SKILL.md").is_file());
        assert!(points_to(&link, &target));
        assert!(!points_to(&link, &tmp.0));
        assert!(!points_to(&target, &target), "a real folder is not a link to itself");
    }

    #[test]
    fn removing_a_junction_keeps_the_target() {
        let tmp = Scratch::new("remove");
        let target = skill(&tmp.0, "alpha");
        let link = tmp.0.join("link");
        mklink_j(&link, &target);

        remove_link(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_err(), "the junction is gone");
        assert!(target.join("SKILL.md").is_file(), "the skill's files are untouched");
    }

    #[test]
    fn removing_a_folder_that_holds_a_junction_keeps_the_target() {
        let tmp = Scratch::new("tree");
        let target = skill(&tmp.0, "alpha");
        let agent = tmp.0.join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        mklink_j(&agent.join("alpha"), &target);

        std::fs::remove_dir_all(&agent).unwrap();
        assert!(target.join("SKILL.md").is_file());
    }

    #[test]
    fn copying_does_not_follow_a_junction() {
        let tmp = Scratch::new("copy");
        let target = skill(&tmp.0, "alpha");
        let from = tmp.0.join("from");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("note.txt"), "x").unwrap();
        mklink_j(&from.join("alpha"), &target);

        let to = tmp.0.join("to");
        copy_dir(&from, &to).unwrap();
        assert!(to.join("note.txt").is_file());
        assert!(!to.join("alpha").exists(), "the junction's contents were not copied");
    }

    #[test]
    fn a_dangling_junction_is_still_seen_as_a_link() {
        let tmp = Scratch::new("dangling");
        let gone = tmp.0.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        let link = tmp.0.join("link");
        mklink_j(&link, &gone);
        std::fs::remove_dir(&gone).unwrap();

        assert!(is_link(&link));
        assert!(!points_to(&link, &gone));
        remove_link(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_err());
    }

    /// A config whose skills folder and single agent folder are inside `tmp`.
    fn config(tmp: &Scratch) -> Config {
        let skills_dir = tmp.0.join("library").join("skills");
        std::fs::create_dir_all(&skills_dir).unwrap();
        let agent = tmp.0.join("home").join(".agent");
        std::fs::create_dir_all(&agent).unwrap();
        Config { skills_dir, skill_targets: vec![agent.join("skills")], ..Config::default() }
    }

    #[test]
    fn make_junction_handles_spaces_and_cmd_characters() {
        let tmp = Scratch::new("quoting");
        let target = skill(&tmp.0, "my skill & (more) ^ notes!");
        let link = tmp.0.join("agent folder").join("my skill & (more) ^ notes!");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();

        make_junction(&target, &link).unwrap();
        assert!(is_link(&link));
        assert!(points_to(&link, &target));
        assert!(link.join("SKILL.md").is_file());
    }

    #[test]
    fn make_junction_accepts_a_verbatim_path() {
        let tmp = Scratch::new("verbatim");
        let target = std::fs::canonicalize(skill(&tmp.0, "alpha")).unwrap();
        assert!(target.to_str().unwrap().starts_with(r"\\?\"));
        let link = tmp.0.join("link");

        make_junction(&target, &link).unwrap();
        assert!(points_to(&link, &target));
    }

    #[test]
    fn make_junction_refuses_unsafe_and_network_paths() {
        let tmp = Scratch::new("refuse");
        let target = skill(&tmp.0, "alpha");

        let percent = tmp.0.join("50%off");
        let e = make_junction(&target, &percent).unwrap_err();
        assert!(format!("{e:#}").contains("percent"), "{e:#}");
        assert!(std::fs::symlink_metadata(&percent).is_err());
        assert!(junction_path(Path::new("C:\\a\"b")).is_err());

        let link = tmp.0.join("link");
        for share in [r"\\server\share\skills\alpha", r"\\?\UNC\server\share\skills\alpha"] {
            let e = make_junction(Path::new(share), &link).unwrap_err();
            assert!(format!("{e:#}").contains("network folder"), "{e:#}");
        }
        assert!(std::fs::symlink_metadata(&link).is_err());
    }

    #[test]
    fn sync_links_then_finds_everything_in_place() {
        let tmp = Scratch::new("sync");
        let cfg = config(&tmp);
        let alpha = skill(&cfg.skills_dir, "alpha");
        skill(&cfg.skills_dir, "beta");
        let agent = &cfg.skill_targets[0];

        let first = sync(&cfg, false).unwrap();
        assert_eq!(first.linked.len(), 2, "{first:?}");
        assert!(first.errors.is_empty(), "{first:?}");
        assert!(matches!(first.link_kind, Some("symlink" | "junction")), "{first:?}");
        println!("link kind on this machine: {:?}", first.link_kind);
        assert!(points_to(&agent.join("alpha"), &alpha));
        assert_eq!(list(&cfg).unwrap()[0].linked_in.len(), 1);

        let second = sync(&cfg, false).unwrap();
        assert_eq!((second.already_ok, second.linked.len(), second.fixed.len()), (2, 0, 0), "{second:?}");
        assert_eq!(second.link_kind, None);
    }

    #[test]
    fn sync_repairs_a_dangling_junction_and_a_wrong_one() {
        let tmp = Scratch::new("repair");
        let cfg = config(&tmp);
        let alpha = skill(&cfg.skills_dir, "alpha");
        let beta = skill(&cfg.skills_dir, "beta");
        let agent = &cfg.skill_targets[0];
        std::fs::create_dir_all(agent).unwrap();

        // alpha's link leads to a folder that no longer exists; beta's leads to the wrong skill.
        let gone = tmp.0.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        mklink_j(&agent.join("alpha"), &gone);
        std::fs::remove_dir(&gone).unwrap();
        mklink_j(&agent.join("beta"), &alpha);

        let report = sync(&cfg, false).unwrap();
        assert_eq!(report.fixed.len(), 2, "{report:?}");
        assert!(report.errors.is_empty() && report.conflicts.is_empty(), "{report:?}");
        assert!(points_to(&agent.join("alpha"), &alpha));
        assert!(points_to(&agent.join("beta"), &beta));
        assert!(alpha.join("SKILL.md").is_file() && beta.join("SKILL.md").is_file());
    }

    #[test]
    fn sync_leaves_a_real_folder_alone() {
        let tmp = Scratch::new("conflict");
        let cfg = config(&tmp);
        skill(&cfg.skills_dir, "alpha");
        let mine = skill(&cfg.skill_targets[0], "alpha");

        let report = sync(&cfg, false).unwrap();
        assert_eq!(report.conflicts.len(), 1, "{report:?}");
        assert!(!is_link(&mine) && mine.join("SKILL.md").is_file());
    }

    #[test]
    fn one_failed_link_does_not_stop_the_others() {
        let tmp = Scratch::new("errors");
        let cfg = config(&tmp);
        let alpha = skill(&cfg.skills_dir, "alpha");
        let zeta = skill(&cfg.skills_dir, "zeta");
        // A name that cannot be put in a junction command.
        let odd = skill(&cfg.skills_dir, "50%off");
        let agent = &cfg.skill_targets[0];

        let report = sync(&cfg, false).unwrap();
        assert!(points_to(&agent.join("alpha"), &alpha), "{report:?}");
        assert!(points_to(&agent.join("zeta"), &zeta), "{report:?}");
        if report.link_kind == Some("junction") {
            // Without symlink rights only the odd name fails, and it is reported.
            assert_eq!(report.errors.len(), 1, "{report:?}");
            assert!(report.errors[0].contains("50%off"), "{report:?}");
            assert_eq!(report.linked.len(), 2, "{report:?}");
            assert!(std::fs::symlink_metadata(agent.join("50%off")).is_err());
        } else {
            assert!(points_to(&agent.join("50%off"), &odd), "{report:?}");
        }
    }
}
