//! `vaht doctor`: whether vaht and the machine are set up to work together.
//!
//! It is one report to paste into a bug report.
//!
//! The checks are plain decisions over what the machine says
//! ([`Machine`]: variables, programs, files), so tests give them any
//! machine; [`Doctor`] asks, and keeps the [`Finding`]s. What the running
//! vaht knows comes over its IPC socket, and a vaht that does not run is a
//! finding too, not an error.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rustix::buffer::spare_capacity;
use vaht_compositor::{
    ComputerAlias, Config, NotificationDaemonChoice, ProgramChoice, ProgramFinder, ProgramRole,
};
use vaht_ipc::{OutputDescription, Reply, ThisComputer};

use crate::message::OutputFormat;

/// How many lines of the log's trouble the report shows.
const LOG_LINE_COUNT: usize = 20;

/// Notification daemons.
const NOTIFICATION_DAEMONS: [&str; 4] = ["dunst", "mako", "swaync", "fnott"];

/// Where D-Bus services are described.
///
/// A notification daemon with a file here that names
/// `org.freedesktop.Notifications` starts when the first notification is sent.
const BUS_SERVICE_DIRECTORIES: [&str; 2] = [
    "/usr/share/dbus-1/services",
    "/usr/local/share/dbus-1/services",
];

/// The bus name notification daemons own.
const NOTIFICATION_BUS_NAME: &str = "org.freedesktop.Notifications";

/// Where `xdg-desktop-portal-wlr` is installed: it is not on `PATH`.
const PORTAL_LOCATIONS: [&str; 2] = [
    "/usr/lib/xdg-desktop-portal-wlr",
    "/usr/libexec/xdg-desktop-portal-wlr",
];

/// What a finding says about what it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// As it should be.
    Ok,
    /// Something is missing or wrong, and something will not work.
    Warning,
    /// A fact, neither good nor bad.
    Note,
}

impl Status {
    /// Returns the word the JSON report writes it as.
    const fn word(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Note => "note",
        }
    }

    /// Returns the mark the text report writes before it.
    const fn mark(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warning => "WARN",
            Self::Note => "    ",
        }
    }
}

/// The part of the report a finding is in, in the order of the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// The running vaht and this command.
    Versions,
    /// The login session vaht runs in.
    Session,
    /// The graphics hardware and drivers, and what vaht made of them.
    Graphics,
    /// The configuration files.
    Configuration,
    /// Programs vaht works with.
    Companions,
    /// What vaht's log recorded.
    Log,
}

impl Section {
    /// Returns its heading.
    const fn title(self) -> &'static str {
        match self {
            Self::Versions => "Versions",
            Self::Session => "Session",
            Self::Graphics => "Graphics",
            Self::Configuration => "Configuration",
            Self::Companions => "Companions",
            Self::Log => "Log",
        }
    }
}

/// One thing the report says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Where in the report it goes.
    pub section: Section,
    /// What it says of what it found.
    pub status: Status,
    /// What it found.
    pub message: String,
}

/// What the machine tells: the world the checks read, which tests replace.
pub trait Machine {
    /// Returns the environment variable `name`.
    fn variable(&self, name: &str) -> Option<String>;
    /// Returns whether the program `name` is on `PATH`.
    fn has_program(&self, name: &str) -> bool;
    /// Returns whether a file or directory is at `path`.
    fn exists(&self, path: &Path) -> bool;
    /// Returns the text of the file at `path`.
    fn read_text(&self, path: &Path) -> Option<String>;
    /// Returns the name of what the symbolic link at `path` points to.
    fn link_target_name(&self, path: &Path) -> Option<String>;
    /// Returns the names in the directory at `path`, sorted.
    fn entries(&self, path: &Path) -> Vec<String>;
    /// Returns the rights the program at `path` runs with that others lack, as
    /// the file system keeps them; none if it has none.
    fn capabilities(&self, path: &Path) -> Option<Vec<u8>>;
}

/// This machine.
#[derive(Debug, Clone, Copy, Default)]
pub struct ThisMachine;

impl Machine for ThisMachine {
    fn variable(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|value| !value.is_empty())
    }

    fn has_program(&self, name: &str) -> bool {
        std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|directory| directory.join(name).is_file())
        })
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn link_target_name(&self, path: &Path) -> Option<String> {
        let target = std::fs::read_link(path).ok()?;
        Some(target.file_name()?.to_str()?.to_owned())
    }

    fn entries(&self, path: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    }

    fn capabilities(&self, path: &Path) -> Option<Vec<u8>> {
        /// More than the kernel's longest form of them, in bytes.
        const LONGEST: usize = 64;
        let mut kept = Vec::with_capacity(LONGEST);
        rustix::fs::getxattr(path, "security.capability", spare_capacity(&mut kept)).ok()?;
        Some(kept)
    }
}

