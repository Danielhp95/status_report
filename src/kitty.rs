//! Pictures in the pane through kitty's graphics protocol, with Unicode placeholders:
//! kitty reads the PNG from disk itself (`t=f`), and the pane prints ordinary text cells
//! (U+10EEEE, the image id in the foreground colour, row and column in diacritics) where
//! the picture goes. Text cells survive tmux pane switches, scrolling and clipping.
//!
//! `Kitty` is the `graphics::Graphics` (cells), `KittySink` the `graphics::Sink`
//! (escapes, through `host::Host::passthrough`). Nothing here knows about tmux.

use crate::graphics::{Graphics, Placement, Sink};
use crate::host::Host;
use crate::viewmodel::Picture;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use std::collections::HashSet;
use std::io::Write;
use std::time::{Duration, Instant};

pub const PLACEHOLDER: char = '\u{10EEEE}';

/// kitty's rowcolumn-diacritics.txt: the n-th entry encodes row or column n.
const DIACRITICS: [u32; 297] = [
    0x0305, 0x030D, 0x030E, 0x0310, 0x0312, 0x033D, 0x033E, 0x033F, 0x0346, 0x034A, 0x034B, 0x034C,
    0x0350, 0x0351, 0x0352, 0x0357, 0x035B, 0x0363, 0x0364, 0x0365, 0x0366, 0x0367, 0x0368, 0x0369,
    0x036A, 0x036B, 0x036C, 0x036D, 0x036E, 0x036F, 0x0483, 0x0484, 0x0485, 0x0486, 0x0487, 0x0592,
    0x0593, 0x0594, 0x0595, 0x0597, 0x0598, 0x0599, 0x059C, 0x059D, 0x059E, 0x059F, 0x05A0, 0x05A1,
    0x05A8, 0x05A9, 0x05AB, 0x05AC, 0x05AF, 0x05C4, 0x0610, 0x0611, 0x0612, 0x0613, 0x0614, 0x0615,
    0x0616, 0x0617, 0x0657, 0x0658, 0x0659, 0x065A, 0x065B, 0x065D, 0x065E, 0x06D6, 0x06D7, 0x06D8,
    0x06D9, 0x06DA, 0x06DB, 0x06DC, 0x06DF, 0x06E0, 0x06E1, 0x06E2, 0x06E4, 0x06E7, 0x06E8, 0x06EB,
    0x06EC, 0x0730, 0x0732, 0x0733, 0x0735, 0x0736, 0x073A, 0x073D, 0x073F, 0x0740, 0x0741, 0x0743,
    0x0745, 0x0747, 0x0749, 0x074A, 0x07EB, 0x07EC, 0x07ED, 0x07EE, 0x07EF, 0x07F0, 0x07F1, 0x07F3,
    0x0816, 0x0817, 0x0818, 0x0819, 0x081B, 0x081C, 0x081D, 0x081E, 0x081F, 0x0820, 0x0821, 0x0822,
    0x0823, 0x0825, 0x0826, 0x0827, 0x0829, 0x082A, 0x082B, 0x082C, 0x082D, 0x0951, 0x0953, 0x0954,
    0x0F82, 0x0F83, 0x0F86, 0x0F87, 0x135D, 0x135E, 0x135F, 0x17DD, 0x193A, 0x1A17, 0x1A75, 0x1A76,
    0x1A77, 0x1A78, 0x1A79, 0x1A7A, 0x1A7B, 0x1A7C, 0x1B6B, 0x1B6D, 0x1B6E, 0x1B6F, 0x1B70, 0x1B71,
    0x1B72, 0x1B73, 0x1CD0, 0x1CD1, 0x1CD2, 0x1CDA, 0x1CDB, 0x1CE0, 0x1DC0, 0x1DC1, 0x1DC3, 0x1DC4,
    0x1DC5, 0x1DC6, 0x1DC7, 0x1DC8, 0x1DC9, 0x1DCB, 0x1DCC, 0x1DD1, 0x1DD2, 0x1DD3, 0x1DD4, 0x1DD5,
    0x1DD6, 0x1DD7, 0x1DD8, 0x1DD9, 0x1DDA, 0x1DDB, 0x1DDC, 0x1DDD, 0x1DDE, 0x1DDF, 0x1DE0, 0x1DE1,
    0x1DE2, 0x1DE3, 0x1DE4, 0x1DE5, 0x1DE6, 0x1DFE, 0x20D0, 0x20D1, 0x20D4, 0x20D5, 0x20D6, 0x20D7,
    0x20DB, 0x20DC, 0x20E1, 0x20E7, 0x20E9, 0x20F0, 0x2CEF, 0x2CF0, 0x2CF1, 0x2DE0, 0x2DE1, 0x2DE2,
    0x2DE3, 0x2DE4, 0x2DE5, 0x2DE6, 0x2DE7, 0x2DE8, 0x2DE9, 0x2DEA, 0x2DEB, 0x2DEC, 0x2DED, 0x2DEE,
    0x2DEF, 0x2DF0, 0x2DF1, 0x2DF2, 0x2DF3, 0x2DF4, 0x2DF5, 0x2DF6, 0x2DF7, 0x2DF8, 0x2DF9, 0x2DFA,
    0x2DFB, 0x2DFC, 0x2DFD, 0x2DFE, 0x2DFF, 0xA66F, 0xA67C, 0xA67D, 0xA6F0, 0xA6F1, 0xA8E0, 0xA8E1,
    0xA8E2, 0xA8E3, 0xA8E4, 0xA8E5, 0xA8E6, 0xA8E7, 0xA8E8, 0xA8E9, 0xA8EA, 0xA8EB, 0xA8EC, 0xA8ED,
    0xA8EE, 0xA8EF, 0xA8F0, 0xA8F1, 0xAAB0, 0xAAB2, 0xAAB3, 0xAAB7, 0xAAB8, 0xAABE, 0xAABF, 0xAAC1,
    0xFE20, 0xFE21, 0xFE22, 0xFE23, 0xFE24, 0xFE25, 0xFE26, 0x10A0F, 0x10A38, 0x1D185, 0x1D186, 0x1D187,
    0x1D188, 0x1D189, 0x1D1AA, 0x1D1AB, 0x1D1AC, 0x1D1AD, 0x1D242, 0x1D243, 0x1D244,
];

