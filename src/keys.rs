//! Every key and mouse action of the pane, in one table: `input` looks up here what one
//! does, and the `?` popup and `--help` print it. What is not here does nothing.

use crate::draft::Edit;
use ratatui::crossterm::event::KeyCode::{self, *};

/// What is pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Key(KeyCode),
    Ctrl(char),
    Shift(KeyCode),
    Alt(KeyCode),
    /// The number of an artifact's row.
    Digit,
    /// Right after a set's number, the letter of one of its pictures.
    Letter,
    /// One key, and then the other.
    Then(char, char),
    Click,
    RightClick,
    WheelDown,
    WheelUp,
    /// The terminal sees to it, and the pane never hears of it.
    Terminal(&'static str),
}

/// What it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// By so many rows, screenfuls or halves of one.
    Scroll(isize),
    Screen(isize),
    Half(isize),
    Top,
    End,
    /// Move the highlight; with none, put it on the first artifact.
    Step(isize),
    First,
    Unmark,
    /// To an agent's page, so many on from this one.
    Flip(isize),
    Back,
    /// What is highlighted, or was clicked.
    Open,
    Preview,
    Copy,
    Newest,
    Number,
    Picture,
    Fold,
    Refresh,
    Help,
    Quit,
    /// Open the box to write to an agent in, and what its keys do there. The rest is text.
    Write,
    Edit(Edit),
    NewLine,
    Send,
    Shut,
    /// To the question that is up: the window with its answers, or the session's own pane.
    /// There: move among the answers, send the one the keys are on or the one with that
    /// number, go to the next question, and close it.
    Ask,
    Pick(isize),
    Choose,
    Nth,
    Next(isize),
    Leave,
}

// Where a press is: on the pane or on an agent's page, with the highlight (or the mouse) on
// nothing, on an agent or on an artifact; on the line to write in, on a page; in the box it
// opens; on the window with the keys, which lies over all of it, or the one with the answers
// to a question; or (a click) on the question itself.
pub const PANE: u16 = 0b0_0000_0111;
pub const PAGE: u16 = 0b1_0011_1000;
pub const FREE: u16 = 0b0_0000_1001;
pub const AGENT: u16 = 0b0_0001_0010;
pub const ARTIFACT: u16 = 0b0_0010_0100;
pub const POPUP: u16 = 0b0_0100_0000;
pub const BOX: u16 = 0b0_1000_0000;
pub const LINE: u16 = 0b1_0000_0000;
pub const ANSWERS: u16 = 0b10_0000_0000;
pub const ASKED: u16 = 0b100_0000_0000;
const ANY: u16 = PANE | PAGE;
const LIT: u16 = AGENT | ARTIFACT;

