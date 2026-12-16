import os
import tempfile
import unittest


class StateDirTest(unittest.TestCase):
    """Every test gets its own AGENT_STATUS_DIR."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = self._tmp.name
        self._old = {k: os.environ.get(k) for k in ("AGENT_STATUS_DIR", "XDG_STATE_HOME", "AGENT_STATUS_REGISTRY")}
        os.environ["AGENT_STATUS_DIR"] = os.path.join(self.root, "state")
        os.environ["AGENT_STATUS_REGISTRY"] = os.path.join(self.root, "registry")

    def tearDown(self):
        for k, v in self._old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
        self._tmp.cleanup()
