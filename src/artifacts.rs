//! What a session made for its owner to open: pages published, files sent, documents
//! and pictures written, commits and merges on the main branch, and what the agents name
//! themselves (`artifact: …`). Hooks record them (`from_tool`), posts add to them, and
//! `groups` gathers them into named sets (a set of pictures to choose between).

use crate::model::Session;
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtKind {
    Page,
    Sent,
    Picture,
    Doc,
    Commit,
    Merge,
    Push,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    pub ts: f64,
    pub agent: String,
    pub kind: ArtKind,
    pub name: String,
    pub target: String,
    pub what: Option<String>,
    pub group: Option<String>,
    pub temporary: bool,
    /// Handed to the user, or named for them by an agent: not only seen by a hook.
    pub given: bool,
    /// Surely the session's own work, not a look at something else.
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub title: Option<String>,
    pub items: Vec<Artifact>,
    /// A panel declared with `pin`: its pictures stay drawn.
    pub pinned: bool,
}

impl ArtKind {
    pub fn name(self) -> &'static str {
        match self {
            ArtKind::Page => "page",
            ArtKind::Sent => "sent",
            ArtKind::Picture => "picture",
            ArtKind::Doc => "doc",
            ArtKind::Commit => "commit",
            ArtKind::Merge => "merge",
            ArtKind::Push => "push",
        }
    }
    fn from_name(s: &str) -> Option<ArtKind> {
        Some(match s {
            "page" => ArtKind::Page,
            "sent" => ArtKind::Sent,
            "picture" => ArtKind::Picture,
            "doc" => ArtKind::Doc,
            "commit" => ArtKind::Commit,
            "merge" => ArtKind::Merge,
            "push" => ArtKind::Push,
            _ => return None,
        })
    }
}

impl Group {
    /// When the set last changed: its newest item.
    pub fn ts(&self) -> f64 {
        self.items.iter().map(|a| a.ts).fold(0.0, f64::max)
    }
}

const PICTURES: &[&str] = &["png", "jpg", "jpeg", "svg", "webp", "gif"];
const DOCS: &[&str] = &["md", "html", "htm", "pdf"];

fn ext(path: &str) -> String {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn basename(path: &str) -> String {
    std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path).to_string()
}

fn temporary(path: &str) -> bool {
    path.starts_with("/tmp/") || path.starts_with("/dev/shm/")
}

/// A document the user may open: not code, not the repo's own instructions, not memory.
fn is_document(path: &str) -> bool {
    let p = std::path::Path::new(path);
    let name = basename(path);
    DOCS.contains(&ext(path).as_str())
        && !matches!(name.as_str(), "README.md" | "AGENTS.md" | "CLAUDE.md" | "SKILL.md" | "MEMORY.md" | "CHANGELOG.md")
        && !p.components().any(|c| matches!(c.as_os_str().to_str(), Some("src" | "tests" | "test" | ".claude" | "node_modules")))
}

