//! The GTK control for each kind of setting.
//!
//! A [`SettingControl`] is one setting's control for its kind, with a Set box
//! for one that may be left unset, its unit, a Reset button, and a note on the
//! value chosen. It tells the edit the person makes; [`SettingControl::show`]
//! brings it up to date with the value vaht says, in place, so a spin button
//! held down keeps stepping and a field being typed in keeps what is typed.
//! Every control is labeled by the setting's name, which is what a screen
//! reader reads.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use serde_json::Value;
use vaht_ipc::{ConfigEdit, ConfigPath};
use vaht_settings_model::{Alternative, Setting, SettingKind, Shape};

use crate::ordered_list::OrderedList;
use crate::widgets::{self, Choice, ChoiceList, column, labeled_by, row};

/// How wide a line of text is, in characters.
const TEXT_CHARACTERS: i32 = 24;

/// How far a decimal with no bound of its own reaches either way: far past
/// any setting's use, short of where a spin button loses its precision.
const DECIMAL_REACH: f64 = 1e9;

/// How much an arrow steps a decimal.
const DECIMAL_STEP: f64 = 0.01;

/// How many places after the point a decimal shows: as many as a step has.
const DECIMAL_PLACES: u32 = 2;

/// How many lines a value written as JSON shows.
const JSON_LINES: i32 = 3;

/// What a control tells of the value the person chose.
type Chosen = Rc<dyn Fn(Value)>;

/// What each way of writing a value said when the person last chose another,
/// so choosing it again brings that back.
type Remembered = Rc<RefCell<HashMap<WayOf, Value>>>;

/// One way of writing the value at one place.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WayOf {
    /// Where the value is, as text.
    at: String,
    /// Which way, by its place among the ways.
    way: usize,
}

/// One setting's control, with its Set box, unit, Reset button and note.
pub(crate) struct SettingControl {
    /// What holds it all: the line of the control, then the note.
    root: gtk::Box,
    /// Whether it is set, for a setting that may be left unset.
    set: gtk::CheckButton,
    /// Where the control goes.
    holder: gtk::Box,
    /// The control, while it is shown.
    control: RefCell<Option<Control>>,
    /// Puts the setting back to its default.
    reset: gtk::Button,
    /// What the value chosen means.
    note: gtk::Label,
    /// The setting.
    setting: Setting,
    /// What names the setting.
    named_by: gtk::Label,
    /// The names there are, for a setting that names a file.
    names: RefCell<Vec<String>>,
    /// What is told of each edit.
    edited: Rc<dyn Fn(ConfigEdit)>,
    /// What the ways of writing its values said last.
    remembered: Remembered,
}

impl std::fmt::Debug for SettingControl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SettingControl")
            .field("setting", &self.setting.path)
            .finish_non_exhaustive()
    }
}

