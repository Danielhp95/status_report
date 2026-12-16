#!/usr/bin/env bash
# Simulated model-weights setup: four files at ~7 MB/s, one stall, git-lfs style progress lines.
set -u
mkdir -p models
files=("klein-base.safetensors:540" "klein-vae.safetensors:180" "mivolo-age.pt:120" "paint-storm-lora.safetensors:360")
for entry in "${files[@]}"; do
  name=${entry%%:*}; mb=${entry##*:}
  echo "Downloading $name ($mb MB)"
  : > "models/$name.part"
  done_mb=0
  while [ $done_mb -lt $mb ]; do
    if [ "$name" = "mivolo-age.pt" ] && [ $done_mb -ge 20 ] && [ ! -e /tmp/.setup-stalled-$$ ]; then
      echo "filtering content: 50% (2/4)"; touch /tmp/.setup-stalled-$$; sleep 25
    fi
    step=7; [ $((done_mb+step)) -gt $mb ] && step=$((mb-done_mb))
    head -c $((step*1024*1024)) /dev/zero >> "models/$name.part"
    done_mb=$((done_mb+step))
    echo "  $name: $done_mb/$mb MB ($((done_mb*100/mb))%)"
    sleep 1
  done
  mv "models/$name.part" "models/$name"
done
rm -f /tmp/.setup-stalled-$$
echo "setup complete"
