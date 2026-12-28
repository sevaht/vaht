//! Moving windows between workspaces and outputs.

use super::{
    OutputAreas, OutputTarget, Placement, WindowId, WindowManager, Workspace, WorkspaceTarget,
};
use crate::not_done::NotDone;

impl WindowManager {
    /// Adds a workspace at the end, named `name`, or as workspaces are by
    /// default if `name` is empty.
    pub(crate) fn add_workspace_named(&mut self, name: &str) {
        let added = if name.is_empty() {
            self.workspaces.add()
        } else {
            self.workspaces.add_named(name)
        };
        tracing::debug!(workspace = %added, "workspace added");
        self.is_redraw_needed = true;
    }

    /// Returns the workspace `target` means.
    ///
    /// # Errors
    ///
    /// Returns an error if there is none of that number.
    pub(super) fn workspace_at(&self, target: &WorkspaceTarget) -> Result<Workspace, NotDone> {
        self.workspaces.resolve(target).ok_or_else(|| {
            NotDone::NoWorkspace(match target {
                WorkspaceTarget::Named(name) => return NotDone::NoWorkspaceNamed(name.clone()),
                WorkspaceTarget::Numbered(number) => *number,
                // Always one there is, but for the last after it was removed.
                WorkspaceTarget::Next | WorkspaceTarget::Previous | WorkspaceTarget::Last => {
                    self.workspaces.last().number().saturating_add(1)
                }
            })
        })
    }

    /// Puts `window` on the workspace `target` means, and returns that
    /// workspace.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such workspace.
    pub(crate) fn send_to_workspace(
        &mut self,
        window: Option<WindowId>,
        target: &WorkspaceTarget,
    ) -> Result<Workspace, NotDone> {
        let workspace = self.workspace_at(target)?;
        self.change_window(window, |target| target.move_to_workspace(workspace));
        self.follow_workspace_areas();
        self.focus_most_recent();
        Ok(workspace)
    }

    /// Removes the last workspace; its windows move to the one before.
    ///
    /// # Errors
    ///
    /// Returns an error if it is the only one.
    pub(crate) fn remove_last_workspace(&mut self) -> Result<(), NotDone> {
        let removed = self
            .workspaces
            .remove_last()
            .ok_or(NotDone::OnlyWorkspace)?;
        let last = self.workspaces.last();
        for window in self.windows.iter_mut() {
            if window.workspace() == removed {
                window.move_to_workspace(last);
            }
        }
        tracing::debug!(workspace = %removed, "workspace removed");
        self.follow_workspace_areas();
        self.focus_most_recent();
        self.is_redraw_needed = true;
        Ok(())
    }

    /// Moves `window` to the output `target` names.
    ///
    /// A floating window to the same place in proportion, a maximized or tiled
    /// one filling its part of the new output.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such output.
    pub(crate) fn send_to_output(
        &mut self,
        window: Option<WindowId>,
        target: &OutputTarget,
    ) -> Result<(), NotDone> {
        match target {
            OutputTarget::Number(number) if self.areas().numbered(*number).is_none() => {
                return Err(NotDone::NoOutputAt(*number));
            }
            OutputTarget::Connector(connector) if self.areas().by_name(connector).is_none() => {
                return Err(NotDone::NoOutput(connector.clone()));
            }
            OutputTarget::Next
            | OutputTarget::Previous
            | OutputTarget::Number(_)
            | OutputTarget::Connector(_) => {}
        }
        let (every, current) = (self.outputs.clone(), self.workspaces.current());
        self.change_window(window, |window| {
            let outputs = every.on(window.styled_workspace(current));
            let outer = window.outer_area();
            let from = outputs.for_area(outer);
            let Some(to) = outputs.target(from, target) else {
                return;
            };
            let placement = window.placement().clone();
            if placement == Placement::Floating {
                let corner = OutputAreas::carried(outer, from, to);
                window.move_by(corner - outer.loc);
            } else {
                window.place(placement, to);
            }
        });
        self.is_redraw_needed = true;
        Ok(())
    }
}
