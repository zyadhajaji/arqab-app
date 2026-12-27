# DESIGN.md

Read this before changing any screen. If a decision here is wrong, change it here first, then in `ui/css/base.css`.

## Thesis: Living colour
One idea: a cell is something alive. An agent, a project, the next step: each is a soft, solid cell in the colour of its area, lit from the upper left like something you could pick up. The brain is the biggest of them. Everything there may be many of is a plain row. Type is small and calm; light and colour do the talking.

Each screen has one thing you see first:

| Screen | First thing | File |
|---|---|---|
| Home | One true sentence, the next move for money, and the Mind. Nothing lies below | `ui/views/today.js`, `ui/lib/brain/greeting.js` |
| Brain | Mind: what it learned since you last looked, each new note a light on the 3D brain, among the projects. Map: which project slips, and why, over the person | `ui/views/brain.js`, `ui/lib/brain/` |
| Agents | Who is working now, as living cells that keep their places; then who needs you, one of them open. Everyone else, what they did and the limits are behind one line | `ui/views/agents.js`, `ui/lib/agents/` |
| Money | Where you stand, and the climb to the goal as a solid mountain. The lit cell is the next step for money, and its first button is the one filled button. Then what is coming in | `ui/views/money.js`, `ui/lib/money/` |
| Projects | One lit project, the rest of Now as rows, each with its fold | `ui/views/projects.js` |
| Start an agent | The box for your own words, with its button right under it | `ui/lib/agents/launch.js`, `ui/css/launch.css` |
| Library | Search, then one lit cell: your own chat where you left off. Under it the chats by day; those your agents ran are one line | `ui/views/library.js` |
| Skills | One sentence of advice with one button, from real use and stars, and the list right beside or below it. The cell is lit only when there is something to do. What seems to be missing is said only with the chats that show it | `ui/views/skills.js` |
| Your plan | The part that is next, open; ticked parts are one line | `ui/views/plan.js`, `ui/lib/plan.js` |

