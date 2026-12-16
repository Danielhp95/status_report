//! The live status pane: redraws when the session's files change (inotify), and
//! while something animates. Keys: j/k scroll the history, g to the top, r reloads, q quits.

use agent_status::model::Session;
use agent_status::render::{self, FLASH_SECS, Theme, ViewState};
use agent_status::store::{Store, Tail, now, safe_name};
use notify_debouncer_full::{DebounceEventResult, new_debouncer, notify::RecursiveMode};
use ratatui::crossterm::event::{self, DisableFocusChange, EnableFocusChange, Event as TermEvent, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::execute;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

enum Msg {
    Files,
    Term(TermEvent),
}

struct Watched {
    store: Store,
    id: String,
    tail: Tail,
    session: Session,
    meta: Map<String, Value>,
    previous: Option<Box<Session>>,
    title: String,
}

impl Watched {
    fn open(store: &Store, id: &str) -> Watched {
        let (_, v) = agent_status::show::load(store, id, now());
        let mut w = Watched {
            store: store.clone(),
            id: id.to_string(),
            tail: Tail::new(store.events_path(id).unwrap()),
            session: Session::new(id),
            meta: store.read_meta(id),
            previous: v.previous,
            title: v.title,
        };
        w.reload();
        w
    }

    fn reload(&mut self) {
        let mut tail = Tail::new(self.store.events_path(&self.id).unwrap());
        let r = tail.read_new();
        self.session = Session::from_events(&self.id, &r.events);
        self.tail = tail;
    }

    /// Fold what was appended; re-read the meta. Returns true if anything changed.
    fn update(&mut self) -> bool {
        let r = self.tail.read_new();
        let mut changed = !r.events.is_empty();
        if r.reset {
            self.session = Session::from_events(&self.id, &r.events);
            changed = true;
        } else if !r.events.is_empty() {
            let in_order = r.events.windows(2).all(|w| w[0].ts <= w[1].ts)
                && self.session.last_ts.is_none_or(|t| r.events[0].ts >= t);
            if in_order {
                for e in &r.events {
                    self.session.apply(e);
                }
            } else {
                // out-of-order writers: fold again from scratch, in time order
                self.reload();
            }
        }
        let meta = self.store.read_meta(&self.id);
        if meta != self.meta {
            if meta.get("previous") != self.meta.get("previous") {
                self.previous = meta
                    .get("previous")
                    .and_then(Value::as_str)
                    .filter(|p| safe_name(p) && *p != self.id)
                    .map(|p| Box::new(Session::from_events(p, &self.store.read_events(p))));
            }
            self.meta = meta;
            changed = true;
        }
        changed
    }

    fn next(&self) -> Option<String> {
        self.meta.get("next").and_then(Value::as_str).filter(|n| safe_name(n) && *n != self.id).map(str::to_string)
    }
}

fn theme_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("claude-sessions/theme.json")
}

fn main() {
    let store = Store::open();
    let arg = std::env::args().nth(1);
    if matches!(arg.as_deref(), Some("-h") | Some("--help")) {
        println!("usage: agent-status-view [SESSION]   (the latest session when omitted)\nkeys: j/k scroll history, g top, r reload, q quit");
        return;
    }
    let Some(id) = arg.or_else(|| store.latest_session()) else {
        eprintln!("agent-status-view: no sessions yet");
        std::process::exit(1);
    };
    if !safe_name(&id) {
        eprintln!("agent-status-view: bad session id {id:?}");
        std::process::exit(2);
    }
    let _ = std::fs::create_dir_all(store.dir(&id).unwrap());
    if let Err(e) = run(store, id) {
        ratatui::restore();
        eprintln!("agent-status-view: {e}");
        std::process::exit(1);
    }
}

