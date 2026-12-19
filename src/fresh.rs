//! Freshness: what the log says beside what the agents posted. Which helper works on
//! which plan item (`backing`), what has outlived its use (`retired`), and what
//! happened since the user last looked (`since`). Pure functions of a folded session.

use crate::format::{self, Mark};
use crate::model::{Agent, Session};
use serde::Serialize;

/// What backs an open plan item: a helper working on it, or one that finished and
/// the agent hasn't ticked the item since.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Backing {
    Running { agent: String, age_s: f64, line: Option<String>, steps_done: usize, steps_total: usize },
    Unconfirmed { agent: String, finished_s: f64, line: Option<String> },
}

const STOP_WORDS: &[&str] = &["and", "the", "for", "with", "from", "into", "then"];

/// A name's words for matching: lowercase, no short or filler words, a plural `s` dropped.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2 && !STOP_WORDS.contains(w))
        .map(|w| if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") { w[..w.len() - 1].to_string() } else { w.to_string() })
        .collect()
}

/// Whether a helper's name and a plan item's text name the same work: every word of the
/// shorter is in the longer, or they start with the same three words.
fn same_work(a: &str, b: &str) -> bool {
    let (wa, wb) = (words(a), words(b));
    if wa.is_empty() || wb.is_empty() {
        return false;
    }
    let (short, long) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
    short.iter().all(|w| long.contains(w)) || (wa.len() >= 3 && wb.len() >= 3 && wa[..3] == wb[..3])
}

/// A helper's own words on what it is doing: its `doing`, else its last note.
fn line_of(a: &Agent) -> Option<String> {
    a.text("doing").map(str::to_string).or_else(|| a.last_note.clone())
}

