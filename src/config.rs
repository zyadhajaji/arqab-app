//! Settings live in `~/.arqab/config.toml`. Every field has a default, so an
//! older config keeps working after an upgrade adds new fields.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Address the web app listens on. Keep 127.0.0.1 and reach it from your
    /// phone through Tailscale (see README). Any other address also needs `--open-to-network`.
    pub bind: String,
    pub port: u16,
    /// The recovery key: creates passkeys, and signs in from this computer. Generated on first run.
    pub token: String,
    /// The address you open Arqab at from outside, e.g. `https://arqab.example.com`.
    /// Passkeys are tied to it. `http://localhost:<port>` always works on this computer.
    pub public_origin: Option<String>,
    /// Folders scanned for git repositories.
    pub project_roots: Vec<PathBuf>,
    /// How deep to look inside each root for repositories.
    pub scan_depth: usize,
    /// Your library: `organize.toml`, `briefs/`, `reviews/`, and by default the
    /// skills and the archive. Everything you or an agent wrote lives here as plain files.
    pub library_dir: PathBuf,
    /// The one folder that holds every skill.
    pub skills_dir: PathBuf,
    /// Agent skill folders that get a link to each central skill.
    pub skill_targets: Vec<PathBuf>,
    /// Where each agent keeps its chats.
    pub claude_dir: PathBuf,
    pub codex_dir: PathBuf,
    pub t3_home: PathBuf,
    /// Chats copied from other computers, one folder per computer
    /// (`<archive_dir>/<name>/claude/projects`, `<archive_dir>/<name>/codex/sessions`).
    /// `arqab import` fills it; you can also drop copies in by hand.
    pub archive_dir: PathBuf,
    /// Where the Claude desktop app keeps its data. Empty means the usual places.
    pub desktop_dirs: Vec<PathBuf>,
    /// Read sub-agent logs and show them under their parent chat.
    pub index_subagents: bool,
    /// How many projects may be "now" before the app points it out.
    pub now_limit: usize,
    /// Chat folders that are never a project (throw-away workspaces the desktop
    /// app makes). `*` matches anything; case is ignored. Their chats stay listed, without a project.
    pub loose_patterns: Vec<String>,
    /// Where the T3 Code web app runs, for "open in T3" links.
    pub t3_url: String,
    /// Minutes between automatic re-indexes. 0 turns it off.
    pub reindex_minutes: u64,
    /// Serve the UI from this folder instead of the built-in copy (for tweaking the design without rebuilding).
    pub ui_dir: Option<PathBuf>,
    /// Other devices may come in and add a passkey. Only the flag sets it, never this file.
    #[serde(skip)]
    pub open_to_network: bool,
}

impl Default for Config {
    fn default() -> Self {
        let home = home();
        let roots = ["Desktop", "Projects", "Developer", "code", "dev", "src", "GitHub"]
            .iter()
            .map(|d| home.join(d))
            .collect();
        Config {
            bind: "127.0.0.1".into(),
            port: 7777,
            token: String::new(),
            public_origin: None,
            project_roots: roots,
            scan_depth: 3,
            library_dir: home.join("Arqab"),
            skills_dir: home.join("Arqab").join("skills"),
            skill_targets: vec![
                home.join(".claude").join("skills"),
                home.join(".codex").join("skills"),
                home.join(".agents").join("skills"),
            ],
            claude_dir: home.join(".claude"),
            codex_dir: home.join(".codex"),
            t3_home: std::env::var_os("T3CODE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".t3")),
            archive_dir: home.join("Arqab").join("archive"),
            desktop_dirs: vec![],
            index_subagents: true,
            now_limit: 3,
            loose_patterns: vec!["*/scratch-workspaces/*".into(), "*/local-agent-mode-sessions/*".into()],
            t3_url: "http://localhost:3773".into(),
            reindex_minutes: 5,
            ui_dir: None,
            open_to_network: false,
        }
    }
}

pub fn home() -> PathBuf {
    crate::demo::home().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."))
}

/// `~/.arqab`, or `$ARQAB_HOME` when set.
pub fn data_dir() -> PathBuf {
    std::env::var_os("ARQAB_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".arqab"))
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

impl Config {
    /// Loads the config, writing a fresh one (with a new token) if none exists.
    pub fn load_or_create() -> Result<Config> {
        let path = config_path();
        let mut cfg: Config = if path.exists() {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?
        } else {
            Config::default()
        };
        if cfg.token.is_empty() {
            cfg.token = new_token();
            cfg.save()?;
        } else if !path.exists() {
            cfg.save()?;
        }
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path();
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, toml::to_string_pretty(self)?)?;
        restrict(&path);
        Ok(())
    }
}

impl Config {
    /// Moves the library, and with it the skills and the archive, to `dir`.
    pub fn set_library(&mut self, dir: &Path) {
        self.library_dir = dir.to_path_buf();
        self.skills_dir = dir.join("skills");
        self.archive_dir = dir.join("archive");
    }
}

pub fn new_token() -> String {
    use rand::Rng;
    let bytes: [u8; 24] = rand::rng().random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The config holds the access token, so only the owner may read it.
fn restrict(_path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(_path, std::fs::Permissions::from_mode(0o600));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_config_still_loads() {
        let cfg: Config = toml::from_str("port = 8123\ntoken = \"abc\"\n").unwrap();
        assert_eq!((cfg.port, cfg.token.as_str()), (8123, "abc"));
        assert!(cfg.index_subagents);
        assert_eq!(cfg.now_limit, 3);
        assert_eq!(cfg.loose_patterns.len(), 2);
        assert!(cfg.desktop_dirs.is_empty());
        assert!(cfg.library_dir.ends_with("Arqab"));
    }

    #[test]
    fn the_library_holds_skills_and_archive() {
        let mut cfg = Config::default();
        cfg.set_library(Path::new("/data/Arqab"));
        let back: Config = toml::from_str(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back.library_dir, Path::new("/data/Arqab"));
        assert_eq!(back.skills_dir, Path::new("/data/Arqab/skills"));
        assert_eq!(back.archive_dir, Path::new("/data/Arqab/archive"));
    }
}
