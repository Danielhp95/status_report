//! The live status pane: redraws when the session's files change (inotify), and as often as
//! what it shows counts on (`agent_status::rhythm`). A click on an artifact opens it, a
//! right-click previews it, a click on an agent opens its page; `agent_status::keys` lists
//! every key.

use agent_status::model::Session;
use agent_status::gloss::{self, Hit, HitTarget};
use agent_status::input::{self, Controller, Live, Outcome};
use agent_status::render::{self, FLASH_SECS, Theme, ViewState};
use agent_status::rhythm::{Due, Rhythm};
use agent_status::store::{Store, Tail, now, safe_name};
use agent_status::viewmodel::{self, ViewModel};
use notify_debouncer_full::{DebounceEventResult, new_debouncer, notify::RecursiveMode};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange, Event as TermEvent};
use ratatui::crossterm::execute;
use ratatui::text::Line;
use serde_json::{Map, Value, json};
use std::io::Write;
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

/// The pane as last worked out: what is on screen, and what a click or a key acts on.
#[derive(Default)]
struct Drawn {
    vm: ViewModel,
    lines: Vec<Line<'static>>,
    placements: Vec<agent_status::graphics::Placement>,
    hits: Vec<Hit>,
    cursor: Option<HitTarget>,
    /// The window with the keys lies over it: nothing under it answers.
    covered: bool,
}

