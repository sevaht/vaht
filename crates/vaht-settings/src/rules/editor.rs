//! The fields of the rule being added or changed, in GTK.
//!
//! [`Editor`] is built once for each rule opened, from what its fields say,
//! and writes what is typed or chosen back into the rule being edited.
//! [`Editor::show`] brings what changes from outside (a window picked, the
//! windows open) into the fields already built, so the focus stays put.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_settings_model::rules::{
    Field, FieldKind, KEYS, KeyGroup, KeySpec, MatcherDraft, MatcherFields, RuleDraft, State,
    TextMatch,
};

use super::link::OpenWindow;
use super::state::Rules;
use super::state::{Asked, Editing, Picking};
use super::window::{RulesWindow, changed as change};
use crate::appearance::SPACING_PIXELS;

/// How wide a field for text is, in characters.
const TEXT_CHARACTERS: i32 = 28;

/// How wide a field for a number is, in characters.
const NUMBER_CHARACTERS: i32 = 6;

/// How many lines the field for another form of matcher shows.
const WRITTEN_LINES: i32 = 3;

/// How tall a line of that field is, in pixels, at GTK's own text size.
const WRITTEN_LINE_PIXELS: i32 = 20;

/// A condition on a text, as its row of the conditions shows it.
#[derive(Debug, Clone, Copy)]
struct TextCondition {
    /// Which row it is.
    row: i32,
    /// Its label.
    name: &'static str,
    /// Where it is in the conditions.
    field: fn(&mut MatcherFields) -> &mut TextMatch,
}

/// The conditions on texts, in the order shown.
const TEXT_CONDITIONS: [TextCondition; 3] = [
    TextCondition {
        row: 0,
        name: "Application id:",
        field: |fields| &mut fields.app_id,
    },
    TextCondition {
        row: 1,
        name: "Title:",
        field: |fields| &mut fields.title,
    },
    TextCondition {
        row: 2,
        name: "Window tag:",
        field: |fields| &mut fields.tag,
    },
];

/// The words a drop-down offers, and the one it shows.
#[derive(Debug, Clone, Copy)]
struct Offered<'words> {
    /// Each word, in order.
    words: &'words [&'static str],
    /// The word shown.
    current: &'words str,
}

/// A field of text with its label.
#[derive(Debug, Clone, Copy)]
struct Labeled<'text> {
    /// What names it.
    label: &'text str,
    /// What it says.
    text: &'text str,
}

/// What a flag's drop-down says when it is on.
const YES: &str = "yes";

/// What it says when it is off.
const NO: &str = "no";

/// What the drop-down of open windows says before one is chosen.
const OPEN_WINDOW: &str = "an open window";

/// The fields of one rule.
#[derive(Debug)]
pub(super) struct Editor {
    /// What holds them.
    root: gtk::Box,
    /// Which editing they are for.
    number: u64,
    /// Says which rule it is.
    heading: gtk::Label,
    /// Takes the focus when the rule is opened.
    first: gtk::Widget,
    /// The conditions, when fields can say them.
    matcher: Option<MatcherWidgets>,
}

/// The fields of the conditions that change from outside the editor.
#[derive(Debug)]
struct MatcherWidgets {
    /// The application id the rule matches.
    app_id: gtk::Entry,
    /// The title it matches.
    title: gtk::Entry,
    /// The open windows to take an application from, after [`OPEN_WINDOW`].
    windows: gtk::StringList,
    /// Where each of them is among the windows open, which are not all
    /// listed.
    listed: Rc<RefCell<Vec<usize>>>,
    /// Asks for a window to be picked by a click.
    pick: gtk::Button,
    /// Says vaht waits for the click.
    waiting: gtk::Label,
    /// The window picked, with the button that matches its title.
    picked: gtk::Box,
    /// Says the window picked's title.
    picked_title: gtk::Label,
}

