import io
import json
import time
from contextlib import redirect_stdout
from unittest import mock

from status_report import cli, hooks, store
from tests.helpers import StateDirTest

BASE = {"session_id": "s1", "transcript_path": "/p/s1.jsonl", "cwd": "/home/u/proj"}
ENV = {"TMUX_PANE": "%4"}


def payload(event, **kw):
    return dict(BASE, hook_event_name=event, **kw)


def bash(cmd, **kw):
    return {"tool_name": "Bash", "tool_input": {"command": cmd, "description": "d"}, **kw}


class HookTest(StateDirTest):
    def handle(self, event, now=None, env=ENV, **kw):
        return hooks.handle(event, payload(event, **kw), env, now or time.time())

    def test_meta_recorded_once(self):
        self.handle("Stop")
        self.assertEqual(store.read_meta("s1"), {"cwd": "/home/u/proj", "transcript": "/p/s1.jsonl", "tmux_pane": "%4"})

    def test_pre_tool_rewrites_agent_status_commands(self):
        out = self.handle("PreToolUse", **bash("agent-status put --note x <<'EOF'\n[]\nEOF"))
        new = out["hookSpecificOutput"]["updatedInput"]
        self.assertEqual(out["hookSpecificOutput"]["hookEventName"], "PreToolUse")
        self.assertTrue(new["command"].startswith("export AGENT_STATUS_SESSION=s1 AGENT_STATUS_AGENT=main;\n"))
        self.assertEqual(new["description"], "d")
        helper = self.handle("PreToolUse", agent_id="a9", **bash("agent-status put"))
        self.assertIn("AGENT_STATUS_AGENT=a9;", helper["hookSpecificOutput"]["updatedInput"]["command"])

    def test_pre_tool_prefix_preserves_heredoc(self):
        cmd = "export X=1; agent-status put <<'EOF'\n[{\"type\": \"text\", \"md\": \"$HOME `x`\"}]\nEOF"
        new = self.handle("PreToolUse", **bash(cmd))["hookSpecificOutput"]["updatedInput"]["command"]
        self.assertEqual(new.split("\n", 1)[1], cmd)

    def test_pre_tool_leaves_other_commands(self):
        self.assertIsNone(self.handle("PreToolUse", **bash("ls")))
        self.assertIsNone(self.handle("PreToolUse", tool_name="Read", tool_input={"file_path": "agent-status put"}))

    def test_post_tool_logs_command(self):
        self.assertIsNone(self.handle("PostToolUse", tool_response={"stdout": ""}, **bash("make")))
        self.handle("PostToolUse", agent_id="a1", tool_name="Read", tool_input={"file_path": "/x/y.py"}, tool_response={})
        cmds = [(e["agent"], e["data"]["summary"]) for e in store.read_events("s1") if e["kind"] == "command"]
        self.assertEqual(cmds, [("main", "d"), ("a1", "Read y.py")])

    def test_post_tool_skips_own_commands_and_handback(self):
        self.handle("PostToolUse", **bash("agent-status put"))
        self.handle("PostToolUse", tool_name="SubagentHandback", tool_input={})
        self.assertEqual([e for e in store.read_events("s1") if e["kind"] == "command"], [])

    def test_lifecycle_events(self):
        self.handle("SubagentStart", agent_id="a1", agent_type="general-purpose")
        self.handle("SubagentStop", agent_id="a1", agent_type="general-purpose")
        self.handle("Stop")
        self.handle("UserPromptSubmit", prompt="secret words")
        events = store.read_events("s1")
        self.assertEqual([e["kind"] for e in events], ["agent_start", "agent_stop", "turn_end", "prompt"])
        self.assertEqual(events[0]["data"], {"agent": "a1", "agent_type": "general-purpose"})
        self.assertEqual(events[0]["agent"], "a1")
        self.assertNotIn("secret", json.dumps(events))

    def test_nudge_only_when_view_alive_and_stale(self):
        now = time.time()
        self.assertIsNone(self.handle("PostToolUse", now, **bash("ls")))  # no view
        store.touch_heartbeat("s1")
        store.update_meta("s1", last_post_main=store.now_iso(now - 60))
        self.assertIsNone(self.handle("PostToolUse", now, **bash("ls")))  # fresh post
        store.update_meta("s1", last_post_main=store.now_iso(now - 700))
        out = self.handle("PostToolUse", now, **bash("ls"))
        ctx = out["hookSpecificOutput"]["additionalContext"]
        self.assertEqual(out["hookSpecificOutput"]["hookEventName"], "PostToolUse")
        self.assertIn("11 min ago", ctx)
        self.assertIn("agent-status put", ctx)

    def test_nudge_never_posted(self):
        store.touch_heartbeat("s1")
        self.assertIn("not posted", self.handle("PostToolUse", **bash("ls"))["hookSpecificOutput"]["additionalContext"])

    def test_nudge_rate_limited(self):
        now = time.time()
        store.touch_heartbeat("s1")
        store.update_meta("s1", last_post_main=store.now_iso(now - 700))
        self.assertIsNotNone(self.handle("PostToolUse", now, **bash("ls")))
        self.assertIsNone(self.handle("PostToolUse", now + 300, **bash("ls")))
        store.touch_heartbeat("s1")
        self.assertIsNotNone(self.handle("PostToolUse", now + 601, **bash("ls")))

    def test_helpers_nudged_only_after_posting(self):
        now = time.time()
        store.touch_heartbeat("s1")
        store.update_meta("s1", last_post_main=store.now_iso(now))
        self.assertIsNone(self.handle("PostToolUse", now, agent_id="h1", **bash("ls")))
        store.update_meta("s1", last_post_h1=store.now_iso(now - 700))
        self.assertIsNotNone(self.handle("PostToolUse", now, agent_id="h1", **bash("ls")))

    def test_session_start_clear_links_previous(self):
        store.update_meta("old", tmux_pane="%4", view_pane="%9")
        store.touch_heartbeat("old")
        store.update_meta("other", tmux_pane="%7")
        store.touch_heartbeat("other")
        hooks.handle("SessionStart", dict(BASE, session_id="new", source="clear"), ENV, time.time())
        self.assertEqual(store.read_meta("new")["previous"], "old")
        self.assertEqual(store.read_meta("new")["view_pane"], "%9")
        self.assertEqual(store.read_meta("old")["next"], "new")
        self.assertNotIn("next", store.read_meta("other"))

    def test_session_start_startup_does_not_link(self):
        store.update_meta("old", tmux_pane="%4")
        store.touch_heartbeat("old")
        hooks.handle("SessionStart", dict(BASE, session_id="new", source="startup"), ENV, time.time())
        self.assertNotIn("previous", store.read_meta("new"))

    def test_bad_session_id_ignored(self):
        self.assertIsNone(hooks.handle("Stop", dict(BASE, session_id="../x"), ENV, time.time()))
        self.assertEqual(store.list_sessions(), [])


