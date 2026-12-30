//! What an agent writes: `key: value` lines and `- item` lists, or a JSON object.
//!
//! A post is a patch. Only the keys it names change; `key: -` clears one. `note`
//! goes to the history only. `done:` and `start:` tick a plan item by a prefix of its text.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Keys whose value is a list of `- item` lines.
pub const LIST_KEYS: &[&str] = &["plan", "evidence", "calls", "facts", "plots"];
/// Keys with a single text value.
pub const TEXT_KEYS: &[&str] = &[
    "goal", "doing", "why", "next", "state", "confidence", "ask", "progress", "phase", "question",
    "hypothesis", "watch", "show", "hide", "layout", "waits_on",
];
/// Values that mean "nothing" for keys where nothing is the absence of the key.
pub(crate) const EMPTY_WORDS: &[&str] = &["none", "no", "n/a", "na", "nothing", "-", "null", "nil", "(none)"];
const CLEAR_ON_EMPTY: &[&str] = &["ask", "question", "hypothesis", "watch", "progress", "phase", "show", "hide", "layout", "waits_on"];
/// The pane's sections, by the names `show:` and `hide:` use.
/// `activity` and `history` are old names: accepted, `history` drawn as `since`.
pub const SECTIONS: &[&str] = &["progress", "watch", "plan", "investigation", "agents", "artifacts", "since", "notes", "activity", "history"];
const SECTION_ALIASES: &[(&str, &str)] = &[
    ("finding", "investigation"),
    ("findings", "investigation"),
    ("question", "investigation"),
    ("hypothesis", "investigation"),
    ("evidence", "investigation"),
    ("investigating", "investigation"),
    ("helpers", "agents"),
    ("helper", "agents"),
    ("subagents", "agents"),
    ("agent", "agents"),
    ("log", "watch"),
    ("logs", "watch"),
    ("tail", "watch"),
    ("decisions", "since"),
    ("calls", "since"),
    ("since_you_looked", "since"),
    ("news", "since"),
    ("artifact", "artifacts"),
    ("outputs", "artifacts"),
    ("made", "artifacts"),
    ("facts", "notes"),
    ("plots", "notes"),
    ("todo", "plan"),
    ("todos", "plan"),
    ("steps", "plan"),
    ("bar", "progress"),
    ("commands", "activity"),
];

