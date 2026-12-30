//! The "gloss" look: the same view model as `render`, laid out in the visual
//! language of Charm's Lip Gloss: a status pill, rounded cards, a gradient
//! progress bar, accent-ruled section titles, generous padding.

use crate::render::{Theme, ago, clean, fit, line_width, sparkline, w, wrap};
mod answer;
mod page;
mod panels;
mod popup;
mod spare;
mod tree;

use crate::graphics::{Graphics, Placement, TextOnly};
pub use answer::Asking;
pub use page::Place;
use panels::panel;
use crate::viewmodel::{Cmd, ViewModel};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::ops::Range;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

#[derive(Clone, Default)]
struct Block {
    lines: Vec<Line<'static>>,
    /// Lines that must stay (a card's borders count).
    min: usize,
    /// Lower is dropped first when space is short.
    keep: u8,
    fill: bool,
    /// A list (Artifacts) draws itself again in fewer rows, whole entries from its top.
    list: Option<List>,
    /// A tree draws itself again in fewer rows, folding what matters least into counts.
    tree: Option<tree::Tree>,
    /// Columns draw themselves again in fewer rows, each shrinking as a pane of its own would.
    cols: Vec<Column>,
    /// What a click on its cells opens: (line, columns, artifact), kept in step with
    /// `lines` through every shrink step.
    hits: Vec<BlockHit>,
    /// The same for what was drawn in rows nothing else needed.
    spare: Vec<BlockHit>,
}

type BlockHit = (usize, Range<usize>, HitTarget);

/// Rows, and what a click on them opens.
type Rows = (Vec<Line<'static>>, Vec<BlockHit>);

/// Sections one under another, beside other columns.
#[derive(Clone)]
struct Column {
    width: usize,
    blocks: Vec<Block>,
}

/// Cells between two columns.
const GAP: usize = 1;

impl Column {
    /// In at most `rows` rows, with no blank one at its end.
    fn drawn(&self, rows: usize, t: &Theme) -> Rows {
        let mut blocks = self.blocks.clone();
        shrink(&mut blocks, rows, t);
        let (mut lines, mut hits) = (Vec::new(), Vec::new());
        for b in blocks {
            hits.extend(b.hits.into_iter().map(|(r, c, h)| (r + lines.len(), c, h)));
            lines.extend(b.lines);
        }
        lines.truncate(rows);
        while lines.last().is_some_and(|l| line_width(l) == 0) {
            lines.pop();
        }
        hits.retain(|h: &BlockHit| h.0 < lines.len());
        (lines, hits)
    }
}

/// Columns side by side, each in at most `rows` rows.
fn side_by_side(cols: &[Column], rows: usize, t: &Theme) -> Rows {
    beside(cols, cols.iter().map(|c| c.drawn(rows, t)).collect())
}

/// What each column has, put side by side.
fn beside(cols: &[Column], drawn: Vec<Rows>) -> Rows {
    let (mut x, mut hits, mut lines) = (0, Vec::new(), Vec::new());
    for (c, (ls, hs)) in cols.iter().zip(drawn) {
        hits.extend(hs.into_iter().map(|(r, k, h)| (r, x + k.start.min(c.width)..x + k.end.min(c.width), h)));
        lines.push((ls, c.width));
        x += c.width + GAP;
    }
    (join(lines, GAP), hits)
}

impl Block {
    /// Drop the targets of lines no longer there.
    fn trim_hits(&mut self) {
        let n = self.lines.len();
        self.hits.retain(|h| h.0 < n);
    }
}

/// Entries one under another, below a title.
#[derive(Clone)]
struct List {
    lines: Vec<Line<'static>>,
    hits: Vec<BlockHit>,
    /// The line each entry starts at, and the one after the last.
    at: Vec<usize>,
    /// How many entries there are, drawn or not.
    all: usize,
    /// The last line when every entry fits and there are others, and what it and the one
    /// that counts more of them stand for.
    last: Option<Line<'static>>,
    more: HitTarget,
    width: usize,
}

impl List {
    /// In at most `rows` lines, or its title's: as many entries as fit, then how many more
    /// there are. What an open entry shows below its own row goes before that row does.
    fn fitted(mut self, rows: usize, dim: Style) -> (Vec<Line<'static>>, Vec<BlockHit>) {
        let n = self.at.len() - 1;
        let shown = loop {
            let open = (0..n).rev().find(|i| self.at[i + 1] - self.at[*i] > 1);
            let fits = |k: &usize| self.at[*k] + usize::from(*k > 0 && *k < self.all) <= rows;
            match ((open.map_or(0, |o| o + 1)..=n).rev().find(fits), open) {
                (Some(k), _) => break k,
                (None, None) => break 0,
                (None, Some(o)) => {
                    let (from, to) = (self.at[o] + 1, self.at[o + 1]);
                    self.lines.drain(from..to);
                    self.hits.retain(|h| !(from..to).contains(&h.0));
                    self.hits.iter_mut().filter(|h| h.0 >= to).for_each(|h| h.0 -= to - from);
                    self.at[o + 1..].iter_mut().for_each(|x| *x -= to - from);
                }
            }
        };
        let end = self.at[shown];
        self.lines.truncate(end);
        self.hits.retain(|h| h.0 < end);
        if shown > 0 && shown < self.all {
            let more = || Line::from(Span::styled(format!("  … {} more{}", self.all - shown, if self.more == HitTarget::Earlier { "" } else { ", on the main session's page" }), dim));
            self.lines.push(self.last.take().filter(|_| shown == n).unwrap_or_else(more));
            self.hits.push((end, 0..self.width, self.more));
        }
        (self.lines, self.hits)
    }
}

/// What cells on screen stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitTarget {
    /// An artifact: its set in `vm.artifacts`, and the item, or None for a set's own row.
    Artifact { group: usize, item: Option<usize> },
    /// An agent, by its place in `vm.everyone`: its page.
    Agent(usize),
    /// Back from a page to the whole pane.
    Overview,
    /// The line of a page to write to its agent in, and the box it opens.
    Write,
    /// The question that is up: the window with its answers, and a row of that.
    Ask,
    Answer(usize),
    /// The line that stands for the artifacts not shown at rest: all of them, or the few again.
    Earlier,
}

impl HitTarget {
    pub fn group(self) -> Option<usize> {
        match self {
            HitTarget::Artifact { group, .. } => Some(group),
            _ => None,
        }
    }
    pub fn item(self) -> Option<usize> {
        match self {
            HitTarget::Artifact { item, .. } => item,
            _ => None,
        }
    }
}

/// The cells of one row that stand for something to open.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub row: u16,
    pub cols: Range<u16>,
    pub target: HitTarget,
    /// In the rows nothing else needed, where the mouse alone goes: what it stands for has
    /// its own row in a section.
    pub again: bool,
}

/// The artifact drawn at a cell, if any.
pub fn hit_at(hits: &[Hit], col: u16, row: u16) -> Option<HitTarget> {
    hits.iter().find(|h| h.row == row && h.cols.contains(&col)).map(|h| h.target)
}

/// What the view knows that the session doesn't: focus, the keyboard's cursor, the
/// footer's last word, and the sets opened or closed by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ui {
    pub focused: bool,
    pub cursor: Option<HitTarget>,
    pub footer: Option<String>,
    /// Sets (by name) the owner opened, or clicked into: drawn open even once seen.
    pub open: Vec<String>,
    /// Sets the owner closed.
    pub closed: Vec<String>,
    /// All artifacts are listed, not only the current ones.
    pub all: bool,
    /// Where an agent's page is scrolled to, in rows from its end; None at its top.
    pub from_end: Option<usize>,
    /// Why `r` asked nobody, for a moment.
    pub notice: Option<String>,
    /// The window with all the keys is open, scrolled to this row.
    pub help: Option<usize>,
    /// The window with the answers to a question is open.
    pub asking: Option<Asking>,
    /// What is typed and not sent, to the page's agent or as the answer to that question,
    /// and whether its box is open.
    pub draft: Option<crate::draft::Draft>,
    pub writing: bool,
}

/// Where the user's message to an agent is, in a word for its row.
fn posted(m: &crate::viewmodel::MessageRow) -> String {
    let word = match m.state.as_str() {
        "handed" => "handed over",
        "picked_up" => "picked up",
        "with_main" => "with main",
        "passed_on" => "passed on",
        "unread" => "not read",
        _ => "waiting",
    };
    format!("✉ {word}")
}

/// A drawn pane: its lines, the pictures to place, and what each artifact's cells are.
pub struct Frame {
    pub lines: Vec<Line<'static>>,
    pub placements: Vec<Placement>,
    pub hits: Vec<Hit>,
    /// Where the page stands, when it is an agent's.
    pub page: Option<Place>,
    /// Where the window with the keys stands, when it lies over the rest.
    pub popup: Option<Place>,
}

fn st(c: Color) -> Style {
    Style::default().fg(c)
}

fn mix(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let l = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t.clamp(0.0, 1.0)).round() as u8;
            Color::Rgb(l(r1, r2), l(g1, g2), l(b1, b2))
        }
        _ => a,
    }
}

/// A rounded card: `╭─ title ───╮ │ line │ ╰──╯`, content padded by one column.
fn card(title: &str, right: &str, body: Vec<Line<'static>>, width: usize, border: Color, title_style: Style) -> Vec<Line<'static>> {
    let inner = width.saturating_sub(4);
    let b = st(border);
    let head_t = if title.is_empty() { String::new() } else { format!(" {title} ") };
    let head_r = if right.is_empty() { String::new() } else { format!(" {right} ") };
    let fill = width.saturating_sub(2 + 1 + w(&head_t) + w(&head_r) + 1);
    let mut out = vec![Line::from(vec![
        Span::styled("╭─", b),
        Span::styled(head_t, title_style),
        Span::styled("─".repeat(fill), b),
        Span::styled(head_r, st(border)),
        Span::styled("─╮", b),
    ])];
    for l in body {
        let l = fit(l, inner);
        let pad = inner.saturating_sub(line_width(&l));
        let mut spans = vec![Span::styled("│ ", b)];
        spans.extend(l.spans);
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(" │", b));
        out.push(Line::from(spans));
    }
    out.push(Line::from(vec![Span::styled("╰", b), Span::styled("─".repeat(width.saturating_sub(2)), b), Span::styled("╯", b)]));
    out.into_iter().map(|l| fit(l, width)).collect()
}

/// An open section: an accent bar, a bold title and a dim count, then indented lines.
fn section(title: &str, right: &str, body: Vec<Line<'static>>, width: usize, t: &Theme) -> Vec<Line<'static>> {
    let mut out = vec![fit(
        Line::from(vec![
            Span::styled("▌ ", st(t.accent)),
            Span::styled(title.to_string(), st(t.fg).add_modifier(Modifier::BOLD)),
            Span::styled(if right.is_empty() { String::new() } else { format!("  {right}") }, st(t.dim)),
        ]),
        width,
    )];
    for l in body {
        let mut spans = vec![Span::raw("  ")];
        spans.extend(l.spans);
        out.push(fit(Line::from(spans), width));
    }
    out
}

fn wrapped(prefix: Span<'static>, text: &str, style: Style, width: usize, max: usize) -> Vec<Line<'static>> {
    let pw = w(&prefix.content);
    wrap(text, width.saturating_sub(pw).max(4), max)
        .into_iter()
        .enumerate()
        .map(|(i, l)| Line::from(vec![if i == 0 { prefix.clone() } else { Span::raw(" ".repeat(pw)) }, Span::styled(l, style)]))
        .collect()
}

/// `4m`, and of a step long past what it takes: `4m · usually 40s`.
fn past_usual(took: f64, usual: Option<f64>) -> String {
    ago(took) + &usual.map(|u| format!(" · usually {}", ago(u))).unwrap_or_default()
}

fn cmd_line(glyph: &str, c: &Cmd, verb: &str, t: &Theme) -> Line<'static> {
    let who = if c.who.is_empty() { String::new() } else { format!("{} › ", c.who) };
    let (gs, ts) = if c.ok { (st(t.accent), st(t.fg)) } else { (st(t.error), st(t.error)) };
    Line::from(vec![
        Span::styled(format!("{glyph} "), gs),
        Span::styled(clean(&who), st(t.dim)),
        Span::styled(clean(&c.summary), ts),
        Span::styled(format!("  {verb}{}", past_usual(c.age_s, c.usual_s)), st(if c.usual_s.is_some() { t.gold } else { t.dim })),
    ])
}

/// Below this many cells a step that is cut goes without its time.
const NARROW_STEP: usize = 48;

/// One of an agent's last steps, in at most `rows` lines: what it was, and how long it took
/// or has been running.
fn step_lines(lead: Span<'static>, r: &crate::viewmodel::StepRow, width: usize, rows: usize, t: &Theme) -> Vec<Line<'static>> {
    let (glyph, gs, text, took) = match r.state.as_str() {
        "running" => ("⧗ ", st(t.accent), st(t.fg), st(t.fg)),
        "waiting" => ("? ", st(t.gold), st(t.fg), st(t.gold)),
        "failed" => ("✗ ", st(t.error), st(t.dim), st(t.dim)),
        _ => ("✓ ", st(mix(t.sage, t.bg, 0.4)), st(t.dim), st(t.dim)),
    };
    // from before it said what it is doing now
    let old = st(mix(t.dim, t.bg, 0.4));
    let (text, took) = if r.before { (old, old) } else { (text, took) };
    let mut right: Vec<Span<'static>> = r.took_s.map(|s| Span::styled(if r.state == "waiting" { "waits for you".into() } else { format!("{:>4}", past_usual(s, r.usual_s)) }, if r.usual_s.is_some() { st(t.gold) } else { took })).into_iter().collect();
    // in a narrow column the words need the time's cells
    if width < NARROW_STEP && r.state != "waiting" && r.usual_s.is_none() && w(&r.text) + 12 > width * rows {
        right.clear();
    }
    let used = w(&lead.content) + 2 + if right.is_empty() { 0 } else { 2 + w(&right[0].content) };
    wrap(&r.text, width.saturating_sub(used).max(8), rows)
        .into_iter()
        .enumerate()
        .map(|(k, l)| flush(vec![lead.clone(), if k == 0 { Span::styled(glyph, gs) } else { Span::raw("  ") }, Span::styled(l, text)], std::mem::take(&mut right), width))
        .collect()
}

/// Turn the header's wheel in lines drawn before, if it is there: all of a frame that changes
/// between two seconds.
pub fn spin(lines: &mut [Line<'static>], frame: usize) -> bool {
    let Some(pill) = lines.first_mut().and_then(|l| l.spans.first_mut()) else { return false };
    let Some(icon) = SPINNER.iter().find(|s| pill.content.strip_prefix(' ').is_some_and(|p| p.starts_with(**s))) else { return false };
    pill.content = pill.content.replacen(icon, SPINNER[frame % SPINNER.len()], 1).into();
    true
}

fn header(vm: &ViewModel, frame: usize, width: usize, t: &Theme) -> Block {
    let h = &vm.header;
    let (icon, word, bg) = match h.state.as_str() {
        "working" if h.alive => (SPINNER[frame % SPINNER.len()], "WORKING", t.accent),
        "working" => ("▶", "WORKING", t.accent),
        "waiting_on_you" => ("?", "NEEDS YOU", t.gold),
        "waiting" => ("…", "WAITING", mix(t.gold, t.bg, 0.35)),
        "your_turn" => ("◇", "YOUR TURN", t.fg),
        "blocked" => ("■", "BLOCKED", t.error),
        "done" => ("✓", "DONE", t.sage),
        "failed" => ("✗", "FAILED", t.error),
        _ => ("·", "IDLE", t.dim),
    };
    let pill = Style::default().fg(t.bg).bg(bg).add_modifier(Modifier::BOLD);
    let page = vm.looking.as_ref();
    let mut left = vec![Span::styled(format!(" {icon} {word} "), pill), Span::raw("  ")];
    if let Some(l) = page.filter(|l| !l.by.is_empty()) {
        left.push(Span::styled(format!("{} › ", clean(&l.by)), st(t.dim)));
    }
    left.push(Span::styled(clean(page.map_or(&vm.title, |l| &l.name)), st(t.fg).add_modifier(Modifier::BOLD)));
    let ended = page.and_then(|l| l.ended_s);
    if let Some(e) = h.elapsed_s.filter(|_| ended.is_none()) {
        left.push(Span::styled(format!("  {}", ago(e)), st(t.dim)));
    }
    let wide = width >= 80 && ended.is_none();
    // the pulse: who is at work and how recently anything ran; quiet when nothing has
    let mut pulse: Vec<Span<'static>> = Vec::new();
    match (h.quiet_s, h.last_step_s) {
        // a finished helper's page: when that was, and how long it took
        _ if ended.is_some() => {
            let x = ended.unwrap_or_default();
            let (when, took) = (format!("finished {} ago", ago(x)), h.elapsed_s.map(|e| format!("took {} · ", ago(e - x))).unwrap_or_default());
            let used: usize = left.iter().map(|s| w(&s.content)).sum();
            pulse.push(Span::styled(if used + 2 + w(&took) + w(&when) <= width { took + &when } else { when }, st(t.dim)));
        }
        (Some(q), _) => pulse.push(Span::styled(format!("quiet {}", ago(q)), st(t.gold))),
        // one silent among the busy; its row says since when
        _ if h.quiet_helpers == 1 => pulse.push(Span::styled(format!("{} quiet", clean(&h.quiet_who)), st(t.gold))),
        _ if h.quiet_helpers > 1 => pulse.push(Span::styled(format!("{} helpers quiet", h.quiet_helpers), st(t.gold))),
        (None, Some(l)) => {
            let n = h.active_agents;
            let text = match (wide, n) {
                (true, 0) => format!("last step {}", ago(l)),
                (true, 1) => format!("1 helper · last step {}", ago(l)),
                (true, n) => format!("{n} helpers · last step {}", ago(l)),
                (false, 0) => ago(l),
                (false, 1) => format!("1 helper · {}", ago(l)),
                (false, n) => format!("{n} helpers · {}", ago(l)),
            };
            pulse.push(Span::styled(text, st(t.dim)));
        }
        (None, None) => {}
    }
    let right = match (h.words_old_s, h.last_post_age_s) {
        (Some(old), _) => format!("words {} old", ago(old)),
        (_, Some(_)) => String::new(),
        _ => "no status yet".into(),
    };
    let mut rw = if wide { w(&right) } else { 0 };
    let cells = |spans: &[Span]| spans.iter().map(|s| w(&s.content)).sum::<usize>();
    if let Some(f) = h.failure.as_ref().filter(|_| ended.is_none()) {
        // cut to the room there is: for some of it the last post's age gives way, then the pulse
        let room = |beside: usize| width.saturating_sub(cells(&left) + beside + 6);
        if room(cells(&pulse) + rw + 2) < 24 {
            rw = 0;
        }
        if room(cells(&pulse)) < 12 {
            pulse.clear();
        }
        let most = room(cells(&pulse) + if rw > 0 { rw + 2 } else { 0 });
        let f = fit(Line::from(clean(f)), most).spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        pulse.insert(0, Span::styled(format!("✗ {f} "), st(t.error)));
    }
    let pw = cells(&pulse);
    let left = fit(Line::from(left), width.saturating_sub(pw + rw + if pw > 0 { 3 } else { 1 }).max(width.min(12)));
    let lw = line_width(&left);
    let mut spans = left.spans.clone();
    if pw > 0 && lw + 2 + pw <= width {
        // the pulse in the middle when there is room, else right after the title
        let room = width.saturating_sub(lw + pw + rw);
        let gap = if wide { (room / 2).max(2) } else { room.max(2) };
        spans.push(Span::raw(" ".repeat(gap)));
        spans.extend(pulse);
    }
    if rw > 0 {
        let used: usize = spans.iter().map(|s| w(&s.content)).sum();
        if used + 2 + rw <= width {
            spans.push(Span::raw(" ".repeat(width - used - rw)));
            spans.push(Span::styled(right, st(t.dim)));
        }
    }
    Block { lines: vec![fit(Line::from(spans), width), Line::default()], min: 1, keep: 255, ..Default::default() }
}

/// Since when a question stands, and how many more do.
fn standing(a: &crate::viewmodel::Ask) -> String {
    let more = (a.more > 0).then(|| format!("+{} more", a.more));
    a.age_s.map(ago).into_iter().chain(more).collect::<Vec<_>>().join(" · ")
}

fn ask(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let a = vm.ask.as_ref()?;
    let inner = width.saturating_sub(4);
    let mut body = wrapped(Span::raw(""), &a.question, st(t.gold).add_modifier(Modifier::BOLD), inner, 3);
    let mut tail = Vec::new();
    if let Some(g) = &a.guess {
        tail.push(Span::styled("my guess ", st(t.dim)));
        tail.push(Span::styled(clean(g), st(t.fg)));
    }
    if let Some(d) = &a.default {
        tail.push(Span::styled(if tail.is_empty() { "if no answer " } else { "  ·  if no answer " }, st(t.dim)));
        tail.push(Span::styled(clean(d), st(t.fg)));
    }
    if !tail.is_empty() && a.reply.is_none() {
        body.push(Line::from(tail));
    }
    let loud = Style::default().fg(t.bg).bg(t.gold).add_modifier(Modifier::BOLD);
    let named = |s: &str| if a.who.is_empty() { s.to_string() } else { format!("{} {}", clean(&a.who), s) };
    let lines = if let Some(m) = &a.reply {
        // it has its answer: where that is, until the agent takes the question down
        let says = format!(" · {} · a to change it ", clean(&m.says));
        let room = width.saturating_sub(w(&says) + 9);
        let text = fit(Line::from(clean(&m.text)), room).spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        let mut lines = card(&named("answered"), &standing(a), body, width, t.dim, st(t.fg).add_modifier(Modifier::BOLD));
        edge(&mut lines, vec![Span::styled("✉ ", st(t.accent)), Span::styled(text, st(t.fg)), Span::styled(says.trim_end().to_string(), st(t.dim))], width, st(t.dim));
        lines
    } else {
        let right = if a.answered { "you replied · answered?".into() } else { standing(a) };
        let mut lines = card(&format!("? {}", named("needs you")), &right, body, width, t.gold, loud);
        if let Some(how) = to_answer(a) {
            edge(&mut lines, vec![Span::styled(how, st(t.gold).add_modifier(Modifier::BOLD))], width, st(t.gold));
        }
        lines
    };
    let n = lines.len();
    let hits = (0..n).map(|r| (r, 0..width, HitTarget::Ask)).collect();
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 250, hits, ..Default::default() })
}

/// What `a` does for this question; nothing when nobody is there to read an answer.
fn to_answer(a: &crate::viewmodel::Ask) -> Option<&'static str> {
    match a.place.as_str() {
        "here" => Some("a to answer"),
        "chat" => Some("a takes you there to answer"),
        _ => None,
    }
}

