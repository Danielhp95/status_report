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
    if cmd == "hook":
        return _hook(rest)
    print(f"agent-status: unknown command {cmd!r}\n\n{USAGE}", file=sys.stderr, end="")
    return 2
