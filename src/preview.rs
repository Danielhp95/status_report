//! `agent-status preview`: what the pane's right-click (or `p`) shows in a tmux popup,
//! read-only. A picture large (kitty graphics; several step with ←/→), a text file
//! through `bat` (or `less`), and for anything else its details: an HTML page's title, a
//! PDF's pages, what `file` calls it, its size. `o` opens it with the desktop's default
//! app, `y` copies its path or link, `q` closes.

use crate::open::{self, Desktop, Display, Look, Target};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "usage: agent-status preview PATH...   (a picture, several step with ←/→; a text file; any other file's details)
       agent-status preview --link URL [--name NAME]";

#[derive(Debug, PartialEq)]
pub enum Ask {
    Files(Vec<String>),
    Link { url: String, name: String },
}

pub fn parse(args: &[String]) -> Result<Ask, String> {
    match args.first().map(String::as_str) {
        Some("--link") => {
            let url = args.get(1).cloned().ok_or("--link needs a URL")?;
            let name = match args.get(2).map(String::as_str) {
                Some("--name") => args.get(3).cloned().unwrap_or_default(),
                _ => String::new(),
            };
            Ok(Ask::Link { url, name })
        }
        Some(_) if args.iter().all(|a| !a.starts_with('-')) => Ok(Ask::Files(args.to_vec())),
        _ => Err(USAGE.into()),
    }
}

pub fn human(n: u64) -> String {
    match n {
        n if n < 1024 => format!("{n} B"),
        n if n < 1024 * 1024 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
    }
}

/// An HTML page's `<title>`, whitespace folded.
pub fn html_title(bytes: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(bytes);
    let low = s.to_ascii_lowercase();
    let a = low.find("<title")?;
    let a = a + low[a..].find('>')? + 1;
    let b = a + low[a..].find("</title")?;
    let t = s[a..b].split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then_some(t)
}

/// A PDF's page count, read cheaply: its page objects (not the `/Pages` tree nodes).
pub fn pdf_pages(bytes: &[u8]) -> Option<usize> {
    if !bytes.starts_with(b"%PDF") {
        return None;
    }
    let mut n = 0;
    for pat in [&b"/Type /Page"[..], &b"/Type/Page"[..]] {
        let mut i = 0;
        while let Some(k) = bytes[i..].windows(pat.len()).position(|w| w == pat) {
            let end = i + k + pat.len();
            if bytes.get(end) != Some(&b's') {
                n += 1;
            }
            i = end;
        }
    }
    (n > 0).then_some(n)
}

/// What the details screen says of a file.
pub fn details(path: &Path) -> Vec<String> {
    let mut out = vec![path.to_string_lossy().into_owned()];
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let head = read_head(path, 4 << 20);
    match open::look(path) {
        Look::Html => {
            if let Some(t) = html_title(&head) {
                out.push(format!("title: {t}"));
            }
            out.push(format!("HTML page, {}", human(size)));
        }
        Look::Pdf => out.push(match pdf_pages(&head) {
            Some(n) => format!("PDF, {n} page{}, {}", if n == 1 { "" } else { "s" }, human(size)),
            None => format!("PDF, {}", human(size)),
        }),
        _ => {
            let kind = std::process::Command::new("file")
                .arg("--brief")
                .arg("--")
                .arg(path)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty());
            out.push(match kind {
                Some(k) => format!("{k}, {}", human(size)),
                None => human(size),
            });
        }
    }
    out
}

fn read_head(path: &Path, max: usize) -> Vec<u8> {
    use std::io::Read;
    let mut b = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(max as u64).read_to_end(&mut b);
    }
    b
}

/// A program, its arguments and its extra environment.
pub type Pager = (String, Vec<String>, Vec<(String, String)>);

