//! The bar along the top.
//!
//! The profile being edited, chosen from a list, the button that applies it
//! (Apply profile), and the menu that makes, renames, deletes and moves
//! profiles; at its far end, the box that has the picture outline the selected
//! output; and the row a profile's name is typed into.

use std::cell::Cell;
use std::rc::Weak;

use gtk::gio;
use gtk::prelude::*;
use vaht_settings_model::outputs::{CycleStep, NewSettings, Part};

use super::{OutputsWindow, changed};
use crate::appearance::SPACING_PIXELS;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Naming, Outputs, TabVariant, VariantNaming};
use crate::widgets::{self, Choice, ChoiceList, column, labeled_by, row};

/// How wide the field a name is typed in is, in characters.
const NAME_CHARACTERS: i32 = 24;

/// What is said of a profile for this computer that is not in use.
const NOT_IN_USE: &str = "Not in use: the picture shows the outputs as this profile sets them up. \
                          Changes are saved to the profile; your outputs stay as they are.";

/// The bar along the top.
#[derive(Debug)]
pub(super) struct TopBar {
    /// What holds it.
    root: gtk::Box,
    /// The profiles, to choose the one shown.
    profiles: ChoiceList<Option<String>>,
    /// Applies the profile shown.
    apply: gtk::Button,
    /// What the Profiles… menu does, each to offer or not.
    actions: ProfileActions,
    /// Whether the picture under it outlines the selected output.
    outlines: gtk::CheckButton,
    /// Says the profile shown is not in use.
    not_in_use: gtk::Label,
    /// Where the name of a profile, new or renamed, is typed.
    naming: NamingRow,
}

/// What the Profiles… menu does.
#[derive(Debug)]
struct ProfileActions {
    /// Makes a new profile of the outputs as they are.
    new: gio::SimpleAction,
    /// Renames the profile shown.
    rename: gio::SimpleAction,
    /// Deletes it, once asked.
    delete: gio::SimpleAction,
    /// Moves it earlier in the cycle.
    earlier: gio::SimpleAction,
    /// Moves it later.
    later: gio::SimpleAction,
}

impl TopBar {
    /// Returns the bar of `window`, whose menu's actions `gtk_window` holds.
    pub(super) fn new(window: &Weak<OutputsWindow>, gtk_window: &gtk::Window) -> Self {
        let root = column();
        let line = row();
        let name = widgets::label("Profile:");
        let weak = Weak::clone(window);
        let profiles = ChoiceList::with_headings(move |name: Option<String>| {
            changed(&weak, |state| state.choose_profile(name.as_deref()));
        });
        labeled_by(profiles.widget(), &name);
        let apply = gtk::Button::with_label("Apply profile");
        let weak = Weak::clone(window);
        apply.connect_clicked(move |_| changed(&weak, Outputs::apply_selected));
        let actions = ProfileActions::new(window, gtk_window);
        let menu = gtk::MenuButton::builder()
            .label("Profiles…")
            .menu_model(&ProfileActions::menu())
            .build();
        if let Some(popover) = menu.popover() {
            popover.connect_map(|popover| {
                widgets::say_when_drawn(popover, "the Profiles menu is open".to_owned());
            });
        }
        line.append(&name);
        line.append(profiles.widget());
        line.append(&apply);
        line.append(&menu);
        let outlines = gtk::CheckButton::builder()
            .label("Outline the selected output")
            .tooltip_text(
                "Draws a line around the selected output, outside its frame. Without it, the \
                 selected one is the one whose frame looks focused.",
            )
            .hexpand(true)
            .halign(gtk::Align::End)
            .margin_end(SPACING_PIXELS * 2)
            .build();
        let weak = Weak::clone(window);
        outlines.connect_toggled(move |outlines| {
            changed(&weak, |state| state.set_outlined(outlines.is_active()));
        });
        line.append(&outlines);
        let not_in_use = widgets::dim(NOT_IN_USE);
        let naming = NamingRow::new(window, Place::Top);
        root.append(&line);
        root.append(&not_in_use);
        root.append(naming.widget());
        Self {
            root,
            profiles,
            apply,
            actions,
            outlines,
            not_in_use,
            naming,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let listed = state.profile_choices();
        let has_others = !listed.elsewhere.is_empty();
        let choice = |name: Option<String>, heading: &str| Choice {
            title: state.profile_title(name.as_deref()),
            value: name,
            section: has_others.then(|| heading.to_owned()),
        };
        let here = listed.here.into_iter();
        let elsewhere = listed.elsewhere.into_iter().map(Some);
        let choices = here
            .map(|name| choice(name, "This computer"))
            .chain(elsewhere.map(|name| choice(name, "Other computers")))
            .collect();
        let selected = state.selected_name().map(str::to_owned);
        self.profiles.show(choices, &selected);
        self.apply.set_visible(selected.is_some());
        let can_apply = state.model().applicable().is_some();
        self.apply.set_sensitive(can_apply);
        let elsewhere = state.selected_for_others();
        self.apply.set_tooltip_text(Some(&match &elsewhere {
            _ if can_apply => "Sets the outputs up as the profile says".to_owned(),
            Some(computers) => format!(
                "It is for {computers}. Used on, in the Profile tab, can have it used here too."
            ),
            None => "It is in use already, or an output it needs is not connected".to_owned(),
        }));
        self.actions.show(state);
        self.outlines.set_active(state.model().outlines_selected());
        self.not_in_use.set_visible(!state.model().edits_live());
        self.not_in_use.set_label(&match elsewhere {
            Some(computers) => format!(
                "For {computers}, not this computer. Outputs dashed are not connected here; \
                 changes go to the profile alone."
            ),
            None => NOT_IN_USE.to_owned(),
        });
        self.naming.show(state);
    }
}

impl ProfileActions {
    /// The group the actions are in, as the menu names them.
    const GROUP: &'static str = "profiles";