/// Have a card's lower edge say something.
fn edge(card: &mut [Line<'static>], says: Vec<Span<'static>>, width: usize, border: Style) {
    let Some(last) = card.last_mut().filter(|_| width >= 12) else { return };
    let says = fit(Line::from(says), width.saturating_sub(6));
    let fill = width.saturating_sub(5 + line_width(&says));
    let mut spans = vec![Span::styled("╰─ ", border)];
    spans.extend(says.spans);
    spans.extend([Span::raw(" "), Span::styled(format!("{}╯", "─".repeat(fill)), border)]);
    *last = fit(Line::from(spans), width);
}

fn now_card(vm: &ViewModel, width: usize, cx: &Cx) -> Block {
    let t = cx.t;
    let inner = width.saturating_sub(4);
    let mut body: Vec<Line<'static>> = Vec::new();
    if let Some(g) = &vm.goal {
        body.extend(wrapped(Span::styled("◎ ", st(t.dim)), g, st(t.dim).add_modifier(Modifier::ITALIC), inner, 2));
    }
    if let Some(d) = &vm.doing {
        let (g, gs) = match vm.header.state.as_str() {
            "done" => ("✓ ", st(t.sage)),
            "failed" => ("✗ ", st(t.error)),
            "blocked" => ("■ ", st(t.error)),
            _ => ("▶ ", st(t.accent)),
        };
        let style = if d.posted { st(t.fg).add_modifier(Modifier::BOLD) } else { st(t.fg) };
        body.extend(wrapped(Span::styled(g, gs.add_modifier(Modifier::BOLD)), &d.text, style, inner, 3));
    }
    let steps = || vm.steps.iter().take(cx.steps.main);
    // with no rows for its steps, what runs now is the one said, before why
    if let Some(c) = vm.running.as_ref().filter(|_| steps().len() == 0) {
        body.push(cmd_line("  ⧗", c, "running ", t));
    }
    if let Some(why) = vm.why.as_ref().filter(|_| width >= 80) {
        body.extend(wrapped(Span::styled("  because ", st(t.dim)), why, st(t.dim), inner, 2));
    }
    if let Some(c) = &vm.confidence {
        body.extend(wrapped(Span::styled("  sure? ", st(t.dim)), c, st(t.dim), inner, 1));
    }
    body.extend(steps().flat_map(|r| step_lines(Span::raw("  "), r, inner, cx.steps.rows, t)));
    if let Some(n) = &vm.next {
        // said before the plan moved on: it may have come already
        let (arrow, text) = if vm.next_old { (t.dim, t.dim) } else { (t.accent, t.fg) };
        body.extend(wrapped(Span::styled("  next → ", st(arrow)), n, st(text), inner, 1 + cx.steps.rows));
    }
    if let Some(p) = &vm.phase {
        let mut spans = vec![Span::raw("  ")];
        for (i, step) in p.steps.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(" ── ", st(t.dim)));
            }
            let (g, s) = match p.current {
                _ if p.all_done => ("●", st(t.sage)),
                Some(c) if i < c => ("●", st(t.sage)),
                Some(c) if i == c => ("◉", st(t.accent).add_modifier(Modifier::BOLD)),
                _ => ("○", st(t.dim)),
            };
            spans.push(Span::styled(format!("{g} "), s));
            spans.push(Span::styled(clean(step), if p.current == Some(i) && !p.all_done { st(t.fg).add_modifier(Modifier::BOLD) } else { st(t.dim) }));
        }
        let line = Line::from(spans);
        if line_width(&line) <= inner {
            body.push(Line::default());
            body.push(line);
        } else if let Some(c) = p.current {
            body.push(Line::from(vec![
                Span::styled(format!("  step {}/{} ", c + 1, p.steps.len()), st(t.dim)),
                Span::styled(clean(&p.steps[c.min(p.steps.len().saturating_sub(1))]), st(t.accent).add_modifier(Modifier::BOLD)),
            ]));
        }
    }
    if !vm.facts.is_empty() {
        body.extend(wrapped(Span::raw("  "), &vm.facts.join("  ·  "), st(mix(t.dim, t.bg, 0.2)), inner, 1));
    }
    if body.is_empty() {
        body.push(Line::from(Span::styled(vm.hint.clone().unwrap_or_default(), st(t.dim))));
    }
    // how long it has said so, and how much it did meanwhile: the words may be behind
    let at_it = vm.doing_s.filter(|_| width >= 36).map(|s| match vm.doing_steps {
        0 => format!("for {}", ago(s)),
        1 => format!("for {} · 1 step", ago(s)),
        n => format!("for {} · {n} steps", ago(s)),
    });
    // or why it has not answered `r` yet
    let owes = vm.asked.as_ref().filter(|_| width >= 36).map(|q| format!("↻ {}", says_in(q, width - 14)));
    // or where the user's message to it is, which the foot of its page says at length
    let mail = vm.message.as_ref().filter(|_| width >= 36 && vm.looking.is_none()).map(posted);
    let lines = card("now", &owes.or(mail).or(at_it).unwrap_or_default(), body, width, t.dim, st(t.dim));
    // the main agent's own page; on a page there is nowhere further to go
    let opens = vm.looking.is_none() && !vm.everyone.is_empty();
    let hits = (0..lines.len()).filter(|_| opens).map(|r| (r, 0..width, HitTarget::Agent(0))).collect();
    Block { min: lines.len().min(5), lines, keep: 240, hits, ..Default::default() }
}

fn progress(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let p = vm.progress.as_ref()?;
    let mut body = Vec::new();
    let num = |x: f64| if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x:.1}") };
    // last on its line, so a narrow pane cuts the names and nothing else
    let named = (!p.newest.is_empty()).then(|| Span::styled(format!("  last: {}", clean(&p.newest.join(", "))), st(t.dim)));
    match (p.frac, p.total) {
        (Some(frac), Some(total)) => {
            let label = format!(" {:>3.0}%", frac * 100.0);
            let bw = width.saturating_sub(4 + w(&label)).clamp(8, 48);
            let filled = (frac * bw as f64).round() as usize;
            let mut spans: Vec<Span<'static>> = (0..bw)
                .map(|i| {
                    if i < filled {
                        Span::styled("█", st(mix(t.accent, t.gold, i as f64 / bw.max(1) as f64)))
                    } else {
                        Span::styled("░", st(mix(t.dim, t.bg, 0.55)))
                    }
                })
                .collect();
            spans.push(Span::styled(label, st(t.fg).add_modifier(Modifier::BOLD)));
            body.push(Line::from(spans));
            let mut info = Line::from(Span::styled(format!("{}/{} {}", num(p.done), num(total), clean(&p.unit)), st(t.fg)));
            if p.live {
                info.push_span(Span::styled(" (live)", st(t.dim)));
            }
            // in the order a narrow pane keeps them, each whole or not at all
            let mut more: Vec<Vec<Span<'static>>> = Vec::new();
            if let Some((what, left)) = p.left() {
                more.push(vec![Span::styled(format!("  {what} "), st(t.dim)), Span::styled(clean(left), st(t.fg).add_modifier(Modifier::BOLD))]);
            }
            if let Some(r) = &p.rate {
                more.push(vec![Span::styled(format!("  {}", clean(r)), st(t.dim))]);
            }
            if p.retired_stale {
                more.push(vec![Span::styled("  stale", st(t.dim))]);
            } else if let Some(s) = p.stale_s {
                more.push(vec![Span::styled(format!("  as of {} ago", ago(s)), st(t.gold))]);
            }
            if !p.spark.is_empty() {
                more.push(vec![Span::styled(format!("  {}", sparkline(&p.spark)), st(t.accent))]);
            }
            let all = more.into_iter().all(|part| {
                let fits = info.width() + part.iter().map(|s| w(&s.content)).sum::<usize>() + 2 <= width;
                if fits {
                    info.spans.extend(part);
                }
                fits
            });
            info.spans.extend(named.filter(|_| all));
            body.push(info);
        }
        _ => {
            let mut line = vec![Span::styled("▸ ", st(t.accent)), Span::styled(format!("{} {}", num(p.done), clean(&p.unit)), st(t.fg))];
            line.extend(named);
            body.push(Line::from(line));
        }
    }
    let lines = section("PROGRESS", "", body, width, t);
    let n = lines.len();
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 220, ..Default::default() })
}

fn watch(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let wt = vm.watch.as_ref()?;
    let name = std::path::Path::new(&wt.path).file_name().and_then(|n| n.to_str()).unwrap_or(&wt.path).to_string();
    let right = match wt.age_s {
        None => "not found".to_string(),
        Some(a) if wt.stalled => format!("no output for {}", ago(a)),
        Some(a) => format!("{} ago", ago(a)),
    };
    let body: Vec<Line<'static>> = wt.lines.iter().map(|l| Line::from(Span::styled(clean(l), st(t.dim)))).collect();
    let border = if wt.stalled { t.gold } else { mix(t.dim, t.bg, 0.4) };
    let lines = card(&format!("tail {}", clean(&name)), &right, body, width, border, st(if wt.stalled { t.gold } else { t.dim }));
    let n = lines.len().min(3);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 210, ..Default::default() })
}

/// A line with `right` set flush right, the left side cut to make room.
fn flush(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let rw: usize = right.iter().map(|s| w(&s.content)).sum();
    if rw == 0 {
        return fit(Line::from(left), width);
    }
    let left = fit(Line::from(left), width.saturating_sub(rw + 2).max(8));
    let pad = width.saturating_sub(line_width(&left) + rw).max(2);
    let mut spans = left.spans;
    spans.push(Span::raw(" ".repeat(pad)));
    spans.extend(right);
    fit(Line::from(spans), width)
}

/// The plan (with the helpers under its items), or the helpers alone, as a tree.
fn tree_block(tree: tree::Tree, keep: u8, cx: &Cx) -> Block {
    let (lines, hits) = tree.full(cx.steps.helper, cx.steps.rows);
    Block { lines: [lines, vec![Line::default()]].concat(), min: tree.min(), keep, tree: Some(tree), hits, ..Default::default() }
}

fn investigation(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let inv = vm.investigation.as_ref()?;
    let iw = width.saturating_sub(2);
    let mut body = Vec::new();
    if let Some(q) = &inv.question {
        body.extend(wrapped(Span::styled("Q  ", st(t.accent).add_modifier(Modifier::BOLD)), q, st(t.fg).add_modifier(Modifier::BOLD), iw, 3));
    }
    if let Some(h) = &inv.hypothesis {
        let label = if inv.finding { "∴  " } else { "H  " };
        body.extend(wrapped(Span::styled(label, st(t.gold).add_modifier(Modifier::BOLD)), h, st(t.fg), iw, 3));
        if let Some(c) = &inv.confidence {
            body.extend(wrapped(Span::styled("   sure? ", st(t.dim)), c, st(t.dim), iw, 2));
        }
    }
    for e in &inv.evidence {
        let (g, s) = match e.mark.as_str() {
            "for" => ("+  ", st(t.sage)),
            "against" => ("−  ", st(t.error)),
            _ => ("·  ", st(t.dim)),
        };
        body.extend(wrapped(Span::styled(g, s), &e.text, st(t.fg), iw, 2));
    }
    let lines = section(if inv.finding { "FINDING" } else { "INVESTIGATING" }, "", body, width, t);
    let n = lines.len().min(4);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 190, ..Default::default() })
}

fn extras(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let mut body = Vec::new();
    for p in &vm.plots {
        let shown = if p.caption.is_empty() { p.path.clone() } else { p.caption.clone() };
        body.push(Line::from(vec![
            Span::styled("▣ ", st(t.accent)),
            Span::styled(clean(&shown), st(t.fg)),
            Span::styled(if p.caption.is_empty() { String::new() } else { format!("  {}", clean(&p.path)) }, st(t.dim)),
        ]));
    }
    if body.is_empty() {
        return None;
    }
    let lines = section("NOTES", "", body, width, t);
    let n = lines.len().min(3);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 120, ..Default::default() })
}

/// A path or link as short as it can be read: `~` for home, a link's host dropped to its path.
fn short_target(s: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() && let Some(rest) = s.strip_prefix(&home) {
        return format!("~{rest}");
    }
    s.to_string()
}

/// An older set is its one line, unless a question about it is still up: its pictures were
/// seen; a click on it turns that round. One whose pictures are drawn elsewhere is too, and
/// one with pictures that may be another project's.
fn set_open(g: &crate::viewmodel::ArtifactGroupRow, gi: usize, cx: &Cx) -> bool {
    let by_hand = cx.ui.open.contains(&g.name);
    let sure = || g.items.iter().all(|i| i.own || i.picture.is_none());
    !cx.ui.closed.contains(&g.name) && (by_hand || (g.new || g.asked || g.pinned) && cx.elsewhere != Some(gi) && sure())
}

/// Whether the artifacts have a row for it: at rest the few that are current, and what the
/// user opened.
fn listed(g: &crate::viewmodel::ArtifactGroupRow, cx: &Cx) -> bool {
    cx.everything || cx.ui.all || g.current || cx.ui.open.contains(&g.name)
}

/// Whether the artifacts draw this set's pictures under its row.
fn drawn_open(g: &crate::viewmodel::ArtifactGroupRow, gi: usize, cx: &Cx) -> bool {
    listed(g, cx) && set_open(g, gi, cx) && (gi < 3 || g.current) && !g.scratch && (g.items.len() > 1 || g.title.is_some()) && !g.items.is_empty() && g.items.iter().all(|i| i.picture.is_some())
}

