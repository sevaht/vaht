//! What a column of the Style tab does with style variants: saves what it shows
//! as one, updates or renames the one it starts from, and deletes any of its
//! style's.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::gio;
use gtk::prelude::*;
use vaht_ipc::StyleBase;

use super::OutputsWindow;
use super::scoped::{Side, changed_in};
use super::top_bar::{NamingRow, Place};
use crate::editing::{Question, bar};
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{column, row};

/// Why a variant cannot be renamed or deleted yet.
const SAVE_FIRST: &str = "Save or revert what is changed first: this is written at once";

/// The buttons for style variants, and the row one's name is typed into.
#[derive(Debug)]
pub(super) struct StyleVariantButtons {
    /// What holds them.
    root: gtk::Box,
    /// Which column they are of.
    side: Side,
    /// Has the variant take what the scope says beside it.
    update: gtk::Button,
    /// Asks for another name.
    rename: gtk::Button,
    /// Lists the variants of the style, to delete one, once asked.
    delete: gtk::MenuButton,
    /// Those it lists.
    listed: RefCell<Vec<StyleBase>>,
    /// Where a name is typed.
    naming: NamingRow,
}

impl StyleVariantButtons {
    /// The group the action is in, as the menu names it.
    const GROUP: &'static str = "style-variants";

    /// The action that deletes the variant the menu names.
    const DELETE: &'static str = "delete";

    /// Returns those of the column on `side` of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>, side: Side) -> Self {
        let root = column();
        let line = row();
        let button = |label: &str, clicked: fn(&Weak<OutputsWindow>, Side)| {
            let button = gtk::Button::with_label(label);
            let weak = Weak::clone(window);
            button.connect_clicked(move |_| clicked(&weak, side));
            line.append(&button);
            button
        };
        let save = button("Save as variant…", |window, side| {
            changed_in(window, side, Outputs::start_new_style_variant);
        });
        save.set_tooltip_text(Some(
            "Gives this style and its options a name, for other outputs, workspaces and profiles \
             to start from",
        ));
        let update = button("", |window, side| {
            changed_in(window, side, Outputs::update_style_variant);
        });
        let rename = button("Rename…", |window, side| {
            changed_in(window, side, Outputs::start_rename_style_variant);
        });
        let delete = gtk::MenuButton::builder().label("Delete…").build();
        line.append(&delete);
        let action = gio::SimpleAction::new(
            Self::DELETE,
            Some(&<(String, String)>::static_variant_type()),
        );
        let weak = Weak::clone(window);
        action.connect_activate(move |_, chosen| {
            if let Some((style, name)) =
                chosen.and_then(gtk::glib::Variant::get::<(String, String)>)
            {
                Self::ask_to_delete(&weak, side, StyleBase::variant(&style, &name));
            }
        });
        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&action);
        root.insert_action_group(Self::GROUP, Some(&actions));
        let naming = NamingRow::new(window, Place::Column(side));
        root.append(&line);
        root.append(naming.widget());
        Self {
            root,
            side,
            update,
            rename,
            delete,
            listed: RefCell::default(),
            naming,
        }
    }

    /// Returns what holds them, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Asks whether to delete the variant `base`, and does.
    fn ask_to_delete(window: &Weak<OutputsWindow>, side: Side, base: StyleBase) {
        let Some(open) = window.upgrade() else {
            return;
        };
        let weak = Weak::clone(window);
        bar::confirm(
            &open.window,
            &Question {
                headline: &format!("Delete the style variant {base}?"),
                consequence: "It is taken out of settings.toml now; there is no undoing it. What \
                              starts from it must start from another first.",
                yes: "Delete",
                no: "Keep it",
            },
            move |is_meant| {
                if is_meant {
                    changed_in(&weak, side, |state, _| {
                        state.delete_style_variant(base.clone());
                    });
                }
            },
        );
    }

    /// Has the menu list `variants`, to delete one.
    fn list(&self, variants: Vec<StyleBase>) {
        if *self.listed.borrow() == variants {
            return;
        }
        let menu = gio::Menu::new();
        for StyleBase {
            style,
            style_variant,
        } in &variants
        {
            let Some(name) = style_variant else {
                continue;
            };
            let item = gio::MenuItem::new(Some(name), None);
            item.set_action_and_target_value(
                Some(&format!("{}.{}", Self::GROUP, Self::DELETE)),
                Some(&(style, name).to_variant()),
            );
            menu.append_item(&item);
        }
        self.delete.set_menu_model(Some(&menu));
        self.listed.replace(variants);
    }

    /// Shows what can be done in `state`.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let Some(scope) = self.side.scope(state) else {
            return;
        };
        let variant = state
            .style_variant_shown(&scope)
            .and_then(|base| base.style_variant);
        self.update
            .set_visible(state.can_update_style_variant(&scope));
        if let Some(name) = &variant {
            self.update.set_label(&format!("Update \"{name}\""));
            self.update.set_tooltip_text(Some(&format!(
                "Has \"{name}\" take what is chosen here, for all that starts from it"
            )));
        }
        let can_edit = state.can_edit_style_variants();
        let hint = |hint| Some(if can_edit { hint } else { SAVE_FIRST });
        self.rename.set_visible(variant.is_some());
        self.rename.set_sensitive(can_edit);
        self.rename
            .set_tooltip_text(hint("Gives it another name, here and in every profile"));
        let variants = state.style_variants_of(&scope);
        self.delete.set_visible(!variants.is_empty());
        self.delete.set_sensitive(can_edit);
        self.delete
            .set_tooltip_text(hint("Deletes a variant that nothing starts from"));
        self.list(variants);
        self.naming.show(state);
    }
}
