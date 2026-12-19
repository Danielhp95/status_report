//! `agent-status menu`: what the session made, as a tmux menu over whatever pane the user
//! is in (their `prefix a`), each row under the number the status pane gives it. A row runs
//! `agent-status open-artifact SESSION KEY`; the key names the artifact, not its place, so
//! one made while the menu is up can't change what a number opens.

use crate::host::{Host, tmux};
use crate::model::Session;
use crate::open::{self, Desktop, Display, Look, Target};
use crate::store::{Store, now, safe_name};
use crate::viewmodel::{ArtifactGroupRow, ViewModel};
use std::collections::HashMap;
use std::path::Path;

/// Whether a set has anything to open (commits open nothing yet).
pub fn opens(g: &ArtifactGroupRow) -> bool {
    g.items.iter().any(|i| !matches!(i.kind.as_str(), "commit" | "merge" | "push"))
}

/// Names a set across redraws: its name and where its items are.
pub fn key(g: &ArtifactGroupRow) -> String {
    let set = g.items.len() > 1 || g.title.is_some();
    let text = if set { format!("set {}", g.name) } else { g.items.first().map_or(String::new(), |i| i.target.clone()) };
    // FNV-1a: the same in every build, unlike the standard hasher's promise
    let h = text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{h:016x}")
}

fn label(g: &ArtifactGroupRow) -> String {
    let set = g.items.len() > 1 || g.title.is_some();
    let (kind, name) = match g.items.first() {
        _ if set => ("set", format!("{} · {} items", g.title.clone().unwrap_or_else(|| g.name.replace('_', " ")), g.items.len())),
        Some(i) if i.kind == "page" => ("page", i.name.clone()),
        Some(i) => (i.kind.as_str(), Path::new(&i.target).file_name().and_then(|n| n.to_str()).unwrap_or(&i.target).to_string()),
        None => ("", String::new()),
    };
    let name = crate::render::clean(&name);
    let name = if name.chars().count() > 52 { name.chars().take(51).collect::<String>() + "…" } else { name };
    format!("{}{kind:<8}{name}", if g.new { "• " } else { "  " })
}

/// A word for a tmux command in double quotes, its `#` safe through two format expansions
/// (the menu's, then `run-shell`'s).
fn tmux_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('#', "####"))
}

/// `display-menu`'s arguments: a row for each of the first nine artifacts that opens.
pub fn args(vm: &ViewModel, run: &[String], client: Option<&str>, pane: &str, view_pane: Option<&str>) -> Option<Vec<String>> {
    let mut a: Vec<String> = ["display-menu", "-T", " open ", "-x", "C", "-y", "C", "-t", pane].map(String::from).to_vec();
    if let Some(c) = client {
        a.extend(["-c".into(), c.to_string()]);
    }
    let rows: Vec<(usize, &ArtifactGroupRow)> = vm.artifacts.iter().enumerate().take(9).filter(|(_, g)| opens(g)).collect();
    if rows.is_empty() {
        return None;
    }
    for (i, g) in rows {
        let cmd: Vec<String> = run.iter().cloned().chain(["open-artifact".into(), vm.session.clone(), key(g), pane.to_string()]).map(|w| open::shell_quote(&w)).collect();
        a.extend([label(g).replace('#', "##"), (i + 1).to_string(), format!("run-shell -b {}", tmux_quote(&cmd.join(" ")))]);
    }
    if let Some(v) = view_pane {
        a.extend([String::new(), "  go to the pane".into(), "g".into(), format!("select-pane -t {v}")]);
    }
    Some(a)
}

/// Every process's children, from /proc.
fn children() -> HashMap<u32, Vec<u32>> {
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        // "pid (name) state ppid …": the name may hold spaces and brackets
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
        if let Some(pp) = stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(1)).and_then(|p| p.parse().ok()) {
            out.entry(pp).or_default().push(pid);
        }
    }
    out
}

