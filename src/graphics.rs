//! Pictures in a terminal view, behind two small traits so renderers never name a
//! protocol:
//!
//! - [`Graphics`] turns a picture into the cells a renderer lays out (pure, per frame);
//! - [`Sink`] gets the pictures on screen into the terminal (stateful, side effects).
//!
//! Kitty (`crate::kitty`) implements both. Without a graphics protocol, [`TextOnly`]
//! draws nothing and the renderer shows a caption instead. Another protocol, or a
//! non-terminal front end, adds an implementation here; renderers don't change.

use crate::host::{Env, Host};
use crate::viewmodel::Picture;
use ratatui::text::{Line, Span};

/// A picture placed in the frame: the backend's id for it, the file, and its cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub id: u32,
    pub path: String,
    pub cols: usize,
    pub rows: usize,
}

pub trait Graphics {
    /// Cell height / cell width in pixels.
    fn cell_hw(&self) -> f64;
    /// The `rows` lines (each `cols` cells) that show `pic` at `slot` (a name unique in
    /// the frame, e.g. `look/0`), or None when this backend draws no pictures.
    fn draw(&self, pic: &Picture, slot: &str, cols: usize, rows: usize) -> Option<(Placement, Vec<Line<'static>>)>;
    /// The placement id a span of [`draw`](Graphics::draw)'s output belongs to.
    fn placement_of(&self, span: &Span) -> Option<u32>;
}

pub trait Sink {
    /// The frame now shows exactly these placements: send new ones, free the others.
    fn frame(&mut self, placements: &[Placement]);
    /// The terminal may have lost what was sent (focus moved, resize): send all again.
    fn forget(&mut self);
}

/// No picture protocol: renderers fall back to text.
pub struct TextOnly;

impl Graphics for TextOnly {
    fn cell_hw(&self) -> f64 {
        2.0
    }
    fn draw(&self, _: &Picture, _: &str, _: usize, _: usize) -> Option<(Placement, Vec<Line<'static>>)> {
        None
    }
    fn placement_of(&self, _: &Span) -> Option<u32> {
        None
    }
}

impl Sink for () {
    fn frame(&mut self, _: &[Placement]) {}
    fn forget(&mut self) {}
}

/// What draws and what sends pictures in this terminal.
pub struct Backend {
    pub graphics: Box<dyn Graphics>,
    pub sink: Box<dyn Sink>,
}

/// Pick the backend: `AGENT_STATUS_IMAGES=off|kitty` overrides; otherwise kitty when
/// the (outer) terminal is kitty.
pub fn detect(env: Env, host: &Host) -> Backend {
    let kitty = match env("AGENT_STATUS_IMAGES").as_deref() {
        Some("off" | "0" | "no" | "none") => false,
        Some("kitty" | "on" | "1") => true,
        _ => host.terminal(env).is_some_and(|t| t.contains("kitty")) || (!host.is_tmux() && env("KITTY_WINDOW_ID").is_some()),
    };
    if kitty {
        let cells = crate::kitty::Kitty::new(host.cell_ratio(), std::process::id());
        Backend { graphics: Box::new(cells), sink: Box::new(crate::kitty::KittySink::new(host.clone(), Box::new(std::io::stdout()))) }
    } else {
        Backend { graphics: Box::new(TextOnly), sink: Box::new(()) }
    }
}

/// Cells for a `w`×`h` px picture within `max_cols`×`max_rows`, keeping its shape.
pub fn fit_cells(w: u32, h: u32, max_cols: usize, max_rows: usize, cell_hw: f64) -> (usize, usize) {
    if w == 0 || h == 0 || max_cols == 0 || max_rows == 0 {
        return (0, 0);
    }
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

    #[test]
    fn fit_keeps_the_shape() {
        // a phone screenshot 390×844 in 40 columns of 1:2 cells is tall: rows cap it
        assert_eq!(fit_cells(390, 844, 40, 20, 2.0), (18, 20));
        // a wide plot fills the width
        assert_eq!(fit_cells(1200, 400, 40, 20, 2.0), (40, 7));
        assert_eq!(fit_cells(0, 10, 40, 20, 2.0), (0, 0));
    }

    #[test]
    fn images_off_means_text_only() {
        let env = |k: &str| (k == "AGENT_STATUS_IMAGES").then(|| "off".to_string());
        let b = detect(&env, &Host::Bare);
        assert!(b.graphics.draw(&Picture { path: "/a.png".into(), w: 10, h: 10, ..Default::default() }, "x/0", 4, 2).is_none());
    }
}
