//! Tab in a dialog.
//!
//! The word before the cursor finished as far as every name that could finish
//! it agrees, then, with nothing more to add, the names one per press.

use crate::line::LineEditor;

/// The names Tab goes through, one per press, once the word is as long as
/// they all agree.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cycle {
    /// Where the word being completed starts.
    start: usize,
    /// The names to go through, in order.
    names: Vec<String>,
    /// The one the next press puts in.
    next: usize,
}

/// A dialog's Tab: what the next press goes through, after a completion
/// with several names.
#[derive(Debug, Clone, Default)]
pub(crate) struct TabCompletion {
    /// What Tab goes through next, if a press found several names.
    cycle: Option<Cycle>,
}

impl TabCompletion {
    /// Finishes the word before the cursor in `line` from the names
    /// `names_for` gives.
    ///
    /// `names_for` is given the text before that word, and the word.
    pub(crate) fn complete(
        &mut self,
        line: &mut LineEditor,
        names_for: impl FnOnce(&str, &str) -> Vec<String>,
    ) {
        if let Some(cycle) = &mut self.cycle {
            line.replace_to_cursor(cycle.start, &cycle.names[cycle.next]);
            cycle.next = (cycle.next + 1) % cycle.names.len();
            return;
        }
        let start = line.word_start();
        let word = line.text()[start..line.cursor()].to_owned();
        let names = names_for(&line.text()[..start], &word);
        let common = common_prefix(&names).to_owned();
        if common.len() > word.len() {
            line.replace_to_cursor(start, &common);
        }
        if names.len() > 1 {
            self.cycle = Some(Cycle {
                start,
                names,
                next: 0,
            });
        }
    }

    /// Ends a run of presses: typing, moving the cursor, or another key.
    pub(crate) fn end(&mut self) {
        self.cycle = None;
    }
}

/// Returns the longest start all of `names` share.
fn common_prefix(names: &[String]) -> &str {
    let Some((first, rest)) = names.split_first() else {
        return "";
    };
    let length = rest.iter().fold(first.len(), |length, name| {
        first[..length]
            .char_indices()
            .zip(name.chars())
            .find(|((_, mine), theirs)| mine != theirs)
            .map_or(length.min(name.len()), |((index, _), _)| index)
    });
    &first[..length]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_prefix_is_whole_characters() {
        let names = ["kitty".to_owned(), "kill".to_owned()];
        assert_eq!(common_prefix(&names), "ki");
        let names = ["é1".to_owned(), "é2".to_owned()];
        assert_eq!(common_prefix(&names), "é");
        assert_eq!(common_prefix(&["a".to_owned(), "ab".to_owned()]), "a");
        assert_eq!(common_prefix(&[]), "");
    }
}
