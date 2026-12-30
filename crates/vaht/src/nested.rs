//! `vaht nested`: a vaht in a window of its own, apart from the user's.
//!
//! It is for tutorials, demonstrations and trying a configuration out. All of
//! it is in a private directory ([`PrivatePlace`]) and an environment made for it
//! (`environment`); the session bus and vaht itself run until the window is
//! closed, the command given ends, or the launcher does ([`RunningProgram`]).

mod environment;

use std::ffi::{OsStr, OsString};
use std::io::{BufRead as _, BufReader};
use std::os::fd::AsFd as _;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus, Stdio};

use anyhow::Context as _;
use nix::sys::signal::Signal;
use vaht_compositor::{
    NESTED_SWAP_VARIABLES, READY_DISPLAY_FIELD, READY_VARIABLE, RequestedOutputs,
};
use vaht_leftovers::{PrivatePlace, RunningProgram, StopSignals, wait_for_any};

use self::environment::{Environment, HostEnvironment, socket_address};

/// What the names of nested vahts' private directories begin with.
const PLACE_KIND: &str = "vaht-nested";

/// Where a nested vaht shows its outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NestedView {
    /// In a window on the user's desktop.
    Window,
    /// Nowhere.
    Headless,
}

/// What becomes of a nested vaht when the command run in it has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterCommand {
    /// It ends too.
    End,
    /// It stays until its window is closed.
    Stay,
}

/// How to run a nested vaht.
#[derive(Debug, Clone)]
pub struct NestedOptions {
    /// Its configuration directory, which it reads and saves in; an empty one
    /// without.
    pub configuration: Option<PathBuf>,
    /// Its outputs.
    pub outputs: RequestedOutputs,
    /// Where it shows them.
    pub view: NestedView,
    /// What to run in it, with its arguments; nothing if empty.
    pub command: Vec<OsString>,
    /// What follows once that has ended.
    pub after_command: AfterCommand,
}

/// Why the launcher is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// A signal asked it to stop.
    Stopped(Signal),
    /// The command ended so.
    Command(ExitStatus),
    /// The nested vaht ended so.
    Vaht(ExitStatus),
}

impl Ending {
    /// What a shell adds to the number of the signal that ended a program.
    const SIGNALED: i32 = 128;

    /// Returns what to exit with, as a shell would.
    fn exit_code(self) -> ExitCode {
        let code = match self {
            Self::Stopped(signal) => Self::SIGNALED + signal as i32,
            Self::Command(status) | Self::Vaht(status) => status
                .code()
                .or_else(|| status.signal().map(|signal| Self::SIGNALED + signal))
                .unwrap_or(1),
        };
        u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from)
    }
}

/// Runs a nested vaht as `options` say until it is done, and returns what to
/// exit with: what the command given ended with, if there was one.
///
/// To be called from the main thread, before there is any other.
#[must_use]
pub fn run(options: &NestedOptions) -> ExitCode {
    match try_run(options) {
        Ok(ending) => ending.exit_code(),
        Err(error) => {
            crate::terminal::report_error(&error);
            ExitCode::FAILURE
        }
    }
}

/// Does what [`run`] says.
///
/// # Errors
///
/// Returns an error if the nested vaht cannot start, or fails.
fn try_run(options: &NestedOptions) -> anyhow::Result<Ending> {
    let signals = StopSignals::block().context("could not block signals")?;
    let host = HostEnvironment::read().context("could not find this program")?;
    if options.view == NestedView::Window && !host.has_display() {
        anyhow::bail!(
            "there is no desktop to open a window on: neither WAYLAND_DISPLAY nor DISPLAY is set"
        );
    }
    let configuration = options
        .configuration
        .as_ref()
        .map(|directory| configuration_directory(directory))
        .transpose()?;
    let runtime = host
        .runtime_directory
        .as_deref()
        .context("XDG_RUNTIME_DIR is not set: there is nowhere to put its sockets")?;
    // Dropped in the opposite order: what runs in it ends before it goes.
    let place = PrivatePlace::make(runtime, PLACE_KIND)?;
    let configuration = configuration.unwrap_or_else(|| place.empty());
    let environment = Environment::new(&host, &place, &configuration);
    let session = NestedSession::start(options, &host, &place, &environment, &signals)?;
    match session {
        Started::Ready(session) => session.last(options, &signals),
        Started::Stopped(signal) => Ok(Ending::Stopped(signal)),
    }
}

