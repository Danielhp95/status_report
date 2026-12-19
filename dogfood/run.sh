#!/usr/bin/env bash
# dogfood/run.sh <scenario> [model] [bin-dir]
# Runs a real headless Claude Code session on a scenario in a private tmux
# server, with agent-status's hooks, skill and CLAUDE.md lines, and snapshots
# the status pane every 5 s (plain and ANSI) until the session ends.
set -euo pipefail
scenario=$1; model=${2:-sonnet}
repo=${DOGFOOD_REPO:-$(cd "$(dirname "$0")/.." && pwd)}
bin=${3:-$repo/target/release}
stamp=$(date +%Y%m%d-%H%M%S)
out=${DOGFOOD_OUT:-${TMPDIR:-/tmp}/agent-status-dogfood}/$scenario-$stamp
work=$out/work; state=$out/state; snaps=$out/snaps
mkdir -p "$work" "$state" "$snaps" "$out/decoy" "$out/bin"
# This build, through wrappers that name the run's store. The session itself gets a
# decoy AGENT_STATUS_DIR: hooks installed system-wide (managed settings) run in every
# claude and follow that variable, so they write their events there, not into ours.
for b in agent-status agent-status-view; do
  printf '#!/usr/bin/env bash\nAGENT_STATUS_DIR=%q exec %q "$@"\n' "$state" "$bin/$b" > "$out/bin/$b"
  chmod +x "$out/bin/$b"
done
cp -r "$repo/dogfood/scenarios/$scenario/." "$work/"
mkdir -p "$work/.claude/skills/agent-status"
cp "$repo/skill/SKILL.md" "$work/.claude/skills/agent-status/SKILL.md"
# hooks pointing at this build
sed "s|@agentStatus@|$out/bin/agent-status|g" "$repo/nix/hooks.json" | jq '{hooks: .}' > "$out/settings.json"
prompt=$(cat "$work/prompt.txt")
sock="as-dog-$scenario"
T() { tmux -L "$sock" "$@"; }
T kill-server 2>/dev/null || true
server_pid=""
if [ -f "$work/server.py" ]; then
  python3 "$work/server.py" 8765 & server_pid=$!
fi
mkdir -p "$out/cfg"
ln -sf "$HOME/.claude/.credentials.json" "$out/cfg/.credentials.json"
cp "$HOME/.claude.json" "$out/cfg/.claude.json"
cat > "$out/session.sh" <<EOF
#!/usr/bin/env bash
cd "$work"
export PATH="$out/bin:\$PATH" AGENT_STATUS_DIR="$out/decoy"
# a private Claude config: credentials only, so no installed skills or CLAUDE.md leak in
export CLAUDE_CONFIG_DIR="$out/cfg"
claude -p --model "$model" --settings "$out/settings.json" \\
  --append-system-prompt "\$(cat "$repo/nix/context.md")" \\
  --allowedTools "Bash,Read,Write,Edit,Agent,Glob,Grep,TodoWrite" \\
  -- "\$(cat "$work/prompt.txt")" > "$out/claude.out" 2>&1
echo "exit \$?" >> "$out/claude.out"
EOF
chmod +x "$out/session.sh"
T -f /dev/null new -d -x 200 -y 50 -s dog "$out/session.sh"
T set -g remain-on-exit on
echo "out=$out"
n=0
while :; do
  sleep 5
  n=$((n+1))
  panes=$(T list-panes -t dog -F '#{pane_id} #{pane_dead}' 2>/dev/null || true)
  view=$(jq -r '.view_pane // empty' "$state"/*/meta.json 2>/dev/null | head -1 || true)
  if [ -n "$view" ]; then
    T capture-pane -p -t "$view" > "$snaps/$(printf %04d $n).txt" 2>/dev/null || true
    T capture-pane -p -e -t "$view" > "$snaps/$(printf %04d $n).ansi" 2>/dev/null || true
  fi
  main=$(echo "$panes" | head -1)
  if [[ "$main" == *" 1" ]]; then break; fi
  if [ $n -gt ${DOGFOOD_MAX_TICKS:-480} ]; then echo "timeout"; break; fi
done
# a final snapshot of the view
[ -n "${view:-}" ] && T capture-pane -p -t "$view" > "$snaps/final.txt" 2>/dev/null || true
[ -n "$server_pid" ] && kill "$server_pid" 2>/dev/null || true
T kill-server 2>/dev/null || true
echo "done: $(ls "$snaps" | wc -l) snapshots in $snaps"