/// `Tests, the plan; activity and helpers` → `["tests", "plan", "activity", "agents"]`:
/// section names (aliases resolved) or custom keys, as the parser stores them.
pub fn names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split([',', ';', '|']).flat_map(|p| p.split(" and ")) {
        let mut n = raw.trim().to_ascii_lowercase();
        if let Some(rest) = n.strip_prefix("the ") {
            n = rest.to_string();
        }
        let n = n.trim().replace(' ', "_");
        if n.is_empty() {
            continue;
        }
        let n = SECTION_ALIASES.iter().find(|(a, _)| *a == n).map_or(n, |(_, to)| to.to_string());
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Names a panel id can't take: keys, their aliases, sections and their aliases.
fn reserved(id: &str) -> bool {
    known(id)
        || matches!(id, "now" | "history" | "panel" | "layout")
        || ALIASES.iter().any(|(a, _)| *a == id)
        || SECTIONS.contains(&id)
        || SECTION_ALIASES.iter().any(|(a, _)| *a == id)
}

fn known(key: &str) -> bool {
    TEXT_KEYS.contains(&key) || LIST_KEYS.contains(&key) || matches!(key, "note" | "done" | "start" | "add" | "eta" | "use" | "artifact")
}

/// Keys the agent made up are stored as `x.<key>`, so one can be updated or cleared alone.
/// `panel <id>: -` clears the panel and its value.
fn finish(mut patch: Patch) -> Patch {
    let mut clear = Vec::new();
    // `add: -` adds nothing
    for k in patch.clear.drain(..).filter(|k| k != "add") {
        if let Some(id) = k.strip_prefix("panel_").filter(|id| !id.is_empty()) {
            clear.push(format!("panel.{id}"));
            clear.push(format!("x.{id}"));
        } else if let Some(name) = k.strip_prefix("artifact_").filter(|n| !n.is_empty()) {
            // `artifact pick: -` takes the set away
            clear.push(format!("artifact.{name}"));
        } else if k == "eta" {
            // it is no field, but an option of the bar's: not known
            patch.set.insert(k, Field::Text("-".into()));
        } else if !known(&k) && !k.starts_with("x.") && !k.starts_with("panel.") && !k.starts_with("artifact.") {
            clear.push(format!("x.{k}"));
        } else {
            clear.push(k);
        }
    }
    patch.clear = clear;
    // `eta: 3m` on its own line joins the progress field's options
    if let Some(Field::Text(eta)) = patch.set.remove("eta") {
        let count = patch.set.get("progress").and_then(Field::text).unwrap_or("");
        patch.set.insert("progress".into(), Field::Text(format!("{count} | eta: {eta}").trim_start().into()));
    }
    patch
}
const ALIASES: &[(&str, &str)] = &[
    ("headline", "doing"),
    ("now", "doing"),
    ("status", "state"),
    ("todo", "plan"),
    ("todos", "plan"),
    ("decisions", "calls"),
    ("findings", "evidence"),
    ("plot", "plots"),
    ("eta", "eta"),
    ("waiting_on", "waits_on"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Field {
    Text(String),
    List(Vec<String>),
}

impl Field {
    pub fn text(&self) -> Option<&str> {
        match self {
            Field::Text(s) => Some(s),
            Field::List(_) => None,
        }
    }
    pub fn list(&self) -> &[String] {
        match self {
            Field::List(v) => v,
            Field::Text(_) => &[],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Prefixes of plan items to mark done / current.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start: Vec<String>,
    /// Items to append to the plan.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<String>,
    /// Panel ids in the order this post declared them (the set above is sorted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<String>,
    /// Templates to load first (`use: caracole-ui`); `agent-status put` expands them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    /// What the agent names as made for the user (`artifact: …`, `artifact NAME: …`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<PostedArtifact>,
    /// Lines that could not be read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// One `artifact:` line: `path-or-link — what`, or in a named set (`artifact pick: a=x.png b=y.png "title"`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PostedArtifact {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub text: String,
}

impl Patch {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
            && self.clear.is_empty()
            && self.note.is_none()
            && self.done.is_empty()
            && self.start.is_empty()
            && self.add.is_empty()
            && self.uses.is_empty()
            && self.artifacts.is_empty()
    }
    /// The keys this patch touches, for the confirmation line.
    pub fn summary(&self) -> String {
        let bare = |k: &String| match k.strip_prefix("panel.") {
            Some(id) => format!("panel {id}"),
            None => k.strip_prefix("x.").unwrap_or(k).to_string(),
        };
        let mut parts: Vec<String> = self.set.keys().map(bare).collect();
        parts.extend(self.clear.iter().map(|k| format!("-{}", bare(k))));
        if self.note.is_some() {
            parts.push("note".into());
        }
        parts.extend(self.done.iter().map(|_| "done".to_string()));
        parts.extend(self.start.iter().map(|_| "start".to_string()));
        parts.extend(self.add.iter().map(|_| "add".to_string()));
        if !self.artifacts.is_empty() {
            parts.push("artifact".into());
        }
        parts.join(", ")
    }
}

fn canonical(key: &str) -> String {
    let k = key.trim().to_ascii_lowercase().replace(' ', "_");
    for (alias, to) in ALIASES {
        if k == *alias {
            return to.to_string();
        }
    }
    k
}

fn is_key(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && s.len() <= 32
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ' ')
}

/// A key line: `key: value` at column 0.
fn split_key(line: &str) -> Option<(String, String)> {
    if line.starts_with(char::is_whitespace) || line.starts_with('-') {
        return None;
    }
    let (k, v) = line.split_once(':')?;
    // `artifact NAME: -` takes back what is listed, whatever a hook or a file named it
    let taken_back = v.trim() == "-" && k.get(..9).is_some_and(|a| a.eq_ignore_ascii_case("artifact "));
    if !is_key(k) && !taken_back {
        return None;
    }
    // "https://..." is not a key line
    if v.starts_with("//") {
        return None;
    }
    Some((canonical(k), v.trim().to_string()))
}

fn list_item(line: &str) -> Option<String> {
    let t = line.trim_start();
    for bullet in ["- ", "* ", "• "] {
        if let Some(rest) = t.strip_prefix(bullet) {
            return Some(rest.trim().to_string());
        }
    }
    if t == "-" {
        return Some(String::new());
    }
    None
}

fn put(patch: &mut Patch, key: String, value: Field) {
    match key.as_str() {
        "note" => patch.note = value.text().map(str::to_string).or_else(|| Some(value.list().join("; "))),
        "done" => patch.done.push(value.text().unwrap_or_default().to_string()),
        "start" => patch.start.push(value.text().unwrap_or_default().to_string()),
        "add" => {
            let items = match value {
                Field::Text(t) => split_inline(&t),
                Field::List(items) => items,
            };
            patch.add.extend(items.into_iter().filter(|t| !EMPTY_WORDS.contains(&t.trim().to_ascii_lowercase().as_str())));
        }
        "use" => {
            let all = match &value {
                Field::Text(t) => t.clone(),
                Field::List(items) => items.join(","),
            };
            patch.uses.extend(all.split([',', ' ']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
        }
        "artifact" => {
            let items = match value {
                Field::Text(t) => vec![t],
                Field::List(items) => items,
            };
            patch.artifacts.extend(items.into_iter().filter(|t| !t.trim().is_empty()).map(|text| PostedArtifact { group: None, text }));
        }
        k if k.starts_with("artifact_") && k.len() > 9 => {
            let group = Some(k[9..].to_string());
            match value {
                Field::Text(t) if EMPTY_WORDS.contains(&t.trim().to_ascii_lowercase().as_str()) => patch.clear.push(format!("artifact.{}", &k[9..])),
                Field::Text(text) => patch.artifacts.push(PostedArtifact { group, text }),
                Field::List(items) => patch.artifacts.extend(items.into_iter().map(|text| PostedArtifact { group: group.clone(), text })),
            }
        }
        k if k.starts_with("panel_") && k.len() > 6 && reserved(&k[6..]) => {
            patch.warnings.push(format!("panel {0}: `{0}` is a built-in name; pick another id (e.g. my_{0})", &k[6..]));
        }
        k if k.starts_with("panel_") && k.len() > 6 => {
            let id = &k[6..];
            let spec = match &value {
                Field::Text(t) => t.clone(),
                Field::List(items) => items.join(" "),
            };
            if EMPTY_WORDS.contains(&spec.trim().to_ascii_lowercase().as_str()) {
                patch.clear.push(format!("panel.{id}"));
                patch.clear.push(format!("x.{id}"));
            } else {
                patch.set.insert(format!("panel.{id}"), Field::Text(spec));
                if !patch.panels.iter().any(|p| p == id) {
                    patch.panels.push(id.to_string());
                }
            }
        }
        "eta" => {
            if value.text().is_some() {
                patch.set.insert(key, value);
            }
        }
        k if CLEAR_ON_EMPTY.contains(&k) && value.text().is_some_and(|t| EMPTY_WORDS.contains(&t.trim().to_ascii_lowercase().as_str())) => {
            patch.clear.push(key);
        }
        k if TEXT_KEYS.contains(&k) || LIST_KEYS.contains(&k) => {
            let value = match (LIST_KEYS.contains(&k), value) {
                (true, Field::Text(t)) => Field::List(split_inline(&t)),
                (false, Field::List(items)) => Field::Text(items.join("; ")),
                (_, v) => v,
            };
            patch.set.insert(key, value);
        }
        // Anything else is kept by name: shown with the notes, or as its own panel
        // when `show:` names it.
        other => {
            patch.set.insert(format!("x.{other}"), value);
        }
    }
}

/// `[x] a; [ ] b` or `[x] a [ ] b` written on one line → separate items.
fn split_inline(text: &str) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    for part in text.split(';') {
        let part = part.trim();
        if !part.starts_with('[') {
            if !part.is_empty() {
                items.push(part.to_string());
            }
            continue;
        }
        // split before each checkbox marker that isn't at the start
        let mut cur = String::new();
        let chars: Vec<char> = part.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let is_mark = chars[i] == '[' && chars.get(i + 2) == Some(&']') && i > 0 && chars[i - 1] == ' ';
            if is_mark && !cur.trim().is_empty() {
                items.push(cur.trim().to_string());
                cur.clear();
            }
            cur.push(chars[i]);
            i += 1;
        }
        if !cur.trim().is_empty() {
            items.push(cur.trim().to_string());
        }
    }
    items
}

fn parse_json(obj: &Map<String, Value>) -> Patch {
    let mut patch = Patch::default();
    for (k, v) in obj {
        let key = canonical(k);
        match v {
            Value::Null => patch.clear.push(key),
            Value::String(s) if s == "-" => patch.clear.push(key),
            Value::String(s) => put(&mut patch, key, Field::Text(s.clone())),
            Value::Array(items) => {
                let list = items
                    .iter()
                    .map(|i| match i {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .collect();
                put(&mut patch, key, Field::List(list));
            }
            other => put(&mut patch, key, Field::Text(other.to_string())),
        }
    }
    patch
}

/// Read a post. Never fails: what can't be read becomes a warning.
pub fn parse(input: &str) -> Patch {
    finish(parse_raw(input))
}

fn parse_raw(input: &str) -> Patch {
    let trimmed = input.trim();
    if trimmed.starts_with('{') {
        return match serde_json::from_str::<Value>(trimmed) {
            Ok(Value::Object(obj)) => parse_json(&obj),
            Ok(_) | Err(_) => Patch { warnings: vec!["input looks like JSON but isn't a JSON object".into()], ..Default::default() },
        };
    }
    let mut patch = Patch::default();
    // The key being filled: (key, text so far, list so far)
    let mut current: Option<(String, Option<String>, Vec<String>)> = None;
    let flush = |patch: &mut Patch, cur: Option<(String, Option<String>, Vec<String>)>| {
        if let Some((key, text, items)) = cur {
            match (text, items.is_empty()) {
                (Some(t), _) if t == "-" => patch.clear.push(key),
                (Some(t), true) if !t.is_empty() => put(patch, key, Field::Text(t)),
                (Some(t), false) if !t.is_empty() => {
                    let mut all = vec![t];
                    all.extend(items);
                    put(patch, key, Field::List(all))
                }
                (_, false) => put(patch, key, Field::List(items)),
                _ => patch.clear.push(key), // `key:` with nothing after it clears it
            }
        }
    };
    for raw in input.lines() {
        let line = raw.trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if let Some((key, value)) = split_key(line) {
            flush(&mut patch, current.take());
            current = Some((key, if value.is_empty() { None } else { Some(value) }, Vec::new()));
            continue;
        }
        if let Some(item) = list_item(line) {
            match current.as_mut() {
                Some((_, _, items)) => items.push(item),
                None => patch.warnings.push(format!("list item outside a key: {line}")),
            }
            continue;
        }
        // An indented line continues the current value; anything else is unreadable.
        if !line.starts_with(char::is_whitespace) {
            let hint = if line.to_ascii_lowercase().starts_with("plan") { " (for one plan item: `add: text`, `start: its first words`, `done: its first words`)" } else { "" };
            patch.warnings.push(format!("not a `key: value` line: {line}{hint}"));
            continue;
        }
        match current.as_mut() {
            Some((_, Some(text), items)) if items.is_empty() => {
                text.push(' ');
                text.push_str(line.trim());
            }
            Some((_, _, items)) if !items.is_empty() => {
                let last = items.last_mut().unwrap();
                last.push(' ');
                last.push_str(line.trim());
            }
            _ => patch.warnings.push(format!("not a `key: value` line: {line}")),
        }
    }
    flush(&mut patch, current.take());
    patch
}

/// A plan line, as `- [x] text`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanItem {
    pub mark: Mark,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Done,
    Doing,
    Todo,
    Blocked,
    Waiting,
    Failed,
}

impl Mark {
    pub fn token(self) -> &'static str {
        match self {
            Mark::Done => "[x]",
            Mark::Doing => "[>]",
            Mark::Todo => "[ ]",
            Mark::Blocked => "[!]",
            Mark::Waiting => "[?]",
            Mark::Failed => "[-]",
        }
    }
}

pub fn plan_item(line: &str) -> PlanItem {
    let t = line.trim();
    let marks: &[(&str, Mark)] = &[
        ("[x]", Mark::Done),
        ("[X]", Mark::Done),
        ("[✓]", Mark::Done),
        ("[>]", Mark::Doing),
        ("[~]", Mark::Doing),
        ("[ ]", Mark::Todo),
        ("[]", Mark::Todo),
        ("[!]", Mark::Blocked),
        ("[?]", Mark::Waiting),
        ("[-]", Mark::Failed),
    ];
    for (tok, mark) in marks {
        if let Some(rest) = t.strip_prefix(tok) {
            return PlanItem { mark: *mark, text: rest.trim().to_string() };
        }
    }
    // "read code (done)", "tests ✓"
    let lower = t.to_ascii_lowercase();
    for (suffix, mark) in [("(done)", Mark::Done), ("✓", Mark::Done), ("(doing)", Mark::Doing), ("(in progress)", Mark::Doing), ("(blocked)", Mark::Blocked)] {
        if lower.ends_with(suffix) {
            return PlanItem { mark, text: t[..t.len() - suffix.len()].trim().to_string() };
        }
    }
    PlanItem { mark: Mark::Todo, text: t.to_string() }
}

/// A plan item may name the helper working on it: `Search <- search lane`.
pub fn plan_item_label(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once(" <- ") {
        Some((item, label)) if !item.trim().is_empty() && !label.trim().is_empty() => (item.trim_end(), Some(label.trim())),
        _ => (text, None),
    }
}

pub fn plan_line(item: &PlanItem) -> String {
    format!("{} {}", item.mark.token(), item.text)
}

/// `n/m unit | eta: 3m | rate: 4 MB/s`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub done: Option<f64>,
    pub total: Option<f64>,
    pub unit: String,
    pub eta: Option<String>,
    pub rate: Option<String>,
    /// A glob whose matching files the pane counts as `done`.
    pub count: Option<String>,
    /// It was said that nobody can tell yet: `eta: unknown`.
    pub unknown: bool,
}

/// The seconds of a plain duration: `4m`, `~6.5 h`, `3h 44m`, `1h30`. A clock time, a span or
/// other words have none.
pub fn duration(text: &str) -> Option<f64> {
    let mut rest = text.trim().trim_start_matches('~').trim_start();
    let (mut secs, mut unit) = (0.0, 0.0);
    while !rest.is_empty() {
        let (n, after) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len()));
        let after = after.trim_start();
        let (word, after) = after.split_at(after.find(|c: char| !c.is_alphabetic()).unwrap_or(after.len()));
        unit = match word.to_ascii_lowercase().as_str() {
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "d" | "day" | "days" => 86_400.0,
            // `1h30`, `1m30`
            "" if unit == 3600.0 || unit == 60.0 => unit / 60.0,
            _ => return None,
        };
        secs += n.parse::<f64>().ok()? * unit;
        rest = after.trim_start();
    }
    (unit > 0.0).then_some(secs)
}

