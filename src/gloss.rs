//! The "gloss" look: the same view model as `render`, laid out in the visual
//! language of Charm's Lip Gloss: a status pill, rounded cards, a gradient
//! progress bar, accent-ruled section titles, generous padding.

use crate::render::{Theme, ago, clean, fit, line_width, sparkline, w, wrap};
use crate::kitty::Gfx;
use crate::viewmodel::{Cmd, ViewModel};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

struct Block {
    lines: Vec<Line<'static>>,
    /// Lines that must stay (a card's borders count).
    min: usize,
    /// Lower is dropped first when space is short.
    keep: u8,
    fill: bool,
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
    let right = match (h.quiet_s, h.last_post_age_s) {
        (Some(q), _) => Span::styled(format!("quiet {}", ago(q)), st(t.gold)),
        (None, Some(p)) => Span::styled(format!("posted {} ago", ago(p)), st(t.dim)),
        (None, None) => Span::styled("no status yet", st(t.dim)),
    };
    let rw = w(&right.content);
    let left = fit(Line::from(left), width.saturating_sub(rw + 1));
    let mut spans = left.spans.clone();
    let pad = width.saturating_sub(line_width(&left) + rw);
    if width > rw + 12 {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(right);
    }
    Block { lines: vec![Line::from(spans), Line::default()], min: 1, keep: 255, fill: false }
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
    let lines = card("? needs you", "", body, width, t.gold, Style::default().fg(t.bg).bg(t.gold).add_modifier(Modifier::BOLD));
    let n = lines.len();
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 250, fill: false })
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
    } else if let Some(c) = &vm.latest {
        body.push(cmd_line(if c.ok { "  ↳" } else { "  ✗" }, c, "", t));
    }
    if let Some(why) = &vm.why {
        body.extend(wrapped(Span::styled("  because ", st(t.dim)), why, st(t.dim), inner, 2));
    }
    if let Some(c) = &vm.confidence {
        body.extend(wrapped(Span::styled("  sure? ", st(t.dim)), c, st(t.dim), inner, 1));
    }
    if let Some(n) = &vm.next {
        body.extend(wrapped(Span::styled("  next → ", st(t.accent)), n, st(t.fg), inner, 2));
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
    if body.is_empty() {
        body.push(Line::from(Span::styled(vm.hint.clone().unwrap_or_default(), st(t.dim))));
    }
    let lines = card("now", "", body, width, t.dim, st(t.dim));
    Block { min: lines.len().min(5), lines, keep: 240, fill: false }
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
            if let Some(s) = p.stale_s {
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
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 220, fill: false })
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
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 210, fill: false })
}

fn plan(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let p = vm.plan.as_ref()?;
    let mut body = Vec::new();
    let done: Vec<_> = p.items.iter().filter(|i| i.mark == "done").collect();
    if let Some(last) = done.last() {
        let text = if done.len() == 1 { clean(&last.text) } else { format!("{} done · last: {}", done.len(), clean(&last.text)) };
        body.push(Line::from(vec![Span::styled("✓ ", st(t.sage)), Span::styled(text, st(t.dim))]));
    }
    for i in p.items.iter().filter(|i| i.mark != "done") {
        let (g, gs, ts) = match i.mark.as_str() {
            "doing" => ("▶ ", st(t.accent).add_modifier(Modifier::BOLD), st(t.fg).add_modifier(Modifier::BOLD)),
            "blocked" => ("■ ", st(t.error), st(t.fg)),
            "waiting" => ("? ", st(t.gold), st(t.gold)),
            "failed" => ("✗ ", st(t.error), st(t.fg)),
            _ => ("○ ", st(t.dim), st(t.fg)),
        };
        body.extend(wrapped(Span::styled(g, gs), &i.text, ts, width.saturating_sub(2), if i.mark == "doing" { 2 } else { 1 }));
    }
    // a thin completion meter in the title
    let cells = p.total.clamp(1, 12);
    let filled = p.done * cells / p.total.max(1);
    let meter: String = (0..cells).map(|k| if k < filled { '▰' } else { '▱' }).collect();
    let title = if p.from_todos { "PLAN · todo list" } else { "PLAN" };
    let lines = section(title, &format!("{meter} {}/{}", p.done, p.total), body, width, t);
    let n = lines.len().min(4);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 180, fill: false })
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
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 190, fill: false })
}