impl SettingControl {
    /// Returns the control of `setting`, named by `named_by`, which tells
    /// `edited` each edit made.
    pub(crate) fn new(
        setting: &Setting,
        named_by: &gtk::Label,
        edited: impl Fn(ConfigEdit) + 'static,
    ) -> Self {
        let edited: Rc<dyn Fn(ConfigEdit)> = Rc::new(edited);
        let root = column();
        let line = row();
        let set = gtk::CheckButton::with_label("Set");
        labeled_by(&set, named_by);
        let path = setting.path.clone();
        let starting = setting.kind.starting_value();
        let told = Rc::clone(&edited);
        set.connect_toggled(move |set| {
            told(if set.is_active() {
                ConfigEdit::Set {
                    path: path.clone(),
                    value: starting.clone(),
                }
            } else {
                ConfigEdit::Unset { path: path.clone() }
            });
        });
        let holder = row();
        let unit = widgets::dim(setting.unit.unwrap_or_default());
        unit.set_visible(setting.unit.is_some());
        let reset = gtk::Button::builder()
            .label("Reset")
            .tooltip_text("Back to the default")
            .valign(gtk::Align::Start)
            .build();
        let path = setting.path.clone();
        let told = Rc::clone(&edited);
        reset.connect_clicked(move |_| told(ConfigEdit::Unset { path: path.clone() }));
        line.append(&set);
        line.append(&holder);
        line.append(&unit);
        line.append(&reset);
        let note = widgets::dim("");
        note.set_visible(false);
        root.append(&line);
        root.append(&note);
        Self {
            root,
            set,
            holder,
            control: RefCell::default(),
            reset,
            note,
            setting: setting.clone(),
            named_by: named_by.clone(),
            names: RefCell::default(),
            edited,
            remembered: Rc::default(),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `value`, what the setting says now (none if it is not set);
    /// `is_default` says it is what vaht defaults to, which leaves nothing to
    /// reset. `names` are the names there are, for one that names a file.
    pub(crate) fn show(&self, value: Option<&Value>, is_default: bool, names: &[String]) {
        let kind = &self.setting.kind;
        // A name picks from a list, set or not: choosing sets it, and Reset
        // unsets it, so it has no Set box.
        let names_a_file = matches!(kind, SettingKind::Name(_));
        self.set
            .set_visible(self.setting.is_optional && !names_a_file);
        self.set.set_active(value.is_some());
        names.clone_into(&mut self.names.borrow_mut());
        let is_shown = value.is_some() || names_a_file;
        let mut control = self.control.borrow_mut();
        if is_shown && control.is_none() {
            let path = self.setting.path.clone();
            let told = Rc::clone(&self.edited);
            let made = Control::new(
                &Making {
                    path: &self.setting.path,
                    kind,
                    named_by: &self.named_by,
                    remembered: &self.remembered,
                },
                Rc::new(move |value| {
                    told(ConfigEdit::Set {
                        path: path.clone(),
                        value,
                    });
                }),
            );
            self.holder.append(made.widget());
            *control = Some(made);
        } else if !is_shown && let Some(old) = control.take() {
            self.holder.remove(old.widget());
        }
        if let Some(control) = &*control {
            control.show(value.unwrap_or(&Value::Null), names);
        }
        self.reset.set_visible(!is_default);
        widgets::show_words(&self.note, value.and_then(|value| kind.note(value)));
    }
}

/// What a control is made of: where its value is, its kind, what names it,
/// and what the ways of writing values said.
#[derive(Clone, Copy)]
struct Making<'made> {
    /// Where its value is.
    path: &'made ConfigPath,
    /// What kind of value it is.
    kind: &'made SettingKind,
    /// What names it, for a screen reader.
    named_by: &'made gtk::Label,
    /// What the ways of writing values said last.
    remembered: &'made Remembered,
}

impl<'made> Making<'made> {
    /// Returns what a control for a value inside this one, at `path`, of
    /// `kind`, is made of.
    fn inside<'inner>(&self, path: &'inner ConfigPath, kind: &'inner SettingKind) -> Making<'inner>
    where
        'made: 'inner,
    {
        Making {
            path,
            kind,
            named_by: self.named_by,
            remembered: self.remembered,
        }
    }

