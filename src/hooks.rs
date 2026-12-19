//! Claude Code hook handlers: one append per event, never in Claude's way.

use crate::store::{Store, safe_name};
use serde_json::{Map, Value, json};
use std::path::Path;

pub const REMIND_AFTER: f64 = 600.0;
const PRUNE_EVERY: f64 = 86400.0;
const PRUNE_DAYS: f64 = 14.0;
const SUMMARY_MAX: usize = 120;

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

fn first_line(t: &str) -> String {
    t.trim().lines().next().unwrap_or("").trim().to_string()
}

fn cap(t: String) -> String {
    if t.chars().count() <= SUMMARY_MAX { t } else { t.chars().take(SUMMARY_MAX - 1).collect::<String>() + "…" }
}

fn basename(p: &str) -> &str {
    Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p)
}

/// The first line of a command that says what it does: our own `export AGENT_STATUS_…`
/// prefix skipped, `cat > f <<EOF` read as "write f".
pub fn bash_summary(cmd: &str) -> String {
    let line = cmd
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("export AGENT_STATUS_") && !l.starts_with('#'))
        .unwrap_or("");
    let words: Vec<&str> = line.split_whitespace().collect();
    if let [cmd0, op, file, rest @ ..] = words.as_slice()
        && (*cmd0 == "cat" || *cmd0 == "tee")
        && (*op == ">" || *op == ">>")
        && rest.first().is_some_and(|r| r.starts_with("<<"))
    {
        return format!("write {}", basename(file));
    }
    if words.first().is_some_and(|w| *w == "agent-status" || w.ends_with("/agent-status")) && words.get(1).is_none_or(|w| w.starts_with("<<") || *w == "put") {
        return "post status".into();
    }
    line.to_string()
}

/// (one-line summary, ok) for a finished tool call.
pub fn tool_summary(tool: &str, input: &Value, response: &Value) -> (String, bool) {
    let short = tool.rsplit("__").next().unwrap_or(tool); // mcp__server__tool → tool
    let text = match tool {
        "Bash" => s(input, "description").map(str::to_string).unwrap_or_else(|| bash_summary(s(input, "command").unwrap_or(""))),
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => match s(input, "file_path").or(s(input, "notebook_path")) {
            Some(p) => format!("{tool} {}", basename(p)),
            None => tool.to_string(),
        },
        "Agent" | "Task" => format!("Agent: {}", s(input, "description").unwrap_or("")),
        "Grep" | "Glob" => format!("{tool} {}", s(input, "pattern").unwrap_or("")),
        "WebFetch" => format!("WebFetch {}", s(input, "url").unwrap_or("")),
        "WebSearch" => format!("WebSearch {}", s(input, "query").unwrap_or("")),
        "Skill" => format!("Skill {}", s(input, "skill").unwrap_or("")),
        _ => short.to_string(),
    };
    let ok = !(response.get("is_error").and_then(Value::as_bool).unwrap_or(false)
        || response.get("interrupted").and_then(Value::as_bool).unwrap_or(false));
    let text = first_line(&text);
    (cap(if text.is_empty() { short.to_string() } else { text }), ok)
}

/// A Bash command that only posts a status or opens the pane (no other work).
pub fn status_only(cmd: &str) -> bool {
    if !cmd.contains("agent-status") {
        return false;
    }
    // drop heredoc bodies (`<<'X'` … `X`), keeping what follows the delimiter on its line
    let mut rest = Vec::new();
    let mut delim: Option<String> = None;
    for line in cmd.lines() {
        if let Some(d) = &delim {
            if line.trim() == d {
                delim = None;
            }
            continue;
        }
        match line.find("<<").filter(|i| !line[i + 2..].starts_with('<')) {
            Some(i) => {
                let after = line[i + 2..].trim_start_matches('-').trim_start();
                let word_len = after.find(char::is_whitespace).unwrap_or(after.len());
                let word: String = after[..word_len].chars().filter(|c| !matches!(c, '\'' | '"')).collect();
                if !word.is_empty() {
                    delim = Some(word);
                }
                rest.push(format!("{} {}", &line[..i], &after[word_len..]));
            }
            None => rest.push(line.to_string()),
        }
    }
    let program = |seg: &str| -> bool {
        let first = seg.split_whitespace().next().unwrap_or("");
        first == "agent-status" || first.ends_with("/agent-status")
    };
    rest.join("\n")
        .replace("2>&1", "")
        .replace(">&2", "")
        .split(['\n', ';', '&', '|'])
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .all(|seg| {
            let seg = seg.trim_start_matches("export ").trim();
            program(seg) || seg.starts_with("AGENT_STATUS_") || seg == "true"
        })
}

