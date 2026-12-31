//! What changing a look writes.
//!
//! The edits of `settings.toml` for each change the Style tab offers, which are
//! also made to the look a profile not in use is to carry ([`apply`]).
//!
//! The look of a [`Scope`] is at [`Scope::look_key`]: every output's is the
//! file's own `style` and `style_options`. A narrower scope has a look of its
//! own while it says anything of it; the rest is as what it starts from has it.

use vaht_ipc::{
    ConfigEdit, ConfigPath, DialogTheme, Look, LookChoice, LookWithVariants, Scope, Scoped,
    StyleBase, StyleOptionChoice,
};

use super::edit_value;

/// A change to a look, which the person made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookChange {
    /// It starts from this style or variant; none for what the next wider
    /// scope has. The choices made of options are dropped: they were made on
    /// what it started from before.
    Base(Option<StyleBase>),
    /// The option of this name is chosen so.
    Option {
        /// The option.
        name: String,
        /// The choice; none to say nothing of it, which has it as what the
        /// look starts from does.
        choice: Option<String>,
    },
    /// Nothing is said of any option: each is as what the look starts from has
    /// it.
    ResetOptions,
    /// vaht's own windows are drawn in this GTK theme; none for as the variant
    /// or the wider scope has them, which for every output is the desktop's.
    DialogTheme(Option<DialogTheme>),
}

/// Returns the path of the setting `rest` within the look of `scope`.
fn path(scope: &Scope, rest: &[&str]) -> ConfigPath {
    scope
        .look_key(rest)
        .expect("a look's settings are named, and a style's options too")
}

/// Returns the edit that has the setting `rest` of `scope`'s look say `value`,
/// or nothing.
fn said(scope: &Scope, rest: &[&str], value: Option<&str>) -> ConfigEdit {
    let path = path(scope, rest);
    match value {
        Some(value) => ConfigEdit::Set {
            path,
            value: serde_json::Value::from(value),
        },
        None => ConfigEdit::Unset { path },
    }
}

