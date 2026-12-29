//! A `vaht --backend headless` process, and what it reports as it stops.
//!
//! Waiting is event-driven (General F9): vaht writing its log wakes a test
//! waiting for a line ([`crate::wait`]); vaht exiting wakes a thread
//! blocked in `wait`. Neither looks on a timer.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Once, mpsc};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use vaht_leftovers::{Leeway, end_leftovers};

use crate::wait::{self, PATIENCE};

/// The resource kinds that exist only on behalf of clients; all must be gone
/// once the clients are.
const CLIENT_RESOURCES: [&str; 8] = [
    "client",
    "ipc-connection",
    "window",
    "toplevel",
    "frame",
    "frame-texture",
    "capture-session",
    "layer-surface",
];

/// Whether a headless vaht runs Xwayland.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Xwayland {
    /// Not started: the test needs no X11 programs.
    Off,
    /// Started, for X11 clients.
    On,
}

/// Files to write, each a path in its directory and its contents.
type Files<'files> = &'files [(&'files str, &'files [u8])];

/// A `vaht --backend headless` process with private directories.
///
/// Its socket, configuration, data (icons, desktop entries) and log never meet
/// the developer's own.
///
/// Dropping it kills vaht, so a failing test never leaves one running.
#[derive(Debug)]
pub struct HeadlessVaht {
    /// The vaht process, killed when this is dropped.
    process: Child,
    /// Its `XDG_RUNTIME_DIR`, where its socket is; removed with the value.
    runtime: tempfile::TempDir,
    /// Its configuration directory; removed with the value.
    config: tempfile::TempDir,
    /// Its only XDG data directory; removed with the value.
    data: tempfile::TempDir,
    /// Its XDG state directory, where its dialogs keep their history, and
    /// its configuration home, where the desktop's settings are; removed
    /// with the value.
    state: tempfile::TempDir,
    /// Where it logs; removed with the value.
    logs: tempfile::TempDir,
    /// The socket clients connect to.
    socket: PathBuf,
}

impl HeadlessVaht {
    /// What vaht logs in tests: debug detail, plus the per-frame line that
    /// [`Self::wait_for_disconnections`] waits for.
    const LOG_FILTER: &str =
        "debug,vaht_compositor::compositor=trace,vaht_compositor::protocols::surfaces=trace";

    /// Where the system's `GSettings` schemas are, among them the desktop
    /// settings' (`org.gnome.desktop.interface`).
    const SYSTEM_SCHEMAS: &str = "/usr/share/glib-2.0/schemas";

    /// The key file the desktop's settings are in, under the configuration
    /// home, as `GSettings`' key file backend keeps them.
    const DESKTOP_SETTINGS_FILE: &str = "glib-2.0/settings/keyfile";

    /// The configuration home, in the state directory.
    const CONFIGURATION_HOME: &str = "config";

    /// How long vaht has to stop when a test is done with it, before it is
    /// killed.
    const STOP_PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

    /// Starts `executable` (the `vaht` binary) headless with the built-in
    /// configuration, and waits until it accepts clients.
    ///
    /// # Panics
    ///
    /// Panics if vaht cannot start or does not accept clients in time.
    #[must_use]
    pub fn start(executable: &Path) -> Self {
        Self::start_with_config(executable, &[])
    }

