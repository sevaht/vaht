//! What the Style tab decides: the look of each scope, its style, the GTK
//! theme of vaht's own windows and the style's options.

use vaht_ipc::{
    ConfigEdit, DialogTheme, LookChoice, Scope, Scoped as _, StyleBase, StyleVariantEdit,
};
use vaht_settings_model::outputs::look_changes::{self, LookChange, ShownOption};
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::style_option_lists::Wanted;
use vaht_settings_model::outputs::style_variant_changes::{self, StyleVariantChange};

use super::{Naming, Outputs};
use crate::outputs::link::{Command, Link};

/// What vaht says of a style's options, as the column shows them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StyleOptions {
    /// vaht has yet to say.
    Reading,
    /// The style cannot be read, for this reason.
    Unreadable(String),
    /// Each option, with its choice as the column's look makes it.
    Read(Vec<ShownOption>),
}

/// Something a look can start from, as a column offers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BaseOffered {
    /// The style or variant; none for what the next wider scope has.
    pub(crate) base: Option<StyleBase>,
    /// What it is called.
    pub(crate) title: String,
}

impl<L: Link> Outputs<L> {
    /// Returns the look of `scope`'s column: whether it has its own, and what
    /// it shows.
    pub(crate) fn look_column(&self, scope: &Scope) -> (ColumnState, LookChoice) {
        let look = self.model.shown_look_with_variants();
        (ColumnState::of(&look.look, scope), look.resolved(scope))
    }

