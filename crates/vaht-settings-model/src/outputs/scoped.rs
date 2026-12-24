//! The two sets of choices the Wallpaper tab shows side by side.
//!
//! The Default, which every output without its own shows, and the selected
//! output's; each on every workspace, or on the one chosen.

use vaht_ipc::{Scope, Scoped, WorkspaceNumber};

/// The scopes of the two columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeColumns {
    /// Every output's, on the workspace chosen or every one.
    pub default: Scope,
    /// The selected output's, on the same workspaces; none with no output
    /// selected.
    pub output: Option<Scope>,
}

/// Whether a scope has a choice of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnState {
    /// It has: what is shown there can be changed.
    Own,
    /// It has not, and shows the choice of this scope.
    FallsBack(Scope),
}

impl ColumnState {
    /// Returns whether `scope` has a choice of its own in `choices`, or which
    /// it shows.
    ///
    /// Every output's on every workspace always has its own.
    #[must_use]
    pub fn of<S: Scoped>(choices: &S, scope: &Scope) -> Self {
        if *scope == Scope::default() || choices.has_own(scope) {
            return Self::Own;
        }
        // An empty connector is no output's: what every output shows there.
        let connector = scope.output.as_deref().unwrap_or_default();
        Self::FallsBack(choices.shown_on(connector, scope.workspace).scope)
    }
}

impl ScopeColumns {
    /// Returns the columns for the output `output` (none selected) on
    /// `workspace` (none: every workspace).
    #[must_use]
    pub fn of(output: Option<&str>, workspace: Option<WorkspaceNumber>) -> Self {
        Self {
            default: Scope {
                output: None,
                workspace,
            },
            output: output.map(|connector| Scope {
                output: Some(connector.to_owned()),
                workspace,
            }),
        }
    }

    /// Returns each column's scope, the Default first.
    pub fn scopes(&self) -> impl Iterator<Item = &Scope> {
        std::iter::once(&self.default).chain(&self.output)
    }

    /// Returns every other scope with a choice of its own in `choices`.
    ///
    /// Every output's on every workspace is left out, which always has one.
    #[must_use]
    pub fn also_set<S: Scoped>(&self, choices: &S) -> Vec<Scope> {
        self.others(choices.scopes())
    }

    /// Returns those of `scopes` the columns do not show, besides every
    /// output's on every workspace.
    #[must_use]
    pub fn others(&self, scopes: impl IntoIterator<Item = Scope>) -> Vec<Scope> {
        scopes
            .into_iter()
            .filter(|scope| !scope.is_everywhere() && self.scopes().all(|shown| shown != scope))
            .collect()
    }
}

/// Returns what `scope` is called: `Default`, `Default on workspace 2`,
/// `DP-2`, `DP-2 on workspace 2`.
#[must_use]
pub fn scope_name(scope: &Scope) -> String {
    let output = scope.output.as_deref().unwrap_or("Default");
    match scope.workspace {
        Some(number) => format!("{output} on workspace {number}"),
        None => output.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use vaht_ipc::Wallpapers;

    use super::*;

    /// Returns workspace `number`.
    fn workspace(number: usize) -> WorkspaceNumber {
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
    }

    /// Wallpapers with one of their own for every kind of scope.
    fn wallpapers() -> Wallpapers {
        serde_json::from_value(serde_json::json!({
            "image": "all.png",
            "workspaces": { "2": { "image": "second.png" } },
            "outputs": {
                "DP-1": { "image": "own.png" },
                "DP-2": { "workspaces": { "3": { "image": "third.png" } } },
            },
        }))
        .expect("the test's JSON has the type's shape")
    }

    #[test]
    fn a_column_without_its_own_says_what_it_shows_and_the_default_always_has_its_own() {
        let wallpapers = wallpapers();
        let on_first = ScopeColumns::of(Some("DP-2"), None);
        assert_eq!(
            ColumnState::of(&wallpapers, &on_first.default),
            ColumnState::Own
        );
        let dp2 = on_first.output.expect("DP-2 selected");
        assert_eq!(
            ColumnState::of(&wallpapers, &dp2),
            ColumnState::FallsBack(Scope::default())
        );
        let on_second = ScopeColumns::of(Some("DP-1"), Some(workspace(2)));
        assert_eq!(
            ColumnState::of(&wallpapers, &on_second.default),
            ColumnState::Own
        );
        assert_eq!(
            ColumnState::of(&wallpapers, on_second.output.as_ref().expect("DP-1")),
            ColumnState::FallsBack(Scope::output("DP-1")),
            "an output's own before a workspace's"
        );
        let on_third = ScopeColumns::of(None, Some(workspace(3)));
        assert_eq!(
            ColumnState::of(&wallpapers, &on_third.default),
            ColumnState::FallsBack(Scope::default())
        );
        assert_eq!(
            on_second.also_set(&wallpapers),
            [
                Scope::output("DP-1"),
                Scope {
                    output: Some("DP-2".to_owned()),
                    workspace: Some(workspace(3)),
                },
            ],
            "besides the columns' own: workspace 2's, and DP-1's there"
        );
    }

    #[test]
    fn an_output_is_marked_where_it_shows_its_own_and_workspaces_with_choices_are_listed() {
        let wallpapers = wallpapers();
        assert!(wallpapers.is_own_on("DP-1", Some(workspace(2))));
        assert!(!wallpapers.is_own_on("DP-2", Some(workspace(2))));
        assert!(wallpapers.is_own_on("DP-2", Some(workspace(3))));
        assert_eq!(
            wallpapers
                .workspaces_with_own()
                .into_iter()
                .collect::<Vec<_>>(),
            [workspace(2), workspace(3)]
        );
        assert_eq!(scope_name(&Scope::default()), "Default");
        assert_eq!(
            scope_name(&Scope {
                output: Some("DP-2".to_owned()),
                workspace: Some(workspace(3)),
            }),
            "DP-2 on workspace 3"
        );
    }
}
