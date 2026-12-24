//! An agent's page: who it is and how it stands at the top, a line for the user's words to
//! it at the bottom, and between them, scrolled as one, its pane unfolded and all it did.

use super::*;
use crate::viewmodel::{LogRow, Looking};

/// Where a page stands. Rows are counted from its end, where they stay the same: new steps
/// come in above what is being read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// Its rows, with one for each step no longer kept.
    pub len: usize,
    /// The first row in sight, and the last it can be.
    pub top: usize,
    pub last: usize,
    /// Rows in sight.
    pub room: usize,
    /// The cells of a row in the box one writes in, when it is open.
    pub across: usize,
}

/// The most rows of a message the box shows at once.
const BOX: usize = 6;

type Rows = (Vec<Line<'static>>, Vec<BlockHit>);

#[allow(clippy::too_many_arguments)]
pub(super) fn frame(vm: &ViewModel, l: &Looking, ui: &Ui, frame_no: usize, width: usize, height: usize, t: &Theme, gfx: &dyn Graphics) -> Frame {
    let (mut head, mut head_hits) = head(vm, l, ui, frame_no, width, t);
    let mut foot = foot(l, ui, width, t);
    // a pane too short for all of them keeps the first line and some rows of the page
    let open = ui.writing.then(|| write_box(l, ui, width, height, t));
    let write = open.unwrap_or_else(|| vec![write_line(l, ui, width, t)]);
    let least = if ui.writing { 1 } else { 3 };
    while !foot.is_empty() && head.len() + write.len() + foot.len() + 3 > height {
        foot.pop();
    }
    let keys = !foot.is_empty();
    let on_foot = foot.len();
    if ui.writing || head.len() + write.len() + foot.len() + 3 <= height {
        foot.extend(write);
    }
    head.truncate(height.saturating_sub(least.max(if ui.writing { foot.len() } else { 0 })).max(1));
    head_hits.retain(|h| h.0 < head.len());
    let room = height.saturating_sub(head.len() + foot.len());
    let cx = Cx { t, ui, gfx, height: room, steps: Steps { main: 0, helper: 2, rows: 2 }, elsewhere: None, everything: true };
    let mut placements = Vec::new();
    let (lines, hits) = document(vm, l, width, &cx, &mut placements);
    let len = lines.len() + l.gone as usize;
    let last = lines.len().saturating_sub(room);
    let top = ui.from_end.map_or(0, |n| len.saturating_sub(n)).min(last);
    let place = Place { len, top, last, room, across: if ui.writing { across(width) } else { 0 } };
    if let Some(keys) = foot.first_mut().filter(|_| ui.focused && keys) {
        let more: Vec<String> = [(top, '↑'), (last - top, '↓')].iter().filter(|(n, _)| *n > 0).map(|(n, a)| format!("{a} {n}")).collect();
        *keys = flush(std::mem::take(&mut keys.spans), vec![Span::styled(more.join(" "), st(t.dim))], width);
    }

    let from = head.len();
    let shown: Vec<Line<'static>> = lines.into_iter().skip(top).take(room).collect();
    let (shown, placements) = whole_pictures(shown, placements, "▣ scroll to see it", t, gfx);
    let hits = hits.into_iter().filter(|h| (top..top + room).contains(&h.0)).map(|(r, c, h)| (r - top + from, c, h));
    let first = height.saturating_sub(foot.len()) + on_foot;
    let write_hits = (first..height).map(|r| (r, 0..width, HitTarget::Write)).collect::<Vec<_>>();
    let hits = head_hits.into_iter().chain(hits).chain(write_hits).filter(|h| h.0 < height && h.1.start < width.min(h.1.end));
    let hits = hits.map(|(r, c, target)| Hit { row: r as u16, cols: c.start as u16..c.end.min(width) as u16, target, again: false }).collect();
    let mut out = head;
    out.extend(shown);
    out.resize(height.saturating_sub(foot.len()).max(1), Line::default());
    out.extend(foot);
    out.resize(height, Line::default());
    Frame { lines: out.into_iter().map(|l| fit(l, width)).collect(), placements, hits, page: Some(place), popup: None }
}

/// What stays in sight: the agent and its state, whose pages are next to its own, and a
/// question another agent has up.
fn head(vm: &ViewModel, l: &Looking, ui: &Ui, frame_no: usize, width: usize, t: &Theme) -> Rows {
    let (beside, hits) = neighbours(vm, l, width, t);
    let mut lines = vec![header(vm, frame_no, width, t).lines.swap_remove(0), beside];
    lines.extend(asked_line(vm, ui, width, t));
    if let Some(a) = vm.ask.as_ref().filter(|a| !a.who.is_empty()) {
        lines.push(fit(
            Line::from(vec![
                Span::styled(format!("  ? {} needs you  ", clean(&a.who)), st(t.gold).add_modifier(Modifier::BOLD)),
                Span::styled(clean(&a.question), st(t.gold)),
                Span::styled(format!("  {}", standing(a)), st(t.dim)),
            ]),
            width,
        ));
    }
    (lines, hits)
}

/// The pages before and after this one, for the arrow keys and to click; past either end is
/// the overview.
fn neighbours(vm: &ViewModel, l: &Looking, width: usize, t: &Theme) -> (Line<'static>, Vec<BlockHit>) {
    let pages = vm.pages();
    let here = pages.iter().position(|i| vm.everyone[*i].id == l.id);
    let of = |k: Option<usize>| match k.and_then(|k| pages.get(k)) {
        Some(i) => (clean(&vm.everyone[*i].name), HitTarget::Agent(*i)),
        None => ("overview".to_string(), HitTarget::Overview),
    };
    let (prev, before) = of(here.and_then(|k| k.checked_sub(1)));
    let (next, after) = of(here.map(|k| k + 1));
    let mid = here.map_or(String::new(), |k| format!("{} of {}", k + 1, pages.len()));
    let (arrow, dim) = (st(t.accent), st(t.dim));
    // the names are cut, never the arrows
    let side = (width.saturating_sub(w(&mid) + 4) / 2).saturating_sub(4);
    let cut = |s: String| if side == 0 { Vec::new() } else { fit(Line::from(Span::styled(s, dim)), side).spans };
    let mut spans = vec![Span::styled("  ← ", arrow)];
    spans.extend(cut(prev));
    let left: usize = spans.iter().map(|s| w(&s.content)).sum();
    let mut right = cut(next);
    right.push(Span::styled(" → ", arrow));
    let rw: usize = right.iter().map(|s| w(&s.content)).sum();
    let gap = (width.saturating_sub(w(&mid)) / 2).saturating_sub(left);
    let rest = width.saturating_sub(left + gap + w(&mid) + rw);
    spans.extend([Span::raw(" ".repeat(gap)), Span::styled(mid, dim), Span::raw(" ".repeat(rest))]);
    spans.extend(right);
    (fit(Line::from(spans), width), vec![(1, 0..left, before), (1, width.saturating_sub(rw)..width, after)])
}

/// The last thing said to it and where that is, and the keys.
fn foot(l: &Looking, ui: &Ui, width: usize, t: &Theme) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    if let Some(f) = &ui.footer {
        out.push(fit(Line::from(Span::styled(format!("  {}", clean(f)), st(t.gold))), width));
    } else if ui.focused && !ui.writing {
        out.push(fit(Line::from(Span::styled("  esc back · ? keys", st(t.dim))), width));
    }
    if let Some(m) = &l.message {
        out.push(flush(vec![Span::styled("  ✉ ", st(t.accent)), Span::styled(clean(&m.text), st(t.fg))], vec![Span::styled(m.says.clone(), st(t.dim))], width));
    }
    out
}

