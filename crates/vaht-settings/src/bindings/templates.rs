//! The window that adds a key mode from a template, in GTK.
//!
//! Pick one, look over its keys, change what you like, and add. It is a
//! window of its own over the Bindings window, open while the state says so.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_settings_model::bindings::{KeyDraft, TEMPLATES, TemplateDraft};

use super::state::{Bindings, Templates};
use super::window::{BindingsWindow, changed};
use crate::appearance::SPACING_PIXELS;
use crate::editing::bar;
use crate::widgets::{column, dim, entry, grid, label, labelled_by, named, problem, row, strong};

/// How wide the window opens, in pixels: room for a key's three fields.
const WIDTH_PIXELS: i32 = 760;

/// How tall it opens, in pixels.
const HEIGHT_PIXELS: i32 = 640;

/// How wide a field for a key or a name is, in characters.
const SHORT_CHARACTERS: i32 = 14;

/// How wide the field for what a key does is, in characters.
const COMMAND_CHARACTERS: i32 = 36;

/// How wide the field for a popup label is, in characters.
const LABEL_CHARACTERS: i32 = 18;

/// The window, while it is open.
#[derive(Debug)]
pub(super) struct TemplatesWindow {
    /// The window.
    window: gtk::Window,
    /// Which template's fields are shown; none before one is picked.
    picks: u64,
    /// Where the fields of the template picked go.
    fields: gtk::Box,
    /// The hotkey's field, once a template is picked.
    hotkey: Option<gtk::Entry>,
    /// Records the hotkey.
    record: Option<gtk::Button>,
    /// Adds the template.
    add: gtk::Button,
    /// Why nothing is added, or vaht refused it.
    problem: gtk::Label,
}

