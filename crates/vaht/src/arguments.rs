//! The command line, as a typed model.
//!
//! The doc comments on these types become `--help`.

mod outputs;

use std::path::PathBuf;

use vaht_compositor::{BackendChoice, RunOptions};

pub use self::outputs::{OutputOptions, OutputsCommand, ProfilesCommand, Trial};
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

    /// Does not start Xwayland, whatever the settings say: no X11
    /// programs.
    #[arg(long)]
    pub no_xwayland: bool,

    /// The directory of the configuration files; by default
    /// `$XDG_CONFIG_HOME/vaht`, normally `~/.config/vaht`.
    #[arg(long, env = "VAHT_CONFIG_DIRECTORY", global = true)]
    pub config_directory: Option<PathBuf>,

    /// For the commands that ask the running vaht: prints its reply as the
    /// JSON it sent, on one line.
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
            config_directory: self.config_directory(),
            // Found on PATH, if the running program cannot be.
            executable: std::env::current_exe().unwrap_or_else(|_| PathBuf::from(PROGRAM_NAME)),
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
        Ok(value.to_string_lossy().into_owned())
    }

    fn possible_values(
        &self,
    ) -> Option<Box<dyn Iterator<Item = clap::builder::PossibleValue> + '_>> {
        Some(Box::new(
            vaht_compositor::ACTION_NAMES
                .into_iter()
                .map(clap::builder::PossibleValue::new),
        ))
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
        /// The window it acts on, by id (see `vaht windows`); the
        /// focused window by default.
        #[arg(long)]
        window: Option<u64>,
        /// The action, such as `workspace`, or the whole command quoted as
        /// one word (`"workspace 2"`).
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
    /// one), state, application id and title.
    #[command(after_long_help = crate::readable::Readable::WINDOWS_LEGEND)]
    Windows,
    /// Waits for a click on a window, and prints its application id and title,
    /// tab separated. Escape, or a click elsewhere, prints nothing.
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
    /// Prints how bright the backlit screen looks, in percent.
    ///
    /// `vaht run brightness up`, `down` or `set 40` changes it.
    Brightness,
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

/// What `vaht bindings` does.
///
/// A table is `keys`, `key_modes.<mode>`, `mouse.<context>`, `switches` or `modifiers`. Changes are
/// made in place: `vaht config save` writes them, `vaht config revert
/// bindings` drops them.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum BindingsCommand {
    /// Lists every binding: table, trigger and command, tabs between.
    List,
    /// Waits for a key chord and prints its name, as a binding writes it;
    /// nothing if Escape is pressed.
    Record,
    /// Binds a trigger: `vaht bindings set keys Super+T "exec kitty"`. The
    /// command is a string, or JSON for the longer forms.
    Set {
        /// The table.
        table: vaht_ipc::BindingTable,
        /// What is pressed.
        trigger: String,
        /// What it does.
        action: String,
    },
    /// Removes a binding.
    Remove {
        /// The table.
        table: vaht_ipc::BindingTable,
        /// The trigger, as the file writes it.
        trigger: String,
    },
    /// Gives a binding another trigger.
    Rename {
        /// The table.
        table: vaht_ipc::BindingTable,
        /// The trigger, as the file writes it.
        from: String,
        /// Its new trigger.
        to: String,
    },
    /// Adds a key mode.
    AddMode {
        /// Its name.
        mode: String,
    },
    /// Removes a key mode and its bindings.
    RemoveMode {
        /// Its name.
        mode: String,
    },
    /// Says what a key mode's popup says, in place of what it said.
    ///
    /// An example is `vaht bindings popup power --title Power --show on-entry
    /// --label "L=Lock the screen"`. What is left out is left unsaid, so none
    /// removes the popup.
    Popup {
        /// The key mode.
        mode: String,
        /// The popup's title; from the mode's keys if left out.
        #[arg(long)]
        title: Option<String>,
        /// When it shows: while-on, on-entry or never.
        #[arg(long, value_parser = parse_show)]
        show: Option<vaht_ipc::PopupShow>,
        /// What a key does in words, as `KEY=TEXT`; any number of them.
        #[arg(long = "label", value_parser = parse_label)]
        labels: Vec<(String, String)>,
    },
    /// Puts vaht's built-in bindings in place of every one.
    RestoreBuiltIn,
    /// Renames a key mode.
    RenameMode {
        /// Its name.
        from: String,
        /// Its new name.
        to: String,
    },
}

