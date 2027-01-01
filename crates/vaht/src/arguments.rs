//! The command line, as a typed model.
//!
//! The doc comments on these types become `--help`.

mod bindings;
#[cfg(test)]
mod completeness;
mod computer;
mod config;
mod interface;
mod menus;
mod nested;
mod outputs;
mod pointer;
mod rules;
mod style;
mod windows;

use std::collections::BTreeMap;
use std::path::PathBuf;

use vaht_compositor::{BackendChoice, RequestedOutputs, RunOptions};
use vaht_ipc::WindowMatch;

pub use self::bindings::BindingsCommand;
pub use self::computer::ComputerCommand;
pub use self::config::{ConfigCommand, ConfigFileArgument};
use self::config::{parse_config_path, value_of};
pub use self::interface::InterfaceCommand;
pub use self::menus::{MenuActionArgument, MenusCommand};
pub use self::nested::NestedArguments;
pub use self::outputs::{OutputOptions, OutputsCommand, ProfilesCommand, Trial};
pub use self::pointer::{ButtonArgument, FrameArguments, MoveArguments, PointerCommand};
pub use self::rules::RulesCommand;
pub use self::style::StyleCommand;
pub use self::windows::{TargetArguments, parse_command};
use self::windows::{command_of, joined, parse_match};
use crate::logging::{LoggingArguments, PROGRAM_NAME};

/// vaht's package version alone, which the running vaht reports.
pub const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// vaht's version and the commit it was built from (`build.rs`), as
/// `vaht --version` prints them: `0.1.0 (1a2b3c4d5e6f)`.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (", env!("VAHT_COMMIT"), ")");

/// A stacking Wayland compositor descended from Fluxbox.
///
/// Without a subcommand, runs the compositor. `version` and the commands
/// after it, and `config` but for `check` and `schema`, ask the running
/// vaht over its IPC socket (`$VAHT_SOCKET`, or the one beside
/// `$WAYLAND_DISPLAY`) and fail if none runs; the others need no running vaht.
#[derive(Debug, clap::Parser)]
#[command(version = VERSION)]
pub struct Arguments {
    /// What to do instead of running the compositor.
    #[command(subcommand)]
    pub command: Option<Subcommand>,

    /// Where vaht shows its frames.
    #[arg(long, env = "VAHT_BACKEND", value_enum, default_value_t)]
    pub backend: BackendArgument,

    /// The outputs of a nested or headless vaht, from the left: their sizes
    /// (`1920x1080,1280x1024`), or with names too
    /// (`left=960x600,right=960x600`).
    ///
    /// Without it there is one: nested, as large as the window.
    #[arg(long, env = "VAHT_OUTPUTS", value_name = "SIZES")]
    pub outputs: Option<RequestedOutputs>,

    /// Does not start Xwayland, whatever the settings say: no X11
    /// programs.
    #[arg(long)]
    pub no_xwayland: bool,

    /// The directory of the configuration files; by default
    /// `$XDG_CONFIG_HOME/vaht`, normally `~/.config/vaht`.
    #[arg(long, env = "VAHT_CONFIG_DIRECTORY", global = true)]
    pub config_directory: Option<PathBuf>,

    /// For the commands that ask the running vaht: prints its reply as the
    /// JSON it sent, on one line. `actions` prints its list as JSON too.
    #[arg(long, global = true)]
    pub json: bool,

    /// How much diagnostic output to record, and where.
    #[command(flatten)]
    pub logging: LoggingArguments,
}

impl Arguments {
    /// Returns how the compositor should run.
    #[must_use]
    pub fn run_options(&self) -> RunOptions {
        RunOptions {
            backend: self.backend.into(),
            outputs: self.outputs.clone(),
            config_directory: self.config_directory(),
            // Found on PATH, if the running program cannot be.
            executable: std::env::current_exe().unwrap_or_else(|_| PathBuf::from(PROGRAM_NAME)),
            // What it withholds, `main` hands over.
            withheld_environment: BTreeMap::new(),
            allows_xwayland: !self.no_xwayland,
            // The logging's, which it hands over once set up.
            log_rotation: None,
            log_filter: None,
        }
    }

    /// Returns the configuration directory: the one given, or the XDG one.
    /// Without a home directory to put it in, it is a relative `vaht`, which
    /// most likely does not exist, so the built-in configuration applies.
    #[must_use]
    pub fn config_directory(&self) -> PathBuf {
        self.config_directory.clone().unwrap_or_else(|| {
            vaht_ipc::places::vaht_directories()
                .get_config_home()
                .unwrap_or_else(|| PathBuf::from(PROGRAM_NAME))
        })
    }
}

