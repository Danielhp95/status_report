import unittest

from status_report.blocks import merge_block, normalize_blocks, tool_summary


class BlocksTest(unittest.TestCase):
    def test_normalize_bad_input_becomes_text_block(self):
        self.assertEqual(normalize_blocks({"type": "headline"})[0]["type"], "text")
        self.assertIn("bad status", normalize_blocks("x")[0]["md"])
        out = normalize_blocks([{"type": "headline", "text": "ok"}, 3, {"no": "type"}])
        self.assertEqual([b["type"] for b in out], ["headline", "text", "text"])

    def test_normalize_keeps_unknown_types(self):
        self.assertEqual(normalize_blocks([{"type": "sparkline", "text": "~"}]), [{"type": "sparkline", "text": "~"}])

    def test_merge_block_replaces_by_id(self):
        blocks = [{"type": "headline", "id": "h", "text": "a"}, {"type": "checklist", "id": "plan", "items": []}]
        out = merge_block(blocks, {"type": "checklist", "id": "plan", "items": [{"text": "x", "state": "done"}]})
        self.assertEqual(len(out), 2)
        self.assertEqual(out[1]["items"][0]["text"], "x")
        self.assertEqual(len(merge_block(blocks, {"type": "facts", "id": "f", "pairs": []})), 3)


class ToolSummaryTest(unittest.TestCase):
    def test_bash_prefers_description(self):
        self.assertEqual(tool_summary("Bash", {"command": "ls -la", "description": "List files"}, {}), ("List files", True))
        self.assertEqual(tool_summary("Bash", {"command": "make\nmore"}, {"interrupted": True}), ("make", False))

    def test_file_tools_show_basename(self):
        self.assertEqual(tool_summary("Edit", {"file_path": "/a/b/c.py"}, {})[0], "Edit c.py")

    def test_agent_and_search(self):
        self.assertEqual(tool_summary("Agent", {"description": "Fix lane"}, {})[0], "Agent: Fix lane")
        self.assertEqual(tool_summary("Grep", {"pattern": "foo"}, {})[0], "Grep foo")
        self.assertEqual(tool_summary("WebSearch", {"query": "q"}, {})[0], "WebSearch q")
        self.assertEqual(tool_summary("TodoWrite", {}, None), ("TodoWrite", True))

    def test_error_response(self):
        self.assertFalse(tool_summary("Read", {"file_path": "x"}, {"is_error": True})[1])

    def test_summary_capped(self):
        self.assertEqual(len(tool_summary("Bash", {"command": "x" * 500}, {})[0]), 120)
