//! What the tmux window around the pane says of the session, for the user who looks at
//! another one: `ask` when it waits for them, `failed` when an agent gave up since they
//! looked. Only the word changes hands here; [`crate::host`] knows how to set it.

use crate::model::{MAIN, Session, State};
use crate::prompts::Answered;

/// What the window was last told, and which questions the bell has rung for.
#[derive(Debug, Default)]
pub struct Window {
    said: Option<&'static str>,
    rung: Option<Vec<(String, f64)>>,
}

/// What waits for the user: whose question or prompt, and since when.
fn waiting(s: &Session, answered: &Answered, now: f64) -> Vec<(String, f64)> {
    let posted = std::iter::once(s.main()).chain(s.helpers().filter(|a| a.running())).filter(|a| a.text("ask").is_some()).map(|a| (a.id.clone(), a.set_at.get("ask").copied().unwrap_or(0.0)));
    let posted = posted.filter(|(_, at)| s.last_prompt.is_none_or(|p| p <= *at));
    posted.chain(crate::prompts::up(s, answered, now).into_iter().map(|(a, w)| (a.id.clone(), w.ts))).collect()
}

fn failed(s: &Session, seen: Option<f64>) -> bool {
    // the later of when it said so and when it stopped
    let at = |a: &crate::model::Agent| a.set_at.get("state").copied().into_iter().chain(a.stopped).fold(0.0, f64::max);
    s.agents.values().filter(|a| a.id == MAIN || a.started.is_some() || a.last_post.is_some()).any(|a| a.state() == State::Failed && seen.is_none_or(|x| at(a) > x))
}

impl Window {
    /// The word to set, when it is another than before (empty: none), and whether to ring:
    /// once for each question that came up while the pane was open.
    pub fn tell(&mut self, s: &Session, answered: &Answered, seen: Option<f64>, now: f64) -> (Option<&'static str>, bool) {
        let up = waiting(s, answered, now);
        let word = match () {
            _ if !up.is_empty() => "ask",
            _ if failed(s, seen) => "failed",
            _ => "",
        };
        let ring = self.rung.as_ref().is_some_and(|r| up.iter().any(|q| !r.contains(q)));
        let rung = self.rung.get_or_insert_default();
        rung.extend(up.into_iter().filter(|q| !rung.contains(q)).collect::<Vec<_>>());
        let news = (self.said != Some(word)).then_some(word);
        self.said = Some(word);
        (news, ring)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompts::Answer;
    use crate::store::Event;
    use serde_json::{Value, json};

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn post(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(crate::format::parse(text)).unwrap())
    }

    #[test]
    fn the_window_is_told_only_what_changes_and_rings_once() {
        let prompt = |ts: f64| ev(ts, "h1", "waiting", json!({"tool": "Bash", "summary": "Push"}));
        let mut all = vec![ev(0.0, "h1", "agent_start", json!({"label": "lane"}))];
        let mut w = Window::default();
        let mut tell = |all: &[Event], answered: &Answered, now: f64| w.tell(&Session::from_events("s", all), answered, Some(1.0), now);
        assert_eq!(tell(&all, &vec![], 1.0), (Some(""), false), "what an earlier pane left is taken away");
        all.push(prompt(10.0));
        assert_eq!(tell(&all, &vec![], 11.0), (None, false));
        assert_eq!(tell(&all, &vec![], 13.0), (Some("ask"), true));
        assert_eq!(tell(&all, &vec![], 14.0), (None, false));
        let yes = vec![Answer { agent: "h1".into(), ts: 10.0, declined: false }];
        assert_eq!(tell(&all, &yes, 15.0), (Some(""), false));
        assert_eq!(tell(&all, &vec![], 16.0), (Some("ask"), false), "the same one never rings again");
        all.push(ev(20.0, "h1", "command", json!({"summary": "Push"})));
        assert_eq!(tell(&all, &vec![], 21.0), (Some(""), false));
        all.push(post(30.0, MAIN, "ask: Merge?"));
        assert_eq!(tell(&all, &vec![], 31.0), (Some("ask"), true));
    }

    #[test]
    fn a_question_from_before_the_pane_does_not_ring() {
        let s = Session::from_events("s", &[post(1.0, MAIN, "ask: Merge?")]);
        assert_eq!(Window::default().tell(&s, &vec![], None, 9.0), (Some("ask"), false));
    }

    #[test]
    fn a_failure_shows_until_it_is_seen() {
        let s = Session::from_events("s", &[ev(0.0, "h1", "agent_start", json!({"label": "lane"})), post(5.0, "h1", "state: failed"), ev(6.0, "h1", "agent_stop", json!({}))]);
        assert_eq!(Window::default().tell(&s, &vec![], Some(3.0), 9.0).0, Some("failed"));
        assert_eq!(Window::default().tell(&s, &vec![], Some(7.0), 9.0).0, Some(""));
    }
}
