//! The plan and its helpers as one tree, after `nom` (what `nh` draws a build with): a
//! mark for every state, what went wrong first, totals in the title, and in a short pane
//! the rows that matter least fold into counts instead of falling off the end.

use super::{BlockHit, HitTarget, flush, st, step_lines, wrapped};
use crate::fresh::Backing;
use crate::render::{Theme, ago, clean, fit};
use crate::viewmodel::{AgentRow, StepRow, ViewModel};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::HashSet;

/// What a folded row is counted as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Failed,
    Asks,
    Running,
    Waiting,
    Done,
    Todo,
}

#[derive(Clone)]
struct Node {
    kind: Kind,
    /// Lower stays longer when rows are short.
    prio: u8,
    glyph: Span<'static>,
    text: String,
    /// Rows its text may take when there is room.
    text_rows: usize,
    style: Style,
    /// What it says it is doing, and its last steps: drawn for `detail` when rows are free.
    said: Option<String>,
    steps: Vec<StepRow>,
    detail: Option<String>,
    /// Why it has not answered the user's `r` yet.
    asked: Option<String>,
    /// Rows its detail may take when there is room.
    detail_rows: usize,
    right: Vec<Span<'static>>,
    /// How long an item has been in progress, where nothing else is at its right.
    age: Option<Span<'static>>,
    kids: Vec<usize>,
    /// Counted in the title and the fold's line (a heading isn't).
    counts: bool,
    /// The agent whose row this is, in `vm.everyone`.
    agent: Option<usize>,
}

/// Rows, and whose they are.
type Rows = (Vec<Line<'static>>, Vec<BlockHit>);

/// A section drawn as a tree: it knows its rows, so it can be drawn again smaller.
#[derive(Clone)]
pub(super) struct Tree {
    title: Line<'static>,
    nodes: Vec<Node>,
    roots: Vec<usize>,
    /// The roots carry branches too (helpers alone); a plan's items stand at the edge.
    branched: bool,
    width: usize,
    theme: Theme,
}

fn bold(s: Style) -> Style {
    s.add_modifier(Modifier::BOLD)
}

fn kind_of(a: &AgentRow) -> Kind {
    match a.state.as_str() {
        "failed" => Kind::Failed,
        _ if !a.running => Kind::Done,
        _ if a.asks || a.state == "blocked" => Kind::Asks,
        _ if a.waits_on.is_some() || a.state == "waiting" => Kind::Waiting,
        _ => Kind::Running,
    }
}

fn mark(k: Kind, t: &Theme) -> Span<'static> {
    match k {
        Kind::Failed => Span::styled("✗", bold(st(t.error))),
        Kind::Asks => Span::styled("?", bold(st(t.gold))),
        Kind::Running => Span::styled("●", st(t.accent)),
        Kind::Waiting => Span::styled("○", st(t.gold)),
        Kind::Done => Span::styled("✓", st(t.sage)),
        Kind::Todo => Span::styled("○", st(t.dim)),
    }
}

fn agent_node(vm: &ViewModel, a: &AgentRow, t: &Theme) -> Node {
    let kind = kind_of(a);
    let mut right = match (a.running, a.took_s) {
        (true, _) => {
            let steps = if a.steps_total > 1 { format!("{}/{}", a.steps_done, a.steps_total) } else { String::new() };
            let mut r = vec![match a.quiet_s {
                Some(q) => Span::styled(format!("quiet {}", ago(q)), st(t.gold)),
                None => Span::styled(format!("{steps}  {:>4}", ago(a.age_s)), st(t.dim)),
            }];
            if a.failures > 0 {
                r.insert(0, Span::styled(format!("✗{}  ", a.failures), st(t.error)));
            }
            r
        }
        (false, took) => {
            let took = took.map(ago).unwrap_or_default();
            let (text, c) = if kind == Kind::Failed { (format!("failed after {took}"), t.error) } else { (format!("new · took {took}"), t.sage) };
            vec![Span::styled(text, st(c))]
        }
    };
    if let Some(m) = &a.message {
        right.insert(0, Span::styled(format!("{}  ", super::posted(m)), st(t.accent)));
    }
    let detail = if a.running { a.detail.clone() } else { a.result.clone().unwrap_or_else(|| a.detail.clone()) };
    Node {
        kind,
        prio: match kind {
            Kind::Failed => 0,
            Kind::Asks => 1,
            _ if a.quiet_s.is_some() => 1,
            Kind::Running => 2,
            Kind::Waiting | Kind::Todo => 3,
            Kind::Done => 4,
        },
        glyph: if a.asked.is_some() && matches!(kind, Kind::Running | Kind::Waiting) { Span::styled("↻", bold(st(t.accent))) } else { mark(kind, t) },
        text: clean(&a.name),
        text_rows: 1,
        style: if a.running { bold(st(t.fg)) } else { st(t.fg) },
        // a question, or whom it waits on, outranks what it was doing
        said: a.doing.as_deref().filter(|_| !a.asks && a.waits_on.is_none()).map(clean),
        steps: a.steps.clone(),
        detail: Some(clean(&detail)).filter(|d| !d.is_empty()),
        asked: a.asked.clone(),
        detail_rows: if a.running { 1 } else { 4 },
        right,
        age: None,
        kids: Vec::new(),
        counts: true,
        agent: vm.everyone.iter().position(|w| w.id == a.id),
    }
}

