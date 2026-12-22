//! The fields of the rule being added or changed.

use eframe::egui::{self, Response, Ui};
use vaht_settings_model::rules::{
    Field, FieldKind, KEYS, KeyGroup, KeySpec, MatcherDraft, MatcherFields, RuleDraft, State,
    TextMatch,
};

use super::link::OpenWindow;
use crate::keyboard::ListItems;

/// How wide a field for text is, in points.
const TEXT_WIDTH: f32 = 260.0;

/// How wide a field for a number is, in points.
const NUMBER_WIDTH: f32 = 60.0;

/// How many lines the field for another form of matcher shows.
const WRITTEN_ROWS: usize = 3;

/// Picking a window by a click, as the editor shows it.
#[derive(Debug, Default)]
pub(super) struct Picking {
    /// Whether vaht is waiting for the click.
    pub(super) is_waiting: bool,
    /// The window last picked, whose title may be used too.
    pub(super) picked: Option<OpenWindow>,
    /// Whether the button was clicked since this was last looked at.
    pub(super) is_asked: bool,
}

/// Draws the fields of `draft`, offering the applications of `windows`.
///
/// `what` names the editing, so that the first field takes the focus once. It
/// returns whether Enter was pressed in a one-line field. Returns whether
/// Enter was pressed in a one-line field.
pub(super) fn show(
    ui: &mut Ui,
    draft: &mut RuleDraft,
    windows: &[OpenWindow],
    picking: &mut Picking,
    what: &str,
) -> bool {
    ui.strong("Which windows");
    let mut is_entered = match &mut draft.matcher {
        MatcherDraft::Fields(fields) => matcher(ui, fields, windows, picking, what),
        MatcherDraft::Written(text) => {
            let label = ui.label("Match (as the file writes it):");
            let field = ui
                .add(
                    egui::TextEdit::multiline(text)
                        .desired_rows(WRITTEN_ROWS)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label.id);
            crate::keyboard::keeps_arrows(ui, &field);
            crate::keyboard::start_at(ui, &field, what);
            false
        }
    };
    ui.add_space(ui.spacing().item_spacing.y * 2.0);
    ui.strong("What happens to them");
    for group in KeyGroup::ALL {
        ui.weak(group.title());
        for spec in KEYS.iter().filter(|spec| spec.group == group) {
            is_entered |= key(ui, draft, spec);
        }
    }
    is_entered
}

/// Returns whether Enter was just pressed in `field`.
fn is_entered(ui: &Ui, field: &Response) -> bool {
    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

/// Draws a one-line field on `text`, `width` wide, named `label`.
fn line(ui: &mut Ui, label: &str, text: &mut String, width: f32) -> Response {
    let label = ui.label(label);
    ui.add(egui::TextEdit::singleline(text).desired_width(width))
        .labelled_by(label.id)
}

/// Draws a one-line field as [`line()`] does; returns whether Enter was
/// pressed in it.
fn entered_line(ui: &mut Ui, label: &str, text: &mut String, width: f32) -> bool {
    let field = line(ui, label, text, width);
    is_entered(ui, &field)
}

/// Draws a drop-down named `label` of `words`, choosing into `current`;
/// `salt` tells its state apart from another's.
fn choice(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    label: egui::Id,
    current: &mut String,
    words: &[&str],
) {
    ListItems::drop_down(
        ui,
        egui::ComboBox::from_id_salt(salt).selected_text(current.as_str()),
        |ui, items| {
            for word in words {
                items.value(ui, current, (*word).to_owned(), *word);
            }
        },
    )
    .labelled_by(label);
}

/// Draws the conditions on the windows.
fn matcher(
    ui: &mut Ui,
    fields: &mut MatcherFields,
    windows: &[OpenWindow],
    picking: &mut Picking,
    what: &str,
) -> bool {
    let mut is_entered = false;
    for (at, (name, text)) in [
        ("Application id:", &mut fields.app_id),
        ("Title:", &mut fields.title),
        ("Window tag:", &mut fields.tag),
    ]
    .into_iter()
    .enumerate()
    {
        ui.horizontal(|ui| {
            let field = line(ui, name, &mut text.text, TEXT_WIDTH);
            is_entered |= self::is_entered(ui, &field);
            if at == 0 {
                crate::keyboard::start_at(ui, &field, what);
            }
            ui.checkbox(&mut text.is_regex, "Regular expression");
        });
    }
    open_windows(ui, fields, windows, picking);
    picked_title(ui, fields, picking);
    ui.horizontal(|ui| {
        let field = line(ui, "Workspace:", &mut fields.workspace, NUMBER_WIDTH * 2.0);
        is_entered |= self::is_entered(ui, &field);
        field.on_hover_text("A number, or `current`; empty for any");
    });
    ui.horizontal_wrapped(|ui| {
        for ((key, name, _), state) in MatcherFields::STATES.iter().zip(&mut fields.states) {
            let label = ui.label(*name);
            ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt(("state", key))
                    .selected_text(state.title())
                    .width(NUMBER_WIDTH),
                |ui, items| {
                    for choice in State::ALL {
                        items.value(ui, state, choice, choice.title());
                    }
                },
            )
            .labelled_by(label.id);
        }
    });
    is_entered
}

