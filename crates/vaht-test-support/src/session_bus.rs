//! A session bus of a test's own, with the programs it starts.

use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// A D-Bus session bus (`dbus-daemon`) that lives as long as this value, and
/// has no program on it but the test's.
#[derive(Debug)]
pub struct SessionBus {
    /// The daemon, stopped when this is dropped.
    daemon: Child,
    /// Holds its socket, its configuration and the programs it starts.
    directory: tempfile::TempDir,
    /// What clients connect to.
    address: String,
}

impl SessionBus {
    /// Starts a bus that starts a program for each of `services`: a bus name,
    /// and the shell script that is to own it, run in the bus's
    /// [directory](Self::directory).
    ///
    /// # Panics
    ///
    /// Panics if `dbus-daemon` cannot be run.
    #[must_use]
    pub fn start(services: &[(&str, &str)]) -> Self {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let root = directory.path();
        for (name, script) in services {
            let program = root.join(name);
            std::fs::write(
                &program,
                format!("#!/bin/sh\ncd '{}'\n{script}\n", root.display()),
            )
            .expect("a test's temporary directory takes files");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
                .expect("the test owns the file it changes");
            std::fs::write(
                root.join(format!("{name}.service")),
                format!("[D-BUS Service]\nName={name}\nExec={}\n", program.display()),
            )
            .expect("a test's temporary directory takes files");
        }
        let configuration = root.join("bus.conf");
        std::fs::write(
            &configuration,
            format!(
                "<busconfig><type>session</type><listen>unix:dir={0}</listen>\
                 <servicedir>{0}</servicedir><policy context=\"default\">\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                 <allow own=\"*\"/></policy></busconfig>",
                root.display()
            ),
        )
        .expect("a test's temporary directory takes files");
        let mut daemon = Command::new("dbus-daemon")
            .args(["--nofork", "--print-address=1"])
            .arg(format!("--config-file={}", configuration.display()))
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is installed");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().expect("the child's output was piped"))
            .read_line(&mut address)
            .expect("dbus-daemon prints its address");
        Self {
            daemon,
            directory,
            address: address.trim().to_owned(),
        }
    }

    /// Returns the address clients connect to, as `DBUS_SESSION_BUS_ADDRESS`
    /// gives it.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Returns the directory the services' programs run in.
    #[must_use]
    pub fn directory(&self) -> &Path {
        self.directory.path()
    }
}

impl Drop for SessionBus {
    fn drop(&mut self) {
        // It may have ended already: nothing is left to stop then.
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
