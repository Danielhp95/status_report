//! Claude Code's own prompts: a tool call that waits for the user's yes, or a question it
//! asks them. A hook says when one comes up. Nothing says when it is answered: a command that
//! was allowed logs its next event only when it ends, and `Esc` logs none. So the pane looks
//! for the traces an answer leaves: a line in the main agent's transcript, and the command
//! itself, at work under the session's Claude Code.

use crate::model::{Agent, MAIN, Session, Wait};
use crate::store::Store;
use serde_json::{Map, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// One answered at once is no news.
pub const STOOD_SECS: f64 = 2.0;
/// How much of a transcript is read for the answer.
const TAIL: u64 = 512 * 1024;
/// Shorter commands could be anybody's.
const TELLING: usize = 4;

/// A prompt found answered: whose it is, and when it came up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub agent: String,
    pub ts: f64,
    /// The user said no: the call never ran.
    pub declined: bool,
}

pub type Answered = Vec<Answer>;

/// The prompts that wait for the user, the oldest first.
pub fn up<'a>(s: &'a Session, answered: &Answered, now: f64) -> Vec<(&'a Agent, &'a Wait)> {
    let mut out: Vec<_> = std::iter::once(s.main())
        .chain(s.helpers().filter(|a| a.running()))
        .flat_map(|a| a.waits.iter().map(move |w| (a, w)))
        .filter(|(a, w)| now - w.ts >= STOOD_SECS && !answered.iter().any(|x| x.agent == a.id && x.ts == w.ts))
        .collect();
    out.sort_by(|a, b| a.1.ts.total_cmp(&b.1.ts));
    out
}

/// What the agent wants, for the band that names it.
pub fn words(w: &Wait) -> String {
    let what = w.what.as_str();
    match w.tool.as_str() {
        _ if w.question => what.to_string(),
        "" => what.to_string(),
        "Bash" => format!("wants to run: {what}"),
        "ExitPlanMode" => "has a plan for you to approve".to_string(),
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            let verb = match w.tool.as_str() {
                "Read" => "read",
                "Write" => "write",
                _ => "edit",
            };
            format!("wants to {verb} {}", what.strip_prefix(&w.tool).unwrap_or(what).trim_start())
        }
        _ => format!("wants to use {what}"),
    }
}

/// Which of the prompts that are up have been answered, by the traces of it.
pub fn answered(store: &Store, s: &Session, meta: &Map<String, Value>) -> Answered {
    let transcript = meta.get("transcript").and_then(Value::as_str).map(Path::new);
    let mut out = Vec::new();
    for a in s.agents.values() {
        for w in &a.waits {
            let told = transcript.zip(w.at).filter(|_| a.id == MAIN).and_then(|(p, at)| in_transcript(p, at, w));
            if let Some(declined) = told.or_else(|| (w.tool == "Bash" && at_work(store, &s.id, w)).then_some(false)) {
                out.push(Answer { agent: a.id.clone(), ts: w.ts, declined });
            }
        }
    }
    out
}

/// What the transcript says of this call after its first `at` bytes: that it was turned down
/// (true), that it began (false), or nothing.
fn in_transcript(path: &Path, at: u64, w: &Wait) -> Option<bool> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(path)?;
        let end = f.metadata()?.len();
        f.seek(SeekFrom::Start(at.max(end.saturating_sub(TAIL))))?;
        let mut out = Vec::new();
        f.take(TAIL).read_to_end(&mut out)?;
        Ok(out)
    };
    let new = read().ok()?;
    String::from_utf8_lossy(&new).lines().filter(|l| l.contains("\"call-started\"") || l.contains("\"declined-call\"")).find_map(|l| {
        let line = serde_json::from_str::<Value>(l).ok()?;
        let (call, declined) = match line.get("type")?.as_str()? {
            "call-started" => (&line, false),
            "declined-call" => (line.get("call")?, true),
            _ => return None,
        };
        let name = call["name"].as_str().filter(|n| *n == w.tool)?;
        (crate::hooks::tool_summary(name, &call["input"], &Value::Null).0 == w.call).then_some(declined)
    })
}

