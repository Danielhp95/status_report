//! `agent-status show`: the view, once, as text, plain or in the theme's colours.

use crate::graphics::Graphics;
use crate::kitty::Kitty;
use crate::model::Session;
use crate::render::{self, Theme, ViewState, WatchTail};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use serde_json::Map;
use crate::store::{Store, now, safe_name};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;

/// `*` and `?` within one path component.
fn wild(pat: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pat.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(si) = star {
            i = si + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// How many of the counted files the pane names.
const NAMED: usize = 3;
/// Past this many files a look at each, once a second, costs too much: only their count.
const LOOKED_AT: usize = 5000;

/// Files matching a glob (`*`, `?`, `**`), counted; stops after 100k entries.
pub fn count_glob(base: &std::path::Path, pattern: &str) -> usize {
    glob(base, pattern).0
}

/// How many files match a glob, and which: at most one more than `LOOKED_AT`. (Paths, as a
/// `DirEntry` keeps its folder open: a thousand of `*/done` would run out of handles.)
fn glob(base: &std::path::Path, pattern: &str) -> (usize, Vec<PathBuf>) {
    fn walk(dir: &std::path::Path, comps: &[&str], budget: &mut usize, found: &mut Vec<PathBuf>) -> usize {
        let Some((first, rest)) = comps.split_first() else { return 0 };
        if *first == "**" && rest.is_empty() {
            // `dir/**`: every file below
            return walk(dir, &["**", "*"], budget, found);
        }
        if *budget == 0 {
            return 0;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
        let mut n = 0;
        let entries: Vec<_> = rd.flatten().collect();
        *budget = budget.saturating_sub(entries.len());
        if *first == "**" {
            n += walk(dir, rest, budget, found);
            for e in &entries {
                if e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.') {
                    n += walk(&e.path(), comps, budget, found);
                }
            }
            return n;
        }
        for e in entries {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') && !first.starts_with('.') {
                continue;
            }
            if !wild(first, name) {
                continue;
            }
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            if rest.is_empty() {
                n += usize::from(!is_dir);
                if !is_dir && found.len() <= LOOKED_AT {
                    found.push(e.path());
                }
            } else if is_dir {
                n += walk(&e.path(), rest, budget, found);
            }
        }
        n
    }
    let pattern = pattern.trim();
    let (base, pattern) = match pattern.strip_prefix('/') {
        Some(p) => (std::path::Path::new("/"), p),
        None => (base, pattern),
    };
    let comps: Vec<&str> = pattern.split('/').filter(|c| !c.is_empty() && *c != ".").collect();
    let mut found = Vec::new();
    let n = walk(base, &comps, &mut 100_000, &mut found);
    (n, found)
}

/// When a file last changed, and when it was started. Not its modification time: a
/// downloader may set that to the server's date.
fn times(path: &std::path::Path) -> Option<(f64, f64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path).ok()?;
    let changed = m.ctime() as f64 + m.ctime_nsec() as f64 / 1e9;
    let started = m.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(changed, |d| d.as_secs_f64());
    Some((changed, started))
}

/// The last files made, newest first, of (changed, started, file). Files being written side
/// by side take turns as the last changed: within 2 s of it the last started comes first,
/// so their names don't trade places on every draw.
fn newest<T>(mut files: Vec<(f64, f64, T)>) -> Vec<T> {
    let last = files.iter().map(|f| f.0).fold(f64::NEG_INFINITY, f64::max);
    let at = |f: &(f64, f64, T)| if last - f.0 < 2.0 { last } else { f.0 };
    files.sort_by(|a, b| at(b).total_cmp(&at(a)).then(b.1.total_cmp(&a.1)));
    files.into_iter().take(NAMED).map(|f| f.2).collect()
}

