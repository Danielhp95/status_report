import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).parent.parent


def test_list_sorted():
    out = subprocess.run([sys.executable, "songbook.py", "list"], cwd=ROOT, capture_output=True, text=True).stdout.splitlines()
    assert out == sorted(out)
    assert len(out) == 60
