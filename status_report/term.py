"""The live view in a terminal: ANSI colours from the theme, keys, focus, redraws."""

import json
import os
import select
import signal
import sys
import termios
import time
import tty
from pathlib import Path

from status_report import model, store
from status_report.render import view_lines

THEME_FILE = Path.home() / ".config/claude-sessions/theme.json"
DEFAULT_THEME = {"fg": "#d8d0c0", "fgDim": "#9a9288", "accent": "#e08060", "gold": "#c8b468",
                 "sage": "#7aa88a", "error": "#e05252"}
STYLES = {"fg": ("fg", False), "dim": ("fgDim", False), "bold": ("fg", True), "accent": ("accent", False),
          "gold": ("gold", False), "sage": ("sage", False), "error": ("error", False), "new": ("accent", True)}
POLL = 0.5
HEARTBEAT = 2.0
REFRESH = 5.0  # redraw at least this often, for "updated N ago"


def _rgb(hexcolour):
    h = hexcolour.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def load_theme(path=THEME_FILE):
    theme = dict(DEFAULT_THEME)
    try:
        data = json.loads(Path(path).read_text())
    except (OSError, ValueError):
        return theme
    for k in theme:
        v = data.get(k) if isinstance(data, dict) else None
        if isinstance(v, str):
            try:
                _rgb(v)
                if len(v.lstrip("#")) == 6:
                    theme[k] = v
            except ValueError:
                pass
    return theme


def ansi(line, theme):
    out = []
    for style, text in line:
        key, bold = STYLES.get(style, STYLES["fg"])
        r, g, b = _rgb(theme[key])
        out.append(f"\x1b[{'1;' if bold else ''}38;2;{r};{g};{b}m{text}\x1b[0m")
    return "".join(out) or "\x1b[0m"


def plain(line):
    return "".join(t for _, t in line)


def _signature(session):
    d = store.session_dir(session)
    sig = []
    for p in (d / "events.jsonl", d / "meta.json", d / "current"):
        try:
            st = p.stat()
            sig.append((st.st_size, st.st_mtime_ns))
        except OSError:
            sig.append(None)
    return tuple(sig)


def _follow(session):
    """The newest conversation of this pane: follow meta.next after /clear or resume."""
    seen = {session}
    while True:
        nxt = store.read_meta(session).get("next")
        if not nxt or nxt in seen or not store.SAFE_NAME.match(nxt):
            return session
        seen.add(nxt)
        session = nxt


def run_view(session, fd_in=0, out=sys.stdout):
    theme = load_theme()
    old_attrs = termios.tcgetattr(fd_in) if os.isatty(fd_in) else None
    resized = [True]
    signal.signal(signal.SIGWINCH, lambda *_: resized.__setitem__(0, True))
    scroll, sig, drawn_at, beat_at = 0, None, 0.0, 0.0
    try:
        if old_attrs:
            tty.setcbreak(fd_in)
        out.write("\x1b[?1049h\x1b[?25l\x1b[?1004h")
        out.flush()
        while True:
            now = time.time()
            session = _follow(session)
            if now - beat_at >= HEARTBEAT:
                store.touch_heartbeat(session)
                beat_at = now
            new_sig = _signature(session)
            if resized[0] or new_sig != sig or now - drawn_at >= REFRESH:
                size = os.get_terminal_size(out.fileno()) if out.isatty() else os.terminal_size((80, 24))
                lines = view_lines(model.load(session, now), size.columns, size.lines, scroll, now)
                out.write("\x1b[H" + "\r\n".join(ansi(line, theme) + "\x1b[K" for line in lines))
                out.flush()
                sig, drawn_at, resized[0] = new_sig, now, False
            ready, _, _ = select.select([fd_in], [], [], POLL)
            if not ready:
                continue
            keys = os.read(fd_in, 64).decode(errors="ignore")
            if not keys:
                return 0
            if "q" in keys:
                return 0
            if "\x1b[I" in keys:
                store.update_meta(session, seen_at=store.now_iso())
            keys = keys.replace("\x1b[I", "").replace("\x1b[O", "")
            for k in ("j", "\x1b[B"):
                scroll += keys.count(k)
            for k in ("k", "\x1b[A"):
                scroll = max(0, scroll - keys.count(k))
            if "g" in keys:
                scroll = 0
            resized[0] = True
    except KeyboardInterrupt:
        return 0
    finally:
        out.write("\x1b[?1004l\x1b[?25h\x1b[?1049l")
        out.flush()
        if old_attrs:
            termios.tcsetattr(fd_in, termios.TCSADRAIN, old_attrs)
