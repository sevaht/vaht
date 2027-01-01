//! What changing a style variant writes, and its style's options as it has
//! them.

use vaht_ipc::{
    ConfigEdit, ConfigPath, DialogTheme, Look, LookWithVariants, ProfileFields,
    ResolvedStyleVariant, Scope, StyleOptionChoice, StyleVariantName, StyleVariants,
    VariantFamily as _,
};

use super::variants::Variant;
use super::{OutputsWindow, Part, edit_value, look_changes};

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
    /// It says itself all it has from its parent, whose parent then is its own.
    AbsorbParent,
    /// It says nothing itself: all is as its parent has it.
    Reset,
    /// vaht's own windows are drawn in this GTK theme; none for the parent's.
    DialogTheme(Option<DialogTheme>),
}

/// Returns the edits that make `change` to the variant `name` of `now`.
///
/// None for a built-in one, which cannot be changed. A theme that is the
/// parent's is left to it.
fn edits(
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
        StyleVariantChange::AbsorbParent => now
            .without_parent(name)
            .map(|variant| serde_json::to_value(variant).expect("a variant is tables of words"))
            .and_then(|variant| said(&[], Some(variant)))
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

/// What a style variant has from its parent that the parent says itself.
///
/// It takes that on when it absorbs the parent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Absorbed {
    /// The names of the options.
    pub options: Vec<String>,
    /// Whether the GTK theme of vaht's own windows is too.
    pub has_dialog_theme: bool,
}

/// Returns what the variant `name` takes on when it absorbs its parent.
#[must_use]
pub fn absorbed(variants: &StyleVariants, name: &StyleVariantName) -> Absorbed {
    let parent = variants
        .parent_of(name)
        .and_then(|parent| variants.get(&parent));
    let (Some(said), Some(parent)) = (variants.get(name), parent) else {
        return Absorbed::default();
    };
    Absorbed {
        options: parent
            .style_options
            .keys()
            .filter(|option| !said.style_options.contains_key(*option))
            .cloned()
            .collect(),
        has_dialog_theme: parent.dialog_theme.is_some() && said.dialog_theme.is_none(),
    }
}

impl Variant for StyleVariantName {
    type Change = StyleVariantChange;
    type Family = StyleVariants;
    type Choices = Look;
    type Shown = LookWithVariants;

    const KIND: &str = "style variant";
    const PART: Part = Part::Style;

    fn shown_in(window: &OutputsWindow) -> LookWithVariants {
        window.shown_look_with_variants()
    }

    fn edit_shown(
        window: &mut OutputsWindow,
        edits: Vec<ConfigEdit>,
    ) -> Result<Vec<ConfigEdit>, String> {
        window.edit_look(edits)
    }

    fn scopes_in_settings(&self, window: &OutputsWindow) -> Vec<Scope> {
        scopes_assigned(&window.settings_now().general_look, self)
    }

    fn scopes_in_profile(&self, fields: &ProfileFields) -> Vec<Scope> {
        fields
            .look
            .as_ref()
            .map(|look| scopes_assigned(look, self))
            .unwrap_or_default()
    }

    fn scopes_in(&self, shown: &LookWithVariants) -> Vec<Scope> {
        shown.scopes_assigned(self)
    }

    fn choices(shown: &LookWithVariants) -> &Look {
        &shown.look
    }

    fn family(shown: &LookWithVariants) -> &StyleVariants {
        &shown.variants
    }

    fn shown_at(shown: &LookWithVariants, scope: &Scope) -> Self {
        shown.variant_of(scope)
    }

    fn assigned_to(shown: &LookWithVariants, scope: &Scope) -> Option<Self> {
        shown.assigned_to(scope)
    }

    fn assigning(
        shown: &LookWithVariants,
        scope: &Scope,
        variant: Option<&Self>,
    ) -> Vec<ConfigEdit> {
        look_changes::assigning(&shown.look, scope, variant)
    }

