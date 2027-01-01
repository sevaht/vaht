//! What changing a style variant writes, and making a new one.
//!
//! A variant is in `settings.toml`, and what shows it in the settings or in an
//! output profile, so a new one's two parts are edited apart
//! ([`NewStyleVariantEdits`]).

use vaht_ipc::{
    ConfigEdit, ConfigPath, DialogTheme, LookWithVariants, ResolvedStyleVariant, Scope,
    StyleOptionChoice, StyleVariant, StyleVariantName, StyleVariants,
};

use super::edit_value;
use super::look_changes;

/// A change to a style variant, which the person made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyleVariantChange {
    /// It has all it leaves out from this other of its style.
    BasedOn(StyleVariantName),
    /// The option of this name is chosen so.
    Option {
        /// The option.
        name: String,
        /// The choice; none to have what the variant is based on has.
        choice: Option<String>,
    },
    /// No option is chosen: each is as what the variant is based on has it.
    ResetOptions,
    /// vaht's own windows are drawn in this GTK theme; none for that of what the
    /// variant is based on.
    DialogTheme(Option<DialogTheme>),
}

/// The edits that make a style variant and have a scope show it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewStyleVariantEdits {
    /// Of the variant, in `settings.toml`.
    pub variant: Vec<ConfigEdit>,
    /// Of the look that is to show it; none if nothing is.
    pub look: Vec<ConfigEdit>,
}

/// Returns `variants` with `edits` made, as `settings.toml` would have them.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of a variant or leaves one
/// unreadable.
pub fn apply(variants: &StyleVariants, edits: &[ConfigEdit]) -> Result<StyleVariants, String> {
    edit_value::apply(variants, edits, |parts| {
        parts
            .split_first()
            .and_then(|(first, within)| (first == StyleVariants::KEY).then_some(within))
    })
}

/// Returns the edits that make `change` to the variant `name` of `now`.
///
/// None for a built-in one, which cannot be changed.
///
/// # Panics
///
/// Never: every choice is a word JSON holds.
#[must_use]
pub fn edits(
    now: &StyleVariants,
    name: &StyleVariantName,
    change: &StyleVariantChange,
) -> Vec<ConfigEdit> {
    let said = |rest: &[&str], value: Option<serde_json::Value>| {
        let path: ConfigPath = StyleVariants::key_of(name, rest)?;
        Some(match value {
            Some(value) => ConfigEdit::Set { path, value },
            None => ConfigEdit::Unset { path },
        })
    };
    let edit = match change {
        StyleVariantChange::BasedOn(base) => said(
            &["based_on"],
            base.style_variant.clone().map(serde_json::Value::from),
        ),
        StyleVariantChange::Option { name, choice } => said(
            &["style_options", name],
            choice.clone().map(serde_json::Value::from),
        ),
        StyleVariantChange::ResetOptions => said(&["style_options"], None),
        StyleVariantChange::DialogTheme(theme) => {
            // The desktop's goes without saying where nothing says another.
            let theme = theme.as_ref().filter(|theme| {
                **theme != DialogTheme::default() || now.matched_by(name).is_some()
            });
            said(
                &["dialog_theme"],
                theme.map(|theme| serde_json::to_value(theme).expect("a theme is a word")),
            )
        }
    };
    edit.into_iter().collect()
}

/// Returns why no variant of `style` can be made with the name `name`; none if
/// one can.
#[must_use]
pub fn name_problem(now: &StyleVariants, style: &str, name: &str) -> Option<String> {
    let variant = StyleVariantName::named(style, name);
    StyleVariants::check_name(name)
        .map_err(|error| error.to_string())
        .and_then(|()| {
            if now.contains(&variant) {
                Err(format!("there is a style variant {variant} already"))
            } else {
                Ok(())
            }
        })
        .err()
}

/// A style variant to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStyleVariant {
    /// What it is based on.
    pub based_on: StyleVariantName,
    /// What it has otherwise, if anything yet.
    pub change: Option<StyleVariantChange>,
    /// The scope that is to show it, if one is.
    pub scope: Option<Scope>,
}

