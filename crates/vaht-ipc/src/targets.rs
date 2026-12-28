//! Which windows a request is about.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which windows a request means, each key as a window matcher of the
/// configuration has it.
///
/// `{"app_id":"kitty","workspace":"current"}`; a text is matched exactly, or
/// by an expression, `{"title":{"regex":"Inbox.*"}}`. Every key given must
/// match, and `{}` matches every window. Beside a matcher's own keys it takes
/// `id`, `pid` and `output` (a connector).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct WindowMatch(pub serde_json::Map<String, serde_json::Value>);

/// The windows [`crate::Request::Run`] runs its command on.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Target {
    /// The window with the keyboard focus, or none if none has it.
    #[default]
    Focused,
    /// The window under the pointer.
    UnderPointer,
    /// The window with this id.
    Id(u64),
    /// The topmost window matching.
    Match(WindowMatch),
    /// Each window matching, topmost first.
    EveryMatch(WindowMatch),
}

impl Target {
    /// Returns whether this is the usual target, which is not written out.
    pub(crate) const fn is_focused(&self) -> bool {
        matches!(self, Self::Focused)
    }
}

/// What [`crate::Request::WaitWindow`] waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum WaitUntil {
    /// A window matches.
    #[default]
    Open,
    /// No window matches.
    Closed,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::focused(Target::Focused, r#""focused""#)]
    #[case::under_the_pointer(Target::UnderPointer, r#""under-pointer""#)]
    #[case::one(Target::Id(7), r#"{"id":7}"#)]
    #[case::matching(Target::Match(kitty()), r#"{"match":{"app_id":"kitty"}}"#)]
    #[case::every(Target::EveryMatch(kitty()), r#"{"every-match":{"app_id":"kitty"}}"#)]
    fn a_target_reads_as_it_is_written(#[case] target: Target, #[case] written: &str) {
        assert_eq!(serde_json::to_string(&target).expect("plain data"), written);
        let read: Target = serde_json::from_str(written).expect(written);
        assert_eq!(read, target);
    }

    /// Matches kitty's windows.
    fn kitty() -> WindowMatch {
        serde_json::from_str(r#"{"app_id":"kitty"}"#).expect("a JSON object")
    }
}
