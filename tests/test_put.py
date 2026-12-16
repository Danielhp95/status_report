import json
import os
import statistics
import time
from pathlib import Path

from status_report import store
from status_report.put import put, resolve_target
from tests.helpers import StateDirTest

ENV = {"AGENT_STATUS_SESSION": "s1", "AGENT_STATUS_AGENT": "main"}
BLOCKS = [{"type": "headline", "id": "h", "text": "Working"},
          {"type": "checklist", "id": "plan", "items": [{"text": "a", "state": "doing"}]},
          {"type": "facts", "id": "f", "pairs": [["branch", "x"]]}]


class PutTest(StateDirTest):
    def test_put_full_status_writes_event_and_current(self):
        self.assertEqual(put(["--preset", "feature-dev", "--note", "started"], json.dumps(BLOCKS), ENV), 0)
        [e] = store.read_events("s1")
        self.assertEqual(e["kind"], "status")
        self.assertEqual(e["data"]["note"], "started")
        self.assertEqual(e["data"]["preset"], "feature-dev")
        self.assertFalse(e["data"]["partial"])
        cur = store.read_current("s1", "main")
        self.assertEqual(cur["blocks"], BLOCKS)
        self.assertEqual(cur["preset"], "feature-dev")
        self.assertEqual(store.read_meta("s1")["last_post_main"], e["ts"])

    def test_put_object_form(self):
        put([], json.dumps({"blocks": BLOCKS, "preset": "download", "note": "n"}), ENV)
        self.assertEqual(store.read_current("s1", "main")["preset"], "download")

    def test_put_partial_block_merges(self):
        put([], json.dumps(BLOCKS), ENV)
        new = {"type": "checklist", "items": [{"text": "a", "state": "done"}]}
        self.assertEqual(put(["--block", "plan"], json.dumps(new), ENV), 0)
        cur = store.read_current("s1", "main")["blocks"]
        self.assertEqual(len(cur), 3)
        self.assertEqual(cur[1], dict(new, id="plan"))
        last = store.read_events("s1")[-1]
        self.assertTrue(last["data"]["partial"])
        self.assertEqual(len(last["data"]["blocks"]), 3)

    def test_partial_keeps_preset(self):
        put(["--preset", "download"], json.dumps(BLOCKS), ENV)
        put(["--block", "h"], json.dumps({"type": "headline", "text": "y"}), ENV)
        self.assertEqual(store.read_current("s1", "main")["preset"], "download")

    def test_put_malformed_json_logs_text_block_exit_0(self):
        self.assertEqual(put([], "{not json", ENV), 0)
        cur = store.read_current("s1", "main")["blocks"]
        self.assertEqual(cur[0]["type"], "text")
        self.assertIn("bad status", cur[0]["md"])

    def test_put_helper_agent(self):
        put([], json.dumps(BLOCKS), {"AGENT_STATUS_SESSION": "s1", "AGENT_STATUS_AGENT": "a7"})
        self.assertIsNotNone(store.read_current("s1", "a7"))
        self.assertIsNone(store.read_current("s1", "main"))

    def test_put_resolves_session_from_registry(self):
        reg = Path(os.environ["AGENT_STATUS_REGISTRY"])
        reg.mkdir(parents=True)
        (reg / "4242.json").write_text(json.dumps({"pid": 4242, "sessionId": "abc-1"}))
        self.assertEqual(resolve_target({"CLAUDE_PID": "4242"}), ("abc-1", "main"))
        self.assertEqual(put([], json.dumps(BLOCKS), {"CLAUDE_PID": "4242"}), 0)
        self.assertEqual(store.list_sessions(), ["abc-1"])

    def test_env_beats_registry(self):
        self.assertEqual(resolve_target(dict(ENV, CLAUDE_PID="1")), ("s1", "main"))
        self.assertEqual(resolve_target({"AGENT_STATUS_SESSION": "s2"}), ("s2", "main"))

    def test_put_without_session_exits_2(self):
        self.assertEqual(put([], json.dumps(BLOCKS), {}), 2)
        self.assertEqual(put([], json.dumps(BLOCKS), {"AGENT_STATUS_SESSION": "../evil"}), 2)
        self.assertFalse(Path(os.environ["AGENT_STATUS_DIR"]).exists())

    def test_put_is_fast(self):
        times = []
        for i in range(100):
            t = time.perf_counter()
            put(["--note", str(i)], json.dumps(BLOCKS), ENV)
            times.append(time.perf_counter() - t)
        self.assertLess(statistics.median(times), 0.1)