impl BindingsCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        use vaht_ipc::BindingEdit;
        let edit = match self.clone() {
            Self::List => return vaht_ipc::Request::BindingsRead {},
            Self::Record => return vaht_ipc::Request::RecordChord {},
            Self::Set {
                table,
                trigger,
                action,
            } => BindingEdit::Set {
                table,
                trigger,
                // An array or a table where it is one, else the string.
                command: serde_json::from_str::<serde_json::Value>(&action)
                    .ok()
                    .filter(|value| value.is_array() || value.is_object())
                    .unwrap_or(serde_json::Value::String(action)),
            },
            Self::Remove { table, trigger } => BindingEdit::Remove { table, trigger },
            Self::Rename { table, from, to } => BindingEdit::Rename { table, from, to },
            Self::AddMode { mode } => BindingEdit::AddMode { mode },
            Self::RestoreBuiltIn => BindingEdit::RestoreBuiltIn {},
            Self::RemoveMode { mode } => BindingEdit::RemoveMode { mode },
            Self::Popup {
                mode,
                title,
                show,
                labels,
            } => BindingEdit::SetPopup {
                mode,
                popup: vaht_ipc::KeyModePopup {
                    title,
                    show,
                    labels: labels.into_iter().collect(),
                },
            },
            Self::RenameMode { from, to } => BindingEdit::RenameMode { from, to },
        };
        vaht_ipc::Request::BindingsEdit { edits: vec![edit] }
    }
}

/// Reads when a popup shows: `while-on`, `on-entry` or `never`.
fn parse_show(text: &str) -> Result<vaht_ipc::PopupShow, String> {
    serde_json::from_value(serde_json::Value::String(text.to_owned()))
        .map_err(|_unknown| format!("`{text}` is not while-on, on-entry or never"))
}

/// Reads a label: `KEY=TEXT`.
fn parse_label(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(key, label)| (key.trim().to_owned(), label.trim().to_owned()))
        .filter(|(key, _)| !key.is_empty())
        .ok_or_else(|| format!("`{text}` is not KEY=TEXT"))
}

/// What `vaht rules` does.
///
/// A rule is JSON with the keys `rules.toml` gives one:
/// `'{"match": {"app_id": "kitty"}, "sticky": true}'`. Rules are numbered
/// from 1, as `list` prints them; later ones override earlier ones. Changes
/// are made in place: `vaht config save` writes them, `vaht config revert
/// rules` drops them.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum RulesCommand {
    /// Lists every rule: its number and the rule, a tab between.
    List,
    /// Adds a rule, at the end unless `--at` says where.
    Add {
        /// The rule.
        #[arg(value_parser = Self::rule)]
        rule: serde_json::Value,
        /// The number it is to have.
        #[arg(long)]
        at: Option<std::num::NonZeroUsize>,
    },
    /// Puts a rule in place of another.
    Set {
        /// The number of the one replaced.
        number: std::num::NonZeroUsize,
        /// The rule.
        #[arg(value_parser = Self::rule)]
        rule: serde_json::Value,
    },
    /// Removes a rule.
    Remove {
        /// Its number.
        number: std::num::NonZeroUsize,
    },
    /// Moves a rule.
    Move {
        /// Its number.
        number: std::num::NonZeroUsize,
        /// The number it is to have.
        to: std::num::NonZeroUsize,
    },
    /// Removes every rule: vaht has none built in.
    RestoreBuiltIn,
}

impl RulesCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        use vaht_ipc::RuleEdit;
        let at = |number: std::num::NonZeroUsize| number.get() - 1;
        let edit = match self.clone() {
            Self::List => return vaht_ipc::Request::RulesRead {},
            Self::Add { rule, at: number } => RuleEdit::Insert {
                at: number.map(at),
                rule,
            },
            Self::Set { number, rule } => RuleEdit::Replace {
                at: at(number),
                rule,
            },
            Self::Remove { number } => RuleEdit::Remove { at: at(number) },
            Self::Move { number, to } => RuleEdit::Move {
                from: at(number),
                to: at(to),
            },
            Self::RestoreBuiltIn => RuleEdit::RestoreBuiltIn {},
        };
        vaht_ipc::Request::RulesEdit { edits: vec![edit] }
    }

    /// Reads a rule given on the command line.
    fn rule(text: &str) -> Result<serde_json::Value, String> {
        serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))
    }
}