    /// Starts `executable` headless with configuration `files`, each a file
    /// name and its contents, and waits until it accepts clients.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_config(executable: &Path, files: &[(&str, &str)]) -> Self {
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, text)| (*name, text.as_bytes()))
            .collect();
        Self::start_with_files(executable, &files, &[])
    }

    /// Starts `executable` headless with its own files, and waits until it
    /// accepts clients.
    ///
    /// `config` holds configuration files and `data` data files (such as
    /// `icons/hicolor/32x32/apps/x.png`), each a path in its directory and its
    /// contents. The data directory is vaht's only one: it sees none of the
    /// machine's icons or desktop entries.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_files(
        executable: &Path,
        config: &[(&str, &[u8])],
        data: &[(&str, &[u8])],
    ) -> Self {
        Self::launch(executable, (config, data), &[], Xwayland::Off, None)
    }

    /// Starts `executable` headless with outputs of `sizes` and configuration
    /// `files`, and waits until it accepts clients.
    ///
    /// `sizes` are such as `1920x1080,1280x720`, laid out side by side from
    /// the left and named `HEADLESS-1` on; each file is a path in its
    /// directory and its contents.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_outputs(executable: &Path, sizes: &str, files: &[(&str, &[u8])]) -> Self {
        Self::launch(
            executable,
            (files, &[]),
            &[("VAHT_OUTPUTS", sizes)],
            Xwayland::Off,
            None,
        )
    }

    /// Starts `executable` headless with Xwayland, so X11 programs run,
    /// and configuration `files`; waits until it accepts clients.
    /// [`Self::x_display`] waits for Xwayland.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_xwayland(executable: &Path, files: &[(&str, &[u8])]) -> Self {
        Self::start_with_xwayland_and_environment(executable, files, &[])
    }

    /// Starts `executable` headless with Xwayland, configuration `files` and
    /// `environment` set for it, and waits until it accepts clients.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_xwayland_and_environment(
        executable: &Path,
        files: &[(&str, &[u8])],
        environment: &[(&str, &str)],
    ) -> Self {
        Self::launch(executable, (files, &[]), environment, Xwayland::On, None)
    }

    /// Starts `executable` headless with Xwayland, configuration `files` and
    /// the desktop's settings `settings`, and waits until it accepts
    /// clients.
    ///
    /// `settings` is a key file of `GSettings` paths and values, such as
    /// `[org/gnome/desktop/interface]` then `icon-theme='Papirus'`.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_desktop_settings(
        executable: &Path,
        files: &[(&str, &[u8])],
        settings: &str,
    ) -> Self {
        Self::launch(executable, (files, &[]), &[], Xwayland::On, Some(settings))
    }

    /// Starts `executable` headless with configuration `files`, `environment`
    /// set for it and the desktop's settings `settings`, and waits until it
    /// accepts clients.
    ///
    /// `settings` is as [`HeadlessVaht::start_with_desktop_settings`] takes.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_desktop_settings_and_environment(
        executable: &Path,
        files: &[(&str, &[u8])],
        settings: &str,
        environment: &[(&str, &str)],
    ) -> Self {
        Self::launch(
            executable,
            (files, &[]),
            environment,
            Xwayland::Off,
            Some(settings),
        )
    }

    /// Returns the configuration home, where vaht keeps other programs'
    /// settings files.
    #[must_use]
    pub fn configuration_home(&self) -> PathBuf {
        self.state.path().join(Self::CONFIGURATION_HOME)
    }

    /// Changes the desktop's settings to `settings`, a key file as
    /// [`HeadlessVaht::start_with_desktop_settings`] takes.
    ///
    /// # Panics
    ///
    /// Panics if the file cannot be written.
    pub fn change_desktop_settings(&self, settings: &str) {
        Self::write_desktop_settings_in(&self.configuration_home(), settings);
    }

    /// Writes `settings` as the desktop's settings under the configuration
    /// home `home_config`, whole at once.
    fn write_desktop_settings_in(home_config: &Path, settings: &str) {
        let path = home_config.join(Self::DESKTOP_SETTINGS_FILE);
        let directory = path.parent().expect("the key file is in a directory");
        std::fs::create_dir_all(directory).expect("the settings directory is made");
        let written = directory.join("keyfile.new");
        std::fs::write(&written, settings).expect("the desktop settings are written");
        std::fs::rename(&written, &path).expect("the desktop settings take effect");
    }

    /// Starts `executable` headless with configuration `files` and
    /// `environment` (names and values) set for it, and waits until it
    /// accepts clients.
    ///
    /// # Panics
    ///
    /// Panics if vaht does not start.
    #[must_use]
    pub fn start_with_environment(
        executable: &Path,
        files: &[(&str, &[u8])],
        environment: &[(&str, &str)],
    ) -> Self {
        Self::launch(executable, (files, &[]), environment, Xwayland::Off, None)
    }

    /// Waits until Xwayland is ready, and returns its display, such as
    /// `:1`, for an X11 client's `DISPLAY`.
    ///
    /// # Panics
    ///
    /// Panics if Xwayland is not ready in time.
    #[must_use]
    pub fn x_display(&self) -> String {
        self.x_display_of_start(1)
    }

    /// Returns the X display of the `start`th Xwayland vaht ran (from 1), once
    /// it is ready.
    ///
    /// Xwayland runs again after being turned off and on.
    ///
    /// # Panics
    ///
    /// Panics if that Xwayland is not ready in time.
    #[must_use]
    pub fn x_display_of_start(&self, start: usize) -> String {
        self.wait_for_log(|log| {
            let line = log
                .lines()
                .filter(|line| line.contains("Xwayland is ready"))
                .nth(start.checked_sub(1)?)?;
            let number = line.split("display=").nth(1)?.split_whitespace().next()?;
            Some(format!(":{number}"))
        })
    }

    /// Starts `executable` headless with the outputs the file at
    /// `outputs_file` lists.
    ///
    /// It has one `NAME WIDTHxHEIGHT` a line; rewriting the file plugs and
    /// unplugs them as outputs. `files` are configuration files, each a path
    /// in its directory and its contents.
    ///
    /// # Panics
    ///
    /// Panics if the files cannot be written, or vaht cannot start or does
    /// not accept clients in time.
    #[must_use]
    pub fn start_with_output_file(
        executable: &Path,
        outputs_file: &Path,
        files: &[(&str, &[u8])],
    ) -> Self {
        let path = outputs_file.to_string_lossy();
        Self::launch(
            executable,
            (files, &[]),
            &[("VAHT_HEADLESS_OUTPUTS_FILE", &path)],
            Xwayland::Off,
            None,
        )
    }

    /// Starts `executable` headless with configuration and data files
    /// `(config, data)`.
    ///
    /// It sets the further `environment` variables, and waits until vaht
    /// accepts clients.
    fn launch(
        executable: &Path,
        (config, data): (Files<'_>, Files<'_>),
        environment: &[(&str, &str)],
        xwayland: Xwayland,
        desktop_settings: Option<&str>,
    ) -> Self {
        let extra_arguments: &[&str] = match xwayland {
            Xwayland::Off => &["--no-xwayland"],
            Xwayland::On => &[],
        };
        let write_all = |directory: &Path, files: &[(&str, &[u8])]| {
            for (name, contents) in files {
                let path = directory.join(name);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).expect("the file's directory is made");
                }
                std::fs::write(&path, contents).expect("the file is written");
                // A script, which vaht runs, as the autostart one is.
                if contents.starts_with(b"#!") {
                    use std::os::unix::fs::PermissionsExt as _;
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                        .expect("the script is made executable");
                }
            }
        };
        let config_directory = tempfile::tempdir().expect("a temporary configuration directory");
        write_all(config_directory.path(), config);
        let data_directory = tempfile::tempdir().expect("a temporary data directory");
        write_all(data_directory.path(), data);
        let config = config_directory;
        // Socket paths are limited to about 108 bytes, so the runtime
        // directory must be short: the system's temporary directory is.
        let runtime = tempfile::Builder::new()
            .prefix("vaht-")
            .tempdir()
            .expect("a temporary runtime directory");
        let logs = tempfile::tempdir().expect("a temporary log directory");
        remember_failures();
        let state = tempfile::tempdir().expect("a temporary state directory");
        // The desktop's settings (GSettings) are a key file there, which
        // tests rewrite; without the system's schemas they are all unknown.
        let home_config = state.path().join(Self::CONFIGURATION_HOME);
        if let Some(settings) = desktop_settings {
            Self::write_desktop_settings_in(&home_config, settings);
        }
        let process = Command::new(executable)
            .args([
                "--backend",
                "headless",
                "--journald",
                "off",
                "--log",
                Self::LOG_FILTER,
            ])
            .args(extra_arguments)
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("VAHT_LOG_DIRECTORY", logs.path())
            .env("VAHT_CONFIG_DIRECTORY", config.path())
            .env("XDG_DATA_HOME", data_directory.path())
            .env("XDG_DATA_DIRS", data_directory.path())
            .env("XDG_STATE_HOME", state.path())
            .env("XDG_CONFIG_HOME", &home_config)
            .env("GSETTINGS_BACKEND", "keyfile")
            .env_remove("GSETTINGS_SCHEMA_DIR")
            .envs(desktop_settings.map(|_| ("GSETTINGS_SCHEMA_DIR", Self::SYSTEM_SCHEMAS)))
            // Cursor themes only from the data directory's icons.
            .env("XCURSOR_PATH", data_directory.path().join("icons"))
            .env_remove("XCURSOR_THEME")
            .env_remove("XCURSOR_SIZE")
            // No D-Bus bus of the machine's: one that is not there.
            .env("DBUS_SYSTEM_BUS_ADDRESS", Self::absent_bus(runtime.path()))
            .env("DBUS_SESSION_BUS_ADDRESS", Self::absent_bus(runtime.path()))
            // No sound server of the user's either: it takes few connections.
            .env("PULSE_SERVER", Self::absent_bus(runtime.path()))
            .env_remove("VAHT_LOG")
            // Toolkit choices: vaht's defaults, not the developer's.
            .env_remove("QT_QPA_PLATFORM")
            .env_remove("SDL_VIDEODRIVER")
            .env_remove("_JAVA_AWT_WM_NONREPARENTING")
            .env_remove("VAHT_OUTPUTS")
            .env_remove("VAHT_HEADLESS_OUTPUTS_FILE")
            // X programs read the home's .Xresources: not the developer's.
            .envs(match xwayland {
                Xwayland::On => Some(("HOME", state.path())),
                Xwayland::Off => None,
            })
            .envs(environment.iter().copied())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the vaht executable starts");
        let mut vaht = Self {
            process,
            socket: PathBuf::new(),
            runtime,
            config,
            data: data_directory,
            state,
            logs,
        };
        let line = vaht.wait_for_log(|log| {
            log.lines()
                .find(|line| line.contains("accepting clients"))
                .map(ToOwned::to_owned)
        });
        let name = line
            .split_whitespace()
            .find_map(|field| field.strip_prefix("socket="))
            .expect("the accepting line names the socket");
        vaht.socket = vaht.runtime.path().join(name);
        // The descriptors it holds at start are counted once the work threads
        // it started are done: tests compare later counts with that one.
        vaht.wait_for_logged("process usage at start", 1);
        vaht
    }

    /// Returns the socket clients connect to.
    #[must_use]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Returns vaht's process id, for reading what `/proc` says about it and
    /// the programs it started.
    #[must_use]
    pub fn process_id(&self) -> u32 {
        self.process.id()
    }

    /// Returns what `/proc` says of vaht itself: its `status` file.
    ///
    /// # Panics
    ///
    /// Panics if vaht has ended.
    #[must_use]
    pub fn status(&self) -> ProcessStatus {
        let path = format!("/proc/{}/status", self.process.id());
        ProcessStatus(std::fs::read_to_string(path).expect("vaht is running"))
    }

    /// Returns what `/proc` says of the program vaht started that is named
    /// `name` (as `ps` names it): its `status` file, if one runs.
    ///
    /// # Panics
    ///
    /// Panics if `/proc` cannot be read.
    #[must_use]
    pub fn child_status(&self, name: &str) -> Option<ProcessStatus> {
        let parent = self.process.id().to_string();
        std::fs::read_dir("/proc")
            .expect("/proc is readable")
            .filter_map(Result::ok)
            .filter_map(|entry| std::fs::read_to_string(entry.path().join("status")).ok())
            .map(ProcessStatus)
            .find(|status| {
                status.field("Name:") == Some(name) && status.field("PPid:") == Some(&parent)
            })
    }

    /// Returns vaht's IPC socket.
    ///
    /// # Panics
    ///
    /// Never: a running vaht's socket has a name.
    #[must_use]
    pub fn ipc_socket(&self) -> PathBuf {
        let display = self.socket.file_name().expect("the socket has a name");
        vaht_ipc::socket_path(self.runtime.path(), display)
    }

    /// Returns vaht's data directory, where a test can install desktop
    /// entries and icons while vaht runs.
    #[must_use]
    pub fn data_directory(&self) -> &Path {
        self.data.path()
    }

    /// Returns vaht's configuration directory, where a test can change the
    /// files while vaht runs.
    #[must_use]
    pub fn config_directory(&self) -> &Path {
        self.config.path()
    }

    /// Waits until vaht's log contains `text` at least `count` times.
    ///
    /// # Panics
    ///
    /// Panics if that does not happen in time.
    pub fn wait_for_logged(&self, text: &str, count: usize) {
        self.wait_for_log(|log| (log.matches(text).count() >= count).then_some(()));
    }

    /// Returns how many times vaht's log so far contains `text`.
    #[must_use]
    pub fn logged_count(&self, text: &str) -> usize {
        self.read_log().matches(text).count()
    }

    /// Returns the lines of vaht's log so far that contain `text`.
    #[must_use]
    pub fn logged_lines(&self, text: &str) -> Vec<String> {
        self.read_log()
            .lines()
            .filter(|line| line.contains(text))
            .map(str::to_owned)
            .collect()
    }

    /// Waits until vaht has logged `count` client disconnections.
    ///
    /// It then waits until vaht let go of what the clients held ("client
    /// resources released", logged by the frame that drops their last
    /// references).
    ///
    /// Waiting for that event, not for some frame, is what makes the
    /// descriptor counts after it the same every time.
    ///
    /// # Panics
    ///
    /// Panics if that does not happen in time.
    pub fn wait_for_disconnections(&self, count: usize) {
        self.wait_for_log(|log| {
            let (index, _) = log
                .match_indices("client disconnected")
                .nth(count.checked_sub(1)?)?;
            log[index..]
                .contains("client resources released")
                .then_some(())
        });
    }

    /// Returns how many frames vaht drew between two lines of its log.
    ///
    /// They are the last time it said `from` and the first time after that it
    /// said `to`.
    ///
    /// None if it has not said both.
    #[must_use]
    pub fn frames_drawn_between(&self, from: &str, to: &str) -> usize {
        let log = self.read_log();
        let Some(start) = log.rfind(from) else {
            return 0;
        };
        log[start..]
            .split_once(to)
            .map_or(0, |(between, _)| between.matches("frame drawn").count())
    }

    /// Waits until vaht has noticed `count` IPC connections end.
    ///
    /// Dropping a connection's socket does not end it while a copy is
    /// open: a test's sockets are copied into every program another test
    /// thread starts, for the moment until that program begins. Stopping
    /// vaht before it noticed would count a connection that is open as
    /// left behind.
    ///
    /// # Panics
    ///
    /// Panics if that does not happen in time.
    pub fn wait_for_ipc_disconnections(&self, count: usize) {
        self.wait_for_logged("IPC client gone", count);
    }

    /// Stops vaht with SIGTERM and returns its log.
    ///
    /// # Panics
    ///
    /// Panics if vaht cannot be signaled or does not stop cleanly.
    #[must_use]
    pub fn stop(mut self) -> ExitReport {
        let pid = i32::try_from(self.process.id()).expect("process ids fit in an i32");
        kill(Pid::from_raw(pid), Signal::SIGTERM).expect("vaht can be signaled");
        let status = self.process.wait().expect("vaht can be waited for");
        assert!(status.success(), "vaht did not stop cleanly: {status}");
        ExitReport {
            log: self.read_log(),
            is_saved_on_failure: true,
        }
    }

    /// Waits for vaht to exit by itself (the `exit` action) and returns its
    /// log.
    ///
    /// # Panics
    ///
    /// Panics if vaht does not exit cleanly in time.
    #[must_use]
    pub fn wait_for_exit(mut self) -> ExitReport {
        let pid =
            Pid::from_raw(i32::try_from(self.process.id()).expect("a process id fits in i32"));
        let process = &mut self.process;
        let (has_exited, status) = std::thread::scope(|scope| {
            let (exited, exit_news) = mpsc::channel();
            let waiter = scope.spawn(move || {
                let status = process.wait();
                // The receiver is gone only once the scope is, after this.
                let _ = exited.send(());
                status
            });
            let has_exited = exit_news.recv_timeout(PATIENCE).is_ok();
            if !has_exited {
                // Ends the wait, so the waiter can be joined.
                let _ = kill(pid, Signal::SIGKILL);
            }
            let status = waiter
                .join()
                .expect("waiting does not panic")
                .expect("vaht can be waited for");
            (has_exited, status)
        });
        assert!(has_exited, "vaht did not exit:\n{}", self.read_log());
        assert!(status.success(), "vaht did not exit cleanly: {status}");
        ExitReport {
            log: self.read_log(),
            is_saved_on_failure: true,
        }
    }

    /// Returns the D-Bus address of a bus that is not there, in `runtime`.
    ///
    /// vaht then reaches none of the machine's buses.
    fn absent_bus(runtime: &Path) -> String {
        format!("unix:path={}", runtime.join("no-bus").display())
    }

    /// Returns the log so far.
    fn read_log(&self) -> String {
        std::fs::read_to_string(self.logs.path().join("vaht.log")).unwrap_or_default()
    }

    /// Saves vaht's whole log, complete once vaht has stopped, if the test is
    /// failing, and says where.
    ///
    /// A failure is then explained whatever printed it, and after its output
    /// has scrolled away.
    fn save_log_if_failing(&self) {
        if std::thread::panicking() {
            let failure = FAILURE.with_borrow_mut(Option::take);
            let path = save_failure_log(failure.as_deref(), &self.read_log());
            #[expect(
                clippy::print_stderr,
                reason = "a failing test's own output is the only place to say where its log is"
            )]
            {
                eprintln!("vaht's log for this failure: {}", path.display());
            }
        }
    }

    /// Waits until `found` finds what it looks for in the log.
    ///
    /// It reads the log again each time vaht writes to it.
    fn wait_for_log<T>(&self, found: impl Fn(&str) -> Option<T>) -> T {
        wait::until_written(self.logs.path(), || found(&self.read_log()))
            .unwrap_or_else(|| panic!("vaht never got there; log:\n{}", self.read_log()))
    }
}

