# Dogfood round 3 (2026-12-15), sonnet

Posts: videos 5 in 168 s (it used `count:` unprompted), setup 4 in
229 s, investigate 3 in 59 s, feature 6 from main and 4 from each helper in
138 s. `tool_use_id` arrives in PreToolUse and PostToolUse, so every
`command_start` paired with its end.

## What helped
- `⧗ <description> · running 22s` was on screen for every long download
  and test run: the agent's live intent while it can't post.
- Bash descriptions are good intent ("Download first 4 videos in parallel
  to measure speed"); the skill now asks for them.

## What hurt → change
- The header said "waiting on you" while the agent waited on its own
  helpers (`state: waiting`). → "waiting on you" only with an `ask`; plain
  `waiting` is a quiet "… waiting".
- The posted progress (0/1200 MB) went stale and contradicted the watched
  log. → a progress number older than 45 s says "· as of 1m ago" (not with
  `count:`, which is live).
- A helper with no post yet read "starting…" while it had a command
  running. → helper rows show `⧗ <command> · 12s` when a command started
  after the helper's last post.
