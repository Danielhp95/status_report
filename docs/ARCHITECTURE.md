# Architecture

agent-status is a pipeline of layers. Each one hands the next a plain value, and only
the last two know anything about terminals.

```
 agents ── put / hooks ──▶ store ──▶ model ──▶ viewmodel ──▶ renderer ──▶ graphics ──▶ terminal
 (text)    format, cli      JSONL     Session   ViewModel     gloss,       Graphics,     via host
                            events    (fold)    (JSON, v3)    classic      Sink
                                         │
                                         ├──▶ fresh, artifacts: what backs the plan, what retired, since you looked
                                         └──▶ drift ──▶ hooks: the one request, the turn-end hold
```

| layer | files | knows about | swap it for |
|---|---|---|---|
| post format | `format.rs`, `panel.rs` (specs) | the text agents write | another input syntax |
| CLI and hooks | `cli.rs`, `hooks.rs`, `show.rs` | Claude Code hooks, prefs, templates | another agent host |
| store | `store.rs` | one JSONL event log per session | another log |
| model | `model.rs` | folding events into sessions and agents | (core) |
| artifacts | `artifacts.rs` | what a tool call or post made for the user (pages, files sent, documents, pictures, commits on main), in named sets | another source of artifacts |
| freshness | `fresh.rs` | the helper behind each plan item, what retires (work time, `pin`), "since you looked", helpers' results | other lifetimes |
| drift | `drift.rs` | where the status disagrees with the log, and the request that says so; the turn-end text | other requests |
| view model | `viewmodel.rs` | what to show: panels, layout rows, pictures | (the contract) |
| renderers | `gloss/`, `render.rs` (classic) | ratatui lines, the theme | another front end |
| graphics | `graphics.rs`, `kitty.rs` | how a picture becomes cells and reaches the terminal | another protocol |
| host | `host.rs` | tmux: passthrough, visibility, cell size, `open`, popups, `last-pane`, the clipboard, the session's environment | no multiplexer, a rex block |
| opening | `open.rs`, `input.rs`, `preview.rs` | which recorded targets may be opened, the display, clicks and keys on the renderer's hit map, the preview popup | another desktop |

## The contract: the view model

`agent-status snapshot SESSION` prints the view model as JSON (`"v": 3`). Every
renderer works only from this value, so a front end in another process or language
(a rex block, a web page) can read the snapshot and draw it without linking this crate.
`viewmodel::tests::snapshot_contract` pins the field names. When a field changes
meaning or goes away, bump `viewmodel::VERSION`.

Version 3 added: `header.active_agents`, `header.last_step_s`, `header.failure`;
`ask.answered`, `ask.who`; plan `items[].backing` (`{kind: running|unconfirmed, agent,
age_s|finished_s, line, steps_done, steps_total}`) and `plan.drift`; `progress.retired_stale`
and `progress.newest` (of a live count's files, the names of the last ones made);
`steps[{text, state: running|ok|failed, took_s, before}]` (the main agent's last steps,
newest first; `before` it said what it is doing now), `doing_s` and `doing_steps` (how long
it has said so, and its steps since); `agents[].doing` and `agents[].steps`; plan
`items[].since_s` (since when an item is done, or being done);
`agents[].result`, `agents[].new` and `agents_earlier` (finished helpers are listed only
while new); `artifacts[{name,title,kind,who,age_s,new,temporary,pinned,items[{kind,name,
target,what,age_s,new,temporary,picture}]}]`; `since[]` and `older[]` (`{age_s,who,kind,
text}`, kind `note call plan_done result failure merge retired divider`); `retired[]`. It
removed `activity`, `history` and `previous_history`.

Panels: `id`, `owner`, `kind` (`text kv bars chart checklist table tail image`),
`title`, `age_s`, `lines`, `series[{name,points}]`, `images[{label,path,w,h,mtime}]`,
`rows`, `problem`. Layout: `rows` (each row a list of columns; a column is
`name+name` stacked), `show`, `hide`. Panels the pane retired, and `options`/`gallery`
sets (which are artifacts), are not in `panels`.

## Drift and the hold

`drift::detect(session, agent, now, moment)` is a pure function of the folded log. The
hooks call it: after a step (`PostToolUse`, at most every 30 s, delivered at most every
3 minutes), on a prompt, and at the main agent's turn end (`Stop`, which prints
`{"decision":"block","reason":…}` to hold the agent one more step, by the prefs line
`turn_end:`; never when `stop_hook_active`). All of it only while the view is alive
(`view.alive` touched in the last 10 s).