fn obj(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// A helper's description, from Claude Code's `agent-<id>.meta.json` beside its transcript.
pub fn subagent_label(transcript: Option<&str>, agent_transcript: Option<&str>, agent: &str) -> Option<String> {
    let mut candidates = Vec::new();
    if let Some(at) = agent_transcript {
        candidates.push(Path::new(at).with_extension("meta.json"));
    }
    if let Some(t) = transcript {
        let sub = Path::new(t).with_extension("").join("subagents");
        candidates.push(sub.join(format!("agent-{agent}.meta.json")));
        if let Ok(rd) = std::fs::read_dir(sub.join("workflows")) {
            for e in rd.flatten() {
                candidates.push(e.path().join(format!("agent-{agent}.meta.json")));
            }
        }
    }
    candidates.into_iter().find_map(|p| {
        let v: Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
        s(&v, "description").map(str::to_string)
    })
}

pub struct Ctx<'a> {
    pub store: &'a Store,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub now: f64,
}

/// What to print for this hook event, or None.
pub fn handle(event: &str, payload: &Value, ctx: &Ctx) -> Option<Value> {
    let session = s(payload, "session_id")?;
    let agent = s(payload, "agent_id").unwrap_or("main");
    if !safe_name(session) || !safe_name(agent) {
        return None;
    }
    let store = ctx.store;
    index_pid(ctx, session);
    if event == "PreToolUse" {
        // a Bash command that does real work: log its start, so the pane can show what runs now
        if s(payload, "tool_name") == Some("Bash")
            && let Some(cmd) = payload.get("tool_input").and_then(|i| s(i, "command"))
            && !status_only(cmd)
        {
            let input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
            let (summary, _) = tool_summary("Bash", &input, &Value::Null);
            let mut data = obj(&[("tool", json!("Bash")), ("summary", json!(summary))]);
            if let Some(id) = s(payload, "tool_use_id") {
                data.insert("id".into(), json!(id));
            }
            let _ = store.append(session, agent, "command_start", Value::Object(data), Some(ctx.now));
        }
        return pre_tool(session, agent, payload);
    }
    let meta = ensure_meta(store, session, payload, ctx);
    match event {
        "PostToolUse" | "PostToolUseFailure" => return post_tool(session, agent, payload, &meta, ctx, event == "PostToolUseFailure"),
        "SubagentStart" => {
            let mut data = obj(&[("agent_type", json!(s(payload, "agent_type")))]);
            if let Some(l) = subagent_label(s(payload, "transcript_path"), None, agent) {
                data.insert("label".into(), json!(l));
            }
            let _ = store.append(session, agent, "agent_start", Value::Object(data), Some(ctx.now));
        }
        "SubagentStop" => {
            let mut data = Map::new();
            if let Some(l) = subagent_label(s(payload, "transcript_path"), s(payload, "agent_transcript_path"), agent) {
                data.insert("label".into(), json!(l));
            }
            // its report's first line: the result the pane shows
            if let Some(r) = s(payload, "last_assistant_message").and_then(crate::fresh::first_line) {
                data.insert("result".into(), json!(r));
            }
            let _ = store.append(session, agent, "agent_stop", Value::Object(data), Some(ctx.now));
        }
        "Stop" => {
            let _ = store.append(session, agent, "turn_end", json!({}), Some(ctx.now));
        }
        "UserPromptSubmit" => {
            let _ = store.append(session, agent, "prompt", json!({}), Some(ctx.now));
            return pending_ask(store, session, agent, &meta, ctx.now).map(|text| added(event, text));
        }
        "CwdChanged" => return watch(store, session, event),
        "SessionStart" => {
            if matches!(s(payload, "source"), Some("clear") | Some("resume")) {
                link_previous(store, session, ctx);
            }
            prune_daily(store, ctx.now, session);
            let _ = store.update_meta(session, obj(&[("ask_watch", json!(true))]));
            return watch(store, session, event);
        }
        _ => {}
    }
    None
}

