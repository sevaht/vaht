//! Starting the person's terminal, web browser and screen locker.

use crate::Compositor;
use crate::config::ProgramRole;
use crate::not_done::NotDone;
use crate::notifications::{Notification, NotificationKind};
use crate::program_finder::ProgramFinder;

impl Compositor {
    /// Starts the program for `role`: the one `[programs]` names, or the one
    /// vaht finds installed.
    ///
    /// When there is none, the person is told how to name one.
    ///
    /// # Errors
    ///
    /// Returns an error if there is none.
    pub(crate) fn start_program(&mut self, role: ProgramRole) -> Result<(), NotDone> {
        let choice = self.config.settings.programs.choice(role);
        let Some(found) = ProgramFinder::from_environment().find(role, choice) else {
            self.report_no_program(role);
            return Err(NotDone::NoProgram(role));
        };
        tracing::info!(
            role = role.description(),
            program = found.command_line,
            found = found.source.describe(role),
            "starting a program"
        );
        // What the person asked to start may bring a window of an already
        // running program forward, with this token.
        let token = self.launch_token();
        self.launcher.run_activating(&found.command_line, &token);
        Ok(())
    }

    /// Tells the person that no program was found for `role`, and how to name
    /// one.
    fn report_no_program(&mut self, role: ProgramRole) {
        let description = role.description();
        tracing::warn!(role = description, "no program found for the role");
        self.notify(Notification {
            kind: NotificationKind::Program,
            summary: format!("No {description} found"),
            body: format!(
                "Set {} in [programs] of settings.toml to the command line to run.",
                role.setting_name()
            ),
            level: None,
            shown_for: None,
            bounds: self.pointer_output_bounds(),
        });
    }
}
