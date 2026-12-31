//! Which windows a command is about, and the command `vaht run` runs.

use vaht_ipc::{Target, WindowMatch};

/// The windows `vaht run` runs its command on; the focused one by default.
#[derive(Debug, Default, clap::Args)]
pub struct TargetArguments {
    /// The window it acts on, by id (see `vaht windows`).
    #[arg(long, value_name = "ID", conflicts_with_all = ["matching", "under_pointer"])]
    pub window: Option<u64>,
    /// The topmost window that matches: `--match app_id=kitty`. Given again,
    /// both must hold.
    #[arg(long = "match", value_name = "KEY=VALUE", value_parser = parse_match)]
    #[arg(conflicts_with = "under_pointer")]
    pub matching: Vec<WindowMatch>,
    /// Every window that matches, not only the topmost.
    #[arg(long, requires = "matching")]
    pub all: bool,
    /// The window under the pointer.
    #[arg(long)]
    pub under_pointer: bool,
}

impl TargetArguments {
    /// Returns the target as the protocol writes it.
    #[must_use]
    pub fn target(&self) -> Target {
        if let Some(id) = self.window {
            Target::Id(id)
        } else if self.under_pointer {
            Target::UnderPointer
        } else if let Some(matching) = joined(&self.matching) {
            if self.all {
                Target::EveryMatch(matching)
            } else {
                Target::Match(matching)
            }
        } else {
            Target::Focused
        }
    }
}

/// Returns the match that holds where each of `matches` does; none if there
/// are none.
pub(super) fn joined(matches: &[WindowMatch]) -> Option<WindowMatch> {
    (!matches.is_empty()).then(|| {
        WindowMatch(
            matches
                .iter()
                .flat_map(|WindowMatch(keys)| keys.clone())
                .collect(),
        )
    })
}

/// The keys of a window match whose value is a text, whatever it looks like.
const TEXT_KEYS: [&str; 4] = ["app_id", "title", "tag", "output"];

/// Reads one `--match`: `app_id=kitty`, `title~=Inbox.*` for an expression, or
/// a whole match as JSON.
pub(super) fn parse_match(text: &str) -> Result<WindowMatch, String> {
    if text.trim_start().starts_with('{') {
        return serde_json::from_str(text).map_err(|error| error.to_string());
    }
    let (key, value) = text
        .split_once('=')
        .ok_or("write key=value, key~=expression, or a JSON object")?;
    let (key, value) = if let Some(key) = key.strip_suffix('~') {
        (key, serde_json::json!({ "regex": value }))
    } else if TEXT_KEYS.contains(&key) {
        (key, value.into())
    } else {
        // `7`, `true`, or a word such as `current`.
        let read = serde_json::from_str(value).unwrap_or_else(|_word| value.into());
        (key, read)
    };
    Ok(WindowMatch(
        std::iter::once((key.to_owned(), value)).collect(),
    ))
}

/// Reads a command written as `vaht run` takes it: an action, or any form a
/// binding takes as JSON.
///
/// # Errors
///
/// Returns an error if it starts as JSON does and is none.
pub fn parse_command(text: &str) -> Result<serde_json::Value, serde_json::Error> {
    if text.trim_start().starts_with(['{', '[']) {
        serde_json::from_str(text)
    } else {
        Ok(text.into())
    }
}

/// Returns the command of the words `action` and `arguments`, as the shell
/// split them.
pub(super) fn command_of(action: &str, arguments: &[String]) -> serde_json::Value {
    if arguments.is_empty() {
        // Its parser has let nothing else through.
        return parse_command(action).unwrap_or_else(|_| action.into());
    }
    // The words of a program's command line, which vaht has a shell split
    // again. A single one is that whole line, as a binding writes it.
    let program_words = match action {
        "exec" => arguments,
        "focus-or-exec" => &arguments[1..],
        _ => &[],
    };
    let given = &arguments[..arguments.len() - program_words.len()];
    // A style variant's name may hold spaces, and then stands in quotation
    // marks.
    let is_quoted = |word: &str| action == "set-style" && word.contains(char::is_whitespace);
    std::iter::once(action.to_owned())
        .chain(given.iter().map(|word| {
            if is_quoted(word) {
                format!("\"{word}\"")
            } else {
                word.clone()
            }
        }))
        .chain(program_words.iter().map(|word| {
            if program_words.len() > 1 {
                shell_quoted(word)
            } else {
                word.clone()
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
        .into()
}

/// Returns `word` so that a shell reads it as that one word.
fn shell_quoted(word: &str) -> String {
    let is_plain =
        |character: char| character.is_ascii_alphanumeric() || "_-+=:,./@%".contains(character);
    if !word.is_empty() && word.chars().all(is_plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::text("app_id=kitty", r#"{"app_id":"kitty"}"#)]
    #[case::text_that_looks_like_a_number("title=7", r#"{"title":"7"}"#)]
    #[case::text_with_an_equals_sign("title=a=b", r#"{"title":"a=b"}"#)]
    #[case::expression("title~=Inbox.*", r#"{"title":{"regex":"Inbox.*"}}"#)]
    #[case::number("workspace=2", r#"{"workspace":2}"#)]
    #[case::word("workspace=current", r#"{"workspace":"current"}"#)]
    #[case::state("focused=true", r#"{"focused":true}"#)]
    #[case::json(r#"{"not":{"tag":"a"}}"#, r#"{"not":{"tag":"a"}}"#)]
    fn a_match_is_read(#[case] written: &str, #[case] expected: &str) {
        let read = parse_match(written).expect(written);
        assert_eq!(serde_json::to_string(&read).expect("plain data"), expected);
    }

    #[test]
    fn a_match_without_a_value_is_refused() {
        assert!(parse_match("kitty").is_err());
        assert!(parse_match("{kitty").is_err());
    }

    #[rstest]
    #[case::one_word(&["workspace 2"], "\"workspace 2\"")]
    #[case::words(&["set-title", "my notes"], "\"set-title my notes\"")]
    #[case::variant(&["set-style", "--style-variant", "red tint", "default"], r#""set-style --style-variant \"red tint\" default""#)]
    #[case::program_words(&["exec", "kitty", "--title", "my notes"], "\"exec kitty --title 'my notes'\"")]
    #[case::program_line(&["exec", "kitty --title notes"], "\"exec kitty --title notes\"")]
    #[case::quote(&["exec", "echo", "it's"], r#""exec echo 'it'\\''s'""#)]
    #[case::nothing(&["exec", "echo", ""], "\"exec echo ''\"")]
    #[case::beside_a_name(&["focus-or-exec", "kitty", "kitty", "a b"], "\"focus-or-exec kitty kitty 'a b'\"")]
    #[case::json(&[r#"{"exec":"kitty"}"#], r#"{"exec":"kitty"}"#)]
    fn the_words_of_a_command_are_kept(#[case] words: &[&str], #[case] expected: &str) {
        let arguments: Vec<String> = words[1..].iter().map(|&word| word.to_owned()).collect();
        assert_eq!(command_of(words[0], &arguments).to_string(), expected);
    }
}
