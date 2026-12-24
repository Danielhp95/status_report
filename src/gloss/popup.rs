//! The window with every key, over the pane or a page: the `?` key.

use super::*;
use crate::keys;
use unicode_width::UnicodeWidthChar;

/// A strip beside the window this narrow says nothing: it stays blank.
const STRIP: usize = 6;

/// Lay the list of keys over the middle of `f`, from its row `top` on; says how it stands.
pub(super) fn lay(f: &mut Frame, top: usize, width: usize, height: usize, t: &Theme) -> Place {
    let body = list(width.saturating_sub(4), t);
    let across = (body.iter().map(line_width).max().unwrap_or(0) + 4).min(width);
    let room = body.len().min(height.saturating_sub(2));
    let last = body.len() - room;
    let place = Place { len: body.len(), top: top.min(last), last, room, across: 0 };
    let more = [("↑", place.top), ("↓", last - place.top)].iter().filter(|(_, n)| *n > 0).map(|(a, n)| format!("{a} {n} ")).collect::<String>();
    let right = format!("{more}{}? closes it", if more.is_empty() { "" } else { "· " });
    let window = card("keys", &right, body[place.top..place.top + room].to_vec(), across, t.accent, st(t.fg).add_modifier(Modifier::BOLD));
    over(f, window, across, width, height);
    place
}

/// Draw a window of `across` cells over the middle of `f`; says where its corner is.
pub(super) fn over(f: &mut Frame, window: Vec<Line<'static>>, across: usize, width: usize, height: usize) -> (usize, usize) {
    let (x, y) = ((width - across) / 2, height.saturating_sub(window.len()) / 2);
    // a blank column on either side, to set it off
    let side = if x < STRIP { 0 } else { x - 1 };
    for (row, l) in f.lines.iter_mut().skip(y).zip(window) {
        let under = pad_to(std::mem::take(row), width);
        let mut spans = cells(&under, 0, side);
        spans.push(Span::raw(" ".repeat(x - side)));
        spans.extend(pad_to(l, across).spans);
        spans.push(Span::raw(" ".repeat(width - across - x - side)));
        spans.extend(cells(&under, width - side, width));
        *row = Line::from(spans);
    }
    (x, y)
}

/// The table of keys in `width` cells: the keys, and beside them, or under them where that
/// is too narrow, what they do.
fn list(width: usize, t: &Theme) -> Vec<Line<'static>> {
    let names = keys::widest();
    let beside = width >= names + 2 + 20;
    let mut out = Vec::new();
    for g in keys::TABLE {
        if !out.is_empty() {
            out.push(Line::default());
        }
        out.push(Line::from(Span::styled(g.title, st(t.accent).add_modifier(Modifier::BOLD))));
        for r in g.rows {
            let name = Span::styled(format!("{:<names$}", r.keys()), st(t.fg));
            let lead = if beside { names + 2 } else { 2 };
            let mut said = crate::render::wrap(r.says, width.saturating_sub(lead), usize::MAX).into_iter();
            if beside {
                out.push(Line::from(vec![name, Span::raw("  "), Span::styled(said.next().unwrap_or_default(), st(t.dim))]));
            } else {
                out.push(fit(Line::from(name), width));
            }
            out.extend(said.map(|s| Line::from(vec![Span::raw(" ".repeat(lead)), Span::styled(s, st(t.dim))])));
        }
    }
    out
}