impl Editor {
    /// Returns the fields of `editing`, which `window` edits.
    pub(super) fn new(window: &Rc<RulesWindow>, editing: &Editing) -> Self {
        let weak = Rc::downgrade(window);
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        let heading = gtk::Label::builder().xalign(0.0).build();
        heading.add_css_class("title-3");
        root.append(&heading);
        root.append(&strong("Which windows"));
        let (first, matcher) = match &editing.draft.matcher {
            MatcherDraft::Fields(fields) => {
                let (grid, matcher) = MatcherWidgets::new(&weak, fields);
                root.append(&grid);
                (matcher.app_id.clone().upcast(), Some(matcher))
            }
            MatcherDraft::Written(text) => {
                let (area, first) = written(&weak, text);
                root.append(&area);
                (first, None)
            }
        };
        root.append(&strong("What happens to them"));
        root.append(&keys(&weak, &mut editing.draft.clone()));
        Self {
            root,
            number: editing.number,
            heading,
            first,
            matcher,
        }
    }

    /// Returns what holds the fields, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns which editing the fields are for.
    pub(super) const fn number(&self) -> u64 {
        self.number
    }

    /// Gives the first field the focus.
    pub(super) fn focus(&self) {
        self.first.grab_focus();
    }

    /// Shows what changed from outside: which rule it is, a window picked,
    /// and the windows open.
    pub(super) fn show(&self, editing: &Editing, picking: &Picking, windows: &[OpenWindow]) {
        let heading = editing
            .draft
            .at
            .map_or_else(|| "New rule".to_owned(), |at| format!("Rule {}", at + 1));
        if self.heading.label() != heading {
            self.heading.set_label(&heading);
        }
        if let (Some(matcher), MatcherDraft::Fields(fields)) =
            (&self.matcher, &editing.draft.matcher)
        {
            matcher.show(fields, picking, windows);
        }
    }
}

impl MatcherWidgets {
    /// Returns the grid of the conditions `fields` say, and the fields that
    /// change from outside.
    fn new(window: &Weak<RulesWindow>, fields: &MatcherFields) -> (gtk::Grid, Self) {
        let grid = grid();
        let mut shown = fields.clone();
        let [app_id, title, _tag] =
            TEXT_CONDITIONS.map(|condition| text_row(window, &grid, condition, &mut shown));
        let (taking, matcher) = Self::taking(window, app_id, title);
        grid.attach(&label("Take from:"), 0, 3, 1, 1);
        grid.attach(&taking, 1, 3, 2, 1);
        grid.attach(&matcher.picked, 1, 4, 2, 1);
        let workspace_label = label("Workspace:");
        let workspace = entry(&fields.workspace, NUMBER_CHARACTERS * 2);
        workspace.set_halign(gtk::Align::Start);
        workspace.set_tooltip_text(Some("A number, or `current`; empty for any"));
        labelled_by(&workspace, &workspace_label);
        on_text(window, &workspace, |draft, typed| {
            if let Some(fields) = fields_of(draft) {
                fields.workspace = typed;
            }
        });
        grid.attach(&workspace_label, 0, 5, 1, 1);
        grid.attach(&workspace, 1, 5, 2, 1);
        grid.attach(&states(window, fields), 0, 6, 3, 1);
        (grid, matcher)
    }

