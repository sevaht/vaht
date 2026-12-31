//! What changing a look writes.
//!
//! The edits of `settings.toml` for each change the Style tab offers, which are
//! also made to the look a profile not in use is to carry ([`apply`]).
//!
//! The look of a [`Scope`] is at [`Scope::look_key`]: every output's is the
//! file's own `style` and `style_options`. Giving a scope one of its own names
//! the style it shows now, and what it does not say matches the wider ones;
//! taking it away puts the scope back to what it would show without.

use vaht_ipc::{
    ConfigEdit, ConfigPath, DialogTheme, Look, LookChoice, Scope, Scoped, StyleOptionChoice,
};

use super::edit_value;

/// A change to a look, which the person made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookChange {
    /// The style is this one, with its options as it says: the choices made
    /// of the last style's are dropped.
    Style(String),
    /// The option of this name is chosen so.
    Option {
        /// The option.
        name: String,
        /// The choice; none to say nothing of it, which has every output's at
        /// the style's default and a narrower scope's match a wider one.
        choice: Option<String>,
    },
    /// Nothing is said of any option: every output's are as the style says, and
    /// a narrower scope's match a wider one's.
    ResetOptions,
    /// vaht's own windows are drawn in this GTK theme; none for as a wider
    /// scope's are, which for every output is the desktop's.
    DialogTheme(Option<DialogTheme>),
}

/// Returns the path of the setting `rest` within the look of `scope`.
fn path(scope: &Scope, rest: &[&str]) -> ConfigPath {
    scope
        .look_key(rest)
        .expect("a look's settings are named, and a style's options too")
}

/// Returns the edits that make `change` to the look of `scope`, which has
/// one of its own.
///
/// # Panics
///
/// Never: every choice is a word JSON holds.
#[must_use]
pub fn edits(scope: &Scope, change: &LookChange) -> Vec<ConfigEdit> {
    match change {
        // For every output, what is unsaid is the default style (and
        // `dialog_theme`'s default below), so choosing it takes the key out:
        // it is then no change from a profile that never said it, rather
        // than a saved line that repeats the default.
        LookChange::Style(style) if scope.is_everywhere() && style == LookChoice::DEFAULT_STYLE => {
            vec![
                ConfigEdit::Unset {
                    path: path(scope, &["style"]),
                },
                ConfigEdit::Unset {
                    path: path(scope, &["style_options"]),
                },
            ]
        }
        LookChange::Style(style) => vec![
            ConfigEdit::Set {
                path: path(scope, &["style"]),
                value: serde_json::Value::String(style.clone()),
            },
            ConfigEdit::Unset {
                path: path(scope, &["style_options"]),
            },
        ],
        LookChange::Option {
            name,
            choice: Some(choice),
        } => vec![ConfigEdit::Set {
            path: path(scope, &["style_options", name]),
            value: serde_json::Value::String(choice.clone()),
        }],
        LookChange::Option { name, choice: None } => vec![ConfigEdit::Unset {
            path: path(scope, &["style_options", name]),
        }],
        LookChange::ResetOptions => vec![ConfigEdit::Unset {
            path: path(scope, &["style_options"]),
        }],
        LookChange::DialogTheme(Some(theme))
            if scope.is_everywhere() && *theme == DialogTheme::default() =>
        {
            vec![ConfigEdit::Unset {
                path: path(scope, &["dialog_theme"]),
            }]
        }
        LookChange::DialogTheme(Some(theme)) => vec![ConfigEdit::Set {
            path: path(scope, &["dialog_theme"]),
            value: serde_json::to_value(theme).expect("a theme is a word"),
        }],
        LookChange::DialogTheme(None) => vec![ConfigEdit::Unset {
            path: path(scope, &["dialog_theme"]),
        }],
    }
}

/// Returns `look` with `edits` made, as `settings.toml` would have it.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of the look or leaves it
/// unreadable.
pub fn apply(look: &Look, edits: &[ConfigEdit]) -> Result<Look, String> {
    // A look's keys are the file's own.
    edit_value::apply(look, edits, |parts| Look::is_key(parts).then_some(parts))
}