/// Returns whether `capabilities`, as the file system keeps them, let a program
/// run ahead of others (`CAP_SYS_NICE`).
fn let_run_ahead(capabilities: &[u8]) -> bool {
    /// The right's number, as the kernel numbers them.
    const SYS_NICE: u32 = 23;
    // A version, then the first 32 rights as bits, both little-endian.
    capabilities
        .get(4..8)
        .and_then(|rights| rights.try_into().ok())
        .is_some_and(|rights| u32::from_le_bytes(rights) & (1 << SYS_NICE) != 0)
}

/// What the running vaht answered to a request for diagnostics.
#[derive(Debug, Clone, PartialEq)]
pub struct RunningVaht {
    /// Its package version.
    pub version: String,
    /// Where it shows frames.
    pub backend: String,
    /// Whether a laptop's lid is closed.
    pub is_lid_closed: bool,
    /// The backlight it sets, if there is one.
    pub backlight: Option<String>,
    /// The X11 display it serves, if Xwayland runs.
    pub xwayland_display: Option<String>,
    /// Every output the running vaht has, as it described them.
    pub outputs: Vec<OutputDescription>,
}

impl RunningVaht {
    /// Asks the running vaht what it knows, as a person can read it.
    ///
    /// The reason it could not be asked is the error.
    ///
    /// # Errors
    ///
    /// Returns why not: no vaht runs, or it answered something else.
    pub fn ask() -> Result<Self, String> {
        let mut client = vaht_ipc::Client::connect_from_environment()
            .map_err(|error| format!("vaht is not reachable: {error}"))?;
        let diagnostics = client
            .request(&vaht_ipc::Request::Diagnostics {})
            .map_err(|error| error.to_string())?;
        let outputs = client
            .request(&vaht_ipc::Request::Outputs {})
            .map_err(|error| error.to_string())?;
        match (diagnostics, outputs) {
            (
                Reply::Diagnostics {
                    version,
                    backend,
                    is_lid_closed,
                    backlight,
                    xwayland_display,
                    ..
                },
                Reply::Outputs { outputs, .. },
            ) => Ok(Self {
                version,
                backend,
                is_lid_closed,
                backlight,
                xwayland_display,
                outputs,
            }),
            (other, _) => Err(format!("vaht answered something else: {other:?}")),
        }
    }
}

/// The report: asks the machine, and keeps what it finds.
#[derive(Debug)]
pub struct Doctor<'machine, M: Machine> {
    /// The machine asked.
    machine: &'machine M,
    /// What was found, in the order of the report.
    findings: Vec<Finding>,
}

impl<'machine, M: Machine> Doctor<'machine, M> {
    /// Starts a report about `machine`.
    pub const fn new(machine: &'machine M) -> Self {
        Self {
            machine,
            findings: Vec::new(),
        }
    }

