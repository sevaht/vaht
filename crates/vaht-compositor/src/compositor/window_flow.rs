//! Windows and layer surfaces coming, committing and going, and the grabs and
//! drags that move them.

use smithay::desktop::{PopupKind, find_popup_root_surface, get_popup_toplevel_coords};
use smithay::input::Seat;
use smithay::input::pointer::{Focus, GrabStartData};
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource as _;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::compositor::{get_parent, is_sync_subsurface};
use smithay::wayland::shell::xdg::{PopupSurface, ToplevelSurface};

use super::Compositor;
use crate::config::{MenuRequest, ResizeFrom, WindowManagerAction};
use crate::execution::ExecutionContext;
use crate::grab::{GrabKind, WindowGrab};
use crate::not_done::NotDone;
use crate::outputs::Outputs;
use crate::toplevel_list::ForeignToplevels;
use crate::toplevel_management::{Covering, HandleRequest, ToplevelStates, WindowFacts};
use crate::toplevels::{Standing, Succession, Toplevel};
use crate::window_manager::{
    Axes, ClientIcon, ClientRequest, Placement, StateChange, Window, WindowDrag, WindowId,
};

impl Compositor {
    /// Returns what programs managing windows are told of each placed
    /// window, in the order they opened.
    pub(super) fn window_facts(&self) -> Vec<(WindowId, WindowFacts<Output>)> {
        let focused = self.window_manager.focused();
        let mut facts: Vec<_> = self
            .window_manager
            .windows_top_down()
            .filter(|window| window.is_placed())
            .map(|window| {
                let area = window.content_area();
                let states = ToplevelStates {
                    covering: match window.placement() {
                        Placement::Maximized { .. } => Covering::Maximized,
                        Placement::Fullscreen { .. } => Covering::Fullscreen,
                        Placement::Floating | Placement::Tiled { .. } => Covering::Placed,
                    },
                    is_minimized: window.state().is_minimized,
                    is_activated: focused == Some(window.id()),
                };
                let outputs = self
                    .outputs
                    .iter()
                    .filter(|output| Outputs::geometry(output).overlaps(area))
                    .cloned()
                    .collect();
                let facts = WindowFacts {
                    title: window.title().to_owned(),
                    app_id: window.app_id().to_owned(),
                    states,
                    outputs,
                    parent: window.parent(),
                };
                (window.id(), facts)
            })
            .collect();
        facts.sort_by_key(|(window, _)| *window);
        facts
    }

    /// Announces the windows opened, renamed or closed to the programs that
    /// list or capture them.
    pub(crate) fn announce_windows(&mut self) {
        let windows = self
            .window_manager
            .windows_top_down()
            .map(|window| (window.id(), window.title(), window.app_id()));
        self.toplevel_list.follow(
            windows,
            &mut ForeignToplevels {
                state: &mut self.protocols.foreign_toplevel_list,
            },
        );
    }

    /// Carries out what a program managing windows asked of `window`.
    pub(crate) fn carry_out_toplevel_request(&mut self, window: WindowId, asked: &HandleRequest) {
        let Some(target) = self.window_manager.window(window) else {
            return;
        };
        let placement = target.placement();
        let is_maximized = matches!(placement, Placement::Maximized { .. });
        let is_fullscreen = matches!(placement, Placement::Fullscreen { .. });
        let is_minimized = target.state().is_minimized;
        let action = match asked {
            HandleRequest::Activate | HandleRequest::Minimize(false) => {
                self.window_manager.activate(window);
                None
            }
            HandleRequest::Minimize(true) => {
                (!is_minimized).then_some(WindowManagerAction::Minimize)
            }
            HandleRequest::Maximize(wants) => (*wants != is_maximized).then_some(
                WindowManagerAction::Maximize(Axes::Both, StateChange::Toggle),
            ),
            HandleRequest::Fullscreen(wants) => (*wants != is_fullscreen)
                .then_some(WindowManagerAction::Fullscreen(StateChange::Toggle)),
            HandleRequest::Close => Some(WindowManagerAction::Close),
        };
        if let Some(action) = action {
            self.window_manager.run_or_log(&action, Some(window));
        }
        self.schedule_render();
    }