## Pictures: two traits

Renderers never name a protocol. They get a `&dyn graphics::Graphics`:

- `draw(pic, slot, cols, rows)` returns the cells that show the picture, plus a
  `Placement` (the backend's id, the file, the size), or None to fall back to a caption;
- `placement_of(span)` finds which placement a span of those cells belongs to (used to
  drop pictures cut off at the bottom of the pane).

The live view hands each frame's placements to a `graphics::Sink`. `frame(placements)`
sends new ones and frees the gone ones; `forget()` makes it send everything again
(focus came back, the pane was resized). `graphics::detect(env, host)` picks the pair.

Today the pair is `kitty::Kitty` (Unicode placeholders: the id in the colour, row and
column in diacritics) and `kitty::KittySink` (`a=T,t=f`: kitty reads the file itself,
so only paths travel). Without kitty: `TextOnly` and `()`.

Adding a protocol (sixel, iTerm2): implement both traits in a new module and add a
branch to `graphics::detect`. Renderers don't change.

## The tree

`gloss/tree.rs` draws the plan and the helpers as one tree of nodes (`tree::plan`), or the
helpers alone (`tree::agents`) when there is no plan or the layout sets them apart
(`tree::joined`). A `Block` keeps its `Tree`, and a short pane asks it for fewer rows
(`fitted`): whole, then a row each, then the most pressing, each row kept with those it
hangs from and what is left out counted. The snapshot has what it needs: `agents[].id`,
`parent`, `waits_on`, `asks`, `state`, and a plan item's `agents`.

## The host

`host::Host` is the one place tmux appears: `Tmux { pane }` or `Bare`.

- `passthrough(seq)`: wrap an escape so tmux forwards it (`allow-passthrough on`);
- `visible()`: tmux forwards escapes only from a pane on screen, so the sink holds
  pictures while the pane is hidden and sends them again when it's back;
- `terminal(env)`, `cell_ratio()`: the outer terminal's name and cell shape;
- `host::tmux::run`: the commands `agent-status open` uses to split a pane.

Leaving tmux: `Host::Bare` already works (the view run straight in a kitty window).
A rex block would be a new `Host` variant, or a front end reading `snapshot`, with
nothing above the host changing.

## Opening artifacts

`gloss::frame` returns, beside the lines and the pictures, a **hit map**: for each
artifact drawn, the row and columns its cells cover (`Hit`, its target an index into
`vm.artifacts`, never text read back off the screen). Blocks carry their hits through
stacking, columns and every shrink step, so a target never points at a row that now
shows something else.

- `input::Controller` turns a key, a click or focus into an action on the last frame's
  hits; the world sits behind `input::Effects` (`Live` in the view, a recorder in tests).
- `open::target` is the safety filter: an `http(s)` link, or an absolute path to a regular
  file that exists and shows rather than runs. `open::display` says whether there is a
  display to open on (tmux's session environment first). `open::Detached` starts the
  default app in its own session, with no input and its output discarded.
- `preview.rs` is `agent-status preview`, run by `tmux display-popup`; a text file opens in
  the editor in one (`Desktop::edit`).
- `menu.rs` is the same artifacts as a tmux menu from any pane. A row names its artifact by
  a key (`menu::key`), looked up in the log again when picked, never a path in a command.
- The renderer only reads `gloss::Ui` (focus, the cursor, the footer, sets opened or
  closed by hand); the view adds the OSC 8 links (`input::link_cells`) after drawing.

## Adding a panel kind

1. A variant in `panel::Kind`, its words in `panel::kind_of`, its name in `Kind::name` and `KINDS`.
2. If it carries data beyond `lines`, a field in `viewmodel::Panel`, filled in
   `viewmodel::panel_of`.
3. A function in `gloss/panels.rs`, and a line in `viewmodel::panel_text` for classic.
4. A row in the skill's kinds table (`skill/SKILL.md`).

The compiler lists every `match` on `Kind` that needs the new arm.
