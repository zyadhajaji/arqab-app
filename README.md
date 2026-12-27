# Arqab

**Everything you work on, in one living brain.** Ask it a question and it answers from your own work. Say yes, and your agents start.

[![Arqab's home screen: the next step on top, the brain under it](docs/media/app/home-desktop.webp)](https://zyadhajaji.github.io/arqab-app/)

**[Open the page](https://zyadhajaji.github.io/arqab-app/)**: try a small demo in your browser. The film is there too.

Arqab reads the chats you had with Claude Code, Codex and T3 Code on this computer, your notes and your projects. It is one program that runs on your computer, and you open it in your browser.

- **Home**: your next step, and what needs you.
- **Agents**: every agent at work, live. Start new ones; nothing starts before you agree.
- **Brain**: your projects and decisions. Every answer shows where it comes from.
- **Money**: your goal and your deals, from a plain file you can read. Unknown numbers are called unknown.
- **Library**: search every chat. Your skills open from Agents.

## Try it with the demo studio

You need [Git](https://git-scm.com/downloads) and a recent stable [Rust](https://rustup.rs).

```bash
git clone https://github.com/zyadhajaji/arqab-app arqab
cd arqab
cargo run --release -- demo
```

The first build takes a few minutes. Then open the address it prints. The studio, its people and its numbers are invented. The demo needs no account, does not read your own chats or settings, and removes its files when you press Ctrl+C.

## Install it for yourself

Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

macOS or Linux:

```bash
./scripts/install.sh
```

Then type `arqab` to start it, and `arqab info --show-key` in a second terminal. Open the "On this PC" link it prints. That link holds your key, so keep it to yourself. Without `--show-key` the key stays hidden.

Add `-Service` (Windows) or `--service` (macOS, Linux) to start Arqab when you log in. On Windows, `-DataDir D:\ArqabData` keeps everything on another drive, and `-WhatIf` shows what would happen first.

**The installer asks before it links skills.** Say yes and it links the skills from `~/Arqab/skills` into the skill folders of your agents: `~/.claude/skills`, `~/.codex/skills` and `~/.agents/skills`. It adds links and leaves real folders alone. Say no, or run it where it cannot ask, and nothing there changes. `arqab skills sync` does it later.

## What it needs

- Windows, macOS or Linux, and a browser.
- Rust to build it. On Windows also the C++ build tools that Rust's installer offers, or `gcc` with the GNU version of Rust.
- For answers in full sentences and for agents: [Claude Code](https://claude.com/claude-code), signed in. Codex also works for answers. They use your own subscription and its limits. Arqab asks for no keys.

## Honest limits

- It is made for one person on one computer. There are no teams and no accounts.
- It is young. So far it was only used on Windows. macOS and Linux were not tried by hand yet.
- There is no finished program to download. You build it.
- Your files stay on your computer, but the AI does not run there. When you ask, your question and the parts of your work that match it go to the AI service you use. When an agent works, so does what it reads.
- It hides keys and passwords it recognises in old chats. It cannot recognise all of them.
- An agent that you allow to run a project's tests can do anything on your computer that you can.
- Do not put it on the open internet. It listens only on your own computer. Any other address is refused unless you add `--open-to-network`, and then it warns you. Read [SECURITY.md](SECURITY.md) first if you want it on your phone.

## More

- [docs/GUIDE.md](docs/GUIDE.md): areas, briefs, skills, settings, chats from another computer, upgrading
- [docs/deploy.md](docs/deploy.md): reach it from your phone, safely
- [docs/API-V2.md](docs/API-V2.md): the API
- [DESIGN.md](DESIGN.md): how the screens are designed
- [CHANGELOG.md](CHANGELOG.md): what changed
- Settings are in `~/.arqab/config.toml`, made on the first start. Your notes, plans and areas are plain files in `~/Arqab`.
- Tests: `cargo test` and `node --test "tests/ui/*.test.mjs"` (Node 22 or newer)

## Licence

[MIT](LICENSE). Parts made by others keep their own licences: [THIRD-PARTY.md](THIRD-PARTY.md).

Arqab is not made by or linked to Anthropic, OpenAI or T3.
