//! What the pane shows, derived and serializable: every judgement (state, the now
//! line, what's stale, what's new) made once, here. Renderers only lay it out.
//! `agent-status snapshot SESSION` prints it as JSON for other views (the Go one,
//! a future rex block).

use crate::format::{self, Field, Mark};
use crate::model::{Agent, HistKind, MAIN, Session, State};
use crate::render::{FLASH_SECS, NEW_SECS, ViewState};
use serde::Serialize;

pub const VERSION: u32 = 1;
const QUIET_SECS: f64 = 300.0;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ViewModel {
    pub v: u32,
    pub now: f64,
    pub session: String,
    pub title: String,
    pub header: Header,
    pub ask: Option<Ask>,
    pub goal: Option<String>,
    /// What the agent is doing; `posted` is false when it was inferred (todo, last command).
    pub doing: Option<Doing>,
    /// A command running for 2 s or more (it wins over `latest`).
    pub running: Option<Cmd>,
    /// The newest finished command, when it is newer than the last post.
    pub latest: Option<Cmd>,
    pub why: Option<String>,
    pub next: Option<String>,
    /// Confidence when there is no hypothesis to attach it to.
    pub confidence: Option<String>,
    pub hint: Option<String>,
    pub phase: Option<Phase>,
    pub progress: Option<Progress>,
    pub watch: Option<Watch>,
    pub plan: Option<Plan>,
    pub investigation: Option<Investigation>,
    pub agents: Vec<AgentRow>,
    pub calls: Vec<String>,
    pub facts: Vec<String>,
    pub plots: Vec<Plot>,
    pub activity: Option<Activity>,
    pub history: Vec<Hist>,
    pub previous_history: Vec<Hist>,
    /// How the user wants the pane arranged.
    pub layout: Layout,
    /// Panels for the agent's own keys that `show:` names, in that order.
    pub custom: Vec<Custom>,
}

/// Section names (`format::SECTIONS`) or custom keys. Header, ask and now are always shown.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Layout {
    /// Shown first, under the now card, in this order; the last to shrink.
    pub show: Vec<String>,
    pub hide: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Custom {
    pub key: String,
    pub title: String,
    pub lines: Vec<String>,
    pub age_s: f64,
}

/// The layout: the session's `show:`/`hide:` first, then the user's lasting prefs.
pub fn layout_of(m: &Agent, prefs: Option<&str>) -> Layout {
    let p = prefs.map(format::parse).unwrap_or_default();
    let pick = |f: Option<&Field>| f.and_then(Field::text).map(format::names).unwrap_or_default();
    let mut show = format::names(m.text("show").unwrap_or(""));
    for n in pick(p.set.get("show")) {
        if !show.contains(&n) {
            show.push(n);
        }
    }
    let session_show = format::names(m.text("show").unwrap_or(""));
    let mut hide: Vec<String> = Vec::new();
    for n in format::names(m.text("hide").unwrap_or("")).into_iter().chain(pick(p.set.get("hide")).into_iter().filter(|n| !session_show.contains(n))) {
        if !hide.contains(&n) && !matches!(n.as_str(), "now" | "ask" | "header") {
            hide.push(n);
        }
    }
    show.retain(|n| !hide.contains(n));
    Layout { show, hide }
}

