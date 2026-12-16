# Research brief: a live agent status pane (2026-12-16, shallow pass)

This was a quick pass of about 50 searches and fetches across three questions. Sources are listed under each one. Claims marked [unsourced] are the researchers' own judgement, not something a source says.

## 1. Layout, visual feedback, colour

**Put three answers at the top, in this order.** Endsley's situation awareness has three levels: perception (what is happening), comprehension (what it means) and projection (what happens next). Her design principle is to organise the display around the user's goals, not around where the data comes from. So the top rows of the pane are:
1. the goal;
2. the phase;
3. what the agent is doing now;
4. what comes next, or what it needs from the user.

Sources: https://en.wikipedia.org/wiki/Situation_awareness · https://ndia.dtic.mil/wp-content/uploads/2012/armaments/WednesdayEndsley.pdf

**Make it an ambient display: quiet until it needs the user.** Calm technology (Weiser and Brown) moves between the edge and the centre of the user's attention. Mankoff et al.'s 2003 ambient-display heuristics apply directly:
- enough information, and no more;
- unobtrusive unless it needs attention;
- changes of state are easy to see;
- the same thing always looks the same;
- it is easy to get to more detail.

Their heuristics don't cover error states, so those need deliberate design. Only one state may ever be loud: the agent needs the user, or something failed.

Sources: https://www.johnseelybrown.com/calmtech · https://doi.org/10.1145/642611.642642

**Show what changed since the user last looked.** Change blindness means people miss updates that happen while they look away, even very briefly (NN/g). The fix is a "spotlight" or yellow-fade highlight on what changed, paired with a marker that stays until the user has seen it. Showing ages ("3m") instead of clock times makes staleness easy to read [unsourced].

Sources: https://www.nngroup.com/articles/change-blindness/ · https://www.oreilly.com/library/view/ajax-design-patterns/0596101805/ch16.html

**Never show state by colour alone.** WCAG 1.4.1 calls for shape or text alongside colour, so each state gets its own glyph:

| state | glyph | style |
|---|---|---|
| done | `✓` | dim |
| running | `▶` or a spinner | accent, bold |
| pending | `○` | normal |
| waiting on the user | `?` | warm, reverse video |
| failed | `✗` | red |

Avoid using green against red to tell running from done.

Source: https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html

**Build hierarchy with dim and bold before hue.**
- Collapse finished items to a count: "✓ 7 done". Claude Code and Codex checklists move items pending → in progress → done, Codex shows done/total in its header, and Claude Code shows the running item's present-tense `activeForm`.
- List running items first, as Bazel does: it moves executing actions above scheduled ones because they "matter more", and caps the list with a count.

Sources: https://code.claude.com/docs/en/agent-sdk/todo-tracking · https://bazel.googlesource.com/bazel/+/0fd76922d60bd1a39dd57d56b42c94edc2674243

**Show sub-agents as a tree with a small timeline, not as a log.** Langfuse and LangSmith pair a tree view with a waterfall or timeline, to show what ran in parallel and where the bottlenecks are. Turbo 2.0 and Nx 21 converged on a task list with drill-in to each task's logs.

Sources: https://langfuse.com/changelog/2025-02-14-trace-graph-view · https://turborepo.dev/blog/turbo-2-0

**Match each glyph to its data:**
- **Eighth-block bar:** only for work that can be counted. A percent-done indicator is recommended for anything longer than about 10 s.
- **Spinner:** at most one, to prove the agent is alive.
- **Sparklines:** for trends; Tufte's "word-sized" graphics.
- **Braille plots:** only in a dedicated block.
- **Box drawing:** a few rules only.
- **Kitty images through tmux:** fragile. Link to the image file instead.

Sources: https://www.uxtigers.com/post/progress-indicators · https://www.edwardtufte.com/notebook/sparkline-theory-and-practice-edward-tufte/ · https://github.com/kovidgoyal/kitty/discussions/4021

**Keep the top and bottom fixed; let the middle change with the task.** Downloads get a bar, ETA and rate. Feature work gets the phase pipeline, the plan and the agent tree. Investigations get the question, the hypothesis, the evidence and plots. Mankoff's "consistent mapping" heuristic is the reason to keep the frame stable.

## 2. Wording and input format

