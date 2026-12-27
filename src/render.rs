//! Drawing a session: a fixed frame (situation on top, history at the bottom) around
//! panels that appear when the agent has said something for them. Pure: it fills a
//! ratatui Buffer, so the live view, `show` and the tests share it.

use crate::format::{self, Mark, PlanItem};
use crate::model::{Agent, Session, State};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const FLASH_SECS: f64 = 3.0;
pub const NEW_SECS: f64 = 900.0;
const QUIET_SECS: f64 = 300.0;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

#[derive(Clone, Debug)]
pub struct Theme {
    pub fg: Color,
    pub dim: Color,
    pub accent: Color,
    pub gold: Color,
    pub sage: Color,
    pub error: Color,
    pub bg: Color,
}

fn hex(s: &str) -> Option<Color> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// Where the theme is: claude-sessions' file, in the user's config directory.
pub fn theme_path() -> std::path::PathBuf {
    let set = std::env::var("XDG_CONFIG_HOME").ok().filter(|s| !s.is_empty()).map(std::path::PathBuf::from);
    let base = set.unwrap_or_else(|| std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("claude-sessions/theme.json")
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            fg: Color::Rgb(0xd8, 0xd0, 0xc0),
            dim: Color::Rgb(0x9a, 0x92, 0x88),
            accent: Color::Rgb(0xe0, 0x80, 0x60),
            gold: Color::Rgb(0xc8, 0xb4, 0x68),
            sage: Color::Rgb(0x7a, 0xa8, 0x8a),
            error: Color::Rgb(0xe0, 0x52, 0x52),
            bg: Color::Rgb(0x1c, 0x1b, 0x19),
        }
    }
}

impl Theme {
    /// claude-sessions' theme.json (written by nix_config), else the defaults.
    pub fn load(path: &std::path::Path) -> Theme {
        let mut t = Theme::default();
        let Ok(bytes) = std::fs::read(path) else { return t };
        let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&bytes) else { return t };
        let get = |k: &str| m.get(k).and_then(Value::as_str).and_then(hex);
        if let Some(c) = get("fg") {
            t.fg = c;
        }
        if let Some(c) = get("fgDim") {
            t.dim = c;
        }
        if let Some(c) = get("accent") {
            t.accent = c;
        }
        if let Some(c) = get("gold") {
            t.gold = c;
        }
        if let Some(c) = get("sage") {
            t.sage = c;
        }
        if let Some(c) = get("error") {
            t.error = c;
        }
        if let Some(c) = get("bg") {
            t.bg = c;
        }
        t
    }
    fn s(&self, c: Color) -> Style {
        Style::default().fg(c)
    }
    fn fg(&self) -> Style {
        self.s(self.fg)
    }
    fn dim(&self) -> Style {
        self.s(self.dim)
    }
    fn bold(&self) -> Style {
        self.fg().add_modifier(Modifier::BOLD)
    }
    fn accent(&self) -> Style {
        self.s(self.accent)
    }
    fn gold(&self) -> Style {
        self.s(self.gold)
    }
    fn sage(&self) -> Style {
        self.s(self.sage)
    }
    fn error(&self) -> Style {
        self.s(self.error)
    }
}

/// What the view knows beyond the events.
#[derive(Clone, Debug, Default)]
pub struct ViewState {
    pub now: f64,
    pub scroll: usize,
    pub frame: usize,
    /// When the user last looked: the later of their last prompt and the view gaining focus.
    pub seen_at: Option<f64>,
    pub title: String,
    /// The previous conversation of this pane, if any, for the history.
    pub previous: Option<std::sync::Arc<Session>>,
    /// The tail of the file the main agent asked the pane to watch.
    pub watch: Option<WatchTail>,
    /// The live count of files for `progress: … | count: <glob>`.
    pub count: Option<f64>,
    /// The last of those files made, newest first, by name.
    pub newest: Vec<String>,
    /// How many of them are made a minute, by their own times.
    pub pace: Option<f64>,
    /// The live counts of all that have one, by agent.
    pub counts: crate::show::Counts,
    /// Claude Code's prompts that the user has answered, though no event says so yet.
    pub answered: crate::prompts::Answered,
    /// The session's hooks are too old to hand over an answer; or nobody is left to read one.
    pub deaf: bool,
    pub over: bool,
    /// The agent whose page is open, by id.
    pub agent: Option<String>,
    /// The user's lasting layout (`show:` / `hide:` lines from ~/.config/agent-status/layout).
    pub prefs: Option<String>,
}

impl ViewState {
    /// The same, with what the live counts found.
    pub fn with_counts(self, counts: crate::show::Counts) -> ViewState {
        ViewState { counts, ..self }.of(crate::model::MAIN)
    }

    /// The same as `agent` has it: its own count, if it has one.
    pub fn of(self, agent: &str) -> ViewState {
        let c = self.counts.get(agent).cloned();
        ViewState { count: c.as_ref().map(|c| c.n), pace: c.as_ref().and_then(|c| c.pace), newest: c.map(|c| c.newest).unwrap_or_default(), ..self }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WatchTail {
    pub path: String,
    pub lines: Vec<String>,
    /// Seconds since the file last changed; None when it can't be read.
    pub age: Option<f64>,
}

/// The last `n` non-empty lines of a file: what a terminal would show (text after
/// the last carriage return, escape sequences removed). Reads at most the last 16 KiB.
pub fn tail_file(path: &std::path::Path, n: usize, now: f64) -> WatchTail {
    use std::io::{Read, Seek, SeekFrom};
    let mut out = WatchTail { path: path.display().to_string(), ..Default::default() };
    // stat first: opening a FIFO or a tty would block or steal input
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return out;
    }
    let Ok(mut f) = std::fs::File::open(path) else { return out };
    let Ok(meta) = f.metadata() else { return out };
    if let Some(m) = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
        out.age = Some((now - m.as_secs_f64()).max(0.0));
    }
    let start = meta.len().saturating_sub(16 * 1024);
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(start)).is_err() || f.take(16 * 1024).read_to_end(&mut buf).is_err() {
        return out;
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|l| strip_ansi(l.rsplit('\r').find(|p| !p.trim().is_empty()).unwrap_or("")))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let keep = lines.len().saturating_sub(n);
    out.lines = lines.split_off(keep);
    out
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if ('@'..='~').contains(&d) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    clean(&out)
}

// ---------- text helpers ----------

pub fn clean(s: &str) -> String {
    s.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect()
}

