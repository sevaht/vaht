//! A list whose items are put in order: one is chosen, and buttons that stay
//! where they are move it up or down or take it away.
//!
//! The buttons come first, above the items, so they do not move as the list
//! changes: clicking Move up again moves the same item again. Alt+Up and
//! Alt+Down move it from the keyboard.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;

use crate::widgets::{self, column, row};

/// What is told when the person moves an item from one place to another.
type Moved = Box<dyn Fn(usize, usize)>;

/// What is told when the person takes the item at a place away.
type Removed = Box<dyn Fn(usize)>;

/// A list whose items are put in order.
pub(crate) struct OrderedList {
    /// What holds the buttons and the items.
    root: gtk::Box,
    /// Moves the chosen item up.
    up: gtk::Button,
    /// Moves the chosen item down.
    down: gtk::Button,
    /// Takes the chosen item away.
    remove: gtk::Button,
    /// The items, each after the box that chooses it.
    items: gtk::Box,
    /// The boxes that choose an item, one for each.
    choosers: RefCell<Vec<gtk::CheckButton>>,
    /// Which item is chosen, if one is.
    chosen: Cell<Option<usize>>,
    /// What is told of a move.
    moved: Moved,
    /// What is told of a removal.
    removed: Removed,
    /// Whether it has had items yet: the first ones are not just added.
    is_filled: Cell<bool>,
    /// Itself, for the boxes it makes.
    me: Weak<Self>,
}

impl std::fmt::Debug for OrderedList {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OrderedList")
            .field("chosen", &self.chosen)
            .finish_non_exhaustive()
    }
}

impl OrderedList {
    /// Returns an empty list, whose buttons follow `add`, the caller's way to
    /// add an item at the end; it tells `moved` the place an item moves from
    /// and to, and `removed` the place of one taken away.
    pub(crate) fn new(
        add: &impl IsA<gtk::Widget>,
        moved: impl Fn(usize, usize) + 'static,
        removed: impl Fn(usize) + 'static,
    ) -> Rc<Self> {
        let root = column();
        let bar = row();
        let up = gtk::Button::with_label("Move up");
        let down = gtk::Button::with_label("Move down");
        let remove = gtk::Button::with_label("Remove");
        bar.append(add);
        bar.append(&up);
        bar.append(&down);
        bar.append(&remove);
        let items = column();
        root.append(&bar);
        root.append(&items);
        let list = Rc::new_cyclic(|me| Self {
            root,
            up,
            down,
            remove,
            items,
            choosers: RefCell::default(),
            chosen: Cell::new(None),
            moved: Box::new(moved),
            removed: Box::new(removed),
            is_filled: Cell::new(false),
            me: Weak::clone(me),
        });
        list.connect();
        list.show_chosen();
        list
    }

    /// Has the buttons and keys act on the chosen item.
    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.up.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                list.move_by(-1);
            }
        });
        let weak = Rc::downgrade(self);
        self.down.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                list.move_by(1);
            }
        });
        let weak = Rc::downgrade(self);
        self.remove.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                list.remove_chosen();
            }
        });
        let keys = gtk::ShortcutController::new();
        for (trigger, by) in [("<Alt>Up", -1), ("<Alt>Down", 1)] {
            let weak = Rc::downgrade(self);
            keys.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(trigger),
                Some(gtk::CallbackAction::new(move |_, _| {
                    if weak.upgrade().is_some_and(|list| list.move_by(by)) {
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                })),
            ));
        }
        self.items.add_controller(keys);
    }

    /// Returns what holds it, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns whether it has had items yet.
    pub(crate) fn is_filled(&self) -> bool {
        self.is_filled.get()
    }

    /// Makes the list's items `items` anew, in order. One more than before
    /// is one just added, and is chosen. A field [`named`](widgets::name)
    /// that had the focus keeps it, as [`widgets::rebuild`] says.
    pub(crate) fn set_items(&self, items: &[gtk::Widget]) {
        let before = self.choosers.borrow().len();
        let mut choosers: Vec<gtk::CheckButton> = Vec::new();
        widgets::rebuild(&self.items, |holder| {
            for (at, item) in items.iter().enumerate() {
                let line = row();
                let chooser = gtk::CheckButton::new();
                // On the line of the item's first text, which a line of
                // several widgets or lines also has.
                chooser.set_valign(gtk::Align::BaselineCenter);
                item.set_valign(gtk::Align::BaselineCenter);
                chooser.set_tooltip_text(Some("Choose it, to move or remove it"));
                chooser.update_property(&[gtk::accessible::Property::Label(&format!(
                    "Item {}",
                    at + 1
                ))]);
                if let Some(first) = choosers.first() {
                    chooser.set_group(Some(first));
                }
                let me = Weak::clone(&self.me);
                chooser.connect_toggled(move |chooser| {
                    if chooser.is_active()
                        && let Some(list) = me.upgrade()
                    {
                        list.chosen.set(Some(at));
                        list.show_chosen();
                    }
                });
                line.append(&chooser);
                line.append(item);
                holder.append(&line);
                choosers.push(chooser);
            }
        });
        self.choosers.replace(choosers);
        if self.is_filled.replace(true) && items.len() == before + 1 {
            self.chosen.set(items.len().checked_sub(1));
        }
        self.show_chosen();
    }

    /// Moves the chosen item `by` places, if it can go there, and returns
    /// whether it did.
    fn move_by(&self, by: isize) -> bool {
        let count = self.choosers.borrow().len();
        let Some(from) = self.chosen.get() else {
            return false;
        };
        let Some(to) = from.checked_add_signed(by).filter(|to| *to < count) else {
            return false;
        };
        self.chosen.set(Some(to));
        (self.moved)(from, to);
        self.show_chosen();
        true
    }

    /// Takes the chosen item away; the one after it is chosen then, or else
    /// the one before.
    fn remove_chosen(&self) {
        let count = self.choosers.borrow().len();
        let Some(at) = self.chosen.get().filter(|at| *at < count) else {
            return;
        };
        self.chosen.set(if at + 1 < count {
            Some(at)
        } else {
            at.checked_sub(1)
        });
        (self.removed)(at);
        self.show_chosen();
    }

    /// Ticks the chosen item's box, and offers the buttons it can use.
    fn show_chosen(&self) {
        let choosers = self.choosers.borrow();
        let count = choosers.len();
        let chosen = self.chosen.get().filter(|at| *at < count);
        self.chosen.set(chosen);
        for (at, chooser) in choosers.iter().enumerate() {
            let is_chosen = chosen == Some(at);
            if chooser.is_active() != is_chosen {
                chooser.set_active(is_chosen);
            }
        }
        self.up.set_sensitive(chosen.is_some_and(|at| at > 0));
        self.down
            .set_sensitive(chosen.is_some_and(|at| at + 1 < count));
        self.remove.set_sensitive(chosen.is_some());
    }
}
