//! `set-style`'s arguments: which style variant, and the outputs to show it.

use std::borrow::Cow;
use std::fmt;

use vaht_ipc::{
    LookWithVariants, OutputKey, Scope, Scoped as _, StyleVariantName, WorkspaceNumber,
};

use crate::config::SettingChange;

/// A style, or a variant of it, given to every output and workspace without
/// one of its own, or to particular ones.
///
/// It is `set-style [--output <connector>]... [--connector <connector>]...
/// [--workspace <number>]... [--style-variant <name>] <style>`, or
/// `--match-wider` in place of the style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StyleAssignment {
    /// What they show; none for what the next wider scope does.
    variant: Option<StyleVariantName>,
    /// What it is for: each output named on each workspace named.
    scopes: Vec<AssignedScope>,
}

/// One output and workspace a style is given to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AssignedScope {
    /// Both, the output given by connector or by what its display is called.
    scope: Scope,
    /// What the output's table is named after, if it is given by connector.
    key: OutputKey,
}

impl StyleAssignment {
    /// The word before each output named, whose display it is for.
    pub(crate) const OUTPUT_FLAG: &str = "--output";

    /// The word before each connector named, whatever display is on it.
    pub(crate) const CONNECTOR_FLAG: &str = "--connector";

    /// The word before each workspace named.
    pub(crate) const WORKSPACE_FLAG: &str = "--workspace";

    /// The word before the variant's name.
    pub(crate) const VARIANT_FLAG: &str = "--style-variant";

    /// What stands for the style to have none, and match a wider choice.
    pub(crate) const MATCH_WIDER: &str = "--match-wider";

    /// Returns `variant` given to what `scope` says; without one, that shows
    /// what the next wider scope does.
    pub(crate) fn new(scope: Scope, variant: Option<StyleVariantName>) -> Self {
        Self {
            variant,
            scopes: vec![AssignedScope {
                scope,
                key: OutputKey::Display,
            }],
        }
    }

    /// Parses `set-style`'s arguments.
    ///
    /// # Errors
    ///
    /// Returns what is missing, what is no workspace's number, or that a
    /// variant is given without its style.
    pub(super) fn parse(arguments: &str) -> Result<Self, String> {
        let mut outputs = Vec::new();
        let mut workspaces = Vec::new();
        let mut style_variant = None;
        let mut rest = arguments.trim();
        while let Some((
            flag @ (Self::OUTPUT_FLAG
            | Self::CONNECTOR_FLAG
            | Self::WORKSPACE_FLAG
            | Self::VARIANT_FLAG),
            after,
        )) = Self::first_word(rest)
        {
            let (named, after) =
                Self::first_word(after).ok_or_else(|| format!("`{flag}` needs a name after it"))?;
            match flag {
                Self::OUTPUT_FLAG => {
                    outputs.push((Some(named.to_owned()), OutputKey::Display));
                }
                Self::CONNECTOR_FLAG => {
                    outputs.push((Some(named.to_owned()), OutputKey::Connector));
                }
                Self::VARIANT_FLAG => {
                    vaht_ipc::check_variant_name(named).map_err(|error| error.to_string())?;
                    style_variant = Some(named.to_owned());
                }
                _ => {
                    let number: WorkspaceNumber = named
                        .parse()
                        .map_err(|error: vaht_ipc::NotAWorkspaceNumber| error.to_string())?;
                    workspaces.push(Some(number));
                }
            }
            rest = after;
        }
        let variant = match (rest, style_variant) {
            ("", _) => return Err("`set-style` needs a style's name".to_owned()),
            (Self::MATCH_WIDER, None) => None,
            (Self::MATCH_WIDER, Some(_)) => {
                return Err(format!(
                    "`{}` needs a style, not `{}`",
                    Self::VARIANT_FLAG,
                    Self::MATCH_WIDER
                ));
            }
            (style, style_variant) => Some(StyleVariantName {
                style: style.to_owned(),
                style_variant,
            }),
        };
        if outputs.is_empty() {
            outputs.push((None, OutputKey::Display));
        }
        if workspaces.is_empty() {
            workspaces.push(None);
        }
        let scopes = outputs
            .iter()
            .flat_map(|(output, key)| {
                workspaces.iter().map(|workspace| AssignedScope {
                    scope: Scope {
                        output: output.clone(),
                        workspace: *workspace,
                    },
                    key: *key,
                })
            })
            .collect();
        Ok(Self { variant, scopes })
    }

