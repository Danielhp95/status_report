"""agent-status: put | hook | open | view | show | prune."""

import os
import sys

USAGE = """usage: agent-status <command> [args]

  put [--preset P] [--note N] [--block ID]   post this agent's status (JSON blocks on stdin)
  open                                      open the status pane beside this session (tmux)
  view [SESSION] [--pane %N]                the live status view
  show [SESSION] [--width N] [--height N]   print the status once, as plain text
  hook <Event>                              Claude Code hook handler (JSON on stdin)
  prune [--days N]                          remove sessions untouched for N days (14)
"""


def _hook(rest):
    """Never fails Claude: any problem means no output and exit 0."""
    try:
        import json
        import time

        from status_report import hooks
        payload = json.loads(sys.stdin.read())
        if rest and isinstance(payload, dict):
            out = hooks.handle(rest[0], payload, dict(os.environ), time.time())
            if out is not None:
                print(json.dumps(out))
    except Exception:  # noqa: BLE001 - a hook must never break the session
        pass
    return 0


def _latest_session():
    from status_report import store
    sessions = store.list_sessions()
    return max(sessions, key=store.last_touched) if sessions else None


def _view(cmd, rest):
    import argparse
    import time

    from status_report import model, store
    p = argparse.ArgumentParser(prog=f"agent-status {cmd}")
    p.add_argument("session", nargs="?")
    p.add_argument("--width", type=int, default=80)
    p.add_argument("--height", type=int, default=40)
    args = p.parse_args(rest)
    session = args.session or _latest_session()
    if not session or not store.SAFE_NAME.match(session) or not store.session_dir(session).is_dir():
        print(f"agent-status: no status for session {session!r}", file=sys.stderr)
        return 1
    if cmd == "view":
        from status_report.term import run_view
        return run_view(session)
    from status_report.render import view_lines
    from status_report.term import plain
    now = time.time()
    lines = [plain(line) for line in view_lines(model.load(session, now), args.width, args.height, 0, now)]
    while lines and not lines[-1].strip():
        lines.pop()
    print("\n".join(line.rstrip() for line in lines))
    return 0


def _prune(rest):
    import argparse

    from status_report import store
    p = argparse.ArgumentParser(prog="agent-status prune")
    p.add_argument("--days", type=float, default=14)
    for s in store.prune(p.parse_args(rest).days):
        print(f"removed {s}")
    return 0


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if not argv or argv[0] in ("-h", "--help", "help"):
        print(USAGE, end="")
        return 0 if argv else 2
    cmd, rest = argv[0], argv[1:]
    if cmd == "--version":
        from status_report import __version__
        print(f"agent-status {__version__}")
        return 0
    if cmd == "put":
        from status_report.put import put
        return put(rest, sys.stdin.read(), dict(os.environ))
    if cmd == "open":
        from status_report.pane import open_pane
        return open_pane(dict(os.environ))
    if cmd in ("view", "show"):
        return _view(cmd, rest)
    if cmd == "prune":
        return _prune(rest)
    if cmd == "hook":
        return _hook(rest)
    print(f"agent-status: unknown command {cmd!r}\n\n{USAGE}", file=sys.stderr, end="")
    return 2