/// The helpers in `nodes` (one node each, in `vm.agents`' order, from index 0), each under
/// the one that started it. Returns those nobody listed started.
fn link_agents(vm: &ViewModel, nodes: &mut [Node]) -> Vec<usize> {
    let mut roots = Vec::new();
    let at = |id: &str| vm.agents.iter().position(|a| a.id == id);
    for (i, a) in vm.agents.iter().enumerate() {
        // a starter that was itself started, somewhere up, by this one: a broken log
        let mut up = a.parent.as_deref().and_then(at);
        let mut loops = false;
        for _ in 0..vm.agents.len() {
            match up {
                Some(p) if p == i => {
                    loops = true;
                    break;
                }
                Some(p) => up = vm.agents[p].parent.as_deref().and_then(at),
                None => break,
            }
        }
        match a.parent.as_deref().and_then(at).filter(|_| !loops && up.is_none()) {
            Some(p) => nodes[p].kids.push(i),
            None => roots.push(i),
        }
    }
    roots
}

/// The most pressing thing in a node or under it.
fn urgency(nodes: &[Node], i: usize) -> u8 {
    nodes[i].kids.iter().map(|k| urgency(nodes, *k)).fold(nodes[i].prio, u8::min)
}

fn by_urgency(nodes: &[Node], v: &mut [usize]) {
    // a stable sort: within one state the view model's order (longest running first) stands
    v.sort_by_key(|i| urgency(nodes, *i));
}

fn sort_kids(nodes: &mut [Node]) {
    for i in 0..nodes.len() {
        let mut kids = std::mem::take(&mut nodes[i].kids);
        by_urgency(nodes, &mut kids);
        nodes[i].kids = kids;
    }
}

/// `✗ 1   ● 2   ○ 1   ✓ 1 new   longest 12m`, as much of it as `room` holds.
fn totals(vm: &ViewModel, room: usize, t: &Theme) -> Vec<Span<'static>> {
    let n = |k: Kind| vm.agents.iter().filter(|a| kind_of(a) == k).count();
    let (running, waiting, done) = (n(Kind::Running), n(Kind::Waiting), n(Kind::Done));
    let mut parts: Vec<Vec<Span<'static>>> = Vec::new();
    for (k, n) in [(Kind::Failed, n(Kind::Failed)), (Kind::Asks, n(Kind::Asks)), (Kind::Running, running), (Kind::Waiting, waiting)] {
        if n > 0 {
            let alone = k == Kind::Running && running == vm.agents.len();
            parts.push(vec![mark(k, t), Span::styled(if alone { format!(" {n} running") } else { format!(" {n}") }, st(t.dim))]);
        }
    }
    if done > 0 {
        parts.push(vec![mark(Kind::Done, t), Span::styled(format!(" {done} new"), st(t.dim))]);
    }
    if vm.agents_earlier > 0 {
        parts.push(vec![Span::styled(format!("{} earlier", vm.agents_earlier), st(t.dim))]);
    }
    // with one at work its own row says how long
    if running + waiting > 1
        && let Some(l) = vm.agents.iter().filter(|a| a.running).map(|a| a.age_s).reduce(f64::max)
    {
        parts.push(vec![Span::styled(format!("longest {}", ago(l)), st(t.dim))]);
    }
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    for p in parts {
        let w: usize = p.iter().map(|s| crate::render::w(&s.content)).sum::<usize>() + if used > 0 { 3 } else { 0 };
        if used + w > room {
            break;
        }
        if used > 0 {
            out.push(Span::raw("   "));
        }
        used += w;
        out.extend(p);
    }
    out
}

fn heading(title: &str, after: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize, t: &Theme) -> Line<'static> {
    let mut head = vec![Span::styled("▌ ", st(t.accent)), Span::styled(title.to_string(), bold(st(t.fg)))];
    head.extend(after);
    flush(head, right, width)
}