    /// Starts managing the window of a new xdg-shell toplevel.
    ///
    /// A program may give its surface a new toplevel in place of the one it
    /// destroyed (Wine does when a window gains a caption), which is the
    /// same window to the person using it: it takes the focus only if the
    /// old one had it, and is placed where the old one was, below the
    /// window that was above it.
    pub(crate) fn add_window(&mut self, surface: ToplevelSurface) {
        let successor = self.toplevels.take_succession_of(surface.wl_surface());
        let window = match &successor {
            Some(removed) => self.window_manager.add_window_on(
                &self.ledger,
                removed.standing.workspace,
                removed.was_focused,
            ),
            None => self
                .window_manager
                .add_window(&self.config.settings, &self.ledger),
        };
        if let Some(removed) = &successor {
            if let Some(above) = removed.standing.above {
                self.window_manager.place_below(window, above);
            }
            self.window_manager
                .give_focus_place(window, removed.standing.focus_place);
        }
        let mut toplevel = Toplevel::from_xdg(surface);
        toplevel.place_near(successor.map(|removed| removed.standing.center));
        self.toplevels.insert(window, toplevel, &self.ledger);
    }

    /// Stops managing the window whose root surface is `surface`.
    pub(crate) fn remove_window(&mut self, surface: &WlSurface) {
        if let Some(window) = self.toplevels.remove(surface) {
            let succession = self.succession_of(window, surface);
            self.toplevels.expect_successor(succession);
            self.window_manager.remove_window(window);
            self.restart_stale_dialogs();
        }
    }

    /// Returns what the next toplevel of `surface` takes from `window`, which
    /// is going.
    ///
    /// That is where it was and whether it had the focus. Only a Wayland
    /// window's surface outlives it.
    pub(super) fn succession_of(
        &self,
        window: WindowId,
        surface: &WlSurface,
    ) -> Option<Succession> {
        let removed = self.window_manager.window(window)?;
        let area = removed.content_area();
        Some(Succession::new(
            surface.clone(),
            self.window_manager.focused() == Some(window),
            Standing {
                workspace: removed.workspace(),
                center: area.loc + Point::from((area.size.w / 2, area.size.h / 2)),
                above: self.window_manager.window_above(window),
                focus_place: self.window_manager.focus_place_of(window),
            },
        ))
    }

    /// Returns the window attached to the drag and drop in progress
    /// (`xdg_toplevel_drag_v1`), if one is.
    ///
    /// It comes with where the pointer holds it.
    pub(crate) fn dragged_window(&self) -> Option<(WindowId, Point<i32, Logical>)> {
        let source = self.dragged_source.as_ref()?;
        let attached = self.protocols.toplevel_drags.attached_to(source)?;
        let window = self.toplevels.window_of(&attached.surface)?;
        Some((window, attached.offset))
    }

    /// Moves the window attached to the drag in progress, if there is one.
    ///
    /// The pointer then holds it where its program said, as the pointer moves,
    /// and as it maps.
    pub(crate) fn follow_toplevel_drag(&mut self) {
        let Some((window, offset)) = self.dragged_window() else {
            return;
        };
        let corner = self.pointer_location().to_i32_round() - offset;
        if self.window_manager.move_content_to(window, corner) {
            self.settle();
            self.schedule_render();
        }
    }