fn artifacts(vm: &ViewModel, width: usize, cx: &Cx, out: &mut Vec<Placement>) -> Option<Block> {
    if vm.artifacts.is_empty() {
        return None;
    }
    let t = cx.t;
    let wide = width >= 80;
    let iw = width.saturating_sub(2);
    let page = vm.looking.is_some();
    // whose each is; on a page they are its agent's, but for its helpers' own
    let whose = wide && (!page || vm.artifacts.iter().any(|g| !g.who.is_empty()));
    let new = vm.artifacts.iter().filter(|g| g.new).count();
    let theirs = vm.artifacts.iter().any(|g| g.scratch);
    let right = match vm.artifacts.len() - usize::from(theirs) {
        0 => String::new(),
        n if new > 0 => format!("{n} · {new} new"),
        n => n.to_string(),
    };
    let kw = 8;
    let mut body: Vec<Line<'static>> = Vec::new();
    // each set's own row, for the digits drawn in its gutter
    let mut set_rows: Vec<(usize, usize)> = Vec::new();
    // (body line, columns within the body, artifact); None columns: the whole row
    let mut hits: Vec<(usize, Option<Range<usize>>, HitTarget)> = Vec::new();
    let meta = |who: &str, age: f64, temporary: bool| -> Vec<Span<'static>> {
        let mut v = Vec::new();
        if temporary {
            v.push(Span::styled("tmp  ", st(t.gold)));
        }
        if whose {
            let who = if who.is_empty() && !page { "main".to_string() } else { clean(who) };
            let who = if who.chars().count() > 14 { who.chars().take(13).collect::<String>() + "…" } else { who };
            v.push(Span::styled(format!("{who:<14}"), st(t.dim)));
        }
        v.push(Span::styled(format!(" {:>5}", ago(age)), st(t.dim)));
        v
    };
    for (gi, g) in vm.artifacts.iter().enumerate().filter(|(_, g)| listed(g, cx)) {
        if g.scratch {
            let last = g.items.first().map(|i| format!("  last: {}", clean(&i.name))).unwrap_or_default();
            hits.push((body.len(), None, HitTarget::Artifact { group: gi, item: None }));
            set_rows.push((body.len(), gi));
            body.push(flush(vec![Span::styled(format!("  {:<kw$}{} pictures{last}", "scratch", g.items.len()), st(t.dim))], meta(&g.who, g.age_s, true), iw));
            if cx.ui.open.contains(&g.name) {
                for (k, i) in g.items.iter().take(8).enumerate() {
                    let dir = std::path::Path::new(&i.target).parent().map(|d| short_target(&d.to_string_lossy())).filter(|_| wide).unwrap_or_default();
                    hits.push((body.len(), None, HitTarget::Artifact { group: gi, item: Some(k) }));
                    body.push(flush(vec![Span::styled(format!("    {}", clean(&i.name)), st(t.fg)), Span::styled(format!("  {}", clean(&dir)), st(t.dim))], meta(&i.who, i.age_s, false), iw));
                }
                if g.items.len() > 8 {
                    body.push(Line::from(Span::styled(format!("    … {} older, on their helpers' pages", g.items.len() - 8), st(t.dim))));
                }
            }
            continue;
        }
        let dot = if g.new { Span::styled("• ", st(t.accent).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") };
        let set = g.items.len() > 1 || g.title.is_some();
        if set {
            let name = g.title.clone().unwrap_or_else(|| g.name.replace('_', " "));
            let what = format!("  {} {}", g.items.len(), if g.items.iter().all(|i| i.kind == "picture") { "pictures" } else { "items" });
            hits.push((body.len(), None, HitTarget::Artifact { group: gi, item: None }));
            set_rows.push((body.len(), gi));
            body.push(flush(
                vec![dot, Span::styled(format!("{:<kw$}", "set"), st(t.dim)), Span::styled(clean(&name), st(t.fg).add_modifier(Modifier::BOLD)), Span::styled(what, st(t.dim))],
                meta(&g.who, g.age_s, g.temporary),
                iw,
            ));
            // a new set of pictures (options to pick from) is drawn; an older one is listed
            let pics: Vec<crate::viewmodel::Picture> = g.items.iter().filter_map(|i| i.picture.clone()).collect();
            let open = set_open(g, gi, cx);
            if drawn_open(g, gi, cx) {
                let p = crate::viewmodel::Panel { id: format!("artifact/{}", g.name), kind: crate::panel::Kind::Image, images: pics, rows: Some(cx.height / 4), ..Default::default() };
                let (lines, at) = panels::image_cells(&p, iw.saturating_sub(4), cx, out);
                let base = body.len();
                hits.extend(at.into_iter().map(|(r, cols, k)| (base + r, Some(cols.start + 4..cols.end + 4), HitTarget::Artifact { group: gi, item: Some(k) })));
                body.extend(lines.into_iter().map(|l| {
                    let mut s = vec![Span::raw("    ")];
                    s.extend(l.spans);
                    Line::from(s)
                }));
            } else if open {
                for (k, i) in g.items.iter().enumerate() {
                    let label = if i.name.is_empty() || i.target.ends_with(&i.name) { String::new() } else { format!("{}  ", clean(&i.name)) };
                    hits.push((body.len(), None, HitTarget::Artifact { group: gi, item: Some(k) }));
                    body.push(fit(Line::from(vec![Span::raw("    "), Span::styled(label, st(t.fg)), Span::styled(clean(&short_target(&i.target)), st(t.dim))]), iw));
                }
            }
            continue;
        }
        let Some(i) = g.items.first() else { continue };
        let (first, second) = match i.kind.as_str() {
            "commit" | "merge" | "push" => (i.target.clone(), i.name.clone()),
            "page" => (i.name.clone(), if i.name == i.target { String::new() } else { short_target(&i.target) }),
            // a file: its name, then (wide) the folder it is in
            _ => {
                let path = std::path::Path::new(&i.target);
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(&i.target).to_string();
                let dir = path.parent().map(|d| short_target(&d.to_string_lossy())).filter(|_| wide).unwrap_or_default();
                (name, dir)
            }
        };
        let mut left = vec![dot, Span::styled(format!("{:<kw$}", i.kind), st(t.dim)), Span::styled(clean(&first), st(t.fg))];
        if !second.is_empty() {
            let dim = !matches!(i.kind.as_str(), "commit" | "merge" | "push");
            left.push(Span::styled(format!("  {}", clean(&second)), st(if dim { t.dim } else { t.fg })));
        }
        if let Some(wh) = i.what.as_ref().filter(|w| **w != first) {
            left.push(Span::styled(format!("  {}", clean(wh)), st(t.dim)));
        }
        hits.push((body.len(), None, HitTarget::Artifact { group: gi, item: Some(0) }));
        set_rows.push((body.len(), gi));
        body.push(flush(left, meta(&g.who, g.age_s, g.temporary), iw));
    }
    let hidden = || vm.artifacts.iter().filter(|g| !listed(g, cx));
    let scratch = hidden().find(|g| g.scratch);
    let more = hidden().count() - usize::from(scratch.is_some());
    if let Some(g) = scratch.filter(|_| more == 0) {
        hits.push((body.len(), None, HitTarget::Earlier));
        body.push(Line::from(Span::styled(format!("… {} pictures made to check something", g.items.len()), st(t.dim))));
    } else if more > 0 {
        let new = hidden().filter(|g| g.new).count();
        let what = if new > 0 { format!("… {more} more, {new} new") } else { format!("… {more} earlier") };
        let here = cx.ui.cursor == Some(HitTarget::Earlier);
        hits.push((body.len(), None, HitTarget::Earlier));
        body.push(Line::from(Span::styled(what, if here { st(t.accent) } else { st(t.dim) })));
    }
    // all of them are listed: the title is the way back
    let folds = cx.ui.all && !page;
    let right = if folds { format!("{right} · fewer ▴") } else { right };
    let mut lines = section("ARTIFACTS", &right, body, width, t);
    // the gutter numbers each set (1–9 open it here, and in `agent-status menu`) and points
    // at the cursor's
    {
        for (r, gi) in &set_rows {
            let here = cx.ui.cursor.is_some_and(|c| c.group() == Some(*gi));
            let digit = if *gi < 9 { char::from(b'1' + *gi as u8) } else { ' ' };
            if let Some(first) = lines.get_mut(r + 1).and_then(|l| l.spans.first_mut()) {
                *first = Span::styled(format!("{}{digit}", if here { '▸' } else { ' ' }), st(if here { t.accent } else { t.dim }));
            }
        }
    }
    // what the last action did, right under the title, so a short pane keeps it
    let said = cx.ui.footer.as_ref().filter(|_| !page).map(|f| fit(Line::from(vec![Span::raw("  "), Span::styled(clean(f), st(t.gold))]), width));
    let top = 1 + usize::from(said.is_some());
    if let Some(l) = &said {
        lines.insert(1, l.clone());
    }
    // the section's title is line 0 and indents the body by two columns
    let mut hits: Vec<BlockHit> = hits.into_iter().map(|(r, cols, h)| (r + top, cols.map_or(0..width, |c| (c.start + 2).min(width)..(c.end + 2).min(width)), h)).collect();
    if folds {
        hits.insert(0, (0, 0..width, HitTarget::Earlier));
    }
    let at = set_rows.iter().map(|(r, _)| r + top).chain([lines.len() - usize::from(more > 0)]).collect();
    let list = Some(List { lines: lines.clone(), hits: hits.clone(), at, all: vm.artifacts.len(), last: lines.last().filter(|_| more > 0 || scratch.is_some()).cloned(), more: if cx.ui.all { HitTarget::Agent(0) } else { HitTarget::Earlier }, width });
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: top, keep: if folds { 235 } else { 110 }, list, hits, ..Default::default() })
}

/// Rows "since you looked" scrolls through: the new ones, a divider, the older ones.
pub fn since_len(vm: &ViewModel) -> usize {
    vm.since.len() + vm.older.len() + usize::from(divider_before_older(vm))
}

/// Where scrolling "since you looked" `by` rows from `at` leads, of `len` rows. 0 is at rest;
/// the first step, however many rows it is, opens the list at its top (1).
pub fn since_scroll(at: usize, by: isize, len: usize) -> usize {
    let by = if at == 0 { by.min(1) } else { by };
    at.saturating_add_signed(by).min(len)
}

fn divider_before_older(vm: &ViewModel) -> bool {
    vm.older.first().is_some_and(|r| r.kind != "divider")
}

/// Since you looked: at rest (`scroll` 0) its title and one new entry: a failure, else a
/// decision made for the user, else the last; scrolled, the list from row `scroll` on, in half the pane or more when more is free.
/// Only what can be on screen is drawn.
fn since(vm: &ViewModel, scroll: usize, height: usize, width: usize, t: &Theme) -> Block {
    let limit = if scroll > 0 { height } else { vm.since.len().min(1) };
    let total = since_len(vm);
    let start = match scroll {
        0 => ["failure", "call"].iter().find_map(|k| vm.since.iter().position(|r| r.kind == *k)).unwrap_or(0),
        n => (n - 1).min(total.saturating_sub(1)),
    };
    let older_at = vm.since.len() + usize::from(divider_before_older(vm));
    let mut rows: Vec<Line<'static>> = Vec::new();
    for k in start..(start + limit).min(total) {
        let (r, new) = if k < vm.since.len() {
            (&vm.since[k], true)
        } else if k < older_at {
            rows.push(fit(Line::from(Span::styled("  ┄┄ earlier ┄┄", st(t.dim))), width));
            continue;
        } else {
            (&vm.older[k - older_at], false)
        };
        if r.kind == "divider" {
            rows.push(fit(Line::from(Span::styled(format!("  ┄┄ {} ┄┄", clean(&r.text)), st(t.dim))), width));
            continue;
        }
        let (glyph, gs, base) = match r.kind.as_str() {
            "failure" => ("✗ ", st(t.error), t.error),
            "call" => ("◆ ", st(t.gold), t.fg),
            "plan_done" => ("", st(t.sage), t.fg),
            "result" => ("✓ ", st(t.sage), t.fg),
            "merge" => ("⎇ ", st(t.accent), t.fg),
            "retired" => ("", st(t.dim), t.dim),
            _ => ("", st(t.fg), t.fg),
        };
        let who = if r.who.is_empty() { String::new() } else { format!("{} › ", r.who) };
        rows.push(fit(
            Line::from(vec![
                Span::styled(format!("  {:>4}  ", ago(r.age_s)), st(t.dim)),
                Span::styled(glyph, if new { gs } else { st(t.dim) }),
                Span::styled(clean(&who), st(t.dim)),
                Span::styled(clean(&r.text), st(if new { base } else { t.dim })),
            ]),
            width,
        ));
    }
    let mut right = if vm.since.is_empty() { "nothing new".to_string() } else { format!("{} new", vm.since.len()) };
    let earlier = vm.older.iter().filter(|r| r.kind != "divider").count();
    if earlier > 0 {
        right.push_str(&format!(" · {earlier} earlier"));
    }
    let mut lines = vec![fit(
        Line::from(vec![
            Span::styled("▌ ", st(t.accent)),
            Span::styled("SINCE YOU LOOKED", st(t.fg).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {right}"), st(t.dim)),
            Span::styled(if earlier > 0 || total > limit { "  j/k" } else { "" }, st(mix(t.dim, t.bg, 0.4))),
        ]),
        width,
    )];
    lines.extend(rows);
    let min = if scroll > 0 { lines.len().min(height / 2).max(2) } else { lines.len() };
    Block { lines, min, keep: 90, fill: true, ..Default::default() }
}

struct Cx<'a> {
    t: &'a Theme,
    ui: &'a Ui,
    gfx: &'a dyn Graphics,
    height: usize,
    steps: Steps,
    /// The set whose pictures go in the rows nothing else needs, not under its own row.
    elsewhere: Option<usize>,
    /// It scrolls: no artifact is left out.
    everything: bool,
}

/// How many steps are drawn under what the main agent says it is doing, and under each
/// running helper's sentence, and the rows a long one may take.
#[derive(Clone, Copy)]
struct Steps {
    main: usize,
    helper: usize,
    rows: usize,
}

/// They fill rows nothing else needs: the first of these that fits is drawn.
const STEPS: [Steps; 8] = [
    Steps { main: 5, helper: 2, rows: 2 },
    Steps { main: 5, helper: 2, rows: 1 },
    Steps { main: 4, helper: 1, rows: 1 },
    Steps { main: 3, helper: 1, rows: 1 },
    Steps { main: 2, helper: 1, rows: 1 },
    Steps { main: 2, helper: 0, rows: 1 },
    Steps { main: 1, helper: 0, rows: 1 },
    Steps { main: 0, helper: 0, rows: 1 },
];