fn agents(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    if vm.agents.is_empty() {
        return None;
    }
    let running = vm.agents.iter().filter(|a| a.running).count();
    let finished = vm.agents.len() - running;
    let mut body = Vec::new();
    let shown: Vec<_> = vm.agents.iter().filter(|a| a.running).chain(vm.agents.iter().filter(|a| !a.running).take(3)).collect();
    let iw = width.saturating_sub(2);
    for (k, a) in shown.iter().enumerate() {
        let last = k + 1 == shown.len() && finished <= 3;
        let branch = if last { "╰─" } else { "├─" };
        if a.running {
            let tl: Vec<Span<'static>> = a.timeline.iter().map(|on| if *on { Span::styled("━", st(t.accent)) } else { Span::styled("─", st(mix(t.dim, t.bg, 0.5))) }).collect();
            let mut right = vec![Span::raw(" ")];
            if a.steps_total > 1 {
                right.push(Span::styled(format!("{}/{} ", a.steps_done, a.steps_total), st(t.dim)));
            }
            right.extend(tl);
            right.push(Span::styled(format!(" {}", ago(a.age_s)), st(t.dim)));
            if a.failures > 0 {
                right.push(Span::styled(format!(" ✗{}", a.failures), st(t.error)));
            }
            let rw: usize = right.iter().map(|s| w(&s.content)).sum();
            let left = fit(
                Line::from(vec![Span::styled(branch, st(t.dim)), Span::styled(" ● ", st(t.accent)), Span::styled(clean(&a.name), st(t.fg).add_modifier(Modifier::BOLD))]),
                iw.saturating_sub(rw),
            );
            let pad = iw.saturating_sub(line_width(&left) + rw);
            let mut spans = left.spans;
            spans.push(Span::raw(" ".repeat(pad)));
            spans.extend(right);
            body.push(Line::from(spans));
            let indent = if last { "     " } else { "│    " };
            body.push(fit(Line::from(vec![Span::styled(indent, st(t.dim)), Span::styled(clean(&a.detail), st(t.fg))]), iw));
        } else {
            let took = a.took_s.map(|x| format!("  {}", ago(x))).unwrap_or_default();
            body.push(fit(
                Line::from(vec![
                    Span::styled(branch, st(t.dim)),
                    Span::styled(" ✓ ", st(t.sage)),
                    Span::styled(clean(&a.short), st(t.dim)),
                    Span::styled(format!("  {}", clean(&a.detail)), st(mix(t.dim, t.bg, 0.25))),
                    Span::styled(took, st(t.dim)),
                ]),
                iw,
            ));
        }
    }
    if finished > 3 {
        body.push(Line::from(Span::styled(format!("╰─ ✓ {} more finished", finished - 3), st(t.dim))));
    }
    let lines = section("AGENTS", &format!("{running} running · {finished} done"), body, width, t);
    let n = lines.len().min(1 + 2 * running.clamp(1, 3));
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 170, fill: false })
}

fn extras(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let iw = width.saturating_sub(2);
    let mut body = Vec::new();
    for c in &vm.calls {
        body.extend(wrapped(Span::styled("◆ ", st(t.gold)), c, st(t.fg), iw, 2));
    }
    for p in &vm.plots {
        let shown = if p.caption.is_empty() { p.path.clone() } else { p.caption.clone() };
        body.push(Line::from(vec![
            Span::styled("▣ ", st(t.accent)),
            Span::styled(clean(&shown), st(t.fg)),
            Span::styled(if p.caption.is_empty() { String::new() } else { format!("  {}", clean(&p.path)) }, st(t.dim)),
        ]));
    }
    if !vm.facts.is_empty() {
        body.extend(wrapped(Span::raw(""), &vm.facts.join("  ·  "), st(t.dim), iw, 2));
    }
    if body.is_empty() {
        return None;
    }
    let lines = section("NOTES", "", body, width, t);
    let n = lines.len().min(3);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 120, fill: false })
}