    /// Returns what was found, in order.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Returns whether anything found is a warning.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.status == Status::Warning)
    }

    /// Notes what was found.
    fn note(&mut self, section: Section, status: Status, message: impl Into<String>) {
        self.findings.push(Finding {
            section,
            status,
            message: message.into(),
        });
    }

    /// Checks the login session: a Wayland session, and vaht reachable
    /// from it.
    pub fn check_session(&mut self) {
        match self.machine.variable("XDG_SESSION_TYPE").as_deref() {
            Some("wayland") => {
                self.note(Section::Session, Status::Ok, "XDG_SESSION_TYPE is wayland");
            }
            Some(other) => self.note(
                Section::Session,
                Status::Note,
                format!(
                    "XDG_SESSION_TYPE is {other}; run from a terminal inside vaht, or start \
                     vaht from a login console"
                ),
            ),
            None => self.note(
                Section::Session,
                Status::Note,
                "XDG_SESSION_TYPE is not set (a login shell or a session manager sets it)",
            ),
        }
        match self.machine.variable("WAYLAND_DISPLAY") {
            Some(display) => self.note(
                Section::Session,
                Status::Ok,
                format!("WAYLAND_DISPLAY is {display}"),
            ),
            None => self.note(
                Section::Session,
                Status::Warning,
                "WAYLAND_DISPLAY is not set: this shell is not inside a Wayland session",
            ),
        }
        if let Some(desktop) = self.machine.variable("XDG_CURRENT_DESKTOP") {
            let status = if desktop.contains("vaht") {
                Status::Ok
            } else {
                Status::Note
            };
            self.note(
                Section::Session,
                status,
                format!("XDG_CURRENT_DESKTOP is {desktop}"),
            );
        }
    }

    /// Checks that the vaht at `program` may run ahead of other programs, which
    /// installing it allows and building it does not.
    pub fn check_priority(&mut self, program: &Path) {
        let program_name = program.display();
        if self
            .machine
            .capabilities(program)
            .is_some_and(|capabilities| let_run_ahead(&capabilities))
        {
            self.note(
                Section::Session,
                Status::Ok,
                format!("{program_name} may handle input and draw ahead of other programs"),
            );
        } else {
            self.note(
                Section::Session,
                Status::Warning,
                format!(
                    "{program_name} may not run ahead of other programs, so frames may be late \
                     while a game keeps every processor busy: \
                     sudo setcap cap_sys_nice+ep {program_name}"
                ),
            );
        }
    }

    /// Checks the graphics hardware: each card's driver, and what NVIDIA's
    /// needs of the kernel.
    pub fn check_graphics_hardware(&mut self) {
        let drm = Path::new("/sys/class/drm");
        let cards: Vec<String> = self
            .machine
            .entries(drm)
            .into_iter()
            .filter(|name| name.starts_with("card") && !name.contains('-'))
            .collect();
        if cards.is_empty() {
            self.note(
                Section::Graphics,
                Status::Warning,
                "no graphics card is listed in /sys/class/drm",
            );
        }
        let mut has_nvidia = false;
        for card in &cards {
            let driver = self
                .machine
                .link_target_name(&drm.join(card).join("device/driver"))
                .unwrap_or_else(|| "unknown".to_owned());
            has_nvidia |= driver == "nvidia";
            self.note(
                Section::Graphics,
                Status::Note,
                format!("{card} uses the {driver} driver"),
            );
        }
        if has_nvidia {
            self.check_nvidia();
        }
    }

    /// Checks what NVIDIA's driver needs: a version, and kernel mode
    /// setting, without which no compositor can show frames.
    fn check_nvidia(&mut self) {
        let version = self
            .machine
            .read_text(Path::new("/proc/driver/nvidia/version"))
            .and_then(|text| {
                text.lines()
                    .find(|line| line.contains("Kernel Module"))
                    .map(|line| line.trim().to_owned())
            });
        if let Some(version) = version {
            self.note(Section::Graphics, Status::Note, version);
        }
        let modeset = self
            .machine
            .read_text(Path::new("/sys/module/nvidia_drm/parameters/modeset"));
        match modeset.as_deref().map(str::trim) {
            Some("Y") => self.note(Section::Graphics, Status::Ok, "nvidia_drm.modeset is on"),
            Some(_) | None => self.note(
                Section::Graphics,
                Status::Warning,
                "nvidia_drm.modeset is not on: add nvidia_drm.modeset=1 to the kernel command line",
            ),
        }
    }

    /// Reports what the running vaht said, or why it could not be asked.
    pub fn check_running(&mut self, running: &Result<RunningVaht, String>, local_version: &str) {
        let running = match running {
            Ok(running) => running,
            Err(reason) => {
                self.note(Section::Versions, Status::Warning, reason.clone());
                return;
            }
        };
        let status = if running.version == local_version {
            Status::Ok
        } else {
            Status::Warning
        };
        let advice = if status == Status::Warning {
            ": the running vaht is older or newer than this command; restart vaht after an update"
        } else {
            ""
        };
        self.note(
            Section::Versions,
            status,
            format!(
                "this command is {local_version}, the running vaht is {}{advice}",
                running.version
            ),
        );
        self.note(
            Section::Graphics,
            Status::Note,
            format!("vaht shows frames with the {} backend", running.backend),
        );
        for output in running.outputs.iter().filter(|output| output.is_enabled) {
            let how = if output.is_scanned_out {
                "a program's own buffer is shown with no copy (direct scanout)"
            } else {
                "frames are composed by the GPU"
            };
            let mode = output.mode.map_or_else(String::new, |mode| {
                format!(
                    " {}x{}@{}",
                    mode.width,
                    mode.height,
                    f64::from(mode.refresh_millihertz) / 1000.0
                )
            });
            self.note(
                Section::Graphics,
                Status::Note,
                format!("{}{mode}: {how}", output.connector),
            );
        }
        if running.is_lid_closed {
            self.note(Section::Graphics, Status::Note, "the laptop lid is closed");
        }
        match &running.backlight {
            Some(name) => self.note(
                Section::Graphics,
                Status::Ok,
                format!("backlight {name} found: brightness keys work"),
            ),
            None => self.note(Section::Graphics, Status::Note, "no backlight found"),
        }
        match &running.xwayland_display {
            Some(display) => self.note(
                Section::Companions,
                Status::Ok,
                format!("Xwayland serves X11 programs on {display}"),
            ),
            None => self.note(
                Section::Companions,
                Status::Note,
                "Xwayland is not running: X11 programs cannot start until it is (--no-xwayland \
                 turns it off)",
            ),
        }
    }

    /// Reports the configuration's `problems`.
    pub fn check_configuration(&mut self, directory: &Path, problems: &[String]) {
        if problems.is_empty() {
            self.note(
                Section::Configuration,
                Status::Ok,
                format!("the configuration in {} is valid", directory.display()),
            );
        }
        for problem in problems {
            self.note(Section::Configuration, Status::Warning, problem.clone());
        }
    }

    /// Reports what output profiles call this computer.
    pub fn check_computer(&mut self, computer: &ThisComputer) {
        let status = match computer {
            ThisComputer::Alias { .. } | ThisComputer::HostName { .. } => Status::Ok,
            ThisComputer::Nothing { .. } => Status::Warning,
        };
        let meaning = if computer.name().is_some() {
            ""
        } else {
            "; only output profiles for any computer are used (`vaht computer name` gives it one)"
        };
        self.note(
            Section::Configuration,
            status,
            format!("output profiles know this computer as {computer}{meaning}"),
        );
    }

    /// Checks the programs vaht works with.
    pub fn check_companions(&mut self) {
        let portal_installed = PORTAL_LOCATIONS
            .iter()
            .any(|location| self.machine.exists(Path::new(location)));
        self.note(
            Section::Companions,
            if portal_installed {
                Status::Ok
            } else {
                Status::Warning
            },
            if portal_installed {
                "xdg-desktop-portal-wlr is installed: screen sharing works"
            } else {
                "xdg-desktop-portal-wlr is not installed: screen sharing in browsers will not work"
            },
        );
        self.check_notification_daemon();
        self.note_one_of(
            &["pactl"],
            "pactl, which vaht-audio uses",
            "pactl is not installed: vaht-audio cannot switch the sound output",
            Status::Note,
        );
        self.note_one_of(
            &["playerctl"],
            "playerctl, which the default media keys run (vaht starts playerctld with the session)",
            "playerctl is not installed: the default media keys do nothing",
            Status::Note,
        );
        self.note_one_of(
            &["grim"],
            "grim, which takes screenshots of regions",
            "grim is not installed: only vaht's own screenshot action takes screenshots",
            Status::Note,
        );
    }

    /// Reports the terminal, web browser and screen locker that the
    /// `terminal`, `browser` and `lock` actions start.
    ///
    /// It says what each is, how it was found, and how to name another.
    pub fn check_programs(
        &mut self,
        finder: &ProgramFinder,
        choice: impl Fn(ProgramRole) -> ProgramChoice,
    ) {
        for role in ProgramRole::ALL {
            match finder.find(role, &choice(role)) {
                Some(found) => self.note(
                    Section::Companions,
                    Status::Ok,
                    format!(
                        "the {} the `{}` action starts: {}",
                        role.description(),
                        role.action_name(),
                        found.describe(role)
                    ),
                ),
                None => self.note(
                    Section::Companions,
                    Status::Warning,
                    format!(
                        "no {} was found, so the `{}` action starts nothing: set {} in \
                         [programs] of settings.toml to a command line",
                        role.description(),
                        role.action_name(),
                        role.setting_name()
                    ),
                ),
            }
        }
    }

    /// Reports which notification daemon vaht starts with the session, as
    /// `notifications` in `[programs]` chooses.
    ///
    /// With mako chosen, it notes another daemon installed: one the person
    /// starts themselves from the autostart script would lose to mako.
    pub fn check_notification_start(
        &mut self,
        finder: &ProgramFinder,
        choice: &NotificationDaemonChoice,
    ) {
        match choice {
            NotificationDaemonChoice::Auto => {
                if finder.notification_daemon_command(choice).is_some() {
                    let others: Vec<&str> = NOTIFICATION_DAEMONS
                        .iter()
                        .copied()
                        .filter(|daemon| *daemon != "mako" && self.machine.has_program(daemon))
                        .collect();
                    if others.is_empty() {
                        self.note(
                            Section::Companions,
                            Status::Ok,
                            "vaht starts mako with the session",
                        );
                    } else {
                        self.note(
                            Section::Companions,
                            Status::Note,
                            format!(
                                "vaht starts mako with the session, and {} is installed too: \
                                 if the autostart script starts it, set notifications = \"none\" \
                                 in [programs] of settings.toml, or it loses to mako",
                                others.join(", ")
                            ),
                        );
                    }
                } else {
                    self.note(
                        Section::Companions,
                        Status::Note,
                        "mako is not installed, so vaht starts no notification daemon: the bus \
                         starts an installed one when the first notification is sent",
                    );
                }
            }
            NotificationDaemonChoice::NoDaemon => self.note(
                Section::Companions,
                Status::Note,
                "vaht starts no notification daemon (notifications = \"none\" in [programs]): \
                 start your own from the autostart script, or the bus starts an installed one",
            ),
            NotificationDaemonChoice::CommandLine(command_line) => self.note(
                Section::Companions,
                Status::Ok,
                format!(
                    "vaht starts {command_line} with the session (notifications in [programs])"
                ),
            ),
        }
    }

    /// Checks that a notification daemon is installed, and whether the bus
    /// starts it, or the autostart script must.
    fn check_notification_daemon(&mut self) {
        let Some(daemon) = NOTIFICATION_DAEMONS
            .iter()
            .find(|program| self.machine.has_program(program))
        else {
            self.note(
                Section::Companions,
                Status::Warning,
                "no notification daemon is installed (one of dunst, mako, swaync or fnott)",
            );
            return;
        };
        if self.bus_starts_notification_daemon() {
            self.note(
                Section::Companions,
                Status::Ok,
                format!("a notification daemon is installed ({daemon}), and starts when needed"),
            );
        } else {
            self.note(
                Section::Companions,
                Status::Note,
                format!(
                    "a notification daemon is installed ({daemon}), but nothing starts it: \
                     run it from the autostart script"
                ),
            );
        }
    }

    /// Returns whether a D-Bus service file makes the bus start a
    /// notification daemon when it is first needed.
    fn bus_starts_notification_daemon(&self) -> bool {
        let names_it = format!("Name={NOTIFICATION_BUS_NAME}");
        BUS_SERVICE_DIRECTORIES.iter().any(|directory| {
            let directory = Path::new(directory);
            self.machine.entries(directory).iter().any(|entry| {
                self.machine
                    .read_text(&directory.join(entry))
                    .is_some_and(|text| text.lines().any(|line| line.trim() == names_it))
            })
        })
    }

    /// Notes which of `programs` is installed, described as `what`, or
    /// `missing` with `status` when none is.
    fn note_one_of(&mut self, programs: &[&str], what: &str, missing: &str, status: Status) {
        match programs
            .iter()
            .find(|program| self.machine.has_program(program))
        {
            Some(program) => self.note(
                Section::Companions,
                Status::Ok,
                format!("{what} is installed ({program})"),
            ),
            None => self.note(Section::Companions, status, missing),
        }
    }

    /// Reports vaht's log: where it is, and the last warnings and errors.
    pub fn check_log(&mut self, path: Option<&Path>) {
        let Some(path) = path else {
            self.note(
                Section::Log,
                Status::Note,
                "no log directory could be found",
            );
            return;
        };
        let Some(text) = self.machine.read_text(path) else {
            self.note(
                Section::Log,
                Status::Note,
                format!("no log at {}", path.display()),
            );
            return;
        };
        self.note(
            Section::Log,
            Status::Note,
            format!("the log is {}", path.display()),
        );
        let trouble: Vec<&str> = text
            .lines()
            .filter(|line| line.contains(" WARN ") || line.contains(" ERROR "))
            .collect();
        if trouble.is_empty() {
            self.note(
                Section::Log,
                Status::Ok,
                "the log has no warnings or errors",
            );
        }
        let skipped = trouble.len().saturating_sub(LOG_LINE_COUNT);
        for line in &trouble[skipped..] {
            self.note(Section::Log, Status::Note, (*line).to_owned());
        }
    }

    /// Returns the findings by section, each section's in the order found.
    fn ordered(&self) -> Vec<&Finding> {
        let mut findings: Vec<&Finding> = self.findings.iter().collect();
        findings.sort_by_key(|finding| finding.section);
        findings
    }

    /// Returns the report as text, a heading over each part's findings.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut current = None;
        for finding in self.ordered() {
            if current != Some(finding.section) {
                if current.is_some() {
                    text.push('\n');
                }
                writeln!(text, "{}", finding.section.title())
                    .expect("writing to a String cannot fail");
                current = Some(finding.section);
            }
            writeln!(text, "  {} {}", finding.status.mark(), finding.message)
                .expect("writing to a String cannot fail");
        }
        text
    }

    /// Returns the report as JSON: a list of `{section, status, message}`.
    #[must_use]
    pub fn json(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.ordered()
                .into_iter()
                .map(|finding| {
                    serde_json::json!({
                        "section": finding.section.title().to_lowercase(),
                        "status": finding.status.word(),
                        "message": finding.message,
                    })
                })
                .collect(),
        )
    }

    /// Returns the findings of `section`.
    #[cfg(test)]
    fn of(&self, section: Section) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|finding| finding.section == section)
            .collect()
    }
}

