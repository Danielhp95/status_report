//! What goes in the rows nothing else needs, under a column that ends before the one beside
//! it and at the pane's foot: the picture being worked on, how far each helper is, and the
//! last steps. It only ever takes blank cells.

use super::*;
use crate::viewmodel::{NOT_KNOWN, Picture, StepRow};

/// A picture is drawn from this many rows on, or as wide as there is room: smaller, it can't
/// be judged.
const LARGE: usize = 8;
/// What stands beside a picture has at least this many cells.
const BESIDE: usize = 48;
/// Cells between a picture and that.
const APART: usize = 3;

/// What there is to show, each until it has found its place.
pub(super) struct Spare<'a> {
    vm: &'a ViewModel,
    cx: &'a Cx<'a>,
    pictures: Vec<(usize, Option<usize>)>,
    bars: bool,
    steps: bool,
    /// The set whose pictures it drew.
    pub(super) drew: Option<usize>,
    /// The rows free at the pane's foot, while a column is filled.
    pub(super) foot: usize,
}

/// The pictures worth showing there, first the one being worked on; a set that the user
/// closed is not among them.
pub(super) fn pictures(vm: &ViewModel, ui: &Ui) -> impl Iterator<Item = (usize, Option<usize>)> {
    vm.pictures().into_iter().filter(|p| !ui.closed.contains(&vm.artifacts[p.0].name))
}

impl<'a> Spare<'a> {
    pub(super) fn new(vm: &'a ViewModel, cx: &'a Cx<'a>) -> Spare<'a> {
        let shows = |n: &str| !vm.layout.hide.iter().any(|h| h == n || h == "spare");
        // a terminal without pictures would show their names, which the artifacts have
        let drawable = |p: &Picture| cx.gfx.draw(p, "spare", 1, 1).is_some();
        let one = |&(g, k): &(usize, Option<usize>)| vm.artifacts[g].items[k.unwrap_or(0)].picture.as_ref();
        let pictures = pictures(vm, cx.ui).filter(|p| shows("picture") && !drawn_open(&vm.artifacts[p.0], p.0, cx) && one(p).is_some_and(drawable)).collect();
        Spare { vm, cx, pictures, bars: shows("bars"), steps: shows("spare"), drew: None, foot: 0 }
    }

    /// As much of it as `rows` rows of `width` cells hold: a picture, the largest that leaves
    /// each helper its bar, and what there is after it beside or under that.
    pub(super) fn fill(&mut self, width: usize, rows: usize, out: &mut Vec<Placement>) -> Rows {
        let under = self.bars(width, usize::MAX).map_or(0, |b| b.0.len() + 1);
        let rest = self.bars || self.steps;
        for &(g, k) in &self.pictures {
            let set = &self.vm.artifacts[g];
            let room = rows.saturating_sub(1);
            let Some(k) = k else {
                // a set to choose from, side by side
                let images = set.items.iter().filter_map(|i| i.picture.clone()).collect::<Vec<_>>();
                let drawn = [room.saturating_sub(under), room].into_iter().find_map(|room| {
                    let least = LARGE.min(room);
                    let p = crate::viewmodel::Panel { id: "spare".into(), kind: crate::panel::Kind::Image, images: images.clone(), rows: Some(room), ..Default::default() };
                    let mut placed = Vec::new();
                    let (lines, at) = panels::image_cells(&p, width.saturating_sub(2), self.cx, &mut placed);
                    let wide = |p: &Placement| p.rows >= least || p.cols + 1 >= width.saturating_sub(2) / images.len();
                    (room > 2 && lines.len() <= room && placed.len() == images.len() && placed.iter().all(wide)).then_some((lines, at, placed))
                });
                let Some((lines, at, placed)) = drawn else { continue };
                out.extend(placed);
                let title = self.title("LATEST PICTURES", set.title.as_deref().unwrap_or(&set.name), &set.who, set.age_s);
                let hits = at.into_iter().map(|(r, c, k)| (r + 1, c.start + 2..c.end + 2, HitTarget::Artifact { group: g, item: Some(k) })).collect();
                return self.with(g, title, None, (lines, hits), width, rows);
            };
            let item = &set.items[k];
            let Some(pic) = &item.picture else { continue };
            // the most cells it can have beside the rest, above the bars, and alone
            let beside = size(pic, width.saturating_sub(2 + BESIDE + APART), room, self.cx).filter(|_| rest);
            let above = size(pic, width.saturating_sub(2), room.saturating_sub(under), self.cx);
            let alone = || size(pic, width.saturating_sub(2), room, self.cx);
            let area = |s: &Option<(usize, usize)>| s.map_or(0, |(c, r)| c * r);
            let (at, side) = if area(&beside) > area(&above) { (beside, true) } else { (above.or_else(alone), false) };
            let Some((cols, high)) = at else { continue };
            let Some((placement, lines)) = self.cx.gfx.draw(pic, "spare/0", cols, high) else { continue };
            out.push(placement);
            let title = self.title("LATEST PICTURE", &item.name, &item.who, item.age_s);
            let target = HitTarget::Artifact { group: g, item: Some(k) };
            let hits = std::iter::once((0, 0..width, target)).chain((0..lines.len()).map(|r| (r + 1, 2..2 + cols, target))).collect();
            return self.with(g, title, side.then_some(cols), (lines, hits), width, rows);
        }
        self.list(width, rows)
    }

    /// `body`, a picture's rows, under its title, and what there is after it: under that, or
    /// beside it when it takes `side` cells. `hits` count from the title.
    fn with(&mut self, group: usize, title: Line<'static>, side: Option<usize>, (body, mut hits): Rows, width: usize, rows: usize) -> Rows {
        self.drew = Some(group);
        self.pictures.clear();
        let indent = |l: Line<'static>| {
            let mut s = vec![Span::raw("  ")];
            s.extend(l.spans);
            Line::from(s)
        };
        let mut lines = vec![fit(title, width)];
        let body: Vec<Line<'static>> = body.into_iter().map(indent).collect();
        if let Some(cols) = side {
            let x = 2 + cols + APART;
            let (right, rh) = self.list(width - x, rows - 1);
            hits.extend(rh.into_iter().map(|(r, c, h)| (r + 1, c.start + x..c.end + x, h)));
            lines.extend(join(vec![(body, 2 + cols), (right, width - x)], APART));
        } else {
            lines.extend(body);
            let (more, mh) = self.list(width, rows.saturating_sub(lines.len() + 1));
            if !more.is_empty() {
                lines.push(Line::default());
                hits.extend(mh.into_iter().map(|(r, c, h)| (r + lines.len(), c, h)));
                lines.extend(more);
            }
        }
        (lines, hits)
    }