fn activity(vm: &ViewModel, width: usize, t: &Theme) -> Option<Block> {
    let a = vm.activity.as_ref()?;
    let spark: Vec<Span<'static>> = sparkline(&a.buckets.iter().map(|c| *c as f64).collect::<Vec<_>>())
        .chars()
        .enumerate()
        .map(|(i, c)| Span::styled(c.to_string(), st(mix(t.dim, t.accent, i as f64 / 19.0))))
        .collect();
    let mut head = spark;
    head.push(Span::styled(format!("  {} calls · {}", a.calls, ago(a.bucket_s * 20.0)), st(t.dim)));
    if a.failures > 0 {
        head.push(Span::styled(format!("  ✗ {}", a.failures), st(t.error)));
    }
    let mut body = vec![Line::from(head)];
    for c in a.recent.iter().take(3) {
        let who = if c.who.is_empty() { String::new() } else { format!("{} › ", c.who) };
        body.push(Line::from(vec![
            Span::styled(format!("{:>4}  ", ago(c.age_s)), st(t.dim)),
            Span::styled(if c.ok { "" } else { "✗ " }, st(t.error)),
            Span::styled(clean(&who), st(t.dim)),
            Span::styled(clean(&c.summary), if c.ok { st(t.fg) } else { st(t.error) }),
        ]));
    }
    let lines = section("ACTIVITY", "", body, width, t);
    Some(Block { lines: [lines, vec![Line::default()]].concat(), min: 2, keep: 100, fill: false })
}

fn history(vm: &ViewModel, scroll: usize, width: usize, t: &Theme) -> Block {
    let mut all = Vec::new();
    for h in &vm.history {
        let base = match h.kind.as_str() {
            "failure" => t.error,
            "ask" => t.gold,
            "note" | "phase" | "state" => t.fg,
            _ => t.dim,
        };
        let mut style = st(if h.unseen { base } else { t.dim });
        if h.flash {
            style = style.add_modifier(Modifier::REVERSED);
        }
        let who = if h.who.is_empty() { String::new() } else { format!("{} › ", h.who) };
        all.push(fit(
            Line::from(vec![
                Span::styled(if h.unseen { "• " } else { "  " }, st(t.accent).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:>4}  ", ago(h.age_s)), st(t.dim)),
                Span::styled(clean(&who), st(t.dim)),
                Span::styled(clean(&h.text), style),
            ]),
            width,
        ));
    }
    if !vm.previous_history.is_empty() {
        all.push(fit(Line::from(Span::styled("  ┄┄ earlier conversation ┄┄", st(t.dim))), width));
        for h in &vm.previous_history {
            all.push(fit(Line::from(vec![Span::raw("  "), Span::styled(format!("{:>4}  {}", ago(h.age_s), clean(&h.text)), st(t.dim))]), width));
        }
    }
    let start = scroll.min(all.len().saturating_sub(1));
    let mut lines = vec![fit(
        Line::from(vec![Span::styled("▌ ", st(t.dim)), Span::styled("HISTORY", st(t.dim).add_modifier(Modifier::BOLD)), Span::styled("  j/k", st(mix(t.dim, t.bg, 0.4)))]),
        width,
    )];
    lines.extend(all.into_iter().skip(start));
    Block { lines, min: 3, keep: 90, fill: true }
}

/// Where a picture goes: kitty is told to read `path` into image `id`, `cols`×`rows` cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub id: u32,
    pub path: String,
    pub cols: usize,
    pub rows: usize,
}

struct Cx<'a> {
    t: &'a Theme,
    gfx: Gfx,
    height: usize,
}

fn palette(t: &Theme) -> [Color; 5] {
    [t.accent, t.gold, t.sage, t.error, t.fg]
}