fn across(width: usize) -> usize {
    width.saturating_sub(4).max(1)
}

/// The line that opens the box: to whom, or what is typed and not sent.
fn write_line(l: &Looking, ui: &Ui, width: usize, t: &Theme) -> Line<'static> {
    let draft = ui.draft.as_ref().map(|d| clean(d.text())).filter(|d| !d.trim().is_empty());
    let says = match draft {
        Some(d) => vec![Span::styled("not sent: ", st(t.gold)), Span::styled(d, st(t.fg))],
        None => vec![Span::styled(format!("write to {}", clean(&l.name)), st(t.dim))],
    };
    flush([vec![Span::styled("  › ", st(t.accent))], says].concat(), vec![Span::styled("m", st(t.dim))], width)
}

/// The box: what is typed, the rows around the cursor, and on its edge how it gets there. In
/// a pane too short for that, the row with the cursor.
fn write_box(l: &Looking, ui: &Ui, width: usize, height: usize, t: &Theme) -> Vec<Line<'static>> {
    let blank = crate::draft::Draft::default();
    let draft = ui.draft.as_ref().unwrap_or(&blank);
    let rows = draft.rows(across(width));
    let (row, _) = draft.cursor(&rows);
    let framed = height >= 5;
    let most = if framed { height.saturating_sub(4).clamp(1, BOX) } else { 1 };
    let from = (row + 1).saturating_sub(most).min(rows.len().saturating_sub(most));
    let text = |i: usize| {
        let r = rows[i].clone();
        let (all, at) = (draft.text(), draft.at());
        if i != row {
            return Line::from(Span::styled(all[r].to_string(), st(t.fg)));
        }
        let under = all[at..r.end].chars().next().map_or(String::new(), String::from);
        let lit = if ui.focused { st(t.fg).add_modifier(Modifier::REVERSED) } else { st(t.fg) };
        let after = all[at + under.len()..r.end].to_string();
        Line::from(vec![Span::styled(all[r.start..at].to_string(), st(t.fg)), Span::styled(if under.is_empty() { " ".into() } else { under }, lit), Span::styled(after, st(t.fg))])
    };
    let body: Vec<Line<'static>> = (from..(from + most).min(rows.len())).map(text).collect();
    if !framed {
        return body;
    }
    let keys = "⏎ send · esc aside";
    let to = |room: usize| fit(Line::from(clean(&l.name)), room).spans.iter().map(|s| s.content.as_ref()).collect::<String>();
    let right = if width >= 46 { keys } else { "" };
    let title = format!("to {}", to(width.saturating_sub(w(right) + 13)));
    let mut lines = card(&title, right, body, width, t.accent, st(t.accent).add_modifier(Modifier::BOLD));
    let says = fit(Line::from(l.way.clone()), width.saturating_sub(6)).spans.iter().map(|s| s.content.as_ref()).collect::<String>();
    let fill = width.saturating_sub(5 + w(&says));
    if let Some(edge) = lines.last_mut().filter(|_| width >= 12) {
        let b = st(t.accent);
        *edge = fit(Line::from(vec![Span::styled("╰─ ", b), Span::styled(says, st(t.dim)), Span::raw(" "), Span::styled(format!("{}╯", "─".repeat(fill)), b)]), width);
    }
    lines
}

