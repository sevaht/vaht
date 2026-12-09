//! `set-style`'s arguments: a style, and the outputs it is for.

use std::fmt;

use vaht_ipc::{LookScope, WorkspaceNumber};

use crate::config::SettingChange;

/// A style given to every output and workspace without one of its own, or to
/// particular outputs and workspaces:
/// `set-style [--output <connector>]... [--workspace <number>]... <name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StyleAssignment {
    /// The style's name.
    style: String,
    /// What it is for: each output named on each workspace named.
    scopes: Vec<LookScope>,
}

impl StyleAssignment {
    /// The word before each output named.
    pub(crate) const OUTPUT_FLAG: &str = "--output";

    /// The word before each workspace named.
    pub(crate) const WORKSPACE_FLAG: &str = "--workspace";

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
    /// Returns what is missing or no workspace's number.
    pub(super) fn parse(arguments: &str) -> Result<Self, String> {
        let mut outputs = Vec::new();
        let mut workspaces = Vec::new();
        let mut rest = arguments.trim();
        while let Some((flag @ (Self::OUTPUT_FLAG | Self::WORKSPACE_FLAG), after)) =
            Self::first_word(rest)
        {
            let (named, after) = Self::first_word(after)
                .ok_or_else(|| format!("`{flag}` needs an output's connector or a number"))?;
            if flag == Self::OUTPUT_FLAG {
                outputs.push(Some(named.to_owned()));
            } else {
                let number: WorkspaceNumber = named
                    .parse()
                    .map_err(|error: vaht_ipc::NotAWorkspaceNumber| error.to_string())?;
                workspaces.push(Some(number));
            }
            rest = after;
        }
        if rest.is_empty() || rest == Self::OUTPUT_FLAG || rest == Self::WORKSPACE_FLAG {
            return Err("`set-style` needs a style's name".to_owned());
        }
        if outputs.is_empty() {
            outputs.push(None);
        }
        if workspaces.is_empty() {
            workspaces.push(None);
        }
        let scopes = outputs
            .iter()
            .flat_map(|output| {
                workspaces.iter().map(|workspace| LookScope {
                    output: output.clone(),
                    workspace: *workspace,
                })
            })
            .collect();
        Ok(Self {
            style: rest.to_owned(),
            scopes,
        })
    }

    /// Returns the changes to the settings that give the style.
    pub(crate) fn changes(&self) -> Vec<SettingChange> {
        self.scopes
            .iter()
            .map(|scope| SettingChange::of_style(scope, &self.style))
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
        // The scopes are each output on each workspace: each named once.
        let mut outputs: Vec<&str> = Vec::new();
        let mut workspaces: Vec<WorkspaceNumber> = Vec::new();
        for scope in &self.scopes {
            if let Some(connector) = scope.output.as_deref()
                && !outputs.contains(&connector)
            {
                outputs.push(connector);
            }
            if let Some(number) = scope.workspace
                && !workspaces.contains(&number)
            {
                workspaces.push(number);
            }
        }
        for connector in outputs {
            write!(formatter, "{} {connector} ", Self::OUTPUT_FLAG)?;
        }
        for number in workspaces {
            write!(formatter, "{} {number} ", Self::WORKSPACE_FLAG)?;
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
        assert_eq!(
            common.changes(),
            [SettingChange::of_style(&LookScope::default(), "My Style")]
        );
    }

    #[test]
    fn each_output_named_gets_the_style_on_each_workspace_named() {
        let written = "--output DP-2 --output eDP-1 --workspace 2 --workspace 3 nord";
        let parsed = StyleAssignment::parse(written).expect("outputs and workspaces");
        assert_eq!(parsed.changes().len(), 4);
        assert_eq!(parsed.to_string(), written);
    }

    #[test]
    fn a_style_and_what_each_flag_names_are_needed() {
        for arguments in ["", "--output", "--output DP-2", "--workspace 0 nord"] {
            let parsed = StyleAssignment::parse(arguments);
            assert!(parsed.is_err(), "{arguments:?}: {parsed:?}");
        }
    }
}
