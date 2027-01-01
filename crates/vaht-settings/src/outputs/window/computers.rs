//! The window that lists the computers the profiles are for.
//!
//! It says what this one is called, and changes that; and has each computer
//! renamed or removed, those there are no more too.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use gtk::{gio, glib};
use vaht_ipc::{ComputerName, KnownComputer, ThisComputer};

use super::prompts::asking;
use super::top_bar::{NamingRow, Place};
use super::{OutputsWindow, changed};
use crate::editing::{Question, bar};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, computer_title};
use crate::widgets::{self, column, labeled_by, row, set_margins};

/// How wide the field of this computer's name is, in characters.
const NAME_CHARACTERS: i32 = 24;

/// How wide the notes are at most, in characters, before they wrap.
const NOTE_CHARACTERS: i32 = 64;

/// What the list says of itself.
const ABOUT: &str = "One configuration can serve several computers: a profile's Used on, in the \
                     Profile tab, says which it is for.";

/// Why a computer cannot be renamed or removed yet.
const SAVE_FIRST: &str = "To rename or remove a computer, save or revert what is changed first.";

/// The group of the action that calls this computer a name the profiles have.
const ACTIONS: &str = "computers";

/// What the list of computers was made of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    /// The computers.
    computers: Vec<KnownComputer>,
    /// Whether they could be renamed and removed.
    can_rewrite: bool,
}

/// The window that lists the computers.
#[derive(Debug)]
pub(super) struct ComputersList {
    /// The small window it is.
    window: gtk::Window,
    /// What this computer is called.
    name: gtk::Entry,
    /// Calls it what is typed.
    call: gtk::Button,
    /// Calls it a name the profiles have.
    known: gtk::MenuButton,
    /// Takes its alias away.
    by_host_name: gtk::Button,
    /// Where its name is from.
    named_by: gtk::Label,
    /// The computers.
    grid: gtk::Grid,
    /// What the grid was made of.
    shown: RefCell<Option<Listed>>,
    /// Says why none can be renamed or removed.
    save_first: gtk::Label,
    /// Where another name is typed.
    naming: NamingRow,
    /// What went wrong last.
    problem: gtk::Label,
    /// The Output settings window.
    of: Weak<OutputsWindow>,
}

impl ComputersList {
    /// Returns the list of `window`, over `parent`.
    pub(super) fn new(window: &Weak<OutputsWindow>, parent: &gtk::Window) -> Self {
        let weak = Weak::clone(window);
        let listing = asking(parent, "Computers", move || {
            changed(&weak, Outputs::put_computers_away);
        });
        let root = column();
        set_margins(&root);
        let title = widgets::label("This computer is called");
        let name = widgets::entry("", NAME_CHARACTERS);
        labeled_by(&name, &title);
        let weak = Weak::clone(window);
        name.connect_changed(move |name| {
            let typed = name.text().to_string();
            changed(&weak, |state| state.type_computer(&typed));
        });
        let weak = Weak::clone(window);
        name.connect_activate(move |_| changed(&weak, Outputs::call_as_typed));
        let call = gtk::Button::with_label("Set");
        let weak = Weak::clone(window);
        call.connect_clicked(move |_| changed(&weak, Outputs::call_as_typed));
        let known = gtk::MenuButton::builder()
            .label("Use a name listed")
            .tooltip_text("For a computer set up anew, or whose host name changed")
            .build();
        let by_host_name = gtk::Button::with_label("Use the host name");
        let weak = Weak::clone(window);
        by_host_name.connect_clicked(move |_| changed(&weak, Outputs::call_by_host_name));
        let line = row();
        line.append(&title);
        line.append(&name);
        line.append(&call);
        line.append(&known);
        line.append(&by_host_name);
        let note = |words: &str| {
            let note = widgets::dim(words);
            note.set_max_width_chars(NOTE_CHARACTERS);
            note
        };
        let named_by = note("");
        let grid = widgets::grid();
        let save_first = note(SAVE_FIRST);
        let naming = NamingRow::new(window, Place::Computers);
        let problem = widgets::problem("");
        root.append(&line);
        root.append(&named_by);
        root.append(&widgets::section("Computers the profiles are for"));
        root.append(&note(ABOUT));
        root.append(&grid);
        root.append(&save_first);
        root.append(naming.widget());
        root.append(&problem);
        listing.set_child(Some(&root));
        listing.insert_action_group(ACTIONS, Some(&Self::actions(window)));
        Self {
            window: listing,
            name,
            call,
            known,
            by_host_name,
            named_by,
            grid,
            shown: RefCell::default(),
            save_first,
            naming,
            problem,
            of: Weak::clone(window),
        }
    }

    /// Returns what the menu of names listed does in `window`.
    fn actions(window: &Weak<OutputsWindow>) -> gio::SimpleActionGroup {
        let group = gio::SimpleActionGroup::new();
        let call = gio::SimpleAction::new("call", Some(glib::VariantTy::STRING));
        let weak = Weak::clone(window);
        call.connect_activate(move |_, name| {
            let name = name.and_then(glib::Variant::str).map(str::parse);
            if let Some(Ok(name)) = name {
                changed(&weak, |state| state.call_this_computer(name));
            }
        });
        group.add_action(&call);
        group
    }