    /// The bars, then the steps, as much as fits.
    fn list(&mut self, width: usize, rows: usize) -> Rows {
        let (mut lines, mut hits) = self.bars(width, rows).unwrap_or_default();
        self.bars &= lines.is_empty();
        let from = lines.len() + usize::from(!lines.is_empty());
        if let Some((ls, hs)) = self.steps(width, rows.saturating_sub(from)) {
            self.steps = false;
            lines.resize(from, Line::default());
            hits.extend(hs.into_iter().map(|(r, c, h)| (r + from, c, h)));
            lines.extend(ls);
        }
        (lines, hits)
    }

    fn title(&self, what: &str, name: &str, who: &str, age_s: f64) -> Line<'static> {
        let t = self.cx.t;
        let who = if who.is_empty() { "main".to_string() } else { clean(who) };
        Line::from(vec![
            Span::styled("▌ ", st(t.accent)),
            Span::styled(what.to_string(), st(t.fg).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {} · {who} · {} ago", clean(name), ago(age_s)), st(t.dim)),
        ])
    }

    fn agent(&self, id: &str) -> Option<HitTarget> {
        self.vm.everyone.iter().position(|w| w.id == id).map(HitTarget::Agent)
    }

    /// A bar for each helper at work: its own count, else the steps of its plan.
    fn bars(&self, width: usize, rows: usize) -> Option<Rows> {
        let t = self.cx.t;
        let num = |x: f64| if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x:.1}") };
        let all: Vec<(&crate::viewmodel::AgentRow, f64, String)> = self
            .vm
            .agents
            .iter()
            .filter(|a| a.running)
            .filter_map(|a| match &a.progress {
                Some(p) => Some((a, p.frac?, format!("{}/{}", num(p.done), num(p.total?)))),
                None if a.steps_total > 1 => Some((a, a.steps_done as f64 / a.steps_total as f64, format!("{}/{}", a.steps_done, a.steps_total))),
                None => None,
            })
            .collect();
        // a last row for how many more there are; a title over little else is no use
        let shown = if all.len() < rows { all.len() } else { rows.saturating_sub(2) };
        if !self.bars || all.is_empty() || shown < all.len().min(3) {
            return None;
        }
        let iw = width.saturating_sub(2);
        let most = |f: &dyn Fn(&(&crate::viewmodel::AgentRow, f64, String)) -> usize| all.iter().map(f).max().unwrap_or(0);
        let vw = most(&|b| w(&b.2));
        let nw = most(&|b| w(&b.0.name)).min(iw.saturating_sub(vw + 2 + 10));
        // after the count how long, then how fast, as far as the names and a bar leave room
        let said = |a: &crate::viewmodel::AgentRow, much: usize| -> String {
            let Some(p) = a.progress.as_ref().filter(|_| much > 0) else { return String::new() };
            let left = p.left().filter(|(_, l)| much > 1 || *l != NOT_KNOWN).map(|(what, l)| format!("  {what} {}", clean(l)));
            let rate = p.rate.as_ref().filter(|_| much > 1).map(|r| format!("  {}", clean(r)));
            left.into_iter().chain(rate).collect()
        };
        let room = iw.saturating_sub(nw + vw + 2);
        let (much, sw) = [2, 1].map(|m| (m, most(&|b| w(&said(b.0, m))))).into_iter().find(|(_, sw)| room >= sw + 10).unwrap_or((0, 0));
        let bw = (room - sw).max(4);
        let mut body: Vec<Line<'static>> = Vec::new();
        for (a, frac, value) in &all[..shown] {
            let mut spans = pad_to(Line::from(Span::styled(clean(&a.name), st(t.fg))), nw).spans;
            spans.push(Span::raw(" "));
            spans.extend(panels::bar(*frac, bw, t));
            spans.push(Span::styled(format!(" {value:>vw$}"), st(if *frac >= 1.0 { t.sage } else { t.dim })));
            spans.push(Span::styled(said(a, much), st(t.dim)));
            body.push(Line::from(spans));
        }
        if shown < all.len() {
            body.push(Line::from(Span::styled(format!("… {} more", all.len() - shown), st(t.dim))));
        }
        let hits = all[..shown].iter().enumerate().filter_map(|(r, b)| Some((r + 1, 0..width, self.agent(&b.0.id)?))).collect();
        Some((section("HOW FAR EACH HELPER IS", "", body, width, t), hits))
    }

    /// The steps that no other row shows: the main agent's and those of the helpers at work,
    /// after what the card and their own rows have of them.
    fn steps(&self, width: usize, rows: usize) -> Option<Rows> {
        let t = self.cx.t;
        let (main, helper) = (self.cx.steps.main, self.cx.steps.helper);
        let at_work = || self.vm.agents.iter().filter(|a| a.running);
        let mut all: Vec<(&str, &str, &StepRow)> = Vec::new();
        all.extend(self.vm.steps.iter().skip(main).chain(&self.vm.earlier).map(|s| (crate::model::MAIN, "", s)));
        all.extend(at_work().flat_map(|a| a.steps.iter().skip(helper).map(|s| (a.id.as_str(), a.name.as_str(), s))));
        // one that runs is there in its agent's row already
        all.retain(|s| s.2.state != "running");
        if !self.steps || all.is_empty() || rows < 3 {
            return None;
        }
        // cut here, it is better off at the foot, if nothing else wants that
        if all.len() >= rows && self.foot > rows && self.pictures.is_empty() {
            return None;
        }
        all.sort_by(|a, b| a.2.age_s.total_cmp(&b.2.age_s));
        let iw = width.saturating_sub(2);
        let line = |(_, who, s): &(&str, &str, &StepRow)| {
            let (glyph, gs) = if s.state == "failed" { ("✗ ", st(t.error)) } else { ("✓ ", st(mix(t.sage, t.bg, 0.4))) };
            let who = if who.is_empty() { String::new() } else { format!("{} › ", clean(who)) };
            flush(vec![Span::styled(glyph, gs), Span::styled(who, st(t.dim)), Span::styled(clean(&s.text), st(t.fg))], vec![Span::styled(format!("{:>4} ago", ago(s.age_s)), st(t.dim))], iw)
        };
        let shown = &all[..all.len().min(rows - 1)];
        // each goes on from steps that are drawn above
        let goes_on = |id: &str| if id == crate::model::MAIN { main > 0 && !self.vm.steps.is_empty() } else { helper > 0 };
        let title = if shown.iter().all(|s| goes_on(s.0)) { "EARLIER STEPS" } else { "LATEST STEPS" };
        let hits = shown.iter().enumerate().filter_map(|(r, s)| Some((r + 1, 0..width, self.agent(s.0)?))).collect();
        Some((section(title, "", shown.iter().map(line).collect(), width, t), hits))
    }
}

