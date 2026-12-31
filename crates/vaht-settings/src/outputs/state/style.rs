//! What the Style tab decides: the look of each scope, its style, the GTK
//! theme of vaht's own windows and the style's options.

use vaht_ipc::{ConfigEdit, DialogTheme, LookChoice, Scope, Scoped as _};
use vaht_settings_model::outputs::look_changes::{self, LookChange, ShownOption};
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::style_option_lists::Wanted;

use super::Outputs;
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

impl<L: Link> Outputs<L> {
    /// Returns the look of `scope`'s column: whether it has its own, and what
    /// it shows.
    pub(crate) fn look_column(&self, scope: &Scope) -> (ColumnState, LookChoice) {
        let look = self.model.shown_look();
        (ColumnState::of(&look, scope), look.resolved(scope))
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

    /// Gives `scope` a look of its own, starting as it shows, or takes it
    /// away.
    pub(crate) fn set_look_own(&mut self, scope: &Scope, is_own: bool) {
        let look = self.model.shown_look();
        let edits = if is_own {
            vec![look_changes::give(scope, &look.resolved(scope))]
        } else {
            look_changes::take_away(scope, &look)
        };
        self.edit_look(edits);
    }

    /// Makes `change` to `scope`'s look.
    pub(crate) fn change_look(&mut self, scope: &Scope, change: LookChange) {
        let change = self.written_as_saved(scope, change);
        self.edit_look(look_changes::edits(scope, &change));
    }

    /// Chooses `choice` of the option `shown` of `scope`'s style: none to match
    /// a wider scope's.
    ///
    /// The style's default is written out but for every output, where it is what
    /// saying nothing means.
    pub(crate) fn choose_option(
        &mut self,
        scope: &Scope,
        shown: &ShownOption,
        choice: Option<&str>,
    ) {
        if choice == shown.own_choice() {
            return;
        }
        let is_unsaid = |choice: &str| scope.is_everywhere() && choice == shown.option.default;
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
    /// `scope`, of those `installed`: every output's choice has no other to
    /// match, so it does not offer that.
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
        (!scope.is_everywhere())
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
    /// it matches a wider scope's. Every output's says the desktop's, unsaid.
    pub(crate) fn dialog_theme_shown(&self, scope: &Scope) -> Option<DialogTheme> {
        let own = self
            .model
            .shown_look()
            .choice_of(scope)
            .and_then(|choice| choice.dialog_theme);
        if scope.is_everywhere() {
            Some(own.unwrap_or_default())
        } else {
            own
        }
    }

    /// Returns what to call matching a wider scope than `scope`; none for every
    /// output's, which has none to match.
    pub(crate) fn match_title(&self, scope: &Scope) -> Option<String> {
        let matched = self.model.shown_look().matched_by(scope)?;
        Some(matched.title())
    }

    /// Returns what vaht says of the options of `scope`'s style, as its look has
    /// them.
    pub(crate) fn style_options(&self, scope: &Scope) -> StyleOptions {
        let look = self.model.shown_look();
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
