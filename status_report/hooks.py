"""Claude Code hook handlers: one append per event, never in Claude's way.

`agent-status hook <Event>` reads the hook's JSON on stdin. Every event
records where the session lives (cwd, transcript, tmux pane) once. Output is
printed only where Claude Code acts on it: PreToolUse adds the session and
agent to `agent-status` commands; PostToolUse reminds an agent whose status
pane is open and whose last post is stale.
"""

from status_report import store
from status_report.blocks import tool_summary

REMIND_AFTER = 600  # seconds since the agent's last post, and between reminders
PRUNE_EVERY = 86400
PRUNE_DAYS = 14


def _ensure_meta(session, payload, env):
    meta = store.read_meta(session)
    want = {"cwd": payload.get("cwd"), "transcript": payload.get("transcript_path"), "tmux_pane": env.get("TMUX_PANE")}
    missing = {k: v for k, v in want.items() if isinstance(v, str) and v and k not in meta}
    return store.update_meta(session, **missing) if missing else meta


def _pre_tool(session, agent, payload):
    ti = payload.get("tool_input")
    if payload.get("tool_name") != "Bash" or not isinstance(ti, dict):
        return None
    cmd = ti.get("command")
    if not isinstance(cmd, str) or "agent-status" not in cmd:
        return None
    new = dict(ti, command=f"export AGENT_STATUS_SESSION={session} AGENT_STATUS_AGENT={agent};\n{cmd}")
    return {"hookSpecificOutput": {"hookEventName": "PreToolUse", "updatedInput": new}}


def _reminder(session, agent, meta, now):
    if not store.view_alive(session):
        return None
    last = meta.get(f"last_post_{agent}")
    if last is None and agent != "main":
        return None  # a helper never asked to post isn't nagged
    last_t = store.parse_iso(last)
    if last_t is not None and now - last_t < REMIND_AFTER:
        return None
    nudged = meta.get(f"last_nudge_{agent}")
    if isinstance(nudged, (int, float)) and now - nudged < REMIND_AFTER:
        return None
    store.update_meta(session, **{f"last_nudge_{agent}": now})
    when = "you have not posted a status yet" if last_t is None else f"your last status post was {int((now - last_t) // 60)} min ago"
    text = (f"The status pane for this session is open and {when}. "
            "If anything changed, post an update with agent-status put (see the agent-status skill).")
    return {"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": text}}


def _post_tool(session, agent, payload, meta, now, failed=False):
    name = payload.get("tool_name")
    ti = payload.get("tool_input") if isinstance(payload.get("tool_input"), dict) else {}
    own = name == "Bash" and "agent-status" in str(ti.get("command", ""))
    if name != "SubagentHandback" and not own:
        summary, ok = tool_summary(name, ti, payload.get("tool_response"))
        store.append_event(session, agent, "command", {"tool": name, "summary": summary, "ok": ok and not failed})
    return _reminder(session, agent, meta, now)


def _link_previous(session, env):
    """After /clear or a resume in a pane whose view is open, point old and new at each other."""
    pane = env.get("TMUX_PANE")
    if not pane:
        return
    olds = [s for s in store.list_sessions()
            if s != session and store.read_meta(s).get("tmux_pane") == pane and store.view_alive(s)]
    if not olds:
        return
    old = max(olds, key=store.last_touched)
    old_meta = store.read_meta(old)
    fields = {"previous": old}
    if old_meta.get("view_pane"):
        fields["view_pane"] = old_meta["view_pane"]
    fields["next"] = None  # a resumed conversation is the newest in its pane again
    store.update_meta(session, **fields)
    store.update_meta(old, next=session)


def _prune_daily(now):
    stamp = store.state_root() / ".last-prune"
    try:
        last = float(stamp.read_text())
    except (OSError, ValueError):
        last = 0.0
    if now - last < PRUNE_EVERY:
        return
    stamp.parent.mkdir(parents=True, exist_ok=True)
    stamp.write_text(str(now))
    store.prune(PRUNE_DAYS, now)


def handle(event_name, payload, env, now):
    """What to print for this hook event (a dict), or None."""
    session = payload.get("session_id")
    agent = payload.get("agent_id") or "main"
    if not isinstance(session, str) or not store.SAFE_NAME.match(session) \
            or not isinstance(agent, str) or not store.SAFE_NAME.match(agent):
        return None
    if event_name == "PreToolUse":
        return _pre_tool(session, agent, payload)
    meta = _ensure_meta(session, payload, env)
    if event_name in ("PostToolUse", "PostToolUseFailure"):
        return _post_tool(session, agent, payload, meta, now, failed=event_name == "PostToolUseFailure")
    if event_name == "SubagentStart":
        store.append_event(session, agent, "agent_start", {"agent": agent, "agent_type": payload.get("agent_type")})
    elif event_name == "SubagentStop":
        store.append_event(session, agent, "agent_stop", {"agent": agent})
    elif event_name == "Stop":
        store.append_event(session, agent, "turn_end", {})
    elif event_name == "UserPromptSubmit":
        store.append_event(session, agent, "prompt", {})
    elif event_name == "SessionStart":
        if payload.get("source") in ("clear", "resume"):
            _link_previous(session, env)
        _prune_daily(now)
    return None
