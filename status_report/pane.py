"""`agent-status open`: the status view in a tmux pane beside the session."""

import os
import shlex
import shutil
import subprocess

from status_report import store
from status_report.put import resolve_target


def _tmux(args, path=None):
    env = dict(os.environ, PATH=path) if path else None
    try:
        return subprocess.run(["tmux", *args], capture_output=True, text=True, timeout=5, env=env)
    except (OSError, subprocess.SubprocessError):
        return None


def pane_alive(pane_id, path=None):
    r = _tmux(["display", "-p", "-t", pane_id, "#{pane_id}"], path)
    return bool(r and r.returncode == 0 and r.stdout.strip() == pane_id)


def open_pane(env):
    target = resolve_target(env)
    if target is None:
        print("agent-status: no session (run inside Claude Code)")
        return 2
    session, _ = target
    here = env.get("TMUX_PANE")
    if not here:
        print(f"not in tmux; run: agent-status view {session}")
        return 3
    existing = store.read_meta(session).get("view_pane")
    if existing and pane_alive(existing, env.get("PATH")):
        print(f"status pane already open ({existing})")
        return 0
    exe = shutil.which("agent-status", path=env.get("PATH")) or "agent-status"
    cmd = f"{shlex.quote(exe)} view {shlex.quote(session)}"
    r = _tmux(["split-window", "-h", "-d", "-l", "42%", "-t", here, "-e", f"AGENT_STATUS_DIR={store.state_root()}",
               "-P", "-F", "#{pane_id}", cmd], env.get("PATH"))
    if not r or r.returncode != 0:
        print(f"agent-status: tmux split failed: {(r.stderr.strip() if r else 'tmux not found')}")
        return 1
    new = r.stdout.strip()
    store.update_meta(session, view_pane=new, tmux_pane=store.read_meta(session).get("tmux_pane") or here)
    print(f"status pane opened ({new})")
    return 0
