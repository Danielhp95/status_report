import json
import time

from status_report import model, store
from status_report.render import line_width, view_lines
from tests import fixtures
from tests.helpers import StateDirTest


def text(lines):
    return ["".join(t for _, t in line) for line in lines]


class ModelTest(StateDirTest):
    def test_load_caracole_main_and_helpers(self):
        s = fixtures.caracole(transcript_root=self.root + "/proj")
        v = model.load(s)
        self.assertEqual(v.title, "caracole")
        self.assertEqual(v.main.preset, "feature-dev")
        self.assertEqual(v.main.blocks[0]["text"], fixtures.FEATURE_DEV[0]["text"])
        self.assertEqual([c["data"]["summary"] for c in v.main.commands], ["git log --oneline"])
        by = {h.agent: h for h in v.helpers}
        self.assertEqual(by["a1"].label, "impl-sites")
        self.assertTrue(by["a1"].running)
        self.assertEqual(by["a1"].last_command, "pytest tests/viewer")
        self.assertEqual(by["a2"].label, "general-purpose")
        self.assertEqual(by["a2"].headline, "editing viewer files")
        self.assertFalse(by["a3"].running)
        self.assertEqual(by["a3"].label, "reviewer")

    def test_layout_change_marked(self):
        v = model.load(fixtures.caracole())
        kinds = [h.kind for h in v.history]
        self.assertEqual(kinds.count("layout"), 1)
        layout = next(h for h in v.history if h.kind == "layout")
        self.assertIn("feature-dev", layout.text)

    def test_history_newest_first_with_notes(self):
        v = model.load(fixtures.caracole())
        self.assertGreater(v.history[0].ts, v.history[-1].ts)
        self.assertIn("planning", [h.text for h in v.history])

    def test_is_new_until_prompt(self):
        s = fixtures.caracole()
        v = model.load(s)
        recent = [h for h in v.history if store.parse_iso(h.ts) > time.time() - 900]
        self.assertTrue(recent and all(h.is_new for h in recent))
        self.assertFalse(any(h.is_new for h in v.history if store.parse_iso(h.ts) < time.time() - 900))
        store.append_event(s, "main", "prompt", {})
        self.assertFalse(any(h.is_new for h in model.load(s).history))

    def test_seen_at_counts_as_looked(self):
        s = fixtures.caracole()
        store.update_meta(s, seen_at=store.now_iso())
        self.assertFalse(any(h.is_new for h in model.load(s).history))

    def test_previous_session_divider(self):
        fixtures.download("old")
        s = fixtures.investigation("new")
        store.update_meta(s, previous="old")
        v = model.load(s)
        kinds = [h.kind for h in v.history]
        self.assertIn("divider", kinds)
        after = v.history[kinds.index("divider") + 1:]
        self.assertTrue(any("course videos" in h.text for h in after))

    def test_workflow_helpers_grouped(self):
        s = "wf"
        root = self.root + "/proj"
        sub = f"{root}/{s}/subagents/workflows/wf_abc"
        import os
        os.makedirs(sub)
        for i in range(6):
            store.append_event(s, f"w{i}", "agent_start", {"agent": f"w{i}", "agent_type": "general-purpose"})
            with open(f"{sub}/agent-w{i}.meta.json", "w") as f:
                json.dump({"description": f"lane {i}", "spawnDepth": 1}, f)
        store.append_event(s, "w0", "agent_stop", {"agent": "w0"})
        store.append_event(s, "n1", "agent_start", {"agent": "n1", "agent_type": "Explore"})
        os.makedirs(f"{root}/{s}/subagents", exist_ok=True)
        with open(f"{root}/{s}/subagents/agent-n1.meta.json", "w") as f:
            json.dump({"description": "deep", "spawnDepth": 2}, f)
        store.update_meta(s, transcript=f"{root}/{s}.jsonl")
        v = model.load(s)
        self.assertEqual({h.group for h in v.helpers if h.kind == "workflow"}, {"wf_abc"})
        self.assertEqual([h.kind for h in v.helpers if h.agent == "n1"], ["nested"])
        out = text(view_lines(v, 70, 30, 0, time.time()))
        self.assertTrue(any("wf_abc" in line and "5 running" in line and "1 done" in line for line in out))
        self.assertTrue(any("1 nested" in line for line in out))
        helpers = out[out.index(next(x for x in out if x.startswith("── helpers"))):]
        helpers = helpers[:helpers.index(next(x for x in helpers if x.startswith("── history")))]
        self.assertFalse(any("lane 3" in line for line in helpers))


