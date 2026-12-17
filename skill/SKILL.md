---
name: agent-status
description: Keep a live status pane beside this Claude Code session. Use when the user says "report status", "status?", "status report", "what's the status", or asks to see progress live; and keep posting once the pane is open. Also when starting helper agents in a session whose pane is open.
---

# agent-status: the live status pane

The user follows along in a tmux pane beside the session instead of asking
"report status". They glance at it to see where things stand and whether to
steer. You keep it current with short posts; the commands you run, your
todo list, helper agents and failures are logged for you.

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
progress: 12/29 videos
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
- `note:` is one line for the history: what just happened. It isn't kept
  as state.
- To tick a plan item without resending the plan, use `done: <start of its
  text>` or `start: <start of its text>`.

## The keys

**Always:**

| key | write it as |
|---|---|
| `goal` | what this session is for, once, in the user's terms |
| `doing` | what you're doing now, in the present progressive ("Downloading…", "Checking…"). This is the bold line the user reads first. |
| `why` | why you're doing this, in one clause (the reason, not the method) |
| `next` | what comes after this |
| `state` | `working`, `waiting` (on something else: helpers, a job), `blocked` or `done`; when you wait on the user, use `ask` instead |

**When it applies:**

| key | write it as | shows as |
|---|---|---|
| `ask` | `question? \| guess: … \| default: …` | the loud **NEEDS YOU** band; clear it with `ask: -` once answered |
| `progress` | `n/m unit`, with optional `\| eta: 4m`; add `\| count: videos/*/*.mp4` when the work leaves files behind | a bar, a rate and an ETA, for countable work only; with `count:` the pane counts the matching files itself, live |
| `watch` | a log file a background job writes (`watch: setup.log`) | the pane tails its last lines live, and says when it goes quiet: no need to post every percent |
| `phase` | `plan > [build] > review > ship` | a step pipeline; the brackets mark where you are |
| `plan` | `- [x]` done, `- [>]` doing, `- [ ]` todo, `- [!]` blocked, `- [?]` waiting on the user | a checklist with done items collapsed |
| `question` / `hypothesis` / `confidence` | the question you're answering, your current best guess, and how sure you are and what would settle it | the investigation panel |
| `evidence` | `- [x] for the guess` / `- [-] against it` / `- neutral` | under the hypothesis |
| `calls` | `- decision, with its reason` | decisions the user will notice |
| `facts` | `- branch: fix/x`, `- run: 4411` | one dim line |
| `plots` | `- /path/to/plot.png — what it shows` | a caption with the path (to *show* a picture, declare an `image` panel, below) |
| any other key | `tests: 41/43 passing`, or a `- item` list (items may carry `[x]`/`[>]`/`[!]` marks) | kept under its own name; a later post updates or clears (`tests: -`) just that key. Shown with the notes, or as its own panel when `show:`/`layout:` names it |

## Panels: shape the pane for the task

Declare a panel once, then update it by its id. Pick what lets the user see the
task at a glance: a training run wants a loss chart, a download a bar per file,
a UI task the look you're aiming for.

```bash
agent-status <<'STATUS'
panel look: image ~/shots/target-390.png "the look I'm going for"
panel pick: options a=q4-a.png b=q4-b.png c=q4-c.png "which header?"
panel loss: chart rows=6 "loss"
loss: train=0.412 val=0.530
panel files: bars
files: model.bin 40%, tokenizer.json 3/3
layout: now + plan | look; loss
STATUS
```

| kind | value | draws |
|---|---|---|
| `image` (also `compare`, `options`) | paths, or `label=path` pairs | the pictures themselves, side by side (kitty); PNG only. Use it for the target look, target vs current, options for the user to pick from, a rendered plot |
| `chart` | numbers: `loss: 0.41`, or named series `loss: train=0.41 val=0.53` | a line chart; **each post appends a point**; `- item` lists replace the series; `max=N` points kept (300) |
| `bars` | `name 40%`, `name 3/10`, one per item or comma-separated | a bar per item |
| `kv` | `step=1200, acc=0.913` or `- key: value` items | aligned keys and values |
| `table` | `- a \| b \| c` rows; the first is the header | columns |
| `checklist` | `- [x] item` / `- [!] item` | marks |
| `tail` | a file path; `n=8` | the file's last lines, live |
| `text` | anything | the text |