/// The helpers alone, when there is no plan or the two are laid out apart.
pub(super) fn agents(vm: &ViewModel, width: usize, t: &Theme) -> Option<Tree> {
    if vm.agents.is_empty() {
        return None;
    }
    let mut nodes: Vec<Node> = vm.agents.iter().map(|a| agent_node(vm, a, t)).collect();
    let mut roots = link_agents(vm, &mut nodes);
    sort_kids(&mut nodes);
    by_urgency(&nodes, &mut roots);
    if vm.agents_earlier > 0 {
        let last = vm.agents_earlier_last.as_deref().map(|l| format!(" · last: {}", clean(l))).unwrap_or_default();
        nodes.push(Node {
            kind: Kind::Done,
            prio: 5,
            glyph: mark(Kind::Done, t),
            text: format!("{} done earlier{last}", vm.agents_earlier),
            text_rows: 1,
            style: st(t.dim),
            said: None,
            steps: Vec::new(),
            detail: None,
            asked: None,
            detail_rows: 0,
            right: Vec::new(),
            age: None,
            kids: Vec::new(),
            counts: false,
            agent: None,
        });
        roots.push(nodes.len() - 1);
    }
    let title = heading("AGENTS", Vec::new(), totals(vm, width.saturating_sub(12), t), width, t);
    Some(Tree { title, nodes, roots, branched: true, width, theme: t.clone() })
}

