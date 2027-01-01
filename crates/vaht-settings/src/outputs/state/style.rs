//! What the Style tab decides: the style variant each scope shows, and what
//! the one being edited has: its parent, the GTK theme of vaht's own windows
//! and the style's options.

use vaht_ipc::{
    DialogTheme, LookChoice, Scope, Scoped as _, StyleVariantEdit, StyleVariantName,
    StyleVariantTitles,
};
use vaht_settings_model::outputs::StyleVariantUses;
use vaht_settings_model::outputs::look_changes;
use vaht_settings_model::outputs::style_option_lists::Wanted;
use vaht_settings_model::outputs::style_variant_changes::{
    self, NewStyleVariant, ShownOption, StyleVariantChange,
};

use super::columns::Offered;
use super::{Naming, Outputs};
use crate::outputs::link::{Command, Link};

/// What a new variant is called until the person types another name.
const NEW_NAME: &str = "custom";

/// What vaht says of a style's options, as the tab shows them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StyleOptions {
    /// vaht has yet to say.
    Reading,
    /// The style cannot be read, for this reason.
    Unreadable(String),
    /// Each option, with its choice as the variant edited makes it.
    Read(Vec<ShownOption>),
}

/// What a scope can be given to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VariantChoice {
    /// What the next wider scope shows.
    Wider,
    /// This style variant.
    Variant(StyleVariantName),
    /// A new one, which is to be given a name.
    New,
}

/// The GTK theme of vaht's windows in the style variant edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownTheme {
    /// The theme.
    pub(crate) theme: DialogTheme,
    /// What the variant's parent has; none for a built-in one.
    pub(crate) inherited: Option<DialogTheme>,
    /// Whether the variant says it itself.
    pub(crate) is_own: bool,
}

/// The style variant chosen to edit, in place of the one the selected output
/// shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChosenVariant {
    /// The variant.
    variant: StyleVariantName,
    /// The scope that was selected: selecting another edits what that shows.
    selected: Scope,
}

impl<L: Link> Outputs<L> {
    /// Returns what style variants are called here: with their style, where there
    /// are several styles.
    pub(crate) fn variant_titles(&self) -> StyleVariantTitles {
        StyleVariantTitles::of_styles(self.styles.len())
    }

    /// Does what `choice` says of what `scope` shows; for a new variant, its
    /// name is asked for first.
    pub(crate) fn choose_variant(&mut self, scope: &Scope, choice: &VariantChoice) {
        match choice {
            VariantChoice::Wider => self.assign_variant(scope, None),
            VariantChoice::Variant(variant) => self.assign_variant(scope, Some(variant)),
            VariantChoice::New => self.start_new_style_variant(scope),
        }
    }

    /// Has `scope` show `variant`, or without one what the next wider scope
    /// does: into the profile not in use, which the window keeps, or by vaht.
    pub(crate) fn assign_variant(&mut self, scope: &Scope, variant: Option<&StyleVariantName>) {
        let edits = look_changes::assigning(&self.model.shown_look(), scope, variant);
        match self.model.edit_look(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send_settings(edits),
            Err(why) => self.problem = Some(why),
        }
        // What was just chosen is what is looked at.
        self.edit_variant(self.model.shown_look_with_variants().variant_of(scope));
    }

    /// Returns every style variant there is: each style as it comes, its others
    /// after it.
    pub(crate) fn variants(&self) -> Vec<StyleVariantName> {
        let look = self.model.shown_look_with_variants();
        self.styles
            .iter()
            .flat_map(|style| {
                std::iter::once(StyleVariantName::built_in(style))
                    .chain(look.variants.of_style(style))
            })
            .collect()
    }

