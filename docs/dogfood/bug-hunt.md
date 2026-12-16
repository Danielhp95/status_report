# Bug hunt after round 3 (2026-12-16)

A fresh reviewer read the whole rust-v2 branch and confirmed each finding
against the release binaries. Every fix landed with a test that failed
first.

| # | finding | fix |
|---|---|---|
| 1 | Resuming a session older than 14 days let the daily prune delete it | prune skips the session being started |
| 2 | `watch:` on a FIFO or tty blocked the view forever | stat first; only regular files are read |
| 3 | ` #` cut values ("PR #123" → "PR") | comments are whole lines only |
| 4 | status_only() hid real work (`rm …/agent-status`, `agent-status <<S && make`, `<<<`) | first word must be the program; text after a heredoc delimiter is kept; here-strings aren't heredocs |
| 5 | An interrupted or denied command stayed "running" forever | the next prompt clears it; anything older than 1 h is ignored |
| 6 | `1,234/5,000` parsed as 1 | options split on ", ", not on a bare comma |
| 7 | `a -> [b] -> c` and `a >> [b]` broke the phase | ASCII arrows; the current index counts steps, not pieces |
| 8 | `dir/**` counted 0; `**` entered dot-dirs; a 0 count hid the posted number | fixed; a zero count falls back to the posted number |
| 9 | History scroll couldn't reach the earlier conversation | clamp to the rendered list |
| 10 | A long word after the first was cut with no "…" | split like the first word |
| – | `[✓]` inline marks; session dirs were 0755 | char-based; dirs are 0700 |

The reviewer also checked these and found them fine:
- rendering at every size from 0..90 × 0..45, with CJK, ZWJ emoji and
  combining marks;
- hostile hook payloads: all exit 0, with no stray output and no writes
  outside the state dir;
- the PreToolUse rewrite with heredocs and a leading `cd`;
- meta locking and O_APPEND writes;
- Tail's handling of rotation and partial lines;
- the heartbeat; following /clear without loops;
- no busy-looping in the view.
