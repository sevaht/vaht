//! Importing a Fluxbox menu file, in GTK.
//!
//! [`ImportPage`] stands in place of a menu's fields: the file and the name
//! asked for, what vaht says importing would add, and the button that adds
//! it.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::gio;
use gtk::prelude::*;
use vaht_ipc::MenuImportPreview;

use super::state::{Importing, Menus};
use super::window::{MenusWindow, changed};
use crate::widgets::{column, dim, entry, grid, label, labelled_by, problem, row, strong};

/// How wide the field for the file is, in characters.
const FILE_CHARACTERS: i32 = 44;

/// How wide the field for the name is, in characters.
const NAME_CHARACTERS: i32 = 20;

/// The import, in place of a menu's fields.
#[derive(Debug)]
pub(super) struct ImportPage {
    /// What holds it.
    root: gtk::Box,
    /// Which import it is for.
    number: u64,
    /// The file.
    file: gtk::Entry,
    /// What the top menu is to be called.
    name: gtk::Entry,
    /// Asks what importing would add.
    preview: gtk::Button,
    /// What importing would add, or why the file cannot be read.
    previewed: gtk::Box,
    /// What that part was made from.
    shown_preview: RefCell<Option<Result<MenuImportPreview, String>>>,
    /// Adds the menus.
    add: gtk::Button,
}

impl ImportPage {
    /// Returns the import `importing`, which `window` holds.
    pub(super) fn new(window: &Weak<MenusWindow>, importing: &Importing) -> Self {
        let root = column();
        let heading = strong("Import a Fluxbox menu");
        heading.add_css_class("title-4");
        root.append(&heading);
        root.append(&dim(
            "Reads a Fluxbox menu file, and the files it includes, and adds its menus: the top \
             menu, and each submenu as a menu of its own. None of your menus is replaced, and \
             nothing is written to menus.toml until you save.",
        ));
        let fields = grid();
        let file_name = label("File:");
        let file = entry(&importing.file, FILE_CHARACTERS);
        file.set_placeholder_text(Some(
            "the menu file Fluxbox's init names, or ~/.fluxbox/menu",
        ));
        file.set_hexpand(true);
        labelled_by(&file, &file_name);
        let weak = Weak::clone(window);
        file.connect_changed(move |file| {
            let typed = file.text().to_string();
            changed(&weak, |menus| menus.type_import_file(&typed));
        });
        let weak = Weak::clone(window);
        file.connect_activate(move |_| changed(&weak, Menus::preview_import));
        let browse = gtk::Button::with_label("Browse…");
        let weak = Weak::clone(window);
        browse.connect_clicked(move |_| browse_for_file(&weak));
        fields.attach(&file_name, 0, 0, 1, 1);
        fields.attach(&file, 1, 0, 1, 1);
        fields.attach(&browse, 2, 0, 1, 1);
        let name_label = label("Name:");
        let name = entry(&importing.name, NAME_CHARACTERS);
        name.set_halign(gtk::Align::Start);
        labelled_by(&name, &name_label);
        let weak = Weak::clone(window);
        name.connect_changed(move |name| {
            let typed = name.text().to_string();
            changed(&weak, |menus| menus.type_import_name(&typed));
        });
        let weak = Weak::clone(window);
        name.connect_activate(move |_| changed(&weak, Menus::preview_import));
        fields.attach(&name_label, 0, 1, 1, 1);
        fields.attach(&name, 1, 1, 1, 1);
        fields.attach(
            &dim("what the top menu is called; another is chosen if a menu has it"),
            1,
            2,
            2,
            1,
        );
        root.append(&fields);
        let preview = gtk::Button::with_label("Preview");
        preview.set_halign(gtk::Align::Start);
        let weak = Weak::clone(window);
        preview.connect_clicked(move |_| changed(&weak, Menus::preview_import));
        root.append(&preview);
        let previewed = column();
        root.append(&previewed);
        let buttons = row();
        let add = gtk::Button::with_label("Add these menus");
        let weak = Weak::clone(window);
        add.connect_clicked(move |_| changed(&weak, Menus::add_import));
        buttons.append(&add);
        let cancel = gtk::Button::with_label("Cancel");
        let weak = Weak::clone(window);
        cancel.connect_clicked(move |_| changed(&weak, Menus::leave));
        buttons.append(&cancel);
        root.append(&buttons);
        Self {
            root,
            number: importing.number,
            file,
            name,
            preview,
            previewed,
            shown_preview: RefCell::default(),
            add,
        }
    }