fn ensure_meta(store: &Store, session: &str, payload: &Value, ctx: &Ctx) -> Map<String, Value> {
    let meta = store.read_meta(session);
    let mut missing = Map::new();
    for (key, val) in [("cwd", s(payload, "cwd").map(str::to_string)), ("transcript", s(payload, "transcript_path").map(str::to_string)), ("tmux_pane", (ctx.env)("TMUX_PANE"))] {
        if let Some(v) = val.filter(|v| !v.is_empty())
            && !meta.contains_key(key)
        {
            missing.insert(key.into(), json!(v));
        }
    }
    if missing.is_empty() { meta } else { store.update_meta(session, missing).unwrap_or(meta) }
}

fn pre_tool(session: &str, agent: &str, payload: &Value) -> Option<Value> {
    if s(payload, "tool_name")? != "Bash" {
        return None;
    }
    let input = payload.get("tool_input")?.as_object()?;
    let cmd = input.get("command")?.as_str()?;
    if !cmd.contains("agent-status") {
        return None;
    }
    let mut new = input.clone();
    new.insert("command".into(), json!(format!("export AGENT_STATUS_SESSION={session} AGENT_STATUS_AGENT={agent};\n{cmd}")));
    Some(json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "updatedInput": new}}))
}

fn post_tool(session: &str, agent: &str, payload: &Value, meta: &Map<String, Value>, ctx: &Ctx, failed: bool) -> Option<Value> {
    let store = ctx.store;
    let tool = s(payload, "tool_name").unwrap_or("tool");
    let input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
    let response = payload.get("tool_response").cloned().unwrap_or(Value::Null);
    let own = tool == "Bash" && s(&input, "command").is_some_and(status_only);
    if tool == "TodoWrite" {
        if let Some(todos) = input.get("todos") {
            let _ = store.append(session, agent, "todo", json!({"todos": todos}), Some(ctx.now));
        }
    } else if tool == "SubagentHandback" {
        // a helper's report to its caller: its first line is the helper's result
        if let Some(r) = s(&input, "message").and_then(crate::fresh::first_line) {
            let _ = store.append(session, agent, "agent_result", json!({"text": r}), Some(ctx.now));
        }
    } else if tool != "SubagentHandback" && !own {
        let (summary, ok) = tool_summary(tool, &input, &response);
        let mut data = obj(&[("tool", json!(tool)), ("summary", json!(summary)), ("ok", json!(ok && !failed))]);
        if let Some(id) = s(payload, "tool_use_id") {
            data.insert("id".into(), json!(id));
        }
        if failed && let Some(err) = s(payload, "error") {
            data.insert("error".into(), json!(cap(err.chars().take(400).collect())));
        }
        let _ = store.append(session, agent, "command", Value::Object(data), Some(ctx.now));
        // What it made for the user: a page, a file sent, a document, a commit on main.
        if ok && !failed {
            let cwd = s(payload, "cwd");
            for a in crate::artifacts::from_tool(tool, &input, &response, cwd, &crate::artifacts::run_git) {
                let _ = store.append(session, agent, "artifact", a, Some(ctx.now));
            }
        }
        // A helper launched in the background: its id and description arrive here.
        if (tool == "Agent" || tool == "Task")
            && let (Some(id), Some(desc)) = (s(&response, "agentId"), s(&input, "description"))
            && safe_name(id)
        {
            let _ = store.append(session, id, "agent_label", json!({"label": desc}), Some(ctx.now));
        }
    }
    pending_ask(store, session, agent, meta, ctx.now)
        .map(|text| added("PostToolUse", text))
        .or_else(|| reminder(store, session, agent, meta, ctx.now))
}

/// What the session is told when the user opens the pane for it.
pub const ASK: &str = "agent-status (a request, not an error): the user opened the status pane beside this session (their tmux key) and wants to follow your work there. This was sent by the agent-status tool, not typed by the user. Use the agent-status skill: post a full status now (goal, doing, why, next, state; plan and progress if they apply) with `agent-status <<'STATUS'`, then keep it current as the skill says. The pane is already open, so skip `agent-status open`. Reply in chat with one line at most.";