/// What `vaht style` does.
#[derive(Debug, clap::Subcommand)]
pub enum StyleCommand {
    /// Prints a style with every option applied, a `key = value` line each
    /// (`--json` for one JSON reply).
    ///
    /// The colors vaht's windows take from it, and how each element looks.
    /// Without a name, the style in use.
    Show {
        /// The style, which need not be in use.
        name: Option<String>,
        /// A choice of one of its options, as `palette=blue`; may be given
        /// more than once.
        #[arg(long = "option", value_name = "NAME=CHOICE", value_parser = Self::choice)]
        options: Vec<(String, String)>,
        /// The output whose style is meant, by connector: not with a name.
        #[arg(long, conflicts_with = "name")]
        output: Option<String>,
    },
    /// Lists the options a style declares, each with its choices, the one
    /// chosen marked `*`.
    ///
    /// `vaht config set style_options.palette blue` chooses one of the style in
    /// use.
    Options {
        /// The style, which need not be in use; the one in use without it.
        name: Option<String>,
        /// A choice of one of its options, as `palette=blue`; may be given
        /// more than once.
        #[arg(long = "option", value_name = "NAME=CHOICE", value_parser = Self::choice)]
        options: Vec<(String, String)>,
    },
}

impl StyleCommand {
    /// Reads `NAME=CHOICE`.
    fn choice(text: &str) -> Result<(String, String), String> {
        text.split_once('=')
            .map(|(name, choice)| (name.to_owned(), choice.to_owned()))
            .ok_or_else(|| "written as NAME=CHOICE".to_owned())
    }

    /// Returns the request that asks vaht for this.
    fn to_request(&self) -> vaht_ipc::Request {
        match self {
            Self::Show {
                name,
                options,
                output,
            } => vaht_ipc::Request::Style {
                style: name.clone(),
                style_options: options.iter().cloned().collect(),
                output: output.clone(),
            },
            Self::Options { name, options } => vaht_ipc::Request::StyleOptions {
                style: name.clone(),
                style_options: options.iter().cloned().collect(),
            },
        }
    }
}