### How the status should read

1. **Tense follows state:**
   - while working: present progressive;
   - when done: an outcome in the past tense;
   - plan items: imperative.

   This is the TodoWrite `content`/`activeForm` pair, JetBrains' progress text and the convention for commit subjects. https://code.claude.com/docs/en/agent-sdk/todo-tracking.md · https://plugins.jetbrains.com/docs/intellij/progress-text.html · https://cbea.ms/git-commit/
2. **Outcome or object first, at most about 60 characters.** https://www.gov.uk/guidance/content-design/writing-for-gov-uk
3. **Plain language, even for expert readers.** https://support.atlassian.com/statuspage/docs/incident-communication-tips
4. **The why in one clause.** Hooks already log the "what". "Make clear why the system did what it did" is Amershi et al.'s guideline G11. https://www.microsoft.com/en-us/research/publication/guidelines-for-human-ai-interaction/
5. **Uncertainty in the first person, naming what would settle it.** First-person hedges reduce over-reliance on the agent (Kim et al., FAccT 2024, N=404). https://arxiv.org/abs/2405.00623
6. **"Waiting on you" written as the ask, the agent's guess, and the default if there's no answer** (Devin, Magentic-UI). https://docs.devin.ai/work-with-devin/interactive-planning.md · https://arxiv.org/abs/2507.22358
7. **Real progress only: counts or a checklist, never a vague bar.** https://www.nngroup.com/articles/progress-indicators/
8. **Post early, and again at each phase change or blocker, not at every step.** https://support.atlassian.com/statuspage/docs/incident-communication-tips

### What format the agent should write

- **Strict formats and reasoning quality:** whether strict formats hurt the model's reasoning is disputed (Tam et al. 2024 vs dottxt's rebuttal). https://arxiv.org/abs/2408.02442 · https://blog.dottxt.ai/say-what-you-mean.html
- **For text like this, escaping is the bigger risk.** Aider measured code returned inside JSON as worse than code in Markdown (Sonnet 3.5: 54.1% vs 60.5%), with escaping the likely cause. https://aider.chat/2024/08/14/code-in-json.html
- **Tokens:** YAML and Markdown use roughly 30–50% fewer tokens than JSON (a blog source).

**Recommendation:** line-based `key: value` fields plus Markdown checklist lines, written in a quoted heredoc, where a post changes only the keys it sends (`key: -` clears one). Store each post as an event, and build the pane from the event log. LangSmith works this way (a run is posted, then patched), and OpenTelemetry's GenAI agent spans have the same shape. https://reference.langchain.com/python/langsmith/observability/sdk/run_trees · https://opentelemetry.io/docs/specs/semconv/gen-ai/gen-ai-agent-spans/

**Minimal fields:** `headline` (doing), `state`, `why`, `next`, `plan`, `confidence`, `ask`.

## 3. Rust stack

- **Startup:** a release binary that parses the hook JSON and appends one line starts in 0.54 ms (357 KiB). Python takes 16.5 ms for the same work (measured locally with hyperfine).
- **Small binary:** serde_json + lexopt; no clap and no async runtime.
- **The pane:** ratatui 0.30 (MSRV 1.88) + crossterm 0.29, with notify 9 + notify-debouncer-full 0.8 (MSRV 1.91; nixpkgs rustc is 1.99).
  - Watch the directory, not individual files: an atomic rename replaces the file's inode, and a watch on the old file goes dead.
  - Debounce for about 50 ms.
  - Read `events.jsonl` incrementally from a byte offset.
  - Handle `Rescan` with a full reload.
- **Text width:** unicode-width 0.2 measures emoji followed by VS16, and ZWJ sequences, as 2 cells. tmux's own width tables still decide the layout, so avoid emoji that are narrow by default.
- **Tests:** ratatui's `TestBackend` with snapshots. Colours aren't captured in snapshots; assert on buffer cells for those.
- **Nix:** `buildRustPackage` with `cargoLock.lockFile`.

Sources: https://github.com/ratatui/ratatui/blob/main/BREAKING-CHANGES.md · https://ratatui.rs/recipes/testing/snapshots/ · https://docs.rs/notify-debouncer-full/ · https://docs.rs/unicode-width/ · https://crane.dev/
