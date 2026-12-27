# Arqab v2: shared contract

Everything is under `/api`, behind sign-in. Times are Unix seconds. Unknown values are `null`, never 0 or invented.
Errors: non-200 with `{ "error": "plain sentence" }`.

## Pulse (src/pulse.rs) — live agents
`GET /pulse` → `{ now, agents: [Agent], totals: { running` (jobs at work, each once with its helpers; whoever waits for the owner is not in it)`, helpers` (helpers at work inside them)`, needs_you, stuck, slow, tokens_per_min }, needs_you: [Need], replies: [Need], answers: [Answer], events: [Event] }` (events newest first, max 80)
`GET /pulse/stream` → Server-Sent Events. Event name `pulse`, data = the same JSON. Sent on connect, then whenever it changes (at most 1/s), with a comment heartbeat every 15 s.

Agent: every field of `live::Agent` (`id, parent, kind: chat|subagent, agent_type, description, cwd, state: working|waiting|your_turn|done|stuck|idle, reason, age, updated, messages_tail`) plus
`title, title_from` ("prompt" when nobody named it and the title was made from what it was asked, else null)`, project` (slug|null)`, model, started, ended` (null while going)`, last_tool, last_target` (short: file name, command or pattern)`, last_text` (max 240 chars; it ends with … when the whole text ends with a question that one line does not show)`, tools` (count)`, tokens_out, context_tokens, speed` (output tokens/min over the last 5 min)`, slow` (bool)`, slow_reason, mission` (id|null)`, children` (count)`, blades: [30 ints]` (log lines per minute, oldest first).

Event: `{ at, agent, project, title, kind: started|tool|text|needs_you|finished|stuck|stopped, text, doing }`
Doing (on every Agent and Event): `{ verb, text, object` (or null)`, kind: read|write|run|test|browse|look|search|think|wait|message, since` (Unix seconds or null; count from it yourself)`, image?` (a URL, left out when there is none)` }`. `text` is the whole plain sentence, such as "Reading money.rs", "Waiting for your yes to delete 3 files", "Thinking after running the tests". Made by rules from the tool, its description and known commands; an unknown command is "Running a command". On an agent `image` is the last picture it took or read, on an event the picture of that call.
`GET /pulse/image?agent=<id>&at=<seconds>` → that picture. Use the URL from `image`. It is read out of the agent's own log, where Claude Code keeps it; no other file is ever opened. PNG, JPEG, GIF or WebP by their bytes, else 404. The last 12 per agent.
Need: `{ id, kind: approval|question|reply|check|stuck, title, project, reason` (plain words; a question whole, at most 2,000 characters, several as one numbered text)`, choices: [string]` (the answers a question offers, else empty)`, can` (what the owner can do, one short line)`, mission` (true: `id` is a mission's, else an agent's)`, since }`, most urgent first. `totals.needs_you` counts `needs_you` and `replies` together; Jarvis says that number. `replies` (kind `reply`): agents that finished with a question at the end of what they wrote (`src/ask.rs`, the rules of `ui/lib/question.js`): agents Arqab started, for a day or until a mission with `[answers <id>]` in its goal exists, and your own chats for 2 h. They stand apart because the owner can say one needs no answer: it is then gone from `replies` and from the count, in every browser. In `needs_you`: permission prompts, questions younger than 2 h, missions whose check failed, missions that failed or were stopped by the godfather in the last 24 h, and the owner's own chats that broke off within the last hour. Not in it: chats waiting for a next message, helpers, missions the owner stopped, old silent chats.

