//! The live status pane: redraws when the session's files change (inotify), and
//! while something animates. A click on an artifact opens it, a right-click previews
//! it, a click on an agent opens its page; `agent_status::keys` lists every key.

use agent_status::model::Session;
use agent_status::render::{self, FLASH_SECS, Theme, ViewState};
use agent_status::store::{Store, Tail, now, safe_name};
use notify_debouncer_full::{DebounceEventResult, new_debouncer, notify::RecursiveMode};
use agent_status::input::{Controller, Live, Outcome};
use ratatui::crossterm::event::{self, DisableFocusChange, EnableFocusChange, Event as TermEvent};
use ratatui::crossterm::execute;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;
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
    previous: Option<Arc<Session>>,
    title: String,
}

impl Watched {
    /// Read and fold the log once.
    fn open(store: &Store, id: &str) -> Watched {
        let (session, tail) = Session::from_log(id, store.events_path(id).unwrap());
        let v = agent_status::show::view_state(store, id, &session, now());
        Watched { store: store.clone(), id: id.to_string(), tail, session, meta: store.read_meta(id), previous: v.previous, title: v.title }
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
                // writers raced: fold the whole log again, in time order
                (self.session, self.tail) = Session::from_log(&self.id, self.store.events_path(&self.id).unwrap());
            }
        }
        let meta = self.store.read_meta(&self.id);
        if meta != self.meta {
            if meta.get("previous") != self.meta.get("previous") {
                self.previous = meta
                    .get("previous")
                    .and_then(Value::as_str)
                    .filter(|p| safe_name(p) && *p != self.id)
                    .and_then(|p| Some(Arc::new(Session::from_log(p, self.store.events_path(p)?).0)));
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
        println!(
            "usage: agent-status-view [SESSION]   (the latest session when omitted)\n\n{}",
            agent_status::keys::text().trim_end()
        );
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
        mouse(false);
        ratatui::restore();
        eprintln!("agent-status-view: {e}");
        std::process::exit(1);
    }
}

/// The user has seen the session as of now: for the next view of it too.
fn seen(store: &Store, id: &str) -> f64 {
    let t = now();
    let _ = store.update_meta(id, Map::from_iter([("seen_at".to_string(), json!(t))]));
    t
}

