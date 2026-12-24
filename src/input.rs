//! What the pane's keys and mouse do: a click opens the artifact or the agent drawn under
//! it, a right-click previews an artifact, and the keyboard walks the same targets. Pure
//! apart from [`Effects`], which the view gives the real world and tests a recorder.
//!
//! What each key and click does is looked up in [`crate::keys`]; here is how it is done.

use crate::gloss::{Asking, Hit, HitTarget, Place, Ui};
use crate::draft::Draft;
use crate::keys::{self, Act, Press};
use crate::open::{self, Display, Refusal, Target};
use crate::viewmodel::{ArtifactGroupRow, ArtifactRow, Ask, ViewModel};
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A click this soon after the pane gained focus is the click that focused it.
const FOCUS_CLICK: Duration = Duration::from_millis(300);
/// How long the footer says what happened.
const FOOTER: Duration = Duration::from_secs(5);
/// One open per artifact per this long (a double-click opens one window).
const AGAIN: Duration = Duration::from_secs(1);
/// A click this soon after one that opened a page is the second of a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What the world does for the pane; tests record it.
pub trait Effects {
    /// Where an opened file or link would appear.
    fn display(&mut self) -> Display;
    /// Open a checked target with the desktop's default app (detached).
    fn open(&mut self, target: &Target) -> std::io::Result<()>;
    /// A text file in the editor, in a popup over the session; `back` as `preview`'s.
    fn edit(&mut self, path: &std::path::Path, back: bool) -> std::io::Result<()>;
    /// Show `agent-status preview ARGS…` in a popup over the session; `back` first gives
    /// focus back to the pane the click came from.
    fn preview(&mut self, args: &[String], title: &str, back: bool) -> std::io::Result<()>;
    /// Put text on the clipboard.
    fn copy(&mut self, text: &str);
    /// Give focus back to the pane the click came from.
    fn back(&mut self);
    /// Give focus to the pane the session itself is in; whether that worked.
    fn go(&mut self) -> bool;
}

/// The real world: the desktop's default app, tmux's popup and panes, the clipboard.
pub struct Live {
    pub desk: open::Desktop,
    /// The `agent-status` binary that draws the popup.
    pub exe: String,
    /// The tmux pane the session itself is in.
    pub session: Option<String>,
}

/// What is typed, or picked, for an agent.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub to: String,
    pub text: String,
    /// The question it answers.
    pub answers: Option<crate::inbox::Asked>,
}

impl Effects for Live {
    fn display(&mut self) -> Display {
        self.desk.display()
    }
    fn open(&mut self, target: &Target) -> std::io::Result<()> {
        self.desk.open(target)
    }
    fn edit(&mut self, path: &std::path::Path, back: bool) -> std::io::Result<()> {
        self.desk.edit(path, back)
    }
    fn preview(&mut self, args: &[String], title: &str, back: bool) -> std::io::Result<()> {
        let mut cmd = vec![self.exe.clone(), "preview".into()];
        cmd.extend(args.iter().cloned());
        self.desk.popup(&cmd, title, back)
    }
    fn copy(&mut self, text: &str) {
        self.desk.copy(text)
    }
    fn back(&mut self) {
        if let Some(a) = self.desk.host.last_pane_args() {
            let _ = self.desk.runner.spawn("tmux", &a, &[]);
        }
    }
    fn go(&mut self) -> bool {
        let args = self.session.as_deref().and_then(|p| self.desk.host.go_args(p));
        args.and_then(|a| crate::host::tmux::run(&a.iter().map(String::as_str).collect::<Vec<_>>())).is_some_and(|o| o.status.success())
    }
}

/// The link a terminal opens on shift+click for what `t` stands for: a page's URL, a
/// file's `file://` URI; none for a set's row or a commit.
pub fn link_for(vm: &ViewModel, t: HitTarget, host: &str) -> Option<String> {
    let (_, _, it) = item(vm, t)?;
    let it = it?;
    if matches!(it.kind.as_str(), "commit" | "merge" | "push") {
        return None;
    }
    if open::is_link(&it.target) {
        Some(it.target.clone())
    } else if it.target.starts_with('/') && !it.target.chars().any(char::is_control) {
        Some(open::file_uri(host, &it.target))
    } else {
        None
    }
}

/// Wrap each single-width cell of every linked target in an OSC 8 link (each cell
/// whole, so a partial redraw never splits one).
pub fn link_cells(buf: &mut ratatui::buffer::Buffer, hits: &[Hit], link: &dyn Fn(HitTarget) -> Option<String>) {
    use ratatui::buffer::CellDiffOption;
    use unicode_width::UnicodeWidthStr;
    let area = buf.area;
    for h in hits {
        let Some(uri) = link(h.target) else { continue };
        let id = uri.bytes().fold(5381u32, |a, b| a.wrapping_mul(33) ^ b as u32);
        for x in h.cols.clone() {
            if h.row >= area.height || x >= area.width {
                continue;
            }
            let cell = &mut buf[(area.x + x, area.y + h.row)];
            let sym = cell.symbol();
            // a wide character's cells, or one already linked, stay as they are
            if sym.starts_with('\x1b') || (sym.width() != 1 && !sym.starts_with('\u{10EEEE}')) {
                continue;
            }
            let wrapped = open::osc8_cell(id, &uri, sym);
            cell.set_symbol(&wrapped);
            cell.set_diff_option(CellDiffOption::ForcedWidth(std::num::NonZeroU16::MIN));
        }
    }
}

/// What the view does after an input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Nothing,
    Redraw,
    /// Scroll "since you looked" by this many rows.
    Scroll(isize),
    Top,
    /// Ask the agents (on a page: its own) for a fresh status, and read the log again.
    Refresh,
    /// Send [`Controller::letter`].
    Send,
    Quit,
}

#[derive(Debug, Default)]
pub struct Controller {
    focused: bool,
    focus_at: Option<Instant>,
    cursor: Option<HitTarget>,
    press: Option<(MouseButton, Option<HitTarget>, bool)>,
    footer: Option<(String, Instant, Duration)>,
    open: Vec<String>,
    closed: Vec<String>,
    /// All artifacts are listed, until the user is done with the pane.
    all: bool,
    opened: HashMap<String, Instant>,
    /// A set picked by its digit: its pictures answer to their letters, for one key.
    picked: Option<usize>,
    /// The first of two keys, as the `z` of `z a`.
    first: Option<char>,
    /// The agent whose page is open, by id; None is the pane.
    page: Option<String>,
    /// Where that page is scrolled to, in rows from its end, and how it was last drawn.
    from_end: Option<usize>,
    place: Place,
    /// Where the cursor was when it opened the page, to go on from there.
    left: Option<HitTarget>,
    /// When a click last changed the page.
    turned: Option<Instant>,
    /// Why `r` asked nobody, and since when that is shown.
    notice: Option<(String, Instant)>,
    /// The window with the keys, scrolled to this row, and how it was last drawn.
    help: Option<usize>,
    window: Place,
    /// What was typed to each agent and not sent, by its id, and whether the box with the
    /// page's own is open.
    drafts: HashMap<String, Draft>,
    writing: bool,
    /// The window with the answers to a question, and the answer picked there that is to go.
    asking: Option<Asking>,
    picked_answer: Option<String>,
}

/// The rows of a question: its answers, and "something else".
fn rows(a: &Asking) -> usize {
    a.ask.answers.len() + 1
}

/// The artifact `t` stands for: its set's place, the set, and the item (None: the set).
fn item(vm: &ViewModel, t: HitTarget) -> Option<(usize, &ArtifactGroupRow, Option<&ArtifactRow>)> {
    let gi = t.group()?;
    let g = vm.artifacts.get(gi)?;
    Some((gi, g, t.item().and_then(|i| g.items.get(i))))
}

/// The targets in drawing order, each once: in its own row, not where free space repeats it.
fn order(hits: &[Hit]) -> Vec<HitTarget> {
    let mut out: Vec<HitTarget> = Vec::new();
    // the line to write in and the question have keys of their own
    let mut rows: Vec<&Hit> = hits.iter().filter(|h| !h.again && !matches!(h.target, HitTarget::Write | HitTarget::Ask | HitTarget::Answer(_))).collect();
    rows.sort_by_key(|h| (h.row, h.cols.start));
    for h in rows {
        if !out.contains(&h.target) {
            out.push(h.target);
        }
    }
    out
}

/// The key of what is typed to a question.
fn about(a: &Ask) -> String {
    format!("?{} {}", a.by, a.since)
}

impl Controller {
    pub fn new() -> Controller {
        Controller::default()
    }

    /// What the renderer needs from here.
    pub fn ui(&self, now: Instant) -> Ui {
        Ui {
            focused: self.focused,
            cursor: self.cursor.filter(|_| self.focused),
            footer: self.footer.as_ref().filter(|(_, at, d)| now.duration_since(*at) < *d).map(|(s, ..)| s.clone()),
            open: self.open.clone(),
            closed: self.closed.clone(),
            all: self.all,
            from_end: self.from_end,
            help: self.help,
            draft: self.addressed().and_then(|k| self.drafts.get(&k)).cloned(),
            asking: self.asking.clone(),
            writing: self.writing,
            notice: self.notice.as_ref().filter(|(_, at)| now.duration_since(*at) < FOOTER).map(|(s, _)| s.clone()),
        }
    }

    /// Say, where the count of answers would be, why `r` asked nobody.
    pub fn notice(&mut self, s: impl Into<String>, now: Instant) {
        self.notice = Some((s.into(), now));
    }

    /// The agent whose page is open.
    pub fn page(&self) -> Option<&str> {
        self.page.as_deref()
    }

    /// Where the page stood in the frame just drawn; None when the pane was drawn, for want
    /// of an agent by that name.
    pub fn drew(&mut self, place: Option<Place>) {
        match place {
            Some(p) => self.place = p,
            None => (self.page, self.from_end, self.writing) = (None, None, self.writing && self.asking.is_some()),
        }
    }

    /// Where the window over the pane stood in the frame just drawn; None when there was none.
    pub fn popped(&mut self, place: Option<Place>) {
        if place.is_none() && self.asking.is_some() {
            self.close();
        }
        self.help = self.help.filter(|_| place.is_some());
        self.window = place.unwrap_or_default();
    }