/// The session of the Claude Code (or of the status pane) running under `root`, nearest first.
fn session_under(store: &Store, root: u32, kids: &HashMap<u32, Vec<u32>>) -> Option<String> {
    let mut level = vec![root];
    // a depth no real process tree reaches
    for _ in 0..64 {
        for pid in &level {
            if let Ok(s) = std::fs::read_to_string(store.root.join(format!("pid-{pid}"))) {
                return Some(s.trim().to_string()).filter(|s| safe_name(s));
            }
            let argv = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let mut argv = argv.split(|b| *b == 0).map(|w| String::from_utf8_lossy(w).into_owned());
            if argv.next().is_some_and(|p| p.rsplit('/').next() == Some("agent-status-view"))
                && let Some(s) = argv.next().filter(|s| safe_name(s))
            {
                return Some(s);
            }
        }
        level = level.iter().filter_map(|p| kids.get(p)).flatten().copied().collect();
        if level.is_empty() {
            break;
        }
    }
    None
}

/// The session `pane` shows, else one of its window's other panes; after a /clear, the
/// conversation that followed.
fn session_for(store: &Store, pane: &str) -> Option<String> {
    let out = tmux::run(&["list-panes", "-t", pane, "-F", "#{pane_id} #{pane_pid}"]).filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut panes: Vec<(&str, u32)> = text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(id, pid)| Some((id, pid.parse().ok()?))).collect();
    panes.sort_by_key(|(id, _)| *id != pane);
    let kids = children();
    let mut s = panes.iter().find_map(|(_, pid)| session_under(store, *pid, &kids))?;
    for _ in 0..100 {
        match store.read_meta(&s).get("next").and_then(|n| n.as_str()).filter(|n| safe_name(n) && *n != s) {
            Some(n) => s = n.to_string(),
            None => break,
        }
    }
    Some(s)
}

fn view_model(store: &Store, session: &str) -> Option<ViewModel> {
    let path = store.events_path(session)?;
    let (s, _) = Session::from_log(session, path);
    Some(crate::viewmodel::build(&s, &crate::show::view_state(store, session, &s, now())))
}

fn say(client: Option<&str>, text: &str) {
    let text = text.replace('#', "##");
    let mut a = vec!["display-message"];
    if let Some(c) = client {
        a.extend(["-c", c]);
    }
    a.push(&text);
    tmux::run(&a);
}

/// `agent-status menu PANE [CLIENT]`.
pub fn menu_cmd(store: &Store, rest: &[String]) -> i32 {
    let Some(pane) = rest.first().filter(|p| p.starts_with('%')) else { return 2 };
    let client = rest.get(1).map(String::as_str).filter(|c| !c.is_empty());
    let Some(session) = session_for(store, pane) else {
        say(client, "no Claude session in this window");
        return 0;
    };
    let Some(vm) = view_model(store, &session) else { return 1 };
    let meta = store.read_meta(&session);
    let view_pane = meta.get("view_pane").and_then(|v| v.as_str()).filter(|v| v[..].starts_with('%') && v[1..].chars().all(|c| c.is_ascii_digit())).filter(|v| {
        // gone once closed, and its id never comes back while the server lives
        tmux::run(&["list-panes", "-a", "-F", "#{pane_id}"]).is_some_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l == *v))
    });
    // a store of its own (a test's) goes along: the command runs in tmux's environment
    let run = vec!["env".to_string(), format!("AGENT_STATUS_DIR={}", store.root.display()), crate::cli::sibling("agent-status")];
    match args(&vm, &run, client, pane, view_pane) {
        Some(a) => {
            let a: Vec<&str> = a.iter().map(String::as_str).collect();
            i32::from(!tmux::run(&a).is_some_and(|o| o.status.success()))
        }
        None => {
            say(client, "this session has made nothing to open yet");
            0
        }
    }
}