impl HeadlessVaht {
    /// Stops vaht if it still runs, by force if it does not stop in time.
    fn end(&mut self) {
        // Asked to stop, vaht cleans up after itself (Xwayland's lock and
        // socket files among it); killed outright, it would leave them
        // behind. It is killed only if it does not stop in time.
        let Ok(raw) = i32::try_from(self.process.id()) else {
            return;
        };
        let pid = Pid::from_raw(raw);
        if kill(pid, Signal::SIGTERM).is_err() {
            // It has already exited.
            let _ = self.process.wait();
            return;
        }
        let (exited, exit) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            // However vaht ended, it has ended: that is all the waiter reports.
            let _ = nix::sys::wait::waitpid(pid, None);
            // The test may have stopped waiting; then no one needs telling.
            let _ = exited.send(());
        });
        if exit.recv_timeout(Self::STOP_PATIENCE).is_err() {
            // It may have exited between the wait and the kill.
            let _ = kill(pid, Signal::SIGKILL);
        }
        // The waiter only waits; it has nothing to report.
        let _ = waiter.join();
    }
}

impl Drop for HeadlessVaht {
    /// Stops vaht, and fails the test if a program that vaht, or a window
    /// opened on it, started still runs.
    fn drop(&mut self) {
        self.end();
        self.save_log_if_failing();
        let left_running =
            end_leftovers(self.runtime.path(), Leeway::ToEnd).expect("/proc is readable");
        // A test that failed early may well not have closed what it opened.
        assert!(
            left_running.is_empty() || std::thread::panicking(),
            "programs outlived the vaht of this test: {left_running:?}"
        );
    }
}