/// How many a minute a posted rate says, if it is of what the bar counts: `4 videos/min`,
/// `4/min`, `12 videos in 3 min`, or how long one takes, `22 s a video`.
pub fn a_minute(rate: &str, unit: &str) -> Option<f64> {
    let (a, b) = ["/", " per ", " a ", " in ", " every "].iter().find_map(|by| rate.split_once(by))?;
    let (a, b) = (a.trim().trim_start_matches('~').trim_start(), b.trim());
    // one or many of it: `query`, `queries`
    let stem = |w: &str| w.trim_end_matches(['s', 'e', 'i', 'y']).to_string();
    let counted = |words: &str| words.split_whitespace().all(|w| unit.split_whitespace().any(|u| stem(u) == stem(w)));
    let r = match duration(b).or_else(|| duration(&format!("1 {b}"))) {
        Some(secs) => {
            let (n, what) = a.split_at(a.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',')).unwrap_or(a.len()));
            n.replace(',', "").parse::<f64>().ok().filter(|_| counted(what))? * 60.0 / secs
        }
        None => 60.0 / duration(a).filter(|_| !b.is_empty() && counted(b))?,
    };
    (r > 0.0 && r.is_finite()).then_some(r)
}

pub fn progress(text: &str) -> Progress {
    let mut p = Progress::default();
    // ", " separates options; a bare comma is a thousands separator
    let text = text.replace(", ", "|");
    let mut parts = text.split(['|', ';', '·']);
    let head = parts.next().unwrap_or("").trim();
    for opt in parts {
        let opt = opt.trim();
        let (k, v) = match opt.split_once(':') {
            Some((k, v)) if !k.trim().contains(' ') => (k.trim().to_ascii_lowercase(), v.trim()),
            _ => match opt.split_once(' ') {
                Some((k, v)) => (k.trim().to_ascii_lowercase(), v.trim()),
                None => (opt.to_ascii_lowercase(), ""),
            },
        };
        match k.as_str() {
            _ if v.is_empty() => {}
            "eta" | "rate" | "speed" => {
                let no = v.to_ascii_lowercase();
                let no = EMPTY_WORDS.contains(&no.as_str()) || ["unknown", "not known", "?"].iter().any(|w| no.starts_with(w));
                p.unknown |= no;
                *(if k == "eta" { &mut p.eta } else { &mut p.rate }) = (!no).then(|| v.to_string());
            }
            "count" | "files" => p.count = Some(v.to_string()),
            _ => {}
        }
    }
    // "12/29 videos", "12 of 29 videos", "40%", "312 videos"
    let mut words = head.split_whitespace();
    if let Some(first) = words.next() {
        let rest: Vec<&str> = words.collect();
        let num = |s: &str| s.trim_end_matches('%').replace(',', "").parse::<f64>().ok().filter(|x| x.is_finite());
        if let Some((a, b)) = first.split_once('/') {
            p.done = num(a);
            p.total = num(b);
            p.unit = rest.join(" ");
        } else if first.ends_with('%') {
            p.done = num(first);
            p.total = Some(100.0);
            p.unit = "%".into();
        } else if rest.first() == Some(&"of") && rest.len() >= 2 {
            p.done = num(first);
            p.total = num(rest[1]);
            p.unit = rest[2..].join(" ");
        } else {
            p.done = num(first);
            p.unit = rest.join(" ");
        }
    }
    p
}

