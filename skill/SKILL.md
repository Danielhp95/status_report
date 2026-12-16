---
name: agent-status
description: Keep a live status pane beside this Claude Code session. Use when the user says "report status", "status?", "status report", "what's the status", or asks to see progress live; and keep posting once the pane is open. Also when starting helper agents in a session whose pane is open.
---

# agent-status: the live status pane

The user follows along in a tmux pane beside the session instead of asking
"report status". You keep it current by posting **blocks** with
`agent-status put`. Who posted (session, and helper agent) is added to the
command automatically.

## The first "report status"

1. `agent-status open`: opens the pane beside this session (it says so if
   one is already open). Outside tmux it prints a command instead: give it to
   the user.
2. Post a full status (below), shaped for what you're doing now.
3. Reply in chat in at most two lines: the headline, and that the pane is
   open.

A later "report status" in chat: answer in chat as usual, and post a fresh
status too.

## Posting

```bash
agent-status put --preset feature-dev --note "card pass done" <<'STATUS'
[
  {"type": "headline", "id": "h", "text": "Card pass done; Sites pass under way."},
  {"type": "phase", "name": "implementing", "steps": ["planning", "implementing", "review", "release"]},
  {"type": "checklist", "id": "plan", "items": [
    {"text": "Sites table grouped", "state": "done"},
    {"text": "sheet Settings panel", "state": "doing"},
    {"text": "chord card diagrams", "state": "todo"}]},
  {"type": "calls", "items": ["site marks 20 px wide so 8 fit per row"]},
  {"type": "facts", "pairs": [["branch", "fix/one-site-search"], ["pushed", "no"]]}
]
STATUS
```

- Always use a quoted heredoc (`<<'STATUS'`), so `$` and backticks stay
  literal.
- `--note` is the one line the history shows for this post: what changed.
- The blocks are the whole status: each full post replaces the last.
- **Change one block only:** give blocks an `id`, then
  `agent-status put --block plan <<'STATUS'` with one block object. Use this
  for ticking checklist items; it's the cheap way to keep the pane true.
- Change the layout whenever your kind of work changes (planning →
  implementing → reviewing → releasing; investigating → downloading). The
  pane follows; the history marks the change.

**When to post:** your phase changes; a step finishes; your current
question or guess changes; you make a call the user will notice; you start
waiting on the user; and at least every ~10 minutes of work. Not on every
tool call: the commands you run are logged for you.

## Blocks

| type | fields | for |
|---|---|---|
| `headline` | `text` | one line: where things stand |
| `phase` | `name`, `steps?`, `current?` | planning → implementing → review → release |
| `progress` | `done`, `total?`, `unit`, `eta?` | downloads, batches: `312/1040 videos · eta 25 min` |
| `checklist` | `title?`, `items: [{text, state}]` | state: `done`, `doing`, `todo`, `blocked`, `waiting-on-you` |
| `question` | `q`, `guess?`, `confidence?` | an investigation's current question and hypothesis |
| `facts` | `pairs: [[k, v]]` | branch, pushed?, run id, load |
| `calls` | `items: [text]` | decisions you made that the user will notice |
| `text` | `md` | anything else, short (`**bold**`, `- bullets`) |
| `commands` | `n?` | where to show your last n logged commands (default 5) |
| `image` | `path`, `caption` | a plot you made (shown as its caption for now) |

Any block may carry `id` (for `--block`) and `text` (a plain fallback).

## Presets: starting layouts

Use one with `--preset`, change it, or mix blocks freely.

**download**: how much is done and when it ends.

```json
[{"type": "headline", "text": "Downloading the course videos."},
 {"type": "progress", "id": "p", "done": 312, "total": 1040, "unit": "videos", "eta": "25 min"},
 {"type": "facts", "pairs": [["source", "flame_and_flow"], ["failed", "2 (retrying)"]]},
 {"type": "commands", "n": 3}]
```

**feature-dev**: the phase, the plan, the calls and what waits on the user
(the example under Posting). Add
`{"type": "checklist", "id": "you", "title": "waiting on you", "items": [...]}`
when something needs the user.

**investigation**: the question you're answering, your guess, how you're
checking.

```json
[{"type": "headline", "text": "Checking why mission_complete dropped."},
 {"type": "question", "id": "q", "q": "Why did mission_complete drop after step 40k?", "guess": "lr warmup ends there", "confidence": "low"},
 {"type": "checklist", "id": "qs", "title": "questions", "items": [
   {"text": "Is the drop in every seed?", "state": "done"},
   {"text": "Does it line up with the lr schedule?", "state": "doing"}]},
 {"type": "commands", "n": 5},
 {"type": "image", "path": "/tmp/reward_components.png", "caption": "reward components vs lr"}]
```

## Helper agents

When this session's pane is open and you start helper agents, add to each
helper's prompt: "Post your status with `agent-status put` (see the
agent-status skill) when you start, at each step, and when you finish; keep
it to a headline, a checklist and calls." Each helper gets its own section
under yours. You need not repeat their detail in your own status: summarize.
