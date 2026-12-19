//! The "gloss" look: the same view model as `render`, laid out in the visual
//! language of Charm's Lip Gloss: a status pill, rounded cards, a gradient
//! progress bar, accent-ruled section titles, generous padding.

use crate::render::{Theme, ago, clean, fit, line_width, sparkline, w, wrap};
mod panels;

use crate::graphics::{Graphics, Placement, TextOnly};
use panels::panel;
use crate::viewmodel::{Cmd, ViewModel};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::ops::Range;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

struct Block {
    lines: Vec<Line<'static>>,
    /// Lines that must stay (a card's borders count).
    min: usize,
    /// Lower is dropped first when space is short.
    keep: u8,
    fill: bool,
    /// What it shrinks to in one step when space is short (Artifacts to its count line,
    /// Agents to the running ones, Plan to its open items), before lines are cut.
    shed: Option<Vec<Line<'static>>>,
    /// What a click on its cells opens: (line, columns, artifact), kept in step with
    /// `lines` through every shrink step.
    hits: Vec<(usize, Range<usize>, HitTarget)>,
}

impl Block {
    /// Drop the targets of lines no longer there.
    fn trim_hits(&mut self) {
        let n = self.lines.len();
        self.hits.retain(|h| h.0 < n);
    }
}

/// An artifact on screen: its set in `vm.artifacts`, and the item, or None for a set's
/// own row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HitTarget {
    pub group: usize,
    pub item: Option<usize>,
}

/// The cells of one row that stand for an artifact.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub row: u16,
    pub cols: Range<u16>,
    pub target: HitTarget,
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
}

/// A drawn pane: its lines, the pictures to place, and what each artifact's cells are.
pub struct Frame {
    pub lines: Vec<Line<'static>>,
    pub placements: Vec<Placement>,
    pub hits: Vec<Hit>,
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

fn cmd_line(glyph: &str, c: &Cmd, verb: &str, t: &Theme) -> Line<'static> {
    let who = if c.who.is_empty() { String::new() } else { format!("{} › ", c.who) };
    let (gs, ts) = if c.ok { (st(t.accent), st(t.fg)) } else { (st(t.error), st(t.error)) };
    Line::from(vec![
        Span::styled(format!("{glyph} "), gs),
        Span::styled(clean(&who), st(t.dim)),
        Span::styled(clean(&c.summary), ts),
        Span::styled(format!("  {verb}{}", ago(c.age_s)), st(t.dim)),
    ])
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
    let mut left = vec![
        Span::styled(format!(" {icon} {word} "), pill),
        Span::raw("  "),
        Span::styled(clean(&vm.title), st(t.fg).add_modifier(Modifier::BOLD)),
    ];
    if let Some(e) = h.elapsed_s {
        left.push(Span::styled(format!("  {}", ago(e)), st(t.dim)));
    }
    let wide = width >= 80;
    // the pulse: who is at work and how recently anything ran; quiet when nothing has
    let mut pulse: Vec<Span<'static>> = Vec::new();
    if let Some(f) = &h.failure {
        pulse.push(Span::styled(format!("✗ {} ", clean(f)), st(t.error)));
    }
    match (h.quiet_s, h.last_step_s) {
        (Some(q), _) => pulse.push(Span::styled(format!("quiet {}", ago(q)), st(t.gold))),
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
    let right = match h.last_post_age_s {
        Some(p) => format!("posted {} ago", ago(p)),
        None => "no status yet".into(),
    };
    let pw: usize = pulse.iter().map(|s| w(&s.content)).sum();
    let rw = if wide { w(&right) } else { 0 };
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
    if wide {
        let used: usize = spans.iter().map(|s| w(&s.content)).sum();
        if used + 2 + rw <= width {
            spans.push(Span::raw(" ".repeat(width - used - rw)));
            spans.push(Span::styled(right, st(t.dim)));
        }
    }
    Block { lines: vec![fit(Line::from(spans), width), Line::default()], min: 1, keep: 255, fill: false, shed: None, hits: Vec::new() }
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
    if !tail.is_empty() {
        body.push(Line::from(tail));
    }
    let right = if a.answered { "you replied · answered?" } else { "" };
    let title = if a.who.is_empty() { "? needs you".to_string() } else { format!("? {} needs you", clean(&a.who)) };
    let lines = card(&title, right, body, width, t.gold, Style::default().fg(t.bg).bg(t.gold).add_modifier(Modifier::BOLD));
    let n = lines.len();
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 250, fill: false, shed: None, hits: Vec::new() })
}