    /// Returns what holds it, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns which import it is for.
    pub(super) const fn number(&self) -> u64 {
        self.number
    }

    /// Gives the file's field the focus.
    pub(super) fn focus(&self) {
        self.file.grab_focus();
    }

    /// Brings the import up to date with `importing`, which `window` holds.
    pub(super) fn show(&self, window: &Weak<MenusWindow>, importing: &Importing) {
        crate::widgets::set_text(&self.file, &importing.file);
        crate::widgets::set_text(&self.name, &importing.name);
        self.preview.set_sensitive(!importing.is_reading);
        self.add
            .set_visible(matches!(importing.preview, Some(Ok(_))));
        if *self.shown_preview.borrow() == importing.preview {
            return;
        }
        crate::widgets::clear(&self.previewed);
        match &importing.preview {
            Some(Err(why)) => self.previewed.append(&problem(why)),
            Some(Ok(preview)) => self.show_preview(window, preview, importing.is_root),
            None => {}
        }
        self.shown_preview.replace(importing.preview.clone());
    }

    /// Shows what importing `preview` would add, and whether `root-menu` is
    /// then to open it, which `is_root` says.
    fn show_preview(&self, window: &Weak<MenusWindow>, preview: &MenuImportPreview, is_root: bool) {
        self.previewed
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let count = preview.menus.len();
        self.previewed.append(&strong(&format!(
            "{} from {}",
            if count == 1 {
                "1 menu".to_owned()
            } else {
                format!("{count} menus")
            },
            preview.file
        )));
        for menu in &preview.menus {
            let items = menu.items.len();
            self.previewed.append(&label(&format!(
                "{}{}: {items} {}",
                menu.menu,
                if menu.menu == preview.top {
                    " (the top menu)"
                } else {
                    ""
                },
                if items == 1 { "item" } else { "items" }
            )));
        }
        if !preview.notes.is_empty() {
            self.previewed.append(&strong(&format!(
                "Not converted ({}):",
                preview.notes.len()
            )));
            for note in &preview.notes {
                self.previewed.append(&dim(note));
            }
        }
        let root = gtk::CheckButton::builder()
            .label(format!(
                "Then have root-menu open `{}` (it asks first)",
                preview.top
            ))
            .active(is_root)
            .build();
        let weak = Weak::clone(window);
        root.connect_toggled(move |root| {
            let is_root = root.is_active();
            changed(&weak, |menus| menus.set_import_root(is_root));
        });
        self.previewed.append(&root);
    }
}

/// Has the user choose the menu file in a file dialog over `window`, which
/// then takes it.
fn browse_for_file(window: &Weak<MenusWindow>) {
    let Some(open) = window.upgrade() else {
        return;
    };
    let dialog = gtk::FileDialog::builder()
        .title("Choose a Fluxbox menu file")
        .modal(true)
        .build();
    let fluxbox = gtk::glib::home_dir().join(".fluxbox");
    if fluxbox.is_dir() {
        dialog.set_initial_folder(Some(&gio::File::for_path(fluxbox)));
    }
    let weak = Weak::clone(window);
    dialog.open(
        Some(open.gtk_window()),
        None::<&gio::Cancellable>,
        move |chosen| {
            let Some(path) = chosen.ok().and_then(|file| file.path()) else {
                return;
            };
            let typed = path.display().to_string();
            changed(&weak, |menus| menus.type_import_file(&typed));
        },
    );
}
