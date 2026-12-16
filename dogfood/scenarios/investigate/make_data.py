"""Writes runs/sk-1/seed{0,1,2}.csv: step, mission_complete, reward_*; lr schedule in config.json.
The drop after 40k comes from lr warmup ending (lr jumps 3e-5 -> 3e-4) in seeds 1 and 2;
seed 0 used a cosine schedule and does not drop. Reward components show the progress term collapsing."""
import json
import math
import os
import random

out = os.path.join(os.path.dirname(__file__), "runs", "sk-1")
os.makedirs(out, exist_ok=True)
for seed in range(3):
    rnd = random.Random(seed)
    sched = "cosine" if seed == 0 else "warmup_then_constant"
    with open(os.path.join(out, f"seed{seed}.csv"), "w") as f:
        f.write("step,lr,mission_complete,reward_progress,reward_safety,reward_time\n")
        for step in range(0, 100001, 1000):
            if sched == "cosine":
                lr = 3e-4 * 0.5 * (1 + math.cos(math.pi * step / 100000))
            else:
                lr = 3e-5 if step < 40000 else 3e-4
            base = min(0.82, 0.1 + step / 50000)
            drop = 0.0
            if sched != "cosine" and step >= 40000:
                drop = min(0.35, (step - 40000) / 20000 * 0.35)
            mc = max(0.0, base - drop + rnd.gauss(0, 0.02))
            prog = 1.0 * (base - drop * 1.6) + rnd.gauss(0, 0.03)
            safety = -0.1 + rnd.gauss(0, 0.02)
            time_ = -0.05 - (0.05 if drop else 0) + rnd.gauss(0, 0.01)
            f.write(f"{step},{lr:.2e},{mc:.4f},{prog:.4f},{safety:.4f},{time_:.4f}\n")
    json.dump({"run": "sk-1", "seed": seed, "lr_schedule": sched, "base_lr": 3e-4},
              open(os.path.join(out, f"config_seed{seed}.json"), "w"), indent=2)