/// What vaht reported as it stopped.
#[derive(Debug)]
pub struct ExitReport {
    /// The whole log.
    log: String,
    /// Whether a failure saves the log for later; not for a report a test
    /// of the report itself makes up.
    is_saved_on_failure: bool,
}

impl ExitReport {
    /// Returns the live count of `kind` in the exit resource report.
    ///
    /// # Panics
    ///
    /// Panics if the report or the kind is missing.
    #[must_use]
    pub fn live_count(&self, kind: &str) -> usize {
        let report = self
            .log
            .split("resources at exit")
            .nth(1)
            .expect("vaht logged its resources at exit");
        report
            .lines()
            .find_map(|line| {
                let rest = line.trim_start().strip_prefix(kind)?.strip_prefix(": ")?;
                rest.split_whitespace().next()?.parse().ok()
            })
            .unwrap_or_else(|| panic!("the exit report has no {kind} count:\n{}", self.log))
    }

    /// Returns how many times the log contains `text`.
    #[must_use]
    pub fn log_count(&self, text: &str) -> usize {
        self.log.matches(text).count()
    }

    /// Returns the open descriptor count vaht logged at `moment` ("at start"
    /// or "at exit").
    ///
    /// # Panics
    ///
    /// Panics if vaht logged none.
    #[must_use]
    pub fn descriptors(&self, moment: &str) -> usize {
        let marker = format!("process usage {moment}");
        self.log
            .lines()
            .find(|line| line.contains(&marker))
            .and_then(|line| {
                line.split_whitespace()
                    .find_map(|field| field.strip_prefix("descriptors="))
            })
            .and_then(|count| count.parse().ok())
            .unwrap_or_else(|| panic!("vaht logged no descriptor count {moment}:\n{}", self.log))
    }

