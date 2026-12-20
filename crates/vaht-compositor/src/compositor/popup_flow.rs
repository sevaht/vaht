//! Popup grabs: a program's menu takes the keys while it is open.
//!
//! The menu closes on a press outside its program, when focus moves on and
//! when a menu of vaht's opens. Smithay's popup grabs do the grabbing.

use smithay::backend::input::InputTime;
use smithay::desktop::find_popup_root_surface;
use smithay::desktop::{
    PopupGrab, PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy,
};
use smithay::input::Seat;
use smithay::input::pointer::Focus;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{SERIAL_COUNTER, Serial};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::PopupSurface;

use crate::Compositor;
use crate::focus_target::FocusTarget;

impl Compositor {
    /// Gives `popup` the grab its program asks for with `serial`, or closes it.
    ///
    /// It is refused while the session is locked or a menu of vaht's is open,
    /// to a program the user is neither typing in nor pointing at, and while
    /// something else holds the keys or the pointer.
    pub(crate) fn grab_popup(&mut self, popup: &PopupSurface, serial: Serial) {
        let kind = PopupKind::Xdg(popup.clone());
        let root = find_popup_root_surface(&kind)
            .ok()
            .filter(|root| self.is_user_at(root));
        let Some(root) = root.filter(|_| !self.menus.is_open() && !self.session_lock.is_locked())
        else {
            popup.send_popup_done();
            return;
        };
        let seat: Seat<Self> = self.seat.clone();
        let Ok(mut grab) = self
            .popups
            .grab_popup(FocusTarget::Surface(root), kind, &seat, serial)
        else {
            // Smithay told the client why.
            return;
        };
        let (Some(keyboard), Some(pointer)) = (seat.get_keyboard(), seat.get_pointer()) else {
            return;
        };
        let previous = grab.previous_serial().unwrap_or(serial);
        let is_keyboard_taken =
            keyboard.is_grabbed() && !(keyboard.has_grab(serial) || keyboard.has_grab(previous));
        let is_pointer_taken =
            pointer.is_grabbed() && !(pointer.has_grab(serial) || pointer.has_grab(previous));
        if is_keyboard_taken || is_pointer_taken {
            // Ungrabbing dismisses the popups.
            let _root = grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        keyboard.set_focus(self, grab.current_grab(), serial);
        keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        self.popup_grab = Some(grab);
    }

    /// Returns whether the user is typing in or pointing at the program of `surface`.
    fn is_user_at(&self, surface: &WlSurface) -> bool {
        let is_same_client = |other: &WlSurface| other.id().same_client_as(&surface.id());
        let typed_in = self.keyboard_focus.as_ref().and_then(FocusTarget::surface);
        let pointed_at = self
            .seat
            .get_pointer()
            .and_then(|pointer| pointer.current_focus());
        typed_in.as_ref().is_some_and(is_same_client)
            || pointed_at.as_ref().is_some_and(is_same_client)
    }

    /// Closes the popups holding the grab and lets go of it.
    ///
    /// The keyboard is left on the popup: the caller gives it elsewhere.
    pub(super) fn release_popup_grab(&mut self) {
        let Some(mut grab) = self.popup_grab.take() else {
            return;
        };
        let serial = grab.serial();
        let previous = grab.previous_serial().unwrap_or(serial);
        let _root = grab.ungrab(PopupUngrabStrategy::All);
        if let Some(keyboard) = self.seat.get_keyboard()
            && (keyboard.has_grab(serial) || keyboard.has_grab(previous))
        {
            keyboard.unset_grab(self);
        }
        if let Some(pointer) = self.seat.get_pointer()
            && (pointer.has_grab(serial) || pointer.has_grab(previous))
        {
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
        }
    }

    /// Closes the popups holding the grab, the keyboard back where it was.
    fn dismiss_popup_grab(&mut self) {
        self.release_popup_grab();
        if let Some(keyboard) = self.seat.get_keyboard() {
            let target = self.keyboard_focus.clone();
            keyboard.set_focus(self, target, SERIAL_COUNTER.next_serial());
        }
    }

    /// Dismisses a grab its program ended, or one a menu of vaht's opened over.
    pub(crate) fn follow_popup_grab(&mut self) {
        if let Some(grab) = &self.popup_grab
            && (grab.has_ended() || self.menus.is_open())
        {
            self.dismiss_popup_grab();
        }
    }

    /// Dismisses the grab before a press outside its program, which then acts.
    ///
    /// Under the grab, the pointer is on a surface of that program or on none.
    pub(super) fn dismiss_popup_grab_for_press(&mut self) {
        let root = self
            .popup_grab
            .as_ref()
            .and_then(PopupGrab::current_grab)
            .and_then(|popup| popup.wl_surface().map(std::borrow::Cow::into_owned));
        let Some(root) = root else {
            return;
        };
        let is_inside = self
            .seat
            .get_pointer()
            .and_then(|pointer| pointer.current_focus())
            .is_some_and(|focus| focus.id().same_client_as(&root.id()));
        if !is_inside {
            self.dismiss_popup_grab();
        }
    }
}
