//! The commands that ask the running vaht: one request, and its reply printed.

use std::process::ExitCode;

use anyhow::Context as _;
use vaht_ipc::{Client, ClientError, EventKind, Reply, Request};

use crate::readable::Readable;
use crate::terminal;

/// How a command prints what vaht answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// For a person to read.
    Text,
    /// As JSON, one object a line, for a program to read.
    Json,
}

impl OutputFormat {
    /// Returns the format the `--json` flag asks for: JSON if it is given.
    #[must_use]
    pub const fn from_json_flag(is_json: bool) -> Self {
        if is_json { Self::Json } else { Self::Text }
    }
}

/// Sends `request` to the vaht this runs under and prints the reply.
///
/// It prints the reply's JSON when `format` is JSON, else for a person to
/// read.
///
/// # Panics
///
/// Never: replies are plain data that always encode.
#[must_use]
pub fn send(request: &Request, format: OutputFormat) -> ExitCode {
    let reply = Client::connect_from_environment().and_then(|mut client| client.request(request));
    match reply {
        Ok(Reply::Error { message }) if format == OutputFormat::Text => {
            terminal::report_error(&anyhow::anyhow!(message));
            ExitCode::FAILURE
        }
        Ok(reply) => {
            // A pick closed without a choice fails too, as dmenu does.
            let failed = matches!(reply, Reply::Error { .. } | Reply::Picked { choice: None });
            terminal::print(&if format == OutputFormat::Json {
                let mut line = serde_json::to_string(&reply)
                    .expect("replies are plain data, always encodable");
                line.push('\n');
                line
            } else {
                Readable::of(&reply)
            });
            if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error));
            ExitCode::FAILURE
        }
    }
}

/// Prints the modes the output on `connector` offers.
///
/// Each is a line, the one it has marked `*` and the one it prefers `+`; or
/// all are one JSON list when `format` asks.
#[must_use]
pub fn output_modes(connector: &str, format: OutputFormat) -> ExitCode {
    let modes = Client::connect_from_environment()
        .and_then(|mut client| client.request(&Request::Outputs {}))
        .map_err(anyhow::Error::from)
        .and_then(|reply| {
            let Reply::Outputs { outputs, .. } = reply else {
                return Err(ClientError::Unexpected(format!("{reply:?}")).into());
            };
            let output = outputs
                .iter()
                .find(|output| output.connector == connector)
                .with_context(|| format!("there is no output {connector}"))?;
            Ok(if format == OutputFormat::Json {
                format!("{}\n", serde_json::to_string(&output.modes)?)
            } else {
                Readable::modes(output)
            })
        });
    terminal::exit_code(modes.map(|text| terminal::print(&text)))
}

/// A dmenu-style chooser: shows the lines of standard input as a menu, printing
/// the choice.
///
/// The menu is titled `title`, and the line the user chooses is printed as JSON
/// when `format` asks. Empty lines are left out. Fails, printing nothing, if
/// the user closed the menu, or there was nothing to pick.
#[must_use]
pub fn pick(title: Option<String>, format: OutputFormat) -> ExitCode {
    let items: Vec<String> = match std::io::read_to_string(std::io::stdin()) {
        Ok(text) => text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect(),
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error).context("could not read the items"));
            return ExitCode::FAILURE;
        }
    };
    send(&Request::Pick { title, items }, format)
}

/// Subscribes to the lists `events` and prints each as vaht sends it, until vaht stops.
///
/// It prints JSON when `format` is JSON, else text for a person to read (a
/// blank line after each).
///
/// # Panics
///
/// Never: events are plain data that always encode.
#[must_use]
pub fn follow(events: Vec<EventKind>, format: OutputFormat) -> ExitCode {
    let mut client = match Client::connect_from_environment()
        .and_then(|mut client| client.subscribe(events).map(|()| client))
    {
        Ok(client) => client,
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error));
            return ExitCode::FAILURE;
        }
    };
    loop {
        match client.next_event() {
            Ok(event) => terminal::print(&if format == OutputFormat::Json {
                let mut line =
                    serde_json::to_string(&event).expect("events are plain data, always encodable");
                line.push('\n');
                line
            } else {
                format!("{}\n", Readable::of(&event.into_reply()))
            }),
            Err(ClientError::Closed) => return ExitCode::SUCCESS,
            Err(error) => {
                terminal::report_error(&anyhow::Error::new(error));
                return ExitCode::FAILURE;
            }
        }
    }
}

/// Prints every action, with what it is given and what it does.
///
/// Each is a line, or all are one JSON list when `format` asks.
///
/// # Panics
///
/// Never: the list is plain data that always encodes.
#[must_use]
pub fn print_actions(format: OutputFormat) -> ExitCode {
    let actions = &vaht_compositor::ACTIONS;
    terminal::print(&if format == OutputFormat::Json {
        let mut line =
            serde_json::to_string(actions.as_slice()).expect("plain data always converts to JSON");
        line.push('\n');
        line
    } else {
        Readable::actions(actions)
    });
    ExitCode::SUCCESS
}

/// Prints the IPC protocol's JSON Schema.
///
/// # Panics
///
/// Never: the schema is plain data that always encodes.
#[must_use]
pub fn print_schema() -> ExitCode {
    let mut text = serde_json::to_string_pretty(&vaht_ipc::schema())
        .expect("the schema is plain data, always encodable");
    text.push('\n');
    terminal::print(&text);
    ExitCode::SUCCESS
}