    /// Returns the census of open descriptors vaht logged last at `moment`.
    ///
    /// It has the total, a line for each kind, and a line for each descriptor.
    ///
    /// # Panics
    ///
    /// Panics if vaht logged none.
    #[must_use]
    pub fn descriptor_census(&self, moment: &str) -> String {
        let marker = format!("process usage {moment}");
        let lines: Vec<&str> = self.log.lines().collect();
        let start = lines
            .iter()
            .rposition(|line| line.contains(&marker))
            .unwrap_or_else(|| panic!("vaht logged no descriptor census {moment}"));
        let first = lines[start].split_once("census=").map_or_else(
            || panic!("vaht logged no descriptor census {moment}"),
            |(_, total)| total.to_owned(),
        );
        let following = lines[start + 1..]
            .iter()
            .take_while(|line| line.starts_with(' '))
            .map(|line| (*line).to_owned());
        std::iter::once(first)
            .chain(following)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Returns what `to`'s census has open that `from`'s does not, by what each
    /// descriptor refers to.
    ///
    /// These are the descriptors opened between the two and still open. Inode
    /// numbers, which differ between any two sockets, are left out.
    #[must_use]
    pub fn descriptors_added(&self, from: &str, to: &str) -> Vec<String> {
        let targets = |moment: &str| -> Vec<String> {
            self.descriptor_census(moment)
                .lines()
                .filter_map(|line| line.trim_start().strip_prefix("fd "))
                .filter_map(|line| line.split_once(": "))
                .map(|(_, target)| Self::without_inode(target))
                .collect()
        };
        let mut remaining = targets(from);
        let mut added = Vec::new();
        for target in targets(to) {
            match remaining.iter().position(|kept| *kept == target) {
                Some(position) => {
                    remaining.swap_remove(position);
                }
                None => added.push(target),
            }
        }
        added
    }

    /// Returns `target` with the inode number of `socket:[1234]` taken out.
    fn without_inode(target: &str) -> String {
        match target.rsplit_once(":[") {
            Some((kind, inode)) if inode.ends_with(']') => format!("{kind}:[]"),
            _ => target.to_owned(),
        }
    }

    /// Fails the test with `message`, saving the whole log first.
    ///
    /// The log is saved under the message (if this report is a real one), for
    /// the failure to be read after the test run's output has scrolled away;
    /// the message says where.
    fn fail(&self, message: &str) -> ! {
        if self.is_saved_on_failure {
            let path = save_failure_log(Some(message), &self.log);
            panic!("{message}\nthe log is in {}", path.display());
        }
        panic!("{message}\nthe log is not saved (a report made up by a test)");
    }

    /// Returns the open descriptor count vaht logged last at `moment`, if
    /// it logged one.
    #[must_use]
    pub fn last_descriptors(&self, moment: &str) -> Option<usize> {
        let marker = format!("process usage {moment}");
        self.log
            .lines()
            .rfind(|line| line.contains(&marker))
            .and_then(|line| {
                line.split_whitespace()
                    .find_map(|field| field.strip_prefix("descriptors="))
            })
            .and_then(|count| count.parse().ok())
    }

    /// Asserts that nothing vaht acquired for clients outlived them.
    ///
    /// It also asserts that vaht holds as many descriptors as when it started:
    /// when the last client's resources were let go, and again as it stopped.
    ///
    /// # Panics
    ///
    /// Panics if anything was left behind, naming the descriptors opened
    /// since the start and saying where the whole log was saved.
    pub fn assert_nothing_left_behind(&self) {
        for kind in CLIENT_RESOURCES {
            let live = self.live_count(kind);
            if live != 0 {
                self.fail(&format!("{kind} left behind ({live})"));
            }
        }
        let at_start = self.descriptors("at start");
        for (moment, count) in [
            (
                "after clients left",
                self.last_descriptors("after clients left"),
            ),
            ("at exit", Some(self.descriptors("at exit"))),
        ] {
            let Some(count) = count else { continue };
            if count != at_start {
                self.fail(&format!(
                    "descriptors leaked: {at_start} at start, {count} {moment}; \
                     opened since and still open: {:?}\nat start:\n{}\n{moment}:\n{}",
                    self.descriptors_added("at start", moment),
                    self.descriptor_census("at start"),
                    self.descriptor_census(moment),
                ));
            }
        }
    }
}

/// Where the logs of failed tests are saved.
///
/// It is one fixed place, so they can be found after the run, whatever printed
/// the failure.
fn failure_log_directory() -> PathBuf {
    std::env::temp_dir().join("vaht-test-failures")
}

/// Saves `log`, vaht's log for the failing test on this thread, in
/// [`failure_log_directory`]; returns where it is.
///
/// It is named for the test, under `failure` (what the test said as it failed)
/// if it is known. A log that cannot be saved is still printed by the failure
/// itself.
fn save_failure_log(failure: Option<&str>, log: &str) -> PathBuf {
    let directory = failure_log_directory();
    let test = std::thread::current().name().unwrap_or("test").replace(
        |character: char| !character.is_ascii_alphanumeric() && character != '_',
        "-",
    );
    let nanoseconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let path = directory.join(format!("{test}-{}-{nanoseconds}.log", std::process::id()));
    let contents = failure.map_or_else(
        || log.to_owned(),
        |failure| format!("test failure: {failure}\n\nvaht's log:\n{log}"),
    );
    // Keeping a log is a courtesy to whoever reads a failure; a test does not
    // fail for want of it.
    let _ = std::fs::create_dir_all(&directory);
    let _ = std::fs::write(&path, contents);
    path
}

thread_local! {
    /// What the test on this thread said as it failed, once it has.
    static FAILURE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Makes every panic remember its message on its thread ([`FAILURE`]).
///
/// The saved log begins with it; the panic then reports as before. Set once.
fn remember_failures() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            FAILURE.with_borrow_mut(|failure| *failure = Some(info.to_string()));
            previous(info);
        }));
    });
}

