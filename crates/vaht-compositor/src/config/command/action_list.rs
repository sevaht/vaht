//! What each action is given and does, for a person: what `vaht actions` lists.

use serde::Serialize;

/// What an action is called, given and does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ActionDescription {
    /// Its name, the first word of a command.
    pub name: &'static str,
    /// What follows the name: `<..>` stands for a value, `[..]` may be left
    /// out, and `|` is between choices. Empty for an action that takes nothing.
    pub arguments: &'static str,
    /// What it does, in a sentence.
    pub summary: &'static str,
}

impl ActionDescription {
    /// Describes the action `name`.
    const fn new(name: &'static str, arguments: &'static str, summary: &'static str) -> Self {
        Self {
            name,
            arguments,
            summary,
        }
    }

    /// Returns how it is written: its name, then what it is given.
    #[must_use]
    pub fn usage(&self) -> String {
        format!("{} {}", self.name, self.arguments)
            .trim_end()
            .to_owned()
    }
}

/// Every action, sorted by name.
///
/// "The window" is the one a command names, the one clicked, or the focused
/// one. Tests keep the list in step with the parser.
pub const ACTIONS: [ActionDescription; 83] = [
    ActionDescription::new(
        "activate",
        "",
        "Brings the window into sight, above the others, and focuses it.",
    ),
    ActionDescription::new(
        "activate-tray-item",
        "<number>",
        "Clicks the tray item of that number, from 1 at the left (`vaht tray` lists them).",
    ),
    ActionDescription::new(
        "activate-window-list-entry",
        "<number>",
        "Does what a click on the window list's entry of that number does, from 1 at the left.",
    ),
    ActionDescription::new(
        "add-window-rule",
        "",
        "Opens the Window rules window with a new rule for the window.",
    ),
    ActionDescription::new("add-workspace", "", "Adds a workspace at the end."),
    ActionDescription::new(
        "apply-profile",
        "<name>",
        "Applies the output profile of that name (`vaht profiles` lists them).",
    ),
    ActionDescription::new(
        "arrange",
        "[grid|columns|rows]",
        "Tiles the windows shown on the window's output; a grid unless told.",
    ),
    ActionDescription::new("bindings-settings", "", "Opens the Bindings window."),
    ActionDescription::new(
        "blur",
        "[on|off]",
        "Changes whether what is behind the window is blurred where its program asks.",
    ),
    ActionDescription::new(
        "brightness",
        "up [<percent>] | down [<percent>] | set <percent>",
        "Changes how bright the backlit screen looks; by 5% unless told.",
    ),
    ActionDescription::new(
        "browser",
        "",
        "Starts the web browser `[programs]` names, or the one vaht finds.",
    ),
    ActionDescription::new(
        "click-button",
        "<name> [<mouse button>]",
        "Clicks the taskbar button of that name, with the left button unless told.",
    ),
    ActionDescription::new("close", "", "Asks the window to close."),
    ActionDescription::new(
        "command-dialog",
        "",
        "Opens the dialog that runs one of these actions.",
    ),
    ActionDescription::new(
        "custom-menu",
        "<name>",
        "Opens the menu `[menu.<name>]` of `menus.toml`.",
    ),
    ActionDescription::new(
        "cycle-primary-output",
        "",
        "Makes the next output the primary one.",
    ),
    ActionDescription::new(
        "cycle-profile",
        "",
        "Applies the next output profile that fits the outputs connected.",
    ),
    ActionDescription::new(
        "exec",
        "<command line>",
        "Runs a command line with `sh -c`.",
    ),
    ActionDescription::new("exit", "", "Ends the session."),
    ActionDescription::new(
        "focus",
        "",
        "Gives the window the keyboard focus, if it is in sight.",
    ),
    ActionDescription::new(
        "focus-attention",
        "",
        "Brings forward the window that last asked for attention.",
    ),
    ActionDescription::new(
        "focus-direction",
        "left|right|up|down",
        "Focuses and raises the nearest window that way.",
    ),
    ActionDescription::new(
        "focus-or-exec",
        "<app id> <command line>",
        "Brings the application's topmost window forward, or runs the command line if it has none.",
    ),
    ActionDescription::new(
        "fullscreen",
        "[on|off]",
        "Makes the window cover its whole output, or no longer.",
    ),
    ActionDescription::new("global-settings", "", "Opens the Global settings window."),
    ActionDescription::new(
        "go-to-marked-window",
        "<key>",
        "Brings forward the window `mark-window` marked with that key.",
    ),
    ActionDescription::new("hide-menus", "", "Closes every open menu."),
    ActionDescription::new(
        "key-mode",
        "<name> [<end chord>]",
        "Switches to a key mode until the chord, Escape unless told; `default` goes back.",
    ),
    ActionDescription::new("kill", "", "Ends the window's program at once."),
    ActionDescription::new(
        "lock",
        "",
        "Starts the screen locker `[programs]` names, or the one vaht finds.",
    ),
    ActionDescription::new(
        "lower",
        "",
        "Moves the window below the others of its layer.",
    ),
    ActionDescription::new(
        "mark-window",
        "<key>",
        "Marks the window with a key, any word, for `go-to-marked-window`.",
    ),
    ActionDescription::new(
        "maximize",
        "[horizontal|vertical] [on|off]",
        "Maximizes the window, along one axis or both, or no longer.",
    ),
    ActionDescription::new("menu-settings", "", "Opens the Menus window."),
    ActionDescription::new(
        "minimize",
        "[on|off]",
        "Minimizes the window; `off` puts it back where it was.",
    ),
    ActionDescription::new(
        "move",
        "<right> <down>",
        "Moves the window by so many logical pixels, which may be negative.",
    ),
    ActionDescription::new(
        "move-to",
        "<x> <y>",
        "Moves the window's frame there, in logical pixels.",
    ),
    ActionDescription::new(
        "next-window",
        "",
        "Focuses and raises the next window, the most recently focused first.",
    ),
    ActionDescription::new("output-settings", "", "Opens the Output settings window."),
    ActionDescription::new(
        "previous-window",
        "",
        "Focuses and raises the previous window.",
    ),
    ActionDescription::new(
        "pseudo-transparent",
        "[on|off]",
        "Changes showing only the wallpaper through the window's clear parts.",
    ),
    ActionDescription::new(
        "raise",
        "",
        "Moves the window above the others of its layer.",
    ),
    ActionDescription::new(
        "reapply-rules",
        "",
        "Applies the window rules again to every window.",
    ),
    ActionDescription::new("reload", "", "Reads every configuration file again."),
    ActionDescription::new(
        "remove-last-workspace",
        "",
        "Removes the last workspace; its windows go to the one before.",
    ),
    ActionDescription::new(
        "rename-workspace",
        "<name>",
        "Names the workspace shown, until the settings are read again.",
    ),
    ActionDescription::new(
        "resize",
        "<wider> <taller>",
        "Grows the window's content by so many logical pixels, which may be negative.",
    ),
    ActionDescription::new(
        "resize-to",
        "<width> <height>",
        "Sizes the window's content, in logical pixels.",
    ),
    ActionDescription::new("root-menu", "", "Opens the root menu."),
    ActionDescription::new("rule-settings", "", "Opens the Window rules window."),
    ActionDescription::new("run-dialog", "", "Opens the dialog that runs a program."),
    ActionDescription::new(
        "save-profile",
        "<name>",
        "Writes how the outputs are set up now as the output profile of that name.",
    ),
    ActionDescription::new(
        "save-settings",
        "",
        "Writes the settings changed in place into `settings.toml`.",
    ),
    ActionDescription::new(
        "screens-off",
        "",
        "Puts every screen to sleep until the next input.",
    ),
    ActionDescription::new(
        "screenshot",
        "[all|output|window|framed-window] [<directory>]",
        "Saves a picture of every output, one output or the window.",
    ),
    ActionDescription::new(
        "send-to-output",
        "next|previous|<number>|<connector>",
        "Moves the window to another output, numbered from 1 at the left.",
    ),
    ActionDescription::new(
        "send-to-workspace",
        "<number>|<name>|next|previous|last",
        "Moves the window to a workspace.",
    ),
    ActionDescription::new(
        "set-alpha",
        "[<both> | <focused> <unfocused>]",
        "Sets how opaque the window is, 0 to 255 or a change such as `+10`; as the settings say without one.",
    ),
    ActionDescription::new(
        "set-environment",
        "<name> [<value>]",
        "Sets an environment variable for the programs vaht starts.",
    ),
    ActionDescription::new(
        "set-layer",
        "above-dock|dock|top|normal|bottom|desktop",
        "Moves the window to a layer.",
    ),
    ActionDescription::new(
        "set-primary-output",
        "<connector>",
        "Makes that output the primary one.",
    ),
    ActionDescription::new(
        "set-setting",
        "<key> <value>",
        "Changes a setting in place: `set-setting focus.model sloppy`.",
    ),
    ActionDescription::new(
        "set-style",
        "[--output <connector>]... [--workspace <number>]... [--style-variant <name>] <style>|--match-wider",
        "Uses a style or a variant of it, everywhere or only there; or there what is used elsewhere.",
    ),
    ActionDescription::new(
        "set-title",
        "[<title>]",
        "Gives the window a title, or its program's again.",
    ),
    ActionDescription::new(
        "set-title-dialog",
        "",
        "Opens the dialog that gives the window a title.",
    ),
    ActionDescription::new(
        "shade",
        "[on|off]",
        "Rolls the window up into its titlebar, or down again.",
    ),
    ActionDescription::new(
        "show-desktop",
        "",
        "Minimizes the windows shown; again, restores them.",
    ),
    ActionDescription::new(
        "snap-step",
        "left|right|up|down",
        "Snaps the window one step that way: halves, quarters, maximized.",
    ),
    ActionDescription::new(
        "start-moving",
        "",
        "Drags the window with the pointer; for mouse bindings.",
    ),
    ActionDescription::new(
        "start-resizing",
        "[nearest-corner|<corner>|<edge>]",
        "Drags the window's edges with the pointer; for mouse bindings.",
    ),
    ActionDescription::new(
        "stick",
        "[on|off]",
        "Shows the window on every workspace, or on this one alone.",
    ),
    ActionDescription::new(
        "take-to-workspace",
        "<number>|<name>|next|previous|last",
        "Moves the window to a workspace and shows it.",
    ),
    ActionDescription::new(
        "taskbar-to-output",
        "next|previous|<number>|<connector>",
        "Shows the taskbar on another output.",
    ),
    ActionDescription::new(
        "terminal",
        "",
        "Starts the terminal `[programs]` names, or the one vaht finds.",
    ),
    ActionDescription::new(
        "tile",
        "<x> <y> <width> <height>",
        "Places the window on a part of its output, in thousandths: `tile 0 0 500 1000` is the left half.",
    ),
    ActionDescription::new(
        "toggle-frame",
        "",
        "Shows the window without its frame, or with it again.",
    ),
    ActionDescription::new("toggle-taskbar", "", "Turns the taskbar off, or on again."),
    ActionDescription::new(
        "tray-item-menu",
        "<number>",
        "Opens the menu of the tray item of that number, from 1 at the left.",
    ),
    ActionDescription::new(
        "unset-setting",
        "<key>",
        "Puts a setting changed in place back to its default.",
    ),
    ActionDescription::new("window-list-menu", "", "Opens the menu of every window."),
    ActionDescription::new("window-menu", "", "Opens the window's menu."),
    ActionDescription::new(
        "workspace",
        "<number>|<name>|next|previous|last",
        "Shows a workspace.",
    ),
    ActionDescription::new("workspace-menu", "", "Opens the workspace menu."),
];

