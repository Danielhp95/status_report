//! What the pane's keys and mouse do: a click opens the artifact drawn under it, a
//! right-click previews it, and the keyboard walks the same targets. Pure apart from
//! [`Effects`], which the view gives the real world and tests a recorder.
//!
//! Keys, with no cursor: `j`/`k` (and the wheel) scroll "since you looked", `g` goes to
//! its top, `r` reloads, `q` (and `Esc`) quit. `Tab` puts a cursor on the first artifact;
//! then `j`/`k`/arrows move it, `Enter`/`o` open, `p`/`Space` preview, `y` copies, `g`
//! goes to the first, and `Esc` takes the cursor away. `1`–`9` open a set's row at any
//! time (a set opens, then `a`/`b`/`c` pick its picture), `o` with no cursor opens the
//! newest, `za` opens or closes a set, and `?` lists the keys. A text file opens in the
//! editor, in a popup.

use crate::gloss::{Hit, HitTarget, Ui};
use crate::open::{self, Display, Refusal, Target};
use crate::viewmodel::{ArtifactGroupRow, ArtifactRow, ViewModel};
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A click this soon after the pane gained focus is the click that focused it.
const FOCUS_CLICK: Duration = Duration::from_millis(300);
/// How long the footer says what happened.
const FOOTER: Duration = Duration::from_secs(5);
/// One open per artifact per this long (a double-click opens one window).
const AGAIN: Duration = Duration::from_secs(1);

pub const KEYS: &str = "click/⏎ open · o newest · p preview · y copy · tab j k move · 1-9 a row · za a set";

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
}

/// The real world: the desktop's default app, tmux's popup and panes, the clipboard.
pub struct Live {
    pub desk: open::Desktop,
    /// The `agent-status` binary that draws the popup.
    pub exe: String,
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
}

/// The link a terminal opens on shift+click for what `t` stands for: a page's URL, a
/// file's `file://` URI; none for a set's row or a commit.
pub fn link_for(vm: &ViewModel, t: HitTarget, host: &str) -> Option<String> {
    let (_, it) = item(vm, t)?;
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
    Reload,
    Quit,
}

#[derive(Default)]
pub struct Controller {
    focused: bool,
    focus_at: Option<Instant>,
    cursor: Option<HitTarget>,
    press: Option<(MouseButton, HitTarget, bool)>,
    footer: Option<(String, Instant, Duration)>,
    open: Vec<String>,
    closed: Vec<String>,
    opened: HashMap<String, Instant>,
    /// A set picked by its digit: its pictures answer to their letters, for one key.
    picked: Option<usize>,
    /// `z` was pressed: an `a` next folds or unfolds a set.
    fold: bool,
}

fn item(vm: &ViewModel, t: HitTarget) -> Option<(&ArtifactGroupRow, Option<&ArtifactRow>)> {
    let g = vm.artifacts.get(t.group)?;
    Some((g, t.item.and_then(|i| g.items.get(i))))
}

