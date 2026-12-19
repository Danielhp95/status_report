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
    let shared = short.iter().filter(|w| long.contains(w)).count();
    shared == short.len()
        || (wa.len() >= 3 && wb.len() >= 3 && wa[..3] == wb[..3])
        // most of the shorter name, three words at least: "Fix the 4 sheet bugs (+ design)"
        // and "Fix the 4 sheet viewer bugs"
        || (shared >= 3 && shared * 3 >= short.len() * 2)
}

/// How much two names share: shared words over all their words.
fn overlap(a: &str, b: &str) -> f64 {
    let (wa, wb) = (words(a), words(b));
    let shared = wa.iter().filter(|w| wb.contains(w)).count();
    let all = wa.len() + wb.len() - shared;
    if all == 0 { 0.0 } else { shared as f64 / all as f64 }
}

/// A helper's own words on what it is doing: its `doing`, else its last note.
fn line_of(a: &Agent) -> Option<String> {
    if a.stopped.is_some() {
        return result_of(a);
    }
    a.text("doing").map(str::to_string).or_else(|| a.last_note.clone())
}

/// For each item of the main agent's plan, the helpers that work on it (indices into the
/// helpers returned). An item names its helper with `<- label`; otherwise a helper's name
/// is matched to the item's text, and a helper that matches two items backs neither.
fn matched<'a>(s: &'a Session, items: &[format::PlanItem]) -> (Vec<&'a Agent>, Vec<Vec<usize>>) {
    let helpers: Vec<&Agent> = s.helpers().filter(|a| a.started.is_some() || a.last_post.is_some()).collect();
    // which helpers each item could mean
    let mut cands: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut bound = vec![false; helpers.len()];
    for (i, it) in items.iter().enumerate() {
        if let (_, Some(label)) = format::plan_item_label(&it.text) {
            // the closest reading of the label that names anyone: exactly, by its start, by its words
            let label = label.to_lowercase();
            // a label is the agent's own pointer, so two shared words will do as a last resort
            let two_words = |n: &str| words(n).iter().filter(|w| words(&label).contains(w)).count() >= 2;
            let tests: [&dyn Fn(&str) -> bool; 4] = [&|n| n == label, &|n| n.starts_with(&label), &|n| same_work(n, &label), &two_words];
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
        let hits: Vec<(usize, f64)> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| format::plan_item_label(&it.text).1.is_none() && same_work(&name, format::plan_item_label(&it.text).0))
            .map(|(i, it)| (i, overlap(&name, format::plan_item_label(&it.text).0)))
            .collect();
        // the one item it shares the most words with; a tie backs neither
        let best = hits.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
        let top: Vec<usize> = hits.iter().filter(|x| x.1 >= best - 1e-9).map(|x| x.0).collect();
        if top.len() == 1 {
            cands[top[0]].push(h);
        }
    }
    (helpers, cands)
}

/// For each item of the main agent's plan not done yet, the ids of the helpers on it.
pub fn under(s: &Session) -> Vec<Vec<String>> {
    let (items, _) = s.main().plan();
    let (helpers, cands) = matched(s, &items);
    items.iter().zip(cands).map(|(it, c)| if it.mark == Mark::Done { Vec::new() } else { c.into_iter().map(|h| helpers[h].id.clone()).collect() }).collect()
}

/// For each item of the main agent's plan, the helper behind it, if one can be told.
pub fn backing(s: &Session, now: f64) -> Vec<Option<Backing>> {
    let (items, _) = s.main().plan();
    let plan_at = s.main().set_at.get("plan").copied().unwrap_or(f64::NEG_INFINITY);
    let (helpers, cands) = matched(s, &items);
    let open = |m: Mark| matches!(m, Mark::Doing | Mark::Todo);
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

/// How a posted thing leaves the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Retire {
    /// Not drawn any more.
    Gone,
    /// A picture: drawn as one line in Artifacts.
    ToArtifacts,
    /// Drawn dim, marked stale.
    Stale,
}

/// One thing the pane retired: whose (`owner`, an agent id), which (`id`: a panel id, or
/// `progress`/`phase`), how, since when, and its name as the user knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Retired {
    pub owner: String,
    pub id: String,
    pub how: Retire,
    pub at: f64,
    pub label: String,
}