/// Prints the report of this machine and the running vaht, as JSON when
/// `format` is JSON; fails when anything warns.
#[must_use]
pub fn run(
    config_directory: &Path,
    log_directory: Option<PathBuf>,
    format: OutputFormat,
) -> ExitCode {
    let machine = ThisMachine;
    let mut doctor = Doctor::new(&machine);
    doctor.check_session();
    if let Ok(program) = std::env::current_exe() {
        doctor.check_priority(&program);
    }
    doctor.check_running(&RunningVaht::ask(), crate::arguments::PACKAGE_VERSION);
    doctor.check_graphics_hardware();
    doctor.check_configuration(config_directory, &Config::problems(config_directory));
    doctor.check_computer(&ComputerAlias::this_computer());
    doctor.check_companions();
    // A configuration that does not load is reported above; the programs are
    // reported as the built-in settings would start them.
    let config = Config::load(config_directory).unwrap_or_else(|_unloadable| Config::built_in());
    doctor.check_programs(&ProgramFinder::from_environment(), |role| {
        config.program_choice(role).clone()
    });
    doctor.check_notification_start(
        &ProgramFinder::from_environment(),
        config.notification_daemon_choice(),
    );
    doctor.check_log(log_file(log_directory).as_deref());
    if format == OutputFormat::Json {
        crate::terminal::print(&format!("{:#}\n", doctor.json()));
    } else {
        crate::terminal::print(&doctor.text());
    }
    if doctor.has_warnings() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Where vaht's log file is, if a directory for it can be found: the one
/// given, else the state directory.
#[must_use]
pub fn log_file(directory: Option<PathBuf>) -> Option<PathBuf> {
    directory
        .or_else(|| vaht_ipc::places::vaht_directories().get_state_home())
        .map(|directory| directory.join(crate::logging::RotatingFile::FILE_NAME))
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;

    /// A machine of a test's own making.
    #[derive(Default)]
    struct FakeMachine {
        variables: HashMap<String, String>,
        programs: HashSet<String>,
        files: HashMap<PathBuf, String>,
        links: HashMap<PathBuf, String>,
        directories: HashMap<PathBuf, Vec<String>>,
        capabilities: HashMap<PathBuf, Vec<u8>>,
    }

    impl Machine for FakeMachine {
        fn variable(&self, name: &str) -> Option<String> {
            self.variables.get(name).cloned()
        }
        fn has_program(&self, name: &str) -> bool {
            self.programs.contains(name)
        }
        fn exists(&self, path: &Path) -> bool {
            self.files.contains_key(path)
        }
        fn read_text(&self, path: &Path) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn link_target_name(&self, path: &Path) -> Option<String> {
            self.links.get(path).cloned()
        }
        fn entries(&self, path: &Path) -> Vec<String> {
            self.directories.get(path).cloned().unwrap_or_default()
        }
        fn capabilities(&self, path: &Path) -> Option<Vec<u8>> {
            self.capabilities.get(path).cloned()
        }
    }

    fn statuses(doctor: &Doctor<'_, FakeMachine>, section: Section) -> Vec<Status> {
        doctor
            .of(section)
            .iter()
            .map(|found| found.status)
            .collect()
    }

    #[test]
    fn a_computer_without_a_name_is_a_warning_and_one_with_any_is_not() {
        let machine = FakeMachine::default();
        let mut doctor = Doctor::new(&machine);
        doctor.check_computer(&ThisComputer::HostName {
            name: "legion".parse().expect("a name"),
        });
        assert!(!doctor.has_warnings());
        doctor.check_computer(&ThisComputer::default());
        assert!(doctor.has_warnings());
        let said = &doctor.findings()[1].message;
        assert!(said.contains("vaht computer name"), "{said}");
    }

    #[test]
    fn a_shell_outside_a_wayland_session_is_warned_about() {
        let machine = FakeMachine::default();
        let mut doctor = Doctor::new(&machine);
        doctor.check_session();
        assert!(doctor.has_warnings());
        assert!(doctor.text().contains("WAYLAND_DISPLAY is not set"));
    }

    #[test]
    fn a_wayland_session_is_fine() {
        let mut machine = FakeMachine::default();
        machine
            .variables
            .insert("XDG_SESSION_TYPE".to_owned(), "wayland".to_owned());
        machine
            .variables
            .insert("WAYLAND_DISPLAY".to_owned(), "wayland-1".to_owned());
        let mut doctor = Doctor::new(&machine);
        doctor.check_session();
        assert!(!doctor.has_warnings());
    }

    #[test]
    fn a_vaht_that_may_not_run_ahead_is_warned_about_with_what_allows_it() {
        let program = Path::new("/usr/bin/vaht");
        // As `setcap cap_sys_nice+ep` and `setcap cap_net_raw+ep` write them.
        let version = [1, 0, 0, 2];
        let nice = [&version[..], &[0, 0, 0x80, 0], &[0; 12]].concat();
        let raw_network = [&version[..], &[0, 0x20, 0, 0], &[0; 12]].concat();
        for (capabilities, is_warned) in
            [(None, true), (Some(raw_network), true), (Some(nice), false)]
        {
            let mut machine = FakeMachine::default();
            machine
                .capabilities
                .extend(capabilities.map(|kept| (program.to_owned(), kept)));
            let mut doctor = Doctor::new(&machine);
            doctor.check_priority(program);
            assert_eq!(doctor.has_warnings(), is_warned);
            assert_eq!(
                doctor
                    .text()
                    .contains("sudo setcap cap_sys_nice+ep /usr/bin/vaht"),
                is_warned
            );
        }
    }

    #[test]
    fn nvidia_without_kernel_mode_setting_is_warned_about() {
        let mut machine = FakeMachine::default();
        machine.directories.insert(
            PathBuf::from("/sys/class/drm"),
            vec!["card1".to_owned(), "card1-DP-1".to_owned()],
        );
        machine.links.insert(
            PathBuf::from("/sys/class/drm/card1/device/driver"),
            "nvidia".to_owned(),
        );
        let mut doctor = Doctor::new(&machine);
        doctor.check_graphics_hardware();
        assert_eq!(
            statuses(&doctor, Section::Graphics),
            [Status::Note, Status::Warning]
        );
        machine.files.insert(
            PathBuf::from("/sys/module/nvidia_drm/parameters/modeset"),
            "Y\n".to_owned(),
        );
        let mut doctor = Doctor::new(&machine);
        doctor.check_graphics_hardware();
        assert!(!doctor.has_warnings());
    }

    #[test]
    fn a_vaht_that_does_not_run_is_a_finding_not_a_failure() {
        let machine = FakeMachine::default();
        let mut doctor = Doctor::new(&machine);
        doctor.check_running(&Err("vaht is not reachable".to_owned()), "0.1.0");
        assert_eq!(statuses(&doctor, Section::Versions), [Status::Warning]);
    }

    #[test]
    fn a_running_vaht_of_another_version_is_warned_about() {
        let machine = FakeMachine::default();
        let running = RunningVaht {
            version: "0.0.9".to_owned(),
            backend: "drm".to_owned(),
            is_lid_closed: false,
            backlight: None,
            xwayland_display: Some(":0".to_owned()),
            outputs: Vec::new(),
        };
        let mut doctor = Doctor::new(&machine);
        doctor.check_running(&Ok(running), "0.1.0");
        assert_eq!(statuses(&doctor, Section::Versions), [Status::Warning]);
    }

    #[test]
    fn companions_missing_are_warned_about_and_those_installed_are_not() {
        let mut machine = FakeMachine::default();
        machine.programs.insert("dunst".to_owned());
        machine.files.insert(
            PathBuf::from("/usr/lib/xdg-desktop-portal-wlr"),
            String::new(),
        );
        let mut doctor = Doctor::new(&machine);
        doctor.check_companions();
        assert!(!doctor.has_warnings(), "{}", doctor.text());
        let bare = FakeMachine::default();
        let mut doctor = Doctor::new(&bare);
        doctor.check_companions();
        let warned = doctor
            .findings()
            .iter()
            .filter(|finding| finding.status == Status::Warning)
            .count();
        assert_eq!(warned, 2);
    }

    #[rstest::rstest]
    #[case::started_by_the_bus(
        Some("[D-BUS Service]\nName=org.freedesktop.Notifications\nExec=/usr/bin/mako\n"),
        Status::Ok
    )]
    #[case::needs_the_autostart_script(
        Some("[D-BUS Service]\nName=org.example.Other\n"),
        Status::Note
    )]
    #[case::no_service_file(None, Status::Note)]
    fn a_notification_daemon_is_noted_started_by_the_bus_or_not(
        #[case] service_file: Option<&str>,
        #[case] expected: Status,
    ) {
        let mut machine = FakeMachine::default();
        machine.programs.insert("mako".to_owned());
        if let Some(text) = service_file {
            machine.directories.insert(
                PathBuf::from("/usr/share/dbus-1/services"),
                vec!["fr.emersion.mako.service".to_owned()],
            );
            machine.files.insert(
                PathBuf::from("/usr/share/dbus-1/services/fr.emersion.mako.service"),
                text.to_owned(),
            );
        }
        let mut doctor = Doctor::new(&machine);
        doctor.check_notification_daemon();
        assert_eq!(statuses(&doctor, Section::Companions), [expected]);
    }

    #[rstest::rstest]
    #[case::mako_alone(&["mako"], NotificationDaemonChoice::Auto, Status::Ok, "starts mako")]
    #[case::mako_and_dunst(
        &["mako", "dunst"],
        NotificationDaemonChoice::Auto,
        Status::Note,
        "dunst is installed too"
    )]
    #[case::no_mako(&["dunst"], NotificationDaemonChoice::Auto, Status::Note, "mako is not installed")]
    #[case::none(&["mako"], NotificationDaemonChoice::NoDaemon, Status::Note, "starts no notification daemon")]
    #[case::command(
        &[],
        NotificationDaemonChoice::CommandLine("dunst".to_owned()),
        Status::Ok,
        "starts dunst"
    )]
    fn the_notification_daemon_vaht_starts_is_reported(
        #[case] installed: &[&str],
        #[case] choice: NotificationDaemonChoice,
        #[case] status: Status,
        #[case] words: &str,
    ) {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        for program in installed {
            let path = directory.path().join(program);
            std::fs::write(&path, "#!/bin/sh\n").expect("a file to find");
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .expect("a file to run");
        }
        let finder = ProgramFinder::new(vec![directory.path().to_path_buf()], vec![], vec![]);
        let mut machine = FakeMachine::default();
        for program in installed {
            machine.programs.insert((*program).to_owned());
        }
        let mut doctor = Doctor::new(&machine);
        doctor.check_notification_start(&finder, &choice);
        assert_eq!(statuses(&doctor, Section::Companions), [status]);
        let text = doctor.text();
        assert!(text.contains(words), "{text}");
    }

    #[test]
    fn each_program_says_how_it_was_found_and_a_missing_one_says_how_to_name_it() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let kitty = directory.path().join("kitty");
        std::fs::write(&kitty, "#!/bin/sh\n").expect("a file to find");
        std::fs::set_permissions(&kitty, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .expect("a file to run");
        let finder = ProgramFinder::new(vec![directory.path().to_path_buf()], vec![], vec![]);
        let machine = FakeMachine::default();
        let mut doctor = Doctor::new(&machine);
        doctor.check_programs(&finder, |role| match role {
            ProgramRole::ScreenLocker => ProgramChoice::CommandLine("my-locker --now".to_owned()),
            ProgramRole::Terminal | ProgramRole::Browser => ProgramChoice::Auto,
        });
        let text = doctor.text();
        assert!(
            text.contains("starts: kitty (the first installed of kitty,"),
            "{text}"
        );
        assert!(
            text.contains("my-locker --now (named by screen_locker in [programs]"),
            "{text}"
        );
        assert!(
            text.contains("set browser in [programs] of settings.toml"),
            "{text}"
        );
    }

    #[test]
    fn only_the_last_lines_of_trouble_in_the_log_are_shown() {
        let mut machine = FakeMachine::default();
        let log: String = (0..30)
            .map(|number| format!("2026-11-29T00:00:00Z  WARN vaht: problem {number}\n"))
            .chain(["2026-11-29T00:00:01Z  INFO vaht: all fine\n".to_owned()])
            .collect();
        machine.files.insert(PathBuf::from("/log/vaht.log"), log);
        let mut doctor = Doctor::new(&machine);
        doctor.check_log(Some(Path::new("/log/vaht.log")));
        let text = doctor.text();
        assert!(text.contains("problem 29"));
        assert!(!text.contains("problem 9\n"));
        assert!(!text.contains("all fine"));
    }

    #[test]
    fn the_report_groups_findings_under_headings_and_writes_json() {
        let machine = FakeMachine::default();
        let mut doctor = Doctor::new(&machine);
        doctor.check_session();
        doctor.check_configuration(Path::new("/config"), &[]);
        let text = doctor.text();
        assert!(text.starts_with("Session\n"));
        assert!(text.contains("\nConfiguration\n"));
        let json = doctor.json();
        assert_eq!(json[0]["section"], "session");
        assert_eq!(json[0]["status"], "note");
    }
}