pub(crate) fn w(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

pub fn line_width(line: &Line) -> usize {
    line.spans.iter().map(|s| w(&s.content)).sum()
}

/// Cut a line to `width` cells, ending in … when cut.
pub fn fit(line: Line<'static>, width: usize) -> Line<'static> {
    if line_width(&line) <= width {
        return line;
    }
    let room = width.saturating_sub(1);
    let mut used = 0;
    let mut spans: Vec<Span<'static>> = Vec::new();
    for span in line.spans {
        let (mut kept, mut cells) = (String::new(), 0);
        let mut cut = false;
        for c in span.content.chars() {
            kept.push(c);
            // Not the sum of its characters: one can make the one before it wider (⚠ and U+FE0F), or join it.
            let now = if c == ' ' || c.is_ascii_graphic() { cells + 1 } else { w(&kept) };
            if used + now > room {
                kept.pop();
                cut = true;
                break;
            }
            cells = now;
        }
        used += cells;
        if !kept.is_empty() {
            spans.push(Span::styled(kept, span.style));
        }
        if cut {
            break;
        }
    }
    if width > 0 {
        let style = spans.last().map(|s| s.style).unwrap_or_default();
        spans.push(Span::styled("…", style));
    }
    Line::from(spans)
}

/// Word-wrap `text` into lines of `width` cells, at most `max` lines (the last one cut with …).
pub(crate) fn wrap(text: &str, width: usize, max: usize) -> Vec<String> {
    let width = width.max(4);
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in clean(text).split_whitespace() {
        let ww = w(word);
        if cur.is_empty() {
            if ww <= width {
                cur = word.to_string();
            } else {
                // split a long word
                let mut piece = String::new();
                for c in word.chars() {
                    if w(&piece) + UnicodeWidthChar::width(c).unwrap_or(0) > width {
                        lines.push(std::mem::take(&mut piece));
                    }
                    piece.push(c);
                }
                cur = piece;
            }
        } else if w(&cur) + 1 + ww <= width {
            cur.push(' ');
            cur.push_str(word);
        } else {
            lines.push(std::mem::take(&mut cur));
            if ww <= width {
                cur = word.to_string();
            } else {
                for c in word.chars() {
                    if w(&cur) + UnicodeWidthChar::width(c).unwrap_or(0) > width {
                        lines.push(std::mem::take(&mut cur));
                    }
                    cur.push(c);
                }
            }
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() {
            let mut cut: String = String::new();
            for c in last.chars() {
                if w(&cut) + UnicodeWidthChar::width(c).unwrap_or(0) + 1 > width {
                    break;
                }
                cut.push(c);
            }
            *last = cut + "…";
        }
    }
    lines
}

/// `label` then text wrapped beside it; continuation lines indented under the text.
fn labelled(label: Span<'static>, text: &str, style: Style, width: usize, max: usize) -> Vec<Line<'static>> {
    let lw = w(&label.content);
    let body = wrap(text, width.saturating_sub(lw).max(4), max);
    let pad = " ".repeat(lw);
    body.into_iter()
        .enumerate()
        .map(|(i, t)| {
            let head = if i == 0 { label.clone() } else { Span::raw(pad.clone()) };
            Line::from(vec![head, Span::styled(t, style)])
        })
        .collect()
}

pub fn ago(secs: f64) -> String {
    let s = secs.max(0.0) as i64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86400 {
        format!("{}h{:02}", s / 3600, (s % 3600) / 60)
    } else {
        format!("{}d", s / 86400)
    }
}

fn rule(title: &str, extra: &str, width: usize, t: &Theme) -> Line<'static> {
    let head = format!("─ {title} ");
    let tail = if extra.is_empty() { String::new() } else { format!(" {extra} ─") };
    let fill = width.saturating_sub(w(&head) + w(&tail));
    fit(
        Line::from(vec![Span::styled(head, t.dim()), Span::styled("─".repeat(fill), t.dim()), Span::styled(tail, t.dim())]),
        width,
    )
}

const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// A short label for a chart value: 3 significant digits, k/M for big ones.
pub fn sparkline_label(x: f64) -> String {
    let a = x.abs();
    let s = if a >= 1e6 {
        format!("{:.3}M", x / 1e6)
    } else if a >= 1e4 {
        format!("{:.3}k", x / 1e3)
    } else if a >= 100.0 || x.fract() == 0.0 {
        format!("{x:.0}")
    } else if a >= 10.0 {
        format!("{x:.1}")
    } else if a >= 1.0 {
        format!("{x:.2}")
    } else if a >= 0.001 {
        format!("{x:.3}")
    } else {
        format!("{x:.1e}")
    };
    // 1.230k → 1.23k, 0.500 → 0.5
    if s.contains('.') && !s.contains('e') {
        let (num, suf) = s.split_at(s.trim_end_matches(['k', 'M']).len());
        let num = num.trim_end_matches('0').trim_end_matches('.');
        format!("{num}{suf}")
    } else {
        s
    }
}

pub fn sparkline(values: &[f64]) -> String {
    let max = values.iter().cloned().fold(0.0_f64, f64::max);
    values
        .iter()
        .map(|v| {
            if max <= 0.0 || *v <= 0.0 {
                ' '
            } else {
                SPARK[(((v / max) * 7.0).round() as usize).min(7)]
            }
        })
        .collect()
}

/// An eighth-block bar `width` cells wide.
pub fn bar(frac: f64, width: usize) -> (String, String) {
    let frac = if frac.is_finite() { frac.clamp(0.0, 1.0) } else { 0.0 };
    let eighths = (frac * width as f64 * 8.0).round() as usize;
    let full = eighths / 8;
    let rem = eighths % 8;
    let parts = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    let mut filled = "█".repeat(full);
    let mut used = full;
    if rem > 0 && used < width {
        filled.push(parts[rem]);
        used += 1;
    }
    (filled, "░".repeat(width.saturating_sub(used)))
}

// ---------- sections ----------

pub(crate) struct Section {
    lines: Vec<Line<'static>>,
    /// Lines to keep when space is short (0 = drop entirely).
    min: usize,
    /// Lower drops first.
    keep: u8,
    /// History fills whatever is left.
    fill: bool,
}

fn state_glyph(state: State, alive: bool, frame: usize, t: &Theme) -> (Span<'static>, Span<'static>) {
    match state {
        State::Working if alive => (Span::styled(SPINNER[frame % SPINNER.len()], t.accent().add_modifier(Modifier::BOLD)), Span::styled("working", t.accent())),
        State::Working => (Span::styled("▶", t.accent()), Span::styled("working", t.accent())),
        State::Waiting => (Span::styled("?", t.gold().add_modifier(Modifier::BOLD)), Span::styled("waiting on you", t.gold().add_modifier(Modifier::BOLD))),
        State::Blocked => (Span::styled("■", t.error()), Span::styled("blocked", t.error())),
        State::Done => (Span::styled("✓", t.sage()), Span::styled("done", t.sage())),
        State::Failed => (Span::styled("✗", t.error().add_modifier(Modifier::BOLD)), Span::styled("failed", t.error())),
    }
}

fn last_activity(s: &Session) -> Option<f64> {
    s.agents.values().filter_map(|a| a.last_activity).fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
}

fn header(s: &Session, v: &ViewState, width: usize, t: &Theme) -> Section {
    let m = s.main();
    let state = m.state();
    let active = last_activity(s);
    let idle = s.idle() && !s.helpers().any(|a| a.running());
    let alive = active.is_some_and(|a| v.now - a < 60.0) && state == State::Working;
    let (g, word) = if state == State::Waiting && m.text("ask").is_none() {
        (Span::styled("…", t.gold()), Span::styled("waiting", t.gold()))
    } else if idle && state == State::Working {
        (Span::styled("◇", t.bold()), Span::styled("your turn", t.bold()))
    } else {
        state_glyph(state, alive, v.frame, t)
    };
    let mut left = vec![g, Span::raw(" "), word, Span::styled("  ", t.dim()), Span::styled(clean(&v.title), t.bold())];
    if let Some(first) = s.first_ts {
        left.push(Span::styled(format!(" · {}", ago(v.now - first)), t.dim()));
    }
    let right = match (m.last_post, active) {
        (_, Some(a)) if !idle && state == State::Working && v.now - a > QUIET_SECS => Span::styled(format!("quiet {}", ago(v.now - a)), t.gold()),
        (Some(p), _) => Span::styled(format!("posted {} ago", ago(v.now - p)), t.dim()),
        (None, _) => Span::styled("no status posted yet", t.dim()),
    };
    let rw = w(&right.content);
    let left = fit(Line::from(left), width.saturating_sub(rw + 1));
    let pad = width.saturating_sub(line_width(&left) + rw);
    let mut spans = left.spans;
    if pad > 0 && width > rw + 8 {
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(right);
    }
    Section { lines: vec![Line::from(spans)], min: 1, keep: 255, fill: false }
}

fn ask_band(s: &Session, v: &ViewState, width: usize, t: &Theme) -> Option<Section> {
    // a prompt of Claude Code's stops an agent, which a posted question may not
    let (q, guess, default) = match crate::prompts::up(s, &v.answered, v.now).first() {
        Some((a, w)) if a.id == crate::model::MAIN => (crate::prompts::words(w), None, None),
        Some((a, w)) => (format!("{} {}", a.short_name(), crate::prompts::words(w)), None, None),
        None => {
            let q = format::ask(s.main().text("ask")?);
            (q.text, q.guess, q.default)
        }
    };
    let loud = Style::default().fg(t.bg).bg(t.gold).add_modifier(Modifier::BOLD);
    let mut lines = labelled(Span::styled(" ? NEEDS YOU ", loud), &q, t.gold().add_modifier(Modifier::BOLD), width, 3)
        .into_iter()
        .map(|l| {
            let mut spans = l.spans;
            spans.insert(1, Span::raw(" "));
            fit(Line::from(spans), width)
        })
        .collect::<Vec<_>>();
    let mut tail = Vec::new();
    if let Some(g) = guess {
        tail.push(Span::styled("   my guess: ", t.dim()));
        tail.push(Span::styled(clean(&g), t.fg()));
    }
    if let Some(d) = default {
        tail.push(Span::styled(if tail.is_empty() { "   if no answer: " } else { " · if no answer: " }, t.dim()));
        tail.push(Span::styled(clean(&d), t.fg()));
    }
    if !tail.is_empty() {
        lines.push(fit(Line::from(tail), width));
    }
    let n = lines.len();
    Some(Section { lines, min: n, keep: 250, fill: false })
}

fn situation(s: &Session, v: &ViewState, width: usize, t: &Theme) -> Section {
    let m = s.main();
    let mut lines = Vec::new();
    if let Some(goal) = m.text("goal") {
        lines.extend(labelled(Span::styled("goal ", t.dim()), goal, t.fg(), width, 2));
    }
    let state = m.state();
    let (glyph, style) = match state {
        State::Done => ("✓ ", t.sage().add_modifier(Modifier::BOLD)),
        State::Failed => ("✗ ", t.error().add_modifier(Modifier::BOLD)),
        State::Blocked => ("■ ", t.error().add_modifier(Modifier::BOLD)),
        State::Waiting | State::Working => ("▶ ", t.accent().add_modifier(Modifier::BOLD)),
    };
    // What it is doing: the posted line, else the current todo, else the last command.
    let (plan, _) = m.plan();
    let doing = m
        .text("doing")
        .map(str::to_string)
        .or_else(|| plan.iter().find(|i| i.mark == Mark::Doing).map(|i| i.text.clone()))
        .or_else(|| m.commands.back().map(|c| format!("({})", c.summary)));
    if let Some(d) = doing {
        let s2 = if m.text("doing").is_some() { t.bold() } else { t.fg() };
        lines.extend(labelled(Span::styled(glyph, style), &d, s2, width, 2));
    }
    // The main agent's newest command, when it is newer than the last post: its
    // finest-grained intent (its Bash descriptions), live between posts. A helper's is
    // in its own row.
    if let Some((_, ts, summary)) = m.running_now(v.now) {
        lines.push(fit(
            Line::from(vec![
                Span::styled("  ⧗ ", t.accent()),
                Span::styled(clean(summary), t.fg()),
                Span::styled(format!(" · running {}", ago(v.now - ts)), t.accent()),
            ]),
            width,
        ));
    } else if let Some(c) = m.commands.back()
        && m.text("doing").is_some()
        && m.last_post.is_none_or(|p| c.ts > p + 2.0)
        && !(s.idle() && state != State::Working)
    {
        let (g, st) = if c.ok { ("  ↳ ", t.dim()) } else { ("  ✗ ", t.error()) };
        let line = Line::from(vec![Span::styled(g, st), Span::styled(clean(&c.summary), st), Span::styled(format!(" · {}", ago(v.now - c.ts)), t.dim())]);
        lines.push(fit(line, width));
    }
    if let Some(why) = m.text("why").filter(|_| !m.outrun("why")) {
        lines.extend(labelled(Span::styled("  why ", t.dim()), why, t.dim(), width, 2));
    }
    if let Some(conf) = m.text("confidence").filter(|_| m.text("hypothesis").is_none()) {
        lines.extend(labelled(Span::styled("  sure? ", t.dim()), conf, t.dim(), width, 1));
    }
    if let Some(next) = m.text("next") {
        let (arrow, text) = if m.outrun("next") { (t.dim(), t.dim()) } else { (t.accent(), t.fg()) };
        lines.extend(labelled(Span::styled("  next → ", arrow), next, text, width, 2));
    }
    if lines.is_empty() {
        let hint = if s.agents.values().all(|a| a.tool_count == 0) { "waiting for the agent's first status…" } else { "the agent hasn't posted a status yet" };
        lines.push(Line::from(Span::styled(hint, t.dim())));
    }
    let _ = v;
    let n = lines.len().min(3);
    Section { lines, min: n, keep: 240, fill: false }
}

fn phase_line(m: &Agent, width: usize, t: &Theme) -> Option<Section> {
    let (steps, cur) = format::phase(m.text("phase")?);
    if steps.is_empty() {
        return None;
    }
    let mut spans = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ━ ", t.dim()));
        }
        let all_done = m.state() == State::Done;
        let (g, st) = match cur {
            _ if all_done => ("● ", t.dim()),
            Some(c) if i < c => ("● ", t.dim()),
            Some(c) if i == c => ("◉ ", t.accent().add_modifier(Modifier::BOLD)),
            _ => ("○ ", t.dim()),
        };
        spans.push(Span::styled(g, st));
        spans.push(Span::styled(clean(step), st));
    }
    let mut line = Line::from(spans);
    if line_width(&line) > width {
        let c = cur.unwrap_or(0);
        line = Line::from(vec![
            Span::styled(format!("phase {}/{} ", c + 1, steps.len()), t.dim()),
            Span::styled(clean(&steps[c.min(steps.len() - 1)]), t.accent().add_modifier(Modifier::BOLD)),
        ]);
    }
    Some(Section { lines: vec![fit(line, width)], min: 1, keep: 200, fill: false })
}

fn progress_section(m: &Agent, now: f64, count: Option<f64>, width: usize, t: &Theme) -> Option<Section> {
    let p = format::progress(m.text("progress")?);
    // a live file count wins over the posted number (it can't lag)
    let done = count.or(p.done)?;
    let mut lines = Vec::new();
    // rate from the posted samples (per minute), over the last ~10 minutes
    let samples: Vec<&(f64, f64)> = m.progress_samples.iter().filter(|(ts, _)| now - ts < 600.0).collect();
    let rate = if samples.len() >= 2 {
        let (t0, d0) = samples[0];
        let (t1, d1) = samples[samples.len() - 1];
        // a rate needs at least 30 s of history to mean anything
        (t1 - t0 >= 30.0).then(|| (d1 - d0) / ((t1 - t0) / 60.0))
    } else {
        None
    };
    if let Some(total) = p.total.filter(|t| *t > 0.0) {
        let frac = done / total;
        let stale = match (count, m.set_at.get("progress")) {
            (None, Some(at)) if now - at > 45.0 && done < total => format!(" · as of {} ago", ago(now - at)),
            _ => String::new(),
        };
        let label = format!(" {:>3.0}%  {}/{} {}{stale}", (frac * 100.0).clamp(0.0, 999.0), fmt_num(done), fmt_num(total), clean(&p.unit));
        let bw = width.saturating_sub(w(&label) + 2).clamp(6, 40);
        let (filled, empty) = bar(frac, bw);
        lines.push(fit(
            Line::from(vec![Span::styled(filled, t.accent()), Span::styled(empty, t.dim()), Span::styled(label, t.fg())]),
            width,
        ));
    } else {
        lines.push(fit(Line::from(vec![Span::styled("▸ ", t.accent()), Span::styled(format!("{} {}", fmt_num(done), clean(&p.unit)), t.fg())]), width));
    }
    let mut info: Vec<Span<'static>> = Vec::new();
    let complete = p.total.is_some_and(|t| done >= t);
    let eta = if complete { None } else { p.eta.clone() }.or_else(|| {
        if complete {
            return None;
        }
        let r = rate?;
        let total = p.total?;
        (r > 0.0).then(|| format!("~{}", ago((total - done).max(0.0) / r * 60.0)))
    });
    if let Some(e) = eta {
        info.push(Span::styled("  eta ", t.dim()));
        info.push(Span::styled(clean(&e), t.bold()));
    }
    let rate_text = if complete { None } else { p.rate.clone() }.or_else(|| if complete { None } else { rate.map(|r| format!("{} {}/min", fmt_num((r * 10.0).round() / 10.0), clean(&p.unit))) });
    if let Some(r) = rate_text {
        info.push(Span::styled("  rate ", t.dim()));
        info.push(Span::styled(r, t.fg()));
    }
    if m.progress_samples.len() >= 3 && !complete {
        let deltas: Vec<f64> = m.progress_samples.windows(2).rev().take(16).map(|w| (w[1].1 - w[0].1).max(0.0) / (w[1].0 - w[0].0).max(1.0)).collect();
        let mut d = deltas;
        d.reverse();
        info.push(Span::styled(format!("  {}", sparkline(&d)), t.accent()));
    }
    if !info.is_empty() {
        lines.push(fit(Line::from(info), width));
    }
    let n = lines.len();
    Some(Section { lines, min: n, keep: 220, fill: false })
}

fn fmt_num(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x:.1}") }
}

