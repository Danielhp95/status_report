"""What the view shows, read from a session's status files."""

import json
import os
import time
from dataclasses import dataclass, field
from pathlib import Path

from status_report import store

NEW_FOR = 900  # seconds an item stays marked new at most


@dataclass
class AgentView:
    agent: str
    label: str
    blocks: list = field(default_factory=list)
    preset: str | None = None
    last_post: str | None = None
    commands: list = field(default_factory=list)


@dataclass
class HelperView:
    agent: str
    label: str
    running: bool
    headline: str | None = None
    last_command: str | None = None
    group: str | None = None
    kind: str = "agent"  # agent | workflow | nested


@dataclass
class HistoryItem:
    ts: str
    agent: str
    text: str
    is_new: bool
    kind: str  # status | layout | agent | divider


@dataclass
class View:
    session: str
    title: str
    main: AgentView
    helpers: list
    history: list
    seen_ts: str | None
    phase: str | None = None


def headline_of(blocks):
    for b in blocks or []:
        if isinstance(b, dict) and b.get("type") == "headline" and b.get("text"):
            return str(b["text"])
    return None


def phase_of(blocks):
    for b in blocks or []:
        if isinstance(b, dict) and b.get("type") == "phase" and b.get("name"):
            return str(b["name"])
    return None


def subagent_meta(transcript, agent):
    """(meta dict, workflow id or None) from Claude Code's files beside the transcript."""
    if not transcript:
        return {}, None
    sub = Path(transcript).with_suffix("") / "subagents"
    direct = sub / f"agent-{agent}.meta.json"
    paths = [direct] if direct.exists() else list(sub.glob(f"workflows/*/agent-{agent}.meta.json")) if sub.is_dir() else []
    for p in paths:
        try:
            meta = json.loads(p.read_text())
        except (OSError, ValueError):
            continue
        if isinstance(meta, dict):
            group = p.parent.name if p.parent.parent.name == "workflows" else None
            return meta, group
    return {}, None


def _seen_ts(events, meta):
    prompts = [e["ts"] for e in events if e["kind"] == "prompt"]
    candidates = [t for t in (max(prompts, default=None), meta.get("seen_at")) if isinstance(t, str)]
    return max(candidates, default=None)


def _is_new(ts, seen, now):
    t = store.parse_iso(ts)
    return t is not None and now - t < NEW_FOR and (seen is None or ts > seen)


def _history(events, labels, seen, now):
    items, last_types = [], {}
    for e in events:
        kind, agent, ts, d = e["kind"], e.get("agent", "main"), e["ts"], e["data"]
        who = "" if agent == "main" else f"{labels.get(agent, agent)}: "
        if kind == "status":
            blocks = d.get("blocks") if isinstance(d.get("blocks"), list) else []
            types = tuple(sorted({b.get("type") for b in blocks if isinstance(b, dict)}))
            text = d.get("note") or headline_of(blocks) or "status"
            items.append(HistoryItem(ts, agent, who + str(text), _is_new(ts, seen, now), "status"))
            if agent in last_types and last_types[agent] != types and not d.get("partial"):
                name = d.get("preset") or "new layout"
                items.append(HistoryItem(ts, agent, f"{who}layout → {name}", _is_new(ts, seen, now), "layout"))
            last_types[agent] = types
        elif kind in ("agent_start", "agent_stop"):
            verb = "started" if kind == "agent_start" else "done"
            items.append(HistoryItem(ts, agent, f"{labels.get(agent, agent)} {verb}", _is_new(ts, seen, now), "agent"))
    items.sort(key=lambda h: h.ts)
    return items[::-1]


def load(session, now=None, _visited=None):
    now = time.time() if now is None else now
    events = store.read_events(session)
    meta = store.read_meta(session)
    transcript = meta.get("transcript")

    current = store.read_current(session, "main") or {}
    main = AgentView("main", "main", current.get("blocks") or [], current.get("preset"), current.get("ts"),
                     [e for e in events if e["kind"] == "command" and e.get("agent") == "main"])

    order, started, stopped, types, last_cmd = [], set(), set(), {}, {}
    for e in events:
        agent = e.get("agent", "main")
        if agent == "main":
            continue
        if agent not in order:
            order.append(agent)
        if e["kind"] == "agent_start":
            started.add(agent)
            types[agent] = e["data"].get("agent_type")
        elif e["kind"] == "agent_stop":
            stopped.add(agent)
        elif e["kind"] == "command":
            last_cmd[agent] = e["data"].get("summary")

    helpers, labels = [], {}
    for agent in order:
        meta_a, group = subagent_meta(transcript, agent)
        label = meta_a.get("description") or types.get(agent) or agent
        labels[agent] = str(label)
        kind = "nested" if (meta_a.get("spawnDepth") or 1) > 1 else "workflow" if group else "agent"
        cur = store.read_current(session, agent) if store.SAFE_NAME.match(agent) else None
        ended = agent in stopped or meta_a.get("finished") or meta_a.get("stoppedByUser")
        helpers.append(HelperView(agent, str(label), not ended and (agent in started or cur is not None),
                                  headline_of((cur or {}).get("blocks")), last_cmd.get(agent), group, kind))

    seen = _seen_ts(events, meta)
    history = _history(events, labels, seen, now)
    previous = meta.get("previous")
    visited = (_visited or set()) | {session}
    if previous and previous not in visited and len(visited) < 4 and store.SAFE_NAME.match(previous):
        history.append(HistoryItem("", "main", "earlier conversation", False, "divider"))
        history += load(previous, now, visited).history

    title = os.path.basename(meta.get("cwd", "").rstrip("/")) or session[:8]
    return View(session, title, main, helpers, history, seen, phase_of(main.blocks))
