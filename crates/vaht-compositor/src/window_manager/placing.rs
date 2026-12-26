//! Placing windows: where a new window goes, what rules do to it, and moving
//! and changing its placement.

use smithay::utils::{Logical, Point, Rectangle};

use super::WindowRole;
use super::{
    Area, Direction, OutputArea, OutputAreas, Placement, Room, SnapStep, Window, WindowId,
    WindowManager, Workspace,
};
use crate::config::{Config, FocusStealing, RuleFrame, RuleOutput, RuleSettings};
use crate::not_done::NotDone;

impl WindowManager {
    /// Gives the window `id` its first place, by `config`'s placement settings
    /// and rules.
    ///
    /// It goes among the windows already shown, on the output the `pointer` is
    /// on.
    pub(crate) fn place_new_window(
        &mut self,
        id: WindowId,
        config: &Config,
        pointer: Point<i32, Logical>,
    ) {
        let current = self.workspaces.current();
        let Some(window) = self.windows.get(id) else {
            return;
        };
        let rule = config.rules.for_window(window, current);
        // Where it opens: the areas of the workspace it opens on.
        let areas = self.outputs.on(rule
            .workspace
            .map(Workspace::numbered)
            .filter(|workspace| self.workspaces.contains(*workspace))
            .unwrap_or(current));
        let ruled_output = rule.output.as_ref().and_then(|output| match output {
            RuleOutput::Number(number) => areas.numbered(*number),
            RuleOutput::Named(name) => areas.by_name(name),
        });
        // A rule outranks what the client asks, and that the pointer.
        let output = ruled_output
            .or_else(|| window.asked_output().and_then(|name| areas.by_name(name)))
            .unwrap_or_else(|| areas.at(pointer));
        // Before its size is read: the frame is part of it.
        if let Some(frame) = rule.frame
            && let Some(window) = self.window_mut(id)
        {
            window.set_framed(frame == RuleFrame::Full);
        }
        let room = Room {
            usable: output.usable,
            occupied: self
                .windows
                .shown_top_down(current)
                .filter(|window| window.id() != id && window.is_placed())
                .map(Window::outer_area)
                .collect(),
            pointer,
        };
        let Some(window) = self.windows.get(id) else {
            return;
        };
        let size = rule.size().unwrap_or(window.outer_area().size);
        // A dialog opens over its parent, unless a rule places it.
        let over_parent = ruled_output
            .is_none()
            .then(|| self.dialog_area(id, size))
            .flatten();
        let corner = match (rule.position, over_parent) {
            (Some(position), _) => position.corner(room.usable, size),
            // vaht's own dialogs open in the middle of the output the pointer
            // is on, unless a rule says otherwise.
            // A splash screen opens there too.
            (None, _)
                if Self::OWN_DIALOGS.contains(&window.app_id())
                    || window.program_traits().role == WindowRole::Splash =>
            {
                Point::from((
                    room.usable.loc.x + (room.usable.size.w - size.w) / 2,
                    room.usable.loc.y + (room.usable.size.h - size.h) / 2,
                ))
            }
            (None, Some(over_parent)) => over_parent.loc,
            (None, None) => config.settings.placement.place(size, &room),
        };
        let outer = Rectangle::new(corner, size);
        if let Some(window) = self.window_mut(id) {
            window.place_initially(outer, output.look);
            // A program that asks to open maximized (or fullscreen) is
            // placed so before it has a size or has said who draws its
            // frame; now that it has, it fills the area again, not the size
            // it has.
            let placement = window.placement().clone();
            if placement != Placement::Floating {
                window.place(placement, output);
            }
        }
        self.apply_rule(id, &rule, outer, output);
        // Its first focus too: Fluxbox's [FocusProtection] {Gain} and
        // {Refuse} decide it over focusNewWindows.
        match rule.focus_stealing {
            Some(FocusStealing::Allow) => self.focus(Some(id)),
            Some(FocusStealing::Deny) => self.give_focus_back(id),
            Some(FocusStealing::Default) | None => {}
        }
        // A rule may have sent the new window out of sight.
        self.focus_most_recent();
    }

