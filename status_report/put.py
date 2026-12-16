"""`agent-status put`: an agent posts its status.

stdin is a list of blocks, or {"blocks": [...], "preset"?, "note"?}; with
--block ID it is one block, which replaces the current block of that id.
The session and agent come from AGENT_STATUS_SESSION / AGENT_STATUS_AGENT,
which the PreToolUse hook adds to the command; without them, from Claude
Code's registry entry for $CLAUDE_PID (the agent is then "main").
"""

import argparse
import json
import os
import sys
from pathlib import Path

from status_report import store
from status_report.blocks import merge_block, normalize_blocks


def registry_dir(env):
    return Path(env.get("AGENT_STATUS_REGISTRY") or os.environ.get("AGENT_STATUS_REGISTRY")
                or Path.home() / ".claude" / "sessions")


def resolve_target(env):
    """(session, agent), or None when this isn't inside Claude Code."""
    session, agent = env.get("AGENT_STATUS_SESSION"), env.get("AGENT_STATUS_AGENT") or "main"
    if not session and env.get("CLAUDE_PID"):
        try:
            entry = json.loads((registry_dir(env) / f"{int(env['CLAUDE_PID'])}.json").read_text())
            session = entry.get("sessionId") if isinstance(entry, dict) else None
        except (OSError, ValueError):
            session = None
    if not session:
        return None
    if not store.SAFE_NAME.match(session) or not store.SAFE_NAME.match(agent):
        return None
    return session, agent


def _parser():
    p = argparse.ArgumentParser(prog="agent-status put", description="Post this agent's status (blocks as JSON on stdin).")
    p.add_argument("--preset")
    p.add_argument("--note")
    p.add_argument("--block", metavar="ID", help="stdin is one block: replace the current block with this id")
    return p


def put(argv, stdin_text, env):
    args = _parser().parse_args(argv)
    target = resolve_target(env)
    if target is None:
        print("agent-status: no session (run inside Claude Code)", file=sys.stderr)
        return 2
    session, agent = target
    try:
        raw = json.loads(stdin_text)
        error = None
    except ValueError as e:
        raw, error = None, f"input is not JSON ({e})"
    preset, note = args.preset, args.note
    current = store.read_current(session, agent) or {}
    if args.block:
        if error is None and isinstance(raw, dict) and isinstance(raw.get("type"), str):
            block = dict(raw, id=args.block)
        else:
            block = {"type": "text", "id": args.block, "md": f"⚠ bad status: {error or 'expected one block object'}"}
        blocks = merge_block(current.get("blocks") or [], block)
        preset = preset or current.get("preset")
    else:
        if isinstance(raw, dict) and "blocks" in raw:
            preset = preset or raw.get("preset")
            note = note or raw.get("note")
            raw = raw["blocks"]
        blocks = [{"type": "text", "md": f"⚠ bad status: {error}"}] if error else normalize_blocks(raw)
    event = store.append_event(session, agent, "status",
                               {"blocks": blocks, "preset": preset, "note": note, "partial": bool(args.block)})
    store.write_current(session, agent, {"ts": event["ts"], "blocks": blocks, "preset": preset})
    store.update_meta(session, **{f"last_post_{agent}": event["ts"]})
    return 0
