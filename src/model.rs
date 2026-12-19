//! A session's status, folded from its events. `apply` is incremental, so the view
//! only folds what was appended.

use crate::format::{self, Field, Mark, Patch, PlanItem};
use crate::store::Event;
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

pub const MAIN: &str = "main";
const KEEP_COMMANDS: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub ts: f64,
    pub summary: String,
    pub ok: bool,
    pub tool: String,
    /// The tool call's id; empty in old logs.
    pub id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    pub content: String,
    pub active: String,
    pub status: String,
}

#[derive(Clone, Debug, Default)]
pub struct Agent {
    pub id: String,
    pub agent_type: Option<String>,
    pub label: Option<String>,
    /// The agent that started this helper, when the log says.
    pub parent: Option<String>,
    pub fields: BTreeMap<String, Field>,
    /// When each field was last set.
    pub set_at: BTreeMap<String, f64>,
    pub first_ts: Option<f64>,
    pub last_post: Option<f64>,
    pub last_activity: Option<f64>,
    pub started: Option<f64>,
    pub stopped: Option<f64>,
    pub commands: VecDeque<Command>,
    pub tool_count: u64,
    pub failures: u64,
    /// Tool calls per minute (minute index since the epoch).
    pub per_minute: BTreeMap<i64, u32>,
    pub todos: Vec<Todo>,
    /// Commands started and not yet finished: (id, started, summary).
    pub running_cmds: Vec<(String, f64, String)>,
    /// (ts, done) samples of the progress field, for the rate sparkline.
    pub progress_samples: Vec<(f64, f64)>,
    /// The agent's last `note:`.
    pub last_note: Option<String>,
    /// When an item of the plan was last ticked or started: what was said to come next
    /// before that may have come.
    pub plan_moved: Option<f64>,
    /// A helper's own report as it finished: its handback's or last message's first line.
    pub result: Option<String>,
}