- Options: `rows=N` (height), `"a title"` (else the id). `panel look: -` removes it.
- A picture's file can change: the pane redraws it when its mtime changes, so
  re-render to the same path. Convert other formats first (`magick a.jpg a.png`).
  Relative paths are made absolute when you post.
- `put` tells you what it can't draw (missing file, not a PNG, unknown kind): fix it.
- `layout:` arranges rows: `;` or `,` between rows, `|` between columns, `+`
  stacks blocks in one column. Names: `now`, your panel ids, and the sections
  below. Unnamed panels come after the now card; sections after them.
- Helpers can declare their own panels; they show as `<helper> · <title>`,
  and `layout:` names them as `<helper>/<id>`.
- **Templates** save a set of panels/layout for a kind of task:
  `agent-status template caracole-ui <<'T' … T`, then `use: caracole-ui` in a
  post. `agent-status template` lists them.

## When the user wants the pane different

The user may describe what they want the pane to show: "keep the test
count on top", "I don't care about the activity list", "show me GPU
memory while it trains", "put the helpers first". Turn that into the
layout keys and, where needed, a key of your own that you keep current:

| key | does |
|---|---|
| `layout: now + plan \| look; loss` | rows and columns, as above; what it names is drawn first and shrinks last |
| `show: tests, plan` | these come first, right under the now card, in this order, and are the last to shrink when the pane is short. A name that isn't a section is one of your own keys: it gets its own panel |
| `hide: activity, notes` | these sections and panels are not drawn |

Sections: `progress`, `watch` (the log tail), `plan`, `investigation`,
`agents` (helpers), `notes` (calls, facts, plots, unshown keys of your
own), `activity`, `history`. The header, the NEEDS YOU band and the now
card are always shown. `show: -` / `hide: -` go back to the default.

So "show me GPU memory while it trains" becomes `gpu_memory: 18.2/24 GB`
plus `show: gpu_memory`, and you post the new number whenever you check
it (or, for numbers a job writes to a log, `watch:` that log instead).

`layout`/`show`/`hide` last for this session. When the user says it should
always be so ("from now on", "always", "never show me…"), save it for
every session as well:

```sh
agent-status prefs <<'L'
hide: activity
L
```

`agent-status prefs` with no input prints the saved layout; `show: -`
or `hide: -` there removes a line. Prefs keep `show`, `hide` and `layout`;
panels for a kind of task go in a template instead. A session's own keys win
over the saved ones. Tell the user in one line what you changed.

When the user shows you a picture of what they want ("this is the look I'm
going for"), pin it: `panel look: image <path> "the look"`, so it stays in
view while you work.

## How to write it

- **Lead with the outcome**, in under 60 characters per line: "3 of 5
  courses done; 2 failed retries", not "I have been working on…".
- **Use real numbers** ("12/29 videos", "2 of 3 seeds"), never "some" or
  "a few".
- **Be honest about uncertainty.** `confidence: unsure; the drop matches
  the lr change but seed 0 is too short to tell`.
- **Ask in a way the user can answer in one glance.** For example:
  `ask: Delete the 2 truncated files and re-download? | guess: yes |
  default: yes in 5m`.
- When you finish, post `state: done` with `doing:` set to the outcome, in
  the past tense ("Downloaded 29/29 videos, all verified").

**When to post:**
- your phase or step changes;
- an item in your plan finishes;
- your guess changes;
- you make a call the user will notice;
- you start waiting on the user;
- at least every ~10 minutes of work.

Don't post on every tool call: commands are logged for you, and a long
command shows as running (with its `description`) while it runs. So give
every Bash call a `description` that says what it does for the goal. If you keep a
todo list with Claude Code's TodoWrite tool, the pane shows it as your
plan until you post a `plan:` of your own.

## Helper agents

When this session's pane is open and you start helper agents, add this to
each helper's prompt:

> Post your status with `agent-status <<'STATUS'` when you start, at each
> step and when you finish: `doing:` (and `plan:` if you have steps). See the
> agent-status skill.

Each helper gets its own row under yours in the pane, and any panels it declares. Your own status should
summarize the helpers rather than repeat their detail.
