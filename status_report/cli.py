"""agent-status: put | hook | open | view | show | prune."""

import sys


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    print("agent-status: not implemented yet", file=sys.stderr)
    return 2