    /// Returns the row that fills the application from an open window, and
    /// the fields it changes.
    fn taking(
        window: &Weak<RulesWindow>,
        app_id: gtk::Entry,
        title: gtk::Entry,
    ) -> (gtk::Box, Self) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS);
        let windows = gtk::StringList::new(&[OPEN_WINDOW]);
        let choosing = gtk::DropDown::builder().model(&windows).build();
        choosing.update_property(&[gtk::accessible::Property::Label("Take from an open window")]);
        let listed: Rc<RefCell<Vec<usize>>> = Rc::default();
        let weak = Weak::clone(window);
        let chosen_of = Rc::clone(&listed);
        choosing.connect_selected_notify(move |choosing| {
            let Some(at) = choosing.selected().checked_sub(1) else {
                return;
            };
            let at = usize::try_from(at).ok();
            let window_at = at.and_then(|at| chosen_of.borrow().get(at).copied());
            if let Some(window_at) = window_at {
                change(&weak, |rules| rules.take_application_of(window_at));
            }
            // Nothing stays chosen: the list is a way to fill the field.
            choosing.set_selected(0);
        });
        let pick = gtk::Button::builder()
            .label("Pick a window")
            .tooltip_text("Click a window to take its application id")
            .build();
        let weak = Weak::clone(window);
        pick.connect_clicked(move |_| change(&weak, Rules::pick));
        let waiting = gtk::Label::builder()
            .label("Click the window, or press Escape")
            .visible(false)
            .build();
        row.append(&choosing);
        row.append(&pick);
        row.append(&waiting);
        let picked = gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS);
        picked.set_visible(false);
        let picked_title = label("");
        picked_title.add_css_class("dim-label");
        let use_title = gtk::Button::with_label("Use title");
        let weak = Weak::clone(window);
        use_title.connect_clicked(move |_| change(&weak, Rules::use_picked_title));
        picked.append(&picked_title);
        picked.append(&use_title);
        (
            row,
            Self {
                app_id,
                title,
                windows,
                listed,
                pick,
                waiting,
                picked,
                picked_title,
            },
        )
    }

    /// Shows what changed from outside.
    fn show(&self, fields: &MatcherFields, picking: &Picking, windows: &[OpenWindow]) {
        set_text(&self.app_id, &fields.app_id.text);
        set_text(&self.title, &fields.title.text);
        let listed: Vec<usize> = windows
            .iter()
            .enumerate()
            .filter(|(_, window)| !window.app_id.is_empty())
            .map(|(at, _)| at)
            .collect();
        let words: Vec<String> = listed
            .iter()
            .map(|at| format!("{} — {}", windows[*at].app_id, windows[*at].title))
            .collect();
        let shown: Vec<String> = (1..self.windows.n_items())
            .filter_map(|at| self.windows.string(at).map(String::from))
            .collect();
        if shown != words {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            self.windows.splice(1, self.windows.n_items() - 1, &words);
        }
        *self.listed.borrow_mut() = listed;
        self.pick.set_visible(!picking.is_waiting);
        self.waiting.set_visible(picking.is_waiting);
        self.picked.set_visible(picking.picked.is_some());
        if let Some(window) = &picking.picked {
            self.picked_title
                .set_label(&format!("Picked: {}", window.title));
        }
    }
}

/// Adds to `grid` the field of `condition`, as `fields` say it, with whether
/// it is a regular expression; returns the field.
fn text_row(
    window: &Weak<RulesWindow>,
    grid: &gtk::Grid,
    condition: TextCondition,
    fields: &mut MatcherFields,
) -> gtk::Entry {
    let TextCondition { row, name, field } = condition;
    let text = field(fields).clone();
    let label = label(name);
    let typing = entry(&text.text, TEXT_CHARACTERS);
    labelled_by(&typing, &label);
    typing.set_hexpand(true);
    on_text(window, &typing, move |draft, typed| {
        if let Some(fields) = fields_of(draft) {
            field(fields).text = typed;
        }
    });
    let is_regex = gtk::CheckButton::builder()
        .label("Regular expression")
        .active(text.is_regex)
        .build();
    let weak = Weak::clone(window);
    is_regex.connect_toggled(move |check| {
        let is_active = check.is_active();
        edit_draft(&weak, |draft| {
            if let Some(fields) = fields_of(draft) {
                field(fields).is_regex = is_active;
            }
        });
    });
    grid.attach(&label, 0, row, 1, 1);
    grid.attach(&typing, 1, row, 1, 1);
    grid.attach(&is_regex, 2, row, 1, 1);
    typing
}

