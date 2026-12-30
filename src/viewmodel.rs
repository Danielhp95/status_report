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
use crate::model::SILENT_SECS as QUIET_SECS;
/// How long ago what is being worked on can have been drawn.
const AT_IT_SECS: f64 = 900.0;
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
    /// All that waits for the user, `ask` first, and what they answered that is still up.
    pub asks: Vec<Ask>,
    pub goal: Option<String>,
    /// What the agent is doing; `posted` is false when it was inferred (todo, last command).
    pub doing: Option<Doing>,
    /// A command running for 2 s or more (it wins over `latest`).
    pub running: Option<Cmd>,
    /// The newest finished command, when it is newer than the last post.
    pub latest: Option<Cmd>,
    /// The main agent's last steps, newest first, while its turn runs.
    pub steps: Vec<StepRow>,
    /// Those before them; once the turn is over, the last ones too.
    pub earlier: Vec<StepRow>,
    /// How long it has said it is doing this, and how many steps it took meanwhile.
    pub doing_s: Option<f64>,
    pub doing_steps: usize,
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
    /// The agent whose page this is; the rest is then the pane as that agent has it: its own
    /// now card, plan, helpers, panels and artifacts.
    pub looking: Option<Looking>,
    /// Every agent of the session, in the order they came: the main one, then the helpers.
    pub everyone: Vec<Who>,
    /// The user's last message to the main agent, until a while after it was picked up.
    pub message: Option<MessageRow>,
    /// The user's last `r`, until a while after the last answer; on a page, its agent's part.
    pub refresh: Option<RefreshRow>,
    /// Why the main agent (on a page: its agent) has not answered that yet.
    pub asked: Option<String>,
}

/// One press of `r`: every agent at work was asked for a fresh status.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct RefreshRow {
    pub age_s: f64,
    /// The one asked, when it was one.
    pub whom: Option<String>,
    /// How many were asked, how many of those have posted since, and how many ended first.
    pub asked: usize,
    pub answered: usize,
    pub ended: usize,
    /// Those not asked, having posted just before.
    pub fresh: usize,
    /// Who has yet to answer, the main agent first.
    pub open: Vec<OpenRow>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct OpenRow {
    pub id: String,
    pub name: String,
    /// busy | waiting | told | asleep
    pub state: String,
    /// The same, in words.
    pub says: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Looking {
    pub id: String,
    pub name: String,
    /// Who started it: empty for the main agent, else `main` or a helper's name.
    pub by: String,
    pub running: bool,
    /// How long ago it finished.
    pub ended_s: Option<f64>,
    /// Tool calls so far, how many of them failed, and how many the log no longer has.
    pub steps: u64,
    pub failed: u64,
    pub gone: u64,
    /// What it did, newest first; a helper's ends with what it was asked.
    pub log: Vec<LogRow>,
    /// The user's last message to it.
    pub message: Option<MessageRow>,
    /// How a message typed now would get to it.
    pub way: String,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct LogRow {
    /// running | step | failure | note | call | plan_done | ask | phase | result | message |
    /// report | task | gone
    pub kind: String,
    pub text: String,
    pub age_s: f64,
    /// How long a step took, or has been running.
    pub took_s: Option<f64>,
    /// As a step's.
    pub usual_s: Option<f64>,
    /// Why a step failed; where a message is.
    pub more: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Who {
    pub id: String,
    pub name: String,
    pub running: bool,
    /// It did something: Claude Code's own hidden agents do not.
    pub known: bool,
    /// How long ago a finished helper finished.
    pub ended_s: Option<f64>,
}

impl Ask {
    /// Whether `o` is this same question.
    pub fn is(&self, o: &Ask) -> bool {
        self.by == o.by && (self.since - o.since).abs() < 1e-3 && self.prompt == o.prompt
    }

    /// The user can answer it in the pane.
    pub fn here(&self) -> bool {
        self.place == "here"
    }
}

impl ViewModel {
    /// Why an answer to `a`, which was up a while ago, would be too late. One whose helper
    /// has finished meanwhile still goes, through the main agent.
    pub fn gone(&self, a: &Ask) -> Option<&'static str> {
        let ended = || a.by != MAIN && self.everyone.iter().any(|w| w.id == a.by && !w.running);
        match self.asks.iter().find(|x| x.by == a.by && !x.prompt) {
            Some(x) if x.is(a) => None,
            Some(_) => Some("it asks something else by now"),
            None if ended() => None,
            None => Some("it no longer asks this"),
        }
    }

    /// The agents one pages through, by their place in `everyone`: the main one, the helpers
    /// at work, then the finished ones, the last to finish first.
    pub fn pages(&self) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.everyone.len()).filter(|i| self.everyone[*i].known).collect();
        all.sort_by(|a, b| {
            let ended = |i: usize| self.everyone[i].ended_s.unwrap_or(-1.0);
            ended(*a).total_cmp(&ended(*b))
        });
        all
    }
}

impl ViewModel {
    /// The pictures not yet on screen in a panel, what is being worked on first: (set, item),
    /// or a whole set, when it is one to choose from. A set the user is asked about comes
    /// first, then what was made for them or by the main agent a short while ago, then
    /// whoever's is newest: helpers check something with a picture far more often than the
    /// main agent has one to show.
    pub fn pictures(&self) -> Vec<(usize, Option<usize>)> {
        let shown = |path: &str| self.panels.iter().filter(|p| !self.layout.hide.contains(&p.id)).flat_map(|p| &p.images).any(|i| i.path == path);
        // one that may be another project's is listed, no more
        let drawable = |i: &ArtifactRow| i.own && i.picture.is_some() && !shown(&i.target);
        let mut all: Vec<(u8, f64, usize, Option<usize>)> = Vec::new();
        for (gi, g) in self.artifacts.iter().enumerate() {
            let rank = |own: bool, age: f64| if own && age < AT_IT_SECS { 1 } else { 2 };
            if g.items.len() > 1 && g.items.iter().all(|i| i.given && drawable(i)) {
                all.push((if g.asked { 0 } else { rank(true, g.age_s) }, g.age_s, gi, None));
                continue;
            }
            // of those one command made, the last it named: a scratch set has it first already
            let mut items: Vec<usize> = (0..g.items.len()).filter(|k| drawable(&g.items[*k])).collect();
            if !g.scratch {
                items.reverse();
            }
            all.extend(items.into_iter().map(|k| (rank(g.items[k].given || g.items[k].who.is_empty(), g.items[k].age_s), g.items[k].age_s, gi, Some(k))));
        }
        all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        all.into_iter().map(|(_, _, g, k)| (g, k)).collect()
    }
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct MessageRow {
    pub text: String,
    pub age_s: f64,
    /// waiting | handed | picked_up | with_main | passed_on | unread
    pub state: String,
    /// The same, in words.
    pub says: String,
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
    /// One of the few to show at rest: a question about it is up, it is pinned, it is new,
    /// or it was made for the user a short while ago.
    pub current: bool,
    /// The temporary pictures helpers made to check something, all in one, the last row.
    pub scratch: bool,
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
    /// Who made it, as its set's `who`.
    pub who: String,
    /// Handed to the user, or named for them by an agent.
    pub given: bool,
    /// Surely the session's own work: the only pictures the pane draws unasked.
    pub own: bool,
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
    /// How old the agent's words are, when they may be behind: 10 min or more, and it has
    /// worked since.
    pub words_old_s: Option<f64>,
    /// No activity for 5 min while working.
    pub quiet_s: Option<f64>,
    /// The helpers of which nothing has been heard for 5 min: how many, and the name of one
    /// alone.
    pub quiet_helpers: usize,
    pub quiet_who: String,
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
    /// The answers to offer, the guess among them.
    pub answers: Vec<crate::answer::Answer>,
    /// The user sent a prompt after it was asked (maybe answered), or answered it in the pane.
    pub answered: bool,
    /// Where that answer is.
    pub reply: Option<MessageRow>,
    /// The asking agent, by id, and since when it asks this: together, which question it is.
    pub by: String,
    pub since: f64,
    /// Where the user answers: `here`, `chat` (go to the session), or empty: nobody is there.
    pub place: String,
    /// How an answer given here gets there.
    pub way: String,
    /// Who asks: empty for the main agent, else the helper's short name.
    pub who: String,
    /// It is a prompt of Claude Code's: the agent is stopped until it is answered.
    pub prompt: bool,
    pub age_s: Option<f64>,
    /// How many more wait for the user.
    pub more: usize,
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
    /// As a step's.
    pub usual_s: Option<f64>,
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
    /// The last of those files made, newest first, until all are.
    pub newest: Vec<String>,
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
    /// How long ago it was done, or it began (plan items only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_s: Option<f64>,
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
    /// It is at work, and nothing has been heard of it for this long: 5 min or more.
    pub quiet_s: Option<f64>,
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
    /// Its own count (`progress: 57/243 tricks`), when it has a total.
    pub progress: Option<Progress>,
    /// Steps failed since its last one that worked.
    pub failures: u64,
    /// 8 cells over the session: true where the helper was alive.
    pub timeline: Vec<bool>,
    /// A finished helper's result (`fresh::result_of`), untruncated.
    pub result: Option<String>,
    /// Finished since the user last looked.
    pub new: bool,
    /// What it says it is doing, and its last steps, newest first (while it runs).
    pub doing: Option<String>,
    pub steps: Vec<StepRow>,
    /// The user's last message to it, until a while after it was picked up.
    pub message: Option<MessageRow>,
    /// Why it has not answered the user's `r` yet, while it hasn't.
    pub asked: Option<String>,
}

/// A step of an agent: a tool call, or several alike in a row.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct StepRow {
    pub text: String,
    /// running | waiting (for the user's yes) | ok | failed
    pub state: String,
    /// How long it took, or has been running; None for under a second, or when the log
    /// doesn't say.
    pub took_s: Option<f64>,
    /// What the same step took before, when this one has been running for far longer.
    pub usual_s: Option<f64>,
    /// How long ago it ended; 0 while it runs.
    pub age_s: f64,
    /// From before the agent said what it is doing now.
    pub before: bool,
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

/// A rate, from what is done in a minute: by the hour when that is less than one.
fn fmt_rate(a_minute: f64, unit: &str) -> String {
    let (r, per) = if a_minute < 1.0 { (a_minute * 60.0, "h") } else { (a_minute, "min") };
    let r = if r < 20.0 { (r * 10.0).round() / 10.0 } else { r.round() };
    rate_words(&fmt_num(r), unit, per)
}

/// `4 videos/min`, `4/min`, `2%/min`. Of a unit of more words it names what is counted: the
/// `cleaned` of "fully cleaned", the `checks` of "release checks".
pub fn rate_words(n: &str, unit: &str, per: &str) -> String {
    let words = || unit.split_whitespace();
    let what = words().find(|w| w.ends_with('s')).or_else(|| words().find(|w| !w.ends_with("ly"))).unwrap_or("");
    format!("{n} {what}/{per}").replace(" /", "/").replace(" %", "%")
}

/// How long it still takes, in round numbers: `~20s`, `~9m`, `~1h44`, `~29h`.
fn fmt_left(secs: f64) -> String {
    match secs {
        s if s < 60.0 => format!("~{}", crate::render::ago(s)),
        s if s < 86_400.0 => format!("~{}", crate::render::ago((s / 60.0).round() * 60.0)),
        s => format!("~{:.0}h", s / 3600.0),
    }
}

/// Whether every helper `waits_on:` names (separated by commas) has finished; a name
/// nobody has is waited for still.
fn all_finished(s: &Session, names: &str) -> bool {
    names.split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).all(|n| {
        let mut named = s.helpers().filter(|a| a.display_name().to_lowercase().starts_with(&n)).peekable();
        named.peek().is_some() && named.all(|a| a.stopped.is_some())
    })
}

/// Words this old are worth a remark.
const WORDS_OLD_SECS: f64 = 600.0;

/// How many artifacts are shown at rest, and how long one made for the user is recent.
const CURRENT: usize = 3;
const RECENT_SECS: f64 = 1800.0;

/// The name of the row that holds what helpers made for themselves.
const SCRATCH: &str = "scratch";