/// Everything there is of the agent, unfolded: its pane first, then all it did, newest
/// first, and what it was asked to do. The main agent's pane is the overview.
fn document(vm: &ViewModel, l: &Looking, width: usize, cx: &Cx, out: &mut Vec<Placement>) -> Rows {
    let t = cx.t;
    let text = |kind: &str, title: &str| {
        let r = l.log.iter().find(|r| r.kind == kind)?;
        Some(rows_block(section(title, "", prose(&r.text, width.saturating_sub(2), st(t.fg)), width, t)))
    };
    let mut parts: Vec<Option<Block>> = vec![
        ask(vm, width, t).filter(|_| vm.ask.as_ref().is_some_and(|a| a.who.is_empty())),
        Some(now_card(vm, width, cx)),
        Some(rows_block(Vec::new())),
        text("report", "REPORT"),
    ];
    if !l.by.is_empty() {
        parts.push(progress(vm, width, t));
        parts.extend(vm.panels.iter().map(|p| Some(panel(p, width, cx, out))));
        parts.push(investigation(vm, width, t));
        let joined = tree::joined(vm);
        parts.push(tree::plan(vm, width, joined, t).map(|b| tree_block(b, 0, cx)));
        parts.push(tree::agents(vm, width, t).filter(|_| !joined).map(|b| tree_block(b, 0, cx)));
        parts.push(artifacts(vm, width, cx, out));
        parts.push(extras(vm, width, t));
    }
    let steps: Vec<Line<'static>> = l.log.iter().filter(|r| !matches!(r.kind.as_str(), "report" | "task")).flat_map(|r| log_lines(r, width.saturating_sub(2), t)).collect();
    if !steps.is_empty() {
        let count = if l.failed > 0 { format!("{} · {} failed", l.steps, l.failed) } else { l.steps.to_string() };
        parts.push(Some(rows_block(section("STEPS", &count, steps, width, t))));
    }
    parts.push(text("task", "ASKED TO"));

    let (mut lines, mut hits) = (Vec::new(), Vec::new());
    for b in parts.into_iter().flatten() {
        hits.extend(b.hits.into_iter().map(|(r, c, h)| (r + lines.len(), c, h)));
        lines.extend(b.lines);
    }
    while lines.last().is_some_and(|l| line_width(l) == 0) {
        lines.pop();
    }
    (lines, hits)
}

/// Rows as they are, and a blank one.
fn rows_block(mut lines: Vec<Line<'static>>) -> Block {
    lines.push(Line::default());
    Block { lines, min: 0, keep: 0, ..Default::default() }
}