    /// Returns the path of `part`, a name inside the value at this path.
    fn child(&self, part: &str) -> ConfigPath {
        ConfigPath::from_parts(
            self.path
                .parts()
                .iter()
                .cloned()
                .chain([part.to_owned()])
                .collect(),
        )
        .unwrap_or_else(|| self.path.clone())
    }
}

/// The control for a value of one kind.
enum Control {
    /// On or off.
    Toggle(gtk::Switch),
    /// A number, perhaps with a unit after it.
    Number(gtk::Box, gtk::SpinButton),
    /// A line of text.
    Text(gtk::Entry, Rc<RefCell<String>>),
    /// The name of a file, of those there are; none while it is unset.
    Name(ChoiceList<Option<String>>),
    /// One word of several.
    Word(ChoiceList<String>, Vec<String>),
    /// One of several ways of writing a value.
    Alternatives(Rc<AlternativesControl>),
    /// A list of values of one kind.
    List(Rc<ListControl>),
    /// Values of one kind by name.
    Mapping(Rc<MappingControl>),
    /// Anything else, as JSON.
    Json(JsonControl),
    /// Nothing: the window draws a scope's settings itself.
    Nothing(gtk::Box),
}

impl Control {
    /// Returns the control of `making`, which tells `chosen` the value the
    /// person chooses.
    fn new(making: &Making<'_>, chosen: Chosen) -> Self {
        match making.kind {
            SettingKind::Toggle => {
                let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
                labeled_by(&switch, making.named_by);
                switch.connect_active_notify(move |switch| chosen(Value::Bool(switch.is_active())));
                Self::Toggle(switch)
            }
            SettingKind::Whole {
                minimum,
                maximum,
                unit,
            } => {
                let clamp = |bound: i64| bound.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "clamped within i32, which an f64 holds exactly"
                )]
                let bound =
                    |bound: Option<i64>, or: i32| clamp(bound.unwrap_or(i64::from(or))) as f64;
                let spin = gtk::SpinButton::with_range(
                    bound(*minimum, i32::MIN),
                    bound(*maximum, i32::MAX),
                    1.0,
                );
                spin.set_digits(0);
                Self::number(
                    making,
                    spin,
                    unit.as_deref(),
                    move |spin| Value::from(i64::from(spin.value_as_int())),
                    chosen,
                )
            }
            SettingKind::Decimal { minimum, maximum } => {
                let spin = gtk::SpinButton::with_range(
                    minimum.unwrap_or(-DECIMAL_REACH),
                    maximum.unwrap_or(DECIMAL_REACH),
                    DECIMAL_STEP,
                );
                spin.set_digits(DECIMAL_PLACES);
                Self::number(
                    making,
                    spin,
                    None,
                    |spin| {
                        serde_json::Number::from_f64(spin.value())
                            .map_or(Value::Null, Value::Number)
                    },
                    chosen,
                )
            }
            SettingKind::Text => {
                let entry = widgets::entry("", TEXT_CHARACTERS);
                labeled_by(&entry, making.named_by);
                let shown = Rc::new(RefCell::new(String::new()));
                let known = Rc::clone(&shown);
                widgets::on_entered(&entry, move |text| {
                    if *known.borrow() != text {
                        chosen(Value::String(text));
                    }
                });
                Self::Text(entry, shown)
            }
            SettingKind::Name(_) => {
                let list = ChoiceList::new(move |name: Option<String>| {
                    if let Some(name) = name {
                        chosen(Value::String(name));
                    }
                });
                labeled_by(list.widget(), making.named_by);
                Self::Name(list)
            }
            SettingKind::Choice(choices) => {
                let list = ChoiceList::new(move |word: String| chosen(Value::String(word)));
                labeled_by(list.widget(), making.named_by);
                Self::Word(
                    list,
                    choices.iter().map(|choice| choice.value.clone()).collect(),
                )
            }
            SettingKind::Alternatives(alternatives) => {
                Self::Alternatives(AlternativesControl::new(making, alternatives, chosen))
            }
            SettingKind::List(item) => Self::List(ListControl::new(making, item, chosen)),
            SettingKind::Mapping(item) => Self::Mapping(MappingControl::new(making, item, chosen)),
            SettingKind::Raw => Self::Json(JsonControl::new(making, chosen)),
            SettingKind::Scopes(_) => Self::Nothing(row()),
        }
    }

    /// Returns the control of a number in `spin`, `unit` after it, which
    /// tells `chosen` the value `read` reads from it.
    fn number(
        making: &Making<'_>,
        spin: gtk::SpinButton,
        unit: Option<&str>,
        read: impl Fn(&gtk::SpinButton) -> Value + 'static,
        chosen: Chosen,
    ) -> Self {
        labeled_by(&spin, making.named_by);
        spin.set_numeric(true);
        spin.connect_value_changed(move |spin| chosen(read(spin)));
        let line = row();
        line.append(&spin);
        if let Some(unit) = unit {
            line.append(&widgets::dim(unit));
        }
        Self::Number(line, spin)
    }

    /// Returns the control, to place in a window.
    fn widget(&self) -> &gtk::Widget {
        match self {
            Self::Toggle(switch) => switch.upcast_ref(),
            Self::Number(line, _) | Self::Nothing(line) => line.upcast_ref(),
            Self::Text(entry, _) => entry.upcast_ref(),
            Self::Name(list) => list.widget().upcast_ref(),
            Self::Word(list, _) => list.widget().upcast_ref(),
            Self::Alternatives(control) => control.root.upcast_ref(),
            Self::List(control) => control.root.upcast_ref(),
            Self::Mapping(control) => control.root.upcast_ref(),
            Self::Json(control) => control.root.upcast_ref(),
        }
    }

    /// Shows `current`, the value now; `names` are the names there are, for
    /// one that names a file.
    fn show(&self, current: &Value, names: &[String]) {
        match self {
            Self::Toggle(switch) => {
                let is_on = current.as_bool().unwrap_or(false);
                // Setting a switch ends its slide, even to what it is.
                if switch.is_active() != is_on {
                    switch.set_active(is_on);
                }
            }
            Self::Number(_, spin) => {
                let number = current.as_f64().unwrap_or(0.0);
                // Setting a spin button writes its text anew, even to what
                // it is, which would undo what is being typed.
                if (spin.value() - number).abs() > f64::EPSILON {
                    spin.set_value(number);
                }
            }
            Self::Text(entry, shown) => {
                let text = current.as_str().unwrap_or_default();
                text.clone_into(&mut shown.borrow_mut());
                widgets::show_text(entry, text);
            }
            Self::Name(list) => {
                let now = current.as_str().map(str::to_owned);
                let choices = now
                    .is_none()
                    .then(|| Choice::of(None, "(default)"))
                    .into_iter()
                    .chain(
                        names
                            .iter()
                            .map(|name| Choice::of(Some(name.clone()), name)),
                    )
                    .collect();
                list.show(choices, &now);
            }
            Self::Word(list, words) => {
                let now = current.as_str().unwrap_or_default().to_owned();
                let mut choices: Vec<Choice<String>> = words
                    .iter()
                    .map(|word| Choice::of(word.clone(), word))
                    .collect();
                if !words.contains(&now) {
                    choices.insert(0, Choice::of(now.clone(), &now));
                }
                list.show(choices, &now);
            }
            Self::Alternatives(control) => control.show(current, names),
            Self::List(control) => control.show(current, names),
            Self::Mapping(control) => control.show(current, names),
            Self::Json(control) => control.show(current),
            Self::Nothing(_) => {}
        }
    }
}