/// Returns `directory` from the root, as the nested vaht runs elsewhere.
///
/// # Errors
///
/// Returns an error if there is no such directory.
fn configuration_directory(directory: &Path) -> anyhow::Result<PathBuf> {
    let found = directory
        .canonicalize()
        .with_context(|| format!("could not use the configuration in {}", directory.display()))?;
    anyhow::ensure!(
        found.is_dir(),
        "{} is not a directory: name the one the configuration is in",
        directory.display()
    );
    Ok(found)
}

/// What came of starting something and waiting until it is ready.
enum Started<T> {
    /// It is.
    Ready(T),
    /// A signal came first.
    Stopped(Signal),
}

/// A nested vaht that accepts clients, and its session bus.
struct NestedSession<'place> {
    /// The nested vaht.
    vaht: RunningProgram,
    /// Its session bus, which ends after it.
    _bus: RunningProgram,
    /// Where all of it is.
    place: &'place PrivatePlace,
    /// The environment of the programs shown on it.
    environment: Environment,
}

impl<'place> NestedSession<'place> {
    /// The file in the log directory that has what the nested vaht prints.
    const OUTPUT_FILE: &'static str = "output";

    /// The most bytes of the message that vaht is ready.
    const MESSAGE_SIZE: usize = 4096;

    /// Starts the bus and vaht as `options` say, in `environment`, and waits
    /// until vaht accepts clients.
    ///
    /// # Errors
    ///
    /// Returns an error if one cannot start.
    fn start(
        options: &NestedOptions,
        host: &HostEnvironment,
        place: &'place PrivatePlace,
        environment: &Environment,
        signals: &StopSignals,
    ) -> anyhow::Result<Started<Self>> {
        let bus = match Self::start_bus(place, environment, signals)? {
            Started::Ready(bus) => bus,
            Started::Stopped(signal) => return Ok(Started::Stopped(signal)),
        };
        let notified = place.path().join("ready");
        let ready = UnixDatagram::bind(&notified)
            .context("could not make the socket that tells when vaht is ready")?;
        // Installed, vaht has a right to run ahead of other programs. The
        // kernel does not end such a program with this one, and a trial vaht is
        // not to run ahead of the real one.
        let mut command = RunningProgram::command(OsStr::new("setpriv"));
        command.args(["--no-new-privs", "--"]).arg(&host.executable);
        environment.apply_to(&mut command);
        let output = std::fs::File::create(place.log().join(Self::OUTPUT_FILE))
            .context("could not make the file for what vaht prints")?;
        command
            .args(["--backend", options.view.backend()])
            .args(["--outputs", &options.outputs.to_string()])
            .env(READY_VARIABLE, &notified)
            // Ctrl+C in the terminal is the launcher's to act on.
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(output.try_clone().context("could not share that file")?)
            .stderr(output);
        if options.view == NestedView::Window {
            command.envs(NESTED_SWAP_VARIABLES);
        }
        let mut vaht = RunningProgram::start(&mut command)
            .context("could not run setpriv (the util-linux package)")?;
        let [stopped, is_ready, _] = wait_for_any([signals.as_fd(), ready.as_fd(), vaht.as_fd()])?;
        if stopped && let Some(signal) = signals.arrived()? {
            return Ok(Started::Stopped(signal));
        }
        if !is_ready {
            let status = vaht.end()?;
            anyhow::bail!(
                "the nested vaht did not start ({status}):\n{}",
                Self::what_went_wrong(place)
            );
        }
        let mut message = vec![0; Self::MESSAGE_SIZE];
        let length = ready
            .recv(&mut message)
            .context("could not read that vaht is ready")?;
        let display = display_in(&message[..length])
            .context("the nested vaht did not say which Wayland socket is its own")?;
        let environment = environment.clone().on(&place.runtime(), &display);
        Self::tell_bus(&environment)?;
        Ok(Started::Ready(Self {
            vaht,
            _bus: bus,
            place,
            environment,
        }))
    }

