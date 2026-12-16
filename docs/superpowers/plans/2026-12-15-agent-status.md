# Agent Status Pane Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `agent-status`. After one "report status", a Claude Code
session gets a tmux pane beside it. The pane follows along live: the agent's
own block-based status at the top, each helper agent's section, and a
scrollable history below.

**Architecture:** The files are the API.
- **Writers:** hooks (`agent-status hook <event>`) and the agent
  (`agent-status put`) append to
  `$STATE/agent-status/<session>/events.jsonl`. They also keep
  `current/<agent>.json` and `meta.json` up to date.
- **Reader:** `agent-status view` is a pure-render pipeline
  (`model.load` → `render.view_lines`) with a thin ANSI terminal loop that
  polls file modification times.
- **Instructions:** a skill and a short CLAUDE.md snippet teach the agent.
  The nix module installs the package and skill, and exports the
  hooks JSON for nix_config's managed settings.

**Tech Stack:** Python ≥ 3.11, standard library only (no runtime
dependencies). Tests use `unittest`, plus flake8. The package is built with
Nix (`buildPythonApplication`), and installed through a home-manager module.

**Spec:** `docs/superpowers/specs/2026-12-15-agent-status-pane-design.md`
(including its "Decisions made while planning" section).

## Global Constraints

- **State directory:** `$AGENT_STATUS_DIR`, else `$XDG_STATE_HOME/agent-status`,
  else `~/.local/state/agent-status`.
- **Event line:** `{"v": 1, "ts": <ISO-8601 UTC, seconds, "Z">, "session",
  "agent", "kind", "data"}`. The main agent is named `"main"`.
- **Event kinds:** `status`, `command`, `agent_start`, `agent_stop`,
  `turn_end`, `prompt`. Readers skip unknown kinds and fields.
- **Block types:** `headline`, `phase`, `progress`, `checklist`, `question`,
  `facts`, `calls`, `text`, `commands`, `image`.
  - Any block may carry `id` and `text`, the plain-text fallback.
  - A checklist item's state is one of `done`, `doing`, `todo`, `blocked`,
    `waiting-on-you`.
- **Hooks never fail Claude:**
  - every `agent-status hook …` exits 0 and catches every exception;
  - stdout is empty unless it is the documented hook JSON;
  - the work is one append and a few small file writes.
- **`put` speed and failure:** it finishes within 100 ms. Malformed input is
  logged as a `text` block holding the error, and `put` exits 0.
- **Reminder:** fires only when the view is alive (heartbeat younger than
  10 s) and that agent's last post is more than 600 s old. It fires at most
  once per 600 s per agent.
- **Seen:** items stand out until the session's next `prompt` event or the
  view gaining focus, and for at most 900 s.
- **Retention:** prune session directories untouched for 14 days.
- **Clear and resume:** after `/clear` or a resume, the view follows its tmux
  pane to the new session. The old history stays below a divider.
- **Helpers:** each Agent-tool helper gets its own section. Each Workflow gets
  one section, and nested agents (`spawnDepth` > 1) fold into one line.
  Helpers' commands never appear in the main `commands` block.
- **Out of v1:** image drawing (show the caption line), and non-tmux hosts
  (`open` prints the command and exits 3).

## Review Focus

1. **A large status or many events:** a 5,000-line `events.jsonl` or a
   200-item checklist. The view stays responsive and history scrolls. Pin it
   in Task 4: `test_view_lines_large_history_is_fast`.
2. **A narrow pane (width 30) and wide glyphs or emoji in text:** lines never
   exceed the width, and nothing is cut mid-escape. Pin it in Task 3:
   `test_blocks_never_exceed_width`.
3. **A torn or garbage line in events.jsonl** (a hook killed mid-write): it is
   skipped and everything else renders. Pin it in Task 1:
   `test_read_events_skips_bad_lines`.
4. **`agent-status put` with no attribution environment and no registry**
   (a manual run in a shell): it exits 2 with a one-line message and writes
   nothing. Pin it in Task 2: `test_put_without_session_exits_2`.