/// `a > [b] > c` → (steps, index of the current one)
pub fn phase(text: &str) -> (Vec<String>, Option<usize>) {
    let mut steps = Vec::new();
    let mut current = None;
    let text = text.replace("-->", ">").replace("->", ">").replace("=>", ">");
    for raw in text.split(['>', '→', '›']) {
        let s = raw.trim().trim_matches(['-', '=']).trim();
        if let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            current = Some(steps.len());
            steps.push(inner.trim().to_string());
        } else if !s.is_empty() {
            steps.push(s.to_string());
        }
    }
    if steps.len() == 1 && current.is_none() {
        current = Some(0);
    }
    (steps, current)
}

/// A posted `ask:`, taken apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Question {
    pub text: String,
    /// The answers its agent names.
    pub options: Vec<String>,
    pub guess: Option<String>,
    pub default: Option<String>,
}

/// `question | options: A; B; C | guess: … | default: …`. Commas and colons occur in answers;
/// what follows `options:` after a `|` without a key of its own is one more of them.
pub fn ask(text: &str) -> Question {
    let mut parts = text.split('|').map(str::trim);
    let mut q = Question { text: parts.next().unwrap_or("").to_string(), ..Default::default() };
    let filled = |v: &str| Some(v.trim().to_string()).filter(|v| !v.is_empty());
    let mut listing = false;
    for part in parts {
        let (key, v) = part.split_once(':').unwrap_or(("", part));
        let more = match key.trim().to_ascii_lowercase().as_str() {
            "guess" | "i'd say" | "suggest" => {
                (q.guess, listing) = (filled(v), false);
                continue;
            }
            "default" | "default-in" | "else" => {
                (q.default, listing) = (filled(v), false);
                continue;
            }
            "options" | "option" | "answers" | "choices" => {
                listing = true;
                v
            }
            _ if listing => part,
            _ => continue,
        };
        for o in more.split(';').filter_map(filled) {
            if !q.options.contains(&o) {
                q.options.push(o);
            }
        }
    }
    q
}

