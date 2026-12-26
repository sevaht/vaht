//! Dragging a window by its frame: following the pointer, snapping to edges and
//! the layout picker.

use smithay::utils::{Logical, Point};

use super::snap_zones::{LayoutPicker, SnapTarget};
use super::{
    Area, Axes, DragSnap, Placement, ShownPicker, Window, WindowDrag, WindowId, WindowManager,
};

impl WindowManager {
    /// Starts `drag` on `window` with the pointer at `pointer`; returns
    /// whether the window exists.
    pub(crate) fn begin_drag(
        &mut self,
        window: WindowId,
        drag: WindowDrag,
        pointer: Point<f64, Logical>,
    ) -> bool {
        let style = self.resize_style;
        let Some(target) = self.window_mut(window) else {
            return false;
        };
        target.begin_drag(drag, pointer, style);
        tracing::debug!(%window, ?drag, "drag started");
        true
    }

    /// Follows the drag of `window` after the pointer moved `delta` since it
    /// began.
    ///
    /// A move snaps to edges within `snap_distance` pixels.
    pub(crate) fn follow_drag(
        &mut self,
        window: WindowId,
        delta: Point<i32, Logical>,
        snap_distance: u16,
    ) {
        let snap = self.edge_snap_for(window, snap_distance);
        if delta != Point::default() {
            self.placed_by_person(Some(window));
        }
        if let Some(target) = self.window_mut(window) {
            target.follow_drag(delta, &snap);
        }
        // An outline moves without the window changing.
        self.is_redraw_needed = true;
    }

    /// Ends the drag of `window`.
    ///
    /// A move let go over a snap zone, or a cell of the layout picker, puts
    /// the window there, to be restored to where the move began.
    pub(crate) fn end_drag(&mut self, window: WindowId) {
        let snap = self
            .drag_snap
            .take()
            .filter(|snap| snap.window == window)
            .and_then(|snap| snap.target);
        if let Some(target) = self.window_mut(window) {
            match snap {
                Some(_) => target.cancel_move(),
                None => target.end_drag(),
            }
            tracing::debug!(%window, ?snap, "drag ended");
        }
        match snap {
            Some(SnapTarget::Maximize) => {
                self.change_placement(Some(window), |placement, current| match placement {
                    Placement::Floating => placement.with_maximized_toggled(Axes::Both, current),
                    other @ (Placement::Maximized { .. }
                    | Placement::Tiled { .. }
                    | Placement::Fullscreen { .. }) => other,
                });
            }
            Some(SnapTarget::Cell(cell)) => {
                self.change_placement(Some(window), |_, current| Placement::Tiled {
                    cell,
                    restore: current,
                });
            }
            None => {}
        }
        self.is_redraw_needed = true;
    }

    /// Follows the pointer, at `pointer`, of a move of `window`.
    ///
    /// Over a snap zone or the layout picker's cells, the window would go
    /// there. The picker opens at the top edge above where it is drawn.
    pub(crate) fn follow_drag_pointer(&mut self, window: WindowId, pointer: Point<i32, Logical>) {
        let is_moving = self.windows.get(window).is_some_and(Window::is_moving);
        if !self.snapping.enabled || !is_moving {
            self.drag_snap = None;
            return;
        }
        let area = self.areas().at(pointer);
        let usable = area.usable;
        let has_picker = self.frames.get(area.look.interface).layout_picker;
        let distance = i32::from(self.snapping.zone_distance);
        let zone = SnapTarget::at(pointer, usable, distance);
        let was_picking = self
            .drag_snap
            .as_ref()
            .is_some_and(|snap| snap.picker.is_some());
        let mut target = zone;
        let mut picker = None;
        if has_picker
            && let Some(layout) = LayoutPicker::new(
                self.snapping.layouts.len(),
                usable,
                self.snapping.thumbnail_size(),
                self.snapping.picker_columns,
                distance,
            )
            && ((zone == Some(SnapTarget::Maximize) && layout.spans(pointer))
                || (was_picking && layout.holds(pointer, usable)))
        {
            let hit = layout.hit(&self.snapping.layouts, pointer);
            if let Some((index, cell)) = hit {
                target = Some(SnapTarget::Cell(self.snapping.layouts[index][cell]));
            } else if zone != Some(SnapTarget::Maximize) {
                // Between the picker's cells: nowhere.
                target = None;
            }
            picker = Some((layout, hit));
        }
        let snap = DragSnap {
            window,
            target,
            usable,
            picker,
        };
        if self.drag_snap.as_ref() != Some(&snap) {
            self.drag_snap = Some(snap);
            self.is_redraw_needed = true;
        }
    }

    /// Returns where the window being moved would snap, with its id.
    pub(crate) fn snap_preview(&self) -> Option<(WindowId, Area)> {
        let snap = self.drag_snap.as_ref()?;
        Some((snap.window, snap.target?.area_in(snap.usable)))
    }

    /// Returns the layout picker shown, the layouts and the cell under the
    /// pointer, while a move shows it.
    pub(crate) fn layout_picker(&self) -> Option<ShownPicker<'_>> {
        let (picker, hovered) = self.drag_snap.as_ref()?.picker.as_ref()?;
        Some(ShownPicker {
            picker,
            layouts: &self.snapping.layouts,
            hovered: *hovered,
        })
    }
}