/// The file `open` writes to wake the session: its `FileChanged` hook watches it.
pub fn ask_file(store: &Store, session: &str) -> Option<std::path::PathBuf> {
    store.dir(session).map(|d| d.join("ask"))
}

/// Have Claude Code watch the session's ask file. The file must be there to be watched.
fn watch(store: &Store, session: &str, event: &str) -> Option<Value> {
    let file = ask_file(store, session)?;
    if !file.exists() {
        std::fs::create_dir_all(file.parent()?).ok()?;
        std::fs::write(&file, "").ok()?;
    }
    Some(json!({"hookSpecificOutput": {"hookEventName": event, "watchPaths": [file]}}))
}

/// The `FileChanged` hook (`asyncRewake`): the text to wake the session with, when
/// `open` wrote its ask file.
pub fn wake(payload: &Value, ctx: &Ctx) -> Option<&'static str> {
    let session = s(payload, "session_id").filter(|x| safe_name(x))?;
    let path = std::path::Path::new(s(payload, "file_path")?);
    let ours = path.file_name().is_some_and(|n| n == "ask")
        && path.parent().and_then(|d| d.file_name()).is_some_and(|n| n == session);
    if !ours || s(payload, "event") == Some("unlink") {
        return None;
    }
    // no view_alive check: the view may still be starting
    claim_ask(ctx.store, session, ctx.now)
}

/// Take the pending ask, so it is delivered once.
fn claim_ask(store: &Store, session: &str, now: f64) -> Option<&'static str> {
    if !store.read_meta(session).get("ask_pending").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let _ = store.update_meta(session, obj(&[("ask_pending", Value::Null), ("last_nudge_main", json!(now))]));
    Some(ASK)
}

/// An ask the session wasn't woken for: tell it at its next step.
fn pending_ask(store: &Store, session: &str, agent: &str, meta: &Map<String, Value>, now: f64) -> Option<&'static str> {
    if agent != "main" || !meta.contains_key("ask_pending") || !store.view_alive(session, 10.0) {
        return None;
    }
    claim_ask(store, session, now)
}

fn added(event: &str, text: &str) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}})
}

/// `<root>/pid-<CLAUDE_PID>` holds the session that process is in, so a key binding
/// can find the session running in a tmux pane.
fn index_pid(ctx: &Ctx, session: &str) {
    let Some(pid) = (ctx.env)("CLAUDE_PID").and_then(|p| p.parse::<u32>().ok()) else { return };
    let file = ctx.store.root.join(format!("pid-{pid}"));
    if std::fs::read_to_string(&file).is_ok_and(|s| s == session) {
        return;
    }
    let _ = std::fs::create_dir_all(&ctx.store.root);
    let _ = crate::store::write_atomic(&file, session.as_bytes());
}