/// Returns the drop-downs of the states a window must be in.
fn states(window: &Weak<RulesWindow>, fields: &MatcherFields) -> gtk::FlowBox {
    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(SPACING_PIXELS.unsigned_abs() * 2)
        .row_spacing(SPACING_PIXELS.unsigned_abs())
        .max_children_per_line(u32::try_from(MatcherFields::STATES.len()).unwrap_or(u32::MAX))
        .build();
    let titles: Vec<&str> = State::ALL.iter().map(|state| state.title()).collect();
    for (at, ((_, name, _), state)) in MatcherFields::STATES.iter().zip(fields.states).enumerate() {
        let pair = gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS);
        let label = label(name);
        let choosing = gtk::DropDown::from_strings(&titles);
        choosing.set_selected(position(State::ALL.iter().position(|each| *each == state)));
        labelled_by(&choosing, &label);
        let weak = Weak::clone(window);
        choosing.connect_selected_notify(move |choosing| {
            let chosen = index(choosing.selected()).and_then(|at| State::ALL.get(at).copied());
            edit_draft(&weak, |draft| {
                if let (Some(fields), Some(chosen)) = (fields_of(draft), chosen) {
                    fields.states[at] = chosen;
                }
            });
        });
        pair.append(&label);
        pair.append(&choosing);
        flow.append(&pair);
    }
    flow
}

/// Returns the field for a form of matcher the fields cannot say, as the
/// file writes it, and the part that takes the focus.
fn written(window: &Weak<RulesWindow>, text: &str) -> (gtk::Box, gtk::Widget) {
    let area = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
    let label = label("Match (as the file writes it):");
    let view = gtk::TextView::builder().monospace(true).build();
    view.buffer().set_text(text);
    labelled_by(&view, &label);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&view)
        .min_content_height(WRITTEN_LINES * WRITTEN_LINE_PIXELS)
        .has_frame(true)
        .build();
    let weak = Weak::clone(window);
    view.buffer().connect_changed(move |buffer| {
        let typed = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        edit_draft(&weak, |draft| {
            if let MatcherDraft::Written(text) = &mut draft.matcher {
                *text = typed;
            }
        });
    });
    area.append(&label);
    area.append(&scrolled);
    (area, view.upcast())
}

/// Returns the keys a rule can set, by group: whether it sets each, its
/// value if so, and what it does.
fn keys(window: &Weak<RulesWindow>, draft: &mut RuleDraft) -> gtk::Grid {
    // One grid for every group, so the values and explanations line up.
    let grid = grid();
    let mut row = 0;
    for group in KeyGroup::ALL {
        let title = label(group.title());
        title.add_css_class("dim-label");
        grid.attach(&title, 0, row, 3, 1);
        row += 1;
        for spec in KEYS.iter().filter(|spec| spec.group == group) {
            key(window, &grid, row, spec, draft);
            row += 1;
        }
    }
    grid
}

/// Adds the row of `spec` to `grid`, at `row`.
fn key(
    window: &Weak<RulesWindow>,
    grid: &gtk::Grid,
    row: i32,
    spec: &'static KeySpec,
    draft: &mut RuleDraft,
) {
    let set = gtk::CheckButton::builder()
        .label(spec.title)
        .active(draft.sets(spec))
        .build();
    let place = KeyValue {
        window: Weak::clone(window),
        holder: gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS),
        spec,
        named: set.clone(),
    };
    if let Some(field) = draft.field(spec) {
        place.show(field);
    }
    let explanation = gtk::Label::builder()
        .label(spec.explanation)
        .xalign(0.0)
        .wrap(true)
        .hexpand(true)
        .build();
    explanation.add_css_class("dim-label");
    grid.attach(&set, 0, row, 1, 1);
    grid.attach(&place.holder, 1, row, 1, 1);
    grid.attach(&explanation, 2, row, 1, 1);
    set.connect_toggled(move |set| {
        let is_set = set.is_active();
        let mut field = None;
        edit_draft(&place.window, |draft| {
            draft.set(place.spec, is_set);
            field = draft.field(place.spec).cloned();
        });
        place.clear();
        if let Some(field) = &field {
            place.show(field);
        }
    });
}

/// Where the value of a key a rule sets is shown, and changed.
#[derive(Debug, Clone)]
struct KeyValue {
    /// The window whose rule it is.
    window: Weak<RulesWindow>,
    /// What holds the value's fields.
    holder: gtk::Box,
    /// The key.
    spec: &'static KeySpec,
    /// The box that sets the key, which names the fields.
    named: gtk::CheckButton,
}

impl KeyValue {
    /// Takes the fields away, as when the key is no longer set.
    fn clear(&self) {
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
    }