    /// Updates what is known of a surface after its client commits it.
    ///
    /// Only the outputs a window is on are drawn for what its client drew in
    /// it; what else changed with it asks for all of them itself.
    pub(crate) fn handle_commit(&mut self, surface: &WlSurface) {
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        let window = self.toplevels.window_of(&root);
        // Its surfaces' places are read again as the commit is followed.
        let reached_before = window
            .and_then(|window| self.shown_window(window))
            .map(|shown| shown.reach);
        if let Some(window) = window
            && !is_sync_subsurface(surface)
        {
            self.commit_window(window, surface == &root);
        }
        if self.layer_maps().commit(surface) {
            self.refresh_layer_keyboard();
            self.refresh_output_area();
        }
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(error) = popup.send_configure()
        {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not configure a popup"
            );
        }
        self.schedule_window_render(window, &root, reached_before);
    }

    /// Updates layer surfaces after `surface`, one of them, is gone.
    pub(crate) fn remove_layer_surface(&mut self, surface: &WlSurface) {
        self.layers.unmap(surface);
        self.refresh_layer_keyboard();
        self.refresh_output_area();
        self.schedule_render();
    }

    /// Starts `drag` on `window` with the pointer button held since `start`.
    pub(crate) fn start_window_grab(
        &mut self,
        window: WindowId,
        drag: WindowDrag,
        start: GrabStartData<Self>,
        serial: Serial,
    ) {
        if self.window_manager.window(window).is_none() {
            return;
        }
        // The grab first: setting it ends any drag under way, as when a
        // program asks twice (Steam does), which must not end this one.
        let location = start.location;
        self.set_grab(WindowGrab::drag(window, drag, start, serial));
        self.window_manager.begin_drag(window, drag, location);
    }

    /// Passes a client's `request` for the window of `surface` on to the
    /// window manager.
    ///
    /// The client hears back even when nothing changes, as xdg-shell requires.
    pub(crate) fn honor_client_request(
        &mut self,
        surface: &ToplevelSurface,
        request: ClientRequest,
    ) {
        let Some(window) = self.toplevels.window_of(surface.wl_surface()) else {
            return;
        };
        if !self.window_manager.honor(window, request)
            && let Some(toplevel) = self.toplevels.get(window)
        {
            toplevel.acknowledge();
        }
    }

    /// Returns the window of `surface` and the press behind `serial`, if a request is genuine.
    ///
    /// It is genuine if the pointer button behind `serial` is still held, on a
    /// surface of the same client. Anything else is a stale or forged request.
    fn requested_by_press(
        &self,
        surface: &ToplevelSurface,
        seat: &WlSeat,
        serial: Serial,
    ) -> Option<(WindowId, GrabStartData<Self>)> {
        let pointer = Seat::<Self>::from_resource(seat)?.get_pointer()?;
        let start = pointer
            .grab_start_data()
            .filter(|_| pointer.has_grab(serial))?;
        let is_same_client = start
            .focus
            .as_ref()
            .is_some_and(|(focus, _)| focus.id().same_client_as(&surface.wl_surface().id()));
        let window = self.toplevels.window_of(surface.wl_surface())?;
        is_same_client.then_some((window, start))
    }

    /// Starts `drag` on the window of `surface`, as its client asks, if the request is genuine.
    pub(crate) fn start_requested_drag(
        &mut self,
        surface: &ToplevelSurface,
        seat: &WlSeat,
        serial: Serial,
        drag: WindowDrag,
    ) {
        if let Some((window, start)) = self.requested_by_press(surface, seat, serial) {
            self.start_window_grab(window, drag, start, serial);
        }
    }

    /// Opens the window menu of `surface`, as its client asks, if the request is genuine.
    ///
    /// `location` is where, from the corner of the window's content.
    pub(crate) fn open_requested_window_menu(
        &mut self,
        surface: &ToplevelSurface,
        seat: &WlSeat,
        serial: Serial,
        location: Point<i32, Logical>,
    ) {
        let Some((window, _)) = self.requested_by_press(surface, seat, serial) else {
            return;
        };
        let Some(content) = self.window_manager.window(window).map(Window::content_area) else {
            return;
        };
        self.open_menu_at(&MenuRequest::Window, Some(window), content.loc + location);
        self.schedule_render();
    }

    /// Makes the window of `surface` fullscreen on `output`, as its client asks.
    pub(crate) fn honor_fullscreen_on(&mut self, surface: &ToplevelSurface, output: &Output) {
        let Some(window) = self.toplevels.window_of(surface.wl_surface()) else {
            return;
        };
        if !self.window_manager.fullscreen_on(window, &output.name())
            && let Some(toplevel) = self.toplevels.get(window)
        {
            toplevel.acknowledge();
        }
    }

    /// Keeps `popup` within its window's output, flipping or sliding it as
    /// its positioner allows.
    pub(crate) fn unconstrain_popup(&self, popup: &PopupSurface) {
        let kind = PopupKind::Xdg(popup.clone());
        let Some(location) = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.toplevels.window_of(&root))
            .and_then(|window| self.window_manager.window(window))
            .map(Window::location)
        else {
            return;
        };
        // The positioner works relative to the popup's parent.
        let mut target = self.outputs.geometry_at(location.to_f64());
        target.loc -= get_popup_toplevel_coords(&kind);
        target.loc -= location;
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }

    /// Updates `window` after a commit of its root surface (`is_root`) or of
    /// one of its subsurfaces.
    fn commit_window(&mut self, window: WindowId, is_root: bool) {
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        toplevel.on_commit();
        toplevel.draw_prompt.drawn(crate::presentation::now());
        if is_root {
            self.commit_toplevel(window);
        }
    }

    /// Tells the window manager which window the window whose root surface is
    /// `root` is a dialog of.
    ///
    /// It is as its client says now.
    pub(crate) fn follow_family(&mut self, root: &WlSurface) {
        let Some(window) = self.toplevels.window_of(root) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get(window) else {
            return;
        };
        let (parent, is_modal) = toplevel.family();
        let parent = parent.and_then(|link| self.toplevels.window_named(&link));
        self.window_manager.set_family(window, parent, is_modal);
        self.settle();
    }

    /// Tells the window manager what `window`'s client committed.
    ///
    /// What it decides is carried out when the pass of the event loop ends, as
    /// for every request: doing so at each commit goes through all the windows
    /// for each that draws. Only the first configure does not wait.
    pub(crate) fn commit_toplevel(&mut self, window: WindowId) {
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        let (parent, is_modal) = toplevel.family();
        let icons = &mut self.icon_reader;
        let mut committed = toplevel.committed_state(|buffer| icons.read(buffer));
        // An X program's icon is a property of its window, which vaht
        // reads over its own connection.
        if let Some(surface) = toplevel.x11()
            && let Some(icon) = self
                .xwayland
                .as_ref()
                .and_then(|server| server.icon_of(surface))
        {
            committed.icon = Some(ClientIcon::Pixels(icon.clone()));
        }
        // Before the commit, so a new dialog is placed over its parent.
        let parent = parent.and_then(|link| self.toplevels.window_named(&link));
        self.window_manager.set_family(window, parent, is_modal);
        // A window that took another's place is placed by where that was,
        // not by where the pointer is.
        let pointer = self
            .toplevels
            .get(window)
            .and_then(Toplevel::placement_hint)
            .unwrap_or_else(|| self.pointer_location().to_i32_round());
        self.window_manager
            .commit(window, committed, &self.config, pointer);
        if self
            .toplevels
            .get(window)
            .is_some_and(Toplevel::is_unconfigured)
        {
            // The first configure carries what the window manager asked.
            self.settle();
            if let Some(toplevel) = self.toplevels.get(window) {
                toplevel.configure_if_unconfigured();
            }
        }
        // A window attached to a drag maps under the pointer.
        self.follow_toplevel_drag();
    }

    /// Starts moving the context's window with the pointer.
    ///
    /// It resizes it when `resize` says from where, or turns the drag in
    /// progress into that.
    ///
    /// # Errors
    ///
    /// Returns an error if no press on a window asked for it.
    pub(super) fn start_drag(
        &mut self,
        resize: Option<ResizeFrom>,
        context: &mut ExecutionContext<'_>,
    ) -> Result<(), NotDone> {
        let (Some(window), Some(press)) = (context.window, context.press.as_ref()) else {
            return Err(NotDone::NeedsPointer);
        };
        let target = self
            .window_manager
            .window(window)
            .ok_or(NotDone::NoWindow)?;
        let pointer = press.start.location;
        let drag = match resize {
            None => WindowDrag::Move,
            Some(from) => WindowDrag::Resize {
                edges: from.edges(target.frame_geometry().outer, pointer),
            },
        };
        if let Some(grab) = context.grab.as_deref_mut() {
            if *grab == GrabKind::Hold && self.window_manager.begin_drag(window, drag, pointer) {
                *grab = GrabKind::Drag(drag);
            }
        } else {
            // A press bound to a drag waits for the pointer to move, so
            // one that never does leaves the window as it was.
            let (start, serial) = (press.start.clone(), press.serial);
            self.set_grab(WindowGrab::pending(window, drag, start, serial));
        }
        Ok(())
    }

    /// Gives the pointer to `grab`.
    pub(super) fn set_grab(&mut self, grab: WindowGrab) {
        let serial = grab.serial();
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        pointer.set_grab(self, grab, serial, Focus::Clear);
    }
}
