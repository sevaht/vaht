//! Importing a Fluxbox menu file.
//!
//! It has the file and the name asked for, what vaht says importing would add,
//! and the button that adds it.

use std::sync::mpsc;

use eframe::egui::{self, Ui};
use vaht_ipc::{MenuAction, MenuEdit, MenuImportPreview};

use super::{MenusApp, Pending};
use crate::editing::command_field::is_entered_in;
use crate::menus::link::{Command, Link};

/// How wide the field for the file is, in points.
const FILE_WIDTH: f32 = 420.0;

/// How wide the field for the name is, in points.
const NAME_WIDTH: f32 = 200.0;

/// What the top menu is called unless the user says otherwise.
const DEFAULT_NAME: &str = "fluxbox";

/// A Fluxbox menu file being imported.
#[derive(Debug)]
pub(super) struct Importing {
    /// The file typed; the default one if empty.
    file: String,
    /// What the top menu is to be called.
    name: String,
    /// What importing would add, or why the file cannot be read; none
    /// before it is asked for.
    preview: Option<Result<MenuImportPreview, String>>,
    /// Whether the preview is being read.
    is_reading: bool,
    /// Whether the top menu is then to be opened by `root-menu`.
    is_root: bool,
    /// The file dialog's answer, while it is open.
    browsing: Option<mpsc::Receiver<Option<std::path::PathBuf>>>,
}

impl Importing {
    /// Returns an import with nothing asked yet.
    pub(super) fn new() -> Self {
        Self {
            file: String::new(),
            name: DEFAULT_NAME.to_owned(),
            preview: None,
            is_reading: false,
            is_root: false,
            browsing: None,
        }
    }

    /// Takes what vaht said of the file.
    pub(super) fn previewed(&mut self, preview: Result<MenuImportPreview, String>) {
        self.is_reading = false;
        self.preview = Some(preview);
    }

    /// Returns the file chosen in the dialog, once it is.
    fn chosen(&mut self) -> Option<std::path::PathBuf> {
        let receiver = self.browsing.as_ref()?;
        match receiver.try_recv() {
            Ok(picked) => {
                self.browsing = None;
                picked
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.browsing = None;
                None
            }
        }
    }

    /// Opens the file dialog, if it is not open.
    fn browse(&mut self, context: &egui::Context) {
        if self.browsing.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("vaht-menus browse".to_owned())
            .spawn(move || {
                let picked = rfd::FileDialog::new()
                    .set_title("Choose a Fluxbox menu file")
                    .pick_file();
                if sender.send(picked).is_ok() {
                    context.request_repaint();
                }
            });
        if spawned.is_ok() {
            self.browsing = Some(receiver);
        }
    }
}

/// What the buttons of the import ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Read the file and say what it would add.
    Preview,
    /// Add the menus.
    Add,
    /// Leave the import.
    Cancel,
}

impl<L: Link> MenusApp<L> {
    /// Opens the import.
    pub(super) fn start_import(&mut self) {
        self.editing = None;
        self.import = Some(Importing::new());
    }

