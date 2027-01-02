//! Where a choice of look or wallpaper applies, and which of several an
//! output shows.
//!
//! Every output has a usual choice and may have others for particular
//! workspaces; so may any one output, in their place. An output with a choice
//! of its own shows its own: for the workspace shown if it has one for it,
//! else its usual one. Only where it has neither does it show every output's,
//! again the workspace's first.
//!
//! An output's own choices are in a table named after its connector or its
//! display ([`DisplayNames`]); where it has both, its connector's win.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ConfigPath, DisplayNames, Interface, OutputKey, Wallpapers, WorkspaceNumber};

/// Where a choice applies: every output or one, on every workspace or one.
/// The default is every output on every workspace.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    /// The one output: its connector, or what its display is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The one workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<WorkspaceNumber>,
}

impl Scope {
    /// Returns the output `connector`, or the display of that name, on every
    /// workspace.
    #[must_use]
    pub fn output(connector: &str) -> Self {
        Self {
            output: Some(connector.to_owned()),
            workspace: None,
        }
    }

    /// Returns the key of the setting `rest` within a style's choice
    /// (`["style"]`).
    ///
    /// With none, it is the key of the scope's own choice, the table it is
    /// in. Every output's choice has none: its settings stand at the top of
    /// the file, among the others, so it is none then; and none if a part
    /// is empty.
    #[must_use]
    pub fn look_key(&self, rest: &[&str]) -> Option<ConfigPath> {
        ConfigPath::from_parts(self.key(&[], "workspace_styles", rest))
    }

    /// Returns the key of the setting `rest` within a wallpaper's choice, as
    /// [`Self::look_key`] does a style's.
    #[must_use]
    pub fn wallpaper_key(&self, rest: &[&str]) -> Option<ConfigPath> {
        ConfigPath::from_parts(self.key(&[Wallpapers::KEY], "workspaces", rest))
    }

    /// Returns the key of the setting `rest` within what the scope shows of the
    /// interface, as [`Self::look_key`] does a style's.
    #[must_use]
    pub fn interface_key(&self, rest: &[&str]) -> Option<ConfigPath> {
        ConfigPath::from_parts(self.key(&[Interface::KEY], "workspaces", rest))
    }

    /// Returns it and each wider scope an output takes a setting from where it
    /// says none, narrowest first, the displays being `displays`.
    ///
    /// An output on a workspace, the output, its display on the workspace, its
    /// display, the workspace, then every output on every workspace.
    #[must_use]
    pub fn widening(&self, displays: &DisplayNames) -> Vec<Self> {
        let tables = self
            .output
            .iter()
            .flat_map(|output| displays.tables_of(output))
            .map(|table| Some(table.to_owned()));
        let mut scopes = Vec::new();
        for output in tables.chain([None]) {
            if self.workspace.is_some() {
                scopes.push(Self {
                    output: output.clone(),
                    workspace: self.workspace,
                });
            }
            scopes.push(Self {
                output,
                workspace: None,
            });
        }
        scopes
    }

    /// Returns whether it is every output on every workspace.
    #[must_use]
    pub const fn is_everywhere(&self) -> bool {
        self.output.is_none() && self.workspace.is_none()
    }

    /// Returns the key of `rest` in the table `within`, whose choices for
    /// every output on a workspace are in `workspaces_table`.
    fn key(&self, within: &[&str], workspaces_table: &str, rest: &[&str]) -> Vec<String> {
        let number = self.workspace.map(|number| number.to_string());
        let table = match (&self.output, &number) {
            (None, None) => Vec::new(),
            (None, Some(number)) => vec![workspaces_table, number],
            (Some(output), None) => vec!["outputs", output],
            (Some(output), Some(number)) => vec!["outputs", output, "workspaces", number],
        };
        within
            .iter()
            .copied()
            .chain(table)
            .chain(rest.iter().copied())
            .map(str::to_owned)
            .collect()
    }
}

/// A choice and the scope it is made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedChoice<C> {
    /// Where the choice applies.
    pub scope: Scope,
    /// What is chosen there.
    pub choice: C,
}

