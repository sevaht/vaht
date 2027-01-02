//! The scopes the Style, Wallpaper and Interface tabs show choices of.
//!
//! The Default, which every output without its own shows, and each output's;
//! all on every workspace, or on the one chosen.

use vaht_ipc::{DisplayNames, OutputKey, Scope, Scoped, WorkspaceNumber};

/// The scopes a tab lists, each in a line: every output's, then each output's,
/// all on one workspace or every one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedScopes(Vec<Scope>);

impl ListedScopes {
    /// Returns those for the outputs `connectors` on `workspace` (none: every
    /// workspace), the displays being `displays`.
    ///
    /// An output's is the one its own choice is made for, by its display or its
    /// connector as `key` says ([`Scoped::own_scope`]).
    ///
    /// An output with a choice of its own there in `choices` is listed too, after
    /// them, though it is not among them.
    #[must_use]
    pub fn of<'name, S: Scoped>(
        connectors: impl IntoIterator<Item = &'name str>,
        workspace: Option<WorkspaceNumber>,
        choices: &S,
        displays: &DisplayNames,
        key: OutputKey,
    ) -> Self {
        let on_workspace = |output: Option<&str>| Scope {
            output: output.map(str::to_owned),
            workspace,
        };
        let mut scopes: Vec<Scope> =
            std::iter::once(on_workspace(None))
                .chain(connectors.into_iter().map(|connector| {
                    choices.own_scope(&on_workspace(Some(connector)), displays, key)
                }))
                .collect();
        for scope in choices.scopes() {
            if scope.workspace == workspace && !scopes.contains(&scope) {
                scopes.push(scope);
            }
        }
        Self(scopes)
    }

    /// Returns them, every output's first.
    #[must_use]
    pub fn scopes(&self) -> &[Scope] {
        &self.0
    }

    /// Returns every scope with a choice of its own in `choices` that is not
    /// listed.
    ///
    /// Every output's on every workspace is left out, which always has one.
    #[must_use]
    pub fn also_set<S: Scoped>(&self, choices: &S) -> Vec<Scope> {
        choices
            .scopes()
            .into_iter()
            .filter(|scope| !scope.is_everywhere() && !self.0.contains(scope))
            .collect()
    }
}

/// Returns what `scope` is called: `Default`, `Default on workspace 2`,
/// `DP-2`, `DP-2 on workspace 2`, a display by its make and model.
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
    fn each_output_has_a_line_and_choices_elsewhere_are_told() {
        let wallpapers = wallpapers();
        let on = |output: Option<&str>, number: Option<usize>| Scope {
            output: output.map(str::to_owned),
            workspace: number.map(workspace),
        };
        let unknown = DisplayNames::default();
        let listed = ListedScopes::of(
            ["DP-2", "HDMI-A-1"],
            None,
            &wallpapers,
            &unknown,
            OutputKey::Display,
        );
        assert_eq!(
            listed.scopes(),
            [
                on(None, None),
                on(Some("DP-2"), None),
                on(Some("HDMI-A-1"), None),
                on(Some("DP-1"), None),
            ],
            "DP-1, with its own, though it is not there"
        );
        assert_eq!(
            listed.also_set(&wallpapers),
            [on(None, Some(2)), on(Some("DP-2"), Some(3))]
        );
        let on_third = ListedScopes::of(
            ["HDMI-A-1"],
            Some(workspace(3)),
            &wallpapers,
            &unknown,
            OutputKey::Display,
        );
        assert_eq!(
            on_third.scopes(),
            [
                on(None, Some(3)),
                on(Some("HDMI-A-1"), Some(3)),
                on(Some("DP-2"), Some(3)),
            ]
        );
    }

    #[test]
    fn an_output_is_marked_where_it_shows_its_own_and_workspaces_with_choices_are_listed() {
        let wallpapers = wallpapers();
        let unknown = DisplayNames::default();
        assert!(wallpapers.is_own_on("DP-1", Some(workspace(2)), &unknown));
        assert!(!wallpapers.is_own_on("DP-2", Some(workspace(2)), &unknown));
        assert!(wallpapers.is_own_on("DP-2", Some(workspace(3)), &unknown));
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
