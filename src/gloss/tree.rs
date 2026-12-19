//! The plan and its helpers as one tree, after `nom` (what `nh` draws a build with): a
//! mark for every state, what went wrong first, totals in the title, and in a short pane
//! the rows that matter least fold into counts instead of falling off the end.

use super::{flush, st, wrapped};
use crate::fresh::Backing;
use crate::render::{Theme, ago, clean, fit};
use crate::viewmodel::{AgentRow, ViewModel};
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
    style: Style,
    detail: Option<String>,
    /// Rows its detail may take when there is room.
    detail_rows: usize,
    right: Vec<Span<'static>>,
    kids: Vec<usize>,
    /// Counted in the title and the fold's line (a heading isn't).
    counts: bool,
}

/// A section drawn as a tree: it knows its rows, so it can be drawn again smaller.
#[derive(Clone)]
pub(super) struct Tree {
    title: Line<'static>,
    nodes: Vec<Node>,
    roots: Vec<usize>,
    /// The roots carry branches too (helpers alone); a plan's items stand at the edge.
    branched: bool,
    width: usize,
    dim: Style,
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

fn agent_node(a: &AgentRow, t: &Theme) -> Node {
    let kind = kind_of(a);
    let right = match (a.running, a.took_s) {
        (true, _) => {
            let steps = if a.steps_total > 1 { format!("{}/{}", a.steps_done, a.steps_total) } else { String::new() };
            let mut r = vec![Span::styled(format!("{steps}  {:>4}", ago(a.age_s)), st(t.dim))];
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
    let detail = if a.running { a.detail.clone() } else { a.result.clone().unwrap_or_else(|| a.detail.clone()) };
    Node {
        kind,
        prio: match kind {
            Kind::Failed => 0,
            Kind::Asks => 1,
            Kind::Running => 2,
            Kind::Waiting | Kind::Todo => 3,
            Kind::Done => 4,
        },
        glyph: mark(kind, t),
        text: clean(&a.name),
        style: if a.running { bold(st(t.fg)) } else { st(t.fg) },
        detail: Some(clean(&detail)).filter(|d| !d.is_empty()),
        detail_rows: if a.running { 1 } else { 4 },
        right,
        kids: Vec::new(),
        counts: true,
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
    let mut nodes: Vec<Node> = vm.agents.iter().map(|a| agent_node(a, t)).collect();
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
            style: st(t.dim),
            detail: None,
            detail_rows: 0,
            right: Vec::new(),
            kids: Vec::new(),
            counts: false,
        });
        roots.push(nodes.len() - 1);
    }
    let title = heading("AGENTS", Vec::new(), totals(vm, width.saturating_sub(12), t), width, t);
    Some(Tree { title, nodes, roots, branched: true, width, dim: st(t.dim) })
}

/// The plan, and (`with_agents`) each helper under the item it works on.
pub(super) fn plan(vm: &ViewModel, width: usize, with_agents: bool, t: &Theme) -> Option<Tree> {
    let p = vm.plan.as_ref()?;
    let wide = width >= 80;
    let mut nodes: Vec<Node> = if with_agents { vm.agents.iter().map(|a| agent_node(a, t)).collect() } else { Vec::new() };
    let mut free = if with_agents { link_agents(vm, &mut nodes) } else { Vec::new() };
    sort_kids(&mut nodes);
    let mut roots = Vec::new();
    let blank = Node { kind: Kind::Todo, prio: 3, glyph: mark(Kind::Todo, t), text: String::new(), style: st(t.fg), detail: None, detail_rows: 2, right: Vec::new(), kids: Vec::new(), counts: true };
    let done: Vec<_> = p.items.iter().filter(|i| i.mark == "done").collect();
    if let Some(last) = done.last() {
        let text = if done.len() == 1 { clean(&last.text) } else { format!("{} done · last: {}", done.len(), clean(&last.text)) };
        nodes.push(Node { kind: Kind::Done, prio: 5, glyph: mark(Kind::Done, t), text, style: st(t.dim), counts: false, ..blank.clone() });
        roots.push(nodes.len() - 1);
    }
    for i in p.items.iter().filter(|i| i.mark != "done") {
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
        // one helper of the same name: one row says both
        if let [k] = kids[..]
            && nodes[k].kids.is_empty()
            && nodes[k].text.to_lowercase() == n.text.to_lowercase()
        {
            let a = nodes[k].clone();
            let glyph = if a.kind == Kind::Done { n.glyph } else if a.kind == Kind::Running { Span::styled("▶", bold(st(t.accent))) } else { a.glyph };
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
    Some(Tree { title: heading(name, after, right, width, t), nodes, roots, branched: false, width, dim: st(t.dim) })
}

impl Tree {
    /// Every row, with each helper's sentence under it.
    pub(super) fn full(&self) -> Vec<Line<'static>> {
        self.draw(&|_| true, false)
    }

    /// One row each.
    pub(super) fn compact(&self) -> Vec<Line<'static>> {
        self.draw(&|_| true, true)
    }

    /// Rows worth keeping before other sections are dropped.
    pub(super) fn min(&self) -> usize {
        1 + self.nodes.iter().filter(|n| n.prio <= 2).count().clamp(1, 5)
    }

    /// The tree in at most `rows` lines: whole, then a row each, then the rows that matter
    /// most, with what is left out counted where it was.
    pub(super) fn fitted(&self, rows: usize) -> Vec<Line<'static>> {
        let full = self.full();
        if full.len() <= rows {
            return full;
        }
        let compact = self.compact();
        if compact.len() <= rows {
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
        let mut out = self.draw(&|i| keep.contains(&i), true);
        out.truncate(rows.max(1));
        out
    }

    fn walk(&self, i: usize, above: &mut Vec<usize>, out: &mut Vec<(usize, Vec<usize>)>) {
        out.push((i, above.clone()));
        above.push(i);
        for k in &self.nodes[i].kids {
            self.walk(*k, above, out);
        }
        above.pop();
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

    fn draw(&self, shown: &dyn Fn(usize) -> bool, compact: bool) -> Vec<Line<'static>> {
        let mut out = vec![self.title.clone()];
        let roots: Vec<usize> = self.roots.iter().copied().filter(|i| shown(*i)).collect();
        let mut gone = Vec::new();
        self.roots.iter().filter(|i| !shown(**i)).for_each(|i| self.count(*i, &mut gone));
        for (k, i) in roots.iter().enumerate() {
            let last = k + 1 == roots.len() && gone.is_empty();
            self.node(*i, "  ", self.branched.then_some(last), shown, compact, &mut out);
        }
        if !gone.is_empty() {
            let n = |k: Kind| gone.iter().filter(|g| **g == k).count();
            let said: Vec<String> = [(Kind::Failed, "failed"), (Kind::Asks, "waiting on you"), (Kind::Running, "running"), (Kind::Waiting, "waiting"), (Kind::Todo, "to do"), (Kind::Done, "done")]
                .into_iter()
                .filter(|(k, _)| n(*k) > 0)
                .enumerate()
                .map(|(i, (k, word))| format!("{}{} {word}", n(k), if i == 0 { " more" } else { "" }))
                .collect();
            out.push(fit(Line::from(Span::styled(format!("  {}… {}", if self.branched { "╰─ " } else { "" }, said.join(" · ")), self.dim)), self.width));
        }
        out
    }

    fn node(&self, i: usize, lead: &str, branch: Option<bool>, shown: &dyn Fn(usize) -> bool, compact: bool, out: &mut Vec<Line<'static>>) {
        let n = &self.nodes[i];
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
            right.insert(0, Span::styled(format!("{} below  ", hidden.len()), self.dim));
        }
        let detail = n.detail.as_deref().unwrap_or("");
        let prefix = vec![Span::styled(head.clone(), self.dim), n.glyph.clone(), Span::raw(" ")];
        if compact {
            let mut left = prefix;
            left.push(Span::styled(n.text.clone(), n.style));
            if !detail.is_empty() {
                left.push(Span::styled(format!("  {detail}"), self.dim));
            }
            out.push(flush(left, right, self.width));
        } else {
            if right.is_empty() {
                // room for a long plan item's second line
                let pw = crate::render::w(&head) + 2;
                for (k, l) in crate::render::wrap(&n.text, self.width.saturating_sub(pw).max(4), if n.kind == Kind::Running { 2 } else { 1 }).into_iter().enumerate() {
                    let mut spans = if k == 0 { prefix.clone() } else { vec![Span::styled(format!("{below}{}", if kids.is_empty() { "  " } else { "│ " }), self.dim)] };
                    spans.push(Span::styled(l, n.style));
                    out.push(fit(Line::from(spans), self.width));
                }
            } else {
                let mut left = prefix;
                left.push(Span::styled(n.text.clone(), n.style));
                out.push(flush(left, right, self.width));
            }
            if !detail.is_empty() {
                let bar = Span::styled(format!("{below}{}", if kids.is_empty() { "  " } else { "│ " }), self.dim);
                out.extend(wrapped(bar.clone(), detail, self.dim, self.width, n.detail_rows).into_iter().enumerate().map(|(k, mut l)| {
                    // the branch runs on beside every line of it
                    if k > 0 {
                        l.spans[0] = bar.clone();
                    }
                    fit(l, self.width)
                }));
            }
        }
        for (k, kid) in kids.iter().enumerate() {
            self.node(*kid, &below, Some(k + 1 == kids.len()), shown, compact, out);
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
            let out: Vec<String> = tree.fitted(rows).iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
            assert!(out.len() <= rows, "{rows}: {out:#?}");
            // the failure, and the one it hangs from
            assert!(out.iter().any(|l| l.contains("✗ Helper 13")) && out.iter().any(|l| l.contains("Helper 12")), "{rows}: {out:#?}");
            let named = out.iter().filter(|l| l.contains("Helper ")).count();
            let folded: usize = out.iter().find(|l| l.contains(" more ")).map_or(0, |l| l.split_whitespace().find_map(|w| w.parse().ok()).unwrap());
            assert_eq!(named + folded, 14, "{rows}: every helper is drawn or counted\n{out:#?}");
        }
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
