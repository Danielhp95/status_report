# Status pane: "report status"

When I say "report status" (or "status?", "status report"), use the
agent-status skill. The first time, it opens a live status pane beside
this session (`agent-status open`) and you post your status with
`agent-status put`. From then on, keep the pane current without being
asked: post when your phase changes, a step finishes, your question or
guess changes, or you make a call I'll notice, and at least every ~10
minutes of work. When you start helper agents, tell each to post its own
status with `agent-status put` (who posted is filled in automatically).
A reminder may appear in your context when a post is overdue.
