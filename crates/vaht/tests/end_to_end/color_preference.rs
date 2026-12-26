//! The desktop's dark or light preference: what GTK 3 programs are told of
//! it, and the file chooser's restart to follow it.

use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use vaht_test_support::{HeadlessVaht, TestClient, wait_for_file};

use crate::common::{EXECUTABLE, FakeSessionTools};

/// The desktop's settings with no preference chosen.
const NOTHING_CHOSEN: &str = "[org/gnome/desktop/interface]\nicon-theme='Adwaita'\n";

/// The desktop's settings with dark colors chosen.
const DARK: &str = "[org/gnome/desktop/interface]\ncolor-scheme='prefer-dark'\n";

/// The desktop's settings with light colors chosen.
const LIGHT: &str = "[org/gnome/desktop/interface]\ncolor-scheme='prefer-light'\n";

/// The application id of the file chooser's windows.
const FILE_CHOOSER_APP_ID: &str = "xdg-desktop-portal-gtk";

/// Logged once an announcement of the portal's was acted on.
const ANNOUNCEMENT_FOLLOWED: &str = "the portal's color preference is followed";

/// Starts a vaht that runs its session, with the desktop's `settings` and the
/// `autostart` script; `environment` is set for it.
///
/// Its `PATH` has [`FakeSessionTools`], for the user's service manager.
fn start_session(settings: &str, autostart: &str, environment: &[(&str, &str)]) -> HeadlessVaht {
    HeadlessVaht::start_with_desktop_settings_and_environment(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                b"[session]\nupdate_activation_environment = \"always\"\n",
            ),
            ("autostart", autostart.as_bytes()),
        ],
        settings,
        environment,
    )
}

/// GTK 3's settings file, in the configuration home.
const GTK_3_SETTINGS: &str = "gtk-3.0/settings.ini";

#[test]
fn gtk_3_programs_start_dark_until_light_is_chosen() {
    let tools = FakeSessionTools::new("0");
    let seen = tools.directory.path().join("seen");
    let vaht = start_session(
        NOTHING_CHOSEN,
        &format!(
            "#!/bin/sh\ncat \"$XDG_CONFIG_HOME/{GTK_3_SETTINGS}\" > {seen}.part; \
             mv {seen}.part {seen}\n",
            seen = seen.display()
        ),
        &[("PATH", &tools.path())],
    );
    assert_eq!(
        wait_for_file(&seen, |_| true),
        "[Settings]\ngtk-application-prefer-dark-theme=1\n",
        "the session's first programs find it"
    );
    vaht.change_desktop_settings(LIGHT);
    let settings = vaht.configuration_home().join(GTK_3_SETTINGS);
    wait_for_file(&settings, |text| {
        text == "[Settings]\ngtk-application-prefer-dark-theme=0\n"
    });
}

#[test]
fn a_vaht_beside_another_session_leaves_gtk_3s_settings_alone() {
    let vaht = HeadlessVaht::start_with_desktop_settings_and_environment(
        Path::new(EXECUTABLE),
        &[],
        DARK,
        &[],
    );
    vaht.change_desktop_settings(LIGHT);
    vaht.wait_for_logged("the desktop's settings are followed", 1);
    vaht.change_desktop_settings(DARK);
    vaht.wait_for_logged("the desktop's settings are followed", 2);
    assert!(!vaht.configuration_home().join(GTK_3_SETTINGS).exists());
}

/// A session bus of a test's own, with a file chooser's program that the bus
/// starts, and a desktop portal that is the test itself.
struct FakePortal {
    /// The bus, stopped when this is dropped.
    daemon: Child,
    /// Holds the bus's files, and what the file chooser's program writes.
    directory: tempfile::TempDir,
    /// The bus's address.
    address: String,
    /// The portal's connection, which owns its name.
    portal: zbus::Connection,
}

impl FakePortal {
    /// The bus name of the file chooser's program.
    const FILE_CHOOSER: &str = "org.freedesktop.impl.portal.desktop.gtk";

