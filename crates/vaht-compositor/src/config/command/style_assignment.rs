//! `set-style`'s arguments: what outputs are to start from, and which.

use std::fmt;

use vaht_ipc::{LookWithVariants, Scope, Scoped as _, StyleBase, StyleVariants, WorkspaceNumber};

use crate::config::SettingChange;

/// A style, or a variant of it, given to every output and workspace without
/// one of its own, or to particular ones.
///
/// It is `set-style [--output <connector>]... [--workspace <number>]...
/// [--style-variant <name>] <style>`, or `--match-wider` in place of the style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StyleAssignment {
    /// What they start from; none for what the next wider choice has.
    base: Option<StyleBase>,
    /// What it is for: each output named on each workspace named.
    scopes: Vec<Scope>,
}

impl StyleAssignment {
    /// The word before each output named.
    pub(crate) const OUTPUT_FLAG: &str = "--output";

    /// The word before each workspace named.
    pub(crate) const WORKSPACE_FLAG: &str = "--workspace";

    /// The word before the variant's name.
    pub(crate) const VARIANT_FLAG: &str = "--style-variant";

    /// What stands for the style to have none, and match a wider choice.
    pub(crate) const MATCH_WIDER: &str = "--match-wider";

    /// Returns `base` given to what `scope` says; without one, that matches
    /// the next wider choice.
    pub(crate) fn new(scope: Scope, base: Option<StyleBase>) -> Self {
        Self {
            base,
            scopes: vec![scope],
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
            flag @ (Self::OUTPUT_FLAG | Self::WORKSPACE_FLAG | Self::VARIANT_FLAG),
            after,
        )) = Self::first_word(rest)
        {
            let (named, after) =
                Self::first_word(after).ok_or_else(|| format!("`{flag}` needs a name after it"))?;
            match flag {
                Self::OUTPUT_FLAG => outputs.push(Some(named.to_owned())),
                Self::VARIANT_FLAG => {
                    StyleVariants::check_name(named).map_err(|error| error.to_string())?;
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
        let base = match (rest, style_variant) {
            ("", _) => return Err("`set-style` needs a style's name".to_owned()),
            (Self::MATCH_WIDER, None) => None,
            (Self::MATCH_WIDER, Some(_)) => {
                return Err(format!(
                    "`{}` needs a style, not `{}`",
                    Self::VARIANT_FLAG,
                    Self::MATCH_WIDER
                ));
            }
            (style, style_variant) => Some(StyleBase {
                style: style.to_owned(),
                style_variant,
            }),
        };
        if outputs.is_empty() {
            outputs.push(None);
        }
        if workspaces.is_empty() {
            workspaces.push(None);
        }
        let scopes = outputs
            .iter()
            .flat_map(|output| {
                workspaces.iter().map(|workspace| Scope {
                    output: output.clone(),
                    workspace: *workspace,
                })
            })
            .collect();
        Ok(Self { base, scopes })
    }

    /// Returns the changes to the settings that give it, their look being
    /// `now`.
    ///
    /// What starts from it already is not changed, so its own choices of
    /// options stay. What then says nothing has its table taken away.
    pub(crate) fn changes(&self, now: &LookWithVariants) -> Vec<SettingChange> {
        let starts_so = |scope: &Scope| {
            let own = now.look.choice_of(scope).unwrap_or_default();
            match &self.base {
                None => !own.names_base(),
                Some(base) => {
                    (own.names_base() || scope.is_everywhere()) && now.base_of(scope) == *base
                }
            }
        };
        let says_nothing_after = |scope: &Scope| {
            let own = now.look.choice_of(scope).unwrap_or_default();
            self.base.is_none()
                && own.dialog_theme.is_none()
                && !now.look.shares_table_with_workspaces(scope)
        };
        self.scopes
            .iter()
            .filter(|scope| !starts_so(scope))
            .flat_map(|scope| match SettingChange::taking_away(scope) {
                Some(taken) if says_nothing_after(scope) => vec![taken],
                _ => SettingChange::of_base(scope, self.base.as_ref()).to_vec(),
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
        let Some(base) = &self.base else {
            return formatter.write_str(Self::MATCH_WIDER);
        };
        match &base.style_variant {
            Some(name) if name.contains(char::is_whitespace) => {
                write!(formatter, "{} \"{name}\" ", Self::VARIANT_FLAG)?;
            }
            Some(name) => write!(formatter, "{} {name} ", Self::VARIANT_FLAG)?,
            None => {}
        }
        formatter.write_str(&base.style)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// Returns the changes `arguments` makes to `look`, each as it is written.
    fn changes(arguments: &str, look: serde_json::Value) -> Vec<String> {
        let now = LookWithVariants {
            look: serde_json::from_value(look).expect("the look has the type's shape"),
            variants: StyleVariants::default(),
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
    #[case::a_variant_with_spaces("--style-variant \"red tint\" default")]
    #[case::matching("--output DP-2 --match-wider")]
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

    #[test]
    fn another_start_drops_the_options_chosen_and_the_same_one_changes_nothing() {
        let now = json!({
            "style": "nord",
            "style_options": { "palette": "blue" },
            "outputs": { "DP-2": { "style_options": { "palette": "red" } } },
        });
        assert_eq!(changes("nord", now.clone()), [""; 0]);
        assert_eq!(
            changes("--style-variant night nord", now.clone()),
            ["style \"nord\"", "style_variant \"night\"", "style_options"]
        );
        assert_eq!(
            changes("--output DP-2 nord", now.clone()).len(),
            3,
            "DP-2 matched it, and starts from it by itself after"
        );
        assert_eq!(
            changes("--output DP-2 --match-wider", now),
            [""; 0],
            "it does already"
        );
        assert_eq!(
            changes(
                "--output DP-2 --match-wider",
                json!({ "outputs": { "DP-2": { "style": "nord" } } })
            ),
            ["outputs.DP-2"],
            "nothing is left of it"
        );
    }

    #[rstest]
    #[case::nothing("")]
    #[case::no_output("--output")]
    #[case::no_style("--output DP-2")]
    #[case::no_such_workspace("--workspace 0 nord")]
    #[case::a_variant_of_nothing("--style-variant night")]
    #[case::a_variant_of_what_is_matched("--style-variant night --match-wider")]
    #[case::an_open_quotation("--style-variant \"red tint default")]
    fn a_style_and_what_each_flag_names_are_needed(#[case] arguments: &str) {
        let parsed = StyleAssignment::parse(arguments);
        assert!(parsed.is_err(), "{arguments:?}: {parsed:?}");
    }
}
