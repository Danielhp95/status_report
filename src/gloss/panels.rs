//! The panels agents declare, one function per kind. A new kind: a variant in
//! `panel::Kind`, its data in `viewmodel::Panel`, and a function here.

use super::*;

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

/// A thin bar, `f` (0 to 1) of its `width` cells filled.
pub(super) fn bar(f: f64, width: usize, t: &Theme) -> Vec<Span<'static>> {
    let filled = (width as f64 * f).round() as usize;
    (0..width)
        .map(|k| match k < filled {
            true if f >= 1.0 => Span::styled("━", st(t.sage)),
            true => Span::styled("━", st(mix(t.accent, t.gold, k as f64 / width.max(1) as f64))),
            false => Span::styled("─", st(mix(t.dim, t.bg, 0.5))),
        })
        .collect()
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
            let mut spans = vec![Span::styled(format!("{:<nw$} ", fit(Line::from(name), nw).spans.iter().map(|s| s.content.to_string()).collect::<String>()), st(t.fg))];
            spans.extend(bar(f, bw, t));
            spans.push(Span::styled(format!(" {val:>vw$}"), st(if f >= 1.0 { t.sage } else { t.dim })));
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
pub(super) fn image_lines(p: &crate::viewmodel::Panel, iw: usize, cx: &Cx, out: &mut Vec<Placement>) -> Vec<Line<'static>> {
    image_cells(p, iw, cx, out).0
}

/// Where a picture is: (line, columns, picture index).
pub(super) type PictureCells = (usize, Range<usize>, usize);

/// [`image_lines`], and where each picture is: (line, columns, picture index), its label
/// and caption rows included.
pub(super) fn image_cells(p: &crate::viewmodel::Panel, iw: usize, cx: &Cx, out: &mut Vec<Placement>) -> (Vec<Line<'static>>, Vec<PictureCells>) {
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
        let (cols, rows) = crate::graphics::fit_cells(pic.w, pic.h, cw, max_rows.saturating_sub(lines.len()), cx.gfx.cell_hw());
        if let Some((placement, cells)) = cx.gfx.draw(pic, &format!("{}/{k}", p.id), cols, rows) {
            lines.extend(cells);
            out.push(placement);
        } else {
            let name = std::path::Path::new(&pic.path).file_name().map_or(pic.path.clone(), |f| f.to_string_lossy().to_string());
            let size = if pic.w > 0 { format!("  {}×{}", pic.w, pic.h) } else { String::new() };
            lines.push(Line::from(vec![Span::styled("▣ ", st(t.accent)), Span::styled(clean(&name), st(t.fg)), Span::styled(size, st(t.dim))]));
            lines.push(Line::from(Span::styled(clean(&pic.path), st(mix(t.dim, t.bg, 0.3)))));
        }
        lines
    };
    let mut hits = Vec::new();
    if side {
        let cols: Vec<(Vec<Line<'static>>, usize)> = p.images.iter().enumerate().map(|(k, pic)| (one(k, pic, out), cw)).collect();
        for (k, (lines, _)) in cols.iter().enumerate() {
            let x = k * (cw + gap);
            hits.extend((0..lines.len()).map(|r| (r, x..x + cw, k)));
        }
        (join(cols, gap), hits)
    } else {
        let mut lines = Vec::new();
        for (k, pic) in p.images.iter().enumerate() {
            let ls = one(k, pic, out);
            hits.extend((lines.len()..lines.len() + ls.len()).map(|r| (r, 0..iw, k)));
            lines.extend(ls);
        }
        (lines, hits)
    }
}

/// A panel an agent declared, drawn by its kind.
pub(super) fn panel(p: &crate::viewmodel::Panel, width: usize, cx: &Cx, out: &mut Vec<Placement>) -> Block {
    let t = cx.t;
    let iw = width.saturating_sub(2);
    use crate::panel::Kind;
    let mut body: Vec<Line<'static>> = match p.kind {
        Kind::Chart => chart_lines(p, iw, p.rows.unwrap_or(6).clamp(2, 40), t),
        Kind::Bars => bars_lines(p, iw, t),
        Kind::Kv => kv_lines(p, iw, t),
        Kind::Table => table_lines(p, iw, t),
        Kind::Image => image_lines(p, iw, cx, out),
        Kind::Tail => p.lines.iter().map(|l| Line::from(Span::styled(clean(l), st(t.dim)))).collect(),
        Kind::Text | Kind::Checklist => {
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
    let n = if p.kind == Kind::Image { lines.len() } else { lines.len().min(6) };
    Block { lines: [lines, vec![Line::default()]].concat(), min: n, keep: 220, ..Default::default() }
}

