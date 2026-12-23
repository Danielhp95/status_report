//! The user's `r`: every agent at work is asked for a fresh status, once, by the next hook
//! of its own, and the pane counts the answers. A request is a file in the agent's inbox,
//! beside the user's messages.

use crate::model::{Agent, Asked, MAIN, Session};
use crate::store::Store;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// An agent that posted this lately is as fresh as it gets.
const FRESH_SECS: f64 = 30.0;
/// One that was told this long ago and has not posted may be asked again.
const TOLD_SECS: f64 = 120.0;
/// Nobody waits longer than this for an answer.
pub const ASKED_SECS: f64 = 900.0;

/// The request for a fresh status that `a` has yet to answer.
pub fn open(a: &Agent, now: f64) -> Option<&Asked> {
    a.owes().filter(|q| now - q.at < ASKED_SECS)
}

/// Since when it is plain that the session's hooks, older ones, hand no request over: an
/// agent that was asked has ended a step, and none of them has heard.
pub fn unheard(s: &Session, now: f64) -> Option<f64> {
    let asked: Vec<&Agent> = s.refresh.as_ref()?.agents.iter().filter_map(|id| s.agents.get(id)).collect();
    if asked.iter().any(|a| a.asked.is_some_and(|q| q.told.is_some())) {
        return None;
    }
    // a step that ended as it was asked may have been past its hook; one that ends now may
    // be before it
    let passed = |a: &&Agent| open(a, now).and_then(|q| a.commands.iter().map(|c| c.ts).find(|t| *t > q.at + 1.0 && now - t > 1.0));
    asked.iter().filter_map(passed).reduce(f64::min)
}

fn file(store: &Store, session: &str, agent: &str) -> Option<PathBuf> {
    crate::inbox::dir(store, session, agent).map(|d| d.join("refresh"))
}

/// Ask every agent at work, or `only` the one whose page is open, leaving out those that
/// have just posted and those with a request still open. How many were asked; `Err` says
/// why there was nobody to ask.
pub fn press(store: &Store, s: &Session, only: Option<&str>, now: f64) -> Result<usize, String> {
    if store.ended(&s.id) {
        return Err("this session has ended: nobody is there to ask".into());
    }
    if let Some(a) = only.and_then(|id| s.agents.get(id)).filter(|a| a.id != MAIN && !a.running()) {
        return Err(format!("{} has finished: it can't be asked", a.display_name()));
    }
    let unheard = unheard(s, now).is_some();
    let (mut asked, mut waiting, mut fresh) = (Vec::new(), Vec::new(), 0);
    for a in std::iter::once(s.main()).chain(s.helpers().filter(|a| a.running())).filter(|a| only.is_none_or(|id| id == a.id)) {
        if !unheard && a.owes().is_some_and(|q| q.told.map_or(now - q.at < ASKED_SECS, |t| now - t < TOLD_SECS)) {
            waiting.push(a.id.as_str());
        } else if a.last_post.is_some_and(|p| now - p < FRESH_SECS) {
            fresh += 1;
        } else {
            asked.push(a.id.as_str());
        }
    }
    if asked.is_empty() && waiting.is_empty() {
        let who = if fresh == 1 { "it".to_string() } else { format!("all {fresh}") };
        return Err(format!("{who} posted less than {FRESH_SECS}s ago"));
    }
    if asked.is_empty() {
        return Ok(0);
    }
    let failed = |e: std::io::Error| format!("can't ask: {e}");
    // in the log first: a hook may take the file the moment it is there
    store.append(&s.id, MAIN, "refresh", json!({"asked": asked, "open": waiting, "fresh": fresh}), Some(now)).map_err(failed)?;
    for id in &asked {
        let Some(f) = file(store, &s.id, id) else { continue };
        crate::store::mkdirs(f.parent().unwrap()).and_then(|()| crate::store::write_atomic(&f, now.to_string().as_bytes())).map_err(failed)?;
    }
    if asked.contains(&MAIN) {
        crate::hooks::ring(store, &s.id, now);
    }
    Ok(asked.len())
}

/// The request that waits for `agent`, for its hook to hand over; nothing when it posted
/// since, or nobody waits any more. Of several hooks at once, one gets it. `woke`: it starts
/// a turn of the main agent, which was idle.
pub fn take(store: &Store, session: &str, agent: &str, woke: bool, now: f64) -> Option<String> {
    let file = file(store, session, agent)?;
    let asked: Option<f64> = std::fs::read_to_string(&file).ok()?.trim().parse().ok();
    std::fs::remove_file(&file).ok()?;
    let posted = store.read_meta(session).get(&format!("last_post_{agent}")).and_then(Value::as_f64);
    if asked.is_none_or(|at| now - at >= ASKED_SECS || posted.is_some_and(|p| p > at)) {
        return None;
    }
    let _ = store.append(session, agent, "refresh_read", if woke { json!({"woke": true}) } else { json!({}) }, Some(now));
    // the pane's own request about a stale line can wait
    let _ = store.update_meta(session, Map::from_iter([(format!("drift_at_{agent}"), json!(now))]));
    Some(words(agent == MAIN))
}