fn plan_section(s: &Session, now: f64, width: usize, t: &Theme) -> Option<Section> {
    let m = s.main();
    let (mut items, from_todos) = m.plan();
    let backing = crate::fresh::backing(s, now);
    if items.is_empty() {
        return None;
    }
    for i in items.iter_mut() {
        i.text = format::plan_item_label(&i.text).0.to_string();
    }
    let done: Vec<&PlanItem> = items.iter().filter(|i| i.mark == Mark::Done).collect();
    let title = if from_todos { "PLAN (todo list)" } else { "PLAN" };
    let drift = crate::fresh::plan_drift(s, m, now).map(|d| {
        let n = d.finished_since.len();
        let mut x = format!("touched {} ago", ago(d.touched_s));
        if n > 0 {
            x += &format!(" · {n} helper{} finished since", if n == 1 { "" } else { "s" });
        }
        x
    });
    let mut lines = vec![rule(title, &format!("{}/{}{}", done.len(), items.len(), drift.map(|d| format!(" · {d}")).unwrap_or_default()), width, t)];
    if !done.is_empty() {
        let last = done.last().unwrap();
        let text = if done.len() == 1 { clean(&last.text) } else { format!("{} done · last: {}", done.len(), clean(&last.text)) };
        lines.push(fit(Line::from(vec![Span::styled("✓ ", t.sage()), Span::styled(text, t.dim())]), width));
    }
    for (i, b) in items.iter().zip(backing.iter().chain(std::iter::repeat(&None))).filter(|(i, _)| i.mark != Mark::Done) {
        match b {
            Some(crate::fresh::Backing::Unconfirmed { finished_s, line, .. }) => {
                lines.extend(labelled(Span::styled("◐ ", t.sage()), &format!("{}  (finished {} ago, not yet confirmed)", i.text, ago(*finished_s)), t.fg(), width, 2));
                if let Some(l) = line {
                    lines.extend(labelled(Span::styled("    └ ", t.dim()), l, t.dim(), width, 2));
                }
                continue;
            }
            Some(crate::fresh::Backing::Running { age_s, steps_done, steps_total, .. }) => {
                let steps = if *steps_total > 1 { format!("{steps_done}/{steps_total} · ") } else { String::new() };
                lines.extend(labelled(Span::styled("▶ ", t.accent().add_modifier(Modifier::BOLD)), &format!("{}  (helper · {steps}{})", i.text, ago(*age_s)), t.bold(), width, 2));
                continue;
            }
            None => {}
        }
        let (g, gs, ts) = match i.mark {
            Mark::Doing => ("▶ ", t.accent().add_modifier(Modifier::BOLD), t.bold()),
            Mark::Blocked => ("■ ", t.error(), t.fg()),
            Mark::Waiting => ("? ", t.gold().add_modifier(Modifier::BOLD), t.gold()),
            Mark::Failed => ("✗ ", t.error(), t.fg()),
            _ => ("○ ", t.dim(), t.fg()),
        };
        lines.extend(labelled(Span::styled(g, gs), &i.text, ts, width, if i.mark == Mark::Doing { 2 } else { 1 }));
    }
    let min = lines.len().min(4);
    Some(Section { lines, min, keep: 180, fill: false })
}

