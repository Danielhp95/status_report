"""The status files: the API every writer and reader shares.

<state root>/<session id>/
    events.jsonl         append-only; one event per line, the source of truth
    current/<agent>.json the latest status of each agent ("main" is the session's own)
    meta.json            what the hooks and the view learn about the session
    view.alive           touched by a running view: its heartbeat
"""

import fcntl
import json
import os
import re
import shutil
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

VERSION = 1
SAFE_NAME = re.compile(r"^[A-Za-z0-9_.-]+$")


def state_root():
    """$AGENT_STATUS_DIR, else $XDG_STATE_HOME/agent-status, else ~/.local/state/agent-status."""
    if os.environ.get("AGENT_STATUS_DIR"):
        return Path(os.environ["AGENT_STATUS_DIR"])
    if os.environ.get("XDG_STATE_HOME"):
        return Path(os.environ["XDG_STATE_HOME"]) / "agent-status"
    return Path.home() / ".local/state/agent-status"


def _safe(name):
    if not isinstance(name, str) or not SAFE_NAME.match(name) or name in (".", ".."):
        raise ValueError(f"not a session or agent name: {name!r}")
    return name


def session_dir(session):
    return state_root() / _safe(session)


def now_iso(t=None):
    t = time.time() if t is None else t
    return datetime.fromtimestamp(t, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_iso(ts):
    """Seconds since the epoch for one of our timestamps, or None."""
    try:
        return datetime.strptime(ts, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc).timestamp()
    except (TypeError, ValueError):
        return None


def append_event(session, agent, kind, data, ts=None):
    """Append one event with a single write, so concurrent writers never interleave a line."""
    event = {"v": VERSION, "ts": ts or now_iso(), "session": session, "agent": agent, "kind": kind, "data": data}
    d = session_dir(session)
    d.mkdir(parents=True, exist_ok=True)
    line = (json.dumps(event, ensure_ascii=False, separators=(",", ":")) + "\n").encode()
    fd = os.open(d / "events.jsonl", os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
    try:
        os.write(fd, line)
    finally:
        os.close(fd)
    return event


def read_events(session):
    """Every readable event, in order; torn lines and other versions are skipped."""
    try:
        raw = (session_dir(session) / "events.jsonl").read_bytes()
    except OSError:
        return []
    events = []
    for line in raw.splitlines():
        try:
            e = json.loads(line)
        except ValueError:
            continue
        if isinstance(e, dict) and e.get("v") == VERSION and isinstance(e.get("kind"), str):
            if not isinstance(e.get("data"), dict):
                e["data"] = {}
            events.append(e)
    return events


def _read_json(path, default):
    try:
        value = json.loads(Path(path).read_text())
    except (OSError, ValueError):
        return default
    return value if isinstance(value, type(default)) or default is None else default


def _write_json(path, obj):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=".tmp-")
    try:
        with os.fdopen(fd, "w") as f:
            json.dump(obj, f, ensure_ascii=False)
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def read_current(session, agent):
    value = _read_json(session_dir(session) / "current" / f"{_safe(agent)}.json", None)
    return value if isinstance(value, dict) else None


def write_current(session, agent, obj):
    _write_json(session_dir(session) / "current" / f"{_safe(agent)}.json", obj)


def read_meta(session):
    return _read_json(session_dir(session) / "meta.json", {})


def update_meta(session, **fields):
    """Merge fields into meta.json under a lock (hooks, puts and the view write it at once); None removes a key."""
    d = session_dir(session)
    d.mkdir(parents=True, exist_ok=True)
    fd = os.open(d / ".meta.lock", os.O_RDWR | os.O_CREAT, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        meta = read_meta(session)
        for k, v in fields.items():
            if v is None:
                meta.pop(k, None)
            else:
                meta[k] = v
        _write_json(d / "meta.json", meta)
        return meta
    finally:
        os.close(fd)


def touch_heartbeat(session):
    d = session_dir(session)
    d.mkdir(parents=True, exist_ok=True)
    (d / "view.alive").touch()


def view_alive(session, max_age=10.0):
    try:
        age = time.time() - (session_dir(session) / "view.alive").stat().st_mtime
    except OSError:
        return False
    return age < max_age


def list_sessions():
    root = state_root()
    try:
        return sorted(p.name for p in root.iterdir() if p.is_dir() and SAFE_NAME.match(p.name))
    except OSError:
        return []


def last_touched(session):
    """The newest mtime of the session's directory or anything directly in it."""
    d = session_dir(session)
    times = []
    for p in [d, *d.iterdir()] if d.is_dir() else []:
        try:
            times.append(p.stat().st_mtime)
        except OSError:
            pass
    return max(times, default=0.0)


def prune(max_age_days=14, now=None):
    """Remove sessions untouched for max_age_days; returns their ids."""
    cutoff = (time.time() if now is None else now) - max_age_days * 86400
    gone = []
    for s in list_sessions():
        if last_touched(s) < cutoff:
            shutil.rmtree(session_dir(s), ignore_errors=True)
            gone.append(s)
    return gone
