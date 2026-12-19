//! What the pane shows, derived and serializable: every judgement (state, the now
//! line, what's stale, what's new) made once, here. Renderers only lay it out.
//! `agent-status snapshot SESSION` prints it as JSON for other views (a future
//! rex block).

use crate::format::{self, Field, Mark};
use crate::model::{Agent, MAIN, Session, State};
use crate::render::ViewState;
use serde::Serialize;

/// The view model's version, `v` in its JSON (`agent-status snapshot`): bumped when a
/// field changes meaning or goes away. 2: panels (typed kinds, pictures) and layout rows.
/// 3: artifacts, since you looked, plan backing and drift, the header's pulse; finished
/// helpers only while new.
pub const VERSION: u32 = 3;
const QUIET_SECS: f64 = 300.0;
/// A watched log retires after this long without output.
const WATCH_QUIET_SECS: f64 = 600.0;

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
    /// The plan has moved on since `next` was posted: drawn dim.
    pub next_old: bool,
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
    /// How the user wants the pane arranged.
    pub layout: Layout,
    /// Panels the agents declared (`panel id: kind …`), and own keys `layout:`/`show:` name.
    pub panels: Vec<Panel>,
    /// What the pane retired by itself (old panels, bars, phase lines), newest first.
    pub retired: Vec<RetiredRow>,
    /// Finished helpers not in `agents` (their results were seen).
    pub agents_earlier: usize,
    /// The name of the one that finished last.
    pub agents_earlier_last: Option<String>,
    /// What the session made for the user, in named sets, newest first.
    pub artifacts: Vec<ArtifactGroupRow>,
    /// What happened since the user last looked, newest first.
    pub since: Vec<SinceRow>,
    /// The same, from before (and the previous conversation's, after a divider row).
    pub older: Vec<SinceRow>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ArtifactGroupRow {
    pub name: String,
    pub title: Option<String>,
    /// The kind of its newest item.
    pub kind: String,
    /// Who made it: empty for the main agent, else the helper's short name.
    pub who: String,
    pub age_s: f64,
    /// Made since the user last looked.
    pub new: bool,
    /// Its maker has a question up, unanswered, and made it since the user's last message.
    pub asked: bool,
    pub temporary: bool,
    pub pinned: bool,
    pub items: Vec<ArtifactRow>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ArtifactRow {
    /// page | sent | picture | doc | commit | merge | push
    pub kind: String,
    pub name: String,
    /// A path, a link, or a commit's short hash.
    pub target: String,
    pub what: Option<String>,
    pub age_s: f64,
    pub new: bool,
    pub temporary: bool,
    /// A PNG's size, to draw it.
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct SinceRow {
    pub age_s: f64,
    /// Empty for the main agent, else the helper's short name.
    pub who: String,
    /// note | call | plan_done | result | failure | merge | retired | divider
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct RetiredRow {
    pub label: String,
    /// gone | to_artifacts | stale
    pub how: String,
    pub age_s: f64,
}

/// Section names (`format::SECTIONS`) or custom keys. Header, ask and now are always shown.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Layout {
    /// Rows from `layout:` then `show:`, each one or more names side by side: shown first,
    /// in this order, the last to shrink. `now` places the now card.
    pub rows: Vec<Vec<String>>,
    /// Every name in `rows`, in order.
    pub show: Vec<String>,
    pub hide: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Panel {
    /// The name `layout:` uses: `look`, or `<helper>/look` for a helper's panel.
    pub id: String,
    /// The helper that declared it; empty for the main agent.
    pub owner: String,
    pub kind: crate::panel::Kind,
    pub title: String,
    pub age_s: f64,
    /// The value, one item per line (text, kv, bars, checklist, table, tail).
    pub lines: Vec<String>,
    /// chart: named series of points, oldest first.
    pub series: Vec<Series>,
    /// image: the pictures, side by side.
    pub images: Vec<Picture>,
    /// Height the agent asked for (`rows=`), in lines.
    pub rows: Option<usize>,
    /// Something the pane can't show as asked.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Series {
    pub name: String,
    pub points: Vec<f64>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Picture {
    pub label: String,
    pub path: String,
    /// Pixel size from the PNG header; 0 when the file is missing or not a PNG.
    pub w: u32,
    pub h: u32,
    pub mtime: f64,
}

/// Width and height of a PNG, from its header.
pub fn png_size(path: &str) -> Option<(u32, u32, f64)> {
    use std::io::Read;
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let mut head = [0u8; 24];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    if head[..8] != *b"\x89PNG\r\n\x1a\n" || head[12..16] != *b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(head[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(head[20..24].try_into().ok()?);
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64());
    (w > 0 && h > 0).then_some((w, h, mtime))
}

/// The layout: the session's `layout:`/`show:`/`hide:` first, then the user's lasting prefs.
/// The session's `layout:` replaces the prefs' one.
pub fn layout_of(m: &Agent, prefs: Option<&str>) -> Layout {
    let p = prefs.map(format::parse).unwrap_or_default();
    let pick = |f: Option<&Field>| f.and_then(Field::text).map(format::names).unwrap_or_default();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let layout_text = m.text("layout").or_else(|| p.set.get("layout").and_then(Field::text)).unwrap_or("");
    let names_in = |rows: &Vec<Vec<String>>| -> Vec<String> { rows.iter().flatten().flat_map(|c| c.split('+').map(str::to_string)).collect() };
    for row in crate::panel::rows(layout_text) {
        // each name once in the whole layout
        let mut have = names_in(&rows);
        let row: Vec<String> = row
            .into_iter()
            .map(|c| {
                c.split('+')
                    .filter(|n| {
                        let fresh = !have.contains(&n.to_string());
                        have.push(n.to_string());
                        fresh
                    })
                    .collect::<Vec<_>>()
                    .join("+")
            })
            .filter(|c| !c.is_empty())
            .collect();
        if !row.is_empty() {
            rows.push(row);
        }
    }
    // history became "since you looked", activity is gone, and a set of pictures to
    // choose between (`options`, `gallery`) lives in Artifacts: an old layout still draws
    let a_set = |n: &str| m.fields.get(&format!("panel.{n}")).and_then(Field::text).is_some_and(|sp| crate::panel::parse_spec(sp).group);
    for r in rows.iter_mut() {
        for c in r.iter_mut() {
            *c = c.split('+').filter(|n| *n != "activity" && !a_set(n)).map(|n| if n == "history" { "since" } else { n }).collect::<Vec<_>>().join("+");
        }
        r.retain(|c| !c.is_empty());
    }
    rows.retain(|r| !r.is_empty());
    let mut show: Vec<String> = names_in(&rows);
    for n in format::names(m.text("show").unwrap_or("")).into_iter().chain(pick(p.set.get("show"))) {
        let n = if n == "history" { "since".to_string() } else { n };
        if n != "activity" && !show.contains(&n) {
            show.push(n.clone());
            rows.push(vec![n]);
        }
    }
    let session_show = format::names(m.text("show").unwrap_or(""));
    let mut hide: Vec<String> = Vec::new();
    for n in format::names(m.text("hide").unwrap_or("")).into_iter().chain(pick(p.set.get("hide")).into_iter().filter(|n| !session_show.contains(n))) {
        if !hide.contains(&n) && !matches!(n.as_str(), "now" | "ask" | "header" | "history" | "activity") {
            hide.push(n);
        }
    }
    show.retain(|n| !hide.contains(n));
    for r in rows.iter_mut() {
        for c in r.iter_mut() {
            *c = c.split('+').filter(|n| !hide.contains(&n.to_string())).collect::<Vec<_>>().join("+");
        }
        r.retain(|c| !c.is_empty());
    }
    rows.retain(|r| !r.is_empty());
    Layout { rows, show, hide }
}

fn value_lines(f: &Field) -> Vec<String> {
    match f {
        Field::Text(t) => vec![t.clone()],
        Field::List(items) => items.clone(),
    }
}

/// A helper's name as `layout:` writes it (`format::names` spelling).
fn slug(name: &str) -> String {
    name.trim().trim_end_matches('…').trim().to_lowercase().replace(char::is_whitespace, "_")
}

/// Reads of picture headers and tailed files, at most once a second per path: the view
/// builds the view model on every frame.
fn cached<T: Clone + 'static>(key: String, read: impl FnOnce() -> T) -> T {
    use std::any::Any;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    type Entries = HashMap<String, (Instant, Box<dyn Any>)>;
    thread_local! {
        static CACHE: std::cell::RefCell<Entries> = std::cell::RefCell::new(HashMap::new());
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((at, v)) = c.get(&key)
            && at.elapsed() < Duration::from_secs(1)
            && let Some(v) = v.downcast_ref::<T>()
        {
            return v.clone();
        }
        if c.len() > 256 {
            c.clear();
        }
        let v = read();
        c.insert(key, (Instant::now(), Box::new(v.clone())));
        v
    })
}

/// One declared panel's view.
fn panel_of(a: &Agent, owner: &str, id: &str, spec: &crate::panel::Spec, now: f64) -> Panel {
    use crate::panel::Kind;
    let key = format!("x.{id}");
    let value = a.fields.get(&key).map(value_lines);
    let age_s = a.set_at.get(&key).or_else(|| a.set_at.get(&format!("panel.{id}"))).map_or(0.0, |t| (now - t).max(0.0));
    let title = spec.title.clone().unwrap_or_else(|| id.replace('_', " "));
    let mut p = Panel {
        id: if owner.is_empty() { id.to_string() } else { format!("{}/{id}", slug(owner)) },
        owner: owner.to_string(),
        kind: spec.kind,
        title: if owner.is_empty() { title } else { format!("{owner} · {title}") },
        age_s,
        rows: spec.num("rows").or(spec.num("height")),
        ..Default::default()
    };
    match spec.kind {
        Kind::Chart => {
            p.series = crate::panel::series(&value.unwrap_or_default()).into_iter().map(|(name, points)| Series { name, points }).collect();
        }
        Kind::Image => {
            for (label, path) in crate::panel::pictures(spec, value.as_deref()) {
                match cached(format!("png {path}"), || png_size(&path)) {
                    Some((w, h, mtime)) => p.images.push(Picture { label, path, w, h, mtime }),
                    None => {
                        let why = if std::path::Path::new(&path).is_file() { "not a PNG" } else { "no file" };
                        p.problem.get_or_insert_with(|| format!("{why}: {path}"));
                        p.images.push(Picture { label, path, ..Default::default() });
                    }
                }
            }
        }
        Kind::Tail => {
            let path = value.as_ref().and_then(|v| v.first().cloned()).or_else(|| spec.args.first().cloned()).unwrap_or_default();
            let path = crate::panel::expand_home(path.trim());
            let n = spec.num("n").or(spec.num("lines")).unwrap_or(8).clamp(1, 200);
            let t = cached(format!("tail {n} {path}"), || crate::render::tail_file(std::path::Path::new(&path), n, now));
            if t.age.is_none() {
                p.problem = Some(format!("no file: {path}"));
            }
            p.lines = t.lines;
            p.age_s = t.age.unwrap_or(age_s);
        }
        _ => {
            p.lines = value.unwrap_or_default();
            if let Some(u) = &spec.unknown_kind {
                p.problem = Some(format!("unknown kind `{u}`"));
            }
        }
    }
    p
}

/// The panels to draw: the main agent's declared ones, its own keys the layout names
/// (as text), then each helper's declared ones. The rest of the own keys are facts.
pub fn panels_of(s: &Session, layout: &Layout, now: f64, retired: &[crate::fresh::Retired]) -> (Vec<Panel>, Vec<String>) {
    let m = s.main();
    let mut panels = Vec::new();
    let gone = |a: &Agent, id: &str| retired.iter().any(|r| r.owner == a.id && r.id == id && r.how != crate::fresh::Retire::Stale);
    let declared = crate::panel::declared(&m.fields, &m.set_at);
    for (id, spec) in &declared {
        if !gone(m, id) && !spec.group {
            panels.push(panel_of(m, "", id, spec, now));
        }
    }
    for n in &layout.show {
        if !declared.iter().any(|(id, _)| id == n) && m.fields.contains_key(&format!("x.{n}")) {
            let spec = crate::panel::parse_spec("text");
            panels.push(panel_of(m, "", n, &spec, now));
        }
    }
    for a in s.helpers() {
        for (id, spec) in crate::panel::declared(&a.fields, &a.set_at) {
            if !gone(a, &id) && !spec.group {
                panels.push(panel_of(a, &a.short_name(), &id, &spec, now));
            }
        }
    }
    let mut facts = m.list("facts").to_vec();
    let mut own: Vec<(&String, &Field)> = m
        .fields
        .iter()
        .filter(|(k, _)| k.strip_prefix("x.").is_some_and(|id| !panels.iter().any(|p| p.owner.is_empty() && p.id == id) && !declared.iter().any(|(d, _)| d == id)))
        .collect();
    own.sort_by(|a, b| m.set_at.get(a.0).unwrap_or(&0.0).total_cmp(m.set_at.get(b.0).unwrap_or(&0.0)));
    for (k, f) in own {
        let v = match f {
            Field::Text(t) => t.clone(),
            Field::List(items) => items.join("; "),
        };
        facts.push(format!("{}: {v}", k[2..].replace('_', " ")));
    }
    (panels, facts)
}

/// A panel as plain text lines, for views that can't draw it (classic, `show`).
pub fn panel_text(p: &Panel) -> Vec<String> {
    use crate::panel::Kind;
    let mut out = match p.kind {
        Kind::Chart => p
            .series
            .iter()
            .map(|s| {
                let last = s.points.last().copied().unwrap_or(0.0);
                let name = if s.name.is_empty() { String::new() } else { format!("{} ", s.name) };
                format!("{name}{} {}", crate::render::sparkline(&s.points.iter().rev().take(24).rev().copied().collect::<Vec<_>>()), fmt_num(last))
            })
            .collect(),
        Kind::Image => p.images.iter().map(|i| format!("▣ {}{}", if i.label.is_empty() { String::new() } else { format!("{}: ", i.label) }, i.path)).collect(),
        _ => p.lines.clone(),
    };
    if let Some(pr) = &p.problem {
        out.push(format!("⚠ {pr}"));
    }
    out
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
    /// Helpers at work now; `state` says whether the main agent is.
    pub active_agents: usize,
    /// Since any agent's last step.
    pub last_step_s: Option<f64>,
    /// The newest failed step whose agent hasn't had a step work since.
    pub failure: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Ask {
    pub question: String,
    pub guess: Option<String>,
    pub default: Option<String>,
    /// The user sent a prompt after it was asked: maybe answered.
    pub answered: bool,
    /// Who asks: empty for the main agent, else the helper's short name.
    pub who: String,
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
    /// No new value through 15 minutes of work: drawn dim, marked stale.
    pub retired_stale: bool,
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
    /// The helper behind an open plan item (plan items only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backing: Option<crate::fresh::Backing>,
    /// The helpers on an open plan item: their `id`s (plan items only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Plan {
    pub items: Vec<Item>,
    pub done: usize,
    pub total: usize,
    pub from_todos: bool,
    /// `touched 24m ago · 2 helpers finished since`, when the plan is behind.
    pub drift: Option<String>,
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
    pub id: String,
    /// The helper that started it, if one did: the nearest one also in `agents`.
    pub parent: Option<String>,
    /// Whom it waits on (`waits_on:`), until they finish.
    pub waits_on: Option<String>,
    /// It has a question up.
    pub asks: bool,
    pub name: String,
    pub short: String,
    pub running: bool,
    pub state: String,
    pub detail: String,
    pub age_s: f64,
    pub took_s: Option<f64>,
    pub steps_done: usize,
    pub steps_total: usize,
    /// Steps failed since its last one that worked.
    pub failures: u64,
    /// 8 cells over the session: true where the helper was alive.
    pub timeline: Vec<bool>,
    /// A finished helper's result (`fresh::result_of`), untruncated.
    pub result: Option<String>,
    /// Finished since the user last looked.
    pub new: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Plot {
    pub path: String,
    pub caption: String,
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

/// Whether every helper `waits_on:` names (separated by commas) has finished; a name
/// nobody has is waited for still.
fn all_finished(s: &Session, names: &str) -> bool {
    names.split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).all(|n| {
        let mut named = s.helpers().filter(|a| a.display_name().to_lowercase().starts_with(&n)).peekable();
        named.peek().is_some() && named.all(|a| a.stopped.is_some())
    })
}

/// Artifacts for the view: the session's sets, and the pictures the pane retired from panels.
fn artifact_rows(s: &Session, retired: &[crate::fresh::Retired], seen: Option<f64>, now: f64) -> Vec<ArtifactGroupRow> {
    use crate::artifacts::{ArtKind, Artifact, Group};
    let mut groups = crate::artifacts::groups(s);
    for r in retired.iter().filter(|r| r.how == crate::fresh::Retire::ToArtifacts) {
        let Some(a) = s.agents.get(&r.owner) else { continue };
        let Some(spec) = a.fields.get(&format!("panel.{}", r.id)).and_then(Field::text).map(crate::panel::parse_spec) else { continue };
        let value = a.fields.get(&format!("x.{}", r.id)).map(value_lines);
        let ts = a.set_at.get(&format!("x.{}", r.id)).or_else(|| a.set_at.get(&format!("panel.{}", r.id))).copied().unwrap_or(r.at);
        let items: Vec<Artifact> = crate::panel::pictures(&spec, value.as_deref())
            .into_iter()
            .map(|(label, path)| Artifact {
                ts,
                agent: a.id.clone(),
                kind: ArtKind::Picture,
                name: if label.is_empty() { std::path::Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or(&path).to_string() } else { label },
                temporary: path.starts_with("/tmp/"),
                target: path,
                what: None,
                group: None,
            })
            .collect();
        if !items.is_empty() {
            groups.push(Group { name: r.id.clone(), title: spec.title.clone(), items, pinned: false });
        }
    }
    groups.sort_by(|a, b| b.ts().total_cmp(&a.ts()));
    // who has a question up that the user hasn't replied to
    let asking = |id: &str| s.agents.get(id).filter(|a| a.id == MAIN || a.running()).is_some_and(|a| a.text("ask").is_some() && s.last_prompt.is_none_or(|p| a.set_at.get("ask").is_some_and(|t| *t >= p)));
    let is_new = |ts: f64| seen.is_none_or(|x| ts > x);
    groups
        .into_iter()
        .map(|g| {
            let newest = g.items.iter().max_by(|a, b| a.ts.total_cmp(&b.ts)).cloned();
            let ts = g.ts();
            ArtifactGroupRow {
                kind: newest.as_ref().map_or("", |a| a.kind.name()).into(),
                who: newest.as_ref().and_then(|a| s.agents.get(&a.agent)).map(who).unwrap_or_default(),
                age_s: (now - ts).max(0.0),
                new: is_new(ts),
                asked: s.last_prompt.is_none_or(|p| ts > p) && newest.as_ref().is_some_and(|a| asking(&a.agent)),
                temporary: g.items.iter().all(|a| a.temporary),
                pinned: g.pinned,
                items: g
                    .items
                    .iter()
                    .map(|a| ArtifactRow {
                        kind: a.kind.name().into(),
                        name: a.name.clone(),
                        target: a.target.clone(),
                        what: a.what.clone(),
                        age_s: (now - a.ts).max(0.0),
                        new: is_new(a.ts),
                        temporary: a.temporary,
                        picture: (a.kind == ArtKind::Picture || a.target.ends_with(".png"))
                            .then(|| cached(format!("png {}", a.target), || png_size(&a.target)))
                            .flatten()
                            .map(|(w, h, mtime)| Picture { label: a.name.clone(), path: a.target.clone(), w, h, mtime }),
                    })
                    .collect(),
                name: g.name,
                title: g.title,
            }
        })
        .collect()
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
        active_agents: s.helpers().filter(|a| a.running()).count(),
        last_step_s: s.agents.values().filter_map(|a| a.commands.back().map(|c| c.ts)).reduce(f64::max).map(|t| (now - t).max(0.0)),
        failure: s
            .agents
            .values()
            .filter(|a| a.id == MAIN || a.running())
            .filter_map(|a| a.commands.back().filter(|c| !c.ok).map(|c| (a, c)))
            .max_by(|x, y| x.1.ts.total_cmp(&y.1.ts))
            .map(|(a, c)| if a.id == MAIN { c.summary.clone() } else { format!("{} › {}", a.short_name(), c.summary) }),
    };

    // the main agent's question first, else a running helper's
    let asker = std::iter::once(m).chain(s.helpers().filter(|a| a.running())).find(|a| a.text("ask").is_some());
    let ask = asker.and_then(|a| {
        let at = a.set_at.get("ask").copied().unwrap_or(0.0);
        let (question, guess, default) = format::ask(a.text("ask")?);
        Some(Ask { question, guess, default, answered: s.last_prompt.is_some_and(|p| p > at), who: who(a) })
    });
    let retired = crate::fresh::retired(s, now, v.seen_at, &|p| cached(format!("png {p}"), || png_size(p)).map_or(0.0, |x| x.2));
    let retire_of = |id: &str| retired.iter().find(|r| r.owner == MAIN && r.id == id).map(|r| r.how);

    let (plan_items, from_todos) = m.plan();
    let doing = m
        .text("doing")
        .map(|t| Doing { text: t.to_string(), posted: true })
        .or_else(|| plan_items.iter().find(|i| i.mark == Mark::Doing).map(|i| Doing { text: format::plan_item_label(&i.text).0.to_string(), posted: false }))
        .or_else(|| m.commands.back().map(|c| Doing { text: c.summary.clone(), posted: false }))
        // the turn is over: what it said it was doing is what it last did
        .map(|d| if header.state == "your_turn" { Doing { text: format!("last: {}", d.text), ..d } } else { d });

    // the main agent's own command: a helper's is in its row under AGENTS
    let running = m.running_now(now).map(|(_, ts, summary)| Cmd { who: String::new(), summary: summary.clone(), ok: true, age_s: now - ts });
    let latest = m
        .commands
        .back()
        .filter(|c| running.is_none() && m.text("doing").is_some() && m.last_post.is_none_or(|p| c.ts > p + 2.0) && !(s.idle() && state != State::Working))
        .map(|c| Cmd { who: String::new(), summary: c.summary.clone(), ok: c.ok, age_s: now - c.ts });

    let hint = (m.text("goal").is_none() && doing.is_none()).then(|| {
        if s.agents.values().all(|a| a.tool_count == 0) { "waiting for the agent's first status…" } else { "the agent hasn't posted a status yet" }.to_string()
    });

    let phase = m.text("phase").filter(|_| retire_of("phase").is_none()).map(format::phase).filter(|(steps, _)| !steps.is_empty()).map(|(steps, current)| Phase { steps, current, all_done: state == State::Done });

    let progress = m.text("progress").map(format::progress).and_then(|p| {
        let live = v.count.is_some();
        let retire = retire_of("progress").filter(|_| !live);
        if retire == Some(crate::fresh::Retire::Gone) {
            return None;
        }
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
            retired_stale: retire == Some(crate::fresh::Retire::Stale),
        })
    });

    // a log quiet for 10 minutes has said what it will say
    let watch = v.watch.as_ref().filter(|wt| wt.age.is_none_or(|a| a < WATCH_QUIET_SECS)).map(|wt| Watch {
        path: wt.path.clone(),
        lines: wt.lines.clone(),
        age_s: wt.age,
        stalled: wt.age.is_some_and(|a| a > 20.0) && !s.idle(),
    });

    let plan = (!plan_items.is_empty()).then(|| Plan {
        done: plan_items.iter().filter(|i| i.mark == Mark::Done).count(),
        total: plan_items.len(),
        items: plan_items
            .iter()
            .zip(crate::fresh::backing(s, now).into_iter().chain(std::iter::repeat(None)))
            .zip(crate::fresh::under(s))
            .map(|((i, b), agents)| Item { mark: mark_word(i.mark).into(), text: format::plan_item_label(&i.text).0.to_string(), backing: b, agents })
            .collect(),
        from_todos,
        drift: crate::fresh::plan_drift(s, m, now).map(|d| {
            let mut parts = vec![format!("touched {} ago", crate::render::ago(d.touched_s))];
            match d.finished_since.len() {
                0 => {}
                1 => parts.push("1 helper finished since".into()),
                n => parts.push(format!("{n} helpers finished since")),
            }
            if d.steps_since >= crate::fresh::BEHIND_STEPS {
                parts.push(format!("{} steps since", d.steps_since));
            }
            parts.join(" · ")
        }),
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
                    Item { mark: mark.into(), text: i.text, backing: None, agents: Vec::new() }
                })
                .collect(),
        })
    };

    let seen = s.seen(v.seen_at);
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
            // a question outranks what it was doing
            let question = a.text("ask").filter(|_| a.running()).map(|q| format::ask(q).0);
            let waits_on = a.text("waits_on").filter(|_| a.running()).filter(|w| !all_finished(s, w)).map(str::to_string);
            let detail = match (&question, &waits_on) {
                (Some(q), _) => q.clone(),
                (None, Some(w)) => format!("waits on {w}"),
                _ => detail,
            };
            let start = a.started.or(a.first_ts).unwrap_or(now);
            let end = a.stopped.unwrap_or(now);
            let cells = 8usize;
            let c0 = (((start - span_start) / span) * cells as f64).floor().clamp(0.0, (cells - 1) as f64) as usize;
            let c1 = (((end - span_start) / span) * cells as f64).ceil().clamp((c0 + 1) as f64, cells as f64) as usize;
            AgentRow {
                id: a.id.clone(),
                parent: a.parent.clone().filter(|p| p != MAIN),
                waits_on,
                asks: question.is_some(),
                name: a.display_name(),
                short: a.short_name(),
                running: a.running(),
                state: state_word(a.state()).into(),
                detail,
                age_s: now - start,
                took_s: a.stopped.map(|e| e - start),
                steps_done: p.iter().filter(|i| i.mark == Mark::Done).count(),
                steps_total: p.len(),
                failures: a.failing(),
                timeline: (0..cells).map(|i| i >= c0 && i < c1).collect(),
                result: a.stopped.and_then(|_| crate::fresh::result_of(a)),
                new: a.stopped.is_some_and(|t| seen.is_none_or(|x| t > x)),
            }
        })
        .collect();
    let earlier = |a: &&AgentRow| !a.running && !a.new;
    let agents_earlier = agents.iter().filter(earlier).count();
    let finished_s = |a: &AgentRow| a.age_s - a.took_s.unwrap_or(0.0);
    let agents_earlier_last = agents.iter().filter(earlier).min_by(|a, b| finished_s(a).total_cmp(&finished_s(b))).map(|a| a.name.clone());
    // a helper whose starter is no longer listed hangs under the nearest one that is
    let parents: std::collections::HashMap<String, Option<String>> = agents.iter().map(|a| (a.id.clone(), a.parent.clone())).collect();
    agents.retain(|a| a.running || a.new);
    let listed: std::collections::HashSet<String> = agents.iter().map(|a| a.id.clone()).collect();
    for a in agents.iter_mut() {
        let mut at = a.parent.take();
        // as many steps as there are helpers: a loop in the log ends
        for _ in 0..parents.len() {
            match at {
                Some(ref p) if !listed.contains(p) => at = parents.get(p).cloned().flatten(),
                _ => break,
            }
        }
        a.parent = at.filter(|p| listed.contains(p) && *p != a.id);
    }
    // running first (oldest first), then finished (most recent first)
    agents.sort_by(|a, b| b.running.cmp(&a.running).then(if a.running { b.age_s.total_cmp(&a.age_s) } else { (a.age_s - a.took_s.unwrap_or(0.0)).total_cmp(&(b.age_s - b.took_s.unwrap_or(0.0))) }));

    let since_rows = {
        let row = |sess: &Session, it: crate::fresh::SinceItem| SinceRow {
            age_s: (now - it.ts).max(0.0),
            who: if it.agent == MAIN || it.kind == "result" { String::new() } else { sess.agents.get(&it.agent).map(|a| a.short_name()).unwrap_or_default() },
            kind: it.kind.into(),
            text: it.text,
        };
        let (new, old) = crate::fresh::since(s, seen, &retired);
        let mut older: Vec<SinceRow> = old.into_iter().map(|it| row(s, it)).collect();
        if let Some(p) = v.previous.as_ref() {
            let (a, b) = crate::fresh::since(p, None, &[]);
            let prev: Vec<SinceRow> = a.into_iter().chain(b).map(|it| row(p, it)).collect();
            if !prev.is_empty() {
                older.push(SinceRow { kind: "divider".into(), text: "earlier conversation".into(), ..Default::default() });
                older.extend(prev);
            }
        }
        (new.into_iter().map(|it| row(s, it)).collect::<Vec<_>>(), older)
    };
    let calls = m.list("calls").to_vec();
    let layout = layout_of(m, v.prefs.as_deref());
    let (panels, facts) = panels_of(s, &layout, now, &retired);
    let plots = m
        .list("plots")
        .iter()
        .map(|p| {
            let (path, caption) = p.split_once(" — ").or_else(|| p.split_once(" - ")).unwrap_or((p.as_str(), ""));
            Plot { path: path.trim().to_string(), caption: caption.trim().to_string() }
        })
        .collect();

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
        // why it did what the plan has since moved past is no news
        why: m.text("why").filter(|_| !m.outrun("why")).map(str::to_string),
        next_old: m.text("next").is_some() && m.outrun("next"),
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
        panels,
        plots,
        agents_earlier,
        agents_earlier_last,
        artifacts: artifact_rows(s, &retired, seen, now),
        since: since_rows.0,
        older: since_rows.1,
        retired: {
            let mut r: Vec<RetiredRow> = retired
                .iter()
                .map(|r| RetiredRow {
                    label: r.label.clone(),
                    how: match r.how {
                        crate::fresh::Retire::Gone => "gone",
                        crate::fresh::Retire::ToArtifacts => "to_artifacts",
                        crate::fresh::Retire::Stale => "stale",
                    }
                    .into(),
                    age_s: (now - r.at).max(0.0),
                })
                .collect();
            r.sort_by(|a, b| a.age_s.total_cmp(&b.age_s));
            r
        },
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

    /// A session from before the redesign, with old prefs, opens in the new pane.
    #[test]
    fn old_session_and_prefs_still_draw() {
        let s = Session::from_events(
            "s",
            &[
                ev(0.0, MAIN, "prompt", json!({})),
                st(1.0, MAIN, "doing: x\nprogress: 1/3 steps\nhide: activity, history\nlayout: now | history; pick\npanel pick: options a=/nope.png b=/nope2.png \"which?\"\nshow: activity\nnote: hello"),
                ev(2.0, MAIN, "command", json!({"summary": "ls", "ok": true})),
            ],
        );
        let v = ViewState { now: 10.0, prefs: Some("hide: activity\nturn_end: on-drift\n".into()), ..Default::default() };
        let vm = build(&s, &v);
        assert_eq!(vm.layout.rows, vec![vec!["now".to_string(), "since".to_string()]]);
        assert!(vm.layout.hide.is_empty(), "{:?}", vm.layout.hide);
        assert!(vm.panels.is_empty(), "{:?}", vm.panels);
        assert!(vm.artifacts.iter().any(|g| g.name == "pick" && g.items.len() == 2), "{:?}", vm.artifacts);
        assert_eq!(vm.since.first().map(|r| r.text.as_str()), Some("hello"));
        for (w, h) in [(100, 45), (60, 30)] {
            let out: Vec<String> = crate::gloss::view_lines(&vm, 0, 0, w, h, &crate::render::Theme::default())
                .iter()
                .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
                .collect();
            assert!(out.iter().any(|l| l.contains("SINCE YOU LOOKED")) && out.iter().any(|l| l.contains("ARTIFACTS")), "{w}x{h} {out:#?}");
            assert!(!out.iter().any(|l| l.contains("ACTIVITY") || l.contains("HISTORY")), "{out:#?}");
        }
        let _ = crate::render::view_lines(&s, &v, 60, 30, &crate::render::Theme::default());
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
        // hiding the old activity and history sections hides nothing now
        assert_eq!(vm.layout.hide, vec!["notes"]);
        assert_eq!(vm.panels.len(), 1);
        assert_eq!((vm.panels[0].id.as_str(), vm.panels[0].lines.clone()), ("tests", vec!["41/43 passing".to_string()]));
        // an unshown custom key is still a fact
        assert_eq!(vm.facts, vec!["branch: fix/x".to_string()]);
        // the session can bring back what the prefs hide
        let s2 = Session::from_events("s", &[st(1.0, MAIN, "show: notes")]);
        let vm = build(&s2, &ViewState { now: 10.0, prefs: Some("hide: notes, activity".into()), ..Default::default() });
        assert!(vm.layout.hide.is_empty());
        assert_eq!(vm.layout.show, vec!["notes"]);
        let s3 = Session::from_events("s", &[st(1.0, MAIN, "layout: now | history; activity")]);
        assert_eq!(build(&s3, &ViewState { now: 10.0, ..Default::default() }).layout.rows, vec![vec!["now".to_string(), "since".to_string()]]);
    }

    #[test]
    fn declared_panels_of_every_agent_with_layout_rows() {
        let d = tempfile::tempdir().unwrap();
        let png = d.path().join("look.png");
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend(390u32.to_be_bytes());
        bytes.extend(844u32.to_be_bytes());
        std::fs::write(&png, bytes).unwrap();
        let log = d.path().join("train.log");
        std::fs::write(&log, "a\nb\nc\n").unwrap();
        let s = Session::from_events(
            "s",
            &[
                st(1.0, MAIN, &format!("panel look: image {} \"the look\"\npanel loss: chart\nloss: train=1 val=2\npanel trainlog: tail {} n=2\npanel gone: image /nope.png\nlayout: now | look; loss\nbranch: x", png.display(), log.display())),
                st(1.5, MAIN, "loss: train=0.5"),
                ev(2.0, "h1", "agent_start", json!({"label": "lane"})),
                st(3.0, "h1", "panel dl: bars\ndl:\n- a 40%\n- b 3/10"),
            ],
        );
        let vm = build(&s, &ViewState { now: 10.0, ..Default::default() });
        assert_eq!(vm.layout.rows, vec![vec!["now".to_string(), "look".into()], vec!["loss".into()]]);
        let ids: Vec<&str> = vm.panels.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["look", "loss", "trainlog", "gone", "lane/dl"]);
        let look = &vm.panels[0];
        assert_eq!((look.title.as_str(), look.images[0].w, look.images[0].h), ("the look", 390, 844));
        assert_eq!(vm.panels[1].series, vec![Series { name: "train".into(), points: vec![1.0, 0.5] }, Series { name: "val".into(), points: vec![2.0] }]);
        assert_eq!(vm.panels[2].lines, vec!["b", "c"]);
        assert!(vm.panels[3].problem.as_deref().unwrap().starts_with("no file"));
        assert_eq!((vm.panels[4].title.as_str(), vm.panels[4].lines.len()), ("lane · dl", 2));
        assert_eq!(vm.facts, vec!["branch: x".to_string()]);
        // prefs give a layout when the session has none; the session's wins
        let s2 = Session::from_events("s", &[st(1.0, MAIN, "doing: x")]);
        let vm = build(&s2, &ViewState { now: 10.0, prefs: Some("layout: plan | agents".into()), ..Default::default() });
        assert_eq!(vm.layout.rows, vec![vec!["plan".to_string(), "agents".into()]]);
    }

    #[test]
    fn helper_panels_by_layout_name_and_no_repeats() {
        let s = Session::from_events(
            "s",
            &[
                ev(1.0, "h1", "agent_start", json!({"label": "Verifier Lane"})),
                st(2.0, "h1", "panel dl: bars\ndl: a 40%"),
                st(3.0, MAIN, "layout: verifier lane/dl | plan + plan + now"),
            ],
        );
        let vm = build(&s, &ViewState { now: 10.0, ..Default::default() });
        assert_eq!(vm.panels[0].id, "verifier_lane/dl");
        assert_eq!(vm.layout.rows, vec![vec!["verifier_lane/dl".to_string(), "plan+now".into()]]);
    }

    /// The JSON other front ends (a rex block) read: these names are the contract.
    #[test]
    fn snapshot_contract() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "doing: x\npanel loss: chart\nloss: 1\npanel look: image /nope.png \"the look\"\nlayout: now | look")]);
        let vm = build(&s, &ViewState { now: 5.0, ..Default::default() });
        let j = serde_json::to_value(&vm).unwrap();
        assert_eq!(j["v"], 3);
        for k in ["active_agents", "last_step_s", "failure"] {
            assert!(j["header"].get(k).is_some(), "header.{k}");
        }
        for k in ["artifacts", "since", "older", "agents_earlier", "retired"] {
            assert!(j.get(k).is_some(), "{k}");
        }
        assert_eq!(j["layout"]["rows"], json!([["now", "look"]]));
        assert_eq!(j["panels"][0]["kind"], "chart");
        assert_eq!(j["panels"][0]["series"][0]["points"], json!([1.0]));
        let look = &j["panels"][1];
        assert_eq!((look["kind"].as_str(), look["title"].as_str()), (Some("image"), Some("the look")));
        for k in ["label", "path", "w", "h", "mtime"] {
            assert!(look["images"][0].get(k).is_some(), "picture field {k}");
        }
        assert!(look["problem"].as_str().unwrap().starts_with("no file"));
    }

    #[test]
    fn doing_after_turn_end_is_last() {
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), st(1.0, MAIN, "doing: Fixing X"), ev(2.0, MAIN, "turn_end", json!({}))]);
        assert_eq!(build(&s, &ViewState { now: 3.0, ..Default::default() }).doing.unwrap().text, "last: Fixing X");
        // a helper still running: not the user's turn, the line stands
        let mut s2 = s.clone();
        s2.apply(&ev(1.5, "h1", "agent_start", json!({})));
        assert_eq!(build(&s2, &ViewState { now: 3.0, ..Default::default() }).doing.unwrap().text, "Fixing X");
    }

    #[test]
    fn an_ask_the_user_replied_to_is_marked_answered() {
        let s = Session::from_events("s", &[st(1.0, MAIN, "ask: Merge? | guess: yes"), ev(5.0, MAIN, "prompt", json!({}))]);
        assert!(build(&s, &ViewState { now: 6.0, ..Default::default() }).ask.unwrap().answered);
        let s = Session::from_events("s", &[ev(0.5, MAIN, "prompt", json!({})), st(1.0, MAIN, "ask: Merge?")]);
        assert!(!build(&s, &ViewState { now: 6.0, ..Default::default() }).ask.unwrap().answered);
    }

    #[test]
    fn retired_things_leave_the_view() {
        let mut evs = vec![
            st(0.0, MAIN, "progress: 2/5 steps\nphase: a > [b]\nplan: [x] a; [x] b\npanel look: image /nope.png\npanel keep: image /nope2.png pin"),
            ev(0.5, "h1", "agent_start", json!({"label": "lane"})),
            st(1.0, "h1", "panel dl: bars\ndl: a 40%"),
            ev(2.0, "h1", "agent_stop", json!({})),
        ];
        for i in 0..40 {
            evs.push(ev(10.0 + 60.0 * i as f64, MAIN, "command", json!({"summary": "x", "ok": true})));
        }
        let s = Session::from_events("s", &evs);
        let vm = build(&s, &ViewState { now: 2400.0, ..Default::default() });
        assert!(vm.progress.is_none() && vm.phase.is_none(), "{:?} {:?}", vm.progress, vm.phase);
        let ids: Vec<&str> = vm.panels.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["keep"]);
        let labels: Vec<&str> = vm.retired.iter().map(|r| r.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("2/5 steps")) && labels.iter().any(|l| l.contains("panel look")), "{labels:?}");
        // a quarter hour of work: the bar is only stale
        let vm = build(&s, &ViewState { now: 1000.0, ..Default::default() });
        assert!(vm.progress.unwrap().retired_stale);
    }

    #[test]
    fn v3_fields_carry_backing_artifacts_and_since() {
        let s = Session::from_events(
            "s",
            &[
                ev(0.0, MAIN, "prompt", json!({})),
                st(1.0, MAIN, "plan:\n- [>] Search lane\nartifact: /w/RANKED.md — ranked"),
                ev(2.0, "h1", "agent_start", json!({"label": "search lane"})),
                ev(3.0, MAIN, "artifact", json!({"kind": "page", "name": "Density", "target": "https://claude.ai/artifact/x"})),
            ],
        );
        let vm = build(&s, &ViewState { now: 10.0, seen_at: Some(2.5), ..Default::default() });
        let j = serde_json::to_value(&vm).unwrap();
        assert_eq!(j["plan"]["items"][0]["backing"]["kind"], "running");
        assert_eq!(j["artifacts"][0]["items"][0]["target"], "https://claude.ai/artifact/x");
        assert_eq!((j["artifacts"][0]["new"].as_bool(), j["artifacts"][1]["new"].as_bool()), (Some(true), Some(false)));
        assert_eq!((vm.header.active_agents, vm.header.last_step_s), (1, None));
    }

    #[test]
    fn since_keeps_what_a_person_would_say() {
        let s = Session::from_events(
            "s",
            &[
                st(1.0, MAIN, "plan: [>] a; [ ] b\ncalls:\n- 8 at a time"),
                ev(2.0, "h1", "agent_start", json!({"label": "search lane", "agent_type": "general-purpose"})),
                st(3.0, "h1", "note: halfway"),
                ev(4.0, "h1", "agent_stop", json!({"result": "5 tests pass"})),
                st(5.0, MAIN, "note: search lane: 5 tests pass\ndone: a\nstate: working"),
                st(6.0, MAIN, "calls:\n- 8 at a time\n- fuzzy over exact"),
                ev(7.0, MAIN, "command", json!({"summary": "pytest", "ok": false, "error": "Exit code 1"})),
            ],
        );
        let vm = build(&s, &ViewState { now: 10.0, ..Default::default() });
        let texts: Vec<&str> = vm.since.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["failed: pytest (Exit code 1)", "fuzzy over exact", "✓ a", "search lane: 5 tests pass", "8 at a time"], "{texts:?}");
        assert!(vm.since.iter().all(|r| !r.text.contains("started") && !r.text.contains("halfway")));
        // seen: they move to the older rows
        let vm = build(&s, &ViewState { now: 10.0, seen_at: Some(9.0), ..Default::default() });
        assert!(vm.since.is_empty());
        assert_eq!(vm.older.len(), 5);
    }

    #[test]
    fn failure_shown_until_its_agent_succeeds() {
        let mut s = Session::from_events("s", &[ev(1.0, MAIN, "command", json!({"summary": "pytest", "ok": false}))]);
        assert_eq!(build(&s, &ViewState { now: 2.0, ..Default::default() }).header.failure.as_deref(), Some("pytest"));
        s.apply(&ev(3.0, MAIN, "command", json!({"summary": "pytest", "ok": true})));
        assert_eq!(build(&s, &ViewState { now: 4.0, ..Default::default() }).header.failure, None);
        assert!(build(&s, &ViewState { now: 4.0, ..Default::default() }).since.iter().all(|r| r.kind != "failure"));
    }

    #[test]
    fn finished_helpers_shown_while_new_with_their_result() {
        let s = Session::from_events(
            "s",
            &[
                ev(1.0, "h1", "agent_start", json!({"label": "old lane"})),
                ev(2.0, "h1", "agent_stop", json!({})),
                ev(3.0, "h2", "agent_start", json!({"label": "new lane"})),
                ev(4.0, "h2", "agent_result", json!({"text": "7/7 repros pass"})),
                ev(5.0, "h2", "agent_stop", json!({})),
                ev(6.0, "h3", "agent_start", json!({"label": "running lane"})),
            ],
        );
        let vm = build(&s, &ViewState { now: 10.0, seen_at: Some(3.0), ..Default::default() });
        let names: Vec<&str> = vm.agents.iter().map(|a| a.short.as_str()).collect();
        assert_eq!(names, ["running lane", "new lane"]);
        assert_eq!(vm.agents[1].result.as_deref(), Some("7/7 repros pass"));
        assert_eq!(vm.agents_earlier, 1);
    }

    #[test]
    fn a_helpers_ask_reaches_the_band() {
        let s = Session::from_events("s", &[ev(1.0, "h1", "agent_start", json!({"label": "lane"})), st(2.0, "h1", "ask: Which API? | guess: v2")]);
        let vm = build(&s, &ViewState { now: 3.0, ..Default::default() });
        let a = vm.ask.unwrap();
        assert_eq!((a.question.as_str(), a.who.as_str()), ("Which API?", "lane"));
    }

    #[test]
    fn your_turn_after_turn_end() {
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), st(1.0, MAIN, "doing: D"), ev(2.0, MAIN, "turn_end", json!({}))]);
        assert_eq!(build(&s, &ViewState { now: 3.0, ..Default::default() }).header.state, "your_turn");
    }

    #[test]
    fn a_set_stays_up_while_its_question_is() {
        let mut evs = vec![
            ev(0.0, MAIN, "prompt", json!({})),
            st(1.0, MAIN, "artifact old: a=/x/1.png b=/x/2.png \"old\""),
            ev(2.0, MAIN, "prompt", json!({})),
            st(3.0, MAIN, "artifact pick: a=/x/a.png b=/x/b.png \"which?\"\nask: A or B?"),
        ];
        let asked = |evs: &[Event]| {
            let vm = build(&Session::from_events("s", evs), &ViewState { now: 60.0, seen_at: Some(50.0), ..Default::default() });
            vm.artifacts.iter().map(|g| (g.name.clone(), g.new, g.asked)).collect::<Vec<_>>()
        };
        assert_eq!(asked(&evs), [("pick".to_string(), false, true), ("old".to_string(), false, false)]);
        // the pane's own request is no answer; the user's message is
        evs.push(ev(4.0, MAIN, "prompt", json!({"auto": true})));
        assert!(asked(&evs)[0].2);
        evs.push(ev(5.0, MAIN, "prompt", json!({})));
        assert!(!asked(&evs)[0].2);
    }
}