#[cfg(test)]
mod tests {
    #[test]
    fn panels_layout_and_use() {
        let p = parse("panel look: image ~/a.png \"the look\"\nlook: ~/b.png\nlayout: now | look; plan\nuse: caracole-ui, train\n");
        assert_eq!(p.set.get("panel.look"), Some(&Field::Text("image ~/a.png \"the look\"".into())));
        assert_eq!(p.set.get("x.look"), Some(&Field::Text("~/b.png".into())));
        assert_eq!(p.set.get("layout"), Some(&Field::Text("now | look; plan".into())));
        assert_eq!(p.uses, vec!["caracole-ui", "train"]);
        let p = parse("panel look: -\nlayout: none\n");
        assert_eq!(p.clear, vec!["panel.look", "x.look", "layout"]);
        let p = parse("panel Loss Curve: chart\n");
        assert!(p.set.contains_key("panel.loss_curve"));
        assert_eq!(parse("panel look: image a.png").summary(), "panel look");
        // built-in names can't be panel ids: their values go elsewhere
        for name in ["now", "plan", "todo", "notes", "history", "doing", "agents"] {
            let p = parse(&format!("panel {name}: kv\n"));
            assert!(!p.set.keys().any(|k| k.starts_with("panel.")), "{name}: {p:?}");
            assert!(p.warnings.iter().any(|w| w.contains("built-in")), "{name}: {:?}", p.warnings);
        }
    }

