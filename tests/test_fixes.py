"""Final review findings, each pinned by a test."""

import json
import os
import threading
import time

from status_report import hooks, model, store, term
from status_report.render import block_lines, view_lines
from tests.helpers import StateDirTest

ENV = {"TMUX_PANE": "%4"}


def text(lines):
    return ["".join(t for _, t in line) for line in lines]


def start(session, source, now):
    hooks.handle("SessionStart", {"session_id": session, "cwd": "/p", "source": source}, ENV, now)


class ResumeCycleTest(StateDirTest):
    def test_resume_after_clear_does_not_cycle(self):
        now = time.time()
        store.update_meta("A", tmux_pane="%4", view_pane="%9")
        store.touch_heartbeat("A")
        start("B", "clear", now)            # A -> B
        store.touch_heartbeat("B")
        start("A", "resume", now + 1)       # back to A in the same pane
        self.assertEqual(term._follow("A"), "A")
        self.assertEqual(term._follow("B"), "A")
        self.assertEqual([h.kind for h in model.load("A").history].count("divider"), 1)

    def test_follow_stops_at_a_cycle(self):
        store.update_meta("X", next="Y")
        store.update_meta("Y", next="X")
        self.assertIn(term._follow("X"), ("X", "Y"))
        self.assertEqual(term._follow("X"), term._follow("X"))


class FailureHookTest(StateDirTest):
    def test_post_tool_failure_logs_failed_command(self):
        hooks.handle("PostToolUseFailure", {"session_id": "s1", "tool_name": "Bash", "error": "Exit code 1",
                                            "tool_input": {"command": "make", "description": "Build"}, "is_interrupt": False},
                     ENV, time.time())
        [e] = [e for e in store.read_events("s1") if e["kind"] == "command"]
        self.assertEqual(e["data"]["summary"], "Build")
        self.assertFalse(e["data"]["ok"])

    def test_hooks_json_has_failure_event(self):
        spec = json.loads(open(os.path.join(os.path.dirname(__file__), "..", "nix", "hooks.json")).read())
        self.assertIn("PostToolUseFailure", spec)


class HelpersVisibleTest(StateDirTest):
    def test_long_main_keeps_helpers_and_history(self):
        s = "long"
        blocks = [{"type": "checklist", "items": [{"text": f"item {i}", "state": "todo"} for i in range(200)]}]
        store.write_current(s, "main", {"ts": store.now_iso(), "blocks": blocks})
        for i in range(7):
            store.append_event(s, f"h{i}", "agent_start", {"agent": f"h{i}", "agent_type": f"lane{i}"})
        for i in range(10):
            store.append_event(s, "main", "status", {"blocks": blocks, "note": f"n{i}"})
        out = text(view_lines(model.load(s), 30, 30, 0, time.time()))
        self.assertEqual(len(out), 30)
        self.assertGreaterEqual(sum(line.startswith("● ") for line in out), 3)
        hist = out.index(next(x for x in out if x.startswith("── history")))
        self.assertGreaterEqual(len([x for x in out[hist + 1:] if x.strip()]), 3)


class PruneDailyTest(StateDirTest):
    def test_session_start_prunes_at_most_daily(self):
        now = time.time()
        store.append_event("old", "main", "turn_end", {})
        d = store.session_dir("old")
        for p in [d, *d.rglob("*")]:
            os.utime(p, (now - 20 * 86400, now - 20 * 86400))
        start("s1", "startup", now)
        self.assertNotIn("old", store.list_sessions())
        store.append_event("old2", "main", "turn_end", {})
        d = store.session_dir("old2")
        for p in [d, *d.rglob("*")]:
            os.utime(p, (now - 20 * 86400, now - 20 * 86400))
        start("s2", "startup", now + 3600)
        self.assertIn("old2", store.list_sessions())
        start("s3", "startup", now + 90000)
        self.assertNotIn("old2", store.list_sessions())


class RenderGuardTest(StateDirTest):
    def test_non_finite_numbers_do_not_raise(self):
        for b in ({"type": "progress", "done": float("nan"), "total": 10},
                  {"type": "progress", "done": 1e400, "total": 10},
                  {"type": "progress", "done": 3, "total": 1e-320}):
            block_lines(b, 40, [])

    def test_a_failing_block_draws_an_error_line(self):
        from status_report import render
        orig = render.BLOCKS["headline"]
        render.BLOCKS["headline"] = lambda *a: 1 / 0
        try:
            out = text(block_lines({"type": "headline", "text": "x"}, 40, []))
        finally:
            render.BLOCKS["headline"] = orig
        self.assertTrue(out[0].startswith("⚠ cannot draw headline"))


class HelperFinishedTest(StateDirTest):
    def test_helper_finished_per_claude_meta_is_not_running(self):
        s = "fin"
        root = self.root + "/proj"
        os.makedirs(f"{root}/{s}/subagents")
        with open(f"{root}/{s}/subagents/agent-h1.meta.json", "w") as f:
            json.dump({"description": "lane", "stoppedByUser": True}, f)
        store.append_event(s, "h1", "agent_start", {"agent": "h1", "agent_type": "general-purpose"})
        store.update_meta(s, transcript=f"{root}/{s}.jsonl")
        self.assertFalse(model.load(s).helpers[0].running)


class MetaLockTest(StateDirTest):
    def test_concurrent_meta_updates_keep_every_key(self):
        store.update_meta("m", base=1)

        def worker(i):
            for j in range(10):
                store.update_meta("m", **{f"k{i}_{j}": j})
        threads = [threading.Thread(target=worker, args=(i,)) for i in range(16)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        self.assertEqual(len(store.read_meta("m")), 161)
