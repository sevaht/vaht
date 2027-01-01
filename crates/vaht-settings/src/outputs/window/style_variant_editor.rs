//! Where the Style tab edits a style variant.
//!
//! What is done with it whole ([`VariantHead`]), then the GTK theme of vaht's
//! windows and the options of its style.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{DialogTheme, StyleVariantName};
use vaht_settings_model::outputs::style_variant_changes::{ShownOption, StyleVariantChange};

use super::own_mark::OwnMark;
use super::style_options::{OptionRow, OptionShape, choose_option};
use super::variant_head::{HeadWords, VariantHead};
use super::{OutputsWindow, changed};
use crate::gtk_themes;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{DIALOG_THEME_TITLE, Outputs, StyleOptions};
use crate::widgets::{self, Choice, ChoiceList, column, row};

/// The heading of the options in no group.
const NO_GROUP: &str = "General";

/// The part of the tab that edits a style variant.
#[derive(Debug)]
pub(super) struct StyleVariantEditor {
    /// Which is edited, and what is done with it whole.
    head: VariantHead<StyleVariantName>,
    /// The GTK theme of vaht's own windows.
    theme: ChoiceList<DialogTheme>,
    /// Its name, and whether the variant says it itself.
    theme_mark: OwnMark,
    /// The GTK themes installed, as the window opened.
    installed_themes: Vec<String>,
    /// The options of the style.
    options: OptionsPart,
}

/// The options of the variant's style, and what is said of them.
#[derive(Debug)]
struct OptionsPart {
    /// Says the style's file changed, with the button that shows its options
    /// anew.
    newer: gtk::Box,
    /// What it says.
    newer_said: gtk::Label,
    /// Says the options are being read, or why they cannot be, or that there
    /// are none.
    said: gtk::Label,
    /// Takes out all the variant says itself.
    reset: gtk::Button,
    /// Where the options go.
    holder: gtk::Box,
    /// What sets each option, in their order, as made.
    rows: RefCell<Vec<OptionRow>>,
    /// The names beside which everything set is, all as wide.
    names: gtk::SizeGroup,
    /// What the options were made of.
    made: RefCell<Vec<ShownOption>>,
    /// The window, which the options change.
    window: Weak<OutputsWindow>,
}

impl StyleVariantEditor {
    /// Returns that of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let head = VariantHead::new(
            window,
            HeadWords {
                heading: "Edit a style variant",
                built_in: "It is the style as it comes, so a change makes a new variant.",
                name: "variant-edited",
            },
        );
        let weak = Weak::clone(window);
        let theme = ChoiceList::new(move |theme: DialogTheme| {
            changed(&weak, |state| {
                state.change_variant::<StyleVariantName>(StyleVariantChange::DialogTheme(Some(
                    theme,
                )));
            });
        });
        let weak = Weak::clone(window);
        let theme_mark = OwnMark::new(DIALOG_THEME_TITLE, move || {
            changed(&weak, |state| {
                state.change_variant::<StyleVariantName>(StyleVariantChange::DialogTheme(None));
            });
        });
        head.add(&theme_mark, theme.widget());
        let options = OptionsPart::new(window, head.names().clone());
        for part in [
            options.newer.upcast_ref::<gtk::Widget>(),
            options.said.upcast_ref(),
            options.holder.upcast_ref(),
            options.reset.upcast_ref(),
        ] {
            head.widget().append(part);
        }
        Self {
            head,
            theme,
            theme_mark,
            installed_themes: gtk_themes::installed(),
            options,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        self.head.widget()
    }

    /// Shows the style variant `state` edits.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.head.show(state);
        let themes = state
            .dialog_themes_offered(&self.installed_themes)
            .into_iter()
            .map(|theme| {
                let title = gtk_themes::title(&theme);
                Choice::of(theme, title)
            })
            .collect();
        let shown = state.dialog_theme_shown();
        self.theme.show(themes, &shown.theme);
        let inherited = shown.inherited.as_ref().map(gtk_themes::title);
        self.theme_mark.show(shown.is_own, inherited.as_deref());
        self.options.show(state, &state.edited_variant());
    }
}