fn mark_glyph(l: &str, t: &Theme) -> (&'static str, Style, String) {
    let item = crate::format::plan_item(l);
    let (g, gs) = match item.mark {
        crate::format::Mark::Done => ("✓ ", st(t.sage)),
        crate::format::Mark::Failed => ("✗ ", st(t.error)),
        crate::format::Mark::Doing => ("▶ ", st(t.accent)),
        crate::format::Mark::Blocked => ("■ ", st(t.error)),
        crate::format::Mark::Waiting => ("? ", st(t.gold)),
        crate::format::Mark::Todo if l.trim_start().starts_with('[') => ("○ ", st(t.dim)),
        _ => ("· ", st(t.dim)),
    };
    (g, gs, item.text)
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

/// Braille line chart: each cell is 2×4 dots; one colour per series.
fn chart_lines(p: &crate::viewmodel::Panel, iw: usize, rows: usize, t: &Theme) -> Vec<Line<'static>> {
    let series: Vec<(&str, Vec<f64>)> = p.series.iter().map(|s| (s.name.as_str(), s.points.clone())).filter(|(_, v)| !v.is_empty()).collect();
    if series.is_empty() {
        return vec![Line::from(Span::styled("no points yet", st(t.dim)))];
    }
    let labels = |x: f64| crate::render::sparkline_label(x);
    let gutter = series.iter().flat_map(|(_, v)| v.iter()).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
    let (mut lo, mut hi) = gutter;
    let gw = labels(hi).chars().count().max(labels(lo).chars().count()) + 1;
    let cw = iw.saturating_sub(gw).max(4);
    let (dx, dy) = (cw * 2, rows * 4);
    // only what fits: the newest points
    let vis: Vec<(&str, Vec<f64>)> = series.iter().map(|(n, v)| (*n, v[v.len().saturating_sub(dx)..].to_vec())).collect();
    lo = vis.iter().flat_map(|(_, v)| v.iter()).fold(f64::INFINITY, |a, x| a.min(*x));
    hi = vis.iter().flat_map(|(_, v)| v.iter()).fold(f64::NEG_INFINITY, |a, x| a.max(*x));
    if hi - lo < 1e-12 {
        let pad = if hi.abs() > 1e-9 { hi.abs() * 0.1 } else { 1.0 };
        lo -= pad;
        hi += pad;
    }
    let mut cells = vec![vec![(0u8, 0usize); cw]; rows];
    const BIT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
    let mut dot = |x: usize, y: usize, si: usize| {
        let (cx, cy) = (x / 2, y / 4);
        if cy < rows && cx < cw {
            cells[cy][cx].0 |= BIT[y % 4][x % 2];
            cells[cy][cx].1 = si;
        }
    };
    for (si, (_, v)) in vis.iter().enumerate() {
        let n = v.len();
        let pos = |i: usize| -> (usize, usize) {
            let x = if n <= 1 { dx - 1 } else { i * (dx - 1) / (n - 1) };
            let y = (((hi - v[i]) / (hi - lo)) * (dy - 1) as f64).round().clamp(0.0, (dy - 1) as f64) as usize;
            (x, y)
        };
        let mut prev: Option<(usize, usize)> = None;
        for i in 0..n {
            let (x, y) = pos(i);
            if let Some((px, py)) = prev {
                for xx in px..=x {
                    let f = if x == px { 1.0 } else { (xx - px) as f64 / (x - px) as f64 };
                    let yy = (py as f64 + (y as f64 - py as f64) * f).round() as usize;
                    let ylo = if xx == x { yy.min(y) } else { yy };
                    let yhi = if xx == x { yy.max(y) } else { yy };
                    for y2 in ylo..=yhi {
                        dot(xx, y2, si);
                    }
                }
                // vertical join where the line jumps within one column
                for y2 in py.min(y)..=py.max(y) {
                    if x == px {
                        dot(x, y2, si);
                    }
                }
            } else {
                dot(x, y, si);
            }
            prev = Some((x, y));
        }
    }
    let pal = palette(t);
    let mut out = Vec::new();
    for (r, row) in cells.iter().enumerate() {
        let label = if r == 0 { labels(hi) } else if r + 1 == rows { labels(lo) } else { String::new() };
        let mut spans = vec![Span::styled(format!("{label:>w$} ", w = gw - 1), st(t.dim))];
        for (bits, si) in row {
            let c = char::from_u32(0x2800 + *bits as u32).unwrap_or(' ');
            spans.push(Span::styled(if *bits == 0 { " ".to_string() } else { c.to_string() }, st(pal[*si % pal.len()])));
        }
        out.push(Line::from(spans));
    }
    let mut legend = vec![Span::raw(" ".repeat(gw))];
    for (si, (name, v)) in series.iter().enumerate() {
        let last = v.last().copied().unwrap_or(0.0);
        let first = v.first().copied().unwrap_or(0.0);
        let trend = if last < first { "↓" } else if last > first { "↑" } else { "→" };
        if si > 0 {
            legend.push(Span::raw("  "));
        }
        legend.push(Span::styled("━ ", st(pal[si % pal.len()])));
        if !name.is_empty() {
            legend.push(Span::styled(format!("{name} "), st(t.dim)));
        }
        legend.push(Span::styled(labels(last), st(t.fg).add_modifier(Modifier::BOLD)));
        legend.push(Span::styled(format!(" {trend}"), st(t.dim)));
    }
    let n = series.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    legend.push(Span::styled(format!("  · {n} pts"), st(mix(t.dim, t.bg, 0.3))));
    out.push(Line::from(legend));
    out
}