/// The targets in drawing order, each once.
fn order(hits: &[Hit]) -> Vec<HitTarget> {
    let mut out: Vec<HitTarget> = Vec::new();
    let mut rows: Vec<&Hit> = hits.iter().collect();
    rows.sort_by_key(|h| (h.row, h.cols.start));
    for h in rows {
        if !out.contains(&h.target) {
            out.push(h.target);
        }
    }
    out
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
        }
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
                Outcome::Redraw
            }
            Event::Mouse(m) => {
                let at = crate::gloss::hit_at(hits, m.column, m.row);
                match m.kind {
                    MouseEventKind::Down(b @ (MouseButton::Left | MouseButton::Right)) => {
                        let came = self.focus_at.is_some_and(|f| now.duration_since(f) < FOCUS_CLICK);
                        self.focus_at = None;
                        self.press = at.map(|t| (b, t, came));
                        // the click that focused the pane on nothing: stay, for the keys
                        Outcome::Nothing
                    }
                    MouseEventKind::Up(b) => {
                        let Some((pb, t, came)) = self.press.take() else { return Outcome::Nothing };
                        if pb != b || at != Some(t) {
                            return Outcome::Nothing;
                        }
                        if !came {
                            self.cursor = Some(t);
                        }
                        match b {
                            MouseButton::Left => self.open(t, vm, hits, came, now, fx),
                            _ => self.preview(t, vm, came, now, fx),
                        }
                        Outcome::Redraw
                    }
                    MouseEventKind::ScrollDown => Outcome::Scroll(3),
                    MouseEventKind::ScrollUp => Outcome::Scroll(-3),
                    _ => Outcome::Nothing,
                }
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => self.key(k.code, k.modifiers, vm, hits, now, fx),
            _ => Outcome::Nothing,
        }
    }

    fn key(&mut self, code: KeyCode, mods: KeyModifiers, vm: &ViewModel, hits: &[Hit], now: Instant, fx: &mut dyn Effects) -> Outcome {
        let picked = self.picked.take();
        let fold = std::mem::take(&mut self.fold);
        let targets = order(hits);
        // a cursor whose target is no longer drawn is gone
        if self.cursor.is_some_and(|c| !targets.contains(&c)) {
            self.cursor = None;
        }
        let step = |cur: Option<HitTarget>, by: isize| -> Option<HitTarget> {
            if targets.is_empty() {
                return None;
            }
            let i = match cur.and_then(|c| targets.iter().position(|t| *t == c)) {
                Some(i) => (i as isize + by).clamp(0, targets.len() as isize - 1) as usize,
                None => 0,
            };
            targets.get(i).copied()
        };
        match code {
            KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => Outcome::Quit,
            // a set's picture by its letter, right after the set's digit
            KeyCode::Char(c) if picked.is_some() && vm.artifacts.get(picked.unwrap()).is_some_and(|g| g.items.iter().any(|i| i.name == c.to_string())) => {
                let gi = picked.unwrap_or_default();
                let k = vm.artifacts[gi].items.iter().position(|i| i.name == c.to_string()).unwrap_or_default();
                let t = HitTarget { group: gi, item: Some(k) };
                self.cursor = Some(t);
                self.open(t, vm, hits, false, now, fx);
                Outcome::Redraw
            }
            KeyCode::Char('z') => {
                self.fold = true;
                Outcome::Nothing
            }
            KeyCode::Char('a') if fold => {
                // the cursor's set, else the first there is
                let set = |gi: usize| vm.artifacts.get(gi).is_some_and(|g| g.items.len() > 1 || g.title.is_some());
                if let Some(gi) = self.cursor.map(|c| c.group).or_else(|| targets.iter().map(|t| t.group).find(|g| set(*g))).filter(|g| set(*g)) {
                    self.toggle(gi, vm, hits);
                    self.cursor = self.cursor.map(|_| HitTarget { group: gi, item: None });
                }
                Outcome::Redraw
            }
            KeyCode::Char('q') => Outcome::Quit,
            KeyCode::Esc if self.cursor.is_some() => {
                self.cursor = None;
                Outcome::Redraw
            }
            KeyCode::Esc => Outcome::Quit,
            KeyCode::Tab => {
                self.cursor = if self.cursor.is_some() { step(self.cursor, 1) } else { step(None, 0) };
                if self.cursor.is_none() {
                    self.say("nothing to open yet", now);
                }
                Outcome::Redraw
            }
            KeyCode::BackTab => {
                self.cursor = step(self.cursor, -1);
                Outcome::Redraw
            }
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Char('l') | KeyCode::Right if self.cursor.is_some() => {
                self.cursor = step(self.cursor, 1);
                Outcome::Redraw
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::Char('h') | KeyCode::Left if self.cursor.is_some() => {
                self.cursor = step(self.cursor, -1);
                Outcome::Redraw
            }
            KeyCode::Char('j') | KeyCode::Down => Outcome::Scroll(1),
            KeyCode::Char('k') | KeyCode::Up => Outcome::Scroll(-1),
            KeyCode::Char('g') | KeyCode::Home if self.cursor.is_some() => {
                self.cursor = step(None, 0);
                Outcome::Redraw
            }
            KeyCode::Char('g') | KeyCode::Home => Outcome::Top,
            KeyCode::Char('r') => Outcome::Reload,
            KeyCode::Char('?') => {
                self.footer = Some((KEYS.into(), now, FOOTER * 2));
                Outcome::Redraw
            }
            KeyCode::Enter | KeyCode::Char('o') => {
                // with no cursor, the newest that opens
                let t = self.cursor.or_else(|| {
                    let gi = vm.artifacts.iter().position(crate::menu::opens)?;
                    let g = &vm.artifacts[gi];
                    Some(HitTarget { group: gi, item: (g.items.len() == 1 && g.title.is_none()).then_some(0) })
                });
                match t {
                    // a set's own row: all its pictures, large
                    Some(t) if t.item.is_none() => self.preview(t, vm, false, now, fx),
                    Some(t) => self.open(t, vm, hits, false, now, fx),
                    None => self.say("nothing to open yet", now),
                }
                Outcome::Redraw
            }
            KeyCode::Char('p') | KeyCode::Char(' ') => {
                if let Some(t) = self.cursor {
                    self.preview(t, vm, false, now, fx);
                }
                Outcome::Redraw
            }
            KeyCode::Char('y') => {
                if let Some(t) = self.cursor {
                    self.copy(t, vm, now, fx);
                }
                Outcome::Redraw
            }
            KeyCode::Char(d @ '1'..='9') => {
                let gi = (d as u8 - b'1') as usize;
                if !targets.iter().any(|t| t.group == gi) {
                    return Outcome::Nothing;
                }
                let g = &vm.artifacts[gi];
                let set = g.items.len() > 1 || g.title.is_some();
                if set {
                    let t = HitTarget { group: gi, item: None };
                    self.cursor = Some(t);
                    // a closed set opens; an open one stays open
                    if !targets.iter().any(|t| t.group == gi && t.item.is_some()) {
                        self.toggle(gi, vm, hits);
                    }
                    self.picked = Some(gi);
                } else {
                    let t = HitTarget { group: gi, item: Some(0) };
                    self.cursor = Some(t);
                    self.open(t, vm, hits, false, now, fx);
                }
                Outcome::Redraw
            }
            _ => Outcome::Nothing,
        }
    }

    /// Open a set drawn closed, close one drawn open.
    fn toggle(&mut self, gi: usize, vm: &ViewModel, hits: &[Hit]) {
        let shown = hits.iter().any(|h| h.target.group == gi && h.target.item.is_some());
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
            Some((_, None)) => self.toggle(t.group, vm, hits),
            Some((g, Some(it))) => {
                // a set clicked into stays open once seen, to pick among its pictures
                if g.items.len() > 1 || g.title.is_some() {
                    self.keep(t.group, vm, true);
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
        let Some((g, it)) = item(vm, t) else { return };
        if g.items.len() > 1 || g.title.is_some() {
            self.keep(t.group, vm, true);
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
        let Some((g, it)) = item(vm, t) else { return };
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
        let h = |row: u16, cols: std::ops::Range<u16>, group: usize, item: Option<usize>| Hit { row, cols, target: HitTarget { group, item } };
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
        assert_eq!(c.ui(t0).cursor, Some(HitTarget { group: 2, item: Some(0) }));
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
        let closed: Vec<Hit> = hits.iter().filter(|h| !(h.target.group == 1 && h.target.item.is_some())).cloned().collect();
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
        assert_eq!(c.handle(&key(KeyCode::Char('r')), &vm, &hits, t0, &mut fx), Outcome::Reload);
        // tab: the first target; j/k move it in drawing order
        c.handle(&key(KeyCode::Tab), &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget { group: 0, item: Some(0) }));
        for _ in 0..3 {
            c.handle(&key(KeyCode::Char('j')), &vm, &hits, t0, &mut fx);
        }
        assert_eq!(c.ui(t0).cursor, Some(HitTarget { group: 1, item: Some(1) }), "doc, set, a, b");
        c.handle(&key(KeyCode::Char('k')), &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).cursor, Some(HitTarget { group: 1, item: Some(0) }));
        c.handle(&key(KeyCode::Enter), &vm, &hits, t0, &mut fx);
        c.handle(&key(KeyCode::Char('p')), &vm, &hits, t0, &mut fx);
        c.handle(&key(KeyCode::Char('y')), &vm, &hits, t0, &mut fx);
        assert!(fx.log[0].starts_with("open File(") && fx.log[0].contains("a.png"), "{:?}", fx.log);
        assert!(fx.log[1].starts_with("preview") && fx.log[1].ends_with("back=false"), "{:?}", fx.log);
        assert!(fx.log[2].starts_with("copy /") && fx.log[2].ends_with("a.png"), "{:?}", fx.log);
        assert!(!fx.log.iter().any(|l| l == "back"), "keys never move focus");
        // esc takes the cursor away first, then quits
        assert_eq!(c.handle(&key(KeyCode::Esc), &vm, &hits, t0, &mut fx), Outcome::Redraw);
        assert_eq!(c.ui(t0).cursor, None);
        assert_eq!(c.handle(&key(KeyCode::Esc), &vm, &hits, t0, &mut fx), Outcome::Quit);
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
        let closed: Vec<Hit> = hits.iter().filter(|h| !(h.target.group == 1 && h.target.item.is_some())).cloned().collect();
        let mut c = Controller::new();
        c.handle(&key(KeyCode::Char('2')), &vm, &closed, t0, &mut fx);
        assert_eq!(c.ui(t0).open, ["pick"]);
        // ? lists the keys
        c.handle(&key(KeyCode::Char('?')), &vm, &hits, t0, &mut fx);
        assert_eq!(c.ui(t0).footer.as_deref(), Some(KEYS));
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

    #[test]
    fn links_on_the_cells_of_files_and_pages_only() {
        let (_d, vm, hits) = fixture();
        assert!(link_for(&vm, HitTarget { group: 0, item: Some(0) }, "lenovo").unwrap().starts_with("file://lenovo/"));
        assert_eq!(link_for(&vm, HitTarget { group: 2, item: Some(0) }, "h").as_deref(), Some("https://claude.ai/artifact/0f1e"));
        assert_eq!(link_for(&vm, HitTarget { group: 3, item: Some(0) }, "h"), None, "a commit");
        assert_eq!(link_for(&vm, HitTarget { group: 1, item: None }, "h"), None, "a set's row");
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
    fn the_wheel_scrolls() {
        let (_d, vm, hits) = fixture();
        let mut c = Controller::new();
        let mut fx = Rec::default();
        assert_eq!(c.handle(&mouse(MouseEventKind::ScrollDown, 1, 1), &vm, &hits, Instant::now(), &mut fx), Outcome::Scroll(3));
        assert_eq!(c.handle(&mouse(MouseEventKind::ScrollUp, 1, 1), &vm, &hits, Instant::now(), &mut fx), Outcome::Scroll(-3));
    }
}