5. **A command already containing `export` or heredocs, rewritten by
   PreToolUse:** the prefix is a separate statement, so the original command
   runs unchanged. Pin it in Task 5: `test_pre_tool_prefix_preserves_heredoc`.

---

## File Structure

```
status_report/
  __init__.py      __version__ = "0.1.0"
  store.py         paths, append_event, read_events, current/meta read+write, heartbeat, prune
  blocks.py        normalize_blocks, merge_block, tool_summary
  put.py           `put`: parse stdin+flags, resolve session/agent, write
  model.py         load(session) -> View state (main, helpers, history, header facts)
  render.py        pure: block_lines, view_lines (styled segments), width helpers
  term.py          theme → ANSI, alt screen loop, keys, focus events, follow-on-clear
  hooks.py         one handler per hook event; JSON in → optional JSON out
  pane.py          `open`: tmux split beside $TMUX_PANE, single-instance
  cli.py           argparse dispatch: put | hook | open | view | show | prune
skill/SKILL.md     the agent-status skill (presets, when to post)
nix/context.md     CLAUDE.md snippet
nix/hooks.json     the hooks block for managed settings
nix/package.nix, nix/module.nix, flake.nix, pyproject.toml, README.md
tests/test_*.py    one per module; tests/fixtures/*.jsonl
```

---

### Task 1: Package skeleton and the store

**Files:** create `pyproject.toml`, `flake.nix`, `nix/package.nix`,
`status_report/__init__.py`, `status_report/store.py`,
`tests/test_store.py`, `.gitignore`, `README.md` (a stub).

**Interfaces (produces):**
- `state_root() -> Path`
- `session_dir(session: str) -> Path`
- `now_iso() -> str`
- `append_event(session, agent, kind, data: dict, ts: str|None=None) -> dict`
  appends one line with a single `os.write` on an `O_APPEND` fd, and returns
  the event.
- `read_events(session) -> list[dict]` skips lines that aren't JSON objects
  and events with an unknown `v`.
- `read_current(session, agent) -> dict|None` and
  `write_current(session, agent, obj)`, written atomically (tmp file +
  `os.replace`).
- `read_meta(session) -> dict` and `update_meta(session, **fields) -> dict`
  (read, merge, atomic write).
- `touch_heartbeat(session)` and `view_alive(session, max_age=10.0) -> bool`,
  using the file `view.alive`.
- `list_sessions() -> list[str]`
- `prune(max_age_days=14) -> list[str]`

- [ ] **Step 1: Write failing tests:**
  - `test_append_and_read_roundtrip` (two events back in order, with `v==1`
    and the given fields);
  - `test_read_events_skips_bad_lines` (write `{"v":1,...}\n{garbage\n[1]\n`
    plus a valid line; 2 events come back);
  - `test_state_root_env_precedence` (`AGENT_STATUS_DIR` beats
    `XDG_STATE_HOME`);
  - `test_update_meta_merges`;
  - `test_view_alive_ages_out` (set the mtime 11 s back → False);
  - `test_prune_removes_old_sessions_only`.
  
  Every test sets `AGENT_STATUS_DIR` to a temporary directory.
- [ ] **Step 2: Run them and confirm they fail.**
  Run: `python -m unittest tests.test_store -v`
  Expected: ImportError.
- [ ] **Step 3: Implement `store.py`, the stdlib packaging and the flake.**
  - `pyproject.toml` declares `[project.scripts] agent-status = "status_report.cli:main"`.
  - `nix/package.nix` is modelled on claude-sessions': `buildPythonApplication`,
    with checkPhase
    `python -m unittest discover -s tests -v && flake8 --ignore E501,W503 status_report tests`.
  - The flake outputs `packages.default`, `checks.default` and
    `devShells.default` (python3 with flake8).
  - `cli.py` is a stub `main()` until Task 2.
- [ ] **Step 4: Run the tests and confirm they pass.**
  Run: `python -m unittest tests.test_store -v`
  Expected: all pass.