/// Pad every line to `width` cells (for side-by-side columns).
fn pad_to(l: Line<'static>, width: usize) -> Line<'static> {
    let l = fit(l, width);
    let pad = width.saturating_sub(line_width(&l));
    let mut spans = l.spans;
    if pad > 0 {
        spans.push(Span::raw(" ".repeat(pad)));
    }
    Line::from(spans)
}

/// Columns of lines side by side, `gap` cells apart.
fn join(cols: Vec<(Vec<Line<'static>>, usize)>, gap: usize) -> Vec<Line<'static>> {
    let h = cols.iter().map(|(l, _)| l.len()).max().unwrap_or(0);
    (0..h)
        .map(|i| {
            let mut spans = Vec::new();
            for (k, (lines, w)) in cols.iter().enumerate() {
                if k > 0 {
                    spans.push(Span::raw(" ".repeat(gap)));
                }
                spans.extend(pad_to(lines.get(i).cloned().unwrap_or_default(), *w).spans);
            }
            Line::from(spans)
        })
        .collect()
}

/// The whole pane, exactly `height` lines, without pictures (text in their place).
pub fn view_lines(vm: &ViewModel, scroll: usize, frame: usize, width: usize, height: usize, t: &Theme) -> Vec<Line<'static>> {
    render(vm, scroll, frame, width, height, t, &TextOnly).0
}

/// The whole pane, and the pictures kitty must place in it.
pub fn render(vm: &ViewModel, scroll: usize, frame_no: usize, width: usize, height: usize, t: &Theme, gfx: &dyn Graphics) -> (Vec<Line<'static>>, Vec<Placement>) {
    let f = frame(vm, &Ui::default(), scroll, frame_no, width, height, t, gfx);
    (f.lines, f.placements)
}

/// The whole pane as the view draws it: its lines, the pictures kitty must place in it,
/// and where each artifact is.
#[allow(clippy::too_many_arguments)]
pub fn frame(vm: &ViewModel, ui: &Ui, scroll: usize, frame: usize, width: usize, height: usize, t: &Theme, gfx: &dyn Graphics) -> Frame {
    // the box in the window with the answers is none of the page's
    let under = ui.asking.as_ref().map(|_| Ui { writing: false, draft: None, footer: None, ..ui.clone() });
    let below = under.as_ref().unwrap_or(ui);
    let mut f = match &vm.looking {
        Some(l) => page::frame(vm, l, below, frame, width, height, t, gfx),
        None => overview(vm, below, scroll, frame, width, height, t, gfx),
    };
    f.popup = match &ui.asking {
        Some(a) => Some(answer::lay(&mut f, vm, a, ui, width, height, t)),
        None => ui.help.map(|top| popup::lay(&mut f, top, width, height, t)),
    };
    f
}

#[allow(clippy::too_many_arguments)]
fn overview(vm: &ViewModel, ui: &Ui, scroll: usize, frame: usize, width: usize, height: usize, t: &Theme, gfx: &dyn Graphics) -> Frame {
    // the picture being worked on goes where rows are free, and in the row of its set if none are
    let first = spare::pictures(vm, ui).next().map(|p| p.0);
    let (mut f, drew) = whole(vm, scroll, frame, width, Cx { t, ui, gfx, height, steps: STEPS[0], elsewhere: first, everything: false });
    if drew != first {
        f = whole(vm, scroll, frame, width, Cx { t, ui, gfx, height, steps: STEPS[0], elsewhere: None, everything: false }).0;
    }
    // the blank line under the header, while there is room for one
    if let Some(l) = f.lines.get_mut(1).filter(|l| line_width(l) == 0) {
        *l = fit(under_header(vm, ui, t), width);
    }
    f
}

/// The pane with as many steps as fit, and the set whose pictures its free rows took.
fn whole(vm: &ViewModel, scroll: usize, frame: usize, width: usize, mut cx: Cx) -> (Frame, Option<usize>) {
    let mut placements: Vec<Placement> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    for steps in STEPS {
        placements.clear();
        cx.steps = steps;
        blocks = sections(vm, scroll, frame, width, &cx, &mut placements);
        // since you looked, the one that fills, needs only its `min`
        if blocks.iter().map(|b| if b.fill { b.min } else { b.lines.len() }).sum::<usize>() <= cx.height {
            break;
        }
    }
    let mut spare = spare::Spare::new(vm, &cx);
    let f = fitted(blocks, placements, width, &cx, &mut spare);
    (f, spare.drew)
}

/// What an agent said to be `busy: COMMAND, 40s` or the like is, in `room` cells: the
/// command is cut, not the time.
fn says_in(says: &str, room: usize) -> String {
    let says = clean(says);
    let cut = |s: &str, n: usize| fit(Line::from(s.to_string()), n).spans.iter().map(|s| s.content.as_ref()).collect::<String>();
    match says.rsplit_once(", ") {
        Some((what, time)) if says.starts_with("busy: ") && room > w(time) + 10 => format!("{}, {time}", cut(what, room - w(time) - 2)),
        _ => cut(&says, room),
    }
}

/// What came of the user's `r`: how many were asked, how many have answered, and as much of
/// who has not, and why, as fits. On a page it is about its agent.
fn asked_line(vm: &ViewModel, ui: &Ui, width: usize, t: &Theme) -> Option<Line<'static>> {
    let (fg, dim) = (st(t.fg), st(t.dim));
    if let Some(n) = &ui.notice {
        return Some(fit(Line::from(Span::styled(format!("  {}", clean(n)), st(t.gold))), width));
    }
    let r = vm.refresh.as_ref()?;
    let mut line = vec![if r.open.is_empty() { Span::styled("  ✓ ", st(t.sage)) } else { Span::styled("  ↻ ", st(t.accent)) }];
    if let Some(whom) = r.whom.as_ref() {
        let said = r.open.first().map_or(if r.ended > 0 { "finished" } else { "answered" }, |o| o.says.as_str());
        // the page's own name stands above
        let name = if vm.looking.is_some() { String::new() } else { format!("{}{}", clean(whom), if r.open.is_empty() { " " } else { "  " }) };
        let room = width.saturating_sub(4 + w(&name));
        line.extend([Span::styled(name, fg), Span::styled(says_in(said, room), dim)]);
        return Some(fit(Line::from(line), width));
    }
    let ended = if r.ended > 0 { format!(", {} finished", r.ended) } else { String::new() };
    let count = if r.open.is_empty() && r.ended == 0 { "all answered".into() } else { format!("{} answered{ended}", r.answered) };
    let said = format!("asked {} agents, {count}", r.asked);
    let room = width.saturating_sub(4 + w(&said));
    line.push(Span::styled(said, fg));
    let all = r.open.len();
    let named = |n: usize, why: bool| -> String {
        let of = |o: &crate::viewmodel::OpenRow| if why && matches!(o.state.as_str(), "busy" | "asleep") { format!("{} ({})", clean(&o.name), clean(&o.says)) } else { clean(&o.name) };
        let more = if n < all { format!(" +{}", all - n) } else { String::new() };
        format!(" · not yet: {}{more}", r.open[..n].iter().map(of).collect::<Vec<_>>().join(", "))
    };
    let rest = match &r.open[..] {
        [] => None,
        // one alone keeps its reason, cut to fit
        [o] if o.state == "busy" => {
            let head = format!(" · not yet: {} (", clean(&o.name));
            Some(format!("{head}{})", says_in(&o.says, room.saturating_sub(w(&head) + 1))))
        }
        _ => std::iter::once(named(all, true)).chain((1..=all).rev().map(|n| named(n, false))).find(|s| w(s) <= room),
    };
    line.extend(rest.map(|r| Span::styled(r, dim)));
    Some(fit(Line::from(line), width))
}

/// The key that lists the keys, while they work here; what the last one did, when there is
/// no artifacts section to say it in.
fn under_header(vm: &ViewModel, ui: &Ui, t: &Theme) -> Line<'static> {
    match &ui.footer {
        Some(f) if vm.artifacts.is_empty() => Line::from(Span::styled(format!("  {}", clean(f)), st(t.gold))),
        _ if ui.focused => Line::from(Span::styled("  ? keys", st(t.dim))),
        _ => Line::default(),
    }
}

/// The width from which the work stands beside the rest by itself.
const TWO_COLUMNS: usize = 130;

/// Names of sections, in rows of one or more columns: the layout's. In a wide pane whose
/// layout sets no columns, the work goes beside the now card and what else there is.
fn rows_of(vm: &ViewModel, width: usize) -> Vec<Vec<String>> {
    let l = &vm.layout;
    let rows: Vec<Vec<String>> = l.rows.iter().map(|r| r.iter().filter(|n| !matches!(n.as_str(), "history" | "since" | "activity")).cloned().collect()).collect();
    let shows = |n: &str| !l.hide.iter().any(|h| h == n);
    let work = (vm.plan.is_some() && shows("plan")) || (!vm.agents.is_empty() && shows("agents"));
    if width < TWO_COLUMNS || !work || l.show.iter().any(|n| n == "now") || rows.iter().any(|r| r.len() > 1) {
        return rows;
    }
    let beside = |n: &&str| matches!(*n, "plan" | "agents");
    let below = |n: &&str| matches!(*n, "notes" | "artifacts");
    let shown: Vec<&str> = rows.iter().flatten().flat_map(|c| c.split('+')).collect();
    let mut left = vec!["now"];
    for n in shown.iter().copied().chain(vm.panels.iter().map(|p| p.id.as_str())).chain(["progress", "watch", "investigation"]) {
        if !beside(&n) && !below(&n) && !left.contains(&n) && shows(n) {
            left.push(n);
        }
    }
    let right: Vec<&str> = ["plan", "agents"].into_iter().filter(|n| shows(n)).collect();
    let mut out = vec![vec![left.join("+"), right.join("+")]];
    out.extend(shown.into_iter().filter(below).map(|n| vec![n.to_string()]));
    out
}

/// Every section there is something for, in order, each at its full height.
fn sections(vm: &ViewModel, scroll: usize, frame: usize, width: usize, cx: &Cx, placements: &mut Vec<Placement>) -> Vec<Block> {
    let t = cx.t;
    let hidden = |n: &str| vm.layout.hide.iter().any(|h| h == n);
    let joined = tree::joined(vm);
    // any named block, at any width
    let block_for = |name: &str, width: usize, out: &mut Vec<Placement>| -> Option<Block> {
        match name {
            "now" => Some(now_card(vm, width, cx)),
            "progress" => progress(vm, width, t),
            "watch" => watch(vm, width, t),
            "plan" => tree::plan(vm, width, joined, t).map(|b| tree_block(b, 180, cx)),
            "investigation" => investigation(vm, width, t),
            "agents" if joined => None,
            "agents" => tree::agents(vm, width, t).map(|b| tree_block(b, 170, cx)),
            "notes" => extras(vm, width, t),
            "artifacts" => artifacts(vm, width, cx, out),
            "activity" | "history" | "since" => None,
            id => vm.panels.iter().find(|p| p.id == id).map(|p| panel(p, width, cx, out)),
        }
    };
    let mut blocks = vec![header(vm, frame, width, t)];
    if let Some(l) = asked_line(vm, cx.ui, width, t) {
        (blocks[0].lines[1], blocks[0].min) = (l, 2);
    }
    blocks.extend(ask(vm, width, t));
    let rows = rows_of(vm, width);
    let placed: Vec<&str> = rows.iter().flatten().flat_map(|c| c.split('+')).collect();
    // a column may stack several blocks: `now+plan`
    let stack_for = |col: &str, width: usize, out: &mut Vec<Placement>| -> Vec<Block> { col.split('+').filter_map(|n| block_for(n, width, out)).collect() };
    if !placed.contains(&"now") {
        blocks.push(now_card(vm, width, cx));
        blocks.push(Block { lines: vec![Line::default()], min: 0, keep: 60, ..Default::default() });
    }
    for row in &rows {
        let mut cols: Vec<Column> = Vec::new();
        // columns under 16 cells are no use: stack them instead
        if row.len() > 1 && width >= row.len() * (16 + GAP) - GAP {
            let mut names: Vec<&String> = row.iter().collect();
            // what has nothing to show leaves its width to the others
            while cols.len() < names.len() {
                let n = names.len();
                let cw = (width - GAP * (n - 1)) / n;
                // the last column takes the rounding remainder
                let of = |k: usize| if k + 1 == n { width - (cw + GAP) * (n - 1) } else { cw };
                let all: Vec<Column> = names.iter().enumerate().map(|(k, name)| Column { width: of(k), blocks: stack_for(name, of(k), placements) }).collect();
                let mut any = all.iter().map(|c| !c.blocks.is_empty());
                names.retain(|_| any.next().unwrap_or(false));
                cols = all.into_iter().filter(|c| !c.blocks.is_empty()).collect();
                if names.len() < n {
                    cols.clear();
                }
            }
        }
        if cols.len() > 1 {
            let of = |f: &dyn Fn(&Block) -> usize| cols.iter().map(|c| c.blocks.iter().map(f).sum::<usize>()).max().unwrap_or(0);
            let (min, rows) = (of(&|b| b.min), of(&|b| b.lines.len()));
            let (mut lines, hits) = side_by_side(&cols, rows, t);
            lines.push(Line::default());
            blocks.push(Block { lines, min, keep: 240, hits, cols, ..Default::default() });
            continue;
        }
        for b in row.iter().flat_map(|name| stack_for(name, width, placements)) {
            blocks.push(Block { keep: b.keep.max(230), ..b });
        }
    }
    for p in &vm.panels {
        if !placed.contains(&p.id.as_str()) && !hidden(&p.id) {
            blocks.push(panel(p, width, cx, placements));
        }
    }
    for name in ["progress", "watch", "plan", "investigation", "agents", "notes", "artifacts"] {
        if !placed.contains(&name) && !hidden(name)
            && let Some(b) = block_for(name, width, placements)
        {
            blocks.push(b);
        }
    }
    if !hidden("since") {
        blocks.push(since(vm, scroll, cx.height, width, t));
    }
    blocks
}

/// The sections in `height` rows, the least important shrunk first, as far as they must be.
fn shrink(blocks: &mut [Block], height: usize, t: &Theme) {
    let total = |bs: &[Block]| bs.iter().filter(|b| !b.fill).map(|b| b.lines.len()).sum::<usize>();
    let fill_min: usize = blocks.iter().filter(|b| b.fill).map(|b| b.min).sum();
    let budget = height.saturating_sub(fill_min);
    let mut lists: Vec<(usize, List)> = Vec::new();
    let mut order: Vec<usize> = (0..blocks.len()).filter(|i| !blocks[*i].fill).collect();
    order.sort_by_key(|i| blocks[*i].keep);
    // first drop the blank spacer lines, then draw lists and trees again in fewer rows, then
    // shrink sections, then drop them
    for &i in &order {
        if total(blocks) <= budget {
            break;
        }
        let b = &mut blocks[i];
        if b.lines.len() > 1 && b.lines.last().is_some_and(|l| line_width(l) == 0) {
            b.lines.pop();
            b.trim_hits();
        }
    }
    for &i in &order {
        if total(blocks) <= budget {
            break;
        }
        let over = total(blocks) - budget;
        let b = &mut blocks[i];
        if let Some(tr) = &b.tree {
            // to a row each at first; rows fold only once the rest has shrunk
            (b.lines, b.hits) = tr.fitted(b.lines.len().saturating_sub(over).max(tr.compact().0.len()));
        }
        if !b.cols.is_empty() {
            let a_row_each = |b: &Block| b.tree.as_ref().map_or(b.lines.len(), |tr| tr.compact().0.len());
            let least = b.cols.iter().map(|c| c.blocks.iter().map(a_row_each).sum()).max().unwrap_or(0);
            (b.lines, b.hits) = side_by_side(&b.cols, b.lines.len().saturating_sub(over).max(least), t);
        }
        if let Some(list) = b.list.take() {
            // to its title; the rows nothing else needs in the end come back to it
            b.lines.truncate(b.min);
            b.trim_hits();
            lists.push((i, list));
        }
    }
    for &i in &order {
        if total(blocks) <= budget {
            break;
        }
        let over = total(blocks) - budget;
        let b = &mut blocks[i];
        let can = b.lines.len().saturating_sub(b.min.max(1));
        let cut = can.min(over);
        if cut > 0 {
            let keep = b.lines.len() - cut;
            if let Some(tr) = &b.tree {
                (b.lines, b.hits) = tr.fitted(keep);
                continue;
            }
            if !b.cols.is_empty() {
                (b.lines, b.hits) = side_by_side(&b.cols, keep, t);
                continue;
            }
            let is_card = b.lines.last().is_some_and(|l| l.spans.first().is_some_and(|s| s.content.starts_with('╰')));
            let tail = if is_card { b.lines.pop() } else { None };
            let of_tail: Vec<BlockHit> = b.hits.iter().filter(|h| h.0 == b.lines.len()).cloned().collect();
            b.lines.truncate(keep.saturating_sub(if is_card { 1 } else { 0 }).max(1));
            b.trim_hits();
            if let Some(tl) = tail {
                b.hits.extend(of_tail.into_iter().map(|h| (b.lines.len(), h.1, h.2)));
                b.lines.push(tl);
            }
        }
    }
    for &i in &order {
        if total(blocks) <= budget {
            break;
        }
        if blocks[i].keep < 200 {
            blocks[i].lines.clear();
            blocks[i].hits.clear();
        }
    }
    for (i, list) in lists {
        let rows = blocks[i].lines.len() + budget.saturating_sub(total(blocks));
        if !blocks[i].lines.is_empty() {
            (blocks[i].lines, blocks[i].hits) = list.fitted(rows, st(t.dim));
        }
    }
}

/// The sections in the pane's rows, those they leave blank given to `spare`, and what is
/// where in them.
fn fitted(mut blocks: Vec<Block>, mut placements: Vec<Placement>, width: usize, cx: &Cx, spare: &mut spare::Spare) -> Frame {
    let (height, t, gfx) = (cx.height, cx.t, cx.gfx);
    shrink(&mut blocks, height, t);
    let foot = height.saturating_sub(blocks.iter().map(|b| b.lines.len()).sum::<usize>() + 1);
    spare.foot = foot;
    let mut left = height;
    for b in blocks.iter_mut() {
        // the rows of it that are on screen
        let seen = left.min(b.lines.len());
        left -= seen;
        if b.cols.is_empty() || b.lines.is_empty() {
            continue;
        }
        let blank = usize::from(b.lines.last().is_some_and(|l| line_width(l) == 0));
        let rows = b.lines.len() - blank;
        let mut drawn: Vec<Rows> = b.cols.iter().map(|c| c.drawn(rows, t)).collect();
        let mut x = 0;
        for (c, (lines, _)) in b.cols.iter().zip(&mut drawn) {
            // a blank row under what the column has
            let at = lines.len() + 1;
            let (more, hits) = spare.fill(c.width, rows.min(seen).saturating_sub(at), &mut placements);
            if !more.is_empty() {
                lines.push(Line::default());
                lines.extend(more);
                b.spare.extend(hits.into_iter().map(|(r, k, h)| (r + at, x + k.start..x + k.end, h)));
            }
            x += c.width + GAP;
        }
        (b.lines, b.hits) = beside(&b.cols, drawn);
        b.lines.resize(rows + blank, Line::default());
    }
    spare.foot = 0;
    let (more, hits) = spare.fill(width, foot, &mut placements);
    if !more.is_empty() {
        let hits = hits.into_iter().map(|(r, c, h)| (r + 1, c, h)).collect();
        blocks.push(Block { lines: [vec![Line::default()], more].concat(), spare: hits, ..Default::default() });
    }
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut hits: Vec<Hit> = Vec::new();
    for b in blocks {
        let at = out.len();
        let own = b.hits.into_iter().map(|h| (h, false)).chain(b.spare.into_iter().map(|h| (h, true)));
        hits.extend(own.filter(|(h, _)| at + h.0 < height && h.1.start < width.min(h.1.end)).map(|((r, c, target), again)| Hit {
            row: (at + r) as u16,
            cols: c.start as u16..c.end.min(width) as u16,
            target,
            again,
        }));
        if b.fill {
            let room = height.saturating_sub(out.len());
            out.extend(b.lines.into_iter().take(room));
        } else {
            out.extend(b.lines);
        }
    }
    out.truncate(height);
    while out.len() < height {
        out.push(Line::default());
    }
    let out: Vec<Line<'static>> = out.into_iter().map(|l| fit(l, width)).collect();
    let (lines, placements) = whole_pictures(out, placements, "▣ taller pane needed", t, gfx);
    Frame { lines, placements, hits, page: None, popup: None }
}

