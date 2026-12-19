//! Opening what the session made, from the pane: which recorded targets may be opened
//! and how (a link, or a regular file that still exists), whether there is a display to
//! open them on, and the escapes for the clipboard, links and mouse reporting.
//!
//! The pane only opens what the log recorded (an artifact's target, picked by index),
//! never text read off the screen. Programs start through a [`Runner`], detached and
//! silent, with arguments and never a shell; tests give it a fake.

use crate::host::Env;
use std::path::{Component, Path, PathBuf};

/// What an artifact opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// An `http(s)://` link.
    Link(String),
    /// A regular file, its path resolved.
    File(PathBuf),
}

/// Why a target isn't opened; [`Refusal::words`] says it in the footer.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// Commits open nothing yet (the owner's decision of 2026-12-18).
    Commit,
    Gone { path: String, temporary: bool },
    Folder(String),
    /// A socket, a device, a fifo.
    NotAFile(String),
    /// Something that would run rather than show (an exec bit, a script, a launcher).
    Executable(String),
    /// Not a link, an absolute path or a local `file://` URI.
    Unknown(String),
}

impl Refusal {
    pub fn words(&self) -> String {
        match self {
            Refusal::Commit => "commits open nothing yet · y copies the hash".into(),
            Refusal::Gone { path, temporary: true } => format!("{} is gone (temporary) · y copies the path", short(path)),
            Refusal::Gone { path, .. } => format!("{} is gone · y copies the path", short(path)),
            Refusal::Folder(p) => format!("{} is a folder · y copies the path", short(p)),
            Refusal::NotAFile(p) => format!("{} is not a regular file", short(p)),
            Refusal::Executable(name) => format!("it is executable ({name}) · y copies the path"),
            Refusal::Unknown(t) => format!("{} is not a link or a file", short(t)),
        }
    }
}

/// A path as short as it reads: `~` for home, a long middle elided.
pub fn short(s: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let s = match s.strip_prefix(&home) {
        Some(rest) if !home.is_empty() && rest.starts_with('/') => format!("~{rest}"),
        _ => s.to_string(),
    };
    let n = s.chars().count();
    if n <= 48 {
        return s;
    }
    // keep the start's first folder and the end
    let tail: String = s.chars().skip(n - 30).collect();
    let tail = tail.find('/').map_or(tail.clone(), |i| tail[i..].to_string());
    let head: String = s.chars().take(5).collect();
    format!("{head}…{tail}")
}

/// Extensions that run rather than show, refused even without an exec bit.
const RUNS: &[&str] = &["desktop", "sh", "bash", "zsh", "fish", "csh", "command", "appimage", "jar", "exe", "msi", "run", "bat", "cmd", "ps1", "deb", "rpm", "apk", "flatpakref"];

fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

/// An `http(s)://` link, strictly: a host, no whitespace or control characters.
pub fn is_link(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else { return false };
    if !matches!(scheme, "http" | "https") || has_control(s) || s.chars().any(char::is_whitespace) {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    !host.is_empty() && !host.starts_with(':')
}

/// The local path of a `file://` URI: an empty host, `localhost` or this machine's name.
fn file_uri_path(s: &str, hostname: &str) -> Option<String> {
    let rest = s.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !(host.is_empty() || host == "localhost" || host == hostname) {
        return None;
    }
    percent_decode(path)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// This machine's name, for `file://` links.
pub fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|s| s.trim().to_string()).unwrap_or_default()
}

/// What a recorded artifact (`kind`, `target`) opens, checked against the file system now.
pub fn target(kind: &str, target: &str, temporary: bool) -> Result<Target, Refusal> {
    if matches!(kind, "commit" | "merge" | "push") {
        return Err(Refusal::Commit);
    }
    if is_link(target) {
        return Ok(Target::Link(target.to_string()));
    }
    let path = if target.starts_with("file://") { file_uri_path(target, &hostname()).ok_or_else(|| Refusal::Unknown(target.into()))? } else { target.to_string() };
    file(&path, temporary).map(Target::File)
}