- [ ] **Step 5: Commit.** Message: `feat: event store`.

### Task 2: Blocks and `agent-status put`

**Files:** create `status_report/blocks.py`, `status_report/put.py`,
`status_report/cli.py`, `tests/test_blocks.py` and `tests/test_put.py`.

**Interfaces:**
- **Consumes:** store (Task 1).
- **Produces:**
  - `normalize_blocks(raw) -> list[dict]`. A non-list, or a list item that
    isn't a dict with a str `type`, becomes
    `{"type":"text","md":"⚠ bad status: <reason>"}`. Unknown types are kept.
  - `merge_block(blocks: list, block: dict) -> list` replaces the block with
    the same `id`, or appends it.
  - `resolve_target(env: dict) -> tuple[str, str] | None` returns
    `(session, agent)`:
    1. `AGENT_STATUS_SESSION` and `AGENT_STATUS_AGENT` (agent defaults to
       `main`);
    2. otherwise `~/.claude/sessions/$CLAUDE_PID.json` `sessionId`, with
       agent `main`. The registry directory can be overridden with
       `AGENT_STATUS_REGISTRY` for tests;
    3. otherwise None.
  - `put(argv, stdin_text, env) -> int`.
    - **Flags:** `--preset P`, `--note N`, `--block ID`.
    - **Input:** stdin is either a list of blocks or
      `{"blocks", "preset"?, "note"?}`. With `--block`, stdin is one block
      object, which gets `id=ID` and is merged into the current blocks.
    - **Writes:** a `status` event,
      `data = {"blocks": <full blocks after the merge>, "preset", "note", "partial": bool}`.
      Then `write_current(session, agent, {"ts", "blocks", "preset"})` and
      `update_meta(last_post_<agent>=ts)`.
    - **Exit codes:** 0, or 2 when the target can't be resolved; in that case
      it prints `agent-status: no session (run inside Claude Code)` to stderr.

- [ ] **Step 1: Write failing tests:**
  - `test_normalize_bad_input_becomes_text_block`;
  - `test_merge_block_replaces_by_id`;
  - `test_put_full_status_writes_event_and_current`;
  - `test_put_partial_block_merges` (put three blocks, then `--block plan`
    with a new checklist; current holds three blocks and the checklist is
    replaced);
  - `test_put_malformed_json_logs_text_block_exit_0`;
  - `test_put_resolves_session_from_registry` (a fake registry dir holding
    `{pid}.json`);
  - `test_put_without_session_exits_2` (nothing written under the state root);
  - `test_put_is_fast` (100 puts, median under 100 ms, measured in-process
    without Python start-up).
- [ ] **Step 2: Run them and confirm they fail.**
  Run: `python -m unittest tests.test_blocks tests.test_put -v`
- [ ] **Step 3: Implement it.** `cli.main()` dispatches `put` to `put.put`,
  passing `sys.stdin.read()` and `os.environ`.
- [ ] **Step 4: Run them and confirm they pass.**
- [ ] **Step 5: Commit.** Message: `feat: agent-status put`.

### Task 3: Rendering blocks

**Files:** create `status_report/render.py` and `tests/test_render.py`.

**Interfaces:**
- **Produces:**
  - A line is a `list[tuple[str, str]]` of (style, text) segments. Styles:
    `fg`, `dim`, `bold`, `accent`, `gold`, `sage`, `error`, `new`.
  - `cell_width(s) -> int`: East Asian Wide/Fullwidth characters and emoji
    count 2, combining marks 0.
  - `fit(line, width) -> line`: truncates to `width` cells, ending in `…`.
  - `wrap(text, width, style) -> list[line]`
  - `block_lines(block, width, commands: list[dict]) -> list[line]`, where
    `commands` are this agent's `command` events, newest last.

**Rendering rules:**

