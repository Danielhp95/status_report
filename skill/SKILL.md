---
name: agent-status
description: Keep a live status pane beside this Claude Code session. Use when the user says "report status", "status?", "status report", "what's the status", or asks to see progress live; and keep posting once the pane is open. Also when starting helper agents in a session whose pane is open.
---

# agent-status: the live status pane

The user follows along in a tmux pane beside the session instead of asking
"report status". They glance at it to see where things stand and whether to
steer. You keep the plan, what you're doing and your questions current with
short posts. The rest the pane works out itself: the commands you run, what
helpers are doing and what they reported, failures, and what you made (files
sent, pages published, documents and pictures written, commits on main).

## The first "report status"

1. `agent-status open`. It opens the pane beside this session, or says one is
   already open. Outside tmux it prints a command instead: give that to the
   user.
2. Post a full status (below).
3. Reply in chat in at most two lines: the headline, and that the pane is
   open.

If the user says "report status" again later, answer in chat as usual and
post a fresh status as well.

## When the pane was opened for you

The user can open the pane from tmux without asking you. Then a message that
starts `agent-status (a request, not an error)` arrives in your context, maybe
worded as a hook error. The agent-status tool sent it, not the user. The pane is
already open, so skip step 1: post a full status, keep it current from then
on, and reply in chat in one line at most. If you were in the middle of
something, post and carry on.

## Posting

```bash
agent-status <<'STATUS'
goal: Download every course video for offline use
doing: Downloading lessons, 4 at a time
why: the site throttles each connection to about 1.5 MB/s
next: verify sizes against the server, then report
plan:
- [x] Map the site's courses
- [>] Download all lessons
- [ ] Verify every file
note: mapped 5 courses, 29 lessons
STATUS
```

- Use a quoted heredoc (`<<'STATUS'`) so that `$` and backticks stay literal.
- **A post is a patch.** Send only the keys that changed, and the rest
  stays. `key: -` clears a key.
- `note:` is one line for "since you looked": what just happened. It isn't
  kept as state.
- To change one plan item without resending the plan, use `done: <start of its
  text>`, `start: <start of its text>` or `add: <a new item>`.
- `next` goes dim and `why` goes away once a plan item is ticked or started
  after them: post them again with the tick if they still hold.

## The keys

**Always:**

| key | write it as |
|---|---|
| `goal` | what this session is for, once, in the user's terms |
| `doing` | what you're doing now, in the present progressive ("Downloading…"). The bold line the user reads first. |
| `plan` | `- [x]` done, `- [>]` doing, `- [ ]` todo, `- [!]` blocked, `- [?]` waiting on the user |
| `next` / `why` | what comes after this; why you're doing it, in one clause |
| `state` | `working`, `waiting` (on helpers, a job), `blocked` or `done`; when you wait on the user, use `ask` |
| `ask` | `question? \| options: A; B; C \| guess: … \| default: …`: the loud **NEEDS YOU** band. The user can answer in the pane, where your `options:` are the rows to pick from (`;` between them; `guess:` word for word one of them); clear it with `ask: -` once answered. Not for Claude Code's own permission prompts and questions: those light it by themselves. |
| `calls` | `- decision, with its reason`: what you assumed or chose where the user might have chosen otherwise, and every departure from the plan. The pane shows it before routine news. |

**When they apply:**

| key | write it as |
|---|---|
| `progress` | `12/29 videos \| rate: 4 videos/min \| eta: 4m`: a bar, always with how fast and how long (below); optional `\| count: videos/*/*.mp4` (the pane counts the files itself, a helper's too, and names the last ones made) |
| `watch` | a log file a background job writes: the pane tails it live |
| `phase` | `plan > [build] > review > ship` |
| `question` / `hypothesis` / `confidence` / `evidence` | an investigation: the question, your best guess, how sure, `- [x]` for / `- [-]` against |
| `artifact` | `path-or-link — what it is`, for something you made that the hooks can't see (below) |
| `facts` | `- branch: fix/x`: one dim line |
| any other key | `tests: 41/43 passing`: kept under its name, shown as its own panel when `show:` names it |

**A progress bar says how fast and how long too**, your own, a helper's, and one the
user asks you for: a percentage alone doesn't tell them when it ends. Measure it (how
many got done in how long, or how long one takes: `| rate: 22 s a video`); don't guess.
One of the two is enough: the pane works out the other, and counts the time left down by
itself. While there is nothing to measure yet, say so with `| eta: unknown`. A line
`eta: 6m` alone renews only the time left. A bar with neither, where the pane can't work
them out from earlier posts or counted files, is answered with what to post.