/// Rows and columns one placement can address.
pub const MAX_CELLS: usize = DIACRITICS.len();

fn diacritic(n: usize) -> char {
    char::from_u32(DIACRITICS[n.min(MAX_CELLS - 1)]).unwrap_or('\u{0305}')
}

/// A stable 24-bit id (never 0) for a picture in a slot at a size: a new file, mtime or
/// size is a new image. `slot` tells two copies of one file apart (panel, position);
/// `salt` (per view) keeps two views from deleting each other's pictures.
pub fn image_id(path: &str, mtime: f64, cols: usize, rows: usize, slot: &str, salt: u32) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in path
        .bytes()
        .chain(mtime.to_bits().to_le_bytes())
        .chain((cols as u32).to_le_bytes())
        .chain((rows as u32).to_le_bytes())
        .chain(slot.bytes())
        .chain(salt.to_le_bytes())
    {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    let id = (h ^ (h >> 24)) & 0x00ff_ffff;
    if id == 0 { 1 } else { id }
}

/// The foreground colour that names image `id` to kitty.
pub fn id_color(id: u32) -> Color {
    Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8)
}

/// One row of placeholder cells: each cell carries its row and column explicitly, so a
/// redraw of any single cell (ratatui diffs cells) still places the right piece.
pub fn placeholder_row(row: usize, cols: usize) -> String {
    let mut s = String::with_capacity(cols * 8);
    for c in 0..cols.min(MAX_CELLS) {
        s.push(PLACEHOLDER);
        s.push(diacritic(row));
        s.push(diacritic(c));
    }
    s
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= ch.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Ask kitty to read the PNG at `path` and make a virtual placement of `cols`×`rows` cells
/// for the placeholders. `q=2`: kitty sends no replies (they would arrive as keystrokes).
pub fn transmit(id: u32, path: &str, cols: usize, rows: usize) -> String {
    format!("\x1b_Ga=T,t=f,f=100,i={id},U=1,c={cols},r={rows},q=2;{}\x1b\\", base64(path.as_bytes()))
}

/// Free image `id` and its data.
pub fn delete(id: u32) -> String {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\")
}

/// Pictures as kitty Unicode placeholders.
pub struct Kitty {
    cell_hw: f64,
    /// Mixed into ids: this view's own, so two views never free each other's pictures.
    salt: u32,
}

impl Kitty {
    pub fn new(cell_hw: Option<f64>, salt: u32) -> Kitty {
        Kitty { cell_hw: cell_hw.filter(|r| (0.8..=4.0).contains(r)).unwrap_or(2.0), salt }
    }
}

impl Graphics for Kitty {
    fn cell_hw(&self) -> f64 {
        self.cell_hw
    }
    fn draw(&self, pic: &Picture, slot: &str, cols: usize, rows: usize) -> Option<(Placement, Vec<Line<'static>>)> {
        let (cols, rows) = match cols.max(rows) {
            0..=MAX_CELLS => (cols, rows),
            _ => crate::graphics::fit_cells(pic.w, pic.h, cols.min(MAX_CELLS), rows.min(MAX_CELLS), self.cell_hw),
        };
        if cols == 0 || rows == 0 || pic.w == 0 {
            return None;
        }
        let id = image_id(&pic.path, pic.mtime, cols, rows, slot, self.salt);
        let style = Style::default().fg(id_color(id));
        let lines = (0..rows).map(|r| Line::from(Span::styled(placeholder_row(r, cols), style))).collect();
        Some((Placement { id, path: pic.path.clone(), cols, rows }, lines))
    }
    fn placement_of(&self, span: &Span) -> Option<u32> {
        match span.style.fg {
            Some(Color::Rgb(r, g, b)) if span.content.starts_with(PLACEHOLDER) => Some((r as u32) << 16 | (g as u32) << 8 | b as u32),
            _ => None,
        }
    }
}

/// Sends pictures to kitty: kitty reads each file itself, so only paths travel.
pub struct KittySink {
    host: Host,
    out: Box<dyn Write>,
    /// Images kitty holds for this view.
    sent: HashSet<u32>,
    /// Whether the host passes escapes on now, checked at most once a second.
    visible: bool,
    checked: Option<Instant>,
}

impl KittySink {
    pub fn new(host: Host, out: Box<dyn Write>) -> KittySink {
        KittySink { host, out, sent: HashSet::new(), visible: true, checked: None }
    }

    fn write(&mut self, s: &str) {
        if !s.is_empty() {
            let _ = self.out.write_all(s.as_bytes());
            let _ = self.out.flush();
        }
    }

    fn free_all(&mut self) {
        let out: String = self.sent.drain().map(|id| self.host.passthrough(&delete(id))).collect();
        self.write(&out);
    }
}

impl Sink for KittySink {
    fn frame(&mut self, placements: &[Placement]) {
        // what is sent while the host hides the pane is lost: hold it, and send it all
        // again when the pane is back
        if !placements.is_empty() && self.checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            let now = self.host.visible();
            self.checked = Some(Instant::now());
            if now && !self.visible {
                self.free_all();
            }
            self.visible = now;
        }
        if !self.visible {
            return;
        }
        let mut out = String::new();
        for p in placements {
            if self.sent.insert(p.id) {
                out.push_str(&self.host.passthrough(&transmit(p.id, &p.path, p.cols, p.rows)));
            }
        }
        let keep: HashSet<u32> = placements.iter().map(|p| p.id).collect();
        let gone: Vec<u32> = self.sent.iter().filter(|id| !keep.contains(id)).copied().collect();
        for id in gone {
            out.push_str(&self.host.passthrough(&delete(id)));
            self.sent.remove(&id);
        }
        self.write(&out);
    }

    fn forget(&mut self) {
        self.free_all();
        self.checked = None;
    }
}