/// One thing it did: when, what, how long it took, and under it why it failed.
fn log_lines(r: &LogRow, width: usize, t: &Theme) -> Vec<Line<'static>> {
    let (fg, dim) = (st(t.fg), st(t.dim));
    let bold = |s: Style| s.add_modifier(Modifier::BOLD);
    let (glyph, gs, style) = match r.kind.as_str() {
        "running" => ("⧗", st(t.accent), fg),
        "waiting" => ("?", st(t.gold), fg),
        "failure" => ("✗", st(t.error), fg),
        "note" => ("›", st(t.accent), fg),
        "call" => ("◆", st(t.gold), fg),
        "ask" => ("?", st(t.gold), fg),
        "phase" => ("▸", st(t.accent), fg),
        "plan_done" => ("✓", bold(st(t.sage)), bold(fg)),
        "result" => ("✓", bold(st(t.sage)), fg),
        "message" => ("✉", st(t.accent), bold(fg)),
        "gone" => ("…", dim, dim),
        _ => ("✓", st(mix(t.sage, t.bg, 0.4)), dim),
    };
    let lead = format!("{:>4}  ", if matches!(r.kind.as_str(), "running" | "waiting") { "now".into() } else { ago(r.age_s) });
    let under = " ".repeat(w(&lead) + 2);
    let mut right: Vec<Span<'static>> = r.took_s.filter(|s| *s >= 1.0).map(|s| Span::styled(format!("{:>4}", past_usual(s, r.usual_s)), if r.usual_s.is_some() { st(t.gold) } else { dim })).into_iter().collect();
    if r.kind == "waiting" {
        right = vec![Span::styled("waits for you", st(t.gold))];
    }
    let room = width.saturating_sub(w(&under) + right.first().map_or(0, |s| w(&s.content) + 2)).max(8);
    let mut out: Vec<Line<'static>> = wrap(&r.text, room, usize::MAX)
        .into_iter()
        .enumerate()
        .map(|(k, l)| {
            let mut left = if k == 0 { vec![Span::styled(lead.clone(), dim), Span::styled(format!("{glyph} "), gs)] } else { vec![Span::raw(under.clone())] };
            left.push(Span::styled(l, style));
            flush(left, std::mem::take(&mut right), width)
        })
        .collect();
    if let Some(more) = &r.more {
        out.extend(wrapped(Span::raw(under), more, dim, width, 3));
    }
    out
}

/// Text as its writer laid it out: every line wrapped, its later rows under its first word; a
/// heading in bold without its marks; fenced text (code) in rows as it stands.
fn prose(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut fenced = false;
    for line in text.trim().lines() {
        let body = line.trim();
        if body.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if body.is_empty() {
            out.push(Line::default());
            continue;
        }
        if fenced {
            let mut row = String::new();
            for c in clean(line.trim_end()).chars() {
                if w(&row) + w(c.encode_utf8(&mut [0; 4])) > width {
                    out.push(Line::from(Span::styled(std::mem::take(&mut row), style)));
                }
                row.push(c);
            }
            out.push(Line::from(Span::styled(row, style)));
            continue;
        }
        let indent = (line.len() - line.trim_start().len()).min(width / 3);
        let heading = body.trim_start_matches('#');
        let (body, style) = if heading.len() < body.len() && heading.starts_with(' ') { (heading.trim(), style.add_modifier(Modifier::BOLD)) } else { (body, style) };
        // a list's mark: `- `, `* `, `1. `
        let mark = body.split_inclusive(' ').next().unwrap_or("");
        let number = |m: &str| m.strip_suffix('.').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let mark = if mark.ends_with(' ') && (matches!(mark.trim_end(), "-" | "*") || number(mark.trim_end())) { mark } else { "" };
        let rows = wrap(&body[mark.len()..], width.saturating_sub(indent + mark.len()).max(8), usize::MAX);
        out.extend(rows.into_iter().enumerate().map(|(k, l)| {
            let before = if k == 0 { format!("{}{mark}", " ".repeat(indent)) } else { " ".repeat(indent + mark.len()) };
            Line::from(vec![Span::styled(before, style), Span::styled(l, style)])
        }));
    }
    out.dedup_by(|a, b| line_width(a) == 0 && line_width(b) == 0);
    out
}