    /// Starts a session bus in `environment`, and waits until it accepts
    /// connections.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot start.
    fn start_bus(
        place: &PrivatePlace,
        environment: &Environment,
        signals: &StopSignals,
    ) -> anyhow::Result<Started<RunningProgram>> {
        let mut address = OsString::from("--address=");
        address.push(socket_address(&place.runtime().join("bus")));
        let mut command = RunningProgram::command(OsStr::new("dbus-daemon"));
        environment.apply_to(&mut command);
        command
            .args(["--session", "--nofork", "--nopidfile", "--print-address"])
            .arg(address)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            // It says there which services it starts.
            .stderr(Stdio::null());
        let mut bus = RunningProgram::start(&mut command)
            .context("could not run setpriv (the util-linux package)")?;
        let output = bus.take_output().context("the bus has no output")?;
        let [stopped, _] = wait_for_any([signals.as_fd(), output.as_fd()])?;
        if stopped && let Some(signal) = signals.arrived()? {
            return Ok(Started::Stopped(signal));
        }
        // It prints its address once it listens there.
        let mut address = String::new();
        BufReader::new(output).read_line(&mut address)?;
        anyhow::ensure!(
            !address.is_empty(),
            "the session bus did not start: is dbus-daemon (the dbus package) installed?"
        );
        Ok(Started::Ready(bus))
    }

    /// Tells the bus that the services it starts are to show on the nested vaht,
    /// as `environment` says.
    ///
    /// # Errors
    ///
    /// Returns an error if the program that tells it cannot run.
    fn tell_bus(environment: &Environment) -> anyhow::Result<()> {
        let mut command = RunningProgram::command(OsStr::new("dbus-update-activation-environment"));
        environment.apply_to(&mut command);
        command
            .args(["WAYLAND_DISPLAY", "VAHT_SOCKET", "XDG_CURRENT_DESKTOP=vaht"])
            .stdin(Stdio::null());
        let mut telling = RunningProgram::start(&mut command)
            .context("could not run setpriv (the util-linux package)")?;
        wait_for_any([telling.as_fd()])?;
        let status = telling.end()?;
        anyhow::ensure!(
            status.success(),
            "the session bus could not be told of the nested vaht ({status})"
        );
        Ok(())
    }

    /// Runs the command `options` give, if one, and waits until all is done.
    ///
    /// # Errors
    ///
    /// Returns an error if the command cannot run, or the nested vaht fails.
    fn last(mut self, options: &NestedOptions, signals: &StopSignals) -> anyhow::Result<Ending> {
        let mut command = options
            .command
            .split_first()
            .map(|(program, arguments)| {
                let mut command = RunningProgram::command(program);
                self.environment.apply_to(&mut command);
                RunningProgram::start(command.args(arguments))
                    .context("could not run setpriv (the util-linux package)")
            })
            .transpose()?;
        if command.is_none() {
            crate::terminal::print(&self.how_to_use(options.view));
        }
        let mut command_ended = None;
        loop {
            match &command {
                Some(command) => {
                    wait_for_any([signals.as_fd(), self.vaht.as_fd(), command.as_fd()])?;
                }
                None => {
                    wait_for_any([signals.as_fd(), self.vaht.as_fd()])?;
                }
            }
            if let Some(signal) = signals.arrived()? {
                return Ok(Ending::Stopped(signal));
            }
            if let Some(running) = &mut command
                && let Some(status) = running.ended()?
            {
                if options.after_command == AfterCommand::End {
                    return Ok(Ending::Command(status));
                }
                command_ended = Some(status);
                command = None;
            }
            if let Some(status) = self.vaht.ended()? {
                anyhow::ensure!(
                    status.success(),
                    "the nested vaht failed ({status}):\n{}",
                    Self::what_went_wrong(self.place)
                );
                return Ok(command_ended.map_or(Ending::Vaht(status), Ending::Command));
            }
        }
    }