| type | shape |
|---|---|
| headline | wrapped, `bold` |
| phase | `steps` joined by ` › `, current in `accent`, others `dim`; no steps → `phase: <name>` |
| progress | `██████░░░░ 312/1040 videos · eta 25 min`. The bar is `min(30, width-30)` cells wide, at least 5. A missing total shows `312 videos`. |
| checklist | optional `dim` title, then one item per line: `✓` sage done, `▸` accent doing, `☐` dim todo, `✗` error blocked, `?` gold waiting-on-you |
| question | `Q: <q>` bold; `   guess: <guess> (<confidence>)` in fg |
| facts | `k: v` pairs joined by ` · `, wrapped |
| calls | `calls:` dim, then `• item` lines |
| text | line by line: `**x**` → bold segment, `- ` stays a bullet, wrapped |
| commands | the last `n` (default 5) commands: `HH:MM summary` dim, failures in `error` |
| image | `▣ <caption>` with the path dim |
| unknown | `block["text"]` dim if present, else compact JSON dim, truncated |

- [ ] **Step 1: Write failing tests:**
  - one test per row of the table, asserting the joined text and the key
    styles (for example, a checklist `doing` item's first segment is
    `("accent","▸ ")`);
  - `test_blocks_never_exceed_width`: every block type, with emoji and CJK
    text, at widths 30, 50 and 120; every line's `cell_width` ≤ width.
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement `render.py`'s block functions.**
- [ ] **Step 4: Run them and confirm they pass.**
- [ ] **Step 5: Commit.** Message: `feat: block rendering`.

### Task 4: The view model and full-view layout

**Files:** create `status_report/model.py`; modify `status_report/render.py`;
create `tests/test_model.py`, `tests/fixtures/caracole.jsonl`,
`tests/fixtures/download.jsonl` and `tests/fixtures/investigation.jsonl`.

