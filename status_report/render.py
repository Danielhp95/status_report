"""Drawing a status as styled lines: pure functions, no terminal.

A line is a list of (style, text) segments. Styles: fg, dim, bold, accent,
gold, sage, error, new. Any renderer (this package's terminal view, a future
pane elsewhere) turns segments into its own colours.
"""

import json
import math
import unicodedata
from datetime import datetime

from status_report.store import parse_iso

ELLIPSIS = "…"
MARKS = {"done": ("sage", "✓ "), "doing": ("accent", "▸ "), "todo": ("dim", "☐ "),
         "blocked": ("error", "✗ "), "waiting-on-you": ("gold", "? ")}


def char_width(ch):
    if unicodedata.combining(ch) or unicodedata.category(ch) in ("Mn", "Me", "Cf"):
        return 0
    if ch < " " or "\x7f" <= ch < "\xa0":
        return 0
    return 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1


def cell_width(s):
    return sum(char_width(c) for c in s)


def clean(s):
    """Text safe to draw: no control characters (escape sequences can't be forged), tabs as spaces."""
    s = str(s).replace("\t", "    ")
    return "".join(c for c in s if c >= " " and not ("\x7f" <= c < "\xa0"))


def line_width(line):
    return sum(cell_width(t) for _, t in line)


def fit(line, width):
    """line cut to width cells, ending in … when cut."""
    if line_width(line) <= width:
        return line
    out, used, room = [], 0, max(width - 1, 0)
    for style, t in line:
        kept = ""
        for c in t:
            w = char_width(c)
            if used + w > room:
                break
            kept += c
            used += w
        else:
            out.append((style, kept))
            continue
        if kept:
            out.append((style, kept))
        break
    if width >= 1:
        if out:
            out[-1] = (out[-1][0], out[-1][1] + ELLIPSIS)
        else:
            out.append(("fg", ELLIPSIS))
    return out


def _split_long(word, width):
    parts, cur, used = [], "", 0
    for c in word:
        w = char_width(c)
        if used + w > width and cur:
            parts.append(cur)
            cur, used = "", 0
        cur += c
        used += w
    if cur:
        parts.append(cur)
    return parts


def wrap(text, width, style):
    """Word-wrapped lines of one style; words longer than width are split."""
    width = max(width, 1)
    lines = []
    for para in clean_lines(text):
        cur, used = "", 0
        for word in para.split(" "):
            if not word:
                continue
            pieces = _split_long(word, width) if cell_width(word) > width else [word]
            for piece in pieces:
                w = cell_width(piece)
                if cur and used + 1 + w <= width:
                    cur, used = f"{cur} {piece}", used + 1 + w
                else:
                    if cur:
                        lines.append([(style, cur)])
                    cur, used = piece, w
        lines.append([(style, cur)])
    return lines


def clean_lines(text):
    return [clean(line) for line in str(text).split("\n")]


def _prefixed(prefix, text, width, style, indent=None):
    """prefix segment, then text wrapped beside it; later lines indented under the text."""
    pstyle, ptext = prefix
    pw = cell_width(ptext)
    body = wrap(text, max(width - pw, 1), style)
    pad = indent if indent is not None else " " * pw
    out = [[(pstyle, ptext)] + body[0]]
    out += [[("fg", pad)] + line for line in body[1:]]
    return out


def _s(v):
    return "" if v is None else clean(v)


def _num(v):
    try:
        x = float(v)
    except (TypeError, ValueError, OverflowError):
        return None
    return x if math.isfinite(x) else None


def _fmt_num(x):
    return str(int(x)) if x == int(x) else f"{x:g}"


def hhmm(ts):
    t = parse_iso(ts)
    return datetime.fromtimestamp(t).strftime("%H:%M") if t is not None else "--:--"


def _headline(b, width, _):
    return wrap(_s(b.get("text")), width, "bold")


def _phase(b, width, _):
    steps = b.get("steps")
    name = _s(b.get("name"))
    if isinstance(steps, list) and steps:
        current = _s(b.get("current") or name)
        line = []
        for i, step in enumerate(steps):
            if i:
                line.append(("dim", " › "))
            step = _s(step)
            line.append(("accent" if step == current else "dim", step))
        return [line]
    return [[("dim", "phase: "), ("accent", name)]]