fn investigation(m: &Agent, width: usize, t: &Theme) -> Option<Section> {
    let q = m.text("question");
    let h = m.text("hypothesis");
    let ev = m.list("evidence");
    if q.is_none() && h.is_none() && ev.is_empty() {
        return None;
    }
    let mut lines = vec![rule("INVESTIGATING", "", width, t)];
    if let Some(q) = q {
        lines.extend(labelled(Span::styled("Q ", t.accent().add_modifier(Modifier::BOLD)), q, t.bold(), width, 3));
    }
    if let Some(h) = h {
        // once the work is done, the hypothesis is the finding
        let label = if m.state() == State::Done { "∴ " } else { "H " };
        lines.extend(labelled(Span::styled(label, t.gold().add_modifier(Modifier::BOLD)), h, t.fg(), width, 3));
        if let Some(c) = m.text("confidence") {
            lines.extend(labelled(Span::styled("  sure? ", t.dim()), c, t.dim(), width, 2));
        }
    }
    for e in ev {
        let item = format::plan_item(e);
        let (g, st) = match item.mark {
            Mark::Done => ("+ ", t.sage()),
            Mark::Failed | Mark::Blocked => ("− ", t.error()),
            _ => ("· ", t.dim()),
        };
        lines.extend(labelled(Span::styled(g, st), &item.text, t.fg(), width, 2));
    }
    let min = lines.len().min(4);
    Some(Section { lines, min, keep: 190, fill: false })
}

