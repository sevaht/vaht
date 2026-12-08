//! `set-style`'s arguments: a style, and the outputs it is for.

use std::fmt;

use crate::config::{LookScope, SettingChange};

/// A style given to every output without one of its own, or to particular
/// outputs: `set-style [--output <connector>]... <name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StyleAssignment {
    /// The style's name.
    style: String,
    /// What it is for: one scope for every output, or one per output named.
    scopes: Vec<LookScope>,
}

impl StyleAssignment {
    /// The word before each output named.
    pub(crate) const OUTPUT_FLAG: &str = "--output";

    /// Returns `style` given to what `scope` says.
    pub(crate) fn new(scope: LookScope, style: String) -> Self {
        Self {
            style,
            scopes: vec![scope],
        }
    }

    /// Parses `set-style`'s arguments.
    ///
    /// # Errors
    ///
    /// Returns what is missing.
    pub(super) fn parse(arguments: &str) -> Result<Self, String> {
        let mut scopes = Vec::new();
        let mut rest = arguments.trim();
        while let Some((Self::OUTPUT_FLAG, after)) = Self::first_word(rest) {
            let (connector, after) = Self::first_word(after)
                .ok_or_else(|| "`--output` needs an output's connector".to_owned())?;
            scopes.push(LookScope::Output(connector.to_owned()));
            rest = after;
        }
        if rest.is_empty() || rest == Self::OUTPUT_FLAG {
            return Err("`set-style` needs a style's name".to_owned());
        }
        if scopes.is_empty() {
            scopes.push(LookScope::EveryOutput);
        }
        Ok(Self {
            style: rest.to_owned(),
            scopes,
        })
    }

    /// Returns the changes to the settings that give the style.
    pub(crate) fn changes(&self) -> Vec<SettingChange> {
        self.scopes
            .iter()
            .map(|scope| scope.style(&self.style))
            .collect()
    }

    /// Returns the first word of `text` and what follows it; none if there
    /// is no word.
    fn first_word(text: &str) -> Option<(&str, &str)> {
        if text.is_empty() {
            return None;
        }
        Some(
            text.split_once(char::is_whitespace)
                .map_or((text, ""), |(word, rest)| (word, rest.trim_start())),
        )
    }
}

impl fmt::Display for StyleAssignment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for scope in &self.scopes {
            if let LookScope::Output(connector) = scope {
                write!(formatter, "{} {connector} ", Self::OUTPUT_FLAG)?;
            }
        }
        formatter.write_str(&self.style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_are_named_before_the_style_whose_name_may_have_spaces() {
        let parsed = StyleAssignment::parse("--output DP-2 --output HDMI-A-1 My Style")
            .expect("two outputs and a style");
        assert_eq!(parsed.changes().len(), 2);
        assert_eq!(
            parsed.to_string(),
            "--output DP-2 --output HDMI-A-1 My Style"
        );
        let common = StyleAssignment::parse("My Style").expect("a style");
        assert_eq!(common.changes(), [LookScope::EveryOutput.style("My Style")]);
    }

    #[test]
    fn a_style_and_each_outputs_connector_are_needed() {
        for arguments in ["", "--output", "--output DP-2"] {
            let parsed = StyleAssignment::parse(arguments);
            assert!(parsed.is_err(), "{arguments:?}: {parsed:?}");
        }
    }
}
