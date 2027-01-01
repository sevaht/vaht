//! The `vaht` executable: parses the command line,
//! installs diagnostic output, and runs the application.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser as _;

use vaht::arguments::{
    ConfigFileArgument, NestedArguments, OutputsCommand, PointerCommand, StyleCommand,
};
use vaht::definition::ExportTo;
use vaht::import::{NoteDetail, StyleImportOptions};
use vaht::message::OutputFormat;
use vaht::{
    Arguments, ConfigCommand, GenerateCommand, Host, ImportSource, LiveCommand, Subcommand,
};
use vaht_compositor::RealtimeRight;
use vaht_import::Overwrite;
use vaht_ipc::DefinitionExtent;

/// Runs `vaht config`: what needs no running vaht here, the rest by asking
/// the running one.
fn run_config(command: &ConfigCommand, arguments: &Arguments) -> ExitCode {
    match command {
        ConfigCommand::Check {
            print_defaults: true,
        } => vaht::config::print_defaults(),
        ConfigCommand::Check {
            print_defaults: false,
        } => vaht::config::check(&arguments.config_directory()),
        ConfigCommand::Schema { file } => vaht::config::schema(file.file()),
        ConfigCommand::Export { file, directory } => vaht::definition::export(
            file.map(ConfigFileArgument::file),
            &directory
                .clone()
                .map_or(ExportTo::Output, ExportTo::Directory),
            OutputFormat::from_json_flag(arguments.json),
        ),
        ConfigCommand::Apply {
            from,
            file,
            replace,
            dry_run,
        } => vaht::definition::apply(
            from,
            file.map(ConfigFileArgument::file),
            if *replace {
                DefinitionExtent::Whole
            } else {
                DefinitionExtent::Part
            },
            *dry_run,
            OutputFormat::from_json_flag(arguments.json),
        ),
        ConfigCommand::Files
        | ConfigCommand::Get { .. }
        | ConfigCommand::Set { .. }
        | ConfigCommand::Unset { .. }
        | ConfigCommand::Diff { .. }
        | ConfigCommand::Save { .. }
        | ConfigCommand::Revert { .. } => {
            command.to_request().map_or(ExitCode::FAILURE, |request| {
                vaht::message::send(&request, OutputFormat::from_json_flag(arguments.json))
            })
        }
    }
}

/// Runs a command that asks the running vaht, printing its reply as JSON
/// when `format` is JSON.
fn run_live(command: &LiveCommand, format: OutputFormat) -> ExitCode {
    match command {
        LiveCommand::Subscribe { events } => {
            vaht::message::follow(events.iter().map(|list| list.kind()).collect(), format)
        }
        LiveCommand::Outputs {
            command: Some(OutputsCommand::Modes { connector }),
        } => vaht::message::output_modes(connector, format),
        LiveCommand::Style {
            command: StyleCommand::Export { name },
        } if format == OutputFormat::Json => vaht::style_files::export_json(name),
        LiveCommand::Style {
            command: StyleCommand::Put { name, from },
        } => vaht::style_files::put(name, from, format),
        LiveCommand::Style {
            command: command @ StyleCommand::Preview { to, .. },
        } => command.to_request().map_or(ExitCode::FAILURE, |request| {
            vaht::style_files::save_preview(&request, to)
        }),
        LiveCommand::Pointer { command } => vaht::message::send_each(
            &command
                .as_ref()
                .unwrap_or(&PointerCommand::Where)
                .to_requests(),
            format,
        ),
        LiveCommand::Computer { command } => vaht::computer::run(command.as_ref(), format),
        LiveCommand::Pick { title } => vaht::message::pick(title.clone(), format),
        LiveCommand::Run { on, action, .. } if action == LiveCommand::FROM_STANDARD_INPUT => {
            vaht::message::run_lines(&on.target(), format)
        }
        LiveCommand::WaitWindow {
            timeout: Some(seconds),
            ..
        } => command.to_request().map_or(ExitCode::FAILURE, |request| {
            vaht::message::send_within(&request, Duration::from_secs(*seconds), format)
        }),
        LiveCommand::Version
        | LiveCommand::Run { .. }
        | LiveCommand::Complete { .. }
        | LiveCommand::Style { .. }
        | LiveCommand::Interface { .. }
        | LiveCommand::Bindings { .. }
        | LiveCommand::Rules { .. }
        | LiveCommand::Menus { .. }
        | LiveCommand::Windows { .. }
        | LiveCommand::WaitWindow { .. }
        | LiveCommand::PickWindow
        | LiveCommand::Workspaces
        | LiveCommand::Outputs { .. }
        | LiveCommand::Profiles { .. }
        | LiveCommand::Brightness
        | LiveCommand::Status
        | LiveCommand::Tray
        | LiveCommand::InputDevices
        | LiveCommand::LogFilter { .. }
        | LiveCommand::StallRender { .. } => {
            command.to_request().map_or(ExitCode::FAILURE, |request| {
                vaht::message::send(&request, format)
            })
        }
    }
}