/// Artifacts for the view: the session's sets, and the pictures the pane retired from panels.
/// First what was made for the user or is there to last, then the temporary, and last, folded
/// into one (`fold`), the pictures helpers made to check something.
fn artifact_rows(s: &Session, retired: &[crate::fresh::Retired], seen: Option<f64>, now: f64, fold: bool) -> Vec<ArtifactGroupRow> {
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
                given: true,
                own: true,
            })
            .collect();
        if !items.is_empty() {
            groups.push(Group { name: r.id.clone(), title: spec.title.clone(), items, pinned: false });
        }
    }
    let mut scratch: Vec<Artifact> = Vec::new();
    for g in groups.iter_mut().filter(|_| fold) {
        scratch.extend(g.items.extract_if(.., |a| a.kind == ArtKind::Picture && a.temporary && !a.given && a.agent != MAIN));
    }
    groups.retain(|g| !g.items.is_empty());
    // newest first; of those one command made, the last it named
    scratch.reverse();
    scratch.sort_by(|a, b| b.ts.total_cmp(&a.ts));
    // one alone is a row like any other
    let folded = scratch.len() > 1;
    if let Some(a) = scratch.first() {
        groups.push(Group { name: if folded { SCRATCH.into() } else { a.name.clone() }, title: None, items: scratch, pinned: false });
    }
    let last = groups.len();
    // who has a question up that the user hasn't replied to
    let asking = |id: &str| s.agents.get(id).filter(|a| a.id == MAIN || a.running()).is_some_and(|a| a.unanswered(s.last_said));
    let is_new = |ts: f64| seen.is_none_or(|x| ts > x);
    let maker = |a: &Artifact| s.agents.get(&a.agent).map(who).unwrap_or_default();
    let mut rows: Vec<ArtifactGroupRow> = groups
        .into_iter()
        .enumerate()
        .map(|(i, g)| {
            let scratch = folded && i + 1 == last;
            let newest = g.items.iter().max_by(|a, b| a.ts.total_cmp(&b.ts)).cloned();
            let ts = g.ts();
            ArtifactGroupRow {
                kind: newest.as_ref().map_or("", |a| a.kind.name()).into(),
                who: match newest.as_ref().map(maker).unwrap_or_default() {
                    _ if scratch && g.items.iter().any(|a| a.agent != g.items[0].agent) => {
                        let makers: std::collections::HashSet<&str> = g.items.iter().map(|a| a.agent.as_str()).collect();
                        format!("{} helpers", makers.len())
                    }
                    w => w,
                },
                age_s: (now - ts).max(0.0),
                new: is_new(ts) && !scratch,
                asked: !scratch && s.last_said.is_none_or(|p| ts > p) && newest.as_ref().is_some_and(|a| asking(&a.agent)),
                temporary: g.items.iter().all(|a| a.temporary),
                pinned: g.pinned,
                current: false,
                scratch,
                items: g
                    .items
                    .iter()
                    .map(|a| ArtifactRow {
                        kind: a.kind.name().into(),
                        name: a.name.clone(),
                        target: a.target.clone(),
                        what: a.what.clone(),
                        who: maker(a),
                        given: a.given,
                        own: a.own,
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
        .collect();
    // the question that is up, then what was made for the user or is there to last, then the rest
    let rank = |g: &ArtifactGroupRow| match () {
        _ if g.scratch => 3,
        _ if g.asked && g.items.len() > 1 && g.items.iter().all(|i| i.given) => 0,
        _ if g.items.iter().any(|i| i.given || !i.temporary) => 1,
        _ => 2,
    };
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.age_s.total_cmp(&b.age_s)));
    let made = |g: &ArtifactGroupRow| g.items.iter().any(|i| i.given || !i.temporary);
    let why = |g: &ArtifactGroupRow| match () {
        _ if g.scratch => None,
        _ if g.asked => Some(0),
        _ if g.pinned => Some(1),
        _ if g.new && made(g) => Some(2),
        _ if g.new => Some(3),
        _ if made(g) && g.age_s < RECENT_SECS => Some(4),
        _ => None,
    };
    // stable: among equals the order above stands
    let mut few: Vec<(usize, i32)> = rows.iter().enumerate().filter_map(|(i, g)| Some((i, why(g)?))).collect();
    few.sort_by_key(|x| x.1);
    few.iter().take(CURRENT).for_each(|(i, _)| rows[*i].current = true);
    // a line that stands for one row is no shorter than the row
    if rows.iter().filter(|g| !g.current).count() == 1 {
        rows.iter_mut().for_each(|g| g.current = true);
    }
    rows
}

/// The time left while nobody can tell it (`eta: unknown`).
pub const NOT_KNOWN: &str = "not known yet";

impl Progress {
    /// How long it still takes, after the words for it: `eta ~4m`, `time left not known yet`.
    pub fn left(&self) -> Option<(&'static str, &str)> {
        self.eta.as_deref().map(|e| (if e == NOT_KNOWN { "time left" } else { "eta" }, e))
    }
}

/// An agent's count, with how fast it goes and how long it still takes: words are no count.
/// What was posted stands, a plain duration counted down since; what wasn't is worked out from
/// the other of the two, or from what was counted, the files (`count`, `pace`) or the posts before.
pub fn progress_of(a: &Agent, count: Option<f64>, pace: Option<f64>, now: f64) -> Option<Progress> {
    let p = format::progress(a.text("progress")?);
    let done = count.or(p.done)?;
    let live = count.is_some();
    let total = p.total.filter(|t| *t > 0.0);
    let complete = total.is_some_and(|t| done >= t);
    let over = complete || matches!(a.state(), State::Done | State::Failed);
    let posted_s = a.set_at.get("progress").map_or(0.0, |at| now - at);
    // a minute, and how old the number it counts on from is: over the last ten minutes of
    // posts, else the last three
    let all = &a.progress_samples;
    let recent = all.iter().filter(|(ts, _)| now - ts < 600.0).count();
    let (measured, behind_s) = match all[all.len() - if recent >= 2 { recent } else { all.len().min(3) }..] {
        _ if live => (pace, 0.0),
        [(t0, d0), .., (t1, d1)] if t1 - t0 >= 30.0 => (Some((d1 - d0) / ((t1 - t0) / 60.0)), now - t1),
        _ => (None, 0.0),
    };
    let measured = measured.filter(|r| *r > 0.0);
    let posted = p.eta.as_deref().and_then(format::duration);
    let stands = posted.filter(|s| *s > posted_s);
    let at = |r: Option<f64>, behind_s: f64| Some((total? - done) / r? * 60.0 - behind_s).filter(|s| *s > 0.0);
    let eta = match p.eta {
        _ if over => None,
        // a clock time, or other words
        Some(e) if posted.is_none() => Some(e),
        _ => stands
            .map(|s| s - posted_s)
            .or_else(|| at(p.rate.as_deref().and_then(|r| format::a_minute(r, &p.unit)), if live { 0.0 } else { posted_s }))
            .or_else(|| at(measured, behind_s))
            .map(fmt_left)
            .or_else(|| p.unknown.then(|| NOT_KNOWN.into())),
    };
    let rate = match p.rate {
        _ if over => None,
        Some(r) => Some(r),
        None => measured.or_else(|| Some((total? - p.done?) / stands? * 60.0).filter(|r| *r > 0.0)).map(|r| fmt_rate(r, &p.unit)),
    };
    let spark = if all.len() >= 3 && !complete {
        let mut d: Vec<f64> = all.windows(2).rev().take(16).map(|w| (w[1].1 - w[0].1).max(0.0) / (w[1].0 - w[0].0).max(1.0)).collect();
        d.reverse();
        d
    } else {
        Vec::new()
    };
    Some(Progress {
        done,
        total,
        unit: p.unit,
        frac: total.map(|t| (done / t).clamp(0.0, 1.0)).filter(|f| f.is_finite()),
        eta,
        rate,
        stale_s: Some(posted_s).filter(|s| !live && *s > 45.0 && !complete && total.is_some()),
        spark,
        live,
        ..Default::default()
    })
}

/// Steps kept for an agent's row, and of the main agent's for the rows that nothing needs.
const STEPS: usize = 5;
const EARLIER: usize = 60;

/// The tool and the file of a step that reads or edits one.
fn file_of(c: &crate::model::Command) -> Option<(&str, &str)> {
    c.summary.split_once(' ').filter(|(t, _)| *t == c.tool && matches!(*t, "Read" | "Edit" | "MultiEdit" | "Write" | "NotebookEdit"))
}

/// One name more, older than those there are, each kept once and counted.
fn count_in<'a>(names: &mut Vec<(&'a str, usize)>, name: &'a str) {
    match names.iter_mut().find(|(w, _)| *w == name) {
        Some((_, n)) => *n += 1,
        None => names.insert(0, (name, 1)),
    }
}

/// `Read a, b ×2`
fn counted(tool: &str, names: &[(&str, usize)]) -> String {
    let names: Vec<String> = names.iter().map(|(w, n)| if *n > 1 { format!("{w} ×{n}") } else { w.to_string() }).collect();
    format!("{tool}{}{}", if tool.is_empty() { "" } else { " " }, names.join(", "))
}

/// An agent's last steps, newest first: those running for 2 s or more (most take less than
/// one), then the finished ones. Files read or edited one after the other are one step, as is
/// the same step again; a tool that says nothing but its name is left out.
fn steps_of(a: &Agent, most: usize, now: f64) -> Vec<StepRow> {
    let said = a.doing_since.unwrap_or(f64::NEG_INFINITY);
    let mut out: Vec<StepRow> = a
        .running_cmds
        .iter()
        .rev()
        .filter(|(_, ts, _)| now - ts >= 2.0 && now - ts < 3600.0)
        .map(|(_, ts, what)| StepRow { text: what.clone(), state: "running".into(), took_s: Some(now - ts), usual_s: None, age_s: 0.0, before: *ts < said })
        .collect();
    // the group the last row stands for: its tool, when it names files, and what it names,
    // oldest first
    let mut group: (&str, Vec<(&str, usize)>) = ("", Vec::new());
    for c in a.commands.iter().rev().filter(|c| c.summary != c.tool.rsplit("__").next().unwrap_or("")) {
        let (tool, what) = file_of(c).unwrap_or(("", &c.summary));
        let state = if c.ok { "ok" } else { "failed" };
        let before = c.ts <= said;
        let same = !group.1.is_empty()
            && out.last().is_some_and(|r| r.state == state && r.before == before)
            && group.0 == tool
            && (!tool.is_empty() || group.1[0].0 == what);
        if !same {
            if out.len() >= most {
                break;
            }
            group = (tool, Vec::new());
            out.push(StepRow { text: String::new(), state: state.into(), took_s: c.began.map(|b| c.ts - b).filter(|s| *s >= 1.0), usual_s: None, age_s: (now - c.ts).max(0.0), before });
        }
        count_in(&mut group.1, what);
        if let Some(r) = out.last_mut() {
            r.text = counted(group.0, &group.1);
        }
    }
    out.truncate(most);
    out
}

/// The pane, or the page of the agent `v.agent` names: the pane as that agent has it, and
/// all it did.
pub fn build(s: &Session, v: &ViewState) -> ViewModel {
    let own = v.agent.as_deref().and_then(|id| Some((id, s.of(id)?)));
    let mut vm = match &own {
        // the watched log and the conversation before are the main agent's
        Some((id, of)) if *id != MAIN => pane(of, &ViewState { watch: None, previous: None, ..v.clone() }.of(id)),
        _ => pane(s, v),
    };
    vm.everyone = everyone(s, v.now);
    vm.message = marked(s, MAIN, v.now);
    for a in vm.agents.iter_mut() {
        a.message = marked(s, &a.id, v.now);
        a.asked = s.agents.get(&a.id).and_then(|a| owed(s, a, v.now));
    }
    let page = own.as_ref().map(|(id, _)| *id);
    vm.refresh = refresh(s, page, v.now);
    vm.asked = owed(s, &s.agents[page.unwrap_or(MAIN)], v.now);
    vm.asks = asks_of(s, v);
    if let Some((id, _)) = own {
        // whoever asks, the user sees it; the page's own agent comes first
        for a in vm.asks.iter_mut() {
            a.who = match a.by.as_str() {
                by if by == id => String::new(),
                MAIN => "main session".into(),
                _ => std::mem::take(&mut a.who),
            };
        }
        vm.asks.sort_by_key(|a| (a.answered, a.by != id));
        vm.looking = Some(looking(s, &s.agents[id], v.now));
    }
    let more = vm.asks.iter().skip(1).filter(|a| !a.answered).count();
    vm.ask = vm.asks.first().map(|a| Ask { more, ..a.clone() });
    if page.is_none_or(|p| p == MAIN) {
        declined(&mut vm, s, v);
    }
    overdue(&mut vm, s);
    prompted(&mut vm, s, v, page.unwrap_or(MAIN));
    vm
}

/// How long before a question the set it is about was made, at most.
const SET_SECS: f64 = 120.0;

/// The set `a` asks the user to choose from: its labels, and what each is.
fn to_choose(s: &Session, a: &Agent, since: f64) -> Vec<(String, String)> {
    let made = |g: &crate::artifacts::Group| g.items.len() > 1 && g.ts() >= since - SET_SECS && g.items.iter().all(|i| i.given && i.agent == a.id);
    let set = crate::artifacts::groups(s).into_iter().filter(made).max_by(|a, b| a.ts().total_cmp(&b.ts()));
    set.map(|g| g.items.into_iter().map(|i| (i.name, i.target)).collect()).unwrap_or_default()
}

