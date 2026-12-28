//! What clients ask of their windows, and what they are told of their surroundings.

use super::{
    Axes, Exemption, Placement, ProgramTraits, StackLayer, StateChange, Window, WindowId,
    WindowManager,
};
use crate::not_done::NotDone;

/// What a client asks for its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ClientRequest {
    /// To fill the usable area.
    Maximize,
    /// To stop filling it.
    Unmaximize,
    /// To cover the whole output.
    Fullscreen,
    /// To stop covering it.
    Unfullscreen,
    /// To be minimized.
    Minimize,
    /// To stop being minimized.
    Unminimize,
    /// To be rolled up into its titlebar.
    Shade,
    /// To be rolled down again.
    Unshade,
    /// To show on every workspace.
    Stick,
    /// To show on its own workspace only.
    Unstick,
    /// To be kept over normal windows.
    Above,
    /// To stop being kept over them.
    Unabove,
    /// To be kept under normal windows.
    Below,
    /// To stop being kept under them.
    Unbelow,
    /// To be looked at, without being given the focus.
    DemandAttention,
    /// To no longer be looked at.
    UndemandAttention,
}

impl WindowManager {
    /// Notes what the program of `window` says of its kind, before it is placed.
    pub(crate) fn set_program_traits(&mut self, window: WindowId, traits: ProgramTraits) {
        if let Some(window) = self.windows.get_mut(window) {
            window.set_program_traits(traits);
        }
    }

    /// Honors what a client asks for `window`, if it changes anything;
    /// returns whether it did. A client asked nothing new must still hear
    /// back, so the compositor answers it when this returns false.
    pub(crate) fn honor(&mut self, window: WindowId, request: ClientRequest) -> bool {
        let Some(placement) = self.windows.get(window).map(Window::placement) else {
            return false;
        };
        let Some(target) = self.windows.get(window) else {
            return false;
        };
        let is_refused = match request {
            ClientRequest::Maximize => target.is_exempt(Exemption::ClientMaximize),
            ClientRequest::Fullscreen => target.is_exempt(Exemption::ClientFullscreen),
            ClientRequest::Unmaximize
            | ClientRequest::Unfullscreen
            | ClientRequest::Minimize
            | ClientRequest::Unminimize
            | ClientRequest::Shade
            | ClientRequest::Unshade
            | ClientRequest::Stick
            | ClientRequest::Unstick
            | ClientRequest::Above
            | ClientRequest::Unabove
            | ClientRequest::Below
            | ClientRequest::Unbelow
            | ClientRequest::DemandAttention
            | ClientRequest::UndemandAttention => false,
        };
        if is_refused {
            return false;
        }
        let applies = match request {
            ClientRequest::Maximize => !placement.is_fully_maximized(),
            ClientRequest::Unmaximize => placement.is_fully_maximized(),
            ClientRequest::Fullscreen => !placement.is_fullscreen(),
            ClientRequest::Unfullscreen => placement.is_fullscreen(),
            ClientRequest::Minimize => true,
            ClientRequest::Unminimize => target.state().is_minimized,
            ClientRequest::Shade => !target.state().is_shaded,
            ClientRequest::Unshade => target.state().is_shaded,
            ClientRequest::Stick => !target.state().is_sticky,
            ClientRequest::Unstick => target.state().is_sticky,
            ClientRequest::Above => self.layer_of(window) <= Some(StackLayer::Normal),
            ClientRequest::Unabove => self.layer_of(window) > Some(StackLayer::Normal),
            ClientRequest::Below => self.layer_of(window) >= Some(StackLayer::Normal),
            ClientRequest::Unbelow => self.layer_of(window) < Some(StackLayer::Normal),
            // The focused window has the attention it could ask for.
            ClientRequest::DemandAttention => {
                target.state().attention.is_none() && self.focused() != Some(window)
            }
            ClientRequest::UndemandAttention => target.state().attention.is_some(),
        };
        if applies {
            let window = Some(window);
            match request {
                ClientRequest::Maximize | ClientRequest::Unmaximize => {
                    self.change_placement(window, |placement, current| {
                        placement.with_maximized_toggled(Axes::Both, current)
                    });
                }
                ClientRequest::Fullscreen | ClientRequest::Unfullscreen => {
                    self.change_placement(window, Placement::with_fullscreen_toggled);
                }
                ClientRequest::Minimize => self.minimize(window),
                ClientRequest::Unminimize => self.unminimize(window),
                ClientRequest::Shade | ClientRequest::Unshade => {
                    self.change_shaded(window, StateChange::Toggle);
                }
                ClientRequest::Stick | ClientRequest::Unstick => {
                    self.change_sticky(window, StateChange::Toggle);
                }
                ClientRequest::Above => self.set_layer(window, StackLayer::Top),
                ClientRequest::Below => self.set_layer(window, StackLayer::Bottom),
                ClientRequest::Unabove | ClientRequest::Unbelow => {
                    self.set_layer(window, StackLayer::Normal);
                }
                ClientRequest::DemandAttention => self.demand_attention(window),
                ClientRequest::UndemandAttention => {
                    if let Some(window) = window.and_then(|id| self.window_mut(id)) {
                        window.attend();
                    }
                }
            }
        }
        applies
    }

