# agent-status

A live status pane for Claude Code sessions. Say "report status" once, and a
tmux pane opens beside the session and keeps itself current from then on:

```
 ⠼ WORKING   songbook  21m                        1 helper · last step 30s

╭─ now ─────────────────────────────────────────────────────────── for 2m · 3 steps ─╮
│ ◎ Add search and a keys histogram to songbook                                      │
│ ▶ Reviewing the keys helper's work                                                 │
│   ⧗ Compare the counts with the old report                                     11s │
│   ✓ Try the histogram on three songbooks                                        6s │
│   ✓ Run the keys tests                                                         14s │
│   ✓ Read keys.py, README.md                                                        │
│   next → run all tests and try the commands                                        │
╰────────────────────────────────────────────────────────────────────────────────────╯

▌ WORK  ▰▰▱▱▱ 2/5   touched 21m ago · 1 helper finished since            ● 1   ✓ 1 new
  ✓ 2 done · last: Map the songbook commands                                   21m ago
  ◐ Keys histogram                                  finished 1m ago, not yet confirmed
  ╰─ ✓ keys + README                                                     new · took 5m
       5 tests pass; README updated
  ▶ Search command
  ╰─ ● search lane                                                           2/3    4m
       Checking real queries for false positives
       ⧗ Search all 212 songs for each query                                       22s
       ✓ Collect 40 real queries from the notes                                     9s
  ○ Review and run all tests

▌ ARTIFACTS  2 · 1 new
 1• commit  4f2a91c  feat: keys histogram                      keys + README      1m
 2  doc     search.md  ~/songbook/docs                         main              12m

▌ SINCE YOU LOOKED  1 new · 2 earlier  j/k
    1m  ✓ keys + README: 5 tests pass; README updated
```

- **NEEDS YOU is for a real stop.** It lights when Claude Code itself waits for you, for
  leave to run a command or with a question, in the session or in a helper, and names who
  and what: `? search lane needs you: wants to run: Delete the build folder · 3m`. It goes
  when you have answered, though the command you allowed may run for long. The oldest
  comes first, the rest are counted (`+1 more`), and questions the agents post (`ask:`)
  stand in the same place. The pane never answers for you.
- **`a` answers a question** (or a click on it): a window shows it in full with the answers
  to pick from, the agent's guess marked and selected, and `Something else` to write your
  own. `j`/`k` and `Enter`, the number or a click sends one; `→` goes on to the next
  question, `Esc` closes. The answers are those the agent named (`options:`), the labels of
  the set it asks about, or Yes and No to a plain yes-or-no question. The answer goes to the
  agent that asked, with the question; the band says where it is (`✉ Only merge · picked up
  5s ago`) until the agent takes the question down. If the question changes while the window
  is open, it says so and sends nothing. An answer counts as a request: before it pushes or
  installs, an agent may still ask for a yes in the chat. Claude Code's own prompts are
  answered where they stand: there `a` takes you to the session's pane and types nothing.
- **The frame is fixed.** At the top is the state and the pulse (how many
  agents are at work, how long since the last step, a failure until it is
  fixed), then the situation: goal, what the agent is doing now, what's next,
  and the one loud state, NEEDS YOU. Under what it says it is doing are its last
  steps, each with its time, and in the border for how long it has said so and
  how many steps it took since: they go on when the words fall behind. Words more than 10
  minutes old, with work done since, are called that in the header (`words 12m old`).
- **Silent or slow is said.** A helper with no step, no post and no command running for 5
  minutes reads `quiet 6m`, before the busy ones, and the header names it. A step that
  has been running for over a minute and three times what it took before in this session
  reads `4m · usually 40s`.