fn event(kind: ArtKind, name: String, target: String, what: Option<String>, group: Option<String>) -> Value {
    let mut v = serde_json::json!({"kind": kind.name(), "name": name, "temporary": temporary(&target), "target": target});
    if let Some(w) = what.filter(|w| !w.trim().is_empty()) {
        v["what"] = Value::String(w);
    }
    if let Some(g) = group.filter(|g| !g.trim().is_empty()) {
        v["group"] = Value::String(g);
    }
    v
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

/// The texts of a tool result: a string, `[{type: text, text}]`, or `{content: [...]}`.
fn texts(v: &Value) -> Vec<String> {
    match v {
        Value::String(t) => vec![t.clone()],
        Value::Array(items) => items.iter().flat_map(texts).collect(),
        Value::Object(o) => match (o.get("text"), o.get("content")) {
            (Some(Value::String(t)), _) => vec![t.clone()],
            (_, Some(c)) => texts(c),
            _ => vec![v.to_string()],
        },
        _ => Vec::new(),
    }
}

fn page(tool: &str, input: &Value, response: &Value) -> Option<Value> {
    let (mut url, mut title, mut slug) = (None, None, s(input, "slug").map(str::to_string));
    for t in texts(response) {
        if let Ok(j) = serde_json::from_str::<Value>(t.trim()) {
            url = url.or_else(|| s(&j, "url").map(str::to_string));
            title = title.or_else(|| s(&j, "title").map(str::to_string));
            slug = slug.or_else(|| s(&j, "slug").map(str::to_string));
        }
        if url.is_none()
            && let Some(i) = t.find("https://")
        {
            let rest = &t[i..];
            let end = rest.find(|c: char| c == '"' || c == '\\' || c.is_whitespace() || c == ')').unwrap_or(rest.len());
            url = Some(rest[..end].to_string());
        }
    }
    let _ = tool;
    let name = s(input, "title")
        .or(s(input, "artifact_title"))
        .map(str::to_string)
        .or(title)
        .or_else(|| slug.as_ref().map(|sl| format!("page {}", sl.split('-').next().unwrap_or(sl))))
        .unwrap_or_else(|| "page".into());
    let target = url.or(slug)?;
    Some(event(ArtKind::Page, name, target, None, None))
}

/// The git commands of a shell command: (folder, subcommand), reading `cd DIR` and `git -C DIR`.
fn git_steps(cmd: &str, cwd: &str) -> Vec<(String, String)> {
    let mut dir = cwd.to_string();
    let mut out = Vec::new();
    let join = |base: &str, d: &str| -> String {
        let d = d.trim_matches(|c| c == '"' || c == '\'');
        let d = crate::panel::expand_home(d);
        if d.starts_with('/') || d.starts_with('~') { d } else { format!("{}/{d}", base.trim_end_matches('/')) }
    };
    for seg in cmd.split(['\n', ';', '|', '&']) {
        let words: Vec<&str> = seg.split_whitespace().collect();
        match words.as_slice() {
            ["cd", d, ..] => dir = join(&dir, d),
            [g, rest @ ..] if *g == "git" || g.ends_with("/git") => {
                let mut here = dir.clone();
                let mut i = 0;
                while i < rest.len() && rest[i].starts_with('-') {
                    if rest[i] == "-C" && i + 1 < rest.len() {
                        here = join(&dir, rest[i + 1]);
                        i += 1;
                    } else if rest[i] == "-c" {
                        i += 1;
                    }
                    i += 1;
                }
                if let Some(sub) = rest.get(i) {
                    out.push((here, sub.to_string()));
                }
            }
            _ => {}
        }
    }
    out
}

fn commit(cmd: &str, cwd: Option<&str>, git: &dyn Fn(&str, &[&str]) -> Option<String>) -> Option<Value> {
    if !cmd.contains("git") {
        return None;
    }
    let steps: Vec<(String, String)> = git_steps(cmd, cwd.unwrap_or(".")).into_iter().filter(|(_, sub)| matches!(sub.as_str(), "commit" | "merge" | "push")).collect();
    let (dir, _) = steps.last()?.clone();
    let branch = git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if !matches!(branch.trim(), "main" | "master") {
        return None;
    }
    let line = git(&dir, &["log", "-1", "--format=%h%x09%s"])?;
    let (hash, subject) = line.trim().split_once('\t')?;
    let made = steps.iter().any(|(_, s)| s != "push");
    let pushed = steps.iter().any(|(_, s)| s == "push");
    let kind = match (made, subject.starts_with("Merge")) {
        (true, true) => ArtKind::Merge,
        (true, false) => ArtKind::Commit,
        (false, _) => ArtKind::Push,
    };
    let what = (made && pushed).then(|| "pushed".to_string());
    Some(event(kind, subject.to_string(), hash.to_string(), what, None))
}

fn is_picture(path: &str) -> bool {
    PICTURES.contains(&ext(path).as_str())
}

/// Picture events, each with whether it is surely the session's own: one alone, several as a
/// set.
fn pictures(paths: Vec<(String, bool)>, set: String) -> Vec<Value> {
    let group = (paths.len() > 1).then_some(set);
    paths.into_iter().map(|(p, own)| marked(event(ArtKind::Picture, basename(&p), p, None, group.clone()), own)).collect()
}

fn marked(mut event: Value, own: bool) -> Value {
    if own {
        event["own"] = Value::Bool(true);
    }
    event
}

/// What a picture can be a picture of: other pictures, videos, pages.
const SHOWN: &[&str] = &["png", "jpg", "jpeg", "svg", "webp", "gif", "mp4", "webm", "mkv", "mov", "html", "htm", "pdf"];
/// Commands that name files and make none.
const ONLY_NAMES: &[&str] = &["ls", "rm", "file", "stat", "du", "wc", "identify", "test", "["];
/// From a command's end until its hook looks at the files it wrote: the hook's time limit.
const HOOK_SECS: f64 = 5.0;
/// How lately a picture was written that a command made, when nothing says how long it ran.
const JUST_MADE_SECS: f64 = 60.0;

/// What a script in quotes comes after: `bash -c '…'`, `nix-shell --run "…"`.
const RUNS: &[&str] = &["-c", "-lc", "-ic", "--run", "--command", "eval"];

/// The commands of a shell line, or of several: cut where the shell would, in a script in
/// quotes too, but not in any other quotes. A quote closes with its line at the latest, so
/// that an apostrophe in a text costs no more than that line.
fn commands(cmd: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in cmd.split('\n') {
        let (mut from, mut quote, mut escaped) = (0, None, false);
        let mut scripts: Vec<char> = Vec::new();
        for (i, c) in line.char_indices() {
            match (quote, c) {
                _ if escaped => escaped = false,
                (Some('"') | None, '\\') => escaped = true,
                (Some(q), c) if c == q => quote = None,
                (None, c) if scripts.last() == Some(&c) => {
                    scripts.pop();
                }
                (None, '"' | '\'') => {
                    if line[..i].split_whitespace().last().is_some_and(|w| RUNS.contains(&w)) { scripts.push(c) } else { quote = Some(c) }
                }
                (None, ';' | '|' | '&') => {
                    out.push(&line[from..i]);
                    from = i + 1;
                }
                _ => {}
            }
        }
        out.push(&line[from..]);
    }
    out
}

/// Whether a command that has just ended after `took` seconds wrote this file.
fn written(file: &Path, took: Option<f64>) -> bool {
    let since = std::time::Duration::from_secs_f64(took.map_or(JUST_MADE_SECS, |t| t.max(0.0) + HOOK_SECS));
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t.elapsed().is_ok_and(|e| e < since)))
}

/// A path without `.` and `..`.
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => drop(out.pop()),
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// `NAME=value`, a command by itself: a folder's name for those after it.
fn assigned(command: &str) -> Option<(&str, &str)> {
    let line = command.trim();
    let (name, value) = line.strip_prefix("export ").unwrap_or(line).trim_start().split_once('=')?;
    let value = value.trim_matches(['"', '\'']);
    let is_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (is_name && !value.is_empty() && !value.contains([' ', '\t', '(', '`'])).then_some((name, value))
}

