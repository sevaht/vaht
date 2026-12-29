//! A compositor started for one round, apart from the user's session.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::os::fd::AsFd as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify};
use vaht_leftovers::{PrivatePlace, RunningProgram};

use crate::compositor::{Compositor, Invocation};
use crate::stage::Stage;
use crate::usage::CompositorProcesses;

/// A running compositor that accepts clients.
#[derive(Debug)]
pub(crate) struct Instance {
    /// The compositor.
    program: RunningProgram,
    /// Its session bus, which ends after it.
    bus: RunningProgram,
    /// Its files, which go last.
    place: PrivatePlace,
    /// Its Wayland socket.
    socket: PathBuf,
    /// When it was started.
    started: Instant,
}

impl Instance {
    /// What the names of the private directories begin with.
    const PLACE_KIND: &str = "vaht-benchmark";

    /// The file in the log directory that has what the compositor prints.
    const OUTPUT_FILE: &str = "output";

    /// How long it has to accept clients.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// How many of the last lines it printed a failure shows.
    const SHOWN_LINES: usize = 12;

    /// Variables of the user's session that would have it meet the user's
    /// programs or files, or act otherwise than by its configuration.
    const REMOVED: [&str; 19] = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "XDG_CURRENT_DESKTOP",
        "XDG_ACTIVATION_TOKEN",
        "DESKTOP_STARTUP_ID",
        "NOTIFY_SOCKET",
        "VAHT_SOCKET",
        "VAHT_BACKEND",
        "VAHT_OUTPUTS",
        "VAHT_HEADLESS_OUTPUTS_FILE",
        "VAHT_CONFIG_DIRECTORY",
        "SWAYSOCK",
        "NIRI_SOCKET",
        "NIRI_CONFIG",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "HYPRLAND_CONFIG",
        "LABWC_PID",
        "KWIN_COMPOSE",
    ];

    /// Makes a private directory for a compositor's files, which goes with what
    /// is returned.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be made.
    pub(crate) fn make_place() -> anyhow::Result<PrivatePlace> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
        Ok(PrivatePlace::make(Path::new(&runtime), Self::PLACE_KIND)?)
    }

    /// Starts `program`, which is `compositor`, on `stage`, and waits until it
    /// has its Wayland socket.
    ///
    /// # Errors
    ///
    /// Returns an error with what it printed if it does not start.
    pub(crate) fn start(
        compositor: Compositor,
        program: PathBuf,
        stage: &Stage,
    ) -> anyhow::Result<Self> {
        let place = Self::make_place()?;
        let configuration = compositor
            .write_configuration(&place.empty())
            .context("could not write its configuration")?;
        let bus = Self::start_bus(&place)?;
        let invocation = compositor.invocation(program, stage, &configuration);
        let mut command = Self::command(&invocation, stage, &place)?;

        let sockets = Inotify::init(InitFlags::IN_CLOEXEC | InitFlags::IN_NONBLOCK)?;
        sockets.add_watch(&place.runtime(), AddWatchFlags::IN_CREATE)?;
        let started = Instant::now();
        let mut program = RunningProgram::start(&mut command)
            .context("could not run setpriv (the util-linux package)")?;
        let socket = Self::wait_for_socket(&place, &sockets, &mut program).map_err(|error| {
            anyhow::anyhow!("{error:#}\nit printed last:\n{}", Self::last_lines(&place))
        })?;
        Ok(Self {
            program,
            bus,
            place,
            socket,
            started,
        })
    }

    /// Returns the command that runs `invocation` in `place`.
    ///
    /// # Errors
    ///
    /// Returns an error if the file for what it prints cannot be made.
    fn command(
        invocation: &Invocation,
        stage: &Stage,
        place: &PrivatePlace,
    ) -> anyhow::Result<Command> {
        let output = File::create(place.log().join(Self::OUTPUT_FILE))
            .context("could not make the file for what it prints")?;
        // Some are installed with a right to run ahead of other programs. The
        // kernel hides what such a program uses, and does not end it with this
        // one. All are to compete on the same terms, too.
        let mut command = RunningProgram::command(OsStr::new("setpriv"));
        command
            .args(["--no-new-privs", "--"])
            .arg(&invocation.program);
        Self::set_environment(&mut command, place);
        command
            .args(&invocation.arguments)
            .envs(invocation.variables.iter().copied())
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output);
        if let Stage::Desktop { display } = stage {
            command.env("WAYLAND_DISPLAY", display);
        }
        Ok(command)
    }

    /// Has `command` find its files in `place` alone.
    fn set_environment(command: &mut Command, place: &PrivatePlace) {
        for name in Self::REMOVED {
            command.env_remove(name);
        }
        let mut bus_address = std::ffi::OsString::from("unix:path=");
        bus_address.push(place.runtime().join("bus"));
        command
            .env("XDG_RUNTIME_DIR", place.runtime())
            .env("HOME", place.home())
            .env("XDG_CONFIG_HOME", place.empty())
            .env("XDG_DATA_HOME", place.home().join("data"))
            .env("XDG_STATE_HOME", place.home().join("state"))
            .env("XDG_CACHE_HOME", place.home().join("cache"))
            .env("VAHT_LOG_DIRECTORY", place.log())
            .env("VAHT_JOURNALD", "off")
            .env("DBUS_SESSION_BUS_ADDRESS", bus_address);
    }

    /// Starts a session bus in `place`, and waits until it accepts connections.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot start.
    fn start_bus(place: &PrivatePlace) -> anyhow::Result<RunningProgram> {
        let mut command = RunningProgram::command(OsStr::new("dbus-daemon"));
        Self::set_environment(&mut command, place);
        command
            .args(["--session", "--nofork", "--nopidfile", "--print-address"])
            .arg(format!(
                "--address=unix:path={}",
                place.runtime().join("bus").display()
            ))
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut bus = RunningProgram::start(&mut command)
            .context("could not run setpriv (the util-linux package)")?;
        let output = bus.take_output().context("the bus has no output")?;
        // It prints its address once it listens there.
        let mut address = String::new();
        BufReader::new(output).read_line(&mut address)?;
        anyhow::ensure!(
            !address.is_empty(),
            "the session bus did not start: is dbus-daemon (the dbus package) installed?"
        );
        Ok(bus)
    }

    /// Waits until `program` has made its Wayland socket in `place`, as
    /// `created` tells, and returns it.
    ///
    /// # Errors
    ///
    /// Returns an error if it ends, or takes too long.
    fn wait_for_socket(
        place: &PrivatePlace,
        created: &Inotify,
        program: &mut RunningProgram,
    ) -> anyhow::Result<PathBuf> {
        let deadline = Instant::now() + Self::PATIENCE;
        loop {
            if let Some(status) = program.ended()? {
                anyhow::bail!("it ended as it started ({status})");
            }
            let names = std::fs::read_dir(place.runtime())?
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok());
            if let Some(name) = names.into_iter().find(|name| is_wayland_socket(name)) {
                return Ok(place.runtime().join(name));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            anyhow::ensure!(!left.is_zero(), "it made no Wayland socket in time");
            let mut waits = [
                PollFd::new(created.as_fd(), PollFlags::POLLIN),
                PollFd::new(program.as_fd(), PollFlags::POLLIN),
            ];
            let timeout = PollTimeout::try_from(left).unwrap_or(PollTimeout::MAX);
            if poll(&mut waits, timeout)? > 0 && waits[0].any() == Some(true) {
                // Which files does not matter: the directory is read again.
                created.read_events()?;
            }
        }
    }

    /// Returns the last lines that the compositor in `place` printed.
    fn last_lines(place: &PrivatePlace) -> String {
        let printed = std::fs::read(place.log().join(Self::OUTPUT_FILE)).unwrap_or_default();
        let printed = String::from_utf8_lossy(&printed);
        let lines: Vec<&str> = printed.lines().collect();
        lines[lines.len().saturating_sub(Self::SHOWN_LINES)..].join("\n")
    }

    /// Returns the last lines that it printed.
    pub(crate) fn printed(&self) -> String {
        Self::last_lines(&self.place)
    }

    /// Returns its Wayland socket.
    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }

    /// Returns how long ago it was started.
    pub(crate) fn age(&self) -> Duration {
        self.started.elapsed()
    }

    /// Returns its processes as they are now.
    ///
    /// # Errors
    ///
    /// Returns an error if they cannot be listed.
    pub(crate) fn processes(&self) -> anyhow::Result<CompositorProcesses> {
        CompositorProcesses::find(
            self.place.path(),
            self.program.process_id(),
            &[self.bus.process_id()],
        )
    }

    /// Runs the `words` of a command as its client, and returns what that
    /// prints.
    ///
    /// # Errors
    ///
    /// Returns an error with what it printed if it fails.
    pub(crate) fn run_client(&self, words: &[String]) -> anyhow::Result<String> {
        let (program, arguments) = words.split_first().context("there is no command")?;
        let mut command = RunningProgram::command(OsStr::new(program));
        Self::set_environment(&mut command, &self.place);
        let output = command
            .args(arguments)
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("QT_QPA_PLATFORM", "wayland")
            .env("KSCREEN_BACKEND_INPROCESS", "1")
            .stdin(Stdio::null())
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "`{}` failed ({}): {}",
            words.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        String::from_utf8(output.stdout).context("it printed what is not text")
    }
}

/// Returns whether `name` is a Wayland socket's, not its lock file's or that
/// of a compositor's own protocol.
fn is_wayland_socket(name: &str) -> bool {
    name.strip_prefix("wayland-")
        .is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::socket("wayland-1", true)]
    #[case::lock("wayland-1.lock", false)]
    #[case::own_protocol("wayland-1.vaht.sock", false)]
    #[case::bus("bus", false)]
    fn the_socket_is_told_from_what_is_beside_it(#[case] name: &str, #[case] is_one: bool) {
        assert_eq!(is_wayland_socket(name), is_one);
    }
}