/// For each item of the main agent's plan, the helper behind it, if one can be told.
/// An item names its helper with `<- label`; otherwise a helper's name is matched to
/// the item's text, and a helper that matches two items backs neither.
pub fn backing(s: &Session, now: f64) -> Vec<Option<Backing>> {
    let (items, _) = s.main().plan();
    let plan_at = s.main().set_at.get("plan").copied().unwrap_or(f64::NEG_INFINITY);
    let helpers: Vec<&Agent> = s.helpers().filter(|a| a.started.is_some() || a.last_post.is_some()).collect();
    let open = |m: Mark| matches!(m, Mark::Doing | Mark::Todo);
    // which helpers each item could mean
    let mut cands: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut bound = vec![false; helpers.len()];
    for (i, it) in items.iter().enumerate() {
        if let (_, Some(label)) = format::plan_item_label(&it.text) {
            // the closest reading of the label that names anyone: exactly, by its start, by its words
            let label = label.to_lowercase();
            let tests: [&dyn Fn(&str) -> bool; 3] = [&|n| n == label, &|n| n.starts_with(&label), &|n| same_work(n, &label)];
            for test in tests {
                let hits: Vec<usize> = helpers.iter().enumerate().filter(|(_, a)| test(&a.display_name().to_lowercase())).map(|(h, _)| h).collect();
                if !hits.is_empty() {
                    for h in hits {
                        cands[i].push(h);
                        bound[h] = true;
                    }
                    break;
                }
            }
        }
    }
    for (h, a) in helpers.iter().enumerate().filter(|(h, _)| !bound[*h]) {
        let name = a.display_name();
        let hits: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| format::plan_item_label(&it.text).1.is_none() && same_work(&name, format::plan_item_label(&it.text).0))
            .map(|(i, _)| i)
            .collect();
        if hits.len() == 1 {
            cands[hits[0]].push(h);
        }
    }
    items
        .iter()
        .zip(cands)
        .map(|(it, c)| {
            if !open(it.mark) || c.is_empty() {
                return None;
            }
            // a running helper first (the longest running), else the one that finished last
            if let Some(a) = c.iter().map(|h| helpers[*h]).filter(|a| a.running()).min_by(|x, y| x.started.unwrap_or(0.0).total_cmp(&y.started.unwrap_or(0.0))) {
                let (p, _) = a.plan();
                return Some(Backing::Running {
                    agent: a.display_name(),
                    age_s: (now - a.started.or(a.first_ts).unwrap_or(now)).max(0.0),
                    line: line_of(a),
                    steps_done: p.iter().filter(|i| i.mark == Mark::Done).count(),
                    steps_total: p.len(),
                });
            }
            let a = c.iter().map(|h| helpers[*h]).max_by(|x, y| x.stopped.unwrap_or(0.0).total_cmp(&y.stopped.unwrap_or(0.0)))?;
            let stopped = a.stopped?;
            // the agent touched the plan since: it has spoken about this item
            (plan_at < stopped).then(|| Backing::Unconfirmed { agent: a.display_name(), finished_s: (now - stopped).max(0.0), line: line_of(a) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MAIN;
    use crate::store::Event;
    use serde_json::{Value, json};

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn st(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(crate::format::parse(text)).unwrap())
    }
    fn start(ts: f64, id: &str, label: &str) -> Event {
        ev(ts, id, "agent_start", json!({"label": label}))
    }
    fn stop(ts: f64, id: &str) -> Event {
        ev(ts, id, "agent_stop", json!({}))
    }

    #[test]
    fn running_helper_backs_its_item() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan:\n- [x] Map\n- [>] Bug hunt: sheet viewer\n- [ ] Ranked list"), start(2.0, "h1", "Bug hunt: sheet viewer changes"), st(3.0, "h1", "doing: reproducing 3 bugs\nplan: [x] a; [ ] b")]);
        let b = backing(&s, 62.0);
        assert_eq!(b.len(), 3);
        assert_eq!(b[0], None);
        assert_eq!(b[1], Some(Backing::Running { agent: "Bug hunt: sheet viewer changes".into(), age_s: 60.0, line: Some("reproducing 3 bugs".into()), steps_done: 1, steps_total: 2 }));
        assert_eq!(b[2], None);
    }

    #[test]
    fn finished_helper_marks_item_unconfirmed() {
        let evs = [st(1.0, MAIN, "plan:\n- [>] Bug hunt: tests + builds"), start(2.0, "h1", "Bug hunt: test infra and builds"), st(50.0, "h1", "doing: 10 bugs found"), stop(100.0, "h1")];
        let s = Session::from_events("s", &evs);
        assert_eq!(backing(&s, 160.0)[0], Some(Backing::Unconfirmed { agent: "Bug hunt: test infra and builds".into(), finished_s: 60.0, line: Some("10 bugs found".into()) }));
        // the agent spoke since: ticked, or kept open on purpose
        let mut s2 = Session::from_events("s", &evs);
        s2.apply(&st(120.0, MAIN, "done: Bug hunt"));
        assert_eq!(backing(&s2, 160.0)[0], None);
        let mut s3 = Session::from_events("s", &evs);
        s3.apply(&st(120.0, MAIN, "plan:\n- [>] Bug hunt: tests + builds (more to do)"));
        assert_eq!(backing(&s3, 160.0)[0], None);
    }

    #[test]
    fn ticked_item_has_no_backing() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan:\n- [x] Search lane work"), start(2.0, "h1", "search lane work")]);
        assert_eq!(backing(&s, 10.0), vec![None]);
    }

    #[test]
    fn explicit_arrow_wins() {
        let s = Session::from_events(
            "s",
            &[st(1.0, MAIN, "plan:\n- [>] Search <- lane 2\n- [ ] Search lane"), start(2.0, "h1", "Search lane"), start(3.0, "h2", "lane 2")],
        );
        let b = backing(&s, 10.0);
        assert!(matches!(&b[0], Some(Backing::Running { agent, .. }) if agent == "lane 2"), "{b:?}");
        assert!(matches!(&b[1], Some(Backing::Running { agent, .. }) if agent == "Search lane"), "{b:?}");
        assert_eq!(format::plan_item_label("Search <- lane 2"), ("Search", Some("lane 2")));
        assert_eq!(format::plan_item_label("a <-b"), ("a <-b", None));
    }

    #[test]
    fn ambiguous_or_missing_match_backs_nothing() {
        let s = Session::from_events(
            "s",
            &[st(1.0, MAIN, "plan:\n- [>] Fix search tests\n- [>] Fix search tests again\n- [ ] Write README"), start(2.0, "h1", "fix search tests")],
        );
        assert_eq!(backing(&s, 10.0), vec![None, None, None]);
    }

    #[test]
    fn a_tick_moves_the_plans_time() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan:\n- [>] a\n- [ ] b"), st(5.0, MAIN, "done: a")]);
        assert_eq!(s.main().set_at.get("plan"), Some(&5.0));
    }
}
