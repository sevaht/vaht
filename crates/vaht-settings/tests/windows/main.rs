//! vaht's own windows, run as vaht runs them: the `vaht-gui` program on a
//! headless vaht, driven by a test client's keyboard.
//!
//! One test crate, with a module per window, so GTK and the compositor's
//! harness link once (R-TEST1). What the modules share is here (General T11).

mod appearance;
mod bindings;
mod dialog;
mod menus;
mod outputs;
mod rules;
mod settings;
mod tutorial;

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

use vaht_test_support::{HeadlessVaht, TestClient};

/// vaht's windows' program, which cargo built for these tests.
const GUI_EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht-gui");

/// How long a window has to close once it is done.
const CLOSING: Duration = Duration::from_secs(10);

/// How long vaht has to take an edit.
const EDITING: Duration = Duration::from_secs(10);

/// How long a window has to say something awaited.
const SAYING: Duration = Duration::from_secs(10);

/// How many presses of Tab reach any widget a test looks for.
const MOST_TABS: usize = 60;

/// What the windows log, as vaht's windows' crate logs it, which says when
/// a window is ready.
const WINDOW_LOG: &str = "vaht_settings=debug";

/// The directory of a test's home that holds its stand-ins for programs.
const PROGRAMS: &str = "bin";

/// A headless vaht to open windows on, with a keyboard to type into them.
struct Desktop {
    /// The compositor.
    vaht: HeadlessVaht,
    /// The windows' home and configuration, apart from the user's, so their
    /// GTK settings do not change what the tests see.
    home: tempfile::TempDir,
}

impl Desktop {
    /// Starts a headless vaht.
    ///
    /// # Panics
    ///
    /// Panics if vaht was not built beside `vaht-gui`, as the workspace's
    /// tests build it.
    fn start() -> Self {
        Self::start_with_config(&[])
    }

    /// Starts a headless vaht whose configuration directory holds `files`,
    /// each a name and what it says.
    ///
    /// # Panics
    ///
    /// Panics as [`Desktop::start`] does.
    fn start_with_config(files: &[(&str, &str)]) -> Self {
        let vaht = Self::vaht_executable();
        assert!(
            vaht.exists(),
            "{} is not built: run the workspace's tests (cargo nextest run --workspace)",
            vaht.display()
        );
        let home =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        Self::write_sound_server(&home.path().join(PROGRAMS));
        Self {
            vaht: HeadlessVaht::start_with_config(&vaht, files),
            home,
        }
    }

    /// Writes a `pactl` in `directory` that knows no audio device, and runs
    /// until it is ended when asked to follow them, as the real one does.
    fn write_sound_server(directory: &Path) {
        let program = directory.join("pactl");
        std::fs::create_dir(directory).expect("a test's temporary directory takes directories");
        std::fs::write(
            &program,
            "#!/bin/sh\ncase \"$*\" in\n\
             subscribe) exec sleep infinity ;;\n\
             *'list sinks') echo '[]' ;;\nesac\n",
        )
        .expect("a test's temporary directory takes files");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("the test owns the file it changes");
    }

    /// Returns where programs are looked for: the test's own first.
    fn program_directories(&self) -> OsString {
        let mut directories = self.home.path().join(PROGRAMS).into_os_string();
        directories.push(":");
        directories.push(std::env::var_os("PATH").unwrap_or_default());
        directories
    }

    /// Returns where vaht is: beside `vaht-gui`, in the same target directory.
    fn vaht_executable() -> PathBuf {
        Path::new(GUI_EXECUTABLE).with_file_name("vaht")
    }

    /// Opens the window `name` of `vaht-gui` (`vaht-dialog`...) with
    /// `arguments`, as vaht starts it.
    fn open(&self, name: &str, arguments: &[&str]) -> Window {
        self.open_with_environment(name, arguments, &[])
    }

    /// Opens the window `name` as [`Desktop::open`] does, with `variables`
    /// added to its environment, each a name and its value.
    fn open_with_environment(
        &self,
        name: &str,
        arguments: &[&str],
        variables: &[(&str, &std::ffi::OsStr)],
    ) -> Window {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test starts the program under test, as vaht's Launcher would"
        )]
        let process = Command::new(GUI_EXECUTABLE)
            .arg0(name)
            .args(arguments)
            .env("WAYLAND_DISPLAY", self.vaht.socket())
            .env(vaht_ipc::SOCKET_VARIABLE, self.vaht.ipc_socket())
            .env("HOME", self.home.path())
            .env("PATH", self.program_directories())
            .env("XDG_CONFIG_HOME", self.home.path().join("config"))
            .env("XDG_DATA_HOME", self.home.path().join("data"))
            // The desktop's settings are a file there, not the user's own.
            .env("GSETTINGS_BACKEND", "keyfile")
            // No screen reader to tell, and no bus to find one on.
            .env("GTK_A11Y", "none")
            // Drawn in software, as the headless vaht draws: a GPU context
            // set up or torn down on NVIDIA holds a driver lock that stalls
            // every other program's GPU calls, the desktop's own frames
            // among them (upstream.md issue 14).
            .env("GSK_RENDERER", "cairo")
            .env("GDK_DISABLE", "gl,vulkan")
            .env("VAHT_LOG", WINDOW_LOG)
            .env_remove("DISPLAY")
            .env_remove("GTK_THEME")
            .envs(variables.iter().copied())
            .stderr(Stdio::piped())
            .spawn()
            .expect("vaht-gui starts");
        Window::of(process)
    }

    /// Returns a line to the vaht's IPC socket, as a script would have.
    fn ipc(&self) -> vaht_ipc::Client {
        vaht_ipc::Client::connect(&self.vaht.ipc_socket()).expect("vaht's IPC socket answers")
    }

    /// Returns a test client whose keyboard types into the focused window.
    fn keyboard(&self) -> TestClient {
        TestClient::connect(self.vaht.socket())
    }

    /// Waits until the first window has the keyboard, as a window opened on
    /// an empty desktop is given it.
    fn wait_for_first_window(&self) {
        self.vaht.wait_for_logged("focused window=", 1);
    }
}

