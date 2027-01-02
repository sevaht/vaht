//! What the Style, Wallpaper and Interface tabs show around their choices.
//!
//! Where a change goes, the workspace they are for, and every other scope with a
//! choice of its own, to go to.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{OutputKey, Scope, Scoped, WorkspaceNumber};
use vaht_settings_model::outputs::Part;

use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, Target};
use crate::widgets::{self, Choice, ChoiceList, labeled, row};

/// What the window calls a part, in the words its notes need.
#[derive(Debug, Clone, Copy)]
pub(super) struct PartWords {
    /// The tab that chooses it: "Style", "Wallpaper", "Interface".
    pub(super) tab: &'static str,
    /// What the settings have: "style", "wallpapers".
    pub(super) plural: &'static str,
    /// What a profile is given: "style", "wallpaper".
    pub(super) single: &'static str,
    /// What stands for it after a comma: "it", "them".
    pub(super) pronoun: &'static str,
    /// What the outputs do without a profile's own.
    pub(super) without: &'static str,
}

impl PartWords {
    /// Returns the words for `part`.
    pub(super) const fn of(part: Part) -> Self {
        match part {
            Part::Style => Self {
                tab: "Style",
                plural: "style",
                single: "style",
                pronoun: "it",
                without: "the outputs keep the default style",
            },
            Part::Wallpaper => Self {
                tab: "Wallpaper",
                plural: "wallpapers",
                single: "wallpaper",
                pronoun: "them",
                without: "the outputs show the default wallpapers",
            },
            Part::Interface => Self {
                tab: "Interface",
                plural: "interface variants",
                single: "interface variants",
                pronoun: "them",
                without: "the outputs keep the default interface variants",
            },
        }
    }
}

/// Where a change of a part goes, and the button that gives the profile its
/// own when it has none.
#[derive(Debug)]
pub(super) struct TargetNote {
    /// What holds it.
    root: gtk::Box,
    /// What it says.
    words: gtk::Label,
    /// Gives the profile its own.
    give: gtk::Button,
    /// The part.
    part: Part,
}

impl TargetNote {
    /// Returns the note of `part`, in `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>, part: Part) -> Self {
        let root = row();
        let words = widgets::dim("");
        words.set_hexpand(true);
        let give = gtk::Button::new();
        give.set_valign(gtk::Align::Center);
        give.set_tooltip_text(Some(&format!(
            "Starts it with the {} shown",
            PartWords::of(part).plural
        )));
        let weak = Weak::clone(window);
        give.connect_clicked(move |_| changed(&weak, |state| state.set_carried(part, true)));
        root.append(&words);
        root.append(&give);
        Self {
            root,
            words,
            give,
            part,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows where a change goes in `state`.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let words = PartWords::of(self.part);
        let (said, give) = match state.target(self.part) {
            Target::Settings => (
                format!(
                    "Changes here are made to the default {}, which every profile without its \
                     own uses.",
                    words.plural
                ),
                None,
            ),
            Target::Profile(name) => (
                format!(
                    "Profile \"{name}\" has its own {}: changes here go into it.",
                    words.plural
                ),
                None,
            ),
            Target::Shared(name) => (
                format!(
                    "Profile \"{name}\" has no {single} of its own and uses the default \
                     {plural}: changes here change {pronoun} for every profile without its own.",
                    single = words.single,
                    plural = words.plural,
                    pronoun = words.pronoun,
                ),
                Some(format!("Give \"{name}\" its own {}", words.single)),
            ),
        };
        widgets::show_words(&self.words, Some(&said));
        self.give.set_visible(give.is_some());
        if let Some(give) = give {
            self.give.set_label(&give);
        }
    }
}

/// What an output can be known by, with what the tabs call each.
pub(super) const OUTPUT_KEYS: [(OutputKey, &str); 2] = [
    (OutputKey::Display, "Its display, on any connector"),
    (OutputKey::Connector, "Its connector, with any display"),
];

/// What the choices listed on a tab are for: the workspace, and an output's
/// display or its connector.
#[derive(Debug)]
pub(super) struct ListedFor {
    /// What holds them.
    root: gtk::FlowBox,
    /// The list of workspaces.
    workspace: ChoiceList<Option<WorkspaceNumber>>,
    /// The list of what an output's own are made for.
    output_key: ChoiceList<OutputKey>,
    /// What holds that and its name.
    output_key_row: gtk::Box,
}

impl ListedFor {
    /// Returns the row of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let weak = Weak::clone(window);
        let workspace = ChoiceList::new(move |workspace| {
            changed(&weak, |state| state.choose_workspace(workspace));
        });
        let weak = Weak::clone(window);
        let output_key = ChoiceList::new(move |key| {
            changed(&weak, |state| state.choose_output_key(key));
        });
        output_key.widget().set_tooltip_text(Some(
            "Which of the two a style, wallpaper or interface variant chosen for one output \
             below is for",
        ));
        let output_key_row = labeled("An output's own is for:", output_key.widget());
        let root = widgets::flow();
        root.append(&labeled("Workspace:", workspace.widget()));
        root.append(&output_key_row);
        Self {
            root,
            workspace,
            output_key,
            output_key_row,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::FlowBox {
        &self.root
    }

    /// Shows the workspaces of `state`, those in `with_own` marked as having
    /// choices of their own.
    pub(super) fn show(&self, state: &Outputs<VahtLink>, with_own: &BTreeSet<WorkspaceNumber>) {
        let choices = state
            .workspace_choices(with_own)
            .into_iter()
            .map(|choice| Choice::of(choice.number, choice.title))
            .collect();
        self.workspace.show(choices, &state.scoped_workspace());
        let keys = OUTPUT_KEYS.map(|(key, title)| Choice::of(key, title.to_owned()));
        self.output_key.show(keys.into(), &state.output_key());
        self.output_key_row.set_visible(state.has_output_keys());
    }
}

/// The other scopes with choices of their own, each to click to show it in
/// the list.
#[derive(Debug)]
pub(super) struct AlsoSet {
    /// What holds them.
    root: gtk::Box,
    /// Where they go.
    links: gtk::FlowBox,
    /// Those shown.
    shown: RefCell<Vec<Scope>>,
    /// The window, which a click changes.
    window: Weak<OutputsWindow>,
}

impl AlsoSet {
    /// Returns the row of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = row();
        root.append(&widgets::dim("Also set:"));
        let links = widgets::flow();
        links.set_hexpand(true);
        root.append(&links);
        root.set_visible(false);
        Self {
            root,
            links,
            shown: RefCell::default(),
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `others`, of the `choices` `state` shows.
    pub(super) fn show(
        &self,
        state: &Outputs<VahtLink>,
        choices: &impl Scoped,
        others: Vec<Scope>,
    ) {
        self.root.set_visible(!others.is_empty());
        if *self.shown.borrow() == others {
            return;
        }
        while let Some(child) = self.links.first_child() {
            self.links.remove(&child);
        }
        for scope in &others {
            let link = gtk::LinkButton::builder()
                .label(state.model().scope_title(scope, choices))
                .uri("")
                .tooltip_text("Show it above")
                .build();
            let weak = Weak::clone(&self.window);
            let shown = scope.clone();
            link.connect_activate_link(move |_| {
                changed(&weak, |state| state.show_scope(&shown));
                gtk::glib::Propagation::Stop
            });
            self.links.append(&link);
        }
        self.shown.replace(others);
    }
}