fn run(store: Store, id: String) -> std::io::Result<()> {
    let theme = Theme::load(&theme_path());
    // AGENT_STATUS_STYLE=classic: the first v2 look; otherwise the gloss look
    let classic = std::env::var("AGENT_STATUS_STYLE").is_ok_and(|s| s == "classic");
    let (tx, rx) = mpsc::channel::<Msg>();

    let ftx = tx.clone();
    let mut debouncer = new_debouncer(Duration::from_millis(40), None, move |res: DebounceEventResult| {
        let relevant = match res {
            Ok(events) => events.iter().any(|e| {
                e.paths.iter().any(|p| matches!(p.file_name().and_then(|n| n.to_str()), Some("events.jsonl") | Some("meta.json")))
            }),
            Err(_) => true,
        };
        if relevant {
            let _ = ftx.send(Msg::Files);
        }
    })
    .map_err(std::io::Error::other)?;
    debouncer.watch(store.dir(&id).unwrap(), RecursiveMode::NonRecursive).map_err(std::io::Error::other)?;

    let ttx = tx.clone();
    std::thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if ttx.send(Msg::Term(ev)).is_err() {
                break;
            }
        }
    });

    let mut terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableFocusChange);
    // pictures: kitty reads each PNG itself; `sent` are the images it holds for us
    let env = |k: &str| std::env::var(k).ok();
    let mut gfx = agent_status::kitty::detect(&env);
    let mut sent: HashSet<u32> = HashSet::new();
    let tmux_pane = std::env::var("TMUX_PANE").ok();
    let mut visible = agent_status::kitty::pane_visible(gfx.tmux, tmux_pane.as_deref());
    let mut placements: Vec<agent_status::gloss::Placement> = Vec::new();
    let mut w = Watched::open(&store, &id);
    let mut scroll = 0usize;
    let mut frame = 0usize;
    let mut last_beat = Instant::now() - Duration::from_secs(10);
    let mut seen_at = w.meta.get("seen_at").and_then(Value::as_f64);
    let mut dirty = true;
    let mut last_draw = Instant::now();
    let mut last_fs = Instant::now() - Duration::from_secs(10);
    let mut fs_cache: (Option<agent_status::render::WatchTail>, Option<f64>) = (None, None);
    let mut prefs: Option<String> = None;

    let result = loop {
        if last_beat.elapsed() >= Duration::from_secs(2) {
            store.touch_heartbeat(&w.id);
            last_beat = Instant::now();
        }
        // Follow /clear and resume to the conversation now in the main pane.
        if let Some(next) = w.next()
            && store.dir(&next).is_some_and(|d| d.is_dir())
        {
            let _ = debouncer.unwatch(store.dir(&w.id).unwrap());
            let _ = debouncer.watch(store.dir(&next).unwrap(), RecursiveMode::NonRecursive);
            w = Watched::open(&store, &next);
            seen_at = w.meta.get("seen_at").and_then(Value::as_f64);
            scroll = 0;
            dirty = true;
        }
        let t = now();
        let animating = w.session.history.iter().rev().take(8).any(|h| t - h.ts < FLASH_SECS)
            || w.session.agents.values().filter_map(|a| a.last_activity).any(|a| t - a < 60.0);
        if dirty || last_draw.elapsed() >= Duration::from_millis(if animating { 100 } else { 1000 }) {
            frame = frame.wrapping_add(1);
            // the file-system reads (a watched log, a counted glob) at most once a second
            if last_fs.elapsed() >= Duration::from_secs(1) || dirty {
                fs_cache = (agent_status::show::watch_for(&w.session, &w.meta, t), agent_status::show::progress_count(&w.session, &w.meta));
                prefs = agent_status::show::read_prefs();
                last_fs = Instant::now();
                // pictures sent while the pane was off screen never reached kitty
                if gfx.kitty && gfx.tmux && !placements.is_empty() {
                    let now_visible = agent_status::kitty::pane_visible(true, tmux_pane.as_deref());
                    if now_visible && !visible {
                        forget_images(&mut sent, gfx.tmux);
                    }
                    visible = now_visible;
                }
            }
            let v = ViewState {
                now: t,
                scroll,
                frame,
                seen_at,
                title: w.title.clone(),
                previous: w.previous.clone(),
                watch: fs_cache.0.clone(),
                count: fs_cache.1,
                prefs: prefs.clone(),
            };
            if let Err(e) = terminal.draw(|f| {
                let area = f.area();
                if classic {
                    render::draw(f.buffer_mut(), area, &w.session, &v, &theme)
                } else {
                    let vm = agent_status::viewmodel::build(&w.session, &v);
                    let (lines, places) = agent_status::gloss::render(&vm, scroll, frame, area.width as usize, area.height as usize, &theme, gfx);
                    for (i, line) in lines.iter().enumerate() {
                        f.buffer_mut().set_line(area.x, area.y + i as u16, line, area.width);
                    }
                    placements = places;
                }
            }) {
                break Err(e);
            }
            if visible {
                sync_images(&placements, &mut sent, gfx.tmux);
            }
            dirty = false;
            last_draw = Instant::now();
        }
        let timeout = if animating { Duration::from_millis(100) } else { Duration::from_millis(1000) };
        match rx.recv_timeout(timeout) {
            Ok(Msg::Files) => {
                while let Ok(Msg::Files) = rx.try_recv() {}
                dirty |= w.update();
            }
            Ok(Msg::Term(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => match k.code {
                KeyCode::Char('q') | KeyCode::Esc => break Ok(()),
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => break Ok(()),
                KeyCode::Char('j') | KeyCode::Down => {
                    // the rendered list is this conversation's history plus the earlier one's
                    let len = w.session.history.len() + w.previous.as_ref().map_or(0, |p| p.history.len() + 1);
                    scroll = (scroll + 1).min(len.saturating_sub(1));
                    dirty = true;
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    scroll = scroll.saturating_sub(1);
                    dirty = true;
                }
                KeyCode::Char('g') | KeyCode::Home => {
                    scroll = 0;
                    dirty = true;
                }
                KeyCode::Char('r') => {
                    let cur = w.id.clone();
                    w = Watched::open(&store, &cur);
                    dirty = true;
                }
                _ => {}
            },
            Ok(Msg::Term(TermEvent::FocusGained)) => {
                // another kitty window may be showing this pane now: send the pictures again
                forget_images(&mut sent, gfx.tmux);
                visible = true;
                let t = now();
                seen_at = Some(t);
                let mut m = Map::new();
                m.insert("seen_at".into(), json!(t));
                let _ = store.update_meta(&w.id, m);
                dirty = true;
            }
            Ok(Msg::Term(TermEvent::Resize(..))) => {
                gfx = agent_status::kitty::detect(&env);
                forget_images(&mut sent, gfx.tmux);
                dirty = true;
            }
            Ok(Msg::Term(_)) => {}
            Err(RecvTimeoutError::Timeout) => dirty |= w.update(), // safety net for missed inotify events
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        }
    };
    sync_images(&[], &mut sent, gfx.tmux);
    let _ = execute!(std::io::stdout(), DisableFocusChange);
    ratatui::restore();
    result
}

/// Free every picture kitty holds for this view, so the next draw sends them again.
fn forget_images(sent: &mut HashSet<u32>, tmux: bool) {
    sync_images(&[], sent, tmux);
}

/// Tell kitty about pictures new on screen, and free the ones that left it.
fn sync_images(placements: &[agent_status::gloss::Placement], sent: &mut HashSet<u32>, tmux: bool) {
    use agent_status::kitty::{delete, transmit, wrap};
    let mut out = String::new();
    let now_ids: HashSet<u32> = placements.iter().map(|p| p.id).collect();
    for p in placements {
        if sent.insert(p.id) {
            out.push_str(&wrap(&transmit(p.id, &p.path, p.cols, p.rows), tmux));
        }
    }
    for id in sent.iter().filter(|id| !now_ids.contains(id)).copied().collect::<Vec<_>>() {
        out.push_str(&wrap(&delete(id), tmux));
        sent.remove(&id);
    }
    if !out.is_empty() {
        let mut so = std::io::stdout();
        let _ = so.write_all(out.as_bytes());
        let _ = so.flush();
    }
}