    /// Returns what `scope` can show: what the next wider scope does, where there
    /// is one, each style variant, and a new one.
    ///
    /// One it is assigned that is not there any more is after the others.
    pub(crate) fn variants_offered(&self, scope: &Scope) -> Vec<Offered<VariantChoice>> {
        let look = self.model.shown_look_with_variants();
        let titles = self.variant_titles();
        let wider = look.look.wider_title(scope).map(|title| Offered {
            value: VariantChoice::Wider,
            title: title.to_owned(),
        });
        let known = self.variants();
        let missing = look
            .assigned_to(scope)
            .filter(|assigned| !known.contains(assigned))
            .map(|assigned| Offered {
                title: format!("{}, which is not there", titles.of(&assigned)),
                value: VariantChoice::Variant(assigned),
            });
        wider
            .into_iter()
            .chain(known.into_iter().map(|variant| Offered {
                title: titles.of(&variant),
                value: VariantChoice::Variant(variant),
            }))
            .chain(missing)
            .chain([Offered {
                value: VariantChoice::New,
                title: "New variant…".to_owned(),
            }])
            .collect()
    }

    /// Returns what `scope` is given to show.
    pub(crate) fn variant_choice(&self, scope: &Scope) -> VariantChoice {
        self.model
            .shown_look_with_variants()
            .assigned_to(scope)
            .map_or(VariantChoice::Wider, VariantChoice::Variant)
    }

    /// Returns the style variant being edited: the one chosen, or the one the
    /// selected output shows.
    pub(crate) fn edited_variant(&self) -> StyleVariantName {
        let variants = self.model.shown_look_with_variants().variants;
        let selected = self.selected_scope();
        self.chosen_variant
            .as_ref()
            .filter(|chosen| chosen.selected == selected && variants.contains(&chosen.variant))
            .map_or_else(
                || self.shown_variant(&selected),
                |chosen| chosen.variant.clone(),
            )
    }

    /// Returns the style variant `scope` shows: its style as it comes where the
    /// one named is not there.
    fn shown_variant(&self, scope: &Scope) -> StyleVariantName {
        let look = self.model.shown_look_with_variants();
        let named = look.variant_of(scope);
        if look.variants.contains(&named) {
            named
        } else {
            StyleVariantName::built_in(&named.style)
        }
    }

    /// Edits the style variant `variant`, until another output or workspace is
    /// selected.
    pub(crate) fn edit_variant(&mut self, variant: StyleVariantName) {
        self.chosen_variant = Some(ChosenVariant {
            variant,
            selected: self.selected_scope(),
        });
    }

    /// Edits the style variant `scope` shows, and selects its output.
    pub(crate) fn edit_variant_of(&mut self, scope: &Scope) {
        self.select_scope(scope);
        self.edit_variant(self.shown_variant(scope));
    }

    /// Returns what uses the style variant edited, as people are told.
    pub(crate) fn uses_of_edited(&self) -> StyleVariantUses {
        self.model
            .style_variant_uses(&self.edited_variant(), self.variant_titles())
    }

    /// Makes `change` to the style variant edited.
    ///
    /// A built-in one cannot be changed, so a name is asked for, of a new one
    /// whose parent it is and that is then shown in its place.
    pub(crate) fn change_variant(&mut self, change: StyleVariantChange) {
        let edited = self.edited_variant();
        let look = self.model.shown_look_with_variants();
        if edited.is_built_in() {
            let selected = self.selected_scope();
            let scope = (self.shown_variant(&selected) == edited).then(|| {
                selected
                    .widening()
                    .into_iter()
                    .find(|scope| look.assigned_to(scope).is_some())
                    .unwrap_or_default()
            });
            self.start_naming_variant(NewStyleVariant {
                parent: edited,
                change: Some(change),
                scope,
            });
            return;
        }
        let edits = style_variant_changes::edits(&look.variants, &edited, &change);
        self.send_settings(edits);
    }

    /// Starts typing the name of a new style variant, whose parent is what
    /// `scope` shows, which it is then to show.
    pub(crate) fn start_new_style_variant(&mut self, scope: &Scope) {
        let look = self.model.shown_look_with_variants();
        self.start_naming_variant(NewStyleVariant {
            parent: look.variant_of(scope),
            change: None,
            scope: Some(scope.clone()),
        });
    }