/// The pager for a text file, read-only: `bat` (paged by `less`), else `less`. `LESSSECURE`
/// turns off less's `v` (edit) and `!` (shell).
pub fn pager(path: &Path, have: &dyn Fn(&str) -> bool) -> Option<Pager> {
    let p = path.to_string_lossy().into_owned();
    let env = vec![("LESSSECURE".to_string(), "1".to_string()), ("BAT_PAGER".to_string(), "less -R".to_string())];
    if have("bat") {
        Some(("bat".into(), vec!["--paging=always".into(), "--style=header,grid,numbers".into(), "--color=always".into(), "--".into(), p], env))
    } else if have("less") {
        Some(("less".into(), vec!["-R".into(), "--".into(), p], env))
    } else {
        None
    }
}

fn on_path(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|ps| std::env::split_paths(&ps).any(|d| d.join(prog).is_file()))
}

pub fn main(args: &[String], stderr: &mut dyn Write) -> i32 {
    let ask = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(stderr, "{e}");
            return 2;
        }
    };
    let mut desk = Desktop::new();
    match ask {
        Ask::Link { url, name } => {
            if !open::is_link(&url) {
                let _ = writeln!(stderr, "agent-status preview: not a link: {url}");
                return 2;
            }
            let lines = vec![if name.is_empty() { url.clone() } else { name.clone() }, url.clone()];
            screen(&mut desk, &[Shown::Details { title: name, lines, target: Target::Link(url) }])
        }
        Ask::Files(paths) => {
            let mut shown = Vec::new();
            for p in &paths {
                match open::file(p, false) {
                    Ok(real) => shown.push(Shown::of(real)),
                    Err(r) => shown.push(Shown::Refused(p.clone(), r.words())),
                }
            }
            // one text file: the pager is the whole preview
            if let [Shown::Text(p)] = shown.as_slice()
                && let Some((prog, a, env)) = pager(p, &on_path)
            {
                return match std::process::Command::new(&prog).args(&a).envs(env).status() {
                    Ok(_) => 0,
                    Err(e) => {
                        let _ = writeln!(stderr, "agent-status preview: {prog}: {e}");
                        1
                    }
                };
            }
            screen(&mut desk, &shown)
        }
    }
}

enum Shown {
    Picture(PathBuf),
    Text(PathBuf),
    Details { title: String, lines: Vec<String>, target: Target },
    Refused(String, String),
}

impl Shown {
    fn of(p: PathBuf) -> Shown {
        match open::look(&p) {
            Look::Picture if crate::viewmodel::png_size(&p.to_string_lossy()).is_some() => Shown::Picture(p),
            Look::Text => Shown::Text(p),
            _ => Shown::Details { title: p.file_name().map_or(String::new(), |n| n.to_string_lossy().into()), lines: details(&p), target: Target::File(p) },
        }
    }
    fn target(&self) -> Option<Target> {
        match self {
            Shown::Picture(p) | Shown::Text(p) => Some(Target::File(p.clone())),
            Shown::Details { target, .. } => Some(target.clone()),
            Shown::Refused(..) => None,
        }
    }
    fn copy_text(&self) -> String {
        match self {
            Shown::Picture(p) | Shown::Text(p) => p.to_string_lossy().into(),
            Shown::Details { target: Target::Link(u), .. } => u.clone(),
            Shown::Details { target: Target::File(p), .. } => p.to_string_lossy().into(),
            Shown::Refused(p, _) => p.clone(),
        }
    }
}