/// `name 40%`, `name 3/10`, `name 0.4` → (name, fraction, shown value).
fn bar_item(l: &str) -> (String, Option<f64>, String) {
    let l = l.trim();
    let (name, last) = match l.rsplit_once(char::is_whitespace) {
        Some((n, v)) => (n.trim().trim_end_matches(':').to_string(), v.to_string()),
        None => (String::new(), l.to_string()),
    };
    let frac = if let Some(p) = last.strip_suffix('%') {
        p.parse::<f64>().ok().map(|x| x / 100.0)
    } else if let Some((a, b)) = last.split_once('/') {
        match (a.parse::<f64>(), b.parse::<f64>()) {
            (Ok(a), Ok(b)) if b > 0.0 => Some(a / b),
            _ => None,
        }
    } else {
        last.parse::<f64>().ok().filter(|x| (0.0..=1.0).contains(x))
    };
    match frac {
        Some(f) => (name, Some(f.clamp(0.0, 1.0)), last),
        None => (l.to_string(), None, String::new()),
    }
}

fn bars_lines(p: &crate::viewmodel::Panel, iw: usize, t: &Theme) -> Vec<Line<'static>> {
    let items: Vec<(String, Option<f64>, String)> = split_items(&p.lines).iter().map(|l| bar_item(l)).collect();
    let nw = items.iter().map(|(n, _, _)| w(n)).max().unwrap_or(0).min(iw / 3);
    let vw = items.iter().map(|(_, _, v)| w(v)).max().unwrap_or(0);
    let bw = iw.saturating_sub(nw + vw + 2).max(4);
    items
        .into_iter()
        .map(|(name, frac, val)| {
            let Some(f) = frac else { return Line::from(Span::styled(name, st(t.fg))) };
            let filled = ((bw as f64) * f).round() as usize;
            let mut spans = vec![Span::styled(format!("{:<nw$} ", fit(Line::from(name), nw).spans.iter().map(|s| s.content.to_string()).collect::<String>()), st(t.fg))];
            let done = f >= 1.0;
            for k in 0..bw {
                if k < filled {
                    let c = if done { t.sage } else { mix(t.accent, t.gold, k as f64 / bw.max(1) as f64) };
                    spans.push(Span::styled("━", st(c)));
                } else {
                    spans.push(Span::styled("─", st(mix(t.dim, t.bg, 0.5))));
                }
            }
            spans.push(Span::styled(format!(" {val:>vw$}"), st(if done { t.sage } else { t.dim })));
            Line::from(spans)
        })
        .collect()
}

/// One text value may hold several items: `a 40%, b 3/10` or `k=v; k2=v2`.
fn split_items(lines: &[String]) -> Vec<String> {
    if lines.len() == 1 {
        lines[0].split([',', ';']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
    } else {
        lines.to_vec()
    }
}

fn kv_lines(p: &crate::viewmodel::Panel, iw: usize, t: &Theme) -> Vec<Line<'static>> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for it in split_items(&p.lines) {
        let (k, v) = it.split_once(": ").or_else(|| it.split_once('=')).or_else(|| it.split_once(':')).unwrap_or(("", it.as_str()));
        pairs.push((k.trim().to_string(), v.trim().to_string()));
    }
    let kw = pairs.iter().map(|(k, _)| w(k)).max().unwrap_or(0).min(iw / 2);
    let mut out = Vec::new();
    for (k, v) in pairs {
        let key = fit(Line::from(k), kw).spans.iter().map(|s| s.content.to_string()).collect::<String>();
        out.extend(wrapped(Span::styled(format!("{key:<kw$}  "), st(t.dim)), &v, st(t.fg).add_modifier(Modifier::BOLD), iw, 2));
    }
    out
}

fn table_lines(p: &crate::viewmodel::Panel, iw: usize, t: &Theme) -> Vec<Line<'static>> {
    let rows: Vec<Vec<String>> = p
        .lines
        .iter()
        .map(|l| l.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>())
        .filter(|r| !r.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' '))))
        .collect();
    let ncol = rows.iter().map(Vec::len).max().unwrap_or(0);
    if ncol == 0 {
        return Vec::new();
    }
    let mut widths: Vec<usize> = (0..ncol).map(|c| rows.iter().map(|r| r.get(c).map_or(0, |s| w(s))).max().unwrap_or(0).max(1)).collect();
    let room = iw.saturating_sub(2 * (ncol - 1));
    while widths.iter().sum::<usize>() > room {
        let (i, m) = widths.iter().enumerate().max_by_key(|(_, x)| **x).map(|(i, x)| (i, *x)).unwrap();
        if m <= 3 {
            break;
        }
        widths[i] -= 1;
    }
    let mut out = Vec::new();
    for (ri, r) in rows.iter().enumerate() {
        let style = if ri == 0 { st(t.accent).add_modifier(Modifier::BOLD) } else { st(t.fg) };
        let cols = (0..ncol).map(|c| (vec![Line::from(Span::styled(r.get(c).cloned().unwrap_or_default(), style))], widths[c])).collect();
        out.extend(join(cols, 2));
        if ri == 0 && rows.len() > 1 {
            out.push(Line::from(Span::styled("─".repeat(widths.iter().sum::<usize>() + 2 * (ncol - 1)).chars().take(iw).collect::<String>(), st(mix(t.dim, t.bg, 0.4)))));
        }
    }
    out
}