    /// Gives the window `id`, just placed at `outer` on `output`, the
    /// states and traits `rule` says.
    pub(crate) fn apply_rule(
        &mut self,
        id: WindowId,
        rule: &RuleSettings,
        outer: Area,
        output: OutputArea,
    ) {
        let workspace = rule
            .workspace
            .map(Workspace::numbered)
            .filter(|workspace| self.workspaces.contains(*workspace));
        if let Some(layer) = rule.layer {
            self.windows.set_layer(id, layer);
        }
        let Some(window) = self.window_mut(id) else {
            return;
        };
        if let Some(workspace) = workspace {
            window.move_to_workspace(workspace);
        }
        if let Some(is_sticky) = rule.sticky {
            window.set_sticky(is_sticky);
        }
        if let Some(is_minimized) = rule.minimized {
            window.set_minimized(is_minimized);
        }
        if let Some(placement) = rule.placement {
            window.place(placement.placement(outer), output);
        }
        if let Some(is_pseudo_transparent) = rule.pseudo_transparent {
            window.set_pseudo_transparent(is_pseudo_transparent);
        }
        if let Some(is_blur_allowed) = rule.blur {
            window.set_blur_allowed(is_blur_allowed);
        }
        if let Some(is_shaded) = rule.shaded {
            window.set_shaded(is_shaded);
        }
        if let Some(alpha) = rule.alpha {
            window.set_alpha(alpha.alpha());
        }
        for (exemption, is_exempt) in &rule.exemptions {
            window.set_exempt(*exemption, *is_exempt);
        }
        if let Some(focus_stealing) = rule.focus_stealing {
            window.set_focus_stealing(focus_stealing);
        }
    }

    /// Gives every open window the traits `config`'s rules say now: frame,
    /// layer, stickiness, opacity, pseudo-transparency, exemptions and
    /// focus stealing. Where a window goes and how large it is, its
    /// workspace and its state are for a window opening, and are left.
    pub(crate) fn reapply_rule_traits(&mut self, config: &Config) {
        let current = self.workspaces.current();
        let ids: Vec<WindowId> = self.windows.top_down().map(Window::id).collect();
        for id in ids {
            let Some(window) = self.windows.get(id) else {
                continue;
            };
            let rule = config.rules.for_window(window, current);
            if let Some(layer) = rule.layer {
                self.windows.set_layer(id, layer);
            }
            let Some(window) = self.window_mut(id) else {
                continue;
            };
            if let Some(frame) = rule.frame {
                window.set_framed(frame == RuleFrame::Full);
            }
            if let Some(is_sticky) = rule.sticky {
                window.set_sticky(is_sticky);
            }
            if let Some(is_pseudo_transparent) = rule.pseudo_transparent {
                window.set_pseudo_transparent(is_pseudo_transparent);
            }
            if let Some(is_blur_allowed) = rule.blur {
                window.set_blur_allowed(is_blur_allowed);
            }
            if let Some(alpha) = rule.alpha {
                window.set_alpha(alpha.alpha());
            }
            for (exemption, is_exempt) in &rule.exemptions {
                window.set_exempt(*exemption, *is_exempt);
            }
            if let Some(focus_stealing) = rule.focus_stealing {
                window.set_focus_stealing(focus_stealing);
            }
        }
        // A frame may have come or gone: content stays, or fills its place.
        self.refit_placed_windows();
    }

    /// Moves `window`, floating, so its content's corner is at `corner`;
    /// returns whether it moved.
    pub(crate) fn move_content_to(
        &mut self,
        window: WindowId,
        corner: Point<i32, Logical>,
    ) -> bool {
        let Some(target) = self.window_mut(window) else {
            return false;
        };
        let delta = corner - target.content_area().loc;
        if delta == Point::default() {
            return false;
        }
        target.set_home(None);
        target.move_by(delta);
        self.is_redraw_needed = true;
        true
    }

    /// Applies `change` to `window`.
    pub(crate) fn change_window(
        &mut self,
        window: Option<WindowId>,
        change: impl FnOnce(&mut Window),
    ) {
        if let Some(target) = window.and_then(|id| self.window_mut(id)) {
            change(target);
        }
    }

