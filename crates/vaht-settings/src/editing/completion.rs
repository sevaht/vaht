//! The words offered to finish a command line being typed.
//!
//! vaht says what could finish a line; [`Completion`] decides when to ask and
//! what to offer of the answer, whatever draws the fields.

/// The most words offered at once: two or three rows of them.
const MOST_OFFERED: usize = 12;

/// What vaht said could finish a line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Answer {
    /// The line asked about.
    line: String,
    /// The words.
    names: Vec<String>,
}

/// What is known of the words that could finish the line being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Completion {
    /// The line last asked about.
    asked: Option<String>,
    /// vaht's last answer.
    answer: Option<Answer>,
}

/// The words to offer for a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Offer<'names> {
    /// The words shown.
    pub(crate) names: &'names [String],
    /// Whether there are more than are shown.
    pub(crate) is_more: bool,
}

impl Completion {
    /// Takes `line` as typed; returns it if vaht is to be asked what could
    /// finish it, which it is once for each line.
    pub(crate) fn typed(&mut self, line: &str) -> Option<String> {
        if line.is_empty() || self.asked.as_deref() == Some(line) {
            return None;
        }
        self.asked = Some(line.to_owned());
        Some(line.to_owned())
    }

    /// Takes vaht's answer: `names` could finish `line`.
    pub(crate) fn answered(&mut self, line: String, names: Vec<String>) {
        self.answer = Some(Answer { line, names });
    }

    /// Returns the words to offer for `line`: none if vaht has not answered
    /// for it, said nothing could finish it, or its last word is one of them
    /// already, typed whole.
    pub(crate) fn offer(&self, line: &str) -> Option<Offer<'_>> {
        let answer = self.answer.as_ref().filter(|answer| answer.line == line)?;
        let typed = line.rsplit(char::is_whitespace).next().unwrap_or_default();
        if answer.names.is_empty() || answer.names.iter().any(|name| name == typed) {
            return None;
        }
        let shown = answer.names.len().min(MOST_OFFERED);
        Some(Offer {
            names: &answer.names[..shown],
            is_more: answer.names.len() > shown,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_line_is_asked_about_once_and_an_empty_one_never() {
        let mut completion = Completion::default();
        assert_eq!(completion.typed(""), None);
        assert_eq!(completion.typed("work").as_deref(), Some("work"));
        assert_eq!(completion.typed("work"), None);
        assert_eq!(completion.typed("works").as_deref(), Some("works"));
    }

    #[test]
    fn words_are_offered_for_the_line_answered_alone() {
        let mut completion = Completion::default();
        completion.answered("work".to_owned(), words(&["workspace", "workspaces"]));
        let offer = completion.offer("work").expect("words are offered");
        assert_eq!(offer.names, words(&["workspace", "workspaces"]));
        assert!(!offer.is_more);
        assert_eq!(completion.offer("wor"), None);
    }

    #[test]
    fn a_word_typed_whole_is_offered_nothing() {
        let mut completion = Completion::default();
        completion.answered("workspace".to_owned(), words(&["workspace", "workspaces"]));
        assert_eq!(completion.offer("workspace"), None);
    }

    #[test]
    fn many_words_are_cut_short() {
        let mut completion = Completion::default();
        let names: Vec<String> = (0..20).map(|at| format!("a{at}")).collect();
        completion.answered("a".to_owned(), names);
        let offer = completion.offer("a").expect("words are offered");
        assert_eq!(offer.names.len(), MOST_OFFERED);
        assert!(offer.is_more);
    }
}