/// The plan, and (`with_agents`) each helper under the item it works on.
pub(super) fn plan(vm: &ViewModel, width: usize, with_agents: bool, t: &Theme) -> Option<Tree> {
    let p = vm.plan.as_ref()?;
    let wide = width >= 80;
    let mut nodes: Vec<Node> = if with_agents { vm.agents.iter().map(|a| agent_node(vm, a, t)).collect() } else { Vec::new() };
    let mut free = if with_agents { link_agents(vm, &mut nodes) } else { Vec::new() };
    sort_kids(&mut nodes);
    let mut roots = Vec::new();
    let blank = Node { kind: Kind::Todo, prio: 3, glyph: mark(Kind::Todo, t), text: String::new(), text_rows: 1, style: st(t.fg), said: None, steps: Vec::new(), detail: None, asked: None, detail_rows: 2, right: Vec::new(), age: None, kids: Vec::new(), counts: true, agent: None };
    let done: Vec<_> = p.items.iter().filter(|i| i.mark == "done").collect();
    let ticked = |i: &crate::viewmodel::Item, text: String| {
        let right = i.since_s.filter(|_| width >= 60).map(|s| Span::styled(format!("{} ago", ago(s)), st(t.dim))).into_iter().collect();
        Node { kind: Kind::Done, prio: 5, glyph: mark(Kind::Done, t), text, style: st(t.dim), right, counts: false, ..blank.clone() }
    };
    // a page lists every item, the pane folds the finished ones into one row
    let page = vm.looking.is_some();
    if let Some(last) = done.last().filter(|_| !page) {
        nodes.push(ticked(last, if done.len() == 1 { clean(&last.text) } else { format!("{} done · last: {}", done.len(), clean(&last.text)) }));
        roots.push(nodes.len() - 1);
    }
    for i in p.items.iter().filter(|i| page || i.mark != "done") {
        if i.mark == "done" {
            nodes.push(ticked(i, clean(&i.text)));
            roots.push(nodes.len() - 1);
            continue;
        }
        let mut kids: Vec<usize> = free.iter().copied().filter(|k| i.agents.contains(&vm.agents[*k].id)).collect();
        free.retain(|k| !kids.contains(k));
        by_urgency(&nodes, &mut kids);
        let mut n = Node { text: clean(&i.text), ..blank.clone() };
        let (kind, glyph, style, prio) = match i.mark.as_str() {
            "doing" => (Kind::Running, Span::styled("▶", bold(st(t.accent))), bold(st(t.fg)), 1),
            "blocked" => (Kind::Asks, Span::styled("■", st(t.error)), st(t.fg), 1),
            "waiting" => (Kind::Asks, Span::styled("?", st(t.gold)), st(t.gold), 1),
            "failed" => (Kind::Failed, Span::styled("✗", st(t.error)), st(t.fg), 1),
            _ => (Kind::Todo, mark(Kind::Todo, t), st(t.fg), 3),
        };
        (n.kind, n.glyph, n.style, n.prio) = (kind, glyph, style, prio);
        let running = matches!(i.backing, Some(Backing::Running { .. }));
        if running {
            (n.kind, n.glyph, n.style, n.prio) = (Kind::Running, Span::styled("▶", bold(st(t.accent))), bold(st(t.fg)), 1);
        }
        match &i.backing {
            Some(Backing::Unconfirmed { finished_s, line, .. }) => {
                n.glyph = Span::styled("◐", bold(st(t.sage)));
                n.right = vec![Span::styled(if wide { format!("finished {} ago, not yet confirmed", ago(*finished_s)) } else { format!("finished {}", ago(*finished_s)) }, st(t.sage))];
                // the helper's own row, under it, has the result while it is new
                if kids.is_empty() && wide {
                    n.detail = line.as_ref().map(|l| clean(l));
                }
            }
            // a helper drawn elsewhere (under the one that started it, or in its own section)
            Some(Backing::Running { age_s, steps_done, steps_total, .. }) if kids.is_empty() => {
                let steps = if *steps_total > 1 { format!("{steps_done}/{steps_total}") } else { String::new() };
                n.right = vec![Span::styled(format!("{steps}  {:>4}", ago(*age_s)), st(t.dim))];
            }
            _ => {}
        }
        if n.kind == Kind::Running {
            n.text_rows = 2;
            // a helper's row says how long for its item too
            if n.right.is_empty() && kids.is_empty() {
                n.age = i.since_s.map(|s| Span::styled(format!("{:>4}", ago(s)), st(t.dim)));
            }
        }
        // one helper of the same name: one row says both
        if let [k] = kids[..]
            && nodes[k].kids.is_empty()
            && nodes[k].text.to_lowercase() == n.text.to_lowercase()
        {
            let a = nodes[k].clone();
            let glyph = if a.kind == Kind::Done { n.glyph } else if a.kind == Kind::Running && a.asked.is_none() { Span::styled("▶", bold(st(t.accent))) } else { a.glyph };
            n = Node { text: n.text, glyph, right: if a.kind == Kind::Done { n.right } else { a.right }, prio: a.prio.min(n.prio), kind: a.kind, style: n.style, ..a };
            kids.clear();
        }
        n.kids = kids;
        nodes.push(n);
        roots.push(nodes.len() - 1);
    }
    if !free.is_empty() {
        by_urgency(&nodes, &mut free);
        let prio = free.iter().map(|k| urgency(&nodes, *k)).min().unwrap_or(3);
        nodes.push(Node { prio, glyph: Span::styled("·", st(t.dim)), text: "other helpers".into(), style: st(t.dim), kids: free, counts: false, ..blank });
        roots.push(nodes.len() - 1);
    }
    // a thin completion meter in the title, and how far behind the plan is
    let cells = p.total.clamp(1, 12);
    let filled = p.done * cells / p.total.max(1);
    let meter: String = (0..cells).map(|k| if k < filled { '▰' } else { '▱' }).collect();
    let both = with_agents && !vm.agents.is_empty();
    let name = match (both, p.from_todos) {
        (true, _) => "WORK",
        (false, true) => "PLAN · todo list",
        (false, false) => "PLAN",
    };
    let mut after = vec![Span::styled(format!("  {meter} {}/{}", p.done, p.total), st(t.dim))];
    if let Some(d) = &p.drift {
        let d = if wide { d.clone() } else { d.replace("touched ", "").replace(" ago", " old").replace("helpers ", "").replace("helper ", "") };
        after.push(Span::styled(format!("   {d}"), st(t.gold)));
    }
    let used: usize = 2 + crate::render::w(name) + after.iter().map(|s| crate::render::w(&s.content)).sum::<usize>();
    let right = if both { totals(vm, width.saturating_sub(used + 3), t) } else { Vec::new() };
    Some(Tree { title: heading(name, after, right, width, t), nodes, roots, branched: false, width, theme: t.clone() })
}

impl Tree {
    /// Every row, with each helper's sentence under it and `steps` of its last steps, each in
    /// at most `rows` lines.
    pub(super) fn full(&self, steps: usize, rows: usize) -> Rows {
        self.draw(&|_| true, Some((steps, rows)))
    }

    /// One row each.
    pub(super) fn compact(&self) -> Rows {
        self.draw(&|_| true, None)
    }

    /// Rows worth keeping before other sections are dropped.
    pub(super) fn min(&self) -> usize {
        1 + self.nodes.iter().filter(|n| n.prio <= 2).count().clamp(1, 5)
    }