**Interfaces:**
- **Produces:**
  - `load(session, now: float|None=None) -> View`, a dataclass. Field `main`
    is an `AgentView` dataclass with fields `agent, label, blocks, preset,
    last_post: str|None, commands`.
  - `View` also holds:
    - `session`, `title` (the cwd's basename, else the short session id);
    - `helpers: list[HelperView]`, where `HelperView` has `agent, label,
      running: bool, headline: str|None, last_command, group: str|None`, and
      `kind` is one of `agent`, `workflow` or `nested`;
    - `history: list[HistoryItem]`, newest first; `HistoryItem` has
      `ts, agent, text, is_new: bool` and `kind`, one of `status`, `layout`,
      `agent` or `divider`;
    - `seen_ts: str|None`.
  - `render.view_lines(view: View, width, height, scroll: int, now: float) -> list[line]`
    returns exactly `height` lines.
  - **Helper labels:**
    - The label comes from `<transcript dir>/<session>/subagents/**/agent-<id>.meta.json`
      `description`, where the transcript path is in `meta.json`'s
      `transcript`. Otherwise it is the `agent_type` from the
      `agent_start` event.
    - A meta found under `workflows/<wf>/` gives `group=<wf>`.
    - A meta with `spawnDepth` > 1 gives `kind="nested"`.
- **Rules:**
  - **History** entries:
    - one per `status` event: its `note`, else its headline;
    - a `layout` entry when the set of block types differs from the
      previous status of that agent;
    - one `agent` entry per helper start or stop.
  - **`is_new`:** `ts` is later than `seen_ts` and less than 900 s old.
    `seen_ts` is the later of the last `prompt` event and `meta.seen_at`.
  - **Previous session:** `meta.previous` adds the previous session's history
    after a `divider` item.
  - **Layout:**
    1. A header line:
       `<title> · <preset> · <phase name>   updated <Nm|Ns> ago`. With no
       post yet, it ends `no status yet`. Then the main agent's block lines.
    2. A `── helpers ──` section, only if there are helpers:
       - each running `agent` helper gets one line,
         `● <label>  <headline or last command>`;
       - each workflow group gets one line, `◆ <wf label> n running · m done`;
       - finished helpers get one `◦ <label> done` line each, folded into
         `◦ k finished` if more than 3;
       - nested helpers get one line, `· n nested`.
    3. A `── history (k/j) ──` section filling the remaining rows, offset by
       `scroll`. New items get the `new` style and a `★` mark.
    - The main section is capped at `height - 4` rows.

- [ ] **Step 1: Write fixtures and failing tests.** Fixtures are hand-written
  event logs in the spec's three shapes, plus a layout change in caracole.
  Tests:
  - `test_load_caracole_main_and_helpers` (two running helpers, one finished;
    labels from a fake subagents dir);
  - `test_layout_change_marked`;
  - `test_is_new_until_prompt`;
  - `test_previous_session_divider`;
  - `test_view_lines_exact_height` (heights 10 and 40);
  - `test_header_updated_ago`;
  - `test_workflow_helpers_grouped`;
  - `test_view_lines_large_history_is_fast` (5,000 events: `load` plus
    `view_lines` under 300 ms).
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement it.**
- [ ] **Step 4: Run them and confirm they pass.**
- [ ] **Step 5: Commit.** Message: `feat: view model and layout`.

### Task 5: Hooks

**Files:** create `status_report/hooks.py`, `tests/test_hooks.py`,
`tests/fixtures/hook_inputs/*.json` (recorded from Claude Code 2.1.346; the
shapes are in the spec's planning notes) and `nix/hooks.json`.

**Interfaces:**
- **Consumes:** store, `blocks.tool_summary`.
- **Produces:**
  - `handle(event_name: str, payload: dict, env: dict, now: float) -> dict|None`
    returns the JSON for stdout, or None. `cli` routes `hook <event>` to it,
    reads stdin, catches everything and exits 0.
  - `tool_summary(tool_name, tool_input, tool_response) -> tuple[str, bool]`
    lives in `blocks.py`:
    - Bash: `description`, else the command's first line, at most 120
      characters;
    - Read, Edit and Write: `<Tool> <basename of file_path>`;
    - Agent: `Agent: <description>`;
    - Grep and Glob: `<Tool> <pattern>`;
    - WebFetch and WebSearch: the url or query;
    - otherwise the tool name.
    - The ok flag is False when the response is a dict with `is_error` true
      or `interrupted` true.
- **Every handler** first calls `update_meta` only when meta lacks these keys:
  `cwd`, `transcript` (the `transcript_path`) and `tmux_pane`
  (`env["TMUX_PANE"]`).
- **Event behaviour:**

| event | action | output |
|---|---|---|
| PreToolUse (matcher `Bash`) | if `"agent-status put"` is in `tool_input.command`, prefix `export AGENT_STATUS_SESSION=<sid> AGENT_STATUS_AGENT=<agent_id or main>;\n` | `{"hookSpecificOutput":{"hookEventName":"PreToolUse","updatedInput":{...tool_input, "command": new}}}`, else None |
| PostToolUse | append `command` `{tool, summary, ok}`, with agent `agent_id or main`. Skip `SubagentHandback`, and Bash commands containing `agent-status`. Then the reminder check (Global Constraints). | if reminding: `{"hookSpecificOutput":{"hookEventName":"PostToolUse","additionalContext":"The status pane for this session is open and your last status post was N min ago. If anything changed, post an update with agent-status put (see the agent-status skill)."}}` and `update_meta(last_nudge_<agent>=now)` |
| SubagentStart | `agent_start` `{agent: agent_id, agent_type}` | None |
| SubagentStop | `agent_stop` `{agent: agent_id}` | None |
| Stop | `turn_end` | None |
| UserPromptSubmit | `prompt` `{}` (no text) | None |
| SessionStart, source `clear` or `resume` | find another session whose meta `tmux_pane` == `TMUX_PANE` and `view_alive`; set `previous=<old>` on the new meta and `next=<new>` on the old one | None |

- **`nix/hooks.json`:** the `hooks` object for managed settings. Each event
  gets `[{ "matcher": "" | "Bash", "hooks": [{"type": "command", "command": "agent-status hook <Event>"}]}]`,
  and every hook has `timeout: 5`.

- [ ] **Step 1: Write failing tests.** Drive each table row with a recorded
  payload. Also:
  - `test_pre_tool_prefix_preserves_heredoc` (a command with `<<'EOF'` keeps
    its exact bytes after the prefix line);
  - `test_nudge_only_when_view_alive_and_stale`;
  - `test_nudge_rate_limited`;
  - `test_hook_cli_never_raises` (garbage stdin → exit 0, empty stdout);
  - `test_session_start_clear_links_previous`.
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement it.**
- [ ] **Step 4: Run them and confirm they pass.**
- [ ] **Step 5: Commit.** Message: `feat: claude code hooks`.

### Task 6: Terminal view, `show`, `open`, `prune`

**Files:** create `status_report/term.py`, `status_report/pane.py` and
`tests/test_term.py`; modify `status_report/cli.py`.

**Interfaces:**
- **Consumes:** `model.load` and `render.view_lines`.
- **Produces:**
  - `ansi(line, theme) -> str`, using truecolor SGR.
    - **Theme keys:** `fg`, `fgDim`, `accent`, `gold`, `sage` and `error`
      from `~/.config/claude-sessions/theme.json`. The defaults are that
      file's current values.
    - `new` is `accent` + bold. `bold` is fg + SGR 1.
  - `run_view(session, tty_in, tty_out)` runs the view loop:
    - **Screen:** alternate screen, hidden cursor, cbreak mode via `tty`
      and `termios`.
    - **Updates:** every 0.5 s it checks the session dir's events.jsonl
      size and mtime, and `meta.next`. If `next` is set, it switches to
      that session.
    - **Redraw:** on a change or SIGWINCH it redraws the full screen. It
      calls `touch_heartbeat` every 2 s.
    - **Keys:** `j`/`k` scroll history, `g` goes to the top, `q` quits.
    - **Focus:** `\x1b[?1004h` turns focus reporting on. On `\x1b[I` it
      calls `update_meta(seen_at=now_iso())`.
    - **Exit:** restores the terminal, including on exceptions.
  - The CLI subcommands:
    - `view [SESSION]`: defaults to the newest session whose meta
      `tmux_pane` matches `--pane`, else the most recently modified session.
    - `show [SESSION] [--width N --height N]`: prints `view_lines` as plain
      text, without colour, once.
    - `open`: `pane.open_pane(env) -> int`.
    - `prune`
  - `pane.open_pane(env)`:
    - With no `TMUX_PANE`, it prints
      `not in tmux; run: agent-status view <session>` and returns 3.
    - If meta `view_pane` is set and `tmux display -p -t <pane> '#{pane_id}'`
      succeeds, it returns 0 ("already open").
    - Otherwise it runs
      `tmux split-window -h -d -l 42% -t $TMUX_PANE -P -F '#{pane_id}' agent-status view <session>`,
      saves `view_pane`, and returns 0.
    - The session comes from `put.resolve_target`.

- [ ] **Step 1: Write failing tests:**
  - `test_ansi_uses_theme_colours`;
  - `test_show_prints_fixture` (the caracole fixture at width 60 contains its
    headline and `── helpers`);
  - `test_open_without_tmux_returns_3`;
  - `test_open_reuses_live_pane` (tmux is a fake on PATH, a script that
    echoes `%5` and logs its argv).
- [ ] **Step 2: Run them and confirm they fail.**
- [ ] **Step 3: Implement it.**
- [ ] **Step 4: Run them and confirm they pass.**
- [ ] **Step 5: End-to-end check in a private tmux server.**
  1. Start `tmux -L agent-status-test new -d`.
  2. Inside it, with `AGENT_STATUS_DIR` set to a temp dir and a fake
     registry, run `agent-status open`.
  3. Run `agent-status put` with a headline; `tmux capture-pane` shows it
     within 1 s.
  4. Put a different layout; the capture changes.
  5. Kill the server.
- [ ] **Step 6: Commit.** Message: `feat: status view, open, show`.

### Task 7: Skill, CLAUDE.md snippet, home-manager module, README

**Files:** create `skill/SKILL.md`, `nix/context.md` and `nix/module.nix`;
modify `flake.nix` and `README.md`.

**Content decisions:**
- **`nix/context.md`** (at most 12 lines, in the omnibin section's style):
  - when the user says "report status" (or "status?"), use the agent-status
    skill: it opens the pane once and posts a status;
  - after that, keep posting on every change without being asked;
  - a coordinator tells each helper it starts to post its own status with
    `agent-status put` (attribution is automatic);
  - a reminder may appear in context when posts are overdue.
- **`skill/SKILL.md`** (frontmatter `name: agent-status`, with a description
  that triggers on "report status", "status?", "status report"):
  - the block vocabulary, as the spec's table;
  - the three presets as ready-to-copy JSON (download, feature-dev,
    investigation);
  - when to post: phase change, finished step, new question or guess, a call
    the user will notice, at least every ~10 min of work;
  - partial updates with `--block`;
  - `agent-status open`, then a full `put`, then a two-line chat reply;
  - a later "report status" gets a chat answer plus a fresh post;
  - outside tmux, give the user the printed command.
  - The post example uses a quoted heredoc:
    `agent-status put --note "..." <<'EOF' … EOF`.
- **`nix/module.nix`** (home-manager) enables `programs.agent-status` with:
  - the package on PATH;
  - `home.file.".claude/skills/agent-status/SKILL.md".source = ../skill/SKILL.md`;
  - read-only `programs.agent-status.contextSnippet` (the text of
    `nix/context.md`) and `hooks` (`nix/hooks.json` with the package's
    absolute `agent-status` path substituted), for nix_config to put into
    CLAUDE.md and its managed settings.
- **The flake** exports `homeManagerModules.default` (with
  `key = "agent-status"`).

- [ ] **Step 1: Write the three files and the module.**
- [ ] **Step 2: Verify.**
  - Run: `nix build .#default -L && nix flake check`
    Expected: the build runs the full unittest suite and flake8, and passes.
  - Run: `nix eval --json .#homeManagerModules.default --apply 'm: builtins.typeOf m'`
    Expected: `"set"`.
- [ ] **Step 3: README.** What it is, the files-as-API (event and block
  schema, pointing to the spec), the commands, and installing.
- [ ] **Step 4: Commit.** Message: `feat: skill, context snippet and home-manager module`.

### Task 8: Wire into nix_config (the user runs the switch)

**Files:**
- Modify in `~/nix_config`:
  - `flake.nix`: add the input
    `agent-status = { url = "git+file:///home/dani/Projects/status_report"; inputs.nixpkgs.follows = "nixpkgs"; };`
    (switch it to `github:` once it's pushed);
  - `home/claude-code/default.nix`: import the module, enable it, and append
    `contextSnippet` to `context`;
  - `nixos/claude-code.nix`: merge the module's hooks into the
    managed-settings JSON.
- The hooks need the package path from the home-manager side: pass it through
  `config.home-manager.users.dani.programs.agent-status.hooks`, or build
  `nix/hooks.json` from `inputs.agent-status.packages.${system}.default`
  directly in the NixOS module (the simpler option).

- [ ] **Step 1: Make the edits.**
- [ ] **Step 2: Verify.**
  - Run `nh os build` (or `nixos-rebuild build --flake .`).
    Expected: success.
  - Then inspect `result/etc/claude-code/managed-settings.d/50-dani.json` with
    `jq .hooks`. Expected: all seven events point at the store path of
    `agent-status`.
- [ ] **Step 3: Commit** in nix_config:
  `feat(claude-code): agent-status pane, its skill, hooks and CLAUDE.md lines`.
  Ask the user to switch, which needs sudo.
- [ ] **Step 4: After the switch**, in a fresh tmux session, run Claude Code
  and say "report status". The pane opens. Then run a short task with one
  Agent helper; the helper's section appears and folds when it's done.
