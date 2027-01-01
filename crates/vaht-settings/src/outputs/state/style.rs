//! What the Style tab decides beside what it does as the Interface tab does:
//! the GTK theme of vaht's own windows and the style's options, as the style
//! variant being edited has them.

use vaht_ipc::{
    DialogTheme, LookChoice, StyleVariantEdit, StyleVariantName, StyleVariantTitles, UsesOfRemoved,
    VariantFamily as _,
};
use vaht_settings_model::outputs::style_option_lists::Wanted;
use vaht_settings_model::outputs::style_variant_changes::{self, ShownOption, StyleVariantChange};

use super::variants::{ChosenVariant, TabVariant, VariantNaming};
use super::{Naming, Outputs};
use crate::outputs::link::{Command, Link};

/// What the tab calls the GTK theme of vaht's own windows.
pub(crate) const DIALOG_THEME_TITLE: &str = "Theme of vaht's windows";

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

impl TabVariant for StyleVariantName {
    fn chosen<L: Link>(state: &Outputs<L>) -> Option<&ChosenVariant<Self>> {
        state.chosen_style_variant.as_ref()
    }

    fn choose<L: Link>(state: &mut Outputs<L>, chosen: Option<ChosenVariant<Self>>) {
        state.chosen_style_variant = chosen;
    }

    /// Each style as it comes, its others after it.
    fn all<L: Link>(state: &Outputs<L>) -> Vec<Self> {
        let look = state.model.shown_look_with_variants();
        state
            .styles
            .iter()
            .flat_map(|style| {
                std::iter::once(Self::built_in(style)).chain(look.variants.of_style(style))
            })
            .collect()
    }

    fn title<L: Link>(&self, state: &Outputs<L>) -> String {
        state.style_variant_titles().of(self)
    }

    fn title_beside(&self) -> &str {
        self.title_in_style()
    }

    fn naming(naming: VariantNaming<Self>, typed: String) -> Naming {
        Naming::StyleVariant(naming, typed)
    }

    fn renaming(&self, name: &str) -> Option<Command> {
        Some(Command::EditStyleVariant(StyleVariantEdit::Rename {
            style: self.style.clone(),
            from: self.style_variant.clone()?,
            to: name.to_owned(),
        }))
    }

    fn removing(&self) -> Option<Command> {
        Some(Command::EditStyleVariant(StyleVariantEdit::Remove {
            style: self.style.clone(),
            name: self.style_variant.clone()?,
            uses: UsesOfRemoved::UseParent,
        }))
    }

    fn taken_on<L: Link>(&self, state: &Outputs<L>) -> Vec<String> {
        let variants = state.model.shown_look_with_variants().variants;
        let absorbed = style_variant_changes::absorbed(&variants, self);
        let options = match state.style_options.shown(&self.style) {
            Some(Ok(options)) => options.as_slice(),
            Some(Err(_)) | None => &[],
        };
        let label_of = |name: &String| {
            options
                .iter()
                .find(|option| option.name == *name)
                .and_then(|option| option.label.clone())
                .unwrap_or_else(|| name.clone())
        };
        absorbed
            .options
            .iter()
            .map(label_of)
            .chain(
                absorbed
                    .has_dialog_theme
                    .then(|| DIALOG_THEME_TITLE.to_owned()),
            )
            .collect()
    }
}

impl<L: Link> Outputs<L> {
    /// Returns what style variants are called here: with their style, where there
    /// are several styles.
    pub(crate) fn style_variant_titles(&self) -> StyleVariantTitles {
        StyleVariantTitles::of_styles(self.styles.len())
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
        self.change_variant::<StyleVariantName>(StyleVariantChange::Option {
            name: shown.option.name.clone(),
            choice: choice
                .and_then(|choice| shown.said_for(choice))
                .map(str::to_owned),
        });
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
        let edited: StyleVariantName = self.edited_variant();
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
    pub(crate) fn can_reset_style_variant(&self) -> bool {
        let variants = self.model.shown_look_with_variants().variants;
        variants.get(&self.edited_variant()).is_some_and(|variant| {
            variant.dialog_theme.is_some() || !variant.style_options.is_empty()
        })
    }

    /// Returns what vaht says of the options of the style variant edited, as it
    /// has them.
    pub(crate) fn style_options(&self) -> StyleOptions {
        let variants = self.model.shown_look_with_variants().variants;
        let edited: StyleVariantName = self.edited_variant();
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
            styles.push(self.edited_variant::<StyleVariantName>().style);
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
        self.style_options
            .has_newer(&self.edited_variant::<StyleVariantName>().style)
    }

    /// Shows the options of the style edited as its file has them now.
    pub(crate) fn show_newer_options(&mut self) {
        let style = self.edited_variant::<StyleVariantName>().style;
        self.style_options.show_newer(&style);
    }
}
