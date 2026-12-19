//! Panels an agent declares: `panel <id>: <kind> [args] ["title"]`, then updates
//! with `<id>: value`. A declaration is stored as the field `panel.<id>`, the value
//! as `x.<id>`, so built-in and agent keys never collide.

use std::collections::BTreeMap;

/// Serialized lowercase (`"chart"`), the view model's panel `kind`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Free text, one line per item.
    #[default]
    Text,
    /// `key: value` pairs, aligned.
    Kv,
    /// One bar per item: `name 40%`, `name 3/10`.
    Bars,
    /// A line chart of numbers; a single value appends a point.
    Chart,
    /// Items with `[x]`/`[ ]`/`[!]` marks.
    Checklist,
    /// Rows of `a | b | c`; the first is the header.
    Table,
    /// The last lines of a file.
    Tail,
    /// One or more pictures, `label=path` or bare paths: a reference look,
    /// target vs current, options to pick from.
    Image,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Kv => "kv",
            Kind::Bars => "bars",
            Kind::Chart => "chart",
            Kind::Checklist => "checklist",
            Kind::Table => "table",
            Kind::Tail => "tail",
            Kind::Image => "image",
        }
    }
}

pub const KINDS: &str = "text, kv, bars, chart, checklist, table, tail, image";

fn kind_of(word: &str) -> Option<Kind> {
    Some(match word.to_ascii_lowercase().as_str() {
        "text" | "note" | "notes" | "md" | "markdown" => Kind::Text,
        "kv" | "stat" | "stats" | "metrics" | "facts" | "keyvalue" | "key-value" => Kind::Kv,
        "bars" | "bar" | "gauge" | "gauges" | "progress" | "downloads" => Kind::Bars,
        "chart" | "line" | "plot" | "series" | "spark" | "sparkline" | "graph" => Kind::Chart,
        "checklist" | "list" | "todo" | "tests" | "checks" => Kind::Checklist,
        "table" | "grid" => Kind::Table,
        "tail" | "log" | "file" => Kind::Tail,
        "image" | "img" | "picture" | "pic" | "png" | "images" | "compare" | "options" | "gallery" | "look" => Kind::Image,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    pub title: Option<String>,
    /// `key=value` options (`max=300`, `rows=12`, `n=8`), and for images `label=path`.
    pub opts: Vec<(String, String)>,
    /// Bare words after the kind: paths for `image`/`tail`.
    pub args: Vec<String>,
    /// The kind word wasn't known: drawn as text.
    pub unknown_kind: Option<String>,
    /// `options` or `gallery`: a set of pictures to choose between, shown in Artifacts.
    pub group: bool,
    /// `pin`: the pane never retires it.
    pub pin: bool,
}

impl Spec {
    pub fn opt(&self, key: &str) -> Option<&str> {
        self.opts.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn num(&self, key: &str) -> Option<usize> {
        self.opt(key).and_then(|v| v.parse().ok())
    }
}

/// Options that are settings, not image labels.
pub const SETTINGS: &[&str] = &["max", "rows", "n", "lines", "height", "min", "unit", "cols", "width"];

/// Split on spaces, keeping `"quoted text"` (and `'…'`) as one word.
fn words(s: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut quoted = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => {
                quote = None;
            }
            Some(_) => cur.push(c),
            None if (c == '"' || c == '“' || c == '\'') && cur.is_empty() => {
                quote = Some(if c == '“' { '”' } else { c });
                quoted = true;
            }
            None if c.is_whitespace() => {
                if !cur.is_empty() || quoted {
                    out.push((std::mem::take(&mut cur), quoted));
                }
                quoted = false;
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() || quoted {
        out.push((cur, quoted));
    }
    out
}

/// `image ~/a.png "the look"`, `chart max=300`, `compare target=a.png current=b.png`.
/// Never fails: an unknown kind is kept as text and named in `unknown_kind`.
pub fn parse_spec(text: &str) -> Spec {
    let mut ws = words(text.trim()).into_iter();
    let mut spec = Spec { kind: Kind::Text, title: None, opts: Vec::new(), args: Vec::new(), unknown_kind: None, group: false, pin: false };
    if let Some((first, quoted)) = ws.next() {
        if quoted {
            spec.title = Some(first);
        } else {
            spec.group = matches!(first.to_ascii_lowercase().as_str(), "options" | "gallery");
            match kind_of(&first) {
                Some(k) => spec.kind = k,
                None => spec.unknown_kind = Some(first),
            }
        }
    }
    for (w, quoted) in ws {
        if quoted {
            spec.title = Some(w);
        } else if w.eq_ignore_ascii_case("pin") || w.eq_ignore_ascii_case("pinned") {
            spec.pin = true;
        } else if let Some((k, v)) = w.split_once('=').filter(|(k, v)| !k.is_empty() && !v.is_empty() && !k.contains('/')) {
            spec.opts.push((k.to_ascii_lowercase(), v.to_string()));
        } else {
            spec.args.push(w);
        }
    }
    spec
}

/// Numbers in a chart update: `0.41`, `0.41 0.39`, `train=0.41 val=0.52`.
/// Returns (series name, value) pairs; an unnamed value goes to `""`.
pub fn points(text: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for w in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|w| !w.is_empty()) {
        let (name, v) = match w.split_once(['=', ':']) {
            Some((n, v)) => (n.to_string(), v),
            None => (String::new(), w),
        };
        let v = v.trim_end_matches('%');
        if let Ok(x) = v.parse::<f64>()
            && x.is_finite()
        {
            out.push((name, x));
        }
    }
    out
}

/// A chart's stored points (`x.<id>` items, each `name=v` or `v`) → series by name,
/// in first-seen order.
pub fn series(items: &[String]) -> Vec<(String, Vec<f64>)> {
    let mut out: Vec<(String, Vec<f64>)> = Vec::new();
    for it in items {
        for (n, v) in points(it) {
            match out.iter_mut().find(|(k, _)| *k == n) {
                Some((_, vs)) => vs.push(v),
                None => out.push((n, vec![v])),
            }
        }
    }
    out
}

/// The pictures a panel shows: from its value when set, else from its declaration.
/// `label=path` keeps the label; a bare path is labelled by position when there are several.
pub fn pictures(spec: &Spec, value: Option<&[String]>) -> Vec<(String, String)> {
    let from_words = |ws: Vec<(String, bool)>| -> Vec<(String, String)> {
        let mut v = Vec::new();
        for (w, _) in ws {
            match w.split_once('=').filter(|(k, _)| !k.contains('/')) {
                Some((k, p)) if !SETTINGS.contains(&k) => v.push((k.to_string(), p.to_string())),
                Some(_) => {}
                None => v.push((String::new(), w)),
            }
        }
        v
    };
    let mut pics = match value {
        Some(items) if !items.is_empty() => from_words(items.iter().flat_map(|i| words(i)).collect()),
        _ => {
            let mut v: Vec<(String, String)> =
                spec.opts.iter().filter(|(k, _)| !SETTINGS.contains(&k.as_str())).map(|(k, p)| (k.clone(), p.clone())).collect();
            v.extend(spec.args.iter().map(|a| (String::new(), a.clone())));
            v
        }
    };
    for (label, path) in pics.iter_mut() {
        *path = expand_home(path);
        let _ = label;
    }
    pics
}

pub fn expand_home(p: &str) -> String {
    match p.strip_prefix("~/") {
        Some(rest) => match std::env::var("HOME") {
            Ok(h) => format!("{h}/{rest}"),
            Err(_) => p.to_string(),
        },
        None => p.to_string(),
    }
}

/// The `layout:` value: rows split by `;`, `,` or new lines, columns by `|`, and blocks
/// stacked in one column by `+`. `now + plan | look, loss` → `[["now+plan","look"],["loss"]]`.
/// Names as `format::names` stores them.
pub fn rows(text: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for row in text.split([';', ',', '\n']) {
        let cols: Vec<String> = row
            .split('|')
            .map(|col| col.split('+').flat_map(crate::format::names).collect::<Vec<_>>().join("+"))
            .filter(|c| !c.is_empty())
            .collect();
        if !cols.is_empty() {
            out.push(cols);
        }
    }
    out
}

/// Panel declarations in an agent's fields, by id, in declaration order.
pub fn declared(fields: &BTreeMap<String, crate::format::Field>, set_at: &BTreeMap<String, f64>) -> Vec<(String, Spec)> {
    let mut v: Vec<(String, Spec, f64)> = fields
        .iter()
        .filter_map(|(k, f)| {
            let id = k.strip_prefix("panel.")?;
            Some((id.to_string(), parse_spec(f.text().unwrap_or("")), set_at.get(k).copied().unwrap_or(0.0)))
        })
        .collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
    v.into_iter().map(|(id, s, _)| (id, s)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_reads_kind_args_options_and_title() {
        let s = parse_spec(r#"image ~/shots/target-390.png "the look I'm going for""#);
        assert_eq!(s.kind, Kind::Image);
        assert_eq!(s.args, vec!["~/shots/target-390.png"]);
        assert_eq!(s.title.as_deref(), Some("the look I'm going for"));
        let s = parse_spec("chart max=300 unit=s");
        assert_eq!((s.kind, s.num("max"), s.opt("unit")), (Kind::Chart, Some(300), Some("s")));
        let s = parse_spec("compare target=a.png current=b.png");
        assert_eq!(s.kind, Kind::Image);
        assert_eq!(pictures(&s, None), vec![("target".into(), "a.png".into()), ("current".into(), "b.png".into())]);
        let s = parse_spec("sparkles 3");
        assert_eq!((s.kind, s.unknown_kind.as_deref()), (Kind::Text, Some("sparkles")));
        let s = parse_spec(r#""just a title""#);
        assert_eq!((s.kind, s.title.as_deref()), (Kind::Text, Some("just a title")));
    }

    #[test]
    fn chart_points_and_series() {
        assert_eq!(points("0.41"), vec![("".into(), 0.41)]);
        assert_eq!(points("train=0.41 val=0.52"), vec![("train".into(), 0.41), ("val".into(), 0.52)]);
        assert_eq!(points("1, 2; 3 nope 40%"), vec![("".into(), 1.0), ("".into(), 2.0), ("".into(), 3.0), ("".into(), 40.0)]);
        assert!(points("NaN inf").is_empty());
        let s = series(&["train=1 val=2".into(), "train=0.5".into()]);
        assert_eq!(s, vec![("train".into(), vec![1.0, 0.5]), ("val".into(), vec![2.0])]);
    }

    #[test]
    fn pictures_from_value_win_and_settings_are_not_labels() {
        let s = parse_spec("image rows=10 a.png");
        assert_eq!(pictures(&s, None), vec![("".into(), "a.png".into())]);
        let v = vec!["a=/x/q4-a.png b=/x/q4-b.png".to_string()];
        assert_eq!(pictures(&s, Some(&v)), vec![("a".into(), "/x/q4-a.png".into()), ("b".into(), "/x/q4-b.png".into())]);
        // a path with `=` after a slash is a path, not a label
        let v = vec!["/x/y=1.png".to_string()];
        assert_eq!(pictures(&s, Some(&v)), vec![("".into(), "/x/y=1.png".into())]);
    }

    #[test]
    fn layout_rows() {
        assert_eq!(rows("now | look, plan; the loss"), vec![vec!["now".to_string(), "look".into()], vec!["plan".into()], vec!["loss".into()]]);
        assert_eq!(rows("findings | helpers"), vec![vec!["investigation".to_string(), "agents".into()]]);
        assert!(rows(" , ; ").is_empty());
        assert_eq!(rows("now + plan | look"), vec![vec!["now+plan".to_string(), "look".into()]]);
    }
}
