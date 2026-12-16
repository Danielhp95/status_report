# Dogfood round 2 (2026-12-15), private config dir, v2 skill, sonnet

All four sessions used the v2 skill. Posts: videos 4 in 223 s, setup 6 in
235 s (it used `watch:`), investigate 4 in 61 s (it used hypothesis,
evidence for and against, confidence and plots unprompted), feature 5 from
main and 4 from each helper in 197 s.

## What helped
- **Investigation panel.** H / evidence + and − / plots made the
  reasoning followable; `state: done` closed it.
- **`watch: setup.log`.** It showed the injected pause by itself ("no
  output for 21s", gold) before the agent's own post.
- **Phase pipeline plus plan.** Feature work read as plan → build →
  review → verify.

## What hurt → change
- Progress froze at 12/29 for 104 s: the agent ran one blocking "download
  the remaining 17" command. → `progress: … | count: <glob>`: the pane
  counts the files itself, once a second.
- The pane showed nothing while a long command ran (commands are only
  logged when they finish). → PreToolUse logs `command_start`, and the pane
  shows `⧗ <description> · running 45s`.
- Helpers' commands read `export AGENT_STATUS_SESSION=…`: they don't write
  descriptions, and the summary took our own prefix line. → the summary
  skips the prefix; `cat > f <<EOF` reads "write f"; the skill asks for a
  description on every Bash call.
- Helpers wrote `read code (done)`. → a trailing (done) or (in progress)
  is a mark.
- History flooded with each helper's plan ticks. → helpers' ticks and
  state changes stay in the agents panel.
- Long helper names (task descriptions) as prefixes. → cut to 24 columns.
- Confidence wrapped into the hypothesis. → its own dim "sure?" line;
  when done, the hypothesis shows as the finding (∴).
- The phase still showed its last step as current when done; a progress
  sparkline was left behind at 100 %. → both fixed.