- **In the middle** is the plan, each item with what backs it: a helper's
  progress while it works on it, and "finished, not yet confirmed" (◐) once
  it ends and before the agent ticks it. Each helper hangs under its item, or
  under the helper that started it, in one tree after `nom`'s (what `nh` draws
  a build with): `●` running, `○` waiting, `?` asks you, `✗` failed, `✓`
  finished and new to you; failures first, totals in the title. A short pane
  folds the least pressing rows into a count. `show: agents` gives the helpers
  a section of their own. An item in progress says for how long, and a running
  helper what it says it is doing and its last two steps. Then panels the agent
  declared, and **Artifacts**: what the session made for you to open. At rest it shows three
  rows at most: a set you are to choose from, what is pinned, what is new to you, what was
  made for you in the last half hour. The rest is one line, `… 58 earlier`: a click, or
  `Tab` and `Enter`, lists them all, until you leave the pane.
- **At the bottom**, in two rows at most, is **since you looked**: how many
  notes, decisions, items done, helpers' results, failures and merges are new to
  you, and one of them (a failure not yet fixed, else a decision an agent made for you,
  `◆`, else the last). `j`/`k` or the wheel
  over it opens them all, the older ones after the new, in half the pane; leaving
  the pane folds it. You have looked once you leave the pane, or send a prompt.
- **Free rows are put to use**, with no layout asked for. A pane 130 columns wide or
  more has the work beside the rest; under a column that ends early, and at the foot,
  come the picture being worked on (one posted or sent, or made from the project's own
  files; of the last 15 minutes, else the newest), a bar for each helper at work with the
  time it still takes, and the last steps. They only take rows nothing else needs.
  `hide: spare` leaves them empty, `hide: picture` or `hide: bars` leaves out one.
- **Too short a pane** for everything drops the steps under what it is doing first,
  then shortens Artifacts from its end; the plan and the now card last.
- **Nothing stays up on its own word.** Old panels, bars and phase lines
  retire by themselves (pictures move to Artifacts); `pin` keeps one.

### Opening artifacts

A click on an artifact opens it, and focus goes back to the pane you clicked
from, so you keep typing:

