//! The commands that ask the running vaht: one request, and its reply printed.

use std::io::ErrorKind;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Context as _;
use vaht_ipc::{Client, ClientError, ErrorCode, EventKind, Reply, Request, Target};

use crate::arguments::parse_command;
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

/// How a command that asked the running vaht ends, for a script to tell apart.
///
/// The docs name the numbers (`docs/scripting.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// It did what it was asked.
    Done,
    /// There was nothing to do it to, or it could not be done.
    Nothing,
    /// vaht does not know the command, or cannot read what it is given.
    NotUnderstood,
    /// No vaht answered, or it takes no commands from other programs.
    NoAnswer,
}

impl Outcome {
    /// Returns what `reply` is of a command.
    const fn of(reply: &Reply) -> Self {
        if let Reply::Error { code, .. } = reply {
            match code {
                ErrorCode::NoWindow | ErrorCode::Failed => Self::Nothing,
                ErrorCode::NotUnderstood => Self::NotUnderstood,
                ErrorCode::Refused => Self::NoAnswer,
            }
        } else if matches!(reply, Reply::Picked { choice: None }) {
            // A pick closed without a choice fails too, as dmenu does.
            Self::Nothing
        } else {
            Self::Done
        }
    }
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Done => Self::SUCCESS,
            Outcome::Nothing => Self::FAILURE,
            Outcome::NotUnderstood => Self::from(2),
            Outcome::NoAnswer => Self::from(3),
        }
    }
}

/// Sends `request` to the vaht this runs under and prints the reply.
///
/// It prints the reply's JSON when `format` is JSON, else for a person to
/// read.
#[must_use]
pub fn send(request: &Request, format: OutputFormat) -> ExitCode {
    let reply = Client::connect_from_environment().and_then(|mut client| client.request(request));
    finish(request, reply, format)
}

/// Sends `requests` over one connection, each once the one before is done, and
/// prints the replies as [`send`] does.
///
/// It ends at the first that could not be done.
#[must_use]
pub fn send_each(requests: &[Request], format: OutputFormat) -> ExitCode {
    let mut client = match Client::connect_from_environment() {
        Ok(client) => client,
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error));
            return Outcome::NoAnswer.into();
        }
    };
    for request in requests {
        let reply = client.request(request);
        let is_done = reply
            .as_ref()
            .is_ok_and(|reply| Outcome::of(reply) == Outcome::Done);
        let exit_code = finish(request, reply, format);
        if !is_done {
            return exit_code;
        }
    }
    Outcome::Done.into()
}

/// Sends `request` as [`send`] does, and gives up if no reply comes within
/// `timeout`.
#[must_use]
pub fn send_within(request: &Request, timeout: Duration, format: OutputFormat) -> ExitCode {
    let reply = Client::connect_from_environment().and_then(|mut client| {
        client.set_read_timeout(Some(timeout))?;
        client.request(request)
    });
    if let Err(ClientError::Io(error)) = &reply
        && error.kind() == ErrorKind::WouldBlock
    {
        terminal::report_error(&anyhow::anyhow!(
            "nothing within {} seconds",
            timeout.as_secs()
        ));
        return Outcome::Nothing.into();
    }
    finish(request, reply, format)
}

/// Prints `reply`, the answer to `request`, and returns what to exit with.
fn finish(request: &Request, reply: Result<Reply, ClientError>, format: OutputFormat) -> ExitCode {
    match reply {
        Ok(reply) => {
            print_reply(&reply, format);
            // As `grep` does: nothing matched.
            let is_unmatched = matches!(
                (request, &reply),
                (Request::Windows { matching: Some(_) }, Reply::Windows { windows })
                    if windows.is_empty()
            );
            if is_unmatched {
                Outcome::Nothing.into()
            } else {
                Outcome::of(&reply).into()
            }
        }
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error));
            Outcome::NoAnswer.into()
        }
    }
}

/// Prints `reply` as `format` asks; for a person, an error goes to standard
/// error.
fn print_reply(reply: &Reply, format: OutputFormat) {
    match (reply, format) {
        (Reply::Error { message, .. }, OutputFormat::Text) => {
            terminal::report_error(&anyhow::anyhow!(message.clone()));
        }
        (_, OutputFormat::Text) => terminal::print(&Readable::of(reply)),
        (_, OutputFormat::Json) => {
            let mut line =
                serde_json::to_string(reply).expect("replies are plain data, always encodable");
            line.push('\n');
            terminal::print(&line);
        }
    }
}

/// Runs each line of standard input as a command on the windows `on`, over one
/// connection, and prints the replies.
///
/// Empty lines, and those that start with `#`, are left out. Each command is
/// run, whatever came of those before; it ends as the first that failed did.
#[must_use]
pub fn run_lines(on: &Target, format: OutputFormat) -> ExitCode {
    let mut client = match Client::connect_from_environment() {
        Ok(client) => client,
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error));
            return Outcome::NoAnswer.into();
        }
    };
    let mut outcome = Outcome::Done;
    for (number, line) in (1..).zip(std::io::stdin().lines()) {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                terminal::report_error(
                    &anyhow::Error::new(error).context("could not read the commands"),
                );
                return Outcome::NotUnderstood.into();
            }
        };
        let command = line.trim();
        if command.is_empty() || command.starts_with('#') {
            continue;
        }
        let mut reply = match run_line(&mut client, command, on) {
            Ok(reply) => reply,
            Err(error) => {
                terminal::report_error(&anyhow::Error::new(error));
                return Outcome::NoAnswer.into();
            }
        };
        if let Reply::Error { message, .. } = &mut reply {
            message.insert_str(0, &format!("line {number}: "));
        }
        print_reply(&reply, format);
        if outcome == Outcome::Done {
            outcome = Outcome::of(&reply);
        }
    }
    outcome.into()
}

/// Has the vaht `client` is connected to run `command`, as `vaht run` takes it,
/// on the windows `on`.
fn run_line(client: &mut Client, command: &str, on: &Target) -> Result<Reply, ClientError> {
    match parse_command(command) {
        Ok(command) => client.request(&Request::Run {
            command,
            on: on.clone(),
        }),
        Err(error) => Ok(Reply::Error {
            code: ErrorCode::NotUnderstood,
            message: format!("the command is not JSON: {error}"),
        }),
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
                format!("{}\n", Readable::of_event(event))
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
