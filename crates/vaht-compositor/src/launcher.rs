//! Starting programs, and reaping them when they exit (03 §2).
//!
//! [`Launcher`] is the only place vaht starts processes. Each command line
//! runs as `sh -c '<command line>'`, and vaht's dialogs in one `vaht-dialog
//! serve`, kept running and sent a line (`run`, `title --window 7`) for each
//! dialog to show, so a dialog shows without GTK starting first; if that
//! cannot be had, a dialog runs as `vaht-dialog <name>` alone. Each program
//! runs:
//! - in a process group of its own, so a signal meant for vaht's group
//!   does not reach it;
//! - with no signals blocked, and SIGPIPE back at its default action. vaht
//!   blocks the signals it reads as events and ignores SIGPIPE (Rust does),
//!   and a new program inherits both; the standard library's `Command`
//!   resets neither, which a test found: programs started from vaht could
//!   not be stopped with SIGTERM. `posix_spawn` sets both safely.
//! - with no input, and its output discarded; a dialog's errors are read
//!   from a pipe instead and logged, since nothing else would show them, and
//!   the dialogs' program reads what to show from a pipe of vaht's.
//!
//! Every program is kept, and counted, until it has exited and been reaped:
//! vaht is told of exits by SIGCHLD (see `signals`), so no zombie outlives
//! its program.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::io::Read as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::spawn::{PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags, posix_spawn};
use nix::sys::signal::{SigSet, Signal, kill};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;

use calloop::generic::Generic;
use calloop::{Interest, LoopHandle, Mode, PostAction};

use crate::event_source::EventSource;
use crate::resources::{ResourceKind, ResourceLedger, Tracked};
use crate::session_environment::TOOLKIT_DEFAULTS;
use crate::{Compositor, WindowId};

/// The program that is each of vaht's windows, as the name it is run by says.
///
/// The names are `vaht-settings`, `vaht-outputs`, `vaht-bindings`,
/// `vaht-rules`, `vaht-menus` and `vaht-dialog`, installed beside vaht.
const GUI_PROGRAM: &str = "vaht-gui";

/// The desktop's name, as `XDG_CURRENT_DESKTOP`, `XDG_SESSION_DESKTOP`
/// and the session file's `DesktopNames` give it.
pub(crate) const DESKTOP_NAME: &str = "vaht";

/// The Global settings window's program, which is also its window's app id.
pub(crate) const SETTINGS_PROGRAM: &str = "vaht-settings";

/// The Output settings window's program, which is also its window's app id.
pub(crate) const OUTPUTS_PROGRAM: &str = "vaht-outputs";

/// The Bindings window's program, and its window's app id.
pub(crate) const BINDINGS_PROGRAM: &str = "vaht-bindings";

/// The Window rules window's program, and its window's app id.
pub(crate) const RULES_PROGRAM: &str = "vaht-rules";

/// The Menus window's program, and its window's app id.
pub(crate) const MENUS_PROGRAM: &str = "vaht-menus";

/// The program showing vaht's dialogs.
const DIALOG_PROGRAM: &str = "vaht-dialog";

/// The application id of the run dialog's window.
pub(crate) const RUN_DIALOG_APP_ID: &str = "vaht-run";

/// The application id of the command dialog's window.
pub(crate) const COMMAND_DIALOG_APP_ID: &str = "vaht-command";

/// The application id of the title dialog's window.
pub(crate) const TITLE_DIALOG_APP_ID: &str = "vaht-title";

