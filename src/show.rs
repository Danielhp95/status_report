//! `agent-status show`: the view, once, as plain text.

use crate::model::Session;
use crate::render::{self, ViewState};
use crate::store::{Store, now, safe_name};
use serde_json::Value;
use std::io::Write;

/// The session and its previous conversation, folded, plus the view state for `now`.
pub fn load(store: &Store, session: &str, now: f64) -> (Session, ViewState) {
    let s = Session::from_events(session, &store.read_events(session));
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
        .map(|p| Box::new(Session::from_events(p, &store.read_events(p))));
    let seen_at = meta.get("seen_at").and_then(Value::as_f64);
    (s, ViewState { now, title, seen_at, previous, ..Default::default() })
}

pub fn show_cmd(store: &Store, args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let mut session = None;
    let (mut width, mut height) = (80usize, 40usize);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-w" | "--width" => width = it.next().and_then(|x| x.parse().ok()).unwrap_or(width),
            "-H" | "--height" => height = it.next().and_then(|x| x.parse().ok()).unwrap_or(height),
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
    let _ = writeln!(stdout, "{}", render::plain(&s, &v, width.clamp(20, 400), height.clamp(4, 400)));
    0
}
