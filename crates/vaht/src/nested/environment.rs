//! The environment of a nested vaht and all that runs in it.
//!
//! Nothing there meets the user's own: home, configuration, session bus, sound
//! server and the machine's services are its own or not there.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use vaht_leftovers::PrivatePlace;

/// What the launcher's own environment says that the nested vaht needs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct HostEnvironment {
    /// The user's runtime directory.
    pub(super) runtime_directory: Option<PathBuf>,
    /// The Wayland display to open the window on.
    pub(super) wayland_display: Option<OsString>,
    /// The X11 display, for a host without a Wayland one.
    pub(super) x_display: Option<OsString>,
    /// Where programs are looked for.
    pub(super) path: OsString,
    /// This program, which a script calls as `vaht`.
    pub(super) executable: PathBuf,
}

/// Environment variables to set, and those to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Environment(Vec<(&'static str, Option<OsString>)>);

impl HostEnvironment {
    /// Reads it.
    ///
    /// # Errors
    ///
    /// Returns an error if this program's path cannot be found out.
    pub(super) fn read() -> std::io::Result<Self> {
        let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        Ok(Self {
            runtime_directory: variable("XDG_RUNTIME_DIR").map(PathBuf::from),
            wayland_display: variable("WAYLAND_DISPLAY"),
            x_display: variable("DISPLAY"),
            path: variable("PATH").unwrap_or_default(),
            executable: std::env::current_exe()?,
        })
    }

    /// Returns whether there is a display to open a window on.
    pub(super) const fn has_display(&self) -> bool {
        self.wayland_display.is_some() || self.x_display.is_some()
    }

    /// Returns the `PATH` on which this program is found as `vaht`.
    fn path_with_executable(&self) -> OsString {
        let Some(directory) = self.executable.parent() else {
            return self.path.clone();
        };
        let mut directories: Vec<PathBuf> = std::env::split_paths(&self.path).collect();
        if !directories.iter().any(|known| known == directory) {
            directories.insert(0, directory.to_owned());
        }
        // Only a directory with a colon in its name cannot be on it.
        std::env::join_paths(directories).unwrap_or_else(|_| self.path.clone())
    }
}

impl Environment {
    /// Variables of the user's session that mean nothing in the nested one.
    const REMOVED: [&str; 13] = [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "XDG_ACTIVATION_TOKEN",
        "DESKTOP_STARTUP_ID",
        "WAYLAND_SOCKET",
        "VAHT_SOCKET",
        "VAHT_BACKEND",
        "VAHT_OUTPUTS",
        "VAHT_HEADLESS_OUTPUTS_FILE",
        "NOTIFY_SOCKET",
        // Where programs say how they are launched by systemd.
        "INVOCATION_ID",
    ];

    /// Returns that of everything in `place`, configured by the files in
    /// `configuration`, with its window on `host`'s display.
    pub(super) fn new(host: &HostEnvironment, place: &PrivatePlace, configuration: &Path) -> Self {
        let runtime = place.runtime();
        let absent = |name| Some(socket_address(&runtime.join(name)));
        // A socket's name is in the runtime directory, which is another now.
        let wayland_display = host.wayland_display.as_ref().map(|display| {
            host.runtime_directory
                .as_ref()
                .map_or_else(|| display.clone(), |host| host.join(display).into())
        });
        // Rather than the X11 one, which programs would show their windows on.
        let x_display = host.x_display.clone().filter(|_| wayland_display.is_none());
        let mut variables: Vec<_> = Self::REMOVED.iter().map(|name| (*name, None)).collect();
        variables.extend([
            ("XDG_RUNTIME_DIR", Some(runtime.clone().into())),
            ("HOME", Some(place.home().into())),
            ("PATH", Some(host.path_with_executable())),
            ("WAYLAND_DISPLAY", wayland_display),
            ("DISPLAY", x_display),
            ("VAHT_CONFIG_DIRECTORY", Some(configuration.into())),
            ("VAHT_LOG_DIRECTORY", Some(place.log().into())),
            ("VAHT_JOURNALD", Some("off".into())),
            ("DBUS_SESSION_BUS_ADDRESS", absent("bus")),
            // Through these it would change the machine's: brightness, volume.
            ("DBUS_SYSTEM_BUS_ADDRESS", absent("no-system-bus")),
            ("PULSE_SERVER", absent("no-sound-server")),
        ]);
        Self(variables)
    }

