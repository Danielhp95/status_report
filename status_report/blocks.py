"""Status blocks: checking what an agent posts, and one-line tool summaries."""

import os

SUMMARY_MAX = 120


def _bad(reason):
    return {"type": "text", "md": f"⚠ bad status: {reason}"}


def normalize_blocks(raw):
    """A list of block dicts; anything that isn't one becomes a text block saying why. Unknown types stay."""
    if not isinstance(raw, list):
        return [_bad(f"expected a list of blocks, got {type(raw).__name__}")]
    out = []
    for i, b in enumerate(raw):
        if isinstance(b, dict) and isinstance(b.get("type"), str):
            out.append(b)
        else:
            out.append(_bad(f"block {i} has no type"))
    return out


def merge_block(blocks, block):
    """blocks with the one sharing block's id replaced, or block appended."""
    out = list(blocks)
    for i, b in enumerate(out):
        if b.get("id") is not None and b.get("id") == block.get("id"):
            out[i] = block
            return out
    out.append(block)
    return out


def _first_line(text):
    return str(text).strip().split("\n", 1)[0].strip()


def tool_summary(tool_name, tool_input, tool_response):
    """(one-line summary, ok) for a finished tool call."""
    ti = tool_input if isinstance(tool_input, dict) else {}
    name = str(tool_name or "tool")
    if name == "Bash":
        text = ti.get("description") or _first_line(ti.get("command", ""))
    elif name in ("Read", "Edit", "Write", "NotebookEdit") and ti.get("file_path"):
        text = f"{name} {os.path.basename(str(ti['file_path']))}"
    elif name in ("Agent", "Task"):
        text = f"Agent: {ti.get('description', '')}".strip()
    elif name in ("Grep", "Glob") and ti.get("pattern"):
        text = f"{name} {ti['pattern']}"
    elif name in ("WebFetch", "WebSearch") and (ti.get("url") or ti.get("query")):
        text = f"{name} {ti.get('url') or ti.get('query')}"
    else:
        text = name
    resp = tool_response if isinstance(tool_response, dict) else {}
    ok = not (resp.get("is_error") or resp.get("interrupted"))
    return _first_line(text)[:SUMMARY_MAX] or name, ok
