//! The fields of the binding being added or changed, in GTK.
//!
//! [`Editor`] is built for each binding opened, and again when its form
//! changes (a trigger or a command line added or taken away), from what its
//! fields say; it writes what is typed or chosen back into the binding.
//! [`Editor::show`] brings what changes from outside (a chord recorded, the
//! words offered, a refusal) into the fields already built.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_settings_model::bindings::{BindingDraft, Gesture, MouseChord, heading, trigger_name};

use super::state::{Asked, Bindings, Editing};
use super::window::{BindingsWindow, changed, edited};
use crate::editing::command_entry::{CommandEntry, CommandFields, CommandFocus};
use crate::widgets::{column, entry, index, label, labelled_by, position, problem, row, strong};

/// How wide a trigger's field is, in characters.
const TRIGGER_CHARACTERS: i32 = 32;

/// How wide the field for a popup label is, in characters.
const LABEL_CHARACTERS: i32 = 32;

/// Which field is to have the focus once the fields are made anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditorFocus {
    /// The first field.
    First,
    /// The trigger at this place.
    Trigger(usize),
    /// One of the command's fields.
    Command(CommandFocus),
}

/// The fields of one binding.
#[derive(Debug)]
pub(super) struct Editor {
    /// What holds them.
    root: gtk::Box,
    /// Which editing they are for.
    number: u64,
    /// Which form of it.
    shape: u64,
    /// The first field of each trigger.
    triggers: Vec<Trigger>,
    /// What the binding does.
    command: CommandEntry,
    /// Why the fields make no edit, or vaht refused it.
    problem: gtk::Label,
}

/// The fields of one trigger.
#[derive(Debug)]
struct Trigger {
    /// The field that takes the focus first.
    first: gtk::Widget,
    /// The field a key chord is typed or recorded into; none for a mouse
    /// chord in boxes.
    typed: Option<gtk::Entry>,
    /// Records a chord into it.
    record: Option<gtk::Button>,
}

impl Editor {
    /// Returns the fields of `editing`, which `window` edits.
    pub(super) fn new(window: &Weak<BindingsWindow>, editing: &Editing) -> Self {
        let draft = &editing.draft;
        let root = column();
        root.append(&strong(&title(draft)));
        let mut triggers = Vec::new();
        if !draft.has_fixed_trigger() {
            let rows = crate::widgets::grid();
            for (at, text) in draft.triggers.iter().enumerate() {
                triggers.push(trigger(window, &rows, at, draft, text));
            }
            root.append(&rows);
            let add = gtk::Button::with_label("Add another trigger");
            add.set_halign(gtk::Align::Start);
            let is_mouse = draft.is_mouse();
            let count = draft.triggers.len();
            let weak = Weak::clone(window);
            add.connect_clicked(move |_| {
                reshaped(&weak, EditorFocus::Trigger(count), |draft| {
                    draft.triggers.push(if is_mouse {
                        MouseChord::default().to_string()
                    } else {
                        String::new()
                    });
                });
            });
            root.append(&add);
        }
        let command = CommandEntry::new(
            window,
            &draft.command,
            CommandFields {
                name: "Do",
                can_repeat: !draft.is_mouse() && !draft.has_fixed_trigger(),
            },
        );
        root.append(command.widget());
        if draft.has_label() {
            root.append(&popup_label(window, &draft.label));
        }
        root.append(&buttons(window, draft));
        let problem = problem("");
        problem.set_visible(false);
        root.append(&problem);
        Self {
            root,
            number: editing.number,
            shape: editing.shape,
            triggers,
            command,
            problem,
        }
    }

    /// Returns what holds the fields, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns whether the fields are of `editing`, in its form now.
    pub(super) const fn is_of(&self, editing: &Editing) -> bool {
        self.number == editing.number && self.shape == editing.shape
    }

    /// Gives `focus` the focus.
    pub(super) fn focus(&self, focus: EditorFocus) {
        match focus {
            EditorFocus::First => match (self.triggers.first(), self.command.first()) {
                (Some(trigger), _) => {
                    trigger.first.grab_focus();
                }
                (None, Some(first)) => {
                    first.grab_focus();
                }
                (None, None) => {}
            },
            EditorFocus::Trigger(at) => {
                if let Some(trigger) = self.triggers.get(at).or_else(|| self.triggers.last()) {
                    trigger.first.grab_focus();
                }
            }
            EditorFocus::Command(focus) => self.command.focus(focus),
        }
    }