impl Drop for KittySink {
    fn drop(&mut self) {
        self.free_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::w;
    use std::sync::{Arc, Mutex};

    /// Kitty counts no further than 297 cells: a bigger picture gets smaller, not another shape.
    #[test]
    fn a_picture_past_the_most_cells_keeps_its_shape() {
        let pic = |w, h| Picture { path: "/a.png".into(), w, h, ..Default::default() };
        let gfx = Kitty::new(Some(2.0), 0);
        let size = |p: &Picture, c, r| gfx.draw(p, "", c, r).map(|(p, lines)| (p.cols, p.rows, lines.len())).unwrap();
        assert_eq!(size(&pic(600, 600), 398, 199), (MAX_CELLS, 149, 149));
        assert_eq!(size(&pic(400, 1200), 264, 396).1, MAX_CELLS);
        assert!((196..=200).contains(&size(&pic(400, 1200), 264, 396).0));
        assert_eq!(size(&pic(600, 600), 40, 20), (40, 20, 20));
    }

    #[test]
    fn placeholders_are_one_cell_each_and_carry_row_and_column() {
        let row = placeholder_row(2, 3);
        assert_eq!(w(&row), 3);
        let cs: Vec<char> = row.chars().collect();
        assert_eq!(cs.len(), 9);
        assert_eq!((cs[0], cs[1], cs[2]), (PLACEHOLDER, '\u{030E}', '\u{0305}'));
        assert_eq!((cs[6], cs[7], cs[8]), (PLACEHOLDER, '\u{030E}', '\u{030E}'));
        // ratatui puts each placeholder, with its diacritics, in one cell
        let mut buf = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 5, 1));
        buf.set_string(0, 0, &row, ratatui::style::Style::default());
        assert_eq!(buf[(1, 0)].symbol(), "\u{10EEEE}\u{030E}\u{030D}");
        assert_eq!(buf[(3, 0)].symbol(), " ");
    }

    #[test]
    fn escapes() {
        assert_eq!(base64(b"/a.png"), "L2EucG5n");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(transmit(7, "/a.png", 10, 4), "\x1b_Ga=T,t=f,f=100,i=7,U=1,c=10,r=4,q=2;L2EucG5n\x1b\\");
        assert_eq!(id_color(0x0a0b0c), Color::Rgb(10, 11, 12));
        let id = image_id("/a.png", 1.0, 10, 4, "look/0", 1);
        assert!(id > 0 && id < 1 << 24);
        assert_ne!(id, image_id("/a.png", 2.0, 10, 4, "look/0", 1));
        assert_ne!(id, image_id("/a.png", 1.0, 10, 4, "look/1", 1));
        assert_ne!(id, image_id("/a.png", 1.0, 10, 4, "look/0", 2));
    }

    #[test]
    fn draw_and_find_placements() {
        let k = Kitty::new(Some(2.0), 3);
        let pic = Picture { path: "/a.png".into(), w: 10, h: 10, mtime: 1.0, ..Default::default() };
        let (p, lines) = k.draw(&pic, "look/0", 4, 2).unwrap();
        assert_eq!((p.cols, p.rows, lines.len()), (4, 2, 2));
        assert_eq!(k.placement_of(&lines[1].spans[0]), Some(p.id));
        assert_eq!(k.placement_of(&Span::raw("text")), None);
        assert!(k.draw(&Picture { w: 0, ..pic }, "look/0", 4, 2).is_none());
    }

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn sink_sends_new_frees_gone_and_resends_after_forget() {
        let buf = Buf::default();
        let take = |b: &Buf| String::from_utf8(std::mem::take(&mut *b.0.lock().unwrap())).unwrap();
        let mut s = KittySink::new(Host::Bare, Box::new(buf.clone()));
        let p = |id| Placement { id, path: "/a.png".into(), cols: 2, rows: 1 };
        s.frame(&[p(1), p(2)]);
        let out = take(&buf);
        assert!(out.contains("i=1,") && out.contains("i=2,") && out.contains("a=T"));
        s.frame(&[p(1), p(2)]);
        assert_eq!(take(&buf), "", "nothing new, nothing sent");
        s.frame(&[p(2)]);
        assert_eq!(take(&buf), delete(1));
        s.forget();
        assert_eq!(take(&buf), delete(2));
        s.frame(&[p(2)]);
        assert!(take(&buf).contains("a=T,t=f,f=100,i=2,"));
        drop(s);
        assert_eq!(take(&buf), delete(2), "freed on exit");
    }
}
