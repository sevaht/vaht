//! Finding the programs that fill the roles of terminal, web browser and
//! screen locker (02 §7).
//!
//! The person's keys start these without naming a program. [`ProgramFinder`]
//! reads the machine (`PATH`, `$TERMINAL`, `$BROWSER`, and
//! the desktop's default applications in `mimeapps.list`) and answers with a
//! command line. It is built from plain directories and values, so a test
//! gives it any machine.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::config::{NotificationDaemonChoice, ProgramChoice, ProgramRole};

/// The desktop's name, which names its `<desktop>-mimeapps.list` files.
const DESKTOP_NAME: &str = "vaht";

/// The kinds of link whose default application is the web browser, most
/// specific first.
const BROWSER_MIME_TYPES: [&str; 3] = [
    "x-scheme-handler/https",
    "x-scheme-handler/http",
    "text/html",
];

/// Runs the person's own terminal choice, if the desktop has one.
const TERMINAL_LAUNCHER: &str = "xdg-terminal-exec";

/// How the program for a role was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramSource {
    /// The person named it in `[programs]` of `settings.toml`.
    Chosen,
    /// `$TERMINAL` names it.
    TerminalVariable,
    /// `$BROWSER` lists it.
    BrowserVariable,
    /// `xdg-terminal-exec` starts the desktop's terminal.
    TerminalLauncher,
    /// The desktop's default applications name it.
    DesktopDefault,
    /// It is the first installed of the role's candidates.
    Candidate,
}

impl ProgramSource {
    /// Returns how it was found, in words, for `role`.
    #[must_use]
    pub fn describe(self, role: ProgramRole) -> String {
        match self {
            Self::Chosen => format!(
                "named by {} in [programs] of settings.toml",
                role.setting_name()
            ),
            Self::TerminalVariable => "named by $TERMINAL".to_owned(),
            Self::BrowserVariable => "named by $BROWSER".to_owned(),
            Self::TerminalLauncher => {
                format!("the desktop's terminal, through {TERMINAL_LAUNCHER}")
            }
            Self::DesktopDefault => "the desktop's default web browser (mimeapps.list)".to_owned(),
            Self::Candidate => {
                format!("the first installed of {}", role.candidates().join(", "))
            }
        }
    }
}

/// A program found for a role, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundProgram {
    /// The command line that starts it.
    pub command_line: String,
    /// How it was found.
    pub source: ProgramSource,
}

impl FoundProgram {
    /// Returns what is found for `role`, and how, in one line.
    #[must_use]
    pub fn describe(&self, role: ProgramRole) -> String {
        format!("{} ({})", self.command_line, self.source.describe(role))
    }
}

/// Where a helper program is installed.
#[derive(Debug, Clone, Copy)]
enum HelperPlace {
    /// On `PATH`, by this name.
    OnPath(&'static str),
    /// At the first of these full paths there is a program at: one outside
    /// `PATH`, which each distribution puts somewhere of its own.
    AtOneOf(&'static [&'static str]),
}

/// A program vaht runs at session start when it is installed.
#[derive(Debug, Clone, Copy)]
struct SessionHelper {
    /// Where it is.
    place: HelperPlace,
    /// What its command line has after the program, if anything.
    arguments: Option<&'static str>,
}

/// The programs vaht runs at session start when they are installed.
///
/// `playerctld` makes the default media keys (plain `playerctl`) act on the
/// player used last. `playerctld daemon` asks the bus for it and exits, so
/// running it again, or beside one the user started, does nothing: the daemon
/// owns its bus name without queuing and quits when it is taken.
///
/// polkit-gnome's agent asks for a password when a program wants to do what
/// needs one (mount a disk, change a system setting) through polkit; without
/// an agent the request fails. A session has one agent: a second, beside one
/// the user started, is refused and exits (Arch, Debian and Fedora's paths).
const SESSION_HELPERS: [SessionHelper; 2] = [
    SessionHelper {
        place: HelperPlace::OnPath("playerctld"),
        arguments: Some("daemon"),
    },
    SessionHelper {
        place: HelperPlace::AtOneOf(&[
            "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1",
            "/usr/lib/policykit-1-gnome/polkit-gnome-authentication-agent-1",
            "/usr/libexec/polkit-gnome-authentication-agent-1",
        ]),
        arguments: None,
    },
];

