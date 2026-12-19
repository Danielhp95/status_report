//! `agent-status show`: the view, once, as plain text.

use crate::model::Session;
use crate::render::{self, ViewState, WatchTail};
use serde_json::Map;
use crate::store::{Store, now, safe_name};
use serde_json::Value;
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

/// Files matching a glob (`*`, `?`, `**`), counted; stops after 100k entries.
pub fn count_glob(base: &std::path::Path, pattern: &str) -> usize {
    fn walk(dir: &std::path::Path, comps: &[&str], budget: &mut usize) -> usize {
        let Some((first, rest)) = comps.split_first() else { return 0 };
        if *first == "**" && rest.is_empty() {
            // `dir/**`: every file below
            return walk(dir, &["**", "*"], budget);
        }
        if *budget == 0 {
            return 0;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
        let mut n = 0;
        let entries: Vec<_> = rd.flatten().collect();
        *budget = budget.saturating_sub(entries.len());
        if *first == "**" {
            n += walk(dir, rest, budget);
            for e in &entries {
                if e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.') {
                    n += walk(&e.path(), comps, budget);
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
            } else if is_dir {
                n += walk(&e.path(), rest, budget);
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
    let mut budget = 100_000;
    walk(base, &comps, &mut budget)
}

/// The live count for the main agent's `progress: … | count: <glob>`.
pub fn progress_count(s: &Session, meta: &Map<String, Value>) -> Option<f64> {
    let glob = crate::format::progress(s.main().text("progress")?).count?;
    let cwd = std::path::PathBuf::from(meta.get("cwd").and_then(Value::as_str).unwrap_or("."));
    let glob = match glob.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => glob,
    };
    // a glob that matches nothing (yet, or wrongly) shouldn't hide the posted number
    Some(count_glob(&cwd, &glob) as f64).filter(|n| *n > 0.0)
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
    let count = progress_count(s, &meta);
    ViewState { now, title, seen_at, previous, watch, count, prefs: read_prefs(), ..Default::default() }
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

pub fn show_cmd(store: &Store, args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let mut session = None;
    let (mut width, mut height) = (80usize, 40usize);
    let mut classic = std::env::var("AGENT_STATUS_STYLE").is_ok_and(|s| s == "classic");
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-w" | "--width" => width = it.next().and_then(|x| x.parse().ok()).unwrap_or(width),
            "-H" | "--height" => height = it.next().and_then(|x| x.parse().ok()).unwrap_or(height),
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
    let (s, v) = load(store, &session, now());
    let (width, height) = (width.clamp(20, 400), height.clamp(4, 400));
    let text = if classic {
        render::plain(&s, &v, width, height)
    } else {
        crate::gloss::plain(&crate::viewmodel::build(&s, &v), width, height)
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
}
