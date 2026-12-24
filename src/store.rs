//! The status files: the API every writer and reader shares.
//!
//! `<root>/<session>/events.jsonl` (append-only, one JSON event per line),
//! `meta.json` (what the hooks and the view learn), `view.alive` (the view's heartbeat).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const VERSION: u64 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u64,
    pub ts: f64,
    pub session: String,
    pub agent: String,
    pub kind: String,
    #[serde(default)]
    pub data: Value,
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s != "."
        && s != ".."
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// `$AGENT_STATUS_DIR`, else `$XDG_STATE_HOME/agent-status`, else `~/.local/state/agent-status`.
pub fn root_from(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(d) = env("AGENT_STATUS_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(d);
    }
    if let Some(d) = env("XDG_STATE_HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(d).join("agent-status");
    }
    PathBuf::from(env("HOME").unwrap_or_else(|| "/tmp".into())).join(".local/state/agent-status")
}

pub fn root() -> PathBuf {
    root_from(&|k| std::env::var(k).ok())
}

#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Store { root }
    }
    pub fn open() -> Self {
        Store::new(root())
    }

    pub fn dir(&self, session: &str) -> Option<PathBuf> {
        safe_name(session).then(|| self.root.join(session))
    }

    pub fn events_path(&self, session: &str) -> Option<PathBuf> {
        self.dir(session).map(|d| d.join("events.jsonl"))
    }

    /// Append one event with a single write on an O_APPEND file, so concurrent writers never interleave.
    pub fn append(&self, session: &str, agent: &str, kind: &str, data: Value, ts: Option<f64>) -> std::io::Result<Event> {
        let dir = self.dir(session).ok_or_else(|| std::io::Error::other("bad session name"))?;
        if !safe_name(agent) {
            return Err(std::io::Error::other("bad agent name"));
        }
        mkdirs(&dir)?;
        let event = Event { v: VERSION, ts: ts.unwrap_or_else(now), session: session.into(), agent: agent.into(), kind: kind.into(), data };
        let mut line = serde_json::to_vec(&event).map_err(std::io::Error::other)?;
        line.push(b'\n');
        let mut f = OpenOptions::new().create(true).append(true).mode(0o600).open(dir.join("events.jsonl"))?;
        f.write_all(&line)?;
        Ok(event)
    }

    pub fn read_events(&self, session: &str) -> Vec<Event> {
        let mut reader = match self.events_path(session) {
            Some(p) => Tail::new(p),
            None => return Vec::new(),
        };
        reader.read_new().events
    }

    pub fn read_meta(&self, session: &str) -> Map<String, Value> {
        self.dir(session)
            .and_then(|d| fs::read(d.join("meta.json")).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Merge fields into meta.json under an exclusive lock; a Null value removes its key.
    pub fn update_meta(&self, session: &str, fields: Map<String, Value>) -> std::io::Result<Map<String, Value>> {
        self.update_meta_if(session, |_| Some(fields)).map(|(m, _)| m)
    }

    /// Set `key` to `now` unless it was set within `within` seconds: one caller of many
    /// (hooks of one event run at once) gets `true`.
    pub fn claim(&self, session: &str, key: &str, now: f64, within: f64) -> bool {
        self.update_meta_if(session, |m| {
            if m.get(key).and_then(Value::as_f64).is_some_and(|t| (now - t).abs() < within) {
                return None;
            }
            Some(Map::from_iter([(key.to_string(), Value::from(now))]))
        })
        .is_ok_and(|(_, changed)| changed)
    }

    /// Under the meta lock, `decide` sees meta.json and returns the fields to merge, or
    /// None to change nothing. Returns the meta after, and whether it changed.
    pub fn update_meta_if(&self, session: &str, decide: impl FnOnce(&Map<String, Value>) -> Option<Map<String, Value>>) -> std::io::Result<(Map<String, Value>, bool)> {
        let dir = self.dir(session).ok_or_else(|| std::io::Error::other("bad session name"))?;
        mkdirs(&dir)?;
        let lock = OpenOptions::new().create(true).truncate(false).read(true).write(true).mode(0o600).open(dir.join(".meta.lock"))?;
        let fd = std::os::fd::AsRawFd::as_raw_fd(&lock);
        unsafe {
            libc::flock(fd, libc::LOCK_EX);
        }
        let mut meta = self.read_meta(session);
        let Some(fields) = decide(&meta) else {
            return Ok((meta, false));
        };
        for (k, v) in fields {
            if v.is_null() {
                meta.remove(&k);
            } else {
                meta.insert(k, v);
            }
        }
        write_atomic(&dir.join("meta.json"), &serde_json::to_vec(&Value::Object(meta.clone())).map_err(std::io::Error::other)?)?;
        drop(lock); // closing the fd releases the lock
        Ok((meta, true))
    }

    pub fn touch_heartbeat(&self, session: &str) {
        if let Some(d) = self.dir(session) {
            let _ = mkdirs(&d);
            let _ = File::create(d.join("view.alive"));
        }
    }

    /// Whether the session's hooks hand over what the user sends from the pane: those of an
    /// older version leave no word that they do.
    pub fn hears(&self, session: &str) -> bool {
        self.read_meta(session).contains_key("hears")
    }

    /// Whether the Claude Code that ran the session is gone, by the hooks' index of
    /// processes; false when that knows none.
    pub fn ended(&self, session: &str) -> bool {
        let pids = self.pids(session);
        !pids.is_empty() && pids.iter().all(|p| !Path::new("/proc").join(p.to_string()).exists())
    }

    /// The processes the hooks' index has for a session, some of which may be gone.
    pub fn pids(&self, session: &str) -> Vec<u32> {
        let of = |e: fs::DirEntry| {
            let pid = e.file_name().to_str()?.strip_prefix("pid-")?.parse().ok()?;
            fs::read_to_string(e.path()).is_ok_and(|s| s.trim() == session).then_some(pid)
        };
        fs::read_dir(&self.root).into_iter().flatten().flatten().filter_map(of).collect()
    }

    pub fn view_alive(&self, session: &str, max_age: f64) -> bool {
        self.dir(session)
            .and_then(|d| fs::metadata(d.join("view.alive")).ok())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .is_some_and(|t| now() - t.as_secs_f64() < max_age)
    }

    pub fn sessions(&self) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| safe_name(n))
            .collect();
        out.sort();
        out
    }

    /// The newest mtime of the session's directory or anything directly in it.
    pub fn last_touched(&self, session: &str) -> f64 {
        let Some(dir) = self.dir(session) else { return 0.0 };
        let mut best = mtime(&dir);
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            best = best.max(mtime(&e.path()));
        }
        best
    }

    pub fn latest_session(&self) -> Option<String> {
        self.sessions().into_iter().max_by(|a, b| self.last_touched(a).total_cmp(&self.last_touched(b)))
    }

    /// Remove sessions untouched for `days`; returns their ids.
    pub fn prune(&self, days: f64, now: f64, keep: Option<&str>) -> Vec<String> {
        let cutoff = now - days * 86400.0;
        let mut gone = Vec::new();
        for s in self.sessions() {
            if Some(s.as_str()) != keep && self.last_touched(&s) < cutoff
                && let Some(d) = self.dir(&s)
                && fs::remove_dir_all(d).is_ok()
            {
                gone.push(s);
            }
        }
        gone
    }
}

