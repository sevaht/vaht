//! The keyboard: key presses and bindings, virtual keys, the keymap and where
//! keyboard focus goes.

use std::time::Instant;

use smithay::backend::input::{Event as _, KeyboardKeyEvent as _};
use smithay::backend::input::{InputTime, KeyState};
use smithay::input::keyboard::{
    FilterResult, KeyboardSource, Keycode, KeymapFile, KeysymHandle, ModifiersState,
};
use smithay::reexports::wayland_server::Resource as _;
use smithay::utils::IsAlive as _;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::selection::data_device::set_data_device_focus;
use smithay::wayland::selection::primary_selection::set_primary_focus;
use smithay::wayland::virtual_keyboard::VirtualKeyboardKeyEvent;

use super::Compositor;
use crate::backend::{Backend, virtual_terminal};
use crate::config::{Command, KeyChord, KeyboardSettings, Modifiers};
use crate::event_loop_handles::EventLoopHandles;
use crate::execution::ExecutionContext;
use crate::focus_target::FocusTarget;
use crate::input::KeyPress;
use crate::layers::LayerMaps;
use crate::locked_screens::LockedInput;
use crate::menu::MenuKey;
use crate::toplevels::Toplevel;
use crate::typesetting::Typesetting;

impl Compositor {
    /// Makes `keymap` the seat's keymap, or vaht's own for `None`, if it is not
    /// already.
    ///
    /// A virtual keyboard's keycodes mean something only in its own keymap.
    pub(crate) fn activate_keymap(&mut self, keymap: Option<KeymapFile>) {
        let wanted = keymap.unwrap_or_else(|| self.physical_keymap.clone());
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        if keyboard.keymap_file().id() != wanted.id()
            && let Err(error) = keyboard.set_keymap_from_keymap_file(self, wanted)
        {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not switch keymaps"
            );
        }
    }

    /// Sends a key from `source` to the focused window, unless it is bound.
    pub(crate) fn press_key(
        &mut self,
        source: KeyboardSource,
        keycode: Keycode,
        state: KeyState,
        time: InputTime,
    ) {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        let bound = keyboard.input_from_source(
            source,
            self,
            keycode,
            state,
            SERIAL_COUNTER.next_serial(),
            time,
            |compositor, modifiers, keysym| {
                compositor.filter_key(keycode, state, modifiers, &keysym)
            },
        );
        match bound {
            Some(Some(KeyPress::Binding(command))) => self.run_key_binding(keycode, command),
            Some(Some(KeyPress::Ambiguous(ambiguity))) => self.report_ambiguity(&ambiguity),
            Some(Some(KeyPress::Recorded(chord))) => self.end_chord_recording(Some(chord)),
            Some(Some(KeyPress::EndPicking)) => self.end_window_picking(None),
            Some(Some(KeyPress::Menu(key))) => {
                let snapshot = self.menus.snapshot();
                let style = Typesetting::new(&self.config.looks, &mut self.typesetter);
                let chosen = self.menus.key(key, style);
                self.finish_menu_choice(chosen, snapshot);
            }
            Some(Some(KeyPress::SwitchTerminal(terminal))) => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.switch_terminal(terminal);
                }
            }
            Some(None) | None => {}
        }
        if let Some(command) = self.input.take_tapped() {
            self.run_key_binding(keycode, command);
        }
        self.sync_key_mode_popup();
    }

    /// Decides whether a key event is vaht's, and returns what the press does.
    ///
    /// It is vaht's if it is a bound press, or the release of one, or any key
    /// while a menu is open. Returns what the press does.
    pub(crate) fn filter_key(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        modifiers: &ModifiersState,
        keysym: &KeysymHandle<'_>,
    ) -> FilterResult<Option<KeyPress>> {
        let held = Modifiers::held(modifiers);
        if state == KeyState::Released && held == Modifiers::default() {
            self.window_manager.modifiers_released();
        }
        // Switching terminals comes before everything, so a stuck menu or
        // binding never traps the user on vaht's terminal.
        if state == KeyState::Pressed
            && matches!(self.backend, Backend::Drm(_))
            && let Some(terminal) = virtual_terminal(keysym.modified_sym())
        {
            self.input.claim_release(keycode);
            return FilterResult::Intercept(Some(KeyPress::SwitchTerminal(terminal)));
        }
        let raw = keysym.raw_latin_sym_or_raw_current_sym();
        if let Some(raw) = raw {
            // A tap of a modifier waits for its release to run; it is
            // followed through the keys a menu or an inhibiting window
            // takes, so a tap that closes a menu is seen.
            let may_run = !self.are_shortcuts_inhibited()
                && !self.session_lock.is_locked()
                && self.chord_recording.is_none()
                && self.window_picking.is_none();
            self.input
                .follow_modifier_tap(keycode, state, raw, (may_run, &self.config.bindings));
        }
        let chord = raw.map(|key| KeyChord::new(held, key));
        // A chord being recorded is told, whatever it would have done. The
        // modifiers pressed for it go where they would.
        if self.chord_recording.is_some()
            && state == KeyState::Pressed
            && let Some(chord) = chord.filter(|chord| !chord.is_modifier())
            && !self.session_lock.is_locked()
        {
            self.input.claim_release(keycode);
            return FilterResult::Intercept(Some(KeyPress::Recorded(chord)));
        }
        // A window being picked ends with any key, which goes no further.
        if self.window_picking.is_some()
            && state == KeyState::Pressed
            && chord.is_some_and(|chord| !chord.is_modifier())
            && !self.session_lock.is_locked()
        {
            self.input.claim_release(keycode);
            return FilterResult::Intercept(Some(KeyPress::EndPicking));
        }
        // A window taking every key gets them, bound or not; a locked
        // session's keys are its locker's.
        if self.are_shortcuts_inhibited() || self.session_lock.is_locked() {
            return FilterResult::Forward;
        }
        if self.menus.is_open() && state == KeyState::Pressed {
            // Keys are the menus' while one is open, their releases too.
            self.input.claim_release(keycode);
            return FilterResult::Intercept(Some(KeyPress::Menu(MenuKey::of(
                keysym.modified_sym(),
            ))));
        }
        if state == KeyState::Pressed
            && let Some(chord) = chord
        {
            self.remind_of_key_mode(chord);
        }
        let press = (state, Instant::now());
        self.input.key(keycode, press, chord, &self.config.bindings)
    }

    /// Runs a bound key's `command` for the focused window, and starts
    /// repeating it while `keycode` is held if it repeats.
    pub(crate) fn run_key_binding(&mut self, keycode: Keycode, command: Command) {
        let focused = self.window_manager.focused();
        self.execute(&command, &mut ExecutionContext::for_window(focused));
        if let Command::Repeat { rate, .. } = &command {
            // The binding's own rate, if it has one, over the setting's.
            let keyboard = KeyboardSettings {
                repeat_rate: rate.unwrap_or(self.config.settings.keyboard.repeat_rate),
                ..self.config.settings.keyboard
            };
            self.input.repeat_key_binding(
                keycode,
                command,
                keyboard,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
    }

    /// Sends a key from a virtual keyboard, read with that keyboard's own
    /// keymap (or the seat's, when it sent none).
    pub(crate) fn handle_virtual_key(&mut self, event: &VirtualKeyboardKeyEvent) {
        if self.follow_locked_input(LockedInput::key(
            event.key_code().raw(),
            event.state() == KeyState::Pressed,
        )) {
            return;
        }
        self.note_activity();
        self.settle();
        let device = event.device();
        self.activate_keymap(device.keymap());
        self.press_key(
            device.source(),
            event.key_code(),
            event.state(),
            event.time(),
        );
    }

    /// Releases every key a virtual keyboard still holds; it is going away.
    pub(crate) fn release_virtual_keys(&mut self, source: KeyboardSource) {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        keyboard.release_source(self, source);
    }

    /// Sets the modifier state a virtual keyboard asks for.
    ///
    /// `masks` are its depressed, latched and locked modifiers and its layout
    /// group, relative to its `keymap` (or the seat's).
    pub(crate) fn set_virtual_modifiers(&mut self, keymap: Option<KeymapFile>, masks: [u32; 4]) {
        self.activate_keymap(keymap);
        let [depressed, latched, locked, group] = masks;
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        keyboard.with_xkb_state(self, |mut context| {
            context.set_modifier_mask(depressed, latched, locked, group);
        });
        if depressed == 0 {
            self.window_manager.modifiers_released();
        }
    }

    /// Gives the seat's keyboard to the focused window, if that changed.
    ///
    /// A layer surface that holds it keeps it (a launcher does).
    pub(crate) fn sync_keyboard_focus(&mut self) {
        let window_target = self
            .window_manager
            .focused()
            .and_then(|window| self.toplevels.get(window))
            .map(Toplevel::focus_target);
        let target = if self.session_lock.is_locked() {
            // Only the locker gets keys: its primary output's surface.
            self.session_lock
                .surface_on(self.outputs.primary())
                .or_else(|| {
                    self.session_lock
                        .surfaces()
                        .next()
                        .map(|(_, surface)| surface)
                })
                .cloned()
                .map(FocusTarget::Surface)
        } else {
            self.layers
                .keyboard()
                .cloned()
                .map(FocusTarget::Surface)
                .or(window_target)
        };
        // A focused target that is gone reads as `Some(None)`, unlike any
        // target or none, so its client's focus is always cleared.
        let given = self
            .keyboard_focus
            .as_ref()
            .map(|given| given.alive().then(|| given.clone()));
        if given == target.clone().map(Some) {
            return;
        }
        if let Some(previous) = self.keyboard_focus.as_ref().and_then(FocusTarget::surface)
            && target.as_ref().and_then(FocusTarget::surface).as_ref() != Some(&previous)
        {
            self.deactivate_pointer_constraint(&previous);
        }
        self.keyboard_focus.clone_from(&target);
        // Smithay clears the focus of a destroyed surface without telling
        // SeatHandler::focus_changed, so the clipboard focus is set here too:
        // otherwise it keeps the last focused client's state alive after
        // that client disconnects.
        let client = target
            .as_ref()
            .and_then(FocusTarget::surface)
            .and_then(|surface| self.display_handle.get_client(surface.id()).ok());
        set_data_device_focus(&self.display_handle, &self.seat, client.clone());
        set_primary_focus(&self.display_handle, &self.seat, client);
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        // vaht decides where the keyboard goes: a popup's grab, or an X
        // program's keyboard grab, ends when focus moves on.
        self.release_popup_grab();
        if keyboard.is_grabbed() {
            keyboard.unset_grab(self);
        }
        keyboard.set_focus(self, target, SERIAL_COUNTER.next_serial());
    }

    /// Gives the keyboard to a layer surface that wants it to itself.
    ///
    /// It gives it back to the windows when none does any more.
    pub(crate) fn refresh_layer_keyboard(&mut self) {
        self.layers.refresh_keyboard(LayerMaps::new(&self.outputs));
    }

    /// Tells clients how a held key repeats, as `settings` say.
    pub(crate) fn apply_keyboard_settings(&self, settings: KeyboardSettings) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.change_repeat_info(
                settings.protocol_repeat_rate(),
                settings.protocol_repeat_delay(),
            );
        }
    }

    /// Returns the modifiers held now.
    pub(crate) fn held_modifiers(&self) -> Modifiers {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        Modifiers::held(&keyboard.modifier_state())
    }
}
