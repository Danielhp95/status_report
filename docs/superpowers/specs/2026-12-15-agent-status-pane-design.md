# Agent status pane: design

2026-12-15

## Intent

Typing "report status" to an agent is the most common thing I do: 46 times
in the prompt history (35 in caracole, the rest in other repos,
flame_and_flow and nix_config). The answers have already settled into a
shape: a one-line headline; Done, In progress, Still to come, Then; the
calls the agent made that I'll notice; what's pushed; what's waiting on me.
The variants show what else I want: "diff against previous status report",
"how much work is left", "status on the other session".

The aim is to stop asking. Saying "report status" once opens a tmux pane
beside the session. From then on the pane keeps itself current with what I'd
otherwise have asked for.

I use it mostly to **follow along**, not to be told when to step in. What I
read there shapes what I say to the agent next ("try X", "skip that"). So the
pane has to show why the agent is doing something, not just what it is doing.

What goes in a status depends on the task, and it changes as the task
changes:

- **flame_and_flow downloads:** how many are done, and an estimated finish
  time.
- **caracole feature work:** planning, implementing, reviewing or fixing;
  which task of the plan; what each helper agent is on.
- **run-analysis:** the question it's answering and its current guess, the
  commands pulling the metrics, and later the plots it makes.

A caracole session goes from planning, to several agents implementing, to
review, to an F-Droid release. The pane's layout follows those phases.

## Goals

1. Once opened, the pane updates without me asking.
2. The current status sits at the top and takes most of the pane. History is
   a scrollable strip below it, for when I want it.
3. The agent can change the status's layout at any time as its kind of work
   changes.
4. Each helper agent gets its own section under the coordinator.
5. New items since I last looked at the pane stand out.
6. A file format and block vocabulary that is the API. Any future renderer
   (the "rex block") reads the same files.
7. It works the same in every project, set up from nix_config like the
   omnibin instructions.

## Non-goals (v1)

- **Steering from the pane.** It is read-only. I talk to the agent in its own
  pane.
- **Remote sessions or several machines.**
- **Images.** The block type is reserved in the schema, and the renderer
  shows it as a caption line. Drawing it comes in v2 (tmux already has
  `allow-passthrough on`, so kitty graphics will reach kitty).
- **Linking separate sessions**, such as caracole's "other session" working in
  its own git worktree. That's v2; `claude_sessions` already finds them.
- **An LLM watcher that summarizes transcripts.** Ruled out: it can't know
  the agent's intent.

## Anti-goals (failures even if it works)

- **Status work that slows the agent down.** The agent posts when something
  changes: a new phase, a finished step, a new question or guess, a call it
  made. It doesn't post on every tool call. Everything mechanical (commands,
  helpers starting and stopping) comes from hooks at no cost to it.
- **Noise drowning the current state.** The top section is what the agent
  chose to say. The command log is capped to a few lines.
- **A stale status that looks current.** The header always shows how long
  ago the agent last posted. Hook events keep arriving, so I can tell "busy
  but hasn't summarized" from "stopped".

## Constraints

- tmux inside kitty, on NixOS with home-manager. `focus-events` is on in
  tmux.
- `~/.claude/CLAUDE.md` is generated from
  `nix_config/home/claude-code/context.md`. Skills are linked from
  `home/claude-code/default.nix`.
- Hooks must go in the managed settings (`nix_config/nixos/claude-code.nix`,
  `/etc/claude-code/managed-settings.d/`). Claude Code rewrites
  `~/.claude/settings.json` at runtime. Changing the managed settings needs a
  system switch, which needs sudo, so the user runs it.
- `nix_config` is a public repo. It may contain the instructions, the skill
  and the hooks, but never status content: status files stay in the user's
  state directory.
- Status content may include work (employer) details. It stays local.

## Approaches