/// A helper's panels stay this long after it stopped, unless the user looked since.
pub const HELPER_PANEL_SECS: f64 = 600.0;
/// The main agent's progress bar: stale, then gone, after this much work without a new value.
pub const PROGRESS_STALE_SECS: f64 = 900.0;
pub const PROGRESS_GONE_SECS: f64 = 1800.0;
/// The main agent's picture panel moves to Artifacts after this much work unchanged.
pub const PICTURE_SECS: f64 = 1800.0;
/// A step keeps the session "at work" for this long.
const STEP_SPAN: f64 = 120.0;

/// When the session was at work: the times within `STEP_SPAN` of any agent's step, or
/// while a command ran. The clock lifetimes run on, so an idle night ages nothing.
pub struct Work {
    spans: Vec<(f64, f64)>,
}

impl Work {
    pub fn of(s: &Session, now: f64) -> Work {
        let mut spans: Vec<(f64, f64)> = s
            .agents
            .values()
            .flat_map(|a| a.commands.iter().map(|c| (c.ts, c.ts + STEP_SPAN)).chain(a.running_cmds.iter().map(|(_, t0, _)| (*t0, now))))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (a, b) in spans {
            match merged.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        Work { spans: merged }
    }

    /// Seconds of work in `[from, to]`.
    pub fn secs(&self, from: f64, to: f64) -> f64 {
        self.spans.iter().map(|(a, b)| (b.min(to) - a.max(from)).max(0.0)).sum()
    }

    /// When `secs` of work had passed since `from`, if they have by `now`.
    pub fn after(&self, from: f64, secs: f64, now: f64) -> Option<f64> {
        let mut acc = 0.0;
        for (a, b) in &self.spans {
            let (a, b) = (a.max(from), b.min(now));
            if b <= a {
                continue;
            }
            if acc + (b - a) >= secs {
                return Some(a + (secs - acc));
            }
            acc += b - a;
        }
        None
    }
}

fn panel_label(id: &str, spec: &crate::panel::Spec) -> String {
    format!("panel {}", spec.title.clone().unwrap_or_else(|| id.replace('_', " ")))
}

/// What the pane retires by itself (the design's lifetime table): a finished helper's
/// panels once the user looked or after 10 minutes; the main agent's progress bar after
/// 15 (stale) and 30 (gone) minutes of work without a new value; its phase line once the
/// plan is all done or the goal changed; its pictures after 30 minutes of work unchanged
/// or a new goal (to Artifacts). `pin` keeps a panel. `mtime(path)` is a picture's.
pub fn retired(s: &Session, now: f64, seen_at: Option<f64>, mtime: &dyn Fn(&str) -> f64) -> Vec<Retired> {
    use crate::panel::Kind;
    let mut out = Vec::new();
    let work = Work::of(s, now);
    let seen = s.seen(seen_at);
    for a in s.helpers() {
        let Some(stopped) = a.stopped else { continue };
        let looked = seen.filter(|t| *t > stopped);
        let at = match (looked, now - stopped > HELPER_PANEL_SECS) {
            (Some(t), true) => t.min(stopped + HELPER_PANEL_SECS),
            (Some(t), false) => t,
            (None, true) => stopped + HELPER_PANEL_SECS,
            (None, false) => continue,
        };
        for (id, spec) in crate::panel::declared(&a.fields, &a.set_at).into_iter().filter(|(_, sp)| !sp.pin && !sp.group) {
            let how = if spec.kind == Kind::Image { Retire::ToArtifacts } else { Retire::Gone };
            out.push(Retired { owner: a.id.clone(), id: id.clone(), how, at, label: format!("{}'s {}", a.short_name(), panel_label(&id, &spec)) });
        }
    }
    let m = s.main();
    let goal_at = m.set_at.get("goal").copied();
    if let (Some(text), Some(&at)) = (m.text("progress"), m.set_at.get("progress")) {
        let label = format!("progress \"{}\"", text.split('|').next().unwrap_or(text).trim());
        if let Some(t) = work.after(at, PROGRESS_GONE_SECS, now) {
            out.push(Retired { owner: m.id.clone(), id: "progress".into(), how: Retire::Gone, at: t, label });
        } else if let Some(t) = work.after(at, PROGRESS_STALE_SECS, now) {
            out.push(Retired { owner: m.id.clone(), id: "progress".into(), how: Retire::Stale, at: t, label });
        }
    }
    if let (Some(text), Some(&at)) = (m.text("phase"), m.set_at.get("phase")) {
        let (plan, _) = m.plan();
        let plan_done = (!plan.is_empty() && plan.iter().all(|i| i.mark == Mark::Done)).then(|| m.set_at.get("plan").copied().unwrap_or(at).max(at));
        let new_goal = goal_at.filter(|g| *g > at);
        if let Some(t) = plan_done.into_iter().chain(new_goal).reduce(f64::min) {
            let (steps, cur) = format::phase(text);
            let name = cur.and_then(|c| steps.get(c).cloned()).unwrap_or_else(|| text.to_string());
            out.push(Retired { owner: m.id.clone(), id: "phase".into(), how: Retire::Gone, at: t, label: format!("phase \"{name}\"") });
        }
    }
    for (id, spec) in crate::panel::declared(&m.fields, &m.set_at).into_iter().filter(|(_, sp)| sp.kind == Kind::Image && !sp.pin && !sp.group) {
        let key = format!("x.{id}");
        let value: Option<Vec<String>> = m.fields.get(&key).map(|f| match f {
            crate::format::Field::Text(t) => vec![t.clone()],
            crate::format::Field::List(l) => l.clone(),
        });
        let changed = crate::panel::pictures(&spec, value.as_deref())
            .iter()
            .map(|(_, p)| mtime(p))
            .chain(m.set_at.get(&key).copied())
            .chain(m.set_at.get(&format!("panel.{id}")).copied())
            .fold(f64::NEG_INFINITY, f64::max);
        let by_work = work.after(changed, PICTURE_SECS, now);
        let by_goal = goal_at.filter(|g| *g > changed);
        if let Some(t) = by_work.into_iter().chain(by_goal).reduce(f64::min) {
            out.push(Retired { owner: m.id.clone(), id: id.clone(), how: Retire::ToArtifacts, at: t, label: panel_label(&id, &spec) });
        }
    }
    out
}

/// A helper's result as the user would want it said: its own `doing` when it posted
/// `state: done`, else its report's first line, else its last `doing` or note.
pub fn result_of(a: &Agent) -> Option<String> {
    let said_done = a.text("state").is_some_and(|st| {
        let st = st.to_ascii_lowercase();
        st.starts_with("done") || st.starts_with("finish") || st.starts_with("complete")
    });
    if said_done && let Some(d) = a.text("doing") {
        return Some(d.to_string());
    }
    a.result.clone().or_else(|| a.text("doing").map(str::to_string)).or_else(|| a.last_note.clone())
}

/// The first line of a report that says something: markdown marks and headings that end
/// in a colon skipped, cut to 200 characters.
pub fn first_line(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.replace("**", "").replace("__", "").trim_start_matches(['*', '-', '>', ' ']).trim().to_string())
        .find(|l| l.chars().any(char::is_alphanumeric) && !(l.ends_with(':') && l.chars().count() < 40))?;
    Some(if line.chars().count() > 200 { line.chars().take(199).collect::<String>() + "…" } else { line.to_string() })
}

