//! Tests that whatever vaht can be asked, a command asks: a request, a list or
//! a file added without one fails here.

use std::collections::BTreeSet;
use std::process::Command;

use clap::{CommandFactory as _, Parser as _, ValueEnum as _};
use vaht_ipc::{ConfigFile, Request};

use super::{Arguments, ConfigFileArgument, EventList, LiveCommand, Subcommand};

/// How a person or a script makes a request.
enum Asked {
    /// With this command line, which is that request alone.
    By(&'static [&'static str]),
    /// With this command, which asks more, or reads what to ask with first.
    Within(&'static str),
    /// Not at all: it is between vaht and its own windows, for this reason.
    #[expect(dead_code, reason = "the reason is for who reads the table")]
    ByOwnWindows(&'static str),
}

/// Every request, by its name in the protocol, and how it is made.
const REQUESTS: &[(&str, Asked)] = &[
    ("version", Asked::By(&["version"])),
    ("diagnostics", Asked::Within("doctor")),
    ("run", Asked::By(&["run", "workspace", "2"])),
    ("complete", Asked::By(&["complete", "work"])),
    ("windows", Asked::By(&["windows"])),
    (
        "wait-window",
        Asked::By(&["wait-window", "--match", "app_id=kitty"]),
    ),
    ("pointer", Asked::Within("pointer")),
    ("move-pointer", Asked::Within("pointer")),
    ("press-pointer", Asked::Within("pointer")),
    ("release-pointer", Asked::Within("pointer")),
    ("scroll-pointer", Asked::Within("pointer")),
    ("workspaces", Asked::By(&["workspaces"])),
    ("outputs", Asked::By(&["outputs"])),
    ("profiles", Asked::By(&["profiles"])),
    ("apply-profile", Asked::By(&["profiles", "apply", "desk"])),
    (
        "arrange-outputs",
        Asked::By(&["outputs", "set", "DP-1", "--off"]),
    ),
    ("keep-outputs", Asked::By(&["outputs", "keep"])),
    ("revert-outputs", Asked::By(&["outputs", "revert"])),
    (
        "edit-computer",
        Asked::By(&["computer", "remove", "legion"]),
    ),
    ("edit-profiles", Asked::By(&["profiles", "remove", "desk"])),
    ("brightness", Asked::By(&["brightness"])),
    ("status", Asked::By(&["status"])),
    ("tray", Asked::By(&["tray"])),
    ("input-devices", Asked::By(&["input-devices"])),
    ("background-work", Asked::Within("subscribe")),
    (
        "wallpaper-previews",
        Asked::ByOwnWindows("asking takes away the files of whoever asked before"),
    ),
    (
        "frame-preview",
        Asked::By(&["style", "preview", "frame.png"]),
    ),
    ("subscribe", Asked::By(&["subscribe", "windows"])),
    ("stall-render", Asked::By(&["stall-render", "300"])),
    ("log-filter", Asked::By(&["log-filter"])),
    ("config-files", Asked::By(&["config", "files"])),
    ("style-files", Asked::By(&["style", "list"])),
    ("style-file-read", Asked::By(&["style", "export", "mine"])),
    ("style-file-edit", Asked::By(&["style", "remove", "mine"])),
    (
        "edit-style-variant",
        Asked::By(&["style", "remove-variant", "classic", "night"]),
    ),
    (
        "edit-interface-variant",
        Asked::By(&["interface", "remove-variant", "compact"]),
    ),
    ("style-options", Asked::By(&["style", "options"])),
    ("style", Asked::By(&["style", "show"])),
    (
        "dialog-theme",
        Asked::ByOwnWindows("it is about the asking program's own window"),
    ),
    ("config-schema", Asked::Within("config")),
    ("config-read", Asked::By(&["config", "get"])),
    (
        "config-edit",
        Asked::By(&["config", "set", "focus.model", "sloppy"]),
    ),
    ("config-export", Asked::Within("config")),
    ("config-apply", Asked::Within("config")),
    ("config-diff", Asked::By(&["config", "diff"])),
    ("config-save", Asked::By(&["config", "save"])),
    ("config-revert", Asked::By(&["config", "revert"])),
    ("bindings-read", Asked::By(&["bindings", "list"])),
    ("bindings-edit", Asked::By(&["bindings", "add-mode", "m"])),
    ("record-chord", Asked::By(&["bindings", "record"])),
    ("rules-read", Asked::By(&["rules", "list"])),
    ("rules-edit", Asked::By(&["rules", "remove", "1"])),
    ("menus-read", Asked::By(&["menus", "list"])),
    ("menus-edit", Asked::By(&["menus", "remove", "games"])),
    (
        "take-rule-subject",
        Asked::ByOwnWindows("it hands the Window rules window what add-window-rule was run on"),
    ),
    ("pick-window", Asked::By(&["pick-window"])),
    ("pick", Asked::Within("pick")),
];

/// Returns the names the enum `name` of the protocol has in its schema.
fn names_in_schema(name: &str, tag: Option<&str>) -> BTreeSet<String> {
    let schema = vaht_ipc::schema();
    let variants = schema["$defs"][name]["oneOf"]
        .as_array()
        .expect("the schema lists an enum's variants");
    variants
        .iter()
        .map(|variant| {
            let named = tag.map_or(variant, |tag| &variant["properties"][tag]);
            named["const"]
                .as_str()
                .expect("a variant has a name")
                .to_owned()
        })
        .collect()
}

/// Returns the request `words`, a command line after `vaht`, makes.
fn request_of(words: &[&str]) -> Request {
    let arguments = Arguments::try_parse_from([&["vaht"], words].concat())
        .unwrap_or_else(|error| panic!("{words:?}: {error}"));
    let request = match arguments.command.expect("a command was given") {
        Subcommand::Live(command) => command.to_request(),
        Subcommand::Config { command } => command.to_request(),
        other @ (Subcommand::Import { .. }
        | Subcommand::Doctor
        | Subcommand::Nested(_)
        | Subcommand::Generate { .. }
        | Subcommand::IpcSchema
        | Subcommand::Actions) => panic!("{other:?} asks vaht nothing"),
    };
    request.unwrap_or_else(|| panic!("{words:?} is no one request"))
}

#[test]
fn every_request_has_a_command() {
    let listed: BTreeSet<String> = REQUESTS
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    assert_eq!(
        listed,
        names_in_schema("Request", Some("request")),
        "each request of the protocol is in the table, with the command that makes it"
    );
    for (name, asked) in REQUESTS {
        match asked {
            Asked::By(words) => {
                let request = serde_json::to_value(request_of(words)).expect("plain data");
                assert_eq!(request["request"], *name, "vaht {words:?}");
            }
            Asked::Within(command) => {
                assert!(
                    Arguments::command().find_subcommand(command).is_some(),
                    "{command}"
                );
            }
            Asked::ByOwnWindows(_) => {}
        }
    }
}

#[test]
fn every_list_can_be_subscribed_to_but_what_each_window_has_its_own_of() {
    let mut offered: BTreeSet<String> = EventList::value_variants()
        .iter()
        .map(|list| {
            let kind = serde_json::to_value(list.kind()).expect("a plain name");
            kind.as_str().expect("a plain name").to_owned()
        })
        .collect();
    offered.insert("dialog-theme".to_owned());
    assert_eq!(offered, names_in_schema("EventKind", None));
}

#[test]
fn every_file_can_be_named() {
    let offered: BTreeSet<ConfigFile> = ConfigFileArgument::value_variants()
        .iter()
        .map(|argument| argument.file())
        .collect();
    assert_eq!(offered, ConfigFile::ALL.into());
}

/// The scripting guide.
const GUIDE: &str = include_str!("../../../../docs/scripting.md");

/// Returns the words of `command` as a shell splits them.
#[expect(
    clippy::disallowed_methods,
    reason = "the test asks a shell how it splits a command; Launcher starts a user's programs"
)]
fn shell_words(command: &str) -> Vec<String> {
    let output = Command::new("sh")
        .args(["-c", &format!("set -f; printf '%s\\n' {command}")])
        .output()
        .expect("there is a shell");
    assert!(output.status.success(), "{command}: {output:?}");
    String::from_utf8(output.stdout)
        .expect("the guide is UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Returns every command the guide's examples run.
fn commands_in_examples() -> Vec<&'static str> {
    GUIDE
        .split("```")
        .filter_map(|block| block.strip_prefix("sh\n"))
        .flat_map(str::lines)
        .filter(|line| !line.starts_with('#'))
        .flat_map(|line| line.split(" | "))
        .flat_map(|part| part.split(" || "))
        .map(|part| part.split(" > ").next().unwrap_or(part))
        .map(|part| part.trim_end_matches('\\').trim())
        .filter(|part| part.starts_with("vaht "))
        .collect()
}

/// Returns every `vaht run` the guide's text names.
fn run_commands_in_text() -> impl Iterator<Item = &'static str> {
    GUIDE
        .split("```")
        .step_by(2)
        .flat_map(|text| text.split('`').skip(1).step_by(2))
        .filter(|command| command.starts_with("vaht run "))
}