/// What `vaht config` does. `check` and `schema` need no running vaht; the
/// rest ask the running one.
#[derive(Debug, Clone, PartialEq, Eq, clap::Subcommand)]
pub enum ConfigCommand {
    /// Checks the configuration files without running vaht, and lists
    /// everything wrong with them.
    Check {
        /// Prints vaht's built-in configuration files instead: what applies
        /// when a file does not exist.
        #[arg(long)]
        print_defaults: bool,
    },
    /// Prints a file's schema (JSON Schema): every key with its type,
    /// documentation, default and range.
    Schema {
        /// The file.
        #[arg(value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Lists the files that can be read, and whether each has changes not written.
    ///
    /// It also lists the styles there are, and what vaht left out of the files
    /// because it could not use it.
    Files,
    /// Prints what a file says now, a `key = value` line each, or one key's
    /// value alone.
    ///
    /// `vaht config get blur.spread` prints `3`. The keys changed in place and
    /// not written are marked `*`.
    Get {
        /// The key, such as `focus.model` or `keys."Super+T"`; every key
        /// without one.
        #[arg(value_parser = parse_config_path)]
        key: Option<vaht_ipc::ConfigPath>,
        /// The file.
        #[arg(long, value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Changes a setting in place, until `save` writes it: `vaht config
    /// set blur.spread 7`. The value is JSON (`true`, `7`,
    /// `"sloppy"`, `[1, 2]`), or a bare word taken as a string. Nothing
    /// changes if the whole configuration would not be valid. A table or list
    /// is set whole.
    Set {
        /// The key, such as `focus.model` or `input.device."My
        /// Mouse".accel_speed`.
        #[arg(value_parser = parse_config_path)]
        key: vaht_ipc::ConfigPath,
        /// Its new value.
        value: String,
        /// The file.
        #[arg(long, value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Puts a setting back to its default, in place, until `save` leaves
    /// it out of the file. What only the file says, such as a binding, is gone.
    Unset {
        /// The key.
        #[arg(value_parser = parse_config_path)]
        key: vaht_ipc::ConfigPath,
        /// The file.
        #[arg(long, value_enum, default_value_t)]
        file: ConfigFileArgument,
    },
    /// Prints the configuration as it runs, as one definition `apply` takes:
    /// each file's keys under its name (`[settings.focus]`), in TOML with the
    /// files' comments, or in JSON with `--json`.
    Export {
        /// The one file to print, as it would be saved; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
        /// Writes each file into this directory instead, under its own name.
        #[arg(long, value_name = "DIRECTORY")]
        directory: Option<PathBuf>,
    },
    /// Makes the configuration say what a definition does, in place, until
    /// `save` writes it, and lists what changed: all of it, or nothing if the
    /// whole configuration would not be valid.
    ///
    /// Only the keys the definition names change, so applying it again changes
    /// nothing. A list, such as the window rules, is one value and is replaced
    /// whole. In JSON, a key that is `null` goes back to its default.
    Apply {
        /// The definition, in TOML or JSON: a file, a directory of
        /// configuration files, or `-` for standard input.
        from: PathBuf,
        /// Takes it as this file's own keys, as the file is written.
        #[arg(long, value_enum)]
        file: Option<ConfigFileArgument>,
        /// Makes each file it names say nothing else: what it leaves out goes
        /// back to its default.
        #[arg(long)]
        replace: bool,
        /// Lists what would change, and changes nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Lists what is changed in place and not written.
    Diff {
        /// The one file to look at; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
    },
    /// Writes the changes made in place into their files, keeping the
    /// files' comments and layout.
    Save {
        /// The one file to write; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
    },
    /// Drops the changes made in place: a file runs as it says.
    Revert {
        /// The one file to put back; every file without it.
        #[arg(value_enum)]
        file: Option<ConfigFileArgument>,
    },
}

/// Reads a setting's key for `vaht config`.
fn parse_config_path(text: &str) -> Result<vaht_ipc::ConfigPath, String> {
    vaht_ipc::ConfigPath::parse(text).map_err(|error| error.to_string())
}

/// Returns the value `text`, given on the command line, is: JSON where it is,
/// else a string, so a bare word needs no quotes of its own.
fn value_of(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::String(text.to_owned()))
}

/// What `vaht menus` does.
///
/// An item is JSON with the keys `menus.toml` gives one, each a word of its
/// own: `'{"label": "kitty", "command": "exec kitty"}' '{"separator": true}'`.
/// Setting a built-in menu's name changes it, and removing the file's menu of
/// that name brings the built-in one back. Changes are made in place: `vaht
/// config save` writes them, `vaht config revert menus` drops them.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum MenusCommand {
    /// Lists every menu: its name, then its title and items as JSON, tabs
    /// between.
    ///
    /// A built-in menu the file does not change says so last. Then a line
    /// `opens`, the action and the menu it opens for each action.
    List,
    /// Adds a menu, or puts one in place of the file's of that name.
    Set {
        /// The menu's name.
        menu: String,
        /// The items, top to bottom.
        #[arg(value_parser = MenusCommand::item)]
        items: Vec<serde_json::Value>,
        /// The title shown above them.
        #[arg(long)]
        title: Option<String>,
    },
    /// Removes the file's menu of this name.
    Remove {
        /// The menu's name.
        menu: String,
    },
    /// Gives a menu of the file another name, in every item that opens it.
    Rename {
        /// The name it has.
        from: String,
        /// The name it is to have.
        to: String,
    },
    /// Makes an action open another menu.
    ///
    /// `vaht menus opens root games` has `root-menu` open `games`; with no
    /// menu, the action opens the menu of its own name again.
    Opens {
        /// The action.
        action: MenuActionArgument,
        /// The menu it is to open.
        menu: Option<String>,
    },
    /// Takes away every menu of the file: vaht's built-in ones remain.
    RestoreBuiltIn,
}

/// An action that opens a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum MenuActionArgument {
    /// `root-menu`.
    Root,
    /// `window-menu`.
    Window,
    /// `workspace-menu`.
    Workspace,
}

impl MenuActionArgument {
    /// Returns the action as the protocol writes it.
    const fn to_action(self) -> vaht_ipc::MenuAction {
        match self {
            Self::Root => vaht_ipc::MenuAction::Root,
            Self::Window => vaht_ipc::MenuAction::Window,
            Self::Workspace => vaht_ipc::MenuAction::Workspace,
        }
    }
}

impl MenusCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        use vaht_ipc::MenuEdit;
        let edit = match self.clone() {
            Self::List => return vaht_ipc::Request::MenusRead {},
            Self::Set { menu, items, title } => MenuEdit::Set { menu, title, items },
            Self::Remove { menu } => MenuEdit::Remove { menu },
            Self::Rename { from, to } => MenuEdit::Rename { from, to },
            Self::Opens { action, menu } => MenuEdit::Opens {
                action: action.to_action(),
                menu,
            },
            Self::RestoreBuiltIn => MenuEdit::RestoreBuiltIn {},
        };
        vaht_ipc::Request::MenusEdit { edits: vec![edit] }
    }

    /// Reads an item given on the command line.
    fn item(text: &str) -> Result<serde_json::Value, String> {
        serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))
    }
}