    /// Open an agent's page at its top, or (None) go back to the pane.
    fn turn(&mut self, to: Option<String>) -> Outcome {
        self.cursor = self.left.take().filter(|_| to.is_none());
        self.close();
        (self.page, self.from_end) = (to, None);
        Outcome::Top
    }

    /// What a box would be for, as the key of its draft: the question, or the page's agent.
    fn addressed(&self) -> Option<String> {
        self.asking.as_ref().map(|a| about(&a.ask)).or(self.page.clone())
    }

    /// What is typed there.
    fn draft(&mut self) -> &mut Draft {
        self.drafts.entry(self.addressed().unwrap_or_default()).or_default()
    }

    /// What the box says or the user picked, and to whom.
    pub fn letter(&self) -> Option<Letter> {
        let typed = || Some(self.drafts.get(&self.addressed()?)?.text().to_string());
        let Some(a) = &self.asking else { return Some(Letter { to: self.page.clone()?, text: typed()?, answers: None }) };
        let answers = Some(crate::inbox::Asked { question: a.ask.question.clone(), since: a.ask.since });
        Some(Letter { to: a.ask.by.clone(), text: self.picked_answer.clone().or_else(typed)?, answers })
    }

    /// Open the window for a question, on its guess.
    fn ask(&mut self, a: &Ask) {
        let row = a.answers.iter().position(|x| x.guess).unwrap_or(0);
        (self.asking, self.writing, self.help, self.cursor) = (Some(Asking { ask: a.clone(), row }), false, None, None);
        self.footer = None;
    }

    /// Close it; what was typed stays with the question.
    fn close(&mut self) {
        (self.asking, self.picked_answer, self.writing) = (None, None, false);
    }

    /// Close it for the user. Words typed to a question that is gone go along to what the
    /// agent asks now, or else to the box on its page, where they are seen and not yet sent.
    fn leave(&mut self, vm: &ViewModel) {
        if let Some(a) = self.asking.as_ref().filter(|a| vm.gone(&a.ask).is_some()) {
            let to = vm.asks.iter().find(|x| x.by == a.ask.by && x.here()).map_or(a.ask.by.clone(), about);
            if let Some(d) = self.drafts.remove(&about(&a.ask)).filter(|d| !d.text().trim().is_empty()) {
                self.drafts.entry(to).or_insert(d);
            }
        }
        self.close();
    }

    /// Say why it can't go; what was typed stays.
    pub fn not_sent(&mut self, why: String, now: Instant) {
        self.picked_answer = None;
        self.say(why, now);
    }

    /// The letter is on its way: the box is done with it.
    pub fn sent(&mut self) {
        self.drafts.remove(&self.addressed().unwrap_or_default());
        self.close();
    }

    /// The page `by` places on from this one; the pane comes before the first and after the
    /// last.
    fn flip(&mut self, by: isize, vm: &ViewModel) -> Outcome {
        let ids: Vec<&str> = vm.pages().into_iter().map(|i| vm.everyone[i].id.as_str()).collect();
        let here = self.page().and_then(|p| ids.iter().position(|id| *id == p)).map_or(0, |i| i as isize + 1);
        let to = (here + by).rem_euclid(ids.len() as isize + 1) as usize;
        self.left = None;
        self.turn(to.checked_sub(1).map(|i| ids[i].to_string()))
    }

    /// Scroll the window with the keys, or else the page. At its top a page follows what
    /// comes in there, elsewhere it stands still.
    fn scroll(&mut self, by: isize) -> Outcome {
        if self.help.is_some() {
            self.window.top = self.window.top.saturating_add_signed(by).min(self.window.last);
            self.help = Some(self.window.top);
            return Outcome::Redraw;
        }
        let to = self.place.top.saturating_add_signed(by).min(self.place.last);
        self.from_end = (to > 0).then(|| self.place.len - to);
        self.place.top = to;
        Outcome::Redraw
    }

    fn say(&mut self, s: impl Into<String>, now: Instant) {
        self.footer = Some((s.into(), now, FOOTER));
    }

    /// One input, against the frame last drawn (`vm`, `hits`).
    pub fn handle(&mut self, ev: &Event, vm: &ViewModel, hits: &[Hit], now: Instant, fx: &mut dyn Effects) -> Outcome {
        match ev {
            Event::FocusGained => {
                self.focused = true;
                self.focus_at = Some(now);
                Outcome::Redraw
            }
            Event::FocusLost => {
                self.focused = false;
                self.cursor = None;
                self.press = None;
                // a pane left scrolled, or under the keys, would hide what is new
                (self.help, self.all) = (None, false);
                if !self.writing {
                    self.close();
                }
                Outcome::Top
            }
            Event::Mouse(m) => {
                // the window with the keys lies over what else there is
                let at = crate::gloss::hit_at(hits, m.column, m.row).filter(|_| self.help.is_none());
                match m.kind {
                    MouseEventKind::Down(b @ (MouseButton::Left | MouseButton::Right)) => {
                        let came = self.focus_at.is_some_and(|f| now.duration_since(f) < FOCUS_CLICK);
                        self.focus_at = None;
                        let double = self.turned.is_some_and(|t| now.duration_since(t) < DOUBLE_CLICK);
                        self.press = (!double).then_some((b, at, came));
                        // the click that focused the pane on nothing: stay, for the keys
                        Outcome::Nothing
                    }
                    MouseEventKind::Up(b) => {
                        let Some((pb, t, came)) = self.press.take() else { return Outcome::Nothing };
                        // most of the pane is its now card: a click there may only focus it
                        let only_focus = came && self.page.is_none() && t == Some(HitTarget::Agent(0));
                        if pb != b || at != t || only_focus {
                            return Outcome::Nothing;
                        }
                        let click = if b == MouseButton::Left { Press::Click } else { Press::RightClick };
                        match keys::find(self.place_of(t), |p| p == click) {
                            Some(act) => self.act(act, t, Some(came), vm, hits, now, fx),
                            None => Outcome::Nothing,
                        }
                    }
                    MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                        let wheel = if m.kind == MouseEventKind::ScrollDown { Press::WheelDown } else { Press::WheelUp };
                        keys::find(self.place_of(None), |p| p == wheel).map_or(Outcome::Nothing, |act| self.act(act, None, None, vm, hits, now, fx))
                    }
                    _ => Outcome::Nothing,
                }
            }
            // a paste is text, never keys
            Event::Paste(s) if self.writing => {
                self.draft().insert(s);
                Outcome::Redraw
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => self.key(k.code, k.modifiers, vm, hits, now, fx),
            _ => Outcome::Nothing,
        }
    }

    /// Where a press is, for the table: on the pane or a page, with `t` highlighted or clicked.
    fn place_of(&self, t: Option<HitTarget>) -> u16 {
        let on = match t {
            _ if self.asking.is_some() => return keys::ANSWERS,
            _ if self.help.is_some() => return keys::POPUP,
            Some(HitTarget::Ask) => return keys::ASKED,
            None => keys::FREE,
            Some(HitTarget::Artifact { .. } | HitTarget::Earlier) => keys::ARTIFACT,
            Some(HitTarget::Agent(_) | HitTarget::Overview) => keys::AGENT,
            Some(HitTarget::Write | HitTarget::Answer(_)) => keys::LINE,
        };
        on & if self.page.is_some() { keys::PAGE } else { keys::PANE }
    }

    fn key(&mut self, code: KeyCode, mods: KeyModifiers, vm: &ViewModel, hits: &[Hit], now: Instant, fx: &mut dyn Effects) -> Outcome {
        let (picked, first) = (self.picked.take(), self.first.take());
        // a cursor whose target is no longer drawn is gone
        if self.cursor.is_some_and(|c| !order(hits).contains(&c)) {
            self.cursor = None;
        }
        let at = if self.writing { keys::BOX } else { self.place_of(self.cursor) };
        let [ctrl, alt, shift] = [KeyModifiers::CONTROL, KeyModifiers::ALT, KeyModifiers::SHIFT].map(|m| mods.contains(m));
        let plain = !ctrl && !alt;
        let typed = match code {
            KeyCode::Char(c) if plain => Some(c),
            _ => None,
        };
        if let Some(c) = typed.filter(|_| self.writing) {
            self.draft().insert(&c.to_string());
            return Outcome::Redraw;
        }
        // the letter of a picture right after its set's number, and the second of two keys,
        // go before what either does alone
        let picture = picked.and_then(|group| {
            let item = vm.artifacts.get(group)?.items.iter().position(|i| typed.is_some_and(|c| i.name == c.to_string()))?;
            Some(HitTarget::Artifact { group, item: Some(item) })
        });
        let row = typed.and_then(|c| c.to_digit(10)?.checked_sub(1)).map(|d| HitTarget::Artifact { group: d as usize, item: None });
        let second = |p: Press| matches!((p, first, typed), (Press::Then(a, b), Some(x), Some(y)) if (a, b) == (x, y));
        let alone = |p: Press| match p {
            // shift+⏎ is no ⏎; of a capital, or shift+tab, the key itself says it
            Press::Key(k) => plain && k == code && !(shift && k == KeyCode::Enter),
            Press::Shift(k) => plain && shift && k == code,
            Press::Alt(k) => alt && !ctrl && k == code,
            Press::Ctrl(c) => ctrl && code == KeyCode::Char(c),
            Press::Digit => row.is_some(),
            _ => false,
        };
        let act = keys::find(at, |p| p == Press::Letter && picture.is_some()).or_else(|| keys::find(at, second)).or_else(|| keys::find(at, alone));
        let Some(act) = act else {
            self.first = typed.filter(|c| keys::find(at, |p| matches!(p, Press::Then(a, _) if a == *c)).is_some());
            return Outcome::Nothing;
        };
        let t = match act {
            Act::Picture => picture,
            Act::Number => row,
            Act::Nth => row.and_then(HitTarget::group).map(HitTarget::Answer),
            _ => self.cursor,
        };
        self.act(act, t, None, vm, hits, now, fx)
    }

