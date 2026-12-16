//! Pictures in the pane through kitty's graphics protocol, with Unicode placeholders:
//! kitty reads the PNG from disk itself (`t=f`), and the pane prints ordinary text cells
//! (U+10EEEE, the image id in the foreground colour, row and column in diacritics) where
//! the picture goes. Text cells survive tmux pane switches, scrolling and clipping.
//!
//! Only the transport knows about tmux (`wrap`): leaving tmux means dropping that wrap.

use ratatui::style::Color;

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

/// Inside tmux, escapes reach kitty only through passthrough (`allow-passthrough on`).
pub fn wrap(seq: &str, tmux: bool) -> String {
    if tmux { format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b")) } else { seq.to_string() }
}

/// Where the pane runs: whether kitty draws the pictures, whether escapes need the tmux
/// wrap, and how tall a cell is for its width (for the picture's aspect ratio).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gfx {
    pub kitty: bool,
    pub tmux: bool,
    /// cell height / cell width in pixels
    pub cell_hw: f64,
    /// Mixed into image ids: this view's own (the process id).
    pub salt: u32,
}

impl Default for Gfx {
    fn default() -> Self {
        Gfx { kitty: false, tmux: false, cell_hw: 2.0, salt: 0 }
    }
}

/// Detect the terminal. `AGENT_STATUS_IMAGES=off|kitty` overrides.
pub fn detect(env: &dyn Fn(&str) -> Option<String>) -> Gfx {
    let tmux = env("TMUX").is_some_and(|v| !v.is_empty());
    let tmux_fmt = |f: &str| -> Option<String> {
        if !tmux {
            return None;
        }
        let out = std::process::Command::new("tmux").args(["display", "-p", f]).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    };
    let kitty = match env("AGENT_STATUS_IMAGES").as_deref() {
        Some("off") | Some("0") | Some("no") | Some("none") => false,
        Some("kitty") | Some("on") | Some("1") => true,
        _ => {
            if tmux {
                tmux_fmt("#{client_termname}").is_some_and(|t| t.contains("kitty"))
            } else {
                env("KITTY_WINDOW_ID").is_some() || env("TERM").is_some_and(|t| t.contains("kitty"))
            }
        }
    };
    let mut cell_hw = cell_ratio_from_tty();
    if cell_hw.is_none() {
        cell_hw = tmux_fmt("#{client_cell_width}x#{client_cell_height}").and_then(|s| {
            let (w, h) = s.split_once('x')?;
            let (w, h): (f64, f64) = (w.parse().ok()?, h.parse().ok()?);
            (w > 0.0 && h > 0.0).then_some(h / w)
        });
    }
    Gfx { kitty, tmux, cell_hw: cell_hw.filter(|r| (0.8..=4.0).contains(r)).unwrap_or(2.0), salt: std::process::id() }
}

fn cell_ratio_from_tty() -> Option<f64> {
    // SAFETY: TIOCGWINSZ fills a winsize; a failed call leaves it zeroed.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    (ok && ws.ws_xpixel > 0 && ws.ws_ypixel > 0 && ws.ws_col > 0 && ws.ws_row > 0)
        .then(|| (ws.ws_ypixel as f64 / ws.ws_row as f64) / (ws.ws_xpixel as f64 / ws.ws_col as f64))
}

/// tmux passes escapes on (with `allow-passthrough on`) only from a pane on screen.
/// Reads `#{window_active} #{session_attached}` for `pane`; outside tmux, always visible.
pub fn pane_visible(tmux: bool, pane: Option<&str>) -> bool {
    if !tmux {
        return true;
    }
    let mut cmd = std::process::Command::new("tmux");
    cmd.args(["display", "-p"]);
    if let Some(p) = pane {
        cmd.args(["-t", p]);
    }
    cmd.arg("#{window_active} #{session_attached}");
    match cmd.output() {
        Ok(o) if o.status.success() => visible_from(&String::from_utf8_lossy(&o.stdout)),
        _ => true,
    }
}

fn visible_from(out: &str) -> bool {
    let mut it = out.split_whitespace();
    matches!((it.next(), it.next()), (Some("1"), Some(n)) if n != "0")
}

/// Cells for a `w`×`h` px picture within `max_cols`×`max_rows`, keeping its shape.
pub fn fit_cells(w: u32, h: u32, max_cols: usize, max_rows: usize, cell_hw: f64) -> (usize, usize) {
    if w == 0 || h == 0 || max_cols == 0 || max_rows == 0 {
        return (0, 0);
    }
    let max_cols = max_cols.min(MAX_CELLS);
    let max_rows = max_rows.min(MAX_CELLS);
    let aspect = h as f64 / w as f64 / cell_hw; // rows per column
    let mut cols = max_cols;
    let mut rows = (cols as f64 * aspect).round().max(1.0) as usize;
    if rows > max_rows {
        rows = max_rows;
        cols = ((rows as f64 / aspect).round() as usize).clamp(1, max_cols);
    }
    (cols, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::w;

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
        assert_eq!(wrap("\x1b_Gx\x1b\\", true), "\x1bPtmux;\x1b\x1b_Gx\x1b\x1b\\\x1b\\");
        assert_eq!(id_color(0x0a0b0c), Color::Rgb(10, 11, 12));
        let id = image_id("/a.png", 1.0, 10, 4, "look/0", 1);
        assert!(id > 0 && id < 1 << 24);
        assert_ne!(id, image_id("/a.png", 2.0, 10, 4, "look/0", 1));
        assert_ne!(id, image_id("/a.png", 1.0, 10, 4, "look/1", 1));
        assert_ne!(id, image_id("/a.png", 1.0, 10, 4, "look/0", 2));
    }

    #[test]
    fn visibility() {
        assert!(visible_from("1 1\n"));
        assert!(visible_from("1 2"));
        assert!(!visible_from("0 1"));
        assert!(!visible_from("1 0"));
        assert!(pane_visible(false, None));
    }

    #[test]
    fn fit_keeps_the_shape() {
        // a phone screenshot 390×844 in 40 columns of 1:2 cells is tall: rows cap it
        assert_eq!(fit_cells(390, 844, 40, 20, 2.0), (18, 20));
        // a wide plot fills the width
        assert_eq!(fit_cells(1200, 400, 40, 20, 2.0), (40, 7));
        assert_eq!(fit_cells(0, 10, 40, 20, 2.0), (0, 0));
    }
}