/// Letters and digits alone: how a shell quotes the command doesn't matter.
fn bare(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether the session's Claude Code started a process with this command after it asked.
fn at_work(store: &Store, session: &str, w: &Wait) -> bool {
    let cmd = bare(&w.cmd);
    if cmd.chars().count() < TELLING {
        return false;
    }
    let read = |p: String| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let Some(uptime) = read("/proc/uptime".into()).and_then(|u| u.split(' ').next()?.parse::<f64>().ok()) else { return false };
    let now = crate::store::now();
    let started = |pid: &str| {
        let stat = read(format!("/proc/{pid}/stat"))?;
        // the name in it may hold spaces and brackets; the start is the 20th field after it
        let ticks: f64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
        Some(now - (uptime - ticks / 100.0))
    };
    let children = |pid: u32| -> Vec<String> {
        let tasks = std::fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten();
        tasks.filter_map(|t| std::fs::read_to_string(t.path().join("children")).ok()).flat_map(|c| c.split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect()
    };
    store
        .pids(session)
        .into_iter()
        .flat_map(children)
        .any(|c| started(&c).is_some_and(|t| t > w.ts) && read(format!("/proc/{c}/cmdline")).is_some_and(|line| bare(&line).contains(&cmd)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wait(tool: &str, what: &str) -> Wait {
        Wait { ts: 1.0, tool: tool.into(), what: what.into(), call: what.into(), ..Default::default() }
    }

    #[test]
    fn it_says_what_the_agent_wants() {
        let said = |tool: &str, what: &str| words(&wait(tool, what));
        assert_eq!(said("Bash", "Delete the build folder"), "wants to run: Delete the build folder");
        assert_eq!(said("Edit", "Edit main.rs"), "wants to edit main.rs");
        assert_eq!(said("Write", "Write a.txt"), "wants to write a.txt");
        assert_eq!(said("ExitPlanMode", "ExitPlanMode"), "has a plan for you to approve");
        assert_eq!(said("mcp__mail__send", "send"), "wants to use send");
        assert_eq!(said("", "Claude needs your permission"), "Claude needs your permission");
        assert_eq!(words(&Wait { question: true, ..wait("AskUserQuestion", "Which fruit?") }), "Which fruit?");
    }

    /// Recorded from Claude Code 2.1.357: a line when a call begins that needed a yes, and one
    /// when it was turned down.
    #[test]
    fn the_transcript_tells_of_an_answer() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.jsonl");
        let input = json!({"command": "touch b.txt && sleep 12", "description": "Touch b.txt"});
        let began = json!({"type": "call-started", "toolUseId": "t1", "name": "Bash", "input": input}).to_string();
        let declined = json!({"type": "declined-call", "call": {"id": "t1", "name": "Bash", "input": input, "message": "The user doesn't want to proceed"}}).to_string();
        let asked = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Bash", "input": input}]}}).to_string();
        let w = wait("Bash", "Touch b.txt");
        let told = |old: &str, new: &str| {
            std::fs::write(&p, format!("{old}\n{new}\n")).unwrap();
            in_transcript(&p, old.len() as u64 + 1, &w)
        };
        assert_eq!(told("{}", &asked), None);
        assert_eq!((told("{}", &began), told("{}", &declined)), (Some(false), Some(true)));
        assert_eq!(told(&began, &asked), None, "the same call before");
        assert_eq!(told("{}", &began.replace("Touch b.txt", "Another")), None);
        assert_eq!(in_transcript(&d.path().join("none"), 0, &w), None);
    }

    /// This test's own process stands in for Claude Code.
    #[test]
    fn an_allowed_command_is_seen_at_work() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::new(d.path().join("state"));
        std::fs::create_dir_all(&store.root).unwrap();
        std::fs::write(store.root.join(format!("pid-{}", std::process::id())), "s1").unwrap();
        let mut job = std::process::Command::new("sh").args(["-c", "eval 'sleep 20 && echo '\"'\"'it is done'\"'\"''; true"]).spawn().unwrap();
        let w = |ts: f64, cmd: &str| Wait { ts, cmd: cmd.into(), ..wait("Bash", "x") };
        let now = crate::store::now();
        let seen = [
            at_work(&store, "s1", &w(now - 5.0, "sleep 20 && echo 'it is done'")),
            at_work(&store, "s1", &w(now + 5.0, "sleep 20 && echo 'it is done'")),
            at_work(&store, "s1", &w(now - 5.0, "sleep 30")),
            at_work(&store, "s2", &w(now - 5.0, "sleep 20")),
            at_work(&store, "s1", &w(now - 5.0, "ls")),
        ];
        job.kill().unwrap();
        job.wait().unwrap();
        assert_eq!(seen, [true, false, false, false, false]);
    }
}
