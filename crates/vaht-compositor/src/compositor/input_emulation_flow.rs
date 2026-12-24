//! Input emulation for X programs: the clients that connect, what they send,
//! and the questions put to the person.

use smithay::backend::input::{ButtonState, InputTime, KeyState};
use smithay::input::keyboard::{KeyboardSource, Keycode};
use smithay::input::pointer::ButtonEvent;
use smithay::utils::{Rectangle, SERIAL_COUNTER};

use super::Compositor;
use crate::config::SettingChange;
use crate::event_loop_handles::EventLoopHandles;
use crate::input_emulation::{DeviceSetup, Emulated, EmulatingClientId, InputEmulation};
use crate::menu::{MenuChoice, MenuItem, MenuModel};
use crate::outputs::Outputs;
use crate::xwayland::XwaylandServer;

impl Compositor {
    /// Takes a program's new connection to the EIS server.
    pub(crate) fn emulating_client_connected(&mut self, context: reis::eis::Context) {
        if let Some(emulation) = &mut self.input_emulation {
            emulation.add_client(
                context,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
    }

    /// Follows what emulating client `id` sent on `connection`; returns
    /// what to do with its source.
    pub(crate) fn follow_emulating_client(
        &mut self,
        id: EmulatingClientId,
        event: Result<reis::calloop::EisRequestSourceEvent, reis::Error>,
        connection: &mut reis::request::Connection,
    ) -> calloop::PostAction {
        let display = self
            .xwayland
            .as_ref()
            .and_then(XwaylandServer::display_name);
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        let outputs = &self.outputs;
        let Some(emulation) = &mut self.input_emulation else {
            return calloop::PostAction::Remove;
        };
        let (action, emulated) = emulation.follow(
            (id, event),
            connection,
            (
                display.as_deref(),
                &self.config.settings.xwayland.input_emulation,
            ),
            || DeviceSetup {
                keymap: keyboard.keymap_file(),
                regions: outputs.iter().map(Outputs::geometry).collect(),
            },
        );
        self.carry_out_emulated(emulated);
        action
    }

    /// Carries out what emulating programs did: their input goes in as a
    /// device's does, but not behind the session lock.
    pub(crate) fn carry_out_emulated(&mut self, emulated: Vec<Emulated>) {
        for emulated in emulated {
            match emulated {
                Emulated::Pointer(event) => {
                    if !self.session_lock.is_locked() {
                        // Absolute motion is in global coordinates.
                        let whole = Rectangle::from_size(self.outputs.bounds().size);
                        self.handle_input_within(event, Some(whole));
                    }
                }
                Emulated::Key {
                    code,
                    is_pressed,
                    source,
                } => {
                    if !self.session_lock.is_locked() {
                        self.note_activity();
                        let state = if is_pressed {
                            KeyState::Pressed
                        } else {
                            KeyState::Released
                        };
                        self.press_key(source, Keycode::new(code + 8), state, InputTime::now());
                    }
                }
                Emulated::Release { buttons, source } => self.release_emulated(source, &buttons),
                Emulated::Ask { id, name } => {
                    tracing::info!(
                        id = id.get(),
                        program = name,
                        "asking about input emulation"
                    );
                }
            }
        }
        self.show_input_emulation_question();
    }

    /// Lets go of the keys of keyboard `source` and of `buttons`, which an
    /// emulating program held.
    pub(crate) fn release_emulated(&mut self, source: KeyboardSource, buttons: &[u32]) {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        keyboard.release_source(self, source);
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        for button in buttons {
            pointer.button(
                self,
                &ButtonEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time: InputTime::now(),
                    button: *button,
                    state: ButtonState::Released,
                },
            );
        }
        pointer.frame(self);
    }

    /// Lets go of what every emulating program holds: the session locked.
    pub(crate) fn release_all_emulated(&mut self) {
        if let Some(emulation) = &mut self.input_emulation {
            let emulated = emulation.release_all();
            self.carry_out_emulated(emulated);
        }
    }

    /// Follows the question about input emulation: one closed unanswered
    /// is a refusal, and the next waiting is shown.
    pub(crate) fn follow_input_emulation_question(&mut self) {
        let Some(emulation) = &mut self.input_emulation else {
            return;
        };
        emulation.prune();
        if let Some(asked) = emulation.prompted()
            && !self.menus.is_open()
        {
            let emulated = emulation.answer(asked, false);
            self.carry_out_emulated(emulated);
        }
        self.show_input_emulation_question();
    }

    /// Adds `program` to those that may (`is_allowed`) or may not emulate
    /// input.
    ///
    /// It is a change of the settings in place, which lasts across reloads and
    /// which `save-settings` writes.
    pub(crate) fn remember_emulation_answer(&mut self, program: &str, is_allowed: bool) {
        let settings = &self.config.settings.xwayland.input_emulation;
        let (list, key): (_, &'static [&'static str]) = if is_allowed {
            (&settings.allow, &["xwayland", "input_emulation", "allow"])
        } else {
            (&settings.deny, &["xwayland", "input_emulation", "deny"])
        };
        if list.iter().any(|known| known == program) {
            return;
        }
        let programs = list
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(program))
            .map(|known| toml::Value::String(known.to_owned()))
            .collect();
        self.change_setting(SettingChange::new(key, &toml::Value::Array(programs)));
    }

    /// Shows the question about the next program waiting to emulate input,
    /// if no question shows.
    pub(crate) fn show_input_emulation_question(&mut self) {
        if self.session_lock.is_locked() {
            return;
        }
        let Some((client, program)) = self
            .input_emulation
            .as_mut()
            .and_then(InputEmulation::next_question)
        else {
            return;
        };
        tracing::info!(program, "asking whether a program may emulate input");
        let choice = |label: &str, is_allowed, is_lasting: bool| MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::AnswerInputEmulation {
                client,
                is_allowed,
                from_now_on: is_lasting.then(|| program.clone()),
            },
            mark: None,
            icon: None,
        };
        let model = MenuModel {
            title: Some(format!("Let {program} control the pointer and keys?")),
            items: vec![
                choice("Allow", true, false),
                choice("Allow from now on", true, true),
                choice("Deny", false, false),
                choice("Deny from now on", false, true),
            ],
        };
        self.open_menu_at_pointer(model);
    }
}