/// The subcommands.
///
/// `config`, `import` and `ipc-schema` are about vaht's own files
/// and programs; the rest ([`LiveCommand`]) ask the running vaht something,
/// or tell it what to do, over its IPC socket (`$VAHT_SOCKET`, or the one
/// beside `$WAYLAND_DISPLAY`).
#[derive(Debug, clap::Subcommand)]
pub enum Subcommand {
    /// The configuration: checks the files, and reads and changes the
    /// settings of the running vaht.
    Config {
        /// What to do.
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Converts another window manager's configuration to vaht's.
    Import {
        /// Whose configuration.
        #[command(subcommand)]
        source: ImportSource,
    },
    /// Opens a vaht in a window, apart from yours: its own configuration, home
    /// and session, on two outputs side by side.
    ///
    /// For tutorials, demonstrations and trying a configuration out: `vaht
    /// nested ~/tutorial -- ./drag-a-window` runs a script in it, which `vaht
    /// pointer`, `vaht run` and the other commands act on it for.
    Nested(NestedArguments),
    /// Checks that vaht and this machine are set up to work together, and prints what it finds.
    ///
    /// It covers the session, the graphics, the configuration, the programs
    /// vaht works with, and what its log recorded. Exits with failure if
    /// anything warns. Run it first when reporting a bug.
    Doctor,
    /// Writes shell completions and man pages, for packaging.
    #[command(hide = true)]
    Generate {
        /// What to write.
        #[command(subcommand)]
        what: GenerateCommand,
    },
    /// Prints the JSON Schema of the IPC protocol's messages: requests,
    /// replies and events.
    IpcSchema,
    /// Lists the actions `vaht run` and the bindings take: what each is given
    /// and what it does. It needs no running vaht.
    Actions,
    /// What the running vaht is asked.
    #[command(flatten)]
    Live(LiveCommand),
}

/// The first word of a command for `vaht run`.
///
/// Any text is taken (a whole command may be one quoted word), and the names
/// of actions are what shells offer for it; the words after it are offered
/// nothing of these.
#[derive(Debug, Clone, Copy)]
struct ActionWords;

impl clap::builder::TypedValueParser for ActionWords {
    type Value = String;