impl NewStyleVariant {
    /// Returns the edits that make it, called `name`; none if no variant can
    /// have the name.
    ///
    /// # Panics
    ///
    /// Never: a variant is tables of words.
    #[must_use]
    pub fn edits(&self, now: &LookWithVariants, name: &str) -> Option<NewStyleVariantEdits> {
        let style = &self.based_on.style;
        if name_problem(&now.variants, style, name).is_some() {
            return None;
        }
        let variant = StyleVariantName::named(style, name);
        let bare = StyleVariant {
            based_on: self.based_on.style_variant.clone(),
            ..StyleVariant::default()
        };
        let made = ConfigEdit::Set {
            path: StyleVariants::key_of(&variant, &[])?,
            value: serde_json::to_value(bare).expect("a variant is tables of words"),
        };
        let with_it = apply(&now.variants, std::slice::from_ref(&made)).ok()?;
        let changed = self
            .change
            .as_ref()
            .map(|change| edits(&with_it, &variant, change))
            .unwrap_or_default();
        let look = self
            .scope
            .as_ref()
            .map(|scope| look_changes::assigning(&now.look, scope, Some(&variant)))
            .unwrap_or_default();
        Some(NewStyleVariantEdits {
            variant: std::iter::once(made).chain(changed).collect(),
            look,
        })
    }
}

/// An option of a style as a variant of it has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownOption {
    /// The option, with the choice in effect there.
    pub option: StyleOptionChoice,
    /// What the variant it is based on has; none where that is the style as it
    /// comes.
    pub matched: Option<MatchedOption>,
}

/// What an option is where a variant says nothing of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedOption {
    /// What to call matching it: `Match main`.
    pub title: String,
    /// The choice it then has.
    pub choice: String,
    /// Whether it is left to match.
    pub is_in_use: bool,
}

impl ShownOption {
    /// Returns the choice the variant itself makes, none where it is left to
    /// match.
    #[must_use]
    pub fn own_choice(&self) -> Option<&str> {
        let is_matching = self
            .matched
            .as_ref()
            .is_some_and(|matched| matched.is_in_use);
        (!is_matching).then_some(self.option.chosen.as_str())
    }

    /// Returns whether the variant has it otherwise than one that says nothing.
    #[must_use]
    pub fn is_chosen(&self) -> bool {
        match &self.matched {
            Some(matched) => !matched.is_in_use,
            None => self.option.chosen != self.option.default,
        }
    }
}

