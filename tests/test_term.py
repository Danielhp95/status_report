import io
import os
import stat
import subprocess
from contextlib import redirect_stdout
from pathlib import Path

from status_report import cli, pane, store, term
from tests import fixtures
from tests.helpers import StateDirTest


class AnsiTest(StateDirTest):
    def test_ansi_uses_theme_colours(self):
        theme = dict(term.DEFAULT_THEME, accent="#102030", fg="#ffffff")
        out = term.ansi([("accent", "x"), ("bold", "y"), ("new", "z")], theme)
        self.assertIn("\x1b[38;2;16;32;48mx", out)
        self.assertIn("\x1b[1;38;2;255;255;255my", out)
        self.assertIn("\x1b[1;38;2;16;32;48mz", out)
        self.assertTrue(out.endswith("\x1b[0m"))

    def test_load_theme_falls_back(self):
        p = Path(self.root) / "theme.json"
        p.write_text('{"accent": "#000000", "fg": "nope"}')
        t = term.load_theme(p)
        self.assertEqual(t["accent"], "#000000")
        self.assertEqual(t["fg"], term.DEFAULT_THEME["fg"])
        self.assertEqual(term.load_theme(Path(self.root) / "missing.json"), term.DEFAULT_THEME)


class ShowTest(StateDirTest):
    def show(self, *args):
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = cli.main(["show", *args])
        return rc, buf.getvalue()

    def test_show_prints_fixture(self):
        fixtures.caracole()
        rc, out = self.show("cara", "--width", "60")
        self.assertEqual(rc, 0)
        self.assertIn("Card pass done", out)
        self.assertIn("── helpers", out)
        self.assertNotIn("\x1b", out)
        self.assertTrue(all(len(line) <= 60 for line in out.splitlines()))

    def test_show_defaults_to_latest_session(self):
        fixtures.download()
        rc, out = self.show()
        self.assertIn("course videos", out)

    def test_show_unknown_session(self):
        self.assertEqual(self.show("nope")[0], 1)


class OpenTest(StateDirTest):
    def setUp(self):
        super().setUp()
        self.bin = Path(self.root) / "bin"
        self.bin.mkdir()
        self.log = Path(self.root) / "tmux.log"
        tmux = self.bin / "tmux"
        tmux.write_text(f'#!/bin/sh\necho "$@" >> {self.log}\ncase "$1" in\n'
                        f'  display) [ "$4" = "%9" ] && echo %9 && exit 0; exit 1;;\n'
                        f'  split-window) echo %5;;\nesac\n')
        tmux.chmod(tmux.stat().st_mode | stat.S_IEXEC)
        self.env = {"PATH": f"{self.bin}:{os.environ['PATH']}", "AGENT_STATUS_SESSION": "s1", "TMUX_PANE": "%1"}

    def test_open_without_tmux_returns_3(self):
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = pane.open_pane({"AGENT_STATUS_SESSION": "s1"})
        self.assertEqual(rc, 3)
        self.assertIn("agent-status view s1", buf.getvalue())

    def test_open_without_session_returns_2(self):
        with redirect_stdout(io.StringIO()):
            self.assertEqual(pane.open_pane({"TMUX_PANE": "%1"}), 2)

    def test_open_splits_and_records(self):
        with redirect_stdout(io.StringIO()):
            self.assertEqual(pane.open_pane(self.env), 0)
        self.assertEqual(store.read_meta("s1")["view_pane"], "%5")
        call = self.log.read_text()
        self.assertIn("split-window -h -d -l 42% -t %1", call)
        self.assertIn("agent-status view s1", call)
        self.assertIn(f"AGENT_STATUS_DIR={store.state_root()}", call)

    def test_open_reuses_live_pane(self):
        store.update_meta("s1", view_pane="%9")
        with redirect_stdout(io.StringIO()):
            self.assertEqual(pane.open_pane(self.env), 0)
        self.assertNotIn("split-window", self.log.read_text())

    def test_open_replaces_dead_pane(self):
        store.update_meta("s1", view_pane="%3")
        with redirect_stdout(io.StringIO()):
            self.assertEqual(pane.open_pane(self.env), 0)
        self.assertEqual(store.read_meta("s1")["view_pane"], "%5")


class PruneCliTest(StateDirTest):
    def test_prune_cli(self):
        store.append_event("x", "main", "turn_end", {})
        with redirect_stdout(io.StringIO()):
            self.assertEqual(cli.main(["prune", "--days", "14"]), 0)
        self.assertEqual(store.list_sessions(), ["x"])


class VersionTest(StateDirTest):
    def test_module_runs(self):
        out = subprocess.run(["python", "-m", "status_report", "--version"], capture_output=True, text=True,
                             cwd=Path(__file__).parent.parent)
        self.assertTrue(out.stdout.startswith("agent-status "))