    fn parse_ref(
        &self,
        _command: &clap::Command,
        _argument: Option<&clap::Arg>,
        value: &std::ffi::OsStr,
    ) -> Result<String, clap::Error> {
        let words = value.to_string_lossy().into_owned();
        match parse_command(&words) {
            Ok(_) => Ok(words),
            Err(error) => Err(clap::Error::raw(
                clap::error::ErrorKind::ValueValidation,
                format!("the command is not JSON: {error}\n"),
            )),
        }
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        Some(Box::new(vaht_compositor::ACTIONS.iter().map(|action| {
            clap::builder::PossibleValue::new(action.name)
        })))
    }
}

/// What `vaht generate` writes.
#[derive(Debug, clap::Subcommand)]
pub enum GenerateCommand {
    /// Prints a program's completions for a shell.
    Completions {
        /// The shell that reads them.
        shell: clap_complete::Shell,
        /// Whose command line they complete.
        #[arg(long, value_enum, default_value_t)]
        program: crate::generate::Program,
    },
    /// Writes the man pages of `vaht` and `vaht-audio` into a directory, and
    /// prints their paths.
    ///
    /// It writes those of each of their subcommands too.
    Man {
        /// The directory, made if need be.
        directory: PathBuf,
    },
}

/// What the running vaht is asked: each is one request over its IPC socket.
#[derive(Debug, clap::Subcommand)]
pub enum LiveCommand {
    /// Prints the running vaht's version.
    Version,
    /// Runs a command, written as a binding writes one: `vaht run
    /// workspace 2`.
    Run {
        /// The windows it runs on.
        #[command(flatten)]
        on: TargetArguments,
        /// The action, such as `workspace`, or the whole command quoted as
        /// one word (`"workspace 2"`), in any form a binding takes as JSON
        /// (`'["raise", "focus"]'`). `-` runs each line of standard input.
        #[arg(value_parser = ActionWords, hide_possible_values = true)]
        action: String,
        /// What the action is given, such as `2`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        arguments: Vec<String>,
    },
    /// Prints what could finish the last word of a command being typed, a word
    /// a line.
    ///
    /// The command dialog's Tab completes it the same way.
    ///
    /// `vaht complete "apply-profile o"`.
    Complete {
        /// The command as typed so far; a space at the end completes the
        /// next word.
        line: String,
    },
    /// Styles, as the running vaht reads them.
    Style {
        /// What to do.
        #[command(subcommand)]
        command: StyleCommand,
    },
    /// Interface variants: what the taskbar, frames and menus show, under a
    /// name.
    ///
    /// `vaht config set interface.outputs.DP-1.variant compact` shows the
    /// variant `compact` on an output, and `vaht config set
    /// interface_variants.compact.taskbar.edge top` changes it, or makes it.
    Interface {
        /// What to do.
        #[command(subcommand)]
        command: InterfaceCommand,
    },
    /// Keys and mouse buttons, as the running vaht binds them.
    Bindings {
        /// What to do.
        #[command(subcommand)]
        command: BindingsCommand,
    },
    /// Window rules, as the running vaht applies them.
    Rules {
        /// What to do.
        #[command(subcommand)]
        command: RulesCommand,
    },
    /// Menus, as the running vaht shows them.
    Menus {
        /// What to do.
        #[command(subcommand)]
        command: MenusCommand,
    },
    /// Lists the windows, topmost first: id, workspace (`*` for every
    /// one), output, area with the frame, state, application id and title.
    ///
    /// `--json` says more of each.
    #[command(after_long_help = crate::readable::Readable::WINDOWS_LEGEND)]
    Windows {
        /// Only the windows that match: `--match app_id=kitty`, `--match
        /// 'title~=Inbox.*'`. Given again, both must hold. Exits with 1 if none
        /// does.
        #[arg(long = "match", value_name = "KEY=VALUE", value_parser = parse_match)]
        matching: Vec<WindowMatch>,
    },
    /// Waits until a window matches, and prints it as `vaht windows` does.
    ///
    /// `vaht wait-window --match app_id=kitty`. It ends at once if one does
    /// already.
    WaitWindow {
        /// What the window is to match, as `vaht windows` takes it.
        #[arg(long = "match", value_name = "KEY=VALUE", value_parser = parse_match)]
        #[arg(required = true)]
        matching: Vec<WindowMatch>,
        /// Waits until no window matches instead.
        #[arg(long)]
        closed: bool,
        /// Gives up after so many seconds, and exits with 1.
        #[arg(long, value_name = "SECONDS")]
        #[arg(value_parser = clap::value_parser!(u64).range(1..))]
        timeout: Option<u64>,
    },
    /// The pointer: prints where it is, and moves it and presses its buttons
    /// as a mouse would.
    Pointer {
        /// What to do; prints where it is without one.
        #[command(subcommand)]
        command: Option<PointerCommand>,
    },
    /// Waits for a click on a window, and prints its application id, title and
    /// id, tab separated. Escape, or a click elsewhere, prints nothing.
    PickWindow,
    /// Lists the workspaces, the shown one marked `*`.
    Workspaces,
    /// Outputs: lists them, and changes how they are set up.
    Outputs {
        /// What to do; lists them without one.
        #[command(subcommand)]
        command: Option<OutputsCommand>,
    },
    /// Output profiles: lists, applies and changes them.
    Profiles {
        /// What to do; lists them without one.
        #[command(subcommand)]
        command: Option<ProfilesCommand>,
    },
    /// What output profiles call this computer, and the computers they are for.
    ///
    /// One configuration can serve several computers: a profile's `computers`
    /// says which it is for.
    Computer {
        /// What to do; prints what this computer is called without one, which
        /// needs no running vaht.
        #[command(subcommand)]
        command: Option<ComputerCommand>,
    },
    /// Prints how bright the backlit screen looks, in percent.
    ///
    /// `vaht run brightness up`, `down` or `set 40` changes it.
    Brightness,
    /// Prints the key mode, the keyboard's layout and locks, and whether the
    /// session is locked.
    Status,
    /// Lists the tray's items from the left: number, id and title.
    ///
    /// `vaht run activate-tray-item 1` clicks the first.
    Tray,
    /// Lists the input devices: name, what each is, and its vendor and product
    /// ids.
    ///
    /// `[input.device."<name>"]` of `settings.toml` sets one up.
    InputDevices,
    /// Prints the lists named now, and again whenever they change, until
    /// vaht stops: `vaht subscribe windows workspaces`.
    Subscribe {
        /// The lists.
        #[arg(required = true, value_enum)]
        events: Vec<EventList>,
    },
    /// Prints which events vaht records, or changes it while vaht runs.
    ///
    /// `vaht log-filter info,vaht_compositor::input=trace` sets it, and `vaht
    /// log-filter reset` returns to the filter vaht started with.
    LogFilter {
        /// Tracing filter directives, or `reset`; none prints the filter.
        directives: Option<String>,
    },
    /// Stalls vaht's next frame, as a GPU driver lock would, to see whether
    /// input and clients keep up.
    ///
    /// An example is `vaht stall-render 300`. It needs vaht started with
    /// `VAHT_DEBUG_HOOKS=1`.
    StallRender {
        /// How long the frame stalls, in milliseconds.
        milliseconds: u32,
    },
    /// Shows the lines read from standard input as a vaht menu at the pointer.
    ///
    /// It prints the one the user chooses.
    ///
    /// It exits with 1, printing nothing, if they close the menu. A dmenu-
    /// style chooser: the screen-share portal runs `vaht pick --title Share`.
    Pick {
        /// The menu's title.
        #[arg(long)]
        title: Option<String>,
    },
}

/// A list `vaht subscribe` follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum EventList {
    /// The windows, as `vaht windows` lists them.
    Windows,
    /// The windows that opened, changed or closed; every one at first.
    WindowChanges,
    /// The workspaces, as `vaht workspaces` lists them.
    Workspaces,
    /// The outputs, as `vaht outputs` lists them.
    Outputs,
    /// The configuration: each file and whether it has changes not written,
    /// whenever vaht runs a new configuration.
    Config,
    /// The backlit screen's brightness, in percent.
    Brightness,
    /// The session's status, as `vaht status` prints it.
    Status,
    /// The tray's items, as `vaht tray` lists them.
    Tray,
    /// The input devices, as `vaht input-devices` lists them.
    InputDevices,
    /// How many jobs vaht has running on threads of its own.
    BackgroundWork,
}

