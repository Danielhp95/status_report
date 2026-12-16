#!/usr/bin/env python3
"""dogfood/digest.py <run dir>: what the agents posted, and the distinct pane frames.

Prints per-agent post counts, keys used, gaps between posts, parse warnings,
tool calls and failures; writes frames.txt with each distinct snapshot once.
"""
import json
import pathlib
import sys
from collections import Counter, defaultdict

run = pathlib.Path(sys.argv[1])
events = []
for f in (run / "state").glob("*/events.jsonl"):
    for line in f.read_text().splitlines():
        try:
            e = json.loads(line)
        except ValueError:
            continue
        if e.get("v") == 2:
            events.append(e)
events.sort(key=lambda e: e["ts"])
if not events:
    print("no v2 events")
    sys.exit()
t0 = events[0]["ts"]
posts = defaultdict(list)
tools = Counter()
fails = Counter()
keys = defaultdict(Counter)
warnings = []
kinds = Counter(e["kind"] for e in events)
for e in events:
    a = e["agent"]
    if e["kind"] == "status":
        d = e["data"]
        posts[a].append(e["ts"])
        for k in list(d.get("set", {})) + [f"-{k}" for k in d.get("clear", [])]:
            keys[a][k] += 1
        for k in ("note", "done", "start"):
            if d.get(k):
                keys[a][k] += 1
        warnings += d.get("warnings", [])
    elif e["kind"] == "command":
        tools[a] += 1
        if not e["data"].get("ok", True):
            fails[a] += 1
end = events[-1]["ts"]
print(f"duration {end - t0:.0f}s, events {dict(kinds)}")
for a in sorted(set(posts) | set(tools)):
    p = posts[a]
    gaps = [round(b - a_) for a_, b in zip(p, p[1:])]
    first = round(p[0] - t0) if p else None
    print(f"\n[{a}] posts={len(p)} first@{first}s tools={tools[a]} fails={fails[a]}")
    print(f"  gaps(s): {gaps}")
    print(f"  keys: {dict(keys[a])}")
if warnings:
    print("\nparse warnings:")
    for w in warnings:
        print("  ", w)
print("\nposts in order:")
for e in events:
    if e["kind"] == "status":
        d = e["data"]
        body = {**d.get("set", {})}
        for k in ("note", "done", "start", "clear"):
            if d.get(k):
                body[k] = d[k]
        print(f"  +{e['ts'] - t0:5.0f}s {e['agent'][:10]:10} {json.dumps(body, ensure_ascii=False)[:400]}")
snaps = sorted((run / "snaps").glob("*.txt"))
frames, last = [], None
for s in snaps:
    txt = s.read_text()
    # ignore spinner/age churn when de-duplicating
    key = "".join(c for c in txt if not c.isdigit() and c not in "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")
    if key != last:
        frames.append((s.name, txt))
        last = key
with open(run / "frames.txt", "w") as f:
    for name, txt in frames:
        f.write(f"===== {name}\n{txt}\n")
print(f"\n{len(frames)} distinct frames of {len(snaps)} → {run / 'frames.txt'}")
