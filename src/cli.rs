//! `agent-status`: post a status (the default), and the hook, open, show and prune commands.

use crate::format;
use crate::hooks;
use crate::model::{Session, State};
use crate::store::{Store, now, safe_name};
use crate::viewmodel::{progress_of, rate_words};
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Command;

pub const USAGE: &str = "usage: agent-status [command]

  agent-status <<'STATUS'      post this agent's status: `key: value` lines (see the agent-status skill)
  ...
  STATUS
  open [--ask|--no-ask]         open the status pane beside this session (tmux); from outside
                                Claude Code (or with --ask) also ask the session for a status
  show [SESSION] [-w N] [-H N]  print the status once as text; --color: in the theme's colours;
                                --agent ID: that helper's page; --json: the coloured lines and
                                where each picture goes, for a front end that draws them itself
                                (--cell-ratio N: how tall its cells are to their width;
                                always the default look)
  snapshot [SESSION]            print what the pane shows as JSON (for other views)
  view [SESSION]                the live view (runs agent-status-view)
  preview PATH… | --link URL    what the pane's right-click shows in a popup: a picture large,
                                a text file paged (read-only), any other file's details
  menu PANE [CLIENT]            a tmux menu of what the session in PANE's window made; a number
                                opens it (for a key binding)
  open-artifact SESSION KEY PANE  what a row of that menu runs
  seen SESSION                  mark everything up to now as seen (for views)
  hook <Event>                  Claude Code hook handler (JSON on stdin)
  prune [--days N]              remove sessions untouched for N days (14)
  prefs <<'L' … L               the user's lasting layout: `show:`, `hide:`, `layout:` (`-` clears);
                                with no input, print it
  template NAME <<'T' … T       save a set of panel/layout lines; posts load it with `use: NAME`;
                                no input prints it, `-` removes it, no NAME lists them
";

pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// (session, agent): from the variables the PreToolUse hook adds, else Claude Code's.
pub fn resolve_target(env: Env) -> Option<(String, String)> {
    let agent = env("AGENT_STATUS_AGENT").filter(|a| !a.is_empty()).unwrap_or_else(|| "main".into());
    let session = ["AGENT_STATUS_SESSION", "CLAUDE_CODE_SESSION_ID"].iter().find_map(|k| env(k).filter(|s| !s.is_empty()))?;
    (safe_name(&session) && safe_name(&agent)).then_some((session, agent))
}