#[cfg(test)]
mod exit_report_tests {
    use std::fmt::Write as _;

    use super::*;

    /// A log with `start` and `exit` descriptor censuses: each a total and
    /// the `(kind, count)` lines under it.
    fn report(start: (usize, &[(&str, usize)]), exit: (usize, &[(&str, usize)])) -> ExitReport {
        let line = |moment: &str, (total, kinds): (usize, &[(&str, usize)])| {
            let mut listed = String::new();
            for (kind, count) in kinds {
                // Writing to a String cannot fail.
                let _ = write!(listed, "\n  {kind}: {count}");
            }
            format!(
                "2026-11-30T00:00:00Z DEBUG vaht: process usage {moment} descriptors={total} \
                 resident_bytes=Some(1) census=open descriptors: {total}{listed}\n"
            )
        };
        ExitReport {
            is_saved_on_failure: false,
            log: format!(
                "{}2026-11-30T00:00:01Z DEBUG vaht: resources at exit\n{}{}",
                line("at start", start),
                CLIENT_RESOURCES
                    .map(|kind| format!("  {kind}: 0 live\n"))
                    .concat(),
                line("at exit", exit)
            ),
        }
    }

    #[test]
    fn the_census_of_a_moment_lists_its_kinds() {
        let report = report((3, &[("file", 1), ("socket", 2)]), (3, &[("pipe", 3)]));
        assert_eq!(
            report.descriptor_census("at start"),
            "open descriptors: 3\n  file: 1\n  socket: 2"
        );
        assert_eq!(
            report.descriptor_census("at exit"),
            "open descriptors: 3\n  pipe: 3"
        );
    }