    fn given_name(&self) -> Option<&str> {
        self.style_variant.as_deref()
    }

    fn beside(&self, name: &str) -> Self {
        Self::named(&self.style, name)
    }

    fn said(&self, family: &StyleVariants) -> Option<serde_json::Value> {
        serde_json::to_value(family.get(self)?).ok()
    }

    fn key(&self, rest: &[&str]) -> Option<ConfigPath> {
        StyleVariants::key_of(self, rest)
    }

    fn unusable_name(&self) -> Option<String> {
        vaht_ipc::check_variant_name(self.style_variant.as_deref()?)
            .err()
            .map(|error| error.to_string())
    }

    fn apply(family: &StyleVariants, edits: &[ConfigEdit]) -> Result<StyleVariants, String> {
        edit_value::apply_at(family, edits, StyleVariants::KEY)
    }

    fn edits(&self, family: &StyleVariants, change: &StyleVariantChange) -> Vec<ConfigEdit> {
        edits(family, self, change)
    }

    fn having_parent(parent: Self) -> StyleVariantChange {
        StyleVariantChange::Parent(parent)
    }

    fn absorbing_parent() -> StyleVariantChange {
        StyleVariantChange::AbsorbParent
    }
}

/// Returns the scopes `look` assigns `name` to.
fn scopes_assigned(look: &Look, name: &StyleVariantName) -> Vec<Scope> {
    LookWithVariants {
        look: look.clone(),
        ..LookWithVariants::default()
    }
    .scopes_assigned(name)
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
    use vaht_ipc::{DisplayNames, StyleOptionKind};

    use super::*;
    use crate::outputs::variants::{
        NewVariant, NewVariantEdits, name_problem, parent_once_absorbed,
    };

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
            displays: DisplayNames::default(),
        }
    }

    /// Returns `now` with `edits` made.
    fn changed(now: &LookWithVariants, edits: &NewVariantEdits) -> LookWithVariants {
        LookWithVariants {
            look: look_changes::apply(&now.look, &edits.shown).expect("the edits are of the look"),
            variants: StyleVariantName::apply(&now.variants, &edits.variant)
                .expect("the edits are of variants"),
            displays: DisplayNames::default(),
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
        let new = NewVariant {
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
        let problem = name_problem(&now.variants, &named(name));
        assert_eq!(problem.is_none(), is_free, "{problem:?}");
        let new = NewVariant {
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
            StyleVariantName::apply(&now.variants, &edits).expect("the edits are of variants")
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
    fn a_variant_that_absorbs_its_parent_looks_the_same_and_has_that_ones_parent() {
        let variants: StyleVariants = serde_json::from_value(json!({ "classic": {
            "main": { "style_options": { "gap": "small" } },
            "themed": {
                "parent": "main",
                "dialog_theme": "Orchis",
                "style_options": { "size": "large", "font": "Serif" },
            },
            "crimson": { "parent": "themed", "style_options": { "font": "Sans" } },
        } }))
        .expect("the test's JSON has the type's shape");
        let crimson = named("crimson");
        assert_eq!(
            absorbed(&variants, &crimson),
            Absorbed {
                options: vec!["size".to_owned()],
                has_dialog_theme: true,
            },
            "not the gap, which still comes from main"
        );
        assert_eq!(
            parent_once_absorbed(&variants, &crimson),
            Some(named("main"))
        );
        let edits = edits(&variants, &crimson, &StyleVariantChange::AbsorbParent);
        let after = StyleVariantName::apply(&variants, &edits).expect("the edits are of variants");
        assert_eq!(after.resolved(&crimson), variants.resolved(&crimson));
        assert_eq!(after.parent_of(&crimson), Some(named("main")));
        assert_eq!(parent_once_absorbed(&variants, &named("main")), None);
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
        let after: StyleVariants =
            StyleVariantName::apply(&variants, &reset).expect("the edits are of variants");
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