/// Post a status from `input`. Returns (exit code, message for the agent).
pub fn put(store: &Store, env: Env, input: &str) -> (i32, String) {
    let Some((session, agent)) = resolve_target(env) else {
        return (2, "agent-status: no session (run this inside Claude Code)".into());
    };
    let mut patch = format::parse(input);
    let mut msg = String::new();
    for w in &patch.warnings {
        msg.push_str(&format!("agent-status: skipped: {w}\n"));
    }
    // `use: name` loads a saved template underneath this post
    for name in std::mem::take(&mut patch.uses) {
        let file = templates_dir(env).join(&name);
        // the name first: a path (`use: /dev/zero`) is never read
        let text = if safe_name(&name) && file.is_file() { std::fs::read_to_string(&file).ok() } else { None };
        match text {
            Some(text) => {
                let base = format::parse(&text);
                let mine = std::mem::take(&mut patch.panels);
                let mut order: Vec<String> = base.panels.iter().filter(|p| !mine.contains(p)).cloned().collect();
                order.extend(mine);
                patch.panels = order;
                for (k, v) in base.set {
                    if !patch.set.contains_key(&k) && !patch.clear.contains(&k) {
                        patch.set.insert(k, v);
                    }
                }
            }
            None => {
                let have = template_names(env);
                let have = if have.is_empty() { "none saved".to_string() } else { format!("have: {}", have.join(", ")) };
                msg.push_str(&format!("agent-status: no template `{name}` ({have})\n"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        absolutize(&mut patch, &cwd);
    }
    for w in panel_warnings(&patch) {
        msg.push_str(&format!("agent-status: {w}\n"));
    }
    if patch.is_empty() {
        msg.push_str("agent-status: nothing to post (expected `key: value` lines)\n");
        return (0, msg);
    }
    let ts = now();
    let data = serde_json::to_value(&patch).unwrap_or(Value::Null);
    if let Err(e) = store.append(&session, &agent, "status", data, Some(ts)) {
        return (1, format!("agent-status: could not write: {e}"));
    }
    let mut m = Map::new();
    m.insert(format!("last_post_{agent}"), json!(ts));
    if agent == "main" {
        m.insert("ask_pending".into(), Value::Null); // it has posted: nothing left to ask
    }
    let _ = store.update_meta(&session, m);
    if let Some(w) = pace_missing(store, &session, &agent, &patch, ts) {
        msg.push_str(&format!("agent-status: {w}\n"));
    }
    msg.push_str(&format!("status posted ({})\n", patch.summary()));
    (0, msg)
}

/// A bar just posted that says neither how fast it goes nor how long it still takes, where the
/// pane can't work it out either: what the agent is to post, with its own count.
fn pace_missing(store: &Store, session: &str, agent: &str, patch: &format::Patch, now: f64) -> Option<String> {
    let text = patch.set.get("progress")?.text()?;
    let p = format::progress(text);
    if p.total.is_none() || p.eta.is_some() || p.rate.is_some() || p.unknown {
        return None;
    }
    let (s, _) = Session::from_log(session, store.events_path(session)?);
    let a = s.agents.get(agent).filter(|a| !matches!(a.state(), State::Done | State::Failed))?;
    let live = crate::show::counted(a, &store.read_meta(session), now);
    let bar = progress_of(a, live.as_ref().map(|c| c.n), live.and_then(|c| c.pace), now)?;
    (bar.frac? < 1.0 && bar.eta.is_none() && bar.rate.is_none()).then(|| {
        format!(
            "progress: how fast it goes and how long it still takes are missing. Measure it (how many got done in how many minutes) and post it with one of the two: `progress: {text} | rate: {}`, or `| eta: N min` in place of the rate, or `| eta: unknown` while nothing can be measured yet",
            rate_words("N", &p.unit, "min")
        )
    })
}

/// The pane runs elsewhere: a relative path to a file that exists here, in a panel's
/// declaration or value, becomes absolute. Quoted text (titles) is left alone.
pub fn absolutize(patch: &mut format::Patch, cwd: &std::path::Path) {
    let fix_word = |w: &str| -> String {
        let (label, path) = match w.split_once('=') {
            Some((l, p)) if !l.contains('/') => (Some(l), p),
            _ => (None, w),
        };
        if path.is_empty() || path.starts_with('/') || path.starts_with('~') || !cwd.join(path).is_file() {
            return w.to_string();
        }
        let abs = cwd.join(path).display().to_string();
        match label {
            Some(l) => format!("{l}={abs}"),
            None => abs,
        }
    };
    let fix = |text: &str| -> String {
        let mut out = String::new();
        let mut word = String::new();
        let mut quote: Option<char> = None;
        for c in text.chars() {
            match quote {
                Some(q) => {
                    out.push(c);
                    if c == q {
                        quote = None;
                    }
                }
                // a quote opens only at the start of a word (not in "don't")
                None if (c == '"' || c == '\'' || c == '“') && word.is_empty() => {
                    out.push_str(&fix_word(&std::mem::take(&mut word)));
                    out.push(c);
                    quote = Some(if c == '“' { '”' } else { c });
                }
                None if c.is_whitespace() => {
                    out.push_str(&fix_word(&std::mem::take(&mut word)));
                    out.push(c);
                }
                None => word.push(c),
            }
        }
        out.push_str(&fix_word(&word));
        out
    };
    // only where a path is expected: image and tail panels, and picture files anywhere
    // in an agent key's value (a later update of an image panel)
    use crate::panel::{Kind, parse_spec};
    let kind_of = |id: &str, set: &std::collections::BTreeMap<String, format::Field>| {
        set.get(&format!("panel.{id}")).and_then(format::Field::text).map(|t| parse_spec(t).kind)
    };
    let pathy: Vec<String> = patch
        .set
        .keys()
        .filter_map(|k| {
            let id = k.strip_prefix("panel.").or_else(|| k.strip_prefix("x."))?;
            matches!(kind_of(id, &patch.set), Some(Kind::Image | Kind::Tail)).then(|| k.clone())
        })
        .collect();
    let picture = |w: &str| {
        let p = w.rsplit_once('=').map_or(w, |(_, p)| p).to_ascii_lowercase();
        [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| p.ends_with(e))
    };
    for (k, v) in patch.set.iter_mut() {
        if pathy.contains(k) {
            match v {
                format::Field::Text(t) => *t = fix(t),
                format::Field::List(items) => items.iter_mut().for_each(|i| *i = fix(i)),
            }
        } else if k.starts_with("x.") {
            let only_pics = |t: &str| t.split(' ').map(|w| if picture(w) { fix(w) } else { w.to_string() }).collect::<Vec<_>>().join(" ");
            match v {
                format::Field::Text(t) => *t = only_pics(t),
                format::Field::List(items) => items.iter_mut().for_each(|i| *i = only_pics(i)),
            }
        }
    }
}

/// Saved panel sets: `$XDG_CONFIG_HOME/agent-status/templates/<name>`, beside the prefs.
pub fn templates_dir(env: Env) -> PathBuf {
    let prefs = crate::show::prefs_path(env);
    prefs.parent().map(|d| d.join("templates")).unwrap_or_else(|| PathBuf::from("templates"))
}

fn template_names(env: Env) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(templates_dir(env))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// What the pane can't draw as asked, told to the agent so it can fix it.
fn panel_warnings(patch: &format::Patch) -> Vec<String> {
    use crate::panel::{Kind, KINDS, parse_spec, pictures};
    let mut out = Vec::new();
    for (k, f) in &patch.set {
        let Some(id) = k.strip_prefix("panel.") else { continue };
        let spec = parse_spec(f.text().unwrap_or(""));
        if let Some(u) = &spec.unknown_kind {
            out.push(format!("panel {id}: unknown kind `{u}`, shown as text (kinds: {KINDS})"));
        }
        if spec.kind == Kind::Image {
            let value = patch.set.get(&format!("x.{id}")).map(|f| match f {
                format::Field::Text(t) => vec![t.clone()],
                format::Field::List(items) => items.clone(),
            });
            for (_, path) in pictures(&spec, value.as_deref()) {
                let p = std::path::Path::new(&path);
                let name = p.file_name().map_or(path.clone(), |n| n.to_string_lossy().to_string());
                match std::fs::File::open(p) {
                    Err(_) => out.push(format!("panel {id}: no file at {path}")),
                    Ok(mut fh) => {
                        let mut head = [0u8; 8];
                        let n = fh.read(&mut head).unwrap_or(0);
                        if n < 8 || head != *b"\x89PNG\r\n\x1a\n" {
                            out.push(format!("panel {id}: {name} is not a PNG; the pane shows PNGs only (convert: magick {name} {}.png)", name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s)));
                        }
                    }
                }
            }
        }
    }
    out
}

use crate::host::tmux::run as tmux;

pub fn sibling(exe: &str) -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(exe)))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe.to_string())
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Whether `open` tells the session about the pane: `--ask` / `--no-ask`, else only
/// when run from outside Claude Code (the user's tmux key, not the skill's own `open`).
fn wants_ask(env: Env, flag: Option<bool>) -> bool {
    flag.unwrap_or_else(|| env("CLAUDECODE").is_none_or(|v| v.is_empty()))
}

