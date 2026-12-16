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
| `meta.json` | cwd, transcript, tmux and view panes, last post, reminder and seen times, previous/next conversation |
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
| `agent-status open` | open the pane beside this session (tmux; exits 3 outside it) |
| `agent-status show [SESSION] [-w N] [-H N] [--classic]` | print it once as plain text |
| `agent-status snapshot [SESSION]` | the view model as JSON (what the Go view draws) |
| `agent-status-view [SESSION]` | the live view (`j`/`k` scroll, `g` top, `r` reload, `q` quit) |
| `agent-status-view-go [SESSION]` | the same pane in Bubble Tea + Lip Gloss + Bubbles |
| `agent-status hook <Event>` | the Claude Code hook handler; never fails |
| `agent-status prune [--days 14]` | remove old sessions |

## Installing (Nix)

```nix
inputs.agent-status.url = "git+file:///home/dani/Projects/status_report";
# home-manager: the package and the skill
imports = [ inputs.agent-status.homeManagerModules.default ];
programs.agent-status.enable = true;
# CLAUDE.md:          inputs.agent-status.lib.contextSnippet
# managed settings:   hooks = inputs.agent-status.lib.hooksWith <the package>;
```

Colours come from `~/.config/claude-sessions/theme.json` when it exists.

## Shaping the pane

You can tell the agent how you want the pane: "keep the test count on top",
"hide the activity list", "track GPU memory while it trains". The skill turns that
into two keys it posts, plus keys of its own:

```
tests:
- [x] 41/43 passing
- [!] read_partial flaky
show: tests, plan        # first under the now card, last to shrink; own keys get a panel
hide: activity           # not drawn
```

That lasts for the session. For every session (`"from now on…"`), the agent saves
it with `agent-status prefs <<'L' … L` to `~/.config/agent-status/layout`. A
session's own `show`/`hide` win over the saved ones.

## Three views

The view `open` starts comes from `programs.agent-status.view` (or
`AGENT_STATUS_VIEW` for one session):

| view | what | look |
|---|---|---|
| `gloss` (default) | Rust + ratatui | Lip Gloss style: status pill, rounded cards, gradient bar, accent-ruled sections |
| `go` | Go + Bubble Tea v2, Lip Gloss v2, Bubbles | every section a titled card; the bar glides on a spring |
| `classic` | Rust + ratatui | the first v2 look: dense, rules instead of boxes |

All three draw the same view model (`src/viewmodel.rs`; the Go view reads it
from `agent-status snapshot`) and shrink the same way when the pane is short.

To compare them on a recorded session:

```sh
dogfood/compare.sh <dogfood run dir> [speed]   # replay, all three side by side
tmux -L as-compare attach
```

## Developing

```sh
nix develop -c cargo test
nix build                       # runs the tests too
dogfood/run.sh feature sonnet   # a real session; snapshots of the pane
dogfood/digest.py <run dir>     # what the agents posted; distinct frames
dogfood/replay.py <run> <state> # replay a run's events live into a state dir
dogfood/ansi2html.py out.html "title" pane.ansi …   # tmux captures side by side, for screenshots
(cd go && CGO_ENABLED=0 go test ./...)               # the Go view
```