#[cfg(test)]
mod tests {
    use crate::gloss::{Frame, HitTarget, Place, Ui, frame, hit_at};
    use crate::graphics::TextOnly;
    use crate::model::{MAIN, Session};
    use crate::render::{Theme, ViewState, line_width};
    use crate::store::Event;
    use crate::viewmodel::{ViewModel, build};
    use serde_json::{Value, json};

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn post(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(crate::format::parse(text)).unwrap())
    }
    /// A helper at work with a plan, a helper of its own, a failed step and a note; and
    /// another helper that has finished.
    fn team() -> Vec<Event> {
        vec![
            ev(0.0, MAIN, "prompt", json!({})),
            post(1.0, MAIN, "goal: Ship it\ndoing: Two lanes\nplan:\n- [>] Search <- search lane\n- [ ] Merge"),
            ev(2.0, "h1", "agent_start", json!({})),
            ev(2.0, "h1", "agent_label", json!({"label": "search lane", "parent": "main", "task": "Find the corpus.\n\nThen index it."})),
            ev(3.0, "h0", "agent_start", json!({"agent_type": "Explore"})),
            ev(9.0, "h0", "agent_stop", json!({"result": "3 files", "report": "# Found\n\n- a.rs, which holds the parser and all of its tests, in one file\n- b.rs"})),
            post(10.0, "h1", "doing: Reading the corpus\nplan:\n- [x] Find it\n- [>] Read it"),
            ev(12.0, "h1", "command_start", json!({"id": "a", "summary": "Fetch it"})),
            ev(49.0, "h1", "command", json!({"id": "a", "summary": "Fetch it", "ok": true, "tool": "Bash"})),
            ev(50.0, "h1", "command", json!({"id": "b", "summary": "Parse it", "ok": false, "error": "Exit code 1\n\nbad header", "tool": "Bash"})),
            post(55.0, "h1", "note: 3 files are not UTF-8"),
            ev(56.0, "h2", "agent_start", json!({})),
            ev(56.0, "h2", "agent_label", json!({"label": "index the corpus", "parent": "h1"})),
            ev(70.0, "h1", "command_start", json!({"id": "c", "summary": "Count words"})),
        ]
    }
    fn look(evs: &[Event], id: &str, now: f64) -> ViewModel {
        build(&Session::from_events("s", evs), &ViewState { now, agent: Some(id.into()), title: "the session".into(), ..Default::default() })
    }
    fn draw(vm: &ViewModel, ui: &Ui, width: usize, height: usize) -> (Vec<String>, Frame) {
        let f = frame(vm, ui, 0, 0, width, height, &Theme::default(), &TextOnly);
        (f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect(), f)
    }
    fn at(out: &[String], word: &str) -> usize {
        out.iter().position(|l| l.contains(word)).unwrap_or_else(|| panic!("no {word:?} in\n{out:#?}"))
    }

    #[test]
    fn a_page_shows_who_it_is_and_all_it_did() {
        let (out, _) = draw(&look(&team(), "h1", 100.0), &Ui::default(), 88, 60);
        assert!(out[0].contains("WORKING") && out[0].contains("main › search lane") && !out[0].contains("the session"), "{}", out[0]);
        assert!(!out.iter().any(|l| l.contains("Ship it") || l.contains("Two lanes")), "the main agent's words are not its own: {out:#?}");
        let order = ["╭─ now", "▶ Reading the corpus", "▌ WORK", "● index the corpus", "▌ STEPS", "⧗ Count words", "› 3 files are not UTF-8", "✗ Parse it", "bad header", "✓ Fetch it", "✓ Find it", "▌ ASKED TO", "Find the corpus.", "Then index it."];
        let mut from = 0;
        for w in order {
            from += 1 + out[from..].iter().position(|l| l.contains(w)).unwrap_or_else(|| panic!("no {w:?} after row {from} in\n{out:#?}"));
        }
        assert!(out[at(&out, "▌ STEPS")].contains("2 · 1 failed"), "{out:#?}");
        assert!(out[at(&out, "✓ Fetch it")].trim_end().ends_with("37s"), "{out:#?}");
        let steps = &out[at(&out, "▌ STEPS")..];
        assert!(steps[1].starts_with("   now  ⧗ Count words") && steps[1].trim_end().ends_with(" 30s"), "{}", steps[1]);
        assert_eq!(out.iter().filter(|l| l.contains("Fetch it")).count(), 1, "{out:#?}");
    }

    #[test]
    fn a_finished_helpers_page_starts_with_its_whole_report() {
        let (out, _) = draw(&look(&team(), "h0", 3700.0), &Ui::default(), 60, 40);
        assert!(out[0].contains("DONE") && out[0].contains("main › Explore"), "{}", out[0]);
        assert!(out[0].trim_end().ends_with("took 6s · finished 1h01 ago"), "{}", out[0]);
        for width in [44, 88, 120] {
            let (out, _) = draw(&look(&team(), "h0", 3700.0), &Ui::default(), width, 40);
            assert!(out[0].contains("finished 1h01 ago") && !out[0].contains("posted") && !out[0].contains("no status"), "{}", out[0]);
        }
        let (r, b) = (at(&out, "▌ REPORT"), at(&out, "- b.rs"));
        assert!(r < at(&out, "Found") && at(&out, "- a.rs, which holds") + 2 == b, "wrapped, not cut: {out:#?}");
        assert!(out[b - 1].starts_with("    in one file") || out[b - 1].starts_with("    "), "it hangs under its bullet: {out:#?}");
        assert!(!out.iter().any(|l| l.contains("# Found")), "a heading is drawn as one: {out:#?}");
    }

    /// Unfolded: the plan item by item, its files without a maker.
    #[test]
    fn a_page_lists_every_item_of_the_plan_and_all_its_files() {
        let mut evs = team();
        evs.push(post(60.0, "h1", "plan:\n- [x] Find it\n- [x] Weigh it\n- [>] Read it"));
        evs.extend((0..11).map(|i| ev(61.0 + i as f64, "h1", "artifact", json!({"kind": "doc", "name": format!("f{i:02}.md"), "target": format!("/work/f{i:02}.md")}))));
        let vm = look(&evs, "h1", 100.0);
        let (out, f) = draw(&vm, &Ui { focused: true, ..Default::default() }, 100, 80);
        let work = &out[at(&out, "▌ WORK")..];
        assert!(work[1].starts_with("  ✓ Find it") && work[2].starts_with("  ✓ Weigh it") && work[3].starts_with("  ▶ Read it"), "{work:#?}");
        for i in 0..11 {
            let row = at(&out, &format!("f{i:02}.md"));
            assert!(!out[row].contains("main"), "{}", out[row]);
            assert!(hit_at(&f.hits, 20, row as u16).is_some_and(|t| t.group().is_some()), "{i}");
        }
    }

    /// The head and the foot stay; between them every row can be reached.
    #[test]
    fn a_page_scrolls_as_a_whole_under_its_head() {
        let mut evs = team();
        evs.extend((0..80).map(|i| ev(71.0 + i as f64 * 0.1, "h1", "command", json!({"summary": format!("step number {i:02}"), "ok": true}))));
        let vm = look(&evs, "h1", 100.0);
        let (top, f) = draw(&vm, &Ui::default(), 88, 24);
        let p = f.page.unwrap();
        assert_eq!((p.top, p.last), (0, p.len - p.room), "{p:?}");
        assert!(p.room >= 18, "{p:?}\n{top:#?}");
        let mut seen: Vec<String> = Vec::new();
        for to in 0..=p.last {
            let ui = Ui { from_end: Some(p.len - to), ..Default::default() };
            let (out, f) = draw(&vm, &ui, 88, 24);
            assert_eq!(f.page.unwrap().top, to);
            assert_eq!((&out[..2], out.len()), (&top[..2], 24), "the head stays");
            seen.push(out[2].clone());
            if to == p.last {
                seen.extend(out[3..2 + p.room].iter().cloned());
            }
        }
        assert_eq!(seen.len(), p.len);
        for i in 0..80 {
            assert_eq!(seen.iter().filter(|l| l.contains(&format!("step number {i:02}"))).count(), 1, "{i}");
        }
        assert!(seen.iter().any(|l| l.contains("Then index it.")), "down to its last row");
        // further than the end is the end
        let (_, f) = draw(&vm, &Ui { from_end: Some(1), ..Default::default() }, 88, 24);
        assert_eq!(f.page.unwrap().top, p.last);
    }

    #[test]
    fn the_foot_says_how_much_is_out_of_sight() {
        let mut evs = team();
        evs.extend((0..40).map(|i| ev(71.0 + i as f64 * 0.1, "h1", "command", json!({"summary": format!("step {i:02}"), "ok": true}))));
        let vm = look(&evs, "h1", 100.0);
        let ui = |from_end| Ui { focused: true, from_end, ..Default::default() };
        let (out, f) = draw(&vm, &ui(None), 88, 24);
        let p = f.page.unwrap();
        assert!(out[22].trim_end().ends_with(&format!("↓ {}", p.last)) && out[22].contains("esc back"), "{}", out[22]);
        let (out, _) = draw(&vm, &ui(Some(p.len - 10)), 88, 24);
        assert!(out[22].trim_end().ends_with(&format!("↑ 10 ↓ {}", p.last - 10)), "{}", out[22]);
        let (out, _) = draw(&vm, &ui(Some(1)), 88, 24);
        assert!(out[22].trim_end().ends_with(&format!("↑ {}", p.last)), "{}", out[22]);
        // all of it in sight: nothing to say
        let (out, _) = draw(&look(&team(), "h1", 100.0), &ui(None), 88, 60);
        assert!(!out[58].contains('↓'), "{}", out[58]);
        // a long list of files is named in full
        evs.extend((0..12).map(|i| ev(80.0 + i as f64 * 0.1, "h1", "command", json!({"summary": format!("Read a-rather-long-file-name-{i:02}.png"), "ok": true, "tool": "Read"}))));
        let (out, _) = draw(&look(&evs, "h1", 100.0), &ui(None), 60, 60);
        for i in 0..12 {
            assert!(out.iter().any(|l| l.contains(&format!("a-rather-long-file-name-{i:02}.png"))), "{i}: {out:#?}");
        }
    }

    /// Reading an older step, the page stands still while new ones come in above it, and
    /// also once the model lets go of the oldest.
    #[test]
    fn what_is_being_read_stays_put_as_new_steps_come() {
        for n in [60usize, 420] {
            let mut evs = team();
            let step = |i: usize| ev(71.0 + i as f64 * 0.01, "h1", "command", json!({"summary": format!("step number {i:03}"), "ok": true}));
            evs.extend((0..n).map(step));
            let (_, f) = draw(&look(&evs, "h1", 100.0), &Ui::default(), 88, 24);
            let p = f.page.unwrap();
            let ui = Ui { from_end: Some(p.len - 30), ..Default::default() };
            let (before, _) = draw(&look(&evs, "h1", 100.0), &ui, 88, 24);
            evs.extend((n..n + 7).map(step));
            let (after, f) = draw(&look(&evs, "h1", 100.0), &ui, 88, 24);
            assert_eq!(before[2..20], after[2..20], "{n} steps");
            assert_eq!(f.page.unwrap().top, 37, "{n} steps");
            // at the top it follows what is new
            let (out, _) = draw(&look(&evs, "h1", 100.0), &Ui::default(), 88, 40);
            assert!(out.iter().any(|l| l.contains(&format!("step number {:03}", n + 6))), "{out:#?}");
        }
    }

    #[test]
    fn a_question_from_elsewhere_stays_in_sight() {
        let mut evs = team();
        evs.push(post(80.0, MAIN, "ask: Merge both? | guess: yes"));
        let vm = look(&evs, "h1", 100.0);
        let p = draw(&vm, &Ui::default(), 88, 14).1.page.unwrap();
        for to in [0, p.last] {
            let (out, _) = draw(&vm, &Ui { from_end: Some(p.len - to), ..Default::default() }, 88, 14);
            assert!(out[..3].iter().any(|l| l.contains("main session needs you") && l.contains("Merge both?")), "{to}: {out:#?}");
        }
        // its own question is a card at the top of its page
        evs.push(post(81.0, "h1", "ask: Which corpus? | guess: the new one"));
        evs.push(post(82.0, MAIN, "ask: -"));
        let (out, _) = draw(&look(&evs, "h1", 100.0), &Ui::default(), 88, 40);
        assert!(at(&out, "╭─ ? needs you") < at(&out, "Which corpus?") && out.iter().any(|l| l.contains("my guess the new one")), "{out:#?}");
        assert!(!out.iter().any(|l| l.contains("needs you  Which corpus?")), "said once: {out:#?}");
    }

    #[test]
    fn a_pages_neighbours_and_its_helpers_open_from_it() {
        let vm = look(&team(), "h1", 100.0);
        let place = |id: &str| vm.everyone.iter().position(|w| w.id == id).unwrap();
        // the main one, then those at work, then the finished one
        let (out, f) = draw(&vm, &Ui::default(), 88, 40);
        assert!(out[1].contains("2 of 4"), "{}", out[1]);
        let (prev, next) = (out[1].find("main session").unwrap(), out[1].find("index the corpus").unwrap());
        assert!(prev < next, "{}", out[1]);
        assert_eq!(hit_at(&f.hits, 5, 1), Some(HitTarget::Agent(0)));
        assert_eq!(hit_at(&f.hits, 84, 1), Some(HitTarget::Agent(place("h2"))));
        let row = at(&out, "● index the corpus") as u16;
        assert_eq!(hit_at(&f.hits, 30, row), Some(HitTarget::Agent(place("h2"))));
        // past either end is the overview
        let ends = |id: &str| {
            let vm = look(&team(), id, 100.0);
            let (out, f) = draw(&vm, &Ui::default(), 88, 40);
            (out[1].clone(), hit_at(&f.hits, 5, 1), hit_at(&f.hits, 84, 1))
        };
        let (line, prev, _) = ends(MAIN);
        assert!(line.contains("overview") && prev == Some(HitTarget::Overview), "{line}");
        let (line, _, next) = ends("h0");
        assert!(line.contains("overview") && next == Some(HitTarget::Overview), "{line}");
        // scrolled, a row's target moves with it
        let p = f.page.unwrap();
        let (out, f) = draw(&vm, &Ui { from_end: Some(p.len - 4), ..Default::default() }, 88, 20);
        assert_eq!(f.page.unwrap().top, 4);
        assert_eq!(hit_at(&f.hits, 30, at(&out, "● index the corpus") as u16), Some(HitTarget::Agent(place("h2"))));
    }

    /// The line to write in names its agent; opened, the box shows what is typed, the cursor,
    /// and how it will get there.
    #[test]
    fn a_page_has_a_box_to_write_to_its_agent() {
        let vm = look(&team(), "h1", 100.0);
        let (out, f) = draw(&vm, &Ui::default(), 88, 30);
        let line = at(&out, "› write to search lane");
        assert_eq!((line, hit_at(&f.hits, 5, line as u16)), (29, Some(HitTarget::Write)));
        let mut draft = crate::draft::Draft::new("also look at the corks, please, and at the rest of what is there: ");
        let (out, _) = draw(&vm, &Ui { draft: Some(draft.clone()), ..Default::default() }, 88, 30);
        assert!(out[29].contains("not sent: also look at the corks"), "{}", out[29]);
        let ui = |d: &crate::draft::Draft| Ui { draft: Some(d.clone()), writing: true, focused: true, ..Default::default() };
        let (out, f) = draw(&vm, &ui(&draft), 60, 30);
        let top = at(&out, "╭─ to search lane");
        assert!(out[top].contains("⏎ send · esc aside") && out[29].contains("it gets this when its step ends, 30s so far"), "{out:#?}");
        assert!(out[top + 1].starts_with("│ also look at the corks") && out[29].ends_with('╯'), "{out:#?}");
        assert_eq!(f.page.unwrap().across, 56);
        // more than six rows: those around the cursor
        draft.insert(&(0..9).map(|i| format!("\nrow {i}")).collect::<String>());
        let (out, _) = draw(&vm, &ui(&draft), 60, 30);
        assert!(out[28].contains("row 8") && out[23].contains("row 3") && out[22].contains("╭─ to"), "{out:#?}");
        let cursor = |f: &Frame| f.lines.iter().flat_map(|l| &l.spans).filter(|s| s.style.add_modifier.contains(ratatui::style::Modifier::REVERSED)).count();
        // whatever the size, what is typed is in sight
        for (w, h) in (12..=120).step_by(9).flat_map(|w| (1..40).map(move |h| (w, h))) {
            let (out, f) = draw(&vm, &ui(&draft), w, h);
            assert!(f.lines.iter().all(|l| line_width(l) <= w) && out.len() == h, "{w}x{h}");
            assert!(h < 2 || cursor(&f) == 1 && out.iter().any(|l| l.contains("row 8")), "{w}x{h}: {out:#?}");
        }
    }

    /// How a message would get there, for each that one can write to.
    #[test]
    fn the_box_says_how_it_gets_there() {
        let evs = team();
        let way = |evs: &[Event], id: &str| look(evs, id, 100.0).looking.unwrap().way;
        assert_eq!(way(&evs, MAIN), "it gets this at its next step · questions are answered in the chat");
        assert_eq!(way(&evs, "h2"), "it gets this at its next step");
        assert_eq!(way(&evs, "h0"), "finished: the main agent gets this, and may start it again");
        let idle = [&evs[..], &[ev(90.0, MAIN, "turn_end", json!({}))]].concat();
        assert!(way(&idle, MAIN).starts_with("idle: this wakes it · "));
        // where the last one is, in the overview too
        let sent = [&evs[..], &[ev(95.0, "h1", "message", json!({"id": "m", "text": "the corks too"}))]].concat();
        let vm = build(&Session::from_events("s", &sent), &ViewState { now: 100.0, ..Default::default() });
        let (out, _) = draw(&vm, &Ui::default(), 100, 40);
        assert!(out[at(&out, "● search lane")].contains("✉ waiting"), "{out:#?}");
    }

    #[test]
    fn a_page_keeps_its_shape_at_any_size() {
        let mut evs = team();
        evs.push(post(80.0, MAIN, "ask: Merge both? | guess: yes"));
        evs.push(ev(81.0, "h1", "message", json!({"id": "m", "text": "please look at the narrow layout as well, twice"})));
        for id in [MAIN, "h1", "h0"] {
            let vm = look(&evs, id, 100.0);
            for (w, h) in (12..=120).step_by(9).flat_map(|w| (1..40).step_by(3).map(move |h| (w, h))) {
                for from_end in [None, Some(10)] {
                    for focused in [false, true] {
                        let (out, f) = draw(&vm, &Ui { from_end, focused, ..Default::default() }, w, h);
                        assert_eq!(out.len(), h, "{w}x{h}");
                        assert!(f.lines.iter().all(|l| line_width(l) <= w), "{w}x{h}: {out:#?}");
                        assert!(f.hits.iter().all(|x| (x.row as usize) < h && x.cols.end as usize <= w), "{w}x{h}");
                        let Place { len, last, top, room, .. } = f.page.unwrap();
                        assert!(top <= last && last <= len && room <= h, "{w}x{h}");
                    }
                }
            }
        }
    }
}
