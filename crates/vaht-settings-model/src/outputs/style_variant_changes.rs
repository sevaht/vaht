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
    Parent(StyleVariantName),
    /// The option of this name is chosen so.
    Option {
        /// The option.
        name: String,
        /// The choice; none to have the parent's.
        choice: Option<String>,
    },
    /// It says nothing itself: all is as its parent has it.
    Reset,
    /// vaht's own windows are drawn in this GTK theme; none for the parent's.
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
/// None for a built-in one, which cannot be changed. A theme that is the
/// parent's is left to it.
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
    match change {
        StyleVariantChange::Parent(parent) => said(
            &["parent"],
            parent.style_variant.clone().map(serde_json::Value::from),
        )
        .into_iter()
        .collect(),
        StyleVariantChange::Option { name, choice } => said(
            &["style_options", name],
            choice.clone().map(serde_json::Value::from),
        )
        .into_iter()
        .collect(),
        StyleVariantChange::Reset => {
            let own = now.get(name).cloned().unwrap_or_default();
            let options = (!own.style_options.is_empty()).then(|| said(&["style_options"], None));
            let theme = own
                .dialog_theme
                .is_some()
                .then(|| said(&["dialog_theme"], None));
            options.into_iter().chain(theme).flatten().collect()
        }
        StyleVariantChange::DialogTheme(theme) => {
            let inherited = now.parent_of(name).map(|parent| now.resolved(&parent));
            let theme = theme.as_ref().filter(|theme| {
                inherited.is_none_or(|inherited| inherited.dialog_theme != **theme)
            });
            said(
                &["dialog_theme"],
                theme.map(|theme| serde_json::to_value(theme).expect("a theme is a word")),
            )
            .into_iter()
            .collect()
        }
    }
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
    /// Its parent.
    pub parent: StyleVariantName,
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
        let style = &self.parent.style;
        if name_problem(&now.variants, style, name).is_some() {
            return None;
        }
        let variant = StyleVariantName::named(style, name);
        let bare = StyleVariant {
            parent: self.parent.style_variant.clone(),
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
    /// What the variant's parent has; none for a built-in one.
    pub inherited: Option<String>,
    /// Whether the variant says it itself.
    pub is_own: bool,
}

impl ShownOption {
    /// Returns what the variant is to say for the option to be `choice`:
    /// nothing where its parent has that.
    #[must_use]
    pub fn said_for<'choice>(&self, choice: &'choice str) -> Option<&'choice str> {
        (self.inherited.as_deref() != Some(choice)).then_some(choice)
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
    let parent = variants
        .parent_of(name)
        .map(|parent| variants.resolved(&parent));
    let said = variants.get(name);
    options
        .iter()
        .map(|option| ShownOption {
            option: StyleOptionChoice {
                chosen: chosen(&shown, option),
                ..option.clone()
            },
            inherited: parent.as_ref().map(|parent| chosen(parent, option)),
            is_own: said.is_some_and(|said| said.style_options.contains_key(&option.name)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use vaht_ipc::StyleOptionKind;

    use super::*;

    /// Returns the variant `name` of the style `classic`.
    fn named(name: &str) -> StyleVariantName {
        StyleVariantName::named("classic", name)
    }

    /// A look whose every output shows `main`, the parent of `crimson`.
    fn now() -> LookWithVariants {
        LookWithVariants {
            look: serde_json::from_value(json!({ "style_variant": "main" }))
                .expect("the test's JSON has the type's shape"),
            variants: serde_json::from_value(json!({ "classic": {
                "main": {
                    "style_options": { "size": "large", "gap": "huge", "font": "Adwaita Sans" },
                },
                "crimson": { "parent": "main", "style_options": { "font": "Serif" } },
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
        #[case] parent: StyleVariantName,
        #[case] font: Option<&str>,
    ) {
        let before = now();
        let dp2 = Scope::output("DP-2");
        let new = NewStyleVariant {
            parent: parent.clone(),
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
        assert_eq!(after.variants.parent_of(&red), Some(parent.clone()));
        let mut expected = before.variants.resolved(&parent).style_options;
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
        let problem = name_problem(&now.variants, "classic", name);
        assert_eq!(problem.is_none(), is_free, "{problem:?}");
        let new = NewStyleVariant {
            parent: StyleVariantName::default(),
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
            &StyleVariantChange::Parent(StyleVariantName::default()),
        );
        assert_eq!(plain.resolved(&named("crimson")).style_options.len(), 1);
        let reset = made("main", &StyleVariantChange::Reset);
        assert_eq!(reset.resolved(&named("crimson")).style_options.len(), 1);
        let built_in = edits(
            &now.variants,
            &StyleVariantName::default(),
            &StyleVariantChange::Reset,
        );
        assert_eq!(built_in, []);
    }

    #[test]
    fn a_reset_takes_out_what_the_variant_says_and_leaves_its_parent() {
        let variants: StyleVariants = serde_json::from_value(json!({ "classic": {
            "main": {},
            "themed": { "parent": "main", "dialog_theme": "Orchis" },
        } }))
        .expect("the test's JSON has the type's shape");
        let themed = named("themed");
        assert_eq!(
            edits(&variants, &named("main"), &StyleVariantChange::Reset),
            [],
            "it says nothing"
        );
        let reset = edits(&variants, &themed, &StyleVariantChange::Reset);
        let after = apply(&variants, &reset).expect("the edits are of variants");
        assert_eq!(after.parent_of(&themed), Some(named("main")));
        assert_eq!(after.resolved(&themed).dialog_theme, DialogTheme::default());
    }

    #[test]
    fn a_theme_that_is_the_parents_is_left_to_it() {
        let variants: StyleVariants = serde_json::from_value(json!({ "classic": {
            "main": { "dialog_theme": "Orchis" },
            "crimson": { "parent": "main" },
        } }))
        .expect("the test's JSON has the type's shape");
        let is_said = |name: &str, theme: DialogTheme| {
            let change = StyleVariantChange::DialogTheme(Some(theme));
            matches!(
                edits(&variants, &named(name), &change)[..],
                [ConfigEdit::Set { .. }]
            )
        };
        let orchis = DialogTheme::Named("Orchis".into());
        assert!(!is_said("main", DialogTheme::MatchSystem));
        assert!(is_said("main", orchis.clone()));
        assert!(is_said("crimson", DialogTheme::MatchSystem));
        assert!(!is_said("crimson", orchis));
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
        let own: Vec<bool> = shown.iter().map(|shown| shown.is_own).collect();
        assert_eq!(own, [true, true, false, true]);
    }

    #[test]
    fn an_option_left_out_is_the_parents_and_one_that_becomes_so_is_left_out() {
        let font = StyleOptionChoice {
            kind: StyleOptionKind::Font,
            ..option("font")
        };
        let options = [option("size"), font];
        let shown = as_shown(&options, &now().variants, &named("crimson"));
        let [size, font] = shown.as_slice() else {
            panic!("two options: {shown:?}");
        };
        assert_eq!(size.option.chosen, "large");
        assert_eq!(size.inherited.as_deref(), Some("large"));
        assert!(!size.is_own);
        assert_eq!(font.option.chosen, "Serif");
        assert_eq!(font.inherited.as_deref(), Some("Adwaita Sans"));
        assert!(font.is_own);
        assert_eq!(font.said_for("Adwaita Sans"), None);
        assert_eq!(font.said_for("Cantarell"), Some("Cantarell"));
        let built_in = as_shown(&options, &now().variants, &StyleVariantName::default());
        assert!(
            built_in
                .iter()
                .all(|shown| shown.inherited.is_none() && !shown.is_own)
        );
    }
}
