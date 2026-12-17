# agent-status

A live status pane for Claude Code sessions. Say "report status" once, and a
tmux pane opens beside the session and keeps itself current from then on:

```
⠼ working  caracole · 4m                                  posted 12s ago
goal Add search and a keys histogram to songbook
▶ Reviewing both helpers' work
  ↳ Run all tests and try the commands · 3s
  why both lanes reported done
  next → final report
● plan ━ ● build ━ ◉ review ━ ○ ship
─ PLAN ──────────────────────────────────────────────────────── 4/5 ─
✓ 4 done · last: keys + README helper
▶ Review and run all tests
─ AGENTS ─────────────────────────────────────────── 1 running · 1 done ─
├─▶ search lane                                      2/3 ░░░░▓▓▓▓ 1m
│   Checking real queries for false positives
└─✓ keys + README  finished; 5 tests pass took 11s
─ ACTIVITY ─────────────────────────────────────────────────────────────
  ▂ ▅█▃ ▂▅  27 tool calls, last 4m · ✗ 1 failed
  3s   Run all tests and try the commands
─ HISTORY ──────────────────────────────────────────────────────── j/k ─
•  12s ✓ keys + README helper
   1m search lane: failed: pytest tests/test_search.py (Exit code 1)
```

- **The frame is fixed.** At the top is the situation: goal, what the agent
  is doing now and why, what's next, and the one loud state, NEEDS YOU.
- **In the middle** are panels that appear when the agent has something for
  them: a progress bar with its rate and ETA, the phase, the plan, an
  investigation (question, hypothesis, evidence), the helper agents, and a
  log the pane watches.
- **At the bottom** are the activity and the history. New items are flagged
  until you look, by focusing the pane or sending a prompt.

The research behind the layout, the copy and the colours is in
`docs/research/2026-12-16-status-pane-research.md`. The design is in
`docs/superpowers/specs/2026-12-16-agent-status-v2-rust-design.md`, and what
the dogfood sessions taught is in `docs/dogfood/`.

## What the agent writes

```bash
agent-status <<'STATUS'
doing: Downloading lessons, 4 at a time
progress: 12/29 videos
done: Map the site
STATUS
```

These are `key: value` lines, plus `- item` lists. A post is a patch: only
the keys sent change, and `key: -` clears one. JSON objects are accepted
too. The keys are listed in `skill/SKILL.md`.

## How it works

The files are the API. Each session has a directory under
`$AGENT_STATUS_DIR`, else `$XDG_STATE_HOME/agent-status`, else
`~/.local/state/agent-status`:

| file | what |
|---|---|
| `events.jsonl` | append-only, one event per line: `{"v":2,"ts","session","agent","kind","data"}` |
| `meta.json` | cwd, transcript, tmux and view panes, last post, reminder, ask (`asked_at`, `ask_pending`, `ask_watch`) and seen times, previous/next conversation |
| `view.alive` | the running view's heartbeat |

**Event kinds:**
- `status`, a patch: `{set, clear, note, done, start}`;
- `command`, one per tool call;
- `todo`, Claude Code's todo list;
- `agent_start`, `agent_stop` and `agent_label`;
- `turn_end`;
- `prompt`.

An agent's status is the fold of its `status` patches.

**Who writes:**
- **The agent posts** with `agent-status`.
- **Hooks log the rest:** tool calls, failures, todos, helpers starting and
  stopping, turns. They also tag every `agent-status` command with the
  session and agent ids.
- **`open` asks the session:** when the user opens the pane from outside
  Claude Code (a tmux key), `open` writes the session's `ask` file. The
  session watches it (`watchPaths`), and its `FileChanged` hook
  (`asyncRewake`) wakes it, even when idle, to load the skill and post a full
  status. Nothing is typed into the pane. It isn't asked if it posted, or was
  asked, in the last 10 minutes. A session that isn't watching (started before
  the hooks were installed) gets the same text at its next step.
- **Finding the session in a pane:** every hook writes `pid-<CLAUDE_PID>` in
  the state directory, holding the session id.
- **A reminder:** when the pane is open and a post is 10 minutes overdue, a
  hook adds a reminder to the agent's context.

**Speed:**
- A hook takes about 0.5 ms.
- The view redraws about 50 ms after a write. It watches with inotify and
  reads `events.jsonl` incrementally.