/// Finds the programs that fill the roles.
#[derive(Debug, Clone, Default)]
pub struct ProgramFinder {
    /// The directories programs are looked for in.
    path_directories: Vec<PathBuf>,
    /// The command line `$TERMINAL` names.
    terminal_variable: Option<String>,
    /// What `$BROWSER` names: command lines separated by colons.
    browser_variable: Option<String>,
    /// The configuration directories, the person's first.
    config_directories: Vec<PathBuf>,
    /// The data directories, the person's first.
    data_directories: Vec<PathBuf>,
    /// The directory the full paths of helpers are under: `/`, or a test's
    /// stand-in for it.
    root: PathBuf,
}

/// The program vaht's menu offers for GTK's settings (the theme, icons,
/// cursor and fonts of GTK programs), when it is installed.
///
/// It writes them where GTK on Wayland reads them (`GSettings`, which the
/// GTK portal passes on, and GTK's `settings.ini`), with no desktop's
/// settings daemon.
pub(crate) const GTK_SETTINGS_PROGRAM: &str = "nwg-look";

impl ProgramFinder {
    /// The notification daemon an automatic choice starts.
    ///
    /// It passes clicks on to the programs that sent a notification, and its
    /// own request for the bus name fails, and it exits, when a daemon owns
    /// it: starting it never replaces one.
    const NOTIFICATION_DAEMON: &'static str = "mako";

    /// Creates a finder over these directories, the person's own first.
    ///
    /// Programs are looked for in `path_directories`, and the desktop's
    /// default applications in `config_directories` and `data_directories`.
    #[must_use]
    pub fn new(
        path_directories: Vec<PathBuf>,
        config_directories: Vec<PathBuf>,
        data_directories: Vec<PathBuf>,
    ) -> Self {
        Self {
            path_directories,
            terminal_variable: None,
            browser_variable: None,
            config_directories,
            data_directories,
            root: PathBuf::from("/"),
        }
    }

    /// Returns this finder with helpers' full paths looked for under `root`
    /// in place of `/`.
    #[cfg(test)]
    fn with_root(self, root: PathBuf) -> Self {
        Self { root, ..self }
    }

    /// Creates a finder for the machine vaht runs on, as its environment
    /// describes it.
    #[must_use]
    pub fn from_environment() -> Self {
        let variable = |name| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        let base = vaht_ipc::places::base_directories();
        let path_directories = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        let config_directories = base
            .get_config_home()
            .into_iter()
            .chain(base.get_config_dirs())
            .collect();
        let data_directories = base
            .get_data_home()
            .into_iter()
            .chain(base.get_data_dirs())
            .collect();
        Self::new(path_directories, config_directories, data_directories)
            .with_terminal_variable(variable("TERMINAL"))
            .with_browser_variable(variable("BROWSER"))
    }

    /// Returns the finder with `$TERMINAL` set to `command_line`.
    #[must_use]
    pub fn with_terminal_variable(mut self, command_line: Option<String>) -> Self {
        self.terminal_variable = command_line;
        self
    }

    /// Returns the finder with `$BROWSER` set to `value`.
    #[must_use]
    pub fn with_browser_variable(mut self, value: Option<String>) -> Self {
        self.browser_variable = value;
        self
    }

    /// Returns the program that fills `role`, and how it was found.
    ///
    /// A command line the person gave in `choice` is used as it is. With an
    /// automatic choice it is the program vaht finds, or none when nothing
    /// fits.
    #[must_use]
    pub fn find(&self, role: ProgramRole, choice: &ProgramChoice) -> Option<FoundProgram> {
        match choice {
            ProgramChoice::CommandLine(command_line) => Some(FoundProgram {
                command_line: command_line.clone(),
                source: ProgramSource::Chosen,
            }),
            ProgramChoice::Auto => self.found(role),
        }
    }

