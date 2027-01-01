//! What the Style tab decides: the style variant each scope shows, and what
//! the one being edited has: its base, the GTK theme of vaht's own windows and
//! the style's options.

use vaht_ipc::{DialogTheme, LookChoice, Scope, StyleVariantEdit, StyleVariantName};
use vaht_settings_model::outputs::look_changes;
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::style_option_lists::Wanted;
use vaht_settings_model::outputs::style_variant_changes::{
    self, NewStyleVariant, ShownOption, StyleVariantChange,
};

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

/// A style variant a scope can show, as a column offers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VariantOffered {
    /// The variant; none for what the next wider scope shows.
    pub(crate) variant: Option<StyleVariantName>,
    /// What it is called.
    pub(crate) title: String,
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
    /// Returns whether `scope` is assigned a style variant of its own.
    pub(crate) fn look_column(&self, scope: &Scope) -> ColumnState {
        ColumnState::of(&self.model.shown_look(), scope)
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

    /// Returns what `scope` can show: what the next wider scope does (none),
    /// where there is one, then each style variant.
    ///
    /// One it is assigned that is not there any more is last.
    pub(crate) fn variants_offered(&self, scope: &Scope) -> Vec<VariantOffered> {
        let look = self.model.shown_look_with_variants();
        let matching = look.wider_title(scope).map(|title| {
            let wider = look.next_wider(scope).unwrap_or_default();
            VariantOffered {
                variant: None,
                title: format!("{title}: {}", look.variant_of(&wider)),
            }
        });
        let known = self.variants();
        let missing = look
            .assigned_to(scope)
            .filter(|assigned| !known.contains(assigned))
            .map(|assigned| VariantOffered {
                title: format!("{assigned}, which is not there"),
                variant: Some(assigned),
            });
        matching
            .into_iter()
            .chain(known.into_iter().map(|variant| VariantOffered {
                title: variant.to_string(),
                variant: Some(variant),
            }))
            .chain(missing)
            .collect()
    }

    /// Returns the style variant `scope` is assigned itself; none where it shows
    /// what the next wider scope does.
    pub(crate) fn assigned_variant(&self, scope: &Scope) -> Option<StyleVariantName> {
        self.model.shown_look_with_variants().assigned_to(scope)
    }

    /// Returns the scope whose variant is edited unless another is chosen: the
    /// selected output's.
    fn selected_scope(&self) -> Scope {
        let columns = self.columns();
        columns.output.unwrap_or(columns.default)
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

    /// Returns what uses the style variant edited, as people are told.
    pub(crate) fn uses_of_edited(&self) -> Vec<String> {
        self.model.style_variant_uses(&self.edited_variant())
    }

    /// Makes `change` to the style variant edited.
    ///
    /// A built-in one cannot be changed, so a name is asked for, of a new one
    /// based on it that is then shown in its place.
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
                based_on: edited,
                change: Some(change),
                scope,
            });
            return;
        }
        let edits = style_variant_changes::edits(&look.variants, &edited, &change);
        self.send_settings(edits);
    }

    /// Starts typing the name of a new style variant, based on what `scope`
    /// shows, which it is then to show.
    pub(crate) fn start_new_style_variant(&mut self, scope: &Scope) {
        let look = self.model.shown_look_with_variants();
        self.start_naming_variant(NewStyleVariant {
            based_on: look.variant_of(scope),
            change: None,
            scope: Some(scope.clone()),
        });
    }

    /// Starts typing the name of the style variant `new`.
    fn start_naming_variant(&mut self, new: NewStyleVariant) {
        let variants = self.model.shown_look_with_variants().variants;
        let name = variants
            .unused_name(&new.based_on.style, NEW_NAME)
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
        self.edit_variant(StyleVariantName::named(&new.based_on.style, name));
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
    /// to match what it is based on.
    ///
    /// The style's default is written out, unless that is what saying nothing
    /// means.
    pub(crate) fn choose_option(&mut self, shown: &ShownOption, choice: Option<&str>) {
        if choice == shown.own_choice() {
            return;
        }
        let is_unsaid = |choice: &str| shown.matched.is_none() && choice == shown.option.default;
        self.change_variant(StyleVariantChange::Option {
            name: shown.option.name.clone(),
            choice: choice
                .filter(|choice| !is_unsaid(choice))
                .map(str::to_owned),
        });
    }

    /// Returns what the style variant edited can be based on, one it is based on
    /// that is not there any more last.
    pub(crate) fn bases_offered(&self) -> Vec<VariantOffered> {
        let variants = self.model.shown_look_with_variants().variants;
        let edited = self.edited_variant();
        let known: Vec<StyleVariantName> = variants.bases_for(&edited).collect();
        let other = self
            .base_of_edited()
            .filter(|base| !known.contains(base))
            .map(|base| VariantOffered {
                title: format!("{base}, which it cannot be"),
                variant: Some(base),
            });
        known
            .into_iter()
            .map(|base| VariantOffered {
                title: base.to_string(),
                variant: Some(base),
            })
            .chain(other)
            .collect()
    }

    /// Returns what the style variant edited is based on; none for a built-in
    /// one.
    pub(crate) fn base_of_edited(&self) -> Option<StyleVariantName> {
        self.model
            .shown_look_with_variants()
            .variants
            .base_of(&self.edited_variant())
    }

    /// Returns the GTK themes vaht's own windows can be drawn in, of those
    /// `installed`: matching is offered where there is something to match.
    ///
    /// The desktop's first, then each theme; one the variant edited names that
    /// is not installed is offered too, as it is the choice.
    pub(crate) fn dialog_themes_offered(&self, installed: &[String]) -> Vec<Option<DialogTheme>> {
        let missing = self.dialog_theme_shown().filter(|theme| match theme {
            DialogTheme::MatchSystem => false,
            DialogTheme::Named(name) => !installed.iter().any(|known| **known == **name),
        });
        self.match_title()
            .is_some()
            .then_some(None)
            .into_iter()
            .chain([Some(DialogTheme::MatchSystem)])
            .chain(
                installed
                    .iter()
                    .map(|name| Some(DialogTheme::Named(name.as_str().into()))),
            )
            .chain(missing.map(Some))
            .collect()
    }

    /// Returns the GTK theme the style variant edited has vaht's windows in;
    /// none if it matches the one it is based on.
    ///
    /// Without one to match, it is the desktop's, unsaid.
    pub(crate) fn dialog_theme_shown(&self) -> Option<DialogTheme> {
        let variants = self.model.shown_look_with_variants().variants;
        let own = variants
            .get(&self.edited_variant())
            .and_then(|variant| variant.dialog_theme.clone());
        if self.match_title().is_some() {
            own
        } else {
            Some(own.unwrap_or_default())
        }
    }

    /// Returns what to call having what the style variant edited is based on
    /// has; none where that is the style as it comes.
    pub(crate) fn match_title(&self) -> Option<String> {
        let variants = self.model.shown_look_with_variants().variants;
        Some(
            variants
                .matched_by(&self.edited_variant())?
                .name
                .match_title(),
        )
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