    /// Returns the actions of `window`'s menu, put in `gtk_window`.
    fn new(window: &Weak<OutputsWindow>, gtk_window: &gtk::Window) -> Self {
        let group = gio::SimpleActionGroup::new();
        let action = |name: &str, done: Box<dyn Fn()>| {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| done());
            group.add_action(&action);
            action
        };
        let weak = Weak::clone(window);
        let new = action(
            "new",
            Box::new(move || changed(&weak, |state| state.start_new(NewSettings::Default))),
        );
        let weak = Weak::clone(window);
        let rename = action(
            "rename",
            Box::new(move || changed(&weak, Outputs::start_rename)),
        );
        let weak = Weak::clone(window);
        let delete = action(
            "delete",
            Box::new(move || {
                if let Some(window) = weak.upgrade() {
                    window.ask_to_delete();
                }
            }),
        );
        let weak = Weak::clone(window);
        let earlier = action(
            "earlier",
            Box::new(move || changed(&weak, |state| state.move_selected(CycleStep::Earlier))),
        );
        let weak = Weak::clone(window);
        let later = action(
            "later",
            Box::new(move || changed(&weak, |state| state.move_selected(CycleStep::Later))),
        );
        let weak = Weak::clone(window);
        action(
            "computers",
            Box::new(move || changed(&weak, Outputs::list_computers)),
        );
        gtk_window.insert_action_group(Self::GROUP, Some(&group));
        Self {
            new,
            rename,
            delete,
            earlier,
            later,
        }
    }

    /// Returns the menu of the actions.
    fn menu() -> gio::Menu {
        let menu = gio::Menu::new();
        let profiles = gio::Menu::new();
        let item = |menu: &gio::Menu, words: &str, action: &str| {
            menu.append(Some(words), Some(&format!("{}.{action}", Self::GROUP)));
        };
        item(&profiles, "New profile…", "new");
        item(&profiles, "Rename…", "rename");
        item(&profiles, "Delete…", "delete");
        let cycle = gio::Menu::new();
        item(&cycle, "Move earlier in the cycle", "earlier");
        item(&cycle, "Move later in the cycle", "later");
        menu.append_section(None, &profiles);
        menu.append_section(None, &cycle);
        let computers = gio::Menu::new();
        item(&computers, "Computers…", "computers");
        menu.append_section(None, &computers);
        menu
    }

    /// Offers what can be done in `state`.
    fn show(&self, state: &Outputs<VahtLink>) {
        let is_selected = state.selected_name().is_some();
        self.new.set_enabled(!state.is_pending());
        self.rename.set_enabled(is_selected);
        self.delete.set_enabled(is_selected);
        self.earlier.set_enabled(state.can_move(CycleStep::Earlier));
        self.later.set_enabled(state.can_move(CycleStep::Later));
    }
}

/// Where a row a name is typed into is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// In the bar along the top: renaming, or a new profile of default
    /// settings.
    Top,
    /// In the bar along the bottom: a new profile of the outputs shown with
    /// their settings.
    Bottom,
    /// In the list of computers: another name for one.
    Computers,
    /// Under the list of outputs of this part's tab: a new variant for one.
    VariantList(Part),
    /// Where this part's tab edits a variant: another name for it, or a new one's
    /// that a change makes.
    VariantEditor(Part),
}

impl Place {
    /// Returns where the name of `naming` is typed.
    fn of_variant<Name: TabVariant>(naming: &VariantNaming<Name>) -> Self {
        match naming {
            VariantNaming::New(new) if new.change.is_none() && new.scope.is_some() => {
                Self::VariantList(Name::PART)
            }
            VariantNaming::New(_) | VariantNaming::Rename(_) => Self::VariantEditor(Name::PART),
        }
    }
}