fn now_card(vm: &ViewModel, width: usize, t: &Theme) -> Block {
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
    if let Some(c) = &vm.running {
        body.push(cmd_line("  ⧗", c, "running ", t));
    }
    if let Some(why) = vm.why.as_ref().filter(|_| width >= 80) {
        body.extend(wrapped(Span::styled("  because ", st(t.dim)), why, st(t.dim), inner, 2));
    }
    if let Some(c) = &vm.confidence {
        body.extend(wrapped(Span::styled("  sure? ", st(t.dim)), c, st(t.dim), inner, 1));
    }
    if let Some(n) = &vm.next {
        // said before the plan moved on: it may have come already
        let (arrow, text) = if vm.next_old { (t.dim, t.dim) } else { (t.accent, t.fg) };
        body.extend(wrapped(Span::styled("  next → ", st(arrow)), n, st(text), inner, 2));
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
    let lines = card("now", "", body, width, t.dim, st(t.dim));
    Block { min: lines.len().min(5), lines, keep: 240, fill: false, shed: None, hits: Vec::new() }
}

fn progress(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let p = vm.progress.as_ref()?;
    let mut body = Vec::new();
    let num = |x: f64| if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x:.1}") };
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
            let mut info = vec![Span::styled(format!("{}/{} {}", num(p.done), num(total), clean(&p.unit)), st(t.fg))];
            if p.live {
                info.push(Span::styled(" (live)", st(t.dim)));
            }
            if p.retired_stale {
                info.push(Span::styled("  stale", st(t.dim)));
            } else if let Some(s) = p.stale_s {
                info.push(Span::styled(format!("  as of {} ago", ago(s)), st(t.gold)));
            }
            if let Some(e) = &p.eta {
                info.push(Span::styled("  eta ", st(t.dim)));
                info.push(Span::styled(clean(e), st(t.fg).add_modifier(Modifier::BOLD)));
            }
            if let Some(r) = &p.rate {
                info.push(Span::styled(format!("  {}", clean(r)), st(t.dim)));
            }
            if !p.spark.is_empty() {
                info.push(Span::styled(format!("  {}", sparkline(&p.spark)), st(t.accent)));
            }
            body.push(Line::from(info));
        }
        _ => body.push(Line::from(vec![Span::styled("▸ ", st(t.accent)), Span::styled(format!("{} {}", num(p.done), clean(&p.unit)), st(t.fg))])),
    }
    let lines = section("PROGRESS", "", body, width, t);
    let n = lines.len();
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 220, fill: false, shed: None, hits: Vec::new() })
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
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 210, fill: false, shed: None, hits: Vec::new() })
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