/// One command of a line: whether it can make a file, the pictures, videos and pages it
/// shows or makes, every other path it names, and whether it names an address.
struct Part {
    makes: bool,
    files: Vec<PathBuf>,
    paths: Vec<PathBuf>,
    address: bool,
}

/// The pictures a shell command names and has `written` (`magick a.svg out.png`), but for
/// looks at another project. One whose name only its script knows is not seen.
fn pictures_made(cmd: &str, cwd: Option<&str>, written: &dyn Fn(&Path) -> bool) -> Vec<Value> {
    let own = PathBuf::from(cwd.unwrap_or("/"));
    let mut dir = own.clone();
    let mut names: Vec<(&str, &str)> = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    for seg in commands(cmd) {
        let whole = |w: &str| names.iter().rev().fold(w.to_string(), |w, (n, v)| w.replace(&format!("${{{n}}}"), v).replace(&format!("${n}/"), &format!("{v}/")));
        let words: Vec<String> = seg.split([' ', '\t', '=', '>', '"', '\'', '(', ')', ',']).filter(|w| !w.is_empty()).map(whole).collect();
        let at = |w: &str| plain(&dir.join(crate::panel::expand_home(w)));
        let mut part = Part { makes: !words.first().is_some_and(|w| ONLY_NAMES.contains(&w.as_str())), files: Vec::new(), paths: Vec::new(), address: false };
        for w in words.iter().map(|w| w.strip_prefix("file://").unwrap_or(w)) {
            if w.contains("://") {
                part.address = true;
            } else if SHOWN.contains(&ext(w).as_str()) {
                part.files.push(at(w));
            } else if w.contains(['/', '.']) && !w.starts_with('-') {
                part.paths.push(at(w));
            }
        }
        if let [cd, d, ..] = words.as_slice()
            && cd == "cd"
        {
            dir = at(d);
            part.makes = false;
        }
        parts.push(part);
        names.extend(assigned(seg));
    }
    let mut made: Vec<(PathBuf, bool)> = Vec::new();
    let mut looks: Vec<PathBuf> = Vec::new();
    // whether the line names anything of another project
    let mut theirs: Option<bool> = None;
    for p in parts.iter().flat_map(|p| &p.files) {
        if made.iter().any(|m| m.0 == *p) || looks.contains(p) || !is_picture(&p.to_string_lossy()) || !written(p) {
            continue;
        }
        // the first command that names it and can have made it, and what else that one names
        let by = parts.iter().find(|x| x.makes && x.files.contains(p));
        let from = by.map_or(&[][..], |x| &x.files);
        let (seen, from): (Vec<_>, Vec<_>) = from.iter().filter(|f| *f != p).cloned().partition(|f| looks.contains(f));
        let look = if from.is_empty() { !seen.is_empty() } else { is_look(p, &from, &own) };
        if look && !ours(p, &own) {
            looks.push(p.clone());
            continue;
        }
        let mine = |f: &PathBuf| made.iter().find(|m| m.0 == *f).map_or_else(|| ours(f, &own), |m| m.1);
        let shown = seen.is_empty() && from.iter().all(mine) && by.is_none_or(|x| !x.address);
        let sign = || ours(p, &own) || !from.is_empty() || by.is_some_and(|x| x.paths.iter().any(|f| f.is_file() && ours(f, &own)));
        let foreign = || parts.iter().any(|x| x.files.iter().chain(&x.paths).any(|f| elsewhere(f, &own)));
        let sure = shown && sign() && !*theirs.get_or_insert_with(foreign);
        made.push((p.clone(), sure));
    }
    let folder = made.first().and_then(|p| p.0.parent()).map(|d| basename(&d.to_string_lossy())).unwrap_or_default();
    pictures(made.into_iter().map(|(p, own)| (p.to_string_lossy().into_owned(), own)).collect(), format!("pictures in {folder}"))
}

/// A temporary picture made only from what another project has to show is a look at that
/// project, not something this one (at `own`) made.
fn is_look(made: &Path, from: &[PathBuf], own: &Path) -> bool {
    temporary(&made.to_string_lossy()) && !from.is_empty() && from.iter().all(|f| elsewhere(f, own))
}

/// Whether a file or folder is part of another project than the one at `own`.
fn elsewhere(file: &Path, own: &Path) -> bool {
    project_of(file).is_some_and(|t| !file.starts_with(own) && !own.starts_with(&t) && project_of(own) != Some(t))
}

/// Whether a file is in the session's own project: the one `own` is in, or that folder with
/// all it holds, but for the user's whole home.
fn ours(file: &Path, own: &Path) -> bool {
    let home = std::env::var("HOME").unwrap_or_default();
    let folder = file.starts_with(own) && !temporary(&own.to_string_lossy()) && !Path::new(&home).starts_with(own);
    file.parent().is_some_and(Path::exists) && (folder || project_of(own).is_some_and(|p| project_of(file) == Some(p)))
}

/// The folder of the git project `dir` is in: the main one, for a linked working copy.
fn project_of(dir: &Path) -> Option<PathBuf> {
    let root = dir.ancestors().find(|d| d.join(".git").exists())?;
    // a linked copy's `.git` is a file that names its place in the main one's
    let main = std::fs::read_to_string(root.join(".git")).ok().and_then(|t| Some(t.strip_prefix("gitdir:")?.trim().split_once("/.git/worktrees/")?.0.into()));
    Some(main.unwrap_or_else(|| root.to_path_buf()))
}

