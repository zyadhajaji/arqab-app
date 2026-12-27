//! Runs the real program: what it refuses, and what it keeps to itself.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const KEY: &str = "example-key-0123456789";

/// A home of its own, so nothing of yours is read.
fn home(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), format!("token = \"{KEY}\"\n")).unwrap();
    dir
}

fn arqab(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arqab")).arg("--home").arg(home).args(args).env("HOME", home).env("USERPROFILE", home).output().unwrap()
}

#[test]
fn info_keeps_the_key_to_itself() {
    let dir = home("info");
    let quiet = arqab(&dir, &["info"]);
    assert!(quiet.status.success());
    let text = String::from_utf8_lossy(&quiet.stdout).into_owned() + &String::from_utf8_lossy(&quiet.stderr);
    assert!(text.contains("--show-key") && !text.contains(KEY));
    let asked = arqab(&dir, &["info", "--show-key"]);
    assert!(String::from_utf8_lossy(&asked.stdout).contains(KEY));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_open_address_is_refused_without_the_flag() {
    let dir = home("bind");
    // 192.0.2.1 is reserved for examples: no computer has it, so this can never really listen.
    let no = arqab(&dir, &["serve", "--bind", "192.0.2.1"]);
    assert!(!no.status.success());
    assert!(String::from_utf8_lossy(&no.stderr).contains("--open-to-network"));
    assert!(!dir.join("arqab.sqlite").exists(), "it stops before it reads anything");
    // The same address in the config needs the same flag.
    std::fs::write(dir.join("config.toml"), format!("token = \"{KEY}\"\nbind = \"192.0.2.1\"\n")).unwrap();
    assert!(String::from_utf8_lossy(&arqab(&dir, &[]).stderr).contains("--open-to-network"));
    let _ = std::fs::remove_dir_all(dir);
}