    /// The tree in at most `rows` lines: whole, then a row each, then the rows that matter
    /// most, with what is left out counted where it was.
    pub(super) fn fitted(&self, rows: usize) -> Rows {
        let full = self.full(0, 1);
        if full.0.len() <= rows {
            return full;
        }
        let compact = self.compact();
        if compact.0.len() <= rows {
            return compact;
        }
        // a title, and a last row for the counts
        let room = rows.saturating_sub(2);
        let mut walk: Vec<(usize, Vec<usize>)> = Vec::new();
        for r in &self.roots {
            self.walk(*r, &mut Vec::new(), &mut walk);
        }
        let mut order: Vec<&(usize, Vec<usize>)> = walk.iter().collect();
        order.sort_by_key(|(i, _)| self.nodes[*i].prio);
        let mut keep: HashSet<usize> = HashSet::new();
        for (i, above) in order {
            // a row needs the rows it hangs from
            let need: Vec<usize> = above.iter().chain([i]).copied().filter(|x| !keep.contains(x)).collect();
            if keep.len() + need.len() <= room {
                keep.extend(need);
            }
        }
        let (mut out, mut hits) = self.draw(&|i| keep.contains(&i), None);
        out.truncate(rows.max(1));
        hits.retain(|h| h.0 < out.len());
        (out, hits)
    }

    fn walk(&self, i: usize, above: &mut Vec<usize>, out: &mut Vec<(usize, Vec<usize>)>) {
        out.push((i, above.clone()));
        above.push(i);
        for k in &self.nodes[i].kids {
            self.walk(*k, above, out);
        }
        above.pop();
    }

    /// Why this row's agent has not answered `r` yet, for the room between `left` and `right`.
    fn owed(&self, n: &Node, left: &[Span<'static>], right: &[Span<'static>]) -> Option<Span<'static>> {
        let wide = |s: &[Span<'static>]| s.iter().map(|s| crate::render::w(&s.content)).sum::<usize>();
        let room = self.width.saturating_sub(wide(left) + wide(right) + 4);
        n.asked.as_ref().filter(|_| room >= 10).map(|q| Span::styled(format!("  {}", super::says_in(q, room)), st(self.theme.dim)))
    }

    /// How many of each kind are at `i` or below it.
    fn count(&self, i: usize, out: &mut Vec<Kind>) {
        if self.nodes[i].counts {
            out.push(self.nodes[i].kind);
        }
        for k in &self.nodes[i].kids {
            self.count(*k, out);
        }
    }

    /// `steps`: how many of a helper's steps go under its sentence, and the lines each may
    /// take; None is a row for each node.
    fn draw(&self, shown: &dyn Fn(usize) -> bool, steps: Option<(usize, usize)>) -> Rows {
        let mut out: Rows = (vec![self.title.clone()], Vec::new());
        let roots: Vec<usize> = self.roots.iter().copied().filter(|i| shown(*i)).collect();
        let mut gone = Vec::new();
        self.roots.iter().filter(|i| !shown(**i)).for_each(|i| self.count(*i, &mut gone));
        for (k, i) in roots.iter().enumerate() {
            let last = k + 1 == roots.len() && gone.is_empty();
            self.node(*i, "  ", self.branched.then_some(last), shown, steps, &mut out);
        }
        if !gone.is_empty() {
            let n = |k: Kind| gone.iter().filter(|g| **g == k).count();
            let said: Vec<String> = [(Kind::Failed, "failed"), (Kind::Asks, "waiting on you"), (Kind::Running, "running"), (Kind::Waiting, "waiting"), (Kind::Todo, "to do"), (Kind::Done, "done")]
                .into_iter()
                .filter(|(k, _)| n(*k) > 0)
                .enumerate()
                .map(|(i, (k, word))| format!("{}{} {word}", n(k), if i == 0 { " more" } else { "" }))
                .collect();
            out.0.push(fit(Line::from(Span::styled(format!("  {}… {}", if self.branched { "╰─ " } else { "" }, said.join(" · ")), st(self.theme.dim))), self.width));
        }
        out
    }

