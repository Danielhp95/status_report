//! What the user is typing to an agent: its text, where the cursor is, and how both lie in
//! rows of a given width.

use std::ops::Range;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    text: String,
    /// The cursor, as a byte of `text`.
    at: usize,
}

/// A key that edits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Left,
    Right,
    Up,
    Down,
    Start,
    End,
    Back,
    Delete,
    /// The word before the cursor, and all of its row before it.
    BackWord,
    BackRow,
}

impl Draft {
    pub fn new(text: &str) -> Draft {
        Draft { text: text.into(), at: text.len() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn at(&self) -> usize {
        self.at
    }

    /// Put `s` in at the cursor: typed, or pasted from whatever else, without its controls.
    pub fn insert(&mut self, s: &str) {
        let s: String = s.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        self.text.insert_str(self.at, &s);
        self.at += s.len();
    }

    fn before(&self) -> usize {
        self.text[..self.at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn after(&self) -> usize {
        self.text[self.at..].chars().next().map_or(self.at, |c| self.at + c.len_utf8())
    }

    fn cut(&mut self, r: Range<usize>) {
        self.at = r.start;
        self.text.replace_range(r, "");
    }

    /// `width`: of the rows it is drawn in, which the cursor goes up and down by.
    pub fn edit(&mut self, e: Edit, width: usize) {
        let rows = self.rows(width);
        let (row, col) = self.cursor(&rows);
        match e {
            Edit::Left => self.at = self.before(),
            Edit::Right => self.at = self.after(),
            Edit::Up if row > 0 => self.at = self.to(&rows[row - 1], col),
            Edit::Up => self.at = 0,
            Edit::Down if row + 1 < rows.len() => self.at = self.to(&rows[row + 1], col),
            Edit::Down => self.at = self.text.len(),
            Edit::Start => self.at = rows[row].start,
            Edit::End => self.at = self.last(&rows, row),
            Edit::Back => self.cut(self.before()..self.at),
            Edit::Delete => self.cut(self.at..self.after()),
            Edit::BackWord => {
                let head = self.text[..self.at].trim_end();
                let from = head.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8());
                self.cut(from..self.at);
            }
            Edit::BackRow => self.cut(rows[row].start..self.at),
        }
    }

    /// The cursor's last place in a row: a row that goes on in the next ends before its
    /// last character, which would have the cursor in the next.
    fn last(&self, rows: &[Range<usize>], row: usize) -> usize {
        let r = &rows[row];
        let goes_on = rows.get(row + 1).is_some_and(|n| n.start == r.end);
        if goes_on { self.text[r.clone()].char_indices().next_back().map_or(r.end, |(i, _)| r.start + i) } else { r.end }
    }

    /// The place in a row nearest to `col` cells from its start.
    fn to(&self, row: &Range<usize>, col: usize) -> usize {
        let mut x = 0;
        for (i, c) in self.text[row.clone()].char_indices() {
            let w = c.width().unwrap_or(0);
            if x + w > col {
                return row.start + i;
            }
            x += w;
        }
        // the end of a row that goes on belongs to the next
        let rows_end = row.end;
        if self.text[rows_end..].starts_with('\n') || rows_end == self.text.len() { rows_end } else { self.text[..rows_end].char_indices().next_back().map_or(row.start, |(i, _)| i) }
    }

    /// Its rows, as ranges of its text: broken after a space where there is one, and with a
    /// cell to spare for the cursor. There is always one.
    pub fn rows(&self, width: usize) -> Vec<Range<usize>> {
        let room = width.saturating_sub(1).max(1);
        let mut rows = Vec::new();
        let mut start = 0;
        for line in self.text.split('\n') {
            let end = start + line.len();
            let (mut from, mut x, mut space) = (start, 0, None);
            for (i, c) in line.char_indices().map(|(i, c)| (start + i, c)) {
                let w = c.width().unwrap_or(0);
                // a space may take the cursor's cell, a word goes to the next row whole
                if x + w > room + usize::from(c == ' ') && i > from {
                    let cut = space.filter(|_| c != ' ').unwrap_or(i);
                    rows.push(from..cut);
                    from = cut;
                    x = self.text[from..i].chars().map(|c| c.width().unwrap_or(0)).sum();
                    space = None;
                }
                x += w;
                if c == ' ' {
                    space = Some(i + 1);
                }
            }
            // no cell left for the cursor after it
            if x > room && from < end {
                rows.push(from..end);
                from = end;
            }
            rows.push(from..end);
            start = end + 1;
        }
        rows
    }

    /// The row the cursor is in, and how many cells from its start.
    pub fn cursor(&self, rows: &[Range<usize>]) -> (usize, usize) {
        let row = rows.iter().rposition(|r| r.start <= self.at).unwrap_or(0);
        (row, self.text[rows[row].start..self.at].chars().map(|c| c.width().unwrap_or(0)).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text in rows of `width`, with `|` where the cursor is.
    fn drawn(d: &Draft, width: usize) -> Vec<String> {
        let rows = d.rows(width);
        let (row, _) = d.cursor(&rows);
        rows.iter().enumerate().map(|(i, r)| if i == row { format!("{}|{}", &d.text[r.start..d.at], &d.text[d.at..r.end]) } else { d.text[r.clone()].to_string() }).collect()
    }

    #[test]
    fn typing_and_taking_back() {
        let mut d = Draft::default();
        assert_eq!(drawn(&d, 20), ["|"]);
        d.insert("wärme die añadas");
        for (e, want) in [
            (Edit::Back, "wärme die añada|"),
            (Edit::BackWord, "wärme die |"),
            (Edit::BackWord, "wärme |"),
            (Edit::Left, "wärme| "),
            (Edit::Delete, "wärme|"),
            (Edit::Start, "|wärme"),
            (Edit::Right, "w|ärme"),
            (Edit::Right, "wä|rme"),
            (Edit::Back, "w|rme"),
            (Edit::End, "wrme|"),
            (Edit::Left, "wrm|e"),
            (Edit::BackRow, "|e"),
            (Edit::Back, "|e"),
            (Edit::Left, "|e"),
            (Edit::Delete, "|"),
            (Edit::Delete, "|"),
            (Edit::BackWord, "|"),
        ] {
            d.edit(e, 40);
            assert_eq!(drawn(&d, 40), [want], "after {e:?}");
        }
    }

    #[test]
    fn a_paste_keeps_its_lines_and_loses_its_controls() {
        let mut d = Draft::new("see:");
        d.insert("\r\none\ttwo\x1b[31m\rthree\u{7}");
        assert_eq!(d.text(), "see:\none    two[31m\nthree");
    }

    #[test]
    fn words_wrap_and_the_cursor_walks_the_rows() {
        let mut d = Draft::new("also look at the corks\n\nand the long-winded-one");
        assert_eq!(drawn(&d, 12), ["also look ", "at the ", "corks", "", "and the ", "long-winded", "-one|"]);
        let at = |d: &Draft| d.cursor(&d.rows(12));
        d.edit(Edit::Up, 12);
        assert_eq!(at(&d), (5, 4));
        d.edit(Edit::End, 12);
        assert_eq!(at(&d), (5, 10), "still in its row");
        for row in [4, 3, 2, 1, 0] {
            d.edit(Edit::Up, 12);
            assert_eq!(at(&d).0, row);
        }
        d.edit(Edit::Up, 12);
        assert_eq!(at(&d), (0, 0), "past the first row, to the start");
        for row in [1, 2, 3, 4, 5, 6] {
            d.edit(Edit::Down, 12);
            assert_eq!(at(&d).0, row);
        }
        d.edit(Edit::Down, 12);
        assert_eq!(drawn(&d, 12)[6], "-one|");
    }

    /// Whatever is typed, at any width: every character is in a row, none is wider than its
    /// room, and every key leaves the cursor between two characters.
    #[test]
    fn rows_hold_all_of_the_text() {
        let texts = ["", " ", "\n\n", "a", "日本語のテキストです", "a b c d e f g", "word  with   spaces", "no\nlines\n", "e\u{301}e\u{301}e\u{301} x", "averyveryverylongword and more"];
        for text in texts {
            for width in [0, 1, 2, 3, 5, 9, 40] {
                let mut d = Draft::new(text);
                let rows = d.rows(width);
                assert_eq!(rows.iter().map(|r| &text[r.clone()]).collect::<String>(), text.replace('\n', ""), "{text:?} at {width}");
                for r in &rows {
                    let w: usize = text[r.clone()].chars().map(|c| c.width().unwrap_or(0)).sum();
                    assert!(w <= width.max(2) || text[r.clone()].chars().filter(|c| c.width() != Some(0)).count() <= 1, "{:?} at {width}", &text[r.clone()]);
                }
                let (row, col) = d.cursor(&rows);
                assert!(row + 1 == rows.len() && (col < width.max(1) || width < 3), "{text:?} at {width}: the cursor has its cell: {rows:?}");
                for e in [Edit::Up, Edit::Left, Edit::Down, Edit::Up, Edit::End, Edit::Up, Edit::Start, Edit::Right, Edit::Down, Edit::Delete, Edit::Up, Edit::Back, Edit::Down, Edit::BackWord, Edit::BackRow] {
                    d.edit(e, width);
                    assert!(d.text.is_char_boundary(d.at) && d.at <= d.text.len(), "{text:?} at {width} after {e:?}");
                }
            }
        }
    }
}
