//! The answers to a question that the pane can offer: those its agent names, the labels of
//! the set it asks to choose from, or Yes and No to a plain yes-or-no question; and its guess.
//! None is made up: the user can always write another.

use crate::format::Question;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Answer {
    /// What is sent.
    pub text: String,
    /// What its row says, when that is shorter: a picture's label.
    pub label: String,
    pub guess: bool,
}

/// Words that begin a question answered by yes or no.
const YES_NO: [&str; 26] = [
    "should", "shall", "do", "does", "did", "is", "are", "was", "were", "can", "could", "may", "might", "will", "would", "has", "have", "had", "am", "must", "ok", "okay", "isn't", "aren't", "shouldn't", "don't",
];

fn lower(s: &str) -> String {
    s.trim().trim_end_matches(['.', '!', ',']).to_lowercase()
}

/// `said` is `word`, or begins with it and goes on after a mark (`b, the calm one`); with
/// `space` also after a space.
fn begins(said: &str, word: &str, space: bool) -> bool {
    let (said, word) = (lower(said), lower(word));
    let goes_on = |rest: &str| rest.chars().next().is_none_or(|c| !c.is_alphanumeric() && (space || !c.is_whitespace()) && !matches!(c, '\'' | '’' | '-' | '_'));
    !word.is_empty() && said.strip_prefix(&word).is_some_and(goes_on)
}

/// Whether its last sentence plainly asks for a yes or a no.
fn yes_or_no(q: &Question) -> bool {
    if ["yes", "no"].iter().any(|w| q.guess.as_deref().is_some_and(|g| begins(g, w, true))) {
        return true;
    }
    let Some(asked) = q.text.trim().strip_suffix('?') else { return false };
    let last = asked.rsplit(['.', '?', '!', ':', ';', '\n']).next().unwrap_or("").trim().to_lowercase();
    let mut words = last.split_whitespace().map(|w| w.trim_end_matches(','));
    let first = words.next().unwrap_or("").replace('’', "'");
    YES_NO.contains(&first.as_str()) && !words.any(|w| w == "or")
}

/// The rows for `q`, whose agent asks to choose from `set`: each label, and what it is.
pub fn choices(q: &Question, set: &[(String, String)]) -> Vec<Answer> {
    let plain = |t: &str| Answer { text: t.to_string(), label: t.to_string(), guess: false };
    let labels = || set.iter().map(|(l, what)| Answer { text: format!("{l} ({what})"), label: l.clone(), guess: false }).collect::<Vec<_>>();
    let mut out = match () {
        _ if !q.options.is_empty() => q.options.iter().map(|o| plain(o)).collect(),
        _ if q.guess.as_deref().is_some_and(|g| set.iter().any(|(l, _)| begins(g, l, false))) => labels(),
        _ if yes_or_no(q) => vec![plain("Yes"), plain("No")],
        _ => labels(),
    };
    let Some(g) = q.guess.as_deref() else { return out };
    // the row that is the guess, word for word or by its first words alone
    let exact = out.iter().position(|a| lower(&a.label) == lower(g));
    let near: Vec<usize> = (0..out.len()).filter(|i| begins(g, &out[*i].label, false) || !q.options.is_empty() && begins(&out[*i].label, g, true)).collect();
    if let Some(i) = exact.or(if let [i] = near[..] { Some(i) } else { None }) {
        // "yes, but only the old ones" says more than its row
        if begins(&out[i].label, g, true) || q.options.is_empty() && !matches!(out[i].label.as_str(), "Yes" | "No") {
            out[i].guess = true;
            return out;
        }
        out.remove(i);
    } else if let Some(i) = ["Yes", "No"].iter().filter(|_| q.options.is_empty()).find_map(|w| out.iter().position(|a| a.label == *w && begins(g, w, true))) {
        out.remove(i);
    }
    out.insert(0, Answer { guess: true, ..plain(g) });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(ask: &str, set: &[(&str, &str)]) -> Vec<String> {
        let set: Vec<(String, String)> = set.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        choices(&crate::format::ask(ask), &set).iter().map(|a| format!("{}{}", if a.guess { "*" } else { "" }, a.label)).collect()
    }

    #[test]
    fn the_answers_an_agent_names_and_its_guess_among_them() {
        assert_eq!(rows("Merge? | options: Merge and install; Only merge; Not now | guess: only merge.", &[]), ["Merge and install", "*Only merge", "Not now"]);
        assert_eq!(rows("Merge? | options: Merge and install; Only merge | guess: merge", &[]), ["*Merge and install", "Only merge"], "by its first word");
        assert_eq!(rows("Merge? | options: Merge now; Merge later | guess: merge", &[]), ["*merge", "Merge now", "Merge later"], "it could be either");
        assert_eq!(rows("Merge? | options: Now; Later | guess: on Friday", &[]), ["*on Friday", "Now", "Later"]);
        assert_eq!(rows("Should I? | options: A; B", &[]), ["A", "B"], "no Yes and No beside them");
    }

    #[test]
    fn yes_and_no_only_where_that_is_the_question() {
        for q in ["Should I delete the old folder?", "All tests pass. Shall I go on?", "Is this it, too?", "Re-download 2? | guess: yes", "OK to go on?"] {
            let got = rows(q, &[]);
            assert!(got == ["Yes", "No"] || got == ["*Yes", "No"], "{q}: {got:?}");
        }
        for q in ["Which header?", "Should I merge now or wait?", "Delete the old folder?", "What is the pairing code?", "Is it so. Tell me", "", "How should it look?"] {
            assert_eq!(rows(q, &[]), Vec::<String>::new(), "{q}");
        }
        assert_eq!(rows("Delete them? | guess: yes, but only the old ones", &[]), ["*yes, but only the old ones", "No"]);
        assert_eq!(rows("Delete them? | guess: no", &[]), ["Yes", "*No"]);
        assert_eq!(rows("Which port? | guess: 5555", &[]), ["*5555"]);
        assert_eq!(rows("Is it nobody? | guess: nobody's", &[]), ["*nobody's", "Yes", "No"]);
    }

    #[test]
    fn a_sets_labels_say_which_file_they_are() {
        let set = [("a", "/p/a.png"), ("b", "/p/b.png")];
        assert_eq!(rows("Which header?", &set), ["a", "b"]);
        assert_eq!(rows("Which header? | guess: b, the calm one", &set), ["a", "*b"]);
        assert_eq!(rows("Which header? | guess: a new one", &set), ["*a new one", "a", "b"]);
        assert_eq!(rows("Should I merge?", &set), ["Yes", "No"], "that asks something else");
        let all = choices(&crate::format::ask("Which?"), &[("a".into(), "/p/a.png".into()), ("b".into(), "/p/b.png".into())]);
        assert_eq!(all[1].text, "b (/p/b.png)", "the labels are the same in the next set");
    }
}
