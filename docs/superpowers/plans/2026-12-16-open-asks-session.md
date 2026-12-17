# `open` Asks the Session Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When the user opens the pane from outside the session (their tmux key),
`agent-status open` also tells that Claude Code session about it. The session
then loads the agent-status skill, posts a full status (goal, doing, why, next,
plan…) and keeps the pane current. The pane fills with real content straight
away, and the session knows the pane exists.

**Architecture:**
- **Delivery:** no keys are typed into the session's pane. `open` writes one user
  message to the session's own messaging socket (Claude Code's peer socket):
  - the registry entry `<registry>/<pid>.json` whose `sessionId` matches gives
    `pid`, `procStart`, `messagingSocketPath` and `peerProtocol` (must be 1);
  - the token is in `<registry>/<pid>.<hash>.key` (`{peerToken, procStart, …}`;
    the key whose `procStart` matches the entry, else the only one);
  - connect a `UnixStream` with a 1 s write timeout, write two
    newline-terminated JSON lines, then shut down the write half. No reply is read:
    `{"type":"auth","token":T}` and
    `{"type":"user","message":{"role":"user","content":TEXT}}`.
  - This format is internal to Claude Code and undocumented. Observed
    behaviour: an idle session starts a turn and leaves a typed draft alone; a
    busy or waiting session queues the message and answers no dialog.
- **New module `src/claude.rs`:** everything that knows Claude Code's own files
  (the registry, which moves here from `cli.rs`, the key and the socket).
  `host.rs` stays tmux only.
- **Fallback:** if the socket can't be reached, `open` still exits 0 and sets
  `ask_pending` in meta.json. On the main agent's next `UserPromptSubmit` or
  `PostToolUse`(`Failure`) hook, the same text goes out once as
  `additionalContext`, ahead of the generic reminder, and `ask_pending` is
  cleared. A `put` by main also clears it.

**Tech Stack:** Rust (edition 2024), std `UnixStream`, serde_json; tests with
`tempfile` and a `UnixListener`.

## Global Constraints

- **When to ask:** `open --ask` always asks and `open --no-ask` never does.
  With neither flag, `open` asks only when `CLAUDECODE` is unset. The skill's
  own `agent-status open` runs inside Claude Code (`CLAUDECODE=1`), so the
  session never asks itself.
- **Skip rule:** no ask (socket or pending) if `last_post_main` or `asked_at`
  is under `hooks::REMIND_AFTER` (600 s) old. The same rules apply when the
  pane is already open.
- **On success:** set `asked_at` and `last_nudge_main` (no generic reminder
  right after). Clear `ask_pending`.
- **On failure:** set `asked_at` and `ask_pending: true`; exit 0.
- **Output:** keeps the `(%N)` token that `agent-status-open.nu` parses:
  - `status pane opened (%7); asked the session for a status`
  - `status pane opened (%7); could not reach the session, it will be asked at its next step`
  - `already open` reads the same way; with no ask, the output is unchanged.
- **Hooks never fail Claude:** the pending delivery is one meta read plus one
  update.
- **Message (`claude::ASK`):** "agent-status: the user opened the status pane
  beside this session (their tmux key) and wants to follow your work there.
  This was sent by the agent-status tool, not typed by the user. Use the
  agent-status skill: post a full status now (goal, doing, why, next, state;
  plan and progress if they apply) with `agent-status <<'STATUS'`, then keep
  it current as the skill says. The pane is already open, so skip
  `agent-status open`. Reply in chat with one line at most."
- **Out of scope:** `nix/context.md`, any CLAUDE.md and `nix/hooks.json`
  (the hooks that are already installed cover these events).

## Review Focus

1. **Never type into the user's pane:** only the socket is written to, and
   only for the session whose id matches.
2. **A stale or wrong key:** a pid reused after a restart leaves several
   `<pid>.*.key` files; pick the one whose `procStart` matches.
3. **A dead session or missing socket:** `open` doesn't hang (1 s timeout) and
   still opens the pane.
4. **No double nag:** after an ask, no generic reminder for 600 s; the pending
   text is delivered once.

---

### Task 1: `src/claude.rs`, the registry and the socket