/// Starts programs and reaps them.
#[derive(Debug)]
pub(crate) struct Launcher {
    /// The programs started that have not been reaped yet.
    running: Vec<(Pid, Tracked)>,
    /// Which of them are vaht's own dialogs, which may always run commands
    /// over IPC.
    dialogs: Vec<Pid>,
    /// The windows of vaht's own programs that show once at a time, started
    /// and not gone yet, by program.
    ///
    /// They are the settings and Outputs windows.
    windows: BTreeMap<&'static str, Pid>,
    /// The error output of dialogs still writing it, by process.
    error_outputs: BTreeMap<i32, EventSource<Compositor>>,
    /// Dialogs whose error output ended during the last dispatch: their
    /// sources go after it, never from inside their own callback.
    ended_outputs: Vec<i32>,
    /// Registers the error outputs' sources.
    loop_handle: LoopHandle<'static, Compositor>,
    /// Variables set for every program, on top of vaht's own environment:
    /// `WAYLAND_DISPLAY`, `VAHT_SOCKET`, and whatever `set-environment`
    /// set.
    environment: BTreeMap<OsString, OsString>,
    /// Variables vaht's own environment has that programs do not get
    /// (`DISPLAY`, once Xwayland is turned off).
    removed: BTreeSet<OsString>,
    /// vaht's own program, which shows its dialogs.
    executable: PathBuf,
    /// The dialogs' program, kept running to show each dialog asked of it,
    /// once started.
    dialog_server: Option<DialogServer>,
    /// The program that asks for passwords, while it runs.
    password_prompt: Option<PasswordPrompt>,
    /// Counts running programs.
    ledger: ResourceLedger,
}

/// The program that asks for passwords, as it runs.
#[derive(Debug)]
struct PasswordPrompt {
    /// Where it is installed.
    program: PathBuf,
    /// Its process.
    pid: Pid,
    /// Whether it was told to stop, to be started again once it has.
    is_restarting: bool,
}

/// The program showing vaht's dialogs (`vaht-dialog serve`), and where it is
/// told which to show.
#[derive(Debug)]
struct DialogServer {
    /// Its process.
    pid: Pid,
    /// The pipe it reads a line of from for each dialog; writing never waits.
    requests: std::io::PipeWriter,
}

/// Where a program's input, output and errors go: a pipe vaht reads or
/// writes, or nowhere.
#[derive(Debug, Clone, Copy, Default)]
struct Streams<'fd> {
    /// Its standard input's.
    input: Option<&'fd std::os::fd::OwnedFd>,
    /// Its standard output's.
    output: Option<&'fd std::os::fd::OwnedFd>,
    /// Its error output's.
    errors: Option<&'fd std::os::fd::OwnedFd>,
    /// The activation token it is given (`XDG_ACTIVATION_TOKEN`), so a
    /// window it asks to be brought forward is.
    activation_token: Option<&'fd str>,
}

impl Launcher {
    /// The shell that runs command lines.
    const SHELL: &str = "/bin/sh";

    /// Creates a launcher whose programs connect to `socket_name`, and whose
    /// dialogs are shown by `executable`.
    ///
    /// Their errors are read on `loop_handle`'s loop.
    pub(crate) fn new(
        socket_name: OsString,
        executable: PathBuf,
        loop_handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
    ) -> Self {
        Self {
            running: Vec::new(),
            dialogs: Vec::new(),
            windows: BTreeMap::new(),
            error_outputs: BTreeMap::new(),
            ended_outputs: Vec::new(),
            loop_handle: loop_handle.clone(),
            removed: BTreeSet::new(),
            dialog_server: None,
            password_prompt: None,
            environment: BTreeMap::from([
                (OsString::from("WAYLAND_DISPLAY"), socket_name),
                // Portals and toolkits choose by these: vaht's own
                // vaht-portals.conf, and Wayland rather than X11.
                (
                    OsString::from("XDG_CURRENT_DESKTOP"),
                    OsString::from(DESKTOP_NAME),
                ),
                (
                    OsString::from("XDG_SESSION_DESKTOP"),
                    OsString::from(DESKTOP_NAME),
                ),
                (
                    OsString::from("XDG_SESSION_TYPE"),
                    OsString::from("wayland"),
                ),
            ]),
            executable,
            ledger: ledger.clone(),
        }
        .with_toolkit_defaults()
    }

    /// Returns the launcher with toolkits told to prefer Wayland, where
    /// vaht's own environment does not say otherwise.
    fn with_toolkit_defaults(mut self) -> Self {
        for (name, value) in TOOLKIT_DEFAULTS {
            if std::env::var_os(name).is_none() {
                self.environment
                    .insert(OsString::from(name), OsString::from(value));
            }
        }
        self
    }