/// Reads `command` as the shell and vaht do.
fn parsed(command: &str) -> Arguments {
    Arguments::try_parse_from(shell_words(command))
        .unwrap_or_else(|error| panic!("{command}: {error}"))
}

#[test]
fn every_command_in_the_scripting_guide_is_one_vaht_takes() {
    let commands = commands_in_examples();
    assert!(commands.len() > 20, "the guide has examples: {commands:?}");
    for command in commands {
        parsed(command);
    }
}

#[test]
fn every_action_in_the_scripting_guide_is_one_there_is() {
    let commands = commands_in_examples()
        .into_iter()
        .chain(run_commands_in_text());
    let mut checked = 0;
    for command in commands {
        let Some(Subcommand::Live(LiveCommand::Run { action, .. })) = parsed(command).command
        else {
            continue;
        };
        let is_read_elsewhere = action == LiveCommand::FROM_STANDARD_INPUT;
        if is_read_elsewhere || action.starts_with(['[', '{']) {
            continue;
        }
        let name = action.split(' ').next().unwrap_or(&action);
        assert!(
            vaht_compositor::ACTIONS
                .iter()
                .any(|action| action.name == name),
            "{command}"
        );
        checked += 1;
    }
    assert!(checked > 10, "the guide runs actions, not {checked}");
}