/// A counted file's name: what the last wildcard of its glob matched, as the rest is the same
/// for all (`a` for `clips/*.mp4` and `clips/a.mp4`, or `*/done` and `a/done`).
fn glob_name(pattern: &str, path: &std::path::Path) -> String {
    let wild = |c: &&str| c.contains(['*', '?']);
    let comps: Vec<&str> = pattern.split('/').filter(|c| !c.is_empty()).collect();
    let (up, comp) = comps.iter().rev().copied().enumerate().find(|(_, c)| wild(c)).unwrap_or((0, ""));
    let name = path.iter().rev().nth(up).unwrap_or_default().to_string_lossy();
    let after = comp.rsplit(['*', '?']).next().unwrap_or("");
    name.strip_suffix(after).filter(|n| !n.is_empty()).unwrap_or(&name).to_string()
}

/// Files made a minute, by when each last changed: over the later half of the last ten
/// minutes' files, as the first few are often a trial with a pause after it. None when they
/// say no pace (made at once, or too few), or none came for much longer than it explains.
fn pace(changed: &[f64], now: f64) -> Option<f64> {
    let last = changed.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut recent: Vec<f64> = changed.iter().copied().filter(|t| last - t <= 600.0).collect();
    recent.sort_by(f64::total_cmp);
    if recent.len() >= 6 {
        recent.drain(..recent.len() / 2);
    }
    let span = last - recent.first().copied().unwrap_or(last);
    if recent.len() < 3 || span < 20.0 {
        return None;
    }
    let gap = span / (recent.len() - 1) as f64;
    (now - last <= (gap * 5.0).max(60.0)).then_some(60.0 / gap)
}

/// What `progress: … | count: <glob>` counts now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counted {
    pub n: f64,
    /// The last files made, newest first, by name.
    pub newest: Vec<String>,
    /// How many are made a minute.
    pub pace: Option<f64>,
}

pub type Counts = std::collections::HashMap<String, Counted>;

/// The live counts of those at work, by agent.
pub fn counts(s: &Session, meta: &Map<String, Value>, now: f64) -> Counts {
    let at_work = |a: &&crate::model::Agent| a.id == crate::model::MAIN || a.running();
    s.agents.values().filter(at_work).filter_map(|a| Some((a.id.clone(), counted(a, meta, now)?))).collect()
}

/// What an agent's `progress: … | count: <glob>` counts now.
pub fn counted(a: &crate::model::Agent, meta: &Map<String, Value>, now: f64) -> Option<Counted> {
    let pattern = crate::format::progress(a.text("progress")?).count?;
    let cwd = std::path::PathBuf::from(meta.get("cwd").and_then(Value::as_str).unwrap_or("."));
    let pattern = match pattern.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => pattern,
    };
    // a glob that matches nothing (yet, or wrongly) shouldn't hide the posted number
    let (n, mut files) = glob(&cwd, &pattern);
    if files.len() > LOOKED_AT {
        files.clear();
    }
    let files: Vec<_> = files.into_iter().filter_map(|f| times(&f).map(|(changed, started)| (changed, started, f))).collect();
    let pace = pace(&files.iter().map(|f| f.0).collect::<Vec<_>>(), now);
    (n > 0).then(|| Counted { n: n as f64, pace, newest: newest(files).iter().map(|f| glob_name(&pattern, f)).collect() })
}

/// The user's lasting layout file: $XDG_CONFIG_HOME/agent-status/layout.
pub fn prefs_path(env: crate::cli::Env) -> PathBuf {
    env("AGENT_STATUS_PREFS").map(PathBuf::from).unwrap_or_else(|| {
        env("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env("HOME").unwrap_or_default()).join(".config"))
            .join("agent-status/layout")
    })
}

/// When the pane holds the main agent for one more step at its turn end: the prefs
/// file's `turn_end:` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    /// Every turn: the status as shown, to check once more (the default).
    EveryTurn,
    /// Only when the status disagrees with the log.
    OnDrift,
    Never,
}

impl TurnEnd {
    pub const WORDS: &str = "every-turn, on-drift or never";
    pub fn parse(word: &str) -> Option<TurnEnd> {
        match word.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "every-turn" | "every" | "always" => Some(TurnEnd::EveryTurn),
            "on-drift" | "drift" => Some(TurnEnd::OnDrift),
            "never" | "off" => Some(TurnEnd::Never),
            _ => None,
        }
    }
}

