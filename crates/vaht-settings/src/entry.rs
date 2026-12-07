//! What each program of this crate does around their work: log to standard
//! error, and turn the result into an exit code (R-A4).

use std::process::ExitCode;

use tracing_subscriber::EnvFilter;

/// Logs to standard error, at the level `VAHT_LOG` names (warnings by
/// default).
pub fn install_tracing() {
    let filter = EnvFilter::try_from_env("VAHT_LOG")
        .unwrap_or_else(|_unset_or_invalid| EnvFilter::new("warn"));
    // A second installation (in a test) changes nothing.
    let _already_installed = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

/// Returns the exit code for how the program's work went, reporting a
/// failure on standard error: the program's final report, the one place an
/// error is interpolated (R-A4).
#[must_use]
pub fn finish(program: &str, result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{program}: {error:#}");
            ExitCode::FAILURE
        }
    }
}
