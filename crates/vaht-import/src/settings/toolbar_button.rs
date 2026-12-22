//! Fluxbox's `button.<name>` toolbar tool, as vaht's taskbar button of the
//! same name: `session.screen0.toolbar.button.<name>.label` and `.commands`
//! become `[taskbar.buttons.<name>]`.

use toml_edit::{Array, Value};

use super::{InitFile, SCREEN};
use crate::command::{FluxboxCommand, Untranslated};
use crate::report::{Reason, Report};

/// What Fluxbox's tool list names a button by: `button.<name>`.
const PREFIX: &str = "button.";

/// The mouse buttons Fluxbox gives a button's commands to, in order: X's
/// buttons 1 to 5.
const MOUSE_BUTTONS: [&str; 5] = ["Left", "Middle", "Right", "ScrollUp", "ScrollDown"];

impl InitFile {
    /// Converts the toolbar tool `tool`, on line `line`, if it is a button.
    ///
    /// It adds the button's widget to `widgets` if it has one to show.
    ///
    /// Returns false for another tool, having done nothing.
    pub(super) fn convert_toolbar_button(
        &mut self,
        (tool, line): (&str, usize),
        widgets: &mut Array,
        report: &mut Report,
    ) -> bool {
        let Some((prefix, name)) = tool.split_at_checked(PREFIX.len()) else {
            return false;
        };
        if !prefix.eq_ignore_ascii_case(PREFIX) || name.is_empty() {
            return false;
        }
        let resource = |part: &str| format!("{SCREEN}toolbar.{tool}.{part}");
        let commands = self.resources.claim(&resource("commands")).cloned();
        let label = self
            .resources
            .value(&resource("label"))
            .filter(|label| !label.is_empty())
            .map(str::to_owned);
        let Some(label) = label else {
            report.note(
                self.resources.path(),
                line,
                Reason::Dropped,
                format!("the toolbar tool {tool} has no label, so Fluxbox leaves it off too"),
            );
            return true;
        };
        let section = ["taskbar", "buttons", name];
        self.set(
            &[section[0], section[1], section[2], "label"],
            Value::from(label),
        );
        if let Some(commands) = commands {
            // Fluxbox splits at colons, and passes over two together: only
            // a space between them leaves a mouse button with no command.
            let given = commands.value.split(':').filter(|part| !part.is_empty());
            for (place, command) in given.enumerate() {
                if command.trim().is_empty() {
                    continue;
                }
                let Some(mouse) = MOUSE_BUTTONS.get(place) else {
                    report.note(
                        self.resources.path(),
                        commands.line,
                        Reason::Dropped,
                        format!("{tool}'s command for mouse button {}", place + 1),
                    );
                    continue;
                };
                if let Some(value) = self.click_command(command, commands.line, report) {
                    self.set(
                        &[section[0], section[1], section[2], "clicks", mouse],
                        value,
                    );
                }
            }
        }
        widgets.push(format!("button:{name}"));
        true
    }

    /// Returns `command`, on line `line`, as a button's click takes it.
    ///
    /// An action, or a list of them; none, noted in `report`, if it cannot be.
    fn click_command(&self, command: &str, line: usize, report: &mut Report) -> Option<Value> {
        /// Returns whether `value` is actions alone.
        fn is_actions(value: &Value) -> bool {
            value.is_str()
                || value
                    .as_array()
                    .is_some_and(|parts| parts.iter().all(is_actions))
        }

        let translated = match FluxboxCommand(command).to_vaht() {
            Ok(translated) => translated,
            Err(Untranslated { reason, detail }) => {
                report.note(self.resources.path(), line, reason, detail);
                return None;
            }
        };
        for (reason, detail) in translated.losses {
            report.note(self.resources.path(), line, reason, detail);
        }
        if !is_actions(&translated.value) {
            report.note(
                self.resources.path(),
                line,
                Reason::NotYetInVaht,
                format!("a button's click runs actions, not `{}`", command.trim()),
            );
            return None;
        }
        Some(translated.value)
    }
}