- **A. Status files; the file format is the API.** (Chosen.) Each session
  writes an append-only event log and the current block list per agent under
  a state directory. A small command posts the agent's blocks; hooks append
  the mechanical events. A pane program watches the directory and redraws.
  - *For:* nothing to keep running, and the files can be read and replayed
    by hand. A future rex block is just another reader.
  - *Against:* live updates rely on watching files, which is fine on one
    machine.
- **B. A local status service with a socket API.** Agents send blocks to it,
  and panes subscribe.
  - *For:* a cleaner API for several viewers or remote sessions.
  - *Against:* a service to keep running, and status is lost when it's down.
  - A's file layout can sit behind B's socket unchanged later, so choosing A
    now doesn't close B off.
- **Ruled out:** a Claude Code panel mod, because it draws inside Claude's
  window and not in a tmux pane. Also a watcher that only summarizes
  transcripts (see Non-goals).

## Design

### Where it lives (my call)

(Superseded: built as its own repo, ~/Projects/status_report, with no dependency on claude-sessions; it reads claude-sessions' theme.json when present.) The pane was first planned as a `claude-sessions status` command, reusing
the session discovery (`sessions.py`, `procs.py`), the helper-agent tracking
(`subagents.py`), the theme (`~/.config/claude-sessions/theme.json`) and the
Markdown rendering (`markdown.py`) the picker already has. The writer command
(`agent-status`) ships from the same package. It must stay small and fast to
start, since agents and hooks run it often.

### Storage

`$XDG_STATE_HOME/agent-status/<session-id>/` (default
`~/.local/state/agent-status/`):

- `events.jsonl`: append-only, and the source of truth.
- `current/<agent>.json`: the latest block list for each agent, for a cheap
  redraw. `main` is the session's own agent; helpers use their agent id.
  This file can always be rebuilt from the events.
- `meta.json`: cwd, title, tmux pane of the session, and the pane of its
  status view once it's open.

Sessions untouched for 14 days are pruned (my call).

### Event schema (v1)

One JSON object per line:

```json
{"v": 1, "ts": "2026-12-15T21:04:12Z", "session": "<id>", "agent": "main",
 "kind": "status", "data": {...}}
```

| kind | from | data |
|---|---|---|
| `status` | the agent, through `agent-status put` | `{"blocks": [...], "preset": "feature-dev"?, "note": "what changed"?}` |
| `command` | hook, after each tool call | `{"tool": "Bash", "summary": "<description or first line>", "ok": true}` |
| `agent_start` / `agent_stop` | hooks | `{"agent": "<id>", "label": "<subagent type / description>"}` |
| `turn_end` | Stop hook | `{}` |

Readers ignore event kinds and fields they don't know. The version goes up
only when a change breaks something.

### Block vocabulary (v1)

A status is an ordered list of blocks. Each block is `{"type": ..., ...}`
and may carry `"text"`, a plain-text fallback that any renderer can show for
a type it doesn't know.

| type | fields | example use |
|---|---|---|
| `headline` | `text` | "Card pass done; Sites pass under way." |
| `phase` | `name`, `steps?` (list), `current?` | planning → implementing → review → release |
| `progress` | `done`, `total`, `unit`, `eta?` | 312 / 1,040 videos, ~25 min |
| `checklist` | `title?`, `items: [{text, state: done/doing/todo/blocked/waiting-on-you}]` | plan tasks |
| `question` | `q`, `guess?`, `confidence?` | run-analysis's current question and hypothesis |
| `facts` | `pairs: [[k, v]]` | branch, pushed: no, laptop load 1.5 |
| `calls` | `items: [text]` | calls the agent made that I'll notice |
| `text` | `md` | anything else, in short Markdown |
| `commands` | `n?` | where to show the last n hook-logged commands |
| `image` | `path`, `caption` | reserved; v1 shows the caption |

### Presets

The skill defines three named starting layouts as block lists. The agent can
use, change or mix them:

- **download:** headline, progress, facts, commands.
- **feature-dev:** headline, phase, checklist (plan tasks), calls, facts
  (branch, pushed?), a "waiting on you" checklist.
- **investigation:** headline, question, checklist (questions answered or
  open), commands, and later image.

The run-analysis skill points at **investigation**. Caracole's agent docs point
at **feature-dev**.

### Writing: `agent-status put`

- **Input:** the blocks as JSON on stdin, with an optional `--preset` and
  `--note`. It appends a `status` event and rewrites
  `current/<agent>.json`.
- **Speed:** it must finish within 100 ms and never fail the agent's
  command. A malformed input is still logged, as a `text` block holding the
  error.
- **Requirement:** the session, and the posting agent where Claude Code makes
  that knowable, are attributed without the agent passing ids by hand.
  Candidate mechanisms, for the builder to verify:
  1. The process tree. `procs.py` already maps processes to sessions.
  2. A PreToolUse hook that sees `agent-status put` in a Bash command and
     adds `--session/--agent` from the hook input (`session_id`, and
     `agent_id` if present for helper agents) using the hook's
     updated-input.
- **Fallback:** if a helper's id can't be known automatically, the
  coordinator gives each helper a label in its prompt and the helper passes
  `--agent <label>`. The hooks' `agent_start` records the label so both are
  joined.

### Hooks (managed settings)

Hooks log for every session at all times, not only after "report status".
Then the pane can show what happened before it was opened. They append one
line and exit, with no other work:

- **PostToolUse** on all tools: one `command` event per call.
- **SubagentStart** and **SubagentStop:** `agent_start` and `agent_stop`.
- **Stop:** `turn_end`.

### Asking for it, and keeping it going

- **CLAUDE.md paragraph** (`context.md`): what "report status" means; that
  the `agent-status` skill holds the details; that once the pane is open, the
  agent keeps posting at each change without being asked; and that a
  coordinator tells its helpers to post their own status.
- **The skill:**
  - opens the pane: a tmux split beside the session's own pane
    (`$TMUX_PANE`), running `claude-sessions status <session>`, if one isn't
    already open;
  - posts the first status;
  - gives a two-line reply in chat.
- **A later "report status" asked in chat** gets a chat answer and a fresh
  post.
- **The agent's update cadence:** it posts at each change, and when nothing
  has changed it posts at least every ~10 minutes of work, with a note saying
  so. Posting is the agent's job; the pane never asks it.

### The pane: `claude-sessions status [session]`

```
caracole · feature-dev · implementing (3/5)        updated 2m ago
Card pass done; Sites and sheet pass under way.
 ✓ Sites table grouped         ▸ sheet Settings panel
 ☐ rail one-line shapes        ☐ chord card diagrams
calls: site marks 20 px wide (fit 8 per row)
branch fix/one-site-search · pushed: no · waiting on you: —
── helpers ──────────────────────────────────────────────
 ● impl-sites   editing viewer files     12:03 pytest tests/viewer
 ◦ reviewer     done: 2 findings         11:51
── history (k/j) ────────────────────────────────────────
 12:01 ★ phase → implementing (3/5)
 11:58   Card pass: suite 12,311 passed
```

- **Header:** session name, phase, and how long since the agent last posted.
- **Current status:** the main agent's blocks. This is the largest part.
- **Helpers:** one section each. A running helper shows its own headline and
  latest command. A finished one folds into a single line.
- **History:** newest first, scrollable. Each status change shows as its
  note or headline. A layout change is marked as one.
- **New items** stand out until the pane gains focus (tmux focus events),
  then dim.
- **Drawing blocks** is a pure function, `blocks × width → styled lines`,
  kept apart from the terminal code, so another renderer can reuse it or copy
  its rules.
- **Updates** come from watching the session's directory. There's no
  polling of the agent.

### Testing

- Snapshot tests of the pane from event fixtures. Use real shapes: a
  caracole status, a download, a run-analysis investigation, and a layout
  change.
- Hook scripts tested against recorded hook inputs.
- An end-to-end check in a private tmux server: a fake session posts and the
  pane redraws.

### Done when

In a caracole session, after one "report status", an hour of work shows its
phase changes, plan progress and each helper's section in the pane, without
my asking again. A run-analysis session shows its current question and guess,
and the commands that fetched its metrics.

## Calls settled after the builder check (my calls, open to correction)

1. **A hook reminds the agent to post.** A UserPromptSubmit and PostToolUse
   hook checks whether the status pane is open (`meta.json`) and when the
   agent last posted. If the last post was more than ~10 minutes ago, it adds
   one line through `additionalContext`: "the status pane is open; post an
   update if anything changed". This keeps posting going through compaction
   and long stretches of work. The pane still never asks the agent itself.
   The reminder is a core component and gets its own tests. It fires at most
   once per 10 minutes.
2. **tmux only in v1.** If the session isn't in a tmux pane (kitty window,
   Neovim terminal), the skill answers in chat and gives the command to open
   the pane by hand. The hooks still log, so nothing is lost.