fn plan(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    use crate::fresh::Backing;
    let p = vm.plan.as_ref()?;
    let wide = width >= 80;
    let iw = width.saturating_sub(2);
    let mut body = Vec::new();
    let done: Vec<_> = p.items.iter().filter(|i| i.mark == "done").collect();
    if let Some(last) = done.last() {
        let text = if done.len() == 1 { clean(&last.text) } else { format!("{} done · last: {}", done.len(), clean(&last.text)) };
        body.push(fit(Line::from(vec![Span::styled("✓ ", st(t.sage)), Span::styled(text, st(t.dim))]), iw));
    }
    let n_done = body.len();
    for i in p.items.iter().filter(|i| i.mark != "done") {
        match &i.backing {
            Some(Backing::Unconfirmed { finished_s, line, .. }) => {
                let right = if wide { format!("finished {} ago, not yet confirmed", ago(*finished_s)) } else { format!("finished {}", ago(*finished_s)) };
                body.push(flush(vec![Span::styled("◐ ", st(t.sage).add_modifier(Modifier::BOLD)), Span::styled(clean(&i.text), st(t.fg))], vec![Span::styled(right, st(t.sage))], iw));
                if let Some(l) = line.as_ref().filter(|_| wide) {
                    body.extend(wrapped(Span::styled("    └ ", st(t.dim)), l, st(t.dim), iw, 2));
                }
            }
            Some(Backing::Running { age_s, steps_done, steps_total, .. }) => {
                let mut parts: Vec<String> = Vec::new();
                if wide {
                    parts.push("helper".into());
                }
                if *steps_total > 1 {
                    parts.push(format!("{steps_done}/{steps_total}"));
                }
                parts.push(ago(*age_s));
                body.push(flush(
                    vec![Span::styled("▶ ", st(t.accent).add_modifier(Modifier::BOLD)), Span::styled(clean(&i.text), st(t.fg).add_modifier(Modifier::BOLD))],
                    vec![Span::styled(parts.join(" · "), st(t.dim))],
                    iw,
                ));
            }
            None => {
                let (g, gs, ts) = match i.mark.as_str() {
                    "doing" => ("▶ ", st(t.accent).add_modifier(Modifier::BOLD), st(t.fg).add_modifier(Modifier::BOLD)),
                    "blocked" => ("■ ", st(t.error), st(t.fg)),
                    "waiting" => ("? ", st(t.gold), st(t.gold)),
                    "failed" => ("✗ ", st(t.error), st(t.fg)),
                    _ => ("○ ", st(t.dim), st(t.fg)),
                };
                body.extend(wrapped(Span::styled(g, gs), &i.text, ts, iw, if i.mark == "doing" { 2 } else { 1 }));
            }
        }
    }
    // a thin completion meter in the title, and how far behind the plan is
    let cells = p.total.clamp(1, 12);
    let filled = p.done * cells / p.total.max(1);
    let meter: String = (0..cells).map(|k| if k < filled { '▰' } else { '▱' }).collect();
    let title = if p.from_todos { "PLAN · todo list" } else { "PLAN" };
    let mut head = vec![
        Span::styled("▌ ", st(t.accent)),
        Span::styled(title.to_string(), st(t.fg).add_modifier(Modifier::BOLD)),
        Span::styled(format!("  {meter} {}/{}", p.done, p.total), st(t.dim)),
    ];
    let mut right = Vec::new();
    if let Some(d) = &p.drift {
        let d = if wide { d.clone() } else { d.replace("touched ", "").replace(" ago", " old").replace("helpers ", "").replace("helper ", "") };
        right.push(Span::styled(d, st(t.gold)));
    }
    if right.is_empty() {
        head.push(Span::raw(""));
    }
    let mut lines = vec![flush(head, right, width)];
    let indent = |l: Line<'static>| {
        let mut spans = vec![Span::raw("  ")];
        spans.extend(l.spans);
        fit(Line::from(spans), width)
    };
    let shed: Vec<Line<'static>> = std::iter::once(lines[0].clone()).chain(body.iter().skip(n_done).cloned().map(indent)).collect();
    lines.extend(body.into_iter().map(indent));
    let n = lines.len().min(4);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 180, fill: false, shed: Some(shed), hits: Vec::new() })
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
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 190, fill: false, shed: None, hits: Vec::new() })
}

fn agents(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    if vm.agents.is_empty() {
        return None;
    }
    let wide = width >= 80;
    let running = vm.agents.iter().filter(|a| a.running).count();
    let new = vm.agents.len() - running;
    let iw = width.saturating_sub(2);
    let mut run_lines = Vec::new();
    let mut new_lines = Vec::new();
    let shown: Vec<_> = vm.agents.iter().filter(|a| a.running).chain(vm.agents.iter().filter(|a| !a.running)).collect();
    for (k, a) in shown.iter().enumerate() {
        let last = k + 1 == shown.len();
        let branch = if last { "╰─" } else { "├─" };
        let indent = if last { "     " } else { "│    " };
        if a.running {
            let mut right = vec![Span::raw(" ")];
            if a.steps_total > 1 {
                right.push(Span::styled(format!("{}/{} ", a.steps_done, a.steps_total), st(t.dim)));
            }
            if wide {
                right.extend(a.timeline.iter().map(|on| if *on { Span::styled("━", st(t.accent)) } else { Span::styled("─", st(mix(t.dim, t.bg, 0.5))) }));
            }
            right.push(Span::styled(format!(" {}", ago(a.age_s)), st(t.dim)));
            if a.failures > 0 {
                right.push(Span::styled(format!(" ✗{}", a.failures), st(t.error)));
            }
            run_lines.push(flush(vec![Span::styled(branch, st(t.dim)), Span::styled(" ● ", st(t.accent)), Span::styled(clean(&a.name), st(t.fg).add_modifier(Modifier::BOLD))], right, iw));
            run_lines.push(fit(Line::from(vec![Span::styled(indent, st(t.dim)), Span::styled(clean(&a.detail), st(t.fg))]), iw));
        } else {
            let took = a.took_s.map(|x| format!(" · took {}", ago(x))).unwrap_or_default();
            let result = a.result.clone().unwrap_or_else(|| a.detail.clone());
            if wide {
                new_lines.push(flush(
                    vec![Span::styled(branch, st(t.dim)), Span::styled(" ✓ ", st(t.sage)), Span::styled(clean(&a.name), st(t.fg))],
                    vec![Span::styled(format!("new{took}"), st(t.sage))],
                    iw,
                ));
                // the result untruncated, on its own rows
                new_lines.extend(wrapped(Span::styled(indent, st(t.dim)), &result, st(t.fg), iw, 4));
            } else {
                new_lines.push(flush(
                    vec![Span::styled(branch, st(t.dim)), Span::styled(" ✓ ", st(t.sage)), Span::styled(format!("{} — {}", clean(&a.short), clean(&result)), st(t.fg))],
                    vec![Span::styled("new", st(t.sage))],
                    iw,
                ));
            }
        }
    }
    let mut right = vec![format!("{running} running")];
    if new > 0 {
        right.push(if wide { format!("{new} new result{}", if new == 1 { "" } else { "s" }) } else { format!("{new} new") });
    }
    if vm.agents_earlier > 0 {
        right.push(format!("{} earlier", vm.agents_earlier));
    }
    let right = right.join(" · ");
    let shed = (new > 0 && running > 0).then(|| section("AGENTS", &right, run_lines.clone(), width, t));
    let n_run = run_lines.len();
    let lines = section("AGENTS", &right, [run_lines, new_lines].concat(), width, t);
    let n = lines.len().min(1 + n_run.clamp(2, 6));
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 170, fill: false, shed, hits: Vec::new() })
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
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 120, fill: false, shed: None, hits: Vec::new() })
}