    #[test]
    #[should_panic(expected = "descriptors leaked: 3 at start, 4 at exit")]
    fn an_extra_descriptor_at_exit_is_reported_with_both_censuses() {
        report((3, &[("socket", 3)]), (4, &[("socket", 4)])).assert_nothing_left_behind();
    }

    /// A log whose censuses name each descriptor.
    ///
    /// They are `start`, what is left `after` the clients, and at `exit`, each
    /// a list of targets.
    fn named_report(start: &[&str], after: &[&str], exit: &[&str]) -> ExitReport {
        let line = |moment: &str, targets: &[&str]| {
            let mut census = format!("open descriptors: {}", targets.len());
            for (number, target) in targets.iter().enumerate() {
                // Writing to a String cannot fail.
                let _ = write!(census, "\n  fd {number}: {target}");
            }
            format!(
                "2026-11-30T00:00:00Z DEBUG vaht: process usage {moment} descriptors={} \
                 resident_bytes=Some(1) census={census}\n",
                targets.len()
            )
        };
        ExitReport {
            is_saved_on_failure: false,
            log: format!(
                "{}{}2026-11-30T00:00:01Z DEBUG vaht: resources at exit\n{}{}",
                line("at start", start),
                line("after clients left", after),
                CLIENT_RESOURCES
                    .map(|kind| format!("  {kind}: 0 live\n"))
                    .concat(),
                line("at exit", exit)
            ),
        }
    }

