import unittest

from status_report.render import block_lines, cell_width, fit, wrap


def text(lines):
    return ["".join(t for _, t in line) for line in lines]


CMDS = [{"ts": f"2026-12-15T12:0{i}:00Z", "data": {"summary": f"cmd {i}", "ok": i != 3}} for i in range(8)]

ALL_BLOCKS = [
    {"type": "headline", "text": "Card pass done 🎸 カード完了; Sites and sheet pass under way, with a long tail of words"},
    {"type": "phase", "name": "implementing", "steps": ["planning", "implementing", "review", "release"], "current": "implementing"},
    {"type": "progress", "done": 312, "total": 1040, "unit": "videos", "eta": "25 min"},
    {"type": "checklist", "title": "plan", "items": [
        {"text": "done thing", "state": "done"}, {"text": "doing 漢字漢字漢字漢字漢字漢字漢字", "state": "doing"},
        {"text": "todo", "state": "todo"}, {"text": "blocked", "state": "blocked"}, {"text": "you", "state": "waiting-on-you"}]},
    {"type": "question", "q": "why did mission_complete drop after 40k? 🤔", "guess": "lr warmup ends", "confidence": "low"},
    {"type": "facts", "pairs": [["branch", "fix/one-site-search"], ["pushed", "no"], ["load", "1.5"]]},
    {"type": "calls", "items": ["site marks 20 px wide", "key in a tap bubble 👆"]},
    {"type": "text", "md": "**Bold** start\n- bullet one\n- bullet two with 絵文字 🎉🎉🎉🎉"},
    {"type": "commands", "n": 3},
    {"type": "image", "path": "/tmp/plot.png", "caption": "reward components"},
    {"type": "sparkline", "values": [1, 2, 3]},
    {"type": "sparkline", "text": "▁▂▃"},
]


class WidthTest(unittest.TestCase):
    def test_cell_width(self):
        self.assertEqual(cell_width("abc"), 3)
        self.assertEqual(cell_width("漢字"), 4)
        self.assertEqual(cell_width("🎸"), 2)
        self.assertEqual(cell_width("é"), 1)

    def test_fit_truncates_with_ellipsis(self):
        line = fit([("fg", "hello "), ("bold", "world")], 8)
        self.assertEqual(text([line]), ["hello w…"])
        self.assertEqual(fit([("fg", "漢字漢字")], 5), [("fg", "漢字…")])

    def test_wrap(self):
        self.assertEqual(text(wrap("aa bb cc", 5, "fg")), ["aa bb", "cc"])
        self.assertEqual(text(wrap("abcdefgh", 3, "fg")), ["abc", "def", "gh"])


class BlockTest(unittest.TestCase):
    def lines(self, block, width=60):
        return block_lines(block, width, CMDS)

    def test_headline(self):
        out = self.lines({"type": "headline", "text": "Card pass done."})
        self.assertEqual(out, [[("bold", "Card pass done.")]])

    def test_phase_steps(self):
        out = self.lines(ALL_BLOCKS[1])
        self.assertEqual(text(out), ["planning › implementing › review › release"])
        self.assertIn(("accent", "implementing"), out[0])
        self.assertIn(("dim", "planning"), out[0])

    def test_phase_name_only(self):
        self.assertEqual(text(self.lines({"type": "phase", "name": "fixing"})), ["phase: fixing"])

    def test_progress(self):
        [line] = text(self.lines(ALL_BLOCKS[2]))
        self.assertTrue(line.startswith("█"))
        self.assertIn("312/1040 videos · eta 25 min", line)
        self.assertEqual(text(self.lines({"type": "progress", "done": 312, "unit": "videos"})), ["312 videos"])

    def test_checklist_marks(self):
        out = self.lines(ALL_BLOCKS[3])
        self.assertEqual(out[0], [("dim", "plan")])
        self.assertEqual([line[0] for line in out[1:]], [
            ("sage", "✓ "), ("accent", "▸ "), ("dim", "☐ "), ("error", "✗ "), ("gold", "? ")])

    def test_question(self):
        self.assertEqual(text(self.lines(ALL_BLOCKS[4])),
                         ["Q: why did mission_complete drop after 40k? 🤔", "   guess: lr warmup ends (low)"])

    def test_facts(self):
        self.assertEqual(text(self.lines(ALL_BLOCKS[5])), ["branch: fix/one-site-search · pushed: no · load: 1.5"])

    def test_calls(self):
        self.assertEqual(text(self.lines(ALL_BLOCKS[6])), ["calls:", "• site marks 20 px wide", "• key in a tap bubble 👆"])

    def test_text_markdown(self):
        out = self.lines(ALL_BLOCKS[7])
        self.assertEqual(out[0][0], ("bold", "Bold"))
        self.assertEqual(text(out)[1], "• bullet one")

    def test_commands_last_n_with_failures(self):
        out = self.lines({"type": "commands", "n": 3})
        self.assertEqual(len(out), 3)
        self.assertTrue(text(out)[-1].endswith("cmd 7"))
        self.assertEqual(self.lines({"type": "commands"}).__len__(), 5)
        failed = [line for line in self.lines({"type": "commands", "n": 8}) if line[-1][0] == "error"]
        self.assertEqual(len(failed), 1)

    def test_image_caption(self):
        self.assertEqual(text(self.lines(ALL_BLOCKS[9])), ["▣ reward components /tmp/plot.png"])

    def test_unknown_uses_text_then_json(self):
        self.assertEqual(self.lines(ALL_BLOCKS[11]), [[("dim", "▁▂▃")]])
        self.assertTrue(text(self.lines(ALL_BLOCKS[10]))[0].startswith('{"type":"sparkline"'))

    def test_bad_field_types_do_not_raise(self):
        for b in [{"type": "checklist", "items": "x"}, {"type": "progress", "done": "a"}, {"type": "facts", "pairs": [1]},
                  {"type": "headline"}, {"type": "question"}, {"type": "calls", "items": None}, {"type": "phase"}]:
            block_lines(b, 40, CMDS)

    def test_blocks_never_exceed_width(self):
        for width in (30, 50, 120):
            for b in ALL_BLOCKS:
                for line in block_lines(b, width, CMDS):
                    self.assertLessEqual(cell_width("".join(t for _, t in line)), width, (width, b["type"]))
