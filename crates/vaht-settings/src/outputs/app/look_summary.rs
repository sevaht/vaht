//! A look in words, as the line for a profile's style says it.

use std::collections::BTreeMap;
use std::fmt;

use vaht_ipc::Look;
use vaht_ui::Style;

/// A look as words: its style and the choices of its options, then the same
/// for each workspace, output and output's workspace with a style of its own.
#[derive(Debug, Clone, Copy)]
pub(super) struct LookSummary<'look>(pub(super) &'look Look);

impl LookSummary<'_> {
    /// Writes one style, `default` if none is named, and its `options`.
    fn write_choice(
        formatter: &mut fmt::Formatter<'_>,
        style: Option<&str>,
        options: &BTreeMap<String, String>,
    ) -> fmt::Result {
        formatter.write_str(style.unwrap_or(Style::DEFAULT_NAME))?;
        let mut before = " (";
        for (option, choice) in options {
            write!(formatter, "{before}{option} {choice}")?;
            before = ", ";
        }
        if !options.is_empty() {
            formatter.write_str(")")?;
        }
        Ok(())
    }
}

impl fmt::Display for LookSummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        Self::write_choice(formatter, self.0.style.as_deref(), &self.0.style_options)?;
        for (scope, choice) in self.0.choices().skip(1) {
            formatter.write_str("; ")?;
            match (&scope.output, scope.workspace) {
                (Some(connector), Some(number)) => {
                    write!(formatter, "{connector} on workspace {number}: ")?;
                }
                (Some(connector), None) => write!(formatter, "{connector}: ")?,
                (None, Some(number)) => write!(formatter, "workspace {number}: ")?,
                (None, None) => {}
            }
            Self::write_choice(formatter, choice.style.as_deref(), &choice.style_options)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use vaht_ipc::{LookChoice, WorkspaceNumber};

    use super::*;

    #[test]
    fn a_look_names_its_style_options_and_each_choice_of_its_own() {
        let options = |name: &str, choice: &str| (name.to_owned(), choice.to_owned());
        let mine = LookChoice {
            style: Some("mine".to_owned()),
            ..LookChoice::default()
        };
        let two = WorkspaceNumber::new(NonZeroUsize::new(2).expect("from 1"));
        let look = Look {
            style_options: BTreeMap::from([options("palette", "red"), options("size", "large")]),
            workspace_styles: BTreeMap::from([(two, mine.clone())]),
            outputs: BTreeMap::from([("DP-2".to_owned(), mine.into())]),
            ..Look::default()
        };
        assert_eq!(
            LookSummary(&look).to_string(),
            "default (palette red, size large); workspace 2: mine; DP-2: mine"
        );
    }
}