/// The choices every output shows where it has none of its own.
#[derive(Debug)]
pub struct CommonChoices<'table, C> {
    /// The choice on every workspace without one of its own.
    pub usual: C,
    /// The choices for particular workspaces.
    pub workspaces: &'table BTreeMap<WorkspaceNumber, C>,
}

/// The choices of one output's own table.
#[derive(Debug)]
pub struct OwnChoices<'table, C> {
    /// The output's usual choice; none for a table that names only
    /// workspaces, so that elsewhere the output shows every output's.
    pub usual: Option<C>,
    /// The output's choices for particular workspaces.
    pub workspaces: &'table BTreeMap<WorkspaceNumber, C>,
}

/// Choices made for scopes, as the looks and the wallpapers are.
///
/// Each output shows the choice of the narrowest scope that has one: its own
/// for the workspace shown, its own usual one, every output's for that
/// workspace, then every output's usual one. Implementations say only where
/// their choices are; the lookups are the trait's.
pub trait Scoped {
    /// What is chosen for a scope.
    type Choice: Clone;

    /// Returns every output's choices.
    fn common_choices(&self) -> CommonChoices<'_, Self::Choice>;

    /// Returns the choices of each output with a table of its own, by what the
    /// table is named after: a connector or a display.
    fn own_choices(&self) -> impl Iterator<Item = (&str, OwnChoices<'_, Self::Choice>)>;

    /// Returns whether `choice` says anything: one that does not is none.
    fn says_something(_choice: &Self::Choice) -> bool {
        true
    }

    /// Returns the choices in the table `table` of one output, if there is one.
    fn own_choices_in(&self, table: &str) -> Option<OwnChoices<'_, Self::Choice>> {
        self.own_choices()
            .find(|(own, _)| *own == table)
            .map(|(_, choices)| choices)
    }

    /// Returns where the own choice of `scope` is made, its output being given
    /// by connector and the displays being `displays`.
    ///
    /// By its display, that is in its connector's table if that says anything,
    /// else where a new one goes ([`DisplayNames::table_for_new`]). By its
    /// connector it is always in the connector's. A scope of a display by its
    /// name, or of every output, is itself.
    #[must_use]
    fn own_scope(&self, scope: &Scope, displays: &DisplayNames, key: OutputKey) -> Scope {
        let Some(connector) = &scope.output else {
            return scope.clone();
        };
        let has_choices = || self.scopes().iter().any(|made| made.output == scope.output);
        let table = if key == OutputKey::Connector || has_choices() {
            connector
        } else {
            displays.table_for_new(connector)
        };
        Scope {
            output: Some(table.to_owned()),
            workspace: scope.workspace,
        }
    }

    /// Returns the choice made for `scope`, if it has one of its own.
    fn choice_of(&self, scope: &Scope) -> Option<Self::Choice> {
        self.choices()
            .into_iter()
            .find(|made| made.scope == *scope)
            .map(|made| made.choice)
    }

