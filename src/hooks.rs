//! Claude Code hook handlers: one append per event, never in Claude's way.

use crate::store::{Store, safe_name};
use serde_json::{Map, Value, json};
use std::path::Path;

/// `open` asks the session for a status unless it posted or was asked this recently.
pub const ASK_AGAIN_AFTER: f64 = 600.0;
/// At most one drift request per agent in this long.
pub const DRIFT_EVERY: f64 = 180.0;
/// A step checks for drift at most this often per agent (the check folds the log).
pub const DRIFT_CHECK_EVERY: f64 = 30.0;
/// Two `Stop` hooks this close together are one turn end: hold once.
const HOLD_CLAIM: f64 = 3.0;
/// A turn with nothing logged for this long may have been interrupted.
const TURN_QUIET: f64 = 120.0;
const PRUNE_EVERY: f64 = 86400.0;
const PRUNE_DAYS: f64 = 14.0;
const SUMMARY_MAX: usize = 120;
/// A helper's task and report are kept this long, for its page.
const REPORT_MAX: usize = 8000;

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

fn first_line(t: &str) -> String {
    t.trim().lines().next().unwrap_or("").trim().to_string()
}

fn cap(t: String) -> String {
    if t.chars().count() <= SUMMARY_MAX { t } else { t.chars().take(SUMMARY_MAX - 1).collect::<String>() + "…" }
}

/// A helper's task or report, for its page.
fn whole(t: &str) -> String {
    let t = t.trim();
    if t.chars().count() <= REPORT_MAX { t.to_string() } else { t.chars().take(REPORT_MAX - 1).collect::<String>() + "…" }
}

fn basename(p: &str) -> &str {
    Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p)
}

/// Where the shell word that `s` starts with ends: quotes, `$(…)` and escapes are one with it.
fn word_end(s: &str) -> usize {
    let (mut quote, mut depth, mut escaped) = (None, 0usize, false);
    for (i, c) in s.char_indices() {
        match (c, quote) {
            _ if escaped => escaped = false,
            ('\\', q) if q != Some('\'') => escaped = true,
            (_, Some(q)) => quote = (c != q).then_some(q),
            ('\'' | '"' | '`', None) => quote = Some(c),
            ('(' | '{', None) => depth += 1,
            (')' | '}', None) => depth = depth.saturating_sub(1),
            _ if depth == 0 && (c.is_whitespace() || matches!(c, ';' | '&' | '|')) => return i,
            _ => {}
        }
    }
    s.len()
}

/// Past what ends a command (`;`, `&&`, `|| …` with what it does, a new line), if `s` starts
/// with that or is at its end.
fn past_end(s: &str) -> Option<&str> {
    let s = s.trim_start_matches([' ', '\t']);
    if let Some(or) = s.strip_prefix("||") {
        return Some(or.find([';', '\n']).map_or("", |i| &or[i + 1..]));
    }
    if s.is_empty() || s == "…" { Some("") } else { s.strip_prefix("&&").or_else(|| s.strip_prefix([';', '\n'])) }
}

/// A command from its first program on: without the `cd`, the variables, the `sleep` and the
/// comments before it. One that is only a `cd` names its folder.
pub fn from_its_program(cmd: &str) -> String {
    let (mut s, mut folder) = (cmd.trim(), None);
    loop {
        s = s.trim_start();
        if s.starts_with('#') {
            s = s.split_once('\n').map_or("", |x| x.1);
            continue;
        }
        let first = &s[..word_end(s)];
        let rest = s[first.len()..].trim_start_matches([' ', '\t']);
        let assigns = |w: &str| w.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !k.starts_with(|c: char| c.is_ascii_digit()));
        let next = match first {
            "cd" | "sleep" | "set" => {
                let arg = &rest[..word_end(rest)];
                if first == "cd" {
                    folder = Some(arg);
                }
                past_end(&rest[arg.len()..])
            }
            "export" if assigns(rest) => Some(rest),
            // before a program, or alone
            w if assigns(w) => Some(past_end(rest).unwrap_or(rest)),
            _ => None,
        };
        match next {
            Some(n) if n.len() < s.len() => s = n,
            _ => break,
        }
    }
    match folder {
        _ if !s.trim().is_empty() && s.trim() != "…" => s.to_string(),
        Some(f) => format!("cd {}", basename(f.trim_matches(['"', '\'']))),
        None => cmd.trim().to_string(),
    }
}

