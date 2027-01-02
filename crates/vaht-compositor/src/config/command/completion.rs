//! Completing a command as it is typed (the command dialog's Tab).
//!
//! The action's name, then its first argument, from the words its parser takes
//! and the names vaht knows now.

use strum::VariantNames as _;

use super::action_list::ACTIONS;
use vaht_ipc::StyleVariantName;

use super::{ResizeFrom, StyleAssignment};
use crate::screenshot::ScreenshotTarget;
use crate::window_manager::{ArrangeStyle, Axes, Direction, StackLayer, StateChange};

/// The names vaht knows now, which arguments are completed from.
#[derive(Debug, Clone, Default)]
pub(crate) struct KnownNames {
    /// The styles that can be set.
    pub(crate) styles: Vec<String>,
    /// The style variants that can be set.
    pub(crate) style_variants: Vec<StyleVariantName>,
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
    /// The workspaces' names, in order.
    pub(crate) workspaces: Vec<String>,
}

/// Returns the words that could finish the last word of `line`, sorted and each
/// once.
///
/// An action's name for the first word, else the action's first argument. A
/// later argument is completed only for `set-style`.
pub(crate) fn complete(line: &str, known: &KnownNames) -> Vec<String> {
    let (before, word) = line
        .rfind(char::is_whitespace)
        .map_or(("", line), |at| line.split_at(at + 1));
    let words: Vec<&str> = before.split_whitespace().collect();
    let mut names: Vec<String> = match words.as_slice() {
        [] => ACTIONS
            .iter()
            .map(|action| action.name.to_owned())
            .collect(),
        ["set-style", given @ ..] => style_arguments(given, word, known),
        [action] => first_arguments(action, known),
        _ => Vec::new(),
    };
    names.retain(|name| name.starts_with(word));
    names.sort_unstable();
    names.dedup();
    names
}

/// Returns what can follow `set-style`'s `given` arguments, `word` being typed.
///
/// A connector, a workspace's number or a variant after its flag, else a style
/// (one that has the variant given), or the flags once a dash is typed. A
/// variant whose name has a space is not offered: words are what is finished.
fn style_arguments(given: &[&str], word: &str, known: &KnownNames) -> Vec<String> {
    let flags = [
        StyleAssignment::OUTPUT_FLAG,
        StyleAssignment::CONNECTOR_FLAG,
        StyleAssignment::WORKSPACE_FLAG,
        StyleAssignment::VARIANT_FLAG,
    ];
    let (pairs, rest) = given.as_chunks::<2>();
    if !pairs.iter().all(|[flag, _]| flags.contains(flag)) {
        return Vec::new();
    }
    match rest {
        [StyleAssignment::OUTPUT_FLAG | StyleAssignment::CONNECTOR_FLAG] => {
            known.connectors.clone()
        }
        [StyleAssignment::WORKSPACE_FLAG] => (1..=known.workspaces.len())
            .map(|number| number.to_string())
            .collect(),
        [StyleAssignment::VARIANT_FLAG] => known
            .style_variants
            .iter()
            .filter_map(|base| base.style_variant.clone())
            .filter(|name| !name.contains(char::is_whitespace))
            .collect(),
        [] if word.starts_with('-') => owned(&flags),
        [] => {
            let variant = pairs
                .iter()
                .rfind(|[flag, _]| *flag == StyleAssignment::VARIANT_FLAG)
                .map(|[_, name]| *name);
            match variant {
                None => known.styles.clone(),
                Some(name) => known
                    .style_variants
                    .iter()
                    .filter(|base| base.style_variant.as_deref() == Some(name))
                    .map(|base| base.style.clone())
                    .collect(),
            }
        }
        _ => Vec::new(),
    }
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
            .chain(owned(&StateChange::WORDS))
            .collect(),
        "minimize" | "fullscreen" | "shade" | "stick" | "pseudo-transparent" | "blur" => {
            owned(&StateChange::WORDS)
        }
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
            let mut names = targets(known.workspaces.len());
            names.push("last".to_owned());
            names.extend(known.workspaces.iter().cloned());
            names
        }
        "send-to-output" | "taskbar-to-output" => {
            let mut names = targets(known.connectors.len());
            names.extend(known.connectors.iter().cloned());
            names
        }
        "set-primary-output" => known.connectors.clone(),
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
            style_variants: vec![
                StyleVariantName::named("Dark", "night"),
                StyleVariantName::named("Dark", "red tint"),
            ],
            profiles: vec!["office".to_owned(), "single".to_owned()],
            connectors: vec!["DP-2".to_owned(), "HDMI-A-1".to_owned()],
            menus: vec!["root".to_owned(), "tools".to_owned()],
            key_modes: vec!["moving".to_owned()],
            settings: vec!["focus.model".to_owned(), "menus.icons".to_owned()],
            workspaces: ["web", "mail", "3"].map(str::to_owned).to_vec(),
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
        assert_eq!(complete("", &known()).len(), ACTIONS.len());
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
            ["1", "2", "3", "last", "mail", "next", "previous", "web"]
        );
        assert_eq!(complete("set-setting focus", &known()), ["focus.model"]);
        assert!(
            complete("set-setting focus.model ", &known()).is_empty(),
            "a later argument is not completed"
        );
        assert!(complete("close ", &known()).is_empty(), "it takes none");
    }

    #[test]
    fn set_style_completes_styles_and_the_outputs_after_the_flag() {
        assert_eq!(complete("set-style ", &known()), ["Dark", "Light"]);
        assert_eq!(
            complete("set-style -", &known()),
            ["--connector", "--output", "--style-variant", "--workspace"]
        );
        assert_eq!(
            complete("set-style --style-variant ", &known()),
            ["night"],
            "one whose name is a word"
        );
        assert_eq!(
            complete("set-style --style-variant night ", &known()),
            ["Dark"]
        );
        assert_eq!(
            complete("set-style --output DP-2 --workspace ", &known()),
            ["1", "2", "3"]
        );
        assert_eq!(
            complete("set-style --output ", &known()),
            ["DP-2", "HDMI-A-1"]
        );
        assert_eq!(
            complete("set-style --connector ", &known()),
            ["DP-2", "HDMI-A-1"]
        );
        assert_eq!(complete("set-style --output DP-2 L", &known()), ["Light"]);
    }

    #[test]
    fn every_argument_offered_is_one_the_action_takes() {
        let known = known();
        // `set-setting` takes the keys `unset-setting` does, then a value.
        for action in ACTIONS
            .iter()
            .map(|action| action.name)
            .filter(|name| *name != "set-setting")
        {
            for argument in complete(&format!("{action} "), &known) {
                let command = format!("{action} {argument}");
                let parsed = Action::parse(&command);
                assert!(parsed.is_ok(), "{command}: {parsed:?}");
            }
        }
    }
}