/// A value written one of several ways: a list says which, and beside it is
/// the control for the way chosen.
struct AlternativesControl {
    /// What holds the list and the control.
    root: gtk::Box,
    /// Which way.
    list: ChoiceList<usize>,
    /// The ways.
    alternatives: Vec<Alternative>,
    /// Where the control for the way chosen goes.
    holder: gtk::Box,
    /// That control, and which way it is for.
    inner: RefCell<Option<(usize, Control)>>,
    /// Where the value is.
    path: ConfigPath,
    /// What names it.
    named_by: gtk::Label,
    /// What the ways said last.
    remembered: Remembered,
    /// The value now.
    current: Rc<RefCell<Value>>,
    /// What is told of the value chosen.
    chosen: Chosen,
}

impl AlternativesControl {
    /// Returns the control of `making`, written one of `alternatives`.
    fn new(making: &Making<'_>, alternatives: &[Alternative], chosen: Chosen) -> Rc<Self> {
        Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let weak = std::rc::Weak::clone(weak);
            let list = ChoiceList::new(move |index: usize| {
                if let Some(control) = weak.upgrade() {
                    control.choose(index);
                }
            });
            labeled_by(list.widget(), making.named_by);
            let root = row();
            let holder = row();
            root.append(list.widget());
            root.append(&holder);
            Self {
                root,
                list,
                alternatives: alternatives.to_vec(),
                holder,
                inner: RefCell::default(),
                path: making.path.clone(),
                named_by: making.named_by.clone(),
                remembered: Rc::clone(making.remembered),
                current: Rc::new(RefCell::new(Value::Null)),
                chosen,
            }
        })
    }

    /// Returns which way `value` is written.
    fn active(&self, value: &Value) -> Option<usize> {
        self.alternatives
            .iter()
            .position(|alternative| alternative.is(value))
    }

    /// Chooses the way at `index`: it says what it said when it was left,
    /// else what the schema suggests; the way left keeps what it said.
    fn choose(&self, index: usize) {
        let current = self.current.borrow().clone();
        let at = self.path.to_string();
        let active = self.active(&current);
        if active == Some(index) {
            return;
        }
        if let Some(left) = active {
            self.remembered.borrow_mut().insert(
                WayOf {
                    at: at.clone(),
                    way: left,
                },
                current,
            );
        }
        let value = self
            .remembered
            .borrow()
            .get(&WayOf { at, way: index })
            .cloned()
            .or_else(|| {
                self.alternatives
                    .get(index)
                    .map(Alternative::starting_value)
            });
        if let Some(value) = value {
            (self.chosen)(value);
        }
    }

    /// Shows `current`.
    fn show(&self, current: &Value, names: &[String]) {
        current.clone_into(&mut self.current.borrow_mut());
        let active = self.active(current);
        let choices = self
            .alternatives
            .iter()
            .enumerate()
            .map(|(index, alternative)| Choice::of(index, &alternative.label))
            .collect();
        self.list.show(choices, &active.unwrap_or(usize::MAX));
        let mut inner = self.inner.borrow_mut();
        if inner.as_ref().map(|(index, _)| *index) != active {
            if let Some((_, old)) = inner.take() {
                self.holder.remove(old.widget());
            }
            *inner = active.and_then(|index| self.inner_control(index));
            if let Some((_, control)) = &*inner {
                self.holder.append(control.widget());
            }
        }
        let Some((index, control)) = &*inner else {
            return;
        };
        match &self.alternatives[*index].shape {
            Shape::Exact(_) => {}
            Shape::Value(_) => control.show(current, names),
            Shape::Field { key, .. } => {
                control.show(current.get(key).unwrap_or(&Value::Null), names);
            }
        }
    }

    /// Returns the control for the way at `index`, if it has one.
    fn inner_control(&self, index: usize) -> Option<(usize, Control)> {
        let path = ConfigPath::from_parts(
            self.path
                .parts()
                .iter()
                .cloned()
                .chain(["#".to_owned()])
                .collect(),
        )
        .unwrap_or_else(|| self.path.clone());
        let making = |kind| Making {
            path: &path,
            kind,
            named_by: &self.named_by,
            remembered: &self.remembered,
        };
        let chosen = Rc::clone(&self.chosen);
        let control = match &self.alternatives.get(index)?.shape {
            Shape::Exact(_) => return None,
            Shape::Value(kind) => Control::new(&making(kind), chosen),
            Shape::Field { key, kind } => {
                let key = key.clone();
                Control::new(
                    &making(kind),
                    Rc::new(move |value| {
                        chosen(Value::Object(serde_json::Map::from_iter([(
                            key.clone(),
                            value,
                        )])));
                    }),
                )
            }
        };
        Some((index, control))
    }
}

