//! Arqab: one place for all your projects, your agent chats (Claude Code,
//! Codex, T3 Code) and your skills, with a web app you can open from your phone.

mod answers;
mod archive;
mod ask;
mod auth;
mod briefs;
mod cli;
mod config;
mod db;
mod demo;
mod folds;
mod frontmatter;
mod control;
mod engines;
mod index;
mod jarvis;
mod live;
mod memory;
mod money;
mod organize;
mod outcome;
mod plan;
mod projects;
mod ready;
mod pulse;
mod safe;
mod skills;
mod skillwatch;
mod swarm;
mod sources;
mod web;

use anyhow::Result;
use clap::{Parser, Subcommand};
use config::Config;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "arqab", version, about = "One place for your projects, agent chats and skills")]
struct Cli {
    /// Keep the config, index and backups in this folder instead of ~/.arqab
    #[arg(long, global = true, value_name = "DIR")]
    home: Option<std::path::PathBuf>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the web app (the default when no command is given)
    Serve {
        #[arg(long)]
        port: Option<u16>,
        /// The address to listen on; anything but this computer also needs --open-to-network
        #[arg(long)]
        bind: Option<String>,
        /// Let other devices on the network reach Arqab, over a connection that is not encrypted
        #[arg(long)]
        open_to_network: bool,
    },
    /// Try Arqab with an invented studio: no account, nothing of yours is read or changed
    Demo {
        #[arg(long, default_value_t = demo::PORT)]
        port: u16,
        /// An empty folder for it, instead of one in the system's temporary folder
        #[arg(long, value_name = "DIR")]
        dir: Option<std::path::PathBuf>,
    },
    /// Read all chats and projects once and print a report
    Index,
    /// Print what each chat and sub-agent changed in the last few hours is doing now
    Live,
    /// Called by Claude Code's hooks (permission, stop, pretool): forwards the hook to the web app
    #[command(hide = true)]
    Hook { kind: String },
    /// Show, add or remove the Claude Code hooks that let the web app approve, send and stop
    Hooks {
        /// show (default), install or remove
        action: Option<String>,
    },
    /// Manage the central skills folder
    Skills {
        #[command(subcommand)]
        cmd: SkillsCmd,
    },
    /// Copy chats from another computer (a USB stick, a backup) into the archive
    Import {
        /// A drive or home folder holding .claude / .codex, or one of those folders
        path: std::path::PathBuf,
        /// A short name for that computer, shown on its chats (e.g. travel-laptop)
        #[arg(long)]
        name: String,
        /// Copy only; do not re-index afterwards
        #[arg(long)]
        no_index: bool,
    },
    /// Create the config; with --library, keep skills, archive, briefs and reviews in that folder
    Init {
        /// The library folder, e.g. D:\ArqabData
        #[arg(long, value_name = "DIR")]
        library: Option<std::path::PathBuf>,
    },
    /// Print everything known about a project, for an agent to write its brief from
    Brief {
        /// The project's slug (see `arqab organize check`)
        slug: Option<String>,
        /// At most this many characters before the closing instructions
        #[arg(long, default_value_t = 60_000)]
        budget: usize,
        /// Only chats active in this window, like 30d or 2w
        #[arg(long)]
        since: Option<String>,
        /// Instead: list projects whose brief is missing or older than this many days
        #[arg(long, value_name = "DAYS")]
        stale: Option<i64>,
    },
    /// Print one week's projects and chats, for an agent to write the weekly review from
    Review {
        /// Like 2026-W49; this week when left out
        #[arg(long)]
        week: Option<String>,
        #[arg(long, default_value_t = 80_000)]
        budget: usize,
    },
    /// Your areas and each project's status (organize.toml)
    Organize {
        #[command(subcommand)]
        cmd: OrganizeCmd,
    },
    /// Print where things are and how to sign in
    Info {
        /// Also print the sign-in links that hold your key
        #[arg(long)]
        show_key: bool,
    },
    /// Make a new access token (signs out every device; passkeys stay)
    NewToken,
    /// List the passkeys that can sign in, or remove one
    Passkeys {
        #[command(subcommand)]
        cmd: Option<PasskeysCmd>,
    },
}

#[derive(Subcommand)]
enum PasskeysCmd {
    /// List the passkeys
    List,
    /// Remove a passkey by its name or the start of its id; its device is signed out
    Remove { which: String },
}