/// What waits for the user: the questions posted and Claude Code's prompts, the oldest first,
/// and after them those they may have answered.
fn asks_of(s: &Session, v: &ViewState) -> Vec<Ask> {
    let place = |here: bool| if v.over { "" } else if here && !v.deaf { "here" } else { "chat" }.to_string();
    let posted = std::iter::once(s.main()).chain(s.helpers().filter(|a| a.running())).filter_map(|a| {
        let at = a.set_at.get("ask").copied().unwrap_or(0.0);
        let q = format::ask(a.text("ask")?);
        let since = a.ask_from.unwrap_or(at);
        let answers = crate::answer::choices(&q, &to_choose(s, a, since));
        let reply = a.reply.as_ref().filter(|_| a.replied()).and_then(|r| s.messages.iter().rev().find(|m| m.id == r.id));
        Some(Ask {
            answered: !a.unanswered(s.last_said),
            reply: reply.map(|m| message_row(s, m, v.now)),
            question: q.text,
            guess: q.guess,
            default: q.default,
            answers,
            who: who(a),
            by: a.id.clone(),
            since,
            age_s: Some((v.now - at).max(0.0)),
            place: place(true),
            way: gets_there(s, a, v.now),
            ..Default::default()
        })
    });
    let prompts = crate::prompts::up(s, &v.answered, v.now).into_iter().map(|(a, w)| Ask {
        question: crate::prompts::words(w),
        who: who(a),
        prompt: true,
        by: a.id.clone(),
        since: w.ts,
        age_s: Some((v.now - w.ts).max(0.0)),
        place: place(false),
        ..Default::default()
    });
    let mut all: Vec<Ask> = posted.chain(prompts).collect();
    all.sort_by(|x, y| x.answered.cmp(&y.answered).then(y.age_s.unwrap_or(0.0).total_cmp(&x.age_s.unwrap_or(0.0))));
    all
}

/// How often a step must have run before anything is said of what it takes, how many times as
/// long it must have been running, and how long at least.
const USUAL_RUNS: usize = 3;
const USUAL_TIMES: f64 = 3.0;
const USUAL_FROM_SECS: f64 = 60.0;

/// What a step took before in this session (the median), if it has now been running for far
/// longer.
fn usual(s: &Session, what: &str, running: f64) -> Option<f64> {
    if running <= USUAL_FROM_SECS {
        return None;
    }
    let mut took: Vec<f64> = s.agents.values().flat_map(|a| &a.commands).filter(|c| c.ok && c.summary == what).filter_map(|c| Some(c.ts - c.began?)).collect();
    took.sort_by(f64::total_cmp);
    let mid = *took.get(took.len() / 2).filter(|_| took.len() >= USUAL_RUNS)?;
    (running > USUAL_TIMES * mid).then_some(mid.max(1.0))
}

/// Say of the steps that run what they usually take, if they are long past it.
fn overdue(vm: &mut ViewModel, s: &Session) {
    if let Some(c) = &mut vm.running {
        c.usual_s = usual(s, &c.summary, c.age_s);
    }
    for r in vm.steps.iter_mut().chain(vm.agents.iter_mut().flat_map(|a| &mut a.steps)).filter(|r| r.state == "running") {
        r.usual_s = usual(s, &r.text, r.took_s.unwrap_or(0.0));
    }
    for r in vm.looking.iter_mut().flat_map(|l| &mut l.log).filter(|r| r.kind == "running") {
        r.usual_s = usual(s, &r.text, r.took_s.unwrap_or(0.0));
    }
}

/// The main agent's call was turned down: it never ran, and the turn is over.
fn declined(vm: &mut ViewModel, s: &Session, v: &ViewState) {
    let no = |w: &&crate::model::Wait| v.answered.iter().any(|x| x.declined && x.agent == MAIN && x.ts == w.ts);
    for w in s.main().waits.iter().filter(no) {
        vm.steps.retain(|r| r.state != "running" || r.text != w.call);
        vm.running = vm.running.take().filter(|c| c.summary != w.call);
        if vm.header.state == "working" {
            vm.header.state = "your_turn".into();
            (vm.header.alive, vm.header.quiet_s) = (false, None);
        }
    }
}

/// An agent that a prompt of Claude Code's holds up says so wherever it is shown, `own`
/// being the one the header and the now card are about.
fn prompted(vm: &mut ViewModel, s: &Session, v: &ViewState, own: &str) {
    for (a, w) in crate::prompts::up(s, &v.answered, v.now) {
        let held = |steps: &mut Vec<StepRow>| {
            if let Some(r) = steps.iter_mut().find(|r| r.state == "running" && r.text == w.call) {
                r.state = "waiting".into();
            }
        };
        // the user is needed, whoever of them asks
        if a.id == own || own == MAIN {
            vm.header.state = "waiting_on_you".into();
            (vm.header.alive, vm.header.quiet_s) = (false, None);
        }
        if a.id == own {
            held(&mut vm.steps);
            if let Some(r) = vm.looking.iter_mut().flat_map(|l| &mut l.log).find(|r| r.kind == "running" && r.text == w.call) {
                (r.kind, r.took_s) = ("waiting".into(), None);
            }
            vm.running = vm.running.take().filter(|c| c.summary != w.call);
        }
        if let Some(r) = vm.agents.iter_mut().find(|r| r.id == a.id) {
            held(&mut r.steps);
            (r.asks, r.state, r.detail, r.quiet_s) = (true, "waiting".into(), crate::prompts::words(w), None);
        }
    }
}

fn everyone(s: &Session, now: f64) -> Vec<Who> {
    let main = Who { id: MAIN.into(), name: "main session".into(), running: !s.idle(), known: true, ended_s: None };
    let helper = |a: &Agent| Who { id: a.id.clone(), name: a.display_name(), running: a.running(), known: a.started.is_some() || a.last_post.is_some() || a.tool_count > 0, ended_s: a.stopped.map(|t| (now - t).max(0.0)) };
    std::iter::once(main).chain(s.helpers().map(helper)).collect()
}

/// How long an agent's row says that a message was picked up.
const PICKED_UP_SECS: f64 = 60.0;
/// An idle agent wakes for a message within a second or two, if it does at all.
const WAKES_SECS: f64 = 15.0;

/// The user's last message to an agent.
fn last_message(s: &Session, id: &str, now: f64) -> Option<(Option<f64>, MessageRow)> {
    let m = s.messages.iter().rev().find(|m| m.to == id)?;
    Some((m.read, message_row(s, m, now)))
}

/// The same, for the agent's row: until a while after it was picked up.
fn marked(s: &Session, id: &str, now: f64) -> Option<MessageRow> {
    last_message(s, id, now).filter(|(read, m)| m.state == "handed" || read.is_none_or(|t| now - t < PICKED_UP_SECS)).map(|(_, m)| m)
}

/// Whether the agent did anything that it began after `t`: a sign that it has read what a
/// hook gave it then.
fn went_on(s: &Session, id: &str, t: f64) -> bool {
    let Some(a) = s.agents.get(id) else { return false };
    let turn = [s.last_prompt, s.last_wake, s.last_turn_end].into_iter().filter(|_| id == MAIN);
    let after = |x: &Option<f64>| x.is_some_and(|x| x > t);
    // calls made side by side end one after the other
    let step = |c: &crate::model::Command| c.began.map_or(c.ts > t + 0.5, |b| b > t);
    [a.last_post, a.stopped].into_iter().chain(turn).any(|x| after(&x)) || a.running_cmds.iter().any(|(_, began, _)| *began > t) || a.commands.iter().rev().take(20).any(step)
}

fn message_row(s: &Session, m: &crate::model::Message, now: f64) -> MessageRow {
    let ago = |t: f64| crate::render::ago((now - t).max(0.0));
    let to = s.agents.get(&m.to);
    let by = if m.through_main { MAIN } else { m.to.as_str() };
    let (state, says) = match m.read {
        Some(t) if !went_on(s, by, t) => ("handed", format!("handed over {} ago, no step since", ago(t))),
        Some(t) if m.through_main => match to.and_then(|a| a.started).filter(|again| *again > t) {
            Some(again) => ("passed_on", format!("passed on: it started again {} ago", ago(again))),
            None => ("with_main", "the main agent has it, and may pass it on".into()),
        },
        Some(t) => ("picked_up", format!("picked up {} ago", ago(t))),
        None => {
            let idle = by == MAIN && s.idle();
            if idle && now - m.queued > WAKES_SECS {
                ("waiting", "it is idle and did not wake: it gets this with your next prompt there".into())
            } else if m.through_main {
                ("waiting", "waiting for the main agent, which passes it on".into())
            } else if idle {
                ("waiting", "waiting: it is idle, and this wakes it".into())
            } else if by != MAIN && !to.is_some_and(|a| a.running()) {
                ("unread", "not read: it finished first".into())
            } else {
                ("waiting", "waiting for its next step".into())
            }
        }
    };
    MessageRow { text: m.text.clone(), age_s: (now - m.ts).max(0.0), state: state.into(), says }
}

/// How long the count of answers to `r` stays once the last is in.
const ANSWERED_SECS: f64 = 15.0;

/// Why an agent has not answered `r` yet; None when it owes no answer.
fn open_row(s: &Session, a: &Agent, now: f64) -> Option<OpenRow> {
    let q = crate::refresh::open(a, now)?;
    let idle = a.id == MAIN && s.idle();
    let (state, says) = match a.running_now(now) {
        Some((_, began, what)) => ("busy", format!("busy: {what}, {}", crate::render::ago(now - began))),
        None if q.told.is_some() => ("told", "has it, no post yet".into()),
        None if idle && now - q.at > WAKES_SECS => ("asleep", "asleep: gets it with your next prompt there".into()),
        None if idle => ("waiting", "asked, this wakes it".into()),
        None => ("waiting", "asked, gets it at its next step".into()),
    };
    Some(OpenRow { id: a.id.clone(), name: name_of(a), state: state.into(), says })
}

/// The same, in words, for the agent's own row: while there is an answer to wait for.
fn owed(s: &Session, a: &Agent, now: f64) -> Option<String> {
    open_row(s, a, now).map(|o| o.says)
}

fn name_of(a: &Agent) -> String {
    if a.id == MAIN { "main session".into() } else { a.display_name() }
}

/// The user's last `r`: the answers so far, `of` all it asked or of one.
fn refresh(s: &Session, of: Option<&str>, now: f64) -> Option<RefreshRow> {
    let r = s.refresh.as_ref()?;
    let asked: Vec<&Agent> = r.agents.iter().filter(|id| of.is_none_or(|x| x == *id)).filter_map(|id| s.agents.get(id)).collect();
    let mut open: Vec<OpenRow> = asked.iter().filter_map(|a| open_row(s, a, now)).collect();
    open.sort_by_key(|o| if o.id == MAIN { 0 } else { 1 + s.order.iter().position(|id| *id == o.id).unwrap_or(0) });
    let last = asked.iter().filter_map(|a| a.asked.map_or(a.stopped, |q| q.answered)).fold(r.at, f64::max);
    if asked.is_empty() || (open.is_empty() && now - last >= ANSWERED_SECS) || now - r.at >= crate::refresh::ASKED_SECS {
        return None;
    }
    let ended = asked.iter().filter(|a| a.asked.is_none()).count();
    let fresh = if of.is_some() { 0 } else { r.fresh };
    let whom = if let [a] = asked[..] { Some(name_of(a)) } else { None };
    Some(RefreshRow { age_s: (now - r.at).max(0.0), whom, asked: asked.len(), answered: asked.len() - ended - open.len(), ended, fresh, open })
}

fn looking(s: &Session, a: &Agent, now: f64) -> Looking {
    let main = a.id == MAIN;
    let by = match a.parent.as_deref().filter(|p| *p != MAIN).and_then(|p| s.agents.get(p)) {
        _ if main => String::new(),
        Some(p) => p.display_name(),
        None => MAIN.into(),
    };
    Looking {
        id: a.id.clone(),
        name: name_of(a),
        by,
        running: if main { !s.idle() } else { a.running() },
        ended_s: a.stopped.map(|t| (now - t).max(0.0)),
        steps: a.tool_count,
        failed: a.failures,
        gone: a.tool_count.saturating_sub(a.commands.len() as u64),
        log: log_of(s, a, now),
        message: last_message(s, &a.id, now).map(|(_, m)| m),
        way: way_to(s, a, now),
    }
}

fn way_to(s: &Session, a: &Agent, now: f64) -> String {
    let how = gets_there(s, a, now);
    if a.id == MAIN { format!("{how} · questions are answered in the chat") } else { how }
}

fn gets_there(s: &Session, a: &Agent, now: f64) -> String {
    let main = a.id == MAIN;
    match a.running_now(now) {
        _ if main && s.idle() => "idle: this wakes it".into(),
        _ if !main && !a.running() => "finished: the main agent gets this, and may start it again".into(),
        Some((_, began, _)) => format!("it gets this when its step ends, {} so far", crate::render::ago(now - began)),
        None => "it gets this at its next step".into(),
    }
}

