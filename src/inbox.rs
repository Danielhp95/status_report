//! Messages the user types in the pane for one agent, the main one or a helper: a file
//! each under the session's `inbox/<agent>/`, until a hook of that agent takes it. Claude
//! Code gives a hook's note to the agent whose step ran the hook, so a message reaches that
//! agent and no other. A helper that has finished runs no more hooks: its messages go to
//! the main agent, to pass on.

use crate::store::{Store, safe_name};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// The longest text sent: Claude Code cuts a hook's note at 10,000 characters.
pub const LONGEST: usize = 8000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub text: String,
    /// The finished helper it is for, when the main agent is to pass it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_to: Option<Helper>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Helper {
    pub id: String,
    pub name: String,
}

pub(crate) fn dir(store: &Store, session: &str, agent: &str) -> Option<PathBuf> {
    safe_name(agent).then(|| store.dir(session))?.map(|d| d.join("inbox").join(agent))
}

/// Queue the user's words for `agent`; `pass_to` names the finished helper they are for,
/// when `agent` is the main one.
pub fn send(store: &Store, session: &str, agent: &str, pass_to: Option<Helper>, text: &str, now: f64) -> std::io::Result<String> {
    static SENT: AtomicU64 = AtomicU64::new(0);
    let text = text.trim();
    if text.is_empty() {
        return Err(std::io::Error::other("nothing to send"));
    }
    let dir = dir(store, session, agent).ok_or_else(|| std::io::Error::other("no such agent"))?;
    let text = if text.chars().count() > LONGEST { text.chars().take(LONGEST - 1).collect::<String>() + "…" } else { text.to_string() };
    // by name in the order they were sent
    let id = format!("{:013.0}-{}-{}", now * 1000.0, std::process::id(), SENT.fetch_add(1, Ordering::Relaxed));
    let m = serde_json::to_value(Message { id: id.clone(), text, pass_to }).map_err(std::io::Error::other)?;
    crate::store::mkdirs(&dir)?;
    let writing = dir.join(format!(".{id}"));
    std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&writing)?.write_all(m.to_string().as_bytes())?;
    // in the log first: a hook may take the file the moment it has its name
    store.append(session, agent, "message", m, Some(now))?;
    std::fs::rename(&writing, dir.join(&id))?;
    Ok(id)
}

/// Whether something waits for `agent` since less than ten minutes: the user's words, or
/// their request for its status.
pub fn waits(store: &Store, session: &str, agent: &str) -> bool {
    let lately = |e: std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() < 600));
    let files = dir(store, session, agent).and_then(|d| std::fs::read_dir(d).ok());
    files.into_iter().flatten().flatten().any(|e| !e.file_name().to_string_lossy().starts_with('.') && lately(e))
}

/// Take what waits for `agent`, as the text its hook hands it. Of several hooks at once,
/// one gets each message.
pub fn take(store: &Store, session: &str, agent: &str, now: f64) -> Option<String> {
    let dir = dir(store, session, agent)?;
    let mut names: Vec<_> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with(|c: char| c.is_ascii_digit())).collect();
    names.sort();
    let mut got: Vec<Message> = Vec::new();
    for path in names.into_iter().map(|n| dir.join(n)) {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let m: Option<Message> = serde_json::from_slice(&bytes).ok();
        // more than one hook's note holds waits for the next
        let used: usize = got.iter().chain(&m).map(|m| m.text.chars().count()).sum();
        if !got.is_empty() && used > LONGEST {
            break;
        }
        // the hook whose removal works has it
        if std::fs::remove_file(&path).is_ok()
            && let Some(m) = m
        {
            let _ = store.append(session, agent, "message_read", json!({"id": m.id}), Some(now));
            got.push(m);
        }
    }
    let said: Vec<String> = got.iter().map(|m| handed(m, agent == crate::model::MAIN)).collect();
    (!said.is_empty()).then(|| said.join("\n\n"))
}

/// The hook's note: whose words these are, how they came, and how to answer.
fn handed(m: &Message, main: bool) -> String {
    let text = &m.text;
    if let Some(Helper { id, name }) = &m.pass_to {
        return format!(
            "The user is writing to your helper \"{name}\" (agent {id}), which has finished. They typed this just now in their agent-status pane, and this hook delivers it to you to pass on:\n\n{text}\n\nSend it on word for word with SendMessage (to: \"{id}\"), which starts the helper again with all it knows. If that doesn't work, tell the user."
        );
    }
    let (whom, answer) = if main {
        ("addressed to you, the main agent", "If it asks something, answer in the chat as usual.")
    } else {
        (
            "addressed to you alone",
            "If it asks something, answer it with one `note:` line (`agent-status <<'STATUS'`): they are reading that pane, not your replies. The agent that started you hasn't seen this, so say in your report what you did about it.",
        )
    };
    format!("The user is writing to you. They typed this just now in their agent-status pane, {whom}, and this hook delivers it:\n\n{text}\n\nTake it as the user's own message: do what it asks, then carry on. {answer}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path().join("state"));
        (d, s)
    }

    /// Parallel steps of one agent run their hooks at the same time.
    #[test]
    fn one_hook_of_many_gets_a_message() {
        let (_d, store) = store();
        for round in 0..20 {
            send(&store, "s1", "a1", None, "hello", round as f64).unwrap();
            let got: usize = std::thread::scope(|s| {
                let hooks: Vec<_> = (0..8).map(|_| s.spawn(|| take(&store, "s1", "a1", 1.0).is_some())).collect();
                hooks.into_iter().map(|h| usize::from(h.join().unwrap())).sum()
            });
            assert_eq!(got, 1, "round {round}");
        }
        assert_eq!(store.read_events("s1").iter().filter(|e| e.kind == "message_read").count(), 20);
    }

    #[test]
    fn what_is_sent_is_checked_first() {
        let (_d, store) = store();
        assert!(send(&store, "s1", "a1", None, " \n ", 1.0).is_err(), "nothing said");
        assert!(send(&store, "s1", "../main", None, "x", 1.0).is_err(), "not an agent");
        assert!(store.read_events("s1").is_empty());
        send(&store, "s1", "a1", None, &"é".repeat(LONGEST + 5), 1.0).unwrap();
        let got = take(&store, "s1", "a1", 2.0).unwrap();
        assert!(got.matches('é').count() == LONGEST - 1 && got.contains("é…"), "whole for the hook: {}", got.chars().count());
        assert!(got.chars().count() < 10_000);
        // a message being written is not one yet
        let dir = store.dir("s1").unwrap().join("inbox/a1");
        std::fs::write(dir.join(".tmp-1"), "{").unwrap();
        assert_eq!(take(&store, "s1", "a1", 3.0), None);
    }
}