    /// Returns whether the programs vaht starts find `name` set.
    pub(crate) fn is_set(&self, name: &str) -> bool {
        !self.removed.contains(OsStr::new(name))
            && (self.environment.contains_key(OsStr::new(name)) || std::env::var_os(name).is_some())
    }

    /// Starts `command_line` with the shell.
    pub(crate) fn run(&mut self, command_line: &str) {
        let arguments = ["sh", "-c", command_line].map(OsStr::new);
        if let Err(error) = self.start(
            Path::new(Self::SHELL),
            &arguments,
            command_line,
            Streams::default(),
        ) {
            Self::warn_not_started(&error, command_line);
        }
    }

    /// Starts `command_line` with the shell, given the activation token `token`
    /// in `XDG_ACTIVATION_TOKEN`.
    ///
    /// It is what the user asked for with a key or a menu item, so a window
    /// its program asks to be brought forward is (a second instance starting
    /// only to raise the first).
    pub(crate) fn run_activating(&mut self, command_line: &str, token: &str) {
        let arguments = ["sh", "-c", command_line].map(OsStr::new);
        let streams = Streams {
            activation_token: Some(token),
            ..Streams::default()
        };
        if let Err(error) = self.start(Path::new(Self::SHELL), &arguments, command_line, streams) {
            Self::warn_not_started(&error, command_line);
        }
    }

    /// Starts `first` with the shell, and each of `then` once it is done.
    ///
    /// The autostart programs follow the activation environment's update this
    /// way.
    ///
    /// Services they start must find the session.
    pub(crate) fn run_in_order(&mut self, first: &str, then: &[String]) {
        let script = format!("{first}\nfor line do sh -c \"$line\" & done");
        let arguments: Vec<&OsStr> = ["sh", "-c", &script, "sh"]
            .into_iter()
            .chain(then.iter().map(String::as_str))
            .map(OsStr::new)
            .collect();
        if let Err(error) = self.start(
            Path::new(Self::SHELL),
            &arguments,
            first,
            Streams::default(),
        ) {
            Self::warn_not_started(&error, first);
        }
    }

    /// Starts `command_line` with the shell, its output going to the pipe
    /// returned, for vaht to read (a pipe menu's command).
    ///
    /// # Errors
    ///
    /// Returns why it could not be started.
    pub(crate) fn run_reading(&mut self, command_line: &str) -> Result<File, SpawnError> {
        let (reader, writer) = std::io::pipe().map_err(SpawnError::Pipe)?;
        // vaht's end of the writing side closes on return, so the pipe ends
        // when the program does.
        let writer = std::os::fd::OwnedFd::from(writer);
        let arguments = ["sh", "-c", command_line].map(OsStr::new);
        let streams = Streams {
            output: Some(&writer),
            ..Streams::default()
        };
        self.start(Path::new(Self::SHELL), &arguments, command_line, streams)?;
        Ok(File::from(std::os::fd::OwnedFd::from(reader)))
    }

    /// Starts `command_line` with the shell, given `argument` as its
    /// first argument (`$1`), as hooks are.
    pub(crate) fn run_hook(&mut self, command_line: &str, argument: &str) {
        let script = format!("{command_line} \"$1\"");
        let arguments = ["sh", "-c", &script, "sh", argument].map(OsStr::new);
        if let Err(error) = self.start(
            Path::new(Self::SHELL),
            &arguments,
            command_line,
            Streams::default(),
        ) {
            Self::warn_not_started(&error, command_line);
        }
    }

    /// Returns whether the process `pid` is one of vaht's dialogs, still
    /// running.
    pub(crate) fn is_dialog(&self, pid: Pid) -> bool {
        self.dialogs.contains(&pid)
    }

    /// Drops the sources of the error outputs that ended.
    pub(crate) fn release_ended_outputs(&mut self) {
        for pid in self.ended_outputs.drain(..) {
            self.error_outputs.remove(&pid);
        }
    }

    /// Shows vaht's dialog `name` (`vaht-dialog <name>`): the `vaht-dialog`
    /// program installed beside vaht.
    pub(crate) fn show_dialog(&mut self, name: &str) {
        self.start_dialog(name, None);
    }