/// An absolute path to a regular file that exists and shows rather than runs.
pub fn file(path: &str, temporary: bool) -> Result<PathBuf, Refusal> {
    let p = Path::new(path);
    if path.is_empty() || has_control(path) || !p.is_absolute() || p.components().any(|c| c == Component::ParentDir) {
        return Err(Refusal::Unknown(path.into()));
    }
    let real = match std::fs::canonicalize(p) {
        Ok(r) => r,
        Err(_) => return Err(Refusal::Gone { path: path.into(), temporary }),
    };
    let meta = std::fs::metadata(&real).map_err(|_| Refusal::Gone { path: path.into(), temporary })?;
    if meta.is_dir() {
        return Err(Refusal::Folder(path.into()));
    }
    if !meta.is_file() {
        return Err(Refusal::NotAFile(path.into()));
    }
    use std::os::unix::fs::PermissionsExt;
    // the name asked for and the file it resolves to
    for name in [p, real.as_path()] {
        let ext = name.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if RUNS.contains(&ext.as_str()) {
            return Err(Refusal::Executable(name.file_name().map_or(String::new(), |n| n.to_string_lossy().into())));
        }
    }
    if meta.permissions().mode() & 0o111 != 0 {
        return Err(Refusal::Executable(p.file_name().map_or(String::new(), |n| n.to_string_lossy().into())));
    }
    Ok(real)
}

/// Where an opened file or link would appear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    /// A Wayland or X display on this machine.
    Local,
    /// Reached over SSH, with no display here.
    Ssh,
    None,
}

/// Which display there is, from the environment (tmux's session environment first: it
/// follows the client that attached last) and the display sockets that exist.
pub fn display(env: Env, exists: &dyn Fn(&Path) -> bool) -> Display {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(wl) = set("WAYLAND_DISPLAY") {
        let sock = if wl.starts_with('/') { PathBuf::from(&wl) } else { PathBuf::from(set("XDG_RUNTIME_DIR").unwrap_or_default()).join(&wl) };
        if sock.is_absolute() && exists(&sock) {
            return Display::Local;
        }
    }
    if let Some(d) = set("DISPLAY") {
        // a local X display is `:N`, `:N.S` or `unix:N`; `host:N` is forwarded
        let n = d.strip_prefix("unix").unwrap_or(&d).strip_prefix(':').map(|r| r.split('.').next().unwrap_or(""));
        if let Some(n) = n.filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            && exists(&PathBuf::from(format!("/tmp/.X11-unix/X{n}")))
        {
            return Display::Local;
        }
    }
    if set("SSH_CONNECTION").is_some() || set("SSH_TTY").is_some() { Display::Ssh } else { Display::None }
}

/// Starts programs for the pane.
pub trait Runner {
    /// Start `program` with `args` and extra `env`, and don't wait for it.
    fn spawn(&mut self, program: &str, args: &[String], env: &[(String, String)]) -> std::io::Result<()>;
}

/// Detached and silent: its own session (no signals from the pane, outlives it), no
/// input, output discarded, reaped by a thread.
pub struct Detached;