    /// Shows what changed from outside: a chord recorded, the words that
    /// could finish the command, and why nothing was done.
    pub(super) fn show(&self, editing: &Editing) {
        for (at, trigger) in self.triggers.iter().enumerate() {
            if let (Some(typed), Some(text)) = (&trigger.typed, editing.draft.triggers.get(at)) {
                crate::widgets::set_text(typed, text);
            }
            if let Some(record) = &trigger.record {
                record.set_label(if editing.recording == Some(at) {
                    "Press the keys…"
                } else {
                    "Record"
                });
            }
        }
        self.command.offer(&editing.completion);
        self.problem.set_visible(editing.problem.is_some());
        self.problem
            .set_label(editing.problem.as_deref().unwrap_or_default());
    }
}

/// Returns what the fields are headed.
fn title(draft: &BindingDraft) -> String {
    match &draft.original {
        Some(trigger) if draft.has_fixed_trigger() => {
            trigger_name(&draft.table, trigger).to_owned()
        }
        Some(_) => format!("Change a binding: {}", heading(&draft.table)),
        None => format!("New binding: {}", heading(&draft.table)),
    }
}

/// Adds to `rows`, at `at`, the fields of the trigger `text` of `draft`.
fn trigger(
    window: &Weak<BindingsWindow>,
    rows: &gtk::Grid,
    at: usize,
    draft: &BindingDraft,
    text: &str,
) -> Trigger {
    let row_at = i32::try_from(at).unwrap_or(i32::MAX);
    let name = label(if at == 0 { "When pressed:" } else { "or:" });
    // Beside the first line of a mouse chord's two.
    name.set_valign(gtk::Align::Baseline);
    rows.attach(&name, 0, row_at, 1, 1);
    let fields = row();
    let chord = draft.is_mouse().then(|| MouseChord::parse(text)).flatten();
    let made = if let Some(chord) = chord {
        mouse_chord(window, &fields, at, &chord, &name)
    } else {
        let typed = entry(text, TRIGGER_CHARACTERS);
        typed.set_placeholder_text(Some(if draft.is_mouse() {
            "Super+Left"
        } else {
            "Super+T, or Super+X t"
        }));
        labelled_by(&typed, &name);
        let weak = Weak::clone(window);
        typed.connect_changed(move |typed| {
            let text = typed.text().to_string();
            edited(&weak, |draft| {
                if let Some(trigger) = draft.triggers.get_mut(at) {
                    *trigger = text;
                }
            });
        });
        let weak = Weak::clone(window);
        typed.connect_activate(move |_| changed(&weak, |bindings| bindings.act(Asked::Apply)));
        fields.append(&typed);
        let record = (!draft.is_mouse()).then(|| {
            let record = gtk::Button::with_label("Record");
            record.set_tooltip_text(Some("Press the keys to take them"));
            let weak = Weak::clone(window);
            record.connect_clicked(move |_| changed(&weak, |bindings| bindings.record(at)));
            fields.append(&record);
            record
        });
        Trigger {
            first: typed.clone().upcast(),
            typed: Some(typed),
            record,
        }
    };
    if draft.triggers.len() > 1 {
        let remove = gtk::Button::with_label("Remove trigger");
        let weak = Weak::clone(window);
        remove.connect_clicked(move |_| {
            reshaped(&weak, EditorFocus::Trigger(at.saturating_sub(1)), |draft| {
                if at < draft.triggers.len() {
                    draft.triggers.remove(at);
                }
            });
        });
        fields.append(&remove);
    }
    rows.attach(&fields, 1, row_at, 1, 1);
    made
}