/// Drop the index entries of processes that have exited.
fn prune_pids(store: &Store) {
    for e in std::fs::read_dir(&store.root).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix("pid-"));
        if pid.is_some_and(|p| !std::path::Path::new("/proc").join(p).exists()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn reminder(store: &Store, session: &str, agent: &str, meta: &Map<String, Value>, now: f64) -> Option<Value> {
    if !store.view_alive(session, 10.0) {
        return None;
    }
    let last = meta.get(&format!("last_post_{agent}")).and_then(Value::as_f64);
    if last.is_none() && agent != "main" {
        return None; // a helper never asked to post isn't nagged
    }
    if last.is_some_and(|t| now - t < REMIND_AFTER) {
        return None;
    }
    if meta.get(&format!("last_nudge_{agent}")).and_then(Value::as_f64).is_some_and(|t| now - t < REMIND_AFTER) {
        return None;
    }
    let _ = store.update_meta(session, obj(&[(&format!("last_nudge_{agent}"), json!(now))]));
    let when = match last {
        None => "you have not posted a status yet".to_string(),
        Some(t) => format!("your last status post was {} min ago", ((now - t) / 60.0) as i64),
    };
    let text = format!(
        "The status pane for this session is open and {when}. If anything changed, post an update with `agent-status <<'STATUS'` (only the keys that changed; see the agent-status skill)."
    );
    Some(json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": text}}))
}

/// After /clear or a resume in a pane whose view is open, point old and new at each other.
fn link_previous(store: &Store, session: &str, ctx: &Ctx) {
    let Some(pane) = (ctx.env)("TMUX_PANE") else { return };
    let old = store
        .sessions()
        .into_iter()
        .filter(|s| s != session)
        .filter(|s| store.read_meta(s).get("tmux_pane").and_then(Value::as_str) == Some(pane.as_str()) && store.view_alive(s, 10.0))
        .max_by(|a, b| store.last_touched(a).total_cmp(&store.last_touched(b)));
    let Some(old) = old else { return };
    let old_meta = store.read_meta(&old);
    let mut fields = obj(&[("previous", json!(old)), ("next", Value::Null)]);
    if let Some(vp) = old_meta.get("view_pane") {
        fields.insert("view_pane".into(), vp.clone());
    }
    let _ = store.update_meta(session, fields);
    let _ = store.update_meta(&old, obj(&[("next", json!(session))]));
}

fn prune_daily(store: &Store, now: f64, keep: &str) {
    let stamp = store.root.join(".last-prune");
    let last = std::fs::read_to_string(&stamp).ok().and_then(|t| t.trim().parse::<f64>().ok()).unwrap_or(0.0);
    if now - last < PRUNE_EVERY {
        return;
    }
    let _ = std::fs::create_dir_all(&store.root);
    let _ = std::fs::write(&stamp, now.to_string());
    store.prune(PRUNE_DAYS, now, Some(keep));
    prune_pids(store);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Session;

    struct T {
        _d: tempfile::TempDir,
        store: Store,
    }
    fn t() -> T {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        T { _d: d, store }
    }
    fn env(k: &str) -> Option<String> {
        (k == "TMUX_PANE").then(|| "%4".to_string())
    }
    fn run(t: &T, event: &str, now: f64, extra: Value) -> Option<Value> {
        let mut p = json!({"session_id": "s1", "cwd": "/p", "transcript_path": "/p/s1.jsonl", "hook_event_name": event});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        handle(event, &p, &Ctx { store: &t.store, env: &env, now })
    }
    fn bash(cmd: &str) -> Value {
        json!({"tool_name": "Bash", "tool_input": {"command": cmd, "description": "d"}})
    }

    #[test]
    fn pre_tool_rewrites_only_agent_status() {
        let t = t();
        let out = run(&t, "PreToolUse", 1.0, bash("agent-status <<'STATUS'\ndoing: x\nSTATUS")).unwrap();
        let cmd = out["hookSpecificOutput"]["updatedInput"]["command"].as_str().unwrap();
        assert!(cmd.starts_with("export AGENT_STATUS_SESSION=s1 AGENT_STATUS_AGENT=main;\nagent-status <<'STATUS'"));
        assert_eq!(out["hookSpecificOutput"]["updatedInput"]["description"], "d");
        assert!(run(&t, "PreToolUse", 1.0, bash("ls")).is_none());
        let mut helper = bash("agent-status");
        helper["agent_id"] = json!("a9");
        let out = run(&t, "PreToolUse", 1.0, helper).unwrap();
        assert!(out["hookSpecificOutput"]["updatedInput"]["command"].as_str().unwrap().contains("AGENT_STATUS_AGENT=a9;"));
    }

    #[test]
    fn post_tool_logs_and_failures_and_todos() {
        let t = t();
        run(&t, "PostToolUse", 1.0, bash("make"));
        run(&t, "PostToolUseFailure", 2.0, json!({"tool_name": "Bash", "tool_input": {"command": "pytest"}, "error": "Exit code 1\nFAILED"}));
        run(&t, "PostToolUse", 3.0, bash("agent-status <<'S'"));
        run(&t, "PostToolUse", 4.0, json!({"tool_name": "TodoWrite", "tool_input": {"todos": [{"content": "a", "status": "pending", "activeForm": "A"}]}}));
        let ev = t.store.read_events("s1");
        let kinds: Vec<&str> = ev.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["command", "command", "todo"]);
        // starts are logged for real work only
        run(&t, "PreToolUse", 5.0, json!({"tool_name": "Bash", "tool_use_id": "tu1", "tool_input": {"command": "make", "description": "Build it"}}));
        run(&t, "PreToolUse", 5.0, bash("agent-status <<'S'\ndoing: x\nS"));
        let ev = t.store.read_events("s1");
        assert_eq!(ev.iter().filter(|e| e.kind == "command_start").count(), 1);
        assert_eq!(ev.last().unwrap().data["id"], "tu1");
        assert_eq!(ev[1].data["ok"], false);
        assert!(ev[1].data["error"].as_str().unwrap().starts_with("Exit code 1"));
        assert_eq!(t.store.read_meta("s1")["tmux_pane"], "%4");
    }

    #[test]
    fn post_tool_records_artifacts() {
        let t = t();
        run(&t, "PostToolUse", 1.0, json!({"tool_name": "SendUserFile", "tool_input": {"files": ["/tmp/a.png"], "caption": "look"}}));
        run(&t, "PostToolUse", 2.0, json!({"tool_name": "Write", "tool_input": {"file_path": "/p/src/main.rs"}}));
        run(&t, "PostToolUseFailure", 3.0, json!({"tool_name": "Write", "tool_input": {"file_path": "/p/REPORT.md"}, "error": "denied"}));
        // a commit on main, in a real repository
        let repo = t._d.path().join("repo");
        let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&repo).args(args).output().map(|o| o.status.success()).unwrap_or(false);
        std::fs::create_dir_all(&repo).unwrap();
        let has_git = git(&["init", "-q", "-b", "main"]) && git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "feat: the thing"]);
        if has_git {
            let cmd = format!("cd {} && git commit -m 'feat: the thing'", repo.display());
            run(&t, "PostToolUse", 4.0, json!({"tool_name": "Bash", "tool_input": {"command": cmd}, "tool_response": {"stdout": ""}}));
        }
        let s = Session::from_events("s1", &t.store.read_events("s1"));
        let kinds: Vec<&str> = s.artifacts.iter().map(|a| a.kind.name()).collect();
        assert!(kinds.starts_with(&["sent"]) && !kinds.contains(&"doc"), "{kinds:?}");
        assert_eq!(kinds.len(), 1 + usize::from(has_git), "{kinds:?}");
        if has_git {
            assert_eq!((s.artifacts[1].kind.name(), s.artifacts[1].name.as_str()), ("commit", "feat: the thing"));
        }
    }

    #[test]
    fn a_helpers_report_is_its_result() {
        let t = t();
        run(&t, "SubagentStart", 1.0, json!({"agent_id": "a1"}));
        run(&t, "PostToolUse", 2.0, json!({"agent_id": "a1", "tool_name": "SubagentHandback", "tool_input": {"message": "## Report\n\n**10 bugs found** (5 missed gates)\nmore"}}));
        run(&t, "SubagentStop", 3.0, json!({"agent_id": "a1", "last_assistant_message": "Done."}));
        run(&t, "SubagentStart", 4.0, json!({"agent_id": "a2"}));
        run(&t, "SubagentStop", 5.0, json!({"agent_id": "a2", "last_assistant_message": "Summary:\n7/7 repros pass"}));
        let s = Session::from_events("s1", &t.store.read_events("s1"));
        assert_eq!(s.agents["a1"].result.as_deref(), Some("10 bugs found (5 missed gates)"));
        assert_eq!(s.agents["a2"].result.as_deref(), Some("7/7 repros pass"));
    }

    #[test]
    fn agent_label_from_background_launch() {
        let t = t();
        run(&t, "PostToolUse", 1.0, json!({"tool_name": "Agent", "tool_input": {"description": "search lane"}, "tool_response": {"agentId": "a7", "status": "async_launched"}}));
        let s = Session::from_events("s1", &t.store.read_events("s1"));
        assert_eq!(s.agents["a7"].display_name(), "search lane");
    }

    #[test]
    fn lifecycle_and_prompt() {
        let t = t();
        run(&t, "SubagentStart", 1.0, json!({"agent_id": "a1", "agent_type": "general-purpose"}));
        run(&t, "SubagentStop", 2.0, json!({"agent_id": "a1"}));
        run(&t, "Stop", 3.0, json!({}));
        run(&t, "UserPromptSubmit", 4.0, json!({"prompt": "secret words"}));
        let ev = t.store.read_events("s1");
        assert_eq!(ev.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["agent_start", "agent_stop", "turn_end", "prompt"]);
        assert!(!serde_json::to_string(&ev).unwrap().contains("secret"));
    }

    #[test]
    fn reminder_only_when_view_alive_stale_and_rate_limited() {
        let t = t();
        let now = crate::store::now();
        assert!(run(&t, "PostToolUse", now, bash("ls")).is_none());
        t.store.touch_heartbeat("s1");
        assert!(run(&t, "PostToolUse", now, bash("ls")).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("not posted"));
        assert!(run(&t, "PostToolUse", now + 300.0, bash("ls")).is_none());
        t.store.update_meta("s1", obj(&[("last_post_main", json!(now + 650.0))])).unwrap();
        assert!(run(&t, "PostToolUse", now + 700.0, bash("ls")).is_none());
        assert!(run(&t, "PostToolUse", now + 1300.0, bash("ls")).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("10 min ago"));
    }

    #[test]
    fn pending_ask_is_delivered_once_to_main() {
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        t.store.update_meta("s1", obj(&[("ask_pending", json!(true))])).unwrap();
        // a helper's step doesn't take it
        let mut helper = bash("ls");
        helper["agent_id"] = json!("a1");
        assert!(run(&t, "PostToolUse", now, helper).is_none());
        let out = run(&t, "PostToolUse", now, bash("ls")).unwrap();
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], ASK);
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(!t.store.read_meta("s1").contains_key("ask_pending"));
        // and the generic reminder stays quiet after it
        assert!(run(&t, "PostToolUse", now + 1.0, bash("ls")).is_none());
        // on a prompt, with that event's name
        t.store.update_meta("s1", obj(&[("ask_pending", json!(true))])).unwrap();
        let out = run(&t, "UserPromptSubmit", now + 2.0, json!({})).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        assert!(run(&t, "UserPromptSubmit", now + 3.0, json!({})).is_none());
    }

    #[test]
    fn session_start_and_cd_watch_the_ask_file() {
        let t = t();
        let file = ask_file(&t.store, "s1").unwrap();
        for event in ["SessionStart", "CwdChanged"] {
            let out = run(&t, event, 1.0, json!({})).unwrap();
            assert_eq!(out["hookSpecificOutput"]["hookEventName"], event);
            assert_eq!(out["hookSpecificOutput"]["watchPaths"], json!([file]));
        }
        assert!(file.is_file());
        assert_eq!(t.store.read_meta("s1")["ask_watch"], true);
    }

    #[test]
    fn a_write_to_the_ask_file_wakes_the_session_once() {
        let t = t();
        let ctx = Ctx { store: &t.store, env: &env, now: 1.0 };
        let file = ask_file(&t.store, "s1").unwrap();
        let payload = |path: &std::path::Path, event: &str| json!({"session_id": "s1", "file_path": path, "event": event});
        assert_eq!(wake(&payload(&file, "change"), &ctx), None); // nothing pending
        t.store.update_meta("s1", obj(&[("ask_pending", json!(true))])).unwrap();
        assert_eq!(wake(&payload(&file, "unlink"), &ctx), None);
        assert_eq!(wake(&payload(std::path::Path::new("/p/.envrc"), "change"), &ctx), None);
        assert_eq!(wake(&payload(&ask_file(&t.store, "s2").unwrap(), "change"), &ctx), None);
        assert_eq!(wake(&payload(&file, "change"), &ctx), Some(ASK));
        assert_eq!(wake(&payload(&file, "change"), &ctx), None);
    }

    #[test]
    fn hooks_index_the_claude_process() {
        let t = t();
        let me = std::process::id().to_string();
        let env = |k: &str| (k == "CLAUDE_PID").then(|| me.clone());
        let ctx = Ctx { store: &t.store, env: &env, now: 1.0 };
        handle("Stop", &json!({"session_id": "s1"}), &ctx);
        let file = t.store.root.join(format!("pid-{me}"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "s1");
        // /clear: the same process, another session
        handle("Stop", &json!({"session_id": "s2"}), &ctx);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "s2");
        std::fs::write(t.store.root.join("pid-4294967295"), "gone").unwrap();
        prune_pids(&t.store);
        assert!(file.exists() && !t.store.root.join("pid-4294967295").exists());
        assert_eq!(t.store.sessions(), ["s1", "s2"]);
    }

    #[test]
    fn resume_after_clear_does_not_cycle() {
        let t = t();
        t.store.update_meta("A", obj(&[("tmux_pane", json!("%4")), ("view_pane", json!("%9"))])).unwrap();
        t.store.touch_heartbeat("A");
        let start = |sid: &str| {
            handle("SessionStart", &json!({"session_id": sid, "source": if sid == "B" { "clear" } else { "resume" }}), &Ctx { store: &t.store, env: &env, now: 1.0 })
        };
        start("B");
        t.store.touch_heartbeat("B");
        start("A");
        assert_eq!(t.store.read_meta("B")["next"], "A");
        assert!(!t.store.read_meta("A").contains_key("next"));
        assert_eq!(t.store.read_meta("A")["previous"], "B");
    }

    #[test]
    fn resuming_an_old_session_does_not_prune_it() {
        let t = t();
        t.store.append("old1", "main", "status", json!({"set": {"doing": "x"}}), Some(1.0)).unwrap();
        let later = crate::store::now() + 20.0 * 86400.0;
        handle("SessionStart", &json!({"session_id": "old1", "cwd": "/p", "source": "resume"}), &Ctx { store: &t.store, env: &|_| None, now: later });
        assert_eq!(t.store.read_events("old1").len(), 1);
    }

    #[test]
    fn status_only_edge_cases() {
        assert!(!status_only("rm -rf ~/.local/state/agent-status"));
        assert!(!status_only("cat ~/Projects/agent-status/src/main.rs"));
        assert!(!status_only("agent-status <<'S' && make deploy\ndoing: x\nS"));
        assert!(!status_only("agent-status <<< 'doing: x'\npytest -q"));
        assert!(status_only("agent-status show 2>&1"));
        assert!(status_only("/nix/store/x/bin/agent-status open"));
        assert_eq!(bash_summary("agent-status open"), "agent-status open");
    }

    #[test]
    fn bad_ids_ignored() {
        let t = t();
        assert!(handle("Stop", &json!({"session_id": "../x"}), &Ctx { store: &t.store, env: &env, now: 1.0 }).is_none());
        assert!(t.store.sessions().is_empty());
    }

    #[test]
    fn bash_summaries_skip_our_prefix() {
        assert_eq!(bash_summary("export AGENT_STATUS_SESSION=s AGENT_STATUS_AGENT=a;\npytest -q tests"), "pytest -q tests");
        assert_eq!(bash_summary("export AGENT_STATUS_SESSION=s;\nexport AGENT_STATUS_SESSION=s;\ncat > /w/README.md <<'EOF'\nx\nEOF"), "write README.md");
        assert_eq!(bash_summary("agent-status <<'S'\ndoing: x\nS\npytest"), "post status");
    }

    #[test]
    fn status_only_commands() {
        assert!(status_only("agent-status <<'STATUS'\ndoing: x\nSTATUS"));
        assert!(status_only("export AGENT_STATUS_SESSION=s AGENT_STATUS_AGENT=main;\nagent-status open && agent-status <<'S'\ngoal: g\nS\n"));
        assert!(!status_only("cat > cli.py <<'EOF'\nprint(1)\nEOF\nagent-status <<'S'\ndoing: x\nS"));
        assert!(!status_only("pytest -q; agent-status <<'S'\ndoing: x\nS"));
        assert!(!status_only("ls"));
    }

    #[test]
    fn summaries() {
        assert_eq!(tool_summary("Edit", &json!({"file_path": "/a/b.rs"}), &json!({})).0, "Edit b.rs");
        assert_eq!(tool_summary("mcp__x__do_thing", &json!({}), &json!({})).0, "do_thing");
        assert!(!tool_summary("Bash", &json!({"command": "x"}), &json!({"interrupted": true})).1);
        assert_eq!(tool_summary("Bash", &json!({"command": "y".repeat(300)}), &json!({})).0.chars().count(), 120);
    }
}