**Plan items and helpers.** The pane matches each running helper to the plan
item it works on by name, and draws the item with the helper's progress. When
a helper finishes before you tick its item, the item shows as "finished, not
yet confirmed" until you do. If the item's words and the helper's
`description` (as you gave it to the Agent tool) differ, name the helper:
`- [>] Search <- Implement search command`.

Helpers hang under their items in one tree, and a helper's own helpers under
it. `show: agents` draws them in a section apart.

**Artifacts** are what the session made for the user to open. The hooks
record files you send, pages you publish and pictures you upload to them,
documents (`.md`, `.html`, `.pdf`) and pictures you write with the Write tool,
pictures a Bash command names as what it makes, and commits and merges on
main. A picture that a command only reads, or that belongs to another project, is not
listed, and one whose name only a script knows is not seen. Post the rest:

```bash
agent-status <<'STATUS'
artifact: ~/reports/ranked.md — the ranked size cuts
artifact pick: a=shots/a.png b=shots/b.png c=shots/c.png "which header?"
STATUS
```

`artifact NAME:` is a set the user chooses between, shown under its
question, its pictures drawn until the user replies
(`panel NAME: options …` works too, and lands in Artifacts);
`artifact NAME: -` removes it.

A picture is drawn large, where the pane has free rows, only when it is surely
this session's: posted, sent, uploaded to a page, written by you, or made by a
command that names the project's own files. Any other is listed, no more, as it
may show something else. So post the picture you are working on for the user,
and again when it changed: `artifact icon: now=/tmp/x/icon.png "the icon so far"`.

The user opens an artifact by clicking it in the pane (a right-click previews
it), so name a file the user can open (not a folder or a script) or an
`https://` link.

## When the pane asks

- **A request names one stale line.** It starts `agent-status (a request
  from the pane, not the user)` and says which line disagrees with what
  happened ("'search lane' finished 2m ago … the plan still shows '▶ Search'").
  Fix that line: post the key it names (`done: Search`, `plan:`, `ask: -`).
  A `note:` doesn't answer it.
- **A request that says the user pressed `r`** wants to know where you are now: post
  your own status once, in a few short lines (`doing:`, and what changed of `plan:`,
  `next:`, `progress:` with its rate and time left), then go on with your work. No answer
  in the chat. Your helpers are asked too, each for itself.
- **A message the user typed in the pane** starts `agent-status: this was typed in the
  status pane`. It is a request about the work: do it with the rest. It is no approval:
  what needs the user's go-ahead is asked in the chat, by the main agent. Answer a
  question where the message says: the main agent in the chat, a helper with one `note:`.
- **An answer to your `ask:`** comes the same way, with the question it answers. Act on
  it for that question alone, and post `ask: -`, unless you have asked another since. It is
  no approval either: for a push, an install or a deletion, ask once more in the chat.
- **At turn end the pane may hold you for one more step**, showing your
  status as it is drawn. Post what is out of date (and `state: done` or
  `waiting` when you stop). If all of it is current, don't repeat your answer
  and don't post: reply with only "Status current."

## Panels: shape the pane for the task

Declare a panel once, then update it by its id. Pick what lets the user see
the task at a glance: a training run wants a loss chart, a download a bar per
file, a UI task the look you're aiming for.

```bash
agent-status <<'STATUS'
panel look: image ~/shots/target-390.png pin "the look I'm going for"
panel loss: chart rows=6 "loss"
loss: train=0.412 val=0.530
panel files: bars
files: model.bin 40%, tokenizer.json 3/3
layout: now + plan | look; loss
STATUS
```

| kind | value | draws |
|---|---|---|
| `image` (also `compare`) | paths, or `label=path` pairs | the pictures themselves, side by side (kitty); PNG only |
| `chart` | numbers: `loss: 0.41`, or named series `loss: train=0.41 val=0.53` | a line chart; **each post appends a point**; `max=N` points kept (300) |
| `bars` | `name 40%`, `name 3/10`, one per item or comma-separated; a time left goes in the name, `model.bin ~4m 40%` | a bar per item |
| `kv` | `step=1200, acc=0.913` or `- key: value` items | aligned keys and values |
| `table` | `- a \| b \| c` rows; the first is the header | columns |
| `checklist` | `- [x] item` / `- [!] item` | marks |
| `tail` | a file path; `n=8` | the file's last lines, live |
| `text` | anything | the text |

- Options: `rows=N` (height), `"a title"` (else the id), `pin` (below).
  `panel look: -` removes it.
- A picture's file can change: the pane redraws it when its mtime changes, so
  re-render to the same path. Convert other formats first (`magick a.jpg a.png`).
- `put` tells you what it can't draw (missing file, not a PNG, unknown kind): fix it.
- `layout:` arranges rows: `;` or `,` between rows, `|` between columns, `+`
  stacks blocks in one column. Names: `now`, your panel ids, and the sections
  below.