## Colour
Day (`--wall` #ddd9da) and night (#0d0c0e) from the same tokens, at the top of `ui/css/base.css`. Night is the look; the header button switches to day, and the choice stays.

- **Ink**: `--ink`, `--ink-2`, `--ink-3` for text, in that order of importance. `--on-flesh` and `--on-flesh-2` for text in a cell. All of them pass 4.5:1 where they are used, in both themes.
- **Threads** (`--t-blue`, `--t-teal`, `--t-violet`, ...): one per area of the company, the same on every screen. `ui/lib/threads.js` decides which. No area, no colour.
- **Red and the bright, open cell** (`--red`, `--open`) mean "this needs you" or "this broke". Never decoration.
- **Here** (`--here`) is the short line under the place you are: the header, the tabs, `.kinds`. **Ochre** is for stars only.
- **Green** says "working" or "passed", in words of state only.
- Nothing else is coloured.

## The room and the Mind
- Every room follows the theme, the Mind too: by day it stands in a light room with day light on it (`day(on, wall)` in `lib/mind/scene.js`, still picture `still-day.webp`). `data-room` on `<html>` only says that the Mind is on screen.
- There is one Mind, one canvas and one WebGL context: `lib/brain/host.js`. A screen returns `mind: true`, marks its root `data-mind` and calls `host.show("home")` or `host.show("brain")`. Never mount a second one.
- It loads after the words are on screen. Every screen must work without it.
- It moves for a reason: Arqab's voice, a project an answer cites, an agent that did something. Areas are lit by chats, warm ones most.
- Mind and Map are two views of one place. Every area and every project has a fixed place, by area and then by name; nothing is re-hung by a search or by news. Find gives a plain list over the quiet cells. “What it knows N” and “What it thinks” are two buttons beside Find, on a phone right over the talk bar. A note in a list says its kind, project and day.
- **The Mind has one job: what is new.** The line over the wall says how many notes came since you last looked (`brain-looked.json`; the first time: since yesterday), or that nothing did, with the last one. Each new note is a lit cell with its whole title, and its thread ends in a light on the fold of its area; cell and light both open it. On a desk they hang left and right of the brain, wide enough for two or three lines (`beside` in `lib/brain/layout.js`), so no project moves for them; on a phone they come first and fewer projects show. At most four on a phone and eight on a desk, the rest behind the line. Coming back within half an hour still shows them. A note you opened is read: it leaves the news at once and stays out of it after a reload (`POST /brain/read`).
- **On a phone no thread runs behind a cell.** The opening between the columns widens and sways from row to row, and an upper cell's thread falls through it in one soft line, never straight and never round a corner, and spreads out below the cells (`fan` and `flow` in `lib/brain/layout.js`).
- **The Map has one job: which project slips.** The cells that wait for you, are late, are due by tomorrow, or are in Now and were left for a week are lit and say so (`lib/brain/slips.js`); the rest steps back and says when it was last worked on. The line over the wall says it, and a tap on the person, who is you, lists it. **What slips is one list**, `slips()` in `src/jarvis/own.rs` (`/slips`), for the Map, Projects and the ask bar: late money, what is due, what needs you, then what lies still. Projects lights its one cell by the same order and says why. A cell that needs you says what for in a word or two; the list has the whole question, and what a late deal is worth. On a wide page that list stands open beside the wall.
- On the Map the person stands whole, above the ask bar. `V` switches and the choice is remembered.
- Depth means freshness: recent work hangs nearer. The Mind is the only light, so shadows fall away from it.

## Cells
`ui/lib/cells.js` and `ui/css/cells.css`. `tissue(el, { area, state, live, lit, solid, seed })` for one, `cells(box, list)` for a group that updates, `pack(box)` to fit them together unevenly.

- A cell is a round, solid body, not a ring: a lamp from the upper left, a cool light from behind on the right, a bright edge, a soft shadow under it. `cells-bake.js` works all of it out in a worker as one picture. No second canvas, no blend mode, no CSS filter over it.
- The bright, open cell and a question still closed keep a calmer body: `solid` goes from 0 to 1.
- Text in a cell uses `--on-flesh` and `--on-flesh-2`; `cells.css` sets the second one, red and green closer to the first, because a lit body is lighter than the room. Day and night stay at 4.5:1 or more.
- Side by side, cells share their walls. One under the other, or alone, each keeps its own outline, whatever comes or goes above it.
- The loading screen, a cell without its picture, and the projects on the Map are the same body in plain CSS (`.cell::before`, `.opening`, `.clip`). The Map may show sixty, so no canvas there.
- The folds inside a cell show what an agent does: reading, writing, testing, running, waiting. They move only while the server says it works. When nothing works, nothing is drawn.
- About 8 cells on a screen, then a row says how many more there are.
- One bright, open cell at a time: the first thing that needs you.
- **One lit cell on a screen, with one meaning: this is the one to look at.** Only on Agents a cell is an agent, so there are many, and on the Brain's wall a small cell is a project. Everywhere else what there may be more of is a plain row.
- Every cell has the same inner margin on all four sides, `--pad` (24). Its edge is calm: `cells.js` lets it wander 6 px at most.
- Words are ordinary text on top. Until the picture is drawn the CSS body stands in, and the picture fades in over it. There is one picture, never a rough one first.
- On Agents, a phone shows each name in full, over two lines if needed, before the folds get room.
- An agent that has ended has no cell of its own on its page or in its sheet: its state is one small line, then the answer, and under it “Good, keep it” and “Wrong, try again”. With a question open there is no such button.

## Folds
`ui/lib/fold.js`, `src/folds.rs`, pictures in `ui/assets/folds`. **Every project has its own fold**: one piece of the brain with its own outline, in the colour of its area, the same on every page.

- It is **lit** while the project is at work or is the thing to look at, and **rests dark** when quiet. A row's fold wakes when an agent starts (`lightFold`).
- Where it stands: at the start of a row (Projects, Library), at the end of a job's line (the plan), on the corner of the lit cell and of an agent's cell, beside the name on a project's page and on a result (large), and before the project's name in a chat and a question (small).
- The lit cell stays what it was: the next step, or the one to look at. The fold says whose it is.
- A project keeps its fold for good, also when its area changes; then only the colour changes. A new project gets a free one, the nearest to where its area lies on the brain (`folds.json` in the library remembers). With more than 40 projects two may share a fold, in different places.
- On Home's brain a project hangs over its own fold when that fold lies in its area's part (`home` in `lib/mind/scene.js`). An area's part grows and shrinks with the work, so this can't be promised for every project.
- The pictures are baked in advance, 40 folds in 7 colours, night and day: about 3 to 5 KB small, 10 to 17 KB large. A page only shows them; nothing is painted. There are 8 outlines with 5 kinds of grooves each, no two alike at 32 px, and every outline keeps a margin inside its picture (`tests/ui/fold.test.mjs`). The baker is not part of the app.
- Never a fold for something that is no project, and never somebody else's: without one, nothing is shown.

## Type
Commissioner, bundled in `ui/fonts` (OFL). One width, weights 400 to 600; the font file is declared to stop at 620, so nothing can be heavier. Rank comes from place and colour before size. Five sizes and no others: `--t-1` 28, `--t-2` 20, `--t-body`, `--t-small`, `--t-tiny` 12. Weights are 400, 500 and 600. `--mono` only for paths, commands and logs. Never below 12 px. `lib/brain/metrics.js` holds the letter widths: measure them again if the font changes.

## Space and shape
- Steps: 4, 8, 12, 16, 24, 36, 56, 88 (`--s-1` to `--s-8`).
- Corners: `--r-1` 4 for marks, `--r-2` 11 for buttons and fields, `--r-3` 20 for sheets and paper. A cell's outline is its own and stays the same on every visit.
- Rules and space group things; boxes do not. A cell is never a layout box: it stands for one living thing.
- `bleed` screens (Brain) use the whole window. The others stop at `--page` (960), `--text` (820, plan and chats) or `--read` (680, forms).
- What you press is `--hit` high (40, on a phone 44), inside a row `--hit-s` (32, on a phone 44). A press answers at once by dimming.
- Phone: 390px wide is designed, not squeezed. The sections sit at the bottom; targets are at least 44px.

## Motion
Motion shows that something changed or is alive: beads run along a thread while an agent works on that project, a new note flies to its place, a stopped agent leaves the page.

- It follows the Windows animation setting until you choose with the header button. `lib/theme.js` sets `data-motion` on `<html>`; `calm()` in `lib/motion.js` reads it; `motion-tokens.css` stills everything when it is off.
- Do not write `prefers-reduced-motion` in a screen: that would ignore the button.
- Every screen must say the same thing standing still.

## Words
- Plain sentences. A button says what happens; the message after it uses the same word.
- An unknown number is said to be unknown. Never a zero, an estimate or a sample in its place.
- An empty screen says what will appear there and how to make it happen.

## How a screen is built
`ui/views/<section>.js` exports functions that return `{ html, after(root), title, bleed, room, mind }`. Its styles are in `ui/css/<section>.css`, scoped under `.v-<section>`, and load with it. Live data comes from `ui/lib/pulse.js`. No build step and no dependencies.

## Never
- Light that means nothing: a glow belongs to a cell or the brain. Glass, rows of stat cards, heavy type, small caps labels above every heading.
- Text under 4.5:1.
- Fonts, scripts or images from outside: everything comes from your computer.

## The five places
Home, Agents, Money, Brain, Library. Projects is the Brain's third view, next to Mind and Map; Skills opens from Agents, Your plan from Home. Old addresses still work.

- **One box.** The bar at the bottom finds as you type (screens, projects, chats, skills, then what notes and chats say), asks, remembers, and starts agents. The marked line is what Enter does. Ctrl K or / puts the cursor in it. It says "Looking…" while it looks. Only "Remember this" writes anything, and it has an Undo.
- **Home ends at the brain.** The next step, "need you" on the left, "at work" on the right. Nothing lies below. While a conversation is open the brain stands aside and the answer reads beside it.
- **One next step, one order.** What brings the money in after a yes, then the open lines of the plan's first page, then the other steps on Money. Home, the plan, Money, Projects, a project's page and the Map take it from `lineup` in `ui/lib/next.js`, the ask bar from `next_up` in `src/plan.rs`; `tests/ui/next-cases.json` holds both to the same words. After a yes that step stands in the plan as a full job: box, time, day, amount, help. A line may end with `<!-- move:ID -->`: never shown, and ticking the line also finishes that step, both ways (`ui/lib/next.js`).
- **Money hides nothing that matters.** Without opening anything you see where you stand, the climb, the next step and the three deals nearest to paying. The rest is in two folds, never more: “All steps and deals” and “Prices, payments and questions”. The next step is the first open line of the plan that is a step on Money (`nextForMoney` in `ui/lib/next.js`), so it is the one Home shows whenever Home's is about money.
- **The climb** (`ui/lib/money/climb.js`) is drawn as a body: a bright face, a dark far side and a shadow, lit from the upper left like a cell. It is not a cell and does not glow.
- **A job opens.** Indented lines under a tick line are its help, never jobs: text, links, To, Subject, and quotes to copy (`ui/lib/help.js`, `ui/lib/job.js`).
- **Brain** first shows only what is alive: status Now, active in the last 14 days, or being worked on. The rest waits in one cell per area.
- **On a phone** the Map shows up to eight projects when that is all there are, else five and “and N more”; the Mind five, and one to three beside new notes, each with its area in its colour, in places that never change. Find opens the search and the filters.
- **The bar on a phone** and the tabs together take at most 12% of the height. They slide away while you scroll down and come back when you scroll up. A message stands over the ask bar for a moment, never over the page.
- **Projects** lights one project and says why: the one your next job is in, else the one that waited for you longest, else late, quiet for a week, due, else the one worked on last. The others are rows with the next step, who is on it, and what is due or what it brings in.
- **Start an agent** begins with your own words, the project and the button. Under it stands what is next in the projects in Now, one press each; the first one you can start is the lit cell. The rest waits under “More choices”. Words that mean a changed file turn “may change files” on and say which word did it; your own tick stays. A step an agent has written already leads to what it wrote and is never offered again.
- **An agent's result** shows the answer, what it rests on and the next act on one screen: a long answer shows its beginning (`fold` in `mission.js`). There is one filled button: the change that can go in, else the mail, else “Good, keep it”.
- **A change** is read on the page, line by line, and wraps on a phone (`ui/lib/agents/change.js`). Only your press takes it into the project (`src/swarm/take.rs`): no commit, nothing staged, all of it or nothing, never over work of yours that git does not have, and Undo while the files are as it left them. Only the agent's lines change; every other line keeps its own line end. Your files are kept as they were before the first is written, Undo gives back every byte, and nothing is called done before it was compared. When it can't, one sentence says why, once. If another agent's change is in the way, the sentence names that agent and the button takes that change out first; your own unsaved lines are never touched, and then there is no such button. “Leave it out” ends the waiting without touching the project.
- **“Then send it”** has the mail beside it, to copy or open, and its deal (`ui/lib/agents/send.js`). A mail that only may be the right one is not shown.
- **A mail** names who it goes to or asks for the address. It is only called written when it has an address, no gap, and no open question about it (`readyMail`, `askedAbout`; the server keeps the first rule too, `tests/ui/mail-cases.json`). A written mail shows no minutes: those counted the writing.
- **Your own numbers** are answered by Arqab itself: what needs you, what you make a month, what your agents did today, what is due, late or slips (`src/jarvis/own.rs`), from the same source and in the same words as the pages. Who is at work is answered the same way. **An outcome is the sentence that answers the job** (`src/outcome.rs`), never a heading, a question's title or a quoted line; without one it says “No outcome written”, and the job finished no step. The same job is named once, five jobs at most, the rest under Agents. Everything else goes to the AI.
- **A day** is worded in one way: “due today”, “due tomorrow”, “due 30 Dec”, “was due yesterday”, “was due 25 Dec” (`dueText` in `ui/lib/money/format.js`, `due_words` in `src/jarvis.rs`).
- **A job with an open question** has “Answer it first” as its one filled button; its mail waits in outline.
- **A word typed wrong** in the Library asks “Did you mean”, and what it meant is marked in the hits.
- **A project opened from the Library** keeps the Library tab lit; opened from anywhere else it belongs to the Brain.
- **A still of the brain stands there from the first frame** (in `index.html`); the living one fades in over it.

## What needs you
One rule, one count, one kind of row: `ui/lib/needs.js`. The header, Home and Agents show the server's `needs_you` list and add one kind, **reply**: an agent Arqab started that finished with a question, and **change**: an agent's change that you have not taken or left out. Questions and changes are one list and one number behind Home, the header, the Map, the project and the ask bar. **There is one way to answer: a choice sends at once, wherever the question stands, and the question turns into “You answered: …” with the agent and Undo, on every page at the same time** (`toldCard`). The newest one stands above the open questions for two minutes, then below them. An agent’s question goes to a new agent. A chat in your own terminal that waits for the answer gets it straight. Any other one is carried on: a tap starts an agent on a copy of that chat, with its whole history and your answer (`src/swarm.rs`, `carry`). “Only look” is set; “May change files” gives it the rights of a builder and no more, in a copy of its own, and can’t be chosen while the chat works or where its folder is no project under git. One line says what the chosen one means. The terminal chat is not touched. The card says this before the tap, warns when the chat still works, and where nobody can go on (another program, its folder gone) says why and copies the answer. Once answered it leaves every count, and Undo, or stopping that agent, brings it back. Something is in it when it cannot go on without you, or ended badly and nobody has looked:
- **approval**: an agent wants permission for a step
- **question**: an agent asked you something, less than two hours ago
- **check**: a finished job did not pass its check
- **stuck**: a chat of yours broke off within the last hour, or a job failed within the last day

Every place that says a number of things that need you takes it from `needsOf`: the header, Home, Agents, the Map. An open question in the notes or on Money is called an open question, never “waiting on you”.

Not in it: another chat that finished its turn, a helper that went quiet, late deals (they are first under "What is coming in" on Money).

## The same everywhere
- A click on a row opens it. Short forms slide in from the right; things you read have their own page.
- Close, Esc, a click outside and the phone's Back do the same (`ui/lib/back.js`).
- "← Name" at the top left is where you came from, and you land on the line you left (`app.js`).
- A fold is one line with a count, and never holds another fold.
- After a change: what happened, with Undo, at once and not after the server. An Undo is sent even when you leave right after it (`ui/lib/save.js`); what could not be saved is said, with "Try again". "It arrived" only when it did. "Are you sure?" only when it cannot be undone. Undo of an answer whose change is already in the project asks “Its change is in Crumbledesk. Take that out too?” and does what you choose. It never says “Undone” while something stays without saying what.
- Titles are 28 px at most. Dates are the computer's own calendar day.
- Tabs inside a page are `.kinds`. A fold with a line above it is `.fold`; a small one inside text is `.more`. Both have the same chevron.
- **Search** (`/api/search`, `ui/lib/words.js`): titles first, then words inside chats; capitals and accents never matter. When no chat has every word the closest ones come, and it says so. An empty tab shows what the other tabs found. The Brain's Find shows the same chats with the same count.
- Chats your agents started are one line a day in the Library. On a project they are one line for each title, with what came out (`agentGroups` in `lib/brain/work.js`).
- **Where you left off** is the newest real work in a project: a chat, an agent's result or a note, with when, and it opens it (`newestWork`). The page's own words only when there is none.
- **One fact, one source.** A page never works out for itself what another page also says. Agents at work: `jobsAtWork` and `jobsOn`, helpers folded under their sender by `crewOf` (`lib/agents/model.js`). Answered: `needsOf` fills `told`, and `stateOf` reads it. A deal's money, what a project brings and the colour of an area: `lib/money/worth.js`, always “€7,500 once + €300 a month”, what comes once first. `tests/ui/one-fact.test.mjs` holds them together.
- **A message never lies on a button, nor on what it is about.** `toast()` stands at the bottom; if anything there can be pressed it stands under the header, else in the nearest free gap (`lib/spot.js`). After an answer it stands in the list of questions and pushes the next one down. A deal that was won is no message at all: it is said, with Undo, where your income stands on Money.
- **An agent in a copy belongs to the project the copy was made from**, in the pulse itself (`project_of` in `src/swarm.rs`), so every page has it. Where you moved a chat by hand comes first.
- **“Ready” is one fact** (`ui/lib/ready.js`, `src/ready.rs`, held together by `tests/ui/ready-cases.json`): the mail is written, an agent finished it, an agent is at it, or a question about it is open. Home, Help, the plan, Money, Projects, the project and the ask bar say those words in place of a time. Only a step with none of them shows its minutes. After a yes the agreement and the mail for the first invoice are made text (`ui/lib/money/ready.js`): when that text is whole by the rule of **A mail**, the step says “The agreement is written” or “The invoice mail is written” (`madeFor`, and `made_ready` in `src/plan.rs`, held together by `tests/ui/made-cases.json`); the invoice itself stays yours to make, and the step that looks for the payment keeps its minutes.
- **What an agent may do is explained once**: over a list of questions (`mayOnce`), or in the card when it stands alone. When the answer changes a file (`needsChange` in `lib/question.js`) the card says so and “May change files” is set, if it may at all. You still press, and what is sent is what stood on the screen.
- **The plan begins with its first job.** No title over it that only says “This week” or “First”. A step in hand is “Doing it now” on every page (`stepStands` in `lib/money/worth.js`).
- **All deals** are one line each: who, what it is worth, its day. The stage is changed in the deal's sheet, or by dragging.
- **Names, titles, questions, amounts and dates are never cut**: they wrap, and what holds them grows. Only a preview may end in dots, and one tap shows the whole.
- **One chat** says how it stands in one line under its name, and has one main button: Stop only while something runs that Arqab can stop (this chat, or the agent that went on from it), the answers when it asks, what the agent wrote when one has finished, else Carry on. An answer you took back waits in a fold under the others. Everything that grew from it stays under it for good: what you said, who went on and what came out. After that the button is quiet and says “Carry on again”.
- **Stop** stands with every agent that runs: in its sheet, in the list and beside the name of its chat. All of them call `stopIt(a)` in `ui/lib/stop.js`. An agent Arqab started ends at once; its helper ends with it, and the question says so. Any other chat can only be asked: the sheet says it can't be stopped from here and that Esc in its own window does it. Never “stopped” before it is: “Stopping”, and after a minute “Not stopped yet”. **Stop all** stands beside the count once there are two; it names each one it stops, those still in line too, and those it can’t reach.
- A project offers “Help me do it” only when its step names the job by id (`<!-- move:ID -->`), never because two titles sound alike.
- What you answered (`.told`, `.need-kept`) is small and quiet; a skipped line of the plan (`.tick[data-skipped]`) is dimmed with its reason at the right.
- The number of agents at work stands in the header, and nowhere else on Home. It counts what you asked for: helpers are folded in, and whoever waits for you is not at work.
- A quote on a plan page is a message to paste: one Copy button, plain text (`lib/copy.js`).
- Your plan has no lit cell: the next line is larger. A message to send stands on plain paper. The box to tick stands first in its part.
- On a phone the plan names its two groups, then the pages of the one you are in.
- The screen speaks to you as "you". What you or an agent wrote is never altered.
- Folds, rows, buttons, links and the way back are drawn once, in `base.css`, with tokens only.
- Words: agent, group of agents, result, note, project page, next step, way of earning, needs you, short by, changed files. Tokens, turns, folders and model names only under "Details".