/// The first line of a command that says what it does; `cat > f <<EOF` is read as "write f".
pub fn bash_summary(cmd: &str) -> String {
    let cmd = from_its_program(cmd);
    let line = cmd.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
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

fn is_program(word: &str) -> bool {
    word == "agent-status" || word.ends_with("/agent-status")
}

/// A command without its heredoc bodies.
fn without_heredocs(cmd: &str) -> String {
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
    rest.join("\n")
}

/// Whether a command runs `agent-status`, not only names it (a `grep`, a path).
fn runs_status(cmd: &str) -> bool {
    if !cmd.contains("agent-status") {
        return false;
    }
    without_heredocs(cmd).split(['\n', ';', '&', '|', '(', '`']).any(|seg| {
        let wrapper = |w: &str| {
            matches!(w, "{" | "!" | "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "time" | "env" | "exec" | "command" | "nohup" | "timeout" | "export")
                || w.starts_with('-')
                || w.starts_with(|c: char| c.is_ascii_digit())
                || w.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        };
        seg.split_whitespace().find(|w| !wrapper(w)).is_some_and(|w| is_program(['"', '\''].iter().find_map(|q| w.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(w)))
    })
}

/// A Bash command that only posts a status or opens the pane (no other work).
pub fn status_only(cmd: &str) -> bool {
    if !cmd.contains("agent-status") {
        return false;
    }
    let program = |seg: &str| is_program(seg.split_whitespace().next().unwrap_or(""));
    without_heredocs(cmd)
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
        // Claude Code reads what these print as an answer to the prompt: they print nothing
        "PermissionRequest" => asks_leave(store, session, agent, payload, ctx.now),
        "Notification" => notified(store, session, payload, &meta, ctx.now),
        "PostToolUse" | "PostToolUseFailure" => return post_tool(session, agent, payload, &meta, ctx, event),
        "SubagentStart" => {
            let mut data = obj(&[("agent_type", json!(s(payload, "agent_type")))]);
            if let Some(l) = subagent_label(s(payload, "transcript_path"), None, agent) {
                data.insert("label".into(), json!(l));
            }
            let _ = store.append(session, agent, "agent_start", Value::Object(data), Some(ctx.now));
        }
        "SubagentStop" => {
            // the user's words that it has not read: once its report is out, nothing said
            // here reaches it, so they go to the main agent to pass on
            let name = || crate::model::Session::from_log(session, store.events_path(session).unwrap_or_default()).0.agents.get(agent).map_or(agent.to_string(), |a| a.display_name());
            crate::inbox::pass_on(store, session, agent, name, ctx.now);
            crate::refresh::forget(store, session, agent);
            let mut data = Map::new();
            if let Some(l) = subagent_label(s(payload, "transcript_path"), s(payload, "agent_transcript_path"), agent) {
                data.insert("label".into(), json!(l));
            }
            // its report's first line: the result the pane shows
            if let Some(r) = s(payload, "last_assistant_message").and_then(crate::fresh::first_line) {
                data.insert("result".into(), json!(r));
                data.insert("report".into(), json!(whole(s(payload, "last_assistant_message").unwrap_or(""))));
            }
            let _ = store.append(session, agent, "agent_stop", Value::Object(data), Some(ctx.now));
        }
        "Stop" => {
            if let Some(said) = from_the_pane(store, session, agent, false, ctx.now) {
                return Some(added(event, &said));
            }
            let _ = store.append(session, agent, "turn_end", json!({}), Some(ctx.now));
            // asked while the turn ran, and no step came to deliver it
            if !payload.get("stop_hook_active").and_then(Value::as_bool).unwrap_or(false)
                && let Some(ask) = pending_ask(store, session, agent, &meta, ctx.now)
            {
                return Some(json!({"decision": "block", "reason": ask}));
            }
            return hold(session, agent, payload, ctx).map(|reason| json!({"decision": "block", "reason": reason}));
        }
        "UserPromptSubmit" => {
            let data = if s(payload, "prompt").is_some_and(not_the_user) { json!({"auto": true}) } else { json!({}) };
            let _ = store.append(session, agent, "prompt", data, Some(ctx.now));
            return from_the_pane(store, session, agent, false, ctx.now)
                .or_else(|| pending_ask(store, session, agent, &meta, ctx.now).map(str::to_string))
                .or_else(|| drift_request(session, agent, &meta, ctx, crate::drift::Moment::Prompt))
                .map(|text| added(event, &text));
        }
        "CwdChanged" => return watch(store, session, event),
        "SessionStart" => {
            if matches!(s(payload, "source"), Some("clear") | Some("resume")) {
                link_previous(store, session, ctx);
            }
            prune_daily(store, ctx.now, session);
            // the 10-minute reminder's keys, from before drift requests replaced it
            let mut fields = obj(&[("ask_watch", json!(true))]);
            for k in meta.keys().filter(|k| k.starts_with("last_nudge_")) {
                fields.insert(k.clone(), Value::Null);
            }
            let _ = store.update_meta(session, fields);
            return watch(store, session, event);
        }
        _ => {}
    }
    None
}

/// How much of a command the log keeps, to know it among the processes.
const CMD_CHARS: usize = 160;

/// A prompt for a tool call came up.
fn asks_leave(store: &Store, session: &str, agent: &str, payload: &Value, now: f64) {
    // there Claude Code answers no by itself
    if s(payload, "permission_mode") == Some("dontAsk") {
        return;
    }
    let tool = s(payload, "tool_name").unwrap_or("tool");
    let input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
    let mut data = obj(&[("tool", json!(tool)), ("summary", json!(tool_summary(tool, &input, &Value::Null).0))]);
    if let Some(qs) = input.get("questions").and_then(Value::as_array)
        && let Some(q) = qs.first().and_then(|q| s(q, "question"))
    {
        let more = if qs.len() > 1 { format!(" (+{} more)", qs.len() - 1) } else { String::new() };
        data.insert("question".into(), json!(cap(first_line(q)) + &more));
    }
    if tool == "Bash" && let Some(cmd) = s(&input, "command") {
        data.insert("cmd".into(), json!(cmd.chars().take(CMD_CHARS).collect::<String>()));
    }
    if let Some(len) = s(payload, "transcript_path").and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()) {
        data.insert("at".into(), json!(len));
    }
    let _ = store.append(session, agent, "waiting", Value::Object(data), Some(now));
}

/// A prompt has stood for some seconds. The hook above told of most; of a command's request
/// for the network, and of an MCP server's form, only this does.
fn notified(store: &Store, session: &str, payload: &Value, meta: &Map<String, Value>, now: f64) {
    if !matches!(s(payload, "notification_type"), Some("permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog")) {
        return;
    }
    let Some(log) = store.events_path(session) else { return };
    let (at, _) = crate::model::Session::from_log(session, log);
    if !crate::prompts::up(&at, &crate::prompts::answered(store, &at, meta), now).is_empty() {
        return;
    }
    let text = s(payload, "message").filter(|m| !m.trim().is_empty()).unwrap_or("Claude needs your permission");
    let _ = store.append(session, "main", "waiting", json!({"summary": cap(first_line(text))}), Some(now));
}

/// A prompt Claude Code sent by itself: a helper's finished notice, or the pane's request.
fn not_the_user(prompt: &str) -> bool {
    let head: String = prompt.trim_start().chars().take(200).collect();
    head.starts_with("<task-notification>") || head.contains("agent-status (a request")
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
    if !meta.contains_key("hears") {
        missing.insert("hears".into(), json!(true));
    }
    if missing.is_empty() { meta } else { store.update_meta(session, missing).unwrap_or(meta) }
}

fn pre_tool(session: &str, agent: &str, payload: &Value) -> Option<Value> {
    if s(payload, "tool_name")? != "Bash" {
        return None;
    }
    let input = payload.get("tool_input")?.as_object()?;
    let cmd = input.get("command")?.as_str()?;
    // only what needs it: a call whose input a hook changes is refused in auto mode
    if !runs_status(cmd) {
        return None;
    }
    let mut new = input.clone();
    new.insert("command".into(), json!(format!("export AGENT_STATUS_SESSION={session} AGENT_STATUS_AGENT={agent};\n{cmd}")));
    Some(json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "updatedInput": new}}))
}

