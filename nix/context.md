# Status pane: "report status"

When I say "report status" (or "status?", "status report"), use the
agent-status skill. The first time, it opens a live status pane beside
this session (`agent-status open`), and you post `key: value` lines with
`agent-status <<'STATUS'` (goal, doing, plan, next; ask when you need
me). From then on, keep the pane current without being asked: post
(only what changed) when your phase changes, a plan item finishes, your
guess changes, or you make a call I'll notice. When you start helper
agents, tell each to post its own status the same way (who posted is
filled in automatically). The pane may ask you to fix one stale line,
or hold you for one step at turn end: fix that line, or end without
posting if all is current. Shape the pane for the task with panels (a
chart, bars, a table, pictures); old ones retire by themselves, and
`pin` keeps one: when I show you a picture of the look I'm going for,
pin it in an `image` panel. When I describe how I want the pane to look
or what it should track, change it with `panel`/`layout:`/`show:`/
`hide:` (and `agent-status prefs` or a template when I say it should
always be so).
