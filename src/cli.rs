//! `agent-status`: post a status (the default), and the hook, open, show and prune commands.

use crate::format;
use crate::hooks;
use crate::store::{Store, now, safe_name};
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Command;

pub const USAGE: &str = "usage: agent-status [command]

  agent-status <<'STATUS'      post this agent's status: `key: value` lines (see the agent-status skill)
  ...
  STATUS
  open                          open the status pane beside this session (tmux)
  show [SESSION] [-w N] [-H N]  print the status once as text
  snapshot [SESSION]            print what the pane shows as JSON (for other views)
  view [SESSION]                the live view (runs agent-status-view)
  seen SESSION                  mark everything up to now as seen (for views)
  hook <Event>                  Claude Code hook handler (JSON on stdin)
  prune [--days N]              remove sessions untouched for N days (14)
  prefs <<'L' … L               the user's lasting layout: `show: a, b` / `hide: c` (`-` clears);
                                with no input, print it
";

pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn registry(env: Env) -> PathBuf {
    env("AGENT_STATUS_REGISTRY")
        .map(PathBuf::from)
        .or_else(|| env("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("sessions")))
        .unwrap_or_else(|| PathBuf::from(env("HOME").unwrap_or_default()).join(".claude/sessions"))
}

/// (session, agent): from the variables the PreToolUse hook adds, else Claude Code's registry.
pub fn resolve_target(env: Env) -> Option<(String, String)> {
    let agent = env("AGENT_STATUS_AGENT").filter(|a| !a.is_empty()).unwrap_or_else(|| "main".into());
    let session = env("AGENT_STATUS_SESSION").filter(|s| !s.is_empty()).or_else(|| {
        let pid: u32 = env("CLAUDE_PID")?.parse().ok()?;
        let v: Value = serde_json::from_slice(&std::fs::read(registry(env).join(format!("{pid}.json"))).ok()?).ok()?;
        v.get("sessionId").and_then(Value::as_str).map(str::to_string)
    })?;
    (safe_name(&session) && safe_name(&agent)).then_some((session, agent))
}

/// Post a status from `input`. Returns (exit code, message for the agent).
pub fn put(store: &Store, env: Env, input: &str) -> (i32, String) {
    let Some((session, agent)) = resolve_target(env) else {
        return (2, "agent-status: no session (run this inside Claude Code)".into());
    };
    let patch = format::parse(input);
    let mut msg = String::new();
    for w in &patch.warnings {
        msg.push_str(&format!("agent-status: skipped: {w}\n"));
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
    let _ = store.update_meta(&session, m);
    msg.push_str(&format!("status posted ({})\n", patch.summary()));
    (0, msg)
}

fn tmux(args: &[&str]) -> Option<std::process::Output> {
    Command::new("tmux").args(args).output().ok()
}

fn sibling(exe: &str) -> String {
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

pub fn open(store: &Store, env: Env) -> (i32, String) {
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
        return (0, format!("status pane already open ({existing})"));
    }
    // AGENT_STATUS_VIEW picks the view: gloss (default) or classic (the Rust view's two
    // looks), go (agent-status-view-go), or any program name or path.
    let choice = env("AGENT_STATUS_VIEW").filter(|v| !v.is_empty());
    let (view, style) = match choice.as_deref() {
        None | Some("rust") | Some("gloss") => (sibling("agent-status-view"), "gloss"),
        Some("classic") => (sibling("agent-status-view"), "classic"),
        Some("go") => (sibling("agent-status-view-go"), "gloss"),
        Some(other) => (other.to_string(), "gloss"),
    };
    let cmd = format!("{} {}", shell_quote(&view), shell_quote(&session));
    let root = format!("AGENT_STATUS_DIR={}", store.root.display());
    let style = format!("AGENT_STATUS_STYLE={style}");
    // the Go view finds agent-status here when it isn't beside it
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
    (0, format!("status pane opened ({pane})"))
}

/// The hook entry point: never fails Claude. Returns what to print, if anything.
pub fn hook(store: &Store, env: Env, event: &str, stdin: &str) -> Option<String> {
    let payload: Value = serde_json::from_str(stdin).ok()?;
    payload.as_object()?;
    let out = hooks::handle(event, &payload, &hooks::Ctx { store, env, now: now() })?;
    serde_json::to_string(&out).ok()
}

/// Run the command line; returns the exit code.
/// Merge `show:`/`hide:` lines into the prefs file; `key: -` removes one.
fn prefs(path: &std::path::Path, current: &str, input: &str) -> (i32, String) {
    let old = crate::format::parse(current);
    let new = crate::format::parse(input);
    let mut lines = Vec::new();
    for key in ["show", "hide"] {
        if new.clear.iter().any(|k| k == key) {
            continue;
        }
        let v = new.set.get(key).or_else(|| old.set.get(key)).and_then(crate::format::Field::text);
        if let Some(v) = v {
            lines.push(format!("{key}: {}", crate::format::names(v).join(", ")));
        }
    }
    let other: Vec<&String> = new.set.keys().filter(|k| *k != "show" && *k != "hide").collect();
    if !other.is_empty() {
        return (2, format!("agent-status prefs: only show: and hide: are kept (got {})", other.iter().map(|k| k.trim_start_matches("x.")).collect::<Vec<_>>().join(", ")));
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
            if let Some(event) = rest.first()
                && let Some(out) = hook(&store, env, event, &read_stdin())
            {
                let _ = writeln!(stdout, "{out}");
            }
            0
        }
        Some("open") => {
            let (code, msg) = open(&store, env);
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
        map.insert("AGENT_STATUS_REGISTRY".into(), store_dir.join("registry").to_string_lossy().into());
        let env = move |k: &str| map.get(k).cloned();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main_with(args.iter().map(|s| s.to_string()).collect(), &env, &mut input.as_bytes(), &mut out, &mut err, false);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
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
    fn put_resolves_from_registry() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("registry")).unwrap();
        std::fs::write(d.path().join("registry/4242.json"), r#"{"pid":4242,"sessionId":"abc-1"}"#).unwrap();
        let (code, _, _) = run(d.path(), &[("CLAUDE_PID", "4242")], &["put"], "doing: x\n");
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

    #[test]
    fn open_outside_tmux_returns_3() {
        let d = tempfile::tempdir().unwrap();
        let (code, out, _) = run(d.path(), &[("AGENT_STATUS_SESSION", "s1")], &["open"], "");
        assert_eq!(code, 3);
        assert!(out.contains("agent-status-view s1"));
    }
}