/// Pictures side by side when there's room (each at least 14 cells), else stacked.
fn image_lines(p: &crate::viewmodel::Panel, iw: usize, cx: &Cx, out: &mut Vec<Placement>) -> Vec<Line<'static>> {
    let t = cx.t;
    let n = p.images.len().max(1);
    let gap = 2;
    let side = n > 1 && (iw.saturating_sub(gap * (n - 1))) / n >= 14;
    let cw = if side { (iw - gap * (n - 1)) / n } else { iw };
    let max_rows = p.rows.unwrap_or(cx.height * 45 / 100).clamp(3, 120);
    let labelled = n > 1 || p.images.iter().any(|i| !i.label.is_empty());
    let one = |k: usize, pic: &crate::viewmodel::Picture, out: &mut Vec<Placement>| -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        if labelled {
            let label = if pic.label.is_empty() { std::path::Path::new(&pic.path).file_name().map_or(String::new(), |f| f.to_string_lossy().to_string()) } else { pic.label.clone() };
            lines.push(Line::from(vec![Span::styled(clean(&label), st(t.fg).add_modifier(Modifier::BOLD))]));
        }
        let (cols, rows) = crate::kitty::fit_cells(pic.w, pic.h, cw, max_rows.saturating_sub(lines.len()), cx.gfx.cell_hw);
        if cx.gfx.kitty && cols > 0 {
            let id = crate::kitty::image_id(&pic.path, pic.mtime, cols, rows, &format!("{}/{k}", p.id), cx.gfx.salt);
            for r in 0..rows {
                lines.push(Line::from(Span::styled(crate::kitty::placeholder_row(r, cols), st(crate::kitty::id_color(id)))));
            }
            out.push(Placement { id, path: pic.path.clone(), cols, rows });
        } else {
            let name = std::path::Path::new(&pic.path).file_name().map_or(pic.path.clone(), |f| f.to_string_lossy().to_string());
            let size = if pic.w > 0 { format!("  {}×{}", pic.w, pic.h) } else { String::new() };
            lines.push(Line::from(vec![Span::styled("▣ ", st(t.accent)), Span::styled(clean(&name), st(t.fg)), Span::styled(size, st(t.dim))]));
            lines.push(Line::from(Span::styled(clean(&pic.path), st(mix(t.dim, t.bg, 0.3)))));
        }
        lines
    };
    if side {
        let cols = p.images.iter().enumerate().map(|(k, pic)| (one(k, pic, out), cw)).collect();
        join(cols, gap)
    } else {
        p.images.iter().enumerate().flat_map(|(k, pic)| one(k, pic, out)).collect()
    }
}

/// A panel an agent declared, drawn by its kind.
fn panel(p: &crate::viewmodel::Panel, width: usize, cx: &Cx, out: &mut Vec<Placement>) -> Block {
    let t = cx.t;
    let iw = width.saturating_sub(2);
    let mut body: Vec<Line<'static>> = match p.kind.as_str() {
        "chart" => chart_lines(p, iw, p.rows.unwrap_or(6).clamp(2, 40), t),
        "bars" => bars_lines(p, iw, t),
        "kv" => kv_lines(p, iw, t),
        "table" => table_lines(p, iw, t),
        "image" => image_lines(p, iw, cx, out),
        "tail" => p.lines.iter().map(|l| Line::from(Span::styled(clean(l), st(t.dim)))).collect(),
        _ => {
            let many = p.lines.len() > 1;
            let mut b = Vec::new();
            for l in &p.lines {
                let (g, gs, text) = if many { mark_glyph(l, t) } else { ("", st(t.fg), l.clone()) };
                b.extend(wrapped(Span::styled(g, gs), &text, st(t.fg), iw, 3));
            }
            b
        }
    };
    if let Some(pr) = &p.problem {
        body.push(Line::from(Span::styled(format!("⚠ {}", clean(pr)), st(t.gold))));
    }
    let lines = section(&p.title.to_uppercase(), &format!("{} ago", ago(p.age_s)), body, width, t);
    // a picture is never cut; other panels keep their first lines
    let n = if p.kind == "image" { lines.len() } else { lines.len().min(6) };
    Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 220, fill: false }
}