/// A window of `vaht-gui`, closed by force if a test leaves it open.
struct Window {
    /// The program, until a test has waited for it to end.
    process: Option<Child>,
    /// What it has logged, and word of each line added.
    said: Arc<(Mutex<Vec<String>>, Condvar)>,
}

impl Window {
    /// Returns the window of `process`, whose standard error it reads.
    fn of(mut process: Child) -> Self {
        let said: Arc<(Mutex<Vec<String>>, Condvar)> = Arc::default();
        let error = process.stderr.take().expect("standard error is a pipe");
        let heard = Arc::clone(&said);
        std::thread::spawn(move || {
            for line in BufReader::new(error).lines().map_while(Result::ok) {
                #[expect(
                    clippy::print_stderr,
                    reason = "passed on to the test's output, for a test that fails"
                )]
                {
                    eprintln!("vaht-gui: {line}");
                }
                let (lines, added) = &*heard;
                lines.lock().expect("no reader panicked").push(line);
                added.notify_all();
            }
        });
        Self {
            process: Some(process),
            said,
        }
    }

    /// Waits until the window has logged a line holding `text`.
    ///
    /// # Panics
    ///
    /// Panics if it does not within [`SAYING`].
    fn wait_for_said(&self, text: &str) {
        self.wait_for_said_times(text, 1);
    }

    /// Waits until the window has logged `times` lines holding `text`.
    ///
    /// # Panics
    ///
    /// Panics if it does not within [`SAYING`].
    fn wait_for_said_times(&self, text: &str, times: usize) {
        let (lines, added) = &*self.said;
        let lines = lines.lock().expect("no reader panicked");
        let (_lines, waited) = added
            .wait_timeout_while(lines, SAYING, |lines| {
                lines.iter().filter(|line| line.contains(text)).count() < times
            })
            .expect("no reader panicked");
        assert!(
            !waited.timed_out(),
            "the window did not say {text:?} {times} times within {SAYING:?}"
        );
    }

    /// Presses Tab until the focus is on the widget named `name`.
    ///
    /// Each press waits for the focus the one before moved, as what comes
    /// next depends on how the window is laid out by then.
    ///
    /// # Panics
    ///
    /// Panics if a press does not move the focus within [`SAYING`], or
    /// [`MOST_TABS`] do not reach the widget.
    fn tab_to(&self, keyboard: &mut TestClient, name: &str) {
        const MOVED: &str = "the focus is on ";
        let (lines, _) = &*self.said;
        let moves = || -> Vec<String> {
            let lines = lines.lock().expect("no reader panicked");
            lines
                .iter()
                .filter_map(|line| line.split_once(MOVED))
                .map(|(_, widget)| widget.to_owned())
                .collect()
        };
        for _ in 0..MOST_TABS {
            let before = moves().len();
            keyboard.type_chord(&[vaht_test_support::keys::TAB]);
            self.wait_for_said_times(MOVED, before + 1);
            if moves().last().is_some_and(|widget| widget == name) {
                return;
            }
        }
        panic!(
            "{MOST_TABS} presses of Tab did not reach {name}: {:?}",
            moves()
        );
    }

    /// Waits until the window's program ends, and returns how it ended.
    ///
    /// # Panics
    ///
    /// Panics if it does not end within [`CLOSING`].
    fn wait_for_exit(&mut self) -> ExitStatus {
        let mut process = self
            .process
            .take()
            .expect("the program was not waited for yet");
        let process_id = process.id();
        let (sender, ended) = mpsc::channel();
        std::thread::spawn(move || sender.send(process.wait()));
        match ended.recv_timeout(CLOSING) {
            Ok(status) => status.expect("the program can be waited for"),
            Err(_still_running) => {
                let pid = nix::unistd::Pid::from_raw(
                    i32::try_from(process_id).expect("a process id fits in an i32"),
                );
                let _gone = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGKILL);
                panic!("the window did not close within {CLOSING:?}");
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some(mut process) = self.process.take() {
            // A test that failed early left it open.
            let _gone = process.kill();
            let _reaped = process.wait();
        }
    }
}

/// vaht's configuration as it changes, to wait on.
struct Changes(vaht_ipc::Client);

/// What a window's status says once it has heard vaht say there are changes
/// not saved: Ctrl+S saves only then.
const NOT_SAVED: &str = "Changed, not saved yet.";

impl Changes {
    /// Starts following the configuration of `desktop`'s vaht.
    fn follow(desktop: &Desktop) -> Self {
        let mut client = desktop.ipc();
        client
            .subscribe(vec![vaht_ipc::EventKind::Config])
            .expect("vaht takes the subscription");
        client
            .set_read_timeout(Some(EDITING))
            .expect("the line to vaht takes a deadline");
        Self(client)
    }

    /// Waits, change by change, until `is_done`, which `what` names.
    ///
    /// # Panics
    ///
    /// Panics if vaht says nothing for [`EDITING`] before then.
    fn wait_until(&mut self, what: &str, is_done: impl Fn() -> bool) {
        while !is_done() {
            if let Err(error) = self.0.next_event() {
                panic!("vaht changed nothing more before {what}: {error}");
            }
        }
    }
}