    /// Starts typing the name of the style variant `new`.
    fn start_naming_variant(&mut self, new: NewStyleVariant) {
        let variants = self.model.shown_look_with_variants().variants;
        let name = variants
            .unused_name(&new.parent.style, NEW_NAME)
            .style_variant
            .unwrap_or_default();
        self.naming = Some(Naming::NewStyleVariant(new, name));
    }

    /// Starts typing a new name for the style variant edited.
    pub(crate) fn start_rename_style_variant(&mut self) {
        let edited = self.edited_variant();
        self.naming = edited
            .style_variant
            .clone()
            .map(|name| Naming::RenameStyleVariant(edited, name));
    }

    /// Returns whether a variant of `style` can be called `name`.
    pub(super) fn can_name_style_variant(&self, style: &str, name: &str) -> bool {
        let variants = self.model.shown_look_with_variants().variants;
        style_variant_changes::name_problem(&variants, style, name.trim()).is_none()
    }

    /// Makes the style variant `new`, called `name`, and edits it.
    pub(super) fn add_style_variant(&mut self, new: &NewStyleVariant, name: &str) {
        let look = self.model.shown_look_with_variants();
        let Some(edits) = new.edits(&look, name) else {
            return;
        };
        match self.model.add_style_variant(edits) {
            Ok(edits) => self.send_settings(edits),
            Err(why) => self.problem = Some(why),
        }
        self.edit_variant(StyleVariantName::named(&new.parent.style, name));
    }

    /// Returns whether a style variant can be renamed or deleted now.
    ///
    /// Both write the files at once, so nothing may wait to be saved.
    pub(crate) fn can_edit_style_variants(&self) -> bool {
        self.model.unsaved().is_empty()
    }

    /// Calls the style variant `variant` `name`, wherever it is named.
    pub(super) fn rename_style_variant(&mut self, variant: StyleVariantName, name: &str) {
        let renamed = StyleVariantName::named(&variant.style, name);
        if let Some(from) = variant.style_variant {
            self.send(Command::EditStyleVariant(StyleVariantEdit::Rename {
                style: variant.style,
                from,
                to: name.to_owned(),
            }));
            self.edit_variant(renamed);
        }
    }

    /// Deletes the style variant `variant`; vaht refuses one in use.
    pub(crate) fn delete_style_variant(&mut self, variant: StyleVariantName) {
        if let Some(name) = variant.style_variant {
            self.send(Command::EditStyleVariant(StyleVariantEdit::Remove {
                style: variant.style,
                name,
            }));
        }
    }

    /// Chooses `choice` of the option `shown` in the style variant edited: none
    /// to have its parent's.
    ///
    /// A choice that is the parent's is left to it.
    pub(crate) fn choose_option(&mut self, shown: &ShownOption, choice: Option<&str>) {
        let is_so = match choice {
            Some(choice) => choice == shown.option.chosen,
            None => !shown.is_own,
        };
        if is_so {
            return;
        }
        self.change_variant(StyleVariantChange::Option {
            name: shown.option.name.clone(),
            choice: choice
                .and_then(|choice| shown.said_for(choice))
                .map(str::to_owned),
        });
    }

    /// Returns what can be the parent of the style variant edited, one that is
    /// and cannot be last.
    pub(crate) fn parents_offered(&self) -> Vec<Offered<StyleVariantName>> {
        let variants = self.model.shown_look_with_variants().variants;
        let edited = self.edited_variant();
        let known: Vec<StyleVariantName> = variants.parents_for(&edited).collect();
        let other = self
            .parent_of_edited()
            .filter(|parent| !known.contains(parent))
            .map(|parent| Offered {
                title: format!("{}, which it cannot be", parent.title_in_style()),
                value: parent,
            });
        known
            .into_iter()
            .map(|parent| Offered {
                title: parent.title_in_style().to_owned(),
                value: parent,
            })
            .chain(other)
            .collect()
    }