impl Drawn {
    fn put(&self, buf: &mut Buffer, hostname: &str) {
        let area = buf.area;
        for (y, line) in (area.y..area.bottom()).zip(&self.lines) {
            buf.set_line(area.x, y, line, area.width);
        }
        if !self.covered {
            gloss::mark_cursor(buf, &self.hits, self.cursor);
            // shift+click opens a file or page through the terminal too (kitty, under tmux)
            input::link_cells(buf, &self.hits, &|t| input::link_for(&self.vm, t, hostname));
        }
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

/// Have the tmux window say the word, or nothing.
fn tell_window(id: &str, word: &str) {
    let args = agent_status::host::Host::window_args(id, word);
    let _ = agent_status::host::tmux::run(&args.iter().map(String::as_str).collect::<Vec<_>>());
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
    let _ = execute!(std::io::stdout(), EnableFocusChange, EnableBracketedPaste);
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
    let mut fx = Live { desk: agent_status::open::Desktop::new(), exe: agent_status::cli::sibling("agent-status"), session: None };
    let hostname = agent_status::open::hostname();
    let mut last = Drawn::default();
    let mut window = agent_status::window::Window::default();
    // the tmux window that says a word now, by its id
    let mut told: Option<String> = None;
    // tmux closes a pane with a hangup: what the window says has to go with it
    let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGHUP, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register(signal, closed.clone());
    }
    // where the pane lives, and how pictures reach the terminal from there
    let env = |k: &str| std::env::var(k).ok();
    let host = agent_status::host::Host::detect(&env);
    let mut pictures = agent_status::graphics::detect(&env, &host);
    let mut w = Watched::open(&store, &id);
    let mut scroll = 0usize;
    let mut frame = 0usize;
    let mut last_beat = Instant::now() - Duration::from_secs(10);
    let mut seen_at = w.meta.get("seen_at").and_then(Value::as_f64);
    let mut rhythm = Rhythm { asked: true, ..Default::default() };
    let (mut last_whole, mut last_draw) = (Instant::now(), Instant::now());
    // events came in that nobody has looked through for a message left unread
    let mut news = true;
    let mut last_fs = Instant::now() - Duration::from_secs(10);
    // nobody runs the session any longer, looked up as often
    let mut over = false;
    let mut fs_cache: (Option<agent_status::render::WatchTail>, agent_status::show::Counts) = Default::default();
    let mut prefs: Option<String> = None;
    // rows "since you looked" can scroll through, as last drawn
    let mut scroll_len = 0usize;
    let mut last_poll = Instant::now();
    let mut last_ring = Instant::now();

    let result = loop {
        if closed.load(std::sync::atomic::Ordering::Relaxed) {
            break Ok(());
        }
        if std::mem::take(&mut news) {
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
            (rhythm.asked, news) = (true, true);
        }
        if let Ok(due) = rhythm.due(last_whole.elapsed(), last_draw.elapsed()) {
            frame = frame.wrapping_add(1);
            // the classic look has more than a wheel that moves
            let whole = due == Due::Whole || classic;
            let mut classic_view = None;
            if whole {
                let t = now();
                // the file-system reads (a watched log, a counted glob) once a second, or for a new post
                if last_fs.elapsed() >= Duration::from_secs(1) || rhythm.changed {
                    fs_cache = (agent_status::show::watch_for(&w.session, &w.meta, t), agent_status::show::counts(&w.session, &w.meta, t));
                    prefs = agent_status::show::read_prefs();
                    over = store.ended(&w.id);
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
                    answered: agent_status::prompts::answered(&store, &w.session, &w.meta),
                    deaf: !w.meta.contains_key("hears"),
                    over,
                    agent: ctl.page().map(str::to_string),
                    ..Default::default()
                }
                .with_counts(fs_cache.1.clone());
                let (word, ring) = window.tell(&w.session, &v.answered, seen_at, t);
                if let Some(word) = word {
                    // the pane may have been moved since: away from where it stood first
                    if let Some(id) = told.take() {
                        tell_window(&id, "");
                    }
                    if let Some(id) = host.window() {
                        tell_window(&id, word);
                        told = (!word.is_empty()).then_some(id);
                    }
                }
                if ring && agent_status::show::bell_pref(prefs.as_deref()) {
                    let _ = std::io::stdout().write_all(b"\x07").and_then(|()| std::io::stdout().flush());
                }
                let vm = viewmodel::build(&w.session, &v);
                scroll_len = gloss::since_len(&vm);
                let at_work = w.session.agents.values().filter_map(|a| a.last_activity).any(|a| t - a < 60.0);
                if classic {
                    let flash = w.session.history.iter().rev().take(8).any(|h| t - h.ts < FLASH_SECS);
                    rhythm = Rhythm { counting: true, wheel: at_work || flash, ..Default::default() };
                    ctl.popped(None);
                    classic_view = Some(v);
                } else {
                    let ui = ctl.ui(Instant::now());
                    let size = match terminal.size() {
                        Ok(s) => s,
                        Err(e) => break Err(e),
                    };
                    let mut fr = gloss::frame(&vm, &ui, scroll, frame, size.width as usize, size.height as usize, &theme, pictures.graphics.as_ref());
                    let awaited = vm.refresh.is_some() || vm.message.is_some() || vm.ask.as_ref().is_some_and(|a| a.reply.is_some()) || vm.agents.iter().any(|a| a.message.is_some());
                    let prompted = w.session.agents.values().any(|a| !a.waits.is_empty());
                    let said = ui.focused || ui.footer.is_some() || ui.notice.is_some();
                    rhythm = Rhythm {
                        counting: at_work || prompted || said || awaited || fs_cache.0.is_some() || !fs_cache.1.is_empty(),
                        wheel: gloss::spin(&mut fr.lines, frame),
                        ..Default::default()
                    };
                    ctl.drew(fr.page);
                    ctl.popped(fr.popup);
                    last = Drawn { vm, lines: fr.lines, placements: fr.placements, hits: fr.hits, cursor: ui.cursor, covered: fr.popup.is_some() };
                }
                last_whole = Instant::now();
            } else {
                gloss::spin(&mut last.lines, frame);
            }
            let drawn = terminal.draw(|f| {
                let area = f.area();
                match &classic_view {
                    Some(v) => render::draw(f.buffer_mut(), area, &w.session, v, &theme),
                    None => last.put(f.buffer_mut(), &hostname),
                }
            });
            if let Err(e) = drawn {
                break Err(e);
            }
            if whole {
                pictures.sink.frame(&last.placements);
            }
            last_draw = Instant::now();
        }
        // until something is due, but the polls below are due every second
        let timeout = rhythm.due(last_whole.elapsed(), last_draw.elapsed()).err().unwrap_or_default().min(Duration::from_secs(1));
        match rx.recv_timeout(timeout) {
            Ok(Msg::Files) => {
                while let Ok(Msg::Files) = rx.try_recv() {}
                news |= w.update();
                rhythm.changed |= news;
            }
            Ok(Msg::Term(ev @ (TermEvent::Key(_) | TermEvent::Mouse(_) | TermEvent::Paste(_) | TermEvent::FocusLost))) => {
                if ev == TermEvent::FocusLost && ctl.ui(Instant::now()).focused {
                    // what was new stayed marked while the user looked
                    seen_at = Some(seen(&store, &w.id));
                }
                fx.session = w.meta.get("tmux_pane").and_then(Value::as_str).map(str::to_string);
                match ctl.handle(&ev, &last.vm, &last.hits, Instant::now(), &mut fx) {
                    Outcome::Quit => break Ok(()),
                    Outcome::Scroll(n) => {
                        // since you looked, then the older rows and the earlier conversation's
                        scroll = agent_status::gloss::since_scroll(scroll, n, scroll_len);
                        rhythm.asked = true;
                    }
                    Outcome::Top => {
                        scroll = 0;
                        rhythm.asked = true;
                    }
                    Outcome::Refresh => {
                        let cur = w.id.clone();
                        w = Watched::open(&store, &cur);
                        if let Err(why) = agent_status::refresh::press(&store, &w.session, ctl.page(), now()) {
                            ctl.notice(why, Instant::now());
                        }
                        rhythm.asked = true;
                    }
                    Outcome::Send => {
                        // against the log as it is now: the agent may just have finished
                        news |= w.update();
                        let sent = ctl.letter().map(|l| match &l.answers {
                            Some(q) => agent_status::inbox::answer(&store, &w.session, &l.to, q, &l.text, now()),
                            None => agent_status::inbox::post(&store, &w.session, &l.to, &l.text, now()),
                        });
                        match sent {
                            Some(Err(why)) => ctl.not_sent(why, Instant::now()),
                            _ => ctl.sent(),
                        }
                        news |= w.update();
                        rhythm.asked = true;
                    }
                    Outcome::Redraw => rhythm.asked = true,
                    Outcome::Nothing => {}
                }
            }
            Ok(Msg::Term(TermEvent::FocusGained)) => {
                ctl.handle(&TermEvent::FocusGained, &last.vm, &last.hits, Instant::now(), &mut fx);
                // another terminal window may be showing this pane now: send the pictures again
                pictures.sink.forget();
                // on record in case the pane is closed from here; drawn as seen once it is left
                seen(&store, &w.id);
                rhythm.asked = true;
            }
            Ok(Msg::Term(TermEvent::Resize(..))) => {
                // the cell size may have changed (font size, another client)
                pictures.sink.forget();
                pictures = agent_status::graphics::detect(&env, &host);
                rhythm.asked = true;
            }
            // a safety net for missed inotify events, once a second
            Err(RecvTimeoutError::Timeout) if last_poll.elapsed() >= Duration::from_secs(1) => {
                last_poll = Instant::now();
                news |= w.update();
                rhythm.changed |= news;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Ok(()),
        }
    };
    if let Some(id) = told {
        tell_window(&id, "");
    }
    drop(pictures); // frees what the terminal holds for us
    mouse(false);
    let _ = execute!(std::io::stdout(), DisableBracketedPaste, DisableFocusChange);
    ratatui::restore();
    result
}