/// The cells a picture takes in at most `width`×`rows`, when that is enough to judge it by. In
/// steps of rows, so that one more or less in the pane doesn't make it another picture.
fn size(pic: &Picture, width: usize, rows: usize, cx: &Cx) -> Option<(usize, usize)> {
    let (cols, high) = crate::graphics::fit_cells(pic.w, pic.h, width, rows / 4 * 4, cx.gfx.cell_hw());
    (cols > 0 && (high >= LARGE || cols >= width)).then_some((cols, high))
}

#[cfg(test)]
mod tests {
    use crate::gloss::{Frame, Hit, HitTarget, Ui, frame};
    use crate::graphics::{Graphics, TextOnly};
    use crate::kitty::Kitty;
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
    fn png(dir: &std::path::Path, name: &str, w: u32, h: u32) -> String {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        std::fs::write(dir.join(name), b).unwrap();
        dir.join(name).to_string_lossy().into()
    }
    fn picture(ts: f64, agent: &str, path: &str) -> Event {
        ev(ts, agent, "artifact", json!({"kind": "picture", "target": path, "temporary": true, "own": true}))
    }
    const NAMES: [&str; 11] = ["Tutorials", "Follow-ups", "Player", "Status pane", "Inside tricks", "Flips", "Fulls", "Vertical kicks", "Outside", "Research", "Layouts"];
    /// `n` helpers at work, each with a plan of six, one step into it more than the last.
    fn crew(n: usize) -> Vec<Event> {
        let mut evs = vec![
            ev(0.0, MAIN, "prompt", json!({})),
            post(1.0, MAIN, "goal: An offline app of every trick\ndoing: Putting the icon in the app\nnext: publish it\nplan:\n- [x] Map the site\n- [>] The icon\n- [ ] Test it"),
            post(2.0, MAIN, &(0..if n > 9 { 9 } else { 0 }).map(|i| format!("add: Piece {i}\n")).collect::<String>()),
            ev(990.0, MAIN, "command", json!({"id": "m", "tool": "Bash", "summary": "Draw the icon again", "ok": true})),
        ];
        for (i, name) in NAMES.iter().take(n).enumerate() {
            let id = format!("h{i}");
            let plan: String = (0..6).map(|k| format!("- [{}] part {k}\n", if k < i % 6 { "x" } else { " " })).collect();
            evs.push(ev(10.0 + i as f64, &id, "agent_start", json!({"label": name})));
            evs.push(post(30.0, &id, &format!("doing: On part {}\nplan:\n{plan}", i % 6)));
            evs.push(ev(900.0 + i as f64, &id, "command", json!({"id": "c", "tool": "Bash", "summary": format!("Look at {name}"), "ok": true})));
        }
        evs
    }
    fn at(evs: &[Event]) -> ViewModel {
        build(&Session::from_events("s", evs), &ViewState { now: 1000.0, seen_at: Some(999.0), title: "tricking".into(), ..Default::default() })
    }
    fn without(vm: &ViewModel) -> ViewModel {
        let mut v = vm.clone();
        v.layout.hide.push("spare".into());
        v
    }
    fn draw_with(vm: &ViewModel, w: usize, h: usize, scroll: usize, gfx: &dyn Graphics) -> (Vec<String>, Frame) {
        let f = frame(vm, &Ui::default(), scroll, 0, w, h, &Theme::default(), gfx);
        assert_eq!(f.lines.len(), h, "{w}x{h}");
        assert!(f.lines.iter().all(|l| line_width(l) <= w), "{w}x{h}");
        (f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.replace(crate::kitty::PLACEHOLDER, "▒").chars().filter(|c| !('\u{300}'..'\u{370}').contains(c) && unicode_width::UnicodeWidthChar::width(*c) != Some(0)).collect::<String>()).collect()).collect(), f)
    }
    fn draw(vm: &ViewModel, w: usize, h: usize) -> (Vec<String>, Frame) {
        draw_with(vm, w, h, 0, &Kitty::new(Some(2.0), 1))
    }
    fn row(t: &[String], what: &str) -> usize {
        t.iter().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what:?} in {t:#?}"))
    }
    /// The cells `from..to` of each row.
    fn cut(t: &[String], from: usize, to: usize) -> Vec<String> {
        t.iter().map(|l| l.chars().skip(from).take(to - from).collect::<String>().trim_end().to_string()).collect()
    }

    /// The user's screen: a short card on the left, eleven helpers on the right, and no
    /// layout asked for.
    #[test]
    fn a_column_that_ends_early_shows_the_picture_the_bars_and_the_steps() {
        let d = tempfile::tempdir().unwrap();
        let mut evs = crew(11);
        evs.push(picture(700.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        evs.push(picture(995.0, "h6", &png(d.path(), "frames.png", 1760, 1488)));
        let (t, f) = draw(&at(&evs), 211, 48);
        assert!(t[row(&t, "╭─ now")].contains("▌ WORK"), "side by side: {t:#?}");
        let left = cut(&t, 0, 105);
        let (card, pic, bars) = (row(&left, "╰──"), row(&left, "▌ LATEST PICTURE"), row(&left, "▌ HOW FAR EACH HELPER IS"));
        assert!(card + 1 < pic && left[card + 1].is_empty(), "a blank row between: {left:#?}");
        assert!(pic < bars, "{left:#?}");
        assert!(left[pic].contains("icon.png") && left[pic].contains("main") && left[pic].contains("5m ago"), "{}", left[pic]);
        // the one icon, as wide as the column lets it be
        assert_eq!(f.placements.iter().map(|p| (p.path.ends_with("icon.png"), p.rows >= 8)).collect::<Vec<_>>(), [(true, true)]);
        // a bar for each, with the numbers its row at the right has
        for (i, name) in NAMES.iter().enumerate() {
            let l = left[bars + 1..bars + 12].iter().find(|l| l.contains(name)).unwrap_or_else(|| panic!("no bar for {name}: {left:#?}"));
            assert!(l.ends_with(&format!("{}/6", i % 6)), "{l}");
            assert_eq!(l.contains('━'), i % 6 > 0, "{l}");
        }
        // the last steps where there is still room, but for those that have a row already: the
        // card has the main agent's
        let steps = row(&t, "▌ LATEST STEPS");
        assert!(steps > row(&t, "▌ SINCE YOU LOOKED") && t[steps + 1].contains("✓ Layouts › Look at Layouts") && t[steps + 1].ends_with("1m ago"), "the newest first: {t:#?}");
        assert_eq!(t.iter().filter(|l| l.contains("Draw the icon again")).count(), 1, "{t:#?}");
        // the row of columns is as high as its work alone makes it
        let (bare, _) = draw(&without(&at(&evs)), 211, 48);
        let end = row(&t, "▌ ARTIFACTS");
        assert_eq!(end, row(&bare, "▌ ARTIFACTS"));
        assert_eq!(cut(&t[..end], 105, 211), cut(&bare[..end], 105, 211), "the other column is as it was");
        // with fewer helpers, all three are in the column
        let mut evs = crew(3);
        evs.push(post(3.0, MAIN, &(0..24).map(|i| format!("add: Piece {i}\n")).collect::<String>()));
        evs.push(picture(700.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        let left = cut(&draw(&at(&evs), 211, 40).0, 0, 105);
        assert!(row(&left, "▌ LATEST PICTURE") < row(&left, "▌ HOW FAR EACH HELPER IS") && row(&left, "▌ HOW FAR EACH HELPER IS") < row(&left, "▌ LATEST STEPS"), "{left:#?}");
    }

    /// It writes in cells that were blank and in no other, whatever the pane's size, so it can
    /// push nothing down and nothing off.
    #[test]
    fn it_takes_blank_cells_only() {
        let d = tempfile::tempdir().unwrap();
        for n in [0, 1, 3, 11] {
            let mut evs = crew(n);
            evs.push(picture(700.0, MAIN, &png(d.path(), "icon.png", 1200, 800)));
            for asks in [false, true] {
                if asks {
                    evs.push(post(998.0, MAIN, "ask: Publish it? | guess: yes"));
                }
                let mut vm = at(&evs);
                for columns in [false, true] {
                    if columns {
                        vm.layout.rows = vec![vec!["now".into(), "plan".into()]];
                        vm.layout.show = vec!["now".into(), "plan".into()];
                    }
                    for w in [30, 88, 130, 211] {
                        for h in (4..70).step_by(6) {
                            let ((with, _), (bare, _)) = (draw(&vm, w, h), draw(&without(&vm), w, h));
                            for (y, (a, b)) in with.iter().zip(&bare).enumerate() {
                                let mut a = a.chars();
                                for (x, c) in b.chars().enumerate() {
                                    let got = a.next();
                                    assert!(c == ' ' || got == Some(c), "{n} helpers, {w}x{h}, cell {x},{y}: {c:?} became {got:?}\n{with:#?}\n{bare:#?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// A title over nothing but a count says less than blank rows do.
    #[test]
    fn a_few_bars_or_none() {
        let vm = at(&crew(11));
        let mut seen = std::collections::BTreeSet::new();
        for h in 10..70 {
            for w in [88, 211] {
                let (t, _) = draw(&vm, w, h);
                let Some(at) = t.iter().position(|l| l.contains("▌ HOW FAR")) else { continue };
                // beside the work its own column alone
                let t = if at < row(&t, "▌ SINCE") { cut(&t, 0, 105) } else { t };
                let Some(at) = t.iter().position(|l| l.contains("▌ HOW FAR EACH HELPER IS")) else { continue };
                let bars = t[at + 1..].iter().take_while(|l| l.contains("/6 ") || l.trim_end().ends_with("/6")).count();
                assert!(bars >= 3, "{w}x{h}: {t:#?}");
                assert!(bars == 11 || t[at + 1 + bars].trim_start().starts_with(&format!("… {} more", 11 - bars)), "{w}x{h}: {t:#?}");
                seen.insert(bars);
            }
        }
        assert!(seen.contains(&11) && seen.len() > 1, "{seen:?}");
    }

    /// Without pictures in the terminal the rows go to the bars and the steps.
    #[test]
    fn no_picture_where_none_can_be_drawn() {
        let d = tempfile::tempdir().unwrap();
        let mut evs = crew(11);
        evs.push(picture(700.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        let (t, _) = draw_with(&at(&evs), 211, 48, 0, &TextOnly);
        assert!(!t.iter().any(|l| l.contains("LATEST PICTURE") || l.contains("▣")), "{t:#?}");
        assert!(row(&t, "▌ HOW FAR EACH HELPER IS") < row(&t, "▌ LATEST STEPS"));
        // and none at all when the user would rather not
        let mut vm = at(&evs);
        vm.layout.hide = vec!["picture".into()];
        let (t, f) = draw(&vm, 211, 48);
        assert!(f.placements.is_empty() && t.iter().any(|l| l.contains("▌ HOW FAR EACH HELPER IS")), "{t:#?}");
    }

    /// Too small to judge, a picture is not drawn; and one row more or less does not make it
    /// another size, which the terminal would have to read and scale again.
    #[test]
    fn a_picture_is_large_and_keeps_its_size() {
        let d = tempfile::tempdir().unwrap();
        for (w, h) in [(1200, 400), (1000, 1000), (1080, 2400)] {
            let mut evs = crew(11);
            evs.push(picture(700.0, MAIN, &png(d.path(), &format!("{w}.png"), w, h)));
            let vm = at(&evs);
            let mut sizes = std::collections::BTreeSet::new();
            for height in 14..80 {
                let (t, f) = draw(&vm, 211, height);
                for p in &f.placements {
                    assert!(p.rows >= 8 || p.cols >= 90, "{height}: {p:?}\n{t:#?}");
                    sizes.insert((p.cols, p.rows));
                }
            }
            assert!(!sizes.is_empty() && sizes.len() <= 5, "{w}x{h}: {sizes:?}");
        }
    }

    /// One column: what is left is at the pane's foot, and goes to "since you looked" while
    /// that is read.
    #[test]
    fn a_pane_of_one_column_has_it_at_its_foot() {
        let d = tempfile::tempdir().unwrap();
        let mut evs = crew(1);
        evs.push(picture(700.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        let (t, f) = draw(&at(&evs), 88, 49);
        assert!(row(&t, "▌ WORK") > row(&t, "╰──"), "one under another: {t:#?}");
        assert!(row(&t, "▌ LATEST PICTURE") > row(&t, "▌ SINCE YOU LOOKED"), "{t:#?}");
        assert_eq!(f.placements.len(), 1);
        evs.extend((0..60).map(|i| post(100.0 + i as f64, MAIN, &format!("note: entry {i}"))));
        assert_eq!(draw(&at(&evs), 88, 49).1.placements.len(), 1);
        let (t, f) = draw_with(&at(&evs), 88, 49, 1, &Kitty::new(Some(2.0), 1));
        assert!(f.placements.is_empty() && !t.iter().any(|l| l.contains("LATEST PICTURE")), "{t:#?}");
    }

    /// The pictures a question is about are drawn there, large, instead of in their own row.
    #[test]
    fn a_set_to_choose_from_is_drawn_once() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (png(d.path(), "a.png", 800, 600), png(d.path(), "b.png", 800, 600));
        let mut evs = crew(9);
        evs.push(picture(990.0, MAIN, &png(d.path(), "later.png", 1200, 400)));
        evs.push(post(995.0, MAIN, &format!("artifact pick: a={a} b={b} \"which icon?\"\nask: A or B?")));
        let vm = at(&evs);
        let gi = vm.artifacts.iter().position(|g| g.name == "pick").unwrap();
        let own = |f: &Frame| f.hits.iter().filter(|h| !h.again && h.target.group() == Some(gi)).map(|h| h.target.item()).collect::<std::collections::BTreeSet<_>>();
        let (t, f) = draw(&vm, 211, 48);
        assert!(t[row(&t, "▌ LATEST PICTURES")].contains("which icon?"), "{t:#?}");
        assert_eq!(f.placements.len(), 2, "each once: {:?}", f.placements);
        assert_eq!(own(&f), [None].into(), "its row in the list is closed");
        for h in 50..75 {
            assert_eq!(draw(&vm, 88, h).1.placements.len(), 2, "{h}: at the foot, or in its row, and once");
        }
        // where it can't be, its row has it, as before
        let (t, f) = draw(&without(&vm), 88, 60);
        assert_eq!((f.placements.len(), own(&f).len()), (2, 3), "{t:#?}");
    }

    /// The mouse opens what is under it; the keys go through the sections as before.
    #[test]
    fn its_cells_open_what_they_show() {
        let d = tempfile::tempdir().unwrap();
        let mut evs = crew(11);
        evs.push(picture(700.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        let vm = at(&evs);
        let ((t, f), (_, bare)) = (draw(&vm, 211, 48), draw(&without(&vm), 211, 48));
        let left = cut(&t, 0, 105);
        let hit = |r: usize| crate::gloss::hit_at(&f.hits, 30, r as u16);
        let icon = vm.artifacts.iter().position(|g| g.name == "icon.png").unwrap();
        let pic = row(&left, "▌ LATEST PICTURE");
        assert_eq!((hit(pic), hit(pic + 3)), (Some(HitTarget::Artifact { group: icon, item: Some(0) }), Some(HitTarget::Artifact { group: icon, item: Some(0) })));
        let bars = row(&left, "▌ HOW FAR EACH HELPER IS");
        for (r, bar) in left.iter().enumerate().skip(bars + 1).take(NAMES.len()) {
            let Some(HitTarget::Agent(i)) = hit(r) else { panic!("{:?} at {bar}", hit(r)) };
            assert!(bar.contains(&vm.everyone[i].name), "{bar} opens {}", vm.everyone[i].name);
        }
        let keys = |f: &Frame| f.hits.iter().filter(|h| !h.again).cloned().collect::<Vec<Hit>>();
        assert_eq!(keys(&f), keys(&bare));
    }

    /// A helper's name is cut for its bar, and a cell stays between the two.
    #[test]
    fn a_name_cut_for_its_bar_does_not_touch_it() {
        let long = "Read every teacher's list of videos in four languages";
        let mut evs = crew(3);
        evs.extend([ev(20.0, "h9", "agent_start", json!({"label": long})), post(30.0, "h9", "plan:\n- [x] a\n- [ ] b")]);
        let (vm, theme, ui) = (at(&evs), Theme::default(), Ui::default());
        for width in 24..90 {
            let cx = super::Cx { t: &theme, ui: &ui, gfx: &TextOnly, height: 40, steps: super::super::STEPS[0], elsewhere: None, everything: false };
            let (lines, _) = super::Spare::new(&vm, &cx).bars(width, 20).unwrap();
            for l in &lines[1..] {
                let l: String = l.spans.iter().map(|s| s.content.as_ref()).collect();
                let at = l.find(['━', '─']).unwrap();
                assert!(l[..at].ends_with(' '), "{width}: {l:?}");
                assert!(!l.contains("Read") || l.contains(long) || l[..at].trim_end().ends_with('…'), "{width}: {l:?}");
            }
        }
    }

    /// After the count how long a helper still takes, then how fast it goes: where its name and
    /// a bar worth the name leave room for all of it.
    #[test]
    fn a_bar_says_how_long_and_how_fast_where_there_is_room() {
        let mut evs = crew(3);
        evs.extend([post(990.0, "h0", "progress: 57/243 tricks | eta: 12m"), post(990.0, "h1", "progress: 3/9 clips | eta: unknown")]);
        let (vm, theme, ui) = (at(&evs), Theme::default(), Ui::default());
        let bars = |width: usize| -> Vec<String> {
            let cx = super::Cx { t: &theme, ui: &ui, gfx: &TextOnly, height: 40, steps: super::super::STEPS[0], elsewhere: None, everything: false };
            let (lines, _) = super::Spare::new(&vm, &cx).bars(width, 20).unwrap();
            assert!(lines.iter().all(|l| line_width(l) <= width), "{width}: {lines:#?}");
            lines[1..].iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect()
        };
        let ends = |width: usize, with: [&str; 3]| bars(width).iter().zip(with).for_each(|(l, end)| assert!(l.ends_with(end), "{width}: {l:?} and not {end:?}"));
        ends(88, ["─ 57/243  eta ~12m  15.5 tricks/min", "─    3/9  time left not known yet", "─    2/6"]);
        ends(50, ["─ 57/243  eta ~12m", "─    3/9", "─    2/6"]);
        ends(34, ["─ 57/243", "─    3/9", "─    2/6"]);
        for width in 24..100 {
            let all = bars(width);
            // only beside whole names, and each bar begins and ends where the others do
            assert!(!all[0].contains("eta") || all[1].contains("Follow-ups "), "{width}: {all:#?}");
            let cells: Vec<usize> = all.iter().map(|l| l.chars().filter(|c| matches!(c, '━' | '─')).count()).collect();
            assert!(cells.iter().all(|n| *n == cells[0] && (*n >= 10 || !all[0].contains("eta"))), "{width}: {all:#?}");
            assert!(all[0].contains("eta") || !all[0].contains("/min"), "{width}: {all:#?}");
        }
    }

    /// Beside a column that goes on past the pane's end, only the rows on screen are free: a
    /// picture put in the others is cut, which nothing drawn unasked may be.
    #[test]
    fn beside_a_column_longer_than_the_pane_only_rows_on_screen_are_free() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let [icon, map, sheet] = ["icon", "map", "sheet"].map(|n| png(dir.path(), &format!("{n}.png"), 900, 700));
        let evs = [&crew(4)[..], &[post(995.0, MAIN, &format!("panel a: image {icon}\npanel b: image {map}")), picture(996.0, MAIN, &sheet)]].concat();
        let vm = at(&evs);
        let mut drawn = 0;
        for h in 24..90 {
            let (t, f) = draw(&vm, 211, h);
            if t.iter().any(|l| l.contains("LATEST PICTURE")) {
                assert!(f.placements.iter().any(|p| p.path == sheet), "{h}: {t:#?}");
                drawn += 1;
            }
        }
        assert!(drawn > 20, "{drawn}");
    }

    /// A session with no helpers and no pictures: its earlier steps go on where the card's end.
    #[test]
    fn a_session_alone_fills_its_pane_with_its_steps() {
        let mut evs = vec![ev(0.0, MAIN, "prompt", json!({})), post(1.0, MAIN, "goal: Ship it\ndoing: Two lanes at once\nnext: merge them\nplan:\n- [x] Map\n- [>] Search\n- [ ] Merge")];
        evs.extend((0..14).map(|i| ev(500.0 + 30.0 * i as f64, MAIN, "command", json!({"id": format!("q{i}"), "tool": "Bash", "summary": format!("Step {i} of it"), "ok": i != 3}))));
        let steps = |t: &[String]| t.iter().filter_map(|l| l.split("Step ").nth(1)?.split(' ').next()?.parse::<usize>().ok()).collect::<Vec<_>>();
        let (t, _) = draw(&at(&evs), 100, 44);
        assert_eq!(steps(&t), (0..14).rev().collect::<Vec<_>>(), "each once, newest first: {t:#?}");
        let title = row(&t, "▌ EARLIER STEPS");
        assert!(row(&t, "Step 9 of it") < title && t[title + 1].contains("✓ Step 8 of it") && t[title + 1].contains("4m ago"), "{t:#?}");
        assert!(t[title + 6].contains("✗ Step 3 of it"), "{t:#?}");
        // as many as there are rows for, the newest of them
        let (t, _) = draw(&at(&evs), 100, 28);
        assert_eq!(steps(&t), (14 - steps(&t).len()..14).rev().collect::<Vec<_>>(), "{t:#?}");
        // in a wide pane, whole at the foot sooner than cut in the gap beside the card
        let (t, _) = draw(&at(&evs), 200, 44);
        assert_eq!((steps(&t), t.concat().matches("EARLIER STEPS").count()), ((0..14).rev().collect::<Vec<_>>(), 1), "{t:#?}");
        // and in the gap where there is no foot
        let (t, _) = draw(&at(&evs), 200, 17);
        assert!(steps(&t).len() > 5, "{t:#?}");
        // the turn is over: the card has none, so they begin here
        evs.push(ev(950.0, MAIN, "turn_end", json!({})));
        let (t, _) = draw(&at(&evs), 100, 44);
        assert_eq!(steps(&t), (0..14).rev().collect::<Vec<_>>(), "{t:#?}");
        assert!(t[row(&t, "▌ LATEST STEPS") + 1].contains("Step 13 of it"), "{t:#?}");
        // a long day's, too: a tall pane is full
        evs.pop();
        evs.extend((0..300).map(|i| ev(920.0 + 0.1 * i as f64, MAIN, "command", json!({"id": format!("r{i}"), "tool": "Bash", "summary": format!("Step {} of it", 14 + i), "ok": true}))));
        let (t, _) = draw(&at(&evs), 100, 70);
        assert!(t.iter().rev().take(20).all(|l| l.contains("Step ")), "{t:#?}");
    }

    /// One that may be another project's is listed, and not drawn: neither here nor by a set
    /// that opens because it is new.
    #[test]
    fn a_picture_in_doubt_is_only_listed() {
        let d = tempfile::tempdir().unwrap();
        let doubt = |name: &str, group: Option<&str>| ev(999.5, MAIN, "artifact", json!({"kind": "picture", "target": png(d.path(), name, 1200, 400), "temporary": true, "group": group}));
        let shows = |more: &[Event]| {
            let (text, frame) = draw(&at(&[&crew(3)[..], more].concat()), 110, 60);
            (text.join("\n"), frame.placements.len())
        };
        let (text, drawn) = shows(&[doubt("look.png", None)]);
        assert!(drawn == 0 && text.contains("look.png") && !text.contains("LATEST PICTURE"), "{text}");
        let (text, drawn) = shows(&[doubt("car1.png", Some("pictures in sp")), doubt("car2.png", Some("pictures in sp"))]);
        assert!(drawn == 0 && text.contains("pictures in sp"), "{text}");
        // beside one that is its own, that one is drawn
        let (text, drawn) = shows(&[picture(900.0, MAIN, &png(d.path(), "icon.png", 1200, 400)), doubt("look.png", None)]);
        assert!(drawn == 1 && text.contains("LATEST PICTURE  icon.png"), "{text}");
    }

    #[test]
    fn a_pane_of_a_cell_or_none_draws() {
        let d = tempfile::tempdir().unwrap();
        let mut evs = crew(3);
        evs.push(picture(990.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        for (w, h) in [(0, 0), (0, 60), (1, 60), (2, 60), (3, 60), (4, 60), (60, 0), (60, 1)] {
            draw(&at(&evs), w, h);
        }
    }

    /// A set folded by hand stays folded: it doesn't come back, larger, where rows are free.
    #[test]
    fn a_set_closed_by_hand_stays_out_of_the_free_rows() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (png(d.path(), "a.png", 600, 300), png(d.path(), "b.png", 600, 300));
        let mut evs = crew(2);
        evs.push(picture(600.0, MAIN, &png(d.path(), "icon.png", 1200, 400)));
        evs.push(post(990.0, MAIN, &format!("artifact pick: a={a} b={b} \"which header?\"")));
        let vm = at(&evs);
        let titles = |ui: &Ui| -> Vec<String> {
            let f = frame(&vm, ui, 0, 0, 211, 48, &Theme::default(), &Kitty::new(Some(2.0), 1));
            let rows = f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>());
            rows.filter(|l| l.contains("LATEST PICTURE")).map(|l| l.chars().take(60).collect()).collect()
        };
        assert!(titles(&Ui::default())[0].contains("which header?"), "{:?}", titles(&Ui::default()));
        let closed = titles(&Ui { closed: vec!["pick".into()], ..Default::default() });
        assert!(closed.len() == 1 && closed[0].contains("icon.png"), "{closed:?}");
    }

    /// Short of rows, a column folds its work as the whole pane does.
    #[test]
    fn columns_shrink_like_a_pane() {
        let vm = at(&crew(11));
        for h in 16..40 {
            let (t, _) = draw(&vm, 211, h);
            assert!(t[row(&t, "╭─ now")].contains("▌ WORK"), "{h}: {t:#?}");
            assert!(t.iter().any(|l| l.contains("SINCE YOU LOOKED")), "{h}: {t:#?}");
            // every helper has its row or is counted
            let shown = NAMES.iter().filter(|n| cut(&t, 105, 211).iter().any(|l| l.contains(&format!("● {n}")))).count();
            assert!(shown == 11 || t.iter().any(|l| l.contains("more")), "{h}: {shown} shown\n{t:#?}");
        }
        // a pane too narrow for two is one column
        let (t, _) = draw(&vm, 129, 60);
        assert!(!t[row(&t, "╭─ now")].contains("WORK"), "{t:#?}");
    }
}
