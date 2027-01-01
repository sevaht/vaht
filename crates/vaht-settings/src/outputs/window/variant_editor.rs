//! Where the Style tab edits a style variant.
//!
//! Which one, what uses it, its name, what it is based on, the GTK theme of
//! vaht's windows and the options of its style. It starts with the one the
//! selected output shows.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{DialogTheme, StyleVariantName};
use vaht_settings_model::outputs::style_variant_changes::{ShownOption, StyleVariantChange};

use super::style_options::{OptionControl, OptionShape, choose_option};
use super::top_bar::{NamingRow, Place};
use super::{OutputsWindow, changed};
use crate::editing::{Question, bar};
use crate::gtk_themes;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, StyleOptions};
use crate::widgets::{self, Choice, ChoiceList, column, row};

/// The heading of the options in no group.
const NO_GROUP: &str = "General";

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
    /// What only one with a name has: another name, deletion, a base.
    named_only: NamedOnly,
    /// Where a name is typed.
    naming: NamingRow,
    /// The GTK theme of vaht's own windows.
    theme: ChoiceList<Option<DialogTheme>>,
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
    /// What holds the list of what it can be based on.
    base_row: gtk::Box,
    /// The list.
    base: ChoiceList<Option<StyleVariantName>>,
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
    /// Puts each option back to what the variant is based on has.
    reset: gtk::Button,
    /// Where the options go.
    holder: gtk::Box,
    /// What sets each option, in their order, as made.
    controls: RefCell<Vec<OptionControl>>,
    /// What the options were made of.
    made: RefCell<Vec<ShownOption>>,
    /// The window, which the options change.
    window: Weak<OutputsWindow>,
}

impl VariantEditor {
    /// Returns that of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        root.append(&widgets::strong("Edit a style variant"));
        root.append(&widgets::dim(
            "What it says shows wherever it is used, in every profile.",
        ));
        let weak = Weak::clone(window);
        let variant = ChoiceList::new(move |variant| {
            changed(&weak, |state| state.edit_variant(variant));
        });
        let line = widgets::named_row("Variant:", variant.widget());
        let named_only = NamedOnly::new(window);
        line.append(&named_only.rename);
        line.append(&named_only.delete);
        root.append(&line);
        let naming = NamingRow::new(window, Place::VariantEditor);
        root.append(naming.widget());
        let uses = widgets::dim("");
        root.append(&uses);
        root.append(&named_only.base_row);
        let weak = Weak::clone(window);
        let theme = ChoiceList::new(move |theme: Option<DialogTheme>| {
            changed(&weak, |state| {
                state.change_variant(StyleVariantChange::DialogTheme(theme));
            });
        });
        root.append(&widgets::named_row(
            "Theme of vaht's windows:",
            theme.widget(),
        ));
        let options = OptionsPart::new(window);
        for part in [
            options.newer.upcast_ref::<gtk::Widget>(),
            options.said.upcast_ref(),
            options.reset.upcast_ref(),
            options.holder.upcast_ref(),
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
        let variants = state
            .variants()
            .into_iter()
            .map(|variant| {
                let title = variant.to_string();
                Choice::of(variant, title)
            })
            .collect();
        self.variant.show(variants, &edited);
        let uses = state.uses_of_edited();
        let said = if uses.is_empty() {
            "Not used anywhere.".to_owned()
        } else {
            format!("Used by {}.", uses.join(", "))
        };
        self.uses.set_label(&if edited.is_built_in() {
            format!("{said} It is the style as it comes: a change makes a new variant.")
        } else {
            said
        });
        self.named_only.show(state, &edited, !uses.is_empty());
        self.naming.show(state);
        let match_title = state.match_title();
        let themes = state
            .dialog_themes_offered(&self.installed_themes)
            .into_iter()
            .map(|theme| {
                let title = theme.as_ref().map_or_else(
                    || match_title.clone().unwrap_or_default(),
                    gtk_themes::title,
                );
                Choice::of(theme, title)
            })
            .collect();
        self.theme.show(themes, &state.dialog_theme_shown());
        self.options.show(state, &edited, match_title.as_deref());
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
        let base = ChoiceList::new(move |base: Option<StyleVariantName>| {
            changed(&weak, |state| {
                if let Some(base) = base {
                    state.change_variant(StyleVariantChange::BasedOn(base));
                }
            });
        });
        base.widget()
            .set_tooltip_text(Some("It has all it does not say itself from this one"));
        Self {
            rename,
            delete,
            base_row: widgets::named_row("Based on:", base.widget()),
            base,
        }
    }

