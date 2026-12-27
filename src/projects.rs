//! Finds git repositories under the configured roots and reads their state.

use crate::config::Config;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct GitInfo {
    pub branch: Option<String>,
    pub dirty: i64,
    pub last_commit: Option<String>,
    pub last_commit_at: Option<i64>,
    pub remote: Option<String>,
}

const SKIP: &[&str] = &["node_modules", "target", "dist", "build", "vendor", "Library", "__pycache__", ".venv", "venv"];

pub fn find_repos(cfg: &Config) -> Vec<PathBuf> {
    let mut repos = Vec::new();
    for root in &cfg.project_roots {
        if !root.is_dir() {
            continue;
        }
        let mut it = walkdir::WalkDir::new(root).max_depth(cfg.scan_depth).follow_links(false).into_iter();
        while let Some(Ok(entry)) = it.next() {
            if !entry.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if entry.depth() > 0 && (name.starts_with('.') || SKIP.contains(&name.as_ref())) {
                it.skip_current_dir();
                continue;
            }
            if entry.path().join(".git").exists() {
                repos.push(entry.path().to_path_buf());
                it.skip_current_dir(); // a repo's subfolders are part of it
            }
        }
    }
    repos.sort();
    repos.dedup();
    repos
}

/// Reads git state for many repos at once, all in parallel (starting git is the slow
/// part on Windows, so waiting on them together is what keeps an index fast).
/// A folder that is not a git repository is not asked at all.
pub fn git_info_many(paths: &[PathBuf]) -> Vec<GitInfo> {
    let chunk = paths.len().div_ceil(32).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = paths
            .chunks(chunk)
            .map(|c| s.spawn(move || c.iter().map(|p| if p.join(".git").exists() { git_info(p) } else { GitInfo::default() }).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

pub fn git_info(path: &Path) -> GitInfo {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").arg("-C").arg(path).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    // Two git runs, side by side: status (with the branch) and the last commit.
    let (status, log) = std::thread::scope(|s| {
        let status = s.spawn(|| git(&["status", "--porcelain=v2", "--branch", "--untracked-files=normal"]));
        let log = git(&["log", "-1", "--format=%ct%x09%s"]);
        (status.join().ok().flatten(), log)
    });
    let mut info = GitInfo {
        remote: origin_url(path).or_else(|| git(&["remote", "get-url", "origin"])).map(|r| clean_remote(&r)),
        ..Default::default()
    };
    if let Some(status) = status {
        for line in status.lines() {
            match line.strip_prefix("# branch.head ") {
                Some("(detached)") => info.branch = Some("HEAD".into()),
                Some(b) => info.branch = Some(b.to_owned()),
                None if !line.starts_with('#') && !line.is_empty() => info.dirty += 1,
                None => {}
            }
        }
    }
    if let Some(log) = log {
        let mut parts = log.splitn(2, '\t');
        info.last_commit_at = parts.next().and_then(|t| t.parse().ok());
        info.last_commit = parts.next().map(str::to_owned);
    }
    info
}

/// The `origin` url from `.git/config`, read directly. None for a worktree (where
/// `.git` is a file) or when there is no origin; the caller then asks git.
fn origin_url(repo: &Path) -> Option<String> {
    let text = std::fs::read_to_string(repo.join(".git").join("config")).ok()?;
    let mut in_origin = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line.replace(' ', "") == "[remote\"origin\"]";
        } else if in_origin {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "url" {
                    return Some(v.trim().to_owned());
                }
            }
        }
    }
    None
}

/// Turns `git@github.com:me/app.git` or a URL with a token into a plain https link.
pub fn clean_remote(remote: &str) -> String {
    let r = remote.trim().trim_end_matches(".git");
    let r = if let Some(rest) = r.strip_prefix("git@") {
        format!("https://{}", rest.replacen(':', "/", 1))
    } else {
        r.to_owned()
    };
    // Drop credentials such as https://user:token@github.com/...
    match (r.find("://"), r.find('@')) {
        (Some(scheme), Some(at)) if at > scheme => format!("{}{}", &r[..scheme + 3], &r[at + 1..]),
        _ => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes() {
        assert_eq!(clean_remote("git@github.com:me/app.git"), "https://github.com/me/app");
        assert_eq!(clean_remote("https://me:ghp_x@github.com/me/app.git"), "https://github.com/me/app");
        assert_eq!(clean_remote("https://github.com/me/app"), "https://github.com/me/app");
    }

    #[test]
    fn origin_is_read_from_the_config_file() {
        let dir = std::env::temp_dir().join(format!("arqab-origin-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(
            dir.join(".git").join("config"),
            "[core]
	bare = false
[remote \"upstream\"]
	url = https://x/up
[remote \"origin\"]
	url = git@github.com:me/app.git
",
        )
        .unwrap();
        assert_eq!(origin_url(&dir).as_deref(), Some("git@github.com:me/app.git"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_real_repo_reads_the_same_as_before() {
        // This repository itself: branch, last commit and dirty count all come back.
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if !here.join(".git").exists() {
            return;
        }
        let info = git_info(here);
        assert!(info.branch.is_some());
        assert!(info.last_commit_at.is_some() && info.last_commit.is_some());
    }
}