impl Runner for Detached {
    fn spawn(&mut self, program: &str, args: &[String], env: &[(String, String)]) -> std::io::Result<()> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut c = Command::new(program);
        c.args(args).envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: setsid is async-signal-safe, the one call between fork and exec.
        unsafe {
            c.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = c.spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// The desktop as the pane and its popup reach it: the display tmux knows now, the
/// default app, the clipboard.
pub struct Desktop {
    pub host: crate::host::Host,
    pub runner: Box<dyn Runner>,
}

impl Desktop {
    pub fn new() -> Desktop {
        let env = |k: &str| std::env::var(k).ok();
        Desktop { host: crate::host::Host::detect(&env), runner: Box::new(Detached) }
    }

    /// The display variables: tmux's session environment over this process's.
    fn display_env(&self) -> Vec<(String, Option<String>)> {
        let tmux = self.host.session_env();
        ["WAYLAND_DISPLAY", "DISPLAY", "XDG_RUNTIME_DIR", "SSH_CONNECTION", "SSH_TTY"]
            .iter()
            .map(|k| (k.to_string(), tmux.iter().find(|(n, _)| n == k).map_or_else(|| std::env::var(k).ok(), |(_, v)| v.clone())))
            .collect()
    }

    pub fn display(&self) -> Display {
        let vars = self.display_env();
        display(&|k: &str| vars.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.clone()), &|p: &Path| p.exists())
    }

    /// `xdg-open TARGET`, detached, on the display tmux knows now.
    pub fn open(&mut self, t: &Target) -> std::io::Result<()> {
        let arg = match t {
            Target::Link(u) => u.clone(),
            Target::File(p) => p.to_string_lossy().into(),
        };
        let env: Vec<(String, String)> = self.display_env().into_iter().filter_map(|(k, v)| Some((k, v?))).filter(|(k, _)| !k.starts_with("SSH")).collect();
        self.runner.spawn("xdg-open", &[arg], &env)
    }

    /// `command` in a tmux popup over the session (`back`: focus first goes back to the
    /// pane the click came from).
    pub fn popup(&mut self, command: &[String], title: &str, back: bool) -> std::io::Result<()> {
        let a = self.host.popup_args(command, title, back).ok_or_else(|| std::io::Error::other("popups need tmux"))?;
        self.runner.spawn("tmux", &a, &[])
    }

    /// A text file in the user's editor, in a tmux popup.
    pub fn edit(&mut self, path: &Path, back: bool) -> std::io::Result<()> {
        let mut cmd = editor(&|k: &str| std::env::var(k).ok(), &on_path).ok_or_else(|| std::io::Error::other("no editor found"))?;
        cmd.extend(["--".to_string(), path.to_string_lossy().into_owned()]);
        self.popup(&cmd, &path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()), back)
    }

    /// Put `text` on the clipboard: through tmux, or OSC 52 straight to the terminal.
    pub fn copy(&mut self, text: &str) {
        match self.host.copy_args(text) {
            Some(a) => {
                let _ = self.runner.spawn("tmux", &a, &[]);
            }
            None => {
                use std::io::Write;
                let mut o = std::io::stdout();
                let _ = o.write_all(osc52(text).as_bytes());
                let _ = o.flush();
            }
        }
    }
}

impl Default for Desktop {
    fn default() -> Self {
        Desktop::new()
    }
}

/// Click reporting with SGR coordinates; no motion (drags), so kitty's shift+drag selects.
pub const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1006h";
pub const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1000l";

/// OSC 52: put `text` on the clipboard (tmux `set-clipboard on` passes it to the terminal).
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", crate::kitty::base64(text.as_bytes()))
}