| artifact | click (or `Enter`/`o`) | right-click (or `p`) | `y` |
|---|---|---|---|
| a picture (each of a set's, by its cells) | the default image viewer | the picture large in a popup (←/→ through a set) | its path |
| a set's own row | opens or closes the set | its pictures in a popup | their folder |
| a Markdown or text file | your editor (`$VISUAL`, `$EDITOR`, else `nvim`), in a tmux popup | paged read-only (`bat`, else `less`) | its path |
| an HTML page, a PDF, another file | the default app | its title, pages, kind and size | its path |
| a page (`https://…`) | the browser | its name and link | the link |
| a commit, merge or push | nothing yet | nothing yet | its hash |

- **Only what the log recorded** is opened, never text read off the screen: an
  `http(s)` link, or an absolute path to a regular file that still exists. Never a
  folder, a device, an executable, a script or a launcher (`.sh`, `.desktop`, …);
  never through a shell. `xdg-open` runs detached and silent.
- **The footer under ARTIFACTS** says what opened, or why not: the file is gone,
  it is executable, there is no display here (SSH: `p` previews, `y` copies, and
  shift+click opens a page on your machine).
- **`?` lists every key** and click, in a window over the pane, once the pane is
  focused; `agent-status-view --help` prints the same list. `Tab` highlights an
  artifact and `j`/`k` move on from there, up to the agents; `1`–`9` (drawn in the
  gutter) pick a row, and in a set `a`/`b`/`c` its picture; `Enter` opens.
- **Every agent has a page**: `→` and `←`, or a click on its row, open it, the main
  session's too. It has all the agent did, step by step with the times, its plan and
  artifacts unfolded, what it was asked to do, and its report. `j`/`k`, `Space`
  and the wheel scroll it, `Esc` goes back.
- **Write to one agent**: `m`, `Enter` or a click on the last line of its page opens a box
  (`m` on a highlighted agent goes there). `Enter` sends, `Alt+Enter` starts a new line,
  `Esc` puts it aside and keeps what you typed. The agent gets it at its next step, an idle
  main session at once; its row says `✉ waiting`, then `✉ picked up`. No other agent sees
  it, the main one neither. The main agent answers questions in the chat, a helper with a
  note on its page. A helper that has finished can't be reached: the main agent gets the
  message and may start it again. It arrives as a request about the work, not as your
  approval: what needs your go-ahead, the agent asks in the chat.
- **`r` asks for a fresh status**: the session and each of its helpers still at work
  are asked at their next step (an idle session at once) to post where they are and
  go on. The line under the header counts the answers and names who is still open, and
  why: `asked 3 agents, 1 answered · not yet: search lane (busy: Run the tests, 40s)`.
  On an agent's page it asks that one. An agent is asked once until it posts. A session
  that runs an older agent-status can't be asked, and the pane says so.
- **From any pane**, `agent-status menu PANE [CLIENT]` is a tmux menu of the same
  artifacts under the same numbers, for a key of yours:
  `bind a run-shell -b "agent-status menu '#{pane_id}' '#{client_name}'"`, then
  `prefix a 1`.
- **Selecting text** in the pane: the pane takes clicks, so use kitty's
  shift+drag. Each file's and page's cells also carry an OSC 8 link: shift+click
  opens it through kitty, and tmux's Alt+right-click menu copies it.

The research behind the layout, the copy and the colours is in
`docs/research/2026-12-16-status-pane-research.md`, and what people say they need of such
tools in `docs/research-2026-12-24.md`. The design is in
`docs/superpowers/specs/2026-12-16-agent-status-v2-rust-design.md`, and what
the dogfood sessions taught is in `docs/dogfood/`.

## What the agent writes

```bash
agent-status <<'STATUS'
doing: Downloading lessons, 4 at a time
progress: 12/29 videos | rate: 4 videos/min | eta: 4m
done: Map the site
STATUS
```

These are `key: value` lines, plus `- item` lists. A post is a patch: only
the keys sent change, and `key: -` clears one. JSON objects are accepted
too. The keys are listed in `skill/SKILL.md`.

A bar comes with how fast it goes and how long it still takes. One of the two is enough:
the pane works out the other, or both from earlier posts or a live `count:`, and counts the
time left down. When it can't, the answer to the post asks the agent for them;
`| eta: unknown` is an answer too, shown as "time left not known yet".

## How it works

The files are the API. Each session has a directory under
`$AGENT_STATUS_DIR`, else `$XDG_STATE_HOME/agent-status`, else
`~/.local/state/agent-status`:

| file | what |
|---|---|
| `events.jsonl` | append-only, one event per line: `{"v":2,"ts","session","agent","kind","data"}` |
| `meta.json` | cwd, transcript, tmux and view panes, last post, drift requests (`drift_at_<agent>`, `drift_checked_<agent>`), the turn-end hold (`held_at`), ask (`asked_at`, `ask_pending`, `ask_watch`) and seen times, previous/next conversation |
| `inbox/<agent>/` | messages typed in the pane that this agent has not taken yet |
| `view.alive` | the running view's heartbeat |

**Event kinds:**
- `status`, a patch: `{set, clear, note, done, start}`;
- `command_start` and `command`, one per tool call;
- `todo`, Claude Code's todo list;
- `agent_start`, `agent_stop`, `agent_label` and `agent_result` (a helper's
  report: its handback's or last message's first line);
- `artifact`, something made for the user: a file sent, a page published, a
  document or picture written, a commit, merge or push on main;
- `message` and `message_read`, the user's words to one agent (sent again under the same id
  when they go to the main agent instead; with `answers`, the question, when it is an
  answer), `refresh` and `refresh_read`, the user's `r`;
- `waiting`, a prompt of Claude Code's that came up for a tool call;
- `turn_end`;
- `prompt`.

An agent's status is the fold of its `status` patches.

**Who writes:**
- **The agent posts** with `agent-status`.
- **Hooks log the rest:** tool calls, failures, todos, helpers starting and
  stopping and what they reported, prompts that wait for you, turns, artifacts. The hook
  for a prompt prints nothing, so it never decides one. They also tag every
  `agent-status` command with the session and agent ids.
