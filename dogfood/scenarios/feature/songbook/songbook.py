"""A tiny songbook: songs in songs.json, listed by `python songbook.py list`."""
import json
import sys
from pathlib import Path

DB = Path(__file__).with_name("songs.json")


def load():
    return json.loads(DB.read_text())


def cmd_list(songs):
    for s in sorted(songs, key=lambda s: (s["artist"], s["title"])):
        print(f"{s['artist']} — {s['title']} ({s['key']})")


def main(argv):
    if not argv or argv[0] != "list":
        print("usage: songbook.py list", file=sys.stderr)
        return 2
    cmd_list(load())
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