/// A configuration file `vaht config` is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum ConfigFileArgument {
    /// `settings.toml`.
    #[default]
    Settings,
    /// `outputs.toml`.
    Outputs,
    /// `bindings.toml`.
    Bindings,
    /// `rules.toml`.
    Rules,
    /// `menus.toml`.
    Menus,
}

impl ConfigFileArgument {
    /// Returns the file as the protocol names it.
    #[must_use]
    pub const fn file(self) -> vaht_ipc::ConfigFile {
        match self {
            Self::Settings => vaht_ipc::ConfigFile::Settings,
            Self::Outputs => vaht_ipc::ConfigFile::Outputs,
            Self::Bindings => vaht_ipc::ConfigFile::Bindings,
            Self::Rules => vaht_ipc::ConfigFile::Rules,
            Self::Menus => vaht_ipc::ConfigFile::Menus,
        }
    }
}

/// A list `vaht subscribe` follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum EventList {
    /// The windows, as `vaht windows` lists them.
    Windows,
    /// The workspaces, as `vaht workspaces` lists them.
    Workspaces,
    /// The outputs, as `vaht outputs` lists them.
    Outputs,
    /// The configuration: each file and whether it has changes not written,
    /// whenever vaht runs a new configuration.
    Config,
    /// The backlit screen's brightness, in percent.
    Brightness,
    /// How many jobs vaht has running on threads of its own.
    BackgroundWork,
}

impl EventList {
    /// Returns the list as the protocol names it.
    #[must_use]
    pub const fn kind(self) -> vaht_ipc::EventKind {
        match self {
            Self::Windows => vaht_ipc::EventKind::Windows,
            Self::Workspaces => vaht_ipc::EventKind::Workspaces,
            Self::Outputs => vaht_ipc::EventKind::Outputs,
            Self::Config => vaht_ipc::EventKind::Config,
            Self::Brightness => vaht_ipc::EventKind::Brightness,
            Self::BackgroundWork => vaht_ipc::EventKind::BackgroundWork,
        }
    }
}

impl ConfigCommand {
    /// Returns the request as the protocol writes it; none for what is not one
    /// request alone: `check` and `schema` need no running vaht, and `export`
    /// and `apply` read or write files too ([`crate::definition`]).
    #[must_use]
    pub fn to_request(&self) -> Option<vaht_ipc::Request> {
        Some(match self {
            Self::Check { .. } | Self::Schema { .. } | Self::Export { .. } | Self::Apply { .. } => {
                return None;
            }
            Self::Diff { file } => vaht_ipc::Request::ConfigDiff {
                file: file.map(ConfigFileArgument::file),
            },
            Self::Files => vaht_ipc::Request::ConfigFiles {},
            Self::Get { key, file } => vaht_ipc::Request::ConfigRead {
                file: file.file(),
                path: key.clone(),
            },
            Self::Set { key, value, file } => vaht_ipc::Request::ConfigEdit {
                file: file.file(),
                edits: vec![vaht_ipc::ConfigEdit::Set {
                    path: key.clone(),
                    value: value_of(value),
                }],
            },
            Self::Unset { key, file } => vaht_ipc::Request::ConfigEdit {
                file: file.file(),
                edits: vec![vaht_ipc::ConfigEdit::Unset { path: key.clone() }],
            },
            Self::Save { file } => vaht_ipc::Request::ConfigSave {
                file: file.map(ConfigFileArgument::file),
            },
            Self::Revert { file } => vaht_ipc::Request::ConfigRevert {
                file: file.map(ConfigFileArgument::file),
            },
        })
    }
}

impl LiveCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        match self {
            Self::Version => vaht_ipc::Request::Version {},
            Self::Run {
                window,
                action,
                arguments,
            } => vaht_ipc::Request::Run {
                command: std::iter::once(action)
                    .chain(arguments)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                window: *window,
            },
            Self::Complete { line } => vaht_ipc::Request::Complete { line: line.clone() },
            Self::Style { command } => command.to_request(),
            Self::Bindings { command } => command.to_request(),
            Self::Rules { command } => command.to_request(),
            Self::Menus { command } => command.to_request(),
            Self::Windows => vaht_ipc::Request::Windows {},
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
            Self::Brightness => vaht_ipc::Request::Brightness {},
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
            // The items come from standard input ([`crate::message::pick`]).
            Self::Pick { title } => vaht_ipc::Request::Pick {
                title: title.clone(),
                items: Vec::new(),
            },
        }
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