    /// Returns what to do with it, for a person who ran no command.
    fn how_to_use(&self, view: NestedView) -> String {
        let variables: Vec<String> = [
            "WAYLAND_DISPLAY",
            vaht_ipc::SOCKET_VARIABLE,
            "DBUS_SESSION_BUS_ADDRESS",
            "XDG_RUNTIME_DIR",
            "HOME",
        ]
        .iter()
        .filter_map(|name| {
            let value = self.environment.get(name)?.to_string_lossy();
            Some(format!("{name}='{}'", value.replace('\'', r"'\''")))
        })
        .collect();
        let how_to_end = match view {
            NestedView::Window => "Close its window or press Ctrl+C here to end it.",
            NestedView::Headless => "Press Ctrl+C here to end it.",
        };
        format!(
            "The nested vaht runs. In another terminal, this has scripts and programs use it:\n\n\
             export {}\n\n{how_to_end}\n",
            variables.join(" ")
        )
    }

    /// Returns what the vaht in `place` printed, and the errors it logged.
    fn what_went_wrong(place: &PrivatePlace) -> String {
        let read = |file| std::fs::read(place.log().join(file)).unwrap_or_default();
        let printed = read(Self::OUTPUT_FILE);
        let logged = read("vaht.log");
        let logged = String::from_utf8_lossy(&logged);
        let errors: Vec<&str> = logged
            .lines()
            .filter(|line| line.contains(" ERROR "))
            .collect();
        format!("{}{}", String::from_utf8_lossy(&printed), errors.join("\n"))
    }
}

impl NestedView {
    /// Returns the `--backend` that shows it.
    const fn backend(self) -> &'static str {
        match self {
            // In a window, as there is a display to open one on.
            Self::Window => "automatic",
            Self::Headless => "headless",
        }
    }
}

/// Returns the Wayland socket's name in `message`, which says that vaht is
/// ready.
fn display_in(message: &[u8]) -> Option<OsString> {
    message
        .split(|byte| *byte == b'\n')
        .find_map(|line| line.strip_prefix(READY_DISPLAY_FIELD.as_bytes()))
        .filter(|name| !name.is_empty())
        .map(|name| OsString::from_vec(OsStr::from_bytes(name).as_bytes().to_vec()))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::first(b"X_VAHT_DISPLAY=wayland-1\nREADY=1", Some("wayland-1"))]
    #[case::last(b"READY=1\nX_VAHT_DISPLAY=wayland-7", Some("wayland-7"))]
    #[case::none(b"READY=1", None)]
    #[case::empty(b"X_VAHT_DISPLAY=\n", None)]
    fn the_display_is_read_from_the_message(
        #[case] message: &[u8],
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(display_in(message), expected.map(OsString::from));
    }

    #[test]
    fn it_ends_as_a_shell_would() {
        let code = |ending: Ending| format!("{:?}", ending.exit_code());
        let expected = |number| format!("{:?}", ExitCode::from(number));
        // The wait status of a program that exited with 3, and of a killed one.
        assert_eq!(
            code(Ending::Command(ExitStatus::from_raw(3 << 8))),
            expected(3)
        );
        assert_eq!(
            code(Ending::Command(ExitStatus::from_raw(9))),
            expected(137)
        );
        assert_eq!(code(Ending::Stopped(Signal::SIGINT)), expected(130));
    }
}