    /// Marks `window` as wanting attention.
    fn demand_attention(&mut self, window: Option<WindowId>) {
        self.attention_asks += 1;
        let asked = self.attention_asks;
        if let Some(window) = window.and_then(|id| self.window_mut(id)) {
            window.want_attention(asked);
        }
    }

    /// Brings forward the window that last asked for attention.
    ///
    /// # Errors
    ///
    /// Returns an error if none has.
    pub(crate) fn focus_attention(&mut self) -> Result<(), NotDone> {
        let wanting = self
            .latest_wanting_attention()
            .ok_or(NotDone::NoneWantsAttention)?;
        self.activate(wanting);
        Ok(())
    }

    /// Returns the window that most recently asked for attention it has not had.
    pub(crate) fn latest_wanting_attention(&self) -> Option<WindowId> {
        self.windows_top_down()
            .filter(|window| window.state().attention.is_some())
            .max_by_key(|window| window.state().attention)
            .map(Window::id)
    }

    /// Makes `window` fullscreen on the output `connector`, as its client asks.
    ///
    /// Returns whether it changed anything. A window a rule keeps from
    /// covering the screen stays where it is.
    pub(crate) fn fullscreen_on(&mut self, window: WindowId, connector: &str) -> bool {
        let is_changed = self.honor(window, ClientRequest::Fullscreen);
        let current = self.workspaces.current();
        let Some(target) = self.windows.get_mut(window) else {
            return is_changed;
        };
        if target.is_exempt(Exemption::ClientFullscreen) {
            return is_changed;
        }
        if !target.is_placed() {
            // Where it opens, once it is placed.
            target.ask_output(connector);
            return is_changed;
        }
        let outputs = self.outputs.on(target.styled_workspace(current));
        let from = outputs.for_area(target.outer_area());
        let Some(to) = outputs.by_name(connector).filter(|to| *to != from) else {
            return is_changed;
        };
        self.change_window(Some(window), |target| {
            target.place(target.placement().clone(), to);
        });
        true
    }

    /// Brings what each window's client is told of its surroundings up to date.
    ///
    /// Many things change them (outputs, panels, workspaces, styles), so they
    /// are followed here, where clients are told, in place of at each.
    pub(super) fn follow_surroundings(&mut self) {
        let current = self.workspaces.current();
        for (window, layer) in self.windows.iter_mut_with_layers() {
            if window.is_placed() {
                let areas = self.outputs.on(window.styled_workspace(current));
                window.fit_within(areas.for_area(window.content_area()).usable);
                window.report_standing(current, layer);
            }
        }
    }

    /// Shows `window` and its dialogs again, without giving it focus.
    pub(super) fn unminimize(&mut self, window: Option<WindowId>) {
        if let Some(window) = window {
            for member in self.family_bottom_up(window) {
                self.change_window(Some(member), |target| target.set_minimized(false));
            }
        }
    }
}
