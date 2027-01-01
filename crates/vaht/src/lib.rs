//! The `vaht` command: one executable for the compositor and its tools.
//!
//! Its subcommands (running the compositor, `config`, `import`, and
//! the ones that ask the running vaht) each hand off to the library crate that implements them; see
//! `docs/design/01-object-model.md` §2. Everything the binary does lives in
//! this library, and `src/main.rs` only connects it to the process, so all of
//! it is reachable from tests and from the generated documentation.

pub mod arguments;
pub mod computer;
pub mod config;
pub mod definition;
pub mod descriptors;
pub mod doctor;
pub mod environment;
pub mod generate;
pub mod home;
pub mod import;
pub mod logging;
pub mod memory;
pub mod message;
pub mod nested;
pub mod readable;
pub mod style_files;
pub mod terminal;

pub use arguments::{
    Arguments, ConfigCommand, GenerateCommand, ImportSource, LiveCommand, Subcommand,
};
pub use logging::Logging;

/// What `main` takes from the process before anything else starts.
#[derive(Debug)]
pub struct Host {
    /// The signals vaht reads as events, blocked.
    pub signals: vaht_compositor::ProcessSignals,
    /// The right to run ahead of other programs.
    pub realtime: vaht_compositor::RealtimeRight,
    /// The variables vaht was started with that its environment lacks.
    pub withheld_environment: environment::Variables,
}

/// Runs the command line's request, with diagnostic output already installed.
///
/// # Errors
///
/// Returns an error describing why the request could not finish.
pub fn run(arguments: &Arguments, logging: &Logging, host: Host) -> anyhow::Result<()> {
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        log_file = ?logging.log_file_path(),
        filter = %logging.filter().directives(),
        "vaht starting"
    );
    tracing::debug!(?arguments, "command line");
    let options = vaht_compositor::RunOptions {
        log_rotation: logging.log_rotation(),
        log_filter: Some(vaht_compositor::LogFilterHandle::new(
            logging.filter().clone(),
        )),
        withheld_environment: host.withheld_environment,
        ..arguments.run_options()
    };
    vaht_compositor::Compositor::run(options, host.signals, host.realtime)?;
    Ok(())
}
