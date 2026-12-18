//! The commands that ask the running vaht: one request, and its reply printed.

use std::fmt::Write as _;
use std::process::ExitCode;

use vaht_ipc::{Client, ClientError, EventKind, OutputDescription, Reply, Request};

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

/// Sends `request` to the vaht this runs under and prints the reply: as
/// its JSON when `format` is JSON, else for a person to read.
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
                readable(&reply)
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

/// Reads lines from standard input and asks vaht to show them as a menu
/// titled `title`, printing the line the user chooses (as JSON when
/// `format`): a dmenu-style chooser. Empty lines are left out. Fails,
/// printing nothing, if the user closed the menu, or there was nothing to
/// pick.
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
                format!("{}\n", readable(&event.into_reply()))
            }),
            Err(ClientError::Closed) => return ExitCode::SUCCESS,
            Err(error) => {
                terminal::report_error(&anyhow::Error::new(error));
                return ExitCode::FAILURE;
            }
        }
    }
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

/// Appends the lines of vaht's diagnostics to `text`.
///
/// Each is the name, a tab and the value, for the `versions` of vaht and its
/// backend, then whether the lid is closed, the backlight and the X11 display,
/// if any.
fn diagnostics_lines(
    text: &mut String,
    (version, backend): (&str, &str),
    (is_lid_closed, backlight, xwayland_display): (bool, Option<&str>, Option<&str>),
) {
    for (name, value) in [
        ("version", version),
        ("backend", backend),
        ("lid closed", &is_lid_closed.to_string()),
        ("backlight", backlight.unwrap_or("none")),
        ("xwayland", xwayland_display.unwrap_or("not running")),
    ] {
        writeln!(text, "{name}\t{value}").expect("writing to a String cannot fail");
    }
}

/// Writes the diagnostics `reply` holds, as `vaht diagnostics` shows them.
fn diagnostics_reply(text: &mut String, reply: &Reply) {
    if let Reply::Diagnostics {
        version,
        backend,
        is_lid_closed,
        backlight,
        xwayland_display,
        ..
    } = reply
    {
        diagnostics_lines(
            text,
            (version, backend),
            (
                *is_lid_closed,
                backlight.as_deref(),
                xwayland_display.as_deref(),
            ),
        );
    }
}

/// Returns `reply` as lines for a person to read.
fn readable(reply: &Reply) -> String {
    let mut text = String::new();
    match reply {
        Reply::Version { version } => {
            writeln!(text, "{version}").expect("writing to a String cannot fail");
        }
        Reply::Diagnostics { .. } => diagnostics_reply(&mut text, reply),
        Reply::Brightness { percent } => {
            let shown = percent.map_or_else(
                || "no backlight".to_owned(),
                |percent| format!("{percent}%"),
            );
            writeln!(text, "{shown}").expect("writing to a String cannot fail");
        }
        Reply::BackgroundWork { pending } => {
            writeln!(text, "{pending} jobs running in the background")
                .expect("writing to a String cannot fail");
        }
        Reply::Done {} => {}
        Reply::LogFilter { directives } => {
            writeln!(text, "{directives}").expect("writing to a String cannot fail");
        }
        Reply::Windows { windows } => window_lines(&mut text, windows),
        Reply::Workspaces { workspaces } => {
            for workspace in workspaces {
                let mark = if workspace.is_current { '*' } else { ' ' };
                writeln!(text, "{mark} {}\t{}", workspace.number, workspace.name)
                    .expect("writing to a String cannot fail");
            }
        }
        Reply::Outputs { outputs, profile } => {
            if let Some(profile) = profile {
                writeln!(text, "profile {profile}").expect("writing to a String cannot fail");
            }
            for output in outputs {
                output_lines(&mut text, output);
            }
        }
        Reply::DialogAppearance { appearance } => {
            let line =
                serde_json::to_string(appearance).expect("colors are plain data, always encodable");
            writeln!(text, "{line}").expect("writing to a String cannot fail");
        }
        Reply::Style {
            colors, elements, ..
        } => style_lines(&mut text, *colors, elements),
        Reply::WallpaperPreviews { previews } => preview_lines(&mut text, previews),
        Reply::Completions { names } => {
            for name in names {
                writeln!(text, "{name}").expect("writing to a String cannot fail");
            }
        }
        Reply::Profiles { profiles, .. } => {
            for profile in profiles {
                let mark = if profile.is_applied { '*' } else { ' ' };
                writeln!(text, "{mark} {}", profile.name).expect("writing to a String cannot fail");
            }
        }
        Reply::ConfigFiles {
            files,
            styles,
            style_options,
            problems,
            ..
        } => config_files_lines(&mut text, files, (styles, style_options), problems),
        Reply::StyleOptions { style_options } => style_option_lines(&mut text, style_options),
        Reply::ConfigSchema { schema } => {
            writeln!(
                text,
                "{}",
                serde_json::to_string_pretty(schema).unwrap_or_default()
            )
            .expect("writing to a String cannot fail");
        }
        Reply::ConfigRead { value, changed, .. } => {
            let mut path = Vec::new();
            setting_lines(&mut text, value, &mut path, changed);
        }
        Reply::Bindings { tables, popups, .. } => binding_lines(&mut text, tables, popups),
        Reply::Rules { rules, .. } => rule_lines(&mut text, rules),
        Reply::Menus { .. } => menu_lines(&mut text, reply),
        Reply::RuleSubject { app_id } => answer_line(&mut text, app_id.as_deref()),
        Reply::Chord { name } => answer_line(&mut text, name.as_deref()),
        Reply::PickedWindow { window } => answer_line(
            &mut text,
            window
                .as_ref()
                .map(|window| format!("{}\t{}", window.app_id, window.title))
                .as_deref(),
        ),
        Reply::Picked { choice } => answer_line(&mut text, choice.as_deref()),
        Reply::Error { message } => {
            writeln!(text, "error: {message}").expect("writing to a String cannot fail");
        }
    }
    text
}