/// The popup's own screen: one item at a time, ←/→ between them.
fn screen(desk: &mut Desktop, items: &[Shown]) -> i32 {
    use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
    use ratatui::crossterm::{cursor, execute, terminal};
    if items.is_empty() {
        return 0;
    }
    let mut out = std::io::stdout();
    let _ = terminal::enable_raw_mode();
    let _ = execute!(out, terminal::EnterAlternateScreen, cursor::Hide);
    let env = |k: &str| std::env::var(k).ok();
    // the pane's own choice of picture protocol (AGENT_STATUS_IMAGES, the terminal)
    let probe = crate::viewmodel::Picture { w: 1, h: 1, path: "/".into(), ..Default::default() };
    let kitty = crate::graphics::detect(&env, &desk.host).graphics.draw(&probe, "probe", 1, 1).is_some();
    let cell_hw = desk.host.cell_ratio().filter(|r| (0.8..=4.0).contains(r)).unwrap_or(2.0);
    let mut k = 0usize;
    let mut said = String::new();
    let mut sent: Option<u32> = None;
    loop {
        let (cols, rows) = terminal::size().unwrap_or((80, 24));
        let (cols, rows) = (cols as usize, rows as usize);
        let item = &items[k];
        let mut buf = String::from("\x1b[2J\x1b[H");
        if let Some(id) = sent.take() {
            buf.push_str(&desk.host.passthrough(&crate::kitty::delete(id)));
        }
        let keys = format!("{}o open · y copy · q close", if items.len() > 1 { "←/→ · " } else { "" });
        let title = match item {
            Shown::Picture(p) | Shown::Text(p) => {
                let (w, h) = crate::viewmodel::png_size(&p.to_string_lossy()).map_or((0, 0), |(w, h, _)| (w, h));
                let name = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into());
                if w > 0 { format!("{name}  {w}×{h}  {}", open::short(&p.to_string_lossy())) } else { name }
            }
            Shown::Details { title, .. } => title.clone(),
            Shown::Refused(p, _) => p.clone(),
        };
        buf.push_str(&format!("\x1b[1m{}\x1b[0m", clip(&title, cols.saturating_sub(keys.chars().count() + 2))));
        buf.push_str(&format!("\x1b[1;{}H\x1b[2m{keys}\x1b[0m", cols.saturating_sub(keys.chars().count()) + 1));
        match item {
            Shown::Picture(p) if kitty => {
                let (w, h, mtime) = crate::viewmodel::png_size(&p.to_string_lossy()).unwrap_or((1, 1, 0.0));
                let (pc, pr) = crate::graphics::fit_cells(w, h, cols.saturating_sub(2).min(crate::kitty::MAX_CELLS), rows.saturating_sub(4).min(crate::kitty::MAX_CELLS), cell_hw);
                let path = p.to_string_lossy();
                let id = crate::kitty::image_id(&path, mtime, pc, pr, &format!("preview/{k}"), std::process::id());
                buf.push_str(&desk.host.passthrough(&crate::kitty::transmit(id, &path, pc, pr)));
                let (r, g, b) = (id >> 16 & 0xff, id >> 8 & 0xff, id & 0xff);
                let x = (cols.saturating_sub(pc)) / 2 + 1;
                for row in 0..pr {
                    buf.push_str(&format!("\x1b[{};{x}H\x1b[38;2;{r};{g};{b}m{}\x1b[39m", row + 3, crate::kitty::placeholder_row(row, pc)));
                }
                sent = Some(id);
            }
            Shown::Picture(p) => buf.push_str(&format!("\x1b[3;1H{}\r\n\x1b[2mpictures show in kitty; o opens it\x1b[0m", clip(&p.to_string_lossy(), cols))),
            Shown::Text(p) => buf.push_str(&format!("\x1b[3;1H{}\r\n\x1b[2mno bat or less here; o opens it\x1b[0m", clip(&p.to_string_lossy(), cols))),
            Shown::Details { lines, .. } => {
                for (i, l) in lines.iter().enumerate().take(rows.saturating_sub(4)) {
                    buf.push_str(&format!("\x1b[{};1H{}", i + 3, clip(l, cols)));
                }
            }
            Shown::Refused(_, why) => buf.push_str(&format!("\x1b[3;1Hnot shown: {}", clip(why, cols.saturating_sub(11)))),
        }
        // the set's pictures, the one shown in brackets
        if items.len() > 1 {
            let names: Vec<String> = items
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let n = match s {
                        Shown::Picture(p) | Shown::Text(p) => p.file_name().map_or(String::new(), |n| n.to_string_lossy().into()),
                        Shown::Details { title, .. } => title.clone(),
                        Shown::Refused(p, _) => p.clone(),
                    };
                    if i == k { format!("[{n}]") } else { n }
                })
                .collect();
            buf.push_str(&format!("\x1b[{};1H{}", rows, clip(&format!("← {} →", names.join("  ")), cols)));
        }
        if !said.is_empty() {
            buf.push_str(&format!("\x1b[{};1H\x1b[33m{}\x1b[0m", rows.saturating_sub(usize::from(items.len() > 1)), clip(&said, cols)));
        }
        let _ = out.write_all(buf.as_bytes());
        let _ = out.flush();
        let ev = match event::read() {
            Ok(e) => e,
            Err(_) => break,
        };
        said.clear();
        match ev {
            Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Char('q') | KeyCode::Esc | KeyCode::Enter => break,
                KeyCode::Left | KeyCode::Char('h') => k = k.saturating_sub(1),
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => k = (k + 1).min(items.len() - 1),
                KeyCode::Char('y') => {
                    let t = items[k].copy_text();
                    desk.copy(&t);
                    said = format!("copied {}", open::short(&t));
                }
                KeyCode::Char('o') => {
                    said = match items[k].target() {
                        None => "not opened".into(),
                        Some(t) => match desk.display() {
                            Display::Local => match desk.open(&t) {
                                Ok(()) => "opened".into(),
                                Err(e) => format!("not opened: {e}"),
                            },
                            _ => "not opened: no display here · y copies it".into(),
                        },
                    };
                }
                _ => {}
            },
            _ => {}
        }
    }
    let mut end = String::new();
    if let Some(id) = sent {
        end.push_str(&desk.host.passthrough(&crate::kitty::delete(id)));
    }
    let _ = out.write_all(end.as_bytes());
    let _ = execute!(out, cursor::Show, terminal::LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
    0
}