**Files:** create `src/claude.rs`; modify `src/lib.rs` and `src/cli.rs` (move
`registry()` there and use `claude::registry`).

- [ ] `pub fn registry(env) -> PathBuf` (moved unchanged from `cli.rs`).
- [ ] `pub struct Peer { pid, socket: PathBuf, token: String }` and
  `pub fn find_peer(registry: &Path, session: &str) -> Result<Peer, String>`:
  scan `*.json`, match `sessionId`, require `peerProtocol == 1` and
  `messagingSocketPath`, and pick the key as above.
- [ ] `pub fn send(peer: &Peer, text: &str) -> Result<(), String>`: connect,
  1 s write timeout, two lines, `shutdown(Write)`.
- [ ] `pub fn ask(env, session) -> Result<(), String>` = `find_peer` + `send`
  of `ASK`.
- [ ] Tests:
  - a `UnixListener` in a tempdir, a fake registry entry and two keys (one
    with the wrong `procStart`); assert both lines and the right token;
  - no entry / protocol 2 / no socket → `Err`.

### Task 2: `open` asks

**Files:** modify `src/cli.rs`.

- [ ] Change `open(store, env)` to `open(store, env, ask: Option<bool>)`;
  `main_with` parses `--ask` / `--no-ask` (an unknown flag exits 2 with usage).
- [ ] `fn maybe_ask(store, env, session, ask) -> Option<String>` returns the
  suffix (`asked the session…` / `could not reach…`) or None, and applies
  the constraints above. It runs in both the "already open" branch and the
  "opened" branch.
- [ ] `put` by `main` adds `ask_pending: null` to its meta update.
- [ ] USAGE: `open [--ask|--no-ask]`.
- [ ] Tests (the pane is faked: `view_pane` points at a pane tmux can't
  find, and `TMUX_PANE` is unset, so the no-tmux path exits 3. The ask logic
  is tested via `maybe_ask` directly):
  - CLAUDECODE set → no ask; `--ask` overrides it;
  - a recent `last_post_main` / `asked_at` → no ask;
  - no socket → `ask_pending` set;
  - with a listener → the message arrives, and `asked_at` / `last_nudge_main`
    are set;
  - `put` clears `ask_pending`.

### Task 3: hooks deliver a pending ask

**Files:** modify `src/hooks.rs`.

- [ ] In `UserPromptSubmit` (main only), and in `post_tool` before
  `reminder` (main only): if `meta.ask_pending` is set and the view is alive,
  clear it, set `last_nudge_main`, and return `additionalContext` = `claude::ASK`
  with the event's own `hookEventName`.
- [ ] Tests: delivered once on PostToolUse; once on UserPromptSubmit; not to
  helpers; and the generic reminder doesn't fire in the same call.

### Task 4: docs and consumer

- [ ] `skill/SKILL.md`: a short "When the pane was opened for you" section.
- [ ] `README.md`: the commands table (`open [--ask|--no-ask]`), "Who
  writes" (open asks the session), and meta.json fields.
- [ ] `docs/ARCHITECTURE.md`: a `claude.rs` row in the layer table.
- [ ] nix_config `home/tmux/agent-status-open.nu`: `open` → `open --ask`.

### Task 5: verify

- [ ] `nix develop -c cargo test`, `cargo clippy`, `nix build`.
- [ ] End to end on a private tmux server (`tmux -L astest`, its own
  `TMUX_TMPDIR`, with `TMUX`/`TMUX_PANE` unset in the outer shell): run a
  throwaway `claude --model sonnet` in a scratch dir and type a draft
  without submitting it; then run the built binary with
  `AGENT_STATUS_SESSION=<its id>`, `TMUX`/`TMUX_PANE` pointing at that server,
  and CLAUDECODE unset. Check that the pane opens, the output has `(%N)` and
  "asked", the session posts (events.jsonl gets a `status` by main), and the
  draft survives.
- [ ] Hook fallback: point it at a session id with no socket → `ask_pending`;
  pipe a PostToolUse payload into the built binary → `additionalContext` once;
  a second time → nothing.
- [ ] nix_config: `nix build .#…home-files` (or the tmux config) with
  `--override-input agent-status ~/Projects/status_report`; check the script
  has `open --ask`.
- [ ] Kill only the private tmux server.
