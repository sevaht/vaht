//! What the Style and Interface tabs show alike of the variant being edited.
//!
//! Which one, what uses it, its name and its parent, and the buttons that make
//! another, rename or delete it, and have it absorb its parent. It starts with
//! the one the selected output shows.

use std::cell::Cell;
use std::rc::Weak;

use gtk::prelude::*;

use super::own_mark::OwnMark;
use super::top_bar::{NamingRow, Place};
use super::{OutputsWindow, changed};
use crate::editing::{Question, bar};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Asked, Outputs, TabVariant};
use crate::widgets::{self, Choice, ChoiceList, column, row};

/// Why a variant cannot be renamed or deleted yet.
const SAVE_FIRST: &str = "To rename or delete it while it is in use, save or revert what is \
                          changed first.";

/// What a tab says of its kind of variant.
#[derive(Debug, Clone, Copy)]
pub(super) struct HeadWords {
    /// The heading.
    pub(super) heading: &'static str,
    /// What a built-in one is, and that it is not changed.
    pub(super) built_in: &'static str,
    /// What the list's widget is named.
    pub(super) name: &'static str,
}

/// The variant being edited, and what is done with it whole.
#[derive(Debug)]
pub(super) struct VariantHead<Name> {
    /// What holds it, and all that is added below it.
    root: gtk::Box,
    /// What it says.
    words: HeadWords,
    /// Which is edited.
    variant: ChoiceList<Name>,
    /// What uses it, and that a built-in one is not changed.
    uses: gtk::Label,
    /// What only one with a name has: another name, deletion, a parent.
    named_only: NamedOnly<Name>,
    /// Where a name is typed.
    naming: NamingRow,
    /// Where what it has is, a row for each.
    grid: gtk::Grid,
    /// The next row there.
    next_row: Cell<i32>,
    /// The names beside which everything set is, all as wide.
    names: gtk::SizeGroup,
}

/// What can be done with a variant that has a name, and not with a built-in one.
#[derive(Debug)]
struct NamedOnly<Name> {
    /// Asks for another name.
    rename: gtk::Button,
    /// Deletes it, once asked.
    delete: gtk::Button,
    /// What names the list of what can be its parent.
    parent_name: gtk::Label,
    /// The list, and the button beside it.
    parent_line: gtk::Box,
    /// The list.
    parent: ChoiceList<Name>,
    /// Has it absorb its parent, once asked.
    absorb: gtk::Button,
}

impl<Name: TabVariant> VariantHead<Name> {
    /// Returns that of `window`, which says `words`.
    pub(super) fn new(window: &Weak<OutputsWindow>, words: HeadWords) -> Self {
        let root = column();
        root.append(&widgets::section(words.heading));
        let grid = widgets::grid();
        let weak = Weak::clone(window);
        let variant = ChoiceList::new(move |variant: Name| {
            changed(&weak, |state| state.edit_variant(variant));
        });
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let name = widgets::label("Variant");
        names.add_widget(&name);
        widgets::labeled_by(variant.widget(), &name);
        widgets::name(variant.widget(), words.name);
        let named_only = NamedOnly::new(window);
        let line = row();
        line.append(variant.widget());
        let new = gtk::Button::builder()
            .label("New variant…")
            .tooltip_text("Makes another, which has all it does not say itself from this one")
            .build();
        let weak = Weak::clone(window);
        new.connect_clicked(move |_| changed(&weak, Outputs::start_child_of_edited::<Name>));
        line.append(&new);
        line.append(&named_only.rename);
        line.append(&named_only.delete);
        grid.attach(&name, 0, 0, 1, 1);
        grid.attach(&line, 1, 0, 2, 1);
        grid.attach(&named_only.parent_name, 0, 1, 1, 1);
        grid.attach(&named_only.parent_line, 1, 1, 2, 1);
        let naming = NamingRow::new(window, Place::VariantEditor(Name::PART));
        let uses = widgets::dim("");
        root.append(&uses);
        root.append(&grid);
        root.append(naming.widget());
        Self {
            root,
            words,
            variant,
            uses,
            named_only,
            naming,
            grid,
            next_row: Cell::new(2),
            names,
        }
    }

    /// Returns what holds it, to place in a window and to add to.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns the names beside which everything set is, all as wide.
    pub(super) const fn names(&self) -> &gtk::SizeGroup {
        &self.names
    }