def _progress(b, width, _):
    done, total = _num(b.get("done")), _num(b.get("total"))
    unit = _s(b.get("unit"))
    if done is None:
        return [[("dim", f"progress: {_s(b.get('done'))} {unit}".strip())]]
    eta = f" · eta {_s(b['eta'])}" if b.get("eta") else ""
    if not total:
        return [[("fg", f"{_fmt_num(done)} {unit}".strip() + eta)]]
    bar_w = max(5, min(30, width - 30))
    ratio = done / total
    filled = max(0, min(bar_w, round(bar_w * ratio))) if math.isfinite(ratio) else bar_w
    label = f" {_fmt_num(done)}/{_fmt_num(total)} {unit}".rstrip() + eta
    return [[("accent", "█" * filled), ("dim", "░" * (bar_w - filled)), ("fg", label)]]


def _checklist(b, width, _):
    out = []
    if b.get("title"):
        out.append([("dim", _s(b["title"]))])
    items = b.get("items") if isinstance(b.get("items"), list) else []
    for item in items:
        if not isinstance(item, dict):
            item = {"text": item, "state": "todo"}
        mark = MARKS.get(item.get("state"), MARKS["todo"])
        style = "dim" if item.get("state") == "done" else "fg"
        out += _prefixed(mark, _s(item.get("text")), width, style)
    return out


def _question(b, width, _):
    out = _prefixed(("bold", "Q: "), _s(b.get("q")), width, "bold")
    if b.get("guess"):
        conf = f" ({_s(b['confidence'])})" if b.get("confidence") else ""
        out += _prefixed(("dim", "   guess: "), _s(b["guess"]) + conf, width, "fg")
    return out


def _facts(b, width, _):
    pairs = b.get("pairs") if isinstance(b.get("pairs"), list) else []
    words = []
    for p in pairs:
        if isinstance(p, (list, tuple)) and len(p) == 2:
            words.append(f"{_s(p[0])}: {_s(p[1])}")
    return wrap(" · ".join(words), width, "fg") if words else []


def _calls(b, width, _):
    items = b.get("items") if isinstance(b.get("items"), list) else []
    out = [[("dim", "calls:")]] if items else []
    for item in items:
        out += _prefixed(("dim", "• "), _s(item), width, "fg")
    return out


def _inline_bold(text):
    """**x** as bold segments."""
    parts = text.split("**")
    if len(parts) % 2 == 0:  # unbalanced: leave as is
        return [("fg", text)]
    return [("bold" if i % 2 else "fg", p) for i, p in enumerate(parts) if p]


def _text(b, width, _):
    out = []
    for raw in str(b.get("md", b.get("text", ""))).split("\n"):
        line = clean(raw)
        stripped = line.lstrip()
        if stripped[:2] in ("- ", "* "):
            out += _prefixed(("dim", "• "), stripped[2:].replace("**", ""), width, "fg")
        elif "**" in line and cell_width(line.replace("**", "")) <= width:
            out.append(_inline_bold(line))
        else:
            out += wrap(line.replace("**", ""), width, "fg")
    return out


def _commands(b, width, commands):
    n = b.get("n") if isinstance(b.get("n"), int) and b.get("n") > 0 else 5
    out = []
    for e in commands[-n:]:
        d = e.get("data", {})
        style = "dim" if d.get("ok", True) else "error"
        out.append(fit([("dim", hhmm(e.get("ts")) + " "), (style, _s(d.get("summary")))], width))
    return out


def _image(b, width, _):
    return [fit([("accent", "▣ "), ("fg", _s(b.get("caption"))), ("dim", " " + _s(b.get("path")))], width)]


def _unknown(b, width, _):
    if b.get("text"):
        return wrap(_s(b["text"]), width, "dim")
    return [fit([("dim", clean(json.dumps(b, ensure_ascii=False, separators=(",", ":"))))], width)]


BLOCKS = {"headline": _headline, "phase": _phase, "progress": _progress, "checklist": _checklist,
          "question": _question, "facts": _facts, "calls": _calls, "text": _text,
          "commands": _commands, "image": _image}