#[derive(Subcommand)]
enum OrganizeCmd {
    /// Show which projects organize.toml names, which have chats, and what is not sorted yet
    Check,
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// List the skills in the central folder
    List,
    /// Link every central skill into each agent's skills folder
    Sync {
        /// First move skills that exist only in an agent's folder into the central folder
        #[arg(long)]
        adopt: bool,
    },
    /// Create a new skill in the central folder and link it everywhere
    New { name: String, #[arg(default_value = "")] description: String },
}

fn main() -> Result<()> {
    if demo::act() {
        return Ok(());
    }
    let mut cli = Cli::parse();
    // Before the config is read: the demo must not touch it.
    if let Some(Cmd::Demo { port, dir }) = &mut cli.cmd {
        return demo::run(*port, dir.take());
    }
    if let Some(home) = &cli.home {
        // Before anything reads the config. No other thread exists yet.
        std::env::set_var("ARQAB_HOME", std::path::absolute(home)?);
    }
    let mut cfg = Config::load_or_create()?;
    match cli.cmd.unwrap_or(Cmd::Serve { port: None, bind: None, open_to_network: false }) {
        Cmd::Serve { port, bind, open_to_network } => {
            if let Some(p) = port {
                cfg.port = p;
            }
            if let Some(b) = bind {
                cfg.bind = b;
            }
            cfg.open_to_network = open_to_network;
            // Also for an address from the config, and before anything is read.
            if let Some(warning) = safe::may_listen(&cfg.bind, open_to_network)? {
                eprintln!("{warning}");
            }
            serve(cfg)
        }
        Cmd::Demo { .. } => unreachable!("handled above"),
        Cmd::Index => {
            let mut conn = db::open(&config::data_dir().join("arqab.sqlite"))?;
            let report = index::run(&cfg, &mut conn)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        Cmd::Hook { kind } => {
            control::run_hook(&cfg, &kind);
            Ok(())
        }
        Cmd::Hooks { action } => {
            let (settings, exe, home) = control::hook_place(&cfg)?;
            match action.as_deref().unwrap_or("show") {
                "show" => {
                    println!("These entries would be added to {}:\n", settings.display());
                    println!("{}", serde_json::to_string_pretty(&control::planned_hooks(&exe, &home))?);
                }
                "install" => println!("{} ({})", control::edit_settings(&settings, &exe, &home, false)?, settings.display()),
                "remove" => println!("{} ({})", control::edit_settings(&settings, &exe, &home, true)?, settings.display()),
                other => anyhow::bail!("unknown action {other:?}: use show, install or remove"),
            }
            Ok(())
        }
        Cmd::Live => {
            let now = briefs::now_unix();
            for a in live::scan(&cfg, now) {
                println!("{:<10} {:>6}s  {:<9} {:<18} {}", format!("{:?}", a.state), a.age, a.kind, a.reason, a.description.as_deref().or(a.cwd.as_deref()).unwrap_or(&a.id));
            }
            Ok(())
        }
        Cmd::Skills { cmd } => {
            match cmd {
                SkillsCmd::List => {
                    for s in skills::list(&cfg)? {
                        println!("{:<28} linked in {} agent folder(s)  {}", s.name, s.linked_in.len(), s.description);
                    }
                    println!("\nCentral folder: {}", cfg.skills_dir.display());
                }
                SkillsCmd::Sync { adopt } => println!("{}", serde_json::to_string_pretty(&skills::sync(&cfg, adopt)?)?),
                SkillsCmd::New { name, description } => {
                    let dir = skills::create(&cfg, &name, &description)?;
                    skills::sync(&cfg, false)?;
                    println!("Created {} and linked it into every agent", dir.join("SKILL.md").display());
                }
            }
            Ok(())
        }
        Cmd::Import { path, name, no_index } => {
            let report = archive::import(&cfg, &path, &name)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if !no_index {
                let mut conn = db::open(&config::data_dir().join("arqab.sqlite"))?;
                let r = index::run(&cfg, &mut conn)?;
                println!("Indexed: {} chats in {} projects ({} errors)", r.sessions, r.projects, r.errors.len());
                for e in &r.errors {
                    eprintln!("  {e}");
                }
            }
            Ok(())
        }
        Cmd::Brief { slug, budget, since, stale } => {
            let conn = db::open(&config::data_dir().join("arqab.sqlite"))?;
            cli::brief(&cfg, &conn, slug.as_deref(), budget, since.as_deref(), stale)
        }
        Cmd::Review { week, budget } => {
            let conn = db::open(&config::data_dir().join("arqab.sqlite"))?;
            cli::review(&cfg, &conn, week.as_deref(), budget)
        }
        Cmd::Organize { cmd: OrganizeCmd::Check } => {
            let conn = db::open(&config::data_dir().join("arqab.sqlite"))?;
            let c = cli::check(&cfg, &conn)?;
            cli::print_check(&cfg, &c);
            Ok(())
        }
        Cmd::Init { library } => {
            if let Some(dir) = library {
                let dir = std::path::absolute(dir)?;
                std::fs::create_dir_all(&dir)?;
                cfg.set_library(&dir);
                cfg.save()?;
            }
            println!("Config:  {}", config::config_path().display());
            println!("Library: {}", cfg.library_dir.display());
            println!("Skills:  {}", cfg.skills_dir.display());
            println!("Archive: {}", cfg.archive_dir.display());
            Ok(())
        }
        Cmd::Info { show_key } => {
            println!("Config:        {}", config::config_path().display());
            println!("Library:       {}", cfg.library_dir.display());
            println!("Index:         {}", config::data_dir().join("arqab.sqlite").display());
            println!("Skills folder: {}", cfg.skills_dir.display());
            println!("Chat archive:  {}", cfg.archive_dir.display());
            println!("Web app:       http://{}:{}", cfg.bind, cfg.port);
            for line in safe::sign_in(&cfg, show_key) {
                println!("{line}");
            }
            println!("Passkeys:      {} (`arqab passkeys` lists them)", auth::list_passkeys(&config::data_dir()).len());
            Ok(())
        }
        Cmd::NewToken => {
            cfg.token = config::new_token();
            cfg.save()?;
            auth::revoke_sessions(&config::data_dir())?;
            println!("New token saved and every device signed out. Passkeys still work.");
            println!("Restart Arqab so it uses the new token; `arqab info --show-key` shows it.");
            Ok(())
        }
        Cmd::Passkeys { cmd } => {
            let dir = config::data_dir();
            match cmd.unwrap_or(PasskeysCmd::List) {
                PasskeysCmd::List => {
                    let keys = auth::list_passkeys(&dir);
                    for p in &keys {
                        let kind = if p.alg == -7 { "ES256" } else { "RS256" };
                        let used = if p.last_used == 0 { "never used".to_owned() } else { format!("last used {} days ago", auth::now().saturating_sub(p.last_used) / 86400) };
                        println!("{:<24} {:<28} {kind}  {used}  id {}", p.name, p.rp_id, &p.id[..p.id.len().min(12)]);
                    }
                    println!("{} passkey(s) in {}", keys.len(), auth::passkeys_path(&dir).display());
                }
                PasskeysCmd::Remove { which } => {
                    let removed = auth::remove_passkey(&dir, &which)?;
                    for p in &removed {
                        println!("Removed {} ({})", p.name, p.rp_id);
                    }
                    if removed.is_empty() {
                        println!("No passkey has that name or id. `arqab passkeys` lists them.");
                    }
                }
            }
            Ok(())
        }
    }
}

#[tokio::main]
async fn serve(cfg: Config) -> Result<()> {
    let addr = format!("{}:{}", cfg.bind, cfg.port);
    let db_path = config::data_dir().join("arqab.sqlite");
    let conn = db::open(&db_path)?;
    let minutes = cfg.reindex_minutes;
    let app = Arc::new(web::App::new(cfg, conn, db_path));

    pulse::start(app.clone());
    swarm::start(app.clone());
    skillwatch::start(app.clone());

    // Index now, then keep the index fresh.
    let bg = app.clone();
    tokio::spawn(async move {
        loop {
            match web::run_index(bg.clone()).await {
                Ok(Some(r)) => eprintln!(
                    "indexed: {} projects, {} chats ({} files read, {} unchanged) in {} ms{}",
                    r.projects, r.sessions, r.read, r.skipped, r.millis,
                    if r.errors.is_empty() { String::new() } else { format!(", {} errors: {:?}", r.errors.len(), r.errors) }
                ),
                Ok(None) => {}
                Err(e) => eprintln!("index failed: {e:#}"),
            }
            if minutes == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(minutes * 60)).await;
        }
    });

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    eprintln!("Arqab is running at http://{addr}  (`arqab info --show-key` prints the sign-in link)");
    axum::serve(listener, web::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