class HookCliTest(StateDirTest):
    def run_cli(self, event, stdin):
        buf = io.StringIO()
        with mock.patch("sys.stdin", io.StringIO(stdin)), redirect_stdout(buf):
            rc = cli.main(["hook", event])
        return rc, buf.getvalue()

    def test_hook_cli_never_raises(self):
        self.assertEqual(self.run_cli("PostToolUse", "{garbage"), (0, ""))
        self.assertEqual(self.run_cli("PostToolUse", "[]"), (0, ""))
        with mock.patch("status_report.hooks.handle", side_effect=RuntimeError("boom")):
            self.assertEqual(self.run_cli("Stop", json.dumps(payload("Stop"))), (0, ""))

    def test_hook_cli_prints_json(self):
        rc, out = self.run_cli("PreToolUse", json.dumps(payload("PreToolUse", **bash("agent-status put"))))
        self.assertEqual(rc, 0)
        self.assertIn("updatedInput", json.loads(out)["hookSpecificOutput"])

    def test_hooks_json_lists_eight_events(self):
        import pathlib
        spec = json.loads((pathlib.Path(__file__).parent.parent / "nix" / "hooks.json").read_text())
        self.assertEqual(set(spec), {"PreToolUse", "PostToolUse", "SubagentStart", "SubagentStop", "Stop",
                                     "UserPromptSubmit", "SessionStart", "PostToolUseFailure"})
        self.assertEqual(spec["PreToolUse"][0]["matcher"], "Bash")
        for event, entries in spec.items():
            self.assertEqual(entries[0]["hooks"][0]["command"], f"@agentStatus@ hook {event}")