/// Why a step failed, in one line: what follows the exit code, if anything does.
fn why(error: &str) -> Option<String> {
    let mut lines = error.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next()?;
    Some(lines.next().filter(|_| first.starts_with("Exit code")).unwrap_or(first).to_string())
}

/// All an agent did, newest first, with files read or edited one after the other as one step;
/// what it was asked, a helper's first moment, comes last.
fn log_of(s: &Session, a: &Agent, now: f64) -> Vec<LogRow> {
    use crate::model::HistKind;
    let row = |ts: f64, kind: &str, text: &str| LogRow { kind: kind.into(), text: text.to_string(), age_s: (now - ts).max(0.0), ..Default::default() };
    // when, the row, and of a file step the verb and the name
    type Step<'a> = (f64, LogRow, Option<(&'a str, &'a str)>);
    let mut rows: Vec<Step> = Vec::new();
    for h in s.history.iter().filter(|h| h.agent == a.id) {
        let (kind, text) = match h.kind {
            HistKind::Note => ("note", h.text.as_str()),
            HistKind::Call => ("call", h.text.as_str()),
            HistKind::PlanDone => ("plan_done", h.text.trim_start_matches("✓ ")),
            HistKind::Ask => ("ask", h.text.as_str()),
            HistKind::Phase => ("phase", h.text.as_str()),
            // a failed step is a step; the rest says nothing the page's head does not
            _ => continue,
        };
        rows.push((h.ts, row(h.ts, kind, text), None));
    }
    for c in &a.commands {
        let r = LogRow {
            took_s: c.began.map(|b| (c.ts - b).max(0.0)),
            more: c.error.as_deref().and_then(why),
            ..row(c.ts, if c.ok { "step" } else { "failure" }, &c.summary)
        };
        rows.push((c.ts, r, file_of(c).filter(|_| c.ok)));
    }
    // a helper with no parent in the log is the main agent's
    for h in s.helpers().filter(|h| h.parent.as_deref().unwrap_or(MAIN) == a.id) {
        if let (Some(at), Some(r)) = (h.stopped, crate::fresh::result_of(h)) {
            rows.push((at, row(at, "result", &format!("{}: {r}", h.display_name())), None));
        }
    }
    for m in s.messages.iter().filter(|m| m.to == a.id) {
        rows.push((m.ts, LogRow { more: Some(message_row(s, m, now).says), ..row(m.ts, "message", &m.text) }, None));
    }
    // newest first; at the same time, the later written first
    rows.reverse();
    rows.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut out: Vec<LogRow> = Vec::new();
    match (a.stopped, a.running_cmds.iter().rev()) {
        (Some(at), _) => out.extend(a.report.clone().or_else(|| crate::fresh::result_of(a)).map(|r| row(at, "report", &r))),
        (None, running) => out.extend(running.filter(|(_, ts, _)| now - ts < 3600.0).map(|(_, ts, summary)| LogRow { took_s: Some((now - ts).max(0.0)), ..row(*ts, "running", summary) })),
    }
    let mut files: (&str, Vec<(&str, usize)>) = ("", Vec::new());
    for (_, r, file) in rows {
        let (tool, name) = file.unwrap_or_default();
        if tool.is_empty() || tool != files.0 {
            files = (tool, Vec::new());
            out.push(r);
        }
        if !tool.is_empty() {
            count_in(&mut files.1, name);
            out.last_mut().expect("just pushed, or the one it goes with").text = counted(tool, &files.1);
        }
    }
    let first = a.started.or(a.first_ts).unwrap_or(now);
    let gone = a.tool_count.saturating_sub(a.commands.len() as u64);
    if gone > 0 {
        out.push(row(first, "gone", &format!("{gone} earlier steps not kept")));
    }
    out.extend(a.task.as_deref().map(|t| row(first, "task", t)));
    out
}

