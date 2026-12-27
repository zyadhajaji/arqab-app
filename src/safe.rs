//! What other devices and other eyes may get: who can reach the web app, and when the key is shown.

use crate::config::Config;
use anyhow::{bail, Result};

/// Whether only this computer can reach an app that listens on `bind`. In doubt: no.
pub fn only_here(bind: &str) -> bool {
    let bare = bind.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost") || bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Stops an open address unless it was asked for in so many words. Some: the warning to print.
pub fn may_listen(bind: &str, open_to_network: bool) -> Result<Option<String>> {
    if only_here(bind) {
        return Ok(open_to_network.then(|| "NOTE: while this runs, anyone who has your key can add a device, also through your tunnel. Start Arqab without --open-to-network when you are done.".into()));
    }
    if !open_to_network {
        bail!(
            "Not started. Listening on {bind} lets other devices reach Arqab, and with it your chats and your agents.\n\
             To reach it from your phone, use Tailscale instead (docs/deploy.md).\n\
             If you do want this, add --open-to-network. To go back, use --bind 127.0.0.1."
        );
    }
    Ok(Some(format!(
        "WARNING: Arqab listens on {bind}. Every device that can reach this address sees the sign-in page.\n\
         The connection is not encrypted: others on the network may read what you see and take over your session.\n\
         Anyone who has your key can add a device."
    )))
}

/// How to sign in, as `arqab info` prints it. The key is in it only when it was asked for.
pub fn sign_in(cfg: &Config, show_key: bool) -> Vec<String> {
    let mut out = Vec::new();
    if show_key {
        out.push(format!("On this PC:    http://localhost:{}/login?token={}", cfg.port, cfg.token));
        out.push("               (this link holds your key: keep it private)".into());
    } else {
        out.push(format!("On this PC:    http://localhost:{}/login", cfg.port));
        out.push("               (`arqab info --show-key` prints the link with your key; do that when nobody is watching)".into());
    }
    match &cfg.public_origin {
        Some(o) if show_key => {
            out.push(format!("New device:    {}/login#token={}", o.trim_end_matches('/'), cfg.token));
            out.push("               (open it there while Arqab runs with --open-to-network, and create a passkey)".into());
        }
        Some(o) => out.push(format!("From outside:  {}/login", o.trim_end_matches('/'))),
        None => out.push("From outside:  set public_origin in the config first (see docs/deploy.md)".into()),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_address_needs_its_own_yes() {
        for here in ["127.0.0.1", "127.0.0.2", "localhost", "LOCALHOST", "::1", "[::1]"] {
            assert!(may_listen(here, false).unwrap().is_none(), "{here}");
            assert!(may_listen(here, true).unwrap().unwrap().contains("add a device"), "{here}");
        }
        for open in ["0.0.0.0", "::", "[::]", "192.168.1.20", "my-pc", "localhost.example.com", ""] {
            assert!(may_listen(open, false).unwrap_err().to_string().contains("--open-to-network"), "{open}");
            assert!(may_listen(open, true).unwrap().unwrap().contains("WARNING"), "{open}");
        }
    }

    #[test]
    fn the_key_is_shown_only_when_asked() {
        let mut cfg = Config { token: "example-key".into(), ..Default::default() };
        for origin in [None, Some("https://arqab.example.com/".to_owned())] {
            cfg.public_origin = origin;
            assert!(!sign_in(&cfg, false).join("\n").contains("example-key"));
            assert!(sign_in(&cfg, true).join("\n").contains("/login?token=example-key"));
        }
        assert!(sign_in(&cfg, true).join("\n").contains("https://arqab.example.com/login#token=example-key"));
    }
}
