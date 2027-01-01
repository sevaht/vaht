//! What many of the end-to-end tests do the same way.

use std::process::Output;

use std::sync::atomic::{AtomicU32, Ordering};

use vaht_ipc::{Client, Reply, Request};
use vaht_test_support::HeadlessVaht;

/// The vaht that is tested: the one cargo built for these tests, or another
/// named as they are built, which `tools/record-profile` does.
pub(crate) const EXECUTABLE: &str = match option_env!("VAHT_TESTED_PROGRAM") {
    Some(program) => program,
    None => env!("CARGO_BIN_EXE_vaht"),
};

/// Runs `vaht <arguments>` against `vaht`.
pub(crate) fn message(vaht: &HeadlessVaht, arguments: &[&str]) -> Output {
    std::process::Command::new(EXECUTABLE)
        .args(arguments)
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs")
}

/// Sends `request` to `vaht` over its socket, as vaht's own windows do, and
/// returns the reply.
pub(crate) fn request(vaht: &HeadlessVaht, request: &Request) -> Reply {
    Client::connect(&vaht.ipc_socket())
        .expect("a test's vaht takes connections")
        .request(request)
        .expect("vaht replies to a request")
}

/// Runs `vaht config <arguments>`, which must succeed, and returns what it
/// printed.
pub(crate) fn config(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = message(vaht, &[&["config"], arguments].concat());
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("a command's output is UTF-8")
}

/// Runs the command `command` in `vaht`, as `vaht run` does, and waits
/// until it is carried out.
pub(crate) fn run(vaht: &HeadlessVaht, command: &[&str]) {
    let output = message(vaht, &[&["run"], command].concat());
    assert!(output.status.success(), "{command:?}: {output:?}");
}

/// Waits until all that `vaht` has logged so far is in its log.
///
/// A thread of its own writes the log, so a line can be missing just after
/// what it tells of. This has vaht log a line no other is like, and waits for
/// that: the lines are written in turn.
pub(crate) fn catch_up_log(vaht: &HeadlessVaht) {
    static MARKS: AtomicU32 = AtomicU32::new(0);
    let change_filter = |directives, reset| {
        let reply = request(vaht, &Request::LogFilter { directives, reset });
        let Reply::LogFilter { directives } = reply else {
            panic!("vaht changes its log filter: {reply:?}");
        };
        directives
    };
    // A filter for a module there is none of changes nothing else.
    let mark = format!("log_mark_{}", MARKS.fetch_add(1, Ordering::Relaxed));
    let at_start = change_filter(None, true);
    change_filter(Some(format!("{at_start},{mark}=error")), false);
    vaht.wait_for_logged(&mark, 1);
}

/// Fake `dbus-update-activation-environment` and `systemctl` programs that
/// record what they are told.
///
/// A test then never touches the user's own service manager.
pub(crate) struct FakeSessionTools {
    /// Holds the programs.
    pub(crate) directory: tempfile::TempDir,
    /// What they were told, a line each.
    pub(crate) calls: std::path::PathBuf,
}

impl FakeSessionTools {
    /// Makes the programs; `delay` is how long the first one sleeps.
    pub(crate) fn new(delay: &str) -> Self {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let calls = directory.path().join("calls");
        let tool = directory.path().join("dbus-update-activation-environment");
        std::fs::write(
            &tool,
            format!(
                "#!/bin/sh\nsleep {delay}\necho \"$*\" >> {}\n",
                calls.display()
            ),
        )
        .expect("a test's temporary directory takes files");
        let service_manager = directory.path().join("systemctl");
        std::fs::write(
            &service_manager,
            format!("#!/bin/sh\necho \"systemctl $*\" >> {}\n", calls.display()),
        )
        .expect("a test's temporary directory takes files");
        for program in [&tool, &service_manager] {
            std::fs::set_permissions(program, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .expect("the test owns the file it changes");
        }
        Self { directory, calls }
    }

    /// Returns the `PATH` vaht is started with: the programs first.
    pub(crate) fn path(&self) -> String {
        format!(
            "{}:{}",
            self.directory.path().display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }
}

/// Runs `vaht <arguments>`, which must succeed, and returns what it printed.
pub(crate) fn done(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = message(vaht, arguments);
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).expect("a command's output is UTF-8")
}

/// Runs `vaht <arguments>`, which must fail, and returns why it says it did.
pub(crate) fn refused(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = message(vaht, arguments);
    assert!(!output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stderr).expect("a command's output is UTF-8")
}

/// Returns settings with which every output shows an interface variant that says
/// `said`, such as `taskbar.edge = "top"`.
pub(crate) fn interface_variant(said: &str) -> String {
    format!("[interface]\nvariant = \"mine\"\n[interface_variants.mine]\n{said}\n")
}