/// The `turn_end:` setting; a missing, unreadable or unknown one is `EveryTurn`.
pub fn turn_end_pref(env: crate::cli::Env) -> TurnEnd {
    std::fs::read_to_string(prefs_path(env))
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("turn_end:").and_then(TurnEnd::parse)))
        .unwrap_or(TurnEnd::EveryTurn)
}

/// The `bell:` setting: ring when the user is needed. Off unless they say so.
pub fn bell_pref(prefs: Option<&str>) -> bool {
    prefs.and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("bell:"))).is_some_and(|v| v.trim().eq_ignore_ascii_case("on"))
}

pub fn read_prefs() -> Option<String> {
    std::fs::read_to_string(prefs_path(&|k| std::env::var(k).ok())).ok().filter(|s| !s.trim().is_empty())
}

/// The tail of the main agent's `watch:` file (relative paths are from the session's cwd).
pub fn watch_for(s: &Session, meta: &Map<String, Value>, now: f64) -> Option<WatchTail> {
    let raw = s.main().text("watch")?.trim().to_string();
    let raw = raw.split_whitespace().next()?.to_string();
    let expanded = match raw.strip_prefix("~/") {
        Some(rest) => std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest),
        None => std::path::PathBuf::from(&raw),
    };
    let path = if expanded.is_absolute() {
        expanded
    } else {
        std::path::PathBuf::from(meta.get("cwd").and_then(Value::as_str).unwrap_or(".")).join(expanded)
    };
    let mut wt = render::tail_file(&path, 3, now);
    wt.path = raw;
    Some(wt)
}

/// The session and its previous conversation, folded, plus the view state for `now`.
pub fn load(store: &Store, session: &str, now: f64) -> (Session, ViewState) {
    let s = store.events_path(session).map(|p| Session::from_log(session, p).0).unwrap_or_else(|| Session::new(session));
    let v = view_state(store, session, &s, now);
    (s, v)
}

/// The view state around an already folded session: title, previous conversation,
/// seen time, watched file, prefs.
pub fn view_state(store: &Store, session: &str, s: &Session, now: f64) -> ViewState {
    let meta = store.read_meta(session);
    let title = meta
        .get("cwd")
        .and_then(Value::as_str)
        .and_then(|c| std::path::Path::new(c).file_name().and_then(|n| n.to_str()).map(str::to_string))
        .unwrap_or_else(|| session.chars().take(8).collect());
    let previous = meta
        .get("previous")
        .and_then(Value::as_str)
        .filter(|p| safe_name(p) && *p != session)
        .and_then(|p| Some(std::sync::Arc::new(Session::from_log(p, store.events_path(p)?).0)));
    let seen_at = meta.get("seen_at").and_then(Value::as_f64);
    let watch = watch_for(s, &meta, now);
    let answered = crate::prompts::answered(store, s, &meta);
    ViewState { now, title, seen_at, previous, watch, answered, prefs: read_prefs(), deaf: !meta.contains_key("hears"), over: store.ended(session), ..Default::default() }.with_counts(counts(s, &meta, now))
}

/// `agent-status snapshot [SESSION]`: the view model as one line of JSON.
pub fn snapshot_cmd(store: &Store, args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let Some(session) = args.iter().find(|a| !a.starts_with('-')).cloned().or_else(|| store.latest_session()) else {
        let _ = writeln!(stderr, "agent-status: no sessions yet");
        return 1;
    };
    if !safe_name(&session) || !store.dir(&session).is_some_and(|d| d.is_dir()) {
        let _ = writeln!(stderr, "agent-status: no status for session {session:?}");
        return 1;
    }
    let (s, mut v) = load(store, &session, now());
    // `--seen-at T`: the viewer's own focus time
    if let Some(i) = args.iter().position(|a| a == "--seen-at")
        && let Some(t) = args.get(i + 1).and_then(|x| x.parse::<f64>().ok())
    {
        v.seen_at = Some(v.seen_at.map_or(t, |x| x.max(t)));
    }
    let vm = crate::viewmodel::build(&s, &v);
    let _ = writeln!(stdout, "{}", serde_json::to_string(&vm).unwrap_or_default());
    0
}