    /// Do it, to `t`: what is highlighted, or was clicked. `click`: it was the mouse, and
    /// whether that click also gave the pane its focus, which then goes back.
    #[allow(clippy::too_many_arguments)]
    fn act(&mut self, act: Act, t: Option<HitTarget>, click: Option<bool>, vm: &ViewModel, hits: &[Hit], now: Instant, fx: &mut dyn Effects) -> Outcome {
        let targets = order(hits);
        let step = |cur: Option<HitTarget>, by: isize| -> Option<HitTarget> {
            let i = cur.and_then(|c| targets.iter().position(|t| *t == c)).map_or(0, |i| i.saturating_add_signed(by));
            targets.get(i.min(targets.len().saturating_sub(1))).copied()
        };
        let set = |gi: usize| vm.artifacts.get(gi).is_some_and(|g| g.items.len() > 1 || g.title.is_some());
        let (page, came) = (self.page.is_some(), click == Some(true));
        let scrolls = page || self.help.is_some();
        let room = if self.help.is_some() { self.window } else { self.place }.room as isize;
        match (act, t) {
            (Act::Scroll(by), _) if scrolls => return self.scroll(by),
            (Act::Scroll(by), _) => return Outcome::Scroll(by),
            // two rows stay in sight, to keep the thread
            (Act::Screen(n), _) => return self.scroll(n * (room - 2).max(1)),
            (Act::Half(n), _) => return self.scroll(n * room / 2),
            (Act::Top, _) if scrolls => return self.scroll(isize::MIN),
            (Act::Top, _) => return Outcome::Top,
            (Act::End, _) => return self.scroll(isize::MAX),
            (Act::Step(_), _) if targets.is_empty() => self.say("nothing to open yet", now),
            // the artifacts first, as the agents have keys of their own
            (Act::Step(_), _) if self.cursor.is_none() => self.cursor = targets.iter().copied().find(|t| t.group().is_some()).or(step(None, 0)),
            (Act::Step(by), _) => {
                let to = step(self.cursor, by);
                // at the last row in sight the page moves on under it
                if page && to == self.cursor {
                    self.scroll(by);
                }
                self.cursor = to;
            }
            (Act::First, _) => self.cursor = step(None, 0),
            (Act::Unmark, _) => self.cursor = None,
            (Act::Flip(by), _) => return self.flip(by, vm),
            (Act::Back, _) => return self.turn(None),
            // an agent's page: the pane keeps the focus, to scroll it and to write
            (Act::Open, Some(HitTarget::Agent(_) | HitTarget::Overview)) => {
                let to = if let Some(HitTarget::Agent(i)) = t { vm.everyone.get(i).map(|w| w.id.clone()) } else { None };
                let from = self.cursor.filter(|_| !page && click.is_none());
                if click.is_some() {
                    (self.turned, self.left) = (Some(now), None);
                }
                let out = self.turn(to);
                self.left = from;
                return out;
            }
            (Act::Open | Act::Fold, Some(HitTarget::Earlier)) => {
                self.all = !self.all;
                // on to the first of those that were not there
                let first = vm.artifacts.iter().position(|g| !g.current && !self.open.contains(&g.name)).filter(|_| self.all && self.cursor.is_some());
                self.cursor = first.map(|group| HitTarget::Artifact { group, item: (!set(group)).then_some(0) });
            }
            (Act::Preview | Act::Copy, Some(HitTarget::Earlier)) => return Outcome::Nothing,
            (Act::Open | Act::Picture | Act::Preview, Some(t)) => {
                if !came {
                    self.cursor = Some(t);
                }
                // a set's own row: a click unfolds it, the keys show all its pictures
                if act == Act::Preview || t.item().is_none() && click.is_none() {
                    self.preview(t, vm, came, now, fx);
                } else {
                    self.open(t, vm, hits, came, now, fx);
                }
            }
            (Act::Copy, Some(t)) => self.copy(t, vm, now, fx),
            (Act::Newest, _) => match vm.artifacts.iter().position(crate::menu::opens) {
                Some(group) if set(group) => self.preview(HitTarget::Artifact { group, item: None }, vm, false, now, fx),
                Some(group) => self.open(HitTarget::Artifact { group, item: Some(0) }, vm, hits, false, now, fx),
                None => self.say("nothing to open yet", now),
            },
            (Act::Number, Some(HitTarget::Artifact { group, .. })) => {
                if !targets.iter().any(|t| t.group() == Some(group)) {
                    return Outcome::Nothing;
                }
                let t = HitTarget::Artifact { group, item: (!set(group)).then_some(0) };
                self.cursor = Some(t);
                if !set(group) {
                    self.open(t, vm, hits, false, now, fx);
                    return Outcome::Redraw;
                }
                // a closed set opens; an open one stays open
                if !targets.iter().any(|t| t.group() == Some(group) && t.item().is_some()) {
                    self.toggle(group, vm, hits);
                }
                self.picked = Some(group);
            }
            (Act::Fold, _) => {
                // the cursor's set, else the first there is
                if let Some(group) = self.cursor.and_then(HitTarget::group).or_else(|| targets.iter().filter_map(|t| t.group()).find(|g| set(*g))).filter(|g| set(*g)) {
                    self.toggle(group, vm, hits);
                    self.cursor = self.cursor.map(|_| HitTarget::Artifact { group, item: None });
                }
            }
            (Act::Write, _) => {
                let to = if let Some(HitTarget::Agent(i)) = t { vm.everyone.get(i).map(|w| w.id.clone()) } else { self.page.clone() };
                let Some(to) = to else { return Outcome::Nothing };
                if self.page() != Some(&to) {
                    let from = self.cursor.filter(|_| !page);
                    self.turn(Some(to));
                    self.left = from;
                }
                self.writing = true;
                self.cursor = None;
                return Outcome::Top;
            }
            (Act::Send, _) if self.letter().is_some_and(|l| !l.text.trim().is_empty()) => return Outcome::Send,
            (Act::Send | Act::Shut, _) => self.writing = false,
            (Act::NewLine, _) => self.draft().insert("\n"),
            (Act::Edit(e), _) => {
                let across = if self.asking.is_some() { self.window.across } else { self.place.across };
                self.draft().edit(e, across);
            }
            (Act::Ask, _) => {
                if click.is_some() {
                    // a second click must not fall on an answer
                    self.turned = Some(now);
                }
                match vm.asks.first() {
                    None => self.notice("no question is up", now),
                    Some(a) if a.here() => self.ask(a),
                    Some(a) if a.place.is_empty() => self.notice("this session has ended: nobody is there to read an answer", now),
                    Some(_) if fx.go() => self.help = None,
                    Some(_) => self.notice("answer this in the session itself", now),
                }
            }
            (Act::Pick(by), _) => {
                if let Some(a) = &mut self.asking {
                    a.row = a.row.saturating_add_signed(by).min(rows(a) - 1);
                }
            }
            (Act::Next(by), _) => {
                let open: Vec<&Ask> = vm.asks.iter().filter(|a| a.here()).collect();
                let Some(a) = self.asking.as_ref().filter(|_| !open.is_empty()) else { return Outcome::Nothing };
                let here = open.iter().position(|x| x.is(&a.ask));
                let to = here.map_or(0, |i| (i as isize + by).rem_euclid(open.len() as isize) as usize);
                if here != Some(to) {
                    self.leave(vm);
                    self.ask(open[to]);
                }
            }
            (Act::Leave, _) => self.leave(vm),
            (Act::Choose | Act::Nth, t) => {
                let Some(a) = &mut self.asking else { return Outcome::Nothing };
                let row = match t {
                    Some(HitTarget::Answer(i)) => i,
                    _ if act == Act::Choose && click.is_none() => a.row,
                    _ => return Outcome::Nothing,
                };
                if row >= rows(a) || vm.gone(&a.ask).is_some() {
                    return Outcome::Nothing;
                }
                a.row = row;
                let Some(x) = a.ask.answers.get(row) else {
                    self.writing = true;
                    return Outcome::Redraw;
                };
                self.picked_answer = Some(x.text.clone());
                return Outcome::Send;
            }
            (Act::Refresh, _) => return Outcome::Refresh,
            (Act::Help, _) => (self.help, self.window) = (if self.help.is_some() { None } else { Some(0) }, Place::default()),
            (Act::Quit, _) => return Outcome::Quit,
            (Act::Open | Act::Picture | Act::Preview | Act::Copy | Act::Number, _) => return Outcome::Nothing,
        }
        Outcome::Redraw
    }

    /// Open a set drawn closed, close one drawn open.
    fn toggle(&mut self, gi: usize, vm: &ViewModel, hits: &[Hit]) {
        let shown = hits.iter().any(|h| !h.again && h.target.group() == Some(gi) && h.target.item().is_some());
        self.keep(gi, vm, !shown);
    }

    /// Draw a set open (or closed) from now on, whatever its age.
    fn keep(&mut self, gi: usize, vm: &ViewModel, open: bool) {
        let Some(g) = vm.artifacts.get(gi) else { return };
        self.open.retain(|n| *n != g.name);
        self.closed.retain(|n| *n != g.name);
        if open { &mut self.open } else { &mut self.closed }.push(g.name.clone());
    }

    /// Open what `t` stands for; a set's own row opens or closes the set.
    fn open(&mut self, t: HitTarget, vm: &ViewModel, hits: &[Hit], back: bool, now: Instant, fx: &mut dyn Effects) {
        match item(vm, t) {
            Some((gi, _, None)) => self.toggle(gi, vm, hits),
            Some((gi, g, Some(it))) => {
                // a set clicked into stays open once seen, to pick among its pictures
                if g.items.len() > 1 || g.title.is_some() {
                    self.keep(gi, vm, true);
                }
                let shown = std::path::Path::new(&it.target).file_name().and_then(|n| n.to_str()).filter(|_| !open::is_link(&it.target)).unwrap_or(if it.kind == "page" { &it.name } else { &it.target }).to_string();
                match open::target(&it.kind, &it.target, it.temporary) {
                    Err(r) => self.say(format!("not opened: {}", r.words()), now),
                    Ok(_) if self.opened.get(&it.target).is_some_and(|at| now.duration_since(*at) < AGAIN) => {}
                    // text opens in the editor over the session, wherever the display is
                    Ok(Target::File(p)) if open::look(&p) == open::Look::Text && fx.edit(&p, back).is_ok() => {
                        self.opened.insert(it.target.clone(), now);
                        self.say(format!("opened {}", open::short(&shown)), now);
                        return; // the popup gave focus back itself
                    }
                    Ok(target) => match fx.display() {
                        Display::Local => match fx.open(&target) {
                            Ok(()) => {
                                self.opened.insert(it.target.clone(), now);
                                self.say(format!("opened {}", open::short(&shown)), now);
                            }
                            Err(e) => self.say(format!("not opened: {e}"), now),
                        },
                        d => {
                            let why = if d == Display::Ssh { "no display here (ssh)" } else { "no display here" };
                            let how = if matches!(target, Target::Link(_)) { "y copies the link · shift+click opens it on your machine" } else { "p previews · y copies the path" };
                            self.say(format!("not opened: {why} · {how}"), now);
                        }
                    },
                }
            }
            None => {}
        }
        if back {
            fx.back();
        }
    }