    /// Returns the command line that starts the notification daemon `choice`
    /// names, if there is one to start.
    ///
    /// `Auto` is mako, if it is installed.
    #[must_use]
    pub fn notification_daemon_command(&self, choice: &NotificationDaemonChoice) -> Option<String> {
        match choice {
            NotificationDaemonChoice::Auto => self
                .is_installed(Self::NOTIFICATION_DAEMON)
                .then(|| Self::NOTIFICATION_DAEMON.to_owned()),
            NotificationDaemonChoice::NoDaemon => None,
            NotificationDaemonChoice::CommandLine(command_line) => Some(command_line.clone()),
        }
    }

    /// Returns the command lines of the helper programs installed, which vaht
    /// runs at session start.
    ///
    /// A helper keeps a feature of vaht's defaults working: `playerctld` makes
    /// the media keys act on the player used last, and polkit-gnome's agent
    /// asks for the passwords programs need.
    #[must_use]
    pub fn session_helper_commands(&self) -> Vec<String> {
        SESSION_HELPERS
            .iter()
            .filter_map(|helper| {
                let program = self.helper_program(helper.place)?;
                Some(helper.arguments.map_or_else(
                    || program.to_owned(),
                    |arguments| format!("{program} {arguments}"),
                ))
            })
            .collect()
    }

    /// Returns the program a helper at `place` is run as, if it is installed.
    fn helper_program(&self, place: HelperPlace) -> Option<&'static str> {
        match place {
            HelperPlace::OnPath(program) => self.is_installed(program).then_some(program),
            HelperPlace::AtOneOf(paths) => paths
                .iter()
                .copied()
                .find(|path| Self::is_executable(&self.root.join(path.trim_start_matches('/')))),
        }
    }

    /// Returns whether `program` is an executable file on `PATH`, or at the
    /// path it gives.
    #[must_use]
    pub fn is_installed(&self, program: &str) -> bool {
        if program.contains('/') {
            return Self::is_executable(Path::new(program));
        }
        self.path_directories
            .iter()
            .any(|directory| Self::is_executable(&directory.join(program)))
    }

    /// Returns the program vaht finds for `role` on its own.
    fn found(&self, role: ProgramRole) -> Option<FoundProgram> {
        let found = |command_line: String, source| FoundProgram {
            command_line,
            source,
        };
        let preferred = match role {
            ProgramRole::Terminal => self
                .terminal_variable
                .clone()
                .filter(|command_line| self.runs_installed(command_line))
                .map(|command_line| found(command_line, ProgramSource::TerminalVariable))
                .or_else(|| {
                    self.is_installed(TERMINAL_LAUNCHER).then(|| {
                        found(
                            TERMINAL_LAUNCHER.to_owned(),
                            ProgramSource::TerminalLauncher,
                        )
                    })
                }),
            ProgramRole::Browser => self
                .browser_from_variable()
                .map(|command_line| found(command_line, ProgramSource::BrowserVariable))
                .or_else(|| {
                    self.default_browser()
                        .map(|command_line| found(command_line, ProgramSource::DesktopDefault))
                }),
            ProgramRole::ScreenLocker => None,
        };
        preferred.or_else(|| {
            role.candidates()
                .iter()
                .find(|program| self.is_installed(program))
                .map(|program| found((*program).to_owned(), ProgramSource::Candidate))
        })
    }

    /// Returns whether the first word of `command_line` is installed.
    fn runs_installed(&self, command_line: &str) -> bool {
        command_line
            .split_whitespace()
            .next()
            .is_some_and(|program| self.is_installed(program))
    }

    /// Returns the first of the command lines `$BROWSER` lists that runs an
    /// installed program, without its `%s` for the page.
    fn browser_from_variable(&self) -> Option<String> {
        self.browser_variable
            .as_deref()?
            .split(':')
            .find_map(|entry| {
                let command_line = entry.replace("%s", "").trim().to_owned();
                self.runs_installed(&command_line).then_some(command_line)
            })
    }

    /// Returns the command line of the desktop's default web browser, if one
    /// is set and installed.
    fn default_browser(&self) -> Option<String> {
        self.mime_apps_files()
            .iter()
            .filter_map(|file| std::fs::read_to_string(file).ok())
            .flat_map(|text| {
                BROWSER_MIME_TYPES
                    .iter()
                    .flat_map(|mime_type| default_applications(&text, mime_type))
                    .collect::<Vec<_>>()
            })
            .find_map(|desktop_id| {
                let text = self.data_directories.iter().find_map(|directory| {
                    std::fs::read_to_string(directory.join("applications").join(&desktop_id)).ok()
                })?;
                let command_line = entry_command_line(&text)?;
                self.runs_installed(&command_line).then_some(command_line)
            })
    }

    /// Returns the files that say which applications are the defaults, the
    /// ones that win first.
    fn mime_apps_files(&self) -> Vec<PathBuf> {
        let names = [
            format!("{DESKTOP_NAME}-mimeapps.list"),
            "mimeapps.list".to_owned(),
        ];
        let in_configuration = self
            .config_directories
            .iter()
            .flat_map(|directory| names.iter().map(|name| directory.join(name)));
        let in_data = self.data_directories.iter().flat_map(|directory| {
            names
                .iter()
                .map(|name| directory.join("applications").join(name))
        });
        in_configuration.chain(in_data).collect()
    }

    /// Returns whether `path` is a file someone may run.
    fn is_executable(path: &Path) -> bool {
        std::fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
}