fn agents_section(s: &Session, now: f64, width: usize, t: &Theme) -> Option<Section> {
    let helpers: Vec<&Agent> = s.helpers().filter(|a| a.started.is_some() || a.last_post.is_some() || a.tool_count > 0).collect();
    if helpers.is_empty() {
        return None;
    }
    let running: Vec<&&Agent> = helpers.iter().filter(|a| a.running()).collect();
    let finished: Vec<&&Agent> = helpers.iter().filter(|a| !a.running()).collect();
    let mut lines = vec![rule("AGENTS", &format!("{} running · {} done", running.len(), finished.len()), width, t)];
    let span_start = s.first_ts.unwrap_or(now);
    let span = (now - span_start).max(1.0);
    let timeline = |a: &Agent| -> String {
        let cells = 8usize;
        let start = a.started.or(a.first_ts).unwrap_or(now);
        let end = a.stopped.unwrap_or(now);
        let c0 = (((start - span_start) / span) * cells as f64).floor().clamp(0.0, (cells - 1) as f64) as usize;
        let c1 = (((end - span_start) / span) * cells as f64).ceil().clamp((c0 + 1) as f64, cells as f64) as usize;
        (0..cells).map(|i| if i >= c0 && i < c1 { '▓' } else { '░' }).collect()
    };
    let total = running.len() + finished.len().min(3) + usize::from(finished.len() > 3);
    let mut shown = 0;
    for a in &running {
        shown += 1;
        let last = shown == total;
        let branch = if last { "└─" } else { "├─" };
        let detail = a
            .text("doing")
            .map(str::to_string)
            .or_else(|| a.plan().0.iter().find(|i| i.mark == Mark::Doing).map(|i| i.text.clone()))
            .or_else(|| a.commands.back().map(|c| format!("↳ {}", c.summary)))
            .unwrap_or_else(|| "starting…".into());
        let detail = match a.running_cmds.last() {
            Some((_, ts, summary)) if a.last_post.is_none_or(|p| *ts > p) && now - ts >= 2.0 => format!("⧗ {summary} · {}", ago(now - ts)),
            _ => detail,
        };
        let age = ago(now - a.started.or(a.first_ts).unwrap_or(now));
        let fails = if a.failing() > 0 { format!(" ✗{}", a.failing()) } else { String::new() };
        let (done, n) = {
            let (p, _) = a.plan();
            (p.iter().filter(|i| i.mark == Mark::Done).count(), p.len())
        };
        let steps = if n > 1 { format!(" {done}/{n}") } else { String::new() };
        let right = format!("{steps} {} {age}{fails}", timeline(a));
        let left = Line::from(vec![
            Span::styled(branch, t.dim()),
            Span::styled(if a.state() == State::Waiting { "? " } else { "▶ " }, t.accent()),
            Span::styled(clean(&a.display_name()), t.bold()),
        ]);
        let left = fit(left, width.saturating_sub(w(&right) + 1));
        let pad = width.saturating_sub(line_width(&left) + w(&right));
        let mut spans = left.spans;
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(right, if a.failing() > 0 { t.error() } else { t.dim() }));
        lines.push(Line::from(spans));
        let indent = if last { "    " } else { "│   " };
        lines.push(fit(Line::from(vec![Span::styled(indent, t.dim()), Span::styled(clean(&detail), t.fg())]), width));
    }
    let mut fin: Vec<&&Agent> = finished;
    fin.sort_by(|a, b| b.stopped.unwrap_or(0.0).total_cmp(&a.stopped.unwrap_or(0.0)));
    for a in fin.iter().take(3) {
        shown += 1;
        let branch = if shown == total { "└─" } else { "├─" };
        let outcome = a.text("doing").map(str::to_string).unwrap_or_else(|| "done".into());
        let took = match (a.started.or(a.first_ts), a.stopped) {
            (Some(s0), Some(s1)) => format!(" took {}", ago(s1 - s0)),
            _ => String::new(),
        };
        lines.push(fit(
            Line::from(vec![
                Span::styled(branch, t.dim()),
                Span::styled("✓ ", t.sage()),
                Span::styled(clean(&a.display_name()), t.dim()),
                Span::styled(format!("  {}{took}", clean(&outcome)), t.dim()),
            ]),
            width,
        ));
    }
    if fin.len() > 3 {
        lines.push(Line::from(Span::styled(format!("└─✓ {} more finished", fin.len() - 3), t.dim())));
    }
    let min = lines.len().min(1 + running.len().clamp(1, 4));
    Some(Section { lines, min, keep: 170, fill: false })
}

fn extras(m: &Agent, facts: &[String], width: usize, t: &Theme) -> Option<Section> {
    let mut lines = Vec::new();
    for c in m.list("calls") {
        lines.extend(labelled(Span::styled("◆ ", t.gold()), c, t.fg(), width, 2));
    }
    if !facts.is_empty() {
        let joined = facts.iter().map(|f| clean(f)).collect::<Vec<_>>().join(" · ");
        lines.extend(labelled(Span::styled("  ", t.dim()), &joined, t.dim(), width, 2));
    }
    for p in m.list("plots") {
        let (path, caption) = p.split_once(" — ").or_else(|| p.split_once(" - ")).unwrap_or((p.as_str(), ""));
        lines.push(fit(
            Line::from(vec![
                Span::styled("▣ ", t.accent()),
                Span::styled(clean(if caption.is_empty() { path } else { caption }), t.fg()),
                Span::styled(if caption.is_empty() { String::new() } else { format!("  {}", clean(path)) }, t.dim()),
            ]),
            width,
        ));
    }
    if lines.is_empty() {
        return None;
    }
    let min = lines.len().min(2);
    Some(Section { lines, min, keep: 120, fill: false })
}

fn artifacts_section(vm: &crate::viewmodel::ViewModel, width: usize, t: &Theme) -> Option<Section> {
    if vm.artifacts.is_empty() {
        return None;
    }
    let new = vm.artifacts.iter().filter(|g| g.new).count();
    let mut lines = vec![rule("ARTIFACTS", &format!("{} · {new} new", vm.artifacts.len()), width, t)];
    for g in &vm.artifacts {
        let dot = Span::styled(if g.new { "• " } else { "  " }, t.accent().add_modifier(Modifier::BOLD));
        let who = if g.who.is_empty() { String::new() } else { format!("  {}", g.who) };
        let tail = Span::styled(format!("{who}  {}{}", ago(g.age_s), if g.temporary { "  (tmp)" } else { "" }), t.dim());
        if g.items.len() > 1 || g.title.is_some() {
            let name = g.title.clone().unwrap_or_else(|| g.name.clone());
            lines.push(fit(Line::from(vec![dot, Span::styled(format!("{name}: "), t.bold()), Span::styled(format!("{} items", g.items.len()), t.dim()), tail]), width));
            for i in &g.items {
                lines.push(fit(Line::from(vec![Span::raw("    "), Span::styled(clean(&i.target), t.dim())]), width));
            }
        } else if let Some(i) = g.items.first() {
            let what = i.what.as_ref().map(|w| format!("  {w}")).unwrap_or_default();
            let main = match i.kind.as_str() {
                "commit" | "merge" | "push" => format!("{} {}", i.target, i.name),
                "page" => i.name.clone(),
                _ => i.target.clone(),
            };
            lines.push(fit(Line::from(vec![dot, Span::styled(format!("{:<8}", i.kind), t.dim()), Span::styled(clean(&main), t.fg()), Span::styled(clean(&what), t.dim()), tail]), width));
        }
    }
    Some(Section { lines, min: 1, keep: 110, fill: false })
}

fn watch_section(v: &ViewState, idle: bool, width: usize, t: &Theme) -> Option<Section> {
    let wt = v.watch.as_ref()?;
    let name = std::path::Path::new(&wt.path).file_name().and_then(|n| n.to_str()).unwrap_or(&wt.path).to_string();
    let extra = match wt.age {
        None => "not found".to_string(),
        Some(a) if a > 20.0 && !idle => format!("no output for {}", ago(a)),
        Some(a) => format!("{} ago", ago(a)),
    };
    let mut lines = vec![rule(&format!("WATCHING {}", clean(&name)), &extra, width, t)];
    if let Some(a) = wt.age
        && a > 20.0
        && !idle
    {
        // a stalled log is worth a colour, not a shout
        let last = lines.len() - 1;
        lines[last] = Line::from(lines[last].spans.iter().cloned().map(|sp| Span::styled(sp.content, t.gold())).collect::<Vec<_>>());
    }
    for l in &wt.lines {
        lines.push(fit(Line::from(Span::styled(format!("  {}", clean(l)), t.dim())), width));
    }
    let min = lines.len().min(2);
    Some(Section { lines, min, keep: 210, fill: false })
}

