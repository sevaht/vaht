//! `vaht computer`: what it says and does besides asking the running vaht.

use std::process::ExitCode;

use anyhow::Context as _;
use vaht_compositor::ComputerAlias;
use vaht_ipc::{Client, ComputerName, KnownComputer, Reply, Request};

use crate::arguments::ComputerCommand;
use crate::message::{OutputFormat, send};
use crate::readable::Readable;
use crate::terminal;

/// Runs `command`; without one, says what this computer is called.
#[must_use]
pub fn run(command: Option<&ComputerCommand>, format: OutputFormat) -> ExitCode {
    match command {
        None => terminal::exit_code(say(format)),
        Some(ComputerCommand::List) => terminal::exit_code(list(format)),
        // Without a running vaht there is none to tell.
        Some(ComputerCommand::Name { name, .. }) if Client::connect_from_environment().is_err() => {
            terminal::exit_code(keep(name.as_ref()))
        }
        Some(
            command @ (ComputerCommand::Name { .. }
            | ComputerCommand::Rename { .. }
            | ComputerCommand::Remove { .. }),
        ) => send(&command.to_request(), format),
    }
}

/// Prints what this computer is called, and why.
fn say(format: OutputFormat) -> anyhow::Result<()> {
    let computer = ComputerAlias::this_computer();
    terminal::print(&match format {
        OutputFormat::Json => format!("{}\n", serde_json::to_string(&computer)?),
        OutputFormat::Text => format!("{computer}\n"),
    });
    Ok(())
}

/// Makes `name` this computer's alias, or takes the alias away without one.
fn keep(name: Option<&ComputerName>) -> anyhow::Result<()> {
    ComputerAlias::of_user()
        .context("there is no state directory to keep an alias in")?
        .set(name)
        .map_err(anyhow::Error::msg)
}

/// Prints every computer the running vaht's profiles are for.
fn list(format: OutputFormat) -> anyhow::Result<()> {
    let reply = Client::connect_from_environment()?.request(&Request::Profiles {})?;
    let Reply::Profiles {
        profiles, computer, ..
    } = reply
    else {
        anyhow::bail!("vaht answered something else: {reply:?}");
    };
    let known = KnownComputer::all(&profiles, &computer);
    terminal::print(&match format {
        OutputFormat::Json => format!("{}\n", serde_json::to_string(&known)?),
        OutputFormat::Text => Readable::computers(&known),
    });
    Ok(())
}
