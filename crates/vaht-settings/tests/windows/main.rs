//! vaht's own windows, run as vaht runs them: the `vaht-gui` program on a
//! headless vaht, driven by a test client's keyboard.
//!
//! One test crate, with a module per window, so GTK and the compositor's
//! harness link once (R-TEST1). What the modules share is here (General T11).

mod dialog;

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::mpsc;
use std::time::Duration;

use vaht_test_support::{HeadlessVaht, TestClient};

/// vaht's windows' program, which cargo built for these tests.
const GUI_EXECUTABLE: &str = env!("CARGO_BIN_EXE_vaht-gui");

/// How long a window has to close once it is done.
const CLOSING: Duration = Duration::from_secs(10);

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
        let vaht = Self::vaht_executable();
        assert!(
            vaht.exists(),
            "{} is not built: run the workspace's tests (cargo nextest run --workspace)",
            vaht.display()
        );
        Self {
            vaht: HeadlessVaht::start(&vaht),
            home: tempfile::tempdir().expect("a temporary home"),
        }
    }

    /// Returns where vaht is: beside `vaht-gui`, in the same target directory.
    fn vaht_executable() -> PathBuf {
        Path::new(GUI_EXECUTABLE).with_file_name("vaht")
    }

    /// Opens the window `name` of `vaht-gui` (`vaht-dialog`...) with
    /// `arguments`, as vaht starts it.
    fn open(&self, name: &str, arguments: &[&str]) -> Window {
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
            .env("XDG_CONFIG_HOME", self.home.path().join("config"))
            .env("XDG_DATA_HOME", self.home.path().join("data"))
            // No screen reader to tell, and no bus to find one on.
            .env("GTK_A11Y", "none")
            .env_remove("DISPLAY")
            .env_remove("GTK_THEME")
            .spawn()
            .expect("vaht-gui starts");
        Window {
            process: Some(process),
        }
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
}

impl Window {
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
