//! Reading and writing the files of styles: what `vaht style export` prints as
//! JSON, and `vaht style put` reads; and saving the picture `vaht style
//! preview` asks for.

use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use anyhow::Context as _;
use vaht_ipc::{Client, ClientError, Reply, Request, StyleFileEdit, StyleFileName};

use crate::definition;
use crate::message::{self, OutputFormat};
use crate::terminal;

/// Prints what the file `name` says, as JSON.
///
/// As TOML it is the reply's own text.
#[must_use]
pub fn export_json(name: &StyleFileName) -> ExitCode {
    let printed = Client::connect_from_environment()
        .and_then(|mut client| client.request(&Request::StyleFileRead { name: name.clone() }))
        .map_err(anyhow::Error::from)
        .and_then(|reply| {
            if let Reply::StyleFile { text, .. } = reply {
                let said = definition::parsed(&text)?;
                Ok(serde_json::to_string_pretty(&said)?)
            } else if let Reply::Error { message, .. } = reply {
                Err(anyhow::anyhow!(message))
            } else {
                Err(ClientError::Unexpected(format!("{reply:?}")).into())
            }
        });
    terminal::exit_code(printed.map(|text| terminal::print(&format!("{text}\n"))))
}

/// Makes the file `name` say what the one at `from` does, TOML or JSON; `-` is
/// standard input.
#[must_use]
pub fn put(name: &StyleFileName, from: &Path, format: OutputFormat) -> ExitCode {
    match toml_text(from) {
        Ok(text) => message::send(
            &Request::StyleFileEdit {
                name: name.clone(),
                edit: StyleFileEdit::Put { text },
            },
            format,
        ),
        Err(error) => terminal::exit_code(Err(error)),
    }
}

/// Saves the frame `request` asks vaht to paint at `to`; `-` is standard
/// output.
#[must_use]
pub fn save_preview(request: &Request, to: &Path) -> ExitCode {
    let saved = Client::connect_from_environment()
        .and_then(|mut client| client.request(request))
        .map_err(anyhow::Error::from)
        .and_then(|reply| {
            if let Reply::FramePreview { path, .. } = reply {
                let png = std::fs::read(&path).with_context(|| format!("cannot read {path}"))?;
                if to == Path::new("-") {
                    std::io::stdout()
                        .lock()
                        .write_all(&png)
                        .context("cannot write the picture")
                } else {
                    std::fs::write(to, png)
                        .with_context(|| format!("cannot write {}", to.display()))
                }
            } else if let Reply::Error { message, .. } = reply {
                Err(anyhow::anyhow!(message))
            } else {
                Err(ClientError::Unexpected(format!("{reply:?}")).into())
            }
        });
    terminal::exit_code(saved)
}

/// Returns the text of the file at `from`, written as TOML if it is JSON.
fn toml_text(from: &Path) -> anyhow::Result<String> {
    let text = definition::text_at(from)?;
    if definition::is_json(&text) {
        let said = definition::parsed(&text).with_context(|| format!("in {}", from.display()))?;
        toml::to_string_pretty(&said)
            .with_context(|| format!("{} cannot be written as TOML", from.display()))
    } else {
        Ok(text)
    }
}