/// Since you looked, from the scroll position, at most `limit` rows.
fn since_section(vm: &crate::viewmodel::ViewModel, scroll: usize, limit: usize, width: usize, t: &Theme) -> Section {
    let divider = vm.older.first().is_some_and(|r| r.kind != "divider");
    let rows: Vec<(Option<&crate::viewmodel::SinceRow>, bool)> = vm
        .since
        .iter()
        .map(|r| (Some(r), true))
        .chain(divider.then_some((None, false)))
        .chain(vm.older.iter().map(|r| (Some(r), false)))
        .collect();
    let start = scroll.min(rows.len().saturating_sub(1));
    let right = if vm.since.is_empty() { "nothing new · j/k".to_string() } else { format!("{} · j/k", vm.since.len()) };
    let mut lines = vec![rule("SINCE YOU LOOKED", &right, width, t)];
    for (r, new) in rows.into_iter().skip(start).take(limit) {
        let Some(r) = r.filter(|r| r.kind != "divider") else {
            lines.push(rule(r.map_or("earlier", |r| r.text.as_str()), "", width, t));
            continue;
        };
        let style = match r.kind.as_str() {
            _ if !new => t.dim(),
            "failure" => t.error(),
            "retired" => t.dim(),
            _ => t.fg(),
        };
        let who = if r.who.is_empty() { String::new() } else { format!("{}: ", r.who) };
        lines.push(fit(
            Line::from(vec![
                Span::styled(if new { "• " } else { "  " }, t.accent().add_modifier(Modifier::BOLD)),
                Span::styled(format!("{:>4} ", ago(r.age_s)), t.dim()),
                Span::styled(clean(&format!("{who}{}", r.text)), style),
            ]),
            width,
        ));
    }
    Section { lines, min: 3, keep: 90, fill: true }
}

/// Every line of the view, exactly `height` of them.
pub fn view_lines(s: &Session, v: &ViewState, width: usize, height: usize, t: &Theme) -> Vec<Line<'static>> {
    let m = s.main();
    let mut sections: Vec<Section> = vec![header(s, v, width, t)];
    sections.extend(ask_band(s, v, width, t));
    sections.push(situation(s, v, width, t));
    let retired = crate::fresh::retired(s, v.now, v.seen_at, &|p| crate::viewmodel::png_size(p).map_or(0.0, |x| x.2));
    let gone = |id: &str| retired.iter().any(|r| r.owner == crate::model::MAIN && r.id == id && r.how == crate::fresh::Retire::Gone);
    if !gone("phase") {
        sections.extend(phase_line(m, width, t));
    }
    let layout = crate::viewmodel::layout_of(m, v.prefs.as_deref());
    let (panels, facts) = crate::viewmodel::panels_of(s, &layout, v.now, &retired);
    // what both looks share: artifacts and since you looked
    let vm = crate::viewmodel::build(s, v);
    let mut named: Vec<(String, Option<Section>)> = vec![
        ("progress".into(), if gone("progress") && v.count.is_none() { None } else { progress_section(m, v.now, v.count, width, t) }),
        ("watch".into(), watch_section(v, s.idle(), width, t)),
        ("plan".into(), plan_section(s, v.now, width, t)),
        ("investigation".into(), investigation(m, width, t)),
        ("agents".into(), agents_section(s, v.now, width, t)),
        ("notes".into(), extras(m, &facts, width, t)),
        ("artifacts".into(), artifacts_section(&vm, width, t)),
    ];
    for c in &panels {
        let mut lines = vec![rule(&c.title.to_uppercase(), &format!("{} ago", ago(c.age_s)), width, t)];
        let text = crate::viewmodel::panel_text(c);
        let list = text.len() > 1 && matches!(c.kind, crate::panel::Kind::Checklist | crate::panel::Kind::Text);
        for l in &text {
            if !list {
                lines.extend(labelled(Span::raw(""), l, t.fg(), width, 3));
                continue;
            }
            let item = crate::format::plan_item(l);
            let g = match item.mark {
                Mark::Done => Span::styled("✓ ", t.sage()),
                Mark::Failed => Span::styled("✗ ", t.error()),
                Mark::Doing => Span::styled("▶ ", t.accent()),
                Mark::Blocked => Span::styled("■ ", t.error()),
                Mark::Waiting => Span::styled("? ", t.gold()),
                Mark::Todo => Span::styled("· ", t.dim()),
            };
            lines.extend(labelled(g, &item.text, t.fg(), width, 3));
        }
        let min = lines.len().min(5);
        named.push((c.id.clone(), Some(Section { lines, min, keep: 150, fill: false })));
    }
    // what the layout names first (rows stacked: this look has no columns), then the
    // other declared panels, then the default sections
    let mut order: Vec<String> = layout.show.clone();
    order.extend(panels.iter().map(|p| p.id.clone()).filter(|id| !layout.show.contains(id)));
    for n in &order {
        if let Some(i) = named.iter().position(|(k, _)| k == n)
            && let Some(mut sec) = named.remove(i).1
            && !layout.hide.contains(n)
        {
            sec.keep = if layout.show.contains(n) { 230 } else { 200 };
            sections.push(sec);
        }
    }
    for (n, sec) in named {
        if !layout.hide.contains(&n) {
            sections.extend(sec);
        }
    }
    if !layout.hide.iter().any(|h| h == "since") {
        sections.push(since_section(&vm, v.scroll, height, width, t));
    }

    // Fit: shrink the least important sections to their minimum, then drop them.
    let total = |secs: &[Section]| secs.iter().filter(|s| !s.fill).map(|s| s.lines.len()).sum::<usize>();
    let fill_min = sections.iter().filter(|s| s.fill).map(|s| s.min).sum::<usize>();
    let budget = height.saturating_sub(fill_min);
    let mut order: Vec<usize> = (0..sections.len()).filter(|i| !sections[*i].fill).collect();
    order.sort_by_key(|i| sections[*i].keep);
    for &i in &order {
        if total(&sections) <= budget {
            break;
        }
        let over = total(&sections) - budget;
        let sec = &mut sections[i];
        let can = sec.lines.len().saturating_sub(sec.min);
        let cut = can.min(over + 1);
        if cut > 0 {
            let keep = sec.lines.len() - cut;
            let hidden = cut;
            sec.lines.truncate(keep.saturating_sub(1));
            sec.lines.push(Line::from(Span::styled(format!("  … {} more", hidden + 1), t.dim())));
        }
    }
    for &i in &order {
        if total(&sections) <= budget {
            break;
        }
        if sections[i].keep < 200 {
            sections[i].lines.clear();
        }
    }
    let mut out: Vec<Line<'static>> = Vec::new();
    for sec in sections {
        if sec.fill {
            let room = height.saturating_sub(out.len());
            out.extend(sec.lines.into_iter().take(room));
        } else {
            out.extend(sec.lines);
        }
    }
    out.truncate(height);
    while out.len() < height {
        out.push(Line::default());
    }
    out.into_iter().map(|l| fit(l, width)).collect()
}

pub fn draw(buf: &mut Buffer, area: Rect, s: &Session, v: &ViewState, t: &Theme) {
    let lines = view_lines(s, v, area.width as usize, area.height as usize, t);
    for (i, line) in lines.iter().enumerate() {
        buf.set_line(area.x, area.y + i as u16, line, area.width);
    }
}