/// Returns the edits that make `change` to the look `scope` has in `now`.
///
/// A narrower scope left saying nothing has its table taken away, so it is as
/// if nothing had been chosen there.
///
/// # Panics
///
/// Never: every choice is a word JSON holds.
#[must_use]
pub fn edits(now: &LookWithVariants, scope: &Scope, change: &LookChange) -> Vec<ConfigEdit> {
    let edits = match change {
        LookChange::Base(base) => {
            // What every output starts from, unsaid.
            let base = base
                .as_ref()
                .filter(|base| !(scope.is_everywhere() && **base == StyleBase::default()));
            vec![
                said(scope, &["style"], base.map(|base| base.style.as_str())),
                said(
                    scope,
                    &["style_variant"],
                    base.and_then(|base| base.style_variant.as_deref()),
                ),
                said(scope, &["style_options"], None),
            ]
        }
        LookChange::Option { name, choice } => {
            vec![said(scope, &["style_options", name], choice.as_deref())]
        }
        LookChange::ResetOptions => vec![said(scope, &["style_options"], None)],
        LookChange::DialogTheme(theme) => {
            let is_unsaid = |theme: &DialogTheme| {
                *theme == DialogTheme::default() && now.theme_matched_by(scope).is_none()
            };
            let theme = theme.as_ref().filter(|theme| !is_unsaid(theme));
            vec![match theme {
                Some(theme) => ConfigEdit::Set {
                    path: path(scope, &["dialog_theme"]),
                    value: serde_json::to_value(theme).expect("a theme is a word"),
                },
                None => said(scope, &["dialog_theme"], None),
            }]
        }
    };
    let says_nothing =
        !scope.is_everywhere() && apply(&now.look, &edits).is_ok_and(|after| !after.has_own(scope));
    if says_nothing {
        take_away(scope, &now.look)
    } else {
        edits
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
    /// What it can match, a variant's or a wider scope's; none where saying
    /// nothing has the style's default.
    pub matched: Option<MatchedOption>,
}

/// What an option matches where a scope's look says nothing of it: the variant
/// the look starts from, or a wider scope.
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
pub fn as_shown(
    options: &[StyleOptionChoice],
    look: &LookWithVariants,
    scope: &Scope,
) -> Vec<ShownOption> {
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
                title: matched.source.title(),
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

/// Returns the edits that take away the look of its own `scope` has.
fn take_away(scope: &Scope, look: &Look) -> Vec<ConfigEdit> {
    let unset = |rest: &[&str]| said(scope, rest, None);
    if look.shares_table_with_workspaces(scope) {
        vec![
            unset(&["style"]),
            unset(&["style_variant"]),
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

    use rstest::rstest;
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

    /// Returns `look` with `change` made for `scope`, there being no variants.
    fn changed(look: &Look, scope: &Scope, change: &LookChange) -> Look {
        let now = LookWithVariants {
            look: look.clone(),
            ..LookWithVariants::default()
        };
        apply(look, &edits(&now, scope, change)).expect("the test's change suits the settings")
    }

    /// Returns the choice of the option `size`.
    fn size(choice: Option<&str>) -> LookChange {
        LookChange::Option {
            name: "size".to_owned(),
            choice: choice.map(str::to_owned),
        }
    }

    #[rstest]
    #[case::with_nothing_else(json!({ "style": "dark" }))]
    #[case::with_a_workspace(json!({
        "outputs": { "DP-2": { "workspaces": { "2": { "style": "light" } } } },
    }))]
    fn a_scope_has_its_own_look_while_it_says_anything(#[case] before: serde_json::Value) {
        let before = look(before);
        let dp2 = Scope::output("DP-2");
        let given = changed(&before, &dp2, &size(Some("large")));
        assert!(given.has_own(&dp2));
        assert_eq!(changed(&given, &dp2, &size(None)), before);
        let based = LookChange::Base(Some(StyleBase::variant("light", "night")));
        let given = changed(&before, &dp2, &based);
        assert_eq!(given.outputs["DP-2"].style.as_deref(), Some("light"));
        assert_eq!(
            given.outputs["DP-2"].style_variant.as_deref(),
            Some("night")
        );
        assert_eq!(changed(&given, &dp2, &LookChange::Base(None)), before);
    }

    #[test]
    fn another_base_drops_the_last_ones_options() {
        let before = look(json!({
            "workspace_styles": { "2": { "style": "dark", "style_options": { "accent": "red" } } },
        }));
        let second = Scope {
            output: None,
            workspace: Some(workspace(2)),
        };
        let light = LookChange::Base(Some(StyleBase::plain("light")));
        let light = changed(&before, &second, &light);
        assert_eq!(
            light.workspace_styles[&workspace(2)],
            LookChoice {
                style: Some("light".to_owned()),
                ..LookChoice::default()
            }
        );
        let chosen = changed(&light, &second, &size(Some("large")));
        assert_eq!(
            chosen.workspace_styles[&workspace(2)].style_options["size"],
            "large"
        );
        assert_eq!(changed(&chosen, &second, &size(None)), light);
        assert_eq!(changed(&chosen, &second, &LookChange::ResetOptions), light);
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
        let look = LookWithVariants {
            look: look(json!({ "style_options": { "size": "large", "gap": "huge" } })),
            ..LookWithVariants::default()
        };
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
        let look = LookWithVariants {
            look: look(json!({
                "style_options": { "font": "Adwaita Sans" },
                "outputs": { "DP-2": { "style_options": { "font": "Serif" } } },
            })),
            ..LookWithVariants::default()
        };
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
        let dark = LookChange::Base(Some(StyleBase::plain("dark")));
        let chosen = changed(&before, &everywhere, &dark);
        assert_ne!(chosen, before);
        let default = LookChange::Base(Some(StyleBase::default()));
        assert_eq!(changed(&chosen, &everywhere, &default), before);
    }

    #[test]
    fn the_desktops_theme_is_unsaid_where_nothing_says_another() {
        let named = |name: &str| LookChange::DialogTheme(Some(DialogTheme::Named(name.into())));
        let system = LookChange::DialogTheme(Some(DialogTheme::MatchSystem));
        let before = Look::default();
        let everywhere = Scope::default();
        let chosen = changed(&before, &everywhere, &named("Adwaita"));
        assert_ne!(chosen, before);
        assert_eq!(changed(&chosen, &everywhere, &system), before);
        // An output's own look keeps the choice, which is then its own.
        let own = changed(&before, &Scope::output("DP-2"), &system);
        assert_eq!(
            own.outputs["DP-2"].dialog_theme,
            Some(DialogTheme::MatchSystem)
        );
        // So does every output's where its variant says another.
        let now = LookWithVariants {
            look: look(json!({ "style_variant": "night" })),
            variants: serde_json::from_value(json!({
                "default": { "night": { "dialog_theme": "HighContrast" } },
            }))
            .expect("the test's JSON has the type's shape"),
        };
        let kept = apply(&now.look, &edits(&now, &everywhere, &system))
            .expect("the test's change suits the settings");
        assert_eq!(kept.dialog_theme, Some(DialogTheme::MatchSystem));
    }
}