impl OptionsPart {
    /// Returns that of `window`, whose names are as wide as the others of
    /// `names`.
    fn new(window: &Weak<OutputsWindow>, names: gtk::SizeGroup) -> Self {
        let newer = row();
        let newer_said = widgets::label("");
        newer_said.add_css_class("warning");
        let reload = gtk::Button::builder()
            .label("Reload options")
            .tooltip_text("Shows the style's options as its file has them now")
            .build();
        let weak = Weak::clone(window);
        reload.connect_clicked(move |_| changed(&weak, Outputs::show_newer_options));
        newer.append(&newer_said);
        newer.append(&reload);
        let reset = gtk::Button::new();
        reset.set_halign(gtk::Align::Start);
        let weak = Weak::clone(window);
        reset.connect_clicked(move |_| {
            changed(&weak, |state| {
                state.change_variant::<StyleVariantName>(StyleVariantChange::Reset);
            });
        });
        Self {
            newer,
            newer_said,
            said: widgets::dim(""),
            reset,
            holder: column(),
            rows: RefCell::default(),
            names,
            made: RefCell::default(),
            window: Weak::clone(window),
        }
    }

    /// Shows the options of `edited`, which `state` edits.
    fn show(&self, state: &Outputs<VahtLink>, edited: &StyleVariantName) {
        self.newer.set_visible(state.has_newer_options());
        self.newer_said.set_label(&format!(
            "The file of style {} changed.",
            StyleVariantName::built_in(&edited.style).title_in_style()
        ));
        let options = match state.style_options() {
            StyleOptions::Reading => Err("Reading the style's options…".to_owned()),
            StyleOptions::Unreadable(why) => Err(why),
            StyleOptions::Read(options) if options.is_empty() => {
                Err("The style has no options.".to_owned())
            }
            StyleOptions::Read(options) => Ok(options),
        };
        widgets::show_words(&self.said, options.as_ref().err().map(String::as_str));
        let parent: Option<StyleVariantName> = state.parent_of_edited();
        self.reset.set_visible(parent.is_some());
        self.reset.set_sensitive(state.can_reset_style_variant());
        if let Some(parent) = parent {
            self.reset
                .set_label(&format!("Reset all to {}", parent.title_in_style()));
        }
        let Ok(options) = options else {
            widgets::clear(&self.holder);
            self.rows.borrow_mut().clear();
            self.made.borrow_mut().clear();
            return;
        };
        let is_same = self
            .made
            .borrow()
            .iter()
            .map(OptionShape::of)
            .eq(options.iter().map(OptionShape::of));
        if !is_same {
            self.make(&options);
        }
        for (option_row, option) in self.rows.borrow().iter().zip(&options) {
            option_row.show(option);
        }
        self.made.replace(options);
    }

    /// Makes a row for each of `options`, under its group's heading, anew.
    fn make(&self, options: &[ShownOption]) {
        let mut rows = Vec::new();
        widgets::rebuild(&self.holder, |holder| {
            let grid = widgets::grid();
            // A heading where the options' group changes: the options are
            // in the order the style gives, so a group's are together.
            let mut group: Option<Option<&str>> = None;
            let mut at = 0;
            for shown in options {
                let option = &shown.option;
                if group != Some(option.group.as_deref()) {
                    group = Some(option.group.as_deref());
                    let heading = widgets::group(option.group.as_deref().unwrap_or(NO_GROUP));
                    grid.attach(&heading, 0, at, 3, 1);
                    at += 1;
                }
                let weak = Weak::clone(&self.window);
                let name = option.name.clone();
                let option_row = OptionRow::new(shown, move |choice: Option<String>| {
                    changed(&weak, |state| {
                        choose_option(state, &name, choice.as_deref());
                    });
                });
                option_row.place(&grid, at, &self.names);
                rows.push(option_row);
                at += 1;
            }
            holder.append(&grid);
        });
        self.rows.replace(rows);
        tracing::debug!("the options of a style can be set");
    }
}