/// A drawn line as a terminal takes it: each span's 24-bit colours and weight, all off again
/// at its end. What a span says is only text: a control character in it is dropped.
fn ansi(line: &Line) -> String {
    let codes = |st: Style| {
        let mut c = String::from("0");
        for (m, code) in [(Modifier::BOLD, ";1"), (Modifier::DIM, ";2"), (Modifier::ITALIC, ";3"), (Modifier::UNDERLINED, ";4"), (Modifier::REVERSED, ";7")] {
            if st.add_modifier.contains(m) {
                c += code;
            }
        }
        // the theme has no other kind of colour
        if let Some(Color::Rgb(r, g, b)) = st.fg {
            c += &format!(";38;2;{r};{g};{b}");
        }
        if let Some(Color::Rgb(r, g, b)) = st.bg {
            c += &format!(";48;2;{r};{g};{b}");
        }
        c
    };
    let styles = line.spans.iter().map(|s| line.style.patch(s.style));
    let mut spans: Vec<(Style, String)> = styles.zip(line.spans.iter().map(|s| render::clean(&s.content))).collect();
    // the blanks that fill the line up to the width, but for those with a colour behind them
    while spans.last().is_some_and(|(st, t)| t.trim().is_empty() && st.bg.is_none()) {
        spans.pop();
    }
    if spans.is_empty() {
        return String::new();
    }
    spans.iter().map(|(st, t)| format!("\x1b[{}m{t}", codes(*st))).collect::<String>() + "\x1b[0m"
}