fn clip(s: &str, n: usize) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    if s.chars().count() <= n { s } else { s.chars().take(n.saturating_sub(1)).collect::<String>() + "…" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse(&a(&["/a.png", "/b.png"])), Ok(Ask::Files(a(&["/a.png", "/b.png"]))));
        assert_eq!(parse(&a(&["--link", "https://x.org", "--name", "X"])), Ok(Ask::Link { url: "https://x.org".into(), name: "X".into() }));
        assert!(parse(&a(&[])).is_err());
        assert!(parse(&a(&["-x"])).is_err());
    }

    #[test]
    fn details_of_pages_and_pdfs() {
        assert_eq!(html_title(b"<html><head><TITLE>\n  Search  ranking </title>"), Some("Search ranking".into()));
        assert_eq!(html_title(b"<html>"), None);
        let pdf = b"%PDF-1.4\n1 0 obj << /Type /Pages /Kids [2 0 R 3 0 R] >>\n2 0 obj << /Type /Page >>\n3 0 obj <</Type/Page>>";
        assert_eq!(pdf_pages(pdf), Some(2));
        assert_eq!(pdf_pages(b"not a pdf"), None);
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("index.html");
        std::fs::write(&p, "<title>Options</title>").unwrap();
        let lines = details(&p);
        assert_eq!(lines[1], "title: Options");
        assert!(lines[2].starts_with("HTML page, 22 B"));
        assert_eq!(human(2048), "2.0 KB");
    }

    #[test]
    fn text_is_paged_read_only() {
        let (prog, args, env) = pager(Path::new("/w/RANKED.md"), &|p| p == "bat" || p == "less").unwrap();
        assert_eq!(prog, "bat");
        assert_eq!(args.last().unwrap(), "/w/RANKED.md");
        assert!(args.contains(&"--paging=always".to_string()));
        assert!(env.contains(&("LESSSECURE".into(), "1".into())));
        let (prog, args, _) = pager(Path::new("/w/a.md"), &|p| p == "less").unwrap();
        assert_eq!((prog.as_str(), args[0].as_str()), ("less", "-R"));
        assert!(pager(Path::new("/w/a.md"), &|_| false).is_none());
    }
}