/// Ask the session for a full status, unless it posted or was asked within
/// `hooks::ASK_AGAIN_AFTER`: set `ask_pending` and write the file its `FileChanged` hook
/// watches. A session that isn't watching is told at its next step instead. Returns
/// what to add to `open`'s message.
pub fn maybe_ask(store: &Store, env: Env, session: &str, flag: Option<bool>) -> Option<String> {
    if !wants_ask(env, flag) {
        return None;
    }
    let meta = store.read_meta(session);
    let t = now();
    let recent = |k: &str| meta.get(k).and_then(Value::as_f64).is_some_and(|x| t - x < hooks::ASK_AGAIN_AFTER);
    if recent("last_post_main") || recent("asked_at") {
        return None;
    }
    let m = Map::from_iter([("asked_at".to_string(), json!(t)), ("ask_pending".to_string(), json!(true))]);
    store.update_meta(session, m).ok()?;
    Some(if hooks::ring(store, session, t) { "asked the session for a status" } else { "the session will be asked at its next step" }.to_string())
}

fn with_ask(msg: String, ask: Option<String>) -> String {
    match ask {
        Some(a) => format!("{msg}; {a}"),
        None => msg,
    }
}

pub fn open(store: &Store, env: Env, ask: Option<bool>) -> (i32, String) {
    let Some((session, _)) = resolve_target(env) else {
        return (2, "agent-status: no session (run this inside Claude Code)".into());
    };
    let Some(here) = env("TMUX_PANE").filter(|p| !p.is_empty()) else {
        return (3, format!("not in tmux; run: agent-status-view {session}"));
    };
    let meta = store.read_meta(&session);
    if let Some(existing) = meta.get("view_pane").and_then(Value::as_str)
        && let Some(out) = tmux(&["display", "-p", "-t", existing, "#{pane_id}"])
        && out.status.success()
        && String::from_utf8_lossy(&out.stdout).trim() == existing
    {
        return (0, with_ask(format!("status pane already open ({existing})"), maybe_ask(store, env, &session, ask)));
    }
    // AGENT_STATUS_VIEW picks the look: gloss (default) or classic, or names any
    // other program to run as the view.
    let choice = env("AGENT_STATUS_VIEW").filter(|v| !v.is_empty());
    let (view, style) = match choice.as_deref() {
        None | Some("rust") | Some("gloss") => (sibling("agent-status-view"), "gloss"),
        Some("classic") => (sibling("agent-status-view"), "classic"),
        Some(other) => (other.to_string(), "gloss"),
    };
    let cmd = format!("{} {}", shell_quote(&view), shell_quote(&session));
    let root = format!("AGENT_STATUS_DIR={}", store.root.display());
    let style = format!("AGENT_STATUS_STYLE={style}");
    // a view that isn't ours finds agent-status here (for `snapshot`)
    let bin = format!("AGENT_STATUS_BIN={}", sibling("agent-status"));
    let Some(out) = tmux(&["split-window", "-h", "-d", "-l", "42%", "-t", &here, "-e", &root, "-e", &style, "-e", &bin, "-P", "-F", "#{pane_id}", &cmd]) else {
        return (1, "agent-status: tmux not found".into());
    };
    if !out.status.success() {
        return (1, format!("agent-status: tmux split failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let pane = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut m = Map::new();
    m.insert("view_pane".into(), json!(pane));
    if !meta.contains_key("tmux_pane") {
        m.insert("tmux_pane".into(), json!(here));
    }
    let _ = store.update_meta(&session, m);
    (0, with_ask(format!("status pane opened ({pane})"), maybe_ask(store, env, &session, ask)))
}

/// The `FileChanged` hook: what to wake the session with, if anything.
fn wake(store: &Store, env: Env, stdin: &str) -> Option<String> {
    let payload: Value = serde_json::from_str(stdin).ok()?;
    hooks::wake(&payload, &hooks::Ctx { store, env, now: now() })
}

/// The hook entry point: never fails Claude. Returns what to print, if anything.
pub fn hook(store: &Store, env: Env, event: &str, stdin: &str) -> Option<String> {
    let payload: Value = serde_json::from_str(stdin).ok()?;
    payload.as_object()?;
    let out = hooks::handle(event, &payload, &hooks::Ctx { store, env, now: now() })?;
    serde_json::to_string(&out).ok()
}

/// Run the command line; returns the exit code.
/// Merge `show:`/`hide:`/`layout:`/`turn_end:`/`bell:` lines into the prefs file; `key: -` removes one.
fn prefs(path: &std::path::Path, current: &str, input: &str) -> (i32, String) {
    // these are settings, not layout names: read them from the lines themselves
    type Setting = (&'static str, &'static str, fn(&str) -> bool);
    const SETTINGS: [Setting; 2] = [("turn_end:", crate::show::TurnEnd::WORDS, |v| crate::show::TurnEnd::parse(v).is_some()), ("bell:", "on or off", |v| matches!(v, "on" | "off"))];
    let find = |text: &str, key: &str| text.lines().find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim().to_ascii_lowercase()));
    let without = |text: &str| text.lines().filter(|l| !SETTINGS.iter().any(|s| l.trim().starts_with(s.0))).collect::<Vec<_>>().join("\n");
    let mut settings = Vec::new();
    for (key, words, good) in SETTINGS {
        match find(input, key) {
            Some(v) if v.is_empty() || crate::format::EMPTY_WORDS.contains(&v.as_str()) => {}
            // `off` is among the words that clear a line, and is the default
            Some(v) if good(&v) => settings.push(format!("{key} {v}")),
            Some(v) => return (2, format!("agent-status prefs: {} must be {words} (got {v:?})", key.trim_end_matches(':'))),
            None => settings.extend(find(current, key).map(|v| format!("{key} {v}"))),
        }
    }
    let old = crate::format::parse(&without(current));
    let new = crate::format::parse(&without(input));
    let mut lines = Vec::new();
    for key in ["show", "hide", "layout"] {
        if new.clear.iter().any(|k| k == key) {
            continue;
        }
        let v = new.set.get(key).or_else(|| old.set.get(key)).and_then(crate::format::Field::text);
        if let Some(v) = v {
            let v = if key == "layout" { v.trim().to_string() } else { crate::format::names(v).join(", ") };
            lines.push(format!("{key}: {v}"));
        }
    }
    lines.extend(settings);
    let other: Vec<&String> = new.set.keys().filter(|k| !matches!(k.as_str(), "show" | "hide" | "layout")).collect();
    if !other.is_empty() {
        return (
            2,
            format!(
                "agent-status prefs: only show:, hide:, layout:, turn_end: and bell: are kept (got {}); save panels with `agent-status template NAME`",
                other.iter().map(|k| k.trim_start_matches("x.")).collect::<Vec<_>>().join(", ")
            ),
        );
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let text = if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" };
    match std::fs::write(path, &text) {
        Ok(()) => (0, if text.is_empty() { "layout prefs cleared".into() } else { format!("layout prefs saved:\n{}", text.trim_end()) }),
        Err(e) => (1, format!("agent-status prefs: {}: {e}", path.display())),
    }
}

pub fn main_with(args: Vec<String>, env: Env, stdin: &mut dyn Read, stdout: &mut dyn Write, stderr: &mut dyn Write, stdin_is_tty: bool) -> i32 {
    let store = Store::new(crate::store::root_from(env));
    let mut args = args.into_iter();
    let cmd = args.next();
    let rest: Vec<String> = args.collect();
    let mut read_stdin = || {
        let mut s = String::new();
        let _ = stdin.read_to_string(&mut s);
        s
    };
    match cmd.as_deref() {
        None | Some("put") => {
            if stdin_is_tty {
                let _ = write!(stderr, "{USAGE}");
                return 2;
            }
            let (code, msg) = put(&store, env, &read_stdin());
            if code == 0 {
                let _ = write!(stdout, "{msg}");
            } else {
                let _ = write!(stderr, "{msg}");
            }
            code
        }
        Some("hook") => {
            // Never fails Claude: any problem means no output and exit 0.
            if rest.first().is_some_and(|e| e == "FileChanged") {
                // asyncRewake: exit 2 wakes the session with what is on stderr
                return match wake(&store, env, &read_stdin()) {
                    Some(text) => {
                        let _ = writeln!(stderr, "{text}");
                        2
                    }
                    None => 0,
                };
            }
            if let Some(event) = rest.first()
                && let Some(out) = hook(&store, env, event, &read_stdin())
            {
                let _ = writeln!(stdout, "{out}");
            }
            0
        }
        Some("open") => {
            let mut ask = None;
            for a in &rest {
                match a.as_str() {
                    "--ask" => ask = Some(true),
                    "--no-ask" => ask = Some(false),
                    _ => {
                        let _ = write!(stderr, "agent-status open: unknown option {a:?}\n\n{USAGE}");
                        return 2;
                    }
                }
            }
            let (code, msg) = open(&store, env, ask);
            let _ = writeln!(stdout, "{msg}");
            code
        }
        Some("prefs") => {
            let path = crate::show::prefs_path(env);
            let current = std::fs::read_to_string(&path).unwrap_or_default();
            if stdin_is_tty {
                let _ = write!(stdout, "{}", if current.is_empty() { "(no layout prefs)\n" } else { current.as_str() });
                return 0;
            }
            let (code, msg) = prefs(&path, &current, &read_stdin());
            if code == 0 {
                let _ = writeln!(stdout, "{msg}");
            } else {
                let _ = writeln!(stderr, "{msg}");
            }
            code
        }
        Some("template") | Some("templates") => {
            let Some(name) = rest.first() else {
                let names = template_names(env);
                let _ = writeln!(stdout, "{}", if names.is_empty() { "(no templates)".to_string() } else { names.join("\n") });
                return 0;
            };
            if !safe_name(name) {
                let _ = writeln!(stderr, "agent-status template: bad name `{name}`");
                return 2;
            }
            let file = templates_dir(env).join(name);
            let input = if stdin_is_tty { String::new() } else { read_stdin() };
            if input.trim().is_empty() {
                return match std::fs::read_to_string(&file) {
                    Ok(t) => {
                        let _ = write!(stdout, "{t}");
                        0
                    }
                    Err(_) => {
                        let _ = writeln!(stderr, "agent-status template: no template `{name}`");
                        1
                    }
                };
            }
            if input.trim() == "-" {
                let _ = std::fs::remove_file(&file);
                let _ = writeln!(stdout, "template `{name}` removed");
                return 0;
            }
            let patch = format::parse(&input);
            for w in patch.warnings.iter().map(|w| format!("skipped: {w}")).chain(panel_warnings(&patch)) {
                let _ = writeln!(stdout, "agent-status: {w}");
            }
            let _ = std::fs::create_dir_all(templates_dir(env));
            match std::fs::write(&file, input.trim_end().to_string() + "\n") {
                Ok(()) => {
                    let _ = writeln!(stdout, "template `{name}` saved ({}); load it with `use: {name}`", patch.summary());
                    0
                }
                Err(e) => {
                    let _ = writeln!(stderr, "agent-status template: {}: {e}", file.display());
                    1
                }
            }
        }
        Some("prune") => {
            let days = rest.iter().position(|a| a == "--days").and_then(|i| rest.get(i + 1)).and_then(|d| d.parse().ok()).unwrap_or(14.0);
            for s in store.prune(days, now(), None) {
                let _ = writeln!(stdout, "removed {s}");
            }
            0
        }
        Some("show") => crate::show::show_cmd(&store, &rest, stdout, stderr),
        Some("snapshot") => crate::show::snapshot_cmd(&store, &rest, stdout, stderr),
        Some("seen") => {
            // a view gained focus: the user has seen everything up to now
            let Some(session) = rest.first().filter(|s| safe_name(s)) else { return 2 };
            let mut m = Map::new();
            m.insert("seen_at".into(), json!(now()));
            i32::from(store.update_meta(session, m).is_err())
        }
        Some("menu") => crate::menu::menu_cmd(&store, &rest),
        Some("open-artifact") => crate::menu::open_cmd(&store, &rest),
        Some("preview") => crate::preview::main(&rest, stderr),
        Some("view") => {
            let err = exec_view(&rest);
            let _ = writeln!(stderr, "agent-status: could not start agent-status-view: {err}");
            1
        }
        Some("-h") | Some("--help") | Some("help") => {
            let _ = write!(stdout, "{USAGE}");
            0
        }
        Some("--version") | Some("-V") => {
            let _ = writeln!(stdout, "agent-status {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some(other) => {
            let _ = write!(stderr, "agent-status: unknown command {other:?}\n\n{USAGE}");
            2
        }
    }
}

fn exec_view(rest: &[String]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    Command::new(sibling("agent-status-view")).args(rest).exec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn run(store_dir: &std::path::Path, vars: &[(&str, &str)], args: &[&str], input: &str) -> (i32, String, String) {
        let mut map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        map.insert("AGENT_STATUS_DIR".into(), store_dir.join("state").to_string_lossy().into());
        let env = move |k: &str| map.get(k).cloned();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main_with(args.iter().map(|s| s.to_string()).collect(), &env, &mut input.as_bytes(), &mut out, &mut err, false);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn templates_save_load_and_expand_under_the_post() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("cfg");
        let cfg_s = cfg.to_string_lossy().to_string();
        let vars = [("AGENT_STATUS_SESSION", "s1"), ("XDG_CONFIG_HOME", cfg_s.as_str())];
        let (code, out, _) = run(d.path(), &vars, &["template", "ui"], "panel look: image\nlayout: now | look\ndoing: from the template\n");
        assert_eq!(code, 0, "{out}");
        assert!(cfg.join("agent-status/templates/ui").exists());
        let (_, out, _) = run(d.path(), &vars, &["template", "ui"], "");
        assert!(out.contains("panel look: image"));
        let (code, out, _) = run(d.path(), &vars, &[], "use: ui\ndoing: mine\n");
        assert_eq!(code, 0);
        assert!(out.contains("status posted"), "{out}");
        let store = Store::new(d.path().join("state"));
        let p: format::Patch = serde_json::from_value(store.read_events("s1")[0].data.clone()).unwrap();
        assert!(p.set.contains_key("panel.look") && p.set.contains_key("layout"));
        assert_eq!(p.set.get("doing"), Some(&format::Field::Text("mine".into())));
        assert!(p.uses.is_empty());
        let (_, out, _) = run(d.path(), &vars, &[], "use: nope\ndoing: x\n");
        assert!(out.contains("no template `nope`") && out.contains("ui"), "{out}");
        let (code, out, _) = run(d.path(), &vars, &["template", "ui"], "-\n");
        assert_eq!(code, 0, "{out}");
        assert!(!cfg.join("agent-status/templates/ui").exists());
        let (code, _, _) = run(d.path(), &vars, &["template", "../x"], "doing: x\n");
        assert_eq!(code, 2);
    }

    #[test]
    fn put_warns_about_panels_it_cannot_draw() {
        let d = tempfile::tempdir().unwrap();
        let png = d.path().join("a.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n").unwrap();
        let jpg = d.path().join("b.jpg");
        std::fs::write(&jpg, b"\xff\xd8\xff").unwrap();
        let input = format!("panel look: image {}\npanel cmp: compare a={} b={}\npanel x: sparkles\n", png.display(), jpg.display(), d.path().join("gone.png").display());
        let (code, out, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &[], &input);
        assert_eq!(code, 0);
        assert!(!out.contains("panel look:"), "{out}");
        assert!(out.contains("panel cmp: b.jpg is not a PNG"), "{out}");
        assert!(out.contains("panel cmp: no file at"), "{out}");
        assert!(out.contains("panel x: unknown kind `sparkles`"), "{out}");
        assert!(out.contains("status posted"));
    }

    /// A bar that says neither how fast nor how long: the answer asks for it in the agent's own
    /// words, and the post is taken all the same.
    #[test]
    fn put_asks_how_fast_and_how_long_with_a_bar() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        let asked = |session: &str, agent: &str, input: &str| -> Option<String> {
            let (code, out, _) = run(d.path(), &[("AGENT_STATUS_SESSION", session), ("AGENT_STATUS_AGENT", agent)], &[], input);
            let lines: Vec<&str> = out.lines().collect();
            assert!(code == 0 && lines.len() <= 2 && lines[lines.len() - 1].starts_with("status posted ("), "{out}");
            (lines.len() == 2).then(|| lines[0].to_string())
        };
        for (i, (post, example)) in [
            ("309/561 fully cleaned", "309/561 fully cleaned | rate: N cleaned/min"),
            ("2/29 videos | count: /gone/*.mp4", "2/29 videos | count: /gone/*.mp4 | rate: N videos/min"),
            ("3/7", "3/7 | rate: N/min"),
            ("40%", "40% | rate: N%/min"),
        ].iter().enumerate() {
            for agent in ["main", "h1"] {
                let line = asked(&format!("a{i}"), agent, &format!("progress: {post}\n")).expect(post);
                assert!(line.starts_with("agent-status: ") && line.contains(&format!("`progress: {example}`")), "{line}");
                assert!(line.contains("`| eta: ") && line.contains("`| eta: unknown`"), "{line}");
            }
            assert_eq!(store.read_events(&format!("a{i}")).len(), 2, "taken as before");
        }
        // it is said, there is nothing to say, or the post is of something else
        let not = ["progress: 3/29 videos | rate: 4/min", "progress: 3/29 videos | eta: 6m", "progress: 3/29 videos | eta: unknown", "eta: 6m\nprogress: 3/29 videos", "progress: 29/29 videos", "progress: 312 videos", "progress: steps 1-4 of 5 read", "progress: 3/29 videos\nstate: done", "progress: -"];
        for (i, post) in not.iter().enumerate() {
            assert_eq!(asked(&format!("n{i}"), "main", post), None, "{post}");
        }
        for post in ["doing: x", "eta: 6m"] {
            assert_eq!(asked("a0", "main", post), None, "{post}");
        }
        // the post before says how fast it goes, unless it was made just now
        for (ago, asks) in [(60.0, false), (5.0, true)] {
            for agent in ["main", "h1"] {
                let session = format!("p{ago}");
                store.append(&session, agent, "status", serde_json::to_value(format::parse("progress: 4/29 videos")).unwrap(), Some(now() - ago)).unwrap();
                assert_eq!(asked(&session, agent, "progress: 8/29 videos").is_some(), asks, "{ago} {agent}");
            }
        }
    }

    #[test]
    fn relative_paths_become_absolute_for_the_pane() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("shots")).unwrap();
        std::fs::write(d.path().join("shots/a.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(d.path().join("train.log"), b"x").unwrap();
        let mut p = format::parse("panel look: image shots/a.png \"the look\"\npanel trainlog: tail train.log n=3\nlook: target=shots/a.png other=missing.png\nnote: shots/a.png stays\n");
        absolutize(&mut p, d.path());
        let abs = d.path().join("shots/a.png").display().to_string();
        assert_eq!(p.set.get("panel.look"), Some(&format::Field::Text(format!("image {abs} \"the look\""))));
        assert_eq!(p.set.get("panel.trainlog"), Some(&format::Field::Text(format!("tail {} n=3", d.path().join("train.log").display()))));
        assert_eq!(p.set.get("x.look"), Some(&format::Field::Text(format!("target={abs} other=missing.png"))));
        assert_eq!(p.note.as_deref(), Some("shots/a.png stays"));
    }

    #[test]
    fn use_checks_the_name_before_reading() {
        let d = tempfile::tempdir().unwrap();
        let fifo = d.path().join("fifo");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let input = format!("use: {}\ndoing: x\n", fifo.display());
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = d.path().to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(run(&dir, &[("AGENT_STATUS_SESSION", "s1")], &[], &input));
        });
        let (code, out, _) = rx.recv_timeout(std::time::Duration::from_secs(3)).expect("put hung on a FIFO");
        assert_eq!(code, 0);
        assert!(out.contains("no template"), "{out}");
    }

    #[test]
    fn absolutize_touches_only_picture_and_tail_paths() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("main"), b"x").unwrap();
        std::fs::write(d.path().join("README.md"), b"x").unwrap();
        std::fs::write(d.path().join("b.png"), b"x").unwrap();
        let mut p = format::parse("branch: main\ntests:\n- [x] README.md\nlook: b.png\npanel t: text don't README.md\n");
        absolutize(&mut p, d.path());
        assert_eq!(p.set.get("x.branch"), Some(&format::Field::Text("main".into())));
        assert_eq!(p.set.get("x.tests"), Some(&format::Field::List(vec!["[x] README.md".into()])));
        // an image file is still found in a later update of an image panel
        assert_eq!(p.set.get("x.look"), Some(&format::Field::Text(d.path().join("b.png").display().to_string())));
        assert_eq!(p.set.get("panel.t"), Some(&format::Field::Text("text don't README.md".into())));
    }

    #[test]
    fn prefs_keep_layout() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("layout");
        let (code, msg) = prefs(&p, "", "layout: now | look; plan\n");
        assert_eq!(code, 0, "{msg}");
        assert!(std::fs::read_to_string(&p).unwrap().contains("layout: now | look; plan"));
    }

    #[test]
    fn prefs_keep_turn_end_and_reject_bad_values() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("layout");
        let (code, msg) = prefs(&p, "hide: notes\n", "turn_end: on-drift\n");
        assert_eq!(code, 0, "{msg}");
        let saved = std::fs::read_to_string(&p).unwrap();
        assert_eq!(saved, "hide: notes\nturn_end: on-drift\n");
        let env = |k: &str| (k == "AGENT_STATUS_PREFS").then(|| p.to_string_lossy().to_string());
        assert_eq!(crate::show::turn_end_pref(&env), crate::show::TurnEnd::OnDrift);
        // another change keeps it; a bad value changes nothing and names the three
        let (code, _) = prefs(&p, &saved, "show: plan\n");
        assert_eq!(code, 0);
        let saved = std::fs::read_to_string(&p).unwrap();
        assert!(saved.contains("turn_end: on-drift") && saved.contains("show: plan"), "{saved}");
        let (code, msg) = prefs(&p, &saved, "turn_end: sometimes\n");
        assert_eq!(code, 2);
        assert!(msg.contains("every-turn, on-drift or never"), "{msg}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), saved);
        let (code, _) = prefs(&p, &saved, "bell: on\n");
        let rings = std::fs::read_to_string(&p).unwrap();
        assert!(code == 0 && crate::show::bell_pref(Some(&rings)) && rings.contains("turn_end: on-drift"), "{rings}");
        assert_eq!(prefs(&p, &saved, "bell: loud\n").0, 2);
        prefs(&p, &rings, "bell: off\n");
        assert!(!crate::show::bell_pref(Some(&std::fs::read_to_string(&p).unwrap())) && !crate::show::bell_pref(None));
        // `turn_end: -` goes back to the default
        prefs(&p, &saved, "turn_end: -\n");
        assert!(!std::fs::read_to_string(&p).unwrap().contains("turn_end"));
    }

    #[test]
    fn put_posts_and_confirms() {
        let d = tempfile::tempdir().unwrap();
        let (code, out, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &[], "doing: Testing\nplan:\n- [ ] a\nwhat is this\n");
        assert_eq!(code, 0);
        assert!(out.contains("skipped: not a `key: value` line: what is this"));
        assert!(out.contains("status posted (doing, plan)"));
        let store = Store::new(d.path().join("state"));
        assert_eq!(store.read_events("s1")[0].kind, "status");
        assert!(store.read_meta("s1").contains_key("last_post_main"));
    }

    #[test]
    fn put_without_session_exits_2_and_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (code, _, err) = run(d.path(), &[], &[], "doing: x\n");
        assert_eq!(code, 2);
        assert!(err.contains("no session"));
        assert!(Store::new(d.path().join("state")).sessions().is_empty());
        let (code, _, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "../evil")], &[], "doing: x\n");
        assert_eq!(code, 2);
    }

    #[test]
    fn put_resolves_from_claude_codes_session_id() {
        let d = tempfile::tempdir().unwrap();
        let (code, _, _) = run(d.path(), &[("CLAUDE_CODE_SESSION_ID", "abc-1")], &["put"], "doing: x\n");
        assert_eq!(code, 0);
        assert_eq!(Store::new(d.path().join("state")).sessions(), ["abc-1"]);
    }

    #[test]
    fn hook_never_fails() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(run(d.path(), &[], &["hook", "PostToolUse"], "{garbage"), (0, String::new(), String::new()));
        assert_eq!(run(d.path(), &[], &["hook", "PostToolUse"], "[]"), (0, String::new(), String::new()));
        assert_eq!(run(d.path(), &[], &["hook"], "{}"), (0, String::new(), String::new()));
        let (code, out, _) = run(d.path(), &[], &["hook", "PreToolUse"], r#"{"session_id":"s","tool_name":"Bash","tool_input":{"command":"agent-status"}}"#);
        assert_eq!(code, 0);
        assert!(out.contains("updatedInput"));
    }

    fn ask_env(claudecode: bool) -> impl Fn(&str) -> Option<String> {
        move |k: &str| (k == "CLAUDECODE" && claudecode).then(|| "1".into())
    }

    #[test]
    fn open_wakes_a_watching_session() {
        let d = tempfile::tempdir().unwrap();
        let state = d.path().join("state");
        let store = Store::new(state.clone());
        store.update_meta("s1", Map::from_iter([("ask_watch".to_string(), json!(true))])).unwrap();
        let env = ask_env(false);
        assert_eq!(maybe_ask(&store, &env, "s1", None).as_deref(), Some("asked the session for a status"));
        let file = hooks::ask_file(&store, "s1").unwrap();
        assert!(file.is_file());
        // asked a moment ago: not again, even with --ask
        assert_eq!(maybe_ask(&store, &env, "s1", Some(true)), None);
        // the FileChanged hook: exit 2 with the text on stderr, once
        let payload = json!({"session_id": "s1", "file_path": file, "event": "change"}).to_string();
        let dir = state.to_string_lossy().to_string();
        let vars = [("AGENT_STATUS_DIR", dir.as_str())];
        let hook = || {
            let mut map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            map.insert("HOME".into(), dir.clone());
            let env = move |k: &str| map.get(k).cloned();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = main_with(vec!["hook".into(), "FileChanged".into()], &env, &mut payload.as_bytes(), &mut out, &mut err, false);
            (code, String::from_utf8(err).unwrap())
        };
        let (code, err) = hook();
        assert_eq!(code, 2);
        assert!(err.starts_with(hooks::ASK));
        assert_eq!(hook(), (0, String::new()));
    }

    #[test]
    fn open_asks_only_from_outside_claude_unless_told() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        // inside Claude Code (the skill's own `open`): no ask
        assert_eq!(maybe_ask(&store, &ask_env(true), "s1", None), None);
        assert_eq!(maybe_ask(&store, &ask_env(false), "s1", Some(false)), None);
        assert!(store.read_meta("s1").is_empty());
        // --ask overrides; a session that isn't watching: left pending for the hooks
        let msg = maybe_ask(&store, &ask_env(true), "s1", Some(true)).unwrap();
        assert!(msg.contains("next step"), "{msg}");
        assert_eq!(store.read_meta("s1")["ask_pending"], true);
        // the session posts: nothing left to ask
        let (code, _, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &[], "doing: x\n");
        assert_eq!(code, 0);
        assert!(!store.read_meta("s1").contains_key("ask_pending"));
    }

    #[test]
    fn open_does_not_ask_a_session_that_just_posted() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        let mut m = Map::new();
        m.insert("last_post_main".into(), json!(now() - 60.0));
        store.update_meta("s1", m).unwrap();
        assert_eq!(maybe_ask(&store, &ask_env(false), "s1", None), None);
        let mut m = Map::new();
        m.insert("last_post_main".into(), json!(now() - 3600.0));
        store.update_meta("s1", m).unwrap();
        assert!(maybe_ask(&store, &ask_env(false), "s1", None).is_some());
    }

    #[test]
    fn open_rejects_unknown_options() {
        let d = tempfile::tempdir().unwrap();
        let (code, _, err) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &["open", "--bogus"], "");
        assert_eq!(code, 2);
        assert!(err.contains("--bogus"));
        let (code, _, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &["open", "--ask"], "");
        assert_eq!(code, 3);
    }

    #[test]
    fn open_outside_tmux_returns_3() {
        let d = tempfile::tempdir().unwrap();
        let (code, out, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &["open"], "");
        assert_eq!(code, 3);
        assert!(out.contains("agent-status-view s1"));
    }
}
