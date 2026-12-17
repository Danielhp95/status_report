//! Claude Code's own files: the session registry (`~/.claude/sessions/<pid>.json`),
//! and the peer messaging socket that lets `open` tell a session the pane is there.
//!
//! The socket format is internal to Claude Code and undocumented: two JSON lines,
//! `{"type":"auth","token":T}` then `{"type":"user","message":{...}}`, no reply. An
//! idle session starts a turn with it; a busy one queues it. Nothing is typed into
//! the session's pane, so a draft the user is writing there is left alone.

use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// What `open` sends the session when the user opens the pane for it.
pub const ASK: &str = "agent-status: the user opened the status pane beside this session (their tmux key) and wants to follow your work there. This was sent by the agent-status tool, not typed by the user. Use the agent-status skill: post a full status now (goal, doing, why, next, state; plan and progress if they apply) with `agent-status <<'STATUS'`, then keep it current as the skill says. The pane is already open, so skip `agent-status open`. Reply in chat with one line at most.";

const PEER_PROTOCOL: u64 = 1;
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/// Claude Code's session registry: `<pid>.json` per running process, and its keys.
pub fn registry(env: Env) -> PathBuf {
    env("AGENT_STATUS_REGISTRY")
        .map(PathBuf::from)
        .or_else(|| env("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("sessions")))
        .unwrap_or_else(|| PathBuf::from(env("HOME").unwrap_or_default()).join(".claude/sessions"))
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// A running session's messaging endpoint.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub pid: u64,
    pub socket: PathBuf,
    pub token: String,
}

/// The registry entry for `session`, and its token.
pub fn find_peer(registry: &Path, session: &str) -> Result<Peer, String> {
    let rd = std::fs::read_dir(registry).map_err(|e| format!("no registry at {}: {e}", registry.display()))?;
    let entry = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| read_json(&p))
        .find(|v| v.get("sessionId").and_then(Value::as_str) == Some(session))
        .ok_or_else(|| format!("session {session} is not running"))?;
    let pid = entry.get("pid").and_then(Value::as_u64).ok_or("registry entry has no pid")?;
    let proto = entry.get("peerProtocol").and_then(Value::as_u64);
    if proto != Some(PEER_PROTOCOL) {
        return Err(format!("unsupported peer protocol {proto:?}"));
    }
    let socket = entry.get("messagingSocketPath").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("session has no messaging socket")?;
    let proc_start = entry.get("procStart").and_then(Value::as_str);
    // `<pid>.<hash>.key`; a reused pid can leave older keys behind, so match procStart
    let prefix = format!("{pid}.");
    let keys: Vec<Value> = std::fs::read_dir(registry)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.starts_with(&prefix) && n.ends_with(".key")
        })
        .filter_map(|e| read_json(&e.path()))
        .collect();
    let key = keys
        .iter()
        .find(|k| proc_start.is_some() && k.get("procStart").and_then(Value::as_str) == proc_start)
        .or_else(|| (keys.len() == 1).then(|| &keys[0]))
        .ok_or("no key for the session")?;
    let token = key.get("peerToken").and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or("key has no token")?;
    Ok(Peer { pid, socket: PathBuf::from(socket), token: token.to_string() })
}

/// Hand `text` to the session as a user message. Never reads a reply.
pub fn send(peer: &Peer, text: &str) -> Result<(), String> {
    let mut s = UnixStream::connect(&peer.socket).map_err(|e| format!("{}: {e}", peer.socket.display()))?;
    s.set_write_timeout(Some(WRITE_TIMEOUT)).map_err(|e| e.to_string())?;
    let auth = json!({"type": "auth", "token": peer.token});
    let msg = json!({"type": "user", "message": {"role": "user", "content": text}});
    let body = format!("{auth}\n{msg}\n");
    s.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    let _ = s.shutdown(std::net::Shutdown::Write);
    Ok(())
}

/// Ask `session` for a full status (`ASK`).
pub fn ask(env: Env, session: &str) -> Result<(), String> {
    send(&find_peer(&registry(env), session)?, ASK)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    /// A fake running session `sid` under `reg`, listening on `sock`; returns the listener.
    pub(crate) fn fake_session(reg: &Path, sid: &str, sock: &Path) -> UnixListener {
        std::fs::create_dir_all(reg).unwrap();
        let entry = json!({"pid": 777, "sessionId": sid, "procStart": "99", "peerProtocol": 1, "messagingSocketPath": sock});
        std::fs::write(reg.join("777.json"), entry.to_string()).unwrap();
        std::fs::write(reg.join("777.aaaa.key"), r#"{"peerToken":"old","procStart":"12"}"#).unwrap();
        std::fs::write(reg.join("777.bbbb.key"), r#"{"peerToken":"tok","procStart":"99"}"#).unwrap();
        UnixListener::bind(sock).unwrap()
    }

    pub(crate) fn received(l: &UnixListener) -> Vec<Value> {
        l.set_nonblocking(false).unwrap();
        let (mut c, _) = l.accept().unwrap();
        let mut s = String::new();
        c.read_to_string(&mut s).unwrap();
        s.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn sends_auth_then_the_message() {
        let d = tempfile::tempdir().unwrap();
        let reg = d.path().join("reg");
        let l = fake_session(&reg, "s1", &d.path().join("s.sock"));
        let regs = reg.to_string_lossy().to_string();
        let env = move |k: &str| (k == "AGENT_STATUS_REGISTRY").then(|| regs.clone());
        ask(&env, "s1").unwrap();
        let lines = received(&l);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], json!({"type": "auth", "token": "tok"}));
        assert_eq!(lines[1]["type"], "user");
        assert_eq!(lines[1]["message"]["role"], "user");
        assert_eq!(lines[1]["message"]["content"], ASK);
    }

    #[test]
    fn refuses_what_it_cannot_reach() {
        let d = tempfile::tempdir().unwrap();
        let reg = d.path().join("reg");
        assert!(find_peer(&reg, "s1").is_err());
        let sock = d.path().join("s.sock");
        drop(fake_session(&reg, "s1", &sock));
        assert!(find_peer(&reg, "nope").is_err());
        // the listener is gone: connect fails, quickly
        let _ = std::fs::remove_file(&sock);
        let p = find_peer(&reg, "s1").unwrap();
        assert_eq!(p.token, "tok");
        assert!(send(&p, "x").is_err());
        // another protocol
        std::fs::write(reg.join("777.json"), json!({"pid": 777, "sessionId": "s1", "procStart": "99", "peerProtocol": 2, "messagingSocketPath": sock}).to_string()).unwrap();
        assert!(find_peer(&reg, "s1").unwrap_err().contains("protocol"));
    }
}