    /// Returns it for the programs shown on the nested vaht's `display`.
    pub(super) fn on(mut self, runtime: &Path, display: &OsString) -> Self {
        self.0
            .retain(|(name, _)| !matches!(*name, "WAYLAND_DISPLAY" | "DISPLAY" | "VAHT_SOCKET"));
        self.0.extend([
            ("WAYLAND_DISPLAY", Some(runtime.join(display).into())),
            ("DISPLAY", None),
            (
                "VAHT_SOCKET",
                Some(vaht_ipc::socket_path(runtime, display).into()),
            ),
        ]);
        self
    }

    /// Returns what `name` is set to.
    pub(super) fn get(&self, name: &str) -> Option<&OsString> {
        self.0
            .iter()
            .find(|(known, _)| *known == name)
            .and_then(|(_, value)| value.as_ref())
    }

    /// Gives it to `command`.
    pub(super) fn apply_to(&self, command: &mut Command) {
        for (name, value) in &self.0 {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
    }
}

/// Returns the D-Bus address of the socket `path`, which `PulseAudio` reads as
/// well.
pub(super) fn socket_address(path: &Path) -> OsString {
    let mut address = OsString::from("unix:path=");
    address.push(path);
    address
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// A host with a Wayland and an X11 display.
    fn host() -> HostEnvironment {
        HostEnvironment {
            runtime_directory: Some("/run/user/1000".into()),
            wayland_display: Some("wayland-1".into()),
            x_display: Some(":0".into()),
            path: "/usr/local/bin:/usr/bin".into(),
            executable: "/usr/bin/vaht".into(),
        }
    }

    /// Returns the environment of a nested vaht on `host`, and its place.
    fn environment(host: &HostEnvironment) -> (Environment, PrivatePlace, tempfile::TempDir) {
        let runtime = tempfile::tempdir().expect("a temporary directory");
        let place =
            PrivatePlace::make(runtime.path(), "vaht-nested").expect("a writable directory");
        let made = Environment::new(host, &place, Path::new("/tutorial"));
        (made, place, runtime)
    }

    #[test]
    fn its_window_is_on_the_hosts_wayland_display() {
        let (made, ..) = environment(&host());
        assert_eq!(
            made.get("WAYLAND_DISPLAY"),
            Some(&"/run/user/1000/wayland-1".into())
        );
        assert_eq!(made.get("DISPLAY"), None);
    }

    #[test]
    fn a_host_of_x11_alone_shows_it_too() {
        let (made, ..) = environment(&HostEnvironment {
            wayland_display: None,
            ..host()
        });
        assert_eq!(made.get("WAYLAND_DISPLAY"), None);
        assert_eq!(made.get("DISPLAY"), Some(&":0".into()));
    }

    #[test]
    fn its_programs_show_on_it_and_not_on_the_host() {
        let (made, place, _runtime) = environment(&host());
        let made = made.on(&place.runtime(), &"wayland-1".into());
        assert_eq!(
            made.get("WAYLAND_DISPLAY"),
            Some(&place.runtime().join("wayland-1").into())
        );
        assert_eq!(made.get("DISPLAY"), None);
        assert_eq!(
            made.get("VAHT_SOCKET"),
            Some(&place.runtime().join("wayland-1.vaht.sock").into())
        );
    }

    #[rstest]
    #[case::installed("/usr/bin/vaht", "/usr/local/bin:/usr/bin")]
    #[case::built("/src/target/debug/vaht", "/src/target/debug:/usr/local/bin:/usr/bin")]
    fn a_script_calls_the_vaht_that_runs_it(#[case] executable: &str, #[case] path: &str) {
        let host = HostEnvironment {
            executable: executable.into(),
            ..host()
        };
        assert_eq!(host.path_with_executable(), path);
    }
}