    /// Shows vaht's dialog `name` for `window` (`vaht-dialog <name> --window
    /// <id>`).
    pub(crate) fn show_window_dialog(&mut self, name: &str, window: WindowId) {
        self.start_dialog(name, Some(window));
    }

    /// Returns the command line of the dialog `name`, for `window`, if it is
    /// about one.
    fn dialog_arguments(name: &str, window: Option<WindowId>) -> Vec<OsString> {
        let mut arguments = vec![OsString::from(DIALOG_PROGRAM), OsString::from(name)];
        if let Some(window) = window {
            arguments.push(OsString::from("--window"));
            arguments.push(OsString::from(window.get().to_string()));
        }
        arguments
    }

    /// Shows the dialog `name`, for `window` if it is about one: by the
    /// dialogs' program, started first if it is not running, else by
    /// `vaht-dialog <name>` alone.
    fn start_dialog(&mut self, name: &str, window: Option<WindowId>) {
        let arguments = Self::dialog_arguments(name, window);
        let mut request = arguments[1..].join(OsStr::new(" ")).into_vec();
        request.push(b'\n');
        if self.ask_dialog_server(&request) {
            return;
        }
        let executable = Self::window_executable(&self.executable, DIALOG_PROGRAM);
        let arguments: Vec<&OsStr> = arguments.iter().map(OsString::as_os_str).collect();
        self.start_helper(&executable, &arguments, name);
    }

    /// Starts the dialogs' program, unless it runs, so the first dialog
    /// asked for shows at once too.
    pub(crate) fn warm_dialogs(&mut self) {
        if !self.is_dialog_server_running() {
            self.dialog_server = self.start_dialog_server();
        }
    }

    /// Returns whether the dialogs' program was started and has not exited.
    fn is_dialog_server_running(&self) -> bool {
        self.dialog_server
            .as_ref()
            .is_some_and(|server| self.dialogs.contains(&server.pid))
    }