/// Returns what the name of `naming` is for, and what the button that gives it
/// says.
fn variant_words<Name: TabVariant>(
    state: &Outputs<VahtLink>,
    naming: &VariantNaming<Name>,
) -> (String, &'static str) {
    let new = match naming {
        VariantNaming::New(new) => new,
        VariantNaming::Rename(_) => return ("New name".to_owned(), "OK"),
    };
    let parent = new.parent.title(state);
    let words = match &new.scope {
        _ if new.change.is_some() => format!("Name of a new variant of {parent} with this change"),
        Some(scope) => format!(
            "Name of a new variant of {parent} for {}",
            state.listed_title(scope, Name::choices(&Name::shown_in(state.model())))
        ),
        None => format!("Name of a new variant of {parent}"),
    };
    (words, "Make")
}

/// The row a name is typed into, a profile's or a variant's, with the buttons
/// that give it or put it away.
#[derive(Debug)]
pub(super) struct NamingRow {
    /// What holds it.
    root: gtk::Box,
    /// What the name is for.
    words: gtk::Label,
    /// Where it is typed.
    field: gtk::Entry,
    /// Gives the name.
    give: gtk::Button,
    /// Says whose the name is, if another profile has it.
    taken: gtk::Label,
    /// Where the row is.
    place: Place,
    /// Whether it was shown, so the field takes the focus when it shows.
    was_shown: Cell<bool>,
}

impl NamingRow {
    /// Returns the row of `window`, at `place`.
    pub(super) fn new(window: &Weak<OutputsWindow>, place: Place) -> Self {
        let root = row();
        let words = widgets::label("");
        let field = widgets::entry("", NAME_CHARACTERS);
        labeled_by(&field, &words);
        let weak = Weak::clone(window);
        field.connect_changed(move |field| {
            let typed = field.text().to_string();
            changed(&weak, |state| state.type_name(&typed));
        });
        let weak = Weak::clone(window);
        field.connect_activate(move |_| changed(&weak, Outputs::finish_naming));
        let keys = gtk::EventControllerKey::new();
        let weak = Weak::clone(window);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                changed(&weak, Outputs::cancel_naming);
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
        field.add_controller(keys);
        let give = gtk::Button::with_label("Save");
        let weak = Weak::clone(window);
        give.connect_clicked(move |_| changed(&weak, Outputs::finish_naming));
        let cancel = gtk::Button::with_label("Cancel");
        let weak = Weak::clone(window);
        cancel.connect_clicked(move |_| changed(&weak, Outputs::cancel_naming));
        let line = row();
        line.append(&field);
        line.append(&give);
        line.append(&cancel);
        root.append(&words);
        root.append(&line);
        let taken = widgets::dim("");
        line.append(&taken);
        root.set_visible(false);
        Self {
            root,
            words,
            field,
            give,
            taken,
            place,
            was_shown: Cell::new(false),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the name being typed in `state`, if it is typed here.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let naming = state.naming().filter(|naming| {
            let place = match naming {
                Naming::New(_, NewSettings::Shown) => Place::Bottom,
                Naming::New(_, NewSettings::Default) | Naming::Rename(_) => Place::Top,
                Naming::Computer(..) => Place::Computers,
                Naming::StyleVariant(naming, _) => Place::of_variant(naming),
                Naming::InterfaceVariant(naming, _) => Place::of_variant(naming),
            };
            place == self.place
        });
        self.root.set_visible(naming.is_some());
        let Some(naming) = naming else {
            self.was_shown.set(false);
            return;
        };
        let (words, give) = match naming {
            Naming::New(..) => ("Name of the new profile".to_owned(), "Save"),
            Naming::Rename(_) => ("New name".to_owned(), "OK"),
            Naming::Computer(from, _) if state.model().computer().name() == Some(from) => (
                format!("New name of {from}, this computer, which has it as its alias then"),
                "OK",
            ),
            Naming::Computer(from, _) => (format!("New name of {from}"), "OK"),
            Naming::StyleVariant(naming, _) => variant_words(state, naming),
            Naming::InterfaceVariant(naming, _) => variant_words(state, naming),
        };
        self.words.set_label(&words);
        self.give.set_label(give);
        self.give.set_sensitive(state.can_name());
        widgets::show_words(&self.taken, state.whose_name().as_deref());
        widgets::set_text(&self.field, naming.name());
        if !self.was_shown.replace(true) {
            self.field.grab_focus();
            widgets::say_when_drawn(&self.field, "a name is asked for".to_owned());
        }
    }
}