/// Appends `answer` as a line to `text`, if there is one: an answer that
/// waited for the user is none when the user chose nothing.
fn answer_line(text: &mut String, answer: Option<&str>) {
    if let Some(answer) = answer {
        writeln!(text, "{answer}").expect("writing to a String cannot fail");
    }
}

/// Appends a line to `text` for each of `rules`: its number and the rule,
/// a tab between.
fn rule_lines(text: &mut String, rules: &[serde_json::Value]) {
    for (number, rule) in (1..).zip(rules) {
        writeln!(text, "{number}\t{rule}").expect("writing to a String cannot fail");
    }
}

/// Appends a line to `text` for each menu of `reply`, the file's, then each
/// built-in one that the file leaves as it is, and one for each action that
/// opens a menu: the name, then the title and items as JSON, and for a
/// built-in one, `built-in`; for an action, `opens`, its command and the menu.
fn menu_lines(text: &mut String, reply: &Reply) {
    let Reply::Menus {
        menus,
        built_in,
        opens,
        ..
    } = reply
    else {
        return;
    };
    let mut line = |menu: &vaht_ipc::MenuListing, note: &str| {
        let body = serde_json::json!({ "title": menu.title, "items": menu.items });
        writeln!(text, "{}\t{body}{note}", menu.menu).expect("writing to a String cannot fail");
    };
    for menu in menus {
        line(menu, "");
    }
    for menu in built_in {
        if menus.iter().all(|own| own.menu != menu.menu) {
            line(menu, "\tbuilt-in");
        }
    }
    for opening in opens {
        writeln!(
            text,
            "opens\t{}\t{}",
            opening.action.command(),
            opening.menu
        )
        .expect("writing to a String cannot fail");
    }
}

/// Appends a line to `text` for each binding of `tables`: its table, trigger
/// and command; then one for each of `popups`: the key mode and what its
/// popup says.
fn binding_lines(
    text: &mut String,
    tables: &[vaht_ipc::BindingList],
    popups: &std::collections::BTreeMap<String, vaht_ipc::KeyModePopup>,
) {
    for (mode, popup) in popups {
        let said = serde_json::to_string(popup).unwrap_or_default();
        writeln!(text, "key-mode-popup\t{mode}\t{said}").expect("writing to a String cannot fail");
    }
    for list in tables {
        for binding in &list.bindings {
            let command = binding
                .command
                .as_str()
                .map_or_else(|| binding.command.to_string(), str::to_owned);
            writeln!(text, "{}\t{}\t{command}", list.table, binding.trigger)
                .expect("writing to a String cannot fail");
        }
    }
}