#[cfg(test)]
mod tests {
    use super::super::Action;
    use super::*;

    #[test]
    fn the_list_is_sorted() {
        assert!(ACTIONS.is_sorted_by_key(|action| action.name));
    }

    #[test]
    fn an_action_takes_nothing_exactly_when_its_description_says_so() {
        for action in ACTIONS {
            let mut depth = 0_u32;
            let needs = action.arguments.chars().any(|character| {
                match character {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ => return depth == 0 && character.is_alphabetic(),
                }
                false
            });
            let alone = Action::parse(action.name);
            assert_eq!(alone.is_err(), needs, "{}: {alone:?}", action.name);
            let with_too_many = Action::parse(&format!("{} a b c d e", action.name));
            if action.arguments.is_empty() {
                assert!(with_too_many.is_err(), "{} takes something", action.name);
            }
        }
    }

    #[test]
    fn every_choice_an_action_describes_is_one_it_takes() {
        for action in ACTIONS {
            let choices = action.arguments.trim_matches(['[', ']']).split('|');
            for word in choices.filter(|choice| !choice.contains(['<', ' ', '[', ']'])) {
                if word.is_empty() {
                    continue;
                }
                let command = format!("{} {word}", action.name);
                assert!(Action::parse(&command).is_ok(), "{command}");
            }
        }
    }
}