def block_lines(block, width, commands):
    """One block as lines no wider than width. commands: this agent's command events, newest last."""
    fn = BLOCKS.get(block.get("type"), _unknown)
    try:
        return [fit(line, width) for line in fn(block, width, commands)]
    except Exception:  # noqa: BLE001 - one odd block must not take the pane down
        return [fit([("error", f"⚠ cannot draw {clean(block.get('type'))} block")], width)]


def ago(ts, now):
    t = parse_iso(ts)
    if t is None:
        return None
    s = max(0, int(now - t))
    return f"{s}s" if s < 60 else f"{s // 60}m" if s < 3600 else f"{s // 3600}h"


def rule(title, width):
    head = f"── {title} "
    return fit([("dim", head + "─" * max(0, width - cell_width(head)))], width)


def _header(view, width, now):
    left = [("bold", clean(view.title))]
    for part in (view.main.preset, view.phase):
        if part:
            left.append(("dim", f" · {clean(part)}"))
    when = ago(view.main.last_post, now)
    right = f"updated {when} ago" if when else "no status yet"
    room = width - cell_width(right) - 1
    if room < 8:
        return fit(left, width)
    left = fit(left, room)
    return left + [("fg", " " * (width - line_width(left) - cell_width(right))), ("dim", right)]


def _helper_lines(helpers, width):
    out = []
    for h in helpers:
        if h.kind == "agent" and h.running:
            detail = h.headline or h.last_command or "starting"
            out.append(fit([("accent", "● "), ("fg", clean(h.label)), ("dim", "  " + clean(detail))], width))
    groups = {}
    for h in helpers:
        if h.kind == "workflow":
            groups.setdefault(h.group, []).append(h)
    for group, members in groups.items():
        running = sum(h.running for h in members)
        out.append(fit([("gold", "◆ "), ("fg", clean(group)),
                        ("dim", f"  {running} running · {len(members) - running} done")], width))
    finished = [h for h in helpers if h.kind == "agent" and not h.running]
    if len(finished) > 3:
        out.append([("dim", f"◦ {len(finished)} finished")])
    else:
        out += [fit([("dim", f"◦ {clean(h.label)} done")], width) for h in finished]
    nested = sum(h.kind == "nested" for h in helpers)
    if nested:
        out.append([("dim", f"· {nested} nested")])
    return out


def _history_line(item, width):
    if item.kind == "divider":
        return rule(item.text, width)
    when = hhmm(item.ts) + " "
    if item.is_new:
        return fit([("dim", when), ("new", "★ "), ("new", clean(item.text))], width)
    style = "fg" if item.kind == "status" else "dim"
    return fit([("dim", when), ("fg", "  "), (style, clean(item.text))], width)


def view_lines(view, width, height, scroll, now):
    """The whole view: header, the main agent's status, helpers, then history; exactly height lines."""
    width, height = max(width, 1), max(height, 0)
    out = [_header(view, width, now)] if height else []

    helpers = _helper_lines(view.helpers, width) if view.helpers else []
    keep_history = 4  # the history rule and three rows always stay visible
    keep_helpers = min(len(helpers) + 1, 6) if helpers else 0

    main = []
    for b in view.main.blocks:
        if isinstance(b, dict):
            main += block_lines(b, width, view.main.commands)
    cap = max(1, height - 1 - keep_helpers - keep_history)
    if len(main) > cap:
        hidden = len(main) - (cap - 1)
        main = main[:cap - 1] + [fit([("dim", f"… {hidden} more lines")], width)]
    out += main

    if helpers:
        room = height - len(out) - keep_history
        if room >= 2:
            if len(helpers) > room - 1:
                helpers = helpers[:room - 2] + [fit([("dim", f"… {len(helpers) - room + 2} more")], width)]
            out += [rule("helpers", width)] + helpers

    if height - len(out) >= 2:
        out.append(rule("history (k/j)", width))
        rows = height - len(out)
        start = max(0, min(scroll, max(0, len(view.history) - rows)))
        out += [_history_line(item, width) for item in view.history[start:start + rows]]

    out = out[:height]
    return out + [[] for _ in range(height - len(out))]