    /// Draws the import, in place of the fields of a menu.
    pub(super) fn import_fields(&mut self, ui: &mut Ui) {
        let context = ui.ctx().clone();
        let Some(importing) = &mut self.import else {
            return;
        };
        if let Some(path) = importing.chosen() {
            importing.file = path.display().to_string();
            importing.preview = None;
        }
        ui.heading("Import a Fluxbox menu");
        ui.label(
            "Reads a Fluxbox menu file, and the files it includes, and adds its menus: the top \
             menu, and each submenu as a menu of its own. None of your menus is replaced, and \
             nothing is written to menus.toml until you save.",
        );
        let mut asked = None;
        ui.horizontal(|ui| {
            let label = ui.label("File:");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut importing.file)
                        .hint_text("the menu file Fluxbox's init names, or ~/.fluxbox/menu")
                        .desired_width(FILE_WIDTH),
                )
                .labelled_by(label.id);
            if field.changed() {
                importing.preview = None;
            }
            if is_entered_in(ui, &field) {
                asked = Some(Asked::Preview);
            }
            if ui.button("Browse…").clicked() {
                importing.browse(&context);
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label("Name:");
            let field = ui
                .add(egui::TextEdit::singleline(&mut importing.name).desired_width(NAME_WIDTH))
                .labelled_by(label.id);
            if field.changed() {
                importing.preview = None;
            }
            ui.weak("what the top menu is called; another is chosen if a menu has it");
        });
        if ui
            .add_enabled(!importing.is_reading, egui::Button::new("Preview"))
            .clicked()
        {
            asked = Some(Asked::Preview);
        }
        match &importing.preview {
            Some(Err(why)) => {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
            Some(Ok(preview)) => {
                ui.separator();
                Self::preview_fields(ui, preview, &mut importing.is_root);
                ui.horizontal(|ui| {
                    if ui.button("Add these menus").clicked() {
                        asked = Some(Asked::Add);
                    }
                    if ui.button("Cancel").clicked() {
                        asked = Some(Asked::Cancel);
                    }
                });
            }
            None => {
                if ui.button("Cancel").clicked() {
                    asked = Some(Asked::Cancel);
                }
            }
        }
        if let Some(asked) = asked {
            self.act_on_import(asked);
        }
    }

    /// Draws what importing `preview` would add.
    fn preview_fields(ui: &mut Ui, preview: &MenuImportPreview, is_root: &mut bool) {
        let count = preview.menus.len();
        ui.strong(format!(
            "{} from {}",
            if count == 1 {
                "1 menu".to_owned()
            } else {
                format!("{count} menus")
            },
            preview.file
        ));
        for menu in &preview.menus {
            let items = menu.items.len();
            ui.label(format!(
                "{}{}: {items} {}",
                menu.menu,
                if menu.menu == preview.top {
                    " (the top menu)"
                } else {
                    ""
                },
                if items == 1 { "item" } else { "items" }
            ));
        }
        if !preview.notes.is_empty() {
            ui.add_space(4.0);
            ui.strong(format!("Not converted ({}):", preview.notes.len()));
            for note in &preview.notes {
                ui.weak(note);
            }
        }
        ui.add_space(4.0);
        ui.checkbox(
            is_root,
            format!("Then have root-menu open `{}` (it asks first)", preview.top),
        );
    }

    /// Does what `asked` asks of the import.
    fn act_on_import(&mut self, asked: Asked) {
        let Some(importing) = &mut self.import else {
            return;
        };
        match asked {
            Asked::Cancel => self.import = None,
            Asked::Preview => {
                importing.preview = None;
                importing.is_reading = true;
                let name = importing.name.trim();
                self.link.send(Command::PreviewImport {
                    file: importing.file.clone(),
                    name: if name.is_empty() {
                        DEFAULT_NAME.to_owned()
                    } else {
                        name.to_owned()
                    },
                });
            }
            Asked::Add => {
                let Some(Ok(preview)) = importing.preview.clone() else {
                    return;
                };
                let edits = preview
                    .menus
                    .iter()
                    .map(|menu| MenuEdit::Set {
                        menu: menu.menu.clone(),
                        title: menu.title.clone(),
                        items: menu.items.clone(),
                    })
                    .collect();
                let reopening = importing.is_root.then(|| super::Reopening {
                    action: MenuAction::Root,
                    menu: preview.top.clone(),
                });
                let then = Pending::Imported {
                    top: preview.top,
                    reopening,
                };
                self.send(edits, then);
            }
        }
    }

    /// Opens the editor on `top` once the menus are added, and asks about
    /// `reopening` if there is one.
    pub(super) fn after_import(&mut self, top: &str, reopening: Option<super::Reopening>) {
        self.import = None;
        self.editing = self.model.draft(top).map(super::Editing::new);
        if reopening.is_some() {
            self.reopening = reopening;
        }
    }
}
