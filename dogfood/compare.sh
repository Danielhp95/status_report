#!/usr/bin/env bash
# dogfood/compare.sh [run dir] [speed=2]
# Replays a recorded dogfood session live into a fresh state dir and shows it
# in three views side by side in a new tmux window: Rust gloss | Go | Rust classic.
# Attach with: tmux -L as-compare attach      (q in a view closes it)
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
run=${1:-$(ls -d /tmp/claude-1000/s/576744849835/scratchpad/dogfood/feature-* | tail -1)}
speed=${2:-2}
bin=$repo/target/release
gobin=${AGENT_STATUS_VIEW_GO:-$repo/result-go/bin/agent-status-view-go}
state=$(mktemp -d)/state
mkdir -p "$state"
T() { tmux -L as-compare "$@"; }
T kill-server 2>/dev/null || true
python3 "$repo/dogfood/replay.py" "$run" "$state" "$speed" > "$state/.sid" &
for _ in $(seq 50); do [ -s "$state/.sid" ] && break; sleep 0.1; done
sid=$(head -1 "$state/.sid")
env_="AGENT_STATUS_DIR=$state AGENT_STATUS_BIN=$bin/agent-status"
T -f /dev/null new-session -d -x 260 -y 52 -s cmp "env $env_ $bin/agent-status-view $sid"
T set -g pane-border-status top
T set -g pane-border-format ' #{pane_title} '
T select-pane -t cmp:0.0 -T 'Rust · gloss'
T split-window -h -t cmp:0.0 "env $env_ $gobin $sid"
T select-pane -t cmp:0.1 -T 'Go · Bubble Tea'
T split-window -h -t cmp:0.1 "env $env_ AGENT_STATUS_STYLE=classic $bin/agent-status-view $sid"
T select-pane -t cmp:0.2 -T 'Rust · classic'
T select-layout -t cmp even-horizontal
echo "replaying $(basename "$run") at ${speed}x into $state (session $sid)"
echo "attach: tmux -L as-compare attach"