    /// Makes `edits` to the look shown: into the profile not in use, which
    /// the window keeps, or by vaht.
    fn edit_look(&mut self, edits: Vec<ConfigEdit>) {
        match self.model.edit_look(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send_settings(edits),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Makes `change` to `scope`'s look.
    pub(crate) fn change_look(&mut self, scope: &Scope, change: LookChange) {
        let change = self.written_as_saved(scope, change);
        let look = self.model.shown_look_with_variants();
        self.edit_look(look_changes::edits(&look, scope, &change));
    }

    /// Returns what `scope` can start from: what the next wider scope has
    /// (none), where there is one, then each style with its variants after it.
    ///
    /// One it starts from that is not there any more is last.
    pub(crate) fn bases_offered(&self, scope: &Scope) -> Vec<BaseOffered> {
        let look = self.model.shown_look_with_variants();
        let matching = look.wider_title(scope).map(|title| {
            let wider = look.next_wider(scope).unwrap_or_default();
            BaseOffered {
                base: None,
                title: format!("{title}: {}", look.base_of(&wider)),
            }
        });
        let known = self.styles.iter().flat_map(|style| {
            std::iter::once(StyleBase::plain(style)).chain(look.variants.of_style(style))
        });
        let mut offered: Vec<BaseOffered> = matching
            .into_iter()
            .chain(known.map(|base| BaseOffered {
                title: base.to_string(),
                base: Some(base),
            }))
            .collect();
        let shown = self.base_shown(scope);
        if let Some(base) = shown
            && !offered
                .iter()
                .any(|known| known.base.as_ref() == Some(&base))
        {
            offered.push(BaseOffered {
                title: format!("{base}, which is not there"),
                base: Some(base),
            });
        }
        offered
    }

    /// Returns what `scope` starts from itself; none for what the next wider
    /// scope has.
    pub(crate) fn base_shown(&self, scope: &Scope) -> Option<StyleBase> {
        let look = self.model.shown_look_with_variants();
        let own = look.look.choice_of(scope).unwrap_or_default();
        (own.names_base() || scope.is_everywhere()).then(|| look.base_of(scope))
    }

    /// Returns the style variant `scope` starts from itself, if it does from
    /// one there is.
    pub(crate) fn style_variant_shown(&self, scope: &Scope) -> Option<StyleBase> {
        let look = self.model.shown_look_with_variants();
        self.base_shown(scope)
            .filter(|base| look.variants.get(base).is_some())
    }

    /// Returns the variants of `scope`'s style, by name.
    pub(crate) fn style_variants_of(&self, scope: &Scope) -> Vec<StyleBase> {
        let look = self.model.shown_look_with_variants();
        look.variants.of_style(&look.base_of(scope).style).collect()
    }

    /// Makes `change` to a style variant and the look that starts from it.
    fn change_style_variant(&mut self, change: Option<StyleVariantChange>) {
        let Some(change) = change else {
            return;
        };
        match self.model.change_style_variant(change) {
            Ok(edits) => self.send_settings(edits),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Starts typing the name of a new style variant, of what `scope` shows.
    pub(crate) fn start_new_style_variant(&mut self, scope: &Scope) {
        self.naming = Some(Naming::NewStyleVariant(scope.clone(), String::new()));
    }

    /// Starts typing a new name for the style variant `scope` starts from.
    pub(crate) fn start_rename_style_variant(&mut self, scope: &Scope) {
        self.naming = self
            .style_variant_shown(scope)
            .and_then(|base| base.style_variant)
            .map(|name| Naming::RenameStyleVariant(scope.clone(), name));
    }

    /// Returns whether a style variant of `scope`'s style can be called `name`.
    pub(super) fn can_name_style_variant(&self, scope: &Scope, name: &str) -> bool {
        let look = self.model.shown_look_with_variants();
        style_variant_changes::name_problem(&look, scope, name.trim()).is_none()
    }

    /// Saves what `scope` shows as the style variant `name`, which it then
    /// starts from.
    pub(super) fn save_as_style_variant(&mut self, scope: &Scope, name: &str) {
        let look = self.model.shown_look_with_variants();
        self.change_style_variant(style_variant_changes::save_as(&look, scope, name));
    }

    /// Returns whether `scope` has choices of its own beside the style variant
    /// it starts from, which can take them.
    pub(crate) fn can_update_style_variant(&self, scope: &Scope) -> bool {
        let look = self.model.shown_look_with_variants();
        style_variant_changes::update(&look, scope).is_some()
    }

    /// Has the style variant `scope` starts from take `scope`'s own choices.
    pub(crate) fn update_style_variant(&mut self, scope: &Scope) {
        let look = self.model.shown_look_with_variants();
        self.change_style_variant(style_variant_changes::update(&look, scope));
    }

    /// Returns whether a style variant can be renamed or deleted now.
    ///
    /// Both write the files at once, so nothing may wait to be saved.
    pub(crate) fn can_edit_style_variants(&self) -> bool {
        self.model.unsaved().is_empty()
    }

    /// Calls the style variant `scope` starts from `name`, wherever it is
    /// named.
    pub(super) fn rename_style_variant(&mut self, scope: &Scope, name: &str) {
        if let Some(StyleBase {
            style,
            style_variant: Some(from),
        }) = self.style_variant_shown(scope)
        {
            self.send(Command::EditStyleVariant(StyleVariantEdit::Rename {
                style,
                from,
                to: name.to_owned(),
            }));
        }
    }

    /// Deletes the style variant `base`; vaht refuses one in use.
    pub(crate) fn delete_style_variant(&mut self, base: StyleBase) {
        if let Some(name) = base.style_variant {
            self.send(Command::EditStyleVariant(StyleVariantEdit::Remove {
                style: base.style,
                name,
            }));
        }
    }

    /// Chooses `choice` of the option `shown` of `scope`'s style: none to match
    /// what it starts from.
    ///
    /// The style's default is written out, unless that is what saying nothing
    /// means.
    pub(crate) fn choose_option(
        &mut self,
        scope: &Scope,
        shown: &ShownOption,
        choice: Option<&str>,
    ) {
        if choice == shown.own_choice() {
            return;
        }
        let is_unsaid = |choice: &str| shown.matched.is_none() && choice == shown.option.default;
        self.change_look(
            scope,
            LookChange::Option {
                name: shown.option.name.clone(),
                choice: choice
                    .filter(|choice| !is_unsaid(choice))
                    .map(str::to_owned),
            },
        );
    }

    /// Returns `change` of `scope`'s look, writing defaults out as the selected
    /// profile does.
    ///
    /// An option's default for every output is written out where the profile
    /// saves it written out, so choosing what is saved again leaves nothing to
    /// save.
    fn written_as_saved(&self, scope: &Scope, change: LookChange) -> LookChange {
        if !scope.is_everywhere() {
            return change;
        }
        let LookChange::Option { name, choice: None } = change else {
            return change;
        };
        let is_written = self
            .model
            .selected_profile()
            .and_then(|profile| profile.fields.look.as_ref())
            .is_some_and(|look| look_changes::says_option(look, scope, &name));
        let default = match is_written.then(|| self.style_options(scope)) {
            Some(StyleOptions::Read(options)) => options
                .into_iter()
                .find(|shown| shown.option.name == name)
                .map(|shown| shown.option.default),
            Some(StyleOptions::Reading | StyleOptions::Unreadable(_)) | None => None,
        };
        LookChange::Option {
            name,
            choice: default,
        }
    }

    /// Returns the GTK themes vaht's own windows can be drawn in, for
    /// `scope`, of those `installed`: matching is offered where there is
    /// something to match.
    ///
    /// The desktop's first, then each theme; one the scope names that is not
    /// installed is offered too, as it is the choice.
    pub(crate) fn dialog_themes_offered(
        &self,
        scope: &Scope,
        installed: &[String],
    ) -> Vec<Option<DialogTheme>> {
        let missing = self.dialog_theme_shown(scope).filter(|theme| match theme {
            DialogTheme::MatchSystem => false,
            DialogTheme::Named(name) => !installed.iter().any(|known| **known == **name),
        });
        self.theme_match_title(scope)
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

    /// Returns the GTK theme `scope`'s own look has vaht's windows in; none if
    /// it matches a variant's or a wider scope's.
    ///
    /// Without either to match, it is the desktop's, unsaid.
    pub(crate) fn dialog_theme_shown(&self, scope: &Scope) -> Option<DialogTheme> {
        let look = self.model.shown_look_with_variants();
        let own = look
            .look
            .choice_of(scope)
            .and_then(|choice| choice.dialog_theme);
        if look.theme_matched_by(scope).is_some() {
            own
        } else {
            Some(own.unwrap_or_default())
        }
    }

    /// Returns what to call having vaht's windows in the theme a variant or a
    /// wider scope says; none where neither can.
    pub(crate) fn theme_match_title(&self, scope: &Scope) -> Option<String> {
        let matched = self
            .model
            .shown_look_with_variants()
            .theme_matched_by(scope)?;
        Some(matched.source.title())
    }

    /// Returns what to call leaving an option as what `scope` starts from has
    /// it; none where that is the style as it is.
    pub(crate) fn match_title(&self, scope: &Scope) -> Option<String> {
        let matched = self.model.shown_look_with_variants().matched_by(scope)?;
        Some(matched.source.title())
    }

    /// Returns what vaht says of the options of `scope`'s style, as its look has
    /// them.
    pub(crate) fn style_options(&self, scope: &Scope) -> StyleOptions {
        let look = self.model.shown_look_with_variants();
        match self.style_options.shown(look.resolved(scope).style_name()) {
            None => StyleOptions::Reading,
            Some(Err(why)) => StyleOptions::Unreadable(why.clone()),
            Some(Ok(options)) => StyleOptions::Read(look_changes::as_shown(options, &look, scope)),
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
            for scope in self.columns().scopes() {
                let (_, shown) = self.look_column(scope);
                styles.push(shown.style_name().to_owned());
            }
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

    /// Returns whether the file of the style `shown` names changed since its
    /// options were read.
    pub(crate) fn has_newer_options(&self, shown: &LookChoice) -> bool {
        self.style_options.has_newer(shown.style_name())
    }

    /// Shows the options of the style `shown` names as its file has them
    /// now.
    pub(crate) fn show_newer_options(&mut self, shown: &LookChoice) {
        let style = shown.style_name().to_owned();
        self.style_options.show_newer(&style);
    }
}