/// The agent's own keys: those `show:` names become panels, the rest stay notes.
pub fn custom_of(m: &Agent, layout: &Layout, now: f64) -> (Vec<Custom>, Vec<String>) {
    let mut custom = Vec::new();
    for n in &layout.show {
        if let Some(f) = m.fields.get(&format!("x.{n}")) {
            let lines = match f {
                Field::Text(t) => vec![t.clone()],
                Field::List(items) => items.clone(),
            };
            let age_s = m.set_at.get(&format!("x.{n}")).map_or(0.0, |t| (now - t).max(0.0));
            custom.push(Custom { key: n.clone(), title: n.replace('_', " "), lines, age_s });
        }
    }
    let mut facts = m.list("facts").to_vec();
    let mut own: Vec<(&String, &Field)> = m.fields.iter().filter(|(k, _)| k.starts_with("x.") && !layout.show.iter().any(|n| **k == format!("x.{n}"))).collect();
    own.sort_by(|a, b| m.set_at.get(a.0).unwrap_or(&0.0).total_cmp(m.set_at.get(b.0).unwrap_or(&0.0)));
    for (k, f) in own {
        let v = match f {
            Field::Text(t) => t.clone(),
            Field::List(items) => items.join("; "),
        };
        facts.push(format!("{}: {v}", k[2..].replace('_', " ")));
    }
    (custom, facts)
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Header {
    /// working | waiting | waiting_on_you | your_turn | blocked | done | failed
    pub state: String,
    /// Tool activity in the last minute: show a spinner.
    pub alive: bool,
    pub elapsed_s: Option<f64>,
    pub last_post_age_s: Option<f64>,
    /// No activity for 5 min while working.
    pub quiet_s: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Ask {
    pub question: String,
    pub guess: Option<String>,
    pub default: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Doing {
    pub text: String,
    pub posted: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Cmd {
    /// Empty for the main agent, else the helper's short name.
    pub who: String,
    pub summary: String,
    pub ok: bool,
    pub age_s: f64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Phase {
    pub steps: Vec<String>,
    pub current: Option<usize>,
    pub all_done: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Progress {
    pub done: f64,
    pub total: Option<f64>,
    pub unit: String,
    /// done/total in 0..=1 when there is a total.
    pub frac: Option<f64>,
    pub eta: Option<String>,
    pub rate: Option<String>,
    /// Seconds since the posted number, when old enough to mention.
    pub stale_s: Option<f64>,
    /// Recent rate of progress, oldest first.
    pub spark: Vec<f64>,
    /// `done` is a live file count.
    pub live: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Watch {
    pub path: String,
    pub lines: Vec<String>,
    pub age_s: Option<f64>,
    pub stalled: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Item {
    /// done | doing | todo | blocked | waiting | failed
    pub mark: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Plan {
    pub items: Vec<Item>,
    pub done: usize,
    pub total: usize,
    pub from_todos: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Investigation {
    pub question: Option<String>,
    pub hypothesis: Option<String>,
    pub confidence: Option<String>,
    /// The work is done: the hypothesis is the finding.
    pub finding: bool,
    /// mark: for | against | neutral
    pub evidence: Vec<Item>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct AgentRow {
    pub name: String,
    pub short: String,
    pub running: bool,
    pub state: String,
    pub detail: String,
    pub age_s: f64,
    pub took_s: Option<f64>,
    pub steps_done: usize,
    pub steps_total: usize,
    pub failures: u64,
    /// 8 cells over the session: true where the helper was alive.
    pub timeline: Vec<bool>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Plot {
    pub path: String,
    pub caption: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Activity {
    pub buckets: Vec<u32>,
    pub bucket_s: f64,
    pub calls: u64,
    pub failures: u64,
    pub recent: Vec<Cmd>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Hist {
    pub age_s: f64,
    pub who: String,
    /// note | state | ask | plan_done | phase | agent | failure
    pub kind: String,
    pub text: String,
    pub unseen: bool,
    pub flash: bool,
}

fn state_word(s: State) -> &'static str {
    match s {
        State::Working => "working",
        State::Waiting => "waiting",
        State::Blocked => "blocked",
        State::Done => "done",
        State::Failed => "failed",
    }
}

fn mark_word(m: Mark) -> &'static str {
    match m {
        Mark::Done => "done",
        Mark::Doing => "doing",
        Mark::Todo => "todo",
        Mark::Blocked => "blocked",
        Mark::Waiting => "waiting",
        Mark::Failed => "failed",
    }
}

fn who(a: &Agent) -> String {
    if a.id == MAIN { String::new() } else { a.short_name() }
}

fn fmt_num(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x:.1}") }
}

fn hist_kind(k: &HistKind) -> &'static str {
    match k {
        HistKind::Note => "note",
        HistKind::State => "state",
        HistKind::Ask => "ask",
        HistKind::PlanDone => "plan_done",
        HistKind::Phase => "phase",
        HistKind::Agent => "agent",
        HistKind::Failure => "failure",
        HistKind::Divider => "divider",
    }
}

pub fn build(s: &Session, v: &ViewState) -> ViewModel {
    let now = v.now;
    let m = s.main();
    let state = m.state();
    let last_activity = s.agents.values().filter_map(|a| a.last_activity).fold(None, |acc: Option<f64>, x| Some(acc.map_or(x, |a| a.max(x))));
    let idle = s.idle() && !s.helpers().any(|a| a.running());
    let header_state = match state {
        State::Waiting if m.text("ask").is_some() => "waiting_on_you",
        State::Working if idle => "your_turn",
        other => state_word(other),
    };
    let header = Header {
        state: header_state.into(),
        alive: state == State::Working && !idle && last_activity.is_some_and(|a| now - a < 60.0),
        elapsed_s: s.first_ts.map(|f| now - f),
        last_post_age_s: m.last_post.map(|p| now - p),
        quiet_s: last_activity.filter(|a| !idle && state == State::Working && now - a > QUIET_SECS).map(|a| now - a),
    };

    let ask = m.text("ask").map(|a| {
        let (question, guess, default) = format::ask(a);
        Ask { question, guess, default }
    });

    let (plan_items, from_todos) = m.plan();
    let doing = m
        .text("doing")
        .map(|t| Doing { text: t.to_string(), posted: true })
        .or_else(|| plan_items.iter().find(|i| i.mark == Mark::Doing).map(|i| Doing { text: i.text.clone(), posted: false }))
        .or_else(|| m.commands.back().map(|c| Doing { text: c.summary.clone(), posted: false }));

    let running = s
        .agents
        .values()
        .filter(|a| a.id == MAIN || a.running())
        .flat_map(|a| a.running_cmds.iter().map(move |r| (a, r)))
        .filter(|(_, (_, ts, _))| now - ts >= 2.0 && now - ts < 3600.0)
        .min_by(|x, y| x.1.1.total_cmp(&y.1.1))
        .map(|(a, (_, ts, summary))| Cmd { who: who(a), summary: summary.clone(), ok: true, age_s: now - ts });
    let latest = if running.is_some() {
        None
    } else {
        s.agents
            .values()
            .filter_map(|a| a.commands.back().map(|c| (a, c)))
            .max_by(|x, y| x.1.ts.total_cmp(&y.1.ts))
            .filter(|(_, c)| m.text("doing").is_some() && m.last_post.is_none_or(|p| c.ts > p + 2.0) && !(s.idle() && state != State::Working))
            .map(|(a, c)| Cmd { who: who(a), summary: c.summary.clone(), ok: c.ok, age_s: now - c.ts })
    };

    let hint = (m.text("goal").is_none() && doing.is_none()).then(|| {
        if s.agents.values().all(|a| a.tool_count == 0) { "waiting for the agent's first status…" } else { "the agent hasn't posted a status yet" }.to_string()
    });

    let phase = m.text("phase").map(format::phase).filter(|(steps, _)| !steps.is_empty()).map(|(steps, current)| Phase { steps, current, all_done: state == State::Done });

    let progress = m.text("progress").map(format::progress).and_then(|p| {
        let live = v.count.is_some();
        let done = v.count.or(p.done)?;
        let samples: Vec<&(f64, f64)> = m.progress_samples.iter().filter(|(ts, _)| now - ts < 600.0).collect();
        let rate = if samples.len() >= 2 {
            let (t0, d0) = samples[0];
            let (t1, d1) = samples[samples.len() - 1];
            (t1 - t0 >= 30.0).then(|| (d1 - d0) / ((t1 - t0) / 60.0))
        } else {
            None
        };
        let total = p.total.filter(|t| *t > 0.0);
        let complete = total.is_some_and(|t| done >= t);
        let eta = if complete {
            None
        } else {
            p.eta.clone().or_else(|| {
                let r = rate.filter(|r| *r > 0.0)?;
                Some(format!("~{}", crate::render::ago((total? - done).max(0.0) / r * 60.0)))
            })
        };
        let rate_text = if complete { None } else { p.rate.clone().or_else(|| rate.map(|r| format!("{} {}/min", fmt_num((r * 10.0).round() / 10.0), p.unit))) };
        let stale_s = match m.set_at.get("progress") {
            Some(at) if !live && now - at > 45.0 && !complete && total.is_some() => Some(now - at),
            _ => None,
        };
        let spark = if m.progress_samples.len() >= 3 && !complete {
            let mut d: Vec<f64> = m.progress_samples.windows(2).rev().take(16).map(|w| (w[1].1 - w[0].1).max(0.0) / (w[1].0 - w[0].0).max(1.0)).collect();
            d.reverse();
            d
        } else {
            Vec::new()
        };
        Some(Progress {
            done,
            total,
            unit: p.unit.clone(),
            frac: total.map(|t| (done / t).clamp(0.0, 1.0)).filter(|f| f.is_finite()),
            eta,
            rate: rate_text,
            stale_s,
            spark,
            live,
        })
    });

    let watch = v.watch.as_ref().map(|wt| Watch {
        path: wt.path.clone(),
        lines: wt.lines.clone(),
        age_s: wt.age,
        stalled: wt.age.is_some_and(|a| a > 20.0) && !s.idle(),
    });

    let plan = (!plan_items.is_empty()).then(|| Plan {
        done: plan_items.iter().filter(|i| i.mark == Mark::Done).count(),
        total: plan_items.len(),
        items: plan_items.iter().map(|i| Item { mark: mark_word(i.mark).into(), text: i.text.clone() }).collect(),
        from_todos,
    });

    let investigation = {
        let q = m.text("question");
        let h = m.text("hypothesis");
        let ev = m.list("evidence");
        (q.is_some() || h.is_some() || !ev.is_empty()).then(|| Investigation {
            question: q.map(str::to_string),
            hypothesis: h.map(str::to_string),
            confidence: h.and(m.text("confidence")).map(str::to_string),
            finding: state == State::Done,
            evidence: ev
                .iter()
                .map(|e| {
                    let i = format::plan_item(e);
                    let mark = match i.mark {
                        Mark::Done => "for",
                        Mark::Failed | Mark::Blocked => "against",
                        _ => "neutral",
                    };
                    Item { mark: mark.into(), text: i.text }
                })
                .collect(),
        })
    };

    let span_start = s.first_ts.unwrap_or(now);
    let span = (now - span_start).max(1.0);
    let mut agents: Vec<AgentRow> = s
        .helpers()
        .filter(|a| a.started.is_some() || a.last_post.is_some() || a.tool_count > 0)
        .map(|a| {
            let (p, _) = a.plan();
            let detail = a
                .text("doing")
                .map(str::to_string)
                .or_else(|| p.iter().find(|i| i.mark == Mark::Doing).map(|i| i.text.clone()))
                .or_else(|| a.commands.back().map(|c| format!("↳ {}", c.summary)))
                .unwrap_or_else(|| if a.running() { "starting…".into() } else { "done".into() });
            let detail = match a.running_cmds.last() {
                Some((_, ts, summary)) if a.running() && a.last_post.is_none_or(|p| *ts > p) && now - ts >= 2.0 => {
                    format!("⧗ {summary} · {}", crate::render::ago(now - ts))
                }
                _ => detail,
            };
            let start = a.started.or(a.first_ts).unwrap_or(now);
            let end = a.stopped.unwrap_or(now);
            let cells = 8usize;
            let c0 = (((start - span_start) / span) * cells as f64).floor().clamp(0.0, (cells - 1) as f64) as usize;
            let c1 = (((end - span_start) / span) * cells as f64).ceil().clamp((c0 + 1) as f64, cells as f64) as usize;
            AgentRow {
                name: a.display_name(),
                short: a.short_name(),
                running: a.running(),
                state: state_word(a.state()).into(),
                detail,
                age_s: now - start,
                took_s: a.stopped.map(|e| e - start),
                steps_done: p.iter().filter(|i| i.mark == Mark::Done).count(),
                steps_total: p.len(),
                failures: a.failures,
                timeline: (0..cells).map(|i| i >= c0 && i < c1).collect(),
            }
        })
        .collect();
    // running first (oldest first), then finished (most recent first)
    agents.sort_by(|a, b| b.running.cmp(&a.running).then(if a.running { b.age_s.total_cmp(&a.age_s) } else { (a.age_s - a.took_s.unwrap_or(0.0)).total_cmp(&(b.age_s - b.took_s.unwrap_or(0.0))) }));

    let calls = m.list("calls").to_vec();
    let layout = layout_of(m, v.prefs.as_deref());
    let (custom, facts) = custom_of(m, &layout, now);
    let plots = m
        .list("plots")
        .iter()
        .map(|p| {
            let (path, caption) = p.split_once(" — ").or_else(|| p.split_once(" - ")).unwrap_or((p.as_str(), ""));
            Plot { path: path.trim().to_string(), caption: caption.trim().to_string() }
        })
        .collect();

    let calls_n: u64 = s.agents.values().map(|a| a.tool_count).sum();
    let activity = (calls_n > 0).then(|| {
        let bucket = (span / 20.0).clamp(5.0, 300.0);
        let mut recent: Vec<(&Agent, &crate::model::Command)> = s.agents.values().flat_map(|a| a.commands.iter().map(move |c| (a, c))).collect();
        recent.sort_by(|x, y| y.1.ts.total_cmp(&x.1.ts));
        Activity {
            buckets: s.activity(now, 20, bucket),
            bucket_s: bucket,
            calls: calls_n,
            failures: s.agents.values().map(|a| a.failures).sum(),
            recent: recent.into_iter().take(4).map(|(a, c)| Cmd { who: who(a), summary: c.summary.clone(), ok: c.ok, age_s: now - c.ts }).collect(),
        }
    });

    let seen = s.seen(v.seen_at);
    let hist = |sess: &Session, fresh: bool| -> Vec<Hist> {
        let mut items: Vec<_> = sess
            .history
            .iter()
            .filter(|h| h.agent == MAIN || !matches!(h.kind, HistKind::PlanDone | HistKind::State | HistKind::Phase))
            .collect();
        items.sort_by(|a, b| b.ts.total_cmp(&a.ts));
        items
            .into_iter()
            .map(|h| {
                let age = now - h.ts;
                Hist {
                    age_s: age,
                    who: if h.agent == MAIN || h.kind == HistKind::Agent { String::new() } else { sess.agents.get(&h.agent).map(|a| a.short_name()).unwrap_or_default() },
                    kind: hist_kind(&h.kind).into(),
                    text: h.text.clone(),
                    unseen: fresh && seen.is_none_or(|x| h.ts > x) && age < NEW_SECS,
                    flash: fresh && age < FLASH_SECS,
                }
            })
            .collect()
    };

    ViewModel {
        v: VERSION,
        now,
        session: s.id.clone(),
        title: v.title.clone(),
        header,
        ask,
        goal: m.text("goal").map(str::to_string),
        doing,
        running,
        latest,
        why: m.text("why").map(str::to_string),
        next: m.text("next").map(str::to_string),
        confidence: m.text("confidence").filter(|_| m.text("hypothesis").is_none()).map(str::to_string),
        hint,
        phase,
        progress,
        watch,
        plan,
        investigation,
        agents,
        calls,
        facts,
        layout,
        custom,
        plots,
        activity,
        history: hist(s, true),
        previous_history: v.previous.as_ref().map(|p| hist(p, false)).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Event;
    use serde_json::{Value, json};

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn st(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(format::parse(text)).unwrap())
    }

    #[test]
    fn derives_the_situation() {
        let s = Session::from_events(
            "s",
            &[
                ev(0.0, MAIN, "prompt", json!({})),
                st(1.0, MAIN, "goal: G\ndoing: D\nask: Ok? | guess: yes\nprogress: 3/10 files\nplan: [x] a; [>] b"),
                ev(2.0, "h1", "agent_start", json!({"label": "lane"})),
                ev(3.0, MAIN, "command_start", json!({"id": "t", "summary": "long job"})),
            ],
        );
        let vm = build(&s, &ViewState { now: 60.0, ..Default::default() });
        assert_eq!(vm.header.state, "waiting_on_you");
        assert_eq!(vm.ask.as_ref().unwrap().guess.as_deref(), Some("yes"));
        assert_eq!(vm.running.as_ref().unwrap().summary, "long job");
        assert_eq!(vm.progress.as_ref().unwrap().frac, Some(0.3));
        assert!(vm.progress.as_ref().unwrap().stale_s.is_some());
        assert_eq!((vm.plan.as_ref().unwrap().done, vm.plan.as_ref().unwrap().total), (1, 2));
        assert_eq!(vm.agents[0].short, "lane");
        assert!(vm.agents[0].running);
        let json = serde_json::to_string(&vm).unwrap();
        assert!(json.contains("\"state\":\"waiting_on_you\""));
    }

    #[test]
    fn layout_and_custom_panels() {
        let s = Session::from_events(
            "s",
            &[st(1.0, MAIN, "doing: x\ntests: 41/43 passing\nbranch: fix/x\nshow: tests, plan\nhide: activity, history")],
        );
        let prefs = "show: agents\nhide: notes\n".to_string();
        let vm = build(&s, &ViewState { now: 10.0, prefs: Some(prefs), ..Default::default() });
        assert_eq!(vm.layout.show, vec!["tests", "plan", "agents"]);
        assert_eq!(vm.layout.hide, vec!["activity", "history", "notes"]);
        assert_eq!(vm.custom.len(), 1);
        assert_eq!((vm.custom[0].key.as_str(), vm.custom[0].lines.clone()), ("tests", vec!["41/43 passing".to_string()]));
        // an unshown custom key is still a fact
        assert_eq!(vm.facts, vec!["branch: fix/x".to_string()]);
        // the session can bring back what the prefs hide
        let s2 = Session::from_events("s", &[st(1.0, MAIN, "show: notes")]);
        let vm = build(&s2, &ViewState { now: 10.0, prefs: Some("hide: notes, activity".into()), ..Default::default() });
        assert_eq!(vm.layout.hide, vec!["activity"]);
        assert_eq!(vm.layout.show, vec!["notes"]);
    }

    #[test]
    fn your_turn_after_turn_end() {
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), st(1.0, MAIN, "doing: D"), ev(2.0, MAIN, "turn_end", json!({}))]);
        assert_eq!(build(&s, &ViewState { now: 3.0, ..Default::default() }).header.state, "your_turn");
    }
}