impl EventList {
    /// Returns the list as the protocol names it.
    #[must_use]
    pub const fn kind(self) -> vaht_ipc::EventKind {
        match self {
            Self::Windows => vaht_ipc::EventKind::Windows,
            Self::WindowChanges => vaht_ipc::EventKind::WindowChanges,
            Self::Workspaces => vaht_ipc::EventKind::Workspaces,
            Self::Outputs => vaht_ipc::EventKind::Outputs,
            Self::Config => vaht_ipc::EventKind::Config,
            Self::Brightness => vaht_ipc::EventKind::Brightness,
            Self::Status => vaht_ipc::EventKind::Status,
            Self::Tray => vaht_ipc::EventKind::Tray,
            Self::InputDevices => vaht_ipc::EventKind::InputDevices,
            Self::BackgroundWork => vaht_ipc::EventKind::BackgroundWork,
        }
    }
}

impl LiveCommand {
    /// The action that says the commands are read from standard input.
    pub const FROM_STANDARD_INPUT: &str = "-";

    /// Returns the request as the protocol writes it.
    ///
    /// It is none for `style put`, `pick` and `run -`, which read what they ask
    /// with first ([`crate::style_files`], [`crate::message`]), and for
    /// `pointer`, whose commands may be several requests.
    #[must_use]
    pub fn to_request(&self) -> Option<vaht_ipc::Request> {
        Some(match self {
            Self::Version => vaht_ipc::Request::Version {},
            Self::Run { action, .. } if action == Self::FROM_STANDARD_INPUT => return None,
            Self::Run {
                on,
                action,
                arguments,
            } => vaht_ipc::Request::Run {
                command: command_of(action, arguments),
                on: on.target(),
            },
            Self::Complete { line } => vaht_ipc::Request::Complete { line: line.clone() },
            Self::Style { command } => return command.to_request(),
            Self::Interface { command } => command.to_request(),
            Self::Bindings { command } => command.to_request(),
            Self::Rules { command } => command.to_request(),
            Self::Menus { command } => command.to_request(),
            Self::Windows { matching } => vaht_ipc::Request::Windows {
                matching: joined(matching),
            },
            Self::WaitWindow {
                matching, closed, ..
            } => vaht_ipc::Request::WaitWindow {
                matching: joined(matching).unwrap_or_default(),
                until: if *closed {
                    vaht_ipc::WaitUntil::Closed
                } else {
                    vaht_ipc::WaitUntil::Open
                },
            },
            Self::PickWindow => vaht_ipc::Request::PickWindow {},
            Self::Workspaces => vaht_ipc::Request::Workspaces {},
            Self::Outputs { command } => command
                .as_ref()
                .unwrap_or(&OutputsCommand::List)
                .to_request(),
            Self::Profiles { command } => command
                .as_ref()
                .unwrap_or(&ProfilesCommand::List)
                .to_request(),
            Self::Computer { command } => command.as_ref()?.to_request(),
            Self::Brightness => vaht_ipc::Request::Brightness {},
            Self::Status => vaht_ipc::Request::Status {},
            Self::Tray => vaht_ipc::Request::Tray {},
            Self::InputDevices => vaht_ipc::Request::InputDevices {},
            Self::Subscribe { events } => vaht_ipc::Request::Subscribe {
                events: events.iter().map(|list| list.kind()).collect(),
            },
            Self::LogFilter { directives } => {
                let reset = directives.as_deref() == Some("reset");
                vaht_ipc::Request::LogFilter {
                    directives: directives.clone().filter(|_| !reset),
                    reset,
                }
            }
            Self::StallRender { milliseconds } => vaht_ipc::Request::StallRender {
                milliseconds: *milliseconds,
            },
            Self::Pointer { .. } | Self::Pick { .. } => return None,
        })
    }
}