impl Agent {
    pub fn text(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Field::text).filter(|s| !s.is_empty())
    }
    pub fn list(&self, key: &str) -> &[String] {
        self.fields.get(key).map(Field::list).unwrap_or(&[])
    }
    /// The plan the agent posted, else the one it keeps with Claude Code's todo tool.
    pub fn plan(&self) -> (Vec<PlanItem>, bool) {
        let posted: Vec<PlanItem> = self.list("plan").iter().map(|l| format::plan_item(l)).collect();
        if !posted.is_empty() || self.todos.is_empty() {
            return (posted, false);
        }
        let items = self
            .todos
            .iter()
            .map(|t| match t.status.as_str() {
                "completed" => PlanItem { mark: Mark::Done, text: t.content.clone() },
                "in_progress" => PlanItem { mark: Mark::Doing, text: if t.active.is_empty() { t.content.clone() } else { t.active.clone() } },
                _ => PlanItem { mark: Mark::Todo, text: t.content.clone() },
            })
            .collect();
        (items, true)
    }
    /// `next` or `why`, posted before the plan last moved on.
    pub fn outrun(&self, key: &str) -> bool {
        match (self.plan_moved, self.set_at.get(key)) {
            (Some(moved), Some(set)) => moved > *set,
            _ => false,
        }
    }
    /// Steps that failed since the last one that worked.
    pub fn failing(&self) -> u64 {
        self.commands.iter().rev().take_while(|c| !c.ok).count() as u64
    }
    /// The newest Bash command still running, at work for 2 s to an hour.
    pub fn running_now(&self, now: f64) -> Option<&(String, f64, String)> {
        self.running_cmds.iter().filter(|(_, ts, _)| now - ts >= 2.0 && now - ts < 3600.0).max_by(|x, y| x.1.total_cmp(&y.1))
    }
    pub fn state(&self) -> State {
        if self.text("ask").is_some() {
            return State::Waiting;
        }
        match self.text("state").map(|s| s.to_ascii_lowercase()) {
            Some(s) if s.starts_with("wait") => State::Waiting,
            Some(s) if s.starts_with("block") => State::Blocked,
            Some(s) if s.starts_with("done") || s.starts_with("finish") || s.starts_with("complete") => State::Done,
            Some(s) if s.starts_with("fail") || s.starts_with("error") => State::Failed,
            _ if self.stopped.is_some() => State::Done,
            _ => State::Working,
        }
    }
    pub fn running(&self) -> bool {
        self.stopped.is_none() && (self.started.is_some() || self.last_post.is_some())
    }
    pub fn display_name(&self) -> String {
        self.label.clone().or_else(|| self.agent_type.clone()).unwrap_or_else(|| self.id.clone())
    }
    /// The name cut to 24 columns, for prefixes.
    pub fn short_name(&self) -> String {
        let n = self.display_name();
        if n.chars().count() <= 24 { n } else { n.chars().take(23).collect::<String>() + "…" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Working,
    Waiting,
    Blocked,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HistKind {
    Note,
    /// A decision (`calls:` item) as it was added.
    Call,
    State,
    Ask,
    PlanDone,
    Phase,
    Agent,
    Failure,
    Divider,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistItem {
    pub ts: f64,
    pub agent: String,
    pub kind: HistKind,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Session {
    pub id: String,
    pub agents: BTreeMap<String, Agent>,
    /// Helper ids in the order they first appeared.
    pub order: Vec<String>,
    pub history: Vec<HistItem>,
    pub last_prompt: Option<f64>,
    /// The last turn that began without the user: a helper's finished notice, the pane's request.
    pub last_wake: Option<f64>,
    /// The main agent's last turn end; the agent is idle when it's after the last prompt.
    pub last_turn_end: Option<f64>,
    pub first_ts: Option<f64>,
    pub last_ts: Option<f64>,
    /// What the session made for its owner, oldest first, one per target.
    pub artifacts: Vec<crate::artifacts::Artifact>,
    /// Titles of posted artifact sets (`artifact NAME: … "title"`).
    pub artifact_titles: BTreeMap<String, String>,
}

/// Whether an item was ticked or started between two readings of a plan.
fn moved_on(old: &[PlanItem], new: &[PlanItem]) -> bool {
    let label = |i: &PlanItem| format::plan_item_label(&i.text).0.trim().to_lowercase();
    new.iter()
        .filter(|i| matches!(i.mark, Mark::Done | Mark::Doing))
        .any(|i| old.iter().any(|o| o.mark != i.mark && label(o) == label(i)))
}

/// A parallel call's start can trail its siblings' by this much.
const PARALLEL_SECS: f64 = 10.0;

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

impl Session {
    pub fn new(id: &str) -> Self {
        let mut s = Session { id: id.to_string(), ..Default::default() };
        s.agents.insert(MAIN.into(), Agent { id: MAIN.into(), ..Default::default() });
        s
    }

    pub fn main(&self) -> &Agent {
        &self.agents[MAIN]
    }

    pub fn helpers(&self) -> impl Iterator<Item = &Agent> {
        self.order.iter().filter_map(|id| self.agents.get(id))
    }

    fn agent_mut(&mut self, id: &str) -> &mut Agent {
        if !self.agents.contains_key(id) {
            self.order.push(id.to_string());
            self.agents.insert(id.to_string(), Agent { id: id.to_string(), ..Default::default() });
        }
        self.agents.get_mut(id).unwrap()
    }

    fn hist(&mut self, ts: f64, agent: &str, kind: HistKind, text: String) {
        if !text.trim().is_empty() {
            self.history.push(HistItem { ts, agent: agent.to_string(), kind, text });
        }
    }

    fn failed(&mut self, ts: f64, agent: &str, summary: &str, d: &Value) {
        let err = d.get("error").map(text_of).unwrap_or_default();
        let first = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        let text = if first.is_empty() { format!("failed: {summary}") } else { format!("failed: {summary} ({first})") };
        self.hist(ts, agent, HistKind::Failure, text);
    }

    pub fn apply(&mut self, e: &Event) {
        self.first_ts = Some(self.first_ts.map_or(e.ts, |t| t.min(e.ts)));
        self.last_ts = Some(self.last_ts.map_or(e.ts, |t| t.max(e.ts)));
        let ts = e.ts;
        let agent_id = e.agent.as_str();
        match e.kind.as_str() {
            "prompt" => {
                // not the user's words: it starts a turn, and answers and reads nothing
                if e.data.get("auto").and_then(Value::as_bool).unwrap_or(false) {
                    self.last_wake = Some(ts);
                } else {
                    self.last_prompt = Some(ts);
                }
                // a command still "running" from the last turn was interrupted or denied
                if let Some(m) = self.agents.get_mut(MAIN) {
                    m.running_cmds.clear();
                }
            }
            "status" => {
                // decode in place: no copy of the post
                let patch: Patch = serde::Deserialize::deserialize(&e.data).unwrap_or_default();
                self.apply_patch(agent_id, ts, patch);
            }
            "command_start" => {
                let id = e.data.get("id").map(text_of).unwrap_or_default();
                let summary = e.data.get("summary").map(text_of).unwrap_or_default();
                let a = self.agent_mut(agent_id);
                a.first_ts.get_or_insert(ts);
                a.last_activity = Some(ts);
                // a call sent again under its id is one call
                if !id.is_empty() {
                    a.running_cmds.retain(|(i, _, _)| *i != id);
                }
                a.running_cmds.push((id, ts, summary));
                if a.running_cmds.len() > 8 {
                    a.running_cmds.remove(0);
                }
            }
            "command" => {
                let d = &e.data;
                let id = d.get("id").map(text_of).unwrap_or_default();
                {
                    let summary = d.get("summary").map(text_of).unwrap_or_default();
                    let a = self.agent_mut(agent_id);
                    let pos = if id.is_empty() {
                        a.running_cmds.iter().position(|(_, _, s)| *s == summary)
                    } else {
                        a.running_cmds.iter().position(|(i, _, _)| *i == id)
                    };
                    if let Some(p) = pos {
                        let (_, began, _) = a.running_cmds.remove(p);
                        // a denied call never ends: an older start that can't be this one's
                        // parallel sibling, or the same command before its retry, is over
                        a.running_cmds.retain(|(_, t, s)| *t >= began || (began - t <= PARALLEL_SECS && *s != summary));
                    }
                }
                let ok = d.get("ok").and_then(Value::as_bool).unwrap_or(true);
                let summary = text_of(d.get("summary").unwrap_or(&Value::Null));
                let tool = text_of(d.get("tool").unwrap_or(&Value::Null));
                let a = self.agent_mut(agent_id);
                // Claude Code reports a failed call twice, as failed and as finished: one
                // step, and the failure wins
                if !id.is_empty()
                    && let Some(c) = a.commands.iter_mut().rev().find(|c| c.id == id)
                {
                    if ok || !c.ok {
                        return;
                    }
                    c.ok = false;
                    a.failures += 1;
                    self.failed(ts, agent_id, &summary, d);
                    return;
                }
                a.first_ts.get_or_insert(ts);
                a.last_activity = Some(ts);
                a.tool_count += 1;
                *a.per_minute.entry((ts / 60.0).floor() as i64).or_default() += 1;
                if !ok {
                    a.failures += 1;
                }
                a.commands.push_back(Command { ts, summary: summary.clone(), ok, tool, id });
                while a.commands.len() > KEEP_COMMANDS {
                    a.commands.pop_front();
                }
                if !ok {
                    self.failed(ts, agent_id, &summary, d);
                }
            }
            "todo" => {
                let todos: Vec<Todo> = e
                    .data
                    .get("todos")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .map(|t| Todo {
                                content: text_of(t.get("content").unwrap_or(&Value::Null)),
                                active: text_of(t.get("activeForm").unwrap_or(&Value::Null)),
                                status: text_of(t.get("status").unwrap_or(&Value::Null)),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let a = self.agent_mut(agent_id);
                let before: Vec<String> = a.todos.iter().filter(|t| t.status == "completed").map(|t| t.content.clone()).collect();
                let was = a.plan().0;
                a.todos = todos;
                if moved_on(&was, &a.plan().0) {
                    a.plan_moved = Some(ts);
                }
                a.last_activity = Some(ts);
                let newly: Vec<String> =
                    a.todos.iter().filter(|t| t.status == "completed" && !before.contains(&t.content)).map(|t| t.content.clone()).collect();
                for t in newly {
                    self.hist(ts, agent_id, HistKind::PlanDone, format!("✓ {t}"));
                }
            }
            "agent_start" => {
                let typ = e.data.get("agent_type").map(text_of).filter(|s| !s.is_empty());
                let label = e.data.get("label").map(text_of).filter(|s| !s.is_empty());
                let a = self.agent_mut(agent_id);
                a.started = Some(ts);
                a.stopped = None;
                a.agent_type = typ.or(a.agent_type.take());
                if label.is_some() {
                    a.label = label;
                }
                a.first_ts.get_or_insert(ts);
                let name = a.display_name();
                self.hist(ts, agent_id, HistKind::Agent, format!("{name} started"));
            }
            "agent_result" => {
                if let Some(r) = e.data.get("text").map(text_of).filter(|s| !s.trim().is_empty()) {
                    self.agent_mut(agent_id).result = Some(r);
                }
            }
            "agent_stop" => {
                let label = e.data.get("label").map(text_of).filter(|s| !s.is_empty());
                let result = e.data.get("result").map(text_of).filter(|s| !s.trim().is_empty());
                // Claude Code's own hidden agents stop without ever having started
                if label.is_none() && !self.agents.contains_key(agent_id) {
                    return;
                }
                let a = self.agent_mut(agent_id);
                a.stopped = Some(ts);
                if a.result.is_none() {
                    a.result = result;
                }
                a.running_cmds.clear();
                if label.is_some() {
                    a.label = label;
                }
                let name = a.display_name();
                self.hist(ts, agent_id, HistKind::Agent, format!("{name} finished"));
            }
            "artifact" => {
                if let Some(a) = crate::artifacts::from_event(ts, agent_id, &e.data) {
                    // made again: it keeps its place and label in the set it was posted in
                    if let Some(old) = self.artifacts.iter_mut().find(|o| o.group.is_some() && !a.target.is_empty() && o.target == a.target) {
                        old.ts = ts;
                        return;
                    }
                    crate::artifacts::add(&mut self.artifacts, a);
                }
            }
            "agent_label" => {
                if let Some(l) = e.data.get("label").map(text_of).filter(|s| !s.is_empty()) {
                    self.agent_mut(agent_id).label = Some(l);
                }
                if let Some(p) = e.data.get("parent").map(text_of).filter(|p| !p.is_empty() && p != agent_id) {
                    self.agent_mut(agent_id).parent = Some(p);
                }
            }
            "turn_end" if agent_id == MAIN => {
                self.last_turn_end = Some(ts);
                let a = self.agent_mut(MAIN);
                a.last_activity = Some(ts);
                a.running_cmds.clear();
            }
            _ => {}
        }
    }

    fn apply_patch(&mut self, agent_id: &str, ts: f64, mut patch: Patch) {
        for k in &patch.clear {
            if let Some(name) = k.strip_prefix("artifact.") {
                self.artifacts.retain(|a| a.group.as_deref() != Some(name));
                self.artifact_titles.remove(name);
            }
        }
        // a set posted again replaces what that agent posted in it before
        let mut replaced: Vec<String> = Vec::new();
        for p in std::mem::take(&mut patch.artifacts) {
            if let Some(g) = &p.group
                && !replaced.contains(g)
            {
                self.artifacts.retain(|a| !(a.group.as_ref() == Some(g) && a.agent == agent_id));
                replaced.push(g.clone());
            }
            let (items, title) = crate::artifacts::from_post(ts, agent_id, &p);
            if let (Some(g), Some(t)) = (&p.group, title) {
                self.artifact_titles.insert(g.clone(), t);
            }
            for a in items {
                crate::artifacts::add(&mut self.artifacts, a);
            }
        }
        let a = self.agent_mut(agent_id);
        let old_state = a.state();
        let old_phase = a.text("phase").map(format::phase).and_then(|(s, i)| i.and_then(|i| s.get(i).cloned()));
        let old_ask = a.text("ask").map(str::to_string);
        let old_plan = a.plan().0;
        let old_done: Vec<String> = old_plan.iter().filter(|i| i.mark == Mark::Done).map(|i| i.text.clone()).collect();
        let old_calls: Vec<String> = a.list("calls").to_vec();
        a.first_ts.get_or_insert(ts);
        a.last_post = Some(ts);
        a.last_activity = Some(ts);
        for k in &patch.clear {
            a.fields.remove(k);
        }
        for (k, v) in patch.set {
            // a chart panel's value appends points; a `- item` list replaces the series
            let chart = k.strip_prefix("x.").and_then(|id| a.fields.get(&format!("panel.{id}"))).and_then(Field::text).map(crate::panel::parse_spec).filter(|s| s.kind == crate::panel::Kind::Chart);
            let v = match (chart, v) {
                (Some(spec), Field::Text(t)) => {
                    let pts = crate::panel::points(&t);
                    if pts.is_empty() {
                        continue;
                    }
                    // take the series out rather than copy it: this runs on every point
                    let mut items = match a.fields.get_mut(&k) {
                        Some(Field::List(l)) => std::mem::take(l),
                        _ => a.list(&k).to_vec(),
                    };
                    if pts.iter().all(|(n, _)| n.is_empty()) {
                        items.extend(pts.iter().map(|(_, x)| x.to_string()));
                    } else {
                        items.push(pts.iter().map(|(n, x)| if n.is_empty() { x.to_string() } else { format!("{n}={x}") }).collect::<Vec<_>>().join(" "));
                    }
                    let max = spec.num("max").unwrap_or(300).clamp(2, 5000);
                    if items.len() > max {
                        items.drain(..items.len() - max);
                    }
                    Field::List(items)
                }
                (Some(spec), Field::List(mut items)) => {
                    let max = spec.num("max").unwrap_or(300).clamp(2, 5000);
                    if items.len() > max {
                        items.drain(..items.len() - max);
                    }
                    Field::List(items)
                }
                (_, v) => v,
            };
            // a panel declared again unchanged (a template used again) keeps its place
            if k.starts_with("panel.") && a.fields.get(&k) == Some(&v) {
                continue;
            }
            // panels declared in one post keep the order they were written in
            let at = match k.strip_prefix("panel.").and_then(|id| patch.panels.iter().position(|p| p == id)) {
                Some(i) => ts + i as f64 * 1e-6,
                None => ts,
            };
            a.set_at.insert(k.clone(), at);
            a.fields.insert(k, v);
        }
        // add: appends items; done:/start: tick them by prefix (case-insensitive)
        if !patch.done.is_empty() || !patch.start.is_empty() || !patch.add.is_empty() {
            // an item added to a todo list makes it the posted plan
            let mut items: Vec<PlanItem> = if patch.add.is_empty() { a.list("plan").iter().map(|l| format::plan_item(l)).collect() } else { a.plan().0 };
            items.extend(patch.add.iter().map(|l| format::plan_item(l)));
            for (prefixes, mark) in [(&patch.start, Mark::Doing), (&patch.done, Mark::Done)] {
                for p in prefixes {
                    let p = p.trim().to_lowercase();
                    if p.is_empty() {
                        continue;
                    }
                    if let Some(item) = items.iter_mut().find(|i| i.text.to_lowercase().starts_with(&p) && i.mark != mark) {
                        item.mark = mark;
                    } else if let Some(item) = items.iter_mut().find(|i| i.text.to_lowercase().contains(&p) && i.mark != mark) {
                        item.mark = mark;
                    }
                }
            }
            a.fields.insert("plan".into(), Field::List(items.iter().map(format::plan_line).collect()));
            a.set_at.insert("plan".into(), ts);
        }
        if let Some(p) = a.text("progress").map(format::progress)
            && let Some(done) = p.done
            && a.progress_samples.last().is_none_or(|(_, d)| *d != done)
        {
            a.progress_samples.push((ts, done));
            if a.progress_samples.len() > 200 {
                a.progress_samples.remove(0);
            }
        }
        if moved_on(&old_plan, &a.plan().0) {
            a.plan_moved = Some(ts);
        }
        let new_state = a.state();
        let new_phase = a.text("phase").map(format::phase).and_then(|(s, i)| i.and_then(|i| s.get(i).cloned()));
        let new_ask = a.text("ask").map(str::to_string);
        let new_done: Vec<String> =
            a.plan().0.into_iter().filter(|i| i.mark == Mark::Done && !old_done.contains(&i.text)).map(|i| i.text).collect();
        let new_calls: Vec<String> = a.list("calls").iter().filter(|c| !old_calls.contains(c)).cloned().collect();

        if let Some(n) = patch.note {
            if !n.trim().is_empty() {
                a.last_note = Some(n.clone());
            }
            self.hist(ts, agent_id, HistKind::Note, n);
        }
        for c in new_calls {
            self.hist(ts, agent_id, HistKind::Call, c);
        }
        for d in new_done {
            self.hist(ts, agent_id, HistKind::PlanDone, format!("✓ {}", format::plan_item_label(&d).0));
        }
        if new_phase != old_phase
            && let Some(p) = new_phase
        {
            self.hist(ts, agent_id, HistKind::Phase, format!("phase → {p}"));
        }
        if new_ask != old_ask {
            match new_ask {
                Some(q) => self.hist(ts, agent_id, HistKind::Ask, format!("asked: {}", format::ask(&q).0)),
                None => self.hist(ts, agent_id, HistKind::Ask, "question answered".into()),
            }
        }
        if new_state != old_state && !matches!(new_state, State::Waiting) {
            let word = match new_state {
                State::Working => "working",
                State::Blocked => "blocked",
                State::Done => "done",
                State::Failed => "failed",
                State::Waiting => "waiting",
            };
            self.hist(ts, agent_id, HistKind::State, format!("now {word}"));
        }
    }

    /// Fold a session's log as it's read, without keeping the events (the allocator, not
    /// the parser, is most of the cost of keeping them). A log written out of time order
    /// is read again and sorted. Returns the session and the reader, at the log's end.
    pub fn from_log(id: &str, path: std::path::PathBuf) -> (Self, crate::store::Tail) {
        let mut tail = crate::store::Tail::new(path.clone());
        let mut s = Session::new(id);
        let mut in_order = true;
        tail.for_each_new(|e| {
            in_order &= s.last_ts.is_none_or(|t| e.ts >= t);
            if in_order {
                s.apply(&e);
            }
        });
        if in_order {
            return (s, tail);
        }
        let mut tail = crate::store::Tail::new(path);
        let events = tail.read_new().events;
        (Session::from_events(id, &events), tail)
    }

    pub fn from_events(id: &str, events: &[Event]) -> Self {
        let mut s = Session::new(id);
        let mut sorted: Vec<&Event> = events.iter().collect();
        sorted.sort_by(|a, b| a.ts.total_cmp(&b.ts));
        for e in sorted {
            s.apply(e);
        }
        s
    }

    /// The main agent finished its turn and waits for the user's next prompt.
    pub fn idle(&self) -> bool {
        self.last_turn_end.is_some_and(|t| [self.last_prompt, self.last_wake].into_iter().flatten().all(|p| t >= p))
    }

    /// When the user last engaged: their last prompt, or the view gaining focus.
    pub fn seen(&self, seen_at: Option<f64>) -> Option<f64> {
        match (self.last_prompt, seen_at) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// Tool calls across all agents in `n` buckets of `bucket` seconds ending at `now`.
    pub fn activity(&self, now: f64, n: usize, bucket: f64) -> Vec<u32> {
        let mut out = vec![0u32; n];
        let start = now - bucket * n as f64;
        for a in self.agents.values() {
            for c in &a.commands {
                if c.ts > start && c.ts <= now {
                    let i = (((c.ts - start) / bucket) as usize).min(n - 1);
                    out[i] += 1;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn status(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(format::parse(text)).unwrap())
    }

    #[test]
    fn from_log_matches_from_events_in_or_out_of_order() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("events.jsonl");
        let evs = [
            ev(1.0, MAIN, "prompt", json!({})),
            ev(2.0, "a1", "command_start", json!({"tool": "Bash", "summary": "x"})),
            ev(3.0, "a1", "command", json!({"tool": "Bash", "summary": "x", "ok": true})),
            status(4.0, MAIN, "doing: y"),
        ];
        let write = |order: &[usize]| {
            let text: String = order.iter().map(|&i| serde_json::to_string(&evs[i]).unwrap() + "\n").collect();
            std::fs::write(&path, text).unwrap();
        };
        for order in [[0, 1, 2, 3], [0, 2, 1, 3]] {
            write(&order);
            let (s, mut tail) = Session::from_log("s", path.clone());
            let want = Session::from_events("s", &evs);
            assert_eq!(s.main().fields, want.main().fields);
            assert!(s.agents["a1"].running_cmds.is_empty(), "{order:?}: the command finished");
            assert_eq!(s.agents["a1"].tool_count, 1);
            assert!(tail.read_new().events.is_empty(), "the reader is at the end");
        }
    }

    #[test]
    fn chart_values_append_and_lists_replace() {
        let s = Session::from_events(
            "s",
            &[
                status(1.0, MAIN, "panel loss: chart max=3\nloss: 0.9"),
                status(2.0, MAIN, "loss: 0.8 0.7"),
                status(3.0, MAIN, "loss: 0.6"),
                status(4.0, "h1", "panel loss: chart\nloss: 5"),
            ],
        );
        assert_eq!(s.main().list("x.loss"), ["0.8", "0.7", "0.6"]);
        let s2 = Session::from_events("s", &[status(1.0, MAIN, "panel loss: chart\nloss: 1\nloss: 2"), status(2.0, MAIN, "loss:\n- 7\n- 8")]);
        assert_eq!(s2.main().list("x.loss"), ["7", "8"]);
        let s5 = Session::from_events("s", &[status(1.0, MAIN, "panel loss: chart max=2\nloss:\n- 1\n- 2\n- 3")]);
        assert_eq!(s5.main().list("x.loss"), ["2", "3"]);
        // re-declaring a panel unchanged (a template used again) keeps its place
        let s6 = Session::from_events("s", &[status(1.0, MAIN, "panel a: text"), status(2.0, MAIN, "panel b: text"), status(3.0, MAIN, "panel a: text")]);
        let order: Vec<String> = crate::panel::declared(&s6.main().fields, &s6.main().set_at).into_iter().map(|(id, _)| id).collect();
        assert_eq!(order, ["a", "b"]);
        // a value that isn't a number leaves the series alone
        let s3 = Session::from_events("s", &[status(1.0, MAIN, "panel loss: chart\nloss: 1"), status(2.0, MAIN, "loss: soon")]);
        assert_eq!(s3.main().list("x.loss"), ["1"]);
        // undeclared keys still replace
        let s4 = Session::from_events("s", &[status(1.0, MAIN, "gpu: 3 GB"), status(2.0, MAIN, "gpu: 4 GB")]);
        assert_eq!(s4.main().text("x.gpu"), Some("4 GB"));
    }

    #[test]
    fn patches_merge_and_clear() {
        let s = Session::from_events(
            "s",
            &[status(1.0, MAIN, "goal: G\ndoing: A\nask: ok? | guess: yes"), status(2.0, MAIN, "doing: B\nask: -")],
        );
        let m = s.main();
        assert_eq!(m.text("goal"), Some("G"));
        assert_eq!(m.text("doing"), Some("B"));
        assert_eq!(m.text("ask"), None);
        assert_eq!(m.state(), State::Working);
        assert!(s.history.iter().any(|h| h.kind == HistKind::Ask && h.text == "question answered"));
    }

    #[test]
    fn done_and_start_tick_plan_items() {
        let s = Session::from_events(
            "s",
            &[status(1.0, MAIN, "plan:\n- [>] Map the site\n- [ ] Download lessons\n- [ ] Verify"), status(2.0, MAIN, "done: map\nstart: download")],
        );
        let (plan, from_todos) = s.main().plan();
        assert!(!from_todos);
        assert_eq!(plan.iter().map(|i| i.mark).collect::<Vec<_>>(), [Mark::Done, Mark::Doing, Mark::Todo]);
        assert!(s.history.iter().any(|h| h.text == "✓ Map the site"));
    }

    #[test]
    fn todos_fill_the_plan_until_one_is_posted() {
        let todos = json!({"todos": [
            {"content": "Write parser", "activeForm": "Writing parser", "status": "in_progress"},
            {"content": "Test", "activeForm": "Testing", "status": "pending"}]});
        let mut s = Session::from_events("s", &[ev(1.0, MAIN, "todo", todos)]);
        let (plan, from_todos) = s.main().plan();
        assert!(from_todos);
        assert_eq!(plan[0].text, "Writing parser");
        s.apply(&status(2.0, MAIN, "plan:\n- [ ] Mine"));
        assert!(!s.main().plan().1);
    }

    #[test]
    fn helpers_and_failures_and_activity() {
        let s = Session::from_events(
            "s",
            &[
                ev(60.0, "a1", "agent_start", json!({"agent_type": "general-purpose"})),
                ev(61.0, "a1", "command", json!({"tool": "Bash", "summary": "pytest", "ok": false, "error": "Exit code 1\nboom"})),
                ev(62.0, MAIN, "command", json!({"tool": "Read", "summary": "Read x", "ok": true})),
                ev(130.0, "a1", "agent_stop", json!({"label": "search lane"})),
            ],
        );
        let a1 = &s.agents["a1"];
        assert_eq!(a1.failures, 1);
        assert!(!a1.running());
        assert_eq!(a1.display_name(), "search lane");
        assert!(s.history.iter().any(|h| h.kind == HistKind::Failure && h.text.contains("Exit code 1")));
        assert_eq!(s.activity(130.0, 3, 30.0), vec![2, 0, 0]);
    }

    #[test]
    fn running_commands_start_and_finish() {
        let mut s = Session::from_events("s", &[ev(1.0, MAIN, "command_start", json!({"id": "t1", "summary": "Download 17"}))]);
        assert_eq!(s.main().running_cmds.len(), 1);
        s.apply(&ev(9.0, MAIN, "command", json!({"id": "t1", "summary": "Download 17", "ok": true})));
        assert!(s.main().running_cmds.is_empty());
        // an interrupted command never finishes: the next prompt clears it
        s.apply(&ev(9.5, MAIN, "command_start", json!({"id": "t2", "summary": "make deploy"})));
        s.apply(&ev(9.8, MAIN, "prompt", json!({})));
        assert!(s.main().running_cmds.is_empty());
        s.apply(&ev(10.0, MAIN, "command_start", json!({"summary": "x"})));
        s.apply(&ev(11.0, MAIN, "command", json!({"summary": "x", "ok": true})));
        assert!(s.main().running_cmds.is_empty());
    }

    #[test]
    fn progress_samples_and_state_change_history() {
        let s = Session::from_events(
            "s",
            &[status(1.0, MAIN, "progress: 1/10 files"), status(2.0, MAIN, "progress: 4/10 files"), status(3.0, MAIN, "state: done")],
        );
        assert_eq!(s.main().progress_samples, vec![(1.0, 1.0), (2.0, 4.0)]);
        assert!(s.history.iter().any(|h| h.text == "now done"));
    }

    #[test]
    fn events_sorted_by_time() {
        let s = Session::from_events("s", &[status(5.0, MAIN, "note: late"), status(1.0, MAIN, "note: early")]);
        assert_eq!(s.history[0].text, "early");
    }

    #[test]
    fn a_failure_reported_twice_is_one_failed_step() {
        let cmd = |ts, ok| ev(ts, MAIN, "command", json!({"id": "t1", "tool": "Bash", "summary": "x", "ok": ok, "error": if ok { "" } else { "Exit code 1" }}));
        for order in [[false, true], [true, false], [false, false]] {
            let s = Session::from_events("s", &[cmd(1.0, order[0]), cmd(1.02, order[1])]);
            let m = s.main();
            assert_eq!((m.tool_count, m.failures, m.commands.len(), m.failing()), (1, 1, 1, 1), "{order:?}");
            assert_eq!(s.history.iter().filter(|h| h.kind == HistKind::Failure).count(), 1);
        }
        // a later step that works ends it
        let s = Session::from_events("s", &[cmd(1.0, false), ev(2.0, MAIN, "command", json!({"id": "t2", "summary": "y", "ok": true}))]);
        assert_eq!((s.main().failures, s.main().failing()), (1, 0));
    }

    #[test]
    fn a_denied_command_stops_running_and_siblings_do_not() {
        let start = |ts, id: &str, what: &str| ev(ts, MAIN, "command_start", json!({"id": id, "summary": what}));
        let end = |ts, id: &str, what: &str| ev(ts, MAIN, "command", json!({"id": id, "summary": what, "ok": true}));
        let left = |evs: &[Event]| Session::from_events("s", evs).main().running_cmds.iter().map(|r| r.0.clone()).collect::<Vec<_>>();
        // denied, then sent again
        assert!(left(&[start(1.0, "a", "look"), start(3.0, "b", "look"), end(4.0, "b", "look")]).is_empty());
        // denied, and the agent went on to something else
        assert!(left(&[start(1.0, "a", "look"), start(30.0, "b", "other"), end(31.0, "b", "other")]).is_empty());
        // two at once: one ending leaves the other
        assert_eq!(left(&[start(1.0, "a", "slow"), start(1.1, "b", "quick"), end(5.0, "b", "quick")]), ["a"]);
        // one start stored twice
        assert_eq!(left(&[start(1.0, "a", "x"), start(1.1, "a", "x")]).len(), 1);
    }

    #[test]
    fn a_stop_without_a_helper_is_nothing() {
        let s = Session::from_events("s", &[ev(1.0, "ghost", "agent_stop", json!({"result": "build the card"})), ev(2.0, "real", "agent_stop", json!({"label": "search"}))]);
        assert_eq!(s.order, ["real"]);
        assert!(!s.history.iter().any(|h| h.agent == "ghost"));
    }

    #[test]
    fn an_automatic_prompt_starts_a_turn_and_answers_nothing() {
        let s = Session::from_events("s", &[ev(1.0, MAIN, "prompt", json!({})), ev(2.0, MAIN, "turn_end", json!({})), ev(3.0, MAIN, "prompt", json!({"auto": true}))]);
        assert_eq!((s.last_prompt, s.seen(None), s.idle()), (Some(1.0), Some(1.0), false));
    }

    #[test]
    fn next_and_why_are_outrun_when_the_plan_moves() {
        let mut evs = vec![status(1.0, MAIN, "next: draw\nwhy: w"), status(2.0, MAIN, "plan:\n- [>] read\n- [ ] draw")];
        assert!(!Session::from_events("s", &evs).main().outrun("next"), "a first plan moves nothing");
        evs.push(status(3.0, MAIN, "done: read\nstart: draw"));
        let s = Session::from_events("s", &evs);
        assert!(s.main().outrun("next") && s.main().outrun("why"));
        evs.push(status(4.0, MAIN, "done: draw\nnext: ship"));
        let s = Session::from_events("s", &evs);
        assert!(!s.main().outrun("next") && s.main().outrun("why"), "posted with the tick, it holds");
    }

    #[test]
    fn add_appends_plan_items() {
        let s = Session::from_events("s", &[status(1.0, MAIN, "plan:\n- [x] a"), status(2.0, MAIN, "add: b\nadd: [>] c\nadd: -")]);
        let marks: Vec<(Mark, String)> = s.main().plan().0.into_iter().map(|i| (i.mark, i.text)).collect();
        assert_eq!(marks, [(Mark::Done, "a".into()), (Mark::Todo, "b".into()), (Mark::Doing, "c".into())]);
        // added to a todo list, it keeps the list
        let todo = ev(1.0, MAIN, "todo", json!({"todos": [{"content": "t", "status": "pending", "activeForm": ""}]}));
        assert_eq!(Session::from_events("s", &[todo, status(2.0, MAIN, "add: b")]).main().plan().0.len(), 2);
    }

    #[test]
    fn a_picture_made_again_stays_in_its_set() {
        let again = ev(2.0, MAIN, "artifact", json!({"kind": "picture", "name": "a.png", "target": "/p/a.png", "group": "pictures in p"}));
        let s = Session::from_events("s", &[status(1.0, MAIN, "artifact pick: a=/p/a.png b=/p/b.png \"which?\""), again]);
        let got: Vec<_> = s.artifacts.iter().map(|a| (a.name.as_str(), a.group.as_deref(), a.ts)).collect();
        assert_eq!(got, [("a", Some("pick"), 2.0), ("b", Some("pick"), 1.0)]);
    }
}
