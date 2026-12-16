# agent-status v2: a Rust rewrite, from the research

2026-12-16. This document supersedes the Python v1, whose design is in
`2026-12-15-agent-status-pane-design.md`. Everything v1 got right carries
over unchanged:
- the pane exists so the user can follow along;
- the files are the API;
- hooks log the mechanical work for free;
- the agent posts the parts that need judgement;
- each helper agent gets its own section;
- the view follows `/clear` and resume.

What changes comes from the research brief,
`docs/research/2026-12-16-status-pane-research.md`.

## What changes from v1

1. **The format the agent writes.** v1 used a JSON list of blocks; v2
   uses `key: value` lines plus Markdown checklists. A post patches the
   status: only the keys sent change, and `key: -` clears one. This means:
   - there is no escaping to get wrong;
   - it costs fewer tokens;
   - ticking one item costs one line.
   
   JSON is still accepted for programs.
2. **The layout has a fixed frame.**
   - **Top:** the situation (goal, now, why, next) and the one loud state:
     needs you, or failed.
   - **Middle:** the panels for what the agent has said (progress,
     plan, investigation, agents).
   - **Bottom:** dim history and activity.
3. **Visual feedback:**
   - an eighth-block progress bar with the rate and ETA;
   - a phase pipeline;
   - the agent tree with small timeline bars;
   - a sparkline of tool calls per minute, to show the agent is alive;
   - glyph plus colour for every state;
   - a reverse-video flash on anything that changed, then a `•` marker in
     the gutter until the user has seen it.
4. **Speed:**
   - `agent-status` (put and the hooks) is a small Rust binary that
     starts in under a millisecond, against about 25 ms for v1.
   - The view uses inotify (notify) with a 50 ms debounce, and reads
     `events.jsonl` incrementally.
5. **A free plan.** When the agent uses Claude Code's own todo tool
   (TodoWrite), the hook records it, and the pane shows it as the plan
   until the agent posts one of its own.

## What the agent writes

```
agent-status <<'STATUS'
goal: Download every course video for offline use
doing: Downloading lessons, 4 at a time
why: the site throttles each connection to about 1.5 MB/s
next: verify sizes, then report
state: working                      # working | waiting | blocked | done
progress: 12/29 videos | eta: 3m
plan:
- [x] Map the site's courses
- [>] Download all lessons
- [ ] Verify every file
note: mapped 5 courses, 29 lessons
STATUS
```

### Keys

| key | kind | shown as |
|---|---|---|
| `goal` | text | the top line: what this session is for |
| `doing` | text, present progressive | the bold "now" line |
| `why` | text | a dim line under "now" |
| `next` | text | "next: …" |
| `state` | working/waiting/blocked/done | the glyph and word in the header |
| `confidence` | text, first person | shown after the hypothesis or the "now" line |
| `ask` | `question \| guess: … \| default: …` | the loud NEEDS YOU band; implies `state: waiting` until cleared |
| `progress` | `n/m unit` with optional `\| eta: …` and `\| rate: …` | a bar; the rate history becomes a sparkline |
| `phase` | `a > [b] > c` | the phase pipeline |
| `question` | text | the investigation panel |
| `hypothesis` | text | the investigation panel |
| `plan` | list of `- [x] / [>] / [ ] / [!] / [?] text` | the checklist, with done items collapsed to a count |
| `evidence` | list of `- text` | the investigation panel |
| `calls` | list of `- text` | decisions the user will notice |
| `facts` | list of `- k: v` | one dim line |
| `plots` | list of `- path — caption` | a caption line with the path |
| `note` | text | a history line only (not kept as state) |
| `done` / `now` | a prefix of a plan item | marks that item done or current, without re-sending the plan |

Other rules:
- A list key replaces the whole list. Unknown keys go into `facts`, so
  nothing the agent writes is lost.
- `#` starts a comment only at the start of a line (inline `#` is text: agents write "PR #123").
- An empty post, or one the parser can't read, is logged as a note saying
  so. The command still exits 0.

## Events (the API)

`events.jsonl` keeps the same location, but its lines are version 2:
`{"v":2,"ts","session","agent","kind","data"}`. The status of an agent is
the fold of its `status` events: each event's `data.set` merges in, and its
`data.clear` removes keys. `kind` is one of `status`, `command`,
`agent_start`, `agent_stop`, `turn_end`, `prompt` or `todo`; `todo` holds the
TodoWrite list. Version 1 lines are ignored.

## Binaries and crates

- **One Cargo package.** A library (format, store, fold, render) and two
  binaries:
  - `agent-status`: put, hook, open, show, prune. It depends only on
    serde_json and lexopt.
  - `agent-status-view`: the live pane. It uses ratatui, crossterm, notify
    and notify-debouncer-full.
- **`show`** runs the view's renderer once on a test backend and prints
  plain text, for chat answers and tests.
- **Nix:** `buildRustPackage`, with the same flake outputs as v1 (package,
  `lib.hooksWith`, `lib.contextSnippet`, the home-manager module).

## Done when

All four dogfood scenarios run through `dogfood/run.sh`, and their pane
snapshots show the goal, now and next, the right middle panel, the agents
and the activity, without the agent being told more than the skill says.
