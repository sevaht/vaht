//! What sets each option of a style on the Style tab: a list of its choices,
//! or a font.
//!
//! An output's or a workspace's own look can leave an option to match a wider
//! scope's, which its control then says, with what that is.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gtk::prelude::*;
use vaht_ipc::{Scope, StyleOptionKind};
use vaht_settings_model::outputs::look_changes::{MatchedOption, ShownOption};

use crate::font_picker::FontPicker;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, StyleOptions};
use crate::widgets::{Choice, ChoiceList};

/// What sets an option of a style.
#[derive(Debug)]
pub(super) enum OptionControl {
    /// The choices listed, matching a wider scope's among them.
    List(ChoiceList<Option<String>>),
    /// The fonts there are.
    Font(FontControl),
}

impl OptionControl {
    /// Returns what sets `shown`, which calls `chosen` with what the person
    /// chooses: none to match a wider scope's.
    pub(super) fn new(shown: &ShownOption, chosen: impl Fn(Option<String>) + 'static) -> Self {
        match shown.option.kind {
            StyleOptionKind::Listed => Self::List(ChoiceList::with_headings(chosen)),
            StyleOptionKind::Font => Self::Font(FontControl::new(shown.matched.as_ref(), chosen)),
        }
    }

    /// Returns its widget, to place in a window.
    pub(super) fn widget(&self) -> &gtk::Widget {
        match self {
            Self::List(list) => list.widget().upcast_ref(),
            Self::Font(font) => font.picker.widget().upcast_ref(),
        }
    }

    /// Puts what goes after its widget in `line`.
    pub(super) fn append_rest(&self, line: &gtk::Box) {
        match self {
            Self::List(_) => {}
            Self::Font(font) => {
                if let Some(matching) = &font.matching {
                    line.append(&matching.check);
                }
                line.append(font.picker.missing());
            }
        }
    }

    /// Shows `shown` as it is chosen.
    pub(super) fn show(&self, shown: &ShownOption) {
        match self {
            Self::List(list) => list.show(
                option_choices(shown),
                &shown.own_choice().map(str::to_owned),
            ),
            Self::Font(font) => {
                font.picker.show(&shown.option.chosen);
                if let (Some(matching), Some(matched)) = (&font.matching, &shown.matched) {
                    matching.show(matched.is_in_use);
                }
            }
        }
    }
}

/// What sets an option that is a font.
#[derive(Debug)]
pub(super) struct FontControl {
    /// Says the font, and picks another.
    picker: Rc<FontPicker>,
    /// Has it match a wider scope's; none for every output's.
    matching: Option<MatchBox>,
}

impl FontControl {
    /// Returns what sets a font that can match `matched`, which calls `chosen`
    /// with what the person chooses.
    fn new(matched: Option<&MatchedOption>, chosen: impl Fn(Option<String>) + 'static) -> Self {
        let chosen = Rc::new(chosen);
        let told = Rc::clone(&chosen);
        let picker = Rc::new(FontPicker::new(move |family| told(Some(family))));
        let matching = matched.map(|matched| {
            let picker = Rc::clone(&picker);
            // Unticked, the font it matched is its own.
            MatchBox::new(&matched.title, move |is_matching| {
                chosen(if is_matching { None } else { picker.family() });
            })
        });
        Self { picker, matching }
    }
}

/// A check box that has an option match a wider scope's.
#[derive(Debug)]
struct MatchBox {
    /// The box.
    check: gtk::CheckButton,
    /// Whether [`MatchBox::show`] last ticked it.
    shown: Rc<Cell<bool>>,
}

impl MatchBox {
    /// Returns a box labeled `title`, which calls `changed` with whether the
    /// person ticked it.
    fn new(title: &str, changed: impl Fn(bool) + 'static) -> Self {
        let check = gtk::CheckButton::with_label(title);
        let shown = Rc::new(Cell::new(false));
        let showing = Rc::clone(&shown);
        check.connect_toggled(move |check| {
            // What `show` shows is not the person's choice.
            if check.is_active() != showing.get() {
                changed(check.is_active());
            }
        });
        Self { check, shown }
    }

    /// Shows whether the option matches.
    fn show(&self, is_matching: bool) {
        self.shown.set(is_matching);
        self.check.set_active(is_matching);
    }
}

/// What an option's control is made of: it is made anew when that changes.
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
    /// What matching a wider scope is called.
    match_title: Option<&'option str>,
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
            match_title: shown.matched.as_ref().map(|matched| matched.title.as_str()),
        }
    }
}

/// Chooses `choice` of the option `name` of `scope`'s style in `state`: none
/// to match a wider scope's.
pub(super) fn choose_option(
    state: &mut Outputs<VahtLink>,
    scope: &Scope,
    name: &str,
    choice: Option<&str>,
) {
    let StyleOptions::Read(options) = state.style_options(scope) else {
        return;
    };
    if let Some(shown) = options.iter().find(|shown| shown.option.name == name) {
        state.choose_option(scope, shown, choice);
    }
}

/// Returns the entries of `option`'s list.
///
/// What matches a wider scope is first, then the default, then the choices in
/// no group, then each group under its heading.
fn option_choices(shown: &ShownOption) -> Vec<Choice<Option<String>>> {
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
        value: Some(choice.clone()),
        title: vaht_ipc::choice_title(choice),
        section,
    };
    let mut choices: Vec<Choice<Option<String>>> = shown
        .matched
        .iter()
        .map(|matched| {
            let choice = vaht_ipc::choice_title(&matched.choice);
            Choice::of(None, format!("{} ({choice})", matched.title))
        })
        .collect();
    for (at, choice) in ungrouped.into_iter().enumerate() {
        // The default alone, then a line.
        choices.push(entry(choice, (at > 0).then(String::new)));
    }
    for (group, grouped) in headed {
        choices.extend(
            grouped
                .into_iter()
                .map(|choice| entry(choice, Some(group.to_owned()))),
        );
    }
    choices
}
