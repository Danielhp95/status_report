//! Timing for the view's hot path on a long synthetic session:
//! `cargo run --release --example bench [EVENTS]`.
//! Prints the cost of folding the log, building the view model, and drawing one frame.

use agent_status::format;
use agent_status::model::{MAIN, Session};
use agent_status::render::{Theme, ViewState};
use agent_status::store::Event;
use serde_json::{Value, json};
use std::time::Instant;

fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
    Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
}

fn session(n: usize) -> Vec<Event> {
    let dir = std::env::temp_dir().join("agent-status-bench");
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("p.png");
    // a 2×2 PNG header is all the view reads
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend_from_slice(&800u32.to_be_bytes());
    b.extend_from_slice(&600u32.to_be_bytes());
    std::fs::write(&png, &b).unwrap();
    let status = |ts, a: &str, t: &str| ev(ts, a, "status", serde_json::to_value(format::parse(t)).unwrap());
    let mut e = vec![status(0.0, MAIN, &format!(
        "goal: speed pass\nplan:\n- [x] measure\n- [>] fix\n- [ ] verify\npanel loss: chart\npanel dl: bars\npanel look: image {} \"the look\"\npanel pick: options a={0} b={0} c={0}\nlayout: now + plan | look; pick; loss | dl",
        png.display()
    ))];
    for k in 0..6 {
        e.push(ev(1.0, &format!("h{k}"), "agent_start", json!({"label": format!("helper {k}")})));
    }
    for i in 0..n {
        let t = 2.0 + i as f64 * 0.5;
        let who = if i % 3 == 0 { MAIN.to_string() } else { format!("h{}", i % 6) };
        e.push(ev(t, &who, "command_start", json!({"tool": "Bash", "summary": format!("cargo test {i}")})));
        e.push(ev(t + 0.2, &who, "command", json!({"tool": "Bash", "summary": format!("cargo test {i}"), "ok": i % 17 != 0})));
        if i % 10 == 0 {
            e.push(status(t + 0.3, MAIN, &format!("doing: step {i}\nloss: train={} val={}\ndl: a {}%", 1.0 / (i + 1) as f64, 1.2 / (i + 1) as f64, i % 100)));
        }
    }
    e
}

fn time<T>(label: &str, reps: usize, mut f: impl FnMut() -> T) {
    let t = Instant::now();
    for _ in 0..reps {
        std::hint::black_box(f());
    }
    println!("{label:<28} {:>9.1} µs", t.elapsed().as_secs_f64() * 1e6 / reps as f64);
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(5000);
    let events = session(n);
    println!("{} events", events.len());
    time("fold (from_events)", 20, || Session::from_events("s", &events));
    let s = Session::from_events("s", &events);
    let now = events.last().unwrap().ts + 1.0;
    let v = ViewState { now, ..Default::default() };
    time("viewmodel::build", 200, || agent_status::viewmodel::build(&s, &v));
    let vm = agent_status::viewmodel::build(&s, &v);
    println!("since: {} new, {} older; {} artifact sets", vm.since.len(), vm.older.len(), vm.artifacts.len());
    let late = ViewState { now: now + 1e9, ..Default::default() };
    time("viewmodel::build, much later", 200, || agent_status::viewmodel::build(&s, &late));
    let theme = Theme::default();
    let kitty = agent_status::kitty::Kitty::new(Some(2.0), 1);
    time("gloss::render 100x60", 200, || agent_status::gloss::render(&vm, 0, 1, 100, 60, &theme, &kitty));
    time("build + render (a frame)", 200, || {
        let vm = agent_status::viewmodel::build(&s, &v);
        agent_status::gloss::render(&vm, 0, 1, 100, 60, &theme, &kitty)
    });
    let area = ratatui::layout::Rect::new(0, 0, 100, 60);
    time("classic draw 100x60", 200, || {
        let mut buf = ratatui::buffer::Buffer::empty(area);
        agent_status::render::draw(&mut buf, area, &s, &v, &theme);
        buf
    });
    time("snapshot JSON", 200, || serde_json::to_string(&vm).unwrap());
    time("clone a Session", 200, || s.clone());
    let store = agent_status::store::Store::new(std::env::temp_dir().join("agent-status-bench/state"));
    let _ = std::fs::remove_dir_all(store.dir("s").unwrap());
    std::fs::create_dir_all(store.dir("s").unwrap()).unwrap();
    let lines: String = events.iter().map(|e| serde_json::to_string(e).unwrap() + "\n").collect();
    std::fs::write(store.events_path("s").unwrap(), lines).unwrap();
    time("read + parse the log", 20, || store.read_events("s"));
    let raw = std::fs::read(store.events_path("s").unwrap()).unwrap();
    let ls: Vec<&[u8]> = raw.split(|b| *b == b'\n').filter(|l| !l.is_empty()).collect();
    parse_floor(&ls);
    time("fold the log as read", 20, || Session::from_log("s", store.events_path("s").unwrap()).0);
    time("show::load (open the view)", 20, || agent_status::show::load(&store, "s", now));
    // what a hook does when it checks for drift: fold the log, then detect
    time("drift::detect (folded)", 200, || agent_status::drift::detect(&s, MAIN, now, agent_status::drift::Moment::TurnEnd));
    time("fold the log + drift::detect", 20, || {
        let (s, _) = Session::from_log("s", store.events_path("s").unwrap());
        agent_status::drift::detect(&s, MAIN, now, agent_status::drift::Moment::TurnEnd)
    });
    time("drift::turn_end_text", 200, || agent_status::drift::turn_end_text(&s, now));
}

#[allow(dead_code)]
pub fn parse_floor(lines: &[&[u8]]) {
    time("parse: IgnoredAny", 20, || lines.iter().filter_map(|l| serde_json::from_slice::<serde::de::IgnoredAny>(l).ok()).count());
    time("parse: Value", 20, || lines.iter().filter_map(|l| serde_json::from_slice::<Value>(l).ok()).count());
    time("parse: Event", 20, || lines.iter().filter_map(|l| serde_json::from_slice::<Event>(l).ok()).count());
    time("parse: Event, kept", 20, || lines.iter().filter_map(|l| serde_json::from_slice::<Event>(l).ok()).collect::<Vec<_>>());
    let kept: Vec<Event> = lines.iter().filter_map(|l| serde_json::from_slice::<Event>(l).ok()).collect();
    time("clone the kept events", 20, || kept.clone());
}