/// Drawn lines for a terminal, without the empty ones at the end.
fn coloured(lines: &[Line]) -> String {
    let mut out: Vec<String> = lines.iter().map(ansi).collect();
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// `show --json`, for a front end that draws pictures itself: the coloured lines, blank where
/// a picture goes, and each picture's file and cells. `cell_hw` is the shape of its cells.
fn drawn(vm: &crate::viewmodel::ViewModel, width: usize, height: usize, cell_hw: Option<f64>, t: &Theme) -> Value {
    let gfx = Kitty::new(cell_hw, 0);
    let f = crate::gloss::frame(vm, &crate::gloss::Ui::default(), 0, 0, width, height, t, &gfx);
    let mut at: std::collections::HashMap<u32, (usize, usize)> = std::collections::HashMap::new();
    let mut lines = f.lines;
    for (row, line) in lines.iter_mut().enumerate() {
        let mut col = 0;
        for span in line.spans.iter_mut() {
            let cells = render::w(&span.content);
            if let Some(id) = gfx.placement_of(span) {
                at.entry(id).or_insert((row, col));
                *span = " ".repeat(cells).into();
            }
            col += cells;
        }
    }
    let pictures = f.placements.iter().filter_map(|p| {
        let (row, col) = at.get(&p.id)?;
        // the id changes with the file, so what is drawn once need not be read again
        Some(json!({"id": p.id, "path": p.path, "row": row, "col": col, "cols": p.cols, "rows": p.rows}))
    });
    json!({"pictures": pictures.collect::<Vec<_>>(), "lines": lines.iter().map(ansi).collect::<Vec<_>>()})
}

pub fn show_cmd(store: &Store, args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let (mut session, mut agent) = (None, None);
    let (mut width, mut height) = (80usize, 40usize);
    let (mut color, mut json, mut cell_hw) = (false, false, None);
    let mut classic = std::env::var("AGENT_STATUS_STYLE").is_ok_and(|s| s == "classic");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-w" | "--width" => width = it.next().and_then(|x| x.parse().ok()).unwrap_or(width),
            "-H" | "--height" => height = it.next().and_then(|x| x.parse().ok()).unwrap_or(height),
            "--color" => color = true,
            "--json" => json = true,
            "--cell-ratio" => match it.next().and_then(|x| x.parse::<f64>().ok()).filter(|r| r.is_finite()) {
                Some(r) => cell_hw = Some(r.clamp(0.8, 4.0)),
                None => {
                    let _ = writeln!(stderr, "agent-status: --cell-ratio needs a number (how tall a cell is to its width)");
                    return 1;
                }
            },
            "--agent" => match it.next() {
                Some(id) => agent = Some(id.clone()),
                None => {
                    let _ = writeln!(stderr, "agent-status: --agent needs a helper's id");
                    return 1;
                }
            },
            "--classic" => classic = true,
            "--gloss" => classic = false,
            other => session = Some(other.to_string()),
        }
    }
    let Some(session) = session.or_else(|| store.latest_session()) else {
        let _ = writeln!(stderr, "agent-status: no sessions yet");
        return 1;
    };
    if !safe_name(&session) || !store.dir(&session).is_some_and(|d| d.is_dir()) {
        let _ = writeln!(stderr, "agent-status: no status for session {session:?}");
        return 1;
    }
    let (s, mut v) = load(store, &session, now());
    if let Some(id) = &agent
        && !s.agents.contains_key(id)
    {
        let _ = writeln!(stderr, "agent-status: no agent {id:?} in session {session:?}");
        return 1;
    }
    if json {
        v.agent = agent;
        let vm = crate::viewmodel::build(&s, &v);
        let out = drawn(&vm, width.clamp(20, 400), height.clamp(4, 400), cell_hw, &Theme::load(&render::theme_path()));
        let _ = writeln!(stdout, "{out}");
        return 0;
    }
    // an agent's page is only drawn in the default look
    classic = classic && agent.is_none();
    v.agent = agent;
    let (width, height) = (width.clamp(20, 400), height.clamp(4, 400));
    let text = match (classic, color) {
        (true, false) => render::plain(&s, &v, width, height),
        (true, true) => coloured(&render::view_lines(&s, &v, width, height, &Theme::load(&render::theme_path()))),
        (false, false) => crate::gloss::plain(&crate::viewmodel::build(&s, &v), width, height),
        (false, true) => coloured(&crate::gloss::view_lines(&crate::viewmodel::build(&s, &v), 0, 0, width, height, &Theme::load(&render::theme_path()))),
    };
    let _ = writeln!(stdout, "{text}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(wild("*.mp4", "a.mp4") && !wild("*.mp4", "a.mp4.part") && wild("l?sson*", "lesson-1"));
        let d = tempfile::tempdir().unwrap();
        for f in ["videos/a/1.mp4", "videos/a/2.mp4.part", "videos/b/3.mp4", "videos/b/deep/4.mp4", "videos/.hidden.mp4"] {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        assert_eq!(count_glob(d.path(), "videos/*/*.mp4"), 2);
        assert_eq!(count_glob(d.path(), "videos/**/*.mp4"), 3);
        assert_eq!(count_glob(d.path(), "./videos/*/*"), 3);
        assert_eq!(count_glob(d.path(), "nothing/*"), 0);
        assert_eq!(count_glob(d.path(), "videos/**"), 4);
        std::fs::create_dir_all(d.path().join("videos/.cache")).unwrap();
        std::fs::write(d.path().join("videos/.cache/5.mp4"), "x").unwrap();
        assert_eq!(count_glob(d.path(), "videos/**/*.mp4"), 3);
    }

    /// A live count names the last files made, by what the glob's last wildcard matched:
    /// every file of `*/done` is called `done`.
    #[test]
    fn a_live_count_names_its_newest_files() {
        let d = tempfile::tempdir().unwrap();
        let secs = std::time::Duration::from_secs;
        // made in this order, each stamped with its server's date, as wget does
        for (f, date) in [("runs/lane-1/done", 5), ("runs/lane-2/done", 4), ("clips/gumbi.mp4", 9), ("clips/raiz.mp4", 3), ("clips/webster.mp4", 7), ("clips/snapu.mp4", 1), ("clips/z.log", 8)] {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(p).unwrap().set_modified(std::time::UNIX_EPOCH + secs(date * 1_000_000)).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        let counted = |glob: &str| {
            let post = crate::format::parse(&format!("progress: 0/9 x | count: {glob}"));
            let s = Session::from_events("s", &[crate::store::Event { v: 2, ts: 1.0, session: "s".into(), agent: crate::model::MAIN.into(), kind: "status".into(), data: serde_json::to_value(post).unwrap() }]);
            let meta = Map::from_iter([("cwd".to_string(), Value::from(d.path().to_str().unwrap()))]);
            counts(&s, &meta, 0.0).remove(crate::model::MAIN).map(|c| (c.n, c.newest))
        };
        let names = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(counted("clips/*.mp4"), Some((4.0, names(&["snapu", "webster", "raiz"]))));
        assert_eq!(counted("runs/*/done"), Some((2.0, names(&["lane-2", "lane-1"]))));
        assert_eq!(counted("clips/raiz.mp4"), Some((1.0, names(&["raiz.mp4"]))));
        assert_eq!(counted("none/*.mp4"), None, "the posted number stands");
        // a helper's too, while it runs
        let of = |agent: &str, kind: &str, data: Value| crate::store::Event { v: 2, ts: 1.0, session: "s".into(), agent: agent.into(), kind: kind.into(), data };
        let post = serde_json::to_value(crate::format::parse("progress: 0/9 x | count: runs/*/done")).unwrap();
        let mut evs: Vec<_> = ["h1", "h2"].into_iter().flat_map(|h| [of(h, "agent_start", serde_json::json!({})), of(h, "status", post.clone())]).collect();
        evs.push(of("h2", "agent_stop", serde_json::json!({})));
        let meta = Map::from_iter([("cwd".to_string(), Value::from(d.path().to_str().unwrap()))]);
        assert_eq!(counts(&Session::from_events("s", &evs), &meta, 0.0).into_iter().map(|(id, c)| (id, c.n)).collect::<Vec<_>>(), [("h1".to_string(), 2.0)]);
    }

    /// `show --color`: the same text as without it, in the theme's colours, and nothing an
    /// agent wrote can reach the terminal as an escape. The session is the last word, so
    /// that a version without these options still takes it.
    #[test]
    fn show_in_colour_and_one_agents_page() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().to_path_buf());
        let post = |text: &str| serde_json::to_value(crate::format::parse(text)).unwrap();
        for (ts, agent, kind, data) in [
            (1.0, crate::model::MAIN, "status", post("doing: Painting the \u{1b}[31mdoor\nask: Red or blue?")),
            (2.0, "a1", "agent_start", serde_json::json!({"label": "hinge lane"})),
            (3.0, "a1", "status", post("doing: Oiling hinges")),
        ] {
            store.append("s1", agent, kind, data, Some(ts)).unwrap();
        }
        let run = |args: &[&str]| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let code = show_cmd(&store, &args, &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        };
        let bare = |s: &str| {
            let (mut out, mut esc) = (String::new(), false);
            for c in s.chars() {
                match (esc, c) {
                    (false, '\u{1b}') => esc = true,
                    (true, 'm') => esc = false,
                    (true, _) => {}
                    (false, c) => out.push(c),
                }
            }
            out.lines().map(|l| l.trim_end().to_string()).collect::<Vec<_>>().join("\n")
        };
        let (code, plain, _) = run(&["-w", "90", "-H", "30", "s1"]);
        assert_eq!(code, 0);
        assert!(plain.contains("Painting the") && !plain.contains("\u{1b}[38;2;"), "{plain}");
        let (code, coloured, _) = run(&["--color", "-w", "90", "-H", "30", "s1"]);
        assert_eq!(code, 0);
        assert!(coloured.contains("\u{1b}[") && coloured.contains(";38;2;") && coloured.contains(";48;2;"), "{coloured}");
        assert!(!coloured.contains("\u{1b}[31m"), "an agent's own escape: {coloured:?}");
        assert!(coloured.lines().all(|l| !l.contains('\u{1b}') || l.ends_with("\u{1b}[0m")), "a line leaves nothing on for the next");
        let same = |s: &str| s.lines().filter(|l| !l.contains("door")).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(same(&bare(&coloured)), same(&bare(&plain)));

        let (code, page, _) = run(&["--color", "--agent", "a1", "-w", "90", "-H", "30", "s1"]);
        assert_eq!(code, 0);
        assert!(page.contains("hinge lane") && page.contains("Oiling hinges") && !page.contains("Painting the"), "{page}");
        // one the log doesn't know: said, not the session's page passed off as its own
        let (code, _, err) = run(&["--agent", "nobody", "s1"]);
        assert!(code == 1 && err.contains("nobody"), "{err}");
    }

    /// `show --json`: where each picture goes, the cells blank there, no kitty codes left.
    #[test]
    fn show_json_says_where_the_pictures_go() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        // a PNG as far as its header: 200x100
        let png = d.path().join("a shot.png");
        let mut head = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        head.extend([0, 0, 0, 200, 0, 0, 0, 100, 8, 6, 0, 0, 0]);
        std::fs::write(&png, head).unwrap();
        let post = format!("doing: Drawing\npanel look: image {} rows=6 \"the look\"", png.display().to_string().replace("a shot", "b"));
        std::fs::copy(&png, d.path().join("b.png")).unwrap();
        store.append("s1", crate::model::MAIN, "status", serde_json::to_value(crate::format::parse(&post)).unwrap(), None).unwrap();
        let run = |args: &[&str]| -> Value {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            assert_eq!(show_cmd(&store, &args, &mut out, &mut err), 0);
            serde_json::from_slice(&out).unwrap()
        };
        let got = run(&["--json", "--cell-ratio", "2.0", "-w", "80", "-H", "40", "s1"]);
        let pics = got["pictures"].as_array().unwrap();
        assert_eq!(pics.len(), 1, "{got}");
        let n = |k: &str| pics[0][k].as_u64().unwrap() as usize;
        assert!(pics[0]["path"].as_str().unwrap().ends_with("/b.png"));
        // twice as wide as tall, in cells twice as tall as wide
        assert_eq!(n("cols"), 4 * n("rows"), "{got}");
        let lines: Vec<&str> = got["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
        assert!(lines.iter().any(|l| l.contains("THE LOOK")) && n("row") + n("rows") <= lines.len());
        assert!(lines[n("row")..n("row") + n("rows")].iter().all(|l| l.trim().is_empty()), "{got}");
        assert!(!got.to_string().contains(crate::kitty::PLACEHOLDER));
        // other cells, another shape
        let square = run(&["--json", "--cell-ratio", "1.0", "-w", "80", "-H", "40", "s1"]);
        assert_eq!(square["pictures"][0]["cols"].as_u64().unwrap(), 2 * square["pictures"][0]["rows"].as_u64().unwrap());
        // too short a pane for it: said in words, no picture half drawn
        let short = run(&["--json", "-w", "80", "-H", "6", "s1"]);
        assert_eq!(short["pictures"].as_array().unwrap().len(), 0, "{short}");
    }

    /// Where a layout's column has nothing to show its row is laid out again: still one of each
    /// picture. Text cut beside one, with emoji that take two cells, does not move it.
    #[test]
    fn show_json_has_each_picture_once_in_its_column() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        let mut head = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        head.extend([0, 0, 0, 200, 0, 0, 0, 100, 8, 6, 0, 0, 0]);
        for f in ["a.png", "b.png"] {
            std::fs::write(d.path().join(f), &head).unwrap();
        }
        std::fs::write(d.path().join("log"), "\u{26a0}\u{fe0f} warning: a line that is much too long for half of the pane it is in\n".repeat(8)).unwrap();
        let post = |session: &str, text: String| {
            let body = serde_json::to_value(crate::format::parse(&text.replace("DIR", &d.path().display().to_string()))).unwrap();
            store.append(session, crate::model::MAIN, "status", body, None).unwrap();
        };
        let run = |args: &[&str]| -> (i32, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let code = show_cmd(&store, &args, &mut out, &mut err);
            (code, String::from_utf8(if code == 0 { out } else { err }).unwrap())
        };
        post("two", "doing: x\npanel look: compare a=DIR/a.png b=DIR/b.png rows=6\nlayout: look | gone".into());
        let got: Value = serde_json::from_str(&run(&["--json", "-w", "120", "-H", "40", "two"]).1).unwrap();
        assert_eq!(got["pictures"].as_array().unwrap().len(), 2, "{}", got["pictures"]);

        post("beside", "doing: x\npanel t: tail DIR/log rows=6\npanel look: image DIR/a.png rows=6\nlayout: t | look".into());
        let got: Value = serde_json::from_str(&run(&["--json", "-w", "100", "-H", "24", "beside"]).1).unwrap();
        assert!(got["lines"].to_string().contains("warning"), "{got}");
        let plain = run(&["-w", "100", "-H", "24", "beside"]).1;
        assert!(plain.lines().all(|l| render::w(l) <= 100), "{plain}");
        let title = plain.lines().find(|l| l.contains("LOOK")).unwrap();
        let col = render::w(title.split("LOOK").next().unwrap());
        assert_eq!(got["pictures"][0]["col"].as_u64().unwrap() as usize, col, "{plain}\n{}", got["pictures"]);

        // an option without its value is said, not taken for something else
        assert_eq!(run(&["two", "--agent"]).0, 1);
        assert!(run(&["--json", "--cell-ratio", "two"]).1.contains("--cell-ratio"));
        // cells of any shape asked for, within reason
        let rows = |ratio: &str| serde_json::from_str::<Value>(&run(&["--json", "--cell-ratio", ratio, "beside"]).1).unwrap()["pictures"].clone();
        assert_eq!(rows("9"), rows("4"));
        assert_ne!(rows("9"), rows("2"));
    }

    /// Several files written at once trade places as the last one written, every second:
    /// among those the last started comes first, so the names hold still.
    #[test]
    fn files_written_together_keep_their_order() {
        // (written, started, name)
        let order = |files: &[(f64, f64, &str)]| newest(files.iter().map(|(w, s, n)| (*w, *s, n.to_string())).collect());
        assert_eq!(order(&[(100.0, 10.0, "a"), (100.9, 11.0, "b"), (100.4, 12.0, "c"), (90.0, 13.0, "old")]), ["c", "b", "a"]);
        assert_eq!(order(&[(101.9, 10.0, "a"), (101.1, 11.0, "b"), (101.5, 12.0, "c"), (90.0, 13.0, "old")]), ["c", "b", "a"]);
        // finished one after another: the last one finished, whenever it was started
        assert_eq!(order(&[(100.0, 1.0, "slow"), (95.0, 3.0, "b"), (90.0, 2.0, "c")]), ["slow", "b", "c"]);
    }

    /// The user's own download: three clips to try it, a pause, then all of them.
    #[test]
    fn a_trial_run_does_not_slow_the_pace() {
        let all: Vec<f64> = [0.0, 4.0, 6.0].into_iter().chain((0..48).map(|i| 54.0 + 1.5 * i as f64)).collect();
        assert_eq!(pace(&all, 125.0), Some(40.0));
        assert_eq!(pace(&all[..12], 66.5), None, "too soon to tell");
    }

    #[test]
    fn a_pace_from_the_files_own_times() {
        let every = |from: f64, step: f64, n: usize| (0..n).map(|i| from + step * i as f64).collect::<Vec<_>>();
        let near = |p: Option<f64>, want: f64| p.is_some_and(|p| (p - want).abs() < 0.2);
        // 8 a minute, in any order, with yesterday's run beside them
        let mut files = every(1_000_000.0, 7.5, 40);
        files.reverse();
        files.extend(every(900_000.0, 0.1, 500));
        let last = 1_000_000.0 + 7.5 * 39.0;
        assert!(near(pace(&files, last + 3.0), 8.0), "{:?}", pace(&files, last + 3.0));
        // it slowed down: what counts is the last ten minutes
        let slowed = [every(0.0, 1.0, 300), every(400.0, 30.0, 40)].concat();
        assert!(near(pace(&slowed, 1580.0), 2.0), "{:?}", pace(&slowed, 1580.0));
        // stopped: a finish time would be made up
        assert_eq!(pace(&files, last + 90.0), None);
        // copied at once, or only begun
        assert_eq!(pace(&[50.0; 30], 51.0), None);
        assert_eq!(pace(&[50.0, 80.0], 81.0), None);
        assert_eq!(pace(&[], 81.0), None);
    }
}
