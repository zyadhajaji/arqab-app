#!/usr/bin/env bash
# Installs Arqab on macOS or Linux. Run from the arqab folder:
#   ./scripts/install.sh            install or upgrade the `arqab` command
#   ./scripts/install.sh --service  also start it automatically when you log in
#   --link-skills / --no-skills     answer the question about your agents' skill folders beforehand
set -euo pipefail
cd "$(dirname "$0")/.."

service=no; link=ask
for a in "$@"; do
  case "$a" in
    --service) service=yes ;;
    --link-skills) link=yes ;;
    --no-skills) link=no ;;
    *) echo "Unknown option: $a"; exit 2 ;;
  esac
done

need() { command -v "$1" >/dev/null 2>&1; }

if ! need git; then echo "Git is required. On macOS run: xcode-select --install"; exit 1; fi
if ! need cargo; then
  echo "Rust is not installed. Install it with (official installer from rustup.rs):"
  echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
  echo "then open a new terminal and run this script again."
  exit 1
fi

echo "Building Arqab (first build takes a few minutes)..."
cargo install --path . --locked --force
BIN="$(command -v arqab || echo "$HOME/.cargo/bin/arqab")"

# Your agents' own folders are changed only after a yes.
echo
echo "Share skills with your agents? Arqab can link every skill in its skills folder into:"
for d in .claude .codex .agents; do if [[ -d "$HOME/$d" ]]; then echo "  $HOME/$d/skills"; fi; done
echo "It adds links, and points an old link with the same name to Arqab's copy. Real folders stay as they are."
if [[ "$link" == ask && -t 0 ]]; then
  read -r -p "Link them now? [y/N] " answer || answer=""
  case "$answer" in y|Y|yes|Yes) link=yes ;; esac
fi
if [[ "$link" == yes ]]; then
  "$BIN" skills sync >/dev/null && echo "The skills are linked."
else
  echo "Nothing was linked. To do it later: arqab skills sync"
fi

if [[ "$service" == yes ]]; then
  case "$(uname)" in
    Darwin)
      PLIST="$HOME/Library/LaunchAgents/dev.arqab.plist"
      mkdir -p "$(dirname "$PLIST")" "$HOME/.arqab"
      cat > "$PLIST" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>dev.arqab</string>
  <key>ProgramArguments</key><array><string>$BIN</string><string>serve</string></array>
  <key>EnvironmentVariables</key><dict><key>PATH</key><string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>$HOME/.arqab/arqab.log</string>
</dict></plist>
PL
      launchctl bootout "gui/$(id -u)/dev.arqab" 2>/dev/null || true
      launchctl bootstrap "gui/$(id -u)" "$PLIST"
      echo "Arqab now starts when you log in (log: ~/.arqab/arqab.log)."
      ;;
    Linux)
      UNIT="$HOME/.config/systemd/user/arqab.service"
      mkdir -p "$(dirname "$UNIT")"
      cat > "$UNIT" <<UN
[Unit]
Description=Arqab
After=network-online.target

[Service]
ExecStart=$BIN serve
Restart=on-failure

[Install]
WantedBy=default.target
UN
      systemctl --user daemon-reload
      systemctl --user enable --now arqab.service
      systemctl --user restart arqab.service
      echo "Arqab now starts when you log in (logs: journalctl --user -u arqab)."
      ;;
  esac
fi

echo
"$BIN" info
echo
echo "Start it now with: arqab   (then open the link that 'arqab info --show-key' prints)"
