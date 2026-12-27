#!/usr/bin/env bash
# Pulls the latest Arqab, rebuilds it and restarts the background service if you use one.
# Your settings (~/.arqab/config.toml) and skills (~/Arqab/skills) are never touched.
set -euo pipefail
cd "$(dirname "$0")/.."
git pull --ff-only
cargo install --path . --locked --force
case "$(uname)" in
  Darwin) launchctl kickstart -k "gui/$(id -u)/dev.arqab" 2>/dev/null && echo "Restarted the Arqab service." || true ;;
  Linux) systemctl --user is-enabled arqab.service >/dev/null 2>&1 && systemctl --user restart arqab.service && echo "Restarted the Arqab service." || true ;;
esac
arqab --version
