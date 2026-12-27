//! Telling the session what vaht is running as (the activation environment),
//! and running the user's autostart script.

use std::io;

use super::{AUTOSTART_SCRIPT, Activation, Autostart, Compositor};
use crate::backend::Backend;
use crate::config::NotificationDaemonChoice;
use crate::program_finder::ProgramFinder;
use crate::session_environment;
use crate::session_environment::{LiveSessionSettings, SeatOwner};
use crate::xwayland::XwaylandServer;

impl Compositor {
    /// Returns whether vaht tells the activation environment of the
    /// session: when it runs the session, or the settings say always.
    pub(crate) fn exports_activation_environment(&self) -> bool {
        let seat = if matches!(self.backend, Backend::Drm(_)) {
            SeatOwner::Vaht
        } else {
            SeatOwner::Other
        };
        self.config
            .settings
            .session
            .update_activation_environment
            .applies(seat)
    }

    /// Makes what the session settings control follow a change of them, with vaht running.
    ///
    /// Xwayland starts or stops, its X resources load again, and the
    /// activation environment is told of the session or forgets it. `before`
    /// is what they were.
    pub(crate) fn follow_session_settings(&mut self, before: &LiveSessionSettings) {
        let now = LiveSessionSettings::of(&self.config.settings);
        if now.xwayland_enabled != before.xwayland_enabled {
            if now.xwayland_enabled {
                self.start_xwayland();
            } else {
                self.stop_xwayland();
            }
        } else if now.x_resources != before.x_resources
            && let Some(number) = self
                .xwayland
                .as_ref()
                .and_then(XwaylandServer::display_number)
        {
            self.load_x_resources(number);
        }
        if now.update_activation != before.update_activation {
            self.follow_activation_setting();
        }
    }

    /// Tells the activation environment of the session, or has it forget
    /// the session, as `[session] update_activation_environment` now says.
    pub(crate) fn follow_activation_setting(&mut self) {
        match (self.activation, self.exports_activation_environment()) {
            (Activation::Left, true) => {
                self.activation = Activation::Exported;
                self.tell_gtk_3_the_colors();
                self.update_activation_environment(false);
            }
            (Activation::Exported | Activation::SessionStarted, false) => {
                self.update_activation_environment(true);
                self.activation = Activation::Left;
            }
            (Activation::Left, false)
            | (Activation::Exported | Activation::SessionStarted, true) => {}
        }
    }

    /// Tells the D-Bus and systemd activation environment of the session,
    /// or empties it there (`is_clearing`), if vaht exports it.
    pub(crate) fn update_activation_environment(&mut self, is_clearing: bool) {
        if let Some(command) = self.activation_update(is_clearing) {
            self.launcher.run(&command);
        }
    }

    /// Returns `command`, updating the activation environment.
    ///
    /// The session target is started after it the first time (the session
    /// starting), or stopped before it when `is_clearing` (the session ending).
    /// While the autostart programs are held, so is the target: started with
    /// them, it is up before they run, and its services find `DISPLAY`.
    pub(crate) fn with_session_target(&mut self, command: String, is_clearing: bool) -> String {
        match (self.activation, is_clearing) {
            (Activation::SessionStarted, true) => {
                self.activation = Activation::Exported;
                session_environment::ending_command(&command)
            }
            (Activation::Exported, false) if self.autostart == Autostart::Started => {
                self.activation = Activation::SessionStarted;
                session_environment::starting_command(&command)
            }
            (Activation::Left | Activation::Exported, true)
            | (Activation::Left | Activation::Exported | Activation::SessionStarted, false) => {
                command
            }
        }
    }

    /// Returns the command that tells the activation environment of the
    /// session, or empties it there (`is_clearing`), if vaht exports it.
    pub(crate) fn activation_update(&mut self, is_clearing: bool) -> Option<String> {
        if self.activation == Activation::Left {
            return None;
        }
        let launcher = &self.launcher;
        let command =
            session_environment::update_command(is_clearing, |name| launcher.is_set(name));
        let command = self.with_session_target(command, is_clearing);
        tracing::info!(command, "activation environment updated");
        Some(command)
    }

    /// Tells the activation environment of the session, then runs the
    /// autostart programs, which may need the services it starts.
    pub(crate) fn run_autostart(&mut self) {
        self.autostart = Autostart::Started;
        let update = self.activation_update(false);
        self.start_password_prompt();
        let mut autostart = self.session_start_commands();
        autostart.extend(self.autostart_command());
        if let Some(command) = update {
            self.launcher.run_in_order(&command, &autostart);
        } else {
            for command_line in &autostart {
                self.launcher.run(command_line);
            }
        }
    }

    /// Starts the program that asks for passwords, if it is installed and
    /// vaht runs the session.
    ///
    /// It needs no service of the session, so it waits for none.
    fn start_password_prompt(&mut self) {
        if self.exports_activation_environment()
            && let Some(program) = ProgramFinder::from_environment().password_prompt()
        {
            self.launcher.start_password_prompt(program);
        }
    }

    /// Returns the command lines of what vaht starts before the `autostart`
    /// script: the media keys' helper, if it is installed, and the
    /// notification daemon the settings choose.
    ///
    /// They belong to the session vaht runs, as the activation environment
    /// does: nothing starts in one it is nested in. They come first, so the
    /// script finds them running.
    fn session_start_commands(&self) -> Vec<String> {
        if !self.exports_activation_environment() {
            return Vec::new();
        }
        let finder = ProgramFinder::from_environment();
        let mut commands: Vec<String> = finder.player_follower_command().into_iter().collect();
        let choice = &self.config.settings.programs.notifications;
        match finder.notification_daemon_command(choice) {
            Some(command) => commands.push(command),
            None if *choice == NotificationDaemonChoice::Auto => tracing::info!(
                "mako is not installed, so vaht starts no notification daemon; the bus starts \
                 an installed one when the first notification is sent"
            ),
            None => {}
        }
        commands
    }

    /// Returns the command line that runs the `autostart` script in the
    /// configuration directory, if there is one to run.
    ///
    /// The script is a program that starts what the session needs, such as
    /// services and tray programs.
    pub(crate) fn autostart_command(&self) -> Option<String> {
        use std::os::unix::fs::PermissionsExt as _;
        let path = self.config_state.source.directory().join(AUTOSTART_SCRIPT);
        let mode = match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => metadata.permissions().mode(),
            Ok(_) => {
                tracing::warn!(path = %path.display(), "the autostart script is not a file");
                return None;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %path.display(),
                    "the autostart script is unreadable"
                );
                return None;
            }
        };
        if mode & 0o111 == 0 {
            tracing::warn!(
                path = %path.display(),
                "the autostart script is not executable (chmod +x it); it was not run"
            );
            return None;
        }
        tracing::info!(path = %path.display(), "running the autostart script");
        Some(format!(
            "'{}'",
            path.to_string_lossy().replace('\'', "'\\''")
        ))
    }
}