/// Returns the options of a style, `options`, each as the variant `name` of it
/// has it.
///
/// Its default where nothing makes a choice of it, or one the option does not
/// take.
#[must_use]
pub fn as_shown(
    options: &[StyleOptionChoice],
    variants: &StyleVariants,
    name: &StyleVariantName,
) -> Vec<ShownOption> {
    let chosen = |variant: &ResolvedStyleVariant, option: &StyleOptionChoice| {
        variant
            .style_options
            .get(&option.name)
            .filter(|chosen| option.kind.takes(chosen, &option.choices))
            .unwrap_or(&option.default)
            .clone()
    };
    let shown = variants.resolved(name);
    let matched = variants.matched_by(name);
    let says = |option: &str| {
        variants
            .get(name)
            .is_some_and(|variant| variant.style_options.contains_key(option))
    };
    options
        .iter()
        .map(|option| ShownOption {
            option: StyleOptionChoice {
                chosen: chosen(&shown, option),
                ..option.clone()
            },
            matched: matched.as_ref().map(|base| MatchedOption {
                title: base.name.match_title(),
                choice: chosen(base, option),
                is_in_use: !says(&option.name),
            }),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use vaht_ipc::StyleOptionKind;

    use super::*;

    /// Returns the variant `name` of the style `default`.
    fn named(name: &str) -> StyleVariantName {
        StyleVariantName::named("default", name)
    }

    /// A look whose every output shows `main`, on which `crimson` is based.
    fn now() -> LookWithVariants {
        LookWithVariants {
            look: serde_json::from_value(json!({ "style_variant": "main" }))
                .expect("the test's JSON has the type's shape"),
            variants: serde_json::from_value(json!({ "default": {
                "main": {
                    "style_options": { "size": "large", "gap": "huge", "font": "Adwaita Sans" },
                },
                "crimson": { "based_on": "main", "style_options": { "font": "Serif" } },
            } }))
            .expect("the test's JSON has the type's shape"),
        }
    }

    /// Returns `now` with `edits` made.
    fn changed(now: &LookWithVariants, edits: &NewStyleVariantEdits) -> LookWithVariants {
        LookWithVariants {
            look: look_changes::apply(&now.look, &edits.look).expect("the edits are of the look"),
            variants: apply(&now.variants, &edits.variant).expect("the edits are of variants"),
        }
    }

    /// Returns the option `name`, `small` by default.
    fn option(name: &str) -> StyleOptionChoice {
        StyleOptionChoice {
            name: name.to_owned(),
            kind: StyleOptionKind::Listed,
            label: None,
            checkbox: None,
            group: None,
            default: "small".to_owned(),
            chosen: "small".to_owned(),
            choices: vec!["small".to_owned(), "large".to_owned()],
            groups: [].into(),
        }
    }

    #[rstest]
    #[case::of_another(named("main"), Some("Serif"))]
    #[case::of_the_style_as_it_comes(StyleVariantName::default(), None)]
    fn a_new_variant_has_the_change_and_is_shown_where_asked(
        #[case] based_on: StyleVariantName,
        #[case] font: Option<&str>,
    ) {
        let before = now();
        let dp2 = Scope::output("DP-2");
        let new = NewStyleVariant {
            based_on: based_on.clone(),
            change: font.map(|font| StyleVariantChange::Option {
                name: "font".to_owned(),
                choice: Some(font.to_owned()),
            }),
            scope: Some(dp2.clone()),
        };
        let edits = new.edits(&before, "red tint").expect("the name is free");
        let after = changed(&before, &edits);
        let red = named("red tint");
        assert_eq!(after.variant_of(&dp2), red);
        assert_eq!(after.variants.base_of(&red), Some(based_on.clone()));
        let mut expected = before.variants.resolved(&based_on).style_options;
        expected.extend(font.map(|font| ("font".to_owned(), font.to_owned())));
        assert_eq!(after.resolved(&dp2).style_options, expected);
        assert_eq!(after.variant_of(&Scope::default()), named("main"));
    }

    #[rstest]
    #[case::free("day", true)]
    #[case::taken("crimson", false)]
    #[case::empty("", false)]
    fn a_name_is_free_in_a_style(#[case] name: &str, #[case] is_free: bool) {
        let now = now();
        let problem = name_problem(&now.variants, "default", name);
        assert_eq!(problem.is_none(), is_free, "{problem:?}");
        let new = NewStyleVariant {
            based_on: StyleVariantName::default(),
            change: None,
            scope: None,
        };
        assert_eq!(new.edits(&now, name).is_some(), is_free);
    }

    #[test]
    fn a_change_is_written_at_the_variant_and_a_built_in_one_takes_none() {
        let now = now();
        let made = |name: &str, change: &StyleVariantChange| {
            let edits = edits(&now.variants, &named(name), change);
            apply(&now.variants, &edits).expect("the edits are of variants")
        };
        let plain = made(
            "crimson",
            &StyleVariantChange::BasedOn(StyleVariantName::default()),
        );
        assert_eq!(plain.resolved(&named("crimson")).style_options.len(), 1);
        let reset = made("main", &StyleVariantChange::ResetOptions);
        assert_eq!(reset.resolved(&named("crimson")).style_options.len(), 1);
        let built_in = edits(
            &now.variants,
            &StyleVariantName::default(),
            &StyleVariantChange::ResetOptions,
        );
        assert_eq!(built_in, []);
    }

    #[test]
    fn the_desktops_theme_is_unsaid_where_nothing_says_another() {
        let system = StyleVariantChange::DialogTheme(Some(DialogTheme::MatchSystem));
        let now = now().variants;
        assert!(matches!(
            edits(&now, &named("main"), &system)[..],
            [ConfigEdit::Unset { .. }]
        ));
        assert!(
            matches!(
                edits(&now, &named("crimson"), &system)[..],
                [ConfigEdit::Set { .. }]
            ),
            "main may come to say another"
        );
    }

    #[test]
    fn an_option_shows_the_choice_made_of_it_or_its_default() {
        let font = StyleOptionChoice {
            kind: StyleOptionKind::Font,
            ..option("font")
        };
        let options = [option("size"), option("gap"), option("pad"), font];
        let shown = as_shown(&options, &now().variants, &named("main"));
        let chosen: Vec<&str> = shown
            .iter()
            .map(|shown| shown.option.chosen.as_str())
            .collect();
        assert_eq!(
            chosen,
            ["large", "small", "small", "Adwaita Sans"],
            "huge is not offered, and any font is"
        );
        assert!(shown.iter().all(|shown| shown.matched.is_none()));
    }

    #[test]
    fn an_option_left_out_matches_what_the_variant_is_based_on() {
        let font = StyleOptionChoice {
            kind: StyleOptionKind::Font,
            ..option("font")
        };
        let shown = as_shown(&[option("size"), font], &now().variants, &named("crimson"));
        let matched = |choice: &str, is_in_use| {
            Some(MatchedOption {
                title: "Match main".to_owned(),
                choice: choice.to_owned(),
                is_in_use,
            })
        };
        assert_eq!(shown[0].matched, matched("large", true));
        assert_eq!(shown[0].own_choice(), None);
        assert_eq!(shown[1].matched, matched("Adwaita Sans", false));
        assert_eq!(shown[1].own_choice(), Some("Serif"));
    }
}
