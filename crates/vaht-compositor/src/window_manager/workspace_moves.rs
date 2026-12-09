//! Moving windows between workspaces and outputs, and showing the desktop.

use smithay::utils::{Logical, Point};

use super::{
    OutputArea, OutputAreas, OutputTarget, Placement, WindowId, WindowManager, Workspace,
    WorkspaceTarget,
};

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

    /// Puts `window` on the workspace `target` means; returns that
    /// workspace, if it exists.
    pub(crate) fn send_to_workspace(
        &mut self,
        window: Option<WindowId>,
        target: WorkspaceTarget,
    ) -> Option<Workspace> {
        let workspace = self.workspaces.resolve(target)?;
        self.change_window(window, |target| target.move_to_workspace(workspace));
        self.follow_workspace_areas();
        self.focus_most_recent();
        Some(workspace)
    }

    /// Removes the last workspace; its windows move to the one before.
    pub(crate) fn remove_last_workspace(&mut self) {
        let Some(removed) = self.workspaces.remove_last() else {
            return;
        };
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
    }

    /// Moves `window` to the output `target` names: a floating window to
    /// the same place in proportion, a maximized or tiled one filling its
    /// part of the new output.
    pub(crate) fn send_to_output(&mut self, window: Option<WindowId>, target: OutputTarget) {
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
    }

    /// Puts `window` back on the output covering `to`, its corner at
    /// `corner` if it floats; maximized or tiled, it fills its part there.
    pub(crate) fn return_to(
        &mut self,
        window: WindowId,
        to: OutputArea,
        corner: Point<i32, Logical>,
    ) {
        self.change_window(Some(window), |window| {
            let placement = window.placement().clone();
            if placement == Placement::Floating {
                let outer = window.outer_area();
                window.move_by(corner - outer.loc);
            } else {
                window.place(placement, to);
            }
        });
        self.is_redraw_needed = true;
    }

    /// Minimizes every window shown, or, when none is, restores the
    /// minimized windows of the current workspace.
    pub(crate) fn show_desktop(&mut self) {
        let current = self.workspaces.current();
        let is_desktop_shown = self.windows.shown_top_down(current).next().is_none();
        for window in self.windows.iter_mut() {
            if window.state().is_sticky || window.workspace() == current {
                window.set_minimized(!is_desktop_shown);
            }
        }
        self.focus_most_recent();
        self.is_redraw_needed = true;
    }
}