/// The configurations `vaht import` converts.
#[derive(Debug, clap::Subcommand)]
pub enum ImportSource {
    /// A Fluxbox setup (`init`, `keys`), or a fluxland one: the same format.
    Fluxbox {
        /// The setup's directory [default: ~/.fluxbox].
        #[arg(long)]
        from: Option<PathBuf>,
        /// Where to write vaht's files [default: the configuration
        /// directory].
        #[arg(long)]
        to: Option<PathBuf>,
        /// Replaces vaht files that exist already.
        #[arg(long)]
        force: bool,
    },
    /// A Fluxbox menu file, added to the running vaht's menus.
    ///
    /// Its top menu and each submenu become menus of their own, as changes
    /// waiting to be saved (`vaht config save`; `vaht config revert menus`
    /// drops them). Nothing is replaced: `vaht menus opens root <name>` makes
    /// the new menu the root menu.
    FluxboxMenu {
        /// The menu file [default: the one `session.menuFile` in the
        /// setup's `init` names, else `menu` there].
        file: Option<PathBuf>,
        /// The setup's directory, where the default file is [default:
        /// ~/.fluxbox].
        #[arg(long)]
        from: Option<PathBuf>,
        /// What the top menu is called, made another if a menu has the name.
        #[arg(long, default_value = "fluxbox")]
        name: String,
        /// Prints, as JSON, the menus that would be added and what is not
        /// converted, and changes nothing.
        #[arg(long)]
        preview: bool,
    },
    /// Fluxbox styles (colors, fonts, textures), converted to vaht styles on
    /// their own.
    ///
    /// Nothing else of a setup is read or written. Each is a style file, a
    /// style directory (holding `theme.cfg`), or a directory of styles,
    /// searched through: `vaht import fluxbox-style
    /// /usr/share/fluxbox/styles`.
    FluxboxStyle {
        /// What to convert; any number.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// The directory to write the styles into, each as `<name>.toml`
        /// [default: `styles` in the configuration directory].
        #[arg(long)]
        to: Option<PathBuf>,
        /// Replaces styles that exist already.
        #[arg(long)]
        force: bool,
        /// Prints every line not converted of every style (one style prints
        /// them anyway; several print how many).
        #[arg(long)]
        notes: bool,
        /// Keeps every variant a style of its own. By default variants of
        /// one style (`Accents-blue_red`, `Accents-blue_pink`; or `Race`
        /// and `Race-Sakura`) that differ only in values fold into one
        /// style whose options choose them.
        #[arg(long)]
        separate: bool,
        /// What to call the options of a folded family whose names have
        /// several parts, in order.
        ///
        /// An example is `--options base,accent` for `Accents-blue_red`
        /// [default: `variant_1`, `variant_2`, ...].
        #[arg(long, value_delimiter = ',')]
        options: Vec<String>,
    },
}

/// The `--backend` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum BackendArgument {
    /// In a window of the running compositor, when there is one; else on
    /// the hardware.
    #[default]
    Automatic,
    /// On the hardware, from a virtual terminal.
    Drm,
    /// Nowhere: frames are drawn in memory. For tests.
    Headless,
}

impl From<BackendArgument> for BackendChoice {
    fn from(argument: BackendArgument) -> Self {
        match argument {
            BackendArgument::Automatic => Self::Automatic,
            BackendArgument::Drm => Self::Drm,
            BackendArgument::Headless => Self::Headless,
        }
    }
}