/// The `artifact` events a finished tool call makes, if any. `took` is how long it ran, when
/// Claude Code says; `git(dir, args)` runs git (only for a shell command that commits, merges
/// or pushes).
pub fn from_tool(tool: &str, input: &Value, response: &Value, took: Option<f64>, cwd: Option<&str>, git: &dyn Fn(&str, &[&str]) -> Option<String>) -> Vec<Value> {
    match tool {
        "SendUserFile" => {
            let files: Vec<&str> = input.get("files").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let caption = s(input, "caption").map(str::to_string);
            let several = files.len() > 1;
            files
                .iter()
                .map(|f| {
                    let (what, group) = if several { (None, caption.clone()) } else { (caption.clone(), None) };
                    event(ArtKind::Sent, basename(f), f.to_string(), what, group)
                })
                .collect()
        }
        "Write" => {
            let Some(p) = s(input, "file_path") else { return Vec::new() };
            if is_picture(p) {
                // its own drawing
                let own = !elsewhere(Path::new(p), Path::new(cwd.unwrap_or("/")));
                vec![marked(event(ArtKind::Picture, basename(p), p.to_string(), None, None), own)]
            } else if is_document(p) {
                vec![event(ArtKind::Doc, basename(p), p.to_string(), None, None)]
            } else {
                Vec::new()
            }
        }
        "Bash" => {
            let Some(c) = s(input, "command") else { return Vec::new() };
            commit(c, cwd, git).into_iter().chain(pictures_made(c, cwd, &|p| written(p, took))).collect()
        }
        // pictures sent to a page: the local files
        t if t.ends_with("__upload_asset") => {
            let files = input.get("files").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let pics = files.iter().filter_map(|f| s(f, "path")).filter(|p| p.starts_with('/') && is_picture(p)).map(|p| (p.to_string(), true)).collect();
            let page = s(input, "slug").map(|sl| sl.split('-').next().unwrap_or(sl));
            pictures(pics, page.map_or("uploaded".into(), |p| format!("uploaded to page {p}")))
        }
        t if ["__publish_version", "__publish_files", "__edit_version", "__create_from_type"].iter().any(|e| t.ends_with(e)) => page(t, input, response).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// git, run in `dir` with a one-second budget; None on any failure.
pub fn run_git(dir: &str, args: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("git").arg("-C").arg(dir).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() > std::time::Duration::from_secs(1) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
            Err(_) => return None,
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(child.stdout.as_mut()?, &mut out).ok()?;
    Some(out.trim().to_string())
}

/// An `artifact` event's data as an artifact.
pub fn from_event(ts: f64, agent: &str, d: &Value) -> Option<Artifact> {
    let kind = ArtKind::from_name(s(d, "kind")?)?;
    let target = s(d, "target").unwrap_or("").to_string();
    Some(Artifact {
        ts,
        agent: agent.to_string(),
        kind,
        name: s(d, "name").map(str::to_string).unwrap_or_else(|| basename(&target)),
        temporary: d.get("temporary").and_then(Value::as_bool).unwrap_or_else(|| temporary(&target)),
        target,
        what: s(d, "what").map(str::to_string),
        group: s(d, "group").map(str::to_string),
        given: kind == ArtKind::Sent,
        own: kind == ArtKind::Sent || d.get("own").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// A target's kind, for what an agent names itself.
fn kind_of_target(target: &str) -> ArtKind {
    if target.starts_with("http://") || target.starts_with("https://") {
        ArtKind::Page
    } else if is_picture(target) {
        ArtKind::Picture
    } else {
        ArtKind::Doc
    }
}

/// What a posted `artifact:` line names: one item, or a set of `label=path` pictures with a title.
pub fn from_post(ts: f64, agent: &str, p: &crate::format::PostedArtifact) -> (Vec<Artifact>, Option<String>) {
    let text = p.text.trim();
    let mk = |target: &str, name: String, what: Option<String>| Artifact {
        ts,
        agent: agent.to_string(),
        kind: kind_of_target(target),
        name,
        target: target.to_string(),
        what,
        group: p.group.clone(),
        temporary: temporary(target),
        given: true,
        own: true,
    };
    let set = p.group.is_some() && (text.contains('"') || text.split_whitespace().filter(|w| w.contains('=')).count() >= 1);
    if set {
        let spec = crate::panel::parse_spec(&format!("gallery {text}"));
        let items = crate::panel::pictures(&spec, None)
            .into_iter()
            .map(|(label, path)| {
                let name = if label.is_empty() { basename(&path) } else { label };
                mk(&path, name, None)
            })
            .collect();
        return (items, spec.title);
    }
    let (target, what) = text.split_once(" — ").or_else(|| text.split_once(" - ")).map_or((text, None), |(a, b)| (a.trim(), Some(b.trim().to_string())));
    let target = crate::panel::expand_home(target);
    let name = if target.starts_with("http") { what.clone().unwrap_or_else(|| target.clone()) } else { basename(&target) };
    // a link is named by what it is: said once
    let what = what.filter(|w| *w != name);
    (vec![mk(&target, name, what)], None)
}

/// Add one, keeping one per target: a later one moves it to its time, and a push of a
/// listed commit marks that commit pushed.
pub fn add(list: &mut Vec<Artifact>, mut a: Artifact) {
    if !a.target.is_empty()
        && let Some(i) = list.iter().position(|o| o.target == a.target)
    {
        let old = list.remove(i);
        if a.kind == ArtKind::Push && matches!(old.kind, ArtKind::Commit | ArtKind::Merge) {
            a.kind = old.kind;
            a.name = old.name.clone();
            a.what = Some("pushed".into());
        }
        if a.what.is_none() {
            a.what = old.what;
        }
        // a file handed over leaves the set its folder's pictures are in
        if a.group.is_none() && (old.given || !a.given) {
            a.group = old.group;
        }
        // written again it is what the last command made of it, but one they were given stays
        a.own |= old.given;
        a.given |= old.given;
    }
    list.push(a);
}

/// Everything made, in named sets, newest first. An artifact outside a set is a set of
/// one named after it; an `options`/`gallery` panel is a set named by its id.
pub fn groups(s: &Session) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for a in s.artifacts.iter() {
        match &a.group {
            Some(g) => match out.iter_mut().find(|x| x.name == *g && x.items.iter().all(|i| i.group.as_deref() == Some(g))) {
                Some(x) => x.items.push(a.clone()),
                None => out.push(Group { name: g.clone(), title: s.artifact_titles.get(g).cloned(), items: vec![a.clone()], pinned: false }),
            },
            None => out.push(Group { name: a.name.clone(), title: None, items: vec![a.clone()], pinned: false }),
        }
    }
    for a in std::iter::once(s.main()).chain(s.helpers()) {
        for (id, spec) in crate::panel::declared(&a.fields, &a.set_at).into_iter().filter(|(_, sp)| sp.group) {
            let key = format!("x.{id}");
            let value: Option<Vec<String>> = a.fields.get(&key).map(|f| match f {
                crate::format::Field::Text(t) => vec![t.clone()],
                crate::format::Field::List(l) => l.clone(),
            });
            let ts = a.set_at.get(&key).copied().unwrap_or(0.0).max(a.set_at.get(&format!("panel.{id}")).copied().unwrap_or(0.0));
            let items = crate::panel::pictures(&spec, value.as_deref())
                .into_iter()
                .map(|(label, path)| Artifact {
                    ts,
                    agent: a.id.clone(),
                    kind: ArtKind::Picture,
                    name: if label.is_empty() { basename(&path) } else { label },
                    temporary: temporary(&path),
                    target: path,
                    what: None,
                    group: Some(id.clone()),
                    given: true,
                    own: true,
                })
                .collect();
            out.push(Group { name: id, title: spec.title.clone(), items, pinned: spec.pin });
        }
    }
    for g in out.iter_mut() {
        g.items.sort_by(|x, y| x.ts.total_cmp(&y.ts));
    }
    out.sort_by(|a, b| b.ts().total_cmp(&a.ts()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MAIN;
    use crate::store::Event;
    use serde_json::json;

    fn no_git(_: &str, _: &[&str]) -> Option<String> {
        None
    }
    fn ev(ts: f64, agent: &str, kind: &str, data: Value) -> Event {
        Event { v: 2, ts, session: "s".into(), agent: agent.into(), kind: kind.into(), data }
    }
    fn st(ts: f64, agent: &str, text: &str) -> Event {
        ev(ts, agent, "status", serde_json::to_value(crate::format::parse(text)).unwrap())
    }

    /// What a tool call made, with no word on how long it ran.
    fn made(tool: &str, input: &Value, response: &Value, cwd: Option<&str>, git: &dyn Fn(&str, &[&str]) -> Option<String>) -> Vec<Value> {
        from_tool(tool, input, response, None, cwd, git)
    }
    fn names(v: &[Value]) -> Vec<String> {
        v.iter().map(|x| x["name"].as_str().unwrap().to_string()).collect()
    }
    fn written(path: &std::path::Path, secs_ago: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(secs_ago);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn sent_files_become_one_group_named_by_caption() {
        let ev = made("SendUserFile", &json!({"files": ["/tmp/a.png", "/w/b.png"], "caption": "header options"}), &json!(null), Some("/w"), &no_git);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0]["kind"], "sent");
        assert_eq!(ev[0]["group"], "header options");
        assert_eq!(ev[0]["temporary"], true);
        assert_eq!(ev[1]["temporary"], false);
        let one = made("SendUserFile", &json!({"files": ["/w/r.pdf"], "caption": "the report"}), &json!(null), Some("/w"), &no_git);
        assert_eq!((one[0]["name"].as_str(), one[0]["what"].as_str(), one[0].get("group")), (Some("r.pdf"), Some("the report"), None));
    }

    #[test]
    fn a_published_page_keeps_its_link() {
        let resp = json!([{"type":"text","text":"{\"url\":\"https://claude.ai/artifact/abc\",\"title\":\"Sheet density\"}"}]);
        let ev = made("mcp__claude-artifacts__publish_version", &json!({"title": "Sheet density"}), &resp, None, &no_git);
        assert_eq!((ev[0]["kind"].as_str(), ev[0]["target"].as_str()), (Some("page"), Some("https://claude.ai/artifact/abc")));
        assert_eq!(ev[0]["name"], "Sheet density");
        // a republish of files: no title in the input, the slug in the result
        let resp = json!([{"type":"text","text":"{\"authorship_notice\":\"x\",\"slug\":\"29e858c7-03de\",\"url\":\"https://claude.ai/artifact/6B9T\"}"}]);
        let ev = made("mcp__claude-artifacts__publish_files", &json!({"slug": "29e858c7-03de", "files": []}), &resp, None, &no_git);
        assert_eq!((ev[0]["target"].as_str(), ev[0]["name"].as_str()), (Some("https://claude.ai/artifact/6B9T"), Some("page 29e858c7")));
    }

    #[test]
    fn documents_and_pictures_written_count_code_does_not() {
        for (p, k) in [
            ("/w/RANKED.md", Some("doc")),
            ("/w/r.html", Some("doc")),
            ("/w/x.pdf", Some("doc")),
            ("/w/s.png", Some("picture")),
            ("/w/src/a.rs", None),
            ("/w/README.md", None),
            ("/w/AGENTS.md", None),
            ("/w/src/notes.md", None),
            ("/home/u/.claude/projects/p/memory/x.md", None),
            ("/w/skill/SKILL.md", None),
        ] {
            let ev = made("Write", &json!({"file_path": p}), &json!({}), Some("/w"), &no_git);
            assert_eq!(ev.first().map(|e| e["kind"].as_str().unwrap()), k, "{p}");
        }
    }

    #[test]
    fn commits_and_merges_only_on_the_main_branch() {
        let git = |_: &str, args: &[&str]| Some(match args[0] { "rev-parse" => "main".into(), _ => "45d97ae\tMerge branch 'size-phone'".into() });
        let ev = made("Bash", &json!({"command": "git merge size-phone"}), &json!({"stdout": ""}), Some("/w"), &git);
        assert_eq!((ev[0]["kind"].as_str(), ev[0]["target"].as_str()), (Some("merge"), Some("45d97ae")));
        let on_branch = |_: &str, args: &[&str]| Some(if args[0] == "rev-parse" { "fix-x".into() } else { "1\tx".into() });
        assert!(made("Bash", &json!({"command": "git commit -m x"}), &json!({}), Some("/w"), &on_branch).is_empty());
        // ordinary commands never ask git
        let never = |_: &str, _: &[&str]| -> Option<String> { panic!("asked git") };
        assert!(made("Bash", &json!({"command": "cargo test && git status"}), &json!({}), Some("/w"), &never).is_empty());
    }

    #[test]
    fn git_runs_where_the_command_says() {
        let seen = std::cell::RefCell::new(Vec::new());
        let git = |dir: &str, args: &[&str]| {
            seen.borrow_mut().push(dir.to_string());
            Some(if args[0] == "rev-parse" { "main".into() } else { "abc1234\tfix: x".into() })
        };
        made("Bash", &json!({"command": "cd /repo/wt && git commit -qm x && git push"}), &json!({}), Some("/w"), &git);
        made("Bash", &json!({"command": "git -C /other merge b"}), &json!({}), Some("/w"), &git);
        assert_eq!(seen.borrow()[0], "/repo/wt");
        assert_eq!(seen.borrow()[2], "/other");
        let ev = made("Bash", &json!({"command": "git commit -m y && git push origin main"}), &json!({}), Some("/w"), &git);
        assert_eq!((ev.len(), ev[0]["kind"].as_str(), ev[0]["what"].as_str()), (1, Some("commit"), Some("pushed")));
    }

    #[test]
    fn posted_artifacts_and_option_panels_form_named_groups() {
        let s = Session::from_events(
            "s",
            &[st(1.0, MAIN, "artifact: /w/RANKED.md — ranked size cuts\nartifact pick: a=/w/a.png b=/w/b.png \"pick a header\"\npanel opts: options x=/w/x.png y=/w/y.png \"which footer?\"\npanel cmp: compare t=/w/t.png c=/w/c.png")],
        );
        let g = groups(&s);
        let mut names: Vec<&str> = g.iter().map(|g| g.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["RANKED.md", "opts", "pick"]);
        let pick = g.iter().find(|g| g.name == "pick").unwrap();
        assert_eq!((pick.title.as_deref(), pick.items.len()), (Some("pick a header"), 2));
        let opts = g.iter().find(|g| g.name == "opts").unwrap();
        assert_eq!((opts.items[0].name.as_str(), opts.items[0].kind), ("x", ArtKind::Picture));
        let doc = g.iter().find(|g| g.name == "RANKED.md").unwrap();
        assert_eq!((doc.items[0].kind, doc.items[0].what.as_deref()), (ArtKind::Doc, Some("ranked size cuts")));
    }

    #[test]
    fn the_same_target_is_one_artifact() {
        let page = |ts: f64| ev(ts, MAIN, "artifact", json!({"kind": "page", "name": "Sheet", "target": "https://claude.ai/artifact/x", "temporary": false}));
        let s = Session::from_events(
            "s",
            &[
                page(1.0),
                ev(2.0, MAIN, "artifact", json!({"kind": "merge", "name": "Merge branch 'a'", "target": "45d97ae", "temporary": false})),
                page(3.0),
                ev(4.0, MAIN, "artifact", json!({"kind": "push", "name": "Merge branch 'a'", "target": "45d97ae", "temporary": false})),
            ],
        );
        assert_eq!(s.artifacts.len(), 2);
        let m = s.artifacts.iter().find(|a| a.target == "45d97ae").unwrap();
        assert_eq!((m.kind, m.what.as_deref()), (ArtKind::Merge, Some("pushed")));
        assert_eq!(s.artifacts.iter().find(|a| a.kind == ArtKind::Page).unwrap().ts, 3.0);
        // newest first
        assert_eq!(groups(&s)[0].items[0].target, "45d97ae");
    }

    #[test]
    fn uploaded_and_made_pictures_are_recorded() {
        let d = tempfile::tempdir().unwrap();
        let cwd = d.path().to_str().unwrap();
        for f in ["a.png", "b.png", "old.png"] {
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        std::fs::File::options().write(true).open(d.path().join("old.png")).unwrap().set_modified(old).unwrap();
        let up = made("mcp__claude-artifacts__upload_asset", &json!({"slug": "365f17fa-ebab", "files": [{"name": "n", "path": "/s/a.png"}, {"path": "/s/b.png"}, {"path": "/s/x.css"}]}), &Value::Null, None, &no_git);
        assert_eq!(names(&up), ["a.png", "b.png"]);
        assert_eq!(up[0]["group"], "uploaded to page 365f17fa");
        let bash = |c: &str| made("Bash", &json!({"command": c}), &Value::Null, Some(cwd), &no_git);
        // named and new; not one from before, not one that isn't there
        assert_eq!(names(&bash("magick old.png a.png && shot --out=b.png; ls gone.png")), ["a.png", "b.png"]);
        let one = bash("shot > a.png");
        assert_eq!((one.len(), one[0].get("group")), (1, None));
        assert!(bash("python3 draw.py").is_empty());
    }

    /// The session's project `mine`, another one, `other`, and a scratch folder.
    fn two_projects() -> tempfile::TempDir {
        // what is temporary is told by its place, wherever this build keeps its own
        let d = tempfile::tempdir_in("/tmp").unwrap();
        let at = |p: &str| d.path().join(p);
        for p in ["other/.git", "mine/.git", "scratch"] {
            std::fs::create_dir_all(at(p)).unwrap();
        }
        for p in ["other/shots/phone.png", "other/shots/card.png", "other/demo.mp4", "other/tools/draw.py", "mine/docs/own.png", "mine/tools/draw.py", "loose/photo.png", "scratch/sheet.py"] {
            written(&at(p), 9000);
        }
        // a second working copy of this project, beside it
        written(&at("copy/shot.png"), 9000);
        std::fs::write(at("copy/.git"), format!("gitdir: {}\n", at("mine/.git/worktrees/copy").display())).unwrap();
        d
    }

    /// The pictures listed after `c`, run in the scratch folder, wrote `out`; `@` is the
    /// folder that holds them all. With each, whether it is surely the session's own.
    fn listed(d: &tempfile::TempDir, c: &str, out: &[&str]) -> Vec<(String, bool)> {
        let scratch = d.path().join("scratch");
        for o in out {
            written(&scratch.join(o), 0);
        }
        let c = c.replace("@", &format!("{}/", d.path().display()));
        let made = from_tool("Bash", &json!({"command": format!("cd {}; {c}", scratch.display())}), &Value::Null, Some(1.0), d.path().join("mine").to_str(), &no_git);
        made.iter().map(|x| (x["name"].as_str().unwrap().to_string(), x["own"] == json!(true))).collect()
    }

    /// The pane draws large what is surely the session's own: made by a command that names a
    /// file of its project, and nothing from elsewhere. In doubt it is only listed.
    #[test]
    fn a_picture_is_the_sessions_own_only_when_its_command_shows_it() {
        let d = two_projects();
        for (c, out) in [
            ("magick @mine/docs/own.png a.png", vec!["a.png"]),
            ("magick @copy/shot.png a.png", vec!["a.png"]),
            ("D=@mine/docs; magick $D/own.png ${D}/own.png +append a.png", vec!["a.png"]),
            ("cd @mine && python3 tools/draw.py --out @scratch/a.png", vec!["a.png"]),
            ("magick @mine/docs/own.png a.png && magick a.png -resize 50% b.png", vec!["a.png", "b.png"]),
            ("magick @mine/docs/own.png -resize 50% ../mine/docs/new.png", vec!["../mine/docs/new.png"]),
            ("shot > ../mine/docs/new.png", vec!["../mine/docs/new.png"]),
        ] {
            assert_eq!(listed(&d, c, &out), out.iter().map(|o| (basename(o), true)).collect::<Vec<_>>(), "{c}");
        }
        for (c, out) in [
            ("shot > a.png", "a.png"),
            ("python3 sheet.py a.png", "a.png"),
            ("python3 - <<'E'\nfrom PIL import Image\nim = Image.open('@other/shots/card.png')\nim.save('a.png')\nE", "a.png"),
            ("git -C @other show HEAD:shots/card.png > a.png", "a.png"),
            ("chromium --headless --screenshot=a.png http://localhost:8080", "a.png"),
            ("node @mine/tools/draw.py http://localhost:8080 a.png", "a.png"),
            ("adb exec-out screencap -p > a.png", "a.png"),
            ("adb install @mine/docs/own.png; adb exec-out screencap -p > a.png", "a.png"),
            ("magick @mine/docs/own.png @other/shots/card.png +append a.png", "a.png"),
            ("O=@other; magick @mine/docs/own.png $O/shots/card.png +append a.png", "a.png"),
            ("magick @mine/docs/own.png $SHOTS/card.png +append a.png", "a.png"),
            ("magick @loose/photo.png a.png", "a.png"),
            ("python3 @other/tools/draw.py --out a.png", "a.png"),
            ("cp @other/shots/card.png ../mine/docs/new.png", "../mine/docs/new.png"),
        ] {
            assert_eq!(listed(&d, c, &[out]), [(basename(out), false)], "{c}");
        }
        // a script that opens another project's is one command with all its lines
        let mixed = "python3 - <<'E'\nImage.open('@other/shots/card.png').paste(Image.open('@mine/docs/own.png')).save('a.png')\nE";
        assert_eq!(listed(&d, mixed, &["a.png"]), [("a.png".to_string(), false)]);
        // what the agent draws itself, and what it puts on a page
        let write = |p: String| made("Write", &json!({"file_path": p}), &Value::Null, d.path().join("mine").to_str(), &no_git)[0]["own"] == json!(true);
        let at = |p: &str| d.path().join(p).to_string_lossy().into_owned();
        assert!(write(at("scratch/icon.svg")) && write(at("mine/icon.svg")) && !write(at("other/icon.svg")));
        assert_eq!(made("mcp__x__upload_asset", &json!({"files": [{"path": "/tmp/a.png"}]}), &Value::Null, None, &no_git)[0]["own"], json!(true));
    }

    /// A sheet of another project's screenshots, made to look at them, is nothing the
    /// session made; what it really made stays, whatever it made it from.
    #[test]
    fn a_look_at_another_projects_pictures_is_not_recorded() {
        let d = two_projects();
        let at = |p: &str| d.path().join(p);
        let run = |c: &str, out: &[&str]| listed(&d, c, out).into_iter().map(|x| x.0).collect::<Vec<_>>();
        // as it happened: two of its screenshots side by side, one made smaller, and then listed
        let sheets = "ffmpeg -v error -y -i @other/shots/phone.png -i @other/shots/card.png -filter_complex \"[0]scale=-1:1100[a];[1]scale=-1:1100[b];[a][b]hstack\" car1.png; ffmpeg -i @other/shots/card.png -vf scale=1200:-1 car2.png; ls -la car1.png car2.png";
        assert!(run(sheets, &["car1.png", "car2.png"]).is_empty());
        for (c, out) in [
            ("cp @other/shots/card.png a.png", "a.png"),
            ("montage @other/shots/*.png -tile 4x sheet.png", "sheet.png"),
            ("for n in phone card; do magick @other/shots/$n.png +append row.png; done", "row.png"),
            ("ffmpeg -i @other/demo.mp4 -frames 1 frame.png", "frame.png"),
            ("chrome --headless --screenshot=page.png file://@other/index.html", "page.png"),
            ("rm -f a.png; cp @other/shots/card.png a.png", "a.png"),
            ("S=@other/shots; magick $S/card.png a.png", "a.png"),
            ("export S=\"@other/shots\"\nmagick ${S}/card.png a.png", "a.png"),
            ("magick ../other/shots/card.png a.png", "a.png"),
        ] {
            assert!(run(c, &[out]).is_empty(), "{c}");
        }
        assert!(run("magick @other/shots/card.png a.png && magick a.png -resize 50% b.png", &["a.png", "b.png"]).is_empty(), "a look at a look");
        for (c, out) in [
            ("magick @mine/docs/own.png small.png", "small.png"),
            ("magick @copy/shot.png small.png", "small.png"),
            ("magick @loose/photo.png crop.png", "crop.png"),
            ("magick @mine/docs/own.png @other/shots/card.png +append both.png", "both.png"),
            ("python3 @other/tools/draw.py --out drawn.png", "drawn.png"),
            ("shot > a.png", "a.png"),
            ("python3 @other/tools/draw.py; ls -la drawn.png", "drawn.png"),
            ("omnibin-shell bash -c 'cd @mine; magick docs/own.png @scratch/small.png' 2>&1 | grep -v omnibin", "small.png"),
            // a quote left open is a word with an apostrophe, and ends with its line
            ("echo it isn't long\nshot > a.png", "a.png"),
        ] {
            assert_eq!(run(c, &[out]), [out], "{c}");
        }
        assert_eq!(run("cp @other/shots/card.png a.png; shot > mine.png", &["a.png", "mine.png"]), ["mine.png"], "each command by itself");
        assert_eq!(run("cp @other/shots/card.png a.png; shot > mine.png; ls a.png mine.png", &["a.png", "mine.png"]), ["mine.png"], "naming the two together says nothing");
        // saved to last, it is something made
        let from = [at("other/shots/card.png")];
        assert!(is_look(std::path::Path::new("/tmp/x/a.png"), &from, &at("mine")));
        assert!(!is_look(std::path::Path::new("/home/u/site/a.png"), &from, &at("mine")));
        // with no project of its own, the folder it runs in is its own
        assert!(!is_look(std::path::Path::new("/tmp/x/a.png"), &from, d.path()));
    }

    #[test]
    fn a_line_is_cut_where_its_shell_would_cut_it() {
        for (line, parts) in [
            ("a; b && c | d", vec!["a", "b", "", "c", "d"]),
            (r#"ffmpeg -i x -filter_complex "[0]s[a];[1]s[b]" y; ls"#, vec![r#"ffmpeg -i x -filter_complex "[0]s[a];[1]s[b]" y"#, "ls"]),
            // a script in quotes is commands too, and ends with them
            ("omni bash -c 'cd /x; magick a b' 2>&1 | grep z", vec!["omni bash -c 'cd /x", "magick a b' 2>", "1", "grep z"]),
            (r#"nix-shell --run "ff -f 'p;q' o; cd y"; z"#, vec![r#"nix-shell --run "ff -f 'p;q' o"#, r#"cd y""#, "z"]),
            ("echo it isn't; b\nc; d", vec!["echo it isn't; b", "c", "d"]),
            (r#"echo \"a; b"#, vec![r#"echo \"a"#, "b"]),
        ] {
            assert_eq!(commands(line).iter().map(|c| c.trim()).collect::<Vec<_>>(), parts, "{line}");
        }
    }

    #[test]
    fn a_picture_is_its_makers_not_whoever_names_it_next() {
        let d = tempfile::tempdir().unwrap();
        let run = |c: &str, took: Option<f64>| names(&from_tool("Bash", &json!({"command": c}), &Value::Null, took, d.path().to_str(), &no_git));
        written(&d.path().join("a.png"), 20);
        assert!(run("ls -la a.png", Some(0.1)).is_empty(), "written by someone else, 20 s before");
        assert_eq!(run("sleep 20; shot a.png; sleep 20", Some(40.0)), ["a.png"]);
        assert_eq!(run("shot a.png", None), ["a.png"], "an older Claude Code doesn't say how long it ran");
    }
}