## Answers (src/answers.rs) — file: `<library>/answers.json`
Answer: `{ id, since` (both as in the Need)`, answer` (null: it needs no answer)`, title, question, mission, next` (the mission that goes on with the answer, or null)`, at }`. `/pulse` carries those of the last day, newest first. An answer to a chat in the owner's terminal is only kept: Arqab can't type there, so the question stays open until that chat goes on.
`POST /needs/answer` `{ id, since, title?, question?, mission?, answer?, next? }` → the Answer. It replaces an earlier one to the same question. With `send: true` the answer also goes to the chat itself, if that chat waits for one right now (`waiting` in `GET /control`); the Answer then says `arrived: true`. Without it nothing arrived and the answer is only kept. With `carry: true` an agent goes on from a copy of the chat (`next`); `mode: "builder"` lets it change files as any builder does, in its own worktree, and is refused (409) while the chat works or when its folder is no project under git; `anyway: true` starts it although the chat works (only looking), `again: true` although another agent already goes on from there.
`GET /swarm/carry?id=CHAT` → `{ can, busy, folder, change, why_not, already, grown }` or `{ can: false, why, grown }`. `grown` is every agent that went on from this chat, for good: `{ chat, mission, words, question, changes, at, state, outcome, secs, tokens, undone }` (kept in `grown.json`). `POST /swarm/carry` `{ id, text, title?, project?, mode?, anyway?, again? }` → `{ missions: [Mission] }`.
A change to Money, `/plan/check`, `/needs/answer` and `/needs/undo` may carry `x-arqab-change: ID` (8 to 80 characters, new for each press) and an Undo also `x-arqab-undoes: ID`. The same press is never done twice, and a press whose Undo came first is not done at all; both answer with the state as it is.
A chat waits only while the owner has turned on "Ask me here" (`/control/away`) and its last words were a question, for 580 seconds at most.
After a deal is won, `moves` gets "Send X the agreement", then the first invoice, then the payment, one after the other. Such a move has `collect`: `agreement`, `invoice` or `payment`.
`POST /needs/undo` `{ id, since }` → the question is open again. The mission in `next` is stopped first; 409 when it has finished already or the chat has the answer, 404 when there is nothing to undo.

