# Dogfood round 1 (2026-12-15), v2 first build, sonnet

Four `claude -p` sessions (videos, setup, investigate, feature) via
`dogfood/run.sh`. Caveat: the runs loaded the *installed v1 skill* from
~/.claude/skills (JSON blocks), so agents learned the format from error
messages. run.sh now uses a private CLAUDE_CONFIG_DIR.

## What helped
- Bash `description`s in the activity list were the most accurate live
  intent ("Download batches at 1, 2 and 4 parallel and compare speed").
- The failure line in history ("failed: Summarize curves… (Exit code 1)").
- The helper tree with two running/one done made parallel work legible.

## What hurt
- `doing` went stale between posts (40 s of "listing course pages" while
  benchmarking). → show the newest command under `doing` when it is newer
  than the last post (`↳ … · 5s`).
- Agents bundle real work and the status post in one Bash call; the hook
  dropped any command mentioning agent-status, so helpers showed 0 calls.
  → only drop commands that do nothing but post.
- `ask: none` lit the NEEDS YOU band. → none/n/a/nothing clears ask,
  question, hypothesis, watch, progress, phase.
- No sign that the agent's turn ended. → "◇ your turn" after Stop, until
  the next prompt.
- `plan: [x] a; [ ] b` on one line parsed as one item. → split on `;` and
  checkbox markers when the value starts with a checkbox.
- `progress: 84/400 MB, ETA ~23:41` swallowed the ETA into the unit. →
  options split on `| , ; ·`; ETA/rate hidden once complete.
- The progress sat at 21 % for a minute while the download ran: the agent
  can't post every percent. → `watch: <log>` makes the pane tail the log
  and flag "no output for 25s" (stall) by itself.
- tools/min over 20 minutes was blank noise for short sessions. → 20
  buckets over the session's own length (5 s to 5 min each).
- Helper rows truncated both name and doing. → two lines per running
  helper (name, steps n/m, timeline, age; then doing).
- History said "X: X started". → no who-prefix on lifecycle lines.
- Scenarios were too fast to observe (71 s); videos now 12 MiB at
  0.4 MiB/s per connection, setup 3x larger; setup's stall now fires.