/// A list of values of one kind, each with the control for its kind.
///
/// Numbers sit in one row, with buttons to add one and take the last away.
/// Other values are an [`OrderedList`]: one is chosen, and buttons above the
/// list add, move and remove. It tells the whole list when it changes.
struct ListControl {
    /// What holds the items and the buttons.
    root: gtk::Box,
    /// The list of values other than numbers.
    ordered: Option<Rc<OrderedList>>,
    /// Whether the items' controls are made yet.
    is_made: Cell<bool>,
    /// The items' controls, made anew when their number changes.
    items: RefCell<Vec<Control>>,
    /// The values now.
    current: Rc<RefCell<Vec<Value>>>,
    /// What each item is.
    item: SettingKind,
    /// Where the list is.
    path: ConfigPath,
    /// What names it.
    named_by: gtk::Label,
    /// What the ways of writing an item said last.
    remembered: Remembered,
    /// What is told of the list chosen.
    chosen: Chosen,
    /// Itself, for the buttons it makes.
    me: std::rc::Weak<Self>,
}

impl ListControl {
    /// Returns the control of `making`, a list of `item`.
    fn new(making: &Making<'_>, item: &SettingKind, chosen: Chosen) -> Rc<Self> {
        let is_compact = matches!(
            item,
            SettingKind::Whole { .. } | SettingKind::Decimal { .. }
        );
        Rc::new_cyclic(|me: &std::rc::Weak<Self>| {
            let ordered = (!is_compact).then(|| {
                let add = gtk::Button::with_label("Add");
                let starting = item.starting_value();
                let list = std::rc::Weak::clone(me);
                add.connect_clicked(move |_| {
                    if let Some(list) = list.upgrade() {
                        list.change(|items| {
                            items.push(starting.clone());
                            true
                        });
                    }
                });
                let moving = std::rc::Weak::clone(me);
                let removing = std::rc::Weak::clone(me);
                OrderedList::new(
                    &add,
                    move |from, to| {
                        if let Some(list) = moving.upgrade() {
                            list.change(|items| {
                                let is_moved = from < items.len() && to < items.len();
                                if is_moved {
                                    items.swap(from, to);
                                }
                                is_moved
                            });
                        }
                    },
                    move |at| {
                        if let Some(list) = removing.upgrade() {
                            list.change(|items| {
                                let is_removed = at < items.len();
                                if is_removed {
                                    items.remove(at);
                                }
                                is_removed
                            });
                        }
                    },
                )
            });
            let root = if is_compact { row() } else { column() };
            if let Some(ordered) = &ordered {
                root.append(ordered.widget());
            }
            Self {
                root,
                ordered,
                is_made: Cell::new(false),
                items: RefCell::default(),
                current: Rc::default(),
                item: item.clone(),
                path: making.path.clone(),
                named_by: making.named_by.clone(),
                remembered: Rc::clone(making.remembered),
                chosen,
                me: std::rc::Weak::clone(me),
            }
        })
    }

