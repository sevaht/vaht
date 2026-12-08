//! Completing a command as it is typed (the command dialog's Tab): the
//! action's name, then its first argument, from the words its parser takes
//! and the names vaht knows now.

use strum::VariantNames as _;

use super::ResizeFrom;
use super::action::ACTION_NAMES;
use crate::screenshot::ScreenshotTarget;
use crate::window_manager::{ArrangeStyle, Axes, Direction, StackLayer};

/// The names vaht knows now, which arguments are completed from.
#[derive(Debug, Clone, Default)]
pub(crate) struct KnownNames {
    /// The styles that can be set.
    pub(crate) styles: Vec<String>,
    /// The output profiles.
    pub(crate) profiles: Vec<String>,
    /// The outputs' connectors, in the order vaht found them.
    pub(crate) connectors: Vec<String>,
    /// The menus `menus.toml` defines.
    pub(crate) menus: Vec<String>,
    /// The key modes the bindings define.
    pub(crate) key_modes: Vec<String>,
    /// Every setting, by its dotted key: `focus.model`.
    pub(crate) settings: Vec<String>,
    /// How many workspaces there are.
    pub(crate) workspace_count: usize,
}

/// Returns the words that could finish the last word of `line`, sorted and
/// each once: an action's name for the first word, else the action's first
/// argument. A later argument is not completed.
pub(crate) fn complete(line: &str, known: &KnownNames) -> Vec<String> {
    let (before, word) = line
        .rfind(char::is_whitespace)
        .map_or(("", line), |at| line.split_at(at + 1));
    let mut words = before.split_whitespace();
    let mut names: Vec<String> = match (words.next(), words.next()) {
        (None, _) => ACTION_NAMES.iter().map(|&name| name.to_owned()).collect(),
        (Some(action), None) => first_arguments(action, known),
        (Some(_), Some(_)) => Vec::new(),
    };
    names.retain(|name| name.starts_with(word));
    names.sort_unstable();
    names.dedup();
    names
}

/// Returns `names`, owned.
fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

/// Returns `next`, `previous` and the numbers from 1 to `count`.
fn targets(count: usize) -> Vec<String> {
    ["next".to_owned(), "previous".to_owned()]
        .into_iter()
        .chain((1..=count).map(|number| number.to_string()))
        .collect()
}

/// Returns what the first argument of the action `action` can be.
fn first_arguments(action: &str, known: &KnownNames) -> Vec<String> {
    match action {
        // Both is what `maximize` alone does.
        "maximize" => owned(Axes::VARIANTS)
            .into_iter()
            .filter(|axes| *axes != Axes::Both.to_string())
            .collect(),
        "snap-step" | "focus-direction" => owned(Direction::VARIANTS),
        "arrange" => owned(ArrangeStyle::VARIANTS),
        "set-layer" => StackLayer::ALL
            .iter()
            .map(|&(_, name, _)| name.to_owned())
            .collect(),
        "start-resizing" => std::iter::once(ResizeFrom::NEAREST_CORNER)
            .chain(ResizeFrom::EDGES.iter().map(|&(name, ..)| name))
            .map(str::to_owned)
            .collect(),
        "screenshot" => ScreenshotTarget::NAMES
            .iter()
            .map(|&(name, _)| name.to_owned())
            .collect(),
        "workspace" | "send-to-workspace" | "take-to-workspace" => {
            let mut names = targets(known.workspace_count);
            names.push("last".to_owned());
            names
        }
        "send-to-output" => targets(known.connectors.len()),
        "taskbar-to-output" => {
            let mut names = targets(known.connectors.len());
            names.extend(known.connectors.iter().cloned());
            names
        }
        "set-primary-output" => known.connectors.clone(),
        "set-style" => known.styles.clone(),
        "apply-profile" | "save-profile" => known.profiles.clone(),
        "custom-menu" => known.menus.clone(),
        "key-mode" => known.key_modes.clone(),
        "set-setting" | "unset-setting" => known.settings.clone(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Action;

    /// Names like vaht's own.
    fn known() -> KnownNames {
        KnownNames {
            styles: vec!["Dark".to_owned(), "Light".to_owned()],
            profiles: vec!["office".to_owned(), "single".to_owned()],
            connectors: vec!["DP-2".to_owned(), "HDMI-A-1".to_owned()],
            menus: vec!["root".to_owned(), "tools".to_owned()],
            key_modes: vec!["moving".to_owned()],
            settings: vec!["focus.model".to_owned(), "menus.icons".to_owned()],
            workspace_count: 3,
        }
    }

    #[test]
    fn the_first_word_completes_to_action_names() {
        assert_eq!(
            complete("max", &known()),
            ["maximize"],
            "one action starts so"
        );
        assert_eq!(complete("set-s", &known()), ["set-setting", "set-style"]);
        assert_eq!(complete("", &known()).len(), ACTION_NAMES.len());
    }

    #[test]
    fn the_first_argument_completes_from_what_vaht_knows() {
        assert_eq!(complete("apply-profile o", &known()), ["office"]);
        assert_eq!(
            complete("set-primary-output ", &known()),
            ["DP-2", "HDMI-A-1"]
        );
        assert_eq!(
            complete("workspace ", &known()),
            ["1", "2", "3", "last", "next", "previous"]
        );
        assert_eq!(complete("set-setting focus", &known()), ["focus.model"]);
        assert!(
            complete("set-setting focus.model ", &known()).is_empty(),
            "a later argument is not completed"
        );
        assert!(complete("close ", &known()).is_empty(), "it takes none");
    }

    #[test]
    fn every_argument_offered_is_one_the_action_takes() {
        let known = known();
        // `set-setting` takes the keys `unset-setting` does, then a value.
        for action in ACTION_NAMES.iter().filter(|&&name| name != "set-setting") {
            for argument in complete(&format!("{action} "), &known) {
                let command = format!("{action} {argument}");
                let parsed = Action::parse(&command);
                assert!(parsed.is_ok(), "{command}: {parsed:?}");
            }
        }
    }
}