- **`open` asks the session:** when the user opens the pane from outside
  Claude Code (a tmux key), `open` writes the session's `ask` file. The
  session watches it (`watchPaths`), and its `FileChanged` hook
  (`asyncRewake`) wakes it, even when idle, to load the skill and post a full
  status. Nothing is typed into the pane. It isn't asked if it posted, or was
  asked, in the last 10 minutes. A session that isn't watching (started before
  the hooks were installed) gets the same text at its next step.
- **Finding the session in a pane:** every hook writes `pid-<CLAUDE_PID>` in
  the state directory, holding the session id.
- **Drift requests:** while the pane is open, a step checks (at most every
  30 s) whether the status disagrees with the log: a helper finished and its
  item is still open, the plan is behind (two helpers or 40 steps since it was
  touched), a prompt left goal, doing and plan untouched for 3 minutes or 8
  steps, the user replied while an ask was up. The hook adds one request to
  the agent's context, quoting the stale line, at most one per 3 minutes; only
  a post of the key it names answers it.
- **The turn-end hold:** at the main agent's turn end, the `Stop` hook holds
  it one more step (`{"decision":"block"}`) with its status as drawn, or with
  the drift it found, so it can fix what is stale or end without posting. Once
  per turn. The prefs line `turn_end:` sets it: `every-turn` (default),
  `on-drift`, `never`.

**Speed:**
- A hook takes about 0.5 ms.
- The view redraws about 50 ms after a write, at most four times a second, and when
  nothing happens only as often as its ages change. It watches with inotify and
  reads `events.jsonl` incrementally.

## Commands

