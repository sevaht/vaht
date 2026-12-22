//! Starting the person's terminal, web browser and screen locker.

use crate::Compositor;
use crate::config::ProgramRole;
use crate::notifications::{Notification, NotificationKind};
use crate::program_finder::ProgramFinder;

impl Compositor {
    /// Starts the program for `role`: the one `[programs]` names, or the one
    /// vaht finds installed.
    ///
    /// When there is none, the person is told how to name one.
    pub(crate) fn start_program(&mut self, role: ProgramRole) {
        let choice = self.config.settings.programs.choice(role);
        let Some(command_line) = ProgramFinder::from_environment().command_line(role, choice)
        else {
            self.report_no_program(role);
            return;
        };
        // What the person asked to start may bring a window of an already
        // running program forward, with this token.
        let token = self.launch_token();
        self.launcher.run_activating(&command_line, &token);
    }

    /// Tells the person that no program was found for `role`, and what to
    /// install or write.
    fn report_no_program(&mut self, role: ProgramRole) {
        let description = role.description();
        tracing::warn!(role = description, "no program found for the role");
        self.notify(Notification {
            kind: NotificationKind::Program,
            summary: format!("No {description} found"),
            body: format!(
                "Install one of {}, or name one in settings.toml's [programs].",
                role.candidates().join(", ")
            ),
            level: None,
            shown_for: None,
            bounds: self.pointer_output_bounds(),
        });
    }
}