    /// Returns the small window it is.
    pub(super) const fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Shows the computers while `state` lists them.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        if !state.lists_computers() {
            self.window.set_visible(false);
            return;
        }
        widgets::set_text(&self.name, &state.typed_computer());
        self.call.set_sensitive(state.alias_typed().is_some());
        let this = state.model().computer();
        self.by_host_name
            .set_visible(!matches!(this, ThisComputer::HostName { .. }));
        self.named_by.set_label(&match this {
            ThisComputer::Alias { .. } => "That is its alias, kept on this computer only, out of \
                                           the configuration. A new name counts from the next \
                                           time a profile is chosen."
                .to_owned(),
            ThisComputer::HostName { .. } => "That is its host name. Another name set here is \
                                              kept on this computer only, out of the \
                                              configuration."
                .to_owned(),
            ThisComputer::Nothing { reason } => {
                format!("It has no name: {reason}. Only profiles for any computer are used on it.")
            }
        });
        self.show_computers(state);
        self.save_first.set_visible(!state.can_rewrite_computers());
        self.naming.show(state);
        widgets::show_words(&self.problem, state.problem());
        if !self.window.is_visible() {
            self.window.present();
            self.name.grab_focus();
        }
    }

    /// Lists the computers `state` knows, anew if they changed.
    fn show_computers(&self, state: &Outputs<VahtLink>) {
        let now = Listed {
            computers: state.model().known_computers(),
            can_rewrite: state.can_rewrite_computers(),
        };
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        let names = gio::Menu::new();
        for (at, computer) in (0..).zip(&now.computers) {
            self.add(at, computer, now.can_rewrite);
            if !computer.is_this {
                let item = gio::MenuItem::new(Some(computer.name.as_str()), None);
                item.set_action_and_target_value(
                    Some(&format!("{ACTIONS}.call")),
                    Some(&computer.name.as_str().to_variant()),
                );
                names.append_item(&item);
            }
        }
        self.known.set_visible(names.n_items() > 0);
        self.known.set_menu_model(Some(&names));
        self.shown.replace(Some(now));
    }

    /// Lists `computer` in the grid's row `at`, to rename and remove if
    /// `can_rewrite`.
    fn add(&self, at: i32, computer: &KnownComputer, can_rewrite: bool) {
        let title = if computer.is_this {
            widgets::strong(&computer_title(computer))
        } else {
            widgets::label(&computer_title(computer))
        };
        self.grid.attach(&title, 0, at, 1, 1);
        let own = (!computer.own_profiles.is_empty()).then(|| computer.own_profiles.join(", "));
        let shared = (!computer.shared_profiles.is_empty())
            .then(|| format!("shared: {}", computer.shared_profiles.join(", ")));
        let profiles: Vec<String> = own.into_iter().chain(shared).collect();
        let is_named = !profiles.is_empty();
        let says = if is_named {
            profiles.join("; ")
        } else {
            "no profile is only for it".to_owned()
        };
        let says = widgets::dim(&says);
        says.set_hexpand(true);
        self.grid.attach(&says, 1, at, 1, 1);
        if !is_named {
            return;
        }
        let rename = gtk::Button::with_label("Rename…");
        rename.set_tooltip_text(Some("Gives it another name in every profile"));
        let weak = Weak::clone(&self.of);
        let name = computer.name.clone();
        rename.connect_clicked(move |_| changed(&weak, |state| state.start_rename_computer(&name)));
        let remove = gtk::Button::with_label("Remove…");
        remove.set_tooltip_text(Some(
            "Deletes the profiles only for it, and takes it out of the others",
        ));
        let weak = Weak::clone(&self.of);
        let listing = self.window.clone();
        let computer = computer.clone();
        remove.connect_clicked(move |_| Self::ask_to_remove(&weak, &listing, &computer));
        for (column, button) in [(2, &rename), (3, &remove)] {
            button.set_sensitive(can_rewrite);
            self.grid.attach(button, column, at, 1, 1);
        }
    }

    /// Asks over `listing` whether to remove `computer`, and has `window` do so.
    fn ask_to_remove(
        window: &Weak<OutputsWindow>,
        listing: &gtk::Window,
        computer: &KnownComputer,
    ) {
        let asked = Outputs::<VahtLink>::removal_asked(computer);
        let weak = Weak::clone(window);
        let name: ComputerName = computer.name.clone();
        bar::confirm(
            listing,
            &Question {
                headline: &asked.headline,
                consequence: &asked.consequence,
                yes: "Remove",
                no: "Keep it",
            },
            move |is_meant| {
                if is_meant {
                    changed(&weak, |state| state.remove_computer(name));
                }
            },
        );
    }
}