/// Runs the application and converts its outcome to an exit code.
fn main() -> ExitCode {
    let arguments = Arguments::parse();
    // The tools run without the compositor's logging, which would rotate
    // its log file.
    match &arguments.command {
        Some(command) => {
            RealtimeRight::give_up_here();
            run_tool(command, &arguments)
        }
        None => run_compositor(&arguments),
    }
}

/// Runs the tool `command` names.
fn run_tool(command: &Subcommand, arguments: &Arguments) -> ExitCode {
    match command {
        Subcommand::Config { command } => run_config(command, arguments),
        Subcommand::Import {
            source: ImportSource::Fluxbox { from, to, force },
        } => {
            let to = to.clone().unwrap_or_else(|| arguments.config_directory());
            vaht::import::fluxbox(from.as_deref(), &to, Overwrite::from_force_flag(*force))
        }
        Subcommand::Import {
            source:
                ImportSource::FluxboxMenu {
                    file,
                    from,
                    name,
                    preview,
                },
        } => vaht::import::MenuImportAsk {
            file: file.as_deref(),
            from: from.as_deref(),
            name,
            is_preview: *preview,
        }
        .run(),
        Subcommand::Import {
            source:
                ImportSource::FluxboxStyle {
                    paths,
                    to,
                    force,
                    notes,
                    separate,
                    options,
                },
        } => {
            let to = to
                .clone()
                .unwrap_or_else(|| arguments.config_directory().join("styles"));
            let folding = vaht::import::Folding {
                is_separate: *separate,
                option_names: options,
            };
            let options = StyleImportOptions {
                overwrite: Overwrite::from_force_flag(*force),
                notes: NoteDetail::from_notes_flag(*notes),
            };
            vaht::import::fluxbox_styles(paths, &to, options, &folding)
        }
        Subcommand::Nested(nested) => run_nested(nested, arguments),
        Subcommand::Doctor => vaht::doctor::run(
            &arguments.config_directory(),
            arguments.logging.log_directory.clone(),
            OutputFormat::from_json_flag(arguments.json),
        ),
        Subcommand::Generate { what } => match what {
            GenerateCommand::Completions { shell, program } => {
                vaht::generate::print_completions(*shell, *program)
            }
            GenerateCommand::Man { directory } => vaht::generate::write_man_pages(directory),
        },
        Subcommand::IpcSchema => vaht::message::print_schema(),
        Subcommand::Actions => {
            vaht::message::print_actions(OutputFormat::from_json_flag(arguments.json))
        }
        Subcommand::Live(command) => {
            run_live(command, OutputFormat::from_json_flag(arguments.json))
        }
    }
}

/// Runs `vaht nested`.
fn run_nested(nested: &NestedArguments, arguments: &Arguments) -> ExitCode {
    // Set for a whole session, the variable names the user's own.
    let from_environment = std::env::var_os("VAHT_CONFIG_DIRECTORY").map(PathBuf::from);
    if arguments.config_directory != from_environment {
        vaht::terminal::report_error(&anyhow::anyhow!(
            "name the nested vaht's configuration without --config-directory: \
             `vaht nested <directory>`"
        ));
        return ExitCode::from(2);
    }
    vaht::nested::run(&nested.options())
}

/// Runs the compositor, with its logging.
fn run_compositor(arguments: &Arguments) -> ExitCode {
    vaht::environment::allow_inspection();
    let withheld_environment = vaht::environment::withheld();
    // Before the rest, as it runs vaht again. Failing it, vaht runs where it
    // was started.
    if let Err(error) = vaht::home::start_in_home(&withheld_environment) {
        vaht::terminal::report_error(
            &anyhow::Error::new(error).context("could not start in the home directory"),
        );
    }
    // Before anything allocates much, and before any thread starts.
    vaht::memory::give_back_large_buffers();
    vaht::descriptors::make_room();
    // Before any thread starts: logging starts the first one.
    let signals = match vaht_compositor::ProcessSignals::block() {
        Ok(signals) => signals,
        Err(error) => {
            vaht::terminal::report_error(
                &anyhow::Error::new(error).context("could not block signals"),
            );
            return ExitCode::FAILURE;
        }
    };
    // Before any thread starts, too: each would keep the right.
    let host = Host {
        signals,
        realtime: RealtimeRight::set_aside(),
        withheld_environment,
    };
    // Held until this returns: dropping it flushes the log file.
    // The log file opens with the settings' limits ([logging]).
    let limits = vaht_compositor::LogRotation::configured(&arguments.config_directory());
    let logging = match arguments.logging.install(limits) {
        Ok(logging) => logging,
        Err(error) => {
            vaht::terminal::report_error(&error.into());
            return ExitCode::FAILURE;
        }
    };
    match vaht::run(arguments, &logging, host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