/// Adds to `fields` the boxes and drop-downs of the mouse trigger at `at`,
/// which is `chord` and which `name` names.
fn mouse_chord(
    window: &Weak<BindingsWindow>,
    fields: &gtk::Box,
    at: usize,
    chord: &MouseChord,
    name: &gtk::Label,
) -> Trigger {
    // The modifiers on one line, and the gesture and button under them.
    let lines = column();
    lines.set_baseline_child(0);
    lines.set_valign(gtk::Align::Baseline);
    fields.set_valign(gtk::Align::Baseline);
    let held_line = row();
    let gesture_line = row();
    lines.append(&held_line);
    lines.append(&gesture_line);
    fields.append(&lines);
    let mut first = None;
    for (which, (modifier, is_held)) in MouseChord::MODIFIERS
        .iter()
        .zip(chord.modifiers)
        .enumerate()
    {
        let held = gtk::CheckButton::builder()
            .label(*modifier)
            .active(is_held)
            .build();
        on_chord(window, &held, at, move |chord, is_on| {
            chord.modifiers[which] = is_on;
        });
        held_line.append(&held);
        first.get_or_insert_with(|| held.clone().upcast::<gtk::Widget>());
    }
    let others = gtk::CheckButton::builder()
        .label("Others may be held")
        .active(chord.takes_any)
        .build();
    on_chord(window, &others, at, |chord, is_on| chord.takes_any = is_on);
    held_line.append(&others);
    let gestures: Vec<&str> = Gesture::ALL.iter().map(|gesture| gesture.title()).collect();
    let gesture = gtk::DropDown::from_strings(&gestures);
    gesture.set_selected(position(
        Gesture::ALL.iter().position(|each| *each == chord.gesture),
    ));
    crate::widgets::named(&gesture, "Gesture");
    let weak = Weak::clone(window);
    gesture.connect_selected_notify(move |gesture| {
        let Some(chosen) = index(gesture.selected()).and_then(|at| Gesture::ALL.get(at)) else {
            return;
        };
        let chosen = *chosen;
        edit_chord(&weak, at, |chord| chord.gesture = chosen);
    });
    gesture_line.append(&label("Gesture"));
    gesture_line.append(&gesture);
    let button = gtk::DropDown::from_strings(&MouseChord::BUTTONS);
    button.set_selected(position(
        MouseChord::BUTTONS
            .iter()
            .position(|each| *each == chord.button),
    ));
    crate::widgets::named(&button, "Button");
    let weak = Weak::clone(window);
    button.connect_selected_notify(move |button| {
        let Some(chosen) = index(button.selected()).and_then(|at| MouseChord::BUTTONS.get(at))
        else {
            return;
        };
        let chosen = *chosen;
        edit_chord(&weak, at, |chord| chord.button = chosen);
    });
    gesture_line.append(&label("Button"));
    gesture_line.append(&button);
    let first = first.unwrap_or_else(|| button.clone().upcast());
    labelled_by(&first, name);
    Trigger {
        first,
        typed: None,
        record: None,
    }
}

/// Has the box `check` change the mouse trigger at `at` through `edit`.
fn on_chord(
    window: &Weak<BindingsWindow>,
    check: &gtk::CheckButton,
    at: usize,
    edit: impl Fn(&mut MouseChord, bool) + 'static,
) {
    let weak = Weak::clone(window);
    check.connect_toggled(move |check| {
        let is_on = check.is_active();
        edit_chord(&weak, at, |chord| edit(chord, is_on));
    });
}

/// Changes the mouse trigger at `at` through `edit`.
fn edit_chord(window: &Weak<BindingsWindow>, at: usize, edit: impl FnOnce(&mut MouseChord)) {
    edited(window, |draft| {
        if let Some(trigger) = draft.triggers.get_mut(at)
            && let Some(mut chord) = MouseChord::parse(trigger)
        {
            edit(&mut chord);
            *trigger = chord.to_string();
        }
    });
}

/// Returns the field for what the popup of the key mode says this key does,
/// which says `text`.
fn popup_label(window: &Weak<BindingsWindow>, text: &str) -> gtk::Box {
    let line = row();
    let name = label("Popup label:");
    let typed = entry(text, LABEL_CHARACTERS);
    typed.set_placeholder_text(Some("from what it does"));
    labelled_by(&typed, &name);
    let weak = Weak::clone(window);
    typed.connect_changed(move |typed| {
        let text = typed.text().to_string();
        edited(&weak, |draft| draft.label = text);
    });
    let weak = Weak::clone(window);
    typed.connect_activate(move |_| changed(&weak, |bindings| bindings.act(Asked::Apply)));
    line.append(&name);
    line.append(&typed);
    line
}

/// Returns the buttons that apply, leave, duplicate and remove the binding
/// `draft` is of.
fn buttons(window: &Weak<BindingsWindow>, draft: &BindingDraft) -> gtk::Box {
    let line = row();
    let button = |words: &str, asked: Asked| {
        let button = gtk::Button::with_label(words);
        let weak = Weak::clone(window);
        button.connect_clicked(move |_| changed(&weak, |bindings| bindings.act(asked)));
        line.append(&button);
    };
    button("Apply", Asked::Apply);
    button("Cancel", Asked::Cancel);
    if draft.original.is_some() {
        let has_fixed_trigger = draft.has_fixed_trigger();
        if !has_fixed_trigger {
            button("Duplicate", Asked::Duplicate);
        }
        if draft.is_bound {
            button(
                if has_fixed_trigger {
                    "Do nothing"
                } else {
                    "Remove binding"
                },
                Asked::Remove,
            );
        }
    }
    line
}

/// Changes the form of the binding's fields through `edit`, if the window is
/// still open, with `focus` having the focus once they are made anew.
fn reshaped(
    window: &Weak<BindingsWindow>,
    focus: EditorFocus,
    edit: impl FnOnce(&mut BindingDraft),
) {
    if let Some(window) = window.upgrade() {
        window.reshape(focus, |bindings: &mut Bindings<_>| bindings.reshape(edit));
    }
}
