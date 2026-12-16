"""Event logs in the spec's three shapes, written with timestamps relative to now."""

import json
import time
from pathlib import Path

from status_report import store

FEATURE_DEV = [
    {"type": "headline", "id": "h", "text": "Card pass done; Sites and sheet pass under way."},
    {"type": "phase", "name": "implementing", "steps": ["planning", "implementing", "review", "release"]},
    {"type": "checklist", "id": "plan", "items": [{"text": "Sites table grouped", "state": "done"},
                                                  {"text": "sheet Settings panel", "state": "doing"},
                                                  {"text": "chord card diagrams", "state": "todo"}]},
    {"type": "calls", "items": ["site marks 20 px wide (fit 8 per row)"]},
    {"type": "facts", "pairs": [["branch", "fix/one-site-search"], ["pushed", "no"]]},
]
PLANNING = [{"type": "headline", "text": "Planning the card pass."},
            {"type": "phase", "name": "planning"}]


def at(minutes_ago, now=None):
    return store.now_iso((now or time.time()) - minutes_ago * 60)


def caracole(session="cara", now=None, transcript_root=None):
    """A feature-dev session: a planning status, a layout change, two running helpers and a finished one."""
    ev = store.append_event
    ev(session, "main", "prompt", {}, ts=at(60, now))
    ev(session, "main", "status", {"blocks": PLANNING, "preset": None, "note": "planning", "partial": False}, ts=at(50, now))
    ev(session, "main", "status", {"blocks": FEATURE_DEV, "preset": "feature-dev", "note": None, "partial": False}, ts=at(20, now))
    store.write_current(session, "main", {"ts": at(20, now), "blocks": FEATURE_DEV, "preset": "feature-dev"})
    for agent, typ, mins in (("a1", "general-purpose", 19), ("a2", "general-purpose", 18), ("a3", "code-reviewer", 30)):
        ev(session, agent, "agent_start", {"agent": agent, "agent_type": typ}, ts=at(mins, now))
    ev(session, "a3", "agent_stop", {"agent": "a3"}, ts=at(25, now))
    ev(session, "a1", "command", {"tool": "Bash", "summary": "pytest tests/viewer", "ok": True}, ts=at(2, now))
    ev(session, "main", "command", {"tool": "Bash", "summary": "git log --oneline", "ok": True}, ts=at(3, now))
    store.write_current(session, "a2", {"ts": at(5, now), "blocks": [{"type": "headline", "text": "editing viewer files"}]})
    ev(session, "a2", "status", {"blocks": [{"type": "headline", "text": "editing viewer files"}], "note": None, "partial": False}, ts=at(5, now))
    meta = {"cwd": "/home/u/Projects/caracole", "tmux_pane": "%1"}
    if transcript_root:
        transcript = Path(transcript_root) / f"{session}.jsonl"
        sub = Path(transcript_root) / session / "subagents"
        sub.mkdir(parents=True, exist_ok=True)
        (sub / "agent-a1.meta.json").write_text(json.dumps({"description": "impl-sites", "spawnDepth": 1}))
        (sub / "agent-a3.meta.json").write_text(json.dumps({"description": "reviewer", "spawnDepth": 1}))
        meta["transcript"] = str(transcript)
    store.update_meta(session, **meta)
    return session


def download(session="dl", now=None):
    blocks = [{"type": "headline", "text": "Downloading the course videos."},
              {"type": "progress", "done": 312, "total": 1040, "unit": "videos", "eta": "25 min"},
              {"type": "commands", "n": 3}]
    store.append_event(session, "main", "status", {"blocks": blocks, "preset": "download", "partial": False}, ts=at(1, now))
    store.write_current(session, "main", {"ts": at(1, now), "blocks": blocks, "preset": "download"})
    store.update_meta(session, cwd="/home/u/Projects/flame_and_flow")
    return session


def investigation(session="inv", now=None):
    blocks = [{"type": "headline", "text": "Checking the mission_complete drop."},
              {"type": "question", "q": "why did mission_complete drop after 40k?", "guess": "lr warmup ends there"},
              {"type": "commands"}]
    store.append_event(session, "main", "status", {"blocks": blocks, "preset": "investigation", "partial": False}, ts=at(4, now))
    store.write_current(session, "main", {"ts": at(4, now), "blocks": blocks, "preset": "investigation"})
    store.append_event(session, "main", "command", {"tool": "Bash", "summary": "metrics pull sk-1", "ok": True}, ts=at(3, now))
    store.update_meta(session, cwd="/home/u/Projects/ml")
    return session
