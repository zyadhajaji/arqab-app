# Guide

For when Arqab runs. To install it, see the [README](../README.md).

## Chats from another computer

```bash
arqab import E:\ --name travel-laptop     # a USB stick, a backup, or a synced folder
```

Point it at a drive or home folder that holds `.claude` or `.codex` (or at one of those folders). It copies only the chat files into `<archive_dir>/<name>/` and indexes them next to this computer's chats, each marked with the name you gave. Settings, caches and login files (`.credentials.json`, `auth.json`) are never copied.

Run it again any time: only new or changed files are copied. A file counts as changed when its size differs or the source is newer; on a FAT32 stick, expect one full re-copy after a daylight-saving change, which is harmless. Add `--no-index` to copy without indexing.

Folders from the other computer are shown as projects but never looked up on this computer's disk, so they have no git state. A chat that exists both live and in the archive is listed twice, once with the computer's name. To stop showing a computer's chats, delete its folder in the archive.

## Agents and swarms

The Agents screen shows any chat that Claude Code writes on this computer, with its sub-agents, whoever started it. Arqab reads the log files, so there is nothing to set up. To also answer permission prompts, send a message or stop a chat from the app, install the hooks once with `arqab hooks install`; it adds them to your Claude Code settings.

A **mission** is an agent Arqab starts itself with your own `claude` program. It runs on the account Claude Code is signed in to, and uses up its limits like any other chat. API keys in your environment are not passed on.

- A **scout** only reads files and searches the web.
- A **builder** may edit files, in its own git worktree on its own branch under `<library>/worktrees`. It leaves its changes there uncommitted for you to look at. It runs no project code unless you tick "Let it run the project's tests" for that launch: tests are code, and code can do anything on this computer that you can.
- The **godfather** stops a mission that says nothing for too long or runs past its time, and tries it once more. You set the limits on the screen. It never touches chats you started yourself.

Two Arqabs on the same library don't both run missions: the first one holds `swarm/running.lock`.

## Areas, status, briefs and the weekly review

Your decisions live in plain files in the library folder (`library_dir`, `~/Arqab` by default), never in the index:

- `organize.toml`: your areas (two levels, e.g. *Products › Bakery line*), each project's area, status (`now`, `next`, `parked`, `done`) and folders, and the chats you moved by hand. The app writes it when you use **Move**; you can also edit it yourself, and the app picks the change up without a restart. A file that cannot be read is never overwritten.
- `briefs/<slug>.md`: one page per project (what it is, where it stands, how it makes money, next actions). A step under "Next 3 actions" that starts with `Agent: ` is one an agent can do: **Start an agent** offers those.
- `reviews/<2026-W49>.md`: one page per week.
- `brain/*.md`: what you told the brain. Forgotten notes go to `brain/.trash`.
- `money.toml`: goal, streams, deals, moves, money received and open questions. The app rewrites it when you save, without comments, and keeps the previous version as `.bak`.
- `swarm/`, `worktrees/`: missions and the folders builders work in.

**One project, many folders.** Folders with the same git remote, folders listed under one project in `organize.toml`, and the same folder under another user name (`C:\Users\robin\x` on the old computer, `C:\Users\Robin\x` here) are one project. A drive root or a home folder is never a project. A chat that ran in the wrong folder (or in a scratch workspace) can be put in the right project from its page; the move is kept in `organize.toml` under `[chats]`.

To write or refresh a brief or a review, hand an agent what Arqab knows:

```bash
arqab brief crumbledesk               # everything about one project, then where to write its brief
arqab brief crumbledesk --since 30d --budget 40000
arqab brief --stale 14                # briefs missing or older than 14 days
arqab review                          # this week's projects and chats, for the weekly review
arqab review --week 2026-W48
arqab organize check                  # which projects have chats, folders nothing has seen, what is not sorted yet
```

The project page's **Refresh brief** button copies a ready prompt; on a phone, **Copy full context** copies the same text the command prints.

## Skills

```bash
arqab skills sync --adopt   # first time: move skills that live inside an agent's folder into ~/Arqab/skills
arqab skills sync           # link every skill into every agent
arqab skills new "release checklist" "Steps to run before shipping"
arqab skills list
```

`--adopt` copies each agent-only skill into the central folder, backs up the original to `~/.arqab/backups/`, and replaces it with a link. Skills that are already plugins (installed with `/plugin`) are left where their plugin keeps them.

The Skills page (open it from Agents) does the same, so you can add a skill from your phone. It also shows how often each skill was used, gives it stars, and lets you switch it off and on again. Keep `~/Arqab/skills` in its own git repo to back up your skills and get their history.

Linked agent folders (change them in the config): `~/.claude/skills`, `~/.codex/skills`, `~/.agents/skills`. A folder is only used if that agent is installed. On Windows no setup is needed: Arqab makes a symlink when Windows allows it (Developer Mode or an admin shell) and a junction otherwise, and agents read both the same way. A junction needs the skills folder on a local drive, not a network share.

## Settings

`~/.arqab/config.toml` is created on first run:

| Setting | Default | What it does |
|---|---|---|
| `bind`, `port` | `127.0.0.1`, `7777` | Where the web app listens |
| `token` | random | Access key. `arqab new-token` replaces it and signs out every device. |
| `project_roots` | `~/Desktop`, `~/Projects`, `~/Developer`, `~/code`, `~/dev`, `~/src`, `~/GitHub` | Folders searched for git repos |
| `scan_depth` | `3` | How many folders deep to look |
| `skills_dir` | `~/Arqab/skills` | The central skills folder |
| `skill_targets` | see above | Agent folders that get links |
| `claude_dir`, `codex_dir`, `t3_home` | `~/.claude`, `~/.codex`, `~/.t3` | Where each agent keeps its chats |
| `library_dir` | `~/Arqab` | `organize.toml`, `briefs/`, `reviews/` (and by default the skills and the archive). `arqab init --library D:\ArqabData` moves all of them |
| `archive_dir` | `~/Arqab/archive` | Chats copied from other computers, one folder per computer |
| `index_subagents` | `true` | Read sub-agent runs and show them under their chat |
| `now_limit` | `3` | How many projects may be in Now before the board points it out |
| `loose_patterns` | `*/scratch-workspaces/*`, `*/local-agent-mode-sessions/*` | Chat folders that never count as a project (`*` matches anything) |
| `t3_url` | `http://localhost:3773` | Where the **Open T3 Code** button goes |
| `reindex_minutes` | `5` | How often to look for new chats (0 = only on Refresh) |
| `ui_dir` | none | Serve the web app from a folder instead of the built-in copy, to edit the design without rebuilding |

## Upgrading

```bash
./scripts/update.sh
```

On Windows:

```powershell
.\scripts\update.ps1
```

It pulls the latest code, rebuilds and restarts the service. Your settings, skills and chats are never touched. The index (`~/.arqab/arqab.sqlite`) upgrades itself, and since it's only a cache, deleting it is always safe: Arqab rebuilds it.