    /// Returns the changes to the settings that give it, their look being
    /// `now`.
    ///
    /// What has it already is not changed. What then has none has its table
    /// taken away. An output is given it where its own choices are made
    /// ([`vaht_ipc::Scoped::own_scope`]).
    pub(crate) fn changes(&self, now: &LookWithVariants) -> Vec<SettingChange> {
        self.scopes
            .iter()
            .map(|assigned| {
                now.look
                    .own_scope(&assigned.scope, &now.displays, assigned.key)
            })
            .filter(|scope| now.assigned_to(scope) != self.variant)
            .flat_map(|scope| match SettingChange::taking_away(&scope) {
                Some(taken)
                    if self.variant.is_none() && !now.look.shares_table_with_workspaces(&scope) =>
                {
                    vec![taken]
                }
                _ => SettingChange::assigning(&scope, self.variant.as_ref()).to_vec(),
            })
            .collect()
    }

    /// Returns the first word of `text`, or what it has in quotation marks, and
    /// what follows; none if there is no word.
    fn first_word(text: &str) -> Option<(&str, &str)> {
        let (word, rest) = if let Some(quoted) = text.strip_prefix('"') {
            quoted.split_once('"')?
        } else {
            text.split_once(char::is_whitespace).unwrap_or((text, ""))
        };
        (!word.is_empty()).then_some((word, rest.trim_start()))
    }

    /// Returns `name` as [`Self::first_word`] reads it: in quotation marks where
    /// it has a space.
    fn word(name: &str) -> Cow<'_, str> {
        if name.contains(char::is_whitespace) {
            format!("\"{name}\"").into()
        } else {
            name.into()
        }
    }
}