impl TemplatesWindow {
    /// Opens the window over `parent`, whose state `window` holds.
    pub(super) fn open(window: &Weak<BindingsWindow>, parent: &gtk::Window) -> Self {
        let templates = gtk::Window::builder()
            .title("Add a key mode from a template")
            .transient_for(parent)
            .modal(true)
            .default_width(WIDTH_PIXELS)
            .default_height(HEIGHT_PIXELS)
            .build();
        let root = column();
        crate::widgets::set_margins(&root);
        root.append(&strong("Add a key mode from a template"));
        root.append(&label("Pick one, change what you like, then add it."));
        let list = gtk::ListBox::new();
        named(&list, "Templates");
        for template in &TEMPLATES {
            let line = column();
            line.set_spacing(0);
            line.append(&label(template.name));
            line.append(&dim(template.description));
            list.append(&line);
        }
        let weak = Weak::clone(window);
        list.connect_row_activated(move |_, picked| {
            if let Ok(at) = usize::try_from(picked.index()) {
                changed(&weak, |bindings| bindings.pick_template(at));
            }
        });
        let fields = column();
        let scrolled = column();
        scrolled.append(&list);
        scrolled.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        scrolled.append(&fields);
        root.append(
            &gtk::ScrolledWindow::builder()
                .child(&scrolled)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        let buttons = row();
        let add = gtk::Button::builder().label("Add").sensitive(false).build();
        let weak = Weak::clone(window);
        add.connect_clicked(move |_| changed(&weak, Bindings::add_template));
        let cancel = gtk::Button::with_label("Cancel");
        let weak = Weak::clone(window);
        cancel.connect_clicked(move |_| changed(&weak, Bindings::close_templates));
        let problem = problem("");
        problem.set_visible(false);
        buttons.append(&add);
        buttons.append(&cancel);
        buttons.append(&problem);
        root.append(&buttons);
        templates.set_child(Some(&root));
        let weak = Weak::clone(window);
        bar::on_shortcut(&templates, "Escape", move || {
            changed(&weak, Bindings::close_templates);
        });
        let weak = Weak::clone(window);
        templates.connect_close_request(move |_| {
            changed(&weak, Bindings::close_templates);
            gtk::glib::Propagation::Proceed
        });
        templates.present();
        list.grab_focus();
        Self {
            window: templates,
            picks: 0,
            fields,
            hotkey: None,
            record: None,
            add,
            problem,
        }
    }

    /// Closes the window.
    pub(super) fn close(&self) {
        self.window.destroy();
    }

    /// Shows what `templates` holds: the fields of the template picked, made
    /// anew for another, a chord recorded, and why nothing was added.
    pub(super) fn show(&mut self, window: &Weak<BindingsWindow>, templates: &Templates) {
        if templates.picks != self.picks {
            self.picks = templates.picks;
            crate::widgets::clear(&self.fields);
            self.hotkey = None;
            self.record = None;
            if let Some(draft) = &templates.draft {
                self.fields(window, draft);
            }
        }
        if let (Some(hotkey), Some(draft)) = (&self.hotkey, &templates.draft) {
            crate::widgets::set_text(hotkey, &draft.hotkey);
        }
        if let Some(record) = &self.record {
            record.set_label(if templates.is_recording {
                "Press the keys…"
            } else {
                "Record"
            });
        }
        self.add.set_sensitive(templates.draft.is_some());
        self.problem.set_visible(templates.problem.is_some());
        self.problem
            .set_label(templates.problem.as_deref().unwrap_or_default());
    }

    /// Adds the fields of `draft`, the template picked.
    fn fields(&mut self, window: &Weak<BindingsWindow>, draft: &TemplateDraft) {
        let lines = grid();
        let mode_name = label("Key mode name:");
        let mode = entry(&draft.mode, SHORT_CHARACTERS);
        labelled_by(&mode, &mode_name);
        on_template_text(window, &mode, |draft, text| draft.mode = text);
        lines.attach(&mode_name, 0, 0, 1, 1);
        lines.attach(&mode, 1, 0, 1, 1);
        let hotkey_name = label("Press this to start it:");
        let hotkey_fields = row();
        let hotkey = entry(&draft.hotkey, SHORT_CHARACTERS);
        hotkey.set_placeholder_text(Some("Super+M, or leave empty"));
        labelled_by(&hotkey, &hotkey_name);
        on_template_text(window, &hotkey, |draft, text| draft.hotkey = text);
        let record = gtk::Button::with_label("Record");
        let weak = Weak::clone(window);
        record.connect_clicked(move |_| changed(&weak, Bindings::record_hotkey));
        hotkey_fields.append(&hotkey);
        hotkey_fields.append(&record);
        lines.attach(&hotkey_name, 0, 1, 1, 1);
        lines.attach(&hotkey_fields, 1, 1, 1, 1);
        self.fields.append(&lines);
        self.hotkey = Some(hotkey);
        self.record = Some(record);
        if draft.keys.is_empty() {
            self.fields.append(&dim(
                "It has no keys of its own: every key goes to the program.",
            ));
            return;
        }
        let keys = grid();
        keys.set_column_spacing(SPACING_PIXELS.unsigned_abs());
        for (column_at, title) in (0..).zip(["Key", "Does", "Popup says"]) {
            keys.attach(&strong(title), column_at, 0, 1, 1);
        }
        for (at, key) in draft.keys.iter().enumerate() {
            key_fields(window, &keys, at, key);
        }
        self.fields.append(&keys);
    }
}

/// One of a template key's fields.
#[derive(Debug, Clone, Copy)]
struct KeyField<'key> {
    /// What it says.
    text: &'key str,
    /// How wide it is, in characters.
    characters: i32,
    /// What its column is headed.
    what: &'static str,
    /// Where in the key what is typed goes.
    place: fn(&mut KeyDraft) -> &mut String,
}

/// Adds to `keys` the fields of the template's key at `at`, `key`.
fn key_fields(window: &Weak<BindingsWindow>, keys: &gtk::Grid, at: usize, key: &KeyDraft) {
    let number = at + 1;
    let row_at = i32::try_from(number).unwrap_or(i32::MAX);
    let fields = [
        KeyField {
            text: &key.trigger,
            characters: SHORT_CHARACTERS,
            what: "Key",
            place: |key| &mut key.trigger,
        },
        KeyField {
            text: &key.command,
            characters: COMMAND_CHARACTERS,
            what: "Does",
            place: |key| &mut key.command,
        },
        KeyField {
            text: &key.label,
            characters: LABEL_CHARACTERS,
            what: "Popup says",
            place: |key| &mut key.label,
        },
    ];
    for (column_at, field) in (0..).zip(fields) {
        let typed = entry(field.text, field.characters);
        named(&typed, &format!("{} {number}", field.what));
        let place = field.place;
        on_template_text(window, &typed, move |draft, text| {
            if let Some(key) = draft.keys.get_mut(at) {
                *place(key) = text;
            }
        });
        keys.attach(&typed, column_at, row_at, 1, 1);
    }
}

/// Writes what is typed in `typed` into the template picked, through
/// `write`.
fn on_template_text(
    window: &Weak<BindingsWindow>,
    typed: &gtk::Entry,
    write: impl Fn(&mut TemplateDraft, String) + 'static,
) {
    let weak = Weak::clone(window);
    typed.connect_changed(move |typed| {
        let text = typed.text().to_string();
        if let Some(window) = weak.upgrade() {
            window.edit_template(|draft| write(draft, text));
        }
    });
}