/// Draws the drop-down that fills the application id from an open window.
fn open_windows(
    ui: &mut Ui,
    fields: &mut MatcherFields,
    windows: &[OpenWindow],
    picking: &mut Picking,
) {
    ui.horizontal(|ui| {
        let label = ui.label("Take from:");
        ListItems::drop_down(
            ui,
            egui::ComboBox::from_id_salt("open windows")
                .selected_text("an open window")
                .width(TEXT_WIDTH),
            |ui, items| {
                for window in windows.iter().filter(|window| !window.app_id.is_empty()) {
                    let words = format!("{} — {}", window.app_id, window.title);
                    if items.entry(ui, false, words).clicked() {
                        fields.app_id = TextMatch {
                            text: window.app_id.clone(),
                            is_regex: false,
                        };
                    }
                }
            },
        )
        .labelled_by(label.id);
        if picking.is_waiting {
            ui.label("Click the window, or press Escape");
        } else if ui
            .button("Pick a window")
            .on_hover_text("Click a window to take its application id")
            .clicked()
        {
            picking.is_asked = true;
        }
    });
}

/// Draws the title of the window picked, with the button that matches it.
fn picked_title(ui: &mut Ui, fields: &mut MatcherFields, picking: &Picking) {
    let Some(window) = &picking.picked else {
        return;
    };
    ui.horizontal(|ui| {
        ui.weak(format!("Picked: {}", window.title));
        if ui.button("Use title").clicked() {
            fields.title = TextMatch {
                text: window.title.clone(),
                is_regex: false,
            };
        }
    });
}

/// Draws one key: whether the rule sets it, its value if so, and what it
/// does.
fn key(ui: &mut Ui, draft: &mut RuleDraft, spec: &KeySpec) -> bool {
    let mut is_entered = false;
    ui.horizontal_wrapped(|ui| {
        let mut is_set = draft.sets(spec);
        let set = ui.checkbox(&mut is_set, spec.title);
        if set.changed() {
            draft.set(spec, is_set);
        }
        if let Some(field) = draft.field(spec) {
            is_entered = value(ui, spec, field, set.id);
        }
        ui.weak(spec.explanation);
    });
    is_entered
}

/// Draws the fields of `field`, the value of `spec`'s key, which `named`
/// names.
fn value(ui: &mut Ui, spec: &KeySpec, field: &mut Field, named: egui::Id) -> bool {
    let mut entered = false;
    match field {
        Field::Flag(is_on) => {
            ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt(("flag", spec.key))
                    .selected_text(if *is_on { "yes" } else { "no" })
                    .width(NUMBER_WIDTH),
                |ui, items| {
                    items.value(ui, is_on, true, "yes");
                    items.value(ui, is_on, false, "no");
                },
            )
            .labelled_by(named);
        }
        Field::Choice(word) => {
            if let FieldKind::Choice(words) = spec.kind {
                choice(ui, ("choice", spec.key), named, word, words);
            }
        }
        Field::Text(text) => {
            let response = ui
                .add(egui::TextEdit::singleline(text).desired_width(NUMBER_WIDTH * 2.0))
                .labelled_by(named);
            entered = is_entered(ui, &response);
        }
        Field::Placement { way, cell } => {
            choice(ui, ("way", spec.key), named, way, &Field::PLACEMENTS);
            if way == Field::TILE {
                let response = line(ui, "x y width height:", cell, NUMBER_WIDTH * 3.0);
                entered = is_entered(ui, &response);
                response.on_hover_text("In thousandths of the screen");
            }
        }
        Field::Position { anchor, x, y } => {
            choice(ui, ("anchor", spec.key), named, anchor, &Field::ANCHORS);
            entered = entered_line(ui, "x:", x, NUMBER_WIDTH);
            entered |= entered_line(ui, "y:", y, NUMBER_WIDTH);
        }
        Field::Pair(first, second) => {
            let (one, other) = if spec.kind == FieldKind::Alpha {
                ("focused:", "unfocused:")
            } else {
                ("width:", "height:")
            };
            entered = entered_line(ui, one, first, NUMBER_WIDTH);
            entered |= entered_line(ui, other, second, NUMBER_WIDTH);
        }
    }
    entered
}
