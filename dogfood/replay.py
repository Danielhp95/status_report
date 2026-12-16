#!/usr/bin/env python3
"""dogfood/replay.py <run dir> <new state dir> [speed=1]

Replays a recorded session's v2 events into a fresh state directory with the
original timing (divided by speed), timestamps moved to now, so live views
can be watched on real data. Prints the session id first.
"""
import json
import pathlib
import shutil
import sys
import time

run, dest = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
speed = float(sys.argv[3]) if len(sys.argv) > 3 else 1.0
src = next((run / "state").glob("*/events.jsonl"))
sid = src.parent.name
events = [e for e in map(json.loads, src.read_text().splitlines()) if e.get("v") == 2]
events.sort(key=lambda e: e["ts"])
d = dest / sid
d.mkdir(parents=True, exist_ok=True)
meta = json.loads((src.parent / "meta.json").read_text())
meta = {k: v for k, v in meta.items() if k in ("cwd", "transcript")}
meta["cwd"] = str(run / "work")
(d / "meta.json").write_text(json.dumps(meta))
(d / "events.jsonl").write_text("")
print(sid, flush=True)
t0, start = events[0]["ts"], time.time()
with open(d / "events.jsonl", "a") as f:
    for e in events:
        due = start + (e["ts"] - t0) / speed
        time.sleep(max(0.0, due - time.time()))
        e["ts"] = time.time()
        f.write(json.dumps(e) + "\n")
        f.flush()