/// The whole pane, exactly `height` lines, without pictures (text in their place).
pub fn view_lines(vm: &ViewModel, scroll: usize, frame: usize, width: usize, height: usize, t: &Theme) -> Vec<Line<'static>> {
    render(vm, scroll, frame, width, height, t, Gfx::default()).0
}

/// The whole pane, and the pictures kitty must place in it.
pub fn render(vm: &ViewModel, scroll: usize, frame: usize, width: usize, height: usize, t: &Theme, gfx: Gfx) -> (Vec<Line<'static>>, Vec<Placement>) {
    let cx = Cx { t, gfx, height };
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
            "activity" => activity(vm, width, t),
            id => vm.panels.iter().find(|p| p.id == id).map(|p| panel(p, width, &cx, out)),
        }
    };
    let mut blocks = vec![header(vm, frame, width, t)];
    blocks.extend(ask(vm, width, t));
    let now_placed = vm.layout.show.iter().any(|n| n == "now");
    // a column may stack several blocks: `now+plan`
    let stack_for = |col: &str, width: usize, out: &mut Vec<Placement>| -> Option<Block> {
        let mut parts = col.split('+').filter(|n| *n != "history").filter_map(|n| block_for(n, width, out));
        let mut first = parts.next()?;
        for b in parts {
            first.keep = first.keep.max(b.keep);
            first.min = first.lines.len() + b.min;
            first.lines.extend(b.lines);
        }
        Some(first)
    };
    if !now_placed {
        blocks.push(now_card(vm, width, t));
        blocks.push(Block { lines: vec![Line::default()], min: 0, keep: 60, fill: false });
    }
    for row in &vm.layout.rows {
        let names: Vec<&String> = row.iter().filter(|n| n.as_str() != "history").collect();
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
            let mut keep = 230;
            for (k, name) in names.iter().enumerate() {
                // the last column takes the rounding remainder
                let wk = if k + 1 == n { width.saturating_sub((cw + gap) * (n - 1)) } else { cw };
                if let Some(mut b) = stack_for(name, wk, &mut placements) {
                    keep = keep.max(b.keep);
                    while b.lines.last().is_some_and(|l| line_width(l) == 0) {
                        b.lines.pop();
                    }
                    cols.push((b.lines, wk));
                }
            }
            let mut lines = join(cols, gap);
            let min = lines.len();
            lines.push(Line::default());
            blocks.push(Block { lines, min, keep, fill: false });
        }
    }
    let placed: Vec<&String> = vm.layout.show.iter().collect();
    for p in &vm.panels {
        if !placed.contains(&&p.id) && !hidden(&p.id) {
            blocks.push(panel(p, width, &cx, &mut placements));
        }
    }
    for name in ["progress", "watch", "plan", "investigation", "agents", "notes", "activity"] {
        if !placed.iter().any(|n| *n == name) && !hidden(name)
            && let Some(b) = block_for(name, width, &mut placements)
        {
            blocks.push(b);
        }
    }
    if !hidden("history") {
        blocks.push(history(vm, scroll, width, t));
    }

    let total = |bs: &[Block]| bs.iter().filter(|b| !b.fill).map(|b| b.lines.len()).sum::<usize>();
    let fill_min: usize = blocks.iter().filter(|b| b.fill).map(|b| b.min).sum();
    let budget = height.saturating_sub(fill_min);
    let mut order: Vec<usize> = (0..blocks.len()).filter(|i| !blocks[*i].fill).collect();
    order.sort_by_key(|i| blocks[*i].keep);
    // first drop the blank spacer lines, then shrink sections, then drop them
    for &i in &order {
        if total(&blocks) <= budget {
            break;
        }
        let b = &mut blocks[i];
        if b.lines.len() > 1 && b.lines.last().is_some_and(|l| line_width(l) == 0) {
            b.lines.pop();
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
        }
    }
    let mut out: Vec<Line<'static>> = Vec::new();
    for b in blocks {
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
    let id_of = |s: &Span| match s.style.fg {
        Some(Color::Rgb(r, g, b)) if s.content.starts_with(crate::kitty::PLACEHOLDER) => Some((r as u32) << 16 | (g as u32) << 8 | b as u32),
        _ => None,
    };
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
    (out, placements)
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
        assert!(out.iter().any(|l| l.starts_with("▌ HISTORY")));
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
                    assert!(out.iter().any(|l| l.contains("HISTORY")), "{width}x{height} {out:#?}");
                }
            }
        }
    }

    #[test]
    fn layout_reorders_hides_and_adds_panels() {
        let mut vm = busy();
        vm.layout.show = vec!["tests".into(), "agents".into()];
        vm.layout.rows = vec![vec!["tests".into()], vec!["agents".into()]];
        vm.layout.hide = vec!["activity".into(), "plan".into()];
        vm.panels = vec![panel_vm("tests", "text", &["41/43 passing"])];
        let out = text(&view_lines(&vm, 0, 0, 84, 70, &Theme::default()));
        let pos = |p: &str| out.iter().position(|l| l.starts_with(p));
        assert!(pos("▌ TESTS").is_some() && out.iter().any(|l| l.contains("41/43 passing")), "{out:#?}");
        assert!(pos("▌ TESTS") < pos("▌ AGENTS") && pos("▌ AGENTS") < pos("▌ PROGRESS"), "{out:#?}");
        assert!(pos("▌ ACTIVITY").is_none() && pos("▌ PLAN").is_none());
        // shown sections outlive the others in a short pane
        let out = text(&view_lines(&vm, 0, 0, 84, 26, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("41/43 passing")), "{out:#?}");
    }

    fn panel_vm(id: &str, kind: &str, lines: &[&str]) -> crate::viewmodel::Panel {
        crate::viewmodel::Panel { id: id.into(), kind: kind.into(), title: id.into(), age_s: 3.0, lines: lines.iter().map(|l| l.to_string()).collect(), ..Default::default() }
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
        let gfx = Gfx { kitty: true, tmux: true, cell_hw: 2.0, salt: 1 };
        let (lines, places) = render(&vm, 0, 0, 60, 60, &Theme::default(), gfx);
        assert_eq!(places.len(), 1);
        let pl = &places[0];
        assert_eq!(pl.path, "/x/target.png");
        assert!(pl.rows <= 27 && pl.cols >= 5, "{pl:?}");
        let ph: Vec<&Line> = lines.iter().filter(|l| l.spans.iter().any(|s| s.content.starts_with(crate::kitty::PLACEHOLDER))).collect();
        assert_eq!(ph.len(), pl.rows);
        // without kitty: a text stand-in, no placements
        let (lines, places) = render(&vm, 0, 0, 60, 60, &Theme::default(), Gfx::default());
        assert!(places.is_empty());
        assert!(text(&lines).iter().any(|l| l.contains("▣ target.png") && l.contains("390×844")));
        // options side by side
        pic.images = ["a", "b", "c"].iter().map(|l| crate::viewmodel::Picture { label: l.to_string(), path: format!("/x/{l}.png"), w: 390, h: 844, mtime: 1.0 }).collect();
        vm.panels = vec![pic];
        let (lines, places) = render(&vm, 0, 0, 90, 60, &Theme::default(), gfx);
        assert_eq!(places.len(), 3);
        let labels = text(&lines).into_iter().find(|l| l.trim_start().starts_with('a') && l.contains(" b ") || l.contains("b  ")).unwrap_or_default();
        assert!(labels.contains('a') && labels.contains('b') && labels.contains('c'), "{labels:?}");
        // a short pane keeps the picture whole or drops it; never a torn placement
        let (lines, places) = render(&vm, 0, 0, 90, 16, &Theme::default(), gfx);
        for p in &places {
            let n = lines.iter().filter(|l| l.spans.iter().any(|s| s.style.fg == Some(crate::kitty::id_color(p.id)))).count();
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
        let gfx = Gfx { kitty: true, tmux: false, cell_hw: 2.0, salt: 7 };
        let (_, places) = render(&vm, 0, 0, 60, 120, &Theme::default(), gfx);
        assert_eq!(places.len(), 2, "{places:?}");
        assert_ne!(places[0].id, places[1].id);
        // another view (another salt) gets other ids for the same picture
        let (_, other) = render(&vm, 0, 0, 60, 120, &Theme::default(), Gfx { salt: 8, ..gfx });
        assert_ne!(other[0].id, places[0].id);
    }

    #[test]
    fn cards_stay_closed_when_shrunk() {
        let out = text(&view_lines(&busy(), 0, 0, 60, 22, &Theme::default()));
        let opens = out.iter().filter(|l| l.starts_with('╭')).count();
        let closes = out.iter().filter(|l| l.starts_with('╰')).count();
        assert_eq!(opens, closes, "{out:#?}");
    }
}