    /// Shows the fields of `field`.
    fn show(&self, field: &Field) {
        match field {
            Field::Flag(is_on) => {
                let current = if *is_on { YES } else { NO };
                let offered = Offered {
                    words: &[YES, NO],
                    current,
                };
                self.holder.append(&self.choice(offered, |field, word| {
                    if let Field::Flag(is_on) = field {
                        *is_on = word == YES;
                    }
                }));
            }
            Field::Choice(word) => {
                if let FieldKind::Choice(words) = self.spec.kind {
                    let offered = Offered {
                        words,
                        current: word,
                    };
                    self.holder.append(&self.choice(offered, |field, chosen| {
                        if let Field::Choice(word) = field {
                            chosen.clone_into(word);
                        }
                    }));
                }
            }
            Field::Text(text) => {
                let typing = entry(text, NUMBER_CHARACTERS * 2);
                labelled_by(&typing, &self.named);
                self.on_text(&typing, |field, typed| {
                    if let Field::Text(text) = field {
                        *text = typed;
                    }
                });
                self.holder.append(&typing);
            }
            Field::Placement { way, cell } => self.placement(way, cell),
            Field::Position { anchor, x, y } => {
                let offered = Offered {
                    words: &Field::ANCHORS,
                    current: anchor,
                };
                self.holder.append(&self.choice(offered, |field, chosen| {
                    if let Field::Position { anchor, .. } = field {
                        chosen.clone_into(anchor);
                    }
                }));
                self.pair([
                    Labeled {
                        label: "x:",
                        text: x,
                    },
                    Labeled {
                        label: "y:",
                        text: y,
                    },
                ]);
            }
            Field::Pair(first, second) => {
                let (one, other) = if self.spec.kind == FieldKind::Alpha {
                    ("focused:", "unfocused:")
                } else {
                    ("width:", "height:")
                };
                self.pair([
                    Labeled {
                        label: one,
                        text: first,
                    },
                    Labeled {
                        label: other,
                        text: second,
                    },
                ]);
            }
        }
    }

    /// Shows the fields of a placement: the `way`, and the tile's `cell`,
    /// shown while the way is a tile.
    fn placement(&self, way: &str, cell: &str) {
        let cell_label = label("x y width height:");
        let cell_typing = entry(cell, NUMBER_CHARACTERS * 3);
        cell_typing.set_tooltip_text(Some("In thousandths of the screen"));
        labelled_by(&cell_typing, &cell_label);
        let is_tile = way == Field::TILE;
        cell_label.set_visible(is_tile);
        cell_typing.set_visible(is_tile);
        let shown = [
            cell_label.clone().upcast::<gtk::Widget>(),
            cell_typing.clone().upcast(),
        ];
        let offered = Offered {
            words: &Field::PLACEMENTS,
            current: way,
        };
        let choosing = self.choice(offered, move |field, chosen| {
            if let Field::Placement { way, .. } = field {
                chosen.clone_into(way);
            }
            for widget in &shown {
                widget.set_visible(chosen == Field::TILE);
            }
        });
        self.on_text(&cell_typing, |field, typed| {
            if let Field::Placement { cell, .. } = field {
                *cell = typed;
            }
        });
        self.holder.append(&choosing);
        self.holder.append(&cell_label);
        self.holder.append(&cell_typing);
    }