/// Only the pictures still whole on screen; a cut one would be torn, so its rows give way to
/// `instead`, on one line.
fn whole_pictures(out: Vec<Line<'static>>, mut placements: Vec<Placement>, instead: &str, t: &Theme, gfx: &dyn Graphics) -> (Vec<Line<'static>>, Vec<Placement>) {
    let id_of = |s: &Span| gfx.placement_of(s);
    let mut rows_seen: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for l in &out {
        for id in l.spans.iter().filter_map(id_of).collect::<std::collections::HashSet<_>>() {
            *rows_seen.entry(id).or_default() += 1;
        }
    }
    // (A row laid out again, for a column with nothing in it, says its pictures again.)
    let mut once = std::collections::HashSet::new();
    placements.retain(|p| once.insert(p.id));
    let torn: Vec<u32> = placements.iter().filter(|p| rows_seen.get(&p.id).copied().unwrap_or(0) != p.rows).map(|p| p.id).collect();
    placements.retain(|p| rows_seen.contains_key(&p.id) && !torn.contains(&p.id));
    let mut said: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let out = out
        .into_iter()
        .map(|l| {
            if !l.spans.iter().filter_map(id_of).any(|id| torn.contains(&id)) {
                return l;
            }
            let spans = l
                .spans
                .into_iter()
                .map(|s| match id_of(&s).filter(|id| torn.contains(id)) {
                    Some(id) => {
                        let n = w(&s.content);
                        if said.insert(id) {
                            let msg: String = instead.chars().take(n).collect();
                            let pad = n.saturating_sub(w(&msg));
                            Span::styled(format!("{msg}{}", " ".repeat(pad)), st(t.dim))
                        } else {
                            Span::raw(" ".repeat(n))
                        }
                    }
                    None => s,
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect();
    (out, placements)
}

/// Draw the keyboard's cursor: the first row of its target reversed.
pub fn mark_cursor(buf: &mut Buffer, hits: &[Hit], cursor: Option<HitTarget>) {
    let Some(h) = cursor.and_then(|c| hits.iter().find(|h| h.target == c && !h.again)) else { return };
    let area = buf.area;
    let r = Rect::new(h.cols.start, h.row, h.cols.end.saturating_sub(h.cols.start), 1).intersection(area);
    buf.set_style(r, Style::default().add_modifier(Modifier::REVERSED));
}

pub fn draw(buf: &mut Buffer, area: Rect, vm: &ViewModel, scroll: usize, frame: usize, t: &Theme) {
    for (i, line) in view_lines(vm, scroll, frame, area.width as usize, area.height as usize, t).iter().enumerate() {
        buf.set_line(area.x, area.y + i as u16, line, area.width);
    }
}

pub fn plain(vm: &ViewModel, width: usize, height: usize) -> String {
    let lines = view_lines(vm, 0, 0, width, height, &Theme::default());
    let mut out: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect();
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format;
    use crate::model::{MAIN, Session};
    use crate::render::ViewState;
    use crate::store::Event;
    use serde_json::{Value, json};

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn stv(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(format::parse(text)).unwrap())
    }
    fn busy() -> ViewModel {
        let mut evs = vec![
            ev(0.0, MAIN, "prompt", json!({})),
            stv(1.0, MAIN, "goal: Download every course video\ndoing: Downloading the rest, 8 at a time\nwhy: the site throttles each connection\nnext: verify sizes\nphase: map > [download] > verify\nprogress: 12/29 videos\nplan: [x] Map; [>] Download; [ ] Verify\nask: Re-download 2? | guess: yes | default: yes in 2m\nquestion: Why so slow?\nhypothesis: per-connection cap\nevidence:\n- [x] 4 at once kept full speed\ncalls:\n- 8 parallel\nnote: mapped 5 courses"),
            ev(2.0, "a1", "agent_start", json!({"label": "verifier"})),
            ev(3.0, MAIN, "command_start", json!({"id": "t", "summary": "Download remaining 17"})),
        ];
        for i in 0..30 {
            evs.push(ev(4.0 + i as f64, MAIN, "command", json!({"summary": format!("cmd {i}"), "ok": i % 7 != 0})));
        }
        let s = Session::from_events("s", &evs);
        crate::viewmodel::build(&s, &ViewState { now: 40.0, title: "videos".into(), ..Default::default() })
    }
    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect()
    }

    /// Only the visible part of "since you looked" is drawn; scrolling walks into the
    /// older rows and the earlier conversation in order, one row per step.
    #[test]
    fn since_scrolls_through_both_conversations() {
        let notes = |n: usize, word: &str| -> Vec<Event> { (0..n).map(|i| stv(10.0 + 200.0 * i as f64, MAIN, &format!("note: {word} {i:02}"))).collect() };
        let s = Session::from_events("s", &notes(40, "now"));
        let prev = std::sync::Arc::new(Session::from_events("p", &notes(15, "then")));
        // newest first: now 39 … now 00, the divider, then 14 … 00
        let mut want: Vec<String> = (0..40).rev().map(|i| format!("now {i:02}")).collect();
        want.push("earlier conversation".into());
        want.extend((0..15).rev().map(|i| format!("then {i:02}")));
        // at rest the newest; a first step opens the list there, each more goes one row on
        for scroll in [0, 1, 8, 39, 40, 41, 42, 51, 56, 70] {
            let v = ViewState { now: 9000.0, scroll, previous: Some(prev.clone()), ..Default::default() };
            let first = want[scroll.saturating_sub(1).min(want.len() - 1)].clone();
            let vm = crate::viewmodel::build(&s, &v);
            let out = text(&view_lines(&vm, scroll, 0, 70, 30, &Theme::default()));
            let h = out.iter().position(|l| l.starts_with("▌ SINCE YOU LOOKED")).expect("since");
            assert!(out[h + 1].contains(&first), "scroll {scroll}: {:?}", &out[h..]);
            assert!(out.iter().filter(|l| l.contains("earlier conversation")).count() <= 1);
        }
    }

    #[test]
    fn header_shows_pulse_not_activity() {
        let out = text(&view_lines(&busy(), 0, 0, 100, 60, &Theme::default()));
        assert!(out[0].contains("1 helper · last step 7s"), "{:?}", out[0]);
        assert!(!out.iter().any(|l| l.contains("ACTIVITY") || l.contains("tool calls")), "{out:#?}");
        let narrow = text(&view_lines(&busy(), 0, 0, 60, 40, &Theme::default()));
        assert!(narrow[0].contains("1 helper · 7s"), "{:?}", narrow[0]);
        // nothing ran for a while: quiet
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), stv(1.0, MAIN, "doing: x"), ev(2.0, MAIN, "command", json!({"summary": "a", "ok": true}))]);
        let vm = crate::viewmodel::build(&s, &ViewState { now: 400.0, ..Default::default() });
        assert!(text(&view_lines(&vm, 0, 0, 100, 20, &Theme::default()))[0].contains("quiet 6m"));
    }

    fn redesign() -> Session {
        Session::from_events(
            "s",
            &[
                ev(0.0, MAIN, "prompt", json!({})),
                stv(1.0, MAIN, "goal: Cut the size; hunt bugs\ndoing: Fixing the library bugs\nnext: one ranked list\nplan:\n- [x] Desktop size cuts\n- [>] Bug hunt: tests + builds\n- [>] Bug hunt: sheet viewer\n- [ ] Ranked list for you\nartifact: /w/RANKED.md — ranked size cuts\nartifact pick: a=/nope/a.png b=/nope/b.png c=/nope/c.png \"pick a header\"\nnote: desktop cuts merged"),
                ev(2.0, "h1", "agent_start", json!({"label": "Bug hunt: test infra and builds"})),
                ev(3.0, "h2", "agent_start", json!({"label": "Bug hunt: sheet viewer changes"})),
                stv(4.0, "h2", "doing: 3 bugs reproduced\nplan: [x] a; [ ] b; [ ] c; [ ] d; [ ] e"),
                ev(5.0, "h1", "agent_result", json!({"text": "10 bugs: 5 missed gates, 2 silent drifts"})),
                ev(60.0, "h1", "agent_stop", json!({})),
                ev(100.0, "h2", "command", json!({"summary": "firefox repro", "ok": true})),
                ev(110.0, MAIN, "artifact", json!({"kind": "merge", "name": "Merge branch 'size-phone'", "target": "45d97ae"})),
            ],
        )
    }

    #[test]
    fn unconfirmed_item_drawn_with_half_circle() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let out = text(&view_lines(&vm, 0, 0, 100, 60, &Theme::default()));
        let i = out.iter().position(|l| l.contains("◐ Bug hunt: tests + builds")).unwrap_or_else(|| panic!("{out:#?}"));
        assert!(out[i].contains("finished 1m ago, not yet confirmed"), "{}", out[i]);
        // its helper under it, with the result; the other item's with its progress
        assert!(out[i + 1].contains("╰─ ✓ Bug hunt: test infra") && out[i + 2].contains("10 bugs: 5 missed gates"), "{out:#?}");
        let r = out.iter().position(|l| l.contains("▶ Bug hunt: sheet viewer")).unwrap();
        assert!(out[r + 1].contains("╰─ ● Bug hunt: sheet viewer changes") && out[r + 1].contains("1/5"), "{out:#?}");
        let n = text(&view_lines(&vm, 0, 0, 60, 60, &Theme::default()));
        assert!(n.iter().any(|l| l.contains("◐ Bug hunt") && l.contains("finished 1m")), "{n:#?}");
    }

    #[test]
    fn artifact_group_draws_under_its_name() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let out = text(&view_lines(&vm, 0, 0, 100, 60, &Theme::default()));
        let h = out.iter().position(|l| l.starts_with("▌ ARTIFACTS")).unwrap_or_else(|| panic!("{out:#?}"));
        assert!(out[h].contains("3 · 3 new"), "{}", out[h]);
        let g = out.iter().position(|l| l.contains("pick a header")).expect("the set's title");
        assert!(g > h && out[g + 1..g + 4].iter().all(|l| l.contains("/nope/")), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("merge") && l.contains("45d97ae")), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("doc") && l.contains("RANKED.md") && l.contains("ranked size cuts")), "{out:#?}");
    }

    #[test]
    fn a_live_count_names_the_newest_files_on_its_own_line() {
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), stv(1.0, MAIN, "doing: x\nprogress: 0/563 clips | count: clips/*.mp4")]);
        let drawn = |count: Option<f64>, newest: &[&str], w: usize| {
            let v = ViewState { now: 9.0, count, newest: newest.iter().map(|n| n.to_string()).collect(), ..Default::default() };
            text(&view_lines(&crate::viewmodel::build(&s, &v), 0, 0, w, 30, &Theme::default()))
        };
        let named = drawn(Some(489.0), &["snapu", "webster", "raiz"], 88);
        assert!(named.iter().any(|l| l.trim_end() == "  489/563 clips (live)  last: snapu, webster, raiz"), "{named:#?}");
        // no row more than without them, and in a narrow column cut like any line
        let plain = drawn(Some(489.0), &[], 88);
        let blank = |v: &[String]| v.iter().filter(|l| l.trim().is_empty()).count();
        assert_eq!(blank(&named), blank(&plain), "{named:#?}");
        assert!(plain.iter().any(|l| l.trim_end() == "  489/563 clips (live)"), "{plain:#?}");
        assert!(drawn(Some(489.0), &["snapu", "webster"], 36).iter().any(|l| l.starts_with("  489/563 clips (live)  last: snapu") && l.trim_end().ends_with('…')));
        // all made: nothing is being worked on
        let done = drawn(Some(563.0), &["snapu"], 88);
        assert!(!done.iter().any(|l| l.contains("snapu")), "{done:#?}");
    }

    /// A narrow pane keeps the count, then how long, then how fast, each whole or not at all.
    #[test]
    fn the_bar_says_how_long_and_how_fast_as_far_as_there_is_room() {
        let line = |post: &str, w: usize| {
            let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), stv(1.0, MAIN, &format!("doing: x\nprogress: {post}"))]);
            let out = text(&view_lines(&crate::viewmodel::build(&s, &ViewState { now: 61.0, ..Default::default() }), 0, 0, w, 30, &Theme::default()));
            let at = out.iter().position(|l| l.starts_with("▌ PROGRESS")).unwrap_or_else(|| panic!("{out:#?}"));
            assert!(out[at + 1].contains("55%") || !post.starts_with("309"), "{out:#?}");
            out[at + 2].trim_end().to_string()
        };
        let posted = "309/561 fully cleaned | rate: 10 cleaned/min | eta: 25m";
        let whole = "  309/561 fully cleaned  eta ~24m  10 cleaned/min  as of 1m ago";
        assert_eq!((line(posted, 88).as_str(), line(posted, 60).as_str()), (whole, "  309/561 fully cleaned  eta ~24m  10 cleaned/min"));
        assert_eq!((line(posted, 40).as_str(), line(posted, 28).as_str()), ("  309/561 fully cleaned  eta ~24m", "  309/561 fully cleaned"));
        for w in 24..100 {
            let l = line(posted, w);
            assert!(whole.strip_prefix(l.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with("  ")), "{w}: {l:?}");
        }
        assert_eq!(line("0/29 videos | eta: unknown", 88), "  0/29 videos  time left not known yet  as of 1m ago");
    }

    #[test]
    fn since_section_empties_after_seen() {
        let s = redesign();
        let out = text(&view_lines(&crate::viewmodel::build(&s, &ViewState { now: 120.0, ..Default::default() }), 1, 0, 100, 60, &Theme::default()));
        let h = out.iter().position(|l| l.starts_with("▌ SINCE YOU LOOKED")).unwrap();
        assert!(out[h + 1..].iter().any(|l| l.contains("Merge branch 'size-phone' (45d97ae)")), "{out:#?}");
        assert!(out[h + 1..].iter().any(|l| l.contains("Bug hunt: test infra and builds: 10 bugs")), "{out:#?}");
        let mut vm = crate::viewmodel::build(&s, &ViewState { now: 120.0, seen_at: Some(115.0), ..Default::default() });
        vm.layout.hide.push("spare".into());
        let out = text(&view_lines(&vm, 0, 0, 100, 60, &Theme::default()));
        let h = out.iter().position(|l| l.starts_with("▌ SINCE YOU LOOKED")).unwrap();
        assert!(out[h].contains("nothing new · 4 earlier"), "{}", out[h]);
        assert!(out[h + 1..].iter().all(|l| l.trim().is_empty()), "{out:#?}");
    }

    /// Notes 200 s apart: `seen` of them from before the user last looked, `new` since.
    fn looked_after(seen: usize, new: usize) -> ViewModel {
        let at = |i: usize| 200.0 * i as f64;
        let evs: Vec<Event> = (0..seen + new).map(|i| stv(at(i + 1), MAIN, &format!("note: entry {i:02}"))).collect();
        crate::viewmodel::build(&Session::from_events("s", &evs), &ViewState { now: at(seen + new + 1), seen_at: Some(at(seen) + 1.0), ..Default::default() })
    }
    /// "Since you looked" as drawn: its title, then its rows.
    fn since_drawn(lines: &[Line]) -> Vec<String> {
        let t = text(lines);
        let h = t.iter().position(|l| l.starts_with("▌ SINCE YOU LOOKED")).unwrap_or_else(|| panic!("{t:#?}"));
        let end = t[h + 1..].iter().position(|l| l.starts_with('▌')).map_or(t.len(), |n| h + 1 + n);
        t[h..end].iter().filter(|l| !l.trim().is_empty()).cloned().collect()
    }

    #[test]
    fn since_at_rest_is_two_rows_at_most() {
        for (w, h) in [(88, 49), (73, 40), (60, 24)] {
            let rest = |seen, new| since_drawn(&view_lines(&looked_after(seen, new), 0, 0, w, h, &Theme::default()));
            let s = rest(5, 1);
            assert_eq!(s.len(), 2, "the title and the new entry: {s:#?}");
            assert!(s[0].contains("1 new · 5 earlier  j/k") && s[1].contains("entry 05"), "{s:#?}");
            let s = rest(6, 0);
            assert_eq!(s.len(), 1, "the title alone: {s:#?}");
            assert!(s[0].contains("nothing new · 6 earlier  j/k"), "{s:#?}");
            // several: the last one, and how many
            let s = rest(0, 3);
            assert_eq!(s.len(), 2, "{s:#?}");
            assert!(s[0].contains("LOOKED  3 new  j/k") && s[1].contains("entry 02"), "{s:#?}");
            // nothing more to see: nothing to scroll
            assert!(rest(0, 1)[0].ends_with("LOOKED  1 new"));
        }
    }

    #[test]
    fn the_rest_opens_with_a_scroll_and_not_by_focus() {
        let vm = looked_after(5, 2);
        let drawn = |ui: &Ui, scroll: usize| since_drawn(&frame(&vm, ui, scroll, 0, 88, 49, &Theme::default(), &TextOnly).lines);
        let in_the_pane = Ui { focused: true, ..Default::default() };
        assert_eq!(drawn(&in_the_pane, 0), drawn(&Ui::default(), 0));
        for ui in [&in_the_pane, &Ui::default()] {
            let s = drawn(ui, 1);
            assert_eq!(s.len(), 9, "{s:#?}");
            assert!(s[1].contains("entry 06") && s[2].contains("entry 05") && s[3].contains("┄ earlier ┄") && s[8].contains("entry 00"), "{s:#?}");
            assert!(drawn(ui, 2)[1].contains("entry 05"));
        }
    }

    /// With room for one, a failure not yet fixed is the one, whatever came after it.
    #[test]
    fn a_failure_is_not_hidden_behind_newer_news() {
        let s = Session::from_events(
            "s",
            &[stv(1.0, MAIN, "note: before"), ev(200.0, MAIN, "command", json!({"id": "a", "summary": "Build the app", "ok": false, "error": "no key"})), stv(400.0, MAIN, "note: after")],
        );
        let vm = crate::viewmodel::build(&s, &ViewState { now: 600.0, ..Default::default() });
        let drawn = |scroll| since_drawn(&view_lines(&vm, scroll, 0, 88, 40, &Theme::default()));
        assert!(drawn(0).len() == 2 && drawn(0)[1].contains("✗ failed: Build the app (no key)"), "{:#?}", drawn(0));
        assert!(drawn(1)[1].contains("after") && drawn(1)[2].contains("✗") && drawn(1)[3].contains("before"), "{:#?}", drawn(1));
    }

    /// Reading back through a long history is no use through a slit.
    #[test]
    fn scrolled_it_takes_half_the_pane_from_the_others() {
        let s = Session::from_events("s", &[at_work_events(), (0..40).map(|i| stv(-9000.0 + 200.0 * i as f64, MAIN, &format!("note: entry {i:02}"))).collect()].concat());
        let vm = crate::viewmodel::build(&s, &ViewState { now: 600.0, seen_at: Some(590.0), ..Default::default() });
        for h in [30, 40, 49] {
            let rows = |scroll| since_drawn(&view_lines(&vm, scroll, 0, 88, h, &Theme::default())).len();
            assert_eq!(rows(0), 1, "height {h}");
            assert!(rows(1) >= h / 2 && rows(3) >= h / 2, "height {h}: {}", rows(3));
        }
    }

    /// The user's own session: greenlights posted as being written, 19 steps ago, while the
    /// app was built and put on the phone. Two artifacts, one helper.
    fn at_work_events() -> Vec<Event> {
        let step = |ts: f64, who: &str, id: &str, what: &str, took: f64| [ev(ts - took, who, "command_start", json!({"id": id, "summary": what})), ev(ts, who, "command", json!({"id": id, "tool": "Bash", "summary": what, "ok": true}))];
        let mut evs = vec![
            ev(0.0, MAIN, "prompt", json!({})),
            stv(1.0, MAIN, "goal: Offline app of 568 tricks\nplan:\n- [x] Map the site\n- [>] Greenlights for 568 tricks\n- [ ] Test on the emulator\nartifact: /p/a.md — notes\nartifact: /p/b.md — more"),
            stv(200.0, MAIN, "doing: Writing greenlights for the 251 backward tricks\nnext: every clip on the emulator\nprogress: 317/568 tricks"),
            ev(210.0, "h1", "agent_start", json!({"label": "Status pane feedback"})),
            stv(220.0, "h1", "doing: Making room for current progress: \"since you looked\" down to two lines, and what it frees goes to what is going on\nplan: [x] a; [>] b"),
        ];
        for (i, (what, took)) in [("Write the greenlights", 0.2), ("Pair with the phone using the code", 3.0), ("Ask the network where its port is", 15.0), ("Build the signed app", 30.0), ("Look for the port while keeping its Wi-Fi awake", 28.0), ("Install the app on the emulator", 12.0)].iter().enumerate() {
            evs.extend(step(300.0 + 40.0 * i as f64, MAIN, &format!("m{i}"), what, *took));
        }
        evs.extend(step(560.0, "h1", "k0", "Read what earlier rounds found", 6.0));
        evs.push(ev(588.0, "h1", "command_start", json!({"id": "k1", "summary": "Read the user's pane"})));
        evs.push(ev(590.0, MAIN, "command_start", json!({"id": "m9", "summary": "Send the app to the phone and install it"})));
        evs
    }
    fn at_work() -> ViewModel {
        crate::viewmodel::build(&Session::from_events("s", &at_work_events()), &ViewState { now: 600.0, seen_at: Some(590.0), title: "tricking".into(), ..Default::default() })
    }

    #[test]
    fn free_rows_go_to_what_is_going_on() {
        let out: Vec<String> = text(&view_lines(&at_work(), 0, 0, 88, 49, &Theme::default())).iter().map(|l| l.trim_end().to_string()).collect();
        let at = |p: &str| out.iter().position(|l| l.contains(p)).unwrap_or_else(|| panic!("no {p:?}: {out:#?}"));
        // the now card: for how long, in how many steps, and the last five of them
        assert!(out[at("╭─ now ─")].ends_with("─ for 6m · 6 steps ─╮"), "{out:#?}");
        let d = at("▶ Writing greenlights for the 251");
        let rows: Vec<&str> = out[d + 1..d + 6].iter().map(|l| l.trim_matches(['│', ' '])).collect();
        assert!(rows[0].starts_with("⧗ Send the app to the phone and install it") && rows[0].ends_with(" 10s"), "{rows:#?}");
        assert!(rows[1].starts_with("✓ Install the app on the emulator") && rows[1].ends_with(" 12s"), "{rows:#?}");
        assert!(rows[4].starts_with("✓ Ask the network where its port is") && rows[4].ends_with(" 15s"), "{rows:#?}");
        assert!(out[d + 6].contains("next → every clip on the emulator"), "{out:#?}");
        // the item in progress: how long it has been going
        assert!(out[at("▶ Greenlights for 568 tricks")].ends_with("   9m"), "{out:#?}");
        // the helper: its sentence whole, then what it runs and what it ran
        let h = at("● Status pane feedback");
        let rows: Vec<&str> = out[h + 1..h + 5].iter().map(|l| l.trim()).collect();
        assert!(rows[0].starts_with("Making room for current progress") && rows[1].ends_with("goes to what is going on"), "{rows:#?}");
        assert!(rows[2].starts_with("⧗ Read the user's pane") && rows[2].ends_with(" 12s"), "{rows:#?}");
        assert!(rows[3].starts_with("✓ Read what earlier rounds found") && rows[3].ends_with(" 6s"), "{rows:#?}");
    }

    /// `r` pressed at 600 with two helpers at work, one of them and the main agent in a command.
    fn asked(more: &[Event], page: Option<&str>, now: f64) -> ViewModel {
        let mut evs = at_work_events();
        evs.insert(3, ev(212.0, "h2", "agent_start", json!({"label": "Player"})));
        evs.push(ev(600.0, MAIN, "refresh", json!({"asked": [MAIN, "h1", "h2"], "open": [], "fresh": 0})));
        evs.extend(more.to_vec());
        crate::viewmodel::build(&Session::from_events("s", &evs), &ViewState { now, seen_at: Some(590.0), agent: page.map(str::to_string), ..Default::default() })
    }

    #[test]
    fn r_shows_who_has_yet_to_answer() {
        let drawn = |vm: &ViewModel, w: usize, h: usize| -> Vec<String> { text(&view_lines(vm, 0, 0, w, h, &Theme::default())).iter().map(|l| l.trim_end().to_string()).collect() };
        let row = |out: &[String], what: &str| out.iter().find(|l| l.contains(what)).cloned().unwrap_or_else(|| panic!("no {what:?}: {out:#?}"));
        let vm = asked(&[], None, 628.0);
        for (w, h) in [(60, 9), (60, 14), (88, 16), (88, 30), (88, 49), (150, 40), (211, 48)] {
            let out = drawn(&vm, w, h);
            assert!(out[1].starts_with("  ↻ asked 3 agents, 0 answered"), "{w}x{h}: {out:#?}");
        }
        let out = drawn(&vm, 88, 49);
        assert_eq!(out[1], "  ↻ asked 3 agents, 0 answered · not yet: main session, Status pane feedback, Player");
        assert!(row(&out, "↻ Status pane feedback").contains("busy: Read the user's pane, 40s"), "{out:#?}");
        assert!(row(&out, "↻ Player").contains("asked, gets it at its next step"), "{out:#?}");
        assert!(row(&out, "╭─ now").ends_with(" busy: Send the app to the phone and install it, 38s ─╮"), "{out:#?}");
        // a row each: the same there
        let out = drawn(&vm, 88, 20);
        assert!(row(&out, "↻ Status pane feedback").contains("busy: Read the user's pane, 40s"), "{out:#?}");
        // with room for it the line says what keeps them
        let out = drawn(&vm, 211, 48);
        assert_eq!(out[1], "  ↻ asked 3 agents, 0 answered · not yet: main session (busy: Send the app to the phone and install it, 38s), Status pane feedback (busy: Read the user's pane, 40s), Player");

        // the answers come in
        let mut more = vec![stv(630.0, "h2", "doing: x")];
        let out = drawn(&asked(&more, None, 631.0), 88, 49);
        assert_eq!(out[1], "  ↻ asked 3 agents, 1 answered · not yet: main session, Status pane feedback");
        assert!(row(&out, "● Player").contains("Player") && !row(&out, "Player").contains("asked"), "{out:#?}");
        more.push(ev(632.0, "h1", "agent_stop", json!({})));
        assert_eq!(drawn(&asked(&more, None, 633.0), 88, 49)[1], "  ↻ asked 3 agents, 1 answered, 1 finished · not yet: main session (busy: Send th…, 43s)", "the time is kept");
        more.push(stv(640.0, MAIN, "doing: y"));
        assert_eq!(drawn(&asked(&more, None, 641.0), 88, 49)[1], "  ✓ asked 3 agents, 2 answered, 1 finished");
        let all = [stv(640.0, MAIN, "doing: y"), stv(640.0, "h1", "doing: y"), stv(641.0, "h2", "doing: y")];
        assert_eq!(drawn(&asked(&all, None, 642.0), 88, 49)[1], "  ✓ asked 3 agents, all answered");
        // and the line is blank again
        assert_eq!(drawn(&asked(&all, None, 700.0), 88, 49)[1], "");
    }

    #[test]
    fn r_on_a_page_is_about_its_agent() {
        let line = |more: &[Event], page: &str, now: f64| text(&view_lines(&asked(more, Some(page), now), 0, 0, 88, 40, &Theme::default()))[2].trim_end().to_string();
        assert_eq!(line(&[], "h1", 628.0), "  ↻ busy: Read the user's pane, 40s");
        assert_eq!(line(&[], "h2", 628.0), "  ↻ asked, gets it at its next step");
        assert_eq!(line(&[stv(630.0, "h2", "doing: x")], "h2", 633.0), "  ✓ answered");
        // asked from its page, and seen from the pane
        let mut evs = at_work_events();
        evs.push(ev(600.0, MAIN, "refresh", json!({"asked": ["h1"], "open": [], "fresh": 0})));
        let line = |evs: &[Event], now: f64| text(&view_lines(&crate::viewmodel::build(&Session::from_events("s", evs), &ViewState { now, ..Default::default() }), 0, 0, 88, 40, &Theme::default()))[1].trim_end().to_string();
        assert_eq!(line(&evs, 628.0), "  ↻ Status pane feedback  busy: Read the user's pane, 40s");
        evs.push(stv(630.0, "h1", "doing: x"));
        assert_eq!(line(&evs, 631.0), "  ✓ Status pane feedback answered");
    }

    /// More agents than names fit.
    #[test]
    fn r_names_as_many_as_fit() {
        let mut evs = vec![ev(0.0, MAIN, "prompt", json!({})), stv(1.0, MAIN, "doing: x")];
        let ids: Vec<String> = (0..12).map(|i| format!("h{i}")).collect();
        evs.extend(ids.iter().enumerate().map(|(i, id)| ev(2.0, id, "agent_start", json!({"label": format!("Greenlights check {i}")}))));
        evs.push(ev(600.0, MAIN, "refresh", json!({"asked": ([vec![MAIN.to_string()], ids].concat()), "open": [], "fresh": 0})));
        let vm = crate::viewmodel::build(&Session::from_events("s", &evs), &ViewState { now: 610.0, ..Default::default() });
        let line = |w: usize| text(&view_lines(&vm, 0, 0, w, 49, &Theme::default()))[1].trim_end().to_string();
        assert_eq!(line(100), "  ↻ asked 13 agents, 0 answered · not yet: main session, Greenlights check 0 +11");
        assert_eq!(line(60), "  ↻ asked 13 agents, 0 answered · not yet: main session +12");
        assert_eq!(line(50), "  ↻ asked 13 agents, 0 answered");
    }

    /// Twelve artifacts, a plan whose item in progress is as long as the pane is wide.
    fn many_artifacts() -> ViewModel {
        let names: String = (0..10).map(|i| format!("artifact: /p/file-{i}.md — file {i}\n")).collect();
        let mut evs = at_work_events();
        evs.push(stv(202.0, MAIN, "plan:\n- [x] Map the site\n- [>] Greenlights for all of the 568 tricks, in five passes\n- [ ] Test"));
        evs.push(stv(203.0, MAIN, &names));
        crate::viewmodel::build(&Session::from_events("s", &evs), &ViewState { now: 600.0, seen_at: Some(590.0), ..Default::default() })
    }
    fn artifact_rows(lines: &[String]) -> Vec<String> {
        lines.iter().skip_while(|l| !l.starts_with("▌ ARTIFACTS")).skip(1).take_while(|l| !l.trim().is_empty() && !l.starts_with('▌')).cloned().collect()
    }

    #[test]
    fn times_cost_no_row_either() {
        let vm = many_artifacts();
        let mut bare = vm.clone();
        bare.plan.iter_mut().flat_map(|p| &mut p.items).for_each(|i| i.since_s = None);
        for h in 14..60 {
            let n = |vm: &ViewModel| artifact_rows(&text(&view_lines(vm, 0, 0, 60, h, &Theme::default()))).len();
            assert_eq!(n(&vm), n(&bare), "height {h}");
        }
        let tall = text(&view_lines(&vm, 0, 0, 60, 60, &Theme::default()));
        assert!(tall.iter().any(|l| l.contains("▶ Greenlights for all") && l.trim_end().ends_with(" 6m")), "{tall:#?}");
    }

    /// One row short, it drops one artifact, not all of them; none is hidden beside free rows.
    #[test]
    fn artifacts_shrink_a_row_at_a_time() {
        let vm = many_artifacts();
        let mut counts = Vec::new();
        for h in 14..60 {
            let f = frame(&vm, &Ui { all: true, ..Default::default() }, 0, 0, 60, h, &Theme::default(), &TextOnly);
            let (out, rows) = (text(&f.lines), artifact_rows(&text(&f.lines)));
            let shown = rows.iter().filter(|l| l.contains(".md")).count();
            let more = rows.iter().find_map(|l| l.trim().strip_prefix("… ")?.split(' ').next()?.parse::<usize>().ok());
            assert!(shown == 0 || shown + more.unwrap_or(0) == 12, "height {h}: {rows:#?}");
            assert_eq!(artifact_hits(&f).len(), shown, "height {h}: each one drawn can be clicked");
            // one free row is too few for an entry and for how many more there are
            let blank = out.iter().rev().take_while(|l| l.trim().is_empty()).count();
            assert!(shown == 12 || blank <= 1, "height {h}: {blank} blank rows, {shown} shown\n{out:#?}");
            counts.push(shown);
        }
        let whole = counts.iter().position(|n| *n == 12).unwrap();
        assert_eq!(counts[whole - 4..whole], [7, 8, 9, 10], "{counts:?}");
    }

    #[test]
    fn a_decision_comes_before_routine_news() {
        let evs = [
            stv(1.0, MAIN, "doing: x\nplan:\n- [>] a\n- [ ] b\n- [ ] c"),
            stv(50.0, MAIN, "calls: Kept the old file format"),
            stv(60.0, MAIN, "done: a"),
            stv(70.0, MAIN, "done: b"),
        ];
        let at_rest = |evs: &[Event], seen: f64| {
            let vm = crate::viewmodel::build(&Session::from_events("s", evs), &ViewState { now: 100.0, seen_at: Some(seen), ..Default::default() });
            let out = text(&view_lines(&vm, 0, 0, 80, 40, &Theme::default()));
            let i = out.iter().position(|l| l.contains("SINCE YOU LOOKED")).unwrap();
            out[i + 1].clone()
        };
        assert!(at_rest(&evs, 10.0).contains("◆ Kept the old file format"), "{}", at_rest(&evs, 10.0));
        assert!(at_rest(&evs, 55.0).contains("✓ b"), "seen: {}", at_rest(&evs, 55.0));
        let failed = [&evs[..], &[ev(80.0, MAIN, "command", json!({"summary": "Run the tests", "ok": false}))]].concat();
        assert!(at_rest(&failed, 10.0).contains("✗"), "{}", at_rest(&failed, 10.0));
    }

    /// 96 artifacts, one of them new: a few rows, and one line for the rest, which opens them.
    #[test]
    fn at_rest_a_few_artifacts_are_shown() {
        let docs: String = (0..95).map(|i| format!("artifact: /p/file-{i}.md\n")).collect();
        let evs = [stv(1.0, MAIN, &format!("doing: x\n{docs}")), stv(9000.0, MAIN, "artifact: /p/fresh.md")];
        let vm = crate::viewmodel::build(&Session::from_events("s", &evs), &ViewState { now: 9100.0, seen_at: Some(8000.0), ..Default::default() });
        let drawn = |ui: &Ui, h: usize| {
            let f = frame(&vm, ui, 0, 0, 80, h, &Theme::default(), &TextOnly);
            (artifact_rows(&text(&f.lines)), f)
        };
        let (rows, f) = drawn(&Ui::default(), 45);
        assert!(rows.len() == 2 && rows[0].contains("fresh.md") && rows[1].trim() == "… 95 earlier", "{rows:#?}");
        let line = f.hits.iter().find(|h| h.target == HitTarget::Earlier).unwrap();
        assert!(text(&f.lines)[line.row as usize].contains("95 earlier"));
        // opened: as many as fit, and where the others are
        let (rows, f) = drawn(&Ui { all: true, ..Default::default() }, 45);
        assert!(rows.len() > 25 && rows.last().unwrap().contains("more, on the main session's page"), "{rows:#?}");
        assert!(text(&f.lines).iter().any(|l| l.starts_with("▌ ARTIFACTS") && l.contains("fewer ▴")));
        // a set the user opened stays in sight, and nothing current is still one line
        let old = Session::from_events("s", &evs[..1]);
        let vm = crate::viewmodel::build(&old, &ViewState { now: 9100.0, seen_at: Some(8000.0), ..Default::default() });
        let out = text(&frame(&vm, &Ui::default(), 0, 0, 80, 45, &Theme::default(), &TextOnly).lines);
        assert_eq!(artifact_rows(&out).iter().map(|l| l.trim()).collect::<Vec<_>>(), ["… 95 earlier"], "{out:#?}");
    }

    /// What helpers made to check something is one line, there however much was made for the
    /// user, and opens to the newest of it.
    #[test]
    fn the_helpers_checks_are_one_line() {
        let mut evs = at_work_events();
        evs.push(ev(201.0, "h2", "agent_start", json!({"label": "Tests"})));
        for k in 0..12 {
            let who = if k % 3 == 0 { "h1" } else { "h2" };
            evs.push(ev(210.0 + k as f64, who, "artifact", json!({"kind": "picture", "target": format!("/tmp/x/frame-{k}.png")})));
        }
        let bare: Vec<Event> = evs.iter().filter(|e| e.ts != 1.0).cloned().collect();
        let few = crate::viewmodel::build(&Session::from_events("s", &bare), &ViewState { now: 600.0, ..Default::default() });
        evs.push(stv(203.0, MAIN, &(0..10).map(|i| format!("artifact: /p/file-{i}.md — file {i}\n")).collect::<String>()));
        let vm = crate::viewmodel::build(&Session::from_events("s", &evs), &ViewState { now: 600.0, ..Default::default() });
        let fold = vm.artifacts.iter().position(|g| g.scratch).unwrap();
        let drawn = |vm: &ViewModel, ui: &Ui, h: usize| {
            let f = frame(vm, ui, 0, 0, 100, h, &Theme::default(), &TextOnly);
            let t = text(&f.lines);
            (artifact_rows(&t), t, f.hits)
        };
        let every = Ui { all: true, ..Default::default() };
        let (rows, all, hits) = drawn(&vm, &every, 60);
        assert_eq!(rows.len(), 13, "{rows:#?}");
        assert!(rows[..12].iter().all(|l| l.contains(".md") || l.contains(".png")), "{rows:#?}");
        assert!(rows[12].starts_with("    scratch 12 pictures  last: frame-11.png") && rows[12].contains("2 helpers"), "{}", rows[12]);
        assert!(all.iter().any(|l| l.starts_with("▌ ARTIFACTS  12 · 12 new")), "counted without them: {all:#?}");
        assert_eq!(hits.iter().filter(|h| h.target.group() == Some(fold)).map(|h| h.target.item()).collect::<Vec<_>>(), [None], "one target, itself");
        // a row short, it goes before what was made for the user
        let short = (14..60).rev().find(|h| drawn(&vm, &every, *h).0.len() < 13).unwrap();
        let (rows, ..) = drawn(&vm, &every, short);
        assert!(rows.iter().filter(|l| l.contains("file-")).count() >= 9 && !rows.iter().any(|l| l.contains("scratch")) && rows.last().unwrap().contains(" more, on"), "{rows:#?}");
        // opened by hand: the newest, whose each is, and how many more
        let open = Ui { open: vec!["scratch".into()], all: true, ..Default::default() };
        let (rows, _, hits) = drawn(&vm, &open, 80);
        let at = rows.iter().position(|l| l.contains("scratch")).unwrap();
        assert!(rows[at + 1].trim_start().starts_with("frame-11.png  /tmp/x") && rows[at + 1].contains("Tests"), "{rows:#?}");
        assert!(rows[at + 8].contains("frame-4.png") && rows[at + 9].trim() == "… 4 older, on their helpers' pages", "{rows:#?}");
        assert_eq!(hits.iter().filter(|h| h.target.group() == Some(fold) && h.target.item().is_some()).count(), 8);
        // with nothing for the user yet, no count of it
        let (_, all, _) = drawn(&few, &Ui::default(), 60);
        assert!(all.iter().any(|l| l.trim_end() == "▌ ARTIFACTS"), "{all:#?}");
    }

    /// The pictures of an open set go before the sets themselves, and the older sets before
    /// the pictures of a new one.
    #[test]
    fn a_short_pane_closes_a_set_before_it_hides_it() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        assert_eq!(vm.artifacts.len(), 3, "a merge, a doc, a set of three");
        let names = |h: usize| -> Vec<&'static str> {
            let rows = artifact_rows(&text(&view_lines(&vm, 0, 0, 100, h, &Theme::default())));
            rows.iter().map(|l| if l.contains("/nope/") { "picture" } else if l.contains(" set ") { "set" } else if l.contains("more") { "more" } else { "one" }).collect()
        };
        let tall = (20..60).find(|h| names(*h).contains(&"picture")).unwrap();
        assert_eq!(names(tall), ["one", "one", "set", "picture", "picture", "picture"]);
        for h in tall - 3..tall {
            assert_eq!(names(h), ["one", "one", "set"], "height {h}");
        }
        assert_eq!(names(tall - 4), ["one", "more"]);
    }

    /// Side by side the columns are narrow: what is cut there wraps while rows are free.
    #[test]
    fn free_rows_let_long_lines_wrap() {
        let mut vm = at_work();
        vm.layout.rows = vec![vec!["now".into(), "plan".into()]];
        vm.layout.show = vec!["now".into(), "plan".into()];
        vm.next = Some("every clip on the emulator, then dark mode, large text and landscape".into());
        let drawn = |h: usize| text(&view_lines(&vm, 0, 0, 88, h, &Theme::default()));
        // the left column's words, as they read down it
        let card = |h: usize| -> String { drawn(h).iter().filter_map(|l| l.strip_prefix("│ ")).filter_map(|l| l.split('│').next()).map(str::trim).collect::<Vec<_>>().join(" ") };
        let tall = card(49);
        assert!(tall.contains("⧗ Send the app to the phone and") && tall.contains("install it") && tall.contains("large text and landscape") && !tall.contains('…'), "{tall}");
        assert!(drawn(49).iter().any(|l| l.contains("⧗ Send the app to the phone and") && l.contains(" 10s │")), "the time on its first row");
        let short = (20..49).rev().find(|h| card(*h).contains('…')).expect("cut before a step is dropped");
        assert!(card(short).contains("Ask the network"), "{}", card(short));
    }

    /// Cut short, the card keeps what runs now over why.
    #[test]
    fn a_short_card_keeps_what_runs_now() {
        let mut vm = at_work();
        vm.why = Some("the site has no text for them".into());
        for h in 8..60 {
            let out = text(&view_lines(&vm, 0, 0, 88, h, &Theme::default()));
            let at = |w: &str| out.iter().position(|l| l.contains(w));
            assert!(at("⧗ Send the app to the phone").is_some(), "height {h}: {out:#?}");
            // with its steps listed, why stands by what it explains
            assert!(at("✓ Install the app").is_none() || at("because the site") < at("⧗ Send the app"), "height {h}: {out:#?}");
        }
    }

    /// Steps are the first thing to go: at no height do they take a row from anything else.
    #[test]
    fn steps_take_only_free_rows() {
        let mut vm = at_work();
        vm.layout.hide.push("spare".into());
        let mut bare = vm.clone();
        bare.steps.clear();
        bare.agents.iter_mut().for_each(|a| (a.doing, a.steps) = (None, Vec::new()));
        let steps = |l: &str| l.contains("⧗") || l.contains("✓ Install") || l.contains("✓ Look for") || l.contains("✓ Build the") || l.contains("✓ Ask the") || l.contains("✓ Read what");
        let mut seen = 0;
        for h in 8..60 {
            let drawn = |vm: &ViewModel| -> Vec<String> { text(&view_lines(vm, 0, 0, 88, h, &Theme::default())).into_iter().filter(|l| !l.trim().is_empty() && !steps(l)).collect() };
            let (with, without) = (drawn(&vm), drawn(&bare));
            for l in without.iter().filter(|l| !l.contains("Making room")) {
                assert!(with.contains(l), "height {h}: lost {l:?}\n{with:#?}");
            }
            let n = text(&view_lines(&vm, 0, 0, 88, h, &Theme::default())).iter().filter(|l| steps(l)).count();
            assert!(n >= seen || h < 24, "height {h}: a taller pane shows no fewer steps");
            seen = n;
        }
        assert_eq!(seen, 7);
    }

    /// At rest the older entries are not on screen, so the first step to them must not
    /// jump past any, however many rows a step of the wheel is.
    #[test]
    fn scrolling_shows_every_entry_and_comes_back_to_rest() {
        for (seen, new) in [(9, 0), (9, 1), (9, 2), (9, 5), (0, 4)] {
            let vm = looked_after(seen, new);
            for by in [1, 3] {
                let (mut scroll, mut shown) = (0, std::collections::BTreeSet::new());
                loop {
                    let s = since_drawn(&view_lines(&vm, scroll, 0, 88, 14, &Theme::default()));
                    shown.extend(s[1..].iter().filter_map(|l| l.split("entry ").nth(1)).map(str::to_string));
                    let next = since_scroll(scroll, by, since_len(&vm));
                    if next == scroll {
                        break;
                    }
                    scroll = next;
                }
                assert_eq!(shown.len(), seen + new, "{seen} seen, {new} new, by {by}: {shown:?}");
                for _ in 0..20 {
                    scroll = since_scroll(scroll, -by, since_len(&vm));
                }
                assert_eq!(scroll, 0);
            }
        }
    }

    #[test]
    fn a_short_pane_gives_since_no_row_it_has_nothing_for() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, seen_at: Some(119.0), ..Default::default() });
        assert_eq!(vm.older.len(), 4, "a tick, a note, a result, a merge");
        let h = 14;
        let out = text(&view_lines(&vm, 0, 0, 100, h, &Theme::default()));
        assert!(out[h - 1].starts_with("▌ SINCE YOU LOOKED  nothing new · 4 earlier"), "{out:#?}");
        // scrolled, it has rows to show them in
        let out = text(&view_lines(&vm, 1, 0, 100, h, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("Merge branch 'size-phone'")), "{out:#?}");
        // the click that focuses the pane lands on the frame drawn before it: opening the
        // section moves nothing above it
        for (seen_at, h) in [None, Some(119.0)].into_iter().flat_map(|s| (6..60).map(move |h| (s, h))) {
            let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, seen_at, ..Default::default() });
            let hits = |ui: &Ui| frame(&vm, ui, 0, 0, 100, h, &Theme::default(), &TextOnly).hits;
            assert_eq!(hits(&Ui::default()), hits(&Ui { focused: true, ..Default::default() }), "height {h}");
        }
    }

    #[test]
    fn short_pane_shrinks_in_order() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let tall = text(&view_lines(&vm, 1, 0, 100, 60, &Theme::default()));
        assert!(tall.iter().any(|l| l.contains("desktop cuts merged")), "{tall:#?}");
        let out = text(&view_lines(&vm, 0, 0, 100, 24, &Theme::default()));
        let has = |p: &str| out.iter().any(|l| l.contains(p));
        // the now card, the open plan items and the running helper stay
        assert!(has("Fixing the library bugs") && has("Ranked list for you") && has("Bug hunt: sheet viewer changes"), "{out:#?}");
        // since you looked gives way first, then a set's pictures, then the artifacts
        assert!(has("RANKED.md") && has("pick a header") && !has("/nope/a.png"), "{out:#?}");
        let out = text(&view_lines(&vm, 0, 0, 100, 19, &Theme::default()));
        let has = |p: &str| out.iter().any(|l| l.contains(p));
        assert!(has("ARTIFACTS") && !has("RANKED.md") && has("10 bugs: 5 missed gates"), "{out:#?}");
        // then the finished helpers, then the done items
        let out = text(&view_lines(&vm, 0, 0, 100, 16, &Theme::default()));
        let has = |p: &str| out.iter().any(|l| l.contains(p));
        assert!(has("Fixing the library bugs") && has("Bug hunt: sheet viewer changes") && has("Ranked list for you"), "{out:#?}");
        assert!(!has("took") && !has("✓ Desktop size cuts"), "{out:#?}");
    }

    #[test]
    fn full_frame_has_the_parts() {
        let out = text(&view_lines(&busy(), 0, 0, 84, 60, &Theme::default()));
        assert!(out[0].contains("NEEDS YOU") && out[0].contains("videos"), "{out:#?}");
        assert!(out.iter().any(|l| l.starts_with("╭─ ? needs you")));
        assert!(out.iter().any(|l| l.contains("▶ Downloading the rest, 8 at a time")));
        assert!(out.iter().any(|l| l.contains("⧗ Download remaining 17  ") && l.contains(" 37s")), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("◉ download")));
        assert!(out.iter().any(|l| l.contains("41%")));
        assert!(out.iter().any(|l| l.starts_with("▌ WORK") && l.contains("1/3") && l.contains("1 running")), "{out:#?}");
        assert!(out.iter().any(|l| l.starts_with("▌ SINCE YOU LOOKED")));
    }

    #[test]
    fn fits_any_size() {
        let vm = busy();
        for width in [20, 40, 84, 140] {
            for height in [3, 10, 24, 50] {
                let lines = view_lines(&vm, 0, 3, width, height, &Theme::default());
                assert_eq!(lines.len(), height);
                for l in &lines {
                    assert!(line_width(l) <= width, "{width}x{height}: {l:?}");
                }
                let out = text(&lines);
                if height >= 24 {
                    assert!(out.iter().any(|l| l.contains("Downloading")), "{width}x{height} {out:#?}");
                    assert!(out.iter().any(|l| l.contains("SINCE YOU LOOKED")), "{width}x{height} {out:#?}");
                }
            }
        }
    }

    #[test]
    fn layout_reorders_hides_and_adds_panels() {
        let mut vm = busy();
        vm.layout.show = vec!["tests".into(), "agents".into()];
        vm.layout.rows = vec![vec!["tests".into()], vec!["agents".into()]];
        vm.layout.hide = vec!["investigation".into(), "plan".into()];
        vm.panels = vec![panel_vm("tests", "text", &["41/43 passing"])];
        let out = text(&view_lines(&vm, 0, 0, 84, 70, &Theme::default()));
        let pos = |p: &str| out.iter().position(|l| l.starts_with(p));
        assert!(pos("▌ TESTS").is_some() && out.iter().any(|l| l.contains("41/43 passing")), "{out:#?}");
        assert!(pos("▌ TESTS") < pos("▌ AGENTS") && pos("▌ AGENTS") < pos("▌ PROGRESS"), "{out:#?}");
        assert!(pos("▌ INVESTIGATING").is_none() && pos("▌ PLAN").is_none());
        // shown sections outlive the others in a short pane
        let out = text(&view_lines(&vm, 0, 0, 84, 26, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("41/43 passing")), "{out:#?}");
    }

    fn panel_vm(id: &str, kind: &str, lines: &[&str]) -> crate::viewmodel::Panel {
        let kind = crate::panel::parse_spec(kind).kind;
        crate::viewmodel::Panel { id: id.into(), kind, title: id.into(), age_s: 3.0, lines: lines.iter().map(|l| l.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn panel_kinds_draw() {
        let mut vm = busy();
        let mut chart = panel_vm("loss", "chart", &[]);
        chart.series = vec![
            crate::viewmodel::Series { name: "train".into(), points: vec![2.0, 1.5, 1.1, 0.9, 0.7, 0.6, 0.55, 0.5] },
            crate::viewmodel::Series { name: "val".into(), points: vec![2.1, 1.7, 1.4, 1.3, 1.25] },
        ];
        vm.panels = vec![
            chart,
            panel_vm("dl", "bars", &["model.bin 40%", "tokenizer.json 3/3"]),
            panel_vm("m", "kv", &["step=1200, val_acc=0.913"]),
            panel_vm("cmp", "table", &["run | loss | acc", "---|---|---", "a | 0.41 | 0.91", "b | 0.39 | 0.92"]),
            panel_vm("tests", "checklist", &["[x] parse", "[!] flaky read"]),
        ];
        let out = text(&view_lines(&vm, 0, 0, 70, 90, &Theme::default()));
        let all = out.join("\n");
        assert!(out.iter().any(|l| l.starts_with("▌ LOSS")), "{all}");
        assert!(out.iter().any(|l| l.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))), "braille chart: {all}");
        assert!(all.contains("━ train 0.5 ↓") && all.contains("━ val 1.25 ↓"), "{all}");
        assert!(all.contains("model.bin") && all.contains("40%") && all.contains("3/3"), "{all}");
        assert!(out.iter().any(|l| l.contains("step") && l.contains("1200")), "{all}");
        assert!(out.iter().any(|l| l.contains("run") && l.contains("loss") && l.contains("acc")), "{all}");
        assert!(!all.contains("---|"), "markdown separator rows are dropped: {all}");
        assert!(all.contains("✓ parse") && all.contains("■ flaky read"), "{all}");
    }

    #[test]
    fn rows_put_blocks_side_by_side() {
        let mut vm = busy();
        vm.panels = vec![panel_vm("left", "text", &["LEFT-TEXT"]), panel_vm("right", "text", &["RIGHT-TEXT"])];
        vm.layout.rows = vec![vec!["left".into(), "right".into()]];
        vm.layout.show = vec!["left".into(), "right".into()];
        let out = text(&view_lines(&vm, 0, 0, 80, 60, &Theme::default()));
        let line = out.iter().find(|l| l.contains("LEFT-TEXT")).expect("left panel");
        assert!(line.contains("RIGHT-TEXT"), "{out:#?}");
        assert!(line.find("RIGHT-TEXT").unwrap() >= 40, "{line}");
        // a column of the now card and a panel, beside another panel
        vm.layout.rows = vec![vec!["now+right".into(), "left".into()]];
        vm.layout.show = vec!["now".into(), "right".into(), "left".into()];
        let out = text(&view_lines(&vm, 0, 0, 80, 60, &Theme::default()));
        let r = out.iter().position(|l| l.contains("RIGHT-TEXT")).unwrap();
        let n = out.iter().position(|l| l.starts_with("╭─ now")).expect("now card");
        assert!(n < r && !out[r].contains("LEFT") && out[n].contains("LEFT"), "{out:#?}");
        // now card in a row with a picture panel
        vm.layout.rows = vec![vec!["now".into(), "left".into()]];
        let out = text(&view_lines(&vm, 0, 0, 80, 60, &Theme::default()));
        assert!(out.iter().any(|l| l.starts_with('╭') && l.contains("LEFT")), "{out:#?}");
    }

    #[test]
    fn pictures_become_placeholders_and_placements() {
        let mut vm = busy();
        let mut pic = panel_vm("look", "image", &[]);
        pic.title = "the look".into();
        pic.images = vec![crate::viewmodel::Picture { label: String::new(), path: "/x/target.png".into(), w: 390, h: 844, mtime: 5.0 }];
        vm.panels = vec![pic.clone()];
        let gfx = crate::kitty::Kitty::new(Some(2.0), 1);
        let (lines, places) = render(&vm, 0, 0, 60, 60, &Theme::default(), &gfx);
        assert_eq!(places.len(), 1);
        let pl = &places[0];
        assert_eq!(pl.path, "/x/target.png");
        assert!(pl.rows <= 27 && pl.cols >= 5, "{pl:?}");
        let ph: Vec<&Line> = lines.iter().filter(|l| l.spans.iter().any(|s| gfx.placement_of(s).is_some())).collect();
        assert_eq!(ph.len(), pl.rows);
        // without kitty: a text stand-in, no placements
        let (lines, places) = render(&vm, 0, 0, 60, 60, &Theme::default(), &TextOnly);
        assert!(places.is_empty());
        assert!(text(&lines).iter().any(|l| l.contains("▣ target.png") && l.contains("390×844")));
        // options side by side
        pic.images = ["a", "b", "c"].iter().map(|l| crate::viewmodel::Picture { label: l.to_string(), path: format!("/x/{l}.png"), w: 390, h: 844, mtime: 1.0 }).collect();
        vm.panels = vec![pic];
        let (lines, places) = render(&vm, 0, 0, 90, 60, &Theme::default(), &gfx);
        assert_eq!(places.len(), 3);
        let labels = text(&lines).into_iter().find(|l| l.trim_start().starts_with('a') && l.contains(" b ") || l.contains("b  ")).unwrap_or_default();
        assert!(labels.contains('a') && labels.contains('b') && labels.contains('c'), "{labels:?}");
        // a short pane keeps the picture whole or drops it; never a torn placement
        let (lines, places) = render(&vm, 0, 0, 90, 16, &Theme::default(), &gfx);
        for p in &places {
            let n = lines.iter().filter(|l| l.spans.iter().any(|s| gfx.placement_of(s) == Some(p.id))).count();
            assert_eq!(n, p.rows, "{p:?}");
        }
    }

    #[test]
    fn narrow_panes_never_panic_and_stack_columns() {
        let mut vm = busy();
        vm.panels = vec![panel_vm("left", "text", &["LEFT-TEXT"]), panel_vm("right", "text", &["RIGHT-TEXT"])];
        vm.layout.rows = vec![vec!["now".into(), "plan".into(), "agents".into(), "left".into()]];
        vm.layout.show = vec!["now".into(), "plan".into(), "agents".into(), "left".into()];
        for width in 0..40 {
            for height in [0, 1, 5, 30] {
                let _ = view_lines(&vm, 0, 0, width, height, &Theme::default());
            }
        }
        // too narrow for 4 columns: they stack
        let out = text(&view_lines(&vm, 0, 0, 24, 80, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("LEFT-TEXT")), "{out:#?}");
    }

    #[test]
    fn the_same_picture_twice_shows_twice() {
        let mut vm = busy();
        let pic = |id: &str| {
            let mut p = panel_vm(id, "image", &[]);
            p.images = vec![crate::viewmodel::Picture { label: String::new(), path: "/x/a.png".into(), w: 400, h: 200, mtime: 1.0 }];
            p
        };
        vm.panels = vec![pic("a1"), pic("a2")];
        let gfx = crate::kitty::Kitty::new(Some(2.0), 7);
        let (_, places) = render(&vm, 0, 0, 60, 120, &Theme::default(), &gfx);
        assert_eq!(places.len(), 2, "{places:?}");
        assert_ne!(places[0].id, places[1].id);
        // another view (another salt) gets other ids for the same picture
        let (_, other) = render(&vm, 0, 0, 60, 120, &Theme::default(), &crate::kitty::Kitty::new(Some(2.0), 8));
        assert_ne!(other[0].id, places[0].id);
    }

    fn png(dir: &std::path::Path, name: &str, w: u32, h: u32) -> String {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        let p = dir.join(name);
        std::fs::write(&p, b).unwrap();
        p.to_string_lossy().into()
    }

    /// The cells of `lines` as a buffer, to read what a hit covers.
    fn buf(lines: &[Line], width: usize) -> Buffer {
        let mut b = Buffer::empty(Rect::new(0, 0, width as u16, lines.len() as u16));
        for (i, l) in lines.iter().enumerate() {
            b.set_line(0, i as u16, l, width as u16);
        }
        b
    }
    fn cells_text(b: &Buffer, h: &Hit) -> String {
        h.cols.clone().map(|x| b[(x, h.row)].symbol().to_string()).collect()
    }
    #[test]
    fn the_now_card_opens_the_main_agents_page_and_a_page_no_other() {
        let mut vm = busy();
        vm.everyone = vec![crate::viewmodel::Who { id: "main".into(), known: true, ..Default::default() }];
        for height in [16, 30, 60] {
            let f = frame(&vm, &Ui::default(), 0, 0, 90, height, &Theme::default(), &TextOnly);
            let text = f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>();
            let rows: Vec<usize> = f.hits.iter().filter(|h| h.target == HitTarget::Agent(0)).map(|h| h.row as usize).collect();
            let top = text.iter().position(|l| l.starts_with("╭─ now")).unwrap();
            let end = top + text[top..].iter().position(|l| l.starts_with('╰')).unwrap();
            // and its earlier steps, where free rows show them
            let steps = text.iter().position(|l| l.starts_with("▌ EARLIER STEPS")).map_or(0..0, |r| r + 1..text.len());
            assert!(rows.iter().filter(|r| !steps.contains(r)).copied().eq(top..=end), "{height}: {rows:?} {text:#?}");
        }
    }

    /// A long failure is cut, and pushes out neither the title nor who is at work.
    #[test]
    fn a_failure_in_the_header_leaves_the_rest_its_room() {
        let mut vm = busy();
        (vm.header.active_agents, vm.header.last_step_s, vm.header.quiet_s) = (8, Some(3.0), None);
        vm.header.words_old_s = Some(700.0);
        let top = |vm: &ViewModel, w: usize| text(&frame(vm, &Ui::default(), 0, 0, w, 40, &Theme::default(), &TextOnly).lines).swap_remove(0);
        for width in [44, 60, 79, 80, 88, 107, 130, 211] {
            vm.header.failure = None;
            let without = top(&vm, width);
            vm.header.failure = Some("Polish: largest text, l… › Look at normal text on its side with three buttons".into());
            let line = top(&vm, width);
            assert!(line.contains("videos") && line.contains("✗ Polish") && w(line.trim_end()) <= width, "{width}: {line:?}");
            assert!(line.contains("8 helpers") || width < 60, "{width}: {line:?}");
            assert_eq!(line.contains("words 11m old"), without.contains("words 11m old") && width > 100, "{width}: {line:?}");
        }
    }

    /// Between two frames only the wheel turns: the kept lines are then what a new frame
    /// would be.
    #[test]
    fn the_wheel_turns_in_the_lines_it_was_drawn_in() {
        let mut vm = busy();
        (vm.header.state, vm.header.alive) = ("working".into(), true);
        let at = |vm: &ViewModel, ui: &Ui, n: usize| frame(vm, ui, 0, n, 100, 50, &Theme::default(), &TextOnly).lines;
        for ui in [Ui::default(), Ui { help: Some(0), ..Default::default() }] {
            let mut kept = at(&vm, &ui, 0);
            for n in [1, 7, 10, 23] {
                assert!(spin(&mut kept, n));
                assert_eq!(kept, at(&vm, &ui, n), "{n}");
            }
        }
        // no wheel: nothing to turn, whatever stands there
        for (state, alive) in [("working", false), ("done", true), ("your_turn", true)] {
            (vm.header.state, vm.header.alive) = (state.into(), alive);
            let mut kept = at(&vm, &Ui::default(), 0);
            assert!(!spin(&mut kept, 3) && kept == at(&vm, &Ui::default(), 0), "{state}");
        }
        assert!(!spin(&mut [], 1));
    }

    /// The blank line under the header says how to list the keys, while they work, and takes
    /// no row.
    #[test]
    fn the_focused_pane_says_where_its_keys_are_where_there_was_nothing() {
        let vm = busy();
        let rows = |vm: &ViewModel, ui: &Ui, h: usize| text(&frame(vm, ui, 0, 0, 88, h, &Theme::default(), &TextOnly).lines);
        let on = Ui { focused: true, ..Default::default() };
        let (off_rows, on_rows) = (rows(&vm, &Ui::default(), 50), rows(&vm, &on, 50));
        assert_eq!(off_rows[1].trim(), "");
        assert_eq!(on_rows[1].trim(), "? keys");
        assert_eq!(on_rows.concat().matches("? keys").count(), 1, "in one place");
        assert_eq!(off_rows[2..], on_rows[2..], "nothing else moves");
        // the row given up in a short pane stays with what took it
        let short = (12..50).find(|h| !rows(&vm, &Ui::default(), *h)[1].trim().is_empty());
        if let Some(h) = short {
            assert_eq!(rows(&vm, &Ui::default(), h)[1], rows(&vm, &on, h)[1]);
        }
        // with no artifacts, whose section has it otherwise, what the last key did is said here
        assert!(vm.artifacts.is_empty());
        let said = Ui { focused: true, footer: Some("nothing to open yet".into()), ..Default::default() };
        assert!(rows(&vm, &said, 50)[1].contains("nothing to open yet"));
    }

    fn artifact_hits(f: &Frame) -> Vec<Hit> {
        f.hits.iter().filter(|h| h.target.group().is_some()).cloned().collect()
    }
    /// The words a hit's row must show: a set's title, an item's file name or hash.
    fn shown_for(vm: &ViewModel, t: HitTarget) -> String {
        let g = &vm.artifacts[t.group().unwrap()];
        match t.item() {
            None => g.title.clone().unwrap_or_else(|| g.name.replace('_', " ")),
            Some(i) => {
                let it = &g.items[i];
                if it.kind == "page" { it.name.clone() } else { it.target.rsplit('/').next().unwrap_or(&it.target).to_string() }
            }
        }
    }

    #[test]
    fn hits_point_at_what_each_row_shows() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let f = frame(&vm, &Ui::default(), 0, 0, 100, 60, &Theme::default(), &TextOnly);
        let b = buf(&f.lines, 100);
        // the set's row, each listed picture, the merge, the doc
        let hits = artifact_hits(&f);
        assert!(hits.iter().any(|h| h.target.item().is_none()), "the set's own row: {hits:?}");
        let targets: Vec<HitTarget> = hits.iter().map(|h| h.target).collect();
        let n_items: usize = vm.artifacts.iter().map(|g| if g.items.len() > 1 || g.title.is_some() { g.items.len() + 1 } else { 1 }).sum();
        assert_eq!(targets.len(), n_items, "{hits:?}");
        for h in &hits {
            let row = cells_text(&b, h);
            assert!(row.contains(&shown_for(&vm, h.target)), "{h:?}: {row:?}");
            assert_eq!(h.cols, 0..100, "a row is clickable across the pane");
        }
        assert_eq!(hit_at(&f.hits, 0, 0), None);
    }

    #[test]
    fn hits_stay_right_as_the_pane_shrinks() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let mut shed = false;
        for height in (4..60).rev() {
            let f = frame(&vm, &Ui::default(), 0, 0, 100, height, &Theme::default(), &TextOnly);
            let b = buf(&f.lines, 100);
            let hits = artifact_hits(&f);
            for h in &hits {
                assert!((h.row as usize) < height);
                let row = cells_text(&b, h);
                assert!(row.contains(&shown_for(&vm, h.target)), "height {height}, {h:?}: {row:?}");
            }
            shed |= hits.is_empty() && text(&f.lines).iter().any(|l| l.starts_with("▌ ARTIFACTS"));
        }
        assert!(shed, "a short pane sheds the artifacts to their count line, with no targets");
    }

    #[test]
    fn hits_follow_a_column() {
        let mut vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        vm.layout.rows = vec![vec!["now".into(), "artifacts".into()]];
        vm.layout.show = vec!["now".into(), "artifacts".into()];
        let f = frame(&vm, &Ui::default(), 0, 0, 160, 60, &Theme::default(), &TextOnly);
        let b = buf(&f.lines, 160);
        assert!(!artifact_hits(&f).is_empty());
        for h in &artifact_hits(&f) {
            assert!(h.cols.start >= 80 && h.cols.end <= 160, "{h:?}");
            assert!(cells_text(&b, h).contains(&shown_for(&vm, h.target)), "{h:?}");
        }
    }

    #[test]
    fn each_picture_of_a_set_is_its_own_target() {
        let d = tempfile::tempdir().unwrap();
        let (a, bb, c) = (png(d.path(), "a.png", 390, 200), png(d.path(), "b.png", 390, 200), png(d.path(), "c.png", 390, 200));
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), stv(1.0, MAIN, &format!("doing: x\nartifact pick: a={a} b={bb} c={c} \"which header?\""))]);
        let vm = crate::viewmodel::build(&s, &ViewState { now: 2.0, ..Default::default() });
        let gfx = crate::kitty::Kitty::new(Some(2.0), 1);
        let f = frame(&vm, &Ui::default(), 0, 0, 120, 60, &Theme::default(), &gfx);
        assert_eq!(f.placements.len(), 3);
        let b = buf(&f.lines, 120);
        for (k, p) in f.placements.iter().enumerate() {
            // a cell of the picture's placeholder opens that picture
            let color = crate::kitty::id_color(p.id);
            let (x, y) = (0..f.lines.len() as u16).flat_map(|y| (0..120u16).map(move |x| (x, y))).find(|&(x, y)| b[(x, y)].fg == color).expect("a placeholder cell");
            let want = vm.artifacts[0].items.iter().position(|i| i.target == p.path).unwrap();
            assert_eq!(hit_at(&f.hits, x, y), Some(HitTarget::Artifact { group: 0, item: Some(want) }), "picture {k}");
        }
        // the three are side by side: their targets don't overlap
        let pics: Vec<&Hit> = f.hits.iter().filter(|h| h.target.item().is_some()).collect();
        for p in &pics {
            for q in &pics {
                if p.target != q.target && p.row == q.row {
                    assert!(p.cols.end <= q.cols.start || q.cols.end <= p.cols.start, "{p:?} {q:?}");
                }
            }
        }
    }

    #[test]
    fn focus_numbers_the_rows_and_the_footer_says_what_happened() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let rows = |ui: &Ui, h: usize| {
            let f = frame(&vm, ui, 0, 0, 100, h, &Theme::default(), &TextOnly);
            let t = text(&f.lines);
            let at = t.iter().position(|l| l.starts_with("▌ ARTIFACTS")).unwrap_or_else(|| panic!("{t:#?}"));
            (t, at, f.hits)
        };
        let (t, at, hits) = rows(&Ui::default(), 60);
        assert!(t[at + 1].starts_with(" 1"), "numbered unfocused too, for the menu: {:?}", t[at + 1]);
        let focused = Ui { focused: true, ..Default::default() };
        let (t, at, hits2) = rows(&focused, 60);
        assert_eq!(hits, hits2, "digits move no target");
        // one digit per set, in drawing order
        let digits: Vec<char> = t[at + 1..].iter().take_while(|l| !l.is_empty()).filter_map(|l| l.chars().nth(1).filter(char::is_ascii_digit)).collect();
        assert_eq!(digits, ['1', '2', '3'], "{t:#?}");
        // the cursor's set is marked
        let cur = Ui { focused: true, cursor: Some(HitTarget::Artifact { group: 1, item: Some(0) }), ..Default::default() };
        let (t, _, _) = rows(&cur, 60);
        assert!(t.iter().any(|l| l.starts_with("▸2")), "{t:#?}");
        // the footer, right under the title, and kept when the pane is short
        let said = Ui { footer: Some("not opened: /tmp/x.md is gone (temporary)".into()), ..Default::default() };
        let (t, at, hits3) = rows(&said, 60);
        assert!(t[at + 1].contains("not opened: /tmp/x.md is gone"), "{t:#?}");
        assert!(hits3.iter().all(|h| !t[h.row as usize].contains("not opened")));
        for h in 8..30 {
            let f = frame(&vm, &said, 0, 0, 100, h, &Theme::default(), &TextOnly);
            let t = text(&f.lines);
            if t.iter().any(|l| l.starts_with("▌ ARTIFACTS")) {
                assert!(t.iter().any(|l| l.contains("not opened")), "height {h}: {t:#?}");
            }
        }
    }

    #[test]
    fn a_set_opens_and_closes_by_hand() {
        let s = redesign();
        // everything seen: the set is its one line
        let vm = crate::viewmodel::build(&s, &ViewState { now: 120.0, seen_at: Some(119.0), ..Default::default() });
        let gi = vm.artifacts.iter().position(|g| g.title.as_deref() == Some("pick a header")).unwrap();
        let n = |ui: &Ui| frame(&vm, ui, 0, 0, 100, 60, &Theme::default(), &TextOnly).hits.iter().filter(|h| h.target.group() == Some(gi)).count();
        assert_eq!(n(&Ui::default()), 1);
        let open = Ui { open: vec![vm.artifacts[gi].name.clone()], ..Default::default() };
        assert_eq!(n(&open), 4, "the set's row and its 3 items");
        // a new set is open; closed by hand, it is its one line
        let vm2 = crate::viewmodel::build(&s, &ViewState { now: 120.0, ..Default::default() });
        let closed = Ui { closed: vec![vm.artifacts[gi].name.clone()], ..Default::default() };
        let n2 = frame(&vm2, &closed, 0, 0, 100, 60, &Theme::default(), &TextOnly).hits.iter().filter(|h| h.target.group() == Some(gi)).count();
        assert_eq!(n2, 1);
    }

    #[test]
    fn the_cursor_is_drawn_reversed_on_its_first_row() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let target = HitTarget::Artifact { group: 1, item: Some(0) };
        let f = frame(&vm, &Ui { focused: true, cursor: Some(target), ..Default::default() }, 0, 0, 100, 60, &Theme::default(), &TextOnly);
        let mut b = buf(&f.lines, 100);
        mark_cursor(&mut b, &f.hits, Some(target));
        let h = f.hits.iter().find(|h| h.target == target).unwrap();
        assert!(b[(h.cols.start + 3, h.row)].modifier.contains(Modifier::REVERSED));
        assert!(!b[(0, 0)].modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn cards_stay_closed_when_shrunk() {
        let out = text(&view_lines(&busy(), 0, 0, 60, 22, &Theme::default()));
        let opens = out.iter().filter(|l| l.starts_with('╭')).count();
        let closes = out.iter().filter(|l| l.starts_with('╰')).count();
        assert_eq!(opens, closes, "{out:#?}");
    }

    #[test]
    fn a_link_is_named_once_and_an_outrun_next_stays_readable() {
        let s = Session::from_events(
            "s",
            &[
                ev(0.0, MAIN, "prompt", json!({})),
                stv(1.0, MAIN, "doing: x\nnext: draw it\nwhy: the reason\nplan:\n- [>] read\n- [ ] draw\nartifact: https://claude.ai/artifact/x — card alternatives"),
                stv(2.0, MAIN, "done: read"),
            ],
        );
        let vm = crate::viewmodel::build(&s, &ViewState { now: 10.0, ..Default::default() });
        assert!(vm.next_old && vm.why.is_none());
        let out = text(&view_lines(&vm, 0, 0, 100, 40, &Theme::default()));
        let row = out.iter().find(|l| l.contains("card alternatives")).unwrap();
        assert_eq!(row.matches("card alternatives").count(), 1, "{row}");
        assert!(row.contains("https://claude.ai/artifact/x"), "{row}");
        assert!(out.iter().any(|l| l.contains("next → draw it")), "{out:#?}");
    }
}