    /// Asks whether to delete the variant edited in `window`, and does.
    fn ask_to_delete(window: &Weak<OutputsWindow>) {
        let Some(open) = window.upgrade() else {
            return;
        };
        let variant = open.state.borrow().edited_variant();
        let weak = Weak::clone(window);
        bar::confirm(
            &open.window,
            &Question {
                headline: &format!("Delete the style variant {variant}?"),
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
        self.base_row.set_visible(has_name);
        let bases = state
            .bases_offered()
            .into_iter()
            .map(|offered| Choice::of(offered.variant, offered.title))
            .collect();
        self.base.show(bases, &state.base_of_edited());
    }
}

impl OptionsPart {
    /// Returns that of `window`.
    fn new(window: &Weak<OutputsWindow>) -> Self {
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
                state.change_variant(StyleVariantChange::ResetOptions);
            });
        });
        Self {
            newer,
            newer_said,
            said: widgets::dim(""),
            reset,
            holder: column(),
            controls: RefCell::default(),
            made: RefCell::default(),
            window: Weak::clone(window),
        }
    }

    /// Shows the options of `edited`, which `state` edits; `match_title` is what
    /// matching what it is based on is called.
    fn show(
        &self,
        state: &Outputs<VahtLink>,
        edited: &StyleVariantName,
        match_title: Option<&str>,
    ) {
        self.newer.set_visible(state.has_newer_options());
        self.newer_said
            .set_label(&format!("The file of style {} changed.", edited.style));
        let options = match state.style_options() {
            StyleOptions::Reading => Err("Reading the style's options…".to_owned()),
            StyleOptions::Unreadable(why) => Err(why),
            StyleOptions::Read(options) if options.is_empty() => {
                Err("The style has no options.".to_owned())
            }
            StyleOptions::Read(options) => Ok(options),
        };
        widgets::show_words(&self.said, options.as_ref().err().map(String::as_str));
        self.reset
            .set_visible(options.is_ok() && !edited.is_built_in());
        let Ok(options) = options else {
            widgets::clear(&self.holder);
            self.controls.borrow_mut().clear();
            self.made.borrow_mut().clear();
            return;
        };
        self.reset.set_label(&match_title.map_or_else(
            || "Reset options to the style's own".to_owned(),
            |title| format!("{title} in every option"),
        ));
        self.reset
            .set_sensitive(options.iter().any(ShownOption::is_chosen));
        let is_same = self
            .made
            .borrow()
            .iter()
            .map(OptionShape::of)
            .eq(options.iter().map(OptionShape::of));
        if !is_same {
            self.make(&options);
        }
        for (control, option) in self.controls.borrow().iter().zip(&options) {
            control.show(option);
        }
        self.made.replace(options);
    }

    /// Makes a control for each of `options`, under its group's heading, anew.
    fn make(&self, options: &[ShownOption]) {
        let mut controls = Vec::new();
        widgets::rebuild(&self.holder, |holder| {
            // A heading where the options' group changes: the options are
            // in the order the style gives, so a group's are together.
            let mut group: Option<Option<&str>> = None;
            for shown in options {
                let option = &shown.option;
                if group != Some(option.group.as_deref()) {
                    group = Some(option.group.as_deref());
                    holder.append(&widgets::strong(
                        option.group.as_deref().unwrap_or(NO_GROUP),
                    ));
                }
                let weak = Weak::clone(&self.window);
                let name = option.name.clone();
                let control = OptionControl::new(shown, move |choice: Option<String>| {
                    changed(&weak, |state| {
                        choose_option(state, &name, choice.as_deref());
                    });
                });
                widgets::name(control.widget(), &format!("style-option-{}", option.name));
                let line = widgets::named_row(
                    option.label.as_deref().unwrap_or(&option.name),
                    control.widget(),
                );
                control.append_rest(&line);
                holder.append(&line);
                controls.push(control);
            }
        });
        self.controls.replace(controls);
        tracing::debug!("the options of a style can be set");
    }
}