/// How far the agent's plan is behind what happened: since it was last touched, how long,
/// how many helpers finished, how many steps it took.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanDrift {
    pub touched_s: f64,
    pub finished_since: Vec<String>,
    pub steps_since: usize,
}

/// Helpers finished, or steps, since the plan was touched for it to count as behind.
pub const BEHIND_HELPERS: usize = 2;
pub const BEHIND_STEPS: usize = 40;

/// The agent's plan drift, when it has a posted plan (a todo list keeps itself current)
/// and it is behind: two helpers finished, 40 of its own steps, or one helper finished
/// whose item it hasn't ticked.
pub fn plan_drift(s: &Session, agent: &Agent, now: f64) -> Option<PlanDrift> {
    if agent.list("plan").is_empty() {
        return None;
    }
    let at = *agent.set_at.get("plan")?;
    let finished_since: Vec<String> = if agent.id == crate::model::MAIN {
        s.helpers().filter(|h| h.stopped.is_some_and(|t| t > at)).map(|h| h.display_name()).collect()
    } else {
        Vec::new()
    };
    let steps_since = agent.commands.iter().filter(|c| c.ts > at).count();
    let unconfirmed = agent.id == crate::model::MAIN && backing(s, now).iter().any(|b| matches!(b, Some(Backing::Unconfirmed { .. })));
    let behind = finished_since.len() >= BEHIND_HELPERS || steps_since >= BEHIND_STEPS || (unconfirmed && !finished_since.is_empty());
    behind.then(|| PlanDrift { touched_s: (now - at).max(0.0), finished_since, steps_since })
}