fn pane(s: &Session, v: &ViewState) -> ViewModel {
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
    // one that waits on another, or on a helper of its own, has a reason to be silent
    let held = |a: &Agent| a.text("waits_on").is_some_and(|w| !all_finished(s, w)) || s.helpers().any(|h| h.running() && h.parent.as_deref() == Some(a.id.as_str()));
    let silent = |a: &Agent| a.silent(now).filter(|_| !held(a));
    let quiet: Vec<&Agent> = s.helpers().filter(|a| silent(a).is_some()).collect();
    let busy = std::iter::once(m).chain(s.helpers().filter(|a| a.running())).any(|a| a.running_cmds.iter().any(|(_, ts, _)| now - ts < 3600.0));
    let header = Header {
        quiet_helpers: quiet.len(),
        quiet_who: if let [a] = quiet[..] { a.short_name() } else { String::new() },
        state: header_state.into(),
        alive: state == State::Working && !idle && last_activity.is_some_and(|a| now - a < 60.0),
        elapsed_s: s.first_ts.map(|f| now - f),
        last_post_age_s: m.last_post.map(|p| now - p),
        words_old_s: m.last_post.filter(|p| now - p > WORDS_OLD_SECS && m.commands.back().is_some_and(|c| c.ts > *p)).map(|p| now - p),
        quiet_s: last_activity.filter(|a| !idle && !busy && state == State::Working && now - a > QUIET_SECS).map(|a| now - a),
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
    let running = m.running_now(now).map(|(_, ts, summary)| Cmd { who: String::new(), summary: summary.clone(), ok: true, age_s: now - ts, usual_s: None });
    let latest = m
        .commands
        .back()
        .filter(|c| running.is_none() && m.text("doing").is_some() && m.last_post.is_none_or(|p| c.ts > p + 2.0) && !(s.idle() && state != State::Working))
        .map(|c| Cmd { who: String::new(), summary: c.summary.clone(), ok: c.ok, age_s: now - c.ts, usual_s: None });

    let at_work = !s.idle() && !matches!(state, State::Done | State::Failed);
    let since = m.doing_since.filter(|_| at_work);

    let hint = (m.text("goal").is_none() && doing.is_none()).then(|| {
        if s.agents.values().all(|a| a.tool_count == 0) { "waiting for the agent's first status…" } else { "the agent hasn't posted a status yet" }.to_string()
    });

    let phase = m.text("phase").filter(|_| retire_of("phase").is_none()).map(format::phase).filter(|(steps, _)| !steps.is_empty()).map(|(steps, current)| Phase { steps, current, all_done: state == State::Done });

    let retire = retire_of("progress").filter(|_| v.count.is_none());
    let progress = progress_of(m, v.count, v.pace, now).filter(|_| retire != Some(crate::fresh::Retire::Gone)).map(|p| Progress {
        newest: if p.live && p.frac.is_none_or(|f| f < 1.0) { v.newest.clone() } else { Vec::new() },
        retired_stale: retire == Some(crate::fresh::Retire::Stale),
        ..p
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
            .map(|((i, b), agents)| Item { mark: mark_word(i.mark).into(), text: format::plan_item_label(&i.text).0.to_string(), since_s: m.marked.get(&crate::model::item_key(&i.text)).filter(|_| matches!(i.mark, Mark::Done | Mark::Doing)).map(|(_, at)| (now - at).max(0.0)), backing: b, agents })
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
                    Item { mark: mark.into(), text: i.text, since_s: None, backing: None, agents: Vec::new() }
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
            let question = a.text("ask").filter(|_| a.running() && !a.replied()).map(|q| format::ask(q).text);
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
                quiet_s: silent(a),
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
                progress: progress_of(a, v.counts.get(&a.id).map(|c| c.n), v.counts.get(&a.id).and_then(|c| c.pace), now).filter(|p| p.frac.is_some()),
                failures: a.failing(),
                timeline: (0..cells).map(|i| i >= c0 && i < c1).collect(),
                result: a.stopped.and_then(|_| crate::fresh::result_of(a)),
                new: a.stopped.is_some_and(|t| seen.is_none_or(|x| t > x)),
                doing: a.text("doing").filter(|_| a.running()).map(str::to_string),
                steps: if a.running() { steps_of(a, STEPS, now) } else { Vec::new() },
                message: None,
                asked: None,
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

    let mut steps = steps_of(m, STEPS + EARLIER, now);
    ViewModel {
        v: VERSION,
        now,
        session: s.id.clone(),
        title: v.title.clone(),
        header,
        ask: None,
        asks: Vec::new(),
        goal: m.text("goal").map(str::to_string),
        doing,
        running,
        latest,
        earlier: steps.split_off(if at_work { STEPS.min(steps.len()) } else { 0 }),
        steps,
        doing_s: since.map(|t| (now - t).max(0.0)),
        doing_steps: since.map_or(0, |t| m.commands.iter().filter(|c| c.ts > t).count()),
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
        // an agent's own page has them all, each by itself
        artifacts: artifact_rows(s, &retired, seen, now, v.agent.is_none()),
        since: since_rows.0,
        older: since_rows.1,
        looking: None,
        everyone: Vec::new(),
        message: None,
        refresh: None,
        asked: None,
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

    /// Two questions: what can be answered with, which is next, and where an answer is.
    #[test]
    fn questions_come_with_their_answers_one_after_the_other() {
        let mut evs = vec![
            ev(1.0, "h1", "agent_start", json!({"label": "lane"})),
            st(2.0, "h1", "ask: Which API? | options: v1; v2 | guess: v2"),
            st(3.0, MAIN, "artifact pick: a=/x/a.png b=/x/b.png \"which?\"\nask: Which header?"),
        ];
        let at = |evs: &[Event], now: f64| build(&Session::from_events("s", evs), &ViewState { now, ..Default::default() });
        let vm = at(&evs, 4.0);
        let rows = |a: &Ask| a.answers.iter().map(|x| (x.text.clone(), x.guess)).collect::<Vec<_>>();
        let of = |vm: &ViewModel| vm.asks.iter().map(|a| (a.by.clone(), a.since, a.answered)).collect::<Vec<_>>();
        assert_eq!(of(&vm), [("h1".to_string(), 2.0, false), (MAIN.to_string(), 3.0, false)]);
        assert_eq!(rows(&vm.asks[0]), [("v1".to_string(), false), ("v2".to_string(), true)]);
        assert_eq!(rows(&vm.asks[1]), [("a (/x/a.png)".to_string(), false), ("b (/x/b.png)".to_string(), false)]);
        assert_eq!((vm.ask.unwrap().more, vm.asks[0].place.as_str(), vm.asks[0].way.as_str()), (1, "here", "it gets this at its next step"));
        // answered: the next one comes first, and this one says where the answer is
        evs.push(ev(5.0, "h1", "message", json!({"id": "m", "text": "v1", "answers": {"question": "Which API?", "since": 2.0}})));
        let vm = at(&evs, 6.0);
        assert_eq!(of(&vm), [(MAIN.to_string(), 3.0, false), ("h1".to_string(), 2.0, true)]);
        assert_eq!((vm.ask.unwrap().more, vm.asks[1].reply.as_ref().unwrap().state.as_str()), (0, "waiting"));
        assert!(!vm.agents[0].asks, "nor does its row ask any longer");
        evs.extend([ev(7.0, "h1", "message_read", json!({"id": "m"})), st(8.0, "h1", "doing: x")]);
        assert_eq!(at(&evs, 9.0).asks[1].reply.as_ref().unwrap().state, "picked_up");
        evs.push(st(10.0, "h1", "ask: -"));
        assert_eq!(at(&evs, 11.0).asks.len(), 1);
        // a set made long before is about something else
        evs.push(st(900.0, MAIN, "ask: Which port?"));
        assert!(at(&evs, 901.0).asks[0].answers.is_empty());
        // where the hooks are too old the user answers in the chat, and nowhere after the end
        let place = |deaf, over| build(&Session::from_events("s", &evs), &ViewState { now: 901.0, deaf, over, ..Default::default() }).ask.unwrap().place;
        assert_eq!((place(true, false).as_str(), place(true, true).as_str()), ("chat", ""));
    }

    #[test]
    fn a_page_puts_its_own_agents_question_first() {
        let evs = [st(1.0, MAIN, "ask: Merge?"), ev(1.0, "h1", "agent_start", json!({"label": "lane"})), st(2.0, "h1", "ask: Which API?")];
        let vm = build(&Session::from_events("s", &evs), &ViewState { now: 3.0, agent: Some("h1".into()), ..Default::default() });
        assert_eq!(vm.asks.iter().map(|a| (a.question.as_str(), a.who.as_str())).collect::<Vec<_>>(), [("Which API?", ""), ("Merge?", "main session")]);
    }

    #[test]
    fn a_helpers_ask_reaches_the_band() {
        let s = Session::from_events("s", &[ev(1.0, "h1", "agent_start", json!({"label": "lane"})), st(2.0, "h1", "ask: Which API? | guess: v2")]);
        let vm = build(&s, &ViewState { now: 3.0, ..Default::default() });
        let a = vm.ask.unwrap();
        assert_eq!((a.question.as_str(), a.who.as_str()), ("Which API?", "lane"));
    }

    #[test]
    fn the_age_of_the_words_shows_when_they_may_be_behind() {
        let old = |step: Option<f64>, now: f64| {
            let mut all = vec![st(100.0, MAIN, "doing: x")];
            all.extend(step.map(|t| ev(t, MAIN, "command", json!({"summary": "ls"}))));
            at(&Session::from_events("s", &all), now).header.words_old_s
        };
        assert_eq!(old(Some(200.0), 220.0), None, "2 min");
        assert_eq!(old(Some(200.0), 820.0), Some(720.0));
        assert_eq!((old(None, 820.0), old(Some(90.0), 820.0)), (None, None), "it did nothing since");
    }

    #[test]
    fn a_step_far_slower_than_usual_says_so() {
        let ran = |n: usize| -> Vec<Event> {
            let took = [30.0, 40.0, 100.0];
            (0..n).flat_map(|i| {
                let (id, t) = (format!("t{i}"), 200.0 * i as f64);
                // the third one was a helper's
                let who = if i == 2 { "h1" } else { MAIN };
                [ev(t, who, "command_start", json!({"id": id, "summary": "cargo test"})), ev(t + took[i], who, "command", json!({"id": id, "summary": "cargo test"}))]
            }).collect()
        };
        let slow = |n: usize, running: f64| {
            let mut all = ran(n);
            all.push(ev(1000.0, MAIN, "command_start", json!({"id": "now", "summary": "cargo test"})));
            let vm = at(&Session::from_events("s", &all), 1000.0 + running);
            assert_eq!(vm.running.as_ref().unwrap().usual_s, vm.steps[0].usual_s);
            vm.steps[0].usual_s
        };
        assert_eq!(slow(3, 240.0), Some(40.0), "the median");
        assert_eq!(slow(3, 110.0), None, "not yet three times that");
        assert_eq!(slow(2, 240.0), None, "too little to go by");
        let quick: Vec<Event> = (0..3).flat_map(|i| [ev(i as f64 * 9.0, MAIN, "command_start", json!({"id": i, "summary": "ls"})), ev(i as f64 * 9.0 + 0.2, MAIN, "command", json!({"id": i, "summary": "ls"}))]).collect();
        let s = Session::from_events("s", &[&quick[..], &[ev(100.0, MAIN, "command_start", json!({"id": "x", "summary": "ls"}))]].concat());
        assert_eq!((at(&s, 150.0).steps[0].usual_s, at(&s, 170.0).steps[0].usual_s), (None, Some(1.0)), "under a minute it is not worth a word");
    }

    #[test]
    fn a_few_artifacts_are_current() {
        let doc = |ts: f64, name: &str| st(ts, MAIN, &format!("artifact: /p/{name}.md"));
        let all = [doc(1.0, "old"), doc(2.0, "older"), doc(5000.0, "recent"), st(3.0, MAIN, "pin: artifact old")];
        let current = |evs: &[Event], seen: f64| -> Vec<String> {
            let vm = build(&Session::from_events("s", evs), &ViewState { now: 6000.0, seen_at: Some(seen), ..Default::default() });
            vm.artifacts.iter().filter(|g| g.current).map(|g| g.name.clone()).collect()
        };
        assert_eq!(current(&all[..3], 5500.0), ["recent.md"]);
        assert_eq!(current(&all[..2], 5500.0), [""; 0]);
        assert_eq!(current(&all[..1], 5500.0), ["old.md"], "one alone keeps its row");
        // what is new goes before what is only recent; three at most
        let many: Vec<Event> = (0..9).map(|i| doc(5000.0 + i as f64, &format!("d{i}"))).collect();
        assert_eq!(current(&many, 5000.5).len(), 3);
        assert_eq!(current(&many, 5007.5), ["d8.md", "d7.md", "d6.md"]);
    }

    /// A helper is asked whether it may run a command, while the main agent's turn ends.
    fn prompted_at_10(more: &[Event]) -> Session {
        let mut all = vec![
            ev(0.0, MAIN, "prompt", json!({})),
            st(1.0, MAIN, "doing: Splitting the work"),
            ev(2.0, "h1", "agent_start", json!({"label": "search lane"})),
            ev(9.9, "h1", "command_start", json!({"id": "t1", "summary": "Delete the build folder"})),
            ev(10.0, "h1", "waiting", json!({"tool": "Bash", "summary": "Delete the build folder", "cmd": "rm -rf build"})),
            ev(10.3, MAIN, "turn_end", json!({})),
        ];
        all.extend_from_slice(more);
        Session::from_events("s", &all)
    }
    fn at(s: &Session, now: f64) -> ViewModel {
        build(s, &ViewState { now, ..Default::default() })
    }

    #[test]
    fn a_real_prompt_needs_the_user() {
        let s = prompted_at_10(&[]);
        assert_eq!(at(&s, 11.0).ask, None, "one answered at once is no news");
        let vm = at(&s, 13.0);
        let a = vm.ask.as_ref().unwrap();
        assert_eq!((a.who.as_str(), a.question.as_str(), a.age_s, a.prompt), ("search lane", "wants to run: Delete the build folder", Some(3.0), true));
        assert_eq!(vm.header.state, "waiting_on_you");
        let row = &vm.agents[0];
        assert_eq!((row.asks, row.state.as_str(), row.detail.as_str()), (true, "waiting", "wants to run: Delete the build folder"));
        assert_eq!(row.steps[0].state, "waiting", "its clock stands still");
        assert_eq!(at(&s, 1000.0).header.quiet_s, None, "it is not quiet, it waits");
    }

    #[test]
    fn a_prompt_is_over_when_its_agent_goes_on() {
        let up = |e: Event| at(&prompted_at_10(&[e]), 60.0).ask.is_some();
        assert!(!up(ev(15.0, "h1", "command", json!({"id": "t1", "summary": "Delete the build folder"}))));
        assert!(!up(ev(15.0, "h1", "command", json!({"tool": "Read", "summary": "Read a.rs"}))));
        assert!(!up(ev(31.0, "h1", "command_start", json!({"id": "t2", "summary": "Another way"}))), "it was turned down");
        assert!(!up(ev(15.0, "h1", "agent_stop", json!({}))));
        assert!(!up(ev(15.0, MAIN, "prompt", json!({}))));
        // others go on
        assert!(up(ev(15.0, MAIN, "command", json!({"summary": "ls"}))));
        assert!(up(ev(15.0, "h2", "status", json!({"set": {"doing": "x"}}))));
        assert!(up(ev(15.0, MAIN, "prompt", json!({"auto": true}))));
        // a message for it, or a request for its status, is no sign of it
        assert!(up(ev(15.0, "h1", "message", json!({"id": "m", "text": "hi"}))));
    }

    /// Calls sent together: one that needs no yes ends while the other's prompt stands.
    #[test]
    fn a_call_under_way_ends_and_the_prompt_stands() {
        let up = |e: Event| at(&prompted_at_10(&[e]), 60.0).ask.is_some();
        assert!(up(ev(15.0, "h1", "command", json!({"tool": "WebFetch", "summary": "WebFetch x", "took": 6.0}))));
        assert!(up(ev(10.2, "h1", "command_start", json!({"id": "t2", "summary": "Another"}))));
        assert!(!up(ev(15.0, "h1", "command", json!({"tool": "WebFetch", "summary": "WebFetch x", "took": 2.0}))));
    }

    #[test]
    fn a_prompt_answered_without_an_event_is_over() {
        let s = prompted_at_10(&[]);
        let vm = build(&s, &ViewState { now: 60.0, answered: vec![crate::prompts::Answer { agent: "h1".into(), ts: 10.0, declined: false }], ..Default::default() });
        assert!(vm.ask.is_none() && vm.agents[0].steps[0].state == "running");
        // turned down with Esc: the turn is over, and the call never ran
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), ev(9.0, MAIN, "command_start", json!({"id": "t", "summary": "Push"})), ev(9.1, MAIN, "waiting", json!({"tool": "Bash", "summary": "Push"}))]);
        let vm = build(&s, &ViewState { now: 12.0, answered: vec![crate::prompts::Answer { agent: MAIN.into(), ts: 9.1, declined: true }], ..Default::default() });
        assert!(vm.steps.is_empty() && vm.running.is_none(), "{:?}", vm.steps);
        assert_eq!((vm.header.state.as_str(), vm.header.alive), ("your_turn", false));
    }

    #[test]
    fn the_oldest_question_comes_first_and_the_rest_are_counted() {
        let s = prompted_at_10(&[st(12.0, MAIN, "ask: Merge?"), ev(13.0, MAIN, "waiting", json!({"tool": "AskUserQuestion", "summary": "AskUserQuestion", "question": "Which fruit?"}))]);
        let a = at(&s, 60.0).ask.unwrap();
        assert_eq!((a.who.as_str(), a.more, a.age_s), ("search lane", 2, Some(50.0)));
        // on another agent's page it is named too, and that page's header is its own
        let page = build(&s, &ViewState { now: 60.0, agent: Some("h1".into()), ..Default::default() });
        assert_eq!((page.ask.unwrap().who.as_str(), page.header.state.as_str()), ("", "waiting_on_you"));
        assert_eq!(page.looking.unwrap().log.iter().find(|r| r.text == "Delete the build folder").unwrap().kind, "waiting");
        // the user's reply may have answered the posted one; what stands comes first
        let s = Session::from_events("s", &[st(1.0, MAIN, "ask: Merge?"), ev(2.0, MAIN, "prompt", json!({})), ev(3.0, MAIN, "waiting", json!({"tool": "AskUserQuestion", "question": "Which fruit?"}))]);
        assert_eq!(at(&s, 60.0).ask.unwrap().question, "Which fruit?");
    }

    /// A notification names no agent: it is over when any goes on.
    #[test]
    fn a_prompt_nobody_is_named_for_ends_with_the_next_event() {
        let first = [ev(1.0, "h1", "agent_start", json!({"label": "lane"})), ev(2.0, MAIN, "waiting", json!({"summary": "Claude needs your permission"}))];
        let s = Session::from_events("s", &first);
        assert_eq!(at(&s, 9.0).ask.unwrap().question, "Claude needs your permission");
        let s = Session::from_events("s", &[&first[..], &[ev(5.0, "h1", "command", json!({"summary": "curl"}))]].concat());
        assert_eq!(at(&s, 9.0).ask, None);
    }

    #[test]
    fn a_silent_helper_is_told_from_a_busy_one() {
        let started = |id: &str, label: &str| ev(1.0, id, "agent_start", json!({"label": label}));
        let mut all = vec![ev(0.0, MAIN, "prompt", json!({})), started("h1", "busy lane"), started("h2", "search lane"), started("h3", "build lane"), started("h4", "waiting lane")];
        all.extend([
            ev(2.0, "h3", "command_start", json!({"id": "t", "summary": "cargo build"})),
            st(3.0, "h4", "waits_on: busy lane"),
            ev(40.0, "h2", "command", json!({"summary": "ls"})),
            ev(397.0, "h1", "command", json!({"summary": "ls"})),
        ]);
        let vm = at(&Session::from_events("s", &all), 400.0);
        let quiet: Vec<(&str, Option<f64>)> = vm.agents.iter().filter(|a| a.quiet_s.is_some()).map(|a| (a.name.as_str(), a.quiet_s)).collect();
        assert_eq!(quiet, [("search lane", Some(360.0))]);
        assert_eq!((vm.header.quiet_helpers, vm.header.quiet_who.as_str(), vm.header.quiet_s), (1, "search lane", None));
        // with a helper of its own at work it has a reason to be silent
        let kid = [started("k", "kid"), ev(2.0, "k", "agent_label", json!({"label": "kid", "parent": "h2"})), ev(399.0, "k", "command", json!({"summary": "ls"}))];
        assert_eq!(at(&Session::from_events("s", &[&all[..], &kid[..]].concat()), 400.0).header.quiet_helpers, 0);
        // the main agent's own long command is no silence either
        let s = Session::from_events("s", &[ev(0.0, MAIN, "prompt", json!({})), ev(2.0, MAIN, "command_start", json!({"id": "t", "summary": "cargo build"}))]);
        assert_eq!(at(&s, 400.0).header.quiet_s, None);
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

    /// Two helpers at work beside the main agent, each with pictures of its own.
    fn makers() -> Vec<Event> {
        let made = |ts: f64, agent: &str, kind: &str, target: &str, group: Option<&str>| ev(ts, agent, "artifact", json!({"kind": kind, "target": target, "group": group}));
        vec![
            ev(0.0, MAIN, "prompt", json!({})),
            ev(0.1, "h1", "agent_start", json!({"label": "Check the fulls"})),
            ev(0.2, "h2", "agent_start", json!({"label": "Graph layouts"})),
            made(1.0, MAIN, "doc", "/w/plan.md", None),
            made(2.0, "h1", "picture", "/tmp/s/a.png", Some("pictures in s")),
            made(2.0, "h1", "picture", "/tmp/s/b.png", Some("pictures in s")),
            made(2.5, MAIN, "picture", "/tmp/s/mine.png", Some("pictures in s")),
            made(2.6, MAIN, "picture", "/tmp/s/final.png", Some("pictures in s")),
            made(3.0, MAIN, "sent", "/tmp/s/final.png", None),
            st(4.0, "h2", "artifact: /tmp/g/map.png — the graph so far"),
            ev(5.0, MAIN, "artifact", json!({"kind": "commit", "name": "Icon", "target": "f00ba7"})),
            made(6.0, "h2", "picture", "/tmp/g/try.png", None),
            made(7.0, MAIN, "picture", "/tmp/i/four.png", None),
            made(8.0, "h1", "doc", "/tmp/s/notes.md", None),
        ]
    }

    #[test]
    fn what_was_made_for_the_user_comes_first() {
        let mut evs = makers();
        let rows = |evs: &[Event], agent: Option<&str>| build(&Session::from_events("s", evs), &ViewState { now: 60.0, agent: agent.map(str::to_string), ..Default::default() }).artifacts;
        let names = |rows: &[ArtifactGroupRow]| rows.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        let got = rows(&evs, None);
        // for them or to last, then the temporary, each newest first; the helpers' own checks fold
        assert_eq!(names(&got), ["Icon", "map.png", "final.png", "plan.md", "notes.md", "four.png", "pictures in s", "scratch"]);
        let last = got.last().unwrap();
        assert!(last.scratch && last.temporary && !last.new && !last.asked, "{last:?}");
        assert_eq!(last.who, "2 helpers");
        assert_eq!(last.items.iter().map(|i| (i.name.as_str(), i.who.as_str())).collect::<Vec<_>>(), [("try.png", "Graph layouts"), ("b.png", "Check the fulls"), ("a.png", "Check the fulls")], "newest first");
        assert!(got[..7].iter().all(|g| !g.scratch));
        assert_eq!(got[6].items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["mine.png"], "the main agent's stay");
        // one alone is a row like any other, at the end
        let one: Vec<Event> = evs.iter().filter(|e| e.data["group"] != "pictures in s").cloned().collect();
        assert_eq!(names(&rows(&one, None)), ["Icon", "map.png", "final.png", "plan.md", "notes.md", "four.png", "try.png"]);
        // on its own page a helper's are all there is
        assert_eq!(names(&rows(&evs, Some("h1"))), ["notes.md", "pictures in s"]);
        // a set to choose from, while the question is up, before anything newer
        evs.push(st(9.0, MAIN, "artifact pick: a=/x/a.png b=/x/b.png \"which?\"\nask: A or B?"));
        evs.push(ev(10.0, MAIN, "artifact", json!({"kind": "commit", "name": "Later", "target": "beef"})));
        assert_eq!(names(&rows(&evs, None))[..3], ["pick", "Later", "Icon"]);
    }

    /// The files a helper asked to have counted (`count:`), as the main agent's.
    #[test]
    fn a_helpers_files_are_counted_live_too() {
        let s = Session::from_events("s", &[st(0.0, MAIN, "doing: x"), ev(1.0, "h1", "agent_start", json!({"label": "Downloads"})), st(2.0, "h1", "doing: Downloading\nprogress: 3/29 clips | count: c/*.mp4")]);
        let counted = crate::show::Counted { n: 12.0, newest: vec!["snapu".into()], pace: Some(4.0) };
        let v = ViewState { now: 60.0, ..Default::default() }.with_counts([("h1".to_string(), counted)].into());
        let row = build(&s, &v).agents.remove(0).progress.unwrap();
        assert_eq!((row.done, row.total, row.frac), (12.0, Some(29.0), Some(12.0 / 29.0)));
        assert_eq!((row.eta.as_deref(), row.rate.as_deref()), (Some("~4m"), Some("4 clips/min")));
        assert_eq!(build(&s, &v).progress, None, "it isn't the main agent's");
        let page = build(&s, &ViewState { agent: Some("h1".into()), ..v }).progress.unwrap();
        assert_eq!((page.done, page.live, page.newest, page.eta.as_deref()), (12.0, true, vec!["snapu".to_string()], Some("~4m")));
    }

    #[test]
    fn a_helpers_count_and_when_its_steps_were() {
        let mut evs = vec![
            ev(0.0, "h1", "agent_start", json!({"label": "Check"})),
            st(2.0, "h1", "plan: [x] a; [>] b\nprogress: 57/243 tricks"),
            ev(50.0, "h1", "command", json!({"id": "a", "tool": "Bash", "summary": "Look closer", "ok": true})),
            ev(55.0, "h1", "command_start", json!({"id": "b", "summary": "Zoom in"})),
        ];
        let h = |evs: &[Event]| build(&Session::from_events("s", evs), &ViewState { now: 60.0, ..Default::default() }).agents.remove(0);
        let p = h(&evs).progress.unwrap();
        assert_eq!((p.done, p.total, p.unit.as_str(), p.frac.map(|f| (f * 100.0).round())), (57.0, Some(243.0), "tricks", Some(23.0)));
        assert_eq!(h(&evs).steps.iter().map(|s| (s.text.as_str(), s.age_s)).collect::<Vec<_>>(), [("Zoom in", 0.0), ("Look closer", 10.0)]);
        // words, or a number of nothing, are no count
        for no in ["B1 gates, B2 ui smoke committed", "4 commits: one Chromium", "-"] {
            evs[1] = st(2.0, "h1", &format!("progress: {no}"));
            assert_eq!(h(&evs).progress, None, "{no}");
        }
    }

    /// A file with a PNG's header: enough to know its size.
    fn png(dir: &std::path::Path, name: &str) -> String {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend([0, 0, 4, 0, 0, 0, 2, 0, 8, 6, 0, 0, 0]);
        std::fs::write(dir.join(name), b).unwrap();
        dir.join(name).to_string_lossy().into()
    }

    #[test]
    fn the_picture_being_worked_on() {
        let d = tempfile::tempdir().unwrap();
        for n in ["icon", "old", "frame", "graph", "sent", "a", "b", "map"] {
            png(d.path(), &format!("{n}.png"));
        }
        let path = |n: &str| d.path().join(n).to_string_lossy().into_owned();
        let made = |ts: f64, agent: &str, kind: &str, n: &str| ev(ts, agent, "artifact", json!({"kind": kind, "target": path(n), "temporary": true, "own": true}));
        let base = [ev(0.0, MAIN, "prompt", json!({})), ev(0.1, "h1", "agent_start", json!({"label": "Check"})), ev(0.2, "h2", "agent_start", json!({"label": "Graph"}))];
        // what is drawn of a set to choose from is all of it
        let at = |more: &[Event]| {
            let vm = build(&Session::from_events("s", &[&base[..], more].concat()), &ViewState { now: 2000.0, ..Default::default() });
            let name = |(g, k): (usize, Option<usize>)| k.map_or(vm.artifacts[g].name.clone(), |k| vm.artifacts[g].items[k].name.clone());
            vm.pictures().into_iter().map(name).collect::<Vec<_>>()
        };
        assert!(at(&[]).is_empty());
        // maybe another project's
        assert!(at(&[ev(1990.0, MAIN, "artifact", json!({"kind": "picture", "target": path("icon.png"), "temporary": true}))]).is_empty());
        // the main agent's from a while ago, before what a helper has just checked
        assert_eq!(at(&[made(1600.0, MAIN, "picture", "icon.png"), made(1990.0, "h1", "picture", "frame.png")]), ["icon.png", "frame.png"]);
        // long ago is not now: then whoever's is newest
        assert_eq!(at(&[made(1000.0, MAIN, "picture", "old.png"), made(1900.0, "h2", "picture", "graph.png"), made(1990.0, "h1", "picture", "frame.png")]), ["frame.png", "graph.png", "old.png"]);
        // named or sent for the user counts like the main agent's
        assert_eq!(at(&[made(1500.0, MAIN, "picture", "icon.png"), st(1800.0, "h2", &format!("artifact: {} — the graph", path("map.png"))), made(1990.0, "h1", "picture", "frame.png")]), ["map.png", "icon.png", "frame.png"]);
        assert_eq!(at(&[made(1500.0, MAIN, "sent", "sent.png"), made(1990.0, "h1", "picture", "frame.png")]), ["sent.png", "frame.png"]);
        // a set is one: before anything while its question is up, however old
        let pick = format!("artifact pick: a={} b={} \"which?\"", path("a.png"), path("b.png"));
        assert_eq!(at(&[st(100.0, MAIN, &format!("{pick}\nask: A or B?")), made(1990.0, MAIN, "picture", "icon.png")]), ["pick", "icon.png"]);
        assert_eq!(at(&[st(1500.0, MAIN, &pick), made(1990.0, MAIN, "picture", "icon.png")]), ["icon.png", "pick"]);
        // of a folder's set, one picture at a time; what can't be drawn is left out
        let folder = |n: &str, ts: f64| ev(ts, MAIN, "artifact", json!({"kind": "picture", "target": path(n), "temporary": true, "own": true, "group": "pictures in x"}));
        assert_eq!(at(&[folder("a.png", 1990.0), folder("b.png", 1990.0), folder("gone.png", 1991.0), folder("b.jpg", 1991.0)]), ["b.png", "a.png"]);
        // drawn in a panel already
        let vm = build(&Session::from_events("s", &[&base[..], &[st(1700.0, MAIN, &format!("panel look: image {}", path("icon.png"))), made(1990.0, MAIN, "picture", "icon.png"), made(1980.0, MAIN, "picture", "old.png")]].concat()), &ViewState { now: 2000.0, ..Default::default() });
        assert_eq!(vm.pictures().iter().map(|(g, _)| vm.artifacts[*g].name.as_str()).collect::<Vec<_>>(), ["old.png"]);
    }

    #[test]
    fn the_steps_show_what_it_did_since_it_last_said() {
        let step = |ts: f64, id: &str, tool: &str, what: &str, ok: bool| ev(ts, MAIN, "command", json!({"id": id, "tool": tool, "summary": what, "ok": ok}));
        let start = |ts: f64, id: &str, what: &str| ev(ts, MAIN, "command_start", json!({"id": id, "summary": what}));
        let mut evs = vec![
            ev(0.0, MAIN, "prompt", json!({})),
            start(4.7, "a", "Map the site"),
            step(5.0, "a", "Bash", "Map the site", true),
            st(10.0, MAIN, "doing: Writing cues\nplan:\n- [>] Cues"),
            start(11.0, "b", "Build it"),
            step(48.0, "b", "Bash", "Build it", false),
            step(50.0, "c", "Read", "Read a.rs", true),
            step(51.0, "d", "Read", "Read b.rs", true),
            step(52.0, "e", "ToolSearch", "ToolSearch", true),
            step(53.0, "f", "Bash", "Look again", true),
            step(54.0, "g", "Bash", "Look again", true),
            start(60.0, "h", "Run the tests"),
        ];
        let rows = |evs: &[Event], now: f64| {
            let vm = build(&Session::from_events("s", evs), &ViewState { now, ..Default::default() });
            (vm.steps.into_iter().map(|r| (r.text, r.state, r.took_s, r.before)).collect::<Vec<_>>(), vm.doing_s, vm.doing_steps)
        };
        let row = |t: &str, st: &str, took: Option<f64>, before: bool| (t.to_string(), st.to_string(), took, before);
        let (got, doing_s, n) = rows(&evs, 70.0);
        assert_eq!(
            got,
            [
                row("Run the tests", "running", Some(10.0), false),
                row("Look again ×2", "ok", None, false),
                // files read one after the other are one step; a bare tool name says nothing
                row("Read a.rs, b.rs", "ok", None, false),
                row("Build it", "failed", Some(37.0), false),
                row("Map the site", "ok", None, true),
            ]
        );
        assert_eq!((doing_s, n), (Some(60.0), 6), "every step counts");
        // one just begun is not news yet: most take less than a second
        assert_eq!(rows(&evs, 61.0).0[0].0, "Look again ×2");
        // the turn is over: nothing is being done
        evs.push(ev(80.0, MAIN, "turn_end", json!({})));
        assert_eq!(rows(&evs, 90.0), (vec![], None, 0));
    }

    #[test]
    fn a_running_helper_says_its_sentence_and_its_steps() {
        let evs = [
            ev(1.0, "h1", "agent_start", json!({"label": "lane"})),
            st(5.0, "h1", "doing: Reading the corpus"),
            ev(6.0, "h1", "command", json!({"id": "a", "tool": "Bash", "summary": "Find it", "ok": true})),
            ev(9.0, "h1", "command_start", json!({"id": "b", "summary": "Count words"})),
        ];
        let a = build(&Session::from_events("s", &evs), &ViewState { now: 20.0, ..Default::default() }).agents.remove(0);
        assert_eq!(a.doing.as_deref(), Some("Reading the corpus"));
        assert_eq!(a.steps.iter().map(|r| (r.text.as_str(), r.state.as_str(), r.took_s)).collect::<Vec<_>>(), [("Count words", "running", Some(11.0)), ("Find it", "ok", None)]);
    }

    #[test]
    fn a_plan_item_says_how_long_it_has_been_going() {
        let mut s = Session::from_events("s", &[st(10.0, MAIN, "plan:\n- [>] Map\n- [ ] Cues\n- [ ] Ship")]);
        s.apply(&st(100.0, MAIN, "done: Map\nstart: Cues"));
        let p = build(&s, &ViewState { now: 160.0, ..Default::default() }).plan.unwrap();
        assert_eq!(p.items.iter().map(|i| i.since_s).collect::<Vec<_>>(), [Some(60.0), Some(60.0), None], "done, going, to do");
    }

    /// Posts far apart still say how fast it goes: the user's own session, 193 then 317 of
    /// 568, 12 minutes apart.
    #[test]
    fn a_finish_time_from_posts_far_apart() {
        let mut s = Session::from_events("s", &[st(0.0, MAIN, "progress: 193/568 tricks with cues")]);
        s.apply(&st(720.0, MAIN, "progress: 317/568 tricks with cues"));
        let at = |now: f64| build(&s, &ViewState { now, ..Default::default() }).progress.map(|p| (p.eta, p.rate)).unwrap();
        // 251 left at 10.3 a minute is 24 minutes from the last post
        assert_eq!(at(720.0), (Some("~24m".into()), Some("10.3 tricks/min".into())));
        // slower than one a minute, it is said by the hour
        let slow: Vec<Event> = [(0.0, 73), (2400.0, 74), (4800.0, 75)].iter().map(|(t, n)| st(*t, MAIN, &format!("progress: {n}/78 runs"))).collect();
        let p = build(&Session::from_events("s", &slow), &ViewState { now: 4800.0, ..Default::default() }).progress.unwrap();
        assert_eq!((p.eta, p.rate), (Some("~2h00".into()), Some("1.5 runs/h".into())));
        assert_eq!(at(1020.0).0, Some("~19m".into()), "five minutes on");
        // past its time: it says nothing rather than something wrong
        assert_eq!(at(2400.0).0, None);
    }

    #[test]
    fn a_live_count_finishes_at_the_pace_its_files_are_made() {
        let s = Session::from_events("s", &[st(0.0, MAIN, "progress: 0/563 clips | count: c/*.mp4")]);
        let at = |pace: Option<f64>| {
            let v = ViewState { now: 60.0, count: Some(51.0), pace, ..Default::default() };
            build(&s, &v).progress.map(|p| (p.eta, p.rate)).unwrap()
        };
        assert_eq!(at(Some(42.0)), (Some("~12m".into()), Some("42 clips/min".into())));
        assert_eq!(at(None), (None, None));
    }

    /// How long and how fast, as the pane shows them at `now`, of posts by the main agent and,
    /// the same, by a helper.
    fn pace_of(posts: &[(f64, &str)], now: f64) -> (Option<String>, Option<String>) {
        let of = |agent: &str| {
            let evs: Vec<Event> = [ev(0.0, "h1", "agent_start", json!({}))].into_iter().chain(posts.iter().map(|(ts, text)| st(*ts, agent, &format!("progress: {text}")))).collect();
            let vm = build(&Session::from_events("s", &evs), &ViewState { now, ..Default::default() });
            let p = if agent == MAIN { vm.progress } else { vm.agents[0].progress.clone() }.unwrap();
            (p.eta, p.rate)
        };
        let (main, helper) = (of(MAIN), of("h1"));
        assert_eq!(main, helper, "a helper's bar says what the main agent's does");
        main
    }
    fn says(eta: &str, rate: &str) -> (Option<String>, Option<String>) {
        let some = |t: &str| Some(t.to_string()).filter(|t| !t.is_empty());
        (some(eta), some(rate))
    }

    #[test]
    fn a_posted_time_left_counts_down() {
        let eta = |eta: &str, now: f64| pace_of(&[(0.0, &format!("12/29 videos | eta: {eta}"))], now).0.unwrap_or_default();
        assert_eq!((eta("12m", 0.2), eta("12m", 180.4), eta("12m", 700.0)), ("~12m".into(), "~9m".into(), "~20s".into()));
        assert_eq!((eta("~3h 44m", 0.2), eta("3h 44m", 7200.0), eta("30h", 3600.0)), ("~3h44".into(), "~1h44".into(), "~29h".into()));
        // past its time: it says nothing rather than something wrong
        assert_eq!(eta("12m", 721.0), "");
        // a clock time and other words stand as they are
        assert_eq!((eta("23:41", 600.0), eta("after the last run", 600.0)), ("23:41".into(), "after the last run".into()));
    }

    #[test]
    fn of_how_fast_and_how_long_one_gives_the_other() {
        for rate in ["4 videos/min", "4/min", "15 s a video", "15 s/video"] {
            let posted = format!("12/29 videos | rate: {rate}");
            assert_eq!(pace_of(&[(0.0, &posted)], 0.2), says("~4m", rate));
            assert_eq!(pace_of(&[(0.0, &posted)], 120.0), says("~2m", rate), "it counts on from the post");
        }
        assert_eq!(pace_of(&[(0.0, "12/29 videos | rate: 4 MB/s")], 0.2), says("", "4 MB/s"), "that is no count of videos");
        assert_eq!(pace_of(&[(0.0, "4/559 videos | eta: 3h 44m")], 600.0), says("~3h34", "2.5 videos/min"));
        assert_eq!(pace_of(&[(0.0, "66/78 runs | eta: 10h")], 0.2), says("~10h00", "1.2 runs/h"));
        assert_eq!(pace_of(&[(0.0, "12/29 videos | eta: 23:41")], 0.2), says("23:41", ""));
        // what is posted stands, and goes together; what is not is measured, if it can be
        let posts = |last: &'static str| [(0.0, "10/100 files"), (60.0, last)];
        assert_eq!(pace_of(&posts("20/100 files | rate: 20 files/min"), 60.2), says("~4m", "20 files/min"));
        assert_eq!(pace_of(&posts("20/100 files | eta: 5m"), 60.2), says("~5m", "10 files/min"));
        assert_eq!(pace_of(&posts("20/100 files | rate: 40 MB/s"), 60.2), says("~8m", "40 MB/s"));
        // all done: neither
        assert_eq!(pace_of(&[(0.0, "29/29 videos | rate: 4/min | eta: 1m")], 0.2), says("", ""));
    }

    #[test]
    fn a_time_left_that_is_not_known_says_so_until_it_can_be_measured() {
        assert_eq!(pace_of(&[(0.0, "0/29 videos | eta: unknown")], 600.0), says(NOT_KNOWN, ""));
        assert_eq!(pace_of(&[(0.0, "0/29 videos | eta: unknown"), (60.0, "4/29 videos | eta: unknown")], 60.2), says("~6m", "4 videos/min"));
        assert_eq!(pace_of(&[(0.0, "29/29 videos | eta: unknown")], 0.2), says("", ""));
        assert_eq!(pace_of(&[(0.0, "0/29 videos")], 0.2), says("", ""), "not said, not shown");
    }

    /// `309/561 fully cleaned` goes at so many cleaned a minute, not at so many fully.
    #[test]
    fn a_rate_names_what_is_counted() {
        for (unit, word) in [("fully cleaned", "cleaned"), ("release checks", "checks"), ("last lessons", "lessons"), ("clips ready", "clips"), ("parts of version 1.2", "parts"), ("cleaned", "cleaned")] {
            assert_eq!(pace_of(&[(0.0, &format!("309/561 {unit} | eta: 25m"))], 0.2), says("~25m", &format!("10.1 {word}/min")));
        }
        assert_eq!(pace_of(&[(0.0, "2/4 | eta: 1m")], 0.2), says("~59s", "2/min"));
    }

    /// The main agent, a helper it started, and a helper of that one's.
    fn team() -> Vec<Event> {
        vec![
            ev(0.0, MAIN, "prompt", json!({})),
            st(1.0, MAIN, "goal: Ship it\ndoing: Coordinating\nask: Merge?\nprogress: 1/9 files\nplan:\n- [>] Search"),
            ev(2.0, "h1", "agent_start", json!({"agent_type": "general-purpose"})),
            ev(2.0, "h1", "agent_label", json!({"label": "search lane", "parent": MAIN, "task": "Find the corpus.\nThen index it."})),
            st(5.0, "h1", "doing: Reading the corpus\nplan:\n- [x] Find it\n- [>] Read it"),
            ev(10.0, "h1", "command_start", json!({"id": "a", "summary": "Fetch it"})),
            ev(47.0, "h1", "command", json!({"id": "a", "summary": "Fetch it", "ok": true, "tool": "Bash"})),
            ev(50.0, "h1", "command", json!({"id": "b", "summary": "Parse it", "ok": false, "error": "Exit code 1\n\nbad header", "tool": "Bash"})),
            st(55.0, "h1", "note: 3 files"),
            ev(56.0, "h2", "agent_start", json!({})),
            ev(56.0, "h2", "agent_label", json!({"label": "index the corpus", "parent": "h1"})),
            ev(60.0, "h2", "agent_stop", json!({"result": "12 shards", "report": "12 shards\nin 4 s"})),
            ev(70.0, "h1", "command_start", json!({"id": "c", "summary": "Count words"})),
        ]
    }
    fn look(evs: &[Event], id: &str, now: f64) -> ViewModel {
        build(&Session::from_events("s", evs), &ViewState { now, agent: Some(id.into()), count: Some(5.0), ..Default::default() })
    }

    #[test]
    fn an_agents_page_is_the_pane_as_that_agent_has_it() {
        let vm = look(&team(), "h1", 100.0);
        assert_eq!((vm.goal.as_deref(), vm.doing.as_ref().map(|d| d.text.as_str())), (None, Some("Reading the corpus")));
        assert_eq!(vm.plan.as_ref().map(|p| (p.done, p.total)), Some((1, 2)));
        assert_eq!(vm.running.as_ref().map(|c| c.summary.as_str()), Some("Count words"));
        assert_eq!(vm.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["index the corpus"]);
        assert!(vm.progress.is_none(), "the live count is the main agent's");
        assert_eq!(vm.ask.as_ref().map(|a| a.question.as_str()), Some("Merge?"), "a question shows on every page");
        let l = vm.looking.unwrap();
        assert_eq!((l.id.as_str(), l.name.as_str(), l.by.as_str(), l.running, l.steps, l.failed), ("h1", "search lane", "main", true, 2, 1));
        // the main agent's page: the pane, and what the main agent itself did
        let vm = look(&team(), MAIN, 100.0);
        assert_eq!((vm.goal.as_deref(), vm.agents.len(), vm.progress.as_ref().map(|p| p.done)), (Some("Ship it"), 2, Some(5.0)));
        assert!(vm.looking.unwrap().log.iter().all(|r| r.kind != "step"));
        // no such agent: the pane as ever
        let vm = look(&team(), "nobody", 100.0);
        assert!(vm.looking.is_none() && vm.goal.is_some());
    }

    #[test]
    fn an_agents_log_is_all_it_did_newest_first() {
        let rows = |vm: ViewModel| vm.looking.unwrap().log.into_iter().map(|r| (r.kind, r.text, r.took_s, r.more)).collect::<Vec<_>>();
        let row = |k: &str, t: &str, took: Option<f64>, more: Option<&str>| (k.to_string(), t.to_string(), took, more.map(str::to_string));
        let started = [
            row("result", "index the corpus: 12 shards", None, None),
            row("note", "3 files", None, None),
            row("failure", "Parse it", None, Some("bad header")),
            row("step", "Fetch it", Some(37.0), None),
            row("plan_done", "Find it", None, None),
            row("task", "Find the corpus.\nThen index it.", None, None),
        ];
        assert_eq!(rows(look(&team(), "h1", 100.0)), [vec![row("running", "Count words", Some(30.0), None)], started.to_vec()].concat());
        // finished: its whole report first
        let mut evs = team();
        evs.push(ev(80.0, "h1", "agent_stop", json!({"result": "All read", "report": "# Done\n\nAll read"})));
        assert_eq!(rows(look(&evs, "h1", 100.0)), [vec![row("report", "# Done\n\nAll read", None, None)], started.to_vec()].concat());
        // steps the model no longer keeps are counted, not passed over
        let many: Vec<Event> = (0..450).map(|i| ev(i as f64, MAIN, "command", json!({"summary": format!("s{i}"), "ok": true}))).collect();
        let log = rows(look(&many, MAIN, 500.0));
        assert_eq!((log.len(), &log[0].1[..], &log[400].0[..], &log[400].1[..]), (401, "s449", "gone", "50 earlier steps not kept"));
    }

    #[test]
    fn files_read_one_after_the_other_are_one_row_of_the_log() {
        let cmd = |ts: f64, tool: &str, what: &str, ok: bool| ev(ts, MAIN, "command", json!({"summary": what, "ok": ok, "tool": tool}));
        let evs = [
            cmd(1.0, "Read", "Read a.rs", true),
            cmd(2.0, "Read", "Read b.rs", true),
            cmd(3.0, "Read", "Read a.rs", true),
            cmd(4.0, "Edit", "Edit a.rs", true),
            // what a command is described as is no tool's name
            cmd(5.0, "Bash", "Read the glossary", true),
            cmd(6.0, "Read", "Read c.rs", true),
            ev(7.0, MAIN, "status", serde_json::to_value(crate::format::parse("note: halfway")).unwrap()),
            cmd(8.0, "Read", "Read d.rs", true),
            cmd(9.0, "Read", "Read e.rs", false),
        ];
        let log = look(&evs, MAIN, 10.0).looking.unwrap().log;
        let rows: Vec<(&str, f64)> = log.iter().map(|r| (r.text.as_str(), r.age_s)).collect();
        assert_eq!(rows, [("Read e.rs", 1.0), ("Read d.rs", 2.0), ("halfway", 3.0), ("Read c.rs", 4.0), ("Read the glossary", 5.0), ("Edit a.rs", 6.0), ("Read b.rs, a.rs ×2", 7.0)]);
    }

    /// Clicks and the cursor name an agent by its place here, so the place must last.
    #[test]
    fn everyone_keeps_the_place_they_came_in() {
        let names = |evs: &[Event]| look(evs, "h1", 100.0).everyone.into_iter().map(|w| (w.name, w.running)).collect::<Vec<_>>();
        let mut evs = team();
        let name = |n: &str, r: bool| (n.to_string(), r);
        assert_eq!(names(&evs), [name("main session", true), name("search lane", true), name("index the corpus", false)]);
        evs.push(ev(80.0, "h1", "agent_stop", json!({})));
        evs.push(ev(90.0, "h3", "agent_start", json!({"agent_type": "Explore"})));
        assert_eq!(names(&evs), [name("main session", true), name("search lane", false), name("index the corpus", false), name("Explore", true)]);
    }

    #[test]
    fn the_pages_go_from_those_at_work_to_those_long_finished() {
        let mut evs = team();
        let start = |ts: f64, id: &str| ev(ts, id, "agent_start", json!({"agent_type": id}));
        // h4 came after h3 and finished before it; `side` is one of Claude Code's own
        evs.extend([start(61.0, "h3"), start(62.0, "h4"), start(63.0, "h5"), ev(64.0, "h4", "agent_stop", json!({})), ev(65.0, "h3", "agent_stop", json!({})), ev(66.0, "side", "agent_stop", json!({}))]);
        let vm = look(&evs, "h4", 100.0);
        let order: Vec<&str> = vm.pages().into_iter().map(|i| vm.everyone[i].id.as_str()).collect();
        assert_eq!(order, ["main", "h1", "h5", "h3", "h4", "h2"]);
    }

    #[test]
    fn a_message_says_where_it_is() {
        let says = |more: &[Event], to: &str, now: f64| {
            let evs = [team(), more.to_vec()].concat();
            let m = look(&evs, to, now).looking.unwrap().message.unwrap();
            (m.state, m.says)
        };
        let is = |state: &str, says: &str| (state.to_string(), says.to_string());
        let sent = |ts: f64, to: &str| ev(ts, to, "message", json!({"id": "m", "text": "Skip it"}));
        let read = |ts: f64, by: &str| ev(ts, by, "message_read", json!({"id": "m"}));
        assert_eq!(says(&[sent(80.0, "h1")], "h1", 90.0), is("waiting", "waiting for its next step"));
        // handed over by a hook, and then a sign that it was read: anything begun after that
        let step = |began: f64, ts: f64, who: &str| [ev(began, who, "command_start", json!({"id": "s", "summary": "x"})), ev(ts, who, "command", json!({"id": "s", "summary": "x", "ok": true}))];
        let handed = [sent(80.0, "h1"), read(85.0, "h1")];
        assert_eq!(says(&handed, "h1", 90.0), is("handed", "handed over 5s ago, no step since"));
        assert_eq!(says(&[&handed[..], &step(84.0, 87.0, "h1")].concat(), "h1", 90.0).0, "handed", "a step made beside the one that brought it");
        assert_eq!(says(&[&handed[..], &step(86.0, 87.0, "h1")].concat(), "h1", 90.0), is("picked_up", "picked up 5s ago"));
        // a wake that did not come through leaves no turn behind
        let woken = [ev(75.0, MAIN, "turn_end", json!({})), sent(80.0, MAIN), read(80.5, MAIN)];
        assert_eq!(says(&woken, MAIN, 90.0).0, "handed");
        assert_eq!(says(&[&woken[..], &[ev(80.6, MAIN, "prompt", json!({"auto": true}))]].concat(), MAIN, 90.0).0, "picked_up");
        assert_eq!(says(&[sent(80.0, "h1"), ev(81.0, "h1", "agent_stop", json!({}))], "h1", 90.0), is("unread", "not read: it finished first"));
        // to the main agent, idle
        assert_eq!(says(&[ev(75.0, MAIN, "turn_end", json!({})), sent(80.0, MAIN)], MAIN, 90.0), is("waiting", "waiting: it is idle, and this wakes it"));
        // through the main agent, to a helper that finished
        let pass = ev(80.0, MAIN, "message", json!({"id": "m", "text": "Skip it", "pass_to": {"id": "h2", "name": "index the corpus"}}));
        assert_eq!(says(std::slice::from_ref(&pass), "h2", 90.0), is("waiting", "waiting for the main agent, which passes it on"));
        assert_eq!(says(&[pass.clone(), read(82.0, MAIN)], "h2", 90.0).0, "handed");
        let steps = step(83.0, 83.5, MAIN);
        assert_eq!(says(&[&[pass.clone(), read(82.0, MAIN)], &steps[..]].concat(), "h2", 90.0), is("with_main", "the main agent has it, and may pass it on"));
        assert_eq!(says(&[&[pass, read(82.0, MAIN)], &steps[..], &[ev(84.0, "h2", "agent_start", json!({}))]].concat(), "h2", 90.0), is("passed_on", "passed on: it started again 6s ago"));
        // one that its helper did not read in time, typed long before the main agent has it
        let late = [sent(65.0, "h1"), ev(85.0, "h1", "agent_stop", json!({})), ev(86.0, MAIN, "turn_end", json!({})), ev(85.0, MAIN, "message", json!({"id": "m", "text": "Skip it", "pass_to": {"id": "h1", "name": "search lane"}}))];
        assert_eq!(says(&late, "h1", 90.0), is("waiting", "waiting for the main agent, which passes it on"));
    }

    /// `r` at 100, with two helpers at work: how many have answered, and what keeps the rest.
    #[test]
    fn r_counts_the_answers_and_says_what_keeps_the_others() {
        let at = |more: &[Event], page: Option<&str>, now: f64| {
            let mut evs = team();
            evs.push(ev(80.0, "h3", "agent_start", json!({"label": "Player"})));
            evs.push(ev(90.0, "h1", "command_start", json!({"id": "b", "summary": "Build the app"})));
            evs.push(ev(100.0, MAIN, "refresh", json!({"asked": ["main", "h1", "h3"], "open": [], "fresh": 1})));
            evs.extend(more.to_vec());
            build(&Session::from_events("s", &evs), &ViewState { now, agent: page.map(str::to_string), ..Default::default() })
        };
        let count = |vm: &ViewModel| vm.refresh.as_ref().map(|r| (r.asked, r.answered, r.ended, r.fresh, r.open.iter().map(|o| o.name.clone()).collect::<Vec<_>>()));
        let of = |vm: &ViewModel, id: &str| vm.refresh.as_ref().unwrap().open.iter().find(|o| o.id == id).map(|o| (o.state.clone(), o.says.clone()));
        let is = |state: &str, says: &str| Some((state.to_string(), says.to_string()));
        let names = |n: &[&str]| n.iter().map(|x| x.to_string()).collect::<Vec<_>>();

        let vm = at(&[], None, 130.0);
        assert_eq!(count(&vm), Some((3, 0, 0, 1, names(&["main session", "search lane", "Player"]))));
        assert_eq!(of(&vm, "h1"), is("busy", "busy: Build the app, 40s"));
        assert_eq!(of(&vm, "h3"), is("waiting", "asked, gets it at its next step"));
        // each one's own row says it too
        let row = |vm: &ViewModel, id: &str| vm.agents.iter().find(|a| a.id == id).unwrap().asked.clone();
        assert_eq!((row(&vm, "h1"), row(&vm, "h3"), vm.asked.clone()), (Some("busy: Build the app, 40s".into()), Some("asked, gets it at its next step".into()), Some("asked, gets it at its next step".into())));

        let told = ev(131.0, "h3", "refresh_read", json!({}));
        assert_eq!(of(&at(std::slice::from_ref(&told), None, 132.0), "h3"), is("told", "has it, no post yet"));
        // answers come in; one that ends has said its last
        let post = |ts: f64, id: &str| st(ts, id, "doing: x");
        let mut in_turn = vec![told, post(140.0, "h3")];
        assert_eq!(count(&at(&in_turn, None, 141.0)), Some((3, 1, 0, 1, names(&["main session", "search lane"]))));
        in_turn.push(ev(145.0, "h1", "agent_stop", json!({})));
        let vm = at(&in_turn, None, 146.0);
        assert_eq!(count(&vm), Some((3, 1, 1, 1, names(&["main session"]))));
        assert_eq!((row(&vm, "h1"), row(&vm, "h3")), (None, None));
        in_turn.push(post(150.0, MAIN));
        assert_eq!(count(&at(&in_turn, None, 151.0)), Some((3, 2, 1, 1, vec![])));
        // all in: gone after a while, and a later post brings it back no more
        assert_eq!(count(&at(&in_turn, None, 151.0 + ANSWERED_SECS)), None);
        in_turn.push(post(300.0, "h3"));
        assert_eq!(count(&at(&in_turn, None, 301.0)), None);
        // nobody waits for an answer for ever
        let long = 101.0 + crate::refresh::ASKED_SECS;
        assert_eq!((count(&at(&[], None, long)), row(&at(&[], None, long), "h3")), (None, None));

        // an agent's page has its own request alone
        assert_eq!(count(&at(&[], Some("h3"), 130.0)), Some((1, 0, 0, 0, names(&["Player"]))));
        assert_eq!(count(&at(&[], Some("h2"), 130.0)), None);
    }

    #[test]
    fn an_idle_main_agent_is_woken_for_r() {
        let says = |now: f64| {
            let evs = [team(), vec![ev(95.0, MAIN, "turn_end", json!({})), ev(100.0, MAIN, "refresh", json!({"asked": ["main"], "open": [], "fresh": 0}))]].concat();
            build(&Session::from_events("s", &evs), &ViewState { now, ..Default::default() }).asked
        };
        assert_eq!(says(102.0).as_deref(), Some("asked, this wakes it"));
        assert_eq!(says(101.0 + WAKES_SECS).as_deref(), Some("asleep: gets it with your next prompt there"));
    }

    #[test]
    fn the_pane_marks_a_message_until_a_while_after_it_arrived() {
        let marks = |more: &[Event], now: f64| {
            let s = Session::from_events("s", &[team(), more.to_vec()].concat());
            let vm = build(&s, &ViewState { now, ..Default::default() });
            let h1 = vm.agents.iter().find(|a| a.id == "h1").unwrap().message.as_ref().map(|m| m.state.clone());
            (vm.message.map(|m| m.state), h1)
        };
        let m = |ts: f64, to: &str, id: &str| ev(ts, to, "message", json!({"id": id, "text": "x"}));
        assert_eq!(marks(&[], 90.0), (None, None));
        let both = [m(80.0, "h1", "a"), m(80.0, MAIN, "b"), ev(82.0, "h1", "message_read", json!({"id": "a"}))];
        assert_eq!(marks(&both, 500.0), (Some("waiting".into()), Some("handed".into())), "for as long as there is no sign of it");
        let both = [&both[..], &[ev(83.0, "h1", "command_start", json!({"id": "s", "summary": "x"}))]].concat();
        assert_eq!(marks(&both, 90.0), (Some("waiting".into()), Some("picked_up".into())));
        assert_eq!(marks(&both, 500.0), (Some("waiting".into()), None), "read and done with; the other still waits");
    }
}
