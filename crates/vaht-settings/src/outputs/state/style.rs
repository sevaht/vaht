//! What the Style tab decides: the look of each scope, its style, the colors
//! of vaht's own windows and the style's options.

use vaht_ipc::{ConfigEdit, DialogColors, LookChoice, Scope, Scoped as _, StyleOptionChoice};
use vaht_settings_model::outputs::look_changes::{self, LookChange};
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::style_option_lists::Wanted;

use super::Outputs;
use crate::outputs::link::{Command, Link};

/// The option of the default style that names its palettes.
const PALETTE_OPTION: &str = "palette";

/// What vaht says of a style's options, as the column shows them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StyleOptions {
    /// vaht has yet to say.
    Reading,
    /// The style cannot be read, for this reason.
    Unreadable(String),
    /// Each option, with its choice as the column's look makes it.
    Read(Vec<StyleOptionChoice>),
}

impl<L: Link> Outputs<L> {
    /// Returns the look of `scope`'s column: whether it has its own, and what
    /// it shows.
    pub(crate) fn look_column(&self, scope: &Scope) -> (ColumnState, LookChoice) {
        let look = self.model.shown_look();
        let connector = scope.output.as_deref().unwrap_or_default();
        let shown = look.shown_on(connector, scope.workspace).choice;
        (ColumnState::of(&look, scope), shown)
    }

    /// Makes `edits` to the look shown: into the profile not in use, which
    /// the window keeps, or by vaht.
    fn edit_look(&mut self, edits: Vec<ConfigEdit>) {
        match self.model.edit_look(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send(Command::EditSettings(edits)),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Gives `scope` a look of its own, starting as it shows, or takes it
    /// away.
    pub(crate) fn set_look_own(&mut self, scope: &Scope, is_own: bool) {
        let look = self.model.shown_look();
        let (_, shown) = self.look_column(scope);
        let edits = if is_own {
            look_changes::give(scope, &shown, &look)
        } else {
            look_changes::take_away(scope, &look)
        };
        self.edit_look(edits);
    }

    /// Makes `change` to `scope`'s look.
    pub(crate) fn change_look(&mut self, scope: &Scope, change: LookChange) {
        let (_, shown) = self.look_column(scope);
        let change = self.written_as_saved(scope, &shown, change);
        self.edit_look(look_changes::edits(scope, &change));
    }

    /// Chooses `choice` of the option `option` of `scope`'s style: none for
    /// its default.
    pub(crate) fn choose_option(
        &mut self,
        scope: &Scope,
        option: &StyleOptionChoice,
        choice: &str,
    ) {
        if choice == option.chosen {
            return;
        }
        self.change_look(
            scope,
            LookChange::Option {
                choice: (choice != option.default).then(|| choice.to_owned()),
                name: option.name.clone(),
            },
        );
    }

    /// Returns `change` of `scope`'s look, writing defaults out as the selected
    /// profile does.
    ///
    /// An option's default is written out where the profile saves it written
    /// out, so choosing what is saved again leaves nothing to save.
    fn written_as_saved(
        &self,
        scope: &Scope,
        shown: &LookChoice,
        change: LookChange,
    ) -> LookChange {
        let LookChange::Option { name, choice: None } = change else {
            return change;
        };
        let is_written = self
            .model
            .selected_profile()
            .and_then(|profile| profile.fields.look.as_ref())
            .is_some_and(|look| look_changes::says_option(look, scope, &name));
        let default = match is_written.then(|| self.style_options(shown)) {
            Some(StyleOptions::Read(options)) => options
                .into_iter()
                .find(|option| option.name == name)
                .map(|option| option.default),
            Some(StyleOptions::Reading | StyleOptions::Unreadable(_)) | None => None,
        };
        LookChange::Option {
            name,
            choice: default,
        }
    }

    /// Returns the palettes of the default style, which vaht's windows may be
    /// colored by; none until vaht says.
    fn palette_names(&self) -> Vec<String> {
        self.style_options
            .shown(LookChoice::DEFAULT_STYLE)
            .and_then(|known| known.as_ref().ok())
            .and_then(|options| options.iter().find(|option| option.name == PALETTE_OPTION))
            .map(|option| option.choices.clone())
            .unwrap_or_default()
    }

    /// Returns what can color vaht's own windows, for `scope`: every output's
    /// choice has no other to match, so it does not offer that.
    ///
    /// The words first, then the default style's palettes.
    pub(crate) fn dialog_colors_offered(&self, scope: &Scope) -> Vec<Option<DialogColors>> {
        (!scope.is_everywhere())
            .then_some(None)
            .into_iter()
            .chain(DialogColors::WORDS.map(Some))
            .chain(
                self.palette_names()
                    .into_iter()
                    .map(|name| Some(DialogColors::Palette(name.into()))),
            )
            .collect()
    }

    /// Returns what colors vaht's windows in `shown`, `scope`'s look:
    /// every output's says the style's, unsaid.
    pub(crate) fn dialog_colors_shown(scope: &Scope, shown: &LookChoice) -> Option<DialogColors> {
        if scope.is_everywhere() {
            Some(shown.dialog_colors.clone().unwrap_or_default())
        } else {
            shown.dialog_colors.clone()
        }
    }

    /// Returns the name of the style `shown` names.
    pub(crate) fn style_name(shown: &LookChoice) -> &str {
        shown.style.as_deref().unwrap_or(LookChoice::DEFAULT_STYLE)
    }

    /// Returns what vaht says of the options of the style `shown` names, as
    /// `shown` chooses them.
    pub(crate) fn style_options(&self, shown: &LookChoice) -> StyleOptions {
        match self.style_options.shown(Self::style_name(shown)) {
            None => StyleOptions::Reading,
            Some(Err(why)) => StyleOptions::Unreadable(why.clone()),
            Some(Ok(options)) => StyleOptions::Read(look_changes::as_chosen(options, shown)),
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
                styles.push(Self::style_name(&shown).to_owned());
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
        self.style_options.has_newer(Self::style_name(shown))
    }

    /// Shows the options of the style `shown` names as its file has them
    /// now.
    pub(crate) fn show_newer_options(&mut self, shown: &LookChoice) {
        let style = Self::style_name(shown).to_owned();
        self.style_options.show_newer(&style);
    }
}