/// A path or link as short as it can be read: `~` for home, a link's host dropped to its path.
fn short_target(s: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() && let Some(rest) = s.strip_prefix(&home) {
        return format!("~{rest}");
    }
    s.to_string()
}

fn artifacts(vm: &ViewModel, width: usize, cx: &Cx, out: &mut Vec<Placement>) -> Option<Block> {
    if vm.artifacts.is_empty() {
        return None;
    }
    let t = cx.t;
    let wide = width >= 80;
    let iw = width.saturating_sub(2);
    let new = vm.artifacts.iter().filter(|g| g.new).count();
    let mut right = if new > 0 { format!("{} · {new} new", vm.artifacts.len()) } else { vm.artifacts.len().to_string() };
    if cx.ui.focused {
        right.push_str(if width >= 70 { "   click · ⏎ open · p preview · y copy · ? keys" } else { "   ⏎ open · p · y · ?" });
    }
    let kw = 8;
    let mut body: Vec<Line<'static>> = Vec::new();
    // each set's own row, for the digits drawn in its gutter while the pane is focused
    let mut set_rows: Vec<(usize, usize)> = Vec::new();
    // (body line, columns within the body, artifact); None columns: the whole row
    let mut hits: Vec<(usize, Option<Range<usize>>, HitTarget)> = Vec::new();
    let meta = |who: &str, age: f64, temporary: bool| -> Vec<Span<'static>> {
        let mut v = Vec::new();
        if temporary {
            v.push(Span::styled("tmp  ", st(t.gold)));
        }
        if wide {
            let who = if who.is_empty() { "main".to_string() } else { clean(who) };
            let who = if who.chars().count() > 14 { who.chars().take(13).collect::<String>() + "…" } else { who };
            v.push(Span::styled(format!("{who:<14}"), st(t.dim)));
        }
        v.push(Span::styled(format!(" {:>5}", ago(age)), st(t.dim)));
        v
    };
    const ROWS: usize = 8;
    for (gi, g) in vm.artifacts.iter().enumerate() {
        if body.len() >= ROWS {
            body.push(Line::from(Span::styled(format!("… {} more", vm.artifacts.len() - gi), st(t.dim))));
            break;
        }
        let dot = if g.new { Span::styled("• ", st(t.accent).add_modifier(Modifier::BOLD)) } else { Span::raw("  ") };
        let set = g.items.len() > 1 || g.title.is_some();
        if set {
            let name = g.title.clone().unwrap_or_else(|| g.name.replace('_', " "));
            let what = format!("  {} {}", g.items.len(), if g.items.iter().all(|i| i.kind == "picture") { "pictures" } else { "items" });
            hits.push((body.len(), None, HitTarget { group: gi, item: None }));
            set_rows.push((body.len(), gi));
            body.push(flush(
                vec![dot, Span::styled(format!("{:<kw$}", "set"), st(t.dim)), Span::styled(clean(&name), st(t.fg).add_modifier(Modifier::BOLD)), Span::styled(what, st(t.dim))],
                meta(&g.who, g.age_s, g.temporary),
                iw,
            ));
            // a new set of pictures (options to pick from) is drawn; an older one is listed
            let pics: Vec<crate::viewmodel::Picture> = g.items.iter().filter_map(|i| i.picture.clone()).collect();
            // an older set is its one line, unless a question about it is still up: its
            // pictures were seen; a click on it turns that round
            let open = !cx.ui.closed.contains(&g.name) && (g.new || g.asked || g.pinned || cx.ui.open.contains(&g.name));
            if open && gi < 3 && !pics.is_empty() && pics.len() == g.items.len() {
                let p = crate::viewmodel::Panel { id: format!("artifact/{}", g.name), kind: crate::panel::Kind::Image, images: pics, rows: Some(cx.height / 4), ..Default::default() };
                let (lines, at) = panels::image_cells(&p, iw.saturating_sub(4), cx, out);
                let base = body.len();
                hits.extend(at.into_iter().map(|(r, cols, k)| (base + r, Some(cols.start + 4..cols.end + 4), HitTarget { group: gi, item: Some(k) })));
                body.extend(lines.into_iter().map(|l| {
                    let mut s = vec![Span::raw("    ")];
                    s.extend(l.spans);
                    Line::from(s)
                }));
            } else if open {
                for (k, i) in g.items.iter().enumerate() {
                    let label = if i.name.is_empty() || i.target.ends_with(&i.name) { String::new() } else { format!("{}  ", clean(&i.name)) };
                    hits.push((body.len(), None, HitTarget { group: gi, item: Some(k) }));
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
        hits.push((body.len(), None, HitTarget { group: gi, item: Some(0) }));
        set_rows.push((body.len(), gi));
        body.push(flush(left, meta(&g.who, g.age_s, g.temporary), iw));
    }
    let mut lines = section("ARTIFACTS", &right, body, width, t);
    // while focused, the gutter numbers each set (1–9 open it) and points at the cursor's
    if cx.ui.focused {
        for (r, gi) in &set_rows {
            let here = cx.ui.cursor.is_some_and(|c| c.group == *gi);
            let digit = if *gi < 9 { char::from(b'1' + *gi as u8) } else { ' ' };
            if let Some(first) = lines.get_mut(r + 1).and_then(|l| l.spans.first_mut()) {
                *first = Span::styled(format!("{}{digit}", if here { '▸' } else { ' ' }), st(if here { t.accent } else { t.dim }));
            }
        }
    }
    // what the last action did, right under the title, so a short pane keeps it
    let said = cx.ui.footer.as_ref().map(|f| fit(Line::from(vec![Span::raw("  "), Span::styled(clean(f), st(t.gold))]), width));
    let top = 1 + usize::from(said.is_some());
    if let Some(l) = &said {
        lines.insert(1, l.clone());
    }
    let shed = Some([vec![lines[0].clone()], said.into_iter().collect(), vec![Line::default()]].concat());
    // the section's title is line 0 and indents the body by two columns
    let hits = hits.into_iter().map(|(r, cols, h)| (r + top, cols.map_or(0..width, |c| (c.start + 2).min(width)..(c.end + 2).min(width)), h)).collect();
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: top, keep: 110, fill: false, shed, hits })
}