## Swarm (src/swarm.rs) — agents Arqab starts
`GET /swarm` → `{ available, message` (why not, or null)`, claude` (the program's path or null)`, limits: { max_parallel, idle_minutes, max_minutes, auto_kill, retry_killed, swarm_tokens, quota_pause_minutes }, missions: [Mission], roles: [Role], score, paused: { until, why }|null, held` (null, or why waiting missions do not start: the PC is short of memory)`, swarms: [{ id, title, tokens_used }], overlaps: [{ project, file, missions: [id] }] }` (overlaps: a file that builders changed in separate worktrees)
Mission: `{ id, title, goal, role, project, mode: scout|builder, model, state: queued|running|done|failed|killed, reason, created, started, ended, session` ("claude:<uuid>")`, cwd, branch, turns, cost_usd, tokens_out, result` (markdown|null)`, last_line, idle` (secs)`, attempt, swarm` (group id|null)`, swarm_title }` — `idle` is null unless it is running; `cost_usd` misses killed attempts
Also on Mission: `after: [id], done_when, effort, checking: checks|tests|review|null, check: Check|null, review: { pass, reasons: [], model }|null, escalated, accepted, needs_you` (its check failed and you have not accepted it)`, tokens_in` (new text read)`, tokens_cached` (read again from the cache, a tenth of the price)`, tokens_used` (in + out over all attempts and reviews)
Check: `{ verdict: passed|failed|unverified, why` (one sentence)`, flags: [], runs: [{ command, ok: bool|null, tail }], quotes: { ok, bad: [], skipped }, files: [] }`. A mission is only over for others once `checking` is null. `passed` needs evidence: a scout's quotes that are all in the files, or a builder's tests that pass without the tests, asserts or build config having been touched. Claims from the web are never checked
Role: `{ id, name, what, mode, model, prompt }` (templates; revenue ones first)
score: `{ done, failed, killed, median_secs, cost_usd }`
`POST /swarm/launch` `{ title, goal, role?, project?, mode?, model?, swarm?, run_tests? }` or `{ swarm_title, tasks: [the same + after?: [places in this list, from 0]] }` (max 12) → `{ missions: [Mission] }`
`POST /swarm/kill` `{ id }` · `POST /swarm/kill-slow` → `{ killed: [id] }` · `POST /swarm/retry` `{ id }` → `{ missions: [Mission] }` (same id, next `attempt`) · `POST /swarm/clear` → `{ cleared, kept_worktrees }` (finished missions go to `swarm/.trash`; changed worktrees stay) · `POST /swarm/limits` `{ any limit }` → `{ limits }` (max_parallel 1–24, 5 unless changed, idle_minutes 1–60, max_minutes 1–240, swarm_tokens 0 = no limit or from 1000, quota_pause_minutes 1–1440)
`done_when?` (one line, also on a single launch) goes into the prompt. With `run_tests` a reviewer (haiku, no tools) judges the result against it after the tests pass; a no gives one retry, one model up, in the same session
`after`: starts when all of them are done and none failed its check, gets their results (4,000 characters each, 12,000 together) and has no web search, except for roles that exist to search. If one fails or is stopped, those that wait fail with "Waiting on …"; retrying or accepting it brings them back. A circle or a bad place is 400. A mission behind a builder in the same project works in that builder's worktree
`POST /swarm/check` `{ id }` checks again, without the reviewer → Mission · `POST /swarm/accept` `{ id }` overrules a failed check → Mission · `POST /swarm/resume` ends a pause
A start needs 700 MB free plus 300 MB for itself and for each one started in the last 20 s. Until then the mission stays queued with that `reason`, and starts by itself.
A plan limit pauses all starts until the time Claude Code gives (else `quota_pause_minutes`); the mission it hit goes back in line and continues its session. A step that fails 5 times the same way stops its mission. Over `swarm_tokens` the missions still waiting fail
`GET /swarm/scoreboard` → `{ sample, rows: [{ role, name, model, runs, passed, failed, unverified, pass_rate, median_tokens, suggestion }] }` (rate and tokens are null below `sample`; accepted counts as passed, unverified never)
Prompts include at most 3 pinned `lesson` memories tagged `agents`, for that project or for none
Missions run without the owner's hooks: `/control/stop` and `/control/send` do nothing for them; use `/swarm/kill`. `GET /control` also says `waiting`: the chats that wait for an answer now, and `installed`: whether Claude Code is told to ask Arqab. `POST /control/hooks` `{ on }` turns that on or off, the same as `arqab hooks install` and `remove`, and returns the same as `GET /control`. At most 48 open at once.
`run_tests` (default false, builders only; also on Mission) lets a builder run `cargo check`, `cargo test` and `npm test`, which is project code with the owner's full rights. The same yes lets Arqab run the project's tests itself after the mission (5 minutes at most) and ask the reviewer.
`GET /swarm/mission?id=` → Mission + `log: [{ at, kind: text|tool|result|system, text }]`

`GET /swarm/change?id=` → `{ tree, files: [{ path, how: new|changed|removed, patch, cut, hidden }], more, project, can, why_not, taken }`: what a builder changed. `POST /swarm/take` and `/swarm/untake` `{ id, tree }` write it into the project or take it out again: no commit, nothing staged, all or nothing; 409 with `error` when it would touch unsaved work, no longer fits, or another change is there now than the one shown.

`GET /search` adds `meant` to every row when a word was typed wrong: the words that were looked for instead.

## Brain (src/memory.rs)
Memory: `{ id, kind: fact|decision|idea|lesson|question|goal, title, body` (markdown)`, project, tags: [], source: { type: you|decision|agent-memory|brief|chat|mission, title, href, path }, created, updated, pinned, editable }`
`GET /brain/memories?q=&kind=&project=&limit=` → `{ memories, counts: { by_kind, total } }`
`POST /brain/memory` `{ id?, kind, title, body, project, tags, pinned }` creates or updates → Memory · `POST /brain/forget` `{ id }` (moves the file to `brain/.trash`) 
`GET /brain/ask?q=` → `{ q, answers: [{ text` (excerpt; matches wrapped in \u0001…\u0002)`, kind: memory|decision|brief|plan|chat|money, title, href, project, at, score }], projects: [{ slug, name, hits }], took_ms }` (recall only, no model)
`GET /brain/graph` → `{ nodes: [{ id, type: core|area|project|memory, label, area, project, kind, weight, status, active_at, href }], threads: [{ a, b, w, kind: belongs|mentions|memory }] }`
`GET /brain/insights` → `{ insights: [{ id, level: act|watch|good, title, why, evidence: [{ text, href }], action: { label, href } | null }] }` (rules, no model; most important first)
`GET /brain` (old) stays: `{ links, words }`

## Money (src/money.rs) — file: `<library>/money.toml`
`GET /money` → `{ goal: { mrr, by: "YYYY-MM-DD", currency }, mrr: { current` (number|null = nothing logged)`, history: [{ at: "YYYY-MM-DD", mrr }] }, gap: { short, days_left, weeks_left, needed_per_week, actual_per_week }, streams: [Stream], deals: [Deal], pipeline: { open, open_mrr, open_once, by_stage: { stage: n } }, moves: [Move], cash: { total_once, entries: [Entry] }, questions: [{ id, text, stream, answer }] }`
Stream: `{ id, name, kind: services|offers|product|content|client, project, price_note, status: live|building|idea|paused, mrr, note, source }`
Deal: `{ id, name, stream, stage: lead|contacted|call|proposal|won|lost, mrr, once, next, due, project, note, source, updated, won_at, next_now, last_done }` — the server sets `won_at`. Show `next_now` (`{ text, due, move }` or null), not `next`: a step of the deal that was finished after `next` was written has overtaken it, and `last_done` (`{ move, title, state }`) names that step. A closed deal has neither
Move: `{ id, title, why, stream, deal, minutes, impact: 1-5, status: todo|doing|done|skipped, due, until, source, done_at, closed_by }` — the server sets `done_at` and `closed_by`; a skipped move with `until` (YYYY-MM-DD) comes back as todo on that date and keeps `until`
Entry: `{ id, date, amount, kind: once|mrr, note, stream }`
`POST /money/deal|move|entry|stream|question` = upsert (no id → new; with an id only the fields sent change; `{ id, delete: true }` removes) → the new full `GET /money` body. `POST /money/goal` `{ mrr, by, currency }`.
A deal that is won closes its open moves (`deal` is its id) as done, one that is lost as skipped, both with `closed_by: "deal"`; open again, it brings back exactly those, as they were. A move that opens or closes, by whatever way, sets its lines in the plan in the same save: all of it is saved or nothing (409). A line ticked by hand in the plan's file counts as a done move.
`GET /money/closed` → `{ closed: [{ id, title, state: done|skipped, until, project, at }] }`: every move that is over, however old; `GET /money` drops them after 14 days.
Current MRR = sum of `mrr` over won deals; `null` when no won deal has an mrr. Amounts are typed in by the owner or carry a `source`.
Also returned: `gap.past`, move `updated`, stream `won_mrr` (sum of its won deals; `mrr` stays the typed value). Null when unknown: stream `status`, `pipeline.open_mrr`, `pipeline.open_once`, `cash.total_once`, `gap.needed_per_week` once the date has passed, `gap.actual_per_week` with fewer than two recent points. Unknown id 404, unknown field 400, a stream still in use or an unreadable file 409. Amounts in different currencies are added as they are.

## Plan (src/plan.rs) — files: `<library>/plan/*.md`
The owner's plan, as plain Markdown. Optional fields between `---` lines on top: `title`, `order` (a number), `kind`.
`GET /plan` → `[{ id` (file name without .md)`, title` (field, else the first `# ` heading, else the file name)`, order, kind, updated, text` (Markdown after the fields)`, cut, skipped: [{ line, until }] }]`, by `order`, those without one last. `[]` without the folder. Only .md files directly in it, no links. Of a file over 200 KB only the first lines (`cut: true`).
`POST /plan/check` `{ id, line, text, done }` ticks (`done: true`) or unticks one `- [ ]` line → that page as in `GET /plan`. `line` counts from 1 in `text` of the page; `text` is that whole line as shown. 409 when the file says something else there by now, 404 without such a page, 400 when the line is no to-do or the file is over 200 KB. The version before stays next to it as `.md.bak`.
A job is a box at the edge of the page. Whatever is indented under it, boxes too, is its help: words, links, `To:` and `Subject:` lines, and a `>` quote or a ``` block to copy. An indented box is no job, but `/plan/check` still ticks its exact line. "What's next" shows at most the first line of the help, and only a plain sentence.
A line may end with `<!-- move:ID -->`: it stands for that move on Money, and finishing one finishes the other. `GET /plan` returns the note, because `/plan/check` compares the whole line; the page hides it. It is taken out of `/brain/ask`, of what Jarvis says and of every prompt. `text` shows the box as the move stands, and `skipped` names the lines (from 1) whose move was dropped or put off. `/plan/check` on such a line changes the move and every other line of it; `/money/move` and `/money/deal` do the same the other way. One call is enough. A step on a project's page (its brief) may end with the same note.
Outside code, `{money.now}`, `{money.goal}`, `{money.left}` and `{money.by}` in a page are shown as the numbers and the day on Money, so a page never holds an old one.
`/brain/ask` finds these pages too: kind `plan`, href `#/plan?f=<id>`. Jarvis quotes them the same way.

## Skills (src/skillwatch.rs, src/skills.rs)

Files: `<library>/skills-grades.json` (grades, by content hash), `skills-stars.json` (your own stars), `skills-off.json` (your skills that are switched off). The count of use is a cache, `skill-use.json`, in the data folder.

- `GET /skills`: every skill once. `skills[]`: `id, name, folder, description, source (yours|claude|plugin|codex), group, inner, path, copies, linked_in, hash, off, tokens, tokens_whole, cut, grade, changed, grading, stars, uses {total, main, sub, calls, typed, opened, other_pc, last, failed, went_on, error_after}, switch {by, note, href?}`. `groups[]`: the plugins. `usage {ready, read, to_read, logs, since, machines}`: what was counted, and whether the first read of the logs is done. `listing {tokens, count, cut}`: the skill list the last Claude chat loaded. Tokens are estimates (4 characters each).
- `POST /skills/stars {id, stars}`: your own grade, 0.5 to 5 in halves; `null` goes back to the agent's.
- `POST /skills/switch {skills, plugins, on}`: returns `{on, changed:[{kind, id, did}], failed:[{kind, id, why}]}`. Send the changed ids back with the other `on` to undo. A skill of yours loses its links and keeps its folder. A plugin goes through `claude plugin disable|enable`. claude.ai's own skills and Codex plugins cannot be switched here; `switch.note` says where they can.
- `POST /skills/grade {skills}`: up to 60 ids, sent to read-only agents through the swarm; returns `{missions}`. Grades appear when they finish.
- `POST /skills`, `POST /skills/sync`: as before (new skill, link every skill into every agent). Sync leaves switched-off skills alone.

## Search
`GET /search?q=&project=&limit=` → `[{ id, source, title, project_path, updated_at, machine, idx, chat_id, agent, chat_title, snippet }]`
Search and `GET /session` replace keys, tokens and passwords with `[hidden]`. `GET /session` also has `need`: the Need this chat (or the mission it works on) waits with, or null.

## Engines (src/engines.rs): the CLIs Arqab thinks with, on the owner's subscriptions
`GET /engines` → `[{ id: claude|codex|grok, name, state: ready|signed_out|missing|unchecked|error, detail, fix: { label, command }|null, checked_at }]`. Never starts a prompt. It also gets the next answer ready (a warm Claude, recall's index), so call it when the talk panel mounts.
`POST /engines/check` `{ id }` → that engine, after asking it something tiny for real. Only a real answer in the last 24 h counts as `ready`; every turn updates the state too.
Codex: an expired sign-in is recognised from its first error line (1.5 s here, instead of its 18 s of retries). Its own settings and connectors stay out, and its tools are switched off. Its text arrives in one piece.
Grok: written from the documented headless mode of Grok Build. NOT TESTED against the real program, which is not installed here.
Tests play all three with a fake CLI (`engines::tests::fake_engine`).

## Jarvis (src/jarvis.rs)
`POST /jarvis/say` `{ text, thread?, engine?, view? }` → `text/event-stream`. `engine`: `claude` (default), `claude:sonnet|haiku|opus`, `codex`, `grok`. `view`: the hash of the open screen.
- `start { turn, thread, engine }` always first. `engine` is `arqab` when no model is needed
- `delta { text }` everything to show, the spoken sentences included, in Markdown
- `say { text }` one whole sentence for the voice, at most three from the model. A failed turn has none
- `source { title, href }` the notes the answer really used
- `act { id, kind, label, args, needs_ok, expires_in? }`
- the last one: `done { ms, first_ms, engine, cost, tokens_in, stopped }` (`first_ms`: until the first `say`, null without one) or `error { message, fix }`
Closing the connection stops the turn.
`POST /jarvis/act` `{ id, ok }` → `{ id, state: done|declined, message, result }`. An act runs once and waits 5 minutes. Otherwise `{ error }`: 404 unknown, 410 expired, 409 already answered or it failed. A yes is used up even when the act then fails.
`POST /jarvis/stop` `{ turn }` → `{ stopped }` · `GET /jarvis/thread?id=` → `{ id, turns: [{ turn, at, you, text, engine, stopped, acts: [{ id, kind, label, args, state: waiting|done|declined|expired }], sources }] }` (in memory only: gone after a restart)

Acts. At once: `open { hash }` and `find { q }` are carried out by the page; `remember { id, text, kind, project }` has already been saved by the server (`id` is the memory; "undo that" or `/brain/forget` takes it back). After a yes: `mission { title, agents: [{ title, goal, role, project }], engine: "claude" }` · `stop_agent { id }` (a mission, or a chat when the hooks are connected) · `move_done { id }` (a move on Money) or `move_done { plan, title }` (an open line on that page of the plan, without an open move). It finishes the line and its move together: if the second cannot be saved the first is put back, and the error says how both stand.

Without a model: open a screen or project, what's next (the first open line of the plan's first page; the first open move only when that page has none or there is no plan), who is working, remember, undo, stop, find, mark a move done, stop an agent, and a question of fact when one short note of the owner's clearly answers it. Everything else goes to the engine.

What keeps a note or a chat from giving orders:
1. Whether a turn may lead to an act is decided from the owner's sentence, before anything is looked up.
2. A turn that may lead to an act gets no recalled text: only the owner's own words, project slugs and roles. A turn with recalled text cannot act, whatever the model writes.
3. The model can propose only a mission, on one line with that turn's random mark. Every field is checked; if it does not hold, the owner's own words become the proposal.
4. A sentence sent to `/jarvis/say` never approves an act, not even "yes". Only `/jarvis/act` does.
The engines run without tools, in an empty folder, and save no session.

Measured 2026-12-26 on one Windows PC, seconds to the first word (about 2,000 to 4,000 tokens in):
| How the CLI is used | Haiku, tiny prompt | Sonnet, tiny prompt |
|---|---|---|
| cold start each time | 1.6–1.9 | 1.5–4.0 |
| started ahead, used once (chosen) | 0.7–1.1 | 0.6–0.7 |
| one process for the whole talk | 0.35–0.6 | 0.7–0.8 |

One process for the whole talk is 0.3 s faster on Haiku and no faster on Sonnet, but every note it ever read stays in it, so a later order could be steered by an old note. That is why each process answers once. The waiting one takes about 160 MB and leaves after 10 idle minutes.
With a real question (about 4,100 tokens) Haiku always thinks first: 2.3 to 5.2 s. Sonnet asked not to: 0.6 to 1.6 s. So Sonnet is the default.

Whole turns, release build, median of 5, in ms:

| Said | Answers | First spoken sentence | Done |
|---|---|---|---|
| what should I do next | Arqab | 2 | 2 |
| what should I do next and why | Claude | 1192 (873–3635) | 2547 |
| open money | Arqab | 0 | 0 |
| what's blocking Crumbledesk | Claude | 1343 (1130–2056) | 2919 |
| remember that Tandemoose wants invoices monthly | Arqab | 19 (15–257) | 19 |
| put two agents on finding why Tandemoose leads failed | Claude | 1189 (1061–1648) | 3487 |

The first question to a fresh server, with nothing warmed: 4904. Prompts were 1,700 to 5,100 tokens. A debug build is much slower at recall: judge the speed on a release build.