/// Appends a line to `text` for each of `windows`: its id, workspace, state,
/// application id and title.
fn window_lines(text: &mut String, windows: &[vaht_ipc::WindowDescription]) {
    for window in windows {
        let workspace = window
            .workspace
            .map_or_else(|| "*".to_owned(), |number| number.to_string());
        let state = [
            (window.is_focused, 'f'),
            (window.is_minimized, 'm'),
            (window.is_shaded, 's'),
        ]
        .iter()
        .map(|(is_set, letter)| if *is_set { *letter } else { '-' })
        .collect::<String>();
        writeln!(
            text,
            "{}\t{workspace}\t{state}\t{}\t{}",
            window.id, window.app_id, window.title
        )
        .expect("writing to a String cannot fail");
    }
}

/// Appends the lines of a `style show` reply to `text`: each of the colors and
/// of the elements' values, by key.
fn style_lines(text: &mut String, colors: vaht_ipc::DialogPalette, elements: &serde_json::Value) {
    let colors = serde_json::to_value(colors).expect("colors are plain data, always encodable");
    let mut lines = String::new();
    for (name, value) in [("colors", &colors), ("elements", elements)] {
        setting_lines(&mut lines, value, &mut vec![name.to_owned()], &[]);
    }
    // No setting is marked as changed, so no line needs the mark's room.
    for line in lines.lines() {
        writeln!(text, "{}", line.trim_start()).expect("writing to a String cannot fail");
    }
}

/// Appends a line to `text` for each of `previews`: the size of the output it
/// is for and its file.
fn preview_lines(text: &mut String, previews: &[vaht_ipc::WallpaperPreview]) {
    for preview in previews {
        let [width, height] = preview.output_pixels;
        writeln!(text, "{width}x{height}\t{}", preview.path)
            .expect("writing to a String cannot fail");
    }
}

/// Appends the lines of a `config files` reply to `text`: each file and its
/// state, the `styles` there are, and the `problems` left out.
fn config_files_lines(
    text: &mut String,
    files: &[vaht_ipc::ConfigFileStatus],
    (styles, style_options): (&[String], &[vaht_ipc::StyleOptionChoice]),
    problems: &[String],
) {
    for info in files {
        let state = match info.state {
            vaht_ipc::ConfigState::Clean => "clean",
            vaht_ipc::ConfigState::Changed => "changed",
        };
        writeln!(text, "{}\t{state}", info.file.file_name())
            .expect("writing to a String cannot fail");
    }
    writeln!(text, "\nstyles: {}", styles.join(", ")).expect("writing to a String cannot fail");
    style_option_lines(text, style_options);
    if !problems.is_empty() {
        writeln!(
            text,
            "\n{} problem(s) in the configuration, left out:",
            problems.len()
        )
        .expect("writing to a String cannot fail");
        for problem in problems {
            writeln!(text, "  {problem}").expect("writing to a String cannot fail");
        }
    }
}

/// Appends a line to `text` for each of a style's `options`: its name and
/// choices, `*` marking the one chosen.
fn style_option_lines(text: &mut String, options: &[vaht_ipc::StyleOptionChoice]) {
    for option in options {
        let choices: Vec<String> = option
            .choices
            .iter()
            .map(|choice| {
                if *choice == option.chosen {
                    format!("*{choice}")
                } else {
                    choice.clone()
                }
            })
            .collect();
        writeln!(text, "style option {}: {}", option.name, choices.join(", "))
            .expect("writing to a String cannot fail");
    }
}

/// Appends a `key = value` line to `text` for each setting in `value`, reached through `path`.
///
/// `*` marks those in `changed`, changed in place; a setting with no value is
/// written `unset`.
fn setting_lines(
    text: &mut String,
    value: &serde_json::Value,
    path: &mut Vec<String>,
    changed: &[Vec<String>],
) {
    match value {
        serde_json::Value::Object(table) if !table.is_empty() => {
            for (key, inner) in table {
                path.push(key.clone());
                setting_lines(text, inner, path, changed);
                path.pop();
            }
        }
        serde_json::Value::Null => write_setting(text, path, "unset", changed),
        scalar @ (serde_json::Value::Bool(_)
        | serde_json::Value::Number(_)
        | serde_json::Value::String(_)
        | serde_json::Value::Array(_)
        | serde_json::Value::Object(_)) => write_setting(text, path, &scalar.to_string(), changed),
    }
}

/// Appends the line of the setting at `path`, whose value is `shown`.
fn write_setting(text: &mut String, path: &[String], shown: &str, changed: &[Vec<String>]) {
    let mark = if changed.iter().any(|key| key == path) {
        '*'
    } else {
        ' '
    };
    writeln!(text, "{mark} {} = {shown}", path.join(".")).expect("writing to a String cannot fail");
}