| command | does |
|---|---|
| `agent-status` (stdin) | post this agent's status |
| `agent-status open [--ask\|--no-ask]` | open the pane beside this session (tmux; exits 3 outside it). Run from outside Claude Code (a tmux key) or with `--ask`, it also asks the session for a full status |
| `agent-status show [SESSION] [-w N] [-H N] [--color] [--agent ID] [--classic]` | print it once as text: plain, or with `--color` in the theme's colours; `--agent`: that helper's page. `--json [--cell-ratio N]`: the coloured lines and where each picture goes, for a front end that draws the pictures itself (claude-sessions' picker) |
| `agent-status snapshot [SESSION]` | the view model as JSON (for other views) |
| `agent-status-view [SESSION]` | the live view: click an artifact to open it, right-click to preview it; `?` lists the keys, `r` asks the agents for a fresh status |
| `agent-status menu PANE [CLIENT]` | a tmux menu of what that window's session made; a number opens it |
| `agent-status preview PATH…` / `--link URL` | what a right-click shows, in a tmux popup: a picture large, a text file paged read-only, any other file's details |
| `agent-status hook <Event>` | the Claude Code hook handler; never fails |
| `agent-status prune [--days 14]` | remove old sessions |
| `agent-status prefs` / `template [NAME]` | the lasting layout, the `turn_end:` hold and the `bell:`; saved panel sets |

## Installing (Nix)

```nix
inputs.agent-status.url = "github:Danielhp95/status_report";
# home-manager: the package and the skill
imports = [ inputs.agent-status.homeManagerModules.default ];
programs.agent-status.enable = true;
# CLAUDE.md:          inputs.agent-status.lib.contextSnippet
# managed settings:   hooks = inputs.agent-status.lib.hooksWith <the package>;
```

Colours come from `~/.config/claude-sessions/theme.json` when it exists.

## Shaping the pane

Each agent shapes the pane for its task with **panels**: declared once, then
updated by id. A training run gets a loss chart, a download a bar per file, a UI
task the look it's aiming for:

```
panel look: image ~/shots/target-390.png pin "the look I'm going for"
artifact pick: a=q4-a.png b=q4-b.png c=q4-c.png "which header?"
panel loss: chart rows=6
loss: train=0.412 val=0.530      # each post appends a point
panel files: bars
files: model.bin 40%, tokenizer.json 3/3
layout: now + plan | look; loss  # rows ; columns | stacked +
```

Kinds: `image` (`compare`), `chart`, `bars`, `kv`, `table`, `checklist`,
`tail`, `text`. Helpers' panels appear as `<helper> · <title>`. `put` reports
what it can't draw (missing file, not a PNG, unknown kind). A set of pictures
to choose between is an artifact (`artifact NAME: a=… b=… "question"`, or the
older `panel NAME: options …`), drawn in Artifacts under its question.

Panels retire by themselves: a helper's once you've looked after it finished
(or 10 minutes); the main agent's progress bar after 15 minutes of work
without a new value (dimmed, gone at 30), its phase line when the plan is done
or the goal changes, its pictures after 30 minutes of work unchanged (to
Artifacts). `pin` keeps a panel up. "Since you looked" says what retired.

**Pictures** use kitty's graphics protocol with Unicode placeholders: kitty reads
the PNG from disk itself (`t=f`), and the pane prints placeholder cells where
it goes, so pictures survive tmux pane switches and scrolling. Inside tmux this
needs `allow-passthrough on`. Elsewhere, and in `show`, a picture is a line with
its path. `AGENT_STATUS_IMAGES=off|kitty` overrides the detection. A redrawn
file (same path, new mtime) is sent again.

You can also tell the agent how you want the pane: "keep the test count on top",
"hide the notes", "track GPU memory while it trains". It posts
`layout:`, `show: tests, plan` (first, last to shrink) or `hide: notes`.
Sections: `progress`, `watch`, `plan`, `investigation`, `agents`, `artifacts`,
`since`, `notes`; the old `activity` and `history` are accepted (`history`
draws as `since`). That
lasts for the session. For every session (`"from now on…"`), the agent saves it
with `agent-status prefs <<'L' … L` to `~/.config/agent-status/layout`; a set of
panels for a kind of task goes in a template (`agent-status template NAME <<'T'
… T`, loaded with `use: NAME`). A session's own keys win over the saved ones.
The prefs file also holds the turn-end hold: `turn_end: on-drift` or `never`.

### Seen from another tmux window

While the pane is open it sets the option `@agent_status` of its tmux window: `ask` while
NEEDS YOU is up, `failed` when an agent gave up since you looked, else nothing. It changes
nothing else of tmux's, so to see it, add a mark to your window names:

```tmux
set -g window-status-format '#I:#W#{?#{==:#{@agent_status},ask}, ?,}#{?#{==:#{@agent_status},failed}, ✗,}'
```

(`window-status-current-format` for the window you are in.) No bell rings unless you want
one: `bell: on` in the prefs rings once for each question that comes up.

## Two looks

The look `open` starts comes from `programs.agent-status.view` (or
`AGENT_STATUS_VIEW` for one session):

| look | what |
|---|---|
| `gloss` (default) | Lip Gloss style: status pill, rounded cards, gradient bar, accent-ruled sections |
| `classic` | the first v2 look: dense, rules instead of boxes |

Both draw the same view model (`src/viewmodel.rs`) and shrink the same way
when the pane is short.

To compare them on a recorded session:

```sh
dogfood/compare.sh <dogfood run dir> [speed]   # replay, both side by side
tmux -L as-compare attach
```

## Developing

The layers, the view model contract other front ends read, and where a new panel
kind, picture protocol or host goes: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

```sh
nix develop -c cargo test
nix build                       # runs the tests too
dogfood/run.sh feature sonnet   # a real session; snapshots of the pane
dogfood/digest.py <run dir>     # what the agents posted; distinct frames
dogfood/replay.py <run> <state> # replay a run's events live into a state dir
dogfood/ansi2html.py out.html "title" pane.ansi …   # tmux captures side by side, for screenshots
python3 -I dogfood/click-check.py # clicks and right-clicks, end to end, in a tmux server of its own
```