/// Plain text of the view (for `show`).
pub fn plain(s: &Session, v: &ViewState, width: usize, height: usize) -> String {
    let lines = view_lines(s, v, width, height, &Theme::default());
    let mut out: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().trim_end().to_string()).collect();
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MAIN;
    use crate::store::Event;
    use serde_json::json;

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn st(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(format::parse(text)).unwrap())
    }
    fn vs(now: f64) -> ViewState {
        ViewState { now, title: "caracole".into(), ..Default::default() }
    }

    fn feature() -> Session {
        Session::from_events(
            "s",
            &[
                ev(1000.0, MAIN, "prompt", json!({})),
                st(1010.0, MAIN, "goal: Add search and keys commands to songbook\ndoing: Reviewing the helpers' work\nwhy: both lanes reported done\nnext: run the full test suite\nphase: plan > build > [review] > ship\nplan:\n- [x] Write the plan\n- [x] Search command\n- [>] Review both lanes\n- [ ] Full test run\ncalls:\n- Fuzzy matching by token overlap, no new deps"),
                ev(1020.0, "a1", "agent_start", json!({"agent_type": "general-purpose", "label": "search lane"})),
                ev(1030.0, "a2", "agent_start", json!({"agent_type": "general-purpose", "label": "keys + README"})),
                st(1040.0, "a2", "doing: Writing the histogram"),
                ev(1050.0, "a1", "command", json!({"tool": "Bash", "summary": "pytest tests/test_search.py", "ok": false, "error": "Exit code 1"})),
                ev(1060.0, "a1", "agent_stop", json!({})),
                ev(1070.0, MAIN, "command", json!({"tool": "Read", "summary": "Read songbook.py", "ok": true})),
            ],
        )
    }

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect()
    }

    /// Only the visible part of "since you looked" is drawn; scrolling walks into the
    /// earlier conversation in order, one entry per step.
    /// Cut by the cells it takes, not character by character: an emoji made of several is one.
    #[test]
    fn fit_counts_emoji_as_drawn() {
        let cut = |s: &str, n| fit(Line::from(s.to_string()), n);
        for s in ["\u{26a0}\u{fe0f} warning \u{2764}\u{fe0f} text", "1\u{fe0f}\u{20e3}2\u{fe0f}\u{20e3}3\u{fe0f}\u{20e3} go go", "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{5b57}", "plain words"] {
            for n in 1..12 {
                let l = cut(s, n);
                assert!(line_width(&l) <= n, "{s:?} at {n}: {l:?}");
                assert!(line_width(&l) + 2 > n || w(s) <= n, "{s:?} at {n}, cut short: {l:?}");
            }
        }
        assert_eq!(cut("plain words", 6).to_string(), "plain…");
        let family = "\u{1f469}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        assert_eq!(cut(&format!("{family} abc def"), 7).to_string(), format!("{family} abc…"));
    }

    #[test]
    fn history_scrolls_through_both_conversations() {
        let notes = |n: usize, word: &str| -> Vec<Event> { (0..n).map(|i| st(10.0 + i as f64, MAIN, &format!("note: {word} {i:02}"))).collect() };
        let s = Session::from_events("s", &notes(40, "now"));
        let prev = std::sync::Arc::new(Session::from_events("p", &notes(15, "then")));
        // newest first: now 39 … now 00, the divider, then 14 … 00
        let mut want: Vec<String> = (0..40).rev().map(|i| format!("now {i:02}")).collect();
        want.push("earlier conversation".into());
        want.extend((0..15).rev().map(|i| format!("then {i:02}")));
        for scroll in [0, 7, 38, 39, 40, 41, 50, 55, 70] {
            let v = ViewState { now: 100.0, scroll, previous: Some(prev.clone()), ..Default::default() };
            let first = want[scroll.min(want.len() - 1)].clone();
            let out = text(&view_lines(&s, &v, 70, 30, &Theme::default()));
            let h = out.iter().position(|l| l.contains("SINCE YOU LOOKED")).expect("since");
            assert!(out[h + 1].contains(&first), "scroll {scroll}: {:?}", &out[h..]);
        }
    }

    #[test]
    fn feature_view_has_the_frame_and_panels() {
        let out = text(&view_lines(&feature(), &vs(1080.0), 70, 40, &Theme::default()));
        assert!(out[0].contains("working") && out[0].contains("caracole"), "{out:?}");
        assert!(out.iter().any(|l| l.starts_with("goal Add search")));
        assert!(out.iter().any(|l| l.contains("Reviewing the helpers' work")));
        assert!(out.iter().any(|l| l.contains("next → run the full test suite")));
        assert!(out.iter().any(|l| l.contains("◉ review")));
        assert!(out.iter().any(|l| l.starts_with("─ PLAN") && l.contains("2/4")));
        assert!(out.iter().any(|l| l.contains("2 done · last: Search command")));
        assert!(out.iter().any(|l| l.starts_with("─ AGENTS") && l.contains("1 running · 1 done")));
        let row = out.iter().position(|l| l.contains("▶ keys + README")).expect("helper row");
        assert!(out[row + 1].contains("Writing the histogram"), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("✓ search lane")));
        assert!(out.iter().any(|l| l.contains("◆ Fuzzy matching")));
        assert!(out.iter().any(|l| l.starts_with("─ SINCE YOU LOOKED")), "{out:#?}");
        assert!(!out.iter().any(|l| l.contains("ACTIVITY")), "{out:#?}");
        assert_eq!(out.len(), 40);
    }

    #[test]
    fn ask_is_the_loud_band_on_top() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "doing: Migrating\nask: Drop the old cookies? | guess: yes | default: yes in 2m")]);
        let lines = view_lines(&s, &vs(5.0), 60, 20, &Theme::default());
        let out = text(&lines);
        assert!(out[0].contains("waiting on you"));
        assert!(out[1].contains("? NEEDS YOU") && out[1].contains("Drop the old cookies?"));
        assert!(out[2].contains("my guess: yes") && out[2].contains("if no answer: yes in 2m"));
        assert!(lines[1].spans[0].style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn progress_bar_eta_and_rate() {
        let s = Session::from_events(
            "s",
            &[st(0.0, MAIN, "progress: 2/29 videos"), st(60.0, MAIN, "progress: 6/29 videos"), st(120.0, MAIN, "progress: 10/29 videos")],
        );
        let out = text(&view_lines(&s, &vs(121.0), 60, 20, &Theme::default()));
        let barline = out.iter().find(|l| l.starts_with('█')).unwrap();
        assert!(barline.contains("34%  10/29 videos"), "{barline}");
        assert!(out.iter().any(|l| l.contains("eta ~4m") && l.contains("rate 4 videos/min")), "{out:?}");
    }

    #[test]
    fn investigation_panel() {
        let s = Session::from_events(
            "s",
            &[st(1.0, MAIN, "question: Why did mission_complete drop after 40k?\nhypothesis: lr warmup ends at 40k\nconfidence: likely, seed 0 doesn't drop\nevidence:\n- [x] drop only in seeds 1, 2\n- [-] not a data bug")],
        );
        let out = text(&view_lines(&s, &vs(2.0), 70, 20, &Theme::default()));
        assert!(out.iter().any(|l| l.starts_with("Q Why did")));
        assert!(out.iter().any(|l| l.starts_with("H lr warmup ends at 40k")));
        assert!(out.iter().any(|l| l.starts_with("  sure? likely")));
        assert!(out.iter().any(|l| l.starts_with("+ drop only")));
        assert!(out.iter().any(|l| l.starts_with("− not a data bug")));
    }

    #[test]
    fn unseen_marked_until_prompt() {
        let mut s = Session::from_events("s", &[st(10.0, MAIN, "note: first thing")]);
        let lines = view_lines(&s, &vs(11.0), 60, 12, &Theme::default());
        let h = lines.iter().find(|l| text(std::slice::from_ref(*l))[0].contains("first thing")).unwrap();
        assert_eq!(h.spans[0].content, "• ");
        s.apply(&ev(12.0, MAIN, "prompt", json!({})));
        let lines = view_lines(&s, &vs(20.0), 60, 12, &Theme::default());
        let h = lines.iter().find(|l| text(std::slice::from_ref(*l))[0].contains("first thing")).unwrap();
        assert_eq!(h.spans[0].content, "  ");
    }

    #[test]
    fn never_wider_than_the_pane_and_exact_height() {
        let s = feature();
        for width in [24, 40, 70, 120] {
            for height in [6, 12, 40] {
                let lines = view_lines(&s, &vs(1080.0), width, height, &Theme::default());
                assert_eq!(lines.len(), height);
                for l in &lines {
                    assert!(line_width(l) <= width, "{width}x{height}: {l:?}");
                }
            }
        }
    }

    #[test]
    fn small_pane_keeps_situation_and_since() {
        let mut evs = vec![st(1.0, MAIN, &format!("doing: Big\nplan:\n{}", (0..80).map(|i| format!("- [ ] item {i}\n")).collect::<String>()))];
        for i in 0..10 {
            evs.push(ev(2.0 + i as f64, &format!("h{i}"), "agent_start", json!({"agent_type": "x"})));
        }
        let s = Session::from_events("s", &evs);
        let out = text(&view_lines(&s, &vs(20.0), 50, 24, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("Big")));
        assert!(out.iter().any(|l| l.starts_with("─ SINCE YOU LOOKED")), "{out:#?}");
        assert!(out.iter().any(|l| l.starts_with("─ AGENTS")), "{out:#?}");
    }

    #[test]
    fn helpers_and_bars() {
        assert_eq!(bar(0.5, 4), ("██".to_string(), "░░".to_string()));
        assert_eq!(bar(f64::NAN, 3).1, "░░░");
        assert_eq!(sparkline(&[0.0, 1.0, 2.0]), " ▅█");
        assert_eq!(wrap("aa bb cc", 5, 9), vec!["aa bb", "cc"]);
        assert_eq!(wrap("one two three four", 8, 1), vec!["one two…"]);
        assert_eq!(ago(3700.0), "1h01");
    }

    #[test]
    fn idle_after_turn_end_and_latest_command_line() {
        let mut s = Session::from_events(
            "s",
            &[
                ev(0.0, MAIN, "prompt", json!({})),
                st(1.0, MAIN, "doing: Listing course pages"),
                ev(30.0, MAIN, "command", json!({"tool": "Bash", "summary": "Download batches at 1, 2 and 4 parallel", "ok": true})),
            ],
        );
        let out = text(&view_lines(&s, &vs(35.0), 70, 12, &Theme::default()));
        assert!(out[1].contains("Listing course pages"));
        assert!(out[2].contains("↳ Download batches at 1, 2 and 4 parallel · 5s"), "{out:#?}");
        s.apply(&ev(40.0, MAIN, "turn_end", json!({})));
        let out = text(&view_lines(&s, &vs(41.0), 70, 12, &Theme::default()));
        assert!(out[0].contains("◇ your turn"), "{out:#?}");
        s.apply(&ev(50.0, MAIN, "prompt", json!({})));
        assert!(!text(&view_lines(&s, &vs(51.0), 70, 12, &Theme::default()))[0].contains("your turn"));
    }

    #[test]
    fn long_words_later_in_text_are_split_not_dropped() {
        let url = format!("https://example.com/{}END", "a".repeat(60));
        let lines = wrap(&format!("see {url}"), 30, 9);
        assert!(lines.concat().ends_with("END"), "{lines:?}");
        assert!(lines.iter().all(|l| w(l) <= 30));
    }

    #[test]
    fn watch_on_a_fifo_does_not_block() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("fifo");
        let c = std::ffi::CString::new(p.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let p2 = p.clone();
        std::thread::spawn(move || {
            let _ = tx.send(tail_file(&p2, 3, 0.0));
        });
        let wt = rx.recv_timeout(std::time::Duration::from_secs(2)).expect("tail_file blocked on a FIFO");
        assert!(wt.lines.is_empty());
    }

    #[test]
    fn watch_tail_reads_like_a_terminal() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("setup.log");
        std::fs::write(&p, "start\nfilter 10%\rfilter 50% (2/4)\n\x1b[32mok\x1b[0m\n\n").unwrap();
        let wt = tail_file(&p, 2, crate::store::now() + 30.0);
        assert_eq!(wt.lines, vec!["filter 50% (2/4)", "ok"]);
        assert!(wt.age.unwrap() >= 29.0);
        let s = Session::from_events("s", &[st(1.0, MAIN, "doing: Waiting on setup.sh\nwatch: setup.log")]);
        let v = ViewState { watch: Some(WatchTail { path: "setup.log".into(), ..wt }), ..vs(2.0) };
        let out = text(&view_lines(&s, &v, 70, 14, &Theme::default()));
        assert!(out.iter().any(|l| l.starts_with("─ WATCHING setup.log") && l.contains("no output for")), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("filter 50% (2/4)")));
        assert!(tail_file(&d.path().join("missing"), 3, 0.0).age.is_none());
    }

    #[test]
    fn running_command_and_live_count() {
        let s = Session::from_events(
            "s",
            &[
                st(1.0, MAIN, "doing: Downloading the rest\nprogress: 12/29 videos | count: videos/*/*.mp4"),
                ev(5.0, MAIN, "command_start", json!({"id": "t", "summary": "Download the remaining 17 videos"})),
            ],
        );
        let v = ViewState { count: Some(20.0), ..vs(50.0) };
        let out = text(&view_lines(&s, &v, 70, 14, &Theme::default()));
        assert!(out[2].contains("⧗ Download the remaining 17 videos · running 45s"), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("20/29 videos")), "{out:#?}");
    }

    #[test]
    fn waiting_without_ask_is_not_on_you_and_stale_progress_says_so() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "doing: Waiting on helpers\nstate: waiting\nprogress: 0/1200 MB")]);
        let out = text(&view_lines(&s, &vs(100.0), 70, 12, &Theme::default()));
        assert!(out[0].contains("… waiting") && !out[0].contains("on you"), "{out:#?}");
        assert!(out.iter().any(|l| l.contains("0/1200 MB · as of 1m ago")), "{out:#?}");
        let s = Session::from_events("s", &[ev(1.0, "a1", "agent_start", json!({"label": "keys"})), ev(2.0, "a1", "command_start", json!({"summary": "pytest -q"}))]);
        let out = text(&view_lines(&s, &vs(12.0), 70, 12, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("⧗ pytest -q · 10s")), "{out:#?}");
    }

    #[test]
    fn helper_shows_its_plan_count() {
        let s = Session::from_events(
            "s",
            &[ev(1.0, "a1", "agent_start", json!({"label": "search lane"})), st(2.0, "a1", "doing: Testing\nplan: [x] read; [x] write; [>] test")],
        );
        let out = text(&view_lines(&s, &vs(3.0), 70, 14, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("▶ search lane") && l.contains("2/3")), "{out:#?}");
    }

    #[test]
    fn empty_session_says_so() {
        let out = text(&view_lines(&Session::new("s"), &vs(1.0), 60, 8, &Theme::default()));
        assert!(out.iter().any(|l| l.contains("waiting for the agent's first status")));
        assert!(out[0].contains("no status posted yet"));
    }
}