/// Appends `output`'s lines to `text`: a line about it, then each `match`
/// that finds it, ready to paste into `outputs.toml`.
fn output_lines(text: &mut String, output: &OutputDescription) {
    let mark = if !output.is_enabled {
        '-'
    } else if output.is_primary {
        '*'
    } else {
        ' '
    };
    let state = output.mode.map_or_else(
        || "off".to_owned(),
        |mode| {
            format!(
                "{}x{}@{}\t{},{}\tscale {}{}",
                mode.width,
                mode.height,
                f64::from(mode.refresh_millihertz) / 1000.0,
                output.position[0],
                output.position[1],
                output.scale,
                if output.is_scanned_out {
                    "\tdirect scanout"
                } else {
                    ""
                }
            )
        },
    );
    let display = format!("{} {}", output.make, output.model);
    writeln!(
        text,
        "{}",
        format!("{mark} {}\t{state}\t{}", output.connector, display.trim()).trim_end()
    )
    .expect("writing to a String cannot fail");
    writeln!(text, "    match = {{ connector = {:?} }}", output.connector)
        .expect("writing to a String cannot fail");
    let display: Vec<String> = [
        ("make", &output.make),
        ("model", &output.model),
        ("serial", &output.serial),
    ]
    .iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(key, value)| format!("{key} = {value:?}"))
    .collect();
    if !display.is_empty() {
        writeln!(text, "    match = {{ {} }}", display.join(", "))
            .expect("writing to a String cannot fail");
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{ModeDescription, WindowDescription, WorkspaceDescription};

    use super::*;

    #[test]
    fn windows_print_a_line_each() {
        let reply = Reply::Windows {
            windows: vec![WindowDescription {
                id: 7,
                title: "~/scm".to_owned(),
                app_id: "kitty".to_owned(),
                workspace: None,
                is_focused: true,
                is_minimized: false,
                is_shaded: true,
                parent: None,
            }],
        };
        assert_eq!(readable(&reply), "7\t*\tf-s\tkitty\t~/scm\n");
    }

    #[test]
    fn a_brightness_prints_in_percent_or_says_there_is_no_backlight() {
        let lit = Reply::Brightness { percent: Some(40) };
        assert_eq!(readable(&lit), "40%\n");
        let none = Reply::Brightness { percent: None };
        assert_eq!(readable(&none), "no backlight\n");
    }

    #[test]
    fn the_shown_workspace_is_marked() {
        let reply = Reply::Workspaces {
            workspaces: vec![
                WorkspaceDescription {
                    number: 1,
                    name: "one".to_owned(),
                    is_current: false,
                },
                WorkspaceDescription {
                    number: 2,
                    name: "two".to_owned(),
                    is_current: true,
                },
            ],
        };
        assert_eq!(readable(&reply), "  1\tone\n* 2\ttwo\n");
    }

    #[test]
    fn outputs_print_with_matches_to_paste() {
        let reply = Reply::Outputs {
            outputs: vec![
                OutputDescription {
                    connector: "HDMI-A-1".to_owned(),
                    make: "Acer".to_owned(),
                    model: "XB271HU".to_owned(),
                    serial: String::new(),
                    is_enabled: true,
                    is_primary: true,
                    mode: Some(ModeDescription {
                        width: 1920,
                        height: 1080,
                        refresh_millihertz: 60_000,
                    }),
                    position: [0, 0],
                    scale: 1.0,
                    modes: Vec::new(),
                    preferred_mode: None,
                    transform: vaht_ipc::OutputTransform::Normal,
                    is_scanned_out: false,
                },
                OutputDescription {
                    connector: "eDP-1".to_owned(),
                    make: String::new(),
                    model: String::new(),
                    serial: String::new(),
                    is_enabled: false,
                    is_primary: false,
                    mode: None,
                    position: [0, 0],
                    scale: 1.0,
                    modes: Vec::new(),
                    preferred_mode: None,
                    transform: vaht_ipc::OutputTransform::Normal,
                    is_scanned_out: false,
                },
            ],
            profile: Some("desk".to_owned()),
        };
        assert_eq!(
            readable(&reply),
            "profile desk\n\
             * HDMI-A-1\t1920x1080@60\t0,0\tscale 1\tAcer XB271HU\n    \
             match = { connector = \"HDMI-A-1\" }\n    \
             match = { make = \"Acer\", model = \"XB271HU\" }\n\
             - eDP-1\toff\n    \
             match = { connector = \"eDP-1\" }\n"
        );
    }
}
