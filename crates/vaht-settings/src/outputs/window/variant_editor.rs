//! Where the Style tab edits a style variant.
//!
//! Which one, what uses it, its name, its parent, the GTK theme of vaht's
//! windows and the options of its style. It starts with the one the
//! selected output shows.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{DialogTheme, StyleVariantName};
use vaht_settings_model::outputs::style_variant_changes::{ShownOption, StyleVariantChange};

use super::style_options::{OptionRow, OptionShape, OwnMark, choose_option};
use super::top_bar::{NamingRow, Place};
use super::{OutputsWindow, changed};
use crate::appearance::SPACING_PIXELS;
use crate::editing::{Question, bar};
use crate::gtk_themes;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, StyleOptions};
use crate::widgets::{self, Choice, ChoiceList, column, row};

/// The heading of the options in no group.
const NO_GROUP: &str = "General";

/// The room above the heading of a group of options, in pixels.
const GROUP_PIXELS: i32 = SPACING_PIXELS * 2;

/// Why a variant cannot be renamed or deleted yet.
const SAVE_FIRST: &str = "Save or revert what is changed first: this is written at once";

/// The part of the tab that edits a style variant.
#[derive(Debug)]
pub(super) struct VariantEditor {
    /// What holds it.
    root: gtk::Box,
    /// Which is edited.
    variant: ChoiceList<StyleVariantName>,
    /// What uses it, and that a built-in one is not changed.
    uses: gtk::Label,
    /// What only one with a name has: another name, deletion, a parent.
    named_only: NamedOnly,
    /// Where a name is typed.
    naming: NamingRow,
    /// The GTK theme of vaht's own windows.
    theme: ChoiceList<DialogTheme>,
    /// Its name, and whether the variant says it itself.
    theme_mark: OwnMark,
    /// The GTK themes installed, as the window opened.
    installed_themes: Vec<String>,
    /// The options of the style.
    options: OptionsPart,
}

/// What can be done with a variant that has a name, and not with a style as it
/// comes.
#[derive(Debug)]
struct NamedOnly {
    /// Asks for another name.
    rename: gtk::Button,
    /// Deletes it, once asked.
    delete: gtk::Button,
    /// What names the list of what can be its parent.
    parent_name: gtk::Label,
    /// The list.
    parent: ChoiceList<StyleVariantName>,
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

impl VariantEditor {
    /// Returns that of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        root.append(&widgets::section("Edit a style variant"));
        let grid = widgets::grid();
        let weak = Weak::clone(window);
        let variant = ChoiceList::new(move |variant| {
            changed(&weak, |state| state.edit_variant(variant));
        });
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let name = widgets::label("Variant");
        names.add_widget(&name);
        widgets::labeled_by(variant.widget(), &name);
        widgets::name(variant.widget(), "variant-edited");
        let named_only = NamedOnly::new(window);
        let line = row();
        line.append(variant.widget());
        line.append(&named_only.rename);
        line.append(&named_only.delete);
        grid.attach(&name, 0, 0, 1, 1);
        grid.attach(&line, 1, 0, 2, 1);
        grid.attach(&named_only.parent_name, 0, 1, 1, 1);
        grid.attach(named_only.parent.widget(), 1, 1, 1, 1);
        let weak = Weak::clone(window);
        let theme = ChoiceList::new(move |theme: DialogTheme| {
            changed(&weak, |state| {
                state.change_variant(StyleVariantChange::DialogTheme(Some(theme)));
            });
        });
        let weak = Weak::clone(window);
        let theme_mark = OwnMark::new("Theme of vaht's windows", move || {
            changed(&weak, |state| {
                state.change_variant(StyleVariantChange::DialogTheme(None));
            });
        });
        theme_mark.place(&grid, 2, theme.widget(), theme.widget());
        names.add_widget(theme_mark.name());
        let naming = NamingRow::new(window, Place::VariantEditor);
        let uses = widgets::dim("");
        root.append(&uses);
        root.append(&grid);
        root.append(naming.widget());
        let options = OptionsPart::new(window, names);
        for part in [
            options.newer.upcast_ref::<gtk::Widget>(),
            options.said.upcast_ref(),
            options.holder.upcast_ref(),
            options.reset.upcast_ref(),
        ] {
            root.append(part);
        }
        Self {
            root,
            variant,
            uses,
            named_only,
            naming,
            theme,
            theme_mark,
            installed_themes: gtk_themes::installed(),
            options,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the style variant `state` edits.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let edited = state.edited_variant();
        let titles = state.variant_titles();
        let variants = state
            .variants()
            .into_iter()
            .map(|variant| {
                let title = titles.of(&variant);
                Choice::of(variant, title)
            })
            .collect();
        self.variant.show(variants, &edited);
        let uses = state.uses_of_edited();
        let of_a_change = if edited.is_built_in() {
            "It is the style as it comes, so a change makes a new variant."
        } else {
            "A change shows wherever it is used, in every profile."
        };
        self.uses
            .set_label(&format!("{} {of_a_change}", uses.sentence()));
        self.named_only.show(state, &edited, !uses.is_empty());
        self.naming.show(state);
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
        self.options.show(state, &edited);
    }
}

impl NamedOnly {
    /// Returns those of `window`.
    fn new(window: &Weak<OutputsWindow>) -> Self {
        let rename = gtk::Button::with_label("Rename…");
        let weak = Weak::clone(window);
        rename.connect_clicked(move |_| changed(&weak, Outputs::start_rename_style_variant));
        let delete = gtk::Button::with_label("Delete…");
        let weak = Weak::clone(window);
        delete.connect_clicked(move |_| Self::ask_to_delete(&weak));
        let weak = Weak::clone(window);
        let parent = ChoiceList::new(move |parent: StyleVariantName| {
            changed(&weak, |state| {
                state.change_variant(StyleVariantChange::Parent(parent));
            });
        });
        parent
            .widget()
            .set_tooltip_text(Some("It has all it does not say itself from this one"));
        parent.widget().set_halign(gtk::Align::Start);
        let parent_name = widgets::label("Parent");
        widgets::labeled_by(parent.widget(), &parent_name);
        Self {
            rename,
            delete,
            parent_name,
            parent,
        }
    }