impl fmt::Display for StyleAssignment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The scopes are each output on each workspace: each named once.
        let mut outputs: Vec<(&str, &str)> = Vec::new();
        let mut workspaces: Vec<WorkspaceNumber> = Vec::new();
        for AssignedScope { scope, key } in &self.scopes {
            let flag = match key {
                OutputKey::Display => Self::OUTPUT_FLAG,
                OutputKey::Connector => Self::CONNECTOR_FLAG,
            };
            if let Some(output) = scope.output.as_deref()
                && !outputs.contains(&(flag, output))
            {
                outputs.push((flag, output));
            }
            if let Some(number) = scope.workspace
                && !workspaces.contains(&number)
            {
                workspaces.push(number);
            }
        }
        for (flag, output) in outputs {
            write!(formatter, "{flag} {} ", Self::word(output))?;
        }
        for number in workspaces {
            write!(formatter, "{} {number} ", Self::WORKSPACE_FLAG)?;
        }
        let Some(variant) = &self.variant else {
            return formatter.write_str(Self::MATCH_WIDER);
        };
        if let Some(name) = &variant.style_variant {
            write!(formatter, "{} {} ", Self::VARIANT_FLAG, Self::word(name))?;
        }
        formatter.write_str(&variant.style)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use vaht_ipc::DisplayNames;

    use super::*;

    /// A display of its own kind on HDMI-A-1.
    fn displays() -> DisplayNames {
        let mut displays = DisplayNames::default();
        displays.insert("HDMI-A-1", "Acme Inc. TV".to_owned());
        displays
    }

    /// Returns the changes `arguments` makes to `look`, each as it is written.
    fn changes(arguments: &str, look: serde_json::Value) -> Vec<String> {
        let now = LookWithVariants {
            look: serde_json::from_value(look).expect("the look has the type's shape"),
            variants: vaht_ipc::StyleVariants::default(),
            displays: displays(),
        };
        StyleAssignment::parse(arguments)
            .expect("the arguments are well-formed")
            .changes(&now)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[rstest]
    #[case::the_name_may_have_spaces("--output DP-2 --output HDMI-A-1 My Style")]
    #[case::outputs_on_workspaces("--output DP-2 --output eDP-1 --workspace 2 --workspace 3 nord")]
    #[case::a_variant("--output DP-2 --style-variant night nord")]
    #[case::a_variant_with_spaces("--style-variant \"red tint\" classic")]
    #[case::a_connector("--output DP-2 --connector HDMI-A-1 --workspace 2 nord")]
    #[case::matching("--output DP-2 --match-wider")]
    #[case::a_display("--output \"Acme Inc. TV\" --workspace 2 nord")]
    fn it_is_written_as_it_is_read(#[case] written: &str) {
        let parsed = StyleAssignment::parse(written).expect("the arguments are well-formed");
        assert_eq!(parsed.to_string(), written);
    }

    #[test]
    fn each_output_named_gets_the_style_on_each_workspace_named() {
        let made = changes(
            "--output DP-2 --output eDP-1 --workspace 2 --workspace 3 nord",
            json!({}),
        );
        let styles: Vec<&String> = made.iter().filter(|made| made.contains("nord")).collect();
        assert_eq!(
            styles,
            [
                "outputs.DP-2.workspaces.2.style \"nord\"",
                "outputs.DP-2.workspaces.3.style \"nord\"",
                "outputs.eDP-1.workspaces.2.style \"nord\"",
                "outputs.eDP-1.workspaces.3.style \"nord\"",
            ]
        );
    }

    #[rstest]
    #[case::a_new_one_for_its_display(json!({}), "--output HDMI-A-1", "outputs.\"Acme Inc. TV\".style \"nord\"")]
    #[case::the_connector_asked_for(json!({}), "--connector HDMI-A-1", "outputs.HDMI-A-1.style \"nord\"")]
    #[case::the_display_by_its_name(json!({}), "--output \"Acme Inc. TV\"", "outputs.\"Acme Inc. TV\".style \"nord\"")]
    #[case::where_its_connector_has_one(
        json!({ "outputs": { "HDMI-A-1": { "style": "dark" } } }),
        "--output HDMI-A-1",
        "outputs.HDMI-A-1.style \"nord\""
    )]
    fn an_output_gets_it_by_its_display_or_its_connector(
        #[case] look: serde_json::Value,
        #[case] output: &str,
        #[case] written: &str,
    ) {
        let made = changes(&format!("{output} nord"), look);
        assert_eq!(made.first().map(String::as_str), Some(written));
    }

    #[test]
    fn what_shows_it_already_is_not_changed_and_what_then_has_none_is_taken_away() {
        let now = json!({
            "style": "nord",
            "outputs": { "DP-2": { "style": "nord", "workspaces": { "2": { "style": "dark" } } } },
        });
        assert_eq!(changes("nord", now.clone()), [""; 0]);
        assert_eq!(
            changes("--style-variant night nord", now.clone()),
            ["style \"nord\"", "style_variant \"night\""]
        );
        assert_eq!(
            changes("--output DP-3 --match-wider", now.clone()),
            [""; 0],
            "it does already"
        );
        assert_eq!(
            changes("--output DP-2 --match-wider", now.clone()),
            ["outputs.DP-2.style", "outputs.DP-2.style_variant"],
            "its workspace's stays"
        );
        assert_eq!(
            changes("--output DP-2 --workspace 2 --match-wider", now),
            ["outputs.DP-2.workspaces.2"]
        );
    }

    #[rstest]
    #[case::nothing("")]
    #[case::no_output("--output")]
    #[case::no_style("--output DP-2")]
    #[case::no_such_workspace("--workspace 0 nord")]
    #[case::a_variant_of_nothing("--style-variant night")]
    #[case::a_variant_of_what_is_matched("--style-variant night --match-wider")]
    #[case::an_open_quotation("--style-variant \"red tint classic")]
    fn a_style_and_what_each_flag_names_are_needed(#[case] arguments: &str) {
        let parsed = StyleAssignment::parse(arguments);
        assert!(parsed.is_err(), "{arguments:?}: {parsed:?}");
    }
}