## Commands

| command | does |
|---|---|
| `agent-status` (stdin) | post this agent's status |
| `agent-status open [--ask\|--no-ask]` | open the pane beside this session (tmux; exits 3 outside it). Run from outside Claude Code (a tmux key) or with `--ask`, it also asks the session for a full status |
| `agent-status show [SESSION] [-w N] [-H N] [--classic]` | print it once as plain text |
| `agent-status snapshot [SESSION]` | the view model as JSON (for other views) |
| `agent-status-view [SESSION]` | the live view (`j`/`k` scroll, `g` top, `r` reload, `q` quit) |
| `agent-status hook <Event>` | the Claude Code hook handler; never fails |
| `agent-status prune [--days 14]` | remove old sessions |
| `agent-status prefs` / `template [NAME]` | the lasting layout; saved panel sets |

## Installing (Nix)

```nix
inputs.agent-status.url = "github:Danielhp95/status_report";
# home-manager: the package and the skill
imports = [ inputs.agent-status.homeManagerModules.default ];
programs.agent-status.enable = true;
# CLAUDE.md:          inputs.agent-status.lib.contextSnippet
# managed settings:   hooks = inputs.agent-status.lib.hooksWith <the package>;
```

Colours come from `~/.config/claude-sessions/theme.json` when it exists.

## Shaping the pane

Each agent shapes the pane for its task with **panels**: declared once, then
updated by id. A training run gets a loss chart, a download a bar per file, a UI
task the look it's aiming for:

```
panel look: image ~/shots/target-390.png "the look I'm going for"
panel pick: options a=q4-a.png b=q4-b.png c=q4-c.png "which header?"
panel loss: chart rows=6
loss: train=0.412 val=0.530      # each post appends a point
panel files: bars
files: model.bin 40%, tokenizer.json 3/3
layout: now + plan | look; loss  # rows ; columns | stacked +
```

Kinds: `image` (`compare`, `options`), `chart`, `bars`, `kv`, `table`,
`checklist`, `tail`, `text`. Helpers' panels appear as `<helper> · <title>`.
`put` reports what it can't draw (missing file, not a PNG, unknown kind).

**Pictures** use kitty's graphics protocol with Unicode placeholders: kitty reads
the PNG from disk itself (`t=f`), and the pane prints placeholder cells where
it goes, so pictures survive tmux pane switches and scrolling. Inside tmux this
needs `allow-passthrough on`. Elsewhere, and in `show`, a picture is a line with
its path. `AGENT_STATUS_IMAGES=off|kitty` overrides the detection. A redrawn
file (same path, new mtime) is sent again.

You can also tell the agent how you want the pane: "keep the test count on top",
"hide the activity list", "track GPU memory while it trains". It posts
`layout:`, `show: tests, plan` (first, last to shrink) or `hide: activity`. That
lasts for the session. For every session (`"from now on…"`), the agent saves it
with `agent-status prefs <<'L' … L` to `~/.config/agent-status/layout`; a set of
panels for a kind of task goes in a template (`agent-status template NAME <<'T'
… T`, loaded with `use: NAME`). A session's own keys win over the saved ones.

## Two looks

The look `open` starts comes from `programs.agent-status.view` (or
`AGENT_STATUS_VIEW` for one session):

| look | what |
|---|---|
| `gloss` (default) | Lip Gloss style: status pill, rounded cards, gradient bar, accent-ruled sections |
| `classic` | the first v2 look: dense, rules instead of boxes |

Both draw the same view model (`src/viewmodel.rs`) and shrink the same way
when the pane is short.

To compare them on a recorded session:

```sh
dogfood/compare.sh <dogfood run dir> [speed]   # replay, both side by side
tmux -L as-compare attach
```

## Developing

The layers, the view model contract other front ends read, and where a new panel
kind, picture protocol or host goes: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

```sh
nix develop -c cargo test
nix build                       # runs the tests too
dogfood/run.sh feature sonnet   # a real session; snapshots of the pane
dogfood/digest.py <run dir>     # what the agents posted; distinct frames
dogfood/replay.py <run> <state> # replay a run's events live into a state dir
dogfood/ansi2html.py out.html "title" pane.ansi …   # tmux captures side by side, for screenshots
```