    /// Asks whether to delete the variant edited in `window`, and does.
    fn ask_to_delete(window: &Weak<OutputsWindow>) {
        let Some(open) = window.upgrade() else {
            return;
        };
        let (variant, title) = {
            let state = open.state.borrow();
            let variant = state.edited_variant();
            let title = state.variant_titles().of(&variant);
            (variant, title)
        };
        let weak = Weak::clone(window);
        bar::confirm(
            &open.window,
            &Question {
                headline: &format!("Delete the style variant {title}?"),
                consequence: "It is taken out of settings.toml now; there is no undoing it.",
                yes: "Delete",
                no: "Keep it",
            },
            move |is_meant| {
                if is_meant {
                    changed(&weak, |state| state.delete_style_variant(variant.clone()));
                }
            },
        );
    }

    /// Shows what can be done with `edited` in `state`; one that is used is not
    /// deleted.
    fn show(&self, state: &Outputs<VahtLink>, edited: &StyleVariantName, is_used: bool) {
        let has_name = !edited.is_built_in();
        let can_edit = state.can_edit_style_variants();
        self.rename.set_visible(has_name);
        self.rename.set_sensitive(can_edit);
        self.rename.set_tooltip_text(Some(if can_edit {
            "Gives it another name, here and in every profile"
        } else {
            SAVE_FIRST
        }));
        self.delete.set_visible(has_name);
        self.delete.set_sensitive(can_edit && !is_used);
        self.delete.set_tooltip_text(Some(if is_used {
            "Something still uses it"
        } else if can_edit {
            "Takes it out of settings.toml"
        } else {
            SAVE_FIRST
        }));
        self.parent_name.set_visible(has_name);
        self.parent.widget().set_visible(has_name);
        if let Some(parent) = state.parent_of_edited() {
            let parents = state
                .parents_offered()
                .into_iter()
                .map(|offered| Choice::of(offered.value, offered.title))
                .collect();
            self.parent.show(parents, &parent);
        }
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
                state.change_variant(StyleVariantChange::Reset);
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
        let parent = state.parent_of_edited();
        self.reset.set_visible(parent.is_some());
        self.reset.set_sensitive(state.can_reset_variant());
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
                    let heading = widgets::strong(option.group.as_deref().unwrap_or(NO_GROUP));
                    heading.set_margin_top(GROUP_PIXELS);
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
