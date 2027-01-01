//! What sets each option of a style on the Style tab: a list of its choices,
//! or a font; and the mark of what a style variant says itself.

use std::collections::BTreeMap;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use vaht_ipc::StyleOptionKind;
use vaht_settings_model::outputs::style_variant_changes::ShownOption;

use crate::font_picker::FontPicker;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, StyleOptions};
use crate::widgets::{self, Choice, ChoiceList, row};

/// The name of something a style variant can have from its parent, and the
/// button that has it so again.
///
/// The name is bold, and the button shown, while the variant says it itself:
/// both are seen in any theme.
#[derive(Debug)]
pub(super) struct OwnMark {
    /// The name.
    name: gtk::Label,
    /// The button.
    reset: gtk::Button,
}

impl OwnMark {
    /// Returns that of what is called `name`, which calls `reset` when the
    /// person has it as the parent does.
    pub(super) fn new(name: &str, reset: impl Fn() + 'static) -> Self {
        let button = gtk::Button::with_label("Reset");
        widgets::named(&button, &format!("Reset {name}"));
        button.connect_clicked(move |_| reset());
        Self {
            name: widgets::label(name),
            reset: button,
        }
    }

    /// Puts it in row `at` of `grid`, around `control`, which it names.
    pub(super) fn place(
        &self,
        grid: &gtk::Grid,
        at: i32,
        control: &impl IsA<gtk::Widget>,
        named: &impl IsA<gtk::Accessible>,
    ) {
        widgets::labeled_by(named, &self.name);
        control.set_halign(gtk::Align::Start);
        grid.attach(&self.name, 0, at, 1, 1);
        grid.attach(control, 1, at, 1, 1);
        grid.attach(&self.reset, 2, at, 1, 1);
    }

    /// Returns the name's label, to line others up with.
    pub(super) const fn name(&self) -> &gtk::Label {
        &self.name
    }

    /// Shows whether the variant says it itself; `parent` is what the parent
    /// has.
    pub(super) fn show(&self, is_own: bool, parent: Option<&str>) {
        let weight = if is_own {
            pango::Weight::Bold
        } else {
            pango::Weight::Normal
        };
        let attributes = pango::AttrList::new();
        attributes.insert(pango::AttrInt::new_weight(weight));
        self.name.set_attributes(Some(&attributes));
        self.reset.set_visible(is_own);
        let goes_back = parent.map(|parent| format!("Back to the parent's: {parent}"));
        self.reset.set_tooltip_text(goes_back.as_deref());
    }
}

/// What sets an option of a style, with its name.
#[derive(Debug)]
pub(super) struct OptionRow {
    /// Its name, and whether it is the variant's own.
    mark: OwnMark,
    /// What sets it.
    control: OptionControl,
}

/// What sets an option of a style.
#[derive(Debug)]
enum OptionControl {
    /// The choices listed.
    List(ChoiceList<String>),
    /// The fonts there are.
    Font(Rc<FontPicker>),
}

impl OptionRow {
    /// Returns what sets `shown`, which calls `chosen` with what the person
    /// chooses: none to have the parent's.
    pub(super) fn new(shown: &ShownOption, chosen: impl Fn(Option<String>) + 'static) -> Self {
        let option = &shown.option;
        let chosen = Rc::new(chosen);
        let reset = Rc::clone(&chosen);
        let mark = OwnMark::new(option.label.as_deref().unwrap_or(&option.name), move || {
            reset(None);
        });
        let control = match option.kind {
            StyleOptionKind::Listed => {
                OptionControl::List(ChoiceList::with_headings(move |choice| {
                    chosen(Some(choice));
                }))
            }
            StyleOptionKind::Font => {
                OptionControl::Font(Rc::new(FontPicker::new(move |family| chosen(Some(family)))))
            }
        };
        let widget = control.widget();
        widgets::name(widget, &format!("style-option-{}", option.name));
        Self { mark, control }
    }

    /// Puts it in row `at` of `grid`, its name as wide as the others of
    /// `names`.
    pub(super) fn place(&self, grid: &gtk::Grid, at: i32, names: &gtk::SizeGroup) {
        let line = row();
        line.append(self.control.widget());
        if let OptionControl::Font(font) = &self.control {
            line.append(font.missing());
        }
        self.mark.place(grid, at, &line, self.control.widget());
        names.add_widget(self.mark.name());
    }

    /// Shows `shown` as it is chosen.
    pub(super) fn show(&self, shown: &ShownOption) {
        let chosen = &shown.option.chosen;
        match &self.control {
            OptionControl::List(list) => list.show(option_choices(shown), chosen),
            OptionControl::Font(font) => font.show(chosen),
        }
        let inherited = shown.inherited.as_deref().map(vaht_ipc::choice_title);
        self.mark.show(shown.is_own, inherited.as_deref());
    }
}

impl OptionControl {
    /// Returns its widget.
    fn widget(&self) -> &gtk::Widget {
        match self {
            Self::List(list) => list.widget().upcast_ref(),
            Self::Font(font) => font.widget().upcast_ref(),
        }
    }
}

/// What an option's row is made of: it is made anew when that changes.
#[derive(Debug, PartialEq)]
pub(super) struct OptionShape<'option> {
    /// The option's name.
    name: &'option str,
    /// What it lets people choose.
    kind: StyleOptionKind,
    /// What it is called.
    label: Option<&'option str>,
    /// Its group.
    group: Option<&'option str>,
}

impl<'option> OptionShape<'option> {
    /// Returns the shape of `shown`.
    pub(super) fn of(shown: &'option ShownOption) -> Self {
        let option = &shown.option;
        Self {
            name: &option.name,
            kind: option.kind,
            label: option.label.as_deref(),
            group: option.group.as_deref(),
        }
    }
}

/// Chooses `choice` of the option `name` in the style variant `state` edits:
/// none to have its parent's.
pub(super) fn choose_option(state: &mut Outputs<VahtLink>, name: &str, choice: Option<&str>) {
    let StyleOptions::Read(options) = state.style_options() else {
        return;
    };
    if let Some(shown) = options.iter().find(|shown| shown.option.name == name) {
        state.choose_option(shown, choice);
    }
}

/// Returns the entries of `option`'s list.
///
/// The default is first, then the choices in no group, then each group under its
/// heading.
fn option_choices(shown: &ShownOption) -> Vec<Choice<String>> {
    let option = &shown.option;
    let mut ungrouped = Vec::new();
    let mut headed: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for choice in &option.choices {
        match option.groups.get(choice) {
            Some(group) if *choice != option.default => {
                headed.entry(group).or_default().push(choice);
            }
            _ => ungrouped.push(choice),
        }
    }
    let entry = |choice: &String, section: Option<String>| Choice {
        value: choice.clone(),
        title: vaht_ipc::choice_title(choice),
        section,
    };
    let mut choices: Vec<Choice<String>> = ungrouped
        .into_iter()
        .enumerate()
        // The default alone, then a line.
        .map(|(at, choice)| entry(choice, (at > 0).then(String::new)))
        .collect();
    for (group, grouped) in headed {
        choices.extend(
            grouped
                .into_iter()
                .map(|choice| entry(choice, Some(group.to_owned()))),
        );
    }
    choices
}
