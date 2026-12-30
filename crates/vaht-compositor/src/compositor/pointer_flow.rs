//! The pointer: motion, focus under it, buttons and scrolling.

use std::time::Instant;

use smithay::backend::input::{Axis, ButtonState, InputBackend, InputTime};
use smithay::backend::input::{Event as _, PointerAxisEvent as _, PointerButtonEvent as _};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::{AxisFrame, ButtonEvent, GrabStartData, MotionEvent};
use smithay::reexports::wayland_server::Resource as _;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};

use super::Compositor;
use crate::button_codes;
use crate::config::{Action, ButtonLookup, FocusModel, MenuRequest, MouseButton};
use crate::event_loop_handles::EventLoopHandles;
use crate::execution::{ExecutionContext, Press};
use crate::grab::WindowGrab;
use crate::input::{AfterClick, ButtonPress, Claim, PressOutcome};
use crate::menu::AfterChoice;
use crate::protocols::NOTIFICATION_NAMESPACE;
use crate::scene::{PointerTarget, WindowTarget};
use crate::taskbar::TaskbarHit;
use crate::typesetting::Typesetting;
use crate::window_manager::{FramePart, WindowId};
use crate::{input, pointer_lock};

impl Compositor {
    /// Moves the pointer to `location`, telling the surface under it.
    pub(crate) fn move_pointer_to(&mut self, location: Point<f64, Logical>, time: InputTime) {
        // With strict sloppy focus, what was under the pointer where it
        // was, as the windows are stacked now: moving within one window
        // never moves focus, however it came there.
        let was_over = (self.config.settings.focus.model == FocusModel::StrictSloppy)
            .then(|| {
                let from = self.pointer_location();
                self.scene()
                    .target_at(from)
                    .as_ref()
                    .and_then(PointerTarget::window)
            })
            .flatten();
        let outputs = &self.outputs;
        let mut has_shown = false;
        for taskbar in self.taskbars.iter_mut() {
            let whole = outputs.geometry_named(taskbar.output());
            has_shown |= taskbar.follow_pointer(
                location,
                whole,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
        if has_shown {
            // It showed: its clock ticks again, and the output shows it.
            self.schedule_clock();
            self.schedule_render();
        }
        self.follow_tooltip(location);
        if self.menus.is_dragging() {
            self.drag_menu_to(location);
        }
        if self.menus.is_open()
            && self.menus.follow_pointer(
                location,
                self.config.settings.menus.submenu_delay(),
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            )
        {
            self.schedule_render();
        }
        // Over a menu, no client has the pointer; a window dragged along
        // with a drag and drop is no drop target.
        let dragged = self.dragged_window().map(|(window, _)| window);
        let target = if self.menus.covers(location) {
            None
        } else {
            self.scene().passing_through(dragged).target_at(location)
        };
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        if let Some(window) = target.as_ref().and_then(PointerTarget::window)
            && !pointer.is_grabbed()
            && was_over != Some(window)
        {
            self.pointer_entered(window);
        }
        // A titlebar button under the pointer shows it.
        let on_titlebar = match &target {
            Some(PointerTarget::Window(WindowTarget::Frame {
                window,
                part: FramePart::Titlebar(_),
            })) => Some((*window, location)),
            _ => None,
        };
        if self.window_manager.hover_titlebar(on_titlebar) {
            self.schedule_render();
        }
        // Over a frame the pointer shows vaht's picture for the part: the
        // resize arrows over the handle. Mid-drag it keeps the one it had.
        if !pointer.is_grabbed() {
            let icon = match &target {
                Some(PointerTarget::Window(WindowTarget::Frame { part, .. })) => {
                    Some(part.pointer_icon())
                }
                _ => None,
            };
            if self.cursor.set_frame_icon(icon) {
                self.schedule_render();
            }
        }
        // Over a frame, no client has the pointer: the frame is vaht's.
        let under = target.as_ref().and_then(PointerTarget::client_surface);
        let moved_from = pointer.current_location();
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
        self.follow_toplevel_drag();
        // Where vaht draws the pointer itself (on the hardware), it shows
        // where it went only in a new frame; elsewhere the host draws it.
        if self.backend.draws_pointer() && moved_from != location {
            self.schedule_render();
        }
    }

    /// Tells the client surface that came under a still pointer that it is
    /// there now. Windows open, move, change stack order and go fullscreen
    /// without the mouse moving; without this the old surface keeps
    /// `wl_pointer` focus, so a game that hides its cursor or locks the
    /// pointer on enter does not get to do either until the mouse jiggles.
    pub(crate) fn refresh_pointer_focus(&mut self) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        if pointer.is_grabbed() {
            return;
        }
        let location = self.pointer_location();
        // What is under the pointer is the same while the pointer and what
        // shows are: settling runs after every batch of requests, most of
        // which change neither.
        let state = (location, self.scene_changes.count());
        if self.pointer_focus_checked == Some(state) {
            return;
        }
        tracing::trace!("looked for what is under the pointer");
        let dragged = self.dragged_window().map(|(window, _)| window);
        let target = if self.menus.covers(location) {
            None
        } else {
            self.scene().passing_through(dragged).target_at(location)
        };
        let under = target.as_ref().and_then(PointerTarget::client_surface);
        if under.as_ref().map(|(surface, _)| surface) == pointer.current_focus().as_ref() {
            self.pointer_focus_checked = Some(state);
            return;
        }
        pointer.motion(
            self,
            under.clone(),
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            },
        );
        pointer.frame(self);
        if let Some((surface, _)) = under {
            self.activate_pointer_constraint(&surface);
        }
    }