    /// Places `window` where `change` says, given its placement and the
    /// area it covers now.
    pub(crate) fn change_placement(
        &mut self,
        window: Option<WindowId>,
        change: impl FnOnce(Placement, Area) -> Placement,
    ) {
        let (every, shown) = (self.outputs.clone(), self.workspaces.current());
        self.change_window(window, |target| {
            let outputs = every.on(target.styled_workspace(shown));
            let current = target.outer_area();
            let placement = change(target.placement().clone(), current);
            target.place(placement, outputs.for_area(current));
        });
    }

    /// Takes a step of the snap ladder with `window`. A step up right after
    /// a step down minimized a window, its modifiers still held, restores
    /// it; anything else then does nothing, since the window it would act
    /// on is out of sight.
    ///
    /// # Errors
    ///
    /// Returns why not: there is no window.
    pub(crate) fn snap_step(
        &mut self,
        window: Option<WindowId>,
        direction: Direction,
    ) -> Result<(), NotDone> {
        if let Some(minimized) = self.snap_minimized {
            if direction == Direction::Up {
                self.snap_minimized = None;
                self.activate(minimized);
            }
            return Ok(());
        }
        let target = window
            .and_then(|id| self.windows.get(id))
            .ok_or(NotDone::NoWindow)?;
        let current = target.outer_area();
        let usable = self.areas().for_area(current).usable;
        match target
            .placement()
            .clone()
            .snap_step(direction, current, usable)
        {
            SnapStep::Place(placement) => self.change_placement(window, |_, _| placement),
            SnapStep::Onward(placement) => {
                self.snap_onward(window, direction, placement, current);
            }
            SnapStep::Minimize => {
                self.minimize(window);
                self.snap_minimized = window;
            }
            SnapStep::Unchanged => {}
        }
        Ok(())
    }

    /// Places `window` at the edge of its output towards `direction`.
    ///
    /// It is as `placement` says on the output that way, if there is one.
    ///
    /// The area it returns to when floating again goes along, as far into the
    /// new output as it was into the old.
    pub(crate) fn snap_onward(
        &mut self,
        window: Option<WindowId>,
        direction: Direction,
        placement: Placement,
        current: Area,
    ) {
        let from = self.areas().for_area(current);
        let Some(next) = self.areas().beside(from, direction) else {
            return;
        };
        let placement = match placement {
            Placement::Tiled { cell, restore } => Placement::Tiled {
                cell,
                restore: Area::new(OutputAreas::carried(restore, from, next), restore.size),
            },
            other @ (Placement::Floating
            | Placement::Maximized { .. }
            | Placement::Fullscreen { .. }) => other,
        };
        self.change_window(window, |target| {
            target.place(placement, next);
        });
        self.is_redraw_needed = true;
    }

    /// Places maximized, tiled and fullscreen windows again, each in its
    /// output's areas and with frames sized as they are now.
    ///
    /// A floating window no output shows any more, its output gone, moves onto
    /// the primary one.
    pub(crate) fn refit_placed_windows(&mut self) {
        let ids: Vec<WindowId> = self
            .windows
            .top_down()
            .filter(|window| window.is_placed())
            .map(Window::id)
            .collect();
        for id in ids {
            self.refit_window(id);
        }
        self.is_redraw_needed = true;
    }

    /// Places the window `id` again as it is placed.
    ///
    /// A maximized, tiled or fullscreen one fills its output's areas as they
    /// are now, with its frame (or none) as it is now; a floating one no
    /// output shows any more moves onto the output that shows it.
    pub(crate) fn refit_window(&mut self, id: WindowId) {
        let current = self.workspaces.current();
        let Some(window) = self.windows.get_mut(id) else {
            return;
        };
        let outputs = self.outputs.on(window.styled_workspace(current));
        let outer = window.outer_area();
        let placement = window.placement().clone();
        if placement == Placement::Floating {
            let corner = outputs.corner_shown(outer);
            if corner != outer.loc {
                window.move_by(corner - outer.loc);
            }
        } else {
            window.place(placement, outputs.for_area(outer));
        }
        self.is_redraw_needed = true;
    }
}