fn post_tool(session: &str, agent: &str, payload: &Value, meta: &Map<String, Value>, ctx: &Ctx, event: &str) -> Option<Value> {
    let failed = event == "PostToolUseFailure";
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
            let _ = store.append(session, agent, "agent_result", json!({"text": r, "report": whole(s(&input, "message").unwrap_or(""))}), Some(ctx.now));
        }
    } else if tool != "SubagentHandback" && !own {
        let (summary, ok) = tool_summary(tool, &input, &response);
        let mut data = obj(&[("tool", json!(tool)), ("summary", json!(summary)), ("ok", json!(ok && !failed))]);
        if let Some(id) = s(payload, "tool_use_id") {
            data.insert("id".into(), json!(id));
        }
        // when it began, for a call whose start isn't in the log
        if let Some(ms) = payload.get("duration_ms").and_then(Value::as_f64).filter(|ms| *ms >= 1000.0) {
            data.insert("took".into(), json!((ms / 100.0).round() / 10.0));
        }
        if failed && let Some(err) = s(payload, "error") {
            data.insert("error".into(), json!(err.chars().take(400).collect::<String>()));
        }
        let _ = store.append(session, agent, "command", Value::Object(data), Some(ctx.now));
        // What it made for the user: a page, a file sent, a document, a commit on main.
        if ok && !failed {
            let cwd = s(payload, "cwd");
            let took = payload.get("duration_ms").and_then(Value::as_f64).map(|ms| ms / 1000.0);
            for a in crate::artifacts::from_tool(tool, &input, &response, took, cwd, &crate::artifacts::run_git) {
                let _ = store.append(session, agent, "artifact", a, Some(ctx.now));
            }
        }
        // A helper launched in the background: its id, its description and who started it.
        if (tool == "Agent" || tool == "Task")
            && let (Some(id), Some(desc)) = (s(&response, "agentId"), s(&input, "description"))
            && safe_name(id)
        {
            let task = whole(s(&input, "prompt").unwrap_or(""));
            let _ = store.append(session, id, "agent_label", json!({"label": desc, "parent": agent, "task": task}), Some(ctx.now));
        }
    }
    // handing back ends a helper's run: a note given with that call is never read
    let said = (tool != "SubagentHandback").then(|| from_the_pane(store, session, agent, false, ctx.now)).flatten();
    said.or_else(|| pending_ask(store, session, agent, meta, ctx.now).map(str::to_string))
        .or_else(|| drift_request(session, agent, meta, ctx, crate::drift::Moment::Step))
        .map(|text| added(event, &text))
}

/// What the user sent this agent from the pane: their words, then `r`'s request for its
/// status. `woke`: it starts a turn.
fn from_the_pane(store: &Store, session: &str, agent: &str, woke: bool, now: f64) -> Option<String> {
    let said = [crate::inbox::take(store, session, agent, now), crate::refresh::take(store, session, agent, woke, now)];
    said.into_iter().flatten().reduce(|a, b| format!("{a}\n\n{b}"))
}

/// The one drift request for this agent, when the pane is open and it is due: after a
/// step at most every `DRIFT_CHECK_EVERY` s and one per `DRIFT_EVERY` s; on a prompt, the
/// user's reply to an open ask.
fn drift_request(session: &str, agent: &str, meta: &Map<String, Value>, ctx: &Ctx, at: crate::drift::Moment) -> Option<String> {
    let store = ctx.store;
    if !store.view_alive(session, 10.0) {
        return None;
    }
    let recent = |k: &str, within: f64| meta.get(&format!("{k}_{agent}")).and_then(Value::as_f64).is_some_and(|t| ctx.now - t < within);
    if at == crate::drift::Moment::Step && (recent("drift_at", DRIFT_EVERY) || recent("drift_checked", DRIFT_CHECK_EVERY)) {
        return None;
    }
    if at == crate::drift::Moment::Step {
        let _ = store.update_meta(session, obj(&[(&format!("drift_checked_{agent}"), json!(ctx.now))]));
    }
    let (s, _) = crate::model::Session::from_log(session, store.events_path(session)?);
    let r = crate::drift::detect(&s, agent, ctx.now, at)?;
    let _ = store.update_meta(session, obj(&[(&format!("drift_at_{agent}"), json!(ctx.now))]));
    Some(r.text)
}

/// At the main agent's turn end, while the pane is open: what to hold it one more step
/// with, by the `turn_end:` setting. Never a turn already held (`stop_hook_active`).
fn hold(session: &str, agent: &str, payload: &Value, ctx: &Ctx) -> Option<String> {
    use crate::show::TurnEnd;
    let store = ctx.store;
    if agent != "main" || payload.get("stop_hook_active").and_then(Value::as_bool).unwrap_or(false) || !store.view_alive(session, 10.0) {
        return None;
    }
    let pref = crate::show::turn_end_pref(ctx.env);
    if pref == TurnEnd::Never {
        return None;
    }
    let (s, _) = crate::model::Session::from_log(session, store.events_path(session)?);
    // one that `r` started was for the post it has just made
    if s.ran_for_status() || !store.claim(session, "held_at", ctx.now, HOLD_CLAIM) {
        return None;
    }
    match crate::drift::detect(&s, agent, ctx.now, crate::drift::Moment::TurnEnd) {
        Some(r) => {
            let _ = store.update_meta(session, obj(&[("drift_at_main", json!(ctx.now))]));
            Some(r.text)
        }
        None if pref == TurnEnd::EveryTurn => Some(crate::drift::turn_end_text(&s, ctx.now)),
        None => None,
    }
}

/// What the session is told when the user opens the pane for it.
pub const ASK: &str = "agent-status (a request, not an error): the user opened the status pane beside this session (their tmux key) and wants to follow your work there. This was sent by the agent-status tool, not typed by the user. Use the agent-status skill: post a full status now (goal, doing, why, next, state; plan and progress if they apply) with `agent-status <<'STATUS'`, then keep it current as the skill says. The pane is already open, so skip `agent-status open`. Reply in chat with one line at most.";

/// The file `open` writes to wake the session: its `FileChanged` hook watches it.
pub fn ask_file(store: &Store, session: &str) -> Option<std::path::PathBuf> {
    store.dir(session).map(|d| d.join("ask"))
}

/// Wake the session, if it is idle and watches its ask file. Whether it does.
pub fn ring(store: &Store, session: &str, now: f64) -> bool {
    store.read_meta(session).get("ask_watch").and_then(Value::as_bool).unwrap_or(false)
        && ask_file(store, session).is_some_and(|f| std::fs::write(f, format!("{now}\n")).is_ok())
}

/// How long the main agent is quiet before the pane rings again.
pub const RING_AGAIN: f64 = 20.0;