class LayoutTest(StateDirTest):
    def test_view_lines_exact_height(self):
        v = model.load(fixtures.caracole())
        for h in (10, 40):
            out = view_lines(v, 60, h, 0, time.time())
            self.assertEqual(len(out), h)
            self.assertTrue(all(line_width(line) <= 60 for line in out))

    def test_sections_present(self):
        out = text(view_lines(model.load(fixtures.caracole()), 70, 40, 0, time.time()))
        self.assertTrue(out[0].startswith("caracole · feature-dev · implementing"))
        self.assertTrue(any(line.startswith("── helpers") for line in out))
        self.assertTrue(any(line.startswith("── history") for line in out))
        self.assertTrue(any("● general-purpose" in line and "editing viewer files" in line for line in out))
        self.assertTrue(any("◦ code-reviewer done" in line for line in out))

    def test_header_updated_ago(self):
        out = text(view_lines(model.load(fixtures.download()), 60, 12, 0, time.time()))
        self.assertTrue(out[0].rstrip().endswith("updated 1m ago"), out[0])
        store.append_event("empty", "main", "turn_end", {})
        out = text(view_lines(model.load("empty"), 60, 12, 0, time.time()))
        self.assertTrue(out[0].rstrip().endswith("no status yet"))

    def test_new_items_marked(self):
        out = view_lines(model.load(fixtures.caracole()), 70, 40, 0, time.time())
        self.assertTrue(any(seg == ("new", "★ ") for line in out for seg in line))

    def test_history_scrolls(self):
        s = fixtures.caracole()
        for i in range(30):
            store.append_event(s, "main", "status", {"blocks": fixtures.FEATURE_DEV, "note": f"step {i}", "partial": False})
        a = text(view_lines(model.load(s), 60, 22, 0, time.time()))
        b = text(view_lines(model.load(s), 60, 22, 2, time.time()))
        self.assertNotEqual(a[-3:], b[-3:])

    def test_finished_helpers_fold(self):
        s = "fold"
        for i in range(5):
            store.append_event(s, f"x{i}", "agent_start", {"agent": f"x{i}", "agent_type": "t"})
            store.append_event(s, f"x{i}", "agent_stop", {"agent": f"x{i}"})
        out = text(view_lines(model.load(s), 60, 20, 0, time.time()))
        self.assertTrue(any("◦ 5 finished" in line for line in out))

    def test_main_capped_to_leave_room(self):
        s = "big"
        blocks = [{"type": "checklist", "items": [{"text": f"item {i}", "state": "todo"} for i in range(200)]}]
        store.write_current(s, "main", {"ts": store.now_iso(), "blocks": blocks})
        out = text(view_lines(model.load(s), 60, 20, 0, time.time()))
        self.assertEqual(len(out), 20)
        self.assertTrue(any("more lines" in line for line in out))
        self.assertTrue(any(line.startswith("── history") for line in out))

    def test_view_lines_large_history_is_fast(self):
        s = fixtures.caracole()
        for i in range(5000):
            store.append_event(s, "main", "command", {"tool": "Bash", "summary": f"c{i}", "ok": True})
            if i % 50 == 0:
                store.append_event(s, "main", "status", {"blocks": fixtures.FEATURE_DEV, "note": f"n{i}", "partial": False})
        t = time.perf_counter()
        view_lines(model.load(s), 80, 50, 10, time.time())
        self.assertLess(time.perf_counter() - t, 0.3)


class OrderTest(StateDirTest):
    def test_history_sorted_by_time_even_when_written_out_of_order(self):
        s = "ooo"
        store.append_event(s, "main", "status", {"blocks": [], "note": "late"}, ts=fixtures.at(1))
        store.append_event(s, "main", "status", {"blocks": [], "note": "early"}, ts=fixtures.at(30))
        self.assertEqual([h.text for h in model.load(s).history], ["late", "early"])