/// `agent-status open-artifact SESSION KEY PANE`: what a menu row runs.
pub fn open_cmd(store: &Store, rest: &[String]) -> i32 {
    let [session, k, pane] = rest else { return 2 };
    if !safe_name(session) || !pane.starts_with('%') {
        return 2;
    }
    let mut desk = Desktop { host: Host::Tmux { pane: Some(pane.clone()) }, ..Desktop::new() };
    let found = view_model(store, session).and_then(|vm| vm.artifacts.into_iter().find(|g| opens(g) && key(g) == *k));
    let Some(g) = found else {
        say(None, "not opened: it is no longer listed");
        return 1;
    };
    match open_group(&mut desk, &g) {
        Ok(()) => 0,
        Err(e) => {
            say(None, &format!("not opened: {e}"));
            1
        }
    }
}

/// A set: its pictures in the popup. Anything else as a click in the pane opens it.
fn open_group(desk: &mut Desktop, g: &ArtifactGroupRow) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    if g.items.len() > 1 || g.title.is_some() {
        let mut cmd = vec![crate::cli::sibling("agent-status"), "preview".to_string()];
        let n = cmd.len();
        cmd.extend(g.items.iter().filter_map(|i| open::file(&i.target, i.temporary).ok()).map(|p| p.to_string_lossy().into_owned()));
        if cmd.len() == n {
            return Err("none of the set's files is here".into());
        }
        return desk.popup(&cmd, g.title.as_deref().unwrap_or(&g.name), false).map_err(io);
    }
    let i = g.items.first().ok_or("nothing in it")?;
    let target = open::target(&i.kind, &i.target, i.temporary).map_err(|r| r.words())?;
    if let Target::File(p) = &target
        && open::look(p) == Look::Text
        && desk.edit(p, false).is_ok()
    {
        return Ok(());
    }
    match desk.display() {
        Display::Local => desk.open(&target).map_err(io),
        Display::Ssh => Err("no display here (ssh)".into()),
        Display::None => Err("no display here".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewmodel::ArtifactRow;

    fn g(name: &str, title: Option<&str>, items: &[(&str, &str)]) -> ArtifactGroupRow {
        ArtifactGroupRow {
            name: name.into(),
            title: title.map(str::to_string),
            items: items.iter().map(|(k, t)| ArtifactRow { kind: k.to_string(), name: name.into(), target: t.to_string(), ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn rows_keep_the_panes_numbers_and_name_what_they_open() {
        let mut vm = ViewModel { session: "s1".into(), ..Default::default() };
        vm.artifacts = vec![g("c", None, &[("commit", "eb291a7")]), g("doc", None, &[("doc", "/w/it's #1.md")]), g("pick", Some("which?"), &[("picture", "/w/a.png"), ("picture", "/w/b.png")])];
        let a = args(&vm, &["/bin/as".into()], Some("/dev/pts/3"), "%5", Some("%9")).unwrap();
        let at = a.iter().position(|x| x == "/dev/pts/3").unwrap() + 1;
        // the commit is 1 in the pane and opens nothing: no row
        assert_eq!((a[at].trim(), a[at + 1].as_str()), ("doc     it's ##1.md", "2"));
        assert!(a[at + 2].starts_with("run-shell -b \"'/bin/as' 'open-artifact' 's1' '") && a[at + 2].ends_with("' '%5'\""), "{}", a[at + 2]);
        assert!(!a[at + 2].contains("it's"), "never a name in a command");
        assert_eq!(a[at + 4], "3");
        assert_eq!(a[at + 6..], ["", "  go to the pane", "g", "select-pane -t %9"]);
        // the key stands when something newer comes before it
        let k = key(&vm.artifacts[1]);
        vm.artifacts.insert(0, g("new", None, &[("doc", "/w/new.md")]));
        assert_eq!(vm.artifacts.iter().position(|x| key(x) == k), Some(2));
        vm.artifacts.retain(|x| !opens(x));
        assert_eq!(args(&vm, &["/bin/as".into()], None, "%5", None), None);
    }

    #[test]
    fn tmux_words_are_quoted() {
        assert_eq!(tmux_quote(r#"a "b" $c \d #e"#), r#""a \"b\" \$c \\d ####e""#);
    }
}
