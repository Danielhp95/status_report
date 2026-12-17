# Architecture

agent-status is a pipeline of layers. Each one hands the next a plain value, and only
the last two know anything about terminals.

```
 agents ── put / hooks ──▶ store ──▶ model ──▶ viewmodel ──▶ renderer ──▶ graphics ──▶ terminal
 (text)    format, cli      JSONL     Session   ViewModel     gloss,       Graphics,     via host
                            events    (fold)    (JSON, v2)    classic      Sink
```

| layer | files | knows about | swap it for |
|---|---|---|---|
| post format | `format.rs`, `panel.rs` (specs) | the text agents write | another input syntax |
| CLI and hooks | `cli.rs`, `hooks.rs`, `show.rs` | Claude Code hooks, prefs, templates | another agent host |
| Claude Code | `claude.rs` | the session registry, the peer socket `open` asks the session through | another agent host |
| store | `store.rs` | one JSONL event log per session | another log |
| model | `model.rs` | folding events into sessions and agents | (core) |
| view model | `viewmodel.rs` | what to show: panels, layout rows, pictures | (the contract) |
| renderers | `gloss/`, `render.rs` (classic) | ratatui lines, the theme | another front end |
| graphics | `graphics.rs`, `kitty.rs` | how a picture becomes cells and reaches the terminal | another protocol |
| host | `host.rs` | tmux: passthrough, visibility, cell size, `open` | no multiplexer, a rex block |

## The contract: the view model

`agent-status snapshot SESSION` prints the view model as JSON (`"v": 2`). Every
renderer works only from this value, so a front end in another process or language
(a rex block, a web page) can read the snapshot and draw it without linking this crate.
`viewmodel::tests::snapshot_contract` pins the field names. When a field changes
meaning or goes away, bump `viewmodel::VERSION`.

Panels: `id`, `owner`, `kind` (`text kv bars chart checklist table tail image`),
`title`, `age_s`, `lines`, `series[{name,points}]`, `images[{label,path,w,h,mtime}]`,
`rows`, `problem`. Layout: `rows` (each row a list of columns; a column is
`name+name` stacked), `show`, `hide`.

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

## Adding a panel kind

1. A variant in `panel::Kind`, its words in `panel::kind_of`, its name in `Kind::name` and `KINDS`.
2. If it carries data beyond `lines`, a field in `viewmodel::Panel`, filled in
   `viewmodel::panel_of`.
3. A function in `gloss/panels.rs`, and a line in `viewmodel::panel_text` for classic.
4. A row in the skill's kinds table (`skill/SKILL.md`).

The compiler lists every `match` on `Kind` that needs the new arm.