fn mtime(p: &Path) -> f64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Directories private to the user, like the files in them.
pub(crate) fn mkdirs(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(".tmp-{}-{}", std::process::id(), path.file_name().and_then(|n| n.to_str()).unwrap_or("x")));
    {
        let mut f = OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
    }
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Reads events.jsonl incrementally: only what was appended since the last call.
#[derive(Debug)]
pub struct Tail {
    path: PathBuf,
    offset: u64,
    inode: u64,
    partial: Vec<u8>,
}

pub struct TailRead {
    pub events: Vec<Event>,
    /// The file was replaced or truncated: the caller must rebuild from these events.
    pub reset: bool,
}

impl Tail {
    pub fn new(path: PathBuf) -> Self {
        Tail { path, offset: 0, inode: 0, partial: Vec::new() }
    }

    pub fn read_new(&mut self) -> TailRead {
        let mut events = Vec::new();
        let reset = self.for_each_new(|e| events.push(e));
        TailRead { events, reset }
    }

    /// Hand each complete new event to `f` as it's parsed, without keeping them;
    /// returns whether the file was replaced or truncated (read again from the start).
    pub fn for_each_new(&mut self, mut f: impl FnMut(Event)) -> bool {
        let mut reset = false;
        let Ok(mut file) = File::open(&self.path) else {
            return false;
        };
        let Ok(meta) = file.metadata() else { return false };
        if (self.inode != 0 && meta.ino() != self.inode) || meta.len() < self.offset {
            self.offset = 0;
            self.partial.clear();
            reset = true;
        }
        self.inode = meta.ino();
        if meta.len() == self.offset {
            return reset;
        }
        let mut buf = Vec::with_capacity((meta.len() - self.offset) as usize);
        if file.seek(SeekFrom::Start(self.offset)).is_err() || file.read_to_end(&mut buf).is_err() {
            return reset;
        }
        self.offset += buf.len() as u64;
        let mut data = std::mem::take(&mut self.partial);
        data.extend_from_slice(&buf);
        // complete lines only; a line still being written waits for the next read
        let end = data.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        data[..end].split(|b| *b == b'\n').filter_map(parse_line).for_each(&mut f);
        self.partial = data[end..].to_vec();
        reset
    }
}

