//! The scopes a menu offers choices for: every output, and within that the
//! output and the workspace the menu is on.

use vaht_ipc::{DisplayNames, OutputKey, Scope, Scoped, WorkspaceNumber};

/// Where a menu is, and whether there are others to tell it from.
#[derive(Debug, Clone)]
pub(crate) struct MenuPlace {
    /// The output.
    pub(crate) connector: String,
    /// The workspace shown there.
    pub(crate) workspace: WorkspaceNumber,
    /// Whether another output is on.
    pub(crate) has_other_outputs: bool,
    /// Whether there is another workspace.
    pub(crate) has_other_workspaces: bool,
}

/// A scope a menu offers choices for, and those narrower it does.
#[derive(Debug, Clone, Default)]
pub(crate) struct OfferedScope {
    /// The scope.
    pub(crate) scope: Scope,
    /// The narrower ones, each with what its submenu is called.
    pub(crate) narrower: Vec<(String, Self)>,
}

impl MenuPlace {
    /// Returns the scopes offered for the choices `made`, the displays being
    /// `displays`.
    ///
    /// The output and the workspace are offered where there are others, or
    /// they have a choice of their own.
    pub(crate) fn offered(&self, made: &impl Scoped, displays: &DisplayNames) -> OfferedScope {
        let is_output_offered = self.has_other_outputs
            || displays
                .tables_of(&self.connector)
                .any(|table| made.own_choices_in(table).is_some());
        let own_scope = made.own_scope(
            &Scope::output(&self.connector),
            displays,
            OutputKey::Display,
        );
        let is_workspace_offered =
            self.has_other_workspaces || made.workspaces_with_own().contains(&self.workspace);
        let on_workspace = |output: Option<String>| {
            is_workspace_offered.then(|| {
                let scope = Scope {
                    output,
                    workspace: Some(self.workspace),
                };
                let narrower = Vec::new();
                let label = format!("Only this workspace ({})", self.workspace);
                (label, OfferedScope { scope, narrower })
            })
        };
        let on_output = is_output_offered.then(|| {
            let offered = OfferedScope {
                narrower: on_workspace(own_scope.output.clone()).into_iter().collect(),
                scope: own_scope,
            };
            (format!("Only this output ({})", self.connector), offered)
        });
        OfferedScope {
            scope: Scope::default(),
            narrower: on_output.into_iter().chain(on_workspace(None)).collect(),
        }
    }
}
