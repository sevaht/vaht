//! A look in words, as the line for a profile's style says it.

use std::collections::BTreeMap;
use std::fmt;

use vaht_ipc::Look;
use vaht_ui::Style;

/// A look as words: its style and the choices of its options, then the same
/// for each monitor with a style of its own.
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
        for (connector, choice) in &self.0.outputs {
            write!(formatter, "; {connector}: ")?;
            Self::write_choice(formatter, choice.style.as_deref(), &choice.style_options)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::LookChoice;

    use super::*;

    #[test]
    fn a_look_names_its_style_options_and_each_monitors_own() {
        let options = |name: &str, choice: &str| (name.to_owned(), choice.to_owned());
        let look = Look {
            style: None,
            style_options: BTreeMap::from([options("palette", "red"), options("size", "large")]),
            outputs: BTreeMap::from([(
                "DP-2".to_owned(),
                LookChoice {
                    style: Some("mine".to_owned()),
                    ..LookChoice::default()
                },
            )]),
        };
        assert_eq!(
            LookSummary(&look).to_string(),
            "default (palette red, size large); DP-2: mine"
        );
    }
}