3. **"Looked at" means you sent the session a message.** Items stand out
   until your next prompt to that session, which a UserPromptSubmit hook
   records. They also fade after 15 minutes. Focus on the status pane itself
   also counts.
4. **`put` replaces everything, and blocks can also be replaced one at a
   time.** A block may carry an `id`. `agent-status put --block <id>`
   replaces only that block and is logged as a `status` event with
   `"partial": true`. Ticking a checklist item then costs one small post, not
   the whole status.
5. **The pane follows the agent's tmux pane, not a session id.** A
   SessionStart hook with source `clear` or `resume` that runs in a pane
   already linked to a status view writes `"previous": "<old id>"` to the new
   session's `meta.json`. The view switches to the new directory and shows
   the old history below a divider.
6. **Which helpers get sections:**
   - Agents started with the Agent tool get their own section.
   - Each Workflow gets one section that counts its agents (busy, done) and
     shows the latest agent's headline.
   - An agent's own sub-agents fold into one line under it.
   - A helper's commands appear only in its own section, never in the main
     `commands` block.

## Left to the builder

- How the pane draws to the terminal: the toolkit, or plain ANSI. Same
  language as the rest of the repo.
- The exact hook scripts and how they reach the state directory.
- Which attribution mechanism to use, from the candidates above, after
  checking what the hook input carries.