    fn node(&self, i: usize, lead: &str, branch: Option<bool>, shown: &dyn Fn(usize) -> bool, steps: Option<(usize, usize)>, rows: &mut Rows) {
        let n = &self.nodes[i];
        let (out, hits) = rows;
        let from = out.len();
        let dim = st(self.theme.dim);
        let kids: Vec<usize> = n.kids.iter().copied().filter(|k| shown(*k)).collect();
        let (tee, below) = match branch {
            None => (String::new(), lead.to_string()),
            Some(true) => ("╰─ ".to_string(), format!("{lead}   ")),
            Some(false) => ("├─ ".to_string(), format!("{lead}│  ")),
        };
        let head = format!("{lead}{tee}");
        let mut right = n.right.clone();
        let mut hidden = Vec::new();
        n.kids.iter().filter(|k| !shown(**k)).for_each(|k| self.count(*k, &mut hidden));
        if !hidden.is_empty() {
            right.insert(0, Span::styled(format!("{} below  ", hidden.len()), dim));
        }
        let age = n.age.clone().filter(|_| right.is_empty());
        let detail = n.detail.as_deref().unwrap_or("");
        let prefix = vec![Span::styled(head.clone(), dim), n.glyph.clone(), Span::raw(" ")];
        if let Some((steps, step_rows)) = steps {
            // the branch runs on beside every line of it
            let bar = Span::styled(format!("{below}{}", if kids.is_empty() { "  " } else { "│ " }), dim);
            let words = |right: &[Span<'static>], rows: usize| {
                let rw: usize = right.iter().map(|s| crate::render::w(&s.content)).sum();
                let room = self.width.saturating_sub(crate::render::w(&head) + 2 + if rw > 0 { rw + 2 } else { 0 });
                crate::render::wrap(&n.text, room.max(8), rows)
            };
            // what stands at the right is worth another row of text only while rows are free
            let free = steps > 0;
            let mut text = words(&right, if free || right.is_empty() { n.text_rows } else { 1 });
            if let Some(age) = age {
                let beside = words(std::slice::from_ref(&age), n.text_rows);
                if free || beside.len() == text.len() {
                    (right, text) = (vec![age], beside);
                }
            }
            let lines = text.len();
            for (k, l) in text.into_iter().enumerate() {
                let mut spans = if k == 0 { prefix.clone() } else { vec![bar.clone()] };
                spans.push(Span::styled(l, n.style));
                let right = if k == 0 { right.clone() } else { Vec::new() };
                if k + 1 == lines {
                    spans.extend(self.owed(n, &spans, &right));
                }
                out.push(flush(spans, right, self.width));
            }
            let last: Vec<&StepRow> = n.steps.iter().take(steps).collect();
            // with its steps under it, what it says stands whole; else the one line for both
            let (text, rows) = match &n.said {
                Some(s) if !last.is_empty() => (s.as_str(), 2),
                None if !last.is_empty() => ("", 0),
                _ => (detail, n.detail_rows),
            };
            if !text.is_empty() {
                out.extend(wrapped(bar.clone(), text, dim, self.width, rows).into_iter().enumerate().map(|(k, mut l)| {
                    if k > 0 {
                        l.spans[0] = bar.clone();
                    }
                    fit(l, self.width)
                }));
            }
            out.extend(last.into_iter().flat_map(|r| step_lines(bar.clone(), r, self.width, step_rows, &self.theme)));
        } else {
            let mut left = prefix;
            left.push(Span::styled(n.text.clone(), n.style));
            if n.asked.is_some() {
                left.extend(self.owed(n, &left, &right));
            } else if !detail.is_empty() {
                left.push(Span::styled(format!("  {detail}"), dim));
            }
            right.extend(age);
            out.push(flush(left, right, self.width));
        }
        if let Some(a) = n.agent {
            hits.extend((from..out.len()).map(|r| (r, 0..self.width, HitTarget::Agent(a))));
        }
        for (k, kid) in kids.iter().enumerate() {
            self.node(*kid, &below, Some(k + 1 == kids.len()), shown, steps, rows);
        }
    }
}

/// Whether the plan's section shows the helpers too: both are there, and the layout
/// neither places the helpers by themselves nor hides either.
pub(super) fn joined(vm: &ViewModel) -> bool {
    let hidden = |n: &str| vm.layout.hide.iter().any(|h| h == n);
    vm.plan.is_some() && !vm.agents.is_empty() && !hidden("plan") && !hidden("agents") && !vm.layout.show.iter().any(|s| s == "agents")
}