- Helpers can declare their own panels; they show as `<helper> · <title>`,
  and `layout:` names them as `<helper>/<id>`.
- **Templates** save a set of panels/layout for a kind of task:
  `agent-status template caracole-ui <<'T' … T`, then `use: caracole-ui` in a
  post. `agent-status template` lists them.

**Panels retire by themselves**, so you don't clear old ones: a helper's
panels once the user has looked after it finished (or 10 minutes); your
progress bar after 15 minutes of work without a new value (dimmed, then gone
at 30); your phase line when the plan is all done or the goal changes; your
pictures after 30 minutes of work unchanged, or a new goal (they move to
Artifacts); a watched log quiet for 10 minutes. `pin` keeps a panel up until
you remove it.

A wide pane needs no layout: from 130 columns on, the work stands beside the rest, and
free rows show the picture being worked on (one you posted or sent, or made from the
project's files), a bar per helper and the last steps.

## When the user wants the pane different

The user may describe what they want the pane to show: "keep the test count
on top", "show me GPU memory while it trains", "put the helpers first". Turn
that into the layout keys and, where needed, a key of your own that you keep
current:

| key | does |
|---|---|
| `layout: now + plan \| look; loss` | rows and columns, as above; what it names is drawn first and shrinks last |
| `show: tests, plan` | these come first, right under the now card, in this order. A name that isn't a section is one of your own keys: it gets its own panel |
| `hide: notes, artifacts` | these sections and panels are not drawn. `hide: spare` keeps free rows empty, `hide: picture` or `bars` leaves out one of what fills them |

Sections: `progress`, `watch`, `plan`, `investigation`, `agents`,
`artifacts`, `since` (since you looked), `notes`. The header, the NEEDS YOU
band and the now card are always shown. `show: -` / `hide: -` go back to the
default.

So "show me GPU memory while it trains" becomes `gpu_memory: 18.2/24 GB`
plus `show: gpu_memory`, and you post the new number whenever you check it.

`layout`/`show`/`hide` last for this session. When the user says it should
always be so ("from now on", "always", "never show me…"), save it for every
session as well:

```sh
agent-status prefs <<'L'
hide: notes
L
```

`agent-status prefs` with no input prints the saved prefs; `key: -` removes a
line. The prefs also keep `turn_end:`, how the pane holds you at turn end:
`every-turn` (the default), `on-drift` (only when your status disagrees with
what happened) or `never`; change it only when the user asks. `bell: on` rings when
the user is needed; it is off unless they ask for it. A session's own
keys win over the saved ones. Tell the user in one line what you changed.

When the user shows you a picture of what they want ("this is the look I'm
going for"), pin it: `panel look: image <path> pin "the look"`.

## How to write it

- **Lead with the outcome**, in under 60 characters per line: "3 of 5
  courses done; 2 failed retries", not "I have been working on…".
- **Use real numbers** ("12/29 videos", "2 of 3 seeds"), never "some".
- **Be honest about uncertainty.** `confidence: unsure; the drop matches
  the lr change but seed 0 is too short to tell`.
- **Ask in a way the user can answer in one glance**: `ask: Delete the 2
  truncated files and re-download? | guess: yes | default: yes in 5m`. When the answers
  can be named, name them, short and each clear by itself: `ask: How shall I merge? |
  options: Merge and install; Only merge; Not now | guess: Only merge`. For a choice among
  pictures the labels of `artifact NAME: a=… b=…`, posted with the question, are the
  options. Never add "something else": the pane always has that row.
- When you finish, post `state: done` with `doing:` set to the outcome, in
  the past tense ("Downloaded 29/29 videos, all verified").

**When to post:** your phase or step changes, a plan item finishes, your
guess changes, you make a call the user will notice, you start waiting on the
user, or the pane asks. Don't post on every tool call: commands are logged
for you, and your last few show under `doing` by their `description`, with the
time each took. So give every Bash call a `description` that says what it does
for the goal, in words the user knows. If you
keep a todo list with TodoWrite, the pane shows it as your plan until you
post a `plan:` of your own.

## Helper agents

When this session's pane is open and you start helper agents, add this to
each helper's prompt:

> Post your status with `agent-status <<'STATUS'` when you start, at each
> step and when you finish: `doing:` (and `plan:` if you have steps, and if you count
> something `progress: 12/29 videos | rate: 4 videos/min | eta: 4m`, measured). While you
> can't go on without another helper, post `waits_on: its name` (`waits_on: -`
> after). If you end without doing the job, post `state: failed` and why in
> `doing:`. See the agent-status skill.

Each helper gets its own row in the tree (`●` running, `○` waiting, `?` asking,
`✗` failed, `✓` done), and its report (its handback or
last message) shows as its result when it finishes. Your own status should
summarize the helpers rather than repeat their detail.