/// An option of a style as a scope's look has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownOption {
    /// The option, with the choice in effect there.
    pub option: StyleOptionChoice,
    /// What it can match in a wider scope; none for every output's.
    pub matched: Option<MatchedOption>,
}

/// What an option matches where a scope's look says nothing of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedOption {
    /// What to call matching it: `Match default`.
    pub title: String,
    /// The choice it then has.
    pub choice: String,
    /// Whether it is left to match.
    pub is_in_use: bool,
}

impl ShownOption {
    /// Returns the choice the look itself makes, none where it is left to match
    /// a wider one.
    #[must_use]
    pub fn own_choice(&self) -> Option<&str> {
        let is_matching = self
            .matched
            .as_ref()
            .is_some_and(|matched| matched.is_in_use);
        (!is_matching).then_some(self.option.chosen.as_str())
    }

    /// Returns whether the look has it otherwise than one that says nothing.
    #[must_use]
    pub fn is_chosen(&self) -> bool {
        match &self.matched {
            Some(matched) => !matched.is_in_use,
            None => self.option.chosen != self.option.default,
        }
    }
}

/// Returns the options of a style, `options`, each as `look` has it for
/// `scope`.
///
/// Its default where nothing makes a choice of it, or one the option does not
/// take.
#[must_use]
pub fn as_shown(options: &[StyleOptionChoice], look: &Look, scope: &Scope) -> Vec<ShownOption> {
    let chosen = |choice: &LookChoice, option: &StyleOptionChoice| {
        choice
            .style_options
            .get(&option.name)
            .filter(|chosen| option.kind.takes(chosen, &option.choices))
            .unwrap_or(&option.default)
            .clone()
    };
    let shown = look.resolved(scope);
    let matched = look.matched_by(scope);
    options
        .iter()
        .map(|option| ShownOption {
            option: StyleOptionChoice {
                chosen: chosen(&shown, option),
                ..option.clone()
            },
            matched: matched.as_ref().map(|matched| MatchedOption {
                title: matched.title(),
                choice: chosen(&matched.choice, option),
                is_in_use: matched.is_matching(&option.name),
            }),
        })
        .collect()
}

/// Returns whether `look` itself says which choice `scope` makes of the
/// style's option `name`.
#[must_use]
pub fn says_option(look: &Look, scope: &Scope, name: &str) -> bool {
    let Ok(look) = serde_json::to_value(look) else {
        return false;
    };
    scope
        .look_key(&["style_options", name])
        .iter()
        .flat_map(ConfigPath::parts)
        .try_fold(&look, |table, part| table.get(part))
        .is_some()
}

/// Returns the edit that gives `scope` a look of its own, in the style it
/// shows, `shown`.
///
/// It looks as before, and matches the wider ones in all else.
#[must_use]
pub fn give(scope: &Scope, shown: &LookChoice) -> ConfigEdit {
    ConfigEdit::Set {
        path: path(scope, &["style"]),
        value: serde_json::Value::from(shown.style_name()),
    }
}