    /// Tells the list with `change` made to it.
    fn change(&self, change: impl FnOnce(&mut Vec<Value>) -> bool) {
        let mut items = self.current.borrow().clone();
        if change(&mut items) {
            (self.chosen)(Value::Array(items));
        }
    }

    /// Shows `current`.
    fn show(&self, current: &Value, names: &[String]) {
        let values = current.as_array().cloned().unwrap_or_default();
        if values.len() != self.items.borrow().len() || !self.is_made.replace(true) {
            self.make(values.len());
        }
        for (control, value) in self.items.borrow().iter().zip(&values) {
            control.show(value, names);
        }
        *self.current.borrow_mut() = values;
    }

    /// Makes the controls of `count` items anew, and for numbers the
    /// buttons after them.
    fn make(&self, count: usize) {
        if self.ordered.is_none() {
            widgets::clear(&self.root);
        }
        let making = Making {
            path: &self.path,
            kind: &self.item,
            named_by: &self.named_by,
            remembered: &self.remembered,
        };
        let mut items = Vec::new();
        for at in 0..count {
            let path = making.child(&at.to_string());
            let me = std::rc::Weak::clone(&self.me);
            let control = Control::new(
                &making.inside(&path, &self.item),
                Rc::new(move |value| {
                    if let Some(list) = me.upgrade() {
                        list.change(|items| items.get_mut(at).map(|item| *item = value).is_some());
                    }
                }),
            );
            if self.ordered.is_none() {
                self.root.append(control.widget());
            }
            items.push(control);
        }
        if let Some(ordered) = &self.ordered {
            let widgets: Vec<gtk::Widget> = items
                .iter()
                .map(|control| control.widget().clone())
                .collect();
            ordered.set_items(&widgets);
        } else {
            let starting = self.item.starting_value();
            self.root.append(&self.button("+", move |items| {
                items.push(starting.clone());
                true
            }));
            self.root
                .append(&self.button("\u{2212}", |items| items.pop().is_some()));
        }
        self.items.replace(items);
    }

    /// Returns a button saying `words` that makes `change` to the list.
    fn button(
        &self,
        words: &str,
        change: impl Fn(&mut Vec<Value>) -> bool + 'static,
    ) -> gtk::Button {
        let button = gtk::Button::with_label(words);
        let me = std::rc::Weak::clone(&self.me);
        button.connect_clicked(move |_| {
            if let Some(list) = me.upgrade() {
                list.change(&change);
            }
        });
        button
    }
}

/// Values of one kind by name: each has a row to change or remove it, and a
/// name adds one. It tells the whole table when it changes.
struct MappingControl {
    /// What holds the rows.
    root: gtk::Box,
    /// The rows' controls, by name, made anew when the names change.
    rows: RefCell<Vec<(String, Control)>>,
    /// The table now.
    current: Rc<RefCell<serde_json::Map<String, Value>>>,
    /// What each value is.
    item: SettingKind,
    /// Where the table is.
    path: ConfigPath,
    /// What names it.
    named_by: gtk::Label,
    /// What the ways of writing a value said last.
    remembered: Remembered,
    /// What is told of the table chosen.
    chosen: Chosen,
    /// Itself, for the buttons it makes.
    me: std::rc::Weak<Self>,
}