    /// Adds `control`, which `mark` names, below the parent.
    pub(super) fn add(
        &self,
        mark: &OwnMark,
        control: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>),
    ) {
        let at = self.next_row.replace(self.next_row.get() + 1);
        mark.place(&self.grid, at, control, control);
        self.names.add_widget(mark.name());
    }

    /// Shows the variant `state` edits.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let edited: Name = state.edited_variant();
        let variants = Name::all(state)
            .into_iter()
            .map(|variant| {
                let title = variant.title(state);
                Choice::of(variant, title)
            })
            .collect();
        self.variant.show(variants, &edited);
        let of_a_change = if edited.given_name().is_none() {
            self.words.built_in
        } else {
            "A change shows wherever it is used, in every profile."
        };
        let uses = state.uses_of_edited::<Name>();
        let can_rewrite = state.can_rewrite_variant(&uses);
        let mut says = format!("{} {of_a_change}", uses.sentence());
        if !can_rewrite && edited.given_name().is_some() {
            says = format!("{says} {SAVE_FIRST}");
        }
        self.uses.set_label(&says);
        self.named_only.show(state, &edited, can_rewrite);
        self.naming.show(state);
    }
}

impl<Name: TabVariant> NamedOnly<Name> {
    /// Returns those of `window`.
    fn new(window: &Weak<OutputsWindow>) -> Self {
        let rename = gtk::Button::with_label("Rename…");
        let weak = Weak::clone(window);
        rename.connect_clicked(move |_| changed(&weak, Outputs::start_rename_variant::<Name>));
        let delete = gtk::Button::with_label("Delete…");
        let weak = Weak::clone(window);
        delete.connect_clicked(move |_| Self::ask_to_delete(&weak));
        let weak = Weak::clone(window);
        let parent = ChoiceList::new(move |parent: Name| {
            changed(&weak, |state| {
                state.change_variant::<Name>(Name::having_parent(parent));
            });
        });
        parent
            .widget()
            .set_tooltip_text(Some("It has all it does not say itself from this one"));
        let absorb = gtk::Button::builder()
            .label("Absorb parent…")
            .tooltip_text(
                "Makes what comes from the parent this one's own, and the parent's parent its \
                 parent",
            )
            .build();
        let weak = Weak::clone(window);
        absorb.connect_clicked(move |_| Self::ask_to_absorb(&weak));
        let parent_line = row();
        parent_line.append(parent.widget());
        parent_line.append(&absorb);
        let parent_name = widgets::label("Parent");
        widgets::labeled_by(parent.widget(), &parent_name);
        Self {
            rename,
            delete,
            parent_name,
            parent_line,
            parent,
            absorb,
        }
    }

    /// Asks whether to delete the variant edited in `window`, and does.
    fn ask_to_delete(window: &Weak<OutputsWindow>) {
        let Some(open) = window.upgrade() else {
            return;
        };
        let (variant, uses, asked) = {
            let state = open.state.borrow();
            let uses = state.uses_of_edited::<Name>();
            let asked = state.deletion_asked::<Name>(&uses);
            (state.edited_variant::<Name>(), uses, asked)
        };
        ask(window, &asked, ["Delete", "Keep it"], move |state| {
            state.delete_variant(&variant, &uses);
        });
    }

    /// Asks whether the variant edited in `window` is to absorb its parent, and
    /// has it do so.
    fn ask_to_absorb(window: &Weak<OutputsWindow>) {
        let Some(open) = window.upgrade() else {
            return;
        };
        let asked = open.state.borrow().absorbing_asked::<Name>();
        if let Some(asked) = asked {
            ask(
                window,
                &asked,
                ["Absorb", "Cancel"],
                Outputs::absorb_parent::<Name>,
            );
        }
    }

    /// Shows what can be done with `edited` in `state`: another name and
    /// deletion too if `can_rewrite`.
    fn show(&self, state: &Outputs<VahtLink>, edited: &Name, can_rewrite: bool) {
        let has_name = edited.given_name().is_some();
        for (button, says) in [
            (
                &self.rename,
                "Gives it another name, here and in every profile",
            ),
            (
                &self.delete,
                "Takes it out of settings.toml; what shows it shows its parent instead",
            ),
        ] {
            button.set_visible(has_name);
            button.set_sensitive(can_rewrite);
            button.set_tooltip_text(Some(if can_rewrite { says } else { SAVE_FIRST }));
        }
        self.parent_name.set_visible(has_name);
        self.parent_line.set_visible(has_name);
        self.absorb
            .set_visible(state.absorbing_asked::<Name>().is_some());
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

/// Asks the person `asked` over `window`, with buttons that say `yes` and `no`,
/// and does `act` if they say yes.
fn ask(
    window: &Weak<OutputsWindow>,
    asked: &Asked,
    [yes, no]: [&str; 2],
    act: impl Fn(&mut Outputs<VahtLink>) + 'static,
) {
    let Some(open) = window.upgrade() else {
        return;
    };
    let weak = Weak::clone(window);
    bar::confirm(
        &open.window,
        &Question {
            headline: &asked.headline,
            consequence: &asked.consequence,
            yes,
            no,
        },
        move |is_meant| {
            if is_meant {
                changed(&weak, &act);
            }
        },
    );
}