    /// Sends the dialogs' program `request`, a line naming a dialog,
    /// starting it first if it does not run.
    ///
    /// Returns whether it was sent.
    fn ask_dialog_server(&mut self, request: &[u8]) -> bool {
        use std::io::Write as _;
        self.warm_dialogs();
        let Some(server) = &mut self.dialog_server else {
            return false;
        };
        // A line is far smaller than a pipe holds: a write that would wait
        // means the program no longer reads, and is no server.
        match server.requests.write_all(request) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, pid = %server.pid, "the dialogs' program is not answering");
                self.dialog_server = None;
                false
            }
        }
    }

    /// Starts `vaht-dialog serve`, reading the dialogs to show from a pipe.
    fn start_dialog_server(&mut self) -> Option<DialogServer> {
        let (reader, requests) = std::io::pipe()
            .inspect_err(|error| tracing::warn!(%error, "no pipe for the dialogs' program"))
            .ok()?;
        if let Err(error) = fcntl(&requests, FcntlArg::F_SETFL(OFlag::O_NONBLOCK)) {
            tracing::warn!(%error, "the dialogs' pipe could hold vaht up: not used");
            return None;
        }
        // vaht's end of the reading side closes on return, so the program
        // alone reads it.
        let reader = std::os::fd::OwnedFd::from(reader);
        let executable = Self::window_executable(&self.executable, DIALOG_PROGRAM);
        let arguments = [DIALOG_PROGRAM, "serve"].map(OsStr::new);
        let pid = self.start_logged(
            &executable,
            &arguments,
            ("the dialogs", "dialogs"),
            Some(&reader),
        )?;
        self.dialogs.push(pid);
        Some(DialogServer { pid, requests })
    }

    /// Returns what to run to show the window `program`, beside `vaht`.
    ///
    /// Its link to `vaht-gui` when installed, which gives the process the
    /// window's name; else `vaht-gui` itself (a build that has no links), which
    /// names its process the same once it runs.
    fn window_executable(vaht: &Path, program: &str) -> PathBuf {
        let link = vaht.with_file_name(program);
        if link.exists() {
            link
        } else {
            vaht.with_file_name(GUI_PROGRAM)
        }
    }

    /// Shows the Global settings window.
    ///
    /// The `vaht-settings` program installed beside vaht, which edits the
    /// configuration through vaht's IPC (and is trusted to, as the dialogs
    /// are).
    ///
    /// Nothing starts while the last one still runs: its window is brought
    /// forward by whoever asks, once it has one.
    pub(crate) fn show_settings(&mut self) {
        self.show_once(SETTINGS_PROGRAM, "settings");
    }

    /// Shows the Output settings window: the `vaht-outputs` program installed
    /// beside vaht, trusted as the Global settings window is.
    ///
    /// Nothing starts while the last one still runs, as with the settings
    /// window.
    pub(crate) fn show_outputs_window(&mut self) {
        self.show_once(OUTPUTS_PROGRAM, "output-settings");
    }

    /// Shows the Bindings window: the `vaht-bindings` program installed
    /// beside vaht, trusted as the Global settings window is.
    pub(crate) fn show_bindings_window(&mut self) {
        self.show_once(BINDINGS_PROGRAM, "bindings-settings");
    }

    /// Shows the Window rules window: the `vaht-rules` program installed
    /// beside vaht, trusted as the Global settings window is.
    pub(crate) fn show_rules_window(&mut self) {
        self.show_once(RULES_PROGRAM, "rule-settings");
    }

    /// Shows the Menus window: the `vaht-menus` program installed beside
    /// vaht, trusted as the Global settings window is.
    pub(crate) fn show_menus_window(&mut self) {
        self.show_once(MENUS_PROGRAM, "menu-settings");
    }

    /// Starts `program`, installed beside vaht and called `name` in the
    /// log, unless it was started and still runs.
    fn show_once(&mut self, program: &'static str, name: &str) {
        if self
            .windows
            .get(program)
            .is_some_and(|pid| self.dialogs.contains(pid))
        {
            return;
        }
        let executable = Self::window_executable(&self.executable, program);
        if let Some(pid) = self.start_helper(&executable, &[OsStr::new(program)], name) {
            self.windows.insert(program, pid);
        }
    }

    /// Sets the audio sink the output profile `profile` prefers, with the
    /// `vaht-audio` installed beside vaht, reading the configuration in
    /// `configuration`.
    pub(crate) fn set_profile_audio(&mut self, profile: &str, configuration: &Path) {
        let executable = self.executable.with_file_name("vaht-audio");
        let arguments = [
            OsStr::new("vaht-audio"),
            OsStr::new("--config-directory"),
            configuration.as_os_str(),
            OsStr::new("for-profile"),
            OsStr::new(profile),
        ];
        // Its process is not trusted with anything: it asks vaht nothing.
        self.start_logged(
            &executable,
            &arguments,
            ("the profile's audio", "audio"),
            None,
        );
    }

    /// Starts `executable` as one of vaht's own windows called `name`.
    ///
    /// Its errors are logged, and its process is trusted with IPC commands.
    fn start_helper(&mut self, executable: &Path, arguments: &[&OsStr], name: &str) -> Option<Pid> {
        let what = format!("the {name} window");
        let pid = self.start_logged(executable, arguments, (&what, name), None)?;
        self.dialogs.push(pid);
        Some(pid)
    }

    /// Starts `executable`, described as `what`, and returns its process, if
    /// it started; its standard input is `input`, if given.
    ///
    /// What it writes to its errors is logged as from `name`.
    fn start_logged(
        &mut self,
        executable: &Path,
        arguments: &[&OsStr],
        (what, name): (&str, &str),
        input: Option<&std::os::fd::OwnedFd>,
    ) -> Option<Pid> {
        let started = std::io::pipe()
            .map_err(SpawnError::Pipe)
            .and_then(|(reader, writer)| {
                // vaht's end of the writing side closes once the program has
                // its own, so the pipe ends when the program does.
                let writer = std::os::fd::OwnedFd::from(writer);
                let streams = Streams {
                    input,
                    errors: Some(&writer),
                    ..Streams::default()
                };
                let pid = self.start(executable, arguments, what, streams)?;
                Ok((pid, reader))
            });
        match started {
            Ok((pid, reader)) => {
                self.read_errors(pid, reader, name.to_owned());
                Some(pid)
            }
            Err(error) => {
                Self::warn_not_started(&error, what);
                None
            }
        }
    }

    /// Logs what the program `name`, process `pid`, writes to `reader`, a
    /// line at a time, until it closes it.
    fn read_errors(&mut self, pid: Pid, reader: std::io::PipeReader, name: String) {
        let reader = File::from(std::os::fd::OwnedFd::from(reader));
        let mut pending = Vec::new();
        let source = Generic::new(reader, Interest::READ, Mode::Level);
        let key = pid.as_raw();
        let inserted = EventSource::insert(
            &self.loop_handle,
            &self.ledger,
            source,
            move |_, reader, compositor| {
                let mut chunk = [0; 1024];
                let read = (&mut &**reader).read(&mut chunk);
                let is_ended = match read {
                    Ok(0) | Err(_) => true,
                    Ok(count) => {
                        pending.extend_from_slice(&chunk[..count]);
                        false
                    }
                };
                while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = pending.drain(..=end).collect();
                    let line = String::from_utf8_lossy(&line);
                    tracing::warn!(program = name, "{}", line.trim_end());
                }
                if !is_ended {
                    return Ok(PostAction::Continue);
                }
                if !pending.is_empty() {
                    tracing::warn!(program = name, "{}", String::from_utf8_lossy(&pending));
                }
                compositor.launcher.ended_outputs.push(key);
                Ok(PostAction::Remove)
            },
        );
        match inserted {
            Ok(source) => {
                self.error_outputs.insert(key, source);
            }
            Err(error) => tracing::warn!(
                error = &error.error as &dyn std::error::Error,
                "a dialog's errors cannot be read"
            ),
        }
    }

    /// Logs that the program `what` could not be started, and why.
    fn warn_not_started(error: &SpawnError, what: &str) {
        tracing::warn!(
            error = error as &dyn std::error::Error,
            what,
            "could not start a program"
        );
    }

    /// Sets `name` to `value` for every program started from now on.
    pub(crate) fn set_environment(&mut self, name: String, value: String) {
        self.removed.remove(OsStr::new(&name));
        self.environment.insert(name.into(), value.into());
    }

    /// Takes `name` out of the environment of every program started from now
    /// on.
    ///
    /// It does so whether vaht's own environment or `set-environment` set it.
    pub(crate) fn unset_environment(&mut self, name: &str) {
        self.environment.remove(OsStr::new(name));
        self.removed.insert(OsString::from(name));
    }

    /// Starts `program`, which asks for passwords for as long as the session
    /// runs.
    pub(crate) fn start_password_prompt(&mut self, program: PathBuf) {
        let arguments = [program.as_os_str()];
        match self.start(
            &program,
            &arguments,
            "the password prompt",
            Streams::default(),
        ) {
            Ok(pid) => {
                self.password_prompt = Some(PasswordPrompt {
                    program,
                    pid,
                    is_restarting: false,
                });
            }
            Err(error) => Self::warn_not_started(&error, "the password prompt"),
        }
    }

    /// Restarts the program that asks for passwords, if it runs: it is told
    /// to stop, and started again once it is reaped.
    pub(crate) fn restart_password_prompt(&mut self) {
        let Some(prompt) = &mut self.password_prompt else {
            return;
        };
        // Not yet reaped, so the number is still this program's.
        match kill(prompt.pid, Signal::SIGTERM) {
            Ok(()) => prompt.is_restarting = true,
            Err(error) => tracing::warn!(
                %error,
                "the password prompt keeps its colors: it could not be stopped"
            ),
        }
    }

    /// Follows the password prompt having ended, if it has: one that is
    /// restarting is started again.
    fn follow_password_prompt(&mut self) {
        let has_ended =
            |prompt: &mut PasswordPrompt| !self.running.iter().any(|(pid, _)| *pid == prompt.pid);
        if let Some(prompt) = self.password_prompt.take_if(has_ended)
            && prompt.is_restarting
        {
            tracing::info!("the password prompt is restarted");
            self.start_password_prompt(prompt.program);
        }
    }

    /// Reaps every program that has exited, and starts the password prompt
    /// again if it was to be.
    pub(crate) fn reap(&mut self) {
        let dialogs = &mut self.dialogs;
        self.running
            .retain(|(pid, _)| match waitpid(*pid, Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) => true,
                Ok(status) => {
                    tracing::debug!(%pid, ?status, "program exited");
                    // Stopped and continued programs are still running.
                    let is_gone =
                        matches!(status, WaitStatus::Exited(..) | WaitStatus::Signaled(..));
                    if is_gone {
                        dialogs.retain(|dialog| dialog != pid);
                    }
                    !is_gone
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        %pid,
                        "could not check on a program; no longer tracking it"
                    );
                    dialogs.retain(|dialog| dialog != pid);
                    false
                }
            });
        self.follow_password_prompt();
    }

    /// Starts `program` with `arguments` (its own name first), keeping it
    /// until it is reaped.
    ///
    /// Its errors go to `errors` if given.
    ///
    /// `what` names it in the log.
    fn start(
        &mut self,
        program: &Path,
        arguments: &[&OsStr],
        what: &str,
        streams: Streams<'_>,
    ) -> Result<Pid, SpawnError> {
        let pid = self.spawn(program, arguments, streams)?;
        tracing::debug!(%pid, what, "program started");
        self.running
            .push((pid, self.ledger.track(ResourceKind::Program)));
        Ok(pid)
    }

    /// Starts `program` with `arguments` as described in the module
    /// documentation; its error output goes to `errors` if given.
    fn spawn(
        &self,
        program: &Path,
        arguments: &[&OsStr],
        streams: Streams<'_>,
    ) -> Result<Pid, SpawnError> {
        let arguments = arguments
            .iter()
            .map(|argument| CString::new(argument.as_bytes()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(SpawnError::Nul)?;
        let mut attributes = PosixSpawnAttr::init().map_err(SpawnError::Prepare)?;
        attributes
            .set_flags(
                PosixSpawnFlags::POSIX_SPAWN_SETPGROUP
                    | PosixSpawnFlags::POSIX_SPAWN_SETSIGMASK
                    | PosixSpawnFlags::POSIX_SPAWN_SETSIGDEF,
            )
            .map_err(SpawnError::Prepare)?;
        attributes
            .set_pgroup(Pid::from_raw(0))
            .map_err(SpawnError::Prepare)?;
        attributes
            .set_sigmask(&SigSet::empty())
            .map_err(SpawnError::Prepare)?;
        // Every signal to its default handling, not only the ones vaht itself
        // ignores (SIGPIPE): a signal ignored by whatever started vaht (a
        // build, a script, a shell without job control ignores SIGTSTP,
        // SIGTTIN and SIGTTOU) would otherwise stay ignored in every program.
        // SIGKILL and SIGSTOP cannot be changed, so they are left out.
        let mut defaults = SigSet::all();
        defaults.remove(Signal::SIGKILL);
        defaults.remove(Signal::SIGSTOP);
        attributes
            .set_sigdefault(&defaults)
            .map_err(SpawnError::Prepare)?;
        // Input and output go to /dev/null: dup2 onto 0, 1 and 2 in the
        // child. vaht's own descriptor is closed on exec, and here on return.
        let null = File::options()
            .read(true)
            .write(true)
            .open("/dev/null")
            .map_err(SpawnError::OpenNull)?;
        let mut file_actions = PosixSpawnFileActions::init().map_err(SpawnError::Prepare)?;
        for standard in 0..=2 {
            let target = match (standard, streams.input, streams.output, streams.errors) {
                (0, Some(input), _, _) => input.as_raw_fd(),
                (1, _, Some(output), _) => output.as_raw_fd(),
                (2, _, _, Some(errors)) => errors.as_raw_fd(),
                _ => null.as_raw_fd(),
            };
            file_actions
                .add_dup2(target, standard)
                .map_err(SpawnError::Prepare)?;
        }
        posix_spawn(
            program,
            &file_actions,
            &attributes,
            &arguments,
            &self.environment_block(streams.activation_token),
        )
        .map_err(SpawnError::Spawn)
    }

    /// Returns vaht's environment with this launcher's variables set, as
    /// `NAME=value` strings.
    fn environment_block(&self, activation_token: Option<&str>) -> Vec<CString> {
        let mut variables: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
        variables.extend(self.environment.clone());
        variables.retain(|name, _| !self.removed.contains(name));
        match activation_token {
            Some(token) => {
                variables.insert(
                    OsString::from("XDG_ACTIVATION_TOKEN"),
                    OsString::from(token),
                );
            }
            // A token of vaht's own environment is not one for this program.
            None => {
                variables.remove(OsStr::new("XDG_ACTIVATION_TOKEN"));
            }
        }
        variables
            .iter()
            .filter_map(|(name, value)| {
                let mut entry = name.as_bytes().to_vec();
                entry.push(b'=');
                entry.extend_from_slice(OsStr::as_bytes(value));
                // The environment cannot hold NUL; set-environment could.
                CString::new(entry).ok()
            })
            .collect()
    }
}

/// Why a program could not be started.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SpawnError {
    /// An argument contains a NUL character.
    #[error("an argument contains a NUL character")]
    Nul(#[source] std::ffi::NulError),
    /// The spawn attributes could not be set up.
    #[error("could not prepare to start the program")]
    Prepare(#[source] nix::Error),
    /// No pipe could be made for a dialog's errors.
    #[error("could not make a pipe for the program's errors")]
    Pipe(#[source] std::io::Error),
    /// `/dev/null` could not be opened for the program's input and output.
    #[error("could not open /dev/null")]
    OpenNull(#[source] std::io::Error),
    /// The program could not be started.
    #[error("could not start the program")]
    Spawn(#[source] nix::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_run_by_its_own_name_when_installed_and_by_vaht_gui_otherwise() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let vaht = directory.path().join("vaht");
        assert_eq!(
            Launcher::window_executable(&vaht, "vaht-outputs"),
            directory.path().join("vaht-gui"),
            "no link: a build"
        );
        std::fs::write(directory.path().join("vaht-gui"), "").expect("a program");
        std::os::unix::fs::symlink("vaht-gui", directory.path().join("vaht-outputs"))
            .expect("a link");
        assert_eq!(
            Launcher::window_executable(&vaht, "vaht-outputs"),
            directory.path().join("vaht-outputs"),
            "its link"
        );
        assert_eq!(
            Launcher::window_executable(&vaht, "vaht-settings"),
            directory.path().join("vaht-gui"),
            "another window's link is not there"
        );
    }

    #[test]
    fn a_restarted_password_prompt_starts_again_once_it_has_stopped() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let program = directory.path().join("prompt");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 60\n").expect("a program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("made executable");
        let event_loop = calloop::EventLoop::<Compositor>::try_new()
            .expect("the system has an epoll descriptor to spare");
        let mut launcher = Launcher::new(
            OsString::from("none"),
            PathBuf::from("none"),
            &event_loop.handle(),
            &ResourceLedger::new(),
        );
        let runs = |launcher: &Launcher| launcher.password_prompt.as_ref().map(|prompt| prompt.pid);
        launcher.restart_password_prompt();
        assert_eq!(runs(&launcher), None, "one that does not run stays so");

        launcher.start_password_prompt(program);
        let first = runs(&launcher).expect("it was started");
        launcher.restart_password_prompt();
        wait_until_ended(first);
        launcher.reap();
        let second = runs(&launcher).expect("it was started again");
        assert_ne!(first, second);

        kill(second, Signal::SIGTERM).expect("it runs");
        wait_until_ended(second);
        launcher.reap();
        assert_eq!(runs(&launcher), None, "one that ends on its own stays so");
    }

    /// Waits until the process `pid` has ended, leaving it to be reaped.
    fn wait_until_ended(pid: Pid) {
        use nix::sys::wait::{Id, waitid};
        waitid(Id::Pid(pid), WaitPidFlag::WEXITED | WaitPidFlag::WNOWAIT)
            .expect("the process is the test's");
    }
}