impl MappingControl {
    /// Returns the control of `making`, a table of `item`.
    fn new(making: &Making<'_>, item: &SettingKind, chosen: Chosen) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            root: column(),
            rows: RefCell::default(),
            current: Rc::default(),
            item: item.clone(),
            path: making.path.clone(),
            named_by: making.named_by.clone(),
            remembered: Rc::clone(making.remembered),
            chosen,
            me: std::rc::Weak::clone(me),
        })
    }

    /// Tells the table with `change` made to it.
    fn change(&self, change: impl FnOnce(&mut serde_json::Map<String, Value>) -> bool) {
        let mut table = self.current.borrow().clone();
        if change(&mut table) {
            (self.chosen)(Value::Object(table));
        }
    }

    /// Shows `current`.
    fn show(&self, current: &Value, names: &[String]) {
        let table = current.as_object().cloned().unwrap_or_default();
        let is_same = self
            .rows
            .borrow()
            .iter()
            .map(|(name, _)| name)
            .eq(table.keys());
        if !is_same || self.root.first_child().is_none() {
            self.make(&table);
        }
        for (name, control) in self.rows.borrow().iter() {
            if let Some(value) = table.get(name) {
                control.show(value, names);
            }
        }
        *self.current.borrow_mut() = table;
    }

    /// Makes the rows of `table`'s names, and the field that adds one, anew.
    fn make(&self, table: &serde_json::Map<String, Value>) {
        widgets::clear(&self.root);
        let making = Making {
            path: &self.path,
            kind: &self.item,
            named_by: &self.named_by,
            remembered: &self.remembered,
        };
        let mut rows = Vec::new();
        for name in table.keys() {
            let line = row();
            line.append(&widgets::label(name));
            let path = making.child(name);
            let me = std::rc::Weak::clone(&self.me);
            let key = name.clone();
            let control = Control::new(
                &making.inside(&path, &self.item),
                Rc::new(move |value| {
                    if let Some(table) = me.upgrade() {
                        table.change(|table| table.insert(key.clone(), value).is_some());
                    }
                }),
            );
            line.append(control.widget());
            let remove = gtk::Button::with_label("Remove");
            let me = std::rc::Weak::clone(&self.me);
            let key = name.clone();
            remove.connect_clicked(move |_| {
                if let Some(table) = me.upgrade() {
                    table.change(|table| table.remove(&key).is_some());
                }
            });
            line.append(&remove);
            self.root.append(&line);
            rows.push((name.clone(), control));
        }
        let adding = row();
        let field = widgets::entry("", TEXT_CHARACTERS);
        field.set_placeholder_text(Some("name to add"));
        labeled_by(&field, &self.named_by);
        let add = gtk::Button::with_label("Add");
        let starting = self.item.starting_value();
        let me = std::rc::Weak::clone(&self.me);
        let typed = field.clone();
        let added = move || {
            let name = typed.text().trim().to_owned();
            if let Some(table) = me.upgrade()
                && !name.is_empty()
            {
                table.change(|table| {
                    let is_new = !table.contains_key(&name);
                    if is_new {
                        table.insert(name, starting.clone());
                    }
                    is_new
                });
            }
        };
        let added = Rc::new(added);
        let clicked = Rc::clone(&added);
        add.connect_clicked(move |_| clicked());
        field.connect_activate(move |_| added());
        adding.append(&field);
        adding.append(&add);
        self.root.append(&adding);
        self.rows.replace(rows);
    }
}

/// Anything else, as JSON text, told when the person leaves it if it is
/// valid JSON.
struct JsonControl {
    /// What holds the field and why it is not valid.
    root: gtk::Box,
    /// The field.
    view: gtk::TextView,
    /// Why what is typed is not valid JSON.
    error: gtk::Label,
}

impl JsonControl {
    /// Returns the control of `making`.
    fn new(making: &Making<'_>, chosen: Chosen) -> Self {
        let root = column();
        let field = widgets::written("", JSON_LINES, |_| {});
        labeled_by(&field.view, making.named_by);
        let error = widgets::problem("");
        error.set_visible(false);
        let focus = gtk::EventControllerFocus::new();
        let view = field.view.clone();
        let said = error.clone();
        focus.connect_leave(move |_| {
            let buffer = view.buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            match serde_json::from_str::<Value>(&text) {
                Ok(value) => {
                    said.set_visible(false);
                    chosen(value);
                }
                Err(error) => widgets::show_words(&said, Some(&error.to_string())),
            }
        });
        field.view.add_controller(focus);
        root.append(&field.frame);
        root.append(&error);
        Self {
            root,
            view: field.view,
            error,
        }
    }

    /// Shows `current`, unless the person is typing.
    fn show(&self, current: &Value) {
        if widgets::has_focus_within(&self.view) || self.error.is_visible() {
            return;
        }
        let text = serde_json::to_string_pretty(current).unwrap_or_default();
        let buffer = self.view.buffer();
        if buffer.text(&buffer.start_iter(), &buffer.end_iter(), false) != text {
            buffer.set_text(&text);
        }
    }
}
