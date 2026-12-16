# Status pane: "report status"

When I say "report status" (or "status?", "status report"), use the
agent-status skill. The first time, it opens a live status pane beside
this session (`agent-status open`), and you post `key: value` lines with
`agent-status <<'STATUS'` (goal, doing, why, next; plan, progress, ask
when they apply). From then on, keep the pane current without being
asked: post (only what changed) when your phase changes, a step
finishes, your guess changes, you make a call I'll notice or you need
me, and at least every ~10 minutes of work. When you start helper
agents, tell each to post its own status the same way (who posted is
filled in automatically). A reminder may appear in your context when a
post is overdue. Shape the pane for the task with panels (a chart,
bars, a table, pictures): when I show you a picture of the look I'm
going for, pin it in an `image` panel. When I describe how I want the
pane to look or what it should track, change it with `panel`/`layout:`/
`show:`/`hide:` (and `agent-status prefs` or a template when I say it
should always be so).