    /// Shows two labeled fields of numbers, the last two of a position or
    /// the two of a pair.
    fn pair(&self, fields: [Labeled<'_>; 2]) {
        for (at, Labeled { label: name, text }) in fields.into_iter().enumerate() {
            let label = label(name);
            let typing = entry(text, NUMBER_CHARACTERS);
            labelled_by(&typing, &label);
            self.on_text(&typing, move |field, typed| match (field, at) {
                (Field::Position { x, .. } | Field::Pair(x, _), 0) => *x = typed,
                (Field::Position { y, .. } | Field::Pair(_, y), _) => *y = typed,
                _ => {}
            });
            self.holder.append(&label);
            self.holder.append(&typing);
        }
    }

    /// Returns a drop-down of what is `offered`, which gives the field the
    /// word chosen, through `chosen`.
    fn choice(
        &self,
        offered: Offered<'_>,
        chosen: impl Fn(&mut Field, &str) + 'static,
    ) -> gtk::DropDown {
        let Offered { words, current } = offered;
        let choosing = gtk::DropDown::from_strings(words);
        choosing.set_selected(position(words.iter().position(|word| *word == current)));
        labelled_by(&choosing, &self.named);
        let weak = Weak::clone(&self.window);
        let spec = self.spec;
        let words = words.to_vec();
        choosing.connect_selected_notify(move |choosing| {
            let Some(word) = index(choosing.selected()).and_then(|at| words.get(at)) else {
                return;
            };
            edit_draft(&weak, |draft| {
                if let Some(field) = draft.field(spec) {
                    chosen(field, word);
                }
            });
        });
        choosing
    }

    /// Writes what is typed in `typing` into the field, through `typed`, and
    /// applies the rule on Enter.
    fn on_text(&self, typing: &gtk::Entry, typed: impl Fn(&mut Field, String) + 'static) {
        let spec = self.spec;
        on_text(&self.window, typing, move |draft, text| {
            if let Some(field) = draft.field(spec) {
                typed(field, text);
            }
        });
    }
}

/// Writes what is typed in `typing` into the rule through `typed`, and
/// applies the rule on Enter.
fn on_text(
    window: &Weak<RulesWindow>,
    typing: &gtk::Entry,
    typed: impl Fn(&mut RuleDraft, String) + 'static,
) {
    let weak = Weak::clone(window);
    typing.connect_changed(move |typing| {
        let text = typing.text().to_string();
        edit_draft(&weak, |draft| typed(draft, text));
    });
    let weak = Weak::clone(window);
    typing.connect_activate(move |_| change(&weak, |rules| rules.act(Asked::Apply)));
}

/// Returns the conditions of `draft`, if fields say them.
const fn fields_of(draft: &mut RuleDraft) -> Option<&mut MatcherFields> {
    match &mut draft.matcher {
        MatcherDraft::Fields(fields) => Some(fields),
        MatcherDraft::Written(_) => None,
    }
}

/// Changes the rule being edited through `edit`, if the window is still
/// open.
fn edit_draft(window: &Weak<RulesWindow>, edit: impl FnOnce(&mut RuleDraft)) {
    if let Some(window) = window.upgrade() {
        window.edit_draft(edit);
    }
}

/// Sets the text of `entry` to `text`, unless it says that already, which
/// would move its cursor.
fn set_text(entry: &gtk::Entry, text: &str) {
    if entry.text() != text {
        entry.set_text(text);
    }
}

/// Returns a grid of labels and fields.
fn grid() -> gtk::Grid {
    gtk::Grid::builder()
        .row_spacing(SPACING_PIXELS)
        .column_spacing(SPACING_PIXELS * 2)
        .build()
}

/// Returns a label of `words`, at the start of its place.
fn label(words: &str) -> gtk::Label {
    gtk::Label::builder().label(words).xalign(0.0).build()
}

/// Returns a heading of a part of the fields.
fn strong(words: &str) -> gtk::Label {
    let label = label(words);
    label.add_css_class("heading");
    label
}

/// Returns a one-line field of `text`, `characters` wide.
fn entry(text: &str, characters: i32) -> gtk::Entry {
    gtk::Entry::builder()
        .text(text)
        .width_chars(characters)
        .build()
}

/// Has `widget` named by `label` for a screen reader.
fn labelled_by(widget: &impl IsA<gtk::Accessible>, label: &impl IsA<gtk::Accessible>) {
    widget.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label
        .upcast_ref::<gtk::Accessible>(
    )])]);
}

/// Returns the place in a drop-down of what is at `at` of its list; the
/// first if nothing is.
fn position(at: Option<usize>) -> u32 {
    at.and_then(|at| u32::try_from(at).ok()).unwrap_or(0)
}

/// Returns where in its list what a drop-down chose is.
fn index(selected: u32) -> Option<usize> {
    usize::try_from(selected).ok()
}