    /// Starts the bus and the portal.
    fn start() -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let root = directory.path();
        let program = root.join("file-chooser");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\necho started >> '{}'\nexec dbus-test-tool black-hole --name={}\n",
                root.join(Self::STARTS).display(),
                Self::FILE_CHOOSER
            ),
        )
        .expect("a test's temporary directory takes files");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("the test owns the file it changes");
        std::fs::write(
            root.join("file-chooser.service"),
            format!(
                "[D-BUS Service]\nName={}\nExec={}\n",
                Self::FILE_CHOOSER,
                program.display()
            ),
        )
        .expect("a test's temporary directory takes files");
        std::fs::write(
            root.join("bus.conf"),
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
            .arg(format!("--config-file={}", root.join("bus.conf").display()))
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is installed");
        let mut address = String::new();
        std::io::BufReader::new(daemon.stdout.take().expect("the child's output was piped"))
            .read_line(&mut address)
            .expect("dbus-daemon prints its address");
        let address = address.trim().to_owned();
        let portal = zbus::block_on(async {
            zbus::connection::Builder::address(address.as_str())
                .name("org.freedesktop.portal.Desktop")
                .build()
                .await
        })
        .expect("the test's bus takes the portal");
        Self {
            daemon,
            directory,
            address,
            portal,
        }
    }

    /// The file the file chooser's program adds a line to as it starts.
    const STARTS: &str = "starts";

    /// Returns the file that has a line for each start of the file chooser.
    fn starts(&self) -> PathBuf {
        self.directory.path().join(Self::STARTS)
    }

    /// Waits until the file chooser was started `count` times.
    fn wait_for_starts(&self, count: usize) {
        wait_for_file(&self.starts(), |text| text.lines().count() == count);
    }

    /// Has the bus start the file chooser, as a program's asking for one does.
    fn start_file_chooser(&self) {
        zbus::block_on(async {
            zbus::fdo::DBusProxy::new(&self.portal)
                .await?
                .start_service_by_name(
                    Self::FILE_CHOOSER
                        .try_into()
                        .expect("the name is a bus name"),
                    0,
                )
                .await
        })
        .expect("the bus starts the program");
        self.wait_for_starts(1);
    }

    /// Announces a preference by the portal's number for it: 1 is dark and 2
    /// is light.
    fn announce(&self, number: u32) {
        zbus::block_on(self.portal.emit_signal(
            None::<zbus::names::BusName<'_>>,
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "SettingChanged",
            &(
                "org.freedesktop.appearance",
                "color-scheme",
                zbus::Variant::from(number),
            ),
        ))
        .expect("the bus is running");
    }

    /// Starts a vaht that runs its session on this bus, with dark colors.
    fn start_session(&self, tools: &FakeSessionTools) -> HeadlessVaht {
        let vaht = start_session(
            DARK,
            "#!/bin/sh\n",
            &[
                ("PATH", &tools.path()),
                ("DBUS_SESSION_BUS_ADDRESS", &self.address),
            ],
        );
        vaht.wait_for_logged("the desktop portal is heard", 1);
        vaht
    }
}

impl Drop for FakePortal {
    fn drop(&mut self) {
        // It may have ended already: nothing is left to stop then.
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[test]
fn the_file_chooser_restarts_once_the_portal_announced_the_change() {
    let (tools, portal) = (FakeSessionTools::new("0"), FakePortal::start());
    portal.start_file_chooser();
    let vaht = portal.start_session(&tools);
    vaht.change_desktop_settings(LIGHT);
    vaht.wait_for_logged("GTK 3 told the color preference", 2);
    portal.announce(2);
    portal.wait_for_starts(2);
    vaht.wait_for_logged("the file chooser's program was restarted", 1);
}

#[test]
fn the_file_chooser_restarts_only_after_its_open_window_closes() {
    let (tools, portal) = (FakeSessionTools::new("0"), FakePortal::start());
    portal.start_file_chooser();
    let vaht = portal.start_session(&tools);
    let mut client = TestClient::connect(vaht.socket());
    client.open_window_of_program(FILE_CHOOSER_APP_ID);
    vaht.change_desktop_settings(LIGHT);
    vaht.wait_for_logged("GTK 3 told the color preference", 2);
    portal.announce(2);
    vaht.wait_for_logged(ANNOUNCEMENT_FOLLOWED, 1);
    assert_eq!(
        vaht.logged_count("a session dialog is restarted"),
        vaht.logged_count("dialog=PasswordPrompt"),
        "the file chooser is in use"
    );
    client.close_windows();
    portal.wait_for_starts(2);
}

#[test]
fn a_file_chooser_that_does_not_run_is_not_started() {
    let (tools, portal) = (FakeSessionTools::new("0"), FakePortal::start());
    let vaht = portal.start_session(&tools);
    vaht.change_desktop_settings(LIGHT);
    portal.announce(2);
    vaht.wait_for_logged("the file chooser's program does not run", 1);
    assert!(!portal.starts().exists());
}