/// Ring again for what the main agent has not taken: a wake during a turn is declined, and
/// a turn that was interrupted has neither a next step nor an end to bring it.
pub fn ring_again(store: &Store, s: &crate::model::Session, now: f64) -> bool {
    let quiet = s.main().last_activity.is_none_or(|t| now - t > RING_AGAIN);
    quiet && crate::inbox::waits(store, &s.id, crate::model::MAIN) && !store.ended(&s.id) && ring(store, &s.id, now)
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
/// `open` or a message from the pane wrote its ask file.
pub fn wake(payload: &Value, ctx: &Ctx) -> Option<String> {
    let session = s(payload, "session_id").filter(|x| safe_name(x))?;
    let path = std::path::Path::new(s(payload, "file_path")?);
    let ours = path.file_name().is_some_and(|n| n == "ask")
        && path.parent().and_then(|d| d.file_name()).is_some_and(|n| n == session);
    if !ours || s(payload, "event") == Some("unlink") {
        return None;
    }
    // mid-turn a wake reads as an error: the turn's next step, or its end, brings the ask
    if turn_running(ctx.store, session, ctx.now) {
        return None;
    }
    // no view_alive check: the view may still be starting
    from_the_pane(ctx.store, session, crate::model::MAIN, true, ctx.now).or_else(|| claim_ask(ctx.store, session, ctx.now).map(str::to_string))
}

/// The main agent is in a turn and did something lately. An interrupted turn logs no end,
/// so one gone quiet counts as over.
fn turn_running(store: &Store, session: &str, now: f64) -> bool {
    let Some(path) = store.events_path(session) else { return false };
    let (s, _) = crate::model::Session::from_log(session, path);
    let last = [s.last_prompt, s.last_wake, s.main().last_activity].into_iter().flatten().reduce(f64::max);
    !s.idle() && last.is_some_and(|t| now - t < TURN_QUIET)
}

/// Take the pending ask, so it is delivered once.
fn claim_ask(store: &Store, session: &str, now: f64) -> Option<&'static str> {
    if !store.read_meta(session).get("ask_pending").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let _ = store.update_meta(session, obj(&[("ask_pending", Value::Null), ("drift_at_main", json!(now))]));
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

    fn ctx_of(t: &T, event: &str, now: f64, extra: Value, env: &dyn Fn(&str) -> Option<String>) -> Option<Value> {
        let mut p = json!({"session_id": "s1", "cwd": "/p", "transcript_path": "/p/s1.jsonl", "hook_event_name": event});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        handle(event, &p, &Ctx { store: &t.store, env, now })
    }
    fn post(t: &T, now: f64, text: &str) {
        t.store.append("s1", "main", "status", serde_json::to_value(crate::format::parse(text)).unwrap(), Some(now)).unwrap();
    }
    fn context(out: Option<Value>) -> Option<String> {
        out.and_then(|o| o["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string))
    }
    /// A helper finished and its item is still doing: the drift a step delivers.
    fn finished_helper(t: &T, now: f64) {
        run(t, "UserPromptSubmit", now - 100.0, json!({}));
        post(t, now - 90.0, "plan:\n- [>] Search\ndoing: d");
        run(t, "SubagentStart", now - 80.0, json!({"agent_id": "a1"}));
        t.store.append("s1", "a1", "agent_label", json!({"label": "search lane"}), Some(now - 80.0)).unwrap();
        run(t, "SubagentStop", now - 60.0, json!({"agent_id": "a1", "last_assistant_message": "5 tests pass"}));
    }

    #[test]
    fn step_delivers_drift_once_per_3_min() {
        let t = t();
        let now = crate::store::now();
        finished_helper(&t, now);
        t.store.touch_heartbeat("s1");
        let text = context(run(&t, "PostToolUse", now, bash("ls"))).expect("a request");
        // its age is "59s" or "1m" by where the clock's fraction falls: say only that it finished
        assert!(text.contains("'search lane' finished ") && text.contains("('5 tests pass')") && text.contains("done: Search"), "{text}");
        assert!(run(&t, "PostToolUse", now + 40.0, bash("ls")).is_none(), "one per 3 min");
        assert!(context(run(&t, "PostToolUse", now + 200.0, bash("ls"))).is_some(), "still drifting after 3 min");
        post(&t, now + 210.0, "done: Search");
        assert!(run(&t, "PostToolUse", now + 400.0, bash("ls")).is_none(), "answered");
    }

    #[test]
    fn checks_at_most_every_30s() {
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        run(&t, "UserPromptSubmit", now - 100.0, json!({}));
        post(&t, now - 90.0, "plan:\n- [>] Search\ndoing: d");
        assert!(run(&t, "PostToolUse", now, bash("ls")).is_none());
        // a helper finishes right after the check: the next check waits its 30 s
        run(&t, "SubagentStart", now + 1.0, json!({"agent_id": "a1"}));
        t.store.append("s1", "a1", "agent_label", json!({"label": "search lane"}), Some(now + 1.0)).unwrap();
        run(&t, "SubagentStop", now + 2.0, json!({"agent_id": "a1"}));
        assert!(run(&t, "PostToolUse", now + 10.0, bash("ls")).is_none());
        assert!(context(run(&t, "PostToolUse", now + 31.0, bash("ls"))).is_some());
    }

    #[test]
    fn no_view_no_hold_no_request() {
        let t = t();
        let now = crate::store::now();
        finished_helper(&t, now);
        assert!(run(&t, "PostToolUse", now, bash("ls")).is_none());
        assert!(run(&t, "UserPromptSubmit", now + 1.0, json!({})).is_none());
        assert!(run(&t, "Stop", now + 2.0, json!({"stop_hook_active": false})).is_none());
    }

    #[test]
    fn hold_every_turn_by_default() {
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        run(&t, "UserPromptSubmit", now - 10.0, json!({}));
        post(&t, now - 5.0, "doing: Fixing X\nstate: done");
        let out = run(&t, "Stop", now, json!({"stop_hook_active": false})).unwrap();
        assert_eq!(out["decision"], "block");
        let reason = out["reason"].as_str().unwrap();
        assert!(reason.contains("doing: Fixing X") && reason.ends_with(crate::drift::HOLD_DONE), "{reason}");
        // the turn_end event is still logged
        assert_eq!(t.store.read_events("s1").last().unwrap().kind, "turn_end");
    }

    #[test]
    fn hold_once_per_turn() {
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        run(&t, "UserPromptSubmit", now - 10.0, json!({}));
        post(&t, now - 5.0, "doing: x");
        assert!(run(&t, "Stop", now, json!({"stop_hook_active": false})).is_some());
        // the step it was held for ends: Claude says the hook is active
        assert!(run(&t, "Stop", now + 5.0, json!({"stop_hook_active": true})).is_none());
        // two Stop hooks of one turn end (hooks of one event run at once)
        assert!(run(&t, "Stop", now + 1.0, json!({"stop_hook_active": false})).is_none());
        // a new turn is held again
        run(&t, "UserPromptSubmit", now + 20.0, json!({}));
        assert!(run(&t, "Stop", now + 30.0, json!({"stop_hook_active": false})).is_some());
        // a helper's stop is never held
        assert!(run(&t, "Stop", now + 60.0, json!({"agent_id": "a1"})).is_none());
    }

    #[test]
    fn on_drift_holds_only_on_drift_and_never_never_holds() {
        let d = tempfile::tempdir().unwrap();
        let prefs = d.path().join("layout");
        let p = prefs.to_string_lossy().to_string();
        let env = move |k: &str| (k == "AGENT_STATUS_PREFS").then(|| p.clone());
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        run(&t, "UserPromptSubmit", now - 10.0, json!({}));
        post(&t, now - 5.0, "doing: x\nstate: done");
        std::fs::write(&prefs, "hide: notes\nturn_end: on-drift\n").unwrap();
        assert!(ctx_of(&t, "Stop", now, json!({}), &env).is_none(), "nothing drifts");
        finished_helper(&t, now + 200.0);
        let out = ctx_of(&t, "Stop", now + 200.0, json!({}), &env).unwrap();
        assert!(out["reason"].as_str().unwrap().contains("'search lane' finished"), "{out}");
        std::fs::write(&prefs, "turn_end: never\n").unwrap();
        assert!(ctx_of(&t, "Stop", now + 300.0, json!({}), &env).is_none());
    }

    #[test]
    fn bad_prefs_default_every_turn() {
        let d = tempfile::tempdir().unwrap();
        let prefs = d.path().join("layout");
        std::fs::write(&prefs, "turn_end: sometimes\n\u{0}garbage").unwrap();
        let p = prefs.to_string_lossy().to_string();
        assert_eq!(crate::show::turn_end_pref(&move |k: &str| (k == "AGENT_STATUS_PREFS").then(|| p.clone())), crate::show::TurnEnd::EveryTurn);
        assert_eq!(crate::show::turn_end_pref(&|_: &str| Some("/nonexistent/x".into())), crate::show::TurnEnd::EveryTurn);
    }

    #[test]
    fn prompt_delivers_ask_answered() {
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        post(&t, now - 30.0, "ask: Merge now? | guess: yes");
        let text = context(run(&t, "UserPromptSubmit", now, json!({}))).expect("a request");
        assert!(text.contains("'Merge now?'") && text.contains("ask: -"), "{text}");
    }

    #[test]
    fn pending_ask_still_wins() {
        let t = t();
        let now = crate::store::now();
        finished_helper(&t, now);
        t.store.touch_heartbeat("s1");
        t.store.update_meta("s1", obj(&[("ask_pending", json!(true))])).unwrap();
        assert_eq!(context(run(&t, "PostToolUse", now, bash("ls"))).as_deref(), Some(ASK));
        // and the drift waits its 3 minutes after it
        assert!(run(&t, "PostToolUse", now + 60.0, bash("ls")).is_none());
        assert!(context(run(&t, "PostToolUse", now + 200.0, bash("ls"))).is_some());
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
        // and nothing else is asked right after it
        assert!(run(&t, "PostToolUse", now + 1.0, bash("ls")).is_none());
        // on a prompt, with that event's name
        t.store.update_meta("s1", obj(&[("ask_pending", json!(true))])).unwrap();
        let out = run(&t, "UserPromptSubmit", now + 2.0, json!({})).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "UserPromptSubmit");
        assert!(run(&t, "UserPromptSubmit", now + 3.0, json!({})).is_none());
    }

    #[test]
    fn session_start_drops_the_old_reminders_keys() {
        let t = t();
        t.store.update_meta("s1", obj(&[("last_nudge_main", json!(1.0)), ("last_nudge_a1", json!(2.0)), ("last_post_main", json!(3.0))])).unwrap();
        run(&t, "SessionStart", 5.0, json!({"source": "resume"}));
        let meta = t.store.read_meta("s1");
        assert!(!meta.keys().any(|k| k.starts_with("last_nudge_")), "{meta:?}");
        assert_eq!(meta["last_post_main"], 3.0);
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
        assert_eq!(wake(&payload(&file, "change"), &ctx).as_deref(), Some(ASK));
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

    #[test]
    fn only_a_command_that_runs_it_is_rewritten() {
        for c in ["agent-status show", "cd /p && agent-status <<'S'\ndoing: x\nS", "X=1 /nix/store/h/bin/agent-status show | head", "if true; then agent-status show; fi", "out=$(agent-status snapshot)", "timeout 5 agent-status show"] {
            assert!(runs_status(c), "{c}");
        }
        for c in ["grep -rn x ~/.local/state/agent-status", "cd ~/agent-status && ls", "cat <<'E'\nagent-status show\nE", "rg 'a|agent-status' src", "pgrep -f agent-status-view", "git commit -m 'fix agent-status'"] {
            assert!(!runs_status(c), "{c}");
        }
    }

    #[test]
    fn prompts_not_typed_by_the_user_are_marked() {
        let t = t();
        for (i, p) in ["<task-notification>\n<task-id>a</task-id>", &format!("Stop hook blocking error from command \"FileChanged\": {ASK}"), "what does agent-status do?"].iter().enumerate() {
            run(&t, "UserPromptSubmit", i as f64, json!({"prompt": p}));
        }
        let auto: Vec<bool> = t.store.read_events("s1").iter().map(|e| e.data.get("auto").is_some()).collect();
        assert_eq!(auto, [true, true, false]);
    }

    #[test]
    fn a_running_turn_is_not_woken_but_told() {
        let t = t();
        let now = crate::store::now();
        t.store.touch_heartbeat("s1");
        run(&t, "UserPromptSubmit", now - 4.0, json!({"prompt": "hi"}));
        let pend = || t.store.update_meta("s1", obj(&[("ask_pending", json!(true))])).unwrap();
        pend();
        let file = ask_file(&t.store, "s1").unwrap();
        let wake_at = |at: f64| wake(&json!({"session_id": "s1", "file_path": file, "event": "change"}), &Ctx { store: &t.store, env: &env, now: at });
        assert_eq!(wake_at(now), None);
        // no step came: the turn's end tells it
        let out = run(&t, "Stop", now + 1.0, json!({"stop_hook_active": false})).unwrap();
        assert_eq!(out["reason"], ASK);
        // idle: woken
        pend();
        assert_eq!(wake_at(now + 2.0).as_deref(), Some(ASK));
        // a turn that went quiet without an end was interrupted: woken
        run(&t, "UserPromptSubmit", now + 3.0, json!({"prompt": "hi"}));
        pend();
        assert_eq!(wake_at(now + 4.0 + TURN_QUIET).as_deref(), Some(ASK));
    }

    fn helper(id: &str, mut payload: Value) -> Value {
        payload["agent_id"] = json!(id);
        payload
    }
    fn send(t: &T, to: &str, text: &str, now: f64) {
        crate::inbox::send(&t.store, "s1", to, None, text, now).unwrap();
    }
    fn kinds(t: &T) -> Vec<String> {
        t.store.read_events("s1").into_iter().map(|e| format!("{}:{}", e.agent, e.kind)).collect()
    }

    /// The pane's queue: only the one it is for gets it, at its next step, once.
    #[test]
    fn a_message_reaches_the_agent_it_is_for_and_no_other() {
        let t = t();
        send(&t, "a1", "Skip YouTube, use the articles", 1.0);
        assert_eq!(context(run(&t, "PostToolUse", 2.0, bash("ls"))), None, "not the main agent");
        assert_eq!(context(run(&t, "PostToolUse", 2.0, helper("a2", bash("ls")))), None, "not another helper");
        let got = context(run(&t, "PostToolUse", 3.0, helper("a1", bash("ls")))).expect("its own next step");
        assert!(got.contains("typed in the status pane, for you alone") && got.contains("\nSkip YouTube, use the articles\n"), "{got}");
        assert_eq!(context(run(&t, "PostToolUse", 4.0, helper("a1", bash("ls")))), None, "once");
        // a step that failed delivers too; two that waited arrive together, oldest first
        send(&t, "main", "first", 5.0);
        send(&t, "main", "second", 6.0);
        let got = context(run(&t, "PostToolUseFailure", 7.0, bash("ls"))).unwrap();
        assert!(got.find("first").unwrap() < got.find("second").unwrap(), "{got}");
        let log = kinds(&t);
        assert_eq!(log.iter().filter(|k| k.contains("message")).collect::<Vec<_>>(), ["a1:message", "a1:message_read", "main:message", "main:message", "main:message_read", "main:message_read"]);
    }

    /// The last chance before the main agent stops: it reads the message and goes on, so
    /// nothing is logged as finished yet.
    #[test]
    fn a_message_that_waits_at_the_end_keeps_the_main_agent_going() {
        let t = t();
        run(&t, "UserPromptSubmit", 1.0, json!({"prompt": "go"}));
        send(&t, "main", "One more thing", 2.0);
        // even when a hook already kept it going once
        let end = |now: f64| run(&t, "Stop", now, json!({"stop_hook_active": true}));
        let out = end(3.0).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "Stop");
        assert!(context(Some(out)).unwrap().contains("One more thing"));
        assert!(!kinds(&t).contains(&"main:turn_end".to_string()), "not over yet");
        end(4.0);
        assert!(kinds(&t).contains(&"main:turn_end".to_string()));
    }

    /// Nothing reaches a helper any more once it hands its report back: that call runs its
    /// `SubagentStop`, and ends it. What it has not read goes to the main agent.
    #[test]
    fn what_a_helper_has_not_read_at_its_end_goes_to_the_main_agent() {
        let t = t();
        run(&t, "UserPromptSubmit", 1.0, json!({"prompt": "go"}));
        run(&t, "PostToolUse", 1.0, json!({"tool_name": "Agent", "tool_input": {"description": "Research tricks", "prompt": "p"}, "tool_response": {"agentId": "a1"}}));
        run(&t, "SubagentStart", 1.0, json!({"agent_id": "a1", "agent_type": "general-purpose"}));
        send(&t, "a1", "Add the cork", 2.0);
        send(&t, "a1", "And the raiz", 3.0);
        // in the order they come
        assert_eq!(run(&t, "SubagentStop", 4.0, json!({"agent_id": "a1"})), None);
        let hand_back = json!({"tool_name": "SubagentHandback", "tool_input": {"message": "All done"}});
        assert_eq!(context(run(&t, "PostToolUse", 4.1, helper("a1", hand_back))), None);
        assert!(kinds(&t).contains(&"a1:agent_stop".to_string()), "it has finished");
        // with the notice that it has finished
        let got = context(run(&t, "UserPromptSubmit", 5.0, json!({"prompt": "<task-notification>x</task-notification>"}))).unwrap();
        assert!(got.contains("agent a1 of this session, which has finished") && got.contains(": Research tricks") && got.contains("Add the cork\n---\nAnd the raiz") && got.contains("SendMessage"), "{got}");
        assert_eq!(context(run(&t, "PostToolUse", 6.0, bash("ls"))), None, "once");
        // two messages still, each where it is now
        let s = Session::from_events("s1", &t.store.read_events("s1"));
        let where_now: Vec<_> = s.messages.iter().map(|m| (m.to.as_str(), m.through_main, m.ts, m.read)).collect();
        assert_eq!(where_now, [("a1", true, 2.0, Some(5.0)), ("a1", true, 3.0, Some(5.0))]);
    }

    #[test]
    fn a_step_starts_at_its_program() {
        for (cmd, says) in [
            ("cd /a/b && cargo test", "cargo test"),
            ("cd /a/b", "cd b"),
            ("cd '/a/my b'; ls -la | head", "ls -la | head"),
            ("cd /p; C=/tmp/x/y\nmagick $C/a.png b.png", "magick $C/a.png b.png"),
            ("S=$(date +%s; echo x) N=\"a b\"; sleep 20; bash r.sh", "bash r.sh"),
            ("RUST_LOG=debug cargo run", "cargo run"),
            ("export A=1 B=2; make", "make"),
            ("# wait for it\nsleep 5 && tail log", "tail log"),
            ("cd /p || exit 1; make all", "make all"),
            ("set -e\ncd /p\n./go", "./go"),
            ("X=1", "X=1"),
            ("sleep 30", "sleep 30"),
            ("cdrecord x", "cdrecord x"),
            ("Set a=b in the settings", "Set a=b in the settings"),
            ("cd /home/me/long/folder;…", "cd folder"),
        ] {
            assert_eq!(bash_summary(cmd), says, "{cmd}");
            assert_eq!(bash_summary(says), says, "said again it stays");
        }
        assert_eq!(bash_summary("cd /w && cat > notes.md <<'E'\nx\nE"), "write notes.md");
        assert_eq!(bash_summary("cd /w\nagent-status <<'S'\ndoing: x\nS"), "post status");
    }

    /// Recorded from Claude Code 2.1.357: a helper's call that needs a yes. What a hook prints
    /// for it would be taken as the answer.
    #[test]
    fn a_prompt_is_logged_and_never_answered() {
        let t = t();
        let ask = json!({"permission_mode": "default", "agent_id": "a14c", "agent_type": "general-purpose", "tool_name": "Bash", "tool_input": {"command": "touch a.txt && sleep 12", "description": "Touch a file"}});
        assert_eq!(run(&t, "PermissionRequest", 1.0, ask.clone()), None);
        let questions = json!([{"question": "Which fruit?", "header": "Fruit", "options": []}, {"question": "Which size?"}]);
        assert_eq!(run(&t, "PermissionRequest", 2.0, json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": questions}})), None);
        let mut never = ask;
        never["permission_mode"] = json!("dontAsk");
        assert_eq!(run(&t, "PermissionRequest", 3.0, never), None);
        let e = t.store.read_events("s1");
        assert_eq!(e.len(), 2, "there the answer is always no");
        assert_eq!((e[0].kind.as_str(), e[0].agent.as_str()), ("waiting", "a14c"));
        assert_eq!(e[0].data, json!({"tool": "Bash", "summary": "Touch a file", "cmd": "touch a.txt && sleep 12"}));
        assert_eq!((e[1].agent.as_str(), &e[1].data["question"]), ("main", &json!("Which fruit? (+1 more)")));
    }

    #[test]
    fn a_notification_tells_of_what_no_hook_did() {
        let t = t();
        let note = |now: f64, kind: &str| run(&t, "Notification", now, json!({"message": "Claude needs your permission", "notification_type": kind}));
        assert_eq!(note(1.0, "idle_prompt"), None);
        assert_eq!(t.store.read_events("s1").len(), 0);
        run(&t, "PermissionRequest", 2.0, bash("make"));
        assert_eq!(note(8.0, "permission_prompt"), None);
        assert_eq!(t.store.read_events("s1").len(), 1, "the same prompt");
        run(&t, "PostToolUse", 9.0, bash("make"));
        note(20.0, "permission_prompt");
        let last = t.store.read_events("s1").pop().unwrap();
        assert_eq!((last.kind.as_str(), &last.data["summary"]), ("waiting", &json!("Claude needs your permission")));
    }

    /// The pane has to know whether there is anybody to hand things over.
    #[test]
    fn a_session_whose_hooks_run_can_be_reached() {
        let t = t();
        assert!(!t.store.hears("s1"));
        run(&t, "PostToolUse", 1.0, bash("ls"));
        assert!(t.store.hears("s1"));
    }

    #[test]
    fn a_message_wakes_an_idle_main_agent() {
        let t = t();
        let now = crate::store::now();
        let file = ask_file(&t.store, "s1").unwrap();
        let wake_at = |at: f64| wake(&json!({"session_id": "s1", "file_path": file, "event": "change"}), &Ctx { store: &t.store, env: &env, now: at });
        run(&t, "UserPromptSubmit", now - 9.0, json!({"prompt": "hi"}));
        send(&t, "main", "Use the smaller clips", now - 8.0);
        assert_eq!(wake_at(now - 8.0), None, "in a turn: its next step brings it");
        assert!(context(run(&t, "PostToolUse", now - 7.0, bash("ls"))).unwrap().contains("smaller clips"));
        run(&t, "Stop", now - 6.0, json!({"stop_hook_active": true}));
        send(&t, "main", "And keep the names", now);
        assert!(wake_at(now).unwrap().contains("And keep the names"));
        assert_eq!(wake_at(now + 1.0), None);
        // sent while no hook ran: with the user's next words
        send(&t, "main", "Third", now + 2.0);
        assert!(context(run(&t, "UserPromptSubmit", now + 3.0, json!({"prompt": "hi"}))).unwrap().contains("Third"));
    }

    /// A finished helper runs no hooks. The main agent is told whom it is for and how to
    /// pass it on, and nothing says that the helper has it.
    #[test]
    fn a_message_for_a_finished_helper_goes_through_the_main_agent() {
        let t = t();
        let to = crate::inbox::Helper { id: "a1".into(), name: "Research backward tricks".into() };
        crate::inbox::send(&t.store, "s1", "main", Some(to), "Add the cork", 1.0).unwrap();
        let got = context(run(&t, "PostToolUse", 2.0, bash("ls"))).unwrap();
        assert!(got.contains(": Research backward tricks") && got.contains("finished") && got.contains("SendMessage (to: a1)") && got.contains("\nAdd the cork\n"), "{got}");
        assert!(!got.contains("for you"), "{got}");
    }

    /// A turn under way with two helpers at work, and `r` pressed at 100.
    fn pressed_r() -> T {
        let t = t();
        run(&t, "UserPromptSubmit", 1.0, json!({"prompt": "go"}));
        for id in ["a1", "a2"] {
            run(&t, "SubagentStart", 1.0, json!({"agent_id": id, "agent_type": "general-purpose"}));
        }
        let s = Session::from_events("s1", &t.store.read_events("s1"));
        assert_eq!(crate::refresh::press(&t.store, &s, None, 100.0), Ok(3));
        t
    }

    #[test]
    fn r_reaches_every_agent_at_work_once() {
        let t = pressed_r();
        for id in ["main", "a1", "a2"] {
            let step = |now| context(run(&t, "PostToolUse", now, helper(id, bash("ls"))));
            assert!(step(101.0).unwrap_or_else(|| panic!("{id} heard nothing")).contains("pressed r"));
            assert_eq!(step(102.0), None, "{id}: once");
            // the pane has just asked: its own request about a stale line can wait
            assert_eq!(t.store.read_meta("s1")[&format!("drift_at_{id}")], 101.0);
        }
        // the user's own words come first
        let t = pressed_r();
        send(&t, "a1", "Skip the tests", 101.0);
        let got = context(run(&t, "PostToolUse", 102.0, helper("a1", bash("ls")))).unwrap();
        assert!(got.find("Skip the tests").unwrap() < got.find("pressed r").unwrap(), "{got}");
    }

    /// A helper's last words are its report: held for a status, it would end on another.
    #[test]
    fn r_holds_no_helper_that_ends_but_the_main_agents_turn() {
        let t = pressed_r();
        let hand_back = json!({"tool_name": "SubagentHandback", "tool_input": {"message": "All done"}});
        assert_eq!(context(run(&t, "PostToolUse", 101.0, helper("a1", hand_back))), None);
        for id in ["a1", "a2"] {
            assert_eq!(run(&t, "SubagentStop", 102.0, json!({"agent_id": id})), None);
            assert!(kinds(&t).contains(&format!("{id}:agent_stop")));
            assert_eq!(context(run(&t, "PostToolUse", 103.0, helper(id, bash("ls")))), None, "nothing is left for it");
        }
        // even when a hook already kept it going once
        let end = |now: f64| run(&t, "Stop", now, json!({"stop_hook_active": true}));
        assert!(context(end(104.0)).unwrap().contains("pressed r"));
        assert!(!kinds(&t).contains(&"main:turn_end".to_string()), "not over yet");
        assert_eq!(end(105.0), None);
        assert!(kinds(&t).contains(&"main:turn_end".to_string()));
    }

    /// The post it asks for is the one answer: the turn that `r` started is not held for
    /// another.
    #[test]
    fn a_turn_that_r_started_ends_with_its_post() {
        let now = crate::store::now();
        let woken = || {
            let t = t();
            let file = ask_file(&t.store, "s1").unwrap();
            run(&t, "UserPromptSubmit", now - 90.0, json!({"prompt": "hi"}));
            run(&t, "Stop", now - 80.0, json!({"stop_hook_active": true}));
            let s = Session::from_events("s1", &t.store.read_events("s1"));
            assert_eq!(crate::refresh::press(&t.store, &s, None, now), Ok(1));
            let said = wake(&json!({"session_id": "s1", "file_path": file, "event": "change"}), &Ctx { store: &t.store, env: &env, now: now + 0.5 }).unwrap();
            run(&t, "UserPromptSubmit", now + 0.6, json!({"prompt": said}));
            t.store.touch_heartbeat("s1");
            t
        };
        let post = |t: &T, at: f64| {
            t.store.append("s1", "main", "status", json!({"set": {"goal": "g", "doing": "still x"}}), Some(at)).unwrap();
            t.store.update_meta("s1", obj(&[("last_post_main", json!(at))])).unwrap();
        };
        let end = |t: &T, at: f64| run(t, "Stop", at, json!({}));
        let t = woken();
        post(&t, now + 2.0);
        assert_eq!(end(&t, now + 3.0), None);
        // the next turn is held as ever
        run(&t, "UserPromptSubmit", now + 10.0, json!({"prompt": "go on"}));
        assert!(end(&t, now + 20.0).is_some());
        // so is one that has not posted, and one the user has joined
        assert!(end(&woken(), now + 3.0).is_some());
        let t = woken();
        run(&t, "UserPromptSubmit", now + 1.0, json!({"prompt": "and fix the tests"}));
        post(&t, now + 2.0);
        assert!(end(&t, now + 300.0).is_some());
    }

    #[test]
    fn r_wakes_an_idle_main_agent() {
        let t = t();
        let now = crate::store::now();
        let file = ask_file(&t.store, "s1").unwrap();
        run(&t, "UserPromptSubmit", now - 90.0, json!({"prompt": "hi"}));
        run(&t, "Stop", now - 80.0, json!({"stop_hook_active": true}));
        let press = |at: f64| crate::refresh::press(&t.store, &Session::from_events("s1", &t.store.read_events("s1")), None, at);
        let wake_at = |at: f64| wake(&json!({"session_id": "s1", "file_path": file, "event": "change"}), &Ctx { store: &t.store, env: &env, now: at });
        assert_eq!(press(now), Ok(1));
        assert!(wake_at(now + 0.5).unwrap().contains("reply with only: Status posted."));
        assert_eq!(wake_at(now + 1.0), None);
        // or with the user's next words, when nothing woke it
        post(&t, now + 2.0, "doing: d");
        assert_eq!(press(now + 60.0), Ok(1));
        assert!(context(run(&t, "UserPromptSubmit", now + 61.0, json!({"prompt": "hi"}))).unwrap().contains("pressed r"));
    }

    /// An interrupted turn logs no end, so the wake that came in it was declined: the pane
    /// rings again once the main agent has been quiet a while.
    #[test]
    fn what_waits_for_a_quiet_main_agent_rings_again() {
        let t = t();
        let now = crate::store::now();
        let file = ask_file(&t.store, "s1").unwrap();
        let session = || Session::from_events("s1", &t.store.read_events("s1"));
        run(&t, "SessionStart", now - 300.0, json!({"source": "startup"}));
        run(&t, "UserPromptSubmit", now - 130.0, json!({"prompt": "hi"}));
        run(&t, "PostToolUse", now - 125.0, bash("ls"));
        assert!(!ring_again(&t.store, &session(), now), "nothing waits");
        crate::refresh::press(&t.store, &session(), None, now - 124.0).unwrap();
        let wake_at = |at: f64| wake(&json!({"session_id": "s1", "file_path": file, "event": "change"}), &Ctx { store: &t.store, env: &env, now: at });
        assert_eq!(wake_at(now - 123.9), None);
        std::fs::write(&file, "").unwrap();
        assert!(!ring_again(&t.store, &session(), now - 120.0), "its next step may bring it");
        assert!(ring_again(&t.store, &session(), now));
        assert!(!std::fs::read_to_string(&file).unwrap().is_empty());
        assert!(wake_at(now).unwrap().contains("pressed r"));
        assert!(!ring_again(&t.store, &session(), now + 60.0), "it has it");
    }

    /// What an agent's page shows of a helper: its task and its report, whole.
    #[test]
    fn a_helpers_task_and_whole_report_are_kept() {
        let t = t();
        let long = format!("## Report\n\n**10 bugs found**\n{}", "x".repeat(REPORT_MAX));
        run(&t, "PostToolUse", 1.0, json!({"tool_name": "Agent", "tool_input": {"description": "bug hunt", "prompt": "Find the bugs.\nReport each."}, "tool_response": {"agentId": "a1"}}));
        run(&t, "PostToolUse", 2.0, json!({"agent_id": "a1", "tool_name": "SubagentHandback", "tool_input": {"message": long}}));
        run(&t, "SubagentStop", 3.0, json!({"agent_id": "a1", "last_assistant_message": "Handed back."}));
        run(&t, "PostToolUse", 4.0, json!({"tool_name": "Agent", "tool_input": {"description": "count", "prompt": "Count."}, "tool_response": {"agentId": "a2"}}));
        run(&t, "SubagentStop", 5.0, json!({"agent_id": "a2", "last_assistant_message": "Seven.\nAll in lib.rs"}));
        let s = Session::from_events("s1", &t.store.read_events("s1"));
        let (a1, a2) = (&s.agents["a1"], &s.agents["a2"]);
        assert_eq!(a1.task.as_deref(), Some("Find the bugs.\nReport each."));
        let report = a1.report.as_deref().unwrap();
        assert!(report.starts_with("## Report\n\n**10 bugs found**\n") && report.ends_with("x…") && report.chars().count() == REPORT_MAX, "{}", report.chars().count());
        assert_eq!(a1.result.as_deref(), Some("10 bugs found"));
        assert_eq!(a2.report.as_deref(), Some("Seven.\nAll in lib.rs"));
    }
}