/// Returns the edits that take away the look of its own `scope` has.
#[must_use]
pub fn take_away(scope: &Scope, look: &Look) -> Vec<ConfigEdit> {
    let unset = |rest: &[&str]| ConfigEdit::Unset {
        path: path(scope, rest),
    };
    if look.shares_table_with_workspaces(scope) {
        vec![
            unset(&["style"]),
            unset(&["style_options"]),
            unset(&["dialog_theme"]),
        ]
    } else {
        vec![unset(&[])]
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use serde_json::json;
    use vaht_ipc::{StyleOptionKind, WorkspaceNumber};

    use super::*;

    /// Returns workspace `number`.
    fn workspace(number: usize) -> WorkspaceNumber {
        WorkspaceNumber::new(NonZeroUsize::new(number).expect("the number is not zero"))
    }

    /// Returns the look written as `value`.
    fn look(value: serde_json::Value) -> Look {
        serde_json::from_value(value).expect("the test's JSON has the type's shape")
    }

    #[test]
    fn a_scope_given_its_own_look_names_the_shown_style_and_taking_it_away_falls_back() {
        let before = look(json!({ "style": "dark", "style_options": { "accent": "blue" } }));
        let dp2 = Scope::output("DP-2");
        let shown = before.shown_on("DP-2", None).choice;
        let given =
            apply(&before, &[give(&dp2, &shown)]).expect("the test's change suits the settings");
        assert_eq!(
            given.outputs["DP-2"].usual(),
            Some(LookChoice {
                style: Some("dark".to_owned()),
                style_options: [].into(),
                dialog_theme: None,
            })
        );
        assert_eq!(given.shown_on("DP-2", None).choice, shown, "as it was");
        assert!(given.has_own(&dp2));
        let taken =
            apply(&given, &take_away(&dp2, &given)).expect("the test's change suits the settings");
        assert_eq!(taken, before);
    }

    #[test]
    fn an_outputs_usual_look_is_given_and_taken_without_its_workspaces() {
        let before = look(json!({
            "outputs": { "DP-2": { "workspaces": { "2": { "style": "light" } } } },
        }));
        let dp2 = Scope::output("DP-2");
        let shown = before.shown_on("DP-2", None).choice;
        let given =
            apply(&before, &[give(&dp2, &shown)]).expect("the test's change suits the settings");
        assert_eq!(given.outputs["DP-2"].style.as_deref(), Some("default"));
        assert_eq!(given.outputs["DP-2"].workspaces.len(), 1, "kept");
        let taken =
            apply(&given, &take_away(&dp2, &given)).expect("the test's change suits the settings");
        assert_eq!(taken, before);
    }

    #[test]
    fn a_new_style_drops_the_last_ones_options_and_an_option_at_its_default_is_not_written() {
        let before = look(json!({
            "workspace_styles": { "2": { "style": "dark", "style_options": { "accent": "red" } } },
        }));
        let second = Scope {
            output: None,
            workspace: Some(workspace(2)),
        };
        let changed = apply(
            &before,
            &edits(&second, &LookChange::Style("light".to_owned())),
        )
        .expect("the test's change suits the settings");
        assert_eq!(
            changed.workspace_styles[&workspace(2)],
            LookChoice {
                style: Some("light".to_owned()),
                style_options: [].into(),
                dialog_theme: None,
            }
        );
        let option = |choice: Option<&str>| LookChange::Option {
            name: "size".to_owned(),
            choice: choice.map(str::to_owned),
        };
        let chosen = apply(&changed, &edits(&second, &option(Some("large"))))
            .expect("the test's change suits the settings");
        assert_eq!(
            chosen.workspace_styles[&workspace(2)].style_options["size"],
            "large"
        );
        let back = apply(&chosen, &edits(&second, &option(None)))
            .expect("the test's change suits the settings");
        assert_eq!(back, changed);
        let reset = apply(
            &chosen,
            &edits(&Scope::default(), &LookChange::ResetOptions),
        );
        assert_eq!(reset.map(|look| look.style_options), Ok([].into()));
    }

    #[test]
    fn an_option_shows_the_choice_made_of_it_or_its_default() {
        let option = |name: &str| StyleOptionChoice {
            name: name.to_owned(),
            kind: StyleOptionKind::Listed,
            label: None,
            checkbox: None,
            group: None,
            default: "small".to_owned(),
            chosen: "small".to_owned(),
            choices: vec!["small".to_owned(), "large".to_owned()],
            groups: [].into(),
        };
        let look = look(json!({ "style_options": { "size": "large", "gap": "huge" } }));
        let chosen: Vec<String> = as_shown(
            &[option("size"), option("gap"), option("pad")],
            &look,
            &Scope::default(),
        )
        .into_iter()
        .map(|shown| shown.option.chosen)
        .collect();
        assert_eq!(chosen, ["large", "small", "small"], "huge is not offered");
    }

    #[test]
    fn a_font_shows_whatever_family_is_chosen() {
        let font = StyleOptionChoice {
            name: "font".to_owned(),
            kind: StyleOptionKind::Font,
            label: None,
            checkbox: None,
            group: None,
            default: "DejaVu Sans".to_owned(),
            chosen: "DejaVu Sans".to_owned(),
            choices: vec!["DejaVu Sans".to_owned()],
            groups: [].into(),
        };
        let look = look(json!({
            "style_options": { "font": "Adwaita Sans" },
            "outputs": { "DP-2": { "style_options": { "font": "Serif" } } },
        }));
        let shown = as_shown(&[font], &look, &Scope::default());
        assert_eq!(
            shown[0].option.chosen, "Adwaita Sans",
            "though it is not listed"
        );
        assert_eq!(shown[0].matched, None, "every output's matches nothing");
        let shown = as_shown(&[shown[0].option.clone()], &look, &Scope::output("DP-2"));
        assert_eq!(shown[0].own_choice(), Some("Serif"));
        assert_eq!(
            shown[0].matched,
            Some(MatchedOption {
                title: "Match default".to_owned(),
                choice: "Adwaita Sans".to_owned(),
                is_in_use: false,
            })
        );
    }

    #[test]
    fn an_edit_of_another_setting_is_refused() {
        let edit = ConfigEdit::Unset {
            path: ConfigPath::parse("wallpaper.image").expect("the test's key is well-formed"),
        };
        assert!(apply(&Look::default(), &[edit]).is_err());
    }

    #[test]
    fn choosing_the_default_style_for_every_output_leaves_the_look_as_it_was() {
        let before = Look::default();
        let everywhere = Scope::default();
        let other = LookChange::Style("dark".to_owned());
        let chosen = apply(&before, &edits(&everywhere, &other))
            .expect("the test's change suits the settings");
        assert_ne!(chosen, before);
        let default = LookChange::Style(LookChoice::DEFAULT_STYLE.to_owned());
        let back = apply(&chosen, &edits(&everywhere, &default))
            .expect("the test's change suits the settings");
        assert_eq!(back, before);
    }

    #[test]
    fn choosing_the_default_dialog_theme_for_every_output_leaves_the_look_as_it_was() {
        let before = Look::default();
        let everywhere = Scope::default();
        let named = LookChange::DialogTheme(Some(DialogTheme::Named("Adwaita".into())));
        let chosen = apply(&before, &edits(&everywhere, &named))
            .expect("the test's change suits the settings");
        assert_ne!(chosen, before);
        let default = LookChange::DialogTheme(Some(DialogTheme::default()));
        let back = apply(&chosen, &edits(&everywhere, &default))
            .expect("the test's change suits the settings");
        assert_eq!(back, before);
        // An output's own look keeps the choice, which is then its own.
        let dp2 = Scope::output("DP-2");
        let own =
            apply(&before, &edits(&dp2, &default)).expect("the test's change suits the settings");
        assert_eq!(
            own.outputs["DP-2"].dialog_theme,
            Some(DialogTheme::default())
        );
    }

    #[test]
    fn a_dialog_theme_is_chosen_for_a_scope_and_starts_as_every_outputs() {
        let named = |name: &str| DialogTheme::Named(name.into());
        let before = look(json!({ "dialog_theme": "Adwaita" }));
        let dp2 = Scope::output("DP-2");
        let shown = before.shown_on("DP-2", None).choice;
        let given =
            apply(&before, &[give(&dp2, &shown)]).expect("the test's change suits the settings");
        assert_eq!(given.outputs["DP-2"].dialog_theme, None);
        let chosen = LookChange::DialogTheme(Some(named("HighContrast")));
        let contrast =
            apply(&given, &edits(&dp2, &chosen)).expect("the test's change suits the settings");
        assert_eq!(
            contrast.dialog_theme_on("DP-2", None),
            named("HighContrast")
        );
        assert_eq!(contrast.dialog_theme_on("DP-1", None), named("Adwaita"));
        let matched = apply(&contrast, &edits(&dp2, &LookChange::DialogTheme(None)))
            .expect("the test's change suits the settings");
        assert_eq!(matched, given);
    }
}
