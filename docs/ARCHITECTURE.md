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
| renderers | `gloss/` (`page.rs` an agent's page, `spare.rs` the free rows, `popup.rs` the keys, `answer.rs` the answers to a question), `render.rs` (classic) | ratatui lines, the theme | another front end |
| graphics | `graphics.rs`, `kitty.rs` | how a picture becomes cells and reaches the terminal | another protocol |
| keys | `keys.rs`, `draft.rs` | every key and what it does where; the text being typed | other keys |
| prompts | `prompts.rs`, `window.rs` | Claude Code's own prompts, whether they were answered, and what the window around the pane says | another agent host |
| to the agents | `refresh.rs`, `inbox.rs`, `answer.rs` | the user's `r`, messages and answers (`answer.rs`: which to offer), as files a hook hands over | another agent host |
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
target,what,who,age_s,new,temporary,given,own,picture}]}]` (`given`: posted or sent; `own`:
surely the session's work, the only pictures drawn large unasked), `artifacts[].scratch`
(helpers' working pictures, one row for all); `since[]` and `older[]` (`{age_s,who,kind,
text}`, kind `note call plan_done result failure merge retired divider`); `retired[]`. It
removed `activity`, `history` and `previous_history`.

Also in version 3: `steps[].age_s` and `earlier[]` (the main agent's steps before `steps`,
for free rows); `agents[].progress` (its own count, with `rate` and `eta` as `progress` has
them: `eta` counts down, and is `not known yet` after `eta: unknown`);
`everyone[{id,name,running,known,ended_s}]` (every agent that has a page); `message`,
`agents[].message` and
`looking.message` (`{text,age_s,state,says}`, the user's last message to it; state `waiting
handed picked_up with_main passed_on unread`); `asked` and `agents[].asked` (why it has not
answered `r` yet) and `refresh` (the count of answers); and `looking`, set when the snapshot
is an agent's page: `{id,name,by,running,ended_s,steps,failed,gone,log[{kind,text,age_s,
took_s,more}],message,way}` (`way`: how a message typed now would get there).

And: `ask.prompt`, `ask.age_s`, `ask.more`; `state: waiting` of a step or a `log` row that
a prompt holds up; `usual_s` beside `took_s` of a running step (and in `running`), only once
it is long past that; `header.quiet_helpers`, `header.quiet_who`, `agents[].quiet_s`;
`header.words_old_s`; `artifacts[].current` (the few shown at rest).

And: `asks[]`, all that waits for the user, with `ask` first; and in each
`answers[{text,label,guess}]` (what to offer; `text` is sent), `reply` (as a message: where
the user's answer is), `by` and `since` (whose question it is and since when it asks this:
together, which question), `place` (where it is answered: `here`, `chat`, or empty when
nobody is there) and `way` (how an answer would get there).

## Prompts of Claude Code's

The `PermissionRequest` hook logs `waiting`, with the agent's id, and prints nothing: what it
printed would be an answer. `Notification` does the same for the prompts that hook is not
told of (a sandboxed command's network request, an MCP server's form), without an agent's
name. The model keeps them in `Agent::waits` and drops them at that agent's next event,
except the end of a call that was already running when the prompt came up.

No event tells of the answer: a command that was allowed logs its next one when it ends, and
`Esc` logs none. `prompts::answered` looks for its traces instead, once a second while a
prompt stands: a `call-started` or `declined-call` line in the main agent's transcript, and
the command itself among Claude Code's child processes (a helper's transcript has no such
line). Both were found by trying, with Claude Code 2.1.357, and are in no document: if they
go away, a prompt stands until the agent's next event. That is so today for a helper's tool
other than Bash, and for the prompts only a notification told of.

`window.rs` turns the same into a word for the tmux window, and rings if the prefs say so.

## Requests and messages from the pane

The pane never types into a session. `r` (`refresh.rs`) and a message (`inbox.rs`) are files
in the session's directory, a message under `inbox/<agent>/`. Claude Code gives a hook's note
to the agent whose step ran that hook, so the agent's own hook takes the file and hands it
over; nobody else sees it. An idle main agent is woken through its `FileChanged` hook. A
helper that has finished runs no hooks: its messages go to the main agent's inbox with
`pass_to`, and the main agent decides whether to start it again.

A message is logged when it is sent (`message`) and when a hook takes it (`message_read`);
the pane says `picked_up` only once the agent has begun something after that. Any program of
the user can write such a file, so the note vouches for nothing: it calls the message a
request, not an approval, and puts a name that an agent chose last, on one line. The meta
key `hears` says that a session's hooks know all this; without it the pane refuses to send.

An answer (`inbox::answer`) is a message with `answers: {question, since}`. `since` is the
agent's `ask_from`, the time its question last became this one: posting it again changes
nothing, taking it down and asking the same words anew does. The window keeps the question
it was opened for, and sending compares that with the log as it is then, so an answer never
goes to another question. The note has the question's words after the answer, on one line,
as an agent's. An answer says nothing of the other questions that are up (`last_said`
leaves it out), where a prompt in the chat may have answered any.

Why an answer is not typed into the session's prompt, which would make it the user's own
input: nothing tells reliably that this is safe. An empty prompt shows Claude Code's own
suggestion like typed text (only its dim style differs), what is on screen is no interface,
and between looking and typing a permission prompt may come up, of a helper too, which the
answer's `Enter` would then allow. So an answer is a request like any message, and the
window says so.

## When it draws

`rhythm.rs` decides: at once for what the user does, at most four times a second for a log
that changes, every second while something shown counts seconds, else every five. In between
only the header's wheel turns, in the lines kept from the last frame.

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

A front end that isn't a terminal can have the pane as it is drawn: `agent-status show
--json --cell-ratio N` prints the lines with their colours as SGR codes, blank where a
picture goes, and `pictures[{id,path,row,col,cols,rows}]` (the `id` changes with the file).
claude-sessions' picker shows a session's status this way.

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

`gloss::frame` returns, beside the lines and the pictures, a **hit map**: for each artifact
and agent drawn, the row and columns its cells cover (`Hit`, its target an index into
`vm.artifacts` or `vm.everyone`, never text read back off the screen). `again` marks one that
free rows repeat: for the mouse only. Blocks carry their hits through
stacking, columns and every shrink step, so a target never points at a row that now
shows something else.

- `keys::TABLE` is every key and click, where it works and what it does: `input` looks up
  there, the `?` window and `--help` print it.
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