/// Drop what waits for a helper that ends: it is not held for it.
pub fn forget(store: &Store, session: &str, agent: &str) {
    if let Some(f) = file(store, session, agent) {
        let _ = std::fs::remove_file(f);
    }
}

fn words(main: bool) -> String {
    let after = if main {
        "Then go on with your work where you were. No answer in the chat; if your turn was already over, reply with only: Status posted."
    } else {
        "Then go on with your work where you were. It needs no other answer, here or in your report."
    };
    format!(
        "{} the user pressed r in the status pane, to see where you are now. Post your own status once, in a few short lines, with `agent-status <<'STATUS'`: `doing:` as it is this minute, the plan items that moved on (`done:`, `start:`), `progress:` if you count something, `ask:` if you need them. {after}",
        crate::drift::PREFIX
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MAIN, Session};
    use crate::store::Store;
    use serde_json::{Map, Value, json};

    fn take(store: &Store, session: &str, agent: &str, now: f64) -> Option<String> {
        super::take(store, session, agent, false, now)
    }

    /// The main agent, two helpers at work and one that has finished; last posts long ago.
    fn at_work() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        let log = |ts: f64, agent: &str, kind: &str, data: Value| store.append("s1", agent, kind, data, Some(ts)).unwrap();
        log(1.0, MAIN, "prompt", json!({}));
        for (i, id) in ["h1", "h2", "h3"].iter().enumerate() {
            log(2.0 + i as f64, id, "agent_start", json!({"label": format!("Helper {id}")}));
        }
        log(9.0, "h3", "agent_stop", json!({}));
        for id in [MAIN, "h1", "h2"] {
            post(&store, id, 10.0);
        }
        (d, store)
    }
    fn post(store: &Store, agent: &str, ts: f64) {
        store.append("s1", agent, "status", serde_json::to_value(crate::format::parse("doing: x")).unwrap(), Some(ts)).unwrap();
        store.update_meta("s1", Map::from_iter([(format!("last_post_{agent}"), json!(ts))])).unwrap();
    }
    fn session(store: &Store) -> Session {
        Session::from_log("s1", store.events_path("s1").unwrap()).0
    }
    fn press_at(store: &Store, now: f64) -> Result<usize, String> {
        press(store, &session(store), None, now)
    }
    fn rounds(store: &Store) -> Vec<Value> {
        store.read_events("s1").into_iter().filter(|e| e.kind == "refresh").map(|e| e.data).collect()
    }
    /// Who still has a request open.
    fn owe(store: &Store) -> Vec<String> {
        let s = session(store);
        s.agents.values().filter(|a| a.owes().is_some()).map(|a| a.id.clone()).collect()
    }

    #[test]
    fn a_press_asks_everyone_at_work_and_each_once() {
        let (_d, store) = at_work();
        assert_eq!(press_at(&store, 100.0), Ok(3));
        assert_eq!(rounds(&store), [json!({"asked": ["main", "h1", "h2"], "open": [], "fresh": 0})]);
        assert_eq!(owe(&store), ["h1", "h2", "main"]);
        assert_eq!(take(&store, "s1", "h3", 101.0), None, "it has finished");
        let got = take(&store, "s1", "h1", 101.0).unwrap();
        assert!(got.starts_with(crate::drift::PREFIX) && got.contains("pressed r") && got.contains("agent-status <<'STATUS'"), "{got}");
        assert_eq!(take(&store, "s1", "h1", 102.0), None, "once");
        assert!(take(&store, "s1", MAIN, 102.0).unwrap().contains("reply with only: Status posted."), "an idle main agent has to say something");
        assert_eq!(session(&store).agents["h1"].asked.as_ref().unwrap().told, Some(101.0));
        // told is not answered
        assert_eq!(owe(&store), ["h1", "h2", "main"]);
        post(&store, "h1", 105.0);
        assert_eq!(owe(&store), ["h2", "main"]);
    }

    #[test]
    fn pressed_again_it_asks_nobody_twice() {
        let (_d, store) = at_work();
        press_at(&store, 100.0).unwrap();
        assert_eq!(press_at(&store, 101.0), Ok(0), "all three are still open");
        assert_eq!(rounds(&store).len(), 1);
        take(&store, "s1", "h1", 102.0).unwrap();
        post(&store, "h1", 105.0);
        // one that has just posted is fresh, and those still open are not asked again
        assert_eq!(press_at(&store, 110.0), Ok(0));
        assert_eq!(press_at(&store, 150.0), Ok(1));
        assert_eq!(rounds(&store)[1], json!({"asked": ["h1"], "open": ["main", "h2"], "fresh": 0}));
        let s = session(&store);
        assert_eq!((s.agents["h1"].asked.as_ref().unwrap().at, s.agents["h2"].asked.as_ref().unwrap().at), (150.0, 100.0));
        assert!(take(&store, "s1", "h2", 151.0).is_some() && take(&store, "s1", "h2", 151.0).is_none());
        // told a while ago and silent since: it may have been lost on it
        assert_eq!(press_at(&store, 152.0), Ok(0));
        assert_eq!(press_at(&store, 152.0 + TOLD_SECS), Ok(1));
        assert_eq!(rounds(&store)[2]["asked"], json!(["h2"]));
    }

    #[test]
    fn when_all_have_just_posted_nobody_is_asked() {
        let (_d, store) = at_work();
        assert_eq!(press_at(&store, 20.0), Err("all 3 posted less than 30s ago".into()));
        assert!(rounds(&store).is_empty());
        post(&store, "h2", 90.0);
        assert_eq!(press_at(&store, 100.0), Ok(2));
        assert_eq!(rounds(&store), [json!({"asked": ["main", "h1"], "open": [], "fresh": 1})]);
    }

    #[test]
    fn a_status_posted_meanwhile_is_the_answer() {
        let (_d, store) = at_work();
        press_at(&store, 100.0).unwrap();
        post(&store, "h1", 101.0);
        assert_eq!(take(&store, "s1", "h1", 102.0), None, "it posted by itself: not asked for the same again");
        assert_eq!(owe(&store), ["h2", "main"]);
    }

    /// The hooks of an older version hand nothing over: another press asks again, in case
    /// they were replaced meanwhile.
    #[test]
    fn unheard_it_is_asked_again() {
        let (_d, store) = at_work();
        press_at(&store, 100.0).unwrap();
        store.append("s1", "h1", "command", json!({"summary": "x", "ok": true}), Some(105.0)).unwrap();
        assert_eq!(press_at(&store, 105.5), Ok(0), "its hook may not be done");
        assert_eq!(press_at(&store, 110.0), Ok(3));
        assert!(take(&store, "s1", "h1", 111.0).is_some());
        assert_eq!(press_at(&store, 120.0), Ok(0));
    }

    /// Nobody waits any more for what was asked that long ago.
    #[test]
    fn an_old_request_is_not_handed_over() {
        let (_d, store) = at_work();
        press_at(&store, 100.0).unwrap();
        assert_eq!(take(&store, "s1", "h1", 100.0 + ASKED_SECS), None);
        assert!(take(&store, "s1", "h2", 99.0 + ASKED_SECS).is_some());
        assert_eq!(press_at(&store, 101.0 + ASKED_SECS), Ok(2), "those that heard nothing in all that time");
    }

    #[test]
    fn a_helper_that_ends_is_not_held_for_it() {
        let (_d, store) = at_work();
        press_at(&store, 100.0).unwrap();
        forget(&store, "s1", "h1");
        store.append("s1", "h1", "agent_stop", json!({}), Some(103.0)).unwrap();
        assert_eq!(owe(&store), ["h2", "main"]);
        // started again it owes nothing
        store.append("s1", "h1", "agent_start", json!({}), Some(200.0)).unwrap();
        assert_eq!((owe(&store), take(&store, "s1", "h1", 201.0)), (vec!["h2".to_string(), "main".to_string()], None));
    }

    #[test]
    fn a_page_asks_its_agent_alone() {
        let (_d, store) = at_work();
        let on = |id, now| press(&store, &session(&store), Some(id), now);
        assert_eq!(on("h2", 100.0), Ok(1));
        assert_eq!(rounds(&store), [json!({"asked": ["h2"], "open": [], "fresh": 0})]);
        assert_eq!(on("h3", 100.0), Err("Helper h3 has finished: it can't be asked".into()));
        assert_eq!(on("h2", 101.0), Ok(0));
        // the pane's own press takes the open one in
        assert_eq!(press_at(&store, 102.0), Ok(2));
        assert_eq!(rounds(&store)[1], json!({"asked": ["main", "h1"], "open": ["h2"], "fresh": 0}));
    }

    #[test]
    fn a_session_that_has_ended_is_not_asked() {
        let (_d, store) = at_work();
        let me = std::process::id();
        std::fs::write(store.root.join("pid-4294967295"), "s1").unwrap();
        assert_eq!(press_at(&store, 100.0), Err("this session has ended: nobody is there to ask".into()));
        // resumed in another process
        std::fs::write(store.root.join(format!("pid-{me}")), "s1").unwrap();
        assert_eq!(press_at(&store, 100.0), Ok(3));
    }

    /// An idle main agent runs no hook until it is woken.
    #[test]
    fn a_press_wakes_the_main_agent() {
        let (_d, store) = at_work();
        let file = crate::hooks::ask_file(&store, "s1").unwrap();
        store.update_meta("s1", Map::from_iter([("ask_watch".to_string(), json!(true))])).unwrap();
        press(&store, &session(&store), Some("h1"), 100.0).unwrap();
        assert!(!file.exists(), "a helper's request is no business of the main agent's");
        press_at(&store, 101.0).unwrap();
        assert!(file.exists());
    }
}