    /// Focuses `window`, which the pointer is over, with sloppy focus.
    ///
    /// With auto-raise it raises it once the pointer has rested there a while.
    pub(crate) fn pointer_entered(&mut self, window: WindowId) {
        let focus = self.config.settings.focus;
        if !focus.model.follows_pointer() || self.window_manager.focused() == Some(window) {
            return;
        }
        self.window_manager.focus(Some(window));
        self.input.cancel_raise();
        if focus.auto_raise {
            self.input.raise_later(
                window,
                focus.auto_raise_delay(),
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
    }

    /// Presses or releases a pointer button.
    pub(crate) fn handle_pointer_button<B: InputBackend>(&mut self, event: &B::PointerButtonEvent) {
        crate::input_latency::note(
            "button",
            event.button_code(),
            event.state() == ButtonState::Pressed,
            event.time(),
        );
        self.pointer_button(event.button_code(), event.state(), event.time());
    }

    /// Presses or releases the pointer's `button` (`state`) at `time`.
    ///
    /// It is a mouse's, or a touch on vaht's own parts standing in for one.
    pub(crate) fn pointer_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let serial = SERIAL_COUNTER.next_serial();
        let location = pointer.current_location();
        if state == ButtonState::Pressed {
            self.input.interrupt_modifier_tap();
        }
        // The notice is vaht's own: a click on it hides it, and goes no
        // further, nor does that click's release.
        if state == ButtonState::Pressed && self.config_state.banner.press(location) {
            self.schedule_render();
            return;
        }
        if state == ButtonState::Released && self.config_state.banner.release() {
            return;
        }
        // A window being picked takes the click, and its release.
        if state == ButtonState::Pressed && self.window_picking.is_some() {
            let window = (!self.menus.covers(location))
                .then(|| self.scene().target_at(location))
                .flatten()
                .as_ref()
                .and_then(PointerTarget::window);
            self.picking_button = Some(button);
            self.end_window_picking(window);
            return;
        }
        if state == ButtonState::Released && self.picking_button == Some(button) {
            self.picking_button = None;
            return;
        }
        if state == ButtonState::Pressed {
            self.dismiss_popup_grab_for_press();
        }
        match state {
            ButtonState::Pressed if !pointer.is_grabbed() => {
                if self.tooltip.hide() {
                    self.schedule_render();
                }
                self.press_button(button, location, serial);
            }
            ButtonState::Pressed => {}
            ButtonState::Released => {
                self.layer_clicks.release(serial);
                let menu_of = self.window_manager.release_titlebar_button(location);
                let own_button = self.release_taskbar_button(location);
                if self.menus.is_open() {
                    // The middle button, or Shift, chooses without closing the
                    // menus, so a style or theme can be tried and another
                    // after it.
                    let after =
                        if button == button_codes::MIDDLE || self.held_modifiers().has_shift() {
                            AfterChoice::StayOpen
                        } else {
                            AfterChoice::Close
                        };
                    let snapshot = self.menus.snapshot();
                    let style = Typesetting::new(&self.config.looks, &mut self.typesetter);
                    let chosen = self.menus.release(location, style, after);
                    self.finish_menu_choice(chosen, snapshot);
                }
                // Opened after the menus above took this release, or it would
                // choose the item the menu opens under.
                if let Some(own_button) = own_button
                    && let Some(mouse) = MouseButton::from_code(button)
                {
                    self.click_user_button(&own_button, mouse);
                }
                if let Some(window) = menu_of {
                    let request = MenuRequest::Window;
                    if let Err(reason) = self.open_menu(&request, Some(window)) {
                        reason.log(&Action::OpenMenu(request));
                    }
                }
            }
        }
        // A client clicked has keyboard focus by the time it hears of it.
        self.settle();
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    /// Records that the layer surface `surface` was pressed, with `serial`.
    fn note_layer_press(&mut self, surface: &WlSurface, serial: Serial) {
        let is_notification = self
            .layers
            .find(surface)
            .is_some_and(|layer| layer.namespace() == NOTIFICATION_NAMESPACE);
        if let Ok(client) = self.display_handle.get_client(surface.id()) {
            self.layer_clicks
                .press(client.id(), serial, is_notification);
        }
    }

    /// Handles a press of `button` at `location` while nothing holds the
    /// pointer, as `Input` decides.
    ///
    /// It focuses and raises the window there, then holds a titlebar button,
    /// runs a binding, or resizes from a border.
    pub(crate) fn press_button(
        &mut self,
        button: u32,
        location: Point<f64, Logical>,
        serial: Serial,
    ) {
        self.window_manager.finish_cycle();
        // A button of the user's own answers an open menu when it is let go
        // of, so that a second click closes the menu it opened.
        let is_on_own_button = !self.menus.covers(location)
            && matches!(
                self.scene().target_at(location),
                Some(PointerTarget::Taskbar(Some(TaskbarHit::Button(_))))
            );
        if self.menus.is_open() && !is_on_own_button {
            // A press on a menu is the menu's; elsewhere it closes the
            // menus and goes on to what is there.
            let is_on_menu = self.menus.press(location);
            self.schedule_render();
            if is_on_menu {
                return;
            }
        }
        let target = self.scene().target_at(location);
        let is_on_titlebar_button = match &target {
            Some(PointerTarget::Window(WindowTarget::Frame {
                window,
                part: FramePart::Titlebar(_),
            })) => self
                .window_manager
                .has_titlebar_button_at(*window, location),
            _ => false,
        };
        let press = ButtonPress {
            button,
            target: target.as_ref(),
            modifiers: self.held_modifiers(),
            is_on_titlebar_button,
            time: Instant::now(),
        };
        let (window, then) = match self.input.press(&press, &self.config) {
            PressOutcome::ClickLayer(surface) => {
                self.layers.click(&surface);
                self.note_layer_press(&surface, serial);
                return;
            }
            PressOutcome::ClickUnmanaged => return,
            PressOutcome::ClickTaskbar { window, then } => (window, then),
            PressOutcome::Click {
                window,
                claim,
                then,
            } => {
                if let Some(raised) = window.filter(|_| claim == Claim::FocusAndRaise) {
                    self.window_manager.raise(raised);
                }
                if claim != Claim::Nothing {
                    self.window_manager.focus(window);
                }
                (window, then)
            }
        };
        let start = Press {
            start: GrabStartData {
                focus: None,
                button,
                location,
            },
            serial,
        };
        match then {
            AfterClick::HoldTitlebarButton(pressed) => {
                self.window_manager.press_titlebar_button(pressed, location);
            }
            AfterClick::HoldTaskbarButton => {
                if let Some(taskbar) = self.taskbars.at_mut(location) {
                    taskbar.press(location);
                }
                self.schedule_render();
            }
            AfterClick::AskTrayItem(item, action) => {
                self.taskbars.act_on_tray(item, action, location);
                self.tray_grant = self
                    .taskbars
                    .tray_item_pid(item)
                    .map(|pid| (pid, Instant::now()));
            }
            AfterClick::RunBinding { press, drag } => {
                if let Some(command) = press {
                    let mut context = ExecutionContext::for_press(window, start.clone());
                    self.execute(&command, &mut context);
                }
                let pointer = self
                    .seat
                    .get_pointer()
                    .expect("the seat gets a pointer at startup");
                // Unless the binding started a drag, hold the press, so it
                // never reaches a client.
                if !pointer.is_grabbed() {
                    self.set_grab(WindowGrab::hold(window, drag.map(|drag| *drag), start));
                }
            }
            AfterClick::ReportAmbiguity(ambiguity) => {
                self.report_ambiguity(&ambiguity);
                self.set_grab(WindowGrab::hold(window, None, start));
            }
            AfterClick::DragFrame(dragged, drag) => {
                self.start_window_grab(dragged, drag, start.start, serial);
            }
            AfterClick::PassToClient => {}
        }
    }

    /// Scrolls the surface under the pointer, unless the wheel is bound
    /// there.
    pub(crate) fn handle_pointer_axis<B: InputBackend>(&mut self, event: &B::PointerAxisEvent) {
        let steps = event.amount_v120(Axis::Vertical);
        self.input.interrupt_modifier_tap();
        // A wheel that reports part of a notch at a time makes a notch of
        // them: a binding runs once for it.
        let notches = steps.map_or(0, |steps| {
            self.input.wheel.turn(steps, event.time().millis())
        });
        self.scroll_pointer(steps, notches, input::axis_frame::<B>(event));
    }

    /// Scrolls what is under the pointer by `frame`: a wheel's turn of `steps`,
    /// in 120ths of a notch, which completes `notches`.
    ///
    /// What the wheel is bound to there takes it instead.
    pub(crate) fn scroll_pointer(&mut self, steps: Option<f64>, notches: i32, frame: AxisFrame) {
        if self.scroll_taskbar_item(steps, notches) || self.run_scroll_binding(steps, notches) {
            return;
        }
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    /// Runs what a wheel turn of `steps` is bound to where the pointer is.
    ///
    /// `steps` are in 120ths of a notch, positive down.
    ///
    /// Returns whether it was bound.
    pub(crate) fn run_scroll_binding(&mut self, steps: Option<f64>, notches: i32) -> bool {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let Some(steps) = steps.filter(|_| !pointer.is_grabbed()) else {
            return false;
        };
        let target = self.scene().target_at(pointer.current_location());
        let command =
            match self
                .config
                .bindings
                .scroll(target.as_ref(), self.held_modifiers(), steps)
            {
                ButtonLookup::Bound(bindings) => bindings.press.cloned(),
                ButtonLookup::Ambiguous(ambiguity) => {
                    if notches != 0 {
                        self.report_ambiguity(&ambiguity);
                    }
                    return true;
                }
                ButtonLookup::Unbound => None,
            };
        let Some(command) = command else {
            return false;
        };
        let window = target.as_ref().and_then(PointerTarget::binding_window);
        for _ in 0..notches.unsigned_abs() {
            self.execute(&command, &mut ExecutionContext::for_window(window));
        }
        true
    }

    /// Moves the pointer to `position` on `surface`, as its client asks (`pointer-warp`).
    ///
    /// The client gives the serial of the pointer's last entering one of its
    /// surfaces. Refused unless `surface` has the pointer and the position is
    /// on it.
    pub(crate) fn warp_pointer(
        &mut self,
        surface: &WlSurface,
        position: Point<f64, Logical>,
        serial: Serial,
    ) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let under = self
            .scene()
            .target_at(self.pointer_location())
            .and_then(|target| target.client_surface());
        let origin = under
            .filter(|(focused, _)| focused == surface)
            .map(|(_, origin)| origin);
        let size = with_renderer_surface_state(surface, |state| state.surface_size())
            .flatten()
            .unwrap_or_default();
        let entered = pointer.last_enter();
        match origin {
            Some(origin) if pointer_lock::may_warp(true, (serial, entered), position, size) => {
                self.move_pointer_to(origin + position, InputTime::now());
            }
            _ => tracing::debug!(?position, "a client's pointer warp was refused"),
        }
    }

    /// Puts the pointer in the middle of the primary output, where it starts.
    ///
    /// Not in the corner of the layout, which is where it would be left
    /// otherwise.
    pub(crate) fn center_pointer(&self) {
        let area = self.outputs.primary_geometry();
        let middle = Point::<f64, Logical>::from((
            f64::from(area.loc.x) + f64::from(area.size.w) / 2.0,
            f64::from(area.loc.y) + f64::from(area.size.h) / 2.0,
        ));
        self.seat
            .get_pointer()
            .expect("the seat gets a pointer at startup")
            .set_location(middle);
    }

    /// Returns where the pointer is.
    pub(crate) fn pointer_location(&self) -> Point<f64, Logical> {
        self.seat
            .get_pointer()
            .expect("the seat gets a pointer at startup")
            .current_location()
    }
}