fn parse_line(line: &[u8]) -> Option<Event> {
    let e: Event = serde_json::from_slice(line).ok()?;
    (e.v == VERSION && e.ts.is_finite()).then_some(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path().join("state"));
        (d, s)
    }

    #[test]
    fn append_and_read() {
        let (_d, s) = store();
        s.append("s1", "main", "status", json!({"set": {"doing": "x"}}), None).unwrap();
        s.append("s1", "a1", "command", json!({}), None).unwrap();
        let ev = s.read_events("s1");
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[1].agent, "a1");
    }

    #[test]
    fn bad_lines_and_old_versions_skipped() {
        let (_d, s) = store();
        s.append("s1", "main", "turn_end", json!({}), None).unwrap();
        let p = s.events_path("s1").unwrap();
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"{garbage\n[1]\n{\"v\":1,\"ts\":1,\"session\":\"s1\",\"agent\":\"main\",\"kind\":\"x\"}\n").unwrap();
        s.append("s1", "main", "prompt", json!({}), None).unwrap();
        assert_eq!(s.read_events("s1").iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["turn_end", "prompt"]);
    }

    #[test]
    fn unsafe_names_refused() {
        let (_d, s) = store();
        assert!(s.append("../x", "main", "k", json!({}), None).is_err());
        assert!(s.append("s", "../a", "k", json!({}), None).is_err());
        assert!(s.dir("..").is_none());
    }

    #[test]
    fn tail_reads_increments_and_partial_lines() {
        let (_d, s) = store();
        s.append("s1", "main", "a", json!({}), None).unwrap();
        let p = s.events_path("s1").unwrap();
        let mut t = Tail::new(p.clone());
        assert_eq!(t.read_new().events.len(), 1);
        assert_eq!(t.read_new().events.len(), 0);
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"{\"v\":2,\"ts\":1.0,\"session\":\"s1\",").unwrap();
        assert_eq!(t.read_new().events.len(), 0);
        f.write_all(b"\"agent\":\"main\",\"kind\":\"b\"}\n").unwrap();
        let r = t.read_new();
        assert_eq!(r.events.len(), 1);
        assert_eq!(r.events[0].kind, "b");
        // replaced file → reset
        fs::remove_file(&p).unwrap();
        s.append("s1", "main", "c", json!({}), None).unwrap();
        let r = t.read_new();
        assert!(r.reset);
        assert_eq!(r.events.len(), 1);
    }

    #[test]
    fn meta_merge_and_delete_under_threads() {
        let (_d, s) = store();
        let mut m = Map::new();
        m.insert("base".into(), json!(1));
        s.update_meta("m", m).unwrap();
        let handles: Vec<_> = (0..12)
            .map(|i| {
                let s = s.clone();
                std::thread::spawn(move || {
                    for j in 0..10 {
                        let mut m = Map::new();
                        m.insert(format!("k{i}_{j}"), json!(j));
                        s.update_meta("m", m).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(s.read_meta("m").len(), 121);
        let mut m = Map::new();
        m.insert("base".into(), Value::Null);
        assert!(!s.update_meta("m", m).unwrap().contains_key("base"));
    }

    #[test]
    fn root_precedence() {
        let env = |k: &str| match k {
            "AGENT_STATUS_DIR" => Some("/a".to_string()),
            "XDG_STATE_HOME" => Some("/x".to_string()),
            _ => None,
        };
        assert_eq!(root_from(&env), PathBuf::from("/a"));
        let env = |k: &str| (k == "XDG_STATE_HOME").then(|| "/x".to_string());
        assert_eq!(root_from(&env), PathBuf::from("/x/agent-status"));
    }

    #[test]
    fn heartbeat_and_prune() {
        let (_d, s) = store();
        assert!(!s.view_alive("s1", 10.0));
        s.touch_heartbeat("s1");
        assert!(s.view_alive("s1", 10.0));
        s.append("old", "main", "a", json!({}), None).unwrap();
        assert_eq!(s.prune(14.0, now() + 15.0 * 86400.0, Some("old")), vec!["s1"]);
    }
}
