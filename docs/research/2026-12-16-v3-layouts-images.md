# v3 research: generic status, agent-defined layouts, images

Date: 2026-12-16. Three web-research passes. Sources are in each section and
items marked *unverified* were not confirmed against a primary source.

## 1. What information people find useful in a status display

Ranked by strength of evidence and how well it generalizes across process kinds:

1. **What is it doing now / what mode is it in.** Aviation automation research: "what's it
   doing now, what will it do next" (Casner 2019, NASA; mode-error literature). Developers
   watched agent runs live for 84% of prompts (arXiv 2506.12347).
2. **Needs you.** Mature state models give it a state of its own: GitHub check runs
   `action_required`, Airflow `AWAITING_INPUT`. Interruptions at breakpoints cost less (Iqbal & Bailey).
3. **Health / liveness as symptoms.** SRE golden signals; W&B marks a run Crashed when heartbeats
   stop. Users ask agents "progress?" just to tell work from a stall.
4. **Progress / ETA.** 86% want a bar even if inaccurate (Myers 1985). For open-ended work a
   checklist stands in for a percentage (Claude todo list, Devin task drawer).
5. **Goal, intent, next.** More transparency → more trust without more workload (Mercado 2016).
6. **Artifacts and changes produced.** Diffs were reviewed in 67% of cases, explanations in 31%.
7. **What changed since I last looked.** Resumption cues (Altmann & Trafton); K8s `lastTransitionTime`.
8. **Cost / resources.** 9. **Sub-process tree, history** (drill-down, not glance). 10. **Confidence** (weak evidence).

**Noise:** verbose narration ("gibberish"), repeated-entry streams (Devin collapsed them, Dec 2026),
non-actionable alerts (alarm fatigue), cause-level detail at top level, demanding attention (calm tech).

**Recurring primitives in generic status models** (K8s conditions, GitHub check runs, OTel spans,
Airflow, Slurm, W&B): lifecycle state separate from outcome, with *Unknown* first-class; machine
reason + human message; start/end/last-transition times; liveness/staleness; parent/child; events
with attributes; a needs-human state; a severity ladder.

**Visuals:** practitioner evidence only (Karpathy: plot losses and predictions on a fixed batch;
TensorBoard audio; Windows 8 copy-throughput graph; Tufte sparklines). No controlled study.

## 2. Agent-defined layouts

Systems built for agents (Google A2UI, Vercel json-render, AG-UI, Grafana panels, sampler) all use
**declare once, then patch by id**: a flat list of components with ids, data updated separately.
Chat-card formats (Adaptive Cards, Slack) replace whole cards.

Recurring widget kinds: text, kv/stat, gauge/progress, sparkline/chart, bars, table, checklist
with status, log tail, tree, image. Containers are only row / column / grid (+ tabs).

LLM output: forcing structure costs some reasoning quality ("Let Me Speak Freely?", EMNLP 2024);
text/YAML-ish line formats are cheapest; JSON is more accurate only for deep nesting. LLMs get
deep nesting and absolute coordinates wrong — prefer flat rows with weights. Line-at-a-time
formats parse independently, so one bad line never breaks the rest.

Robustness patterns: ignore unknown kinds and fall back to text (Adaptive Cards); placeholder
for missing refs and errors sent back to the writer (A2UI); auto-create on set of unknown id;
cap series/tails; viewer owns refresh rates.

## 3. Images and plots (kitty + tmux today, tmux to be dropped later)

- Local: kitty 0.51.1, tmux 3.8, `allow-passthrough on`, `input-buffer-size` 1 MiB, tmux has sixel
  but **kitty does not draw sixel**.
- Only robust path: **kitty graphics protocol with Unicode placeholders** (virtual placement `U=1`,
  cells of U+10EEEE with id in fg colour and row/col diacritics). tmux treats them as text, so pane
  switches, clipping and scrolling work. Plain kitty placements ghost across panes.
- **Decision (user): kitty reads the file itself** (`t=f`, or `t=t` for a temp copy). No base64
  through tmux, no 1 MiB limit, no encode cost. Same machine only — fine here.
- tmux master ("3.9") adds native kitty-graphics support; re-test when it ships.
- Rust: `ratatui-image` 12 does placeholders but transmits base64 (*unverified* whether `t=f` is
  exposed); a direct implementation of the small subset we need is ~200 lines.
  Go: `charmbracelet/x/ansi/kitty` has the pieces (VirtualPlacement, Placeholder, File transmission).
- Plots: data series → native Braille chart (instant, copyable, works anywhere); dense pictures
  (spectrograms, screenshots, rendered tabs) → PNG written by the agent, shown as an image.
- Gotchas: transmit after entering the alt screen; re-transmit on attach/focus; delete with
  uppercase `d=I` when replacing; query cell pixel size before the event loop; text fallback
  (caption + path) when no kitty.

## 4. Proposed v3 design

**One model: every section is a widget.** The built-in sections (now, plan, progress, …) become
widgets with reserved ids, so built-in and agent-defined panels lay out, shrink and hide the same way.

**Agent writes, in the existing `key: value` style** (no new syntax to learn):

```
panel look: image ~/caracole/.superpowers/sdd/target-390.png  "the look I'm going for"
panel shots: compare target=look.png current=now-390.png
panel pick: options a=q4-a.png b=q4-b.png c=q4-c.png  "which centring?"
panel loss: chart  max=300
loss: 0.412            # appends to the chart (key = panel id)
panel files: bars
files: model.bin 40%, tokenizer.json 100%
layout: now | look ; plan, loss
```

- `panel <id>: <kind> [args] ["title"]` declares once; `<id>: value` updates. Kinds: text, kv,
  bars, chart, checklist, table, tail, tree, image, compare, options.
- `layout:` = rows separated by `;`, columns by `|` or `,`; anything unnamed flows below in default
  order. Keeps `show:`/`hide:` working.
- **Per agent:** each helper agent's panels live under its own name; `use: <template>` loads a
  stored set of panel lines from `~/.config/agent-status/templates/`.
- **Mistakes:** a bad line is dropped and reported back in the post's reply; an unknown kind shows
  as text; an update to an undeclared id becomes a text panel (today's behaviour).

**Images:** own kitty module (file transmission + placeholders), a pane-host layer that wraps
escapes for tmux passthrough today and is a no-op without tmux, Braille charts for series,
caption + path fallback. A pinned image keeps its place in the shrink order like `now`.

**Generic status additions from §1:** a liveness/stall signal on every agent (already partly there),
"new since you looked" marks, repeated activity collapsed to one row with a count.