    /// Returns the parent of the style variant edited; none for a built-in one.
    pub(crate) fn parent_of_edited(&self) -> Option<StyleVariantName> {
        self.model
            .shown_look_with_variants()
            .variants
            .parent_of(&self.edited_variant())
    }

    /// Returns the GTK themes vaht's own windows can be drawn in, of those
    /// `installed`.
    ///
    /// The desktop's first, then each theme; the one the variant edited has that
    /// is not installed is offered too, as it is the choice.
    pub(crate) fn dialog_themes_offered(&self, installed: &[String]) -> Vec<DialogTheme> {
        let shown = self.dialog_theme_shown().theme;
        let mut themes: Vec<DialogTheme> = std::iter::once(DialogTheme::MatchSystem)
            .chain(
                installed
                    .iter()
                    .map(|name| DialogTheme::Named(name.as_str().into())),
            )
            .collect();
        if !themes.contains(&shown) {
            themes.push(shown);
        }
        themes
    }

    /// Returns the GTK theme the style variant edited has vaht's windows in.
    pub(crate) fn dialog_theme_shown(&self) -> ShownTheme {
        let variants = self.model.shown_look_with_variants().variants;
        let edited = self.edited_variant();
        ShownTheme {
            theme: variants.resolved(&edited).dialog_theme,
            inherited: variants
                .parent_of(&edited)
                .map(|parent| variants.resolved(&parent).dialog_theme),
            is_own: variants
                .get(&edited)
                .is_some_and(|variant| variant.dialog_theme.is_some()),
        }
    }

    /// Returns whether the style variant edited says anything itself, which a
    /// reset takes out.
    pub(crate) fn can_reset_variant(&self) -> bool {
        let variants = self.model.shown_look_with_variants().variants;
        variants.get(&self.edited_variant()).is_some_and(|variant| {
            variant.dialog_theme.is_some() || !variant.style_options.is_empty()
        })
    }

    /// Returns what vaht says of the options of the style variant edited, as it
    /// has them.
    pub(crate) fn style_options(&self) -> StyleOptions {
        let variants = self.model.shown_look_with_variants().variants;
        let edited = self.edited_variant();
        match self.style_options.shown(&edited.style) {
            None => StyleOptions::Reading,
            Some(Err(why)) => StyleOptions::Unreadable(why.clone()),
            Some(Ok(options)) => {
                StyleOptions::Read(style_variant_changes::as_shown(options, &variants, &edited))
            }
        }
    }

    /// Asks vaht for the options of each style the Style tab shows, and the
    /// default style's palettes, that it has not been asked for.
    ///
    /// The window calls it after each change, as what is shown may be another
    /// style's.
    pub(crate) fn ask_for_shown_options(&mut self) {
        let mut styles = vec![LookChoice::DEFAULT_STYLE.to_owned()];
        if self.tab == super::Tab::Style {
            styles.push(self.edited_variant().style);
        }
        for style in styles {
            if self.style_options.wanted(&style) == Wanted::ToAsk {
                self.link.send(Command::StyleOptions(style));
            }
        }
    }

    /// Asks vaht again for the options of each style whose options are
    /// shown: the configuration changed, maybe a style's file.
    pub(super) fn read_style_options_again(&self) {
        for style in self.style_options.to_read_again() {
            self.link.send(Command::StyleOptions(style));
        }
    }

    /// Returns whether the file of the style edited changed since its options
    /// were read.
    pub(crate) fn has_newer_options(&self) -> bool {
        self.style_options.has_newer(&self.edited_variant().style)
    }

    /// Shows the options of the style edited as its file has them now.
    pub(crate) fn show_newer_options(&mut self) {
        let style = self.edited_variant().style;
        self.style_options.show_newer(&style);
    }
}
