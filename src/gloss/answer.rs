//! The window to answer a question in, over the pane or a page: the question in full, its
//! answers a row each, and a last row that opens a box for any other. The `a` key.

use super::*;
use crate::viewmodel::Ask;

/// As wide as it gets: a question reads badly in longer lines.
const WIDEST: usize = 84;
/// The most rows of one answer, and of what is typed.
const ANSWER: usize = 3;
const TYPED: usize = 6;

/// What the window is about: the question as it was when it was opened, whatever is asked by
/// now, and the row the keys are on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asking {
    pub ask: Ask,
    pub row: usize,
}

pub(super) fn lay(f: &mut Frame, vm: &ViewModel, a: &Asking, ui: &Ui, width: usize, height: usize, t: &Theme) -> Place {
    let across = width.min(WIDEST);
    let inner = across.saturating_sub(4).max(1);
    let (dim, fg, gold) = (st(t.dim), st(t.fg), st(t.gold));
    let bold = gold.add_modifier(Modifier::BOLD);
    let q = &a.ask;
    let of = |style: Style, text: &str, most: usize| wrapped(Span::raw(""), text, style, inner, most);

    // the rows to pick from, each with the answer it stands for, or the box
    let blank = crate::draft::Draft::default();
    let draft = ui.draft.as_ref().unwrap_or(&blank);
    let typing = inner.saturating_sub(2).max(1);
    let mut rows: Vec<(Line<'static>, Option<usize>)> = Vec::new();
    if ui.writing {
        let typed = page::typed(draft, typing, TYPED.min(height.saturating_sub(3)).max(1), ui.focused, t);
        rows.extend(typed.into_iter().enumerate().map(|(i, mut l)| {
            l.spans.insert(0, Span::styled(if i == 0 { "› " } else { "  " }, st(t.accent)));
            (l, None)
        }));
    } else {
        let mut add = |i: usize, spans: Vec<(String, Style)>| {
            let on = i == a.row;
            let mark = if on { st(t.accent).add_modifier(Modifier::BOLD) } else { dim };
            let lead = format!("{} {:<2} ", if on { "›" } else { " " }, i + 1);
            let (text, style) = &spans[0];
            let style = if on { style.add_modifier(Modifier::BOLD) } else { *style };
            let mut lines = wrapped(Span::styled(lead, mark), text, style, inner, ANSWER);
            if lines.is_empty() {
                lines.push(Line::default());
            }
            if let (Some(l), [_, rest @ ..]) = (lines.last_mut(), &spans[..]) {
                l.spans.extend(rest.iter().map(|(s, st)| Span::styled(s.clone(), *st)));
            }
            rows.extend(lines.into_iter().map(|l| (l, Some(i))));
        };
        for (i, x) in q.answers.iter().enumerate() {
            let mut spans = vec![(clean(&x.label), fg)];
            if x.guess {
                spans.push(("  my guess".into(), gold));
            }
            // a label alone doesn't say which file it is
            if let Some(what) = x.text.strip_prefix(&x.label).filter(|w| !w.is_empty()) {
                spans.push((format!("  {}", clean(what.trim().trim_matches(['(', ')']).rsplit('/').next().unwrap_or(""))), dim));
            }
            add(i, spans);
        }
        let kept = clean(draft.text());
        let mut other = vec![("Something else".to_string(), fg)];
        if !kept.trim().is_empty() {
            other.push(("  not sent: ".into(), gold));
            other.push((kept, dim));
        }
        add(q.answers.len(), other);
    }

    let gone = vm.gone(q);
    let mut foot = match (gone, &ui.footer) {
        (Some(why), _) => of(gold, &format!("{why}: nothing can be sent · esc"), 2),
        (None, Some(why)) => of(gold, &clean(why), 2),
        (None, None) => {
            let way = vm.asks.iter().find(|x| x.is(q)).map_or(GONE_ON, |x| x.way.as_str());
            [of(dim, way, 2), of(dim, "it counts as a request: before it pushes or installs, an agent may still ask for a yes in the chat", 3)].concat()
        }
    };
    let mut note = q.default.as_ref().map_or(Vec::new(), |d| of(dim, &format!("if no answer: {}", clean(d)), 2));
    let mut question = of(bold, &q.question, usize::MAX);
    // what gives way in a short pane: the blank rows, the notes, then the question's end
    let room = height.saturating_sub(2).max(1);
    let mut gaps = 2;
    let must = rows.len().min(room.saturating_sub(1).max(1));
    let over = |q: &Vec<Line>, n: &Vec<Line>, f: &Vec<Line>, gaps: usize| q.len() + n.len() + f.len() + gaps + must > room;
    if over(&question, &note, &foot, gaps) {
        gaps = 0;
    }
    if gone.is_none() && ui.footer.is_none() && over(&question, &note, &foot, gaps) {
        foot.clear();
    }
    if over(&question, &note, &foot, gaps) {
        note.clear();
    }
    if over(&question, &note, &foot, gaps) {
        question = of(bold, &q.question, room.saturating_sub(must + foot.len()));
    }
    // the rows around the one the keys are on
    let seen = room.saturating_sub(question.len() + note.len() + foot.len() + gaps).clamp(1, rows.len());
    let last_on = rows.iter().rposition(|r| r.1 == Some(a.row)).unwrap_or(0);
    let from = (last_on + 1).saturating_sub(seen);
    let mut body = [question, note].concat();
    if gaps > 0 {
        body.push(Line::default());
    }
    let first = body.len();
    let shown: Vec<_> = rows.into_iter().skip(from).take(seen).collect();
    let hits: Vec<(usize, usize)> = shown.iter().enumerate().filter_map(|(r, (_, i))| Some((first + r, (*i)?))).collect();
    body.extend(shown.into_iter().map(|r| r.0));
    if gaps > 0 {
        body.push(Line::default());
    }
    body.extend(foot);
    body.truncate(room);

    let open: Vec<&Ask> = vm.asks.iter().filter(|x| x.here()).collect();
    let right = match open.iter().position(|x| x.is(q)) {
        Some(i) if open.len() > 1 => format!("{} of {} · ← →", i + 1, open.len()),
        _ => String::new(),
    };
    let title = if q.who.is_empty() { "? needs you".to_string() } else { format!("? {} needs you", clean(&q.who)) };
    let mut window = card(&title, &right, body, across, t.gold, Style::default().fg(t.bg).bg(t.gold).add_modifier(Modifier::BOLD));
    let keys = if ui.writing { "⏎ send · esc back" } else { "⏎ or its number sends it · esc" };
    edge(&mut window, vec![Span::styled(keys, dim)], across, gold);
    let n = window.len();
    let (x, y) = popup::over(f, window, across, width, height);
    f.hits = hits.into_iter().filter(|(r, _)| y + r + 1 < height).map(|(r, i)| Hit { row: (y + r + 1) as u16, cols: x as u16..(x + across) as u16, target: HitTarget::Answer(i), again: false }).collect();
    Place { len: n, top: 0, last: 0, room: n, across: if ui.writing { typing } else { 0 } }
}

/// The way to a helper that finished while its question was open.
const GONE_ON: &str = "finished: the main agent gets this, and may start it again";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::TextOnly;
    use crate::model::{MAIN, Session};
    use crate::store::Event;
    use crate::render::ViewState;
    use serde_json::json;

    fn ev(ts: f64, agent: &str, kind: &str, data: serde_json::Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn st(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(crate::format::parse(text)).unwrap())
    }
    fn events() -> Vec<Event> {
        vec![
            ev(0.0, MAIN, "prompt", json!({})),
            ev(1.0, "h1", "agent_start", json!({"label": "search lane"})),
            st(2.0, MAIN, "goal: Ship it\ndoing: Waiting for a word\nask: The pane is built and tested. Shall I merge it into main and install it on this computer? | options: Merge and install; Only merge, no install; Not now | guess: Only merge, no install | default: nothing happens"),
            st(3.0, "h1", "artifact pick: a=/x/icon-a.png b=/x/icon-b.png\nask: Which icon?"),
        ]
    }
    fn vm(evs: &[Event], page: Option<&str>) -> ViewModel {
        crate::viewmodel::build(&Session::from_events("s", evs), &ViewState { now: 60.0, agent: page.map(str::to_string), ..Default::default() })
    }
    fn draw(vm: &ViewModel, ui: &Ui, width: usize, height: usize) -> (Vec<String>, Vec<Hit>) {
        let f = super::super::frame(vm, ui, 0, 0, width, height, &Theme::default(), &TextOnly);
        assert_eq!(f.lines.len(), height);
        (f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect(), f.hits)
    }
    fn on(vm: &ViewModel, i: usize, row: usize) -> Ui {
        Ui { focused: true, asking: Some(Asking { ask: vm.asks[i].clone(), row }), ..Default::default() }
    }

    #[test]
    fn the_question_in_full_and_a_row_for_each_answer() {
        let vm = vm(&events(), None);
        let (out, hits) = draw(&vm, &on(&vm, 0, 1), 88, 40);
        let at = |s: &str| out.iter().rposition(|l| l.contains(s)).unwrap_or_else(|| panic!("no {s:?} in {out:#?}"));
        let rows = [at("? needs you"), at("Shall I merge it"), at("if no answer: nothing happens"), at("  1  Merge and install"), at("› 2  Only merge, no install  my guess"), at("  3  Not now"), at("  4  Something else"), at("at its next step"), at("counts as a request"), at("⏎ or its number")];
        assert!(rows.is_sorted(), "{rows:?} {out:#?}");
        assert!(out[rows[0]].contains("1 of 2 · ← →"), "{out:#?}");
        assert!(out.iter().all(|l| !l.contains("options")), "{out:#?}");
        // a click on a row picks that row, and there is nothing else to click
        assert!(hits.iter().all(|h| matches!(h.target, HitTarget::Answer(_))));
        for (i, r) in [(0, rows[3]), (1, rows[4]), (2, rows[5]), (3, rows[6])] {
            assert_eq!(hit_at(&hits, 40, r as u16), Some(HitTarget::Answer(i)));
        }
        // a set: its labels, and which files they are
        let (out, _) = draw(&vm, &on(&vm, 1, 0), 88, 40);
        assert!(out.iter().any(|l| l.contains("? search lane needs you")) && out.iter().any(|l| l.contains("› 1  a  icon-a.png")), "{out:#?}");
    }

    #[test]
    fn the_box_for_any_other_answer() {
        let vm = vm(&events(), Some("h1"));
        let draft = Some(crate::draft::Draft::new("neither, make it calmer"));
        let ui = Ui { draft: draft.clone(), ..on(&vm, 0, 2) };
        let (out, _) = draw(&vm, &ui, 88, 40);
        assert!(out.iter().any(|l| l.contains("› 3  Something else  not sent: neither, make it calmer")), "{out:#?}");
        let (out, hits) = draw(&vm, &Ui { writing: true, ..ui }, 88, 40);
        assert!(out.iter().any(|l| l.contains("│ › neither, make it calmer")) && out.iter().any(|l| l.contains("⏎ send · esc back")), "{out:#?}");
        assert_eq!(out.iter().filter(|l| l.contains("neither")).count(), 1, "not in the page's own box: {out:#?}");
        assert!(hits.is_empty() && !out.iter().any(|l| l.contains("Something else")));
    }

    #[test]
    fn the_window_says_when_it_is_too_late() {
        let mut evs = events();
        let before = vm(&evs, None);
        evs.push(st(10.0, MAIN, "ask: Push it?"));
        let (out, _) = draw(&vm(&evs, None), &on(&before, 0, 0), 88, 40);
        assert!(out.iter().any(|l| l.contains("Shall I merge it")) && out.iter().any(|l| l.contains("it asks something else by now: nothing can be sent")), "{out:#?}");
        evs.push(st(11.0, MAIN, "ask: -"));
        let (out, _) = draw(&vm(&evs, None), &on(&before, 0, 0), 88, 40);
        assert!(out.iter().any(|l| l.contains("it no longer asks this")), "{out:#?}");
    }

    /// The row the keys are on is in sight in any pane that has room for one.
    #[test]
    fn it_fits_any_pane() {
        let vm = vm(&events(), None);
        for (width, height) in [(88, 49), (60, 20), (40, 16), (40, 10), (30, 8), (24, 6), (211, 48)] {
            for row in 0..4 {
                let (out, hits) = draw(&vm, &on(&vm, 0, row), width, height);
                assert!(out.iter().all(|l| w(l) <= width), "{width}x{height}: {out:#?}");
                assert!(hits.iter().any(|h| h.target == HitTarget::Answer(row)), "{width}x{height}, row {row}: {out:#?}");
                assert!(out.iter().any(|l| l.contains(&format!("› {}", row + 1))), "{width}x{height}, row {row}: {out:#?}");
                assert!(out.iter().any(|l| l.contains("The pane")), "{width}x{height}: {out:#?}");
            }
            let (out, _) = draw(&vm, &Ui { writing: true, draft: Some(crate::draft::Draft::new("calmer")), ..on(&vm, 0, 3) }, width, height);
            assert!(out.iter().any(|l| l.contains("› calmer")), "{width}x{height}: {out:#?}");
        }
        for (width, height) in [(0, 0), (1, 1), (5, 2), (12, 3), (13, 4)] {
            draw(&vm, &on(&vm, 0, 2), width, height);
            draw(&vm, &Ui { writing: true, ..on(&vm, 0, 2) }, width, height);
        }
    }

    /// The band: how to answer, then where the answer is.
    #[test]
    fn the_band_follows_the_answer() {
        let mut evs = vec![ev(0.0, MAIN, "prompt", json!({})), st(2.0, MAIN, "ask: Merge it? | guess: yes")];
        let band = |evs: &[Event]| {
            let vm = vm(evs, None);
            let (out, hits) = draw(&vm, &Ui::default(), 88, 30);
            let i = out.iter().position(|l| l.contains("Merge it?")).unwrap();
            assert_eq!(hit_at(&hits, 5, i as u16), Some(HitTarget::Ask));
            let end = i + out[i..].iter().position(|l| l.starts_with('╰')).unwrap();
            (out[i - 1].clone(), out[end].clone())
        };
        let (top, end) = band(&evs);
        assert!(top.starts_with("╭─ ? needs you ") && end.starts_with("╰─ a to answer ─"), "{top}\n{end}");
        evs.push(ev(50.0, MAIN, "message", json!({"id": "m", "text": "Yes", "answers": {"question": "Merge it?", "since": 2.0}})));
        let (top, end) = band(&evs);
        assert!(top.starts_with("╭─ answered ") && end.contains("✉ Yes · waiting for its next step · a to change it"), "{top}\n{end}");
        evs.extend([ev(55.0, MAIN, "message_read", json!({"id": "m"})), ev(58.0, MAIN, "command", json!({"summary": "x", "ok": true}))]);
        let (top, end) = band(&evs);
        assert!(top.starts_with("╭─ answered ") && end.contains("✉ Yes · picked up 5s ago"), "{top}\n{end}");
        // a prompt of Claude Code's is answered there
        let evs = [ev(0.0, MAIN, "prompt", json!({})), ev(2.0, MAIN, "waiting", json!({"tool": "AskUserQuestion", "summary": "AskUserQuestion", "question": "Merge it?"}))];
        assert!(band(&evs).1.starts_with("╰─ a takes you there to answer ─"));
        // on another agent's page it is one line
        let vm = vm(&events(), Some("h1"));
        let mut first = vm.clone();
        first.ask = Some(vm.asks[1].clone());
        let (out, hits) = draw(&first, &Ui::default(), 100, 30);
        let i = out.iter().position(|l| l.contains("? main session needs you")).unwrap();
        assert!(out[i].ends_with("a to answer") && hit_at(&hits, 5, i as u16) == Some(HitTarget::Ask), "{}", out[i]);
    }
}