/// Click reporting on or off (never motion: kitty's shift+drag still selects text).
fn mouse(on: bool) {
    use std::io::Write;
    let mut o = std::io::stdout();
    let _ = o.write_all(if on { agent_status::open::MOUSE_ON } else { agent_status::open::MOUSE_OFF }.as_bytes());
    let _ = o.flush();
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
    // the classic look lists its artifacts for the keys alone, and keeps drag-select
    if !classic {
        mouse(true);
        let restore = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            mouse(false);
            restore(info);
        }));
    }
    let mut ctl = Controller::new();
    let mut fx = Live { desk: agent_status::open::Desktop::new(), exe: agent_status::cli::sibling("agent-status") };
    let hostname = agent_status::open::hostname();
    // what the last frame drew: the targets a click or a key acts on
    let mut last_vm = agent_status::viewmodel::ViewModel::default();
    let mut hits: Vec<agent_status::gloss::Hit> = Vec::new();
    // where the pane lives, and how pictures reach the terminal from there
    let env = |k: &str| std::env::var(k).ok();
    let host = agent_status::host::Host::detect(&env);
    let mut pictures = agent_status::graphics::detect(&env, &host);
    let mut placements: Vec<agent_status::graphics::Placement> = Vec::new();
    let mut w = Watched::open(&store, &id);
    let mut scroll = 0usize;
    let mut frame = 0usize;
    let mut last_beat = Instant::now() - Duration::from_secs(10);
    let mut seen_at = w.meta.get("seen_at").and_then(Value::as_f64);
    let mut dirty = true;
    let mut last_draw = Instant::now();
    let mut last_fs = Instant::now() - Duration::from_secs(10);
    let mut fs_cache: (Option<agent_status::render::WatchTail>, agent_status::show::Counts) = Default::default();
    let mut prefs: Option<String> = None;
    // rows "since you looked" can scroll through, as last drawn
    let mut scroll_len = 0usize;
    let mut last_poll = Instant::now();
    let mut last_ring = Instant::now();

    let result = loop {
        if dirty {
            agent_status::inbox::pass_on_ended(&store, &w.session, now());
        }
        if last_ring.elapsed().as_secs_f64() >= agent_status::hooks::RING_AGAIN {
            agent_status::hooks::ring_again(&store, &w.session, now());
            last_ring = Instant::now();
        }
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
                fs_cache = (agent_status::show::watch_for(&w.session, &w.meta, t), agent_status::show::counts(&w.session, &w.meta, t));
                prefs = agent_status::show::read_prefs();
                last_fs = Instant::now();
            }
            let v = ViewState {
                now: t,
                scroll,
                frame,
                seen_at,
                title: w.title.clone(),
                previous: w.previous.clone(),
                watch: fs_cache.0.clone(),
                prefs: prefs.clone(),
                agent: ctl.page().map(str::to_string),
                ..Default::default()
            }
            .with_counts(fs_cache.1.clone());
            if let Err(e) = terminal.draw(|f| {
                let area = f.area();
                if classic {
                    scroll_len = agent_status::gloss::since_len(&agent_status::viewmodel::build(&w.session, &v));
                    render::draw(f.buffer_mut(), area, &w.session, &v, &theme);
                    ctl.popped(None);
                } else {
                    let vm = agent_status::viewmodel::build(&w.session, &v);
                    scroll_len = agent_status::gloss::since_len(&vm);
                    let ui = ctl.ui(Instant::now());
                    let fr = agent_status::gloss::frame(&vm, &ui, scroll, frame, area.width as usize, area.height as usize, &theme, pictures.graphics.as_ref());
                    let buf = f.buffer_mut();
                    for (i, line) in fr.lines.iter().enumerate() {
                        buf.set_line(area.x, area.y + i as u16, line, area.width);
                    }
                    // under the window with the keys nothing answers
                    if fr.popup.is_none() {
                        agent_status::gloss::mark_cursor(buf, &fr.hits, ui.cursor);
                        // shift+click opens a file or page through the terminal too (kitty, under tmux)
                        agent_status::input::link_cells(buf, &fr.hits, &|t| agent_status::input::link_for(&vm, t, &hostname));
                    }
                    placements = fr.placements;
                    hits = fr.hits;
                    ctl.drew(fr.page);
                    ctl.popped(fr.popup);
                    last_vm = vm;
                }
            }) {
                break Err(e);
            }
            pictures.sink.frame(&placements);
            dirty = false;
            last_draw = Instant::now();
        }
        let timeout = if animating { Duration::from_millis(100) } else { Duration::from_millis(1000) };
        match rx.recv_timeout(timeout) {
            Ok(Msg::Files) => {
                while let Ok(Msg::Files) = rx.try_recv() {}
                dirty |= w.update();
            }
            Ok(Msg::Term(ev @ (TermEvent::Key(_) | TermEvent::Mouse(_) | TermEvent::FocusLost))) => {
                if ev == TermEvent::FocusLost && ctl.ui(Instant::now()).focused {
                    // what was new stayed marked while the user looked
                    seen_at = Some(seen(&store, &w.id));
                }
                match ctl.handle(&ev, &last_vm, &hits, Instant::now(), &mut fx) {
                    Outcome::Quit => break Ok(()),
                    Outcome::Scroll(n) => {
                        // since you looked, then the older rows and the earlier conversation's
                        scroll = agent_status::gloss::since_scroll(scroll, n, scroll_len);
                        dirty = true;
                    }
                    Outcome::Top => {
                        scroll = 0;
                        dirty = true;
                    }
                    Outcome::Refresh => {
                        let cur = w.id.clone();
                        w = Watched::open(&store, &cur);
                        if let Err(why) = agent_status::refresh::press(&store, &w.session, ctl.page(), now()) {
                            ctl.notice(why, Instant::now());
                        }
                        dirty = true;
                    }
                    Outcome::Redraw => dirty = true,
                    Outcome::Nothing => {}
                }
            }
            Ok(Msg::Term(TermEvent::FocusGained)) => {
                ctl.handle(&TermEvent::FocusGained, &last_vm, &hits, Instant::now(), &mut fx);
                // another terminal window may be showing this pane now: send the pictures again
                pictures.sink.forget();
                // on record in case the pane is closed from here; drawn as seen once it is left
                seen(&store, &w.id);
                dirty = true;
            }
            Ok(Msg::Term(TermEvent::Resize(..))) => {
                // the cell size may have changed (font size, another client)
                pictures.sink.forget();
                pictures = agent_status::graphics::detect(&env, &host);
                dirty = true;
            }
            Ok(Msg::Term(_)) => {}
            // a safety net for missed inotify events, once a second
            Err(RecvTimeoutError::Timeout) if last_poll.elapsed() >= Duration::from_secs(1) => {
                last_poll = Instant::now();
                dirty |= w.update();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        }
    };
    drop(pictures); // frees what the terminal holds for us
    mouse(false);
    let _ = execute!(std::io::stdout(), DisableFocusChange);
    ratatui::restore();
    result
}