#[cfg(test)]
mod tests {
    use crate::format;
    use crate::gloss::plain;
    use crate::model::{MAIN, Session};
    use crate::render::ViewState;
    use crate::store::Event;
    use crate::viewmodel::{ViewModel, build};
    use serde_json::{Value, json};

    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn post(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(format::parse(text)).unwrap())
    }
    fn start(ts: f64, id: &str, label: &str, parent: &str) -> [Event; 2] {
        [ev(ts, id, "agent_start", json!({})), ev(ts, id, "agent_label", json!({"label": label, "parent": parent}))]
    }
    fn vm(evs: Vec<Event>, now: f64) -> ViewModel {
        let mut evs = evs;
        evs.sort_by(|a, b| a.ts.total_cmp(&b.ts));
        build(&Session::from_events("s", &evs), &ViewState { now, ..Default::default() })
    }
    fn line<'a>(out: &'a str, word: &str) -> (usize, &'a str) {
        out.lines().enumerate().find(|(_, l)| l.contains(word)).unwrap_or_else(|| panic!("no {word:?} in\n{out}"))
    }

    fn night() -> Vec<Event> {
        let mut e = vec![ev(0.0, MAIN, "prompt", json!({})), post(1.0, MAIN, "doing: both\nplan:\n- [x] Write the plan\n- [>] Video implement <- Video: both sides\n- [>] Card hunt\n- [ ] Merge the two")];
        e.extend(start(2.0, "v", "Video: both sides", "main"));
        e.extend(start(3.0, "p", "Phone side", "v"));
        e.extend(start(4.0, "c", "Card hunt", "main"));
        e.extend(start(5.0, "r", "Release notes", "main"));
        e.push(post(6.0, "v", "doing: wiring the picker\nwaits_on: Phone side"));
        e.push(post(6.0, "p", "doing: server tests running\nplan: [x] a; [ ] b"));
        e.push(post(6.0, "c", "doing: checking widths"));
        e
    }

    #[test]
    fn each_helper_hangs_once_under_its_item_or_its_starter() {
        let out = plain(&vm(night(), 60.0), 90, 60);
        assert!(!out.contains("▌ AGENTS") && !out.contains("▌ PLAN"), "{out}");
        let (item, _) = line(&out, "▶ Video implement");
        let (v, vl) = line(&out, "Video: both sides");
        let (p, pl) = line(&out, "Phone side  ");
        assert!(item < v && v < p, "{out}");
        assert!(vl.contains("╰─ ○"), "it waits: {vl}");
        assert!(pl.contains("╰─ ●") && pl.contains("1/2") && pl.find('●') > vl.find('○'), "{pl}");
        assert!(out.contains("waits on Phone side"), "{out}");
        // the item and its helper share a name: one row, with the helper's sentence
        assert_eq!(out.matches("Card hunt").count(), 1, "{out}");
        assert!(line(&out, "checking widths").0 == line(&out, "Card hunt").0 + 1, "{out}");
        // no item is its own: after the plan
        assert!(line(&out, "Release notes").0 > line(&out, "other helpers").0, "{out}");
        assert!(line(&out, "▌ WORK").1.contains("1/4") && line(&out, "▌ WORK").1.contains("● 3"), "{out}");
    }

    #[test]
    fn waiting_ends_with_whom_it_waited_for_and_orphans_move_up() {
        let mut e = night();
        e.extend(start(7.0, "g", "Grandchild", "p"));
        e.push(ev(20.0, "p", "agent_stop", json!({})));
        // seen: the phone side is no longer listed, its own helper still is
        let v = build(&Session::from_events("s", &{ e.sort_by(|a, b| a.ts.total_cmp(&b.ts)); e }), &ViewState { now: 60.0, seen_at: Some(50.0), ..Default::default() });
        let g = v.agents.iter().find(|a| a.id == "g").unwrap();
        assert_eq!(g.parent.as_deref(), Some("v"));
        assert_eq!(v.agents.iter().find(|a| a.id == "v").unwrap().waits_on, None);
        assert_eq!(v.agents_earlier_last.as_deref(), Some("Phone side"));
    }

    #[test]
    fn failed_and_asking_come_first_and_are_marked() {
        let mut e = vec![ev(0.0, MAIN, "prompt", json!({})), post(1.0, MAIN, "doing: x")];
        for (i, n) in ["Old runner", "Broken build", "Asker", "Finished"].iter().enumerate() {
            e.extend(start(2.0 + i as f64, &format!("h{i}"), n, "main"));
        }
        e.push(post(10.0, "h1", "state: failed\ndoing: no arm64 ffmpeg"));
        e.push(ev(11.0, "h1", "agent_stop", json!({})));
        e.push(post(12.0, "h2", "ask: which version? | guess: 2"));
        e.push(ev(13.0, "h3", "agent_stop", json!({"result": "14 tests pass"})));
        let out = plain(&vm(e, 60.0), 90, 60);
        // a failure is no tick among the news either
        assert!(out.contains("✗ Broken build › no arm64 ffmpeg"), "{out}");
        let tree = 0;
        let out = out[out.find("▌ AGENTS").unwrap()..].to_string();
        let at = |w: &str| line(&out, w).0;
        assert!(tree < at("✗ Broken build") && at("✗ Broken build") < at("? Asker"), "{out}");
        assert!(at("? Asker") < at("● Old runner") && at("● Old runner") < at("✓ Finished"), "{out}");
        assert!(line(&out, "✗ Broken build").1.contains("failed after"), "{out}");
        assert!(at("which version?") > 0 && at("14 tests pass") > 0, "{out}");
    }

    #[test]
    fn a_silent_helper_says_so_before_the_busy_ones() {
        let mut e = vec![ev(0.0, MAIN, "prompt", json!({})), post(1.0, MAIN, "doing: x")];
        e.extend(start(2.0, "h0", "Busy lane", "main"));
        e.extend(start(3.0, "h1", "Search lane", "main"));
        e.push(ev(397.0, "h0", "command", json!({"summary": "ls"})));
        let out = plain(&vm(e.clone(), 400.0), 90, 60);
        assert!(line(&out, "● Search lane").1.trim_end().ends_with("quiet 6m"), "{out}");
        assert!(line(&out, "● Search lane").0 < line(&out, "● Busy lane").0, "{out}");
        assert!(out.lines().next().unwrap().contains("Search lane quiet"), "{out}");
        e.extend(start(4.0, "h2", "Third lane", "main"));
        let out = plain(&vm(e, 400.0), 90, 60);
        assert!(out.lines().next().unwrap().contains("2 helpers quiet"), "{out}");
    }

    #[test]
    fn a_short_pane_folds_into_counts_and_never_loses_a_failure() {
        let mut e = vec![ev(0.0, MAIN, "prompt", json!({})), post(1.0, MAIN, "doing: x")];
        for i in 0..14 {
            e.extend(start(2.0 + i as f64, &format!("h{i:02}"), &format!("Helper {i:02}"), if i == 13 { "h12" } else { "main" }));
        }
        e.push(post(30.0, "h13", "state: failed\ndoing: out of memory"));
        let v = vm(e, 60.0);
        let t = crate::render::Theme::default();
        let tree = super::agents(&v, 75, &t).unwrap();
        for rows in 4..40 {
            let out: Vec<String> = tree.fitted(rows).0.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
            assert!(out.len() <= rows, "{rows}: {out:#?}");
            // the failure, and the one it hangs from
            assert!(out.iter().any(|l| l.contains("✗ Helper 13")) && out.iter().any(|l| l.contains("Helper 12")), "{rows}: {out:#?}");
            let named = out.iter().filter(|l| l.contains("Helper ")).count();
            let folded: usize = out.iter().find(|l| l.contains(" more ")).map_or(0, |l| l.split_whitespace().find_map(|w| w.parse().ok()).unwrap());
            assert_eq!(named + folded, 14, "{rows}: every helper is drawn or counted\n{out:#?}");
        }
    }

    #[test]
    fn a_helpers_rows_open_its_page_however_short_the_tree() {
        use crate::gloss::{Hit, HitTarget, Ui, frame};
        let v = vm(night(), 60.0);
        let drawn_as = ["", "○ Video: both sides", "● Phone side", "▶ Card hunt", "● Release notes"];
        assert_eq!(v.everyone.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["main session", "Video: both sides", "Phone side", "Card hunt", "Release notes"]);
        let mut whole = 0;
        for height in 8..50 {
            let f = frame(&v, &Ui::default(), 0, 0, 90, height, &crate::render::Theme::default(), &crate::graphics::TextOnly);
            let text: Vec<String> = f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
            for (i, name) in drawn_as.iter().enumerate().skip(1) {
                let rows: Vec<&Hit> = f.hits.iter().filter(|h| !h.again && h.target == HitTarget::Agent(i)).collect();
                let at = text.iter().position(|l| l.contains(name));
                assert_eq!(rows.first().map(|h| h.row as usize), at, "height {height}, {name}: {rows:?}\n{text:#?}");
                whole += usize::from(at.is_some());
            }
            // what it says it is doing is its row too
            if let Some(at) = text.iter().position(|l| l.contains("checking widths")) {
                assert_eq!(crate::gloss::hit_at(&f.hits, 40, at as u16), Some(HitTarget::Agent(3)), "height {height}");
            }
            // the plan's own rows open nobody
            let item = text.iter().position(|l| l.contains("▶ Video implement"));
            assert_eq!(item.and_then(|at| crate::gloss::hit_at(&f.hits, 5, at as u16)), None, "height {height}");
        }
        assert!(whole > 100, "{whole}");
    }

    #[test]
    fn a_loop_in_the_log_still_draws() {
        let mut e = vec![ev(0.0, MAIN, "prompt", json!({})), post(1.0, MAIN, "doing: x")];
        e.extend(start(2.0, "a", "Alpha", "b"));
        e.extend(start(3.0, "b", "Beta", "a"));
        let out = plain(&vm(e, 60.0), 75, 40);
        assert!(out.contains("Alpha") && out.contains("Beta"), "{out}");
    }

    #[test]
    fn placed_alone_the_helpers_keep_their_own_section() {
        let mut v = vm(night(), 60.0);
        v.layout.show = vec!["agents".into()];
        v.layout.rows = vec![vec!["agents".into()]];
        let out = plain(&v, 90, 60);
        assert!(out.contains("▌ AGENTS") && out.contains("▌ PLAN"), "{out}");
    }
}