- The exact wording of the CLAUDE.md paragraph and the skill. Keep the
  CLAUDE.md part short, like the omnibin section.
- The keys in the pane beyond scrolling.

## Decisions made while planning (2026-12-15)

- **Its own repo:** `~/Projects/status_report` (Python package
  `status_report`), standalone, with no dependency on claude-sessions. It
  reads `~/.config/claude-sessions/theme.json` for colours when that file
  exists. Wherever this document says `claude-sessions status`, read
  `agent-status view`.
- **One command, `agent-status`,** with subcommands: `put`, `hook <event>`,
  `open`, `view`, `show`, `prune`.
- **Attribution, verified on Claude Code 2.1.346:**
  - Hook input carries `agent_id` and `agent_type` for tool calls made
    inside a helper agent.
  - A PreToolUse hook's `updatedInput` can rewrite a Bash command, and
    permission checks still apply. The hook prefixes any command that
    contains `agent-status put` with
    `export AGENT_STATUS_SESSION=<id> AGENT_STATUS_AGENT=<agent>;`.
  - Fallback when those variables are absent: the session comes from the
    registry, `~/.claude/sessions/$CLAUDE_PID.json` `sessionId`. Note that
    `$CLAUDE_CODE_SESSION_ID` goes stale after `/clear`. The agent is
    `main`.
- **Helper labels** come from Claude Code's
  `<transcript dir>/<session>/subagents/agent-<id>.meta.json` `description`
  (workflow agents sit under `subagents/workflows/<wf>/`; `spawnDepth` > 1
  marks a nested agent). SubagentStart carries only `agent_type`.
