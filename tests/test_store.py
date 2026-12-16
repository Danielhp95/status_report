import os
import time
from pathlib import Path

from status_report import store
from tests.helpers import StateDirTest


class StoreTest(StateDirTest):
    def test_append_and_read_roundtrip(self):
        store.append_event("s1", "main", "status", {"blocks": []})
        store.append_event("s1", "a1", "command", {"tool": "Bash", "summary": "ls", "ok": True})
        events = store.read_events("s1")
        self.assertEqual([e["kind"] for e in events], ["status", "command"])
        self.assertEqual(events[1]["agent"], "a1")
        self.assertTrue(all(e["v"] == 1 and e["session"] == "s1" for e in events))
        self.assertTrue(events[0]["ts"].endswith("Z"))

    def test_read_events_skips_bad_lines(self):
        store.append_event("s1", "main", "turn_end", {})
        path = store.session_dir("s1") / "events.jsonl"
        with open(path, "a") as f:
            f.write('{garbage\n[1]\n{"v": 99, "kind": "x"}\n')
        store.append_event("s1", "main", "prompt", {})
        self.assertEqual([e["kind"] for e in store.read_events("s1")], ["turn_end", "prompt"])

    def test_read_events_missing_session(self):
        self.assertEqual(store.read_events("nope"), [])

    def test_state_root_env_precedence(self):
        os.environ["XDG_STATE_HOME"] = "/xdg"
        self.assertEqual(store.state_root(), Path(os.environ["AGENT_STATUS_DIR"]))
        del os.environ["AGENT_STATUS_DIR"]
        self.assertEqual(store.state_root(), Path("/xdg/agent-status"))
        del os.environ["XDG_STATE_HOME"]
        self.assertEqual(store.state_root(), Path.home() / ".local/state/agent-status")

    def test_update_meta_merges(self):
        store.update_meta("s1", cwd="/a")
        meta = store.update_meta("s1", tmux_pane="%3")
        self.assertEqual(meta, {"cwd": "/a", "tmux_pane": "%3"})
        self.assertEqual(store.read_meta("s1"), meta)

    def test_current_roundtrip(self):
        self.assertIsNone(store.read_current("s1", "main"))
        store.write_current("s1", "main", {"blocks": [{"type": "headline", "text": "x"}]})
        self.assertEqual(store.read_current("s1", "main")["blocks"][0]["type"], "headline")

    def test_view_alive_ages_out(self):
        self.assertFalse(store.view_alive("s1"))
        store.touch_heartbeat("s1")
        self.assertTrue(store.view_alive("s1"))
        hb = store.session_dir("s1") / "view.alive"
        old = time.time() - 11
        os.utime(hb, (old, old))
        self.assertFalse(store.view_alive("s1"))

    def test_prune_removes_old_sessions_only(self):
        store.append_event("old", "main", "turn_end", {})
        store.append_event("new", "main", "turn_end", {})
        old = time.time() - 15 * 86400
        d = store.session_dir("old")
        for p in [d, *d.rglob("*")]:
            os.utime(p, (old, old))
        self.assertEqual(store.prune(14), ["old"])
        self.assertEqual(store.list_sessions(), ["new"])

    def test_session_names_cannot_escape_root(self):
        with self.assertRaises(ValueError):
            store.session_dir("../x")