/// Returns the desktop entries `mime_apps` makes the defaults for
/// `mime_type`, in order.
fn default_applications(mime_apps: &str, mime_type: &str) -> Vec<String> {
    let mut is_in_defaults = false;
    let mut found = Vec::new();
    for line in mime_apps.lines().map(str::trim) {
        if line.starts_with('[') {
            is_in_defaults = line == "[Default Applications]";
        } else if is_in_defaults
            && let Some((key, value)) = line.split_once('=')
            && key.trim_end() == mime_type
        {
            found.extend(
                value
                    .split(';')
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
            );
        }
    }
    found
}

/// Returns the command line of a desktop entry that needs no terminal.
///
/// It is the entry's `Exec` key without its field codes.
fn entry_command_line(entry: &str) -> Option<String> {
    let mut is_in_entry = false;
    let mut command_line = None;
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            is_in_entry = line == "[Desktop Entry]";
        } else if is_in_entry && let Some((key, value)) = line.split_once('=') {
            match key.trim_end() {
                "Exec" => command_line = Some(without_field_codes(value.trim())),
                "Terminal" if value.trim() == "true" => return None,
                _ => {}
            }
        }
    }
    command_line.filter(|command_line| !command_line.is_empty())
}

/// Returns `exec` without its field codes.
///
/// A field code (`%u`, `%F`) stands for the files and links to open; `%%` is a
/// percent sign.
fn without_field_codes(exec: &str) -> String {
    let mut text = String::with_capacity(exec.len());
    let mut characters = exec.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            text.push(character);
        } else if characters.next() == Some('%') {
            text.push('%');
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// Makes an executable file `name` in `directory`.
    fn install(directory: &Path, name: &str) {
        fs::create_dir_all(directory).expect("the test directory can be made");
        let path = directory.join(name);
        fs::write(&path, "#!/bin/sh\n").expect("the test file can be written");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .expect("the test file can be made executable");
    }

    /// Returns the command line found for `role`, if any.
    fn command_line(
        finder: &ProgramFinder,
        role: ProgramRole,
        choice: &ProgramChoice,
    ) -> Option<String> {
        finder.find(role, choice).map(|found| found.command_line)
    }

    /// A machine with these programs on its `PATH` and nothing else.
    fn machine_with(programs: &[&str]) -> (TempDir, ProgramFinder) {
        let root = TempDir::new().expect("the system's temporary directory takes new directories");
        let bin = root.path().join("bin");
        for program in programs {
            install(&bin, program);
        }
        let finder = ProgramFinder::new(
            vec![bin],
            vec![root.path().join("config")],
            vec![root.path().join("data")],
        )
        .with_root(root.path().to_path_buf());
        (root, finder)
    }

    #[rstest::rstest]
    #[case::auto_with_mako(&["mako", "dunst"], NotificationDaemonChoice::Auto, Some("mako"))]
    #[case::auto_without_mako(&["dunst"], NotificationDaemonChoice::Auto, None)]
    #[case::none(&["mako"], NotificationDaemonChoice::NoDaemon, None)]
    #[case::a_command_line(
        &[],
        NotificationDaemonChoice::CommandLine("dunst -conf x".to_owned()),
        Some("dunst -conf x")
    )]
    fn the_notification_daemon_started_follows_the_choice(
        #[case] installed: &[&str],
        #[case] choice: NotificationDaemonChoice,
        #[case] expected: Option<&str>,
    ) {
        let (_root, finder) = machine_with(installed);
        assert_eq!(
            finder.notification_daemon_command(&choice).as_deref(),
            expected
        );
    }

    #[test]
    fn an_installed_helper_is_run_at_session_start() {
        let (_root, finder) = machine_with(&["playerctld", "kitty"]);
        assert_eq!(finder.session_helper_commands(), ["playerctld daemon"]);
    }

    #[test]
    fn the_polkit_agent_is_run_from_where_the_distribution_put_it() {
        let (root, finder) = machine_with(&[]);
        let agent = "usr/libexec/polkit-gnome-authentication-agent-1";
        install(
            &root.path().join("usr/libexec"),
            "polkit-gnome-authentication-agent-1",
        );
        assert_eq!(finder.session_helper_commands(), [format!("/{agent}")]);
    }

    #[test]
    fn no_helper_is_run_when_none_is_installed() {
        let (_root, finder) = machine_with(&["kitty"]);
        assert_eq!(finder.session_helper_commands(), Vec::<String>::new());
    }

    #[test]
    fn a_terminal_comes_from_the_candidates_in_their_order() {
        let (_root, finder) = machine_with(&["xterm", "alacritty", "foot"]);
        assert_eq!(
            command_line(&finder, ProgramRole::Terminal, &ProgramChoice::Auto),
            Some("foot".to_owned())
        );
    }

    #[test]
    fn kitty_comes_before_foot() {
        let (_root, finder) = machine_with(&["foot", "kitty"]);
        assert_eq!(
            command_line(&finder, ProgramRole::Terminal, &ProgramChoice::Auto),
            Some("kitty".to_owned())
        );
    }

    #[test]
    fn the_terminal_variable_wins_when_its_program_is_installed() {
        let (_root, finder) = machine_with(&["kitty", "wezterm"]);
        let finder = finder.with_terminal_variable(Some("wezterm start".to_owned()));
        assert_eq!(
            command_line(&finder, ProgramRole::Terminal, &ProgramChoice::Auto),
            Some("wezterm start".to_owned())
        );
    }

    #[test]
    fn a_terminal_variable_naming_nothing_installed_is_passed_over() {
        let (_root, finder) = machine_with(&["kitty"]);
        let finder = finder.with_terminal_variable(Some("wezterm".to_owned()));
        assert_eq!(
            command_line(&finder, ProgramRole::Terminal, &ProgramChoice::Auto),
            Some("kitty".to_owned())
        );
    }

    #[test]
    fn the_terminal_launcher_comes_before_the_candidates() {
        let (_root, finder) = machine_with(&["kitty", TERMINAL_LAUNCHER]);
        assert_eq!(
            command_line(&finder, ProgramRole::Terminal, &ProgramChoice::Auto),
            Some(TERMINAL_LAUNCHER.to_owned())
        );
    }

    #[test]
    fn nothing_installed_finds_nothing() {
        let (_root, finder) = machine_with(&[]);
        for role in ProgramRole::ALL {
            assert_eq!(
                command_line(&finder, role, &ProgramChoice::Auto),
                None,
                "{role:?}"
            );
        }
    }

    #[test]
    fn a_command_line_the_person_gives_is_used_without_looking() {
        let (_root, finder) = machine_with(&[]);
        let choice = ProgramChoice::CommandLine("foot -e fish".to_owned());
        assert_eq!(
            command_line(&finder, ProgramRole::Terminal, &choice),
            Some("foot -e fish".to_owned())
        );
    }

    #[test]
    fn a_screen_locker_is_the_first_installed_of_its_candidates() {
        let (_root, finder) = machine_with(&["hyprlock", "gtklock"]);
        assert_eq!(
            command_line(&finder, ProgramRole::ScreenLocker, &ProgramChoice::Auto),
            Some("gtklock".to_owned())
        );
    }

    #[test]
    fn the_desktops_default_browser_runs_without_its_field_codes() {
        let (root, finder) = machine_with(&["brave", "firefox"]);
        let applications = root.path().join("data/applications");
        fs::create_dir_all(&applications).expect("the applications directory can be made");
        fs::write(
            applications.join("brave-browser.desktop"),
            "[Desktop Entry]\nName=Brave\nExec=brave --profile-directory=Default %U\n",
        )
        .expect("the entry can be written");
        let config = root.path().join("config");
        fs::create_dir_all(&config).expect("the configuration directory can be made");
        fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/https=missing.desktop;brave-browser.desktop;\n",
        )
        .expect("the defaults can be written");
        assert_eq!(
            command_line(&finder, ProgramRole::Browser, &ProgramChoice::Auto),
            Some("brave --profile-directory=Default".to_owned())
        );
    }

    #[test]
    fn a_default_browser_that_is_not_installed_falls_back_to_the_candidates() {
        let (root, finder) = machine_with(&["firefox"]);
        let applications = root.path().join("data/applications");
        fs::create_dir_all(&applications).expect("the applications directory can be made");
        fs::write(
            applications.join("brave-browser.desktop"),
            "[Desktop Entry]\nExec=brave %U\n",
        )
        .expect("the entry can be written");
        let config = root.path().join("config");
        fs::create_dir_all(&config).expect("the configuration directory can be made");
        fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/https=brave-browser.desktop\n",
        )
        .expect("the defaults can be written");
        assert_eq!(
            command_line(&finder, ProgramRole::Browser, &ProgramChoice::Auto),
            Some("firefox".to_owned())
        );
    }

    #[test]
    fn the_browser_variable_wins_over_the_desktops_default() {
        let (_root, finder) = machine_with(&["qutebrowser"]);
        let finder = finder.with_browser_variable(Some("w3m:qutebrowser %s".to_owned()));
        assert_eq!(
            command_line(&finder, ProgramRole::Browser, &ProgramChoice::Auto),
            Some("qutebrowser".to_owned())
        );
    }

    #[rstest::rstest]
    #[case::one_code("firefox %u", "firefox")]
    #[case::codes_between("env A=1 app %F --flag", "env A=1 app --flag")]
    #[case::escaped_percent("app --width=100%%", "app --width=100%")]
    #[case::none("app", "app")]
    fn field_codes_are_taken_out_of_an_exec_line(#[case] exec: &str, #[case] expected: &str) {
        assert_eq!(without_field_codes(exec), expected);
    }

    #[test]
    fn an_entry_that_needs_a_terminal_is_no_browser() {
        assert_eq!(
            entry_command_line("[Desktop Entry]\nExec=w3m %u\nTerminal=true\n"),
            None
        );
    }
}