/// A `file://` URI: this host, the path percent-encoded.
pub fn file_uri(host: &str, path: &str) -> String {
    let mut out = format!("file://{host}");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// One cell's symbol wrapped in an OSC 8 link (every cell carries the whole link, so a
/// partial redraw never splits it).
pub fn osc8_cell(id: u32, uri: &str, symbol: &str) -> String {
    format!("\x1b]8;id=as{id};{uri}\x1b\\{symbol}\x1b]8;;\x1b\\")
}

/// A word for the shell: single-quoted, each `'` closed, escaped and reopened.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Where a program is on PATH.
pub fn on_path(prog: &str) -> Option<PathBuf> {
    if prog.contains('/') {
        return Some(PathBuf::from(prog)).filter(|p| p.is_file());
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(prog)).find(|p| p.is_file())
}

/// The user's editor, as a command: `$VISUAL`, `$EDITOR`, else the first of nvim, vim and
/// nano there is. Its whole path: a popup's shell may have another PATH.
pub fn editor(env: Env, find: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Vec<String>> {
    let named = ["VISUAL", "EDITOR"].iter().filter_map(|k| env(k)).filter(|v| !v.trim().is_empty());
    named.chain(["nvim", "vim", "nano"].map(String::from)).find_map(|v| {
        let mut words: Vec<String> = v.split_whitespace().map(str::to_string).collect();
        words[0] = find(&words[0])?.to_string_lossy().into_owned();
        Some(words)
    })
}

/// How a file previews.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Picture,
    Text,
    Html,
    Pdf,
    Other,
}

pub fn look(path: &Path) -> Look {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => Look::Picture,
        "html" | "htm" => Look::Html,
        "pdf" => Look::Pdf,
        "md" | "markdown" | "txt" | "text" | "rs" | "py" | "toml" | "json" | "jsonl" | "yaml" | "yml" | "nix" | "kt" | "kts" | "java" | "js" | "ts" | "css" | "csv" | "tsv" | "log" | "diff" | "patch" | "rst" | "org" | "c" | "h"
        | "cpp" | "go" | "lua" | "xml" | "svg" | "ini" | "cfg" | "conf" | "tex" | "sql" | "lrc" | "cho" | "chordpro" => Look::Text,
        _ => Look::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn links_are_strict() {
        assert!(is_link("https://claude.ai/artifact/0f1e2d3c"));
        assert!(is_link("http://localhost:8737/x?y=1#z"));
        for bad in ["javascript:alert(1)", "https://", "https:///path", "ftp://x.org/a", "https://a b.org", "https://x.org/\u{7}", "HTTPS://x.org", "https://:80/"] {
            assert!(!is_link(bad), "{bad:?} is no link");
        }
        assert_eq!(target("page", "https://claude.ai/artifact/1", false), Ok(Target::Link("https://claude.ai/artifact/1".into())));
    }

    #[test]
    fn a_regular_file_opens_resolved() {
        let d = tmp();
        let f = d.path().join("header b.png");
        std::fs::write(&f, b"x").unwrap();
        let got = target("picture", f.to_str().unwrap(), true).unwrap();
        assert_eq!(got, Target::File(std::fs::canonicalize(&f).unwrap()));
        // a local file:// URI too
        let uri = file_uri("", f.to_str().unwrap());
        assert_eq!(target("doc", &uri, false), Ok(Target::File(std::fs::canonicalize(&f).unwrap())));
    }

    #[test]
    fn refusals() {
        let d = tmp();
        let dir = d.path().to_str().unwrap().to_string();
        let gone = format!("{dir}/search.md");
        assert_eq!(target("doc", &gone, true), Err(Refusal::Gone { path: gone.clone(), temporary: true }));
        assert_eq!(target("doc", &dir, false), Err(Refusal::Folder(dir.clone())));
        // commits open nothing yet
        assert_eq!(target("commit", "eb291a7", false), Err(Refusal::Commit));
        assert_eq!(target("merge", "45d97ae", false), Err(Refusal::Commit));
        // relative, ~user, other schemes, control characters, `..`
        for t in ["notes.md", "~dani/notes.md", "javascript:alert(1)", "file://elsewhere/etc/hosts"] {
            assert!(matches!(target("doc", t, false), Err(Refusal::Unknown(_))), "{t}");
        }
        let f = d.path().join("a.md");
        std::fs::write(&f, b"x").unwrap();
        assert!(matches!(target("doc", &format!("{dir}/../{}/a.md", d.path().file_name().unwrap().to_str().unwrap()), false), Err(Refusal::Unknown(_))));
        assert!(matches!(target("doc", &format!("{}\n", f.display()), false), Err(Refusal::Unknown(_))));
        // executables: an exec bit, a script's or launcher's extension, a link to one
        let run = d.path().join("run.sh");
        std::fs::write(&run, b"#!/bin/sh\n").unwrap();
        assert_eq!(target("sent", run.to_str().unwrap(), false), Err(Refusal::Executable("run.sh".into())));
        let bin = d.path().join("tool");
        std::fs::write(&bin, b"x").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(target("sent", bin.to_str().unwrap(), false), Err(Refusal::Executable("tool".into())));
        let desk = d.path().join("x.desktop");
        std::fs::write(&desk, b"[Desktop Entry]").unwrap();
        assert!(matches!(target("sent", desk.to_str().unwrap(), false), Err(Refusal::Executable(_))));
        let link = d.path().join("innocent.png");
        std::os::unix::fs::symlink(&run, &link).unwrap();
        assert!(matches!(target("picture", link.to_str().unwrap(), false), Err(Refusal::Executable(_))));
        // a fifo is no regular file
        let fifo = d.path().join("pipe");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(matches!(target("doc", fifo.to_str().unwrap(), false), Err(Refusal::NotAFile(_))));
    }

    #[test]
    fn refusals_say_why() {
        assert!(Refusal::Gone { path: "/tmp/x/search.md".into(), temporary: true }.words().contains("is gone (temporary)"));
        assert!(Refusal::Executable("run.sh".into()).words().contains("executable (run.sh)"));
        assert!(Refusal::Commit.words().contains("nothing yet"));
        let long = "/tmp/claude-1000/s/882199125963/scratchpad/pane-i/search.md";
        let s = short(long);
        assert!(s.chars().count() < long.len() && s.ends_with("/search.md"), "{s}");
    }

    #[test]
    fn display_detection() {
        let d = tmp();
        let sock = d.path().join("wayland-1");
        std::fs::write(&sock, b"").unwrap();
        let rt = d.path().to_str().unwrap().to_string();
        let exists = |p: &Path| p.exists() || p == Path::new("/tmp/.X11-unix/X0");
        let env_of = |pairs: Vec<(&'static str, String)>| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        let e = env_of(vec![("WAYLAND_DISPLAY", "wayland-1".into()), ("XDG_RUNTIME_DIR", rt.clone())]);
        assert_eq!(display(&e, &exists), Display::Local);
        // a Wayland name whose socket is gone (a re-login), over SSH
        let e = env_of(vec![("WAYLAND_DISPLAY", "wayland-9".into()), ("XDG_RUNTIME_DIR", rt.clone()), ("SSH_CONNECTION", "1 2 3 4".into())]);
        assert_eq!(display(&e, &exists), Display::Ssh);
        let e = env_of(vec![("DISPLAY", ":0".into())]);
        assert_eq!(display(&e, &exists), Display::Local);
        let e = env_of(vec![("DISPLAY", ":0.0".into())]);
        assert_eq!(display(&e, &exists), Display::Local);
        // X forwarded over SSH is not this machine's display
        let e = env_of(vec![("DISPLAY", "localhost:10.0".into()), ("SSH_CONNECTION", "1 2 3 4".into())]);
        assert_eq!(display(&e, &exists), Display::Ssh);
        assert_eq!(display(&|_| None, &exists), Display::None);
    }

    #[test]
    fn escapes() {
        assert_eq!(MOUSE_ON, "\x1b[?1000h\x1b[?1006h");
        assert_eq!(MOUSE_OFF, "\x1b[?1006l\x1b[?1000l");
        assert_eq!(osc52("ab"), "\x1b]52;c;YWI=\x07");
        assert_eq!(file_uri("lenovo", "/tmp/a b/é.md"), "file://lenovo/tmp/a%20b/%C3%A9.md");
        assert_eq!(osc8_cell(3, "https://x.org", "a"), "\x1b]8;id=as3;https://x.org\x1b\\a\x1b]8;;\x1b\\");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn the_editor_is_the_users_then_the_first_there_is() {
        let find = |p: &str| matches!(p, "hx" | "vim").then(|| PathBuf::from(format!("/bin/{p}")));
        assert_eq!(editor(&|k| (k == "EDITOR").then(|| "hx -c x".into()), &find).unwrap(), ["/bin/hx", "-c", "x"]);
        // one that isn't installed is passed over
        assert_eq!(editor(&|k| (k == "VISUAL").then(|| "code".into()), &find).unwrap(), ["/bin/vim"]);
        assert_eq!(editor(&|_| None, &|_| None), None);
    }

    #[test]
    fn looks() {
        assert_eq!(look(Path::new("/a/b.PNG")), Look::Picture);
        assert_eq!(look(Path::new("/a/RANKED.md")), Look::Text);
        assert_eq!(look(Path::new("/a/index.html")), Look::Html);
        assert_eq!(look(Path::new("/a/x.pdf")), Look::Pdf);
        assert_eq!(look(Path::new("/a/x.bin")), Look::Other);
    }

    #[test]
    fn a_detached_program_runs_and_is_reaped() {
        let d = tmp();
        let out = d.path().join("ran");
        Detached.spawn("sh", &["-c".into(), format!("touch {}", shell_quote(out.to_str().unwrap()))], &[]).unwrap();
        for _ in 0..100 {
            if out.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("the detached program never ran");
    }
}