/// Rows "since you looked" scrolls through: the new ones, a divider, the older ones.
pub fn since_len(vm: &ViewModel) -> usize {
    vm.since.len() + vm.older.len() + usize::from(divider_before_older(vm))
}

fn divider_before_older(vm: &ViewModel) -> bool {
    vm.older.first().is_some_and(|r| r.kind != "divider")
}

/// Since you looked, from `scroll`, at most `limit` rows: only what can be on screen is drawn.
fn since(vm: &ViewModel, scroll: usize, limit: usize, width: usize, t: &Theme) -> Block {
    let total = since_len(vm);
    let start = scroll.min(total.saturating_sub(1));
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
    let right = if vm.since.is_empty() { "nothing new".to_string() } else { vm.since.len().to_string() };
    let mut lines = vec![fit(
        Line::from(vec![
            Span::styled("▌ ", st(t.accent)),
            Span::styled("SINCE YOU LOOKED", st(t.fg).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {right}"), st(t.dim)),
            Span::styled(if total > limit { "  j/k" } else { "" }, st(mix(t.dim, t.bg, 0.4))),
        ]),
        width,
    )];
    lines.extend(rows);
    Block { lines, min: 2, keep: 90, fill: true, shed: None, hits: Vec::new() }
}

struct Cx<'a> {
    t: &'a Theme,
    ui: &'a Ui,
    gfx: &'a dyn Graphics,
    height: usize,
}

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
    let cx = Cx { t, ui, gfx, height };
    let mut placements: Vec<Placement> = Vec::new();
    let hidden = |n: &str| vm.layout.hide.iter().any(|h| h == n);
    // any named block, at any width
    let block_for = |name: &str, width: usize, out: &mut Vec<Placement>| -> Option<Block> {
        match name {
            "now" => Some(now_card(vm, width, t)),
            "progress" => progress(vm, width, t),
            "watch" => watch(vm, width, t),
            "plan" => plan(vm, width, t),
            "investigation" => investigation(vm, width, t),
            "agents" => agents(vm, width, t),
            "notes" => extras(vm, width, t),
            "artifacts" => artifacts(vm, width, &cx, out),
            "activity" | "history" | "since" => None,
            id => vm.panels.iter().find(|p| p.id == id).map(|p| panel(p, width, &cx, out)),
        }
    };
    let mut blocks = vec![header(vm, frame, width, t)];
    blocks.extend(ask(vm, width, t));
    let now_placed = vm.layout.show.iter().any(|n| n == "now");
    // a column may stack several blocks: `now+plan`
    let stack_for = |col: &str, width: usize, out: &mut Vec<Placement>| -> Option<Block> {
        let mut parts = col.split('+').filter(|n| !matches!(*n, "history" | "since" | "activity")).filter_map(|n| block_for(n, width, out));
        let mut first = parts.next()?;
        for b in parts {
            first.keep = first.keep.max(b.keep);
            first.min = first.lines.len() + b.min;
            let at = first.lines.len();
            first.hits.extend(b.hits.into_iter().map(|(r, c, h)| (r + at, c, h)));
            first.lines.extend(b.lines);
        }
        Some(first)
    };
    if !now_placed {
        blocks.push(now_card(vm, width, t));
        blocks.push(Block { lines: vec![Line::default()], min: 0, keep: 60, fill: false, shed: None, hits: Vec::new() });
    }
    for row in &vm.layout.rows {
        let names: Vec<&String> = row.iter().filter(|n| !matches!(n.as_str(), "history" | "since" | "activity")).collect();
        // columns under 16 cells are no use: stack them instead
        let gap = 1;
        let fits = names.len() > 1 && width >= names.len() * 16 + gap * (names.len() - 1);
        if names.len() > 1 && !fits {
            for name in &names {
                if let Some(mut b) = stack_for(name, width, &mut placements) {
                    b.keep = b.keep.max(230);
                    blocks.push(b);
                }
            }
            continue;
        }
        if names.len() == 1 {
            if let Some(mut b) = stack_for(names[0], width, &mut placements) {
                b.keep = b.keep.max(230);
                blocks.push(b);
            }
        } else if names.len() > 1 {
            let n = names.len();
            let cw = width.saturating_sub(gap * (n - 1)) / n;
            let mut cols = Vec::new();
            let mut hits = Vec::new();
            let mut keep = 230;
            for (k, name) in names.iter().enumerate() {
                // the last column takes the rounding remainder
                let wk = if k + 1 == n { width.saturating_sub((cw + gap) * (n - 1)) } else { cw };
                if let Some(mut b) = stack_for(name, wk, &mut placements) {
                    keep = keep.max(b.keep);
                    while b.lines.last().is_some_and(|l| line_width(l) == 0) {
                        b.lines.pop();
                    }
                    b.trim_hits();
                    let x = k * (cw + gap);
                    hits.extend(b.hits.into_iter().map(|(r, c, h)| (r, x + c.start.min(wk)..x + c.end.min(wk), h)));
                    cols.push((b.lines, wk));
                }
            }
            let mut lines = join(cols, gap);
            let min = lines.len();
            lines.push(Line::default());
            blocks.push(Block { lines, min, keep, fill: false, shed: None, hits });
        }
    }
    let placed: Vec<&String> = vm.layout.show.iter().collect();
    for p in &vm.panels {
        if !placed.contains(&&p.id) && !hidden(&p.id) {
            blocks.push(panel(p, width, &cx, &mut placements));
        }
    }
    for name in ["progress", "watch", "plan", "investigation", "agents", "notes", "artifacts"] {
        if !placed.iter().any(|n| *n == name) && !hidden(name)
            && let Some(b) = block_for(name, width, &mut placements)
        {
            blocks.push(b);
        }
    }
    if !hidden("since") {
        blocks.push(since(vm, scroll, height, width, t));
    }

    let total = |bs: &[Block]| bs.iter().filter(|b| !b.fill).map(|b| b.lines.len()).sum::<usize>();
    let fill_min: usize = blocks.iter().filter(|b| b.fill).map(|b| b.min).sum();
    let budget = height.saturating_sub(fill_min);
    let mut order: Vec<usize> = (0..blocks.len()).filter(|i| !blocks[*i].fill).collect();
    order.sort_by_key(|i| blocks[*i].keep);
    // first drop the blank spacer lines, then shed (whole steps), then shrink sections,
    // then drop them
    for &i in &order {
        if total(&blocks) <= budget {
            break;
        }
        let b = &mut blocks[i];
        if b.lines.len() > 1 && b.lines.last().is_some_and(|l| line_width(l) == 0) {
            b.lines.pop();
            b.trim_hits();
        }
    }
    for &i in &order {
        if total(&blocks) <= budget {
            break;
        }
        if let Some(shed) = blocks[i].shed.take()
            && shed.len() < blocks[i].lines.len()
        {
            blocks[i].min = blocks[i].min.min(shed.len());
            blocks[i].lines = shed;
            // what it sheds to is a count line: nothing to click
            blocks[i].hits.clear();
        }
    }
    for &i in &order {
        if total(&blocks) <= budget {
            break;
        }
        let over = total(&blocks) - budget;
        let b = &mut blocks[i];
        let can = b.lines.len().saturating_sub(b.min.max(1));
        let cut = can.min(over);
        if cut > 0 {
            let keep = b.lines.len() - cut;
            let is_card = b.lines.last().is_some_and(|l| l.spans.first().is_some_and(|s| s.content.starts_with('╰')));
            let tail = if is_card { b.lines.pop() } else { None };
            b.lines.truncate(keep.saturating_sub(if is_card { 1 } else { 0 }).max(1));
            b.trim_hits();
            if let Some(tl) = tail {
                b.lines.push(tl);
            }
        }
    }
    for &i in &order {
        if total(&blocks) <= budget {
            break;
        }
        if blocks[i].keep < 200 {
            blocks[i].lines.clear();
            blocks[i].hits.clear();
        }
    }
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut hits: Vec<Hit> = Vec::new();
    for b in blocks {
        let at = out.len();
        hits.extend(b.hits.into_iter().filter(|h| at + h.0 < height && h.1.start < width.min(h.1.end)).map(|(r, c, target)| Hit {
            row: (at + r) as u16,
            cols: c.start as u16..c.end.min(width) as u16,
            target,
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
    // only pictures still whole on screen after shrinking; a cut one would be torn,
    // so its rows give way to a one-line stand-in
    let id_of = |s: &Span| gfx.placement_of(s);
    let mut rows_seen: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for l in &out {
        for id in l.spans.iter().filter_map(id_of).collect::<std::collections::HashSet<_>>() {
            *rows_seen.entry(id).or_default() += 1;
        }
    }
    placements.dedup_by_key(|p| p.id);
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
                            let msg: String = "▣ taller pane needed".chars().take(n).collect();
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
    Frame { lines: out, placements, hits }
}

/// Draw the keyboard's cursor: the first row of its target reversed.
pub fn mark_cursor(buf: &mut Buffer, hits: &[Hit], cursor: Option<HitTarget>) {
    let Some(h) = cursor.and_then(|c| hits.iter().find(|h| h.target == c)) else { return };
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
        for scroll in [0, 7, 38, 39, 40, 41, 50, 55, 70] {
            let v = ViewState { now: 9000.0, scroll, previous: Some(prev.clone()), ..Default::default() };
            let first = want[scroll.min(want.len() - 1)].clone();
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
        assert!(out[i + 1].contains("└ 10 bugs: 5 missed gates"), "{out:#?}");
        let r = out.iter().find(|l| l.contains("▶ Bug hunt: sheet viewer")).unwrap();
        assert!(r.contains("helper · 1/5 · 1m"), "{r}");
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
    fn since_section_empties_after_seen() {
        let s = redesign();
        let out = text(&view_lines(&crate::viewmodel::build(&s, &ViewState { now: 120.0, ..Default::default() }), 0, 0, 100, 60, &Theme::default()));
        let h = out.iter().position(|l| l.starts_with("▌ SINCE YOU LOOKED")).unwrap();
        assert!(out[h + 1..].iter().any(|l| l.contains("Merge branch 'size-phone' (45d97ae)")), "{out:#?}");
        assert!(out[h + 1..].iter().any(|l| l.contains("Bug hunt: test infra and builds: 10 bugs")), "{out:#?}");
        let vm = crate::viewmodel::build(&s, &ViewState { now: 120.0, seen_at: Some(115.0), ..Default::default() });
        let out = text(&view_lines(&vm, 0, 0, 100, 60, &Theme::default()));
        let h = out.iter().position(|l| l.starts_with("▌ SINCE YOU LOOKED")).unwrap();
        assert!(out[h].contains("nothing new"), "{}", out[h]);
        assert!(out[h + 1].contains("earlier"), "{out:#?}");
    }

    #[test]
    fn short_pane_shrinks_in_order() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let tall = text(&view_lines(&vm, 0, 0, 100, 60, &Theme::default()));
        assert!(tall.iter().any(|l| l.contains("desktop cuts merged")), "{tall:#?}");
        let out = text(&view_lines(&vm, 0, 0, 100, 26, &Theme::default()));
        let has = |p: &str| out.iter().any(|l| l.contains(p));
        // the now card, the open plan items and the running helper stay
        assert!(has("Fixing the library bugs") && has("Ranked list for you") && has("Bug hunt: sheet viewer changes"), "{out:#?}");
        // since you looked gives way first, then Artifacts shrinks to its count line
        assert!(has("ARTIFACTS") && !has("RANKED.md"), "{out:#?}");
        // then the finished helpers, then the done items
        let out = text(&view_lines(&vm, 0, 0, 100, 19, &Theme::default()));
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
        assert!(out.iter().any(|l| l.contains("⧗ Download remaining 17  running 37s")), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("◉ download")));
        assert!(out.iter().any(|l| l.contains("41%")));
        assert!(out.iter().any(|l| l.starts_with("▌ PLAN")));
        assert!(out.iter().any(|l| l.starts_with("▌ AGENTS") && l.contains("1 running")));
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
    /// The words a hit's row must show: a set's title, an item's file name or hash.
    fn shown_for(vm: &ViewModel, t: HitTarget) -> String {
        let g = &vm.artifacts[t.group];
        match t.item {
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
        assert!(f.hits.iter().any(|h| h.target.item.is_none()), "the set's own row: {:?}", f.hits);
        let targets: Vec<HitTarget> = f.hits.iter().map(|h| h.target).collect();
        let n_items: usize = vm.artifacts.iter().map(|g| if g.items.len() > 1 || g.title.is_some() { g.items.len() + 1 } else { 1 }).sum();
        assert_eq!(targets.len(), n_items, "{:?}", f.hits);
        for h in &f.hits {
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
            for h in &f.hits {
                assert!((h.row as usize) < height);
                let row = cells_text(&b, h);
                assert!(row.contains(&shown_for(&vm, h.target)), "height {height}, {h:?}: {row:?}");
            }
            shed |= f.hits.is_empty() && text(&f.lines).iter().any(|l| l.starts_with("▌ ARTIFACTS"));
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
        assert!(!f.hits.is_empty());
        for h in &f.hits {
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
            assert_eq!(hit_at(&f.hits, x, y), Some(HitTarget { group: 0, item: Some(want) }), "picture {k}");
        }
        // the three are side by side: their targets don't overlap
        let pics: Vec<&Hit> = f.hits.iter().filter(|h| h.target.item.is_some()).collect();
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
        assert!(!t[at + 1].starts_with(" 1"), "no digits unfocused: {:?}", t[at + 1]);
        let focused = Ui { focused: true, ..Default::default() };
        let (t, at, hits2) = rows(&focused, 60);
        assert_eq!(hits, hits2, "digits move no target");
        // one digit per set, in drawing order
        let digits: Vec<char> = t[at + 1..].iter().take_while(|l| !l.is_empty()).filter_map(|l| l.chars().nth(1).filter(char::is_ascii_digit)).collect();
        assert_eq!(digits, ['1', '2', '3'], "{t:#?}");
        assert!(t[at].contains("⏎ open"), "the keys, while focused: {}", t[at]);
        // the cursor's set is marked
        let cur = Ui { focused: true, cursor: Some(HitTarget { group: 1, item: Some(0) }), ..Default::default() };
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
        let n = |ui: &Ui| frame(&vm, ui, 0, 0, 100, 60, &Theme::default(), &TextOnly).hits.iter().filter(|h| h.target.group == gi).count();
        assert_eq!(n(&Ui::default()), 1);
        let open = Ui { open: vec![vm.artifacts[gi].name.clone()], ..Default::default() };
        assert_eq!(n(&open), 4, "the set's row and its 3 items");
        // a new set is open; closed by hand, it is its one line
        let vm2 = crate::viewmodel::build(&s, &ViewState { now: 120.0, ..Default::default() });
        let closed = Ui { closed: vec![vm.artifacts[gi].name.clone()], ..Default::default() };
        let n2 = frame(&vm2, &closed, 0, 0, 100, 60, &Theme::default(), &TextOnly).hits.iter().filter(|h| h.target.group == gi).count();
        assert_eq!(n2, 1);
    }

    #[test]
    fn the_cursor_is_drawn_reversed_on_its_first_row() {
        let vm = crate::viewmodel::build(&redesign(), &ViewState { now: 120.0, ..Default::default() });
        let target = HitTarget { group: 1, item: Some(0) };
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