    /// Preview what `t` stands for in a popup; a set's row previews its pictures.
    fn preview(&mut self, t: HitTarget, vm: &ViewModel, back: bool, now: Instant, fx: &mut dyn Effects) {
        let Some((gi, g, it)) = item(vm, t) else { return };
        if g.items.len() > 1 || g.title.is_some() {
            self.keep(gi, vm, true);
        }
        let mut args: Vec<String> = Vec::new();
        let title;
        match it {
            None => {
                let paths: Vec<String> = g.items.iter().filter_map(|i| open::file(&i.target, i.temporary).ok()).map(|p| p.to_string_lossy().into()).collect();
                if paths.is_empty() {
                    self.say("not previewed: none of the set's files is here", now);
                    if back {
                        fx.back();
                    }
                    return;
                }
                title = g.title.clone().unwrap_or_else(|| g.name.clone());
                args.extend(paths);
            }
            Some(it) => match open::target(&it.kind, &it.target, it.temporary) {
                Err(r) => {
                    let r = if r == Refusal::Commit { "commits preview nothing yet · y copies the hash".to_string() } else { r.words() };
                    self.say(format!("not previewed: {r}"), now);
                    if back {
                        fx.back();
                    }
                    return;
                }
                Ok(Target::Link(url)) => {
                    title = it.name.clone();
                    args.extend(["--link".to_string(), url, "--name".into(), it.name.clone()]);
                }
                Ok(Target::File(p)) => {
                    title = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into());
                    args.push(p.to_string_lossy().into());
                }
            },
        }
        match fx.preview(&args, &title, back) {
            Ok(()) => self.footer = None,
            Err(e) => self.say(format!("not previewed: {e}"), now),
        }
    }

    fn copy(&mut self, t: HitTarget, vm: &ViewModel, now: Instant, fx: &mut dyn Effects) {
        let Some((_, g, it)) = item(vm, t) else { return };
        let text = match it {
            Some(it) => it.target.clone(),
            // a set: the folder its files are in
            None => match g.items.first().and_then(|i| std::path::Path::new(&i.target).parent()) {
                Some(d) if g.items.iter().all(|i| std::path::Path::new(&i.target).parent() == Some(d)) => d.to_string_lossy().into(),
                _ => g.items.iter().map(|i| i.target.as_str()).collect::<Vec<_>>().join("\n"),
            },
        };
        fx.copy(&text);
        self.say(format!("copied {}", open::short(&text.replace('\n', " "))), now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewmodel::{ArtifactGroupRow, ArtifactRow};
    use ratatui::crossterm::event::{KeyEvent, MouseEvent};

    #[derive(Default)]
    struct Rec {
        display: Option<Display>,
        no_popup: bool,
        log: Vec<String>,
    }
    impl Effects for Rec {
        fn display(&mut self) -> Display {
            self.display.unwrap_or(Display::Local)
        }
        fn open(&mut self, t: &Target) -> std::io::Result<()> {
            self.log.push(format!("open {t:?}"));
            Ok(())
        }
        fn edit(&mut self, p: &std::path::Path, back: bool) -> std::io::Result<()> {
            if self.no_popup {
                return Err(std::io::Error::other("no tmux"));
            }
            self.log.push(format!("edit {} back={back}", p.display()));
            Ok(())
        }
        fn preview(&mut self, args: &[String], title: &str, back: bool) -> std::io::Result<()> {
            self.log.push(format!("preview {args:?} {title} back={back}"));
            Ok(())
        }
        fn copy(&mut self, text: &str) {
            self.log.push(format!("copy {text}"));
        }
        fn back(&mut self) {
            self.log.push("back".into());
        }
        fn go(&mut self) -> bool {
            self.log.push("go".into());
            !self.no_popup
        }
    }

    fn row(kind: &str, name: &str, target: &str) -> ArtifactRow {
        ArtifactRow { kind: kind.into(), name: name.into(), target: target.into(), ..Default::default() }
    }
    fn group(name: &str, title: Option<&str>, items: Vec<ArtifactRow>) -> ArtifactGroupRow {
        ArtifactGroupRow { name: name.into(), title: title.map(str::to_string), items, new: true, ..Default::default() }
    }

    /// A doc, a set of two pictures, a page and a commit, as drawn in rows 1–6.
    fn fixture() -> (tempfile::TempDir, ViewModel, Vec<Hit>) {
        let d = tempfile::tempdir().unwrap();
        let file = |n: &str| {
            let p = d.path().join(n);
            std::fs::write(&p, b"x").unwrap();
            p.to_string_lossy().to_string()
        };
        let doc = file("RANKED.md");
        let (a, b) = (file("a.png"), file("b.png"));
        let vm = ViewModel {
            artifacts: vec![
                group("RANKED", None, vec![row("doc", "RANKED.md", &doc)]),
                group("pick", Some("which header?"), vec![row("picture", "a", &a), row("picture", "b", &b)]),
                group("page", None, vec![row("page", "Search ranking", "https://claude.ai/artifact/0f1e")]),
                group("c", None, vec![row("commit", "feat: x", "eb291a7")]),
            ],
            ..Default::default()
        };
        let h = |row: u16, cols: std::ops::Range<u16>, group: usize, item: Option<usize>| Hit { row, cols, target: HitTarget::Artifact { group, item }, again: false };
        let hits = vec![h(1, 0..80, 0, Some(0)), h(2, 0..80, 1, None), h(3, 6..20, 1, Some(0)), h(3, 22..36, 1, Some(1)), h(4, 6..20, 1, Some(0)), h(5, 0..80, 2, Some(0)), h(6, 0..80, 3, Some(0))];
        (d, vm, hits)
    }

    fn mouse(kind: MouseEventKind, col: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent { kind, column: col, row, modifiers: KeyModifiers::NONE })
    }
    fn key(c: KeyCode) -> Event {
        Event::Key(KeyEvent::new(c, KeyModifiers::NONE))
    }
    #[allow(clippy::too_many_arguments)]
    fn click(c: &mut Controller, vm: &ViewModel, hits: &[Hit], fx: &mut Rec, b: MouseButton, col: u16, row: u16, now: Instant) -> Outcome {
        c.handle(&mouse(MouseEventKind::Down(b), col, row), vm, hits, now, fx);
        c.handle(&mouse(MouseEventKind::Up(b), col, row), vm, hits, now, fx)
    }

    #[test]
    fn a_click_that_focused_the_pane_opens_and_gives_focus_back() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 1, t0 + Duration::from_millis(5));
        // a text file: the editor in a popup, which gives focus back itself
        assert_eq!(fx.log.len(), 1, "{:?}", fx.log);
        assert!(fx.log[0].starts_with("edit /") && fx.log[0].ends_with("RANKED.md back=true"), "{:?}", fx.log);
        assert!(c.ui(t0).footer.unwrap().starts_with("opened RANKED.md"));
        // the pane already focused: it opens and keeps focus, the cursor on what was clicked
        fx.log.clear();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 70, 5, t0 + Duration::from_secs(2));
        assert_eq!(fx.log, ["open Link(\"https://claude.ai/artifact/0f1e\")"]);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget::Artifact { group: 2, item: Some(0) }));
    }

    #[test]
    fn each_picture_of_a_set_opens_by_its_cells_and_a_press_that_moves_off_does_nothing() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 25, 3, t0);
        assert!(fx.log[0].contains("b.png"), "{:?}", fx.log);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 7, 4, t0);
        assert!(fx.log[1].contains("a.png"), "{:?}", fx.log);
        // between the pictures: nothing
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 21, 3, t0);
        // pressed on a, let go on b: nothing
        c.handle(&mouse(MouseEventKind::Down(MouseButton::Left), 7, 3), &vm, &hits, t0, &mut fx);
        c.handle(&mouse(MouseEventKind::Up(MouseButton::Left), 25, 3), &vm, &hits, t0, &mut fx);
        assert_eq!(fx.log.len(), 2, "{:?}", fx.log);
        // a set clicked into stays open once seen
        assert_eq!(c.ui(t0).open, ["pick"]);
        // the set's own row closes the set drawn open, and opens it drawn closed
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 40, 2, t0);
        assert_eq!((c.ui(t0).open.len(), c.ui(t0).closed.clone()), (0, vec!["pick".to_string()]));
        let closed: Vec<Hit> = hits.iter().filter(|h| !(h.target.group() == Some(1) && h.target.item().is_some())).cloned().collect();
        click(&mut c, &vm, &closed, &mut fx, MouseButton::Left, 40, 2, t0);
        assert_eq!((c.ui(t0).open.clone(), c.ui(t0).closed.len()), (vec!["pick".to_string()], 0));
    }

    #[test]
    fn a_double_click_opens_once() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 1, t0);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 1, t0 + Duration::from_millis(200));
        assert_eq!(fx.log.len(), 1);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 1, t0 + Duration::from_millis(1500));
        assert_eq!(fx.log.len(), 2);
    }

    #[test]
    fn right_click_previews_and_commits_do_nothing_yet() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Right, 10, 1, t0);
        assert_eq!(fx.log.len(), 1, "{:?}", fx.log);
        assert!(fx.log[0].starts_with("preview [\"/") && fx.log[0].contains("RANKED.md\"] RANKED.md back=true"), "{:?}", fx.log);
        fx.log.clear();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Right, 10, 5, t0);
        assert_eq!(fx.log, ["preview [\"--link\", \"https://claude.ai/artifact/0f1e\", \"--name\", \"Search ranking\"] Search ranking back=false"]);
        // a set's row previews its pictures
        fx.log.clear();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Right, 40, 2, t0);
        assert!(fx.log[0].contains("a.png") && fx.log[0].contains("b.png") && fx.log[0].contains("which header?"), "{:?}", fx.log);
        assert_eq!(c.ui(t0).open, ["pick"], "a set previewed stays open once seen");
        // a commit: neither opens nor previews, and says so
        fx.log.clear();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 6, t0);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Right, 10, 6, t0);
        assert!(fx.log.is_empty(), "{:?}", fx.log);
        assert!(c.ui(t0).footer.unwrap().contains("nothing yet"));
    }

    #[test]
    fn refused_and_remote_opens_say_why() {
        let (d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec { display: Some(Display::Ssh), no_popup: true, ..Default::default() };
        let t0 = Instant::now();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 1, t0);
        assert!(fx.log.is_empty());
        assert!(c.ui(t0).footer.unwrap().contains("no display here (ssh) · p previews · y copies the path"));
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 5, t0);
        assert!(c.ui(t0).footer.unwrap().contains("shift+click opens it on your machine"));
        // the file gone
        fx.display = Some(Display::Local);
        std::fs::remove_file(d.path().join("RANKED.md")).unwrap();
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 1, t0);
        assert!(fx.log.is_empty(), "{:?}", fx.log);
        assert!(c.ui(t0).footer.unwrap().contains("RANKED.md is gone"));
        // the footer fades
        assert_eq!(c.ui(t0 + Duration::from_secs(6)).footer, None);
    }

    #[test]
    fn keys_walk_the_targets_and_act_on_the_cursor() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        // no cursor: j/k scroll, g goes to the top, esc quits
        assert_eq!(c.handle(&key(KeyCode::Char('j')), &vm, &hits, t0, &mut fx), Outcome::Scroll(1));
        assert_eq!(c.handle(&key(KeyCode::Char('k')), &vm, &hits, t0, &mut fx), Outcome::Scroll(-1));
        assert_eq!(c.handle(&key(KeyCode::Char('g')), &vm, &hits, t0, &mut fx), Outcome::Top);
        assert_eq!(c.handle(&key(KeyCode::Char('r')), &vm, &hits, t0, &mut fx), Outcome::Refresh);
        // tab: the first target; j/k move it in drawing order
        c.handle(&key(KeyCode::Tab), &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget::Artifact { group: 0, item: Some(0) }));
        for _ in 0..3 {
            c.handle(&key(KeyCode::Char('j')), &vm, &hits, t0, &mut fx);
        }
        assert_eq!(c.ui(t0).cursor, Some(HitTarget::Artifact { group: 1, item: Some(1) }), "doc, set, a, b");
        c.handle(&key(KeyCode::Char('k')), &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget::Artifact { group: 1, item: Some(0) }));
        c.handle(&key(KeyCode::Enter), &vm, &hits, t0, &mut fx);
        c.handle(&key(KeyCode::Char('p')), &vm, &hits, t0, &mut fx);
        c.handle(&key(KeyCode::Char('y')), &vm, &hits, t0, &mut fx);
        assert!(fx.log[0].starts_with("open File(") && fx.log[0].contains("a.png"), "{:?}", fx.log);
        assert!(fx.log[1].starts_with("preview") && fx.log[1].ends_with("back=false"), "{:?}", fx.log);
        assert!(fx.log[2].starts_with("copy /") && fx.log[2].ends_with("a.png"), "{:?}", fx.log);
        assert!(!fx.log.iter().any(|l| l == "back"), "keys never move focus");
        // esc takes the cursor away, and one too many does no harm: q closes the pane
        assert_eq!(c.handle(&key(KeyCode::Esc), &vm, &hits, t0, &mut fx), Outcome::Redraw);
        assert_eq!(c.ui(t0).cursor, None);
        assert_eq!(c.handle(&key(KeyCode::Esc), &vm, &hits, t0, &mut fx), Outcome::Nothing);
        assert_eq!(c.handle(&key(KeyCode::Char('q')), &vm, &hits, t0, &mut fx), Outcome::Quit);
        // focus lost: no cursor drawn
        c.handle(&key(KeyCode::Tab), &vm, &hits, t0, &mut fx);
        c.handle(&Event::FocusLost, &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, None);
    }

    #[test]
    fn digits_open_a_row_and_letters_pick_a_sets_picture() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&key(KeyCode::Char('1')), &vm, &hits, t0, &mut fx);
        assert!(fx.log[0].contains("RANKED.md"));
        // 2: the set (already open); b: its second picture
        c.handle(&key(KeyCode::Char('2')), &vm, &hits, t0, &mut fx);
        assert_eq!(fx.log.len(), 1);
        c.handle(&key(KeyCode::Char('b')), &vm, &hits, t0, &mut fx);
        assert!(fx.log[1].contains("b.png"), "{:?}", fx.log);
        // a letter with no set picked first means nothing
        c.handle(&key(KeyCode::Char('a')), &vm, &hits, t0, &mut fx);
        assert_eq!(fx.log.len(), 2);
        // a digit past the drawn rows: nothing
        assert_eq!(c.handle(&key(KeyCode::Char('9')), &vm, &hits, t0, &mut fx), Outcome::Nothing);
        // a closed set opens on its digit
        let closed: Vec<Hit> = hits.iter().filter(|h| !(h.target.group() == Some(1) && h.target.item().is_some())).cloned().collect();
        let mut c = Controller::new();
        c.handle(&key(KeyCode::Char('2')), &vm, &closed, t0, &mut fx);
        assert_eq!(c.ui(t0).open, ["pick"]);
    }

    /// The keys column of the popup as it is drawn, a list of names for each row.
    fn listed() -> Vec<Vec<String>> {
        let ui = Ui { focused: true, help: Some(0), ..Default::default() };
        let f = crate::gloss::frame(&ViewModel::default(), &ui, 0, 0, 100, 70, &crate::render::Theme::default(), &crate::graphics::TextOnly);
        let rows = f.lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>());
        let rows: Vec<String> = rows.filter_map(|r| Some(r.split_once('│')?.1.rsplit_once('│')?.0.trim().to_string())).collect();
        // the keys, two blanks or more, and what they do; a heading has none of that
        rows.iter().filter_map(|r| r.split_once("  ")).map(|(keys, _)| keys.split([' ', '·']).filter(|k| !k.is_empty()).map(str::to_string).collect()).collect()
    }

    /// What is typed goes to the page's agent alone, stays while one looks elsewhere, and no
    /// letter of it does what it does outside the box.
    #[test]
    fn typing_to_one_agent() {
        let (_d, vm, hits) = team();
        let (t0, mut fx, mut c) = (Instant::now(), Rec::default(), Controller::new());
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        let place = Place { len: 100, top: 0, last: 80, room: 20, across: 30 };
        let mut press = |c: &mut Controller, ev: Event| {
            let out = c.handle(&ev, &vm, &hits, t0, &mut fx);
            c.drew(c.page().map(|_| place));
            out
        };
        let ch = |c: char| key(KeyCode::Char(c));
        let with = |k: KeyCode, m: KeyModifiers| Event::Key(KeyEvent::new(k, m));
        // on the pane with nothing highlighted there is nobody to write to
        assert_eq!(press(&mut c, ch('m')), Outcome::Nothing);
        assert_eq!(press(&mut c, Event::Paste("q".into())), Outcome::Nothing, "a paste is no key");
        press(&mut c, key(KeyCode::Right));
        press(&mut c, key(KeyCode::Right));
        let to = c.page().unwrap().to_string();
        press(&mut c, ch('m'));
        for k in "quit? 2".chars() {
            assert_eq!(press(&mut c, ch(k)), Outcome::Redraw, "{k}");
        }
        press(&mut c, with(KeyCode::Enter, KeyModifiers::ALT));
        press(&mut c, with(KeyCode::Enter, KeyModifiers::SHIFT));
        press(&mut c, Event::Paste("one\r\ntwo".into()));
        press(&mut c, key(KeyCode::Backspace));
        assert_eq!(c.letter(), Some(Letter { to: to.clone(), text: "quit? 2\n\none\ntw".into(), answers: None }));
        // aside, to another page and back: it is still there, and only there
        press(&mut c, key(KeyCode::Esc));
        assert!(!c.ui(t0).writing && c.page() == Some(to.as_str()));
        press(&mut c, key(KeyCode::Left));
        assert!(c.ui(t0).draft.is_none());
        press(&mut c, key(KeyCode::Right));
        press(&mut c, ch('m'));
        assert_eq!(press(&mut c, key(KeyCode::Enter)), Outcome::Send);
        assert!(c.ui(t0).writing, "until it is sent");
        c.not_sent("no".into(), t0);
        assert!(c.ui(t0).draft.is_some() && c.ui(t0).writing);
        c.sent();
        assert!(c.ui(t0).draft.is_none() && !c.ui(t0).writing);
        // with nothing typed ⏎ closes it
        press(&mut c, ch('m'));
        press(&mut c, ch(' '));
        assert_eq!(press(&mut c, key(KeyCode::Enter)), Outcome::Redraw);
        assert!(!c.ui(t0).writing);
    }

    fn question(by: &str, since: f64, answers: &[&str], guess: usize) -> Ask {
        let answers = answers.iter().enumerate().map(|(i, a)| crate::answer::Answer { text: a.to_string(), label: a.to_string(), guess: i + 1 == guess }).collect();
        Ask { question: format!("{by} at {since}?"), answers, by: by.into(), since, place: "here".into(), ..Default::default() }
    }

    /// As the view does it: every frame tells the controller what it drew.
    struct Pane {
        c: Controller,
        vm: ViewModel,
        fx: Rec,
        hits: Vec<Hit>,
        now: Instant,
    }
    impl Pane {
        fn new(asks: Vec<Ask>) -> Pane {
            let (_, mut vm, hits) = team();
            vm.asks = asks;
            let mut p = Pane { c: Controller::new(), vm, fx: Rec::default(), hits, now: Instant::now() };
            p.press(Event::FocusGained);
            p.now += Duration::from_secs(2);
            p
        }
        fn press(&mut self, ev: Event) -> Outcome {
            let out = self.c.handle(&ev, &self.vm, &self.hits, self.now, &mut self.fx);
            self.c.drew(self.c.page().map(|_| Place { across: 30, ..Default::default() }));
            let ui = self.c.ui(self.now);
            self.c.popped((ui.asking.is_some() || ui.help.is_some()).then(|| Place { across: 30, ..Default::default() }));
            out
        }
        fn keys(&mut self, s: &str) -> Outcome {
            s.chars().map(|c| self.press(key(match c { '⏎' => KeyCode::Enter, '⎋' => KeyCode::Esc, c => KeyCode::Char(c) }))).last().unwrap()
        }
        fn row(&self) -> Option<(String, usize)> {
            self.c.ui(self.now).asking.map(|a| (a.ask.by, a.row))
        }
        fn letter(&self) -> (String, String, f64) {
            let l = self.c.letter().unwrap();
            (l.to, l.text, l.answers.unwrap().since)
        }
    }

    #[test]
    fn a_shows_the_answers_and_a_key_sends_one() {
        let mut p = Pane::new(vec![question("busy", 3.0, &["v1", "v2"], 2), question("main", 5.0, &["Yes", "No"], 0)]);
        assert_eq!(p.keys("1"), Outcome::Redraw, "a number is an artifact's until then");
        p.keys("a");
        assert_eq!(p.row(), Some(("busy".into(), 1)), "on the guess");
        assert_eq!(p.keys("⏎"), Outcome::Send);
        assert_eq!(p.letter(), ("busy".into(), "v2".into(), 3.0));
        // it couldn't go: the window stays, to try again
        p.c.not_sent("no".into(), p.now);
        assert!(p.row().is_some() && p.c.ui(p.now).footer.is_some());
        p.keys("k");
        assert_eq!((p.keys("⏎"), p.letter().1.as_str()), (Outcome::Send, "v1"));
        p.c.sent();
        assert_eq!(p.row(), None);
        // the next question, by its number; and one that isn't there
        p.keys("al");
        assert_eq!(p.row(), Some(("main".into(), 0)));
        assert_eq!(p.keys("7"), Outcome::Nothing);
        assert_eq!((p.keys("2"), p.letter()), (Outcome::Send, ("main".into(), "No".into(), 5.0)));
        p.c.sent();
        // from a page, and from the list of keys; and it closes without a word
        p.press(key(KeyCode::Right));
        for close in ["⎋", "q", "a"] {
            p.keys("?a");
            assert!(p.row().is_some() && p.c.ui(p.now).help.is_none() && p.c.page().is_some());
            p.keys(close);
            assert!(p.row().is_none() && p.c.page().is_some(), "{close}");
        }
    }

    #[test]
    fn something_else_is_typed_and_stays_with_its_question() {
        let mut p = Pane::new(vec![question("main", 5.0, &["Yes", "No"], 1), question("busy", 6.0, &[], 0)]);
        p.keys("a3");
        assert!(p.c.ui(p.now).writing);
        p.keys("q1a?");
        p.press(Event::Paste(" ok".into()));
        assert_eq!((p.keys("⏎"), p.letter()), (Outcome::Send, ("main".into(), "q1a? ok".into(), 5.0)));
        // aside: back among the answers, then out of the window; it is still there
        p.keys("⎋");
        assert!(p.row().is_some() && !p.c.ui(p.now).writing);
        p.keys("l");
        assert!(p.c.ui(p.now).draft.is_none(), "not with the other question");
        p.keys("⎋a");
        assert_eq!(p.c.ui(p.now).draft.unwrap().text(), "q1a? ok");
        // what is typed stays under a look elsewhere, the answers alone don't
        p.keys("3");
        p.press(Event::FocusLost);
        assert!(p.c.ui(p.now).writing);
        p.keys("⎋");
        p.press(Event::FocusLost);
        assert_eq!(p.row(), None);
        // nothing typed is nothing sent
        p.keys("al1");
        assert_eq!(p.keys(" ⏎"), Outcome::Redraw);
        assert!(!p.c.ui(p.now).writing && p.row().is_some());
    }

    /// The window keeps the question it was opened for, and a key that comes too late sends
    /// nothing.
    #[test]
    fn a_question_that_changes_under_the_window_gets_no_answer() {
        let mut p = Pane::new(vec![question("main", 5.0, &["Yes", "No"], 1)]);
        p.keys("a");
        p.vm.asks = vec![question("main", 9.0, &["Delete", "Keep"], 1)];
        for k in ["⏎", "1", "3"] {
            assert_eq!(p.keys(k), Outcome::Nothing, "{k}");
        }
        assert_eq!(p.c.ui(p.now).asking.unwrap().ask.since, 5.0);
        // typed for the old one: seen with the new one, and sent only by another ⏎
        p.vm.asks = vec![question("main", 5.0, &["Yes", "No"], 1)];
        p.keys("⎋a3only a");
        p.vm.asks = vec![question("main", 9.0, &["Delete", "Keep"], 1)];
        p.press(key(KeyCode::Esc));
        p.press(key(KeyCode::Esc));
        assert_eq!(p.row(), None);
        p.keys("a");
        assert_eq!((p.row(), p.c.ui(p.now).draft.unwrap().text()), (Some(("main".into(), 0)), "only a"));
        // no question any more: it is in the box on the agent's page
        p.vm.asks.clear();
        p.keys("⎋");
        p.press(key(KeyCode::Right));
        assert_eq!((p.c.page(), p.c.ui(p.now).draft.unwrap().text()), (Some("main"), "only a"));
        // a helper that has finished: through the main agent
        let mut p = Pane::new(vec![question("old", 5.0, &["Yes"], 1)]);
        p.keys("a");
        p.vm.asks.clear();
        assert_eq!(p.keys("⏎"), Outcome::Send);
    }

    /// Claude Code's own prompt is answered where it stands: the pane goes there and does no
    /// more, whatever key it was.
    #[test]
    fn a_real_prompt_only_takes_you_to_the_session() {
        let prompt = Ask { prompt: true, place: "chat".into(), answers: Vec::new(), ..question("main", 5.0, &[], 0) };
        let mut p = Pane::new(vec![prompt]);
        p.keys("a");
        assert_eq!((p.fx.log.clone(), p.row(), p.c.letter()), (vec!["go".to_string()], None, None));
        p.fx.no_popup = true;
        p.keys("a");
        assert!(p.c.ui(p.now).notice.unwrap().contains("in the session itself"));
        p.vm.asks[0].place.clear();
        p.keys("a");
        assert!(p.fx.log.len() == 2 && p.c.ui(p.now).notice.unwrap().contains("has ended"));
        p.vm.asks.clear();
        p.keys("a");
        assert!(p.c.ui(p.now).notice.unwrap().contains("no question"));
    }

    #[test]
    fn a_click_on_the_question_and_on_an_answer() {
        let mut p = Pane::new(vec![question("main", 5.0, &["Yes", "No"], 1)]);
        let band = p.hits.clone().into_iter().chain([Hit { row: 40, cols: 0..80, target: HitTarget::Ask, again: false }]).collect::<Vec<_>>();
        let list: Vec<Hit> = (0..3).map(|i| Hit { row: 39 + i, cols: 10..60, target: HitTarget::Answer(i as usize), again: false }).collect();
        let at = |p: &mut Pane, row: u16| {
            p.press(mouse(MouseEventKind::Down(MouseButton::Left), 20, row));
            p.press(mouse(MouseEventKind::Up(MouseButton::Left), 20, row))
        };
        p.hits = band;
        at(&mut p, 40);
        assert_eq!(p.row(), Some(("main".into(), 0)));
        p.hits = list;
        assert_eq!(at(&mut p, 40), Outcome::Nothing, "the second click of a double-click is no answer");
        p.now += Duration::from_secs(1);
        assert_eq!(at(&mut p, 30), Outcome::Nothing, "beside the answers");
        assert_eq!((at(&mut p, 40), p.letter().1.as_str()), (Outcome::Send, "No"));
        p.c.not_sent("x".into(), p.now);
        at(&mut p, 41);
        assert!(p.c.ui(p.now).writing);
    }

    /// Whatever a key does, wherever, the popup lists it; and nothing it lists is dead.
    #[test]
    fn the_popup_lists_every_key_that_does_something_and_no_other() {
        let mut names: Vec<String> = listed().concat();
        assert!(names.len() > 30, "{names:?}");
        assert!(names.contains(&"1–9".to_string()), "{names:?}");
        names.extend(('1'..='9').map(|c| c.to_string()));
        let ctrl = |k: char| Event::Key(KeyEvent::new(KeyCode::Char(k), KeyModifiers::CONTROL));
        let mut all: Vec<(String, Event)> = ('!'..='~').flat_map(|c| [(c.to_string(), key(KeyCode::Char(c))), (format!("ctrl+{c}"), ctrl(c))]).collect();
        all.push(("space".into(), key(KeyCode::Char(' '))));
        for (name, code) in [("⏎", KeyCode::Enter), ("tab", KeyCode::Tab), ("shift+tab", KeyCode::BackTab), ("esc", KeyCode::Esc), ("↑", KeyCode::Up), ("↓", KeyCode::Down), ("←", KeyCode::Left), ("→", KeyCode::Right), ("PgUp", KeyCode::PageUp), ("PgDn", KeyCode::PageDown), ("home", KeyCode::Home), ("end", KeyCode::End), ("del", KeyCode::Delete), ("ins", KeyCode::Insert), ("backspace", KeyCode::Backspace), ("F1", KeyCode::F(1)), ("F5", KeyCode::F(5))] {
            all.push((name.into(), key(code)));
        }
        all.push(("shift+⏎".into(), Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT))));
        all.push(("alt+⏎".into(), Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT))));
        let (_d, mut vm, hits) = team();
        vm.asks = vec![question("main", 5.0, &["Yes", "No"], 0), question("busy", 6.0, &["Yes", "No"], 2)];
        let t0 = Instant::now();
        // the pane and a page: with nothing highlighted, an artifact, and an agent; a digit
        // or `z` before; and the popup open over each
        let (tab, up, page, two, z, help) = (key(KeyCode::Tab), key(KeyCode::Char('k')), key(KeyCode::Right), key(KeyCode::Char('2')), key(KeyCode::Char('z')), key(KeyCode::Char('?')));
        let mut before: Vec<Vec<&Event>> = vec![vec![], vec![&tab], vec![&tab, &up], vec![&page], vec![&page, &tab], vec![&page, &tab, &up], vec![&two], vec![&z]];
        before.extend(before.clone().into_iter().map(|mut b| {
            b.push(&help);
            b
        }));
        // and the box to write in, with something in it
        let (write, space, left) = (key(KeyCode::Char('m')), key(KeyCode::Char(' ')), key(KeyCode::Left));
        let typed: Vec<&Event> = vec![&page, &write, &help, &space, &help, &left];
        before.push(typed.clone());
        // and the window with the answers, on its second row
        let (a, down) = (key(KeyCode::Char('a')), key(KeyCode::Down));
        before.push(vec![&a, &down]);
        let mut works: Vec<String> = Vec::new();
        for first in &before {
            for (name, ev) in &all {
                // there a character is text
                if *first == typed && (name.chars().count() == 1 && name.is_ascii() || name == "space") {
                    continue;
                }
                let (mut c, mut fx) = (Controller::new(), Rec::default());
                c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
                for ev in first {
                    c.handle(ev, &vm, &hits, t0, &mut fx);
                    c.drew(c.page().map(|_| Place { len: 100, top: 5, last: 80, room: 20, across: 0 }));
                    c.popped(Some(Place { len: 40, top: 5, last: 20, room: 20, across: 0 }));
                }
                fx.log.clear();
                // a number and a `z` wait for one more key, whichever it is
                let (was, waits) = (format!("{c:?}"), first.contains(&&two) || first.contains(&&z));
                let out = c.handle(ev, &vm, &hits, t0, &mut fx);
                if out != Outcome::Nothing || format!("{c:?}") != was && !waits || !fx.log.is_empty() {
                    assert!(names.contains(name), "{name} does {out:?} {:?} after {first:?}, and is not listed", fx.log);
                    works.push(name.clone());
                }
            }
        }
        for name in &names {
            let not_a_key = ["click", "right-click", "wheel", "shift+click", "shift+drag", "1–9", "…"].contains(&name.as_str());
            let no_such_row = name.parse::<usize>().is_ok_and(|n| n > vm.artifacts.len());
            assert!(not_a_key || no_such_row || works.contains(name), "{name} is listed and does nothing");
        }
    }

    /// The classic look draws no window: `?` must not take the next key for one.
    #[test]
    fn a_window_that_was_not_drawn_takes_no_keys() {
        let (_d, vm, hits) = team();
        let (t0, mut fx, mut c) = (Instant::now(), Rec::default(), Controller::new());
        c.handle(&key(KeyCode::Char('?')), &vm, &hits, t0, &mut fx);
        c.popped(None);
        assert_eq!(c.handle(&key(KeyCode::Char('q')), &vm, &hits, t0, &mut fx), Outcome::Quit);
    }

    #[test]
    fn the_popup_takes_the_keys_until_it_is_closed() {
        let (_d, vm, hits) = team();
        let t0 = Instant::now();
        let mut fx = Rec::default();
        let open = |c: &mut Controller, fx: &mut Rec| {
            assert_eq!(c.handle(&key(KeyCode::Char('?')), &vm, &hits, t0, fx), Outcome::Redraw);
            assert_eq!(c.ui(t0).help, Some(0));
            c.popped(Some(Place { len: 30, top: 0, last: 12, room: 18, across: 0 }));
        };
        for close in ['?', 'q', '\u{1b}'] {
            let mut c = Controller::new();
            c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
            open(&mut c, &mut fx);
            // nothing under it moves or opens
            for k in [KeyCode::Enter, KeyCode::Tab, KeyCode::Right, KeyCode::Char('r'), KeyCode::Char('1'), KeyCode::Char('p')] {
                assert_eq!(c.handle(&key(k), &vm, &hits, t0, &mut fx), Outcome::Nothing, "{k:?}");
            }
            assert!(fx.log.is_empty() && c.page().is_none() && c.ui(t0).cursor.is_none(), "{:?}", fx.log);
            // it scrolls, no further than its end
            let mut at = |ev: Event| {
                c.handle(&ev, &vm, &hits, t0, &mut fx);
                let top = c.ui(t0).help.unwrap();
                c.popped(Some(Place { len: 30, top, last: 12, room: 18, across: 0 }));
                top
            };
            assert_eq!([at(key(KeyCode::Char('j'))), at(mouse(MouseEventKind::ScrollDown, 9, 9)), at(key(KeyCode::Up)), at(key(KeyCode::Char('G'))), at(key(KeyCode::Down)), at(key(KeyCode::Home)), at(key(KeyCode::PageDown))], [1, 4, 3, 12, 12, 0, 12]);
            let code = if close == '\u{1b}' { KeyCode::Esc } else { KeyCode::Char(close) };
            assert_eq!(c.handle(&key(code), &vm, &hits, t0, &mut fx), Outcome::Redraw);
            assert_eq!(c.ui(t0).help, None);
        }
        // a click closes it and opens nothing; so does leaving the pane
        let mut c = Controller::new();
        open(&mut c, &mut fx);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 21, t0);
        assert!(c.ui(t0).help.is_none() && fx.log.is_empty(), "{:?}", fx.log);
        open(&mut c, &mut fx);
        c.handle(&Event::FocusLost, &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).help, None);
    }

    /// What free rows repeat opens by a click; the keys walk the rows it repeats.
    #[test]
    fn the_keys_pass_over_what_is_drawn_again() {
        let (_d, vm, mut hits) = team();
        hits.insert(0, Hit { row: 3, cols: 0..40, target: HitTarget::Artifact { group: 1, item: Some(1) }, again: true });
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        c.handle(&key(KeyCode::Tab), &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget::Artifact { group: 0, item: Some(0) }));
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 3, t0 + Duration::from_secs(1));
        assert!(fx.log[0].contains("b.png"), "{:?}", fx.log);
        // a set drawn elsewhere and closed in its row opens there
        let hits: Vec<Hit> = hits.into_iter().filter(|h| h.again || h.target.group() != Some(1) || h.target.item().is_none()).collect();
        let mut c = Controller::new();
        for k in ['z', 'a'] {
            c.handle(&key(KeyCode::Char(k)), &vm, &hits, t0, &mut fx);
        }
        assert_eq!((c.ui(t0).open, c.ui(t0).closed), (vec!["pick".to_string()], vec![]));
    }

    #[test]
    fn o_opens_the_newest_and_za_folds_a_set() {
        let (_d, mut vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&key(KeyCode::Char('o')), &vm, &hits, t0, &mut fx);
        assert!(fx.log[0].contains("RANKED.md back=false"), "{:?}", fx.log);
        // a commit on top is passed over; a set shows all its pictures
        vm.artifacts.remove(0);
        vm.artifacts.rotate_right(1);
        c.handle(&key(KeyCode::Char('o')), &vm, &hits, t0, &mut fx);
        assert!(fx.log[1].starts_with("preview") && fx.log[1].contains("a.png") && fx.log[1].contains("b.png"), "{:?}", fx.log);
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        c.handle(&key(KeyCode::Char('a')), &vm, &hits, t0, &mut fx);
        assert!(c.ui(t0).closed.is_empty(), "a alone folds nothing");
        for k in ['z', 'a'] {
            c.handle(&key(KeyCode::Char(k)), &vm, &hits, t0, &mut fx);
        }
        assert_eq!(c.ui(t0).closed, ["pick"]);
        let n = fx.log.len();
        c.handle(&key(KeyCode::Char('o')), &ViewModel::default(), &[], t0, &mut fx);
        assert_eq!(fx.log.len(), n);
        assert!(c.ui(t0).footer.unwrap().contains("nothing to open yet"));
    }

    /// The fixture with three agents: the main one's now card in rows 7–9, a helper at work in
    /// row 10 and one that has finished in row 11; the artifacts come after them.
    fn team() -> (tempfile::TempDir, ViewModel, Vec<Hit>) {
        let (d, mut vm, hits) = fixture();
        let who = |id: &str, ended_s: Option<f64>| crate::viewmodel::Who { id: id.into(), name: id.into(), running: ended_s.is_none(), known: true, ended_s };
        vm.everyone = vec![who("main", None), who("old", Some(60.0)), who("busy", None)];
        let agent = |row: u16, i: usize| Hit { row, cols: 0..80, target: HitTarget::Agent(i), again: false };
        let above = [agent(7, 0), agent(8, 0), agent(9, 0), agent(10, 2), agent(11, 1)];
        let hits = above.into_iter().chain(hits.into_iter().map(|h| Hit { row: h.row + 20, ..h })).collect();
        (d, vm, hits)
    }

    #[test]
    fn the_arrows_page_through_the_agents_and_round_to_the_pane() {
        let (_d, vm, hits) = team();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        assert_eq!(c.page(), None);
        let mut press = |c: &mut Controller, k: KeyCode| {
            let o = c.handle(&key(k), &vm, &hits, t0, &mut fx);
            (c.page().map(str::to_string), o)
        };
        let at = |p: Option<&str>| (p.map(str::to_string), Outcome::Top);
        // the main one, those at work, those that finished, and the pane again
        for p in [Some("main"), Some("busy"), Some("old"), None, Some("main")] {
            assert_eq!(press(&mut c, KeyCode::Right), at(p));
        }
        for p in [None, Some("old"), Some("busy")] {
            assert_eq!(press(&mut c, KeyCode::Char('h')), at(p));
        }
        assert_eq!(press(&mut c, KeyCode::Char('l')), at(Some("old")));
        // back, then out
        assert_eq!(press(&mut c, KeyCode::Esc), at(None));
        press(&mut c, KeyCode::Left);
        assert_eq!(press(&mut c, KeyCode::Char('q')), at(None), "q leaves the page, not the pane");
        assert_eq!(press(&mut c, KeyCode::Char('q')).1, Outcome::Quit);
        assert!(fx.log.is_empty(), "{:?}", fx.log);
    }

    #[test]
    fn a_click_on_a_helper_opens_its_page_and_keeps_the_focus() {
        let (_d, vm, hits) = team();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        // clicked from the other pane, to focus this one: the now card is most of what there is
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 8, ms(5));
        assert_eq!(c.page(), None);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 8, ms(2000));
        assert_eq!(c.page(), Some("main"));
        c.handle(&key(KeyCode::Esc), &vm, &hits, ms(4000), &mut fx);
        // a helper's row is meant, wherever the click came from
        c.handle(&Event::FocusLost, &vm, &hits, ms(4100), &mut fx);
        c.handle(&Event::FocusGained, &vm, &hits, ms(5000), &mut fx);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 10, ms(5005));
        assert_eq!(c.page(), Some("busy"));
        assert!(fx.log.is_empty(), "the pane keeps the focus, to scroll and to write: {:?}", fx.log);
        // the second click of a double one lands on whatever the page has there
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 10, 21, ms(5150));
        assert!(fx.log.is_empty() && c.page() == Some("busy"), "{:?}", fx.log);
        // what the page itself has to click
        let on_page = [Hit { row: 1, cols: 0..20, target: HitTarget::Overview, again: false }, Hit { row: 1, cols: 60..80, target: HitTarget::Agent(1), again: false }];
        click(&mut c, &vm, &on_page, &mut fx, MouseButton::Left, 70, 1, ms(6000));
        assert_eq!(c.page(), Some("old"));
        click(&mut c, &vm, &on_page, &mut fx, MouseButton::Right, 5, 1, ms(7000));
        assert_eq!(c.page(), Some("old"), "a right-click previews an artifact, and that is all");
        click(&mut c, &vm, &on_page, &mut fx, MouseButton::Left, 5, 1, ms(8000));
        assert_eq!(c.page(), None);
    }

    #[test]
    fn the_cursor_goes_up_from_the_artifacts_to_the_agents() {
        let (_d, vm, hits) = team();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        let mut press = |c: &mut Controller, k: KeyCode| {
            c.handle(&key(k), &vm, &hits, t0, &mut fx);
            c.ui(t0).cursor
        };
        assert_eq!(press(&mut c, KeyCode::Tab), Some(HitTarget::Artifact { group: 0, item: Some(0) }), "as ever, the first artifact");
        assert_eq!(press(&mut c, KeyCode::Char('k')), Some(HitTarget::Agent(1)));
        assert_eq!(press(&mut c, KeyCode::Up), Some(HitTarget::Agent(2)));
        press(&mut c, KeyCode::Enter);
        assert_eq!((c.page(), c.ui(t0).cursor), (Some("busy"), None));
        // back to where it was, to go on from there
        assert_eq!(press(&mut c, KeyCode::Esc), Some(HitTarget::Agent(2)));
        assert_eq!(press(&mut c, KeyCode::Down), Some(HitTarget::Agent(1)));
        press(&mut c, KeyCode::Right);
        assert_eq!(c.page(), Some("old"), "into the one under the cursor");
        press(&mut c, KeyCode::Esc);
        assert_eq!(press(&mut c, KeyCode::Char('g')), Some(HitTarget::Agent(0)));
        // preview and copy are for artifacts
        press(&mut c, KeyCode::Char('p'));
        press(&mut c, KeyCode::Char('y'));
        assert!(fx.log.is_empty() && c.page().is_none(), "{:?}", fx.log);
        // with none, the first agent
        let agents: Vec<Hit> = hits.iter().filter(|h| h.target.group().is_none()).cloned().collect();
        let mut c = Controller::new();
        c.handle(&Event::FocusGained, &vm, &agents, t0, &mut fx);
        c.handle(&key(KeyCode::Tab), &vm, &agents, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget::Agent(0)));
    }

    #[test]
    fn a_page_scrolls_from_its_top_to_its_end() {
        let (_d, vm, _) = team();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&key(KeyCode::Right), &vm, &[], t0, &mut fx);
        // 100 rows, 20 in sight: as the view draws it after each input
        let place = |from_end: Option<usize>| Place { len: 100, top: from_end.map_or(0, |n| 100 - n).min(80), last: 80, room: 20, across: 0 };
        let mut to = |c: &mut Controller, ev: Event| {
            c.drew(Some(place(c.ui(t0).from_end)));
            assert_eq!(c.handle(&ev, &vm, &[], t0, &mut fx), Outcome::Redraw);
            place(c.ui(t0).from_end).top
        };
        let ctrl = |k: char| Event::Key(KeyEvent::new(KeyCode::Char(k), KeyModifiers::CONTROL));
        assert_eq!(to(&mut c, key(KeyCode::Char('j'))), 1);
        assert_eq!(to(&mut c, key(KeyCode::Down)), 2);
        assert_eq!(to(&mut c, key(KeyCode::Char('k'))), 1);
        assert_eq!(to(&mut c, mouse(MouseEventKind::ScrollDown, 1, 1)), 4);
        assert_eq!(to(&mut c, mouse(MouseEventKind::ScrollUp, 1, 1)), 1);
        assert_eq!(to(&mut c, key(KeyCode::Char(' '))), 19, "a page less two rows, to keep the thread");
        assert_eq!(to(&mut c, key(KeyCode::PageUp)), 1);
        assert_eq!(to(&mut c, ctrl('d')), 11);
        assert_eq!(to(&mut c, ctrl('u')), 1);
        assert_eq!(to(&mut c, key(KeyCode::Char('G'))), 80);
        assert_eq!(to(&mut c, key(KeyCode::PageDown)), 80, "no further than the end");
        assert_eq!(to(&mut c, key(KeyCode::Home)), 0);
        assert_eq!(c.ui(t0).from_end, None, "at the top it follows what is new");
        assert_eq!(to(&mut c, key(KeyCode::Char('k'))), 0);
        // the place stays while the user is in the other pane, and the next page starts at its top
        to(&mut c, key(KeyCode::End));
        c.handle(&Event::FocusLost, &vm, &[], t0, &mut fx);
        assert_eq!((c.page(), c.ui(t0).from_end), (Some("main"), Some(20)));
        c.handle(&key(KeyCode::Right), &vm, &[], t0, &mut fx);
        assert_eq!((c.page(), c.ui(t0).from_end), (Some("busy"), None));
        // drawn without a page: its agent is not in this session
        c.drew(None);
        assert_eq!(c.page(), None);
    }

    #[test]
    fn a_pages_cursor_takes_the_page_along() {
        let (_d, vm, hits) = team();
        let hits: Vec<Hit> = hits.into_iter().filter(|h| h.target.group().is_some()).collect();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        let t0 = Instant::now();
        c.handle(&Event::FocusGained, &vm, &hits, t0, &mut fx);
        c.handle(&key(KeyCode::Right), &vm, &hits, t0, &mut fx);
        c.drew(Some(Place { len: 100, top: 0, last: 80, room: 20, across: 0 }));
        c.handle(&key(KeyCode::Tab), &vm, &hits, t0, &mut fx);
        let last = HitTarget::Artifact { group: 3, item: Some(0) };
        for _ in 0..9 {
            c.handle(&key(KeyCode::Char('j')), &vm, &hits, t0, &mut fx);
        }
        let ui = c.ui(t0);
        assert_eq!(ui.cursor, Some(last));
        assert!(ui.from_end.is_some_and(|n| n < 100), "past the last row in sight the page moves: {ui:?}");
        for _ in 0..20 {
            c.handle(&key(KeyCode::Char('k')), &vm, &hits, t0, &mut fx);
        }
        assert_eq!((c.ui(t0).cursor, c.ui(t0).from_end), (Some(HitTarget::Artifact { group: 0, item: Some(0) }), None));
    }

    #[test]
    fn links_on_the_cells_of_files_and_pages_only() {
        let (_d, vm, hits) = fixture();
        assert!(link_for(&vm, HitTarget::Artifact { group: 0, item: Some(0) }, "lenovo").unwrap().starts_with("file://lenovo/"));
        assert_eq!(link_for(&vm, HitTarget::Artifact { group: 2, item: Some(0) }, "h").as_deref(), Some("https://claude.ai/artifact/0f1e"));
        assert_eq!(link_for(&vm, HitTarget::Artifact { group: 3, item: Some(0) }, "h"), None, "a commit");
        assert_eq!(link_for(&vm, HitTarget::Artifact { group: 1, item: None }, "h"), None, "a set's row");
        let mut b = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 80, 8));
        b.set_string(0, 5, "page    Search ranking", ratatui::style::Style::default());
        b.set_string(0, 6, "commit  eb291a7", ratatui::style::Style::default());
        link_cells(&mut b, &hits, &|t| link_for(&vm, t, "h"));
        assert!(b[(0, 5)].symbol().starts_with("\x1b]8;id=as") && b[(0, 5)].symbol().contains(";https://claude.ai/artifact/0f1e\x1b\\p\x1b]8;;"));
        assert_eq!(b[(0, 6)].symbol(), "c");
        // linking twice changes nothing
        let once = b[(3, 5)].symbol().to_string();
        link_cells(&mut b, &hits, &|t| link_for(&vm, t, "h"));
        assert_eq!(b[(3, 5)].symbol(), once);
    }

    #[test]
    fn the_line_for_earlier_artifacts_opens_them_until_the_pane_is_left() {
        let (_d, mut vm, _) = fixture();
        vm.artifacts[0].current = true;
        let hits = [Hit { row: 5, cols: 0..60, target: HitTarget::Earlier, again: false }];
        let (mut c, mut fx, now) = (Controller::new(), Rec::default(), Instant::now());
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 3, 5, now);
        assert!(c.ui(now).all);
        click(&mut c, &vm, &hits, &mut fx, MouseButton::Left, 3, 5, now);
        assert!(!c.ui(now).all);
        // with the keys, on to the first that was not there
        c.handle(&Event::FocusGained, &vm, &hits, now, &mut fx);
        c.handle(&key(KeyCode::Tab), &vm, &hits, now, &mut fx);
        assert_eq!(c.ui(now).cursor, Some(HitTarget::Earlier));
        c.handle(&key(KeyCode::Char('y')), &vm, &hits, now, &mut fx);
        c.handle(&key(KeyCode::Enter), &vm, &hits, now, &mut fx);
        assert_eq!((c.ui(now).all, c.ui(now).cursor.and_then(HitTarget::group)), (true, Some(1)));
        c.handle(&Event::FocusLost, &vm, &hits, now, &mut fx);
        assert!(!c.ui(now).all);
    }

    #[test]
    fn leaving_the_pane_goes_back_to_the_top() {
        let (_d, vm, hits) = fixture();
        assert_eq!(Controller::new().handle(&Event::FocusLost, &vm, &hits, Instant::now(), &mut Rec::default()), Outcome::Top);
    }

    #[test]
    fn the_wheel_scrolls() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        assert_eq!(c.handle(&mouse(MouseEventKind::ScrollDown, 1, 1), &vm, &hits, Instant::now(), &mut fx), Outcome::Scroll(3));
        assert_eq!(c.handle(&mouse(MouseEventKind::ScrollUp, 1, 1), &vm, &hits, Instant::now(), &mut fx), Outcome::Scroll(-3));
    }
}
