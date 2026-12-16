# agent-status

A live status pane for Claude Code sessions. You say "report status" once,
and a tmux pane opens beside the session. It keeps itself current from then
on:
- **at the top**, the agent's own status, in whatever layout fits what it's
  doing now;
- **below that**, a section for each helper agent;
- **at the bottom**, a scrollable history in which new items stand out.

```
caracole · feature-dev · implementing            updated 2m ago
Card pass done; Sites and sheet pass under way.
planning › implementing › review › release
✓ Sites table grouped
▸ sheet Settings panel
☐ chord card diagrams
calls:
• site marks 20 px wide (fit 8 per row)
branch: fix/one-site-search · pushed: no
── helpers ─────────────────────────────────────────────────────
● impl-sites  pytest tests/viewer
◦ reviewer done
── history (k/j) ───────────────────────────────────────────────
22:07 ★ layout → feature-dev
21:22   planning
```

The design is in `docs/superpowers/specs/2026-12-15-agent-status-pane-design.md`.

## How it works

The files are the API. Each session has a directory under
`$AGENT_STATUS_DIR`, else `$XDG_STATE_HOME/agent-status`, else
`~/.local/state/agent-status`:

| file | what |
|---|---|
| `events.jsonl` | append-only, one event per line: `{"v":1,"ts","session","agent","kind","data"}` |
| `current/<agent>.json` | the latest blocks of each agent (`main` is the session's own) |
| `meta.json` | cwd, transcript, tmux pane, view pane, last post and reminder times |
| `view.alive` | the running view's heartbeat |

**Event kinds:**
- `status`: blocks, preset, note and partial;
- `command`: one per tool call, from a hook;
- `agent_start` and `agent_stop`;
- `turn_end`;
- `prompt`, which marks what the user has seen.

Readers skip kinds and fields they don't know. Any other renderer can read
these files. The block vocabulary is in `skill/SKILL.md`.

Three things write to these files:
- **The agent** posts blocks with `agent-status put` (JSON on stdin).
- **Claude Code hooks** (`agent-status hook <Event>`) log commands and
  helper agents starting and stopping. They also add the session and agent
  ids to every `agent-status` command the agent runs.
- **A reminder:** when the pane is open and the agent hasn't posted for 10
  minutes, a hook puts a reminder in its context.

## Commands

| command | does |
|---|---|
| `agent-status put [--preset P] [--note N] [--block ID]` | post this agent's status |
| `agent-status open` | open the pane beside this session (tmux; exit 3 outside it) |
| `agent-status view [SESSION]` | the live view (`j`/`k` scroll, `g` top, `q` quit) |
| `agent-status show [SESSION] [--width N] [--height N]` | print it once as plain text |
| `agent-status hook <Event>` | the Claude Code hook handler |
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

## Developing

```sh
nix develop
python -m unittest discover -s tests -t .
flake8 --ignore E501,W503 status_report tests
nix build      # runs both
```