/// Presses that do the same in the same places.
type Bind = (u16, &'static [Press], Act);

pub struct Row {
    pub binds: &'static [Bind],
    pub says: &'static str,
}

pub struct Group {
    pub title: &'static str,
    pub rows: &'static [Row],
}

const fn c(c: char) -> Press {
    Press::Key(Char(c))
}

pub const TABLE: &[Group] = &[
    Group {
        title: "MOVING AROUND",
        rows: &[
            Row {
                binds: &[
                    (FREE | POPUP, &[c('j'), Press::Key(Down)], Act::Scroll(1)),
                    (FREE | POPUP, &[c('k'), Press::Key(Up)], Act::Scroll(-1)),
                    (ANY | POPUP, &[Press::WheelDown], Act::Scroll(3)),
                    (ANY | POPUP, &[Press::WheelUp], Act::Scroll(-3)),
                ],
                says: "scroll \"since you looked\", or the page you are on",
            },
            Row {
                binds: &[
                    (PAGE & FREE | POPUP, &[c(' ')], Act::Screen(1)),
                    (PAGE | POPUP, &[Press::Key(PageDown)], Act::Screen(1)),
                    (PAGE | POPUP, &[Press::Key(PageUp)], Act::Screen(-1)),
                ],
                says: "scroll a page by a screenful",
            },
            Row {
                binds: &[(PAGE | POPUP, &[Press::Ctrl('d')], Act::Half(1)), (PAGE | POPUP, &[Press::Ctrl('u')], Act::Half(-1))],
                says: "or by half of one",
            },
            Row {
                binds: &[
                    (FREE | POPUP, &[c('g'), Press::Key(Home)], Act::Top),
                    (LIT, &[c('g'), Press::Key(Home)], Act::First),
                    (PAGE | POPUP, &[c('G'), Press::Key(End)], Act::End),
                ],
                says: "to the top, or to the end of a page",
            },
            Row { binds: &[(ANY, &[Press::Key(Tab)], Act::Step(1)), (ANY, &[Press::Key(BackTab)], Act::Step(-1))], says: "highlight an artifact, then the next or the one before" },
            Row {
                binds: &[
                    (LIT, &[c('j'), Press::Key(Down)], Act::Step(1)),
                    (LIT, &[c('k'), Press::Key(Up)], Act::Step(-1)),
                    (ARTIFACT, &[c('l'), Press::Key(Right)], Act::Step(1)),
                    (LIT, &[c('h'), Press::Key(Left)], Act::Step(-1)),
                ],
                says: "move the highlight, up to the agents too",
            },
            Row { binds: &[(LIT, &[Press::Key(Esc)], Act::Unmark)], says: "take the highlight away" },
        ],
    },
    Group {
        title: "AGENTS",
        rows: &[
            Row { binds: &[(FREE, &[Press::Key(Right), c('l')], Act::Flip(1)), (FREE, &[Press::Key(Left), c('h')], Act::Flip(-1))], says: "the next agent's page, or the one before" },
            Row { binds: &[(AGENT, &[Press::Click, Press::Key(Enter), c('o'), Press::Key(Right), c('l')], Act::Open)], says: "open the page of the agent clicked or highlighted" },
            Row { binds: &[(PAGE & FREE, &[Press::Key(Esc)], Act::Back), (PAGE, &[c('q')], Act::Back)], says: "back from an agent's page" },
        ],
    },
    Group {
        title: "ANSWERING A QUESTION",
        rows: &[
            Row { binds: &[(ANY | POPUP, &[c('a')], Act::Ask), (ASKED, &[Press::Click], Act::Ask)], says: "answer the question that is up (a prompt: go to it)" },
            Row { binds: &[(ANSWERS, &[Press::Key(Enter), Press::Click], Act::Choose), (ANSWERS, &[Press::Digit], Act::Nth)], says: "send that answer; the last row lets you write another" },
            Row {
                binds: &[
                    (ANSWERS, &[c('j'), Press::Key(Down)], Act::Pick(1)),
                    (ANSWERS, &[c('k'), Press::Key(Up)], Act::Pick(-1)),
                    (ANSWERS, &[c('l'), Press::Key(Right)], Act::Next(1)),
                    (ANSWERS, &[c('h'), Press::Key(Left)], Act::Next(-1)),
                ],
                says: "move among them, or on to the next question",
            },
            Row { binds: &[(ANSWERS, &[Press::Key(Esc), c('q'), c('a')], Act::Leave)], says: "leave it unanswered" },
        ],
    },
    Group {
        title: "WRITING TO AN AGENT",
        rows: &[
            Row {
                binds: &[(PAGE & FREE, &[c('m'), Press::Key(Enter)], Act::Write), (AGENT, &[c('m')], Act::Write), (LINE, &[Press::Click], Act::Write)],
                says: "write to this page's agent, or the one highlighted",
            },
            Row { binds: &[(BOX, &[Press::Key(Enter)], Act::Send)], says: "send it, to that agent alone" },
            Row { binds: &[(BOX, &[Press::Shift(Enter), Press::Alt(Enter), Press::Ctrl('j')], Act::NewLine)], says: "start a new line" },
            Row {
                binds: &[
                    (BOX, &[Press::Key(Left)], Act::Edit(Edit::Left)),
                    (BOX, &[Press::Key(Right)], Act::Edit(Edit::Right)),
                    (BOX, &[Press::Key(Up)], Act::Edit(Edit::Up)),
                    (BOX, &[Press::Key(Down)], Act::Edit(Edit::Down)),
                    (BOX, &[Press::Key(Home)], Act::Edit(Edit::Start)),
                    (BOX, &[Press::Key(End)], Act::Edit(Edit::End)),
                ],
                says: "move in what you typed",
            },
            Row { binds: &[(BOX, &[Press::Ctrl('a')], Act::Edit(Edit::Start)), (BOX, &[Press::Ctrl('e')], Act::Edit(Edit::End))], says: "to the start or the end of the row" },
            Row { binds: &[(BOX, &[Press::Key(Backspace)], Act::Edit(Edit::Back)), (BOX, &[Press::Key(Delete)], Act::Edit(Edit::Delete))], says: "take out the character before, or after" },
            Row { binds: &[(BOX, &[Press::Ctrl('w')], Act::Edit(Edit::BackWord)), (BOX, &[Press::Ctrl('u')], Act::Edit(Edit::BackRow))], says: "take out the word before, or the row" },
            Row { binds: &[(BOX, &[Press::Key(Esc)], Act::Shut)], says: "put it aside: what you typed stays" },
        ],
    },
    Group {
        title: "ARTIFACTS",
        rows: &[
            Row { binds: &[(ARTIFACT, &[Press::Click, Press::Key(Enter), c('o')], Act::Open)], says: "open it; a click on a set unfolds it, ⏎ shows all of it" },
            Row { binds: &[(FREE, &[c('o')], Act::Newest), (PANE & FREE, &[Press::Key(Enter)], Act::Newest)], says: "with nothing highlighted: open the newest" },
            Row { binds: &[(ARTIFACT, &[Press::RightClick, c('p'), c(' ')], Act::Preview)], says: "preview it, large" },
            Row { binds: &[(ARTIFACT, &[c('y')], Act::Copy)], says: "copy its path or its link" },
            Row { binds: &[(ANY, &[Press::Digit], Act::Number), (ANY, &[Press::Letter], Act::Picture)], says: "open the row with that number, then a picture of its set" },
            Row { binds: &[(ANY, &[Press::Then('z', 'a')], Act::Fold)], says: "unfold a set, or fold it" },
            Row { binds: &[(0, &[Press::Terminal("shift+click")], Act::Open)], says: "open it with the terminal's own links" },
        ],
    },
    Group {
        title: "THE PANE",
        rows: &[
            Row { binds: &[(ANY, &[c('r')], Act::Refresh)], says: "ask the agents for a fresh status; on a page, only its own" },
            Row { binds: &[(ANY, &[c('?')], Act::Help)], says: "show these keys" },
            Row { binds: &[(POPUP, &[c('?'), Press::Key(Esc), c('q'), Press::Click], Act::Help)], says: "close this list" },
            Row { binds: &[(PANE, &[c('q')], Act::Quit), (ANY | POPUP | BOX | ANSWERS, &[Press::Ctrl('c')], Act::Quit)], says: "close the pane" },
            Row { binds: &[(0, &[Press::Terminal("shift+drag")], Act::Copy)], says: "select text, as the pane takes the clicks" },
        ],
    },
];

/// What a press does at `at`; `is` says whether it is the one a bind names.
pub fn find(at: u16, is: impl Fn(Press) -> bool) -> Option<Act> {
    let mut binds = TABLE.iter().flat_map(|g| g.rows).flat_map(|r| r.binds);
    binds.find(|(on, presses, _)| on & at != 0 && presses.iter().any(|p| is(*p))).map(|b| b.2)
}

fn name(p: Press) -> String {
    match p {
        Press::Key(k) => match k {
            Char(' ') => "space".into(),
            Char(c) => c.into(),
            Enter => "⏎".into(),
            Tab => "tab".into(),
            BackTab => "shift+tab".into(),
            Esc => "esc".into(),
            Up => "↑".into(),
            Down => "↓".into(),
            Left => "←".into(),
            Right => "→".into(),
            PageUp => "PgUp".into(),
            PageDown => "PgDn".into(),
            Home => "home".into(),
            End => "end".into(),
            Backspace => "backspace".into(),
            Delete => "del".into(),
            k => format!("{k:?}"),
        },
        Press::Ctrl(c) => format!("ctrl+{c}"),
        Press::Shift(k) => format!("shift+{}", name(Press::Key(k))),
        Press::Alt(k) => format!("alt+{}", name(Press::Key(k))),
        Press::Digit => "1–9".into(),
        Press::Letter => "a b …".into(),
        Press::Then(a, b) => format!("{a} {b}"),
        Press::Click => "click".into(),
        Press::RightClick => "right-click".into(),
        Press::WheelDown => "wheel".into(),
        // the same wheel
        Press::WheelUp => String::new(),
        Press::Terminal(t) => t.into(),
    }
}

impl Row {
    /// Its keys by name, each once; a dot between those that do different things.
    pub fn keys(&self) -> String {
        let apart = |a: Act, b: Act| a != b && !matches!((a, b), (Act::Edit(_), Act::Edit(_)));
        let mut out: Vec<String> = Vec::new();
        let mut last = None;
        for (_, presses, act) in self.binds {
            for n in presses.iter().map(|p| name(*p)).filter(|n| !n.is_empty()) {
                if out.contains(&n) {
                    continue;
                }
                if last.is_some_and(|l| apart(l, *act)) {
                    out.push("·".into());
                }
                last = Some(*act);
                out.push(n);
            }
        }
        out.join(" ")
    }
}

/// The width of the widest `keys`.
pub fn widest() -> usize {
    TABLE.iter().flat_map(|g| g.rows).map(|r| r.keys().chars().count()).max().unwrap_or(0)
}

/// The whole list as plain text, for `--help`.
pub fn text() -> String {
    let width = widest();
    let group = |g: &Group| {
        let rows: String = g.rows.iter().map(|r| format!("  {:<width$}  {}\n", r.keys(), r.says)).collect();
        format!("{}\n{rows}", g.title)
    };
    TABLE.iter().map(group).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_does_one_thing_in_one_place() {
        let mut seen: Vec<(u16, Press)> = Vec::new();
        for (on, presses, _) in TABLE.iter().flat_map(|g| g.rows).flat_map(|r| r.binds) {
            for (bit, p) in (0..16).filter(|b| on >> b & 1 == 1).flat_map(|b| presses.iter().map(move |p| (b, *p))) {
                assert!(!seen.contains(&(bit, p)), "{p:?} does two things in place {bit}");
                seen.push((bit, p));
            }
        }
        assert!(seen.len() > 60, "{}", seen.len());
    }

    #[test]
    fn the_list_as_text() {
        let t = text();
        for row in ["  j ↓ · k ↑ · wheel  ", "  g home · G end  ", "  → l · ← h  ", "  1–9 · a b …  ", "  z a  ", "  r  "] {
            assert!(t.contains(row), "{row:?} is not in\n{t}");
        }
    }
}