/// The cells `from..to` of a line; what is left of a wide character cut in two is blank.
fn cells(line: &Line<'static>, from: usize, to: usize) -> Vec<Span<'static>> {
    let (mut x, mut whole) = (0, false);
    let mut out = Vec::new();
    for span in &line.spans {
        let mut kept = String::new();
        for c in span.content.chars() {
            let wide = UnicodeWidthChar::width(c).unwrap_or(0);
            // a mark goes with the character before it
            if wide > 0 {
                let (a, b) = (x.max(from), (x + wide).min(to));
                x += wide;
                whole = b == a + wide;
                if !whole {
                    kept.push_str(&" ".repeat(b.saturating_sub(a)));
                }
            }
            if whole {
                kept.push(c);
            }
        }
        if !kept.is_empty() {
            out.push(Span::styled(kept, span.style));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::TextOnly;

    fn drawn(vm: &ViewModel, help: Option<usize>, width: usize, height: usize) -> (Vec<String>, Option<Place>) {
        let f = super::super::frame(vm, &Ui { focused: true, help, ..Default::default() }, 0, 0, width, height, &Theme::default(), &TextOnly);
        (f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect(), f.popup)
    }

    #[test]
    fn the_keys_lie_over_the_pane() {
        let vm = ViewModel { title: "Trick index".into(), ..Default::default() };
        let (bare, none) = drawn(&vm, None, 88, 49);
        let (out, place) = drawn(&vm, Some(0), 88, 49);
        assert_eq!((none, out.len()), (None, 49));
        assert_eq!(place.map(|p| (p.top, p.last)), Some((0, 0)), "all of it is in sight");
        assert_eq!(out[0], bare[0], "above and below, the pane as it was");
        let at = |s: &str| out.iter().position(|l| l.contains(s)).unwrap_or_else(|| panic!("no {s:?} in {out:#?}"));
        let rows = [at("╭─ keys"), at("MOVING AROUND"), at("AGENTS"), at("ARTIFACTS"), at("THE PANE"), out.iter().rposition(|l| l.contains("╰──")).unwrap()];
        assert!(rows.is_sorted(), "{rows:?}");
        let row = &out[at("ask the agents for a fresh status")];
        assert!(row.contains("│ r  "), "{row:?}");
    }

    #[test]
    fn a_short_pane_scrolls_the_keys_and_a_narrow_one_wraps_them() {
        let vm = ViewModel::default();
        let (out, place) = drawn(&vm, Some(0), 88, 16);
        let p = place.unwrap();
        assert_eq!((p.top, p.room, p.last), (0, 14, p.len - 14));
        assert!(out[0].contains("╭─ keys") && out[0].contains(&format!("↓ {}", p.last)), "{}", out[0]);
        let (out, place) = drawn(&vm, Some(999), 88, 16);
        assert_eq!(place.unwrap().top, p.last, "no further than its end");
        assert!(out[0].contains(&format!("↑ {}", p.last)) && !out[0].contains('↓'), "{}", out[0]);
        assert!(out[14].contains("select text"), "{out:#?}");
        // every word is there at any width, and no row is wider than the pane
        for width in [24, 40, 46, 60, 88, 211] {
            let (out, _) = drawn(&vm, Some(0), width, 120);
            assert!(out.iter().all(|l| w(l) <= width), "{width}: {out:#?}");
            let said = out.concat().split_whitespace().collect::<Vec<_>>().join(" ");
            if width >= 46 {
                assert!(said.contains("shift+drag") && said.contains("clicks"), "{width}: {out:#?}");
            }
        }
        for (width, height) in [(1, 1), (3, 2), (10, 3), (0, 0)] {
            drawn(&vm, Some(0), width, height);
        }
    }

    #[test]
    fn cells_of_a_line() {
        let l = Line::from(vec![Span::raw("ab"), Span::styled("漢字e\u{301}", Style::default().fg(Color::Red)), Span::raw("z")]);
        let cut = |a, b| cells(&l, a, b).iter().map(|s| s.content.to_string()).collect::<String>();
        assert_eq!(cut(0, 8), "ab漢字e\u{301}z");
        assert_eq!(cut(0, 3), "ab ", "half a character is a blank");
        assert_eq!(cut(3, 7), " 字e\u{301}");
        assert_eq!(cut(7, 8), "z");
        assert_eq!(cells(&l, 4, 6)[0].style.fg, Some(Color::Red));
    }
}