    #[test]
    fn descriptors_opened_since_are_named_without_their_inode_numbers() {
        let report = named_report(
            &["/dev/null", "socket:[10]"],
            &["/dev/null", "socket:[10]"],
            &[
                "/dev/null",
                "socket:[10]",
                "memfd:wayland-pool",
                "socket:[99]",
            ],
        );
        assert_eq!(
            report.descriptors_added("at start", "at exit"),
            ["memfd:wayland-pool", "socket:[]"]
        );
    }

    #[test]
    #[should_panic(expected = "descriptors leaked: 2 at start, 3 after clients left")]
    fn a_descriptor_still_open_when_the_clients_were_let_go_is_reported_even_if_closed_by_exit() {
        named_report(
            &["/dev/null", "socket:[10]"],
            &["/dev/null", "socket:[10]", "memfd:wayland-pool"],
            &["/dev/null", "socket:[10]"],
        )
        .assert_nothing_left_behind();
    }

    #[test]
    fn matching_counts_at_every_moment_pass() {
        let same = ["/dev/null", "socket:[10]"];
        named_report(&same, &same, &same).assert_nothing_left_behind();
    }
}

/// What `/proc/<pid>/status` says of a process.
#[derive(Debug, Clone)]
pub struct ProcessStatus(String);

impl ProcessStatus {
    /// Returns the value of the field `key` (`Name:`, `PPid:`, `SigBlk:`…),
    /// if it has one.
    #[must_use]
    pub fn field(&self, key: &str) -> Option<&str> {
        self.0
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .map(str::trim)
    }

    /// Returns the process's id.
    ///
    /// # Panics
    ///
    /// Panics if the status has no process id, which `/proc` always gives.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.field("Pid:")
            .and_then(|pid| pid.parse().ok())
            .expect("a process's status has its id")
    }
}