/// One line of "since you looked": a note, a decision, a plan item done, a helper's
/// result, a failure not yet fixed, a merge, something the pane retired.
#[derive(Clone, Debug, PartialEq)]
pub struct SinceItem {
    pub ts: f64,
    /// The helper's id, or `main`.
    pub agent: String,
    /// note | call | plan_done | result | failure | merge | retired
    pub kind: &'static str,
    pub text: String,
}

/// What happened that a person would say out loud, newest first: (after `seen`, before
/// it). Start and stop lines, state changes and repeats within two minutes are left out.
pub fn since(s: &Session, seen: Option<f64>, retired: &[Retired]) -> (Vec<SinceItem>, Vec<SinceItem>) {
    use crate::model::{HistKind, MAIN};
    let mut all: Vec<SinceItem> = Vec::new();
    // a failure is news only until its agent has a step that worked
    let resolved = |agent: &str, ts: f64| s.agents.get(agent).is_some_and(|a| a.commands.iter().any(|c| c.ts > ts && c.ok) || a.stopped.is_some_and(|st| st > ts));
    for h in &s.history {
        let kind = match h.kind {
            HistKind::Note if h.agent == MAIN => "note",
            HistKind::Call if h.agent == MAIN => "call",
            HistKind::PlanDone if h.agent == MAIN => "plan_done",
            HistKind::Failure if !resolved(&h.agent, h.ts) => "failure",
            _ => continue,
        };
        all.push(SinceItem { ts: h.ts, agent: h.agent.clone(), kind, text: h.text.clone() });
    }
    for a in s.helpers() {
        // a helper that finished with nothing to say says nothing here
        if let (Some(stopped), Some(r)) = (a.stopped, result_of(a)) {
            // one that failed has no result to tick (its name is drawn before a failure)
            let (kind, text) = if a.state() == crate::model::State::Failed { ("failure", r) } else { ("result", format!("{}: {r}", a.display_name())) };
            all.push(SinceItem { ts: stopped, agent: a.id.clone(), kind, text });
        }
    }
    for x in s.artifacts.iter().filter(|x| matches!(x.kind, crate::artifacts::ArtKind::Merge | crate::artifacts::ArtKind::Push) || x.what.as_deref() == Some("pushed")) {
        let pushed = if x.what.as_deref() == Some("pushed") { ", pushed" } else { "" };
        let text = match x.kind {
            crate::artifacts::ArtKind::Merge if x.name.starts_with("Merge") => format!("{} ({}{pushed})", x.name, x.target),
            crate::artifacts::ArtKind::Merge => format!("merged: {} ({}{pushed})", x.name, x.target),
            _ => format!("pushed: {} ({})", x.name, x.target),
        };
        all.push(SinceItem { ts: x.ts, agent: x.agent.clone(), kind: "merge", text });
    }
    // a phase line that went because its work was over is no news
    for r in retired.iter().filter(|r| r.how != Retire::Stale && r.id != "phase") {
        let to = if r.how == Retire::ToArtifacts { " → Artifacts" } else { "" };
        all.push(SinceItem { ts: r.at, agent: r.owner.clone(), kind: "retired", text: format!("retired {}{to}", r.label) });
    }
    // a helper's result says its item is done: the tick that follows it says nothing new
    let results: Vec<(f64, String)> = s.helpers().filter(|a| a.stopped.is_some() && result_of(a).is_some()).map(|a| (a.stopped.unwrap_or(0.0), a.display_name())).collect();
    all.retain(|it| it.kind != "plan_done" || !results.iter().any(|(ts, name)| (it.ts - ts).abs() <= 600.0 && same_work(name, it.text.trim_start_matches("✓ "))));
    // newest first; at the same time, the later written first
    let mut idx: Vec<usize> = (0..all.len()).collect();
    idx.sort_by(|a, b| all[*b].ts.total_cmp(&all[*a].ts).then(b.cmp(a)));
    let key = |t: &str| t.trim_start_matches("✓ ").trim().to_lowercase();
    let mut out: Vec<SinceItem> = Vec::new();
    for i in idx {
        let it = &all[i];
        if out.iter().any(|o| key(&o.text) == key(&it.text) && (o.ts - it.ts).abs() <= 120.0) {
            continue;
        }
        // items ticked in one post are one line
        if it.kind == "plan_done"
            && let Some(o) = out.last_mut()
            && o.kind == "plan_done"
            && o.agent == it.agent
            && (o.ts - it.ts).abs() < 1.0
        {
            // written in plan order, read here newest first: put it in front
            o.text = format!("✓ {}, {}", it.text.trim_start_matches("✓ "), o.text.trim_start_matches("✓ "));
            continue;
        }
        out.push(it.clone());
    }
    let cut = out.iter().position(|it| seen.is_some_and(|x| it.ts <= x)).unwrap_or(out.len());
    let older = out.split_off(cut);
    (out, older)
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
    fn items_ticked_in_one_post_are_one_line() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan: [>] a; [ ] b; [ ] c"), st(5.0, MAIN, "plan: [x] a; [x] b; [x] c\nphase: x > [y]")]);
        let (new, _) = since(&s, None, &retired(&s, 6.0, None, &no_mtime));
        let texts: Vec<&str> = new.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["✓ a, b, c"], "{texts:?}");
    }

    #[test]
    fn a_label_binds_on_two_shared_words() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan:\n- [>] Search <- search command + tests"), start(2.0, "h1", "Implement search command")]);
        assert!(matches!(backing(&s, 10.0)[0], Some(Backing::Running { .. })));
    }

    #[test]
    fn most_of_the_words_match() {
        let s = Session::from_events(
            "s",
            &[
                st(1.0, MAIN, "plan:\n- [x] Bug hunts: library (7), tests+builds (10), sheet viewer (4)\n- [>] Fix the 4 sheet bugs (+ design 15, shots)\n- [>] Fix the 10 test bugs"),
                start(2.0, "h1", "Fix the 4 sheet viewer bugs"),
            ],
        );
        let b = backing(&s, 10.0);
        assert!(b[0].is_none() && matches!(b[1], Some(Backing::Running { .. })) && b[2].is_none(), "{b:?}");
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
            &[st(1.0, MAIN, "plan:\n- [>] Fix search tests: unit\n- [>] Fix search tests: e2e\n- [ ] Write README"), start(2.0, "h1", "fix search tests")],
        );
        assert_eq!(backing(&s, 10.0), vec![None, None, None]);
        // the item it names exactly wins over one that only contains its words
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan:\n- [>] Fix search tests\n- [>] Fix search tests again"), start(2.0, "h1", "fix search tests")]);
        assert!(backing(&s, 10.0)[0].is_some() && backing(&s, 10.0)[1].is_none());
    }

    #[test]
    fn a_tick_moves_the_plans_time() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "plan:\n- [>] a\n- [ ] b"), st(5.0, MAIN, "done: a")]);
        assert_eq!(s.main().set_at.get("plan"), Some(&5.0));
    }

    fn steps(from: f64, to: f64, every: f64) -> Vec<Event> {
        let mut v = Vec::new();
        let mut t = from;
        while t <= to {
            v.push(ev(t, MAIN, "command", json!({"summary": "x", "ok": true})));
            t += every;
        }
        v
    }
    fn how(r: &[Retired], owner: &str, id: &str) -> Option<Retire> {
        r.iter().find(|x| x.owner == owner && x.id == id).map(|x| x.how)
    }
    fn no_mtime(_: &str) -> f64 {
        0.0
    }

    #[test]
    fn helper_panel_goes_after_owner_looked_or_10_min() {
        let evs = [start(1.0, "h1", "lane"), st(2.0, "h1", "panel dl: bars\ndl: a 40%\npanel shot: image /w/s.png"), stop(100.0, "h1")];
        let s = Session::from_events("s", &evs);
        assert!(retired(&s, 150.0, None, &no_mtime).is_empty(), "still fresh");
        let r = retired(&s, 150.0, Some(120.0), &no_mtime);
        assert_eq!((how(&r, "h1", "dl"), how(&r, "h1", "shot")), (Some(Retire::Gone), Some(Retire::ToArtifacts)));
        assert_eq!(r[0].at, 120.0);
        let r = retired(&s, 701.0, None, &no_mtime);
        assert_eq!((how(&r, "h1", "dl"), r[0].at), (Some(Retire::Gone), 700.0));
        // seen before it stopped doesn't count
        assert!(retired(&s, 150.0, Some(50.0), &no_mtime).is_empty());
    }

    #[test]
    fn main_progress_stale_at_15_gone_at_30_min_of_work() {
        let mut evs = vec![st(0.0, MAIN, "progress: 2/5 steps")];
        evs.extend(steps(10.0, 2000.0, 60.0));
        let s = Session::from_events("s", &evs);
        assert!(how(&retired(&s, 800.0, None, &no_mtime), MAIN, "progress").is_none());
        assert_eq!(how(&retired(&s, 1000.0, None, &no_mtime), MAIN, "progress"), Some(Retire::Stale));
        let r = retired(&s, 1900.0, None, &no_mtime);
        assert_eq!(how(&r, MAIN, "progress"), Some(Retire::Gone));
        assert!(r[0].label.contains("2/5 steps"), "{r:?}");
        // an idle night retires nothing: no steps, no aging
        let s = Session::from_events("s", &[st(0.0, MAIN, "progress: 2/5 steps"), ev(5.0, MAIN, "command", json!({"summary": "x", "ok": true}))]);
        assert!(retired(&s, 40000.0, None, &no_mtime).is_empty());
    }

    #[test]
    fn main_phase_goes_when_plan_done_or_goal_changes() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "goal: g\nphase: a > [b]\nplan: [x] a; [>] b")]);
        assert!(retired(&s, 5.0, None, &no_mtime).is_empty());
        let mut s1 = s.clone();
        s1.apply(&st(2.0, MAIN, "done: b"));
        assert_eq!(how(&retired(&s1, 5.0, None, &no_mtime), MAIN, "phase"), Some(Retire::Gone));
        let mut s2 = s.clone();
        s2.apply(&st(3.0, MAIN, "goal: another"));
        assert_eq!(how(&retired(&s2, 5.0, None, &no_mtime), MAIN, "phase"), Some(Retire::Gone));
    }

    #[test]
    fn main_picture_moves_to_artifacts_after_30_min_of_work_unchanged() {
        let mut evs = vec![st(0.0, MAIN, "panel look: image /w/a.png \"the look\"")];
        evs.extend(steps(10.0, 4000.0, 60.0));
        let s = Session::from_events("s", &evs);
        assert!(how(&retired(&s, 1700.0, None, &no_mtime), MAIN, "look").is_none());
        assert_eq!(how(&retired(&s, 1900.0, None, &no_mtime), MAIN, "look"), Some(Retire::ToArtifacts));
        // a new file (mtime) or a re-post keeps it up
        assert!(how(&retired(&s, 1900.0, None, &|_| 1000.0), MAIN, "look").is_none());
        let mut s2 = s.clone();
        s2.apply(&st(1000.0, MAIN, "look: /w/b.png"));
        assert!(how(&retired(&s2, 1900.0, None, &no_mtime), MAIN, "look").is_none());
        // a new goal retires it at once
        let mut s3 = Session::from_events("s", &[st(0.0, MAIN, "panel look: image /w/a.png")]);
        s3.apply(&st(5.0, MAIN, "goal: next thing"));
        assert_eq!(how(&retired(&s3, 6.0, None, &no_mtime), MAIN, "look"), Some(Retire::ToArtifacts));
    }

    #[test]
    fn pinned_panel_never_retires() {
        let mut evs = vec![st(0.0, MAIN, "panel look: image /w/a.png pin \"the look\"\nprogress: 1/9 x"), start(1.0, "h1", "lane"), st(2.0, "h1", "panel p: image /w/p.png pin"), stop(3.0, "h1")];
        evs.extend(steps(10.0, 4000.0, 60.0));
        let s = Session::from_events("s", &evs);
        let r = retired(&s, 3900.0, Some(3800.0), &no_mtime);
        assert!(how(&r, MAIN, "look").is_none() && how(&r, "h1", "p").is_none(), "{r:?}");
        assert_eq!(how(&r, MAIN, "progress"), Some(Retire::Gone));
        let spec = crate::panel::parse_spec("image /w/a.png pin \"t\"");
        assert!(spec.pin && spec.args == ["/w/a.png"], "{spec:?}");
    }
}