    /// Returns the choice made for the output `connector` on `workspace` by the
    /// narrowest scope with one, and that scope, the displays being `displays`.
    ///
    /// With no workspace it is a workspace without choices of its own.
    fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
        displays: &DisplayNames,
    ) -> ScopedChoice<Self::Choice> {
        let said = |workspaces: &BTreeMap<WorkspaceNumber, Self::Choice>| {
            workspace
                .and_then(|number| workspaces.get(&number))
                .filter(|choice| Self::says_something(choice))
                .cloned()
        };
        for table in displays.tables_of(connector) {
            let Some(own) = self.own_choices_in(table) else {
                continue;
            };
            let scope = Scope::output(table);
            if let Some(choice) = said(own.workspaces) {
                return ScopedChoice {
                    scope: Scope { workspace, ..scope },
                    choice,
                };
            }
            if let Some(choice) = own.usual {
                return ScopedChoice { scope, choice };
            }
        }
        let common = self.common_choices();
        match said(common.workspaces) {
            Some(choice) => ScopedChoice {
                scope: Scope {
                    output: None,
                    workspace,
                },
                choice,
            },
            None => ScopedChoice {
                scope: Scope::default(),
                choice: common.usual,
            },
        }
    }

    /// Returns every choice made and its scope, every output's on every
    /// workspace first.
    fn choices(&self) -> Vec<ScopedChoice<Self::Choice>> {
        let common = self.common_choices();
        let mut choices = Vec::new();
        let mut add = |output: Option<&str>,
                       usual: Option<Self::Choice>,
                       workspaces: &BTreeMap<WorkspaceNumber, Self::Choice>| {
            let at = |workspace| Scope {
                output: output.map(str::to_owned),
                workspace,
            };
            choices.extend(usual.map(|choice| ScopedChoice {
                scope: at(None),
                choice,
            }));
            choices.extend(
                workspaces
                    .iter()
                    .filter(|(_, choice)| Self::says_something(choice))
                    .map(|(number, choice)| ScopedChoice {
                        scope: at(Some(*number)),
                        choice: choice.clone(),
                    }),
            );
        };
        add(None, Some(common.usual), common.workspaces);
        for (output, own) in self.own_choices() {
            add(Some(output), own.usual, own.workspaces);
        }
        choices
    }

    /// Returns each scope with a choice of its own, every output's on every
    /// workspace first.
    fn scopes(&self) -> Vec<Scope> {
        self.choices().into_iter().map(|made| made.scope).collect()
    }

    /// Returns whether `scope` has a choice of its own.
    fn has_own(&self, scope: &Scope) -> bool {
        self.choice_of(scope).is_some()
    }

    /// Returns the scope whose choice `scope` shows without one of its own, the
    /// displays being `displays`; none for every output on every workspace.
    #[must_use]
    fn next_wider(&self, scope: &Scope, displays: &DisplayNames) -> Option<Scope> {
        scope
            .widening(displays)
            .into_iter()
            .skip(1)
            .find(|wider| self.has_own(wider))
    }

    /// Returns what to call showing what the next wider scope than `scope`
    /// does; none for every output on every workspace.
    ///
    /// `Same on every workspace` where that is the same output's, or every
    /// output's, without a workspace, `Same as every such display` where it is
    /// the one of the output's display, else `Same as Default`.
    #[must_use]
    fn wider_title(&self, scope: &Scope, displays: &DisplayNames) -> Option<&'static str> {
        let wider = self.next_wider(scope, displays)?;
        Some(if wider.output == scope.output {
            "Same on every workspace"
        } else if wider.output.is_some() {
            "Same as every such display"
        } else {
            "Same as Default"
        })
    }

    /// Returns whether the output `connector` shows a choice of its own on
    /// `workspace`.
    ///
    /// That is one it does not share with every output.
    fn is_own_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
        displays: &DisplayNames,
    ) -> bool {
        self.shown_on(connector, workspace, displays)
            .scope
            .output
            .is_some()
    }

    /// Returns each workspace some choice is for.
    fn workspaces_with_own(&self) -> BTreeSet<WorkspaceNumber> {
        self.scopes()
            .into_iter()
            .filter_map(|scope| scope.workspace)
            .collect()
    }

    /// Returns whether the choice of `scope` shares its output's table with
    /// workspaces' choices.
    ///
    /// Such a choice is written a key at a time rather than as the whole table.
    fn shares_table_with_workspaces(&self, scope: &Scope) -> bool {
        scope.workspace.is_none()
            && scope
                .output
                .as_deref()
                .and_then(|table| self.own_choices_in(table))
                .is_some_and(|own| !own.workspaces.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::everywhere(None, None, "wallpaper.image", "image")]
    #[case::a_workspace(
        None,
        Some(2),
        "wallpaper.workspaces.2.image",
        "workspace_styles.2.image"
    )]
    #[case::an_output(
        Some("DP-2"),
        None,
        "wallpaper.outputs.DP-2.image",
        "outputs.DP-2.image"
    )]
    #[case::both(
        Some("DP-2"),
        Some(2),
        "wallpaper.outputs.DP-2.workspaces.2.image",
        "outputs.DP-2.workspaces.2.image"
    )]
    fn a_choices_settings_have_their_keys(
        #[case] output: Option<&str>,
        #[case] workspace: Option<usize>,
        #[case] wallpaper: &str,
        #[case] look: &str,
    ) {
        let scope = Scope {
            output: output.map(str::to_owned),
            workspace: workspace.map(|number| {
                WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
            }),
        };
        let written = |key: Option<ConfigPath>| key.map(|key| key.to_string());
        assert_eq!(
            written(scope.wallpaper_key(&["image"])).as_deref(),
            Some(wallpaper)
        );
        assert_eq!(written(scope.look_key(&["image"])).as_deref(), Some(look));
    }

    #[test]
    fn every_outputs_choice_has_no_table_of_its_own() {
        assert_eq!(Scope::default().look_key(&[]), None);
        assert_eq!(
            Scope::output("DP-2")
                .look_key(&[])
                .map(|key| key.to_string()),
            Some("outputs.DP-2".to_owned())
        );
    }

    /// Wallpapers of the connector DP-2 on workspace 3, and of its display and
    /// another.
    fn by_connector_and_display() -> (Wallpapers, DisplayNames) {
        let wallpapers = toml::from_str(
            "image = \"common.png\"\n\
             [workspaces.2]\nimage = \"second.png\"\n\
             [outputs.DP-2.workspaces.3]\nimage = \"connector.png\"\n\
             [outputs.\"Dell Inc. E2416H\"]\nimage = \"display.png\"\n\
             [outputs.\"Acme TV\".workspaces.2]\nimage = \"tv.png\"\n",
        )
        .expect("the test's TOML is well-formed");
        let mut displays = DisplayNames::default();
        for (connector, display) in [
            ("DP-2", "Dell Inc. E2416H"),
            ("DP-3", "Dell Inc. E2416H"),
            ("HDMI-A-1", "Acme TV"),
            ("eDP-1", "Panel"),
        ] {
            displays.insert(connector, display.to_owned());
        }
        (wallpapers, displays)
    }

    /// Workspace `number`.
    fn workspace(number: usize) -> WorkspaceNumber {
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
    }

    #[rstest]
    #[case::its_connectors_first("DP-2", 3, "connector.png")]
    #[case::then_its_displays("DP-2", 2, "display.png")]
    #[case::on_whatever_connector("DP-3", 3, "display.png")]
    #[case::its_displays_on_a_workspace("HDMI-A-1", 2, "tv.png")]
    #[case::then_every_outputs("HDMI-A-1", 1, "common.png")]
    #[case::one_with_none("eDP-1", 2, "second.png")]
    fn an_output_shows_what_its_connector_or_its_display_is_given(
        #[case] connector: &str,
        #[case] number: usize,
        #[case] image: &str,
    ) {
        let (wallpapers, displays) = by_connector_and_display();
        let number = Some(workspace(number));
        let shown = wallpapers.shown_on(connector, number, &displays);
        assert_eq!(shown.choice.image.as_deref(), Some(image));
        let widest_to = Scope {
            output: Some(connector.to_owned()),
            workspace: number,
        }
        .widening(&displays)
        .into_iter()
        .find(|scope| wallpapers.has_own(scope));
        assert_eq!(widest_to, Some(shown.scope), "the same, a scope at a time");
    }

    #[rstest]
    #[case::where_its_connector_has_some("DP-2", "DP-2", "Same as every such display")]
    #[case::one_of_two_the_same("DP-3", "DP-3", "Same as every such display")]
    #[case::its_displays_table("HDMI-A-1", "Acme TV", "Same as Default")]
    #[case::a_new_one_for_its_display("eDP-1", "Panel", "Same as Default")]
    fn an_outputs_own_choice_is_made_for_its_display_where_it_can_be(
        #[case] connector: &str,
        #[case] table: &str,
        #[case] without: &str,
    ) {
        let (wallpapers, displays) = by_connector_and_display();
        let own = wallpapers.own_scope(&Scope::output(connector), &displays, OutputKey::Display);
        assert_eq!(own, Scope::output(table));
        assert_eq!(
            wallpapers.own_scope(&own, &displays, OutputKey::Display),
            own
        );
        assert_eq!(wallpapers.wider_title(&own, &displays), Some(without));
        let by_connector = Scope::output(connector);
        assert_eq!(
            wallpapers.own_scope(&by_connector, &displays, OutputKey::Connector),
            by_connector,
            "the connector's where that is asked for"
        );
    }
}