    use super::*;

    #[test]
    fn key_values_and_lists() {
        let p = parse(
            "goal: Download the videos\ndoing: Downloading 4 at a time   # comment\nplan:\n- [x] Map the site\n- [>] Download\n- [ ] Verify\nnote: mapped 5 courses\n",
        );
        assert_eq!(p.set["goal"], Field::Text("Download the videos".into()));
        assert_eq!(p.set["doing"], Field::Text("Downloading 4 at a time   # comment".into()));
        assert_eq!(p.set["plan"].list().len(), 3);
        assert_eq!(p.note.as_deref(), Some("mapped 5 courses"));
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn clear_and_aliases_and_unknown_keys() {
        let p = parse("ask: -\nheadline: Testing\nbranch: fix/x\nurl: https://a.b/c#d\n");
        assert_eq!(p.clear, vec!["ask"]);
        assert_eq!(p.set["doing"], Field::Text("Testing".into()));
        // unknown keys are kept by name, so a later post can update or clear just one
        assert_eq!(p.set["x.branch"], Field::Text("fix/x".into()));
        assert_eq!(p.set["x.url"], Field::Text("https://a.b/c#d".into()));
        let p = parse("Test results:\n- 41/43 passing\n- 2 flaky\nbranch: -\n");
        assert_eq!(p.set["x.test_results"].list().len(), 2);
        assert_eq!(p.clear, vec!["x.branch"]);
    }

    #[test]
    fn layout_keys() {
        let p = parse("show: tests, plan\nhide: activity\n");
        assert_eq!(p.set["show"], Field::Text("tests, plan".into()));
        assert_eq!(p.set["hide"], Field::Text("activity".into()));
        assert_eq!(parse("hide: none\n").clear, vec!["hide"]);
        assert_eq!(names("Tests, the plan; Activity and helpers"), vec!["tests", "plan", "activity", "agents"]);
        assert_eq!(names("findings, log, decisions, todo"), vec!["investigation", "watch", "since", "plan"]);
    }

    #[test]
    fn hash_without_space_is_not_a_comment() {
        let p = parse("doing: Fixing issue#42 now\n");
        assert_eq!(p.set["doing"], Field::Text("Fixing issue#42 now".into()));
        let p = parse("doing: Reviewing PR #123 for the parser\nplan:\n- [>] Fix issue #42 then rebase\n# a comment line\n");
        assert_eq!(p.set["doing"], Field::Text("Reviewing PR #123 for the parser".into()));
        assert_eq!(p.set["plan"].list(), &["[>] Fix issue #42 then rebase".to_string()]);
    }

    #[test]
    fn continuation_lines_join() {
        let p = parse("why: the site throttles\n  each connection\nplan:\n- one\n  more words\n");
        assert_eq!(p.set["why"], Field::Text("the site throttles each connection".into()));
        assert_eq!(p.set["plan"].list(), &["one more words".to_string()]);
    }

    #[test]
    fn done_start_and_eta() {
        let p = parse("done: Map\nstart: Down\nprogress: 3/29 videos\neta: 4m\n");
        assert_eq!(p.done, vec!["Map"]);
        assert_eq!(p.start, vec!["Down"]);
        assert_eq!(p.set["progress"], Field::Text("3/29 videos | eta: 4m".into()));
        // before the count too: a JSON object has its keys sorted
        assert_eq!(parse("eta: 4m\nprogress: 3/29 videos\n").set, p.set);
        assert_eq!(parse(r#"{"eta": "4m", "progress": "3/29 videos"}"#).set, p.set);
    }

    #[test]
    fn garbage_is_a_warning_not_a_failure() {
        let p = parse("hello there\n- stray\n");
        assert_eq!(p.warnings.len(), 2);
        assert!(p.is_empty());
    }

    #[test]
    fn json_object() {
        let p = parse(r#"{"doing": "Testing", "plan": ["[x] a", "[ ] b"], "ask": null}"#);
        assert_eq!(p.set["doing"], Field::Text("Testing".into()));
        assert_eq!(p.set["plan"].list().len(), 2);
        assert_eq!(p.clear, vec!["ask"]);
        assert!(!parse("[1,2]").warnings.is_empty());
    }

    #[test]
    fn inline_lists_split() {
        let p = parse("plan: [x] baseline; [ ] CLI skeleton; [>] search\n");
        assert_eq!(p.set["plan"].list(), &["[x] baseline", "[ ] CLI skeleton", "[>] search"]);
        let p = parse("plan: [x] one [ ] two\n");
        assert_eq!(p.set["plan"].list().len(), 2);
        let p = parse("plan: [✓] one; [ ] two [✓] three\n");
        assert_eq!(p.set["plan"].list().len(), 3);
        let p = parse("calls: use [x] marks sparingly\n");
        assert_eq!(p.set["calls"].list().len(), 1);
    }

    #[test]
    fn empty_key_clears() {
        assert_eq!(parse("ask:\n").clear, vec!["ask"]);
        assert_eq!(parse("ask: none\nquestion: N/A\n").clear, vec!["ask", "question"]);
        assert_eq!(parse("next: nothing\n").set["next"], Field::Text("nothing".into()));
    }

    #[test]
    fn progress_forms() {
        let p = progress("12/29 videos | eta: 3m | rate: 4.1 MB/s");
        assert_eq!((p.done, p.total, p.unit.as_str()), (Some(12.0), Some(29.0), "videos"));
        assert_eq!(p.eta.as_deref(), Some("3m"));
        assert_eq!(p.rate.as_deref(), Some("4.1 MB/s"));
        assert_eq!(progress("40%").total, Some(100.0));
        assert_eq!(progress("12 of 30 files").total, Some(30.0));
        assert_eq!(progress("312 videos").total, None);
        assert_eq!(progress("NaN/inf x").done, None);
        let p = progress("84/400 MB, ETA ~23:41:50");
        assert_eq!((p.unit.as_str(), p.eta.as_deref()), ("MB", Some("~23:41:50")));
        assert_eq!(progress("400/400 MB, complete").unit, "MB");
        assert_eq!(progress("12/29 videos | count: videos/*/*.mp4").count.as_deref(), Some("videos/*/*.mp4"));
        let p = progress("1,234/5,000 files, eta 3m");
        assert_eq!((p.done, p.total, p.eta.as_deref()), (Some(1234.0), Some(5000.0), Some("3m")));
        // that it can't be told yet is an answer, and no time or rate
        for no in ["eta: unknown", "eta: Unknown yet", "eta: not known yet", "eta: ?", "ETA n/a", "rate: unknown", "rate: ? | eta: ?", "eta: 5m | eta: unknown"] {
            let p = progress(&format!("0/29 videos | {no}"));
            assert_eq!((p.unknown, p.eta, p.rate), (true, None, None), "{no}");
        }
        assert!(!progress("0/29 videos").unknown && !progress("0/29 videos | eta: 4m").unknown);
    }

    #[test]
    fn plain_durations() {
        let is = |t: &str, secs: f64| assert_eq!(duration(t), Some(secs), "{t}");
        is("4m", 240.0);
        is("45s", 45.0);
        is("~6.5 h", 23_400.0);
        is("3h 44m", 13_440.0);
        is("2h00", 7200.0);
        is("1m30", 90.0);
        is("1 min 30 sec", 90.0);
        is("20 minutes", 1200.0);
        is("1d 2h", 93_600.0);
        for no in ["", "4", "~23:41:50", "5pm", "after the last run", "10-15m", "3 weeks", "300 ms", "1d12", "h", "1.2.3m"] {
            assert_eq!(duration(no), None, "{no}");
        }
    }

    /// How many a minute a posted rate says, if it counts what the bar counts.
    #[test]
    fn rates_as_they_are_posted() {
        let is = |rate: &str, unit: &str, n: f64| assert!(a_minute(rate, unit).is_some_and(|r| (r - n).abs() < 0.01), "{rate} of {unit}: {:?}", a_minute(rate, unit));
        is("4 videos/min", "videos", 4.0);
        is("4/min", "videos", 4.0);
        is("~4 videos / minute", "videos", 4.0);
        is("4 a minute", "videos", 4.0);
        is("4 videos per minute", "videos", 4.0);
        is("1.5 runs/h", "runs", 0.025);
        is("1,200/h", "files", 20.0);
        is("12 videos in 3 min", "videos", 4.0);
        is("1 video every 15 s", "videos", 4.0);
        is("22 s a video", "videos", 2.73);
        is("22 s/video", "videos", 2.73);
        is("1m30 per query", "queries read", 0.67);
        is("10 cleaned/min", "fully cleaned", 10.0);
        is("4 MB/s", "MB", 240.0);
        is("2%/min", "%", 2.0);
        // another thing than the bar counts, or no rate
        for (rate, unit) in [("4 MB/s", "videos"), ("4 Mb/s", "MB"), ("22 s a frame", "videos"), ("3 steps/min", ""), ("fast", "videos"), ("4", "videos"), ("2x/realtime", "videos"), ("0/min", "videos"), ("0 s a video", "videos"), ("/min", "videos")] {
            assert_eq!(a_minute(rate, unit), None, "{rate} of {unit}");
        }
    }

    #[test]
    fn phase_and_ask_and_plan_items() {
        assert_eq!(phase("plan > [build] > review"), (vec!["plan".into(), "build".into(), "review".into()], Some(1)));
        assert_eq!(phase("fixing").1, Some(0));
        assert_eq!(phase("plan -> [code] -> test"), (vec!["plan".into(), "code".into(), "test".into()], Some(1)));
        assert_eq!(phase("a >> [b] > c").1, Some(1));
        assert_eq!(phase("a => [b]").1, Some(1));
        let q = ask("Merge it? | options: Merge, then install; Only merge: no install;; Not now | guess: Only merge");
        assert_eq!(q.options, ["Merge, then install", "Only merge: no install", "Not now"]);
        assert_eq!((q.text.as_str(), q.guess.as_deref(), q.default), ("Merge it?", Some("Only merge"), None));
        assert_eq!(ask("Which? | options: A | B: bold | default: A").options, ["A", "B: bold"], "bars between them, too");
        assert!(ask("Which? | huh | what: ever | guess:").options.is_empty() && ask("Which? | guess:").guess.is_none());
        let Question { text: q, guess: g, default: d, .. } = ask("Drop old cookies? | guess: yes | default: yes in 2m");
        assert_eq!((q.as_str(), g.as_deref(), d.as_deref()), ("Drop old cookies?", Some("yes"), Some("yes in 2m")));
        assert_eq!(plan_item("[>] Download").mark, Mark::Doing);
        assert_eq!(plan_item("plain").mark, Mark::Todo);
        assert_eq!(plan_item("read code (done)"), PlanItem { mark: Mark::Done, text: "read code".into() });
        assert_eq!(plan_item("tests (in progress)").mark, Mark::Doing);
    }

    #[test]
    fn plan_plus_is_told_what_works() {
        let p = parse("plan+: x\nadd: y");
        assert!(p.warnings[0].contains("`add: text`"), "{:?}", p.warnings);
        assert_eq!((p.add.clone(), p.summary()), (vec!["y".to_string()], "add".into()));
        assert!(parse("add: -").is_empty());
    }
}
